//! Delete Cells: a block of a table's cells deleted as Word's Delete Cells deletes it, with the
//! cells on its right moving left or the cells below it moving up, each keeping its width, or
//! with its whole rows or whole columns (**Cell deletion**).

use f_office_xml::NodeKey;

use super::super::super::markup::{check_removable, check_unlocked};
use super::super::super::{BlockChange, Refusal};
use super::super::Work;
use super::block::TablePart;
use super::regrid::{PlacedCell, PlacedRow, grid_lines, placed_rows};
use super::{GridBlock, Merge};

/// What Word's Delete Cells deletes and moves (**Cell deletion**).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CellDeletion {
    /// The cells go, and the cells on their right in their rows move left (Shift cells left).
    #[default]
    ShiftLeft,
    /// The cells go, and the cells below them in their columns move up, with empty cells at the
    /// bottom of the table in their place (Shift cells up).
    ShiftUp,
    /// The whole rows of the cells go (Delete entire row).
    EntireRows,
    /// The whole columns of the cells go (Delete entire column).
    EntireColumns,
}

impl CellDeletion {
    /// Every choice, in the order of Word's Delete Cells dialog.
    pub const ALL: [Self; 4] = [
        Self::ShiftLeft,
        Self::ShiftUp,
        Self::EntireRows,
        Self::EntireColumns,
    ];
}

/// Whether the cell `cell` lies between the sides `cut` across.
const fn within(cell: &PlacedCell, cut: (i64, i64)) -> bool {
    cell.left >= cut.0 && cell.right <= cut.1
}

