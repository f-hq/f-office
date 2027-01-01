//! The grid of a table made again from the places of its cells, as Word keeps a table's grid
//! when its cells move across or split: each cell keeps its width in twips, and the grid
//! (`w:tblGrid`) has a line at each side of each cell and at the start of each row, so that each
//! cell spans the columns between its sides (`w:gridSpan`) and each row leaves out the columns
//! before its first cell and after its last (`w:gridBefore`, `w:gridAfter`). A vertical merge
//! (`w:vMerge`) whose cells no longer have the same sides ends where they stop meeting.

use f_office_xml::NodeKey;

use super::super::super::{GridSlot, Refusal};
use super::super::Work;
use super::{GridRow, Merge};
use crate::params::MAX_EDIT_TABLE_COLUMNS;

/// A cell of a row placed across in twips from the table's left edge: its element, its left
/// and right sides and its part in a vertical merge.
#[derive(Clone, Copy, Debug)]
pub(super) struct PlacedCell {
    /// The `w:tc` element.
    pub(super) node: NodeKey,
    /// Its left side.
    pub(super) left: i64,
    /// Its right side.
    pub(super) right: i64,
    /// Its part in a vertical merge.
    pub(super) merge: Merge,
}

impl PlacedCell {
    /// Whether it has the same sides as `other`.
    const fn meets(&self, other: &Self) -> bool {
        self.left == other.left && self.right == other.right
    }
}

/// A row placed across in twips from the table's left edge: its element, the place where its
/// cells start and its cells from left to right.
#[derive(Clone, Debug)]
pub(super) struct PlacedRow {
    /// The `w:tr` element.
    pub(super) node: NodeKey,
    /// The left side of its first cell, after the columns that it leaves out.
    pub(super) left: i64,
    /// Its cells from left to right.
    pub(super) cells: Vec<PlacedCell>,
}

/// The place across in twips of each line of a grid whose columns have the widths `widths`,
/// from the table's left edge to `count` lines; a line beyond the grid's columns lies where
/// the last one does.
pub(super) fn grid_lines(widths: &[i64], count: usize) -> Vec<i64> {
    let mut lines = Vec::with_capacity(count + 1);
    let mut at = 0_i64;
    lines.push(at);
    for index in 0..count {
        at = at.saturating_add(widths.get(index).copied().unwrap_or(0));
        lines.push(at);
    }
    lines
}

/// The rows of `grid` placed across by the places `lines` of the lines of its grid.
pub(super) fn placed_rows(grid: &[GridRow], lines: &[i64]) -> Vec<PlacedRow> {
    let line = |index: usize| {
        lines
            .get(index)
            .or_else(|| lines.last())
            .copied()
            .unwrap_or(0)
    };
    (grid.iter())
        .map(|row| PlacedRow {
            node: row.node,
            left: line(row.before),
            cells: (row.cells.iter())
                .map(|cell| PlacedCell {
                    node: cell.node,
                    left: line(cell.start),
                    right: line(cell.end()),
                    merge: cell.merge,
                })
                .collect(),
        })
        .collect()
}

/// Ends each vertical merge of `rows` whose cells no longer meet: a cell that goes on with a
/// merge starts one when the row above has no cell in a merge with its sides, and a cell that
/// starts a merge takes part in none when the row below has no cell with its sides that goes on
/// with it.
fn mend_merges(rows: &mut [PlacedRow]) {
    let mut above: Vec<PlacedCell> = Vec::new();
    for row in rows.iter_mut() {
        for cell in &mut row.cells {
            let goes_on = above
                .iter()
                .any(|top| top.meets(cell) && top.merge != Merge::None);
            if cell.merge == Merge::Continue && !goes_on {
                cell.merge = Merge::Restart;
            }
        }
        above.clone_from(&row.cells);
    }
    let mut below: Vec<PlacedCell> = Vec::new();
    for row in rows.iter_mut().rev() {
        for cell in &mut row.cells {
            let continued = below
                .iter()
                .any(|under| under.meets(cell) && under.merge == Merge::Continue);
            if cell.merge == Merge::Restart && !continued {
                cell.merge = Merge::None;
            }
        }
        below.clone_from(&row.cells);
    }
}

impl Work<'_> {
    /// Gives `table` the grid of the places of the cells of `rows`, one for each of its rows:
    /// a column between each two neighboring sides of the cells and starts of the rows, each
    /// row's cells in their order over the columns between their sides, and the columns
    /// before its first cell and after its last left out. A vertical merge whose cells no
    /// longer meet ends, and the cells of a row that `rows` does not name go. A cell of no
    /// width, and a grid of more columns than an edit makes, are refused.
    pub(super) fn regrid(&mut self, table: NodeKey, rows: &mut [PlacedRow]) -> Result<(), Refusal> {
        mend_merges(rows);
        let mut lines: Vec<i64> = Vec::new();
        for row in rows.iter() {
            lines.push(row.left);
            lines.extend(row.cells.iter().flat_map(|cell| [cell.left, cell.right]));
        }
        lines.sort_unstable();
        lines.dedup();
        let widths = (lines.iter().zip(lines.iter().skip(1)))
            .map(|(left, right)| u32::try_from(right - left).map_err(|_| Refusal::InvalidValue))
            .collect::<Result<Vec<u32>, Refusal>>()?;
        if widths.is_empty() || widths.len() > MAX_EDIT_TABLE_COLUMNS {
            return Err(Refusal::InvalidValue);
        }
        self.set_grid_columns(table, &widths)?;
        let place = |at: i64| lines.binary_search(&at).map_err(|_| Refusal::InvalidValue);
        for row in rows.iter() {
            let before = place(row.left)?;
            let mut slots = Vec::with_capacity(row.cells.len());
            let mut end = before;
            for cell in &row.cells {
                let (start, stop) = (place(cell.left)?, place(cell.right)?);
                if stop <= start || start != end {
                    return Err(Refusal::InvalidValue);
                }
                slots.push(GridSlot::new(
                    Some(cell.node),
                    stop - start,
                    cell.merge.public(),
                ));
                end = stop;
            }
            self.set_row_grid(row.node, (before, widths.len() - end), &slots)?;
        }
        Ok(())
    }
}
