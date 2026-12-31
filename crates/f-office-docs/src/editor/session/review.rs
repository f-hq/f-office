//! The review of a document: the switches of the editing mode and of the markup display, the acceptance and the rejection of
//! tracked changes, and the edits of comment threads, each as the person's access allows.

use f_office::transaction::{
    Affinity, ChangeScope, CommentThread, Edit, EditPosition, EditRange, HistoryMode, TrackedChange,
};

use super::EditorSession;
use crate::editor::commands::{
    CommandOutcome, EditingAccess, EditingMode, EditorCommand, PaintFormat, ReviewPanelMode,
    UiDialog,
};
use crate::editor::{EditRefusal, Selection, SourceHost};

/// Whether the commands of the review run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::SetEditingMode(_)
            | EditorCommand::SetMarkupDisplay(_)
            | EditorCommand::AcceptChange(..)
            | EditorCommand::RejectChange(..)
            | EditorCommand::AcceptAllChanges(_)
            | EditorCommand::RejectAllChanges(_)
            | EditorCommand::ReplyToChange { .. }
            | EditorCommand::AddComment { .. }
            | EditorCommand::ReplyToComment { .. }
            | EditorCommand::ResolveComment { .. }
            | EditorCommand::DeleteComment(_)
            | EditorCommand::OpenCommentDraft
    )
}

