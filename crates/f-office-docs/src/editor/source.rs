//! The owner of the one editable source of the document that an editor session edits: the
//! session reads the current version through it and hands it the edits of each command, so that
//! the document has one writer. The source document is its own owner in the session's tests; in
//! an editor, the layout engine is, so that each transaction is laid out as it commits.

use std::collections::BTreeSet;

use f_office::transaction::{
    Commit, Edit, EditRange, HistoryMode, HistoryPlace, NodeKey, Refusal, SourceDocument,
    ThreadComment, TrackedChange,
};
use f_office::{HeadingSection, MarkupMode};

use super::EditRefusal;

/// The owner of the source document that an editor session edits.
pub trait SourceHost {
    /// Why a transaction, an undo or a redo gave no new version, which the session gives its
    /// caller as an edit refusal.
    type Failure: std::error::Error + Into<EditRefusal>;

    /// The current version of the source.
    fn source(&self) -> &SourceDocument;

    /// Whether the fonts of the host make `family` an East Asian font, which a font command
    /// gives East Asian characters too, as Word does; `None` while the host has no face for it
    /// yet. A host without fonts knows no East Asian font.
    fn east_asian_family(&self, _family: &str) -> Option<bool> {
        Some(false)
    }

    /// Runs `edits` as one transaction on the source, with `selection` the selection before it,
    /// recorded in the history as `mode` says.
    ///
    /// # Errors
    ///
    /// Returns the host's failure when the transaction refuses an edit, and then changes
    /// nothing.
    fn apply(
        &mut self,
        edits: &[Edit],
        selection: Option<EditRange>,
        mode: HistoryMode,
    ) -> Result<Commit, Self::Failure>;

    /// Makes the version before the last transaction current again; `None` when no
    /// transaction is left to undo.
    ///
    /// # Errors
    ///
    /// Returns the host's failure when it cannot make the version current.
    fn undo(&mut self) -> Result<Option<Commit>, Self::Failure>;

    /// Makes the version after the last undone transaction current again; `None` when no
    /// undone transaction is left.
    ///
    /// # Errors
    ///
    /// Returns the host's failure when it cannot make the version current.
    fn redo(&mut self) -> Result<Option<Commit>, Self::Failure>;

    /// Shows `edits`, run on the committed version, as the composition of an input method, in
    /// place of the composition that the source showed, with no new version and no step of the
    /// history ([`SourceDocument::compose`]).
    ///
    /// # Errors
    ///
    /// Returns the host's failure when the composition refuses an edit, and then changes
    /// nothing.
    fn compose(&mut self, edits: &[Edit]) -> Result<Commit, Self::Failure>;

    /// Takes back the composition that the source shows ([`SourceDocument::end_composition`]);
    /// `None` when it shows none.
    ///
    /// # Errors
    ///
    /// Returns the host's failure when it cannot show the committed version.
    fn end_composition(&mut self) -> Result<Option<Commit>, Self::Failure>;

    /// Sets the name that the tracked changes and the comments of the edits record
    /// ([`SourceDocument::set_revision_author`]).
    fn set_revision_author(&mut self, author: Option<String>);

    /// Sets the date that the tracked changes of the edits record
    /// ([`SourceDocument::set_revision_date`]).
    fn set_revision_date(&mut self, date: Option<String>);

    /// Turns the tracking of the writer's own edits on or off
    /// ([`SourceDocument::set_own_tracking`]).
    fn set_own_tracking(&mut self, on: bool);

    /// Tells the host whether the writer only comments and suggests
    /// ([`EditingAccess::Comment`](super::EditingAccess::Comment)), so that a host whose
    /// document others share refuses at once what they would refuse. The session itself keeps
    /// the access; a host without such a document has nothing to do.
    fn set_commenting(&mut self, _on: bool) {}

    /// Makes the lists and the comments that the edits add take IDs from `first` on
    /// ([`SourceDocument::set_first_new_id`]).
    fn set_first_new_id(&mut self, first: Option<u32>);

    /// Reads the text of the document in the markup mode `mode` from now on, and shows it so
    /// ([`SourceDocument::set_markup_mode`]).
    ///
    /// # Errors
    ///
    /// Returns the host's failure when it cannot show the document in `mode`, and then keeps
    /// the mode before.
    fn set_markup_mode(&mut self, mode: MarkupMode) -> Result<Commit, Self::Failure>;

    /// The headings of the body in order, with whether the pages show what is below each; none
    /// from a host without pages.
    fn heading_sections(&self) -> Vec<HeadingSection> {
        Vec::new()
    }

    /// The collapsed headings whose sections hold the paragraph `paragraph`, the outermost
    /// first; none for a paragraph that the pages can show.
    fn headings_over(&self, _paragraph: NodeKey) -> Vec<NodeKey> {
        Vec::new()
    }