impl Work<'_> {
    /// Deletes the block of cells from the cell of `first` to that of `last`, grown until every
    /// cell that it touches lies in it whole, as `deletion` says, and gives the paragraph where
    /// the caret goes.
    pub(super) fn delete_cells(
        &mut self,
        (first, last): (NodeKey, NodeKey),
        deletion: CellDeletion,
    ) -> Result<NodeKey, Refusal> {
        match deletion {
            CellDeletion::EntireRows => return self.delete_rows(first, last),
            CellDeletion::EntireColumns => return self.delete_columns(first, last),
            CellDeletion::ShiftLeft | CellDeletion::ShiftUp => {}
        }
        let block = self.table_block((first, last), TablePart::Cells)?;
        check_unlocked(&self.part, block.table)?;
        if block
            .grid
            .iter()
            .flat_map(|row| &row.cells)
            .any(|cell| cell.slot != cell.node)
        {
            return Err(Refusal::NotEditable);
        }
        for cell in block.cells() {
            check_removable(&self.part, cell.node)?;
        }
        let widths: Vec<i64> = (self.grid_columns(block.table).iter())
            .map(|(_, width)| *width)
            .collect();
        let lines = grid_lines(
            &widths,
            block
                .grid
                .iter()
                .map(|row| row.end() + row.after)
                .max()
                .unwrap_or(0),
        );
        let rows = placed_rows(&block.grid, &lines);
        let line = |index: usize| lines.get(index).copied().ok_or(Refusal::NoSuchElement);
        let cut = (line(block.columns.0)?, line(block.columns.1)?);
        if deletion == CellDeletion::ShiftUp {
            self.shift_cells_up(&block, rows, cut)
        } else {
            self.shift_cells_left(&block, rows, cut)
        }
    }

    /// Takes the cells between the sides `cut` out of the block's rows of `rows`, the places of
    /// the block's table, and moves the cells on their right left by the width between the
    /// sides. A row left without cells goes, and the table when none stays. Gives the paragraph
    /// of the cell that takes the block's first place, else of the cell before it.
    fn shift_cells_left(
        &mut self,
        block: &GridBlock,
        mut rows: Vec<PlacedRow>,
        cut: (i64, i64),
    ) -> Result<NodeKey, Refusal> {
        let gap = cut.1 - cut.0;
        for row in rows
            .get_mut(block.rows.0..=block.rows.1)
            .unwrap_or_default()
        {
            row.cells.retain(|cell| !within(cell, cut));
            for cell in row.cells.iter_mut().filter(|cell| cell.left >= cut.1) {
                cell.left -= gap;
                cell.right -= gap;
            }
        }
        let first_row = rows.get(block.rows.0);
        let taken = first_row
            .and_then(|row| row.cells.iter().find(|cell| cell.left == cut.0))
            .or_else(|| {
                first_row.and_then(|row| row.cells.iter().rev().find(|cell| cell.right <= cut.0))
            })
            .or_else(|| {
                rows.iter()
                    .skip(block.rows.0)
                    .chain(rows.iter().take(block.rows.0).rev())
                    .find_map(|row| row.cells.first())
            })
            .map(|cell| cell.node);
        let Some(caret) = taken.and_then(|cell| self.first_paragraph_within(cell)) else {
            return self.delete_table(block.table);
        };
        let (mut kept, empty): (Vec<PlacedRow>, Vec<PlacedRow>) =
            rows.into_iter().partition(|row| !row.cells.is_empty());
        for row in &empty {
            check_removable(&self.part, row.node)?;
            self.forget_paragraphs(row.node, caret);
            self.remove_with_comments(row.node)?;
        }
        self.regrid(block.table, &mut kept)?;
        self.changes
            .record(BlockChange::Changed { node: block.table });
        Ok(caret)
    }

    /// Takes the cells between the sides `cut` out of the block's rows of `rows`, the places of
    /// the block's table, and moves the cells between those sides in each row below them up by
    /// the block's rows, with new empty cells, copies of the block's first row's cells, at the
    /// bottom of the table. A cell below the block across one of its sides is refused. Gives
    /// the paragraph of the cell that takes the block's first place.
    fn shift_cells_up(
        &mut self,
        block: &GridBlock,
        mut rows: Vec<PlacedRow>,
        cut: (i64, i64),
    ) -> Result<NodeKey, Refusal> {
        let across =
            |cell: &PlacedCell| cell.left < cut.1 && cell.right > cut.0 && !within(cell, cut);
        if rows
            .iter()
            .skip(block.rows.0)
            .flat_map(|row| &row.cells)
            .any(across)
        {
            return Err(Refusal::InvalidValue);
        }
        let height = block.rows.1 - block.rows.0 + 1;
        let inside = |row: &PlacedRow| -> Vec<PlacedCell> {
            row.cells
                .iter()
                .filter(|cell| within(cell, cut))
                .copied()
                .collect()
        };
        let pattern = rows.get(block.rows.0).map_or_default(inside);
        let mut caret = None;
        for index in block.rows.0..rows.len() {
            let row_node = rows.get(index).ok_or(Refusal::NoSuchElement)?.node;
            let incoming = match rows.get(index + height) {
                Some(below) => {
                    let cells = inside(below);
                    for cell in &cells {
                        let count = self.part.child_count(row_node);
                        self.part.move_node(cell.node, row_node, count)?;
                    }
                    cells
                }
                None => self.empty_cells(row_node, &pattern)?,
            };
            if index == block.rows.0 {
                caret = incoming
                    .first()
                    .and_then(|cell| self.first_paragraph_within(cell.node));
            }
            let row = rows.get_mut(index).ok_or(Refusal::NoSuchElement)?;
            row.cells.retain(|cell| !within(cell, cut));
            row.cells.extend(incoming);
            row.cells.sort_by_key(|cell| cell.left);
        }
        self.regrid(block.table, &mut rows)?;
        self.changes
            .record(BlockChange::Changed { node: block.table });
        caret.ok_or(Refusal::NoSuchElement)
    }

    /// Adds to the end of the row `row` an empty cell for each cell of `pattern`, with its
    /// properties, the properties of its first paragraph and its width, and gives them placed
    /// as the cells of `pattern` are.
    fn empty_cells(
        &mut self,
        row: NodeKey,
        pattern: &[PlacedCell],
    ) -> Result<Vec<PlacedCell>, Refusal> {
        let mut made = Vec::with_capacity(pattern.len());
        for cell in pattern {
            let place = (row, self.part.child_count(row));
            let paragraph = self.new_cell(cell.node, place, false, Some(cell.right - cell.left))?;
            let node = self.part.parent(paragraph).ok_or(Refusal::NoSuchElement)?;
            made.push(PlacedCell {
                node,
                merge: Merge::None,
                ..*cell
            });
        }
        Ok(made)
    }
}