impl<H: SourceHost> EditorSession<H> {
    pub(super) fn dispatch_review(
        &mut self,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            EditorCommand::SetEditingMode(mode) => {
                if !self.editing_access.allows(mode) {
                    return Err(EditRefusal::NotAllowed);
                }
                self.switch_mode(mode);
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::SetMarkupDisplay(markup) => {
                if self.view_state.markup_display != markup {
                    let commit = self.document.set_markup_mode(markup.mode())?;
                    self.view_state.markup_display = markup;
                    self.follow_places(&commit);
                }
                Ok(CommandOutcome::ViewUpdated)
            }
            EditorCommand::AcceptAllChanges(author) => {
                if self.editing_access != EditingAccess::Edit {
                    return Err(EditRefusal::NotAllowed);
                }
                self.review(Edit::ReviewAll {
                    author,
                    accept: true,
                })
            }
            EditorCommand::RejectAllChanges(author) => {
                if self.editing_access != EditingAccess::Edit && !self.all_own_of(author.as_deref())
                {
                    return Err(EditRefusal::NotAllowed);
                }
                self.review(Edit::ReviewAll {
                    author,
                    accept: false,
                })
            }
            EditorCommand::ReplyToChange { change, text, date } => {
                self.review(Edit::CommentOnRevision {
                    range: change,
                    text,
                    date,
                })
            }
            EditorCommand::AcceptChange(range, scope) => {
                if self.editing_access != EditingAccess::Edit {
                    return Err(EditRefusal::NotAllowed);
                }
                self.review(Edit::AcceptRevisions {
                    range,
                    scope: Some(scope),
                })
            }
            EditorCommand::RejectChange(range, scope) => {
                if self.editing_access != EditingAccess::Edit
                    && !self.all_own_changes(range, scope)?
                {
                    return Err(EditRefusal::NotAllowed);
                }
                self.review(Edit::RejectRevisions {
                    range,
                    scope: Some(scope),
                })
            }
            EditorCommand::AddComment { text, date } => {
                let range = self.comment_range()?;
                let added = self.review(Edit::AddComment { range, text, date })?;
                // The person sees the card of the comment that they made.
                self.view_state.review_panel = ReviewPanelMode::Automatic;
                Ok(added)
            }
            EditorCommand::ReplyToComment {
                comment,
                text,
                date,
            } => self.review(Edit::ReplyToComment {
                comment,
                text,
                date,
            }),
            EditorCommand::ResolveComment { comment, resolved } => {
                self.review(Edit::ResolveComment { comment, resolved })
            }
            EditorCommand::DeleteComment(comment) => {
                if self.editing_access != EditingAccess::Edit && !self.own_comment(&comment) {
                    return Err(EditRefusal::NotAllowed);
                }
                self.review(Edit::DeleteComment { comment })
            }
            EditorCommand::OpenCommentDraft => {
                let range = self.comment_range()?;
                self.document.selection = Selection::of(range);
                self.pending.clear();
                self.view_state.active_dialog = Some(UiDialog::CommentDraft);
                Ok(CommandOutcome::SelectionChanged)
            }
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Takes the editing mode `mode`: Suggesting tracks the person's own edits, and Viewing
    /// ends Format Painter, which would change the next selection.
    pub(super) fn switch_mode(&mut self, mode: EditingMode) {
        self.view_state.editing_mode = mode;
        self.document
            .host
            .set_own_tracking(mode == EditingMode::Suggesting);
        if mode == EditingMode::Viewing {
            self.view_state.paint_format = PaintFormat::Off;
        }
    }

    /// The comment threads of the current version, in the order of the comments part.
    #[must_use]
    pub fn comment_threads(&self) -> Vec<CommentThread> {
        self.source().comment_threads()
    }

    /// The tracked changes of the current version's body, in reading order.
    #[must_use]
    pub fn tracked_changes(&self) -> Vec<TrackedChange> {
        self.source().tracked_changes()
    }

    /// The tracked changes of every story of the current version, in the order of the stories
    /// ([`f_office::transaction::SourceDocument::stories`]).
    #[must_use]
    pub fn tracked_changes_of_stories(&self) -> Vec<TrackedChange> {
        let source = self.source();
        source
            .stories()
            .into_iter()
            .flat_map(|story| source.tracked_changes_in(story))
            .collect()
    }

    /// Whether the current version has a comment thread that is not resolved or a tracked
    /// change in one of its stories.
    #[must_use]
    pub fn has_open_review_items(&self) -> bool {
        self.comment_threads().iter().any(|thread| !thread.resolved)
            || !self.tracked_changes_of_stories().is_empty()
    }

    /// Runs the review edit `edit` as one new transaction, which keeps the selection where the
    /// transaction moves it. The edit that settles the last open item closes the panel that the
    /// person opened.
    fn review(&mut self, edit: Edit) -> Result<CommandOutcome, EditRefusal> {
        let opened =
            self.view_state.review_panel == ReviewPanelMode::Shown && self.has_open_review_items();
        self.commit(&[edit], HistoryMode::New)?;
        if opened && !self.has_open_review_items() {
            self.view_state.review_panel = ReviewPanelMode::Automatic;
        }
        Ok(self.changed())
    }

    /// The text that a new comment marks: the selection, or the word at the caret, or the
    /// caret where no word touches it, as Word's New Comment marks it.
    fn comment_range(&self) -> Result<EditRange, EditRefusal> {
        let range = self.selection_range();
        if !super::is_empty(range) {
            return Ok(range);
        }
        let caret = self.document.selection.focus;
        let text = self.paragraph_text(caret.paragraph)?;
        let (left, right) = crate::editor::words::word_sides(&text, caret.offset);
        if !left && !right {
            return Ok(range);
        }
        let word = crate::editor::words::word_at(&text, caret.offset);
        Ok(EditRange::new(
            EditPosition::new(caret.paragraph, word.start, Affinity::After),
            EditPosition::new(caret.paragraph, word.end, Affinity::Before),
        ))
    }

    /// Whether the person wrote every tracked change that the review of `range` within `scope`
    /// takes, the changes of the properties of the tables that it meets among them.
    fn all_own_changes(&self, range: EditRange, scope: ChangeScope) -> Result<bool, EditRefusal> {
        let Some(author) = self.source().revision_author() else {
            return Ok(false);
        };
        let authors = self.source().review_authors(range, Some(scope))?;
        if authors.iter().any(|found| found != author) {
            return Ok(false);
        }
        let source = self.source();
        let story = source
            .story_of(range.start.paragraph)
            .ok_or(EditRefusal::InvalidPosition)?;
        let mut met = source.tracked_changes_in(story);
        met.retain(|change| {
            // A change of an empty paragraph takes no text, and is the listed change itself.
            let same = change.shown == range;
            let meets = source.order(change.shown.start, range.end).is_lt()
                && source.order(range.start, change.shown.end).is_lt();
            change.kind.scope() == scope && (same || meets)
        });
        Ok(self.document.host.made_changes(&met))
    }

    /// Whether `author` is the person's name, and the person made every tracked change that
    /// carries it.
    fn all_own_of(&self, author: Option<&str>) -> bool {
        if author.is_none() || author != self.source().revision_author() {
            return false;
        }
        let mut theirs = self.tracked_changes_of_stories();
        theirs.retain(|change| Some(change.author.as_str()) == author);
        self.document.host.made_changes(&theirs)
    }

    /// Whether the person wrote the comment `comment` and everything that goes with it: the
    /// removal of a thread's first comment takes its replies along.
    fn own_comment(&self, comment: &str) -> bool {
        let wrote = |found| self.document.host.wrote_comment(found);
        self.source().comment_threads().iter().any(|thread| {
            if thread.comment.id == comment {
                return wrote(&thread.comment) && thread.replies.iter().all(wrote);
            }
            thread
                .replies
                .iter()
                .any(|found| found.id == comment && wrote(found))
        })
    }
}
