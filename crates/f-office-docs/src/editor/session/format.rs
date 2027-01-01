//! The commands of formatting: of characters, which at a caret the next typed text takes, of
//! paragraphs, styles, lists and tab stops, and Format Painter.

use f_office::transaction::{
    Affinity, BuiltInStyle, Edit, EditPosition, EditRange, FirstLine, FontSlot, HistoryMode,
    ListDefinition, ListKind, ListPlace, NodeKey, ParagraphProperty, RunProperty, SelectionFormat,
    TabStopKind, TriState,
};
use f_office::{LineSpacing, Strike, Underline, VerticalAlign};

use super::{EditorSession, Painter, is_empty};
use crate::editor::commands::{
    BulletChoice, CommandOutcome, EditorCommand, EditorCommandKind, FontChanges, LineSpacingPreset,
    NumberingChoice, PaginationFlag, PaintFormat, ParagraphChanges,
};
use crate::editor::steps::EditStep;
use crate::editor::{EditRefusal, SourceHost, words};

/// Word's ladder of font sizes in half points, which `Ctrl+Shift+>` and `Ctrl+Shift+<` step
/// along: 8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48 and 72 pt.
const FONT_SIZES: [u32; 16] = [
    16, 18, 20, 22, 24, 28, 32, 36, 40, 44, 48, 52, 56, 72, 96, 144,
];

/// How many fonts chosen without a face the session keeps waiting for one: the newest.
const WAITING_FONTS: usize = 16;

/// A font chosen for text while the host had no face for it, such as a font that a browser
/// fetches when it is chosen, which goes to the East Asian characters of its text too once a
/// face arrives that is East Asian ([`EditorSession::give_waiting_fonts`]).
#[derive(Clone, Debug)]
pub(super) struct WaitingFont {
    family: String,
    /// The text that took the font; at a caret, the place where it was chosen, which grows with
    /// the text typed there. The session moves it with each transaction.
    pub(super) range: EditRange,
    /// The revision that the choice left.
    revision: u64,
}

/// The font size in half points of text that sets none: 11 pt.
const DEFAULT_FONT_SIZE: u32 = 22;

/// The smallest and the largest font size in half points that Word takes: 1 and 1,638 pt.
const FONT_SIZE_RANGE: std::ops::RangeInclusive<u32> = 2..=3_276;

/// The space before a paragraph that `Ctrl+0` turns on, in twips: 12 pt.
const SPACE_BEFORE: u32 = 240;

/// The space after a paragraph that its toggle turns on, in twips: 8 pt.
const SPACE_AFTER: u32 = 160;

/// How far Increase Indent and Decrease Indent move a paragraph's start indent, in twips:
/// half an inch.
const INDENT_STEP: i32 = 720;

/// Whether the commands of formatting run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::ToggleBold
            | EditorCommand::ToggleItalic
            | EditorCommand::ToggleUnderline
            | EditorCommand::ToggleStrikethrough
            | EditorCommand::ToggleSuperscript
            | EditorCommand::ToggleSubscript
            | EditorCommand::SetFontFamily(_)
            | EditorCommand::SetFontSize(_)
            | EditorCommand::GrowFont
            | EditorCommand::ShrinkFont
            | EditorCommand::GrowFontOnePoint
            | EditorCommand::ShrinkFontOnePoint
            | EditorCommand::SetTextColor(_)
            | EditorCommand::SetHighlight(_)
            | EditorCommand::ChangeFont(_)
            | EditorCommand::ResetCharacterFormatting
            | EditorCommand::ResetParagraphFormatting
            | EditorCommand::ClearFormatting
            | EditorCommand::CopyFormatting
            | EditorCommand::PasteFormatting
            | EditorCommand::TogglePaintFormat
            | EditorCommand::LockPaintFormat
            | EditorCommand::CancelPaintFormat
            | EditorCommand::ApplyStyle(_)
            | EditorCommand::Align(_)
            | EditorCommand::IncreaseIndent
            | EditorCommand::DecreaseIndent
            | EditorCommand::SetIndents { .. }
            | EditorCommand::SetLineSpacing(_)
            | EditorCommand::SetCustomSpacing { .. }
            | EditorCommand::SetParagraphSpacing { .. }
            | EditorCommand::ToggleSpaceBefore
            | EditorCommand::ToggleSpaceAfter
            | EditorCommand::TogglePagination(_)
            | EditorCommand::ChangeParagraph(_)
            | EditorCommand::ToggleBulletedList
            | EditorCommand::ToggleNumberedList
            | EditorCommand::ApplyBullets(_)
            | EditorCommand::ApplyNumbering(_)
            | EditorCommand::AddTabStop(_, _)
            | EditorCommand::MoveTabStop { .. }
            | EditorCommand::RemoveTabStop(_)
    )
}

