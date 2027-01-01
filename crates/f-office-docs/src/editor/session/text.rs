//! The commands of the text: typing, deleting, Enter and the breaks, Tab, the selection and the
//! composition of an input method.

use f_office::transaction::{
    Affinity, BreakKind, Edit, EditPosition, EditRange, FirstLine, HistoryMode, NodeKey,
    ParagraphProperty, StoryKey, TablePart, VersionId,
};

use super::overtype::Overtyped;
use super::{Composing, EditorSession, inserted, is_empty};
use crate::editor::commands::{CommandOutcome, EditorCommand, ImeComposition, TableEdit};
use crate::editor::steps::EditStep;
use crate::editor::{EditRefusal, Selection, SourceHost, words};

/// How far `Tab` moves the first line of a paragraph, and how far a list paragraph's text
/// stands at each level, in twips: half an inch.
const TAB_INDENT: i32 = 720;

/// Whether the commands of the text run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::ReplaceRange { .. }
            | EditorCommand::DeleteBackward
            | EditorCommand::DeleteForward
            | EditorCommand::DeleteWordBackward
            | EditorCommand::DeleteWordForward
            | EditorCommand::DeleteSelection
            | EditorCommand::SplitParagraph
            | EditorCommand::InsertLineBreak
            | EditorCommand::InsertPageBreak
            | EditorCommand::InsertColumnBreak
            | EditorCommand::InsertTab
            | EditorCommand::OutdentTab
            | EditorCommand::InsertTabCharacter
            | EditorCommand::SelectAll
            | EditorCommand::SetSelection(_)
            | EditorCommand::SetSelections { .. }
            | EditorCommand::ImePreedit { .. }
            | EditorCommand::ImeCommit(_)
            | EditorCommand::ImeCancel
    )
}

/// Whether `cmd` is a command of the input method's composition, which keeps it open or ends
/// it.
pub(super) const fn composes(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::ImePreedit { .. } | EditorCommand::ImeCommit(_) | EditorCommand::ImeCancel
    )
}

