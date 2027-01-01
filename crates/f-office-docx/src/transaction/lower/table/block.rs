//! The block of a table's cells that a selection takes (**Cell block**): the cells between two
//! corners, grown until every cell that it touches lies in it whole, or the whole rows, the
//! whole columns or the whole table of the corners (**Table part**), which the edits of a
//! selection of cells change and which says what the selection is.

use f_office_xml::NodeKey;

use super::super::super::Refusal;
use super::super::Work;
use super::{GridBlock, GridCell, GridRow, Merge, overlap};

/// The part of a table that a selection of its cells takes (**Table part**).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TablePart {
    /// The cells between two corners, grown until every cell that they touch lies among them
    /// whole: across the columns that it spans and down the rows of its vertical merge.
    #[default]
    Cells,
    /// The whole rows of the corners, from the row of one to the row of the other.
    Rows,
    /// The whole columns of the corners, from the first column of the grid that one spans to
    /// the last column that the other spans, grown across the columns of every cell that they
    /// touch.
    Columns,
    /// The whole table.
    Table,
}

/// A block of a table's cells (**Cell block**): rows of the table's grid and columns of the
/// grid, with the cells that lie in them, and what part of the table it is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CellBlock {
    /// The table (`w:tbl`).
    pub table: NodeKey,
    /// The indexes of its first and its last row among the rows of the table, from 0.
    pub rows: (usize, usize),
    /// Its first column of the grid and the column after its last, from 0.
    pub columns: (usize, usize),
    /// Its cells (`w:tc`), row after row, each row's from left to right.
    pub cells: Vec<NodeKey>,
    /// The part of the table that it takes: [`TablePart::Table`] when it holds every cell of
    /// the table, [`TablePart::Rows`] when it holds every cell of its rows,
    /// [`TablePart::Columns`] when it holds a cell of every row and every cell of its columns,
    /// and else [`TablePart::Cells`].
    pub part: TablePart,
}

/// The rows of the vertical merge of the cell `cell` of the row `row` of `grid`: from the row
/// of the cell that starts the merge to the row of its last cell that continues it. A cell in no
/// merge is in its own row only.
pub(super) fn merge_rows(grid: &[GridRow], row: usize, cell: &GridCell) -> (usize, usize) {
    let in_column = |index: usize| {
        grid.get(index)
            .and_then(|other| other.starting_at(cell.start))
    };
    let mut top = row;
    while in_column(top).is_some_and(|known| known.merge == Merge::Continue)
        && top > 0
        && in_column(top - 1).is_some()
    {
        top -= 1;
    }
    let mut bottom = row;
    if cell.merge != Merge::None {
        while in_column(bottom + 1).is_some_and(|known| known.merge == Merge::Continue) {
            bottom += 1;
        }
    }
    (top, bottom)
}

/// The part of a table that a block takes, which holds a cell of every row of the table when
/// `every_row` and every cell of its rows when `whole_rows`.
const fn part_taken(every_row: bool, whole_rows: bool) -> TablePart {
    match (every_row, whole_rows) {
        (true, true) => TablePart::Table,
        (false, true) => TablePart::Rows,
        (true, false) => TablePart::Columns,
        (false, false) => TablePart::Cells,
    }
}

/// The cells of `row` that lie in the columns `columns`, in part or whole.
pub(super) fn cells_in(row: &GridRow, columns: (usize, usize)) -> impl Iterator<Item = &GridCell> {
    (row.cells.iter()).filter(move |cell| overlap((cell.start, cell.end()), columns) > 0)
}

impl GridBlock {
    /// The block grown until every cell that it touches lies in it whole: across the columns
    /// that the cell spans and, when `down`, down the rows of its vertical merge.
    fn grown(mut self, down: bool) -> Self {
        loop {
            let before = (self.rows, self.columns);
            for index in self.rows.0..=self.rows.1 {
                let Some(row) = self.grid.get(index) else {
                    continue;
                };
                for cell in cells_in(row, self.columns) {
                    self.columns = (
                        self.columns.0.min(cell.start),
                        self.columns.1.max(cell.end()),
                    );
                    if down {
                        let (top, bottom) = merge_rows(&self.grid, index, cell);
                        self.rows = (self.rows.0.min(top), self.rows.1.max(bottom));
                    }
                }
            }
            if (self.rows, self.columns) == before {
                return self;
            }
        }
    }

    /// The number of columns of the table's grid: the end of its longest row.
    fn width(&self) -> usize {
        (self.grid.iter())
            .map(|row| row.end() + row.after)
            .max()
            .unwrap_or(0)
    }

    /// The block's cells, row after row, each row's from left to right.
    pub(super) fn cells(&self) -> Vec<&GridCell> {
        (self.grid.get(self.rows.0..=self.rows.1))
            .unwrap_or_default()
            .iter()
            .flat_map(|row| cells_in(row, self.columns))
            .collect()
    }