    /// Hides the blocks below the headings `headings`, and below no other, on the pages. The
    /// document stays as it is; a host without pages has nothing to do.
    ///
    /// # Errors
    ///
    /// Returns the host's failure when it cannot lay out the pages again, which then stay.
    fn set_collapsed_headings(
        &mut self,
        _headings: BTreeSet<NodeKey>,
    ) -> Result<(), Self::Failure> {
        Ok(())
    }

    /// Whether the writer made each of the tracked changes `changes` of the source: those that
    /// carry their name, unless the host knows who made a change.
    fn made_changes(&self, changes: &[TrackedChange]) -> bool {
        let author = self.source().revision_author();
        author.is_some()
            && changes
                .iter()
                .all(|change| Some(change.author.as_str()) == author)
    }

    /// Whether the writer wrote the comment `comment` of the source: one that carries their
    /// name, unless the host knows who wrote a comment.
    fn wrote_comment(&self, comment: &ThreadComment) -> bool {
        self.source().revision_author() == Some(comment.author.as_str())
    }

    /// Where the current version stands among the steps of the history: the source's, unless the
    /// host keeps the history of its own.
    fn history_place(&self) -> HistoryPlace {
        self.source().history_place()
    }

    /// Whether a transaction is left to undo: in the source's history, unless the host keeps
    /// the history of its own.
    fn can_undo(&self) -> bool {
        self.source().can_undo()
    }

    /// Whether an undone transaction is left to redo: in the source's history, unless the host
    /// keeps the history of its own.
    fn can_redo(&self) -> bool {
        self.source().can_redo()
    }
}

impl SourceHost for SourceDocument {
    type Failure = Refusal;

    fn source(&self) -> &SourceDocument {
        self
    }

    fn apply(
        &mut self,
        edits: &[Edit],
        selection: Option<EditRange>,
        mode: HistoryMode,
    ) -> Result<Commit, Refusal> {
        Self::apply(self, edits, selection, mode)
    }

    fn undo(&mut self) -> Result<Option<Commit>, Refusal> {
        Ok(Self::undo(self))
    }

    fn redo(&mut self) -> Result<Option<Commit>, Refusal> {
        Ok(Self::redo(self))
    }

    fn compose(&mut self, edits: &[Edit]) -> Result<Commit, Refusal> {
        Self::compose(self, edits)
    }

    fn end_composition(&mut self) -> Result<Option<Commit>, Refusal> {
        Ok(Self::end_composition(self))
    }

    fn set_revision_author(&mut self, author: Option<String>) {
        Self::set_revision_author(self, author);
    }

    fn set_revision_date(&mut self, date: Option<String>) {
        Self::set_revision_date(self, date);
    }

    fn set_own_tracking(&mut self, on: bool) {
        Self::set_own_tracking(self, on);
    }

    fn set_first_new_id(&mut self, first: Option<u32>) {
        Self::set_first_new_id(self, first);
    }

    fn set_markup_mode(&mut self, mode: MarkupMode) -> Result<Commit, Refusal> {
        Ok(Self::set_markup_mode(self, mode))
    }
}

#[cfg(test)]
mod tests {
    use f_office::transaction::{
        Affinity, Edit, EditPosition, EditRange, HistoryMode, NodeKey, SourceDocument,
    };
    use f_office::{BlankDocument, Options, PreparedDocument, blank_document};

    use super::SourceHost;

    /// The source of a blank document.
    fn blank_source() -> SourceDocument {
        let bytes = blank_document(&BlankDocument::default()).unwrap();
        PreparedDocument::open(&bytes, &Options::default())
            .unwrap()
            .source_document()
            .unwrap()
    }

    /// The first paragraph of the body of `source`.
    fn first_paragraph(source: &SourceDocument) -> NodeKey {
        source.paragraphs()[0]
    }

    #[test]
    fn a_source_document_is_its_own_host_with_undo_and_redo() {
        let mut host = blank_source();
        let paragraph = first_paragraph(&host);
        let at = EditPosition::new(paragraph, 0, Affinity::After);
        let commit = SourceHost::apply(
            &mut host,
            &[Edit::ReplaceText {
                range: EditRange::caret(at),
                text: "Hello".to_owned(),
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
        assert_eq!(commit.changes.text.len(), 1);
        assert_eq!(host.source().text(paragraph).unwrap().text(), "Hello");
        assert!(SourceHost::undo(&mut host).unwrap().is_some());
        assert_eq!(host.source().text(paragraph).unwrap().text(), "");
        assert!(SourceHost::redo(&mut host).unwrap().is_some());
        assert_eq!(host.source().text(paragraph).unwrap().text(), "Hello");
    }
}
