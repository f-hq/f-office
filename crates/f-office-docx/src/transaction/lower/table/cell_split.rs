//! Split Cells: each cell of a block of a table's cells, or the one cell that the block merges
//! into first, split into cells across and down, as Word's Split Cells splits it. The new cells
//! across share the cell's width, and the table's grid takes their sides; a cell of one row gets
//! new rows below it, over which the other cells of its row are merged down, and a vertically
//! merged cell shares its rows among its new cells.

use f_office_xml::NodeKey;

use super::super::super::markup::{check_unlocked, index_in_parent};
use super::super::super::{BlockChange, GridSlot, Refusal, VerticalMerge};
use super::super::Work;
use super::block::{TablePart, cells_in, merge_rows};
use super::regrid::{PlacedCell, PlacedRow, grid_lines, placed_rows};
use super::{GridBlock, GridRow, Merge};
use crate::ns::W;
use crate::params::{MAX_EDIT_TABLE_COLUMNS, MAX_EDIT_TABLE_ROWS, MIN_EDIT_TABLE_COLUMN_WIDTH};

/// A cell of a block that Split Cells splits: the rows of its vertical merge, from the first to
/// the last, and the columns of the grid that it spans, from the first to the one after the
/// last.
#[derive(Clone, Copy, Debug)]
struct Whole {
    rows: (usize, usize),
    columns: (usize, usize),
}

impl Whole {
    /// The number of its rows.
    const fn height(&self) -> usize {
        self.rows.1 - self.rows.0 + 1
    }
}

/// The cells of `block` that Split Cells splits, each with its whole merge: the cells of its
/// rows that start a vertical merge or take part in none.
fn wholes(block: &GridBlock) -> Vec<Whole> {
    let mut found = Vec::new();
    for index in block.rows.0..=block.rows.1 {
        let Some(row) = block.grid.get(index) else {
            continue;
        };
        for cell in cells_in(row, block.columns).filter(|cell| cell.merge != Merge::Continue) {
            found.push(Whole {
                rows: merge_rows(&block.grid, index, cell),
                columns: (cell.start, cell.end()),
            });
        }
    }
    found
}

/// The widths of `count` cells that share `width` twips equally, the twips that the share
/// leaves going one each to the first of them; none when a share is narrower than the least
/// width of a column.
fn shares(width: i64, count: usize) -> Option<Vec<i64>> {
    let parts = i64::try_from(count).ok().filter(|parts| *parts > 0)?;
    let (share, left) = (width / parts, width % parts);
    (share >= MIN_EDIT_TABLE_COLUMN_WIDTH).then(|| {
        (0..parts)
            .map(|index| share + i64::from(index < left))
            .collect()
    })
}