    /// The part of the table that the block takes.
    fn part(&self) -> TablePart {
        let rows = (self.grid.get(self.rows.0..=self.rows.1)).unwrap_or_default();
        let whole_rows = rows.iter().all(|row| {
            row.cells
                .iter()
                .all(|cell| overlap((cell.start, cell.end()), self.columns) == cell.span)
        });
        let every_row = self.rows.0 == 0 && self.rows.1 + 1 >= self.grid.len();
        part_taken(every_row, whole_rows)
    }

    /// The block as the public **Cell block**.
    fn public(&self) -> CellBlock {
        CellBlock {
            table: self.table,
            rows: self.rows,
            columns: self.columns,
            cells: self.cells().iter().map(|cell| cell.node).collect(),
            part: self.part(),
        }
    }
}

impl Work<'_> {
    /// The cells that hold `first` and `last` in one table: their innermost cells, or for a
    /// place in a table within a cell of the other's table, the cell of that table that holds
    /// it.
    fn corner_cells(&self, first: NodeKey, last: NodeKey) -> Result<(NodeKey, NodeKey), Refusal> {
        let cells = |node: NodeKey| {
            let mut found = Vec::new();
            let mut at = self.ancestor(node, "tc");
            while let Some(cell) = at {
                found.push(cell);
                at = self
                    .part
                    .parent(cell)
                    .and_then(|row| self.ancestor(row, "tc"));
            }
            found
        };
        let (ones, others) = (cells(first), cells(last));
        if ones.is_empty() || others.is_empty() {
            return Err(Refusal::NoSuchElement);
        }
        for one in &ones {
            let table = self.ancestor(*one, "tbl");
            if let Some(other) =
                (others.iter()).find(|other| self.ancestor(**other, "tbl") == table)
            {
                return Ok((*one, *other));
            }
        }
        Err(Refusal::AcrossContainers)
    }

    /// The block of the table's cells from the cell of `first` to the cell of `last` that
    /// `part` takes, whose grid it reads once: for [`TablePart::Cells`] grown until every cell
    /// that it touches lies in it whole.
    pub(super) fn table_block(
        &self,
        (first, last): (NodeKey, NodeKey),
        part: TablePart,
    ) -> Result<GridBlock, Refusal> {
        let corners = self.corner_cells(first, last)?;
        self.corner_block(corners, part)
    }

    /// The block of the table's cells from the cell `first` to the cell `last` of one table
    /// that `part` takes, as [`Work::table_block`] gives it.
    fn corner_block(
        &self,
        (first, last): (NodeKey, NodeKey),
        part: TablePart,
    ) -> Result<GridBlock, Refusal> {
        let block = self.grid_block(first, last)?;
        let every_row = (0, block.grid.len().saturating_sub(1));
        Ok(match part {
            TablePart::Cells => block.grown(true),
            TablePart::Rows => {
                let columns = (0, block.width());
                GridBlock { columns, ..block }
            }
            TablePart::Columns => GridBlock {
                rows: every_row,
                ..block
            }
            .grown(false),
            TablePart::Table => {
                let columns = (0, block.width());
                GridBlock {
                    rows: every_row,
                    columns,
                    ..block
                }
            }
        })
    }

    /// The block of the table's cells from the cell of `first` to the cell of `last` that
    /// `part` takes, as the public **Cell block**.
    pub(in crate::transaction) fn cell_block(
        &self,
        first: NodeKey,
        last: NodeKey,
        part: TablePart,
    ) -> Result<CellBlock, Refusal> {
        let (one, other) = self.corner_cells(first, last)?;
        if one == other
            && part == TablePart::Cells
            && let Some(block) = self.lone_cell_block(one)?
        {
            return Ok(block);
        }
        self.corner_block((one, other), part)
            .map(|block| block.public())
    }

    /// The block of the one cell `cell` when no vertical merge takes it: the cell alone in the
    /// columns that it spans, which its own row gives without the grid of its table. None for a
    /// cell of a vertical merge, whose block grows down the rows of the merge.
    fn lone_cell_block(&self, cell: NodeKey) -> Result<Option<CellBlock>, Refusal> {
        let row = self.ancestor(cell, "tr").ok_or(Refusal::NoSuchElement)?;
        let table = self.ancestor(row, "tbl").ok_or(Refusal::NoSuchElement)?;
        let cells = self.grid_row(row).cells;
        let known = (cells.iter())
            .find(|known| known.node == cell)
            .ok_or(Refusal::NoSuchElement)?;
        if known.merge != Merge::None {
            return Ok(None);
        }
        let rows = self.wrapped(table, "tr");
        let index = (rows.iter())
            .position(|(node, _)| *node == row)
            .ok_or(Refusal::NoSuchElement)?;
        Ok(Some(CellBlock {
            table,
            rows: (index, index),
            columns: (known.start, known.end()),
            cells: vec![cell],
            part: part_taken(rows.len() == 1, cells.len() == 1),
        }))
    }
}
