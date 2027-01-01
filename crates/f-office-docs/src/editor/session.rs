//! The editor session (**Editor session**): the selection, the formatting that the next typed
//! text takes, the composition of an input method, Format Painter, Find and Replace and the
//! state of the view, around the one editable source of the document that its host owns. Each
//! command that changes the document is one transaction of the source, and undo and redo are
//! the source's own history.
//!
//! It takes no lock, so that it runs on `wasm32` as it runs natively.

mod autoformat;
mod clipboard;
mod find;
mod format;
mod headings;
mod insert;
mod objects;
mod overtype;
mod review;
mod story;
mod tables;
mod text;

pub(super) use format::{font_family, font_size};

use std::fmt;
use std::sync::Arc;

use f_office::transaction::{
    Affinity, BlockChange, ChangeSet, Commit, Edit, EditPosition, EditRange, FindQuery,
    HistoryMode, NodeKey, RunProperty, SelectionFormat, SourceDocument, VersionId, WordCount,
};
use f_office::{BlankError, WriteError};

use super::commands::{
    CommandOutcome, EditingAccess, EditingMode, EditorCommand, EditorViewState, ImeComposition,
    UiDialog,
};
use super::document::DocumentEditor;
use super::ranges::{TrackedRanges, is_empty};
use super::steps::EditStep;
use super::{EditRefusal, Selection, SourceHost};

/// Whether `changes` changed the content of its story: its text, or the elements that it added
/// or removed, not only the look or the properties of the elements that stay.
fn changes_content(changes: &ChangeSet) -> bool {
    !changes.text.is_empty()
        || changes
            .blocks
            .iter()
            .any(|change| !matches!(change, BlockChange::Changed { .. }))
}

/// Why an editor session could not open a document.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenError {
    /// The blank document could not be made.
    Blank(BlankError),
    /// The document could not be read.
    Read(f_office::Error),
    /// The document's body holds no paragraph where the caret can stand.
    NoBody,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blank(error) => write!(f, "the blank document could not be made: {error}"),
            Self::Read(error) => write!(f, "the document could not be read: {error}"),
            Self::NoBody => f.write_str("the document's body holds no paragraph"),
        }
    }
}

impl std::error::Error for OpenError {}

/// What Find and Replace holds while its bar is open: the query, the ranges of its matches in
/// the current version, in reading order, and the match that the selection holds.
#[derive(Clone, Debug, Default)]
struct Find {
    query: Option<FindQuery>,
    matches: Vec<EditRange>,
    current: Option<usize>,
}

/// The formatting that Format Painter copied: the place whose formatting it copies, kept in
/// step with each transaction, and the formatting that text typed there would have taken on
/// top of it.
#[derive(Clone, Debug)]
struct Painter {
    from: EditPosition,
    pending: Vec<RunProperty>,
}

/// What the session holds while an input method composes: the composition that the source
/// shows over its committed version, the committed text that it replaces, and the selection
/// when it started.
#[derive(Clone, Debug)]
struct Composing {
    /// The composition, with its range in the version that shows it.
    shown: ImeComposition,
    /// The range of the committed version that the composition replaces.
    replaced: EditRange,
    /// The selection when the composition started: its cancel gives it back, and its commit's
    /// step of the history keeps it as the selection before the step.
    selection_before: Selection,
    /// The tracked ranges when the composition started, which its cancel gives back.
    ranges_before: TrackedRanges,
    /// What of the committed version the text that commits it replaces in Overtype.
    overtyped: overtype::Overtyped,
}

/// An editor session on the document whose source `H` owns.
#[derive(Debug)]
pub struct EditorSession<H = SourceDocument> {
    /// The document without its view: the source, the selection and the tracked ranges.
    document: DocumentEditor<H>,
    /// What is selected besides the document's selection, in the order of the text (**Selected
    /// ranges**).
    others: Vec<EditRange>,
    /// The formatting that the next text typed at the caret takes on top of the formatting
    /// there: what the formatting commands set while the selection was a caret.
    pending: Vec<RunProperty>,
    painter: Option<Painter>,
    composing: Option<Composing>,
    /// The caret after the last typed text and the version that its transaction made, which the
    /// next typed text there joins in one step of the history.
    typing: Option<(EditPosition, VersionId)>,
    find: Find,
    /// The caret's last place in the body, to which it goes back from a header, a footer or a
    /// text box.
    body_place: Option<EditPosition>,
    view_state: EditorViewState,
    last_refusal: Option<EditRefusal>,
    /// Whether the last command scrolls the view to the selection's focus
    /// ([`Self::focus_scroll`]).
    focus_scroll: bool,
    /// Whether a transaction of the command that runs changed the content of the document.
    content_changed: bool,
    /// The fonts chosen for text while the host had no face for them, which go to the text's
    /// East Asian characters too once a face arrives that is East Asian
    /// ([`Self::give_waiting_fonts`]).
    waiting_fonts: Vec<format::WaitingFont>,
    /// What the person may do with the document.
    editing_access: EditingAccess,
    /// The text that was just pasted, whose format the person may still change.
    pasted: Option<objects::Pasted>,
}

