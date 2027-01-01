//! Split Table and Repeat Header Rows: a table split above a row into two tables with an empty
//! paragraph between them, as Word's Split Table (Ctrl+Shift+Enter) splits it, and the rows at a
//! table's top that repeat at the top of each page that the table goes on to (`w:tblHeader`,
//! ECMA-376 Part 1), as Word's Repeat Header Rows sets them.

use f_office_xml::NodeKey;

use super::super::super::markup::{check_unlocked, index_in_parent, w_child, w_name};
use super::super::super::{BlockChange, Refusal};
use super::super::order::{ROW_PROPERTIES, TABLE_CHILDREN};
use super::super::{Work, first_key};
use super::{GridRow, Merge};
use crate::ns::W;
use crate::on_off;

impl Work<'_> {
    /// Splits the table that holds the cell of `node` above the cell's row, and gives the new
    /// paragraph: the children of the table from the row on move to a new table after the
    /// paragraph, with copies of the table's properties and grid, and each vertical merge
    /// across the split ends above it and starts again below it. In the table's first row the
    /// paragraph goes before the table. A split within a content control that holds rows on
    /// both sides of it is refused.
    pub(super) fn split_table(&mut self, node: NodeKey) -> Result<NodeKey, Refusal> {
        let (_, index, table) = self.cell_place(node)?;
        check_unlocked(&self.part, table)?;
        let parent = self.part.parent(table).ok_or(Refusal::NoSuchElement)?;
        let at = index_in_parent(&self.part, table).ok_or(Refusal::NoSuchElement)?;
        let paragraph = format!("<{}/>", w_name(&self.part, parent, "p")?);
        if index == 0 {
            let keys = self.part.replace_children(parent, at..at, &paragraph)?;
            let new = first_key(&keys)?;
            self.changes.record(BlockChange::Inserted { node: new });
            return Ok(new);
        }
        let slots: Vec<NodeKey> = (self.wrapped(table, "tr").into_iter())
            .map(|(_, slot)| slot)
            .collect();
        let (Some(above), Some(below)) = (slots.get(index - 1), slots.get(index)) else {
            return Err(Refusal::NoSuchElement);
        };
        if above == below {
            return Err(Refusal::NotEditable);
        }
        let from = index_in_parent(&self.part, *below).ok_or(Refusal::NoSuchElement)?;
        let grid = self.grid(table);
        self.split_merges(&grid, index)?;
        let markup = format!("{paragraph}<{}/>", w_name(&self.part, parent, "tbl")?);
        let keys = self
            .part
            .replace_children(parent, at + 1..at + 1, &markup)?;
        let (Some(new_paragraph), Some(new_table)) = (keys.first(), keys.get(1)) else {
            return Err(Refusal::NoSuchElement);
        };
        for local in TABLE_CHILDREN {
            if let Some(child) = w_child(&self.part, table, local) {
                let count = self.part.child_count(*new_table);
                self.part.copy_node(child, true, *new_table, count)?;
            }
        }
        let moved: Vec<NodeKey> = self.part.children(table).skip(from).collect();
        for child in moved {
            let count = self.part.child_count(*new_table);
            self.part.move_node(child, *new_table, count)?;
        }
        self.changes.record(BlockChange::Changed { node: table });
        self.changes.record(BlockChange::Inserted {
            node: *new_paragraph,
        });
        self.changes
            .record(BlockChange::Inserted { node: *new_table });
        Ok(*new_paragraph)
    }

    /// Ends each vertical merge of `grid` that goes on from the row before the row `index` into
    /// it: a cell of the row that goes on with a merge starts it again, or takes part in none
    /// when the row after it does not go on with it, and a cell of the row before that starts
    /// the merge takes part in none.
    fn split_merges(&mut self, grid: &[GridRow], index: usize) -> Result<(), Refusal> {
        let continued = |at: usize, start: usize| {
            (grid.get(at))
                .and_then(|row| row.starting_at(start))
                .is_some_and(|cell| cell.merge == Merge::Continue)
        };
        if let Some(row) = grid.get(index) {
            for cell in row
                .cells
                .iter()
                .filter(|cell| cell.merge == Merge::Continue)
            {
                self.restart_merge(cell.node, continued(index + 1, cell.start))?;
            }
        }
        if let Some(above) = index.checked_sub(1).and_then(|at| grid.get(at)) {
            let restarts = above
                .cells
                .iter()
                .filter(|cell| cell.merge == Merge::Restart);
            for cell in restarts {
                if continued(index, cell.start) {
                    self.restart_merge(cell.node, false)?;
                }
            }
        }
        Ok(())
    }

    /// Makes the rows from the row of the cell of `first` to that of `last` header rows when
    /// `repeat`, else rows that do not repeat together with the header rows below them, and
    /// gives the first paragraph of the first of them. Refused unless each row above them is a
    /// header row.
    pub(super) fn set_header_rows(
        &mut self,
        (first, last): (NodeKey, NodeKey),
        repeat: bool,
    ) -> Result<NodeKey, Refusal> {
        let (_, one, table) = self.cell_place(first)?;
        let (_, other, other_table) = self.cell_place(last)?;
        if table != other_table {
            return Err(Refusal::AcrossContainers);
        }
        check_unlocked(&self.part, table)?;
        let (from, to) = (one.min(other), one.max(other));
        let grid = self.grid(table);
        let headers = self.header_row_count(table);
        if from > headers {
            return Err(Refusal::InvalidValue);
        }
        let end = if repeat { to + 1 } else { headers.max(to + 1) };
        let rows = grid.get(from..end).ok_or(Refusal::NoSuchElement)?;
        for row in rows {
            check_unlocked(&self.part, row.node)?;
            if repeat {
                let properties = self.row_properties(row.node)?;
                self.set_child(properties, ROW_PROPERTIES, "tblHeader", &[])?;
            } else if let Some(properties) = w_child(&self.part, row.node, "trPr") {
                self.remove_children(properties, &["tblHeader"])?;
                self.remove_if_empty(properties)?;
            }
        }
        self.changes.record(BlockChange::Changed { node: table });
        (grid.get(from))
            .and_then(|row| self.row_paragraph(row))
            .ok_or(Refusal::NoSuchElement)
    }

    /// The number of rows at the top of the table `table` that repeat at the top of each page.
    pub(in crate::transaction) fn header_row_count(&self, table: NodeKey) -> usize {
        (self.grid(table).iter())
            .take_while(|row| self.is_header_row(row.node))
            .count()
    }

    /// Whether the row `row` repeats at the top of each page (`w:tblHeader` that is on).
    fn is_header_row(&self, row: NodeKey) -> bool {
        (w_child(&self.part, row, "trPr"))
            .and_then(|properties| w_child(&self.part, properties, "tblHeader"))
            .is_some_and(|mark| on_off::on_unless_off(self.part.attribute(mark, Some(W), "val")))
    }
}
