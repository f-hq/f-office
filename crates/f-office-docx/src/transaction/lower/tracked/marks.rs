//! The tracked forms of the edits of paragraph marks (**tracking policy**), as Word writes them
//! while it tracks changes: Enter adds a mark that ends the text before the caret, which it marks
//! inserted, and the paragraph's own mark goes on ending the text after the caret with its
//! tracked changes. A join of two paragraphs marks the mark between them deleted, or removes it
//! where an insertion of the revision author holds it, and a deletion of a range across
//! paragraphs marks their text and the marks between them deleted.

use f_office_xml::NodeKey;

use super::super::revisions::{RevisionStamp, paragraph_properties_marked, prefix, track_attrs};
use super::super::{CaretMark, Work, joins_next_in};
use super::{Fault, refusal};
use crate::ns::W;
use crate::text_source::Affinity;
use crate::transaction::markup::{index_in_parent, mark_deleted, next_block, w_child};
use crate::transaction::shown::reader_of;
use crate::transaction::{BlockChange, EditPosition, EditRange, Refusal};

/// The tracked changes that a paragraph's mark can carry, in the reverse of their order in the
/// mark's properties (`EG_ParaRPrTrackChanges`), so that each one that goes in first
/// ends up after the ones that follow it.
const MARK_CHANGES: [&str; 4] = ["moveTo", "moveFrom", "del", "ins"];

/// A tracked change of a paragraph's mark that an edit writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::transaction::lower) enum MarkChange {
    /// The mark is new (`w:ins`).
    Inserted,
    /// The mark goes (`w:del`).
    Deleted,
    /// The mark moved away with its text (`w:moveFrom`).
    MovedAway,
    /// The mark moved here with its text (`w:moveTo`).
    MovedHere,
}

impl MarkChange {
    /// The local name of the change's element.
    const fn local(self) -> &'static str {
        match self {
            Self::Inserted => "ins",
            Self::Deleted => "del",
            Self::MovedAway => "moveFrom",
            Self::MovedHere => "moveTo",
        }
    }
}

/// A tracked change of a paragraph's mark as the part writes it: its local name and its
/// element as written.
struct MarkRecord {
    local: &'static str,
    element: String,
}