/// The properties that give text the font `family`: its Latin slots, and the East Asian slot too
/// for an East Asian font.
pub(in crate::editor) fn font_family(family: &str, is_east_asian: bool) -> Vec<RunProperty> {
    let mut slots = vec![FontSlot::Ascii, FontSlot::HighAnsi];
    if is_east_asian {
        slots.push(FontSlot::EastAsian);
    }
    slots
        .into_iter()
        .map(|slot| RunProperty::Font(slot, Some(family.to_owned())))
        .collect()
}

/// The properties that give text the size `half_points`, also its complex script text.
pub(in crate::editor) fn font_size(half_points: u32) -> Vec<RunProperty> {
    vec![
        RunProperty::Size(Some(half_points)),
        RunProperty::SizeComplexScript(Some(half_points)),
    ]
}

/// The properties that turn bold on or off, also of complex script text.
const fn bold(on: bool) -> [RunProperty; 2] {
    [
        RunProperty::Bold(Some(on)),
        RunProperty::BoldComplexScript(Some(on)),
    ]
}

/// The properties that turn italic on or off, also of complex script text.
const fn italic(on: bool) -> [RunProperty; 2] {
    [
        RunProperty::Italic(Some(on)),
        RunProperty::ItalicComplexScript(Some(on)),
    ]
}

/// The refusal of a font size that Word does not take.
fn size_refusal() -> EditRefusal {
    EditRefusal::InvalidArgument("The font size must be between 1 and 1638 points.".to_owned())
}

/// The properties of the Font dialog's `changes` other than its font: a size also of complex
/// script text, bold and italic also of complex script text, and one or two lines through the
/// text, which turn the other kind off.
fn font_changes(changes: &FontChanges) -> Vec<RunProperty> {
    let mut properties = changes.size_half_pt.map_or_default(font_size);
    properties.extend(changes.bold.map(bold).into_iter().flatten());
    properties.extend(changes.italic.map(italic).into_iter().flatten());
    properties.extend(
        [
            changes
                .underline
                .map(|line| RunProperty::Underline(Some(line))),
            changes.strike.map(|on| RunProperty::Strike(Some(on))),
            changes
                .double_strike
                .map(|on| RunProperty::DoubleStrike(Some(on))),
            changes
                .vertical_align
                .map(|place| RunProperty::VerticalAlign(Some(place))),
            changes
                .small_caps
                .map(|on| RunProperty::SmallCaps(Some(on))),
            changes.caps.map(|on| RunProperty::Caps(Some(on))),
            changes.hidden.map(|on| RunProperty::Hidden(Some(on))),
        ]
        .into_iter()
        .flatten(),
    );
    properties
}

/// The properties of the Paragraph dialog's `changes`.
fn paragraph_changes(changes: &ParagraphChanges) -> Vec<ParagraphProperty> {
    let mut properties: Vec<ParagraphProperty> = changes
        .alignment
        .map(|alignment| ParagraphProperty::Alignment(Some(alignment)))
        .into_iter()
        .collect();
    properties.extend(indents(
        changes.left_twips,
        changes.right_twips,
        changes.first_line_twips,
    ));
    properties.extend(spacing(
        changes.line_spacing,
        changes.space_before_twips,
        changes.space_after_twips,
    ));
    properties.extend(
        [
            changes
                .keep_with_next
                .map(|on| ParagraphProperty::KeepNext(Some(on))),
            changes
                .keep_lines_together
                .map(|on| ParagraphProperty::KeepLines(Some(on))),
            changes
                .widow_control
                .map(|on| ParagraphProperty::WidowControl(Some(on))),
            changes
                .page_break_before
                .map(|on| ParagraphProperty::PageBreakBefore(Some(on))),
        ]
        .into_iter()
        .flatten(),
    );
    properties
}