impl EditorSession<SourceDocument> {
    /// A session on the source of the DOCX file `bytes`, which is its own host.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Read`] when the file cannot be read, and [`OpenError::NoBody`] when
    /// its body holds no paragraph.
    pub fn from_docx_bytes(bytes: &[u8]) -> Result<Self, OpenError> {
        DocumentEditor::from_docx_bytes(bytes).map(Self::of)
    }

    /// A session on a new blank document.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Blank`] when the blank document cannot be made, and the errors of
    /// [`Self::from_docx_bytes`].
    pub fn blank() -> Result<Self, OpenError> {
        DocumentEditor::blank().map(Self::of)
    }
}

impl<H: SourceHost> EditorSession<H> {
    /// A session on the source that `host` owns, read from the package `original`, with the
    /// caret at the start of its body.
    ///
    /// # Errors
    ///
    /// Returns [`EditRefusal::InvalidPosition`] when the body holds no paragraph.
    pub fn new(host: H, original: impl Into<Arc<[u8]>>) -> Result<Self, EditRefusal> {
        DocumentEditor::new(host, original).map(Self::of)
    }

    /// A session around `document`, with the selection that it has.
    fn of(document: DocumentEditor<H>) -> Self {
        Self {
            document,
            others: Vec::new(),
            pending: Vec::new(),
            painter: None,
            composing: None,
            typing: None,
            find: Find::default(),
            body_place: None,
            view_state: EditorViewState::default(),
            last_refusal: None,
            focus_scroll: false,
            content_changed: false,
            waiting_fonts: Vec::new(),
            editing_access: EditingAccess::default(),
            pasted: None,
        }
    }

    /// The document without its view: its source, its selection and the ranges that a program
    /// holds.
    #[must_use]
    pub const fn document(&self) -> &DocumentEditor<H> {
        &self.document
    }

    /// Runs `edits` on the document as one step of the history ([`DocumentEditor::transaction`]),
    /// as a macro or a tool edits the document that a person has open, and moves what the
    /// session holds with it. An open composition is committed first.
    ///
    /// # Errors
    ///
    /// Returns [`EditRefusal::NotAllowed`] in Viewing, and the refusal of the composition.
    pub fn edit_document<R>(
        &mut self,
        edits: impl FnOnce(&mut DocumentEditor<H>) -> R,
    ) -> Result<R, EditRefusal> {
        if self.view_state.editing_mode == EditingMode::Viewing {
            return Err(EditRefusal::NotAllowed);
        }
        self.content_changed = false;
        if let Some(composing) = &self.composing {
            let text = composing.shown.text.clone();
            self.end_composition(&text)?;
        }
        let before = self.document.selection;
        self.document.doing = EditStep::Program;
        let (result, commit) = self.document.grouped(edits);
        self.typing = None;
        if let Some(commit) = &commit {
            self.follow_places(commit);
        }
        if commit.is_some() || self.document.selection != before {
            self.pending.clear();
        }
        self.focus_scroll = self.content_changed || self.document.selection != before;
        Ok(result)
    }

    /// Opens the document read-only, or for writing ([`DocumentEditor::set_read_only`]).
    pub const fn set_read_only(&mut self, read_only: bool) {
        self.document.set_read_only(read_only);
    }

    /// The owner of the source.
    #[must_use]
    pub const fn host(&self) -> &H {
        &self.document.host
    }

    /// The owner of the source, for what it does besides the session's transactions, such as
    /// laying out pages. A transaction made through it moves no place of the session.
    pub const fn host_mut(&mut self) -> &mut H {
        &mut self.document.host
    }

    /// The current version of the source.
    #[must_use]
    pub fn source(&self) -> &SourceDocument {
        self.document.host.source()
    }