impl Work<'_> {
    /// Ends the paragraph at `at` and starts a new paragraph after it with the content after
    /// `at`, as the Enter key does while the document tracks its changes: the mark that now
    /// ends the text before `at` is marked inserted by the revision author, and the tracked
    /// changes of the paragraph's mark go with the mark to the text after `at`. The new
    /// paragraph takes the following style when `follows`, as [`Self::split_at`] says.
    pub(in crate::transaction::lower) fn split_tracked(
        &mut self,
        at: EditPosition,
        follows: bool,
    ) -> Result<EditPosition, Refusal> {
        let author = self.revision_author()?;
        let caret = self.split_at(at, follows)?;
        let (first, second) = (at.paragraph, caret.paragraph);
        self.take_mark_changes(second)?;
        for record in self.take_mark_changes(first)? {
            self.put_mark_change(second, &record)?;
        }
        let record = self.new_mark_change(first, MarkChange::Inserted, author)?;
        self.put_mark_change(first, &record)?;
        Ok(caret)
    }

    /// Joins the paragraph `second` to the paragraph `first` before it, as the Backspace key at
    /// the start of `second` does while the document tracks its changes: a mark of `first`
    /// that an insertion of the revision author holds goes, and the paragraphs join with the
    /// tracked changes of the mark of `second`; another mark is marked deleted by the revision
    /// author, and a mark that is deleted already stays. The caret goes to the end of the text
    /// of `first`; the flag says whether the text now reads the paragraphs as one, as it also
    /// does in a markup mode that hides the deleted mark.
    pub(in crate::transaction::lower) fn merge_tracked(
        &mut self,
        first: NodeKey,
        second: NodeKey,
    ) -> Result<(EditPosition, bool), Refusal> {
        let author = self.revision_author()?;
        let length = self.text_map(first)?.text().len();
        let caret = EditPosition::new(first, length, Affinity::Before);
        if mark_deleted(&self.part, first) {
            return Ok((caret, false));
        }
        if self.mark_inserted_by(first, author) {
            self.text_map(second)
                .map_err(|_| Refusal::JoinedParagraph)?;
            let theirs = self.take_mark_changes(second)?;
            self.take_mark_changes(first)?;
            self.join(first, second)?;
            for record in theirs {
                self.put_mark_change(first, &record)?;
            }
            return Ok((caret, true));
        }
        let reader = reader_of(&self.part, second, self.markup_mode).unwrap_or(second);
        let after = self.text_map(reader)?.text().len();
        let record = self.new_mark_change(first, MarkChange::Deleted, author)?;
        self.put_mark_change(first, &record)?;
        self.changes.record(BlockChange::Changed { node: first });
        if !joins_next_in(&self.part, first, self.markup_mode) {
            return Ok((caret, false));
        }
        let total = length + after;
        self.positions.regrouped(
            vec![(first, length), (reader, after)],
            vec![(reader, total)],
            (total, 0),
        );
        self.changes.record(BlockChange::Changed { node: reader });
        Ok((EditPosition::new(reader, length, Affinity::Before), true))
    }

    /// Puts `text` in place of the text of `range`, which runs across paragraphs of one
    /// container, as tracked changes: the text of the range in each paragraph is marked
    /// deleted, or goes where an insertion of the revision author holds it, `text` is marked
    /// inserted where the range ends, and the marks between the paragraphs are marked deleted
    /// or go as a join does ([`Self::merge_tracked`]). The caret goes after the new text.
    pub(in crate::transaction::lower) fn replace_across_tracked(
        &mut self,
        range: EditRange,
        text: &str,
    ) -> Result<EditPosition, Refusal> {
        let paragraphs = self.range_paragraphs(range)?;
        let pairs: Vec<(NodeKey, NodeKey)> = paragraphs
            .iter()
            .copied()
            .zip(paragraphs.iter().copied().skip(1))
            .collect();
        if pairs
            .iter()
            .any(|(before, after)| next_block(&self.part, *before) != Some(*after))
        {
            return Err(Refusal::UntrackedEdit);
        }
        let (Some(&first), Some(&last)) = (paragraphs.first(), paragraphs.last()) else {
            return Err(Refusal::NoSuchParagraph);
        };
        let last_start = EditPosition::new(last, 0, Affinity::After);
        let mut caret = self.replace_tracked(EditRange::new(last_start, range.end), text)?;
        for &paragraph in paragraphs.iter().rev().skip(1) {
            let length = self.text_map(paragraph)?.text().len();
            let from = if paragraph == first {
                range.start
            } else {
                EditPosition::new(paragraph, 0, Affinity::After)
            };
            let to = EditPosition::new(paragraph, length, Affinity::Before);
            self.replace_tracked(EditRange::new(from, to), "")?;
        }
        for (before, after) in pairs.into_iter().rev() {
            let (end, joined) = self.merge_tracked(before, after)?;
            if joined && (caret.paragraph == after || caret.paragraph == end.paragraph) {
                caret = EditPosition::new(end.paragraph, end.offset + caret.offset, caret.affinity);
            }
        }
        Ok(caret)
    }

    /// Whether the mark of `paragraph` is an insertion of `author`.
    pub(in crate::transaction::lower) fn mark_inserted_by(
        &self,
        paragraph: NodeKey,
        author: &str,
    ) -> bool {
        w_child(&self.part, paragraph, "pPr")
            .and_then(|properties| w_child(&self.part, properties, "rPr"))
            .and_then(|mark| w_child(&self.part, mark, "ins"))
            .is_some_and(|ins| self.part.attribute(ins, Some(W), "author") == Some(author))
    }

    /// Marks the mark of `paragraph`, which a paste or a new table made, inserted by the
    /// revision author (`w:pPr/w:rPr/w:ins`), in place of the tracked changes that it has, as
    /// Word marks the marks of the paragraphs of a table that it inserts while it tracks changes.
    pub(in crate::transaction::lower) fn mark_inserted(
        &mut self,
        paragraph: NodeKey,
    ) -> Result<(), Refusal> {
        self.track_mark(paragraph, MarkChange::Inserted)
    }

    /// Gives the mark of `paragraph` the tracked change `change` of the revision author, in
    /// place of the tracked changes that it has.
    pub(in crate::transaction::lower) fn track_mark(
        &mut self,
        paragraph: NodeKey,
        change: MarkChange,
    ) -> Result<(), Refusal> {
        let author = self.revision_author()?;
        self.take_mark_changes(paragraph)?;
        let record = self.new_mark_change(paragraph, change, author)?;
        self.put_mark_change(paragraph, &record)
    }

    /// Runs `change`, which gives `paragraph` other properties, and gives its mark the tracked
    /// changes back that it had before.
    pub(in crate::transaction::lower) fn keeping_mark(
        &mut self,
        paragraph: NodeKey,
        change: impl FnOnce(&mut Self) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let records = self.take_mark_changes(paragraph)?;
        change(self)?;
        self.take_mark_changes(paragraph)?;
        for record in records {
            self.put_mark_change(paragraph, &record)?;
        }
        Ok(())
    }

    /// A new tracked change `change` of the mark of `paragraph` by `author`, with the next
    /// annotation number.
    fn new_mark_change(
        &mut self,
        paragraph: NodeKey,
        change: MarkChange,
        author: &str,
    ) -> Result<MarkRecord, Refusal> {
        let w = prefix(&self.part, paragraph).map_err(|fault| refusal(Fault::from(fault)))?;
        let id = self
            .numbers
            .take_annotation()
            .ok_or(Refusal::NoFreeNumber)?;
        let stamp = RevisionStamp {
            author,
            date: self.date,
        };
        let local = change.local();
        Ok(MarkRecord {
            local,
            element: format!("<{w}:{local} {}/>", track_attrs(&w, id, stamp)),
        })
    }

    /// Takes the tracked changes of the mark of `paragraph` out of its properties, and gives
    /// them in the order in which they go back ([`MARK_CHANGES`]). Mark properties that hold
    /// nothing more go too.
    fn take_mark_changes(&mut self, paragraph: NodeKey) -> Result<Vec<MarkRecord>, Refusal> {
        let Some(mark) = w_child(&self.part, paragraph, "pPr")
            .and_then(|properties| w_child(&self.part, properties, "rPr"))
        else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for local in MARK_CHANGES {
            if let Some(change) = w_child(&self.part, mark, local) {
                let element = String::from_utf8_lossy(&self.part.node_bytes(change)).into_owned();
                found.push(MarkRecord { local, element });
                self.remove(change)?;
            }
        }
        if self.part.children(mark).next().is_none() {
            self.remove(mark)?;
        }
        Ok(found)
    }

    /// Gives the mark of `paragraph` the look `look` of a run, and keeps its tracked changes.
    pub(in crate::transaction::lower) fn look_like_text(
        &mut self,
        paragraph: NodeKey,
        look: CaretMark,
    ) -> Result<(), Refusal> {
        let CaretMark::Run(run) = look else {
            return Ok(());
        };
        let records = self.take_mark_changes(paragraph)?;
        match (w_child(&self.part, paragraph, "pPr"), run) {
            (Some(properties), run) => self.set_mark(properties, run)?,
            (None, Some(_)) => {
                let properties = self.new_properties(paragraph)?;
                self.set_mark(properties, run)?;
            }
            (None, None) => {}
        }
        for record in records {
            self.put_mark_change(paragraph, &record)?;
        }
        Ok(())
    }

    /// Gives the mark of `paragraph` the tracked change `record`, in place of a change of its
    /// kind, in the order of the mark's properties.
    fn put_mark_change(&mut self, paragraph: NodeKey, record: &MarkRecord) -> Result<(), Refusal> {
        let w = prefix(&self.part, paragraph).map_err(|fault| refusal(Fault::from(fault)))?;
        let (range, xml) = match w_child(&self.part, paragraph, "pPr") {
            Some(properties) => {
                let index = index_in_parent(&self.part, properties).ok_or(Refusal::NotEditable)?;
                let xml = paragraph_properties_marked(
                    &self.part,
                    properties,
                    &w,
                    record.local,
                    &record.element,
                );
                (index..index + 1, xml)
            }
            None => (
                0..0,
                format!("<{w}:pPr><{w}:rPr>{}</{w}:rPr></{w}:pPr>", record.element),
            ),
        };
        self.part.replace_children(paragraph, range, &xml)?;
        Ok(())
    }
}