/// The properties of a line spacing and of the space before and after paragraphs, each that is
/// given.
fn spacing(
    line_spacing: Option<LineSpacing>,
    space_before_twips: Option<u32>,
    space_after_twips: Option<u32>,
) -> Vec<ParagraphProperty> {
    [
        line_spacing.map(|spacing| ParagraphProperty::LineSpacing(Some(spacing))),
        space_before_twips.map(|space| ParagraphProperty::SpaceBefore(Some(space))),
        space_after_twips.map(|space| ParagraphProperty::SpaceAfter(Some(space))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Puts the formatting `pending`, which the next typed text takes, on top of `shown`.
pub(super) fn overlay(shown: &mut SelectionFormat, pending: &[RunProperty]) {
    let state = |on: Option<bool>| {
        if on == Some(true) {
            TriState::On
        } else {
            TriState::Off
        }
    };
    for property in pending {
        match property {
            RunProperty::Bold(on) => shown.bold = state(*on),
            RunProperty::Italic(on) => shown.italic = state(*on),
            RunProperty::Strike(on) => overlay_strike(shown, Strike::Single, *on),
            RunProperty::DoubleStrike(on) => overlay_strike(shown, Strike::Double, *on),
            RunProperty::SmallCaps(on) => shown.small_caps = state(*on),
            RunProperty::Caps(on) => shown.caps = state(*on),
            RunProperty::Hidden(on) => shown.hidden = state(*on),
            RunProperty::Underline(line) => {
                shown.underline = state(line.map(|line| line != Underline::None));
                shown.underline_kind = Some(line.unwrap_or_default());
            }
            RunProperty::VerticalAlign(place) => shown.vertical_align = *place,
            RunProperty::Font(FontSlot::Ascii, family) => shown.font_family.clone_from(family),
            RunProperty::Size(size) => shown.font_size_half_pt = *size,
            RunProperty::Color(color) => shown.text_color_hex.clone_from(color),
            RunProperty::Highlight(color) => shown.highlight = *color,
            _ => {}
        }
    }
}

/// Puts one or two lines through the text, `kind`, on top of `shown`, or for `on` of `false`
/// takes that kind away.
fn overlay_strike(shown: &mut SelectionFormat, kind: Strike, on: Option<bool>) {
    if on == Some(true) {
        shown.strike_kind = Some(kind);
    } else if shown.strike_kind.is_none_or(|shown| shown == kind) {
        shown.strike_kind = Some(Strike::None);
    }
    shown.strike = if shown.strike_kind == Some(Strike::None) {
        TriState::Off
    } else {
        TriState::On
    };
}

/// Whether `targets` are the caret alone, which the next typed text stands for.
fn is_caret(targets: &[EditRange]) -> bool {
    targets.iter().all(|target| is_empty(*target))
}

/// Whether `first` and `second` set the same property of a run.
fn same_property(first: &RunProperty, second: &RunProperty) -> bool {
    match (first, second) {
        (RunProperty::Font(one, _), RunProperty::Font(other, _)) => one == other,
        _ => std::mem::discriminant(first) == std::mem::discriminant(second),
    }
}

/// The font size of Word's ladder after `size` (`grow`) or before it, or beyond the ladder
/// 10 pt more or 1 pt less, within the sizes that Word takes.
fn ladder_step(size: u32, grow: bool) -> u32 {
    let next = if grow {
        FONT_SIZES
            .iter()
            .copied()
            .find(|&step| step > size)
            .unwrap_or_else(|| size.saturating_add(20))
    } else {
        FONT_SIZES
            .iter()
            .rev()
            .copied()
            .find(|&step| step < size)
            .unwrap_or_else(|| size.saturating_sub(2))
    };
    next.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end())
}

impl<H: SourceHost> EditorSession<H> {
    pub(super) fn dispatch_format(
        &mut self,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            EditorCommand::ToggleBold => {
                let on = self.selection_format().bold != TriState::On;
                self.format_characters(bold(on).to_vec())
            }
            EditorCommand::ToggleItalic => {
                let on = self.selection_format().italic != TriState::On;
                self.format_characters(italic(on).to_vec())
            }
            EditorCommand::ToggleUnderline => {
                let on = self.selection_format().underline != TriState::On;
                let line = if on {
                    Underline::Single
                } else {
                    Underline::None
                };
                self.format_characters(vec![RunProperty::Underline(Some(line))])
            }
            EditorCommand::ToggleStrikethrough => {
                let on = self.selection_format().strike != TriState::On;
                self.format_characters(vec![RunProperty::Strike(Some(on))])
            }
            EditorCommand::ToggleSuperscript => self.toggle_place(VerticalAlign::Superscript),
            EditorCommand::ToggleSubscript => self.toggle_place(VerticalAlign::Subscript),
            EditorCommand::SetFontFamily(family) => self.set_font_family(&family),
            EditorCommand::SetFontSize(size) if !FONT_SIZE_RANGE.contains(&size) => {
                Err(size_refusal())
            }
            EditorCommand::SetFontSize(size) => self.set_font_size(size),
            EditorCommand::GrowFont => self.set_font_size(ladder_step(self.font_size(), true)),
            EditorCommand::ShrinkFont => self.set_font_size(ladder_step(self.font_size(), false)),
            EditorCommand::GrowFontOnePoint => self.set_font_size(
                self.font_size()
                    .saturating_add(2)
                    .min(*FONT_SIZE_RANGE.end()),
            ),
            EditorCommand::ShrinkFontOnePoint => self.set_font_size(
                self.font_size()
                    .saturating_sub(2)
                    .max(*FONT_SIZE_RANGE.start()),
            ),
            EditorCommand::SetTextColor(color) => {
                let color = color.map(|color| color.trim_start_matches('#').to_ascii_uppercase());
                self.format_characters(vec![RunProperty::Color(color)])
            }
            EditorCommand::SetHighlight(color) => {
                self.format_characters(vec![RunProperty::Highlight(color)])
            }
            EditorCommand::ChangeFont(changes) => self.change_font(changes),
            EditorCommand::ResetCharacterFormatting => self.reset_characters(),
            EditorCommand::ResetParagraphFormatting => {
                let edits = self.on_each_range(|range| Edit::ClearParagraphProperties { range });
                self.commit_here(&edits)
            }
            EditorCommand::ClearFormatting => self.clear_formatting(),
            EditorCommand::CopyFormatting => {
                self.copy_formatting(PaintFormat::Off);
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::TogglePaintFormat => {
                if self.view_state.paint_format.is_active() {
                    self.view_state.paint_format = PaintFormat::Off;
                } else {
                    self.copy_formatting(PaintFormat::Once);
                }
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::LockPaintFormat => {
                self.copy_formatting(PaintFormat::Locked);
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::CancelPaintFormat => {
                if !self.view_state.paint_format.is_active() {
                    return Ok(CommandOutcome::NoOp);
                }
                self.view_state.paint_format = PaintFormat::Off;
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::PasteFormatting => self.paste_formatting(),
            cmd => self.dispatch_paragraph(cmd),
        }
    }

    fn dispatch_paragraph(&mut self, cmd: EditorCommand) -> Result<CommandOutcome, EditRefusal> {
        let format = self.selection_format();
        let properties = match cmd {
            EditorCommand::ApplyStyle(style) => return self.apply_style(style),
            EditorCommand::IncreaseIndent => return self.indent(1),
            EditorCommand::DecreaseIndent => return self.indent(-1),
            EditorCommand::Align(alignment) => {
                vec![ParagraphProperty::Alignment(Some(alignment))]
            }
            EditorCommand::SetIndents {
                left_twips,
                right_twips,
                first_line_twips,
            } => indents(left_twips, right_twips, first_line_twips),
            EditorCommand::SetLineSpacing(preset) => line_spacing(preset),
            EditorCommand::SetCustomSpacing {
                line_spacing,
                space_before_twips,
                space_after_twips,
            }
            | EditorCommand::SetParagraphSpacing {
                line_spacing,
                space_before_twips,
                space_after_twips,
            } => spacing(line_spacing, space_before_twips, space_after_twips),
            EditorCommand::ToggleSpaceBefore => vec![ParagraphProperty::SpaceBefore(Some(
                if format.has_space_before {
                    0
                } else {
                    SPACE_BEFORE
                },
            ))],
            EditorCommand::ToggleSpaceAfter => vec![ParagraphProperty::SpaceAfter(Some(
                if format.has_space_after {
                    0
                } else {
                    SPACE_AFTER
                },
            ))],
            EditorCommand::TogglePagination(flag) => vec![match flag {
                PaginationFlag::KeepWithNext => {
                    ParagraphProperty::KeepNext(Some(!format.keep_with_next))
                }
                PaginationFlag::KeepLinesTogether => {
                    ParagraphProperty::KeepLines(Some(!format.keep_lines_together))
                }
                PaginationFlag::WidowOrphanControl => {
                    ParagraphProperty::WidowControl(Some(!format.widow_control))
                }
                PaginationFlag::PageBreakBefore => {
                    ParagraphProperty::PageBreakBefore(Some(!format.page_break_before))
                }
            }],
            EditorCommand::ChangeParagraph(changes) => paragraph_changes(&changes),
            cmd => return self.dispatch_lists_and_tabs(&cmd, &format),
        };
        if properties.is_empty() {
            return Ok(CommandOutcome::NoOp);
        }
        self.format_paragraphs(&properties)
    }

    /// The edit that `edit` gives for each selected range.
    fn on_each_range(&self, edit: impl Fn(EditRange) -> Edit) -> Vec<Edit> {
        self.selection_ranges().into_iter().map(edit).collect()
    }

    /// Sets `properties` on the paragraphs of the selection.
    fn format_paragraphs(
        &mut self,
        properties: &[ParagraphProperty],
    ) -> Result<CommandOutcome, EditRefusal> {
        let edits = self.on_each_range(|range| Edit::SetParagraphProperties {
            range,
            properties: properties.to_vec(),
        });
        self.commit_here(&edits)
    }

    /// The paragraphs of the selection, each once, in the order of the text.
    fn selected_paragraphs(&self) -> Vec<NodeKey> {
        let mut paragraphs = Vec::new();
        for range in self.selection_ranges() {
            let of_range = self.source().formatted_paragraphs_of(range);
            paragraphs.extend(of_range.unwrap_or_default());
        }
        paragraphs.dedup();
        paragraphs
    }

    fn dispatch_lists_and_tabs(
        &mut self,
        cmd: &EditorCommand,
        format: &SelectionFormat,
    ) -> Result<CommandOutcome, EditRefusal> {
        match *cmd {
            EditorCommand::ToggleBulletedList => {
                let on = format.list_kind != Some(ListKind::Bulleted);
                self.set_list(on.then(ListDefinition::bullets).as_ref())
            }
            EditorCommand::ToggleNumberedList => {
                let on = format.list_kind != Some(ListKind::Numbered);
                self.set_list(on.then(ListDefinition::numbers).as_ref())
            }
            EditorCommand::ApplyBullets(choice) => self.set_list(
                (choice == BulletChoice::Disc)
                    .then(ListDefinition::bullets)
                    .as_ref(),
            ),
            EditorCommand::ApplyNumbering(choice) => self.set_list(
                (choice == NumberingChoice::Decimal)
                    .then(ListDefinition::numbers)
                    .as_ref(),
            ),
            EditorCommand::AddTabStop(kind, position) => {
                self.format_paragraphs(&[ParagraphProperty::Tab(position, Some(kind))])
            }
            EditorCommand::RemoveTabStop(position) => self.move_tab_stop(position, None),
            EditorCommand::MoveTabStop {
                from_twips,
                to_twips,
            } => self.move_tab_stop(from_twips, Some(to_twips)),
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Sets `properties` on the characters of the selection, or of the word whose inside
    /// holds the caret; at a caret elsewhere, the next typed text takes them.
    fn format_characters(
        &mut self,
        properties: Vec<RunProperty>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let targets = self.character_targets(true);
        if is_caret(&targets) {
            for property in properties {
                self.pending.retain(|held| !same_property(held, &property));
                self.pending.push(property);
            }
            return Ok(CommandOutcome::ViewUpdated);
        }
        let edits: Vec<Edit> = (targets.into_iter())
            .map(|range| Edit::SetRunProperties {
                range,
                properties: properties.clone(),
            })
            .collect();
        self.commit_here(&edits)
    }

    /// Sets the font `family` on the characters, as [`Self::format_characters`] does, in the
    /// Latin slots and, for an East Asian font, the East Asian slot too, as Word gives it; a
    /// font that the host has no face for yet waits for one ([`WaitingFont`]).
    fn set_font_family(&mut self, family: &str) -> Result<CommandOutcome, EditRefusal> {
        self.format_with_family(family, Vec::new())
    }

    /// Sets the character formats of an apply of the Font dialog, `changes`, in one step: its
    /// font as [`Self::set_font_family`] sets it, with its other formats.
    fn change_font(&mut self, changes: FontChanges) -> Result<CommandOutcome, EditRefusal> {
        if changes
            .size_half_pt
            .is_some_and(|size| !FONT_SIZE_RANGE.contains(&size))
        {
            return Err(size_refusal());
        }
        let properties = font_changes(&changes);
        match changes.family {
            Some(family) => self.format_with_family(&family, properties),
            None if properties.is_empty() => Ok(CommandOutcome::NoOp),
            None => self.format_characters(properties),
        }
    }

    /// Sets the font `family` with the character formats `others` in one step, as
    /// [`Self::set_font_family`] says.
    fn format_with_family(
        &mut self,
        family: &str,
        others: Vec<RunProperty>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let east_asian = self.document.host.east_asian_family(family);
        let targets = self.character_targets(true);
        let mut properties = font_family(family, east_asian == Some(true));
        properties.extend(others);
        let outcome = self.format_characters(properties)?;
        for target in targets.into_iter().filter(|_| east_asian.is_none()) {
            // The text that took the font keeps its ends; at a caret, the place takes the text
            // typed there.
            let (start, end) = if is_empty(target) {
                (Affinity::Before, Affinity::After)
            } else {
                (Affinity::After, Affinity::Before)
            };
            let range = EditRange::new(
                EditPosition::new(target.start.paragraph, target.start.offset, start),
                EditPosition::new(target.end.paragraph, target.end.offset, end),
            );
            self.waiting_fonts.retain(|waiting| waiting.range != range);
            if self.waiting_fonts.len() == WAITING_FONTS {
                self.waiting_fonts.remove(0);
            }
            self.waiting_fonts.push(WaitingFont {
                family: family.to_owned(),
                range,
                revision: self.document.revision,
            });
        }
        Ok(outcome)
    }

    /// Gives each waiting font whose face the host now has, and that is East Asian, to the
    /// East Asian characters of its text and of the next typed text, as
    /// [`EditorSession::give_waiting_fonts`] says; a font still without a face waits on.
    pub(super) fn give_waiting_east_asian_fonts(&mut self) -> Result<bool, EditRefusal> {
        let mut changed = false;
        for waiting in std::mem::take(&mut self.waiting_fonts) {
            match self.document.host.east_asian_family(&waiting.family) {
                None => {
                    self.waiting_fonts.push(waiting);
                    continue;
                }
                Some(false) => continue,
                Some(true) => {}
            }
            let font = RunProperty::Font(FontSlot::EastAsian, Some(waiting.family.clone()));
            let latin = RunProperty::Font(FontSlot::Ascii, Some(waiting.family.clone()));
            if self.pending.contains(&latin) {
                self.pending.retain(|held| !same_property(held, &font));
                self.pending.push(font.clone());
            }
            if is_empty(waiting.range) || !self.asks_for(waiting.range, &waiting.family) {
                continue;
            }
            let mode = if self.document.revision == waiting.revision {
                HistoryMode::Join
            } else {
                HistoryMode::New
            };
            self.document.doing = EditStep::Command(EditorCommandKind::SetFontFamily);
            self.commit(
                &[Edit::SetRunProperties {
                    range: waiting.range,
                    properties: vec![font],
                }],
                mode,
            )?;
            self.typing = None;
            changed = true;
        }
        Ok(changed)
    }

    /// Whether all the characters of `range` ask for the font `family` in their Latin slot.
    fn asks_for(&self, range: EditRange, family: &str) -> bool {
        self.source()
            .selection_format(range)
            .unwrap_or_default()
            .font_family
            .as_deref()
            == Some(family)
    }

    /// The text that a formatting of characters changes: the selection, or at a caret the word
    /// of letters and digits that holds it, when letters or digits stand on both of its sides
    /// (`inside`) or on either side, as Word formats a whole word at a caret; else the caret.
    fn character_target(&self, inside: bool) -> EditRange {
        let range = self.selection_range();
        if !is_empty(range) {
            return range;
        }
        let at = range.start;
        let Ok(text) = self.paragraph_text(at.paragraph) else {
            return range;
        };
        let (left, right) = words::word_sides(&text, at.offset);
        let hits = if inside { left && right } else { left || right };
        let word = words::word_at(&text, at.offset);
        if !hits || word.is_empty() {
            return range;
        }
        EditRange::new(
            EditPosition::typing(at.paragraph, word.start),
            EditPosition::typing(at.paragraph, word.end),
        )
    }

    /// The texts that a formatting of characters changes: each selected range when several are,
    /// else [`Self::character_target`].
    fn character_targets(&self, inside: bool) -> Vec<EditRange> {
        if self.others.is_empty() {
            vec![self.character_target(inside)]
        } else {
            self.selection_ranges()
        }
    }

    /// Turns superscript or subscript, `place`, on or off.
    fn toggle_place(&mut self, place: VerticalAlign) -> Result<CommandOutcome, EditRefusal> {
        let on = self.selection_format().vertical_align != Some(place);
        let place = if on { place } else { VerticalAlign::Baseline };
        self.format_characters(vec![RunProperty::VerticalAlign(Some(place))])
    }

    /// The font size in half points that the selection shows, or the default size.
    fn font_size(&self) -> u32 {
        self.selection_format()
            .font_size_half_pt
            .unwrap_or(DEFAULT_FONT_SIZE)
    }

    fn set_font_size(&mut self, size: u32) -> Result<CommandOutcome, EditRefusal> {
        self.format_characters(font_size(size))
    }

    /// Removes the direct formatting of the characters (`Ctrl+Space`), or at a caret the
    /// formatting that the next typed text would take.
    fn reset_characters(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let targets = self.character_targets(true);
        self.pending.clear();
        if is_caret(&targets) {
            return Ok(CommandOutcome::ViewUpdated);
        }
        let edits: Vec<Edit> = (targets.into_iter())
            .map(|range| Edit::ClearRunProperties { range })
            .collect();
        self.commit_here(&edits)
    }

    /// Clear All Formatting: the characters lose their direct formatting and their character
    /// style, and the paragraphs their direct formatting and their style.
    fn clear_formatting(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let targets = self.character_targets(true);
        self.pending.clear();
        let mut edits = Vec::new();
        for range in targets.into_iter().filter(|target| !is_empty(*target)) {
            edits.push(Edit::ClearRunProperties { range });
            edits.push(Edit::SetRunProperties {
                range,
                properties: vec![RunProperty::Style(None)],
            });
        }
        for range in self.selection_ranges() {
            edits.push(Edit::ClearParagraphProperties { range });
            edits.push(Edit::SetParagraphProperties {
                range,
                properties: vec![ParagraphProperty::Style(None)],
            });
        }
        self.commit_here(&edits)
    }

    /// Format Painter's copy of the formatting at the start of the selection, or at the caret
    /// with the formatting that the caret holds for typed text; `paint` says what it
    /// paints next.
    fn copy_formatting(&mut self, paint: PaintFormat) {
        let range = self.selection_range();
        let from = if is_empty(range) {
            EditPosition::typing(range.start.paragraph, range.start.offset)
        } else {
            range.start
        };
        self.painter = Some(Painter {
            from,
            pending: self.pending.clone(),
        });
        self.view_state.paint_format = paint;
    }

    /// Paints the copied formatting on the paragraphs of the selection and on its characters,
    /// or on the word at the caret; at a caret outside a word the next typed text takes it.
    fn paste_formatting(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let Some(painter) = self.painter.clone() else {
            self.view_state.paint_format = PaintFormat::Off;
            return Ok(CommandOutcome::NoOp);
        };
        let targets = self.character_targets(false);
        let at_caret = is_caret(&targets);
        let mut edits = Vec::new();
        for target in targets {
            edits.push(Edit::CopyFormatting {
                from: painter.from,
                to: target,
                paragraphs: true,
            });
            if !painter.pending.is_empty() && !is_empty(target) {
                edits.push(Edit::SetRunProperties {
                    range: target,
                    properties: painter.pending.clone(),
                });
            }
        }
        let outcome = self.commit_here(&edits)?;
        if self.view_state.paint_format == PaintFormat::Once {
            self.view_state.paint_format = PaintFormat::Off;
        }
        if at_caret {
            self.pending = painter.pending;
        }
        Ok(outcome)
    }

    /// Applies the built-in style `style` to the paragraphs of the selection, adding its
    /// definition when the document lacks it; `List Bullet` also puts them in the bullet list.
    fn apply_style(&mut self, style: BuiltInStyle) -> Result<CommandOutcome, EditRefusal> {
        let id = match style {
            BuiltInStyle::Normal => None,
            other => Some(other.id().ok_or_else(|| {
                EditRefusal::InvalidArgument("Word has no such built-in style.".to_owned())
            })?),
        };
        let mut edits = vec![Edit::AddStyle { style }];
        edits.extend(self.on_each_range(|range| Edit::SetParagraphProperties {
            range,
            properties: vec![ParagraphProperty::Style(id.clone())],
        }));
        if style == BuiltInStyle::ListBullet {
            return self.commit_lists(edits, Some(&ListDefinition::bullets()));
        }
        self.commit_here(&edits)
    }

    /// Puts the paragraphs of the selection in a list like `list`, the document's own when it
    /// has one, or takes them out of their list for `None`.
    fn set_list(&mut self, list: Option<&ListDefinition>) -> Result<CommandOutcome, EditRefusal> {
        self.commit_lists(Vec::new(), list)
    }

    /// Runs `edits` and then puts the paragraphs of each selected range in a list like `list`,
    /// or out of their list for `None`, in one step of the history. A new list starts at the
    /// first range, and the others join it.
    fn commit_lists(
        &mut self,
        mut edits: Vec<Edit>,
        list: Option<&ListDefinition>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let ranges = self.selection_ranges();
        let known = list.and_then(|list| self.source().list_like(list));
        let place = |id| Some(ListPlace::new(id, 0));
        if let (Some(list), None, Some(&first)) = (list, known, ranges.first()) {
            edits.push(Edit::NewList {
                range: first,
                list: list.clone(),
            });
            let outcome = self.commit_here(&edits)?;
            let made = self.source().list_like(list);
            let rest: Vec<Edit> = (self.selection_ranges().into_iter().skip(1))
                .map(|range| Edit::SetList {
                    range,
                    list: made.and_then(place),
                })
                .collect();
            if rest.is_empty() {
                return Ok(outcome);
            }
            self.commit(&rest, HistoryMode::Join)?;
            return Ok(self.changed());
        }
        edits.extend(ranges.into_iter().map(|range| Edit::SetList {
            range,
            list: known.and_then(place),
        }));
        self.commit_here(&edits)
    }

    /// Increase Indent (`steps` 1) and Decrease Indent (`steps` -1): a paragraph of a list
    /// changes its level, another paragraph its start indent by half an inch, not below 0.
    fn indent(&mut self, steps: i8) -> Result<CommandOutcome, EditRefusal> {
        let mut edits = Vec::new();
        for paragraph in self.selected_paragraphs() {
            let here = EditRange::caret(EditPosition::typing(paragraph, 0));
            if let Some(place) = self.source().own_list(paragraph) {
                if steps < 0 && place.level == 0 {
                    edits.push(Edit::SetList {
                        range: here,
                        list: None,
                    });
                } else {
                    edits.push(Edit::ChangeListLevel {
                        range: here,
                        levels: steps,
                    });
                }
                continue;
            }
            let start = self
                .source()
                .selection_format(here)
                .ok()
                .and_then(|format| format.indent_start_twips)
                .unwrap_or(0);
            let moved = start.saturating_add(i32::from(steps) * INDENT_STEP).max(0);
            if moved != start {
                edits.push(Edit::SetParagraphProperties {
                    range: here,
                    properties: vec![ParagraphProperty::IndentStart(Some(moved))],
                });
            }
        }
        if edits.is_empty() {
            return Ok(CommandOutcome::NoOp);
        }
        self.commit_here(&edits)
    }

    /// Removes the tab stop at `from` of the paragraphs of the selection, and with `to` sets
    /// one of its kind there. A stop that their style sets, which shows after their own goes,
    /// is cleared in the same step of the history, as Word clears it.
    fn move_tab_stop(&mut self, from: i32, to: Option<i32>) -> Result<CommandOutcome, EditRefusal> {
        let range = self.selection_range();
        let kind = self
            .source()
            .tab_stops(range.start.paragraph)
            .iter()
            .find(|stop| stop.position_twips == from)
            .map_or(TabStopKind::Left, |stop| stop.kind);
        let mut properties = vec![ParagraphProperty::Tab(from, None)];
        if let Some(to) = to {
            properties.push(ParagraphProperty::Tab(to, Some(kind)));
        }
        self.format_paragraphs(&properties)?;
        let shown: Vec<NodeKey> = self
            .selected_paragraphs()
            .into_iter()
            .filter(|&paragraph| {
                to != Some(from)
                    && self
                        .source()
                        .tab_stops(paragraph)
                        .iter()
                        .any(|stop| stop.position_twips == from)
            })
            .collect();
        if !shown.is_empty() {
            let clears: Vec<Edit> = shown
                .into_iter()
                .map(|paragraph| Edit::SetParagraphProperties {
                    range: EditRange::caret(EditPosition::typing(paragraph, 0)),
                    properties: vec![ParagraphProperty::Tab(from, Some(TabStopKind::Clear))],
                })
                .collect();
            self.commit(&clears, HistoryMode::Join)?;
        }
        Ok(self.changed())
    }
}

/// The indents of the Indentation dialog, each in twips where it gives one: the first line
/// further in for a positive value, and hanging for a negative one.
fn indents(
    start: Option<i32>,
    end: Option<i32>,
    first_line: Option<i32>,
) -> Vec<ParagraphProperty> {
    let first_line = first_line.map(|first| {
        let width = first.unsigned_abs();
        if first < 0 {
            FirstLine::Hanging(width)
        } else {
            FirstLine::Indent(width)
        }
    });
    [
        start.map(|start| ParagraphProperty::IndentStart(Some(start))),
        end.map(|end| ParagraphProperty::IndentEnd(Some(end))),
        first_line.map(|first| ParagraphProperty::FirstLine(Some(first))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn line_spacing(preset: LineSpacingPreset) -> Vec<ParagraphProperty> {
    vec![ParagraphProperty::LineSpacing(Some(preset.to_spacing()))]
}