    /// The session's revision, which rises with each transaction, undo and redo.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.document.revision
    }

    /// The caret or the selection.
    #[must_use]
    pub const fn selection(&self) -> Selection {
        self.document.selection
    }

    /// The text of the selection, in the order of the text.
    #[must_use]
    pub fn selection_range(&self) -> EditRange {
        self.document.selection.range(self.source())
    }

    /// What is selected besides [`Self::selection`], in the order of the text.
    #[must_use]
    pub fn other_ranges(&self) -> &[EditRange] {
        &self.others
    }

    /// All that is selected, in the order of the text: the range of [`Self::selection`] and
    /// those of [`Self::other_ranges`].
    #[must_use]
    pub fn selection_ranges(&self) -> Vec<EditRange> {
        let main = self.selection_range();
        if self.others.is_empty() {
            return vec![main];
        }
        let mut ranges = self.others.clone();
        if !is_empty(main) {
            let after = ranges.iter().position(|range| {
                self.source().range_between(main.start, range.start).start == main.start
            });
            ranges.insert(after.unwrap_or(ranges.len()), main);
        }
        ranges
    }

    /// The composition of the input method, while one is open.
    #[must_use]
    pub const fn ime_composition(&self) -> Option<&ImeComposition> {
        match &self.composing {
            Some(composing) => Some(&composing.shown),
            None => None,
        }
    }

    /// The state of the view: rulers, marks, chrome, zoom, theme, unit and the open dialog.
    #[must_use]
    pub const fn view_state(&self) -> &EditorViewState {
        &self.view_state
    }

    /// Whether the view scrolls to the selection's focus after the last command, and lays out
    /// the paragraphs that wait through it first (**focus scroll**): the command moved the
    /// selection, other than Select All, or changed the content of the document, its text or the
    /// paragraphs and tables that it added or removed, also when the selection stayed. Select
    /// All, a command of the view, a command that only changed the look or the properties of
    /// what stays, and the undo or redo of such a command keep the view where it stands, so
    /// that a change of the look of the whole document lays out no page past the viewport.
    #[must_use]
    pub const fn focus_scroll(&self) -> bool {
        self.focus_scroll
    }

    /// How the session takes the person's edits.
    #[must_use]
    pub const fn editing_mode(&self) -> EditingMode {
        self.view_state.editing_mode
    }

    /// What the person may do with the document.
    #[must_use]
    pub const fn editing_access(&self) -> EditingAccess {
        self.editing_access
    }

    /// Sets what the person may do with the document, as their role in the room changes. A new
    /// access starts the person in the first editing mode that it allows, as an open of the
    /// document with the new role would, and the same access again keeps the mode that the
    /// person chose.
    pub fn set_editing_access(&mut self, access: EditingAccess) {
        if access == self.editing_access {
            return;
        }
        self.editing_access = access;
        self.document
            .host
            .set_commenting(access == EditingAccess::Comment);
        self.switch_mode(access.first_mode());
    }

    /// Sets the person's name, which their suggestions and comments record.
    pub fn set_revision_author(&mut self, author: Option<String>) {
        self.document.host.set_revision_author(author);
    }

    /// Why the last refused command changed nothing, for the editor's notice.
    #[must_use]
    pub const fn last_refusal(&self) -> Option<&EditRefusal> {
        self.last_refusal.as_ref()
    }

    /// Forgets the last refusal, as the notice of it closes.
    pub fn clear_last_refusal(&mut self) {
        self.last_refusal = None;
    }

    /// Whether a transaction is left to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.document.host.can_undo()
    }

    /// Whether an undone transaction is left to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.document.host.can_redo()
    }

    /// What the person did in each of the last `most` steps that an undo can take back, the last
    /// first, for the list of the Undo button.
    #[must_use]
    pub fn undo_list(&self, most: usize) -> Vec<EditStep> {
        let place = self.document.host.history_place();
        self.document.steps.done(place, most)
    }

    /// What the person did in each of the next `most` steps that a redo can make again, the
    /// next first, for the list of the Redo button.
    #[must_use]
    pub fn redo_list(&self, most: usize) -> Vec<EditStep> {
        let place = self.document.host.history_place();
        self.document.steps.undone(place, most)
    }

    /// Whether Format Painter holds formatting for [`EditorCommand::PasteFormatting`].
    #[must_use]
    pub const fn has_copied_formatting(&self) -> bool {
        self.painter.is_some()
    }

    /// Whether Format Painter waits to paint the next selection.
    #[must_use]
    pub const fn is_paint_format_active(&self) -> bool {
        self.view_state.paint_format.is_active()
    }

    /// The matches of Find in the current version, in reading order.
    #[must_use]
    pub fn find_matches(&self) -> &[EditRange] {
        &self.find.matches
    }

    /// The index in [`Self::find_matches`] of the match that the selection holds.
    #[must_use]
    pub const fn current_match_index(&self) -> Option<usize> {
        self.find.current
    }

    /// Ends the step of the history that typed text joins, so that the next typed text starts
    /// a new one.
    pub fn break_undo_coalescing(&mut self) {
        self.typing = None;
    }

    /// Gives a font chosen for text while the host had no face for it to the text's East Asian
    /// characters too, as Word gives an East Asian font, once the host has a face for it that is
    /// East Asian: to the text that took it while that text still asks for it, also to text
    /// typed since at a caret where it was chosen, and to the next typed text at such a caret.
    /// The font joins the choice's step of the history when no command came after the choice.
    /// A host calls it when faces arrive; an open composition holds it until the next call.
    /// Returns whether the document changed.
    ///
    /// # Errors
    ///
    /// Returns the refusal of the source, when it takes no font for the text.
    pub fn give_waiting_fonts(&mut self) -> Result<bool, EditRefusal> {
        if self.waiting_fonts.is_empty() || self.composing.is_some() {
            return Ok(false);
        }
        self.give_waiting_east_asian_fonts()
    }

    /// The formatting at the caret or of the selection, with the formatting that the next typed
    /// text takes at a caret on top of it; the defaults for a selection that the source does not
    /// read.
    #[must_use]
    pub fn selection_format(&self) -> SelectionFormat {
        let mut shown = self
            .source()
            .format_of_ranges(&self.selection_ranges())
            .unwrap_or_default();
        format::overlay(&mut shown, &self.pending);
        shown
    }

    /// The counts of the words and characters of the selected ranges, or of the whole body at a
    /// caret, which reads the text of every paragraph of the body. Selected table cells count
    /// the text of those cells only, as Word counts them, and not the cells between them in
    /// reading order that lie outside the selected block.
    #[must_use]
    pub fn word_count(&self) -> WordCount {
        let source = self.source();
        let block = (self.document.selection.cells).and_then(|_| self.selected_cell_block());
        let ranges: Vec<EditRange> = match block {
            Some(block) => (block.cells.iter())
                .filter_map(|cell| source.cell_contents(*cell))
                .collect(),
            None => self.selection_ranges(),
        };
        let mut counts = WordCount::default();
        for range in ranges {
            let more = source.word_count(Some(range));
            counts.pages = more.pages;
            counts.words += more.words;
            counts.chars_no_spaces += more.chars_no_spaces;
            counts.chars_with_spaces += more.chars_with_spaces;
            counts.paragraphs += more.paragraphs;
            counts.lines += more.lines;
        }
        counts
    }

    /// The text that the Insert Link popover shows first: the selected text, or the word at
    /// the caret, or nothing.
    #[must_use]
    pub fn link_text(&self) -> String {
        if !self.document.selection.is_collapsed() {
            return self
                .source()
                .plain_text(Some(self.selection_range()))
                .replace('\n', " ");
        }
        let caret = self.document.selection.focus;
        let Ok(text) = self.paragraph_text(caret.paragraph) else {
            return String::new();
        };
        let (left, right) = super::words::word_sides(&text, caret.offset);
        if !left && !right {
            return String::new();
        }
        let word = super::words::word_at(&text, caret.offset);
        text.get(word).unwrap_or_default().to_owned()
    }

    /// The DOCX file of the current version: the package that the session opened, with the
    /// main part and the parts that the transactions changed or added.
    ///
    /// # Errors
    ///
    /// Returns the package writer's error when the package cannot be written.
    pub fn to_docx_bytes(&self) -> Result<Vec<u8>, WriteError> {
        self.document.to_docx_bytes()
    }

    /// Inserts a table of `rows` by `cols` at the selection, with the caret in its first cell.
    ///
    /// # Errors
    ///
    /// Returns the refusal of [`EditorCommand::InsertTable`].
    pub fn insert_table(&mut self, rows: usize, cols: usize) -> Result<(), EditRefusal> {
        self.dispatch(EditorCommand::InsertTable { rows, cols })
            .map(|_| ())
    }

    /// Inserts the picture of the PNG, JPEG, GIF, WebP or SVG file `bytes` at the selection.
    ///
    /// # Errors
    ///
    /// Returns the refusal of [`EditorCommand::InsertImage`].
    pub fn insert_image(
        &mut self,
        bytes: Vec<u8>,
        filename: Option<String>,
    ) -> Result<(), EditRefusal> {
        self.dispatch(EditorCommand::InsertImage { bytes, filename })
            .map(|_| ())
    }

    /// Runs `cmd` when the session's revision is `expected_revision`.
    ///
    /// # Errors
    ///
    /// Returns [`EditRefusal::RevisionMismatch`] for another revision, and the refusal of
    /// `cmd`.
    pub fn dispatch_with_revision(
        &mut self,
        expected_revision: u64,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        if self.document.revision != expected_revision {
            let refusal = EditRefusal::RevisionMismatch {
                expected: expected_revision,
                actual: self.document.revision,
            };
            self.last_refusal = Some(refusal.clone());
            return Err(refusal);
        }
        self.dispatch(cmd)
    }

    /// Runs `cmd`. A command that changes the document is one transaction of the source, and
    /// a refused one changes nothing.
    ///
    /// # Errors
    ///
    /// Returns why the command changed nothing.
    pub fn dispatch(&mut self, cmd: EditorCommand) -> Result<CommandOutcome, EditRefusal> {
        let before = self.document.selection;
        let select_all = matches!(cmd, EditorCommand::SelectAll);
        self.content_changed = false;
        let result = self.dispatch_inner(cmd);
        let result = if result.is_ok() && !select_all {
            self.show_selection().and(result)
        } else {
            result
        };
        self.focus_scroll = result.is_ok()
            && (self.content_changed || (self.document.selection != before && !select_all));
        if let Err(refusal) = &result
            && !matches!(
                refusal,
                EditRefusal::NothingToUndo | EditRefusal::NothingToRedo
            )
        {
            self.last_refusal = Some(refusal.clone());
        }
        result
    }

    /// Runs `cmd`. A command that reads or changes the document or the selection, other than
    /// the composition's own, first commits an open composition, as an input method does when
    /// the user clicks or types elsewhere; a command of the view keeps it.
    fn dispatch_inner(&mut self, cmd: EditorCommand) -> Result<CommandOutcome, EditRefusal> {
        if matches!(cmd, EditorCommand::ToggleOvertype) {
            return self.toggle_overtype();
        }
        let cmd = self.key_in_table(cmd);
        if leaves_to_view(&cmd) {
            if story::draws(&cmd) {
                self.check_allowed(&cmd)?;
            }
            return Ok(self.dispatch_view(&cmd));
        }
        self.check_allowed(&cmd)?;
        let typing = self.typing.take();
        self.leave_composition(&cmd)?;
        self.document.doing = EditStep::of(&cmd);
        if !(format::handles(&cmd) || takes_every_range(&cmd)) {
            self.others.clear();
        }
        match cmd {
            EditorCommand::Undo => self.undo(),
            EditorCommand::Redo => self.redo(),
            EditorCommand::UndoSteps(count) => self.undo_steps(count),
            EditorCommand::RedoSteps(count) => self.redo_steps(count),
            EditorCommand::SaveNow => self.request_save(),
            EditorCommand::InsertText(text) => {
                let outcome = self.type_text(&text, typing)?;
                self.format_typed(&text);
                Ok(outcome)
            }
            cmd if clipboard::handles(&cmd) => self.dispatch_clipboard(cmd),
            cmd if headings::handles(&cmd) => self.dispatch_headings(&cmd),
            cmd => self.dispatch_kind(cmd),
        }
    }

    /// Runs `cmd` in the part of the session that has the commands of its kind.
    fn dispatch_kind(&mut self, cmd: EditorCommand) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            cmd if objects::handles(&cmd) => self.dispatch_object(cmd),
            cmd if find::handles(&cmd) => self.dispatch_find(cmd),
            cmd if text::handles(&cmd) => self.dispatch_text(cmd),
            cmd if format::handles(&cmd) => self.dispatch_format(cmd),
            cmd if review::handles(&cmd) => self.dispatch_review(cmd),
            cmd if story::handles(&cmd) => self.dispatch_story(&cmd),
            cmd => self.dispatch_insert(cmd),
        }
    }

    /// Commits an open composition before `cmd`, unless `cmd` is one of the composition's own.
    fn leave_composition(&mut self, cmd: &EditorCommand) -> Result<(), EditRefusal> {
        if !text::composes(cmd)
            && let Some(composing) = &self.composing
        {
            let text = composing.shown.text.clone();
            self.end_composition(&text)?;
        }
        Ok(())
    }

    /// Refuses `cmd` where the viewing mode allows no change, and where Word turns it off in the
    /// active story.
    fn check_allowed(&self, cmd: &EditorCommand) -> Result<(), EditRefusal> {
        if self.view_state.editing_mode == EditingMode::Viewing && !reads_only(cmd) {
            return Err(EditRefusal::NotAllowed);
        }
        if self.editing_access == EditingAccess::Comment && story::draws(cmd) {
            return Err(EditRefusal::NotAllowed);
        }
        if self.is_turned_off(cmd) {
            return Err(EditRefusal::NotInStory);
        }
        Ok(())
    }

    /// Asks the host to save, unless the document is open read-only.
    const fn request_save(&self) -> Result<CommandOutcome, EditRefusal> {
        if self.document.is_read_only() {
            return Err(EditRefusal::ReadOnly);
        }
        Ok(CommandOutcome::SaveRequested)
    }

    fn dispatch_view(&mut self, cmd: &EditorCommand) -> CommandOutcome {
        let view = &mut self.view_state;
        match *cmd {
            EditorCommand::ToggleRuler => view.show_ruler = !view.show_ruler,
            EditorCommand::ToggleFormattingMarks => {
                view.show_formatting_marks = !view.show_formatting_marks;
            }
            EditorCommand::ToggleWhiteSpace => view.hide_white_space = !view.hide_white_space,
            EditorCommand::ToggleCompactChrome => view.compact_chrome = !view.compact_chrome,
            EditorCommand::ToggleWordCountPill => {
                view.show_word_count_pill = !view.show_word_count_pill;
            }
            EditorCommand::SetReviewPanel(mode) => view.review_panel = mode,
            EditorCommand::SetZoom(zoom) => view.zoom = zoom,
            EditorCommand::SetTheme(theme) => view.theme = theme,
            EditorCommand::SetMeasurementUnit(unit) => view.unit = unit,
            EditorCommand::FocusTitle => view.active_dialog = Some(UiDialog::FocusTitle),
            EditorCommand::OpenPageSetup => view.active_dialog = Some(UiDialog::PageSetup),
            EditorCommand::OpenFind => view.active_dialog = Some(UiDialog::Find),
            EditorCommand::OpenReplace => view.active_dialog = Some(UiDialog::FindAndReplace),
            EditorCommand::OpenLinkPopover => view.active_dialog = Some(UiDialog::LinkPopover),
            EditorCommand::OpenInsertTable => view.active_dialog = Some(UiDialog::InsertTable),
            EditorCommand::OpenTableProperties => {
                view.active_dialog = Some(UiDialog::TableProperties);
            }
            EditorCommand::OpenIndentation => view.active_dialog = Some(UiDialog::Indentation),
            EditorCommand::OpenSpacing => view.active_dialog = Some(UiDialog::CustomSpacing),
            EditorCommand::OpenFont => view.active_dialog = Some(UiDialog::Font),
            EditorCommand::OpenParagraph => view.active_dialog = Some(UiDialog::Paragraph),
            EditorCommand::OpenWordCount => view.active_dialog = Some(UiDialog::WordCount),
            EditorCommand::OpenMenuSearch => view.active_dialog = Some(UiDialog::MenuSearch),
            EditorCommand::OpenShortcuts => {
                view.active_dialog = Some(UiDialog::KeyboardShortcuts);
            }
            EditorCommand::OpenAltText => view.active_dialog = Some(UiDialog::AltText),
            EditorCommand::OpenObjectLayout => view.active_dialog = Some(UiDialog::ObjectLayout),
            EditorCommand::OpenInsertCaption => view.active_dialog = Some(UiDialog::InsertCaption),
            EditorCommand::CloseDialog => view.active_dialog = None,
            _ => return CommandOutcome::NoOp,
        }
        CommandOutcome::ViewUpdated
    }

    /// Makes the version before the last transaction current again, with the selection before
    /// it.
    fn undo(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let commit = self.document.undo_step()?;
        self.after_history(&commit);
        Ok(self.changed())
    }

    /// Makes the version after the last undone transaction current again, with the selection
    /// after it.
    fn redo(&mut self) -> Result<CommandOutcome, EditRefusal> {
        let commit = self.document.redo_step()?;
        self.after_history(&commit);
        Ok(self.changed())
    }

    /// Undoes the last `count` steps, or as many as are left, each as [`Self::undo`] does. A live
    /// room can take several steps in one undo, those that changed nothing any more, so the
    /// steps count by their numbers. A step that the host refuses ends the undo there.
    fn undo_steps(&mut self, count: usize) -> Result<CommandOutcome, EditRefusal> {
        let place = self.document.host.history_place();
        let last = (place.current.saturating_sub(count as u64)).max(place.first);
        self.step_while(Self::undo, |now| now > last)
            .ok_or(EditRefusal::NothingToUndo)?
    }

    /// Redoes the last `count` undone steps, or as many as are left, as [`Self::undo_steps`]
    /// undoes steps.
    fn redo_steps(&mut self, count: usize) -> Result<CommandOutcome, EditRefusal> {
        let place = self.document.host.history_place();
        let last = (place.current.saturating_add(count as u64)).min(place.end);
        self.step_while(Self::redo, |now| now < last)
            .ok_or(EditRefusal::NothingToRedo)?
    }

    /// Makes `step` again while `goes_on` says so of the number of the history's current step:
    /// the outcome of the last one that changed the document, or else the refusal of the first;
    /// none when it made no step.
    fn step_while(
        &mut self,
        step: fn(&mut Self) -> Result<CommandOutcome, EditRefusal>,
        goes_on: impl Fn(u64) -> bool,
    ) -> Option<Result<CommandOutcome, EditRefusal>> {
        let mut outcome = None;
        loop {
            let now = self.document.host.history_place().current;
            if !goes_on(now) {
                return outcome;
            }
            match (step(self), &outcome) {
                (Ok(made), _) => outcome = Some(Ok(made)),
                (Err(refusal), None) => return Some(Err(refusal)),
                (Err(refusal), Some(_)) => {
                    self.last_refusal = Some(refusal);
                    return outcome;
                }
            }
            if self.document.host.history_place().current == now {
                return outcome;
            }
        }
    }

    /// Switches between Insert and Overtype. Text typed after it is a step of its own.
    fn toggle_overtype(&mut self) -> Result<CommandOutcome, EditRefusal> {
        if self.view_state.editing_mode == EditingMode::Viewing {
            return Err(EditRefusal::NotAllowed);
        }
        self.typing = None;
        self.view_state.overtype = !self.view_state.overtype;
        Ok(CommandOutcome::ViewUpdated)
    }

    /// Moves the session's places and its selection through `commit`, which the host made
    /// outside the session's commands, such as another person's edit in a live room: each place
    /// stays at its text, and the session counts a revision.
    pub fn follow_host_commit(&mut self, commit: &Commit) {
        self.follow(commit);
        if let Some(pasted) = &mut self.pasted {
            pasted.follow((commit.before, commit.after), |at| commit.positions.map(at));
        }
        self.document.selection = Selection::new(
            commit.positions.map(self.document.selection.anchor),
            commit.positions.map(self.document.selection.focus),
        );
        self.keep_in_text();
    }

    /// Moves the session's places through an undo or a redo of the document, and drops what
    /// the selection held.
    fn after_history(&mut self, commit: &Commit) {
        self.follow_places(commit);
        self.keep_in_text();
        self.pending.clear();
    }

    /// Runs `edits` as one transaction with the selection before it, recorded in the history
    /// as `mode` says, and moves the session's places with it; the selection maps through it.
    fn commit(&mut self, edits: &[Edit], mode: HistoryMode) -> Result<Commit, EditRefusal> {
        let before = self.selection_range();
        let commit = self.document.apply(edits, before, mode)?;
        self.follow_places(&commit);
        self.document.selection = Selection::new(
            commit.positions.map(self.document.selection.anchor),
            commit.positions.map(self.document.selection.focus),
        );
        Ok(commit)
    }

    /// Runs `edits` as one new transaction and puts the caret where it ends.
    fn commit_to_caret(&mut self, edits: &[Edit]) -> Result<CommandOutcome, EditRefusal> {
        let commit = self.commit(edits, HistoryMode::New)?;
        self.caret_after(&commit);
        Ok(self.changed())
    }

    /// Puts the caret at the end of the selection that `commit` leaves.
    fn caret_after(&mut self, commit: &Commit) {
        if let Some(selection) = commit.selection {
            self.document.selection = Selection::caret(selection.end);
        }
    }

    /// Moves the places of the document and of the session through `commit`, which the
    /// document's own transactions did not make, and counts a revision.
    fn follow(&mut self, commit: &Commit) {
        self.document.follow(commit);
        self.follow_places(commit);
    }

    /// Moves the places that the session keeps besides those of the document through `commit`.
    fn follow_places(&mut self, commit: &Commit) {
        self.content_changed |= changes_content(&commit.changes);
        if let Some(place) = &mut self.body_place {
            *place = commit.positions.map(*place);
        }
        if let Some(painter) = &mut self.painter {
            painter.from = commit.positions.map(painter.from);
        }
        for found in &mut self.find.matches {
            *found = commit.positions.map_range(*found);
        }
        for range in &mut self.others {
            *range = commit.positions.map_range(*range);
        }
        for waiting in &mut self.waiting_fonts {
            waiting.range = commit.positions.map_range(waiting.range);
        }
    }

    /// The outcome of a command that changed the document.
    const fn changed(&self) -> CommandOutcome {
        CommandOutcome::DocumentChanged {
            revision: self.document.revision,
        }
    }

    /// The text of `paragraph` in the current version.
    fn paragraph_text(&self, paragraph: NodeKey) -> Result<String, EditRefusal> {
        Ok(self.source().text(paragraph)?.text().to_owned())
    }
}

