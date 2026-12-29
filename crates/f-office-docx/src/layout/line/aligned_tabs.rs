//! Where the text after a tab to a right, center, or decimal stop starts on a device that starts
//! an aligned line on a dot.

use f_office_units::Length;

use super::Origin;
use crate::grid::{Device, EdgeSteps, Rounding};
use crate::layout::Layout;
use crate::lines::{Line, Piece, Placed, decimal_stops_before, following_width};
use crate::props::TabKind;

/// Which kind of aligned tab stop a [`TabText`] tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabAlign {
    Right,
    Center,
    Decimal,
    /// The last body tab (`Piece::Tab`) on a line with hanging East Asian punctuation
    /// (`line.hung`), which pulls back so the hanging mark ends at the line's right edge
    /// without going left of the tab's own start.
    HungEnd,
}

/// The text after a tab to a right, center, or decimal stop (or the last body tab of a
/// hanging-punctuation line), as a drawing of its line places it.
#[derive(Clone, Copy, Debug)]
pub(super) struct TabText {
    /// The index of the tab's piece in its line.
    tab: usize,
    /// The alignment kind of the stop.
    align: TabAlign,
    /// The dot where the tab itself starts (lower bound for [`TabAlign::HungEnd`] pullback).
    tab_start: Length,
    /// Whether a decimal segment has seen an ASCII digit in its prefix.
    decimal_seen_digit: bool,
    /// Whether a decimal segment has already reached its alignment boundary and locked its end.
    decimal_done: bool,
    /// The dot and the exact place of the text's first glyph or check box.
    first: Option<(Length, Length)>,
    /// The exact right edge of the text's last glyph that is not a space.
    visible_end: Option<Length>,
    /// The dot where the text's last check box ends when no non-space glyph follows it.
    box_end: Option<Length>,
    /// The dot of the first space after the text's last visible glyph or check box.
    trails: Option<Length>,
    /// The dot where the text's written end lies (or the decimal point's dot for a decimal tab).
    end: Option<Length>,
}

/// What a drawing of a line does with the text after its tabs to right, center, and decimal stops
/// (and after the last body tab of a hanging-punctuation line).
#[derive(Debug)]
pub(super) enum TabTexts {
    /// Draws the line as its exact places give it, and keeps where the text after each such
    /// tab starts and ends.
    Find {
        /// Whether tabs to right, center, and decimal stops are tracked in this pass.
        track_aligned: bool,
        /// Optional last body tab index to track as [`TabAlign::HungEnd`].
        hung_tab: Option<usize>,
        open: Option<TabText>,
        found: Vec<TabText>,
    },
    /// Puts the first piece after each tab of `starts`, by its piece's index, on the dot
    /// that it names, and carries the resulting shift across any check boxes in the segment.
    Place {
        starts: Vec<(usize, Length)>,
        /// `(tab_index, pullback)` when [`TabAlign::HungEnd`] pulled a body tab left.
        hung_pullback: Option<(usize, Length)>,
        pending: Option<Length>,
        offset: Length,
    },
}

impl Default for TabTexts {
    fn default() -> Self {
        Self::Place {
            starts: Vec::new(),
            hung_pullback: None,
            pending: None,
            offset: Length::ZERO,
        }
    }
}

/// Whether `placed` is a tab to a right, center, or decimal stop that moved the text after it.
fn aligned_tab(placed: &Placed) -> Option<TabAlign> {
    if !matches!(
        placed.piece,
        Piece::Tab(_) | Piece::LabelTab(_) | Piece::PositionTab(..)
    ) || placed.advance <= Length::ZERO
    {
        return None;
    }
    match placed.tab {
        Some(TabKind::Right) => Some(TabAlign::Right),
        Some(TabKind::Center) => Some(TabAlign::Center),
        Some(TabKind::Decimal) => Some(TabAlign::Decimal),
        _ => None,
    }
}

