//! Merge Cells: the cells of a block of a table become one cell, as Word's Merge Cells makes
//! them: the first cell of the block spans its columns, a vertical merge joins it to one cell of
//! each other row of the block, and the content of the block's cells stands in it in the order
//! of the text.

use f_office_xml::NodeKey;

use super::super::super::markup::{check_removable, check_unlocked, w_name};
use super::super::super::{BlockChange, GridSlot, Refusal, VerticalMerge};
use super::super::Work;
use super::block::{TablePart, cells_in};
use super::{GridCell, width_sum};
use crate::ns::W;

impl Work<'_> {
    /// Merges the block of cells from the cell of `first` to the cell of `last`, grown until
    /// every cell that it touches lies in it whole, into one cell, and gives its first
    /// paragraph. The first cell of the block's first row spans the block's columns and
    /// takes, after its own content, the content of each other cell of the block that holds
    /// more than one empty paragraph, in the order of the text, so that the texts of the cells
    /// stand on lines of their own; with more rows, it starts a vertical merge that the first
    /// cell of the block in each other row continues, spanning the same columns, with one empty
    /// paragraph. The block's other cells go. Each of these cells takes the width of the
    /// block's columns. A block of one cell, and one whose row leaves out a column of the block
    /// (`w:gridBefore` or `w:gridAfter`), are refused.
    pub(super) fn merge_cells(
        &mut self,
        first: NodeKey,
        last: NodeKey,
    ) -> Result<NodeKey, Refusal> {
        let block = self.table_block((first, last), TablePart::Cells)?;
        check_unlocked(&self.part, block.table)?;
        let cells: Vec<GridCell> = block.cells().into_iter().copied().collect();
        if cells.len() < 2 || cells.iter().any(|cell| cell.slot != cell.node) {
            return Err(Refusal::InvalidValue);
        }
        let span = block.columns.1 - block.columns.0;
        let rows: Vec<Vec<GridCell>> = (block.grid.get(block.rows.0..=block.rows.1))
            .unwrap_or_default()
            .iter()
            .map(|row| cells_in(row, block.columns).copied().collect())
            .collect();
        for row in &rows {
            let spanned: usize = row.iter().map(|cell| cell.span).sum();
            if row.first().map(|cell| cell.start) != Some(block.columns.0) || spanned != span {
                return Err(Refusal::InvalidValue);
            }
        }
        for cell in &cells {
            check_unlocked(&self.part, cell.node)?;
        }
        let target = cells.first().ok_or(Refusal::NoSuchElement)?.node;
        self.gather_content(target, &cells)?;
        let caret = self
            .first_paragraph_within(target)
            .ok_or(Refusal::NoSuchElement)?;
        let widths: Vec<i64> = (self.grid_columns(block.table).iter())
            .map(|(_, width)| *width)
            .collect();
        let width = width_sum(&widths, block.columns);
        let tall = rows.len() > 1;
        for (index, row) in rows.iter().enumerate() {
            let Some((kept, gone)) = row.split_first() else {
                continue;
            };
            for cell in gone {
                check_removable(&self.part, cell.node)?;
                self.forget_paragraphs(cell.node, caret);
                self.remove(cell.node)?;
            }
            let merge = match (tall, index) {
                (false, _) => VerticalMerge::None,
                (true, 0) => VerticalMerge::Restart,
                (true, _) => VerticalMerge::Continue,
            };
            if index > 0 {
                self.empty_cell(kept.node, caret)?;
            }
            self.set_slot(kept.node, &GridSlot::new(Some(kept.node), span, merge))?;
            self.set_cell_width(kept.node, width)?;
            // The cell that stays takes content or loses it: its story changes.
            self.changes
                .record(BlockChange::Changed { node: kept.node });
        }
        self.changes
            .record(BlockChange::Changed { node: block.table });
        Ok(caret)
    }

    /// Moves the content of each cell of `cells` after the first, the cell `target`, that holds
    /// more than one empty paragraph to the end of `target`, in their order; the empty
    /// paragraph of `target` goes when another cell's content takes its place.
    fn gather_content(&mut self, target: NodeKey, cells: &[GridCell]) -> Result<(), Refusal> {
        let mut empty_target = self.empty_paragraph_of(target);
        for cell in cells.iter().skip(1) {
            if self.empty_paragraph_of(cell.node).is_some() {
                continue;
            }
            let content = self.cell_content(cell.node);
            for node in content {
                let count = self.part.child_count(target);
                self.part.move_node(node, target, count)?;
            }
            if let Some(paragraph) = empty_target.take() {
                let to = self
                    .first_paragraph_within(target)
                    .filter(|first| *first != paragraph)
                    .or_else(|| self.later_paragraph(target, paragraph))
                    .ok_or(Refusal::NoSuchElement)?;
                self.forget_paragraphs(paragraph, to);
                self.remove(paragraph)?;
            }
            if self.first_paragraph_within(cell.node).is_none() {
                self.add_empty_paragraph(cell.node)?;
            }
        }
        Ok(())
    }

    /// The paragraph of `target` after `paragraph` among its children.
    fn later_paragraph(&self, target: NodeKey, paragraph: NodeKey) -> Option<NodeKey> {
        (self.part.children(target))
            .skip_while(|child| *child != paragraph)
            .skip(1)
            .find_map(|child| self.first_paragraph_within(child))
    }

    /// The children of the cell `cell` that hold its content: all of them but its properties
    /// (`w:tcPr`) and the text between elements.
    pub(super) fn cell_content(&self, cell: NodeKey) -> Vec<NodeKey> {
        (self.part.children(cell))
            .filter(|child| self.part.name(*child).is_some() && !self.part.is(*child, W, "tcPr"))
            .collect()
    }

    /// The one paragraph of the cell `cell` when its content is that paragraph alone and the
    /// paragraph holds nothing but its own properties.
    pub(super) fn empty_paragraph_of(&self, cell: NodeKey) -> Option<NodeKey> {
        let content = self.cell_content(cell);
        let [paragraph] = content.as_slice() else {
            return None;
        };
        let empty = self.part.is(*paragraph, W, "p")
            && (self.part.children(*paragraph))
                .all(|child| self.part.name(child).is_none() || self.part.is(child, W, "pPr"));
        empty.then_some(*paragraph)
    }

    /// Takes the content of the cell `cell` away, with the places within it moving to the
    /// start of `to`, and leaves one empty paragraph, which keeps the properties of its first
    /// paragraph when that is empty.
    fn empty_cell(&mut self, cell: NodeKey, to: NodeKey) -> Result<(), Refusal> {
        if self.empty_paragraph_of(cell).is_some() {
            return Ok(());
        }
        for node in self.cell_content(cell) {
            self.forget_paragraphs(node, to);
            self.remove(node)?;
        }
        self.add_empty_paragraph(cell)
    }

    /// Adds an empty paragraph at the end of the cell `cell`.
    pub(super) fn add_empty_paragraph(&mut self, cell: NodeKey) -> Result<(), Refusal> {
        let markup = format!("<{}/>", w_name(&self.part, cell, "p")?);
        let count = self.part.child_count(cell);
        self.part.replace_children(cell, count..count, &markup)?;
        Ok(())
    }
}