/// The range of the text that edits made at `range` put in its place: from its start, which
/// stays where it is, to its end, which moves past the new text.
const fn inserted(range: EditRange) -> EditRange {
    EditRange::new(
        EditPosition::new(range.start.paragraph, range.start.offset, Affinity::Before),
        EditPosition::new(range.end.paragraph, range.end.offset, Affinity::After),
    )
}

/// Whether the session leaves `cmd` to the state of its view or to the editor's view
/// ([`EditorSession::dispatch_view`]): it reads and changes neither the document nor the
/// selection.
const fn leaves_to_view(cmd: &EditorCommand) -> bool {
    !(matches!(
        cmd,
        EditorCommand::Undo
            | EditorCommand::Redo
            | EditorCommand::UndoSteps(_)
            | EditorCommand::RedoSteps(_)
            | EditorCommand::SaveNow
            | EditorCommand::InsertText(_)
    ) || clipboard::handles(cmd)
        || objects::handles(cmd)
        || find::handles(cmd)
        || text::handles(cmd)
        || format::handles(cmd)
        || review::handles(cmd)
        || headings::handles(cmd)
        || story::handles(cmd)
        || insert::handles(cmd))
}

/// Whether `cmd`, besides the commands of formatting, acts on each of the selected ranges. Any
/// other command acts on the selection alone, and the others leave.
const fn takes_every_range(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::Copy
            | EditorCommand::Cut
            | EditorCommand::DeleteBackward
            | EditorCommand::DeleteForward
            | EditorCommand::DeleteWordBackward
            | EditorCommand::DeleteWordForward
            | EditorCommand::DeleteSelection
            | EditorCommand::SetSelections { .. }
            | EditorCommand::SaveNow
    )
}

/// Whether `cmd` changes no document, so that it runs in Viewing too: a save, a change of the
/// selection, a copy, a step of Find, the end of Format Painter, the end of a composition that
/// leaves its text out, the switches of the editing mode and of the markup display, and the
/// collapse of headings.
const fn reads_only(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::SaveNow
            | EditorCommand::SelectAll
            | EditorCommand::SetSelection(_)
            | EditorCommand::SetSelections { .. }
            | EditorCommand::EnterStory(_)
            | EditorCommand::LeaveStory
            | EditorCommand::Copy
            | EditorCommand::CopyObject { cut: false, .. }
            | EditorCommand::CopyLink
            | EditorCommand::CopyFormatting
            | EditorCommand::CancelPaintFormat
            | EditorCommand::SetFindQuery(_)
            | EditorCommand::FindNext
            | EditorCommand::FindPrevious
            | EditorCommand::CloseFind
            | EditorCommand::ImeCancel
            | EditorCommand::SetEditingMode(_)
            | EditorCommand::SetMarkupDisplay(_)
            | EditorCommand::SetHeadingCollapsed { .. }
            | EditorCommand::SetAllHeadingsCollapsed(_)
    )
}