impl TabTexts {
    /// After the piece `placed` at `index`, which has a width and ends the text before it:
    /// opens the text after it when it is a tab to a right, center, or decimal stop (or the
    /// tracked hanging-punctuation body tab), or says where that text's first piece goes. A check
    /// box stays inside the open aligned-tab segment.
    pub(super) fn after_gap(&mut self, index: usize, placed: &Placed, tab_start: Length) {
        if matches!(placed.piece, Piece::CheckBox { .. }) {
            return;
        }
        match self {
            Self::Find {
                track_aligned,
                hung_tab,
                open,
                ..
            } => {
                let align = if *hung_tab == Some(index) {
                    Some(TabAlign::HungEnd)
                } else if *track_aligned {
                    aligned_tab(placed)
                } else {
                    None
                };
                *open = align.map(|align| TabText {
                    tab: index,
                    align,
                    tab_start,
                    decimal_seen_digit: false,
                    decimal_done: false,
                    first: None,
                    visible_end: None,
                    box_end: None,
                    trails: None,
                    end: None,
                });
            }
            Self::Place {
                starts,
                pending,
                offset,
                ..
            } => {
                *pending = starts
                    .iter()
                    .find(|(tab, _)| *tab == index)
                    .map(|&(_, dot)| dot);
                *offset = Length::ZERO;
            }
        }
    }

    /// How far [`TabAlign::HungEnd`] pulled the hanging-punctuation post-tab segment left
    /// (`Length::ZERO` when no pullback applies).
    pub(super) const fn hung_pullback(&self) -> Length {
        match self {
            Self::Place {
                hung_pullback: Some((_, pullback)),
                ..
            } => *pullback,
            Self::Place {
                hung_pullback: None,
                ..
            }
            | Self::Find { .. } => Length::ZERO,
        }
    }

    /// How far [`TabAlign::HungEnd`] shortened the tab at `index` (`Length::ZERO` for any other
    /// tab or when no pullback applies).
    pub(super) const fn hung_pullback_for(&self, index: usize) -> Length {
        match self {
            Self::Place {
                hung_pullback: Some((tab, pullback)),
                ..
            } if *tab == index => *pullback,
            Self::Place { .. } | Self::Find { .. } => Length::ZERO,
        }
    }

    /// The dot that the first piece after the tab of the line's piece `tab` goes to, when
    /// [`Self::Place`] places the text after it.
    pub(super) fn start_of(&self, tab: usize) -> Option<Length> {
        match self {
            Self::Place { starts, .. } => starts
                .iter()
                .find(|&&(index, _)| index == tab)
                .map(|&(_, dot)| dot),
            Self::Find { .. } => None,
        }
    }

    /// The dot that the next glyph at exact place `x` goes to, when it is the first piece after
    /// a tab whose text [`Self::Place`] places, recording the resulting shift for any check box
    /// later in the same segment.
    pub(super) fn take_start(&mut self, x: Length) -> Option<Length> {
        match self {
            Self::Place {
                pending, offset, ..
            } => {
                let dot = pending.take()?;
                *offset = dot - x;
                Some(dot)
            }
            Self::Find { .. } => None,
        }
    }

    /// The active shift (`start_dot - first_x`) of the current aligned-tab segment, to restore
    /// after a check box gap.
    pub(super) const fn offset(&self) -> Length {
        match self {
            Self::Place { offset, .. } => *offset,
            Self::Find { .. } => Length::ZERO,
        }
    }

    /// Records a check box at exact place `x` of `width` inside an open aligned-tab segment (in
    /// [`Self::Find`]), or shifts it to the segment's dot-aligned place (in [`Self::Place`]).
    pub(super) fn check_box(
        &mut self,
        device: &Device,
        edge: &EdgeSteps,
        x: Length,
        width: Length,
    ) -> Length {
        match self {
            Self::Find {
                open: Some(text), ..
            } => {
                if !text.decimal_done {
                    let at = edge.end(device, x).unwrap_or_else(|| device.snap(x));
                    text.first.get_or_insert((at, x));
                    text.visible_end = None;
                    text.box_end = Some(at + device.snap(width));
                    text.trails = None;
                }
                x
            }
            Self::Find { open: None, .. } => x,
            Self::Place {
                pending, offset, ..
            } => {
                if let Some(dot) = pending.take() {
                    *offset = dot - x;
                }
                edge.end(device, x).unwrap_or(x + *offset)
            }
        }
    }