impl<H: SourceHost> EditorSession<H> {
    pub(super) fn dispatch_text(
        &mut self,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            EditorCommand::ReplaceRange { range, text } => {
                // Text that the platform's text input puts at the caret, such as an input
                // method's commit without a composition, takes the formatting that the caret
                // holds, as typed text does; a replacement of any other range drops it.
                if !self.is_caret_at(range) {
                    self.pending.clear();
                }
                self.document.selection = Selection::of(range);
                self.type_text(&text, None)
            }
            EditorCommand::DeleteBackward => self.delete_backward(),
            EditorCommand::DeleteForward => self.delete_forward(),
            EditorCommand::DeleteWordBackward => self.delete_word(true),
            EditorCommand::DeleteWordForward => self.delete_word(false),
            EditorCommand::DeleteSelection => self.delete_selection(),
            EditorCommand::SplitParagraph => self.split(),
            EditorCommand::InsertLineBreak => self.insert_break(BreakKind::Line),
            EditorCommand::InsertPageBreak => self.insert_break(BreakKind::Page),
            EditorCommand::InsertColumnBreak => self.insert_break(BreakKind::Column),
            EditorCommand::InsertTab => self.tab(false),
            EditorCommand::OutdentTab => self.tab(true),
            EditorCommand::InsertTabCharacter => self.type_text("\t", None),
            EditorCommand::SelectAll => self.select_all(),
            EditorCommand::SetSelection(selection) => self.set_selection(selection),
            EditorCommand::SetSelections { main, others } => self.set_selections(main, others),
            EditorCommand::ImePreedit { text, cursor_utf8 } => self.compose(text, cursor_utf8),
            EditorCommand::ImeCommit(text) => self.end_composition(&text),
            EditorCommand::ImeCancel => self.cancel_composition(),
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Puts `text` in place of the selection, with the formatting that the caret holds for it
    /// on top of the formatting there. Typed text at the caret that the last typed text left
    /// joins that text's step of the history, while `typing` is that caret in the current
    /// version. In Overtype, text typed at a caret takes the place of the characters after it;
    /// a tab and a new line go in between them.
    pub(super) fn type_text(
        &mut self,
        text: &str,
        typing: Option<(EditPosition, VersionId)>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let range = self.selection_range();
        let collapsed = is_empty(range);
        if text.is_empty() && collapsed {
            return Ok(CommandOutcome::NoOp);
        }
        self.document.doing = EditStep::typing(text);
        let overtyped = if collapsed && !text.contains(['\t', '\n']) {
            self.overtyped(range.start)
        } else {
            Overtyped::default()
        };
        let edits = self.typed_over(range, text, &overtyped);
        let version = self.source().version();
        let joins = collapsed
            && !text.contains('\n')
            && typing.is_some_and(|(end, made)| {
                made == version
                    && end.paragraph == range.start.paragraph
                    && end.offset == range.start.offset
            });
        let mode = if joins {
            HistoryMode::Join
        } else {
            HistoryMode::New
        };
        let commit = self.commit(&edits, mode)?;
        self.caret_after(&commit);
        self.pending.clear();
        if !text.contains('\n') {
            self.typing = Some((self.document.selection.focus, self.source().version()));
        }
        Ok(self.changed())
    }

    /// Whether `range` is the caret of the selection: both empty at the same place.
    fn is_caret_at(&self, range: EditRange) -> bool {
        let caret = self.selection_range();
        is_empty(range)
            && is_empty(caret)
            && (range.start.paragraph, range.start.offset)
                == (caret.start.paragraph, caret.start.offset)
    }

    /// The edits that type `text` in place of `range` and of what it replaces of `overtyped`.
    fn typed_over(&self, range: EditRange, text: &str, overtyped: &Overtyped) -> Vec<Edit> {
        match overtyped.by(range.start.paragraph, text) {
            Some((mut edits, place)) => {
                edits.extend(self.typed(place, text).1);
                edits
            }
            None => self.typed(range, text).1,
        }
    }

    /// The edits that type `text` in place of `range`, with the formatting that text typed at
    /// the caret takes when the session holds one, and the range that they replace: at a
    /// caret, a place that takes the formatting of the text before it.
    fn typed(&self, range: EditRange, text: &str) -> (EditRange, Vec<Edit>) {
        let at = if is_empty(range) {
            EditRange::caret(EditPosition::typing(
                range.start.paragraph,
                range.start.offset,
            ))
        } else {
            range
        };
        let mut edits = vec![Edit::ReplaceText {
            range: at,
            text: text.to_owned(),
        }];
        if !self.pending.is_empty() && !text.is_empty() {
            edits.push(Edit::SetRunProperties {
                range: inserted(at),
                properties: self.pending.clone(),
            });
        }
        (at, edits)
    }

    /// Whether some text is selected.
    pub(super) fn has_selected_text(&self) -> bool {
        !self.others.is_empty() || !is_empty(self.selection_range())
    }

    /// Deletes the text of each selected range in one step of the history, and leaves the caret
    /// where the selection was; on selected table cells, the text of the cells.
    pub(super) fn delete_selection(&mut self) -> Result<CommandOutcome, EditRefusal> {
        if self.selection().cells.is_some() {
            return self.clear_cells();
        }
        if !self.has_selected_text() {
            return Ok(CommandOutcome::NoOp);
        }
        let delete = |range| Edit::ReplaceText {
            range,
            text: String::new(),
        };
        // The caret goes where the last edit ends, so the selection's own comes last.
        let main = self.selection_range();
        let mut edits: Vec<Edit> = self.others.iter().copied().map(delete).collect();
        edits.push(delete(main));
        let outcome = self.commit_to_caret(&edits)?;
        self.others.clear();
        Ok(outcome)
    }

    /// Deletes the text of each cell of a selection of whole table cells, as Word's `Delete`
    /// does there: each cell keeps one empty paragraph, and the cells stay selected. A tracked
    /// document tracks each deletion.
    fn clear_cells(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let block = self.selected_block(None)?;
        let source = self.source();
        let edits: Vec<Edit> = (block.cells.iter())
            .filter_map(|cell| source.cell_contents(*cell))
            .filter(|range| !is_empty(*range))
            .map(|range| Edit::ReplaceText {
                range,
                text: String::new(),
            })
            .collect();
        if edits.is_empty() {
            return Ok(CommandOutcome::NoOp);
        }
        self.commit_here(&edits)
    }

    /// Deletes the selection, or the character before the caret, or at the start of a
    /// paragraph what Word's `Backspace` takes there first. On selected whole rows, columns or a
    /// whole table it deletes them, as Word's `Backspace` does, and on other selected cells it
    /// deletes their text.
    fn delete_backward(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let removal = match self.selection().cells {
            Some(TablePart::Rows) => Some(TableEdit::DeleteRow),
            Some(TablePart::Columns) => Some(TableEdit::DeleteColumn),
            Some(TablePart::Table) => Some(TableEdit::DeleteTable),
            Some(_) => return self.clear_cells(),
            None => None,
        };
        if let Some(removal) = removal {
            return self.edit_table(removal);
        }
        if self.has_selected_text() {
            return self.delete_selection();
        }
        let range = self.selection_range();
        let at = range.start;
        if at.offset == 0 {
            return self.backspace_at_start(at.paragraph);
        }
        let text = self.paragraph_text(at.paragraph)?;
        let from =
            words::previous_boundary(&text, at.offset).ok_or(EditRefusal::InvalidPosition)?;
        self.delete_between(at.paragraph, from, at.offset)
    }

    /// What `Backspace` at the start of `paragraph` does, as Word does it: a paragraph of a
    /// list leaves its list and keeps the place of its text; then the first line's indent
    /// goes, then the start indent; then the paragraph joins the one before it in its
    /// container. At the start of a container it does nothing.
    fn backspace_at_start(&mut self, paragraph: NodeKey) -> Result<CommandOutcome, EditRefusal> {
        let source = self.source();
        let here = EditRange::caret(EditPosition::typing(paragraph, 0));
        let (start, first) = source.own_indents(paragraph);
        let properties = |properties| Edit::SetParagraphProperties {
            range: here,
            properties,
        };
        if let Some(place) = source.own_list(paragraph) {
            let kept = start.unwrap_or_else(|| (i32::from(place.level) + 1) * TAB_INDENT);
            return self.commit_here(&[
                Edit::SetList {
                    range: here,
                    list: None,
                },
                properties(vec![
                    ParagraphProperty::IndentStart(Some(kept)),
                    ParagraphProperty::FirstLine(None),
                ]),
            ]);
        }
        if matches!(first, Some(FirstLine::Indent(indent)) if indent > 0) {
            return self.commit_here(&[properties(vec![ParagraphProperty::FirstLine(None)])]);
        }
        if start.is_some_and(|start| start > 0) {
            return self.commit_here(&[properties(vec![ParagraphProperty::IndentStart(None)])]);
        }
        match source.paragraph_before(paragraph) {
            Some(before) => self.commit_to_caret(&[Edit::MergeParagraphs {
                first: before,
                second: paragraph,
            }]),
            None => Ok(CommandOutcome::NoOp),
        }
    }

    /// Deletes the selection, or the character after the caret, or at the end of a paragraph
    /// joins the next paragraph of its container to it.
    fn delete_forward(&mut self) -> Result<CommandOutcome, EditRefusal> {
        if self.selection().cells.is_some() || self.has_selected_text() {
            return self.delete_selection();
        }
        let range = self.selection_range();
        let at = range.end;
        let text = self.paragraph_text(at.paragraph)?;
        if let Some(to) = words::next_boundary(&text, at.offset) {
            return self.delete_between(at.paragraph, at.offset, to);
        }
        match self.source().paragraph_after(at.paragraph) {
            Some(after) => self.commit_to_caret(&[Edit::MergeParagraphs {
                first: at.paragraph,
                second: after,
            }]),
            None => Ok(CommandOutcome::NoOp),
        }
    }

    /// Deletes to the start of the word before the caret (`Ctrl+Backspace`) or of the word
    /// after it (`Ctrl+Delete`), or the selection.
    fn delete_word(&mut self, backward: bool) -> Result<CommandOutcome, EditRefusal> {
        if self.has_selected_text() {
            return self.delete_selection();
        }
        let range = self.selection_range();
        let at = range.start;
        let text = self.paragraph_text(at.paragraph)?;
        let to = if backward {
            words::previous_word_start(&text, at.offset)
        } else {
            words::next_word_start(&text, at.offset)
        };
        match (to == at.offset, backward) {
            (true, true) => self.delete_backward(),
            (true, false) => self.delete_forward(),
            (false, _) => self.delete_between(at.paragraph, to.min(at.offset), to.max(at.offset)),
        }
    }

    /// Deletes the bytes `from` to `to` of the text of `paragraph`.
    fn delete_between(
        &mut self,
        paragraph: NodeKey,
        from: usize,
        to: usize,
    ) -> Result<CommandOutcome, EditRefusal> {
        self.commit_to_caret(&[Edit::ReplaceText {
            range: EditRange::new(
                EditPosition::new(paragraph, from, Affinity::After),
                EditPosition::new(paragraph, to, Affinity::Before),
            ),
            text: String::new(),
        }])
    }

    /// Splits the paragraph at the selection (`Enter`), after deleting the selected text. The
    /// formatting that the caret holds for typed text goes with it into the new paragraph.
    fn split(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let edits = self.at_selection_end(|at| Edit::SplitParagraph { at });
        let pending = std::mem::take(&mut self.pending);
        let outcome = self.commit_to_caret(&edits);
        self.pending = pending;
        let paragraph = self.document.selection.focus.paragraph;
        if outcome.is_ok()
            && let Some(before) = self.source().paragraph_before(paragraph)
        {
            self.format_paragraph_end(before);
        }
        outcome
    }

    /// Inserts a break of `kind` in place of the selection.
    fn insert_break(&mut self, kind: BreakKind) -> Result<CommandOutcome, EditRefusal> {
        let edits = self.at_selection_end(|at| Edit::InsertBreak { at, kind });
        self.commit_to_caret(&edits)
    }

    /// The edits that delete the selected text and then make `edit` where it was.
    pub(super) fn at_selection_end(&self, edit: impl FnOnce(EditPosition) -> Edit) -> Vec<Edit> {
        let range = self.selection_range();
        let at = EditPosition::new(range.end.paragraph, range.end.offset, Affinity::After);
        let mut edits = Vec::with_capacity(2);
        if !is_empty(range) {
            edits.push(Edit::ReplaceText {
                range,
                text: String::new(),
            });
        }
        edits.push(edit(at));
        edits
    }

    /// `Tab` and `Shift+Tab`: in a table, the next or the previous cell; at the start of a
    /// paragraph of a list, a level deeper or higher; at the start of another paragraph with
    /// text, the first line half an inch further in; elsewhere a tab character.
    fn tab(&mut self, shift: bool) -> Result<CommandOutcome, EditRefusal> {
        let range = self.selection_range();
        if let Some(cell) = self
            .source()
            .cell_of(self.document.selection.focus.paragraph)
        {
            return self.tab_in_table(cell, shift);
        }
        let at = range.start;
        let at_start = is_empty(range) && at.offset == 0;
        if at_start && let Some(place) = self.source().own_list(at.paragraph) {
            if shift && place.level == 0 {
                return self.commit_here(&[Edit::SetList { range, list: None }]);
            }
            return self.commit_here(&[Edit::ChangeListLevel {
                range,
                levels: if shift { -1 } else { 1 },
            }]);
        }
        if shift {
            return Ok(CommandOutcome::NoOp);
        }
        if at_start && !self.paragraph_text(at.paragraph)?.is_empty() {
            let (_, first) = self.source().own_indents(at.paragraph);
            let signed = match first {
                Some(FirstLine::Indent(indent)) => i64::from(indent),
                Some(FirstLine::Hanging(hanging)) => -i64::from(hanging),
                _ => 0,
            } + i64::from(TAB_INDENT);
            let width = u32::try_from(signed.unsigned_abs()).unwrap_or(u32::MAX);
            let first = if signed >= 0 {
                FirstLine::Indent(width)
            } else {
                FirstLine::Hanging(width)
            };
            return self.commit_here(&[Edit::SetParagraphProperties {
                range,
                properties: vec![ParagraphProperty::FirstLine(Some(first))],
            }]);
        }
        self.type_text("\t", None)
    }

    /// Selects the contents of the next cell (`Tab`) or the previous one (`Shift+Tab`) of the
    /// table of `cell`, as Word does. `Tab` in the table's last cell adds a row below it, as
    /// its row is, and selects the new row's first cell; `Shift+Tab` in the first cell does
    /// nothing.
    fn tab_in_table(&mut self, cell: NodeKey, shift: bool) -> Result<CommandOutcome, EditRefusal> {
        let source = self.source();
        let adjacent = if shift {
            source.previous_cell(cell)
        } else {
            source.next_cell(cell)
        };
        if let Some(contents) = adjacent.and_then(|next| source.cell_contents(next)) {
            self.document.selection = Selection::of(contents);
            self.pending.clear();
            return Ok(CommandOutcome::SelectionChanged);
        }
        if shift {
            return Ok(CommandOutcome::NoOp);
        }
        self.document.doing = EditStep::Table(TableEdit::InsertRowBelow);
        self.commit(
            &[Edit::InsertRows {
                cell,
                below: true,
                count: 1,
            }],
            HistoryMode::New,
        )?;
        let source = self.source();
        if let Some(contents) = source
            .next_cell(cell)
            .and_then(|next| source.cell_contents(next))
        {
            self.document.selection = Selection::of(contents);
        }
        self.pending.clear();
        Ok(self.changed())
    }

    fn select_all(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let whole = self
            .source()
            .story_range(self.active_story())
            .ok_or(EditRefusal::InvalidPosition)?;
        self.document.selection = Selection::of(whole);
        self.pending.clear();
        Ok(CommandOutcome::SelectionChanged)
    }

    /// Takes `selection`, whose ends must be places of the text of one story of the current
    /// version.
    fn set_selection(&mut self, selection: Selection) -> Result<CommandOutcome, EditRefusal> {
        self.story_of_ends(selection.anchor, selection.focus)?;
        self.choose(selection);
        Ok(CommandOutcome::SelectionChanged)
    }

    /// Makes `selection`, whose ends stand in the text of one story, the selection.
    fn choose(&mut self, selection: Selection) {
        self.remember_body();
        self.document.selection = selection;
        self.pending.clear();
    }

    /// The story of the text from `start` to `end`, or why a selection cannot have these ends.
    fn story_of_ends(
        &self,
        start: EditPosition,
        end: EditPosition,
    ) -> Result<Option<StoryKey>, EditRefusal> {
        let source = self.source();
        let text = source.text(start.paragraph)?;
        let story = source.story_of(start.paragraph);
        let end_stands = if start.paragraph == end.paragraph {
            text.text().is_char_boundary(end.offset)
        } else {
            (source.text(end.paragraph)?.text()).is_char_boundary(end.offset)
        };
        if !(end_stands && text.text().is_char_boundary(start.offset)) {
            return Err(EditRefusal::InvalidPosition);
        }
        if start.paragraph != end.paragraph && source.story_of(end.paragraph) != story {
            return Err(EditRefusal::AcrossStories);
        }
        Ok(story)
    }

    /// Takes `main` as [`Self::set_selection`] does, and `others` besides it: ranges of the same
    /// story, no two of which, nor one and `main`, share text.
    fn set_selections(
        &mut self,
        main: Selection,
        others: Vec<EditRange>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let story = self.story_of_ends(main.anchor, main.focus)?;
        for range in &others {
            if self.story_of_ends(range.start, range.end)? != story {
                return Err(EditRefusal::AcrossStories);
            }
        }
        let (kept, selection) = (std::mem::take(&mut self.others), self.selection());
        self.choose(main);
        self.others = others;
        let ranges = self.selection_ranges();
        let apart = ranges
            .iter()
            .zip(ranges.iter().skip(1))
            .all(|(one, next)| self.source().range_between(one.end, next.start).start == one.end);
        if !apart {
            self.others = kept;
            self.document.selection = selection;
            return Err(EditRefusal::InvalidPosition);
        }
        Ok(CommandOutcome::SelectionChanged)
    }

    /// Shows the composed `text` in place of the committed text that the composition replaces,
    /// or of the selection when the composition starts, with the formatting that text typed at
    /// the caret takes: the source shows it over its committed version, with no new version and
    /// no step of the history ([`SourceHost::compose`]), and the caret stands after it.
    fn compose(
        &mut self,
        text: String,
        cursor_utf8: Option<usize>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let (replaced, selection_before, ranges_before, overtyped) =
            if let Some(composing) = &self.composing {
                (
                    composing.replaced,
                    composing.selection_before,
                    composing.ranges_before.clone(),
                    composing.overtyped.clone(),
                )
            } else {
                let replaced = self.selection_range();
                let overtyped = if is_empty(replaced) {
                    self.overtyped(replaced.start)
                } else {
                    Overtyped::default()
                };
                (
                    replaced,
                    self.document.selection,
                    self.document.ranges.clone(),
                    overtyped,
                )
            };
        if self.composing.is_none() && text.is_empty() && is_empty(replaced) {
            return Ok(CommandOutcome::NoOp);
        }
        let (_, edits) = self.typed(replaced, &text);
        let commit = self.document.compose(&edits, self.composing.is_none())?;
        self.follow_places(&commit);
        self.caret_after(&commit);
        let end = self.document.selection.focus;
        let start = EditPosition::typing(end.paragraph, end.offset.saturating_sub(text.len()));
        self.composing = Some(Composing {
            shown: ImeComposition {
                text,
                cursor_utf8,
                range: EditRange::new(start, end),
            },
            replaced,
            selection_before,
            ranges_before,
            overtyped,
        });
        Ok(self.changed())
    }

    /// Ends the composition with `text`: the source takes the composition back and puts `text`
    /// in place of the committed text that it replaced, with the formatting that text typed at
    /// the caret takes, as one step of the history whose selection before it is the selection
    /// when the composition started. In Overtype, `text` also takes the place of the characters
    /// after it. Without a composition, types `text` as one step of its own. Ending it with no text cancels it.
    pub(super) fn end_composition(&mut self, text: &str) -> Result<CommandOutcome, EditRefusal> {
        let Some(composing) = &self.composing else {
            return self.type_text(text, None);
        };
        if text.is_empty() {
            return self.cancel_composition();
        }
        let before = composing.selection_before.range(self.source());
        let edits = self.typed_over(composing.replaced, text, &composing.overtyped);
        self.document.doing = EditStep::typing(text);
        let commit = self.document.commit_composition(&edits, before)?;
        self.follow_places(&commit);
        self.caret_after(&commit);
        self.composing = None;
        self.pending.clear();
        Ok(self.changed())
    }

    /// Cancels the composition: the source takes it back, and the selection when it started
    /// comes back.
    fn cancel_composition(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let Some(composing) = &self.composing else {
            return Ok(CommandOutcome::NoOp);
        };
        let selection_before = composing.selection_before;
        let ranges_before = composing.ranges_before.clone();
        if let Some(commit) = self.document.host.end_composition().map_err(Into::into)? {
            self.follow(&commit);
        }
        self.document.ranges.restore(ranges_before);
        self.document.selection = selection_before;
        self.composing = None;
        Ok(self.changed())
    }

    /// Runs `edits` as one new transaction, with the selection mapped through it. A selection
    /// of whole table cells stays one, as the cells stay selected in Word after a change of
    /// their sizes, their borders or their text.
    pub(super) fn commit_here(&mut self, edits: &[Edit]) -> Result<CommandOutcome, EditRefusal> {
        let cells = self.document.selection.cells;
        self.commit(edits, HistoryMode::New)?;
        self.document.selection.cells = cells;
        Ok(self.changed())
    }
}