impl Work<'_> {
    /// Splits each cell of the block of cells from the cell of `first` to that of `last`, grown
    /// until every cell that it touches lies in it whole, or the one cell that its cells merge
    /// into first when `merge`, into `columns` cells across and `rows` down, and gives the first
    /// paragraph of the first cell.
    pub(super) fn split_cells(
        &mut self,
        (first, last): (NodeKey, NodeKey),
        (columns, rows): (usize, usize),
        merge: bool,
    ) -> Result<NodeKey, Refusal> {
        if columns == 0
            || rows == 0
            || columns > MAX_EDIT_TABLE_COLUMNS
            || rows > MAX_EDIT_TABLE_ROWS
        {
            return Err(Refusal::InvalidValue);
        }
        let mut block = self.table_block((first, last), TablePart::Cells)?;
        check_unlocked(&self.part, block.table)?;
        if (block.grid.iter().flat_map(|row| &row.cells)).any(|cell| cell.slot != cell.node) {
            return Err(Refusal::NotEditable);
        }
        if merge && block.cells().len() > 1 {
            let merged = self.merge_cells(first, last)?;
            let cell = self.ancestor(merged, "tc").ok_or(Refusal::NoSuchElement)?;
            block = self.table_block((cell, cell), TablePart::Cells)?;
        }
        let mut wholes = wholes(&block);
        let first_cell = (wholes.first())
            .and_then(|whole| block.grid.get(whole.rows.0)?.starting_at(whole.columns.0))
            .map(|cell| cell.node)
            .ok_or(Refusal::NoSuchElement)?;
        if rows > 1 {
            self.split_rows_down(&block, &mut wholes, rows)?;
        }
        let grid = self.grid(block.table);
        let widths: Vec<i64> = (self.grid_columns(block.table).iter())
            .map(|(_, width)| *width)
            .collect();
        let count = (grid.iter())
            .map(|row| row.end() + row.after)
            .max()
            .unwrap_or(0);
        let lines = grid_lines(&widths, count);
        let mut placed = placed_rows(&grid, &lines);
        for whole in &wholes {
            let sides = (
                lines
                    .get(whole.columns.0)
                    .copied()
                    .ok_or(Refusal::NoSuchElement)?,
                lines
                    .get(whole.columns.1)
                    .copied()
                    .ok_or(Refusal::NoSuchElement)?,
            );
            let cells = self.split_whole(&mut placed, *whole, sides, (columns, rows))?;
            if let Some((from, _)) = cells.split_first() {
                self.share_content(*from, cells.get(1..).unwrap_or_default())?;
                self.changes.record(BlockChange::Changed { node: *from });
            }
        }
        self.regrid(block.table, &mut placed)?;
        self.changes
            .record(BlockChange::Changed { node: block.table });
        self.first_paragraph_within(first_cell)
            .ok_or(Refusal::NoSuchElement)
    }

    /// Gives each cell of `wholes`, which are cells of one row each in the rows of `block`,
    /// `rows - 1` new rows below its row, as the rows of its merge: each row of the block gets
    /// the new rows, in which each cell of `wholes` has a cell of its own and each other cell of
    /// the row goes on with a vertical merge that the row's cell starts. Refused unless every
    /// cell of `wholes` has the same number of rows, which `rows` divides, or has one row.
    fn split_rows_down(
        &mut self,
        block: &GridBlock,
        wholes: &mut [Whole],
        rows: usize,
    ) -> Result<(), Refusal> {
        let height = wholes.first().map_or(1, Whole::height);
        if wholes.iter().any(|whole| whole.height() != height) {
            return Err(Refusal::InvalidValue);
        }
        if height > 1 {
            return if height.is_multiple_of(rows) {
                Ok(())
            } else {
                Err(Refusal::InvalidValue)
            };
        }
        let added = (block.rows.1 - block.rows.0 + 1) * (rows - 1);
        if block.grid.len() + added > MAX_EDIT_TABLE_ROWS {
            return Err(Refusal::InvalidValue);
        }
        for index in (block.rows.0..=block.rows.1).rev() {
            let row = block.grid.get(index).ok_or(Refusal::NoSuchElement)?;
            self.split_row_down(row, block.columns, rows - 1)?;
        }
        for whole in wholes.iter_mut() {
            let top = whole.rows.0 + (whole.rows.0 - block.rows.0) * (rows - 1);
            whole.rows = (top, top + rows - 1);
        }
        Ok(())
    }

    /// Adds `count` rows below the row `row`, copies of it: each cell of `row` within the
    /// columns `columns` has an empty cell of its own in each, and each other cell goes on with
    /// a vertical merge into them, which it starts when it takes part in none.
    fn split_row_down(
        &mut self,
        row: &GridRow,
        columns: (usize, usize),
        count: usize,
    ) -> Result<(), Refusal> {
        let parent = self.part.parent(row.node).ok_or(Refusal::NoSuchElement)?;
        let at = index_in_parent(&self.part, row.node).ok_or(Refusal::NoSuchElement)? + 1;
        for offset in 0..count {
            let new = self.new_row(row.node, parent, at + offset)?;
            for cell in &row.cells {
                let own = cell.start >= columns.0 && cell.end() <= columns.1;
                let place = (new, self.part.child_count(new));
                let paragraph = self.new_cell(cell.node, place, !own, None)?;
                if cell.span > 1 {
                    let made = self.part.parent(paragraph).ok_or(Refusal::NoSuchElement)?;
                    let merge = if own {
                        VerticalMerge::None
                    } else {
                        VerticalMerge::Continue
                    };
                    self.set_slot(made, &GridSlot::new(Some(made), cell.span, merge))?;
                }
            }
        }
        let starts = (row.cells.iter()).filter(|cell| {
            cell.merge == Merge::None && !(cell.start >= columns.0 && cell.end() <= columns.1)
        });
        for cell in starts {
            let slot = GridSlot::new(Some(cell.node), cell.span, VerticalMerge::Restart);
            self.set_slot(cell.node, &slot)?;
        }
        Ok(())
    }

    /// Splits the cell `whole`, whose sides across are `sides`, in the rows `placed` of its
    /// table into `columns` cells across and `rows` down: its rows go into `rows` groups, each
    /// a vertical merge of its own, and the cell of each of its rows into `columns` cells that
    /// share its width, new cells after it with its properties. Gives the first cell of each new
    /// cell, in the order of the text.
    fn split_whole(
        &mut self,
        placed: &mut [PlacedRow],
        whole: Whole,
        sides: (i64, i64),
        (columns, rows): (usize, usize),
    ) -> Result<Vec<NodeKey>, Refusal> {
        let widths = shares(sides.1 - sides.0, columns).ok_or(Refusal::InvalidValue)?;
        let group = whole.height() / rows;
        let mut tops = vec![Vec::with_capacity(columns); rows];
        for (offset, index) in (whole.rows.0..=whole.rows.1).enumerate() {
            let merge = match (group, offset % group.max(1)) {
                (1, _) => Merge::None,
                (_, 0) => Merge::Restart,
                _ => Merge::Continue,
            };
            let row = placed.get_mut(index).ok_or(Refusal::NoSuchElement)?;
            let at = (row.cells.iter())
                .position(|cell| cell.left == sides.0 && cell.right == sides.1)
                .ok_or(Refusal::NoSuchElement)?;
            let original = *row.cells.get(at).ok_or(Refusal::NoSuchElement)?;
            let mut made = Vec::with_capacity(columns);
            let mut left = sides.0;
            for (part, width) in widths.iter().enumerate() {
                let node = if part == 0 {
                    original.node
                } else {
                    let index = index_in_parent(&self.part, original.node)
                        .ok_or(Refusal::NoSuchElement)?
                        + part;
                    let paragraph =
                        self.new_cell(original.node, (row.node, index), false, Some(*width))?;
                    self.part.parent(paragraph).ok_or(Refusal::NoSuchElement)?
                };
                made.push(PlacedCell {
                    node,
                    left,
                    right: left + width,
                    merge,
                });
                left += width;
            }
            if let Some(width) = widths.first() {
                self.set_cell_width(original.node, *width)?;
            }
            if offset % group.max(1) == 0
                && let Some(tops) = tops.get_mut(offset / group.max(1))
            {
                tops.extend(made.iter().map(|cell| cell.node));
            }
            row.cells.splice(at..=at, made);
        }
        Ok(tops.into_iter().flatten().collect())
    }

    /// Moves the content of the cell `from` after its first block to the cells `cells`, one
    /// block each in their order, the last cell taking the rest, in place of the one empty
    /// paragraph of a cell that takes content; a cell whose last block is no paragraph gets an
    /// empty one after it.
    fn share_content(&mut self, from: NodeKey, cells: &[NodeKey]) -> Result<(), Refusal> {
        let content = self.cell_content(from);
        let Some(last) = cells.len().checked_sub(1) else {
            return Ok(());
        };
        let mut filled: Vec<NodeKey> = Vec::new();
        for (index, node) in content.iter().skip(1).enumerate() {
            let Some(cell) = cells.get(index.min(last)).copied() else {
                continue;
            };
            let empty = if filled.contains(&cell) {
                None
            } else {
                filled.push(cell);
                self.empty_paragraph_of(cell)
            };
            let count = self.part.child_count(cell);
            self.part.move_node(*node, cell, count)?;
            let to = (self.paragraphs_within(cell).into_iter())
                .find(|paragraph| Some(*paragraph) != empty);
            if let (Some(paragraph), Some(to)) = (empty, to) {
                self.forget_paragraphs(paragraph, to);
                self.remove(paragraph)?;
            }
        }
        for cell in std::iter::once(&from).chain(cells) {
            let ends_in_paragraph =
                (self.cell_content(*cell).last()).is_some_and(|block| self.part.is(*block, W, "p"));
            if !ends_in_paragraph {
                self.add_empty_paragraph(*cell)?;
            }
        }
        Ok(())
    }
}