    /// Keeps the glyph at the dot `at`, whose exact place and advance are `x` and `advance`,
    /// in the open text, where `space` says that it is a trailing space character
    /// (`U+0020`, `U+2002`, `U+2003`, `U+2005`, or `U+3000`) that the width a stop takes leaves
    /// out at the text's end ([`following_width`]), and `ch` is the glyph's character for decimal
    /// boundary scanning ([`decimal_stops_before`]).
    pub(super) fn glyph(
        &mut self,
        at: Length,
        (x, advance): (Length, Length),
        space: bool,
        ch: char,
    ) {
        let Self::Find {
            open: Some(text), ..
        } = self
        else {
            return;
        };
        if text.decimal_done {
            return;
        }
        if text.align == TabAlign::Decimal && decimal_stops_before(ch, &mut text.decimal_seen_digit)
        {
            text.decimal_done = true;
            if text.first.is_none() {
                text.first = Some((at, x));
                text.end = Some(at);
            } else {
                text.end = text.trails.or(text.box_end).or(Some(at));
            }
            return;
        }
        text.first.get_or_insert((at, x));
        if !space {
            text.visible_end = Some(x + advance);
            text.box_end = None;
            text.trails = None;
        } else if (text.visible_end.is_some() || text.box_end.is_some()) && text.trails.is_none() {
            text.trails = Some(at);
        }
    }

    /// Ends the open text at a tab or break, keeps it open across glyphs, check boxes, and
    /// zero-width marks, and drops dot-based re-alignment for a segment containing inline
    /// objects, rules, or math shifts whose width does not come from glyph steps alone (except
    /// after a decimal segment has already reached its `.`).
    pub(super) fn at_piece(&mut self, piece: &Piece, device: &Device, edge: &EdgeSteps) {
        match piece {
            Piece::Glyph(_)
            | Piece::CheckBox { .. }
            | Piece::Note(_, _)
            | Piece::Endnote(_)
            | Piece::NoteMarkEnd(_)
            | Piece::EndnoteMarkEnd(_)
            | Piece::DropDownEnd(_)
            | Piece::ScriptPart(_)
            | Piece::Comment(_)
            | Piece::Anchor(_)
            | Piece::DisplayLine(_)
            | Piece::MathStrut(_) => {}
            Piece::Tab(_)
            | Piece::LabelTab(_)
            | Piece::PositionTab(..)
            | Piece::LineBreak(_)
            | Piece::PageBreak
            | Piece::ColumnBreak
            | Piece::Strut(_)
            | Piece::Bidi(_)
            | Piece::Clear => {
                self.close(device, edge);
                if let Self::Place { offset, .. } = self {
                    *offset = Length::ZERO;
                }
            }
            Piece::BorderPad(_)
            | Piece::Shift(_)
            | Piece::Advance(_)
            | Piece::Object { .. }
            | Piece::Rule { .. }
            | Piece::Bar { .. }
            | Piece::Vinculum { .. }
            | Piece::Diagonal { .. } => {
                if let Self::Find { open, .. } = self {
                    if open.is_some_and(|text| text.decimal_done) {
                        self.close(device, edge);
                    } else {
                        *open = None;
                    }
                }
                if let Self::Place { offset, .. } = self {
                    *offset = Length::ZERO;
                }
            }
        }
    }

    /// Ends the open text at a piece that ends its width or at the line's end, where `edge`
    /// holds the steps of its glyphs: its written end is the locked decimal dot, the place of its
    /// first trailing space, its last check box's end dot, or the dot that the steps give its
    /// exact end.
    pub(super) fn close(&mut self, device: &Device, edge: &EdgeSteps) {
        let Self::Find { open, found, .. } = self else {
            return;
        };
        let Some(mut text) = open.take() else {
            return;
        };
        if text.end.is_none() {
            text.end = text
                .trails
                .or(text.box_end)
                .or_else(|| edge.end(device, text.visible_end?));
        }
        found.push(text);
    }

