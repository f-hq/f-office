//! Rows deleted while the document tracks its changes, as Word deletes rows with Track Changes
//! on: each row stays, marked deleted by the revision author (`w:trPr/w:del`, ECMA-376 Part 1,
//! 17.13.5.13), with the content of the paragraphs of its cells marked deleted as the writer of
//! tracked changes marks it for `foffice`'s patches, so that an acceptance takes the rows away and
//! a rejection keeps them. A row that the revision author inserted goes at once, as their own
//! insertions of text do, and a row that is marked deleted already stays as it is.

use f_office_xml::NodeKey;

use super::super::super::markup::{check_removable, check_unlocked, index_in_parent, w_child};
use super::super::super::objects::replace_keeping_drawings;
use super::super::super::{BlockChange, Refusal};
use super::super::Work;
use super::super::order::ROW_PROPERTIES;
use super::super::revisions::{RevisionStamp, mark_deleted_content, prefix};
use super::super::tracked::{Fault, refusal};
use crate::ns::W;

impl Work<'_> {
    /// Deletes the rows `from` to `to` of `table` as a tracked change, and gives the paragraph
    /// where the caret goes: the first of the row after them, else of the paragraph after the
    /// table, else of the row before them.
    pub(super) fn delete_rows_tracked(
        &mut self,
        table: NodeKey,
        (from, to): (usize, usize),
    ) -> Result<NodeKey, Refusal> {
        check_unlocked(&self.part, table)?;
        let author = self.revision_author()?;
        let grid = self.grid(table);
        let rows: Vec<NodeKey> = grid
            .get(from..=to)
            .ok_or(Refusal::NoSuchElement)?
            .iter()
            .map(|row| row.node)
            .collect();
        for row in &rows {
            check_removable(&self.part, *row)?;
        }
        let (own, marked): (Vec<NodeKey>, Vec<NodeKey>) = rows
            .iter()
            .partition(|row| self.row_marked_by(**row, "ins", Some(author)));
        if own.len() == grid.len() {
            return self.delete_table(table);
        }
        for row in own.iter().rev() {
            let index = (self.grid(table).iter())
                .position(|each| each.node == *row)
                .ok_or(Refusal::NoSuchElement)?;
            self.remove_rows(table, (index, index))?;
        }
        let stamp = RevisionStamp {
            author,
            date: self.date,
        };
        for row in &marked {
            if self.row_marked_by(*row, "del", None) {
                continue;
            }
            self.mark_row(*row, "del")?;
            for paragraph in self.cell_paragraphs(*row) {
                self.mark_content_deleted(paragraph, stamp)?;
            }
        }
        self.changes.record(BlockChange::Changed { node: table });
        self.caret_after_rows(table, marked.last().copied())
    }

    /// Whether the properties of `row` hold the tracked change `w:{local}`, of `author` when it
    /// names one.
    pub(super) fn row_marked_by(&self, row: NodeKey, local: &str, author: Option<&str>) -> bool {
        w_child(&self.part, row, "trPr")
            .and_then(|properties| w_child(&self.part, properties, local))
            .is_some_and(|mark| {
                author.is_none_or(|author| {
                    self.part.attribute(mark, Some(W), "author") == Some(author)
                })
            })
    }

    /// Marks `row` changed by the revision author with the tracked change `w:{local}` of its
    /// properties: `ins` for an inserted row, `del` for a deleted one.
    pub(super) fn mark_row(&mut self, row: NodeKey, local: &str) -> Result<(), Refusal> {
        let author = self.revision_author()?;
        let id = self
            .numbers
            .take_annotation()
            .ok_or(Refusal::NoFreeNumber)?
            .to_string();
        let mut attributes = vec![("id", id.as_str()), ("author", author)];
        if let Some(date) = self.date {
            attributes.push(("date", date));
        }
        let properties = self.row_properties(row)?;
        self.set_child(properties, ROW_PROPERTIES, local, &attributes)?;
        Ok(())
    }

    /// The paragraphs of the cells of `row` that stand right in them, in order: those of a
    /// table within a cell belong to the rows of that table.
    fn cell_paragraphs(&self, row: NodeKey) -> Vec<NodeKey> {
        self.wrapped(row, "tc")
            .into_iter()
            .flat_map(|(cell, _)| self.part.children(cell).collect::<Vec<_>>())
            .filter(|child| self.part.is(*child, W, "p"))
            .collect()
    }

    /// Marks the content of `paragraph`, everything after its properties, deleted under
    /// `stamp`, in place of what it holds; the paragraph and its mark stay.
    fn mark_content_deleted(
        &mut self,
        paragraph: NodeKey,
        stamp: RevisionStamp<'_>,
    ) -> Result<(), Refusal> {
        let before = self.text_map(paragraph).map_or(0, |map| map.text().len());
        let children: Vec<NodeKey> = self.part.children(paragraph).collect();
        let start = usize::from(
            children
                .first()
                .is_some_and(|first| self.part.is(*first, W, "pPr")),
        );
        let Some(content) = children.get(start..).filter(|content| !content.is_empty()) else {
            return Ok(());
        };
        let w = prefix(&self.part, paragraph).map_err(|fault| refusal(fault.into()))?;
        let numbers = &mut self.numbers;
        let mut next_id = || {
            numbers
                .take_annotation()
                .ok_or(Fault::Refused(Refusal::NoFreeNumber))
        };
        let mut markup = String::new();
        for child in content {
            markup.push_str(
                &mark_deleted_content(&self.part, *child, &w, stamp, &mut next_id, 1)
                    .map_err(refusal)?,
            );
        }
        replace_keeping_drawings(&mut self.part, paragraph, start..children.len(), &markup)?;
        let after = self.text_map(paragraph).map_or(0, |map| map.text().len());
        self.text_changed(paragraph, 0..before, after);
        Ok(())
    }

    /// The paragraph where the caret goes after a tracked deletion of rows of `table` whose
    /// last marked row is `last`: the first of the row after it, else of the paragraph after
    /// the table, else of the last row of the table.
    fn caret_after_rows(&self, table: NodeKey, last: Option<NodeKey>) -> Result<NodeKey, Refusal> {
        let grid = self.grid(table);
        let index = last.and_then(|last| grid.iter().position(|row| row.node == last));
        if let Some(paragraph) = index
            .and_then(|index| grid.get(index + 1))
            .and_then(|row| self.row_paragraph(row))
        {
            return Ok(paragraph);
        }
        let parent = self.part.parent(table).ok_or(Refusal::NoSuchElement)?;
        let at = index_in_parent(&self.part, table).ok_or(Refusal::NoSuchElement)?;
        let after: Vec<NodeKey> = self.part.children(parent).skip(at + 1).collect();
        after
            .into_iter()
            .find_map(|sibling| self.first_paragraph_within(sibling))
            .or_else(|| grid.last().and_then(|row| self.row_paragraph(row)))
            .ok_or(Refusal::NoSuchElement)
    }
}