    /// Turns the texts that a drawing found on `line`, drawn from `origin`, into placement rules:
    /// a text after a right or decimal stop ends (or puts its `.`) on the stop's dot, a text after
    /// a center stop starts half of its width in dots, rounded down, left of it, and the last body
    /// tab on a hanging-punctuation line pulls back so the hanging mark (less its compressed
    /// trailing blank `hung_blank`) ends on the line's right edge without going left of the tab's
    /// start.
    fn place(self, device: &Device, line: &Line, origin: &Origin, hung_blank: Length) -> Self {
        let Self::Find { found, .. } = self else {
            return Self::default();
        };
        let mut hung_pullback = None;
        let starts = found
            .into_iter()
            .filter_map(|text| {
                let (first_dot, first_x) = text.first?;
                let end = text.end? - first_dot;
                if text.align == TabAlign::HungEnd {
                    let right = origin.room_right - origin.grid_shift;
                    let end_dot = origin.edge + device.snap(device.line_start(right - origin.edge));
                    let effective_end = (end - hung_blank).max(Length::ZERO);
                    let target = (end_dot - effective_end).min(first_dot).max(text.tab_start);
                    if target < first_dot {
                        hung_pullback = Some((text.tab, first_dot - target));
                        return Some((text.tab, target));
                    }
                    return None;
                }
                let tab = line.placed.get(text.tab)?;
                let after: Vec<Piece> = line
                    .placed
                    .get(text.tab + 1..)?
                    .iter()
                    .map(|placed| placed.piece)
                    .collect();
                let decimal = (text.align == TabAlign::Decimal).then_some('.');
                let width = following_width(&after, decimal);
                let part = match text.align {
                    TabAlign::Center => width.div_toward_zero(2),
                    TabAlign::Right | TabAlign::Decimal => width,
                    TabAlign::HungEnd => unreachable!(),
                };
                let distance = tab.x + tab.advance + part;
                let stop = device.snap(
                    first_x + part + device.stop_halves((origin.start, origin.own), distance),
                );
                let back = match text.align {
                    TabAlign::Center => device.dots(device.count(end, Rounding::Down) / 2),
                    TabAlign::Right | TabAlign::Decimal => end,
                    TabAlign::HungEnd => unreachable!(),
                };
                Some((text.tab, stop - back))
            })
            .collect();
        Self::Place {
            starts,
            hung_pullback,
            pending: None,
            offset: Length::ZERO,
        }
    }
}

/// Returns the index of the last body tab (`Piece::Tab`) before the hanging punctuation mark on a
/// hanging-punctuation line (`line.hung`), when that tab is a left tab with positive advance and
/// no inline drawing sits in its post-tab segment. List-label tabs (`Piece::LabelTab`) do not pull
/// back.
fn hung_pullback_tab(line: &Line) -> Option<usize> {
    if !line.hung {
        return None;
    }
    let last = line.last_visible()?;
    let tab_index = line.placed.get(..last)?.iter().rposition(|placed| {
        matches!(
            placed.piece,
            Piece::Tab(_) | Piece::LabelTab(_) | Piece::PositionTab(..)
        )
    })?;
    let tab = line.placed.get(tab_index)?;
    if !matches!(tab.piece, Piece::Tab(_))
        || tab.advance <= Length::ZERO
        || aligned_tab(tab).is_some()
    {
        return None;
    }
    if line.placed.get(tab_index + 1..=last)?.iter().any(|p| {
        matches!(
            p.piece,
            Piece::Object {
                drawing: Some(_),
                ..
            }
        )
    }) {
        return None;
    }
    Some(tab_index)
}

impl Layout<'_> {
    /// How a drawing of `line` from `origin` places the text after its tabs to right and center
    /// stops, and after the last body tab of a hanging-punctuation line. On a target that starts
    /// an aligned line on a dot, Word places such a text as it places an aligned line: from a
    /// dot, and then whole dots right, so that its written end lies on the stop's dot after a
    /// right stop, its start half of its written width, rounded down, left of the stop's dot
    /// after a center stop, and a hanging-punctuation post-tab segment ends on the line's right
    /// edge (clamped at the tab's start).
    pub(super) fn tab_texts(
        &mut self,
        line: &Line,
        order: super::draw::VisualOrder<'_>,
        origin: &Origin,
    ) -> TabTexts {
        if !self.device.aligns_on_dots() || origin.right_to_left.is_some() {
            return TabTexts::default();
        }
        let boxed = line.placed.iter().any(|placed| {
            matches!(
                placed.piece,
                Piece::Object {
                    drawing: Some(_),
                    ..
                }
            )
        });
        let track_aligned = !boxed
            && line
                .placed
                .iter()
                .any(|placed| aligned_tab(placed).is_some());
        let hung_tab = hung_pullback_tab(line);
        if !track_aligned && hung_tab.is_none() {
            return TabTexts::default();
        }
        let drawn = self.dry_draw_mark();
        let find = TabTexts::Find {
            track_aligned,
            hung_tab,
            open: None,
            found: Vec::new(),
        };
        let (_, _, found) = self.emit_with(line, order, origin, find);
        self.take_back_dry_draw(drawn);
        let hung_blank = if hung_tab.is_some() && self.compresses_punctuation() {
            self.device
                .snap(super::end_mark_blank(line, self.mark_sides()))
        } else {
            Length::ZERO
        };
        found.place(&self.device, line, origin, hung_blank)
    }
}
