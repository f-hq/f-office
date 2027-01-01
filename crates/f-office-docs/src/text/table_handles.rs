//! The handles that Word draws at a table of the body while the pointer is over it (**Table
//! handles**): the move handle, a square on the outside of the table's top left corner, which
//! moves the table; the resize handle, a square on the outside of its bottom right corner, which
//! resizes it; and the inserters, circles on the outside of its left side at the lines between
//! its rows and above its top at the lines between its columns, each of which adds a row or a
//! column at its line. They come from the frames of the table's cells on a page, as the table
//! lines do, so a table whose rows all split between pages offers none there. They also carry
//! the boxes of those cells, which the editor fills when they are selected and in which it finds
//! the part of the table under the pointer.

use std::collections::BTreeMap;

use super::table_lines::FramedCell;
use super::{TableLineKind, TextPlace, Texts};

/// A box on a page, in points: its left, top, right and bottom edges.
pub type HandleBox = (f64, f64, f64, f64);

/// An inserter of a table (**Table handles**): a circle on the outside of the table at one of
/// its lines, which adds a row below or above that line, or a column right or left of it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableInserter {
    /// Which way its line runs: a row line, between two rows or at the table's top or bottom,
    /// adds a row; a column line adds a column.
    pub kind: TableLineKind,
    /// Where its line lies: the y of a row line, or the x of a column line.
    pub at: f64,
    /// The box of its circle, centered on its line, outside the table.
    pub circle: HandleBox,
    /// A place in the cell before its line, above it or on its left, or for the line at the
    /// table's top or left edge, in the cell after it.
    pub cell: TextPlace,
    /// Whether the new row or column goes after the cell of `cell`, below it or on its right:
    /// false only for the line at the table's top or left edge.
    pub after: bool,
}

/// A cell of a table of the body on a page (**Table handles**): its **Cell frame** and a place in
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableCellBox {
    /// The box of its frame: the grid lines on its left and right, the top of its row and the
    /// bottom of its last row on the page.
    pub frame: HandleBox,
    /// The place at the start of its first line on the page.
    pub cell: TextPlace,
}

/// The handles of a table of the body on a page (**Table handles**), in points of the page.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableHandles {
    /// The index of the page, from 0.
    pub page: usize,
    /// The box of the table's grid on the page: the grid lines on its left and right, the top
    /// of its first row there and the bottom of its last.
    pub table: HandleBox,
    /// The box of the move handle: a square whose bottom right corner is the table's top left
    /// corner.
    pub move_handle: HandleBox,
    /// The box of the resize handle: a square whose top left corner is the table's bottom right
    /// corner.
    pub resize_handle: HandleBox,
    /// The inserters of rows, at the top of each row and at the bottom of the last, from the
    /// top.
    pub rows: Vec<TableInserter>,
    /// The inserters of columns, at the lines of the cells of the table's first row on the
    /// page, from the left.
    pub columns: Vec<TableInserter>,
    /// A place in the table's first cell on the page, which names the table to the commands
    /// that move and resize it.
    pub cell: TextPlace,
    /// The cells of the table that have a frame on the page, by their rows and then their
    /// columns.
    pub cells: Vec<TableCellBox>,
}

impl Texts {
    /// The handles of the tables of the body on page `page`, each handle `side` points across,
    /// in the order of the tables' starts. Empty for a page whose text map the viewer lacks.
    /// The handles of a page are built once for each side, until its lines change.
    pub(crate) fn table_handles(&self, page: usize, side: f64) -> Vec<TableHandles> {
        if let Some((built_for, handles)) = self.page_handles.borrow().get(&page)
            && *built_for == side.to_bits()
        {
            return handles.clone();
        }
        let handles = self.build_table_handles(page, side);
        (self.page_handles.borrow_mut()).insert(page, (side.to_bits(), handles.clone()));
        handles
    }

    /// The handles of the tables of the body on page `page`, built from its lines.
    fn build_table_handles(&self, page: usize, side: f64) -> Vec<TableHandles> {
        let mut tables: BTreeMap<usize, Vec<FramedCell<'_>>> = BTreeMap::new();
        for cell in self.framed_cells(page) {
            tables.entry(cell.place.table).or_default().push(cell);
        }
        tables
            .into_values()
            .filter_map(|cells| handles_of(page, &cells, side))
            .collect()
    }
}

/// The handles of the table whose framed cells on page `page` are `cells`, each `side` points
/// across.
fn handles_of(page: usize, cells: &[FramedCell<'_>], side: f64) -> Option<TableHandles> {
    let first = cells
        .iter()
        .min_by_key(|cell| (cell.place.row, cell.place.column))?;
    let fold = |(left, top, right, bottom): HandleBox, cell: &FramedCell<'_>| {
        let frame = cell.frame;
        (
            left.min(frame.left),
            top.min(frame.top),
            right.max(frame.right),
            bottom.max(frame.bottom),
        )
    };
    let start = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let table = cells.iter().fold(start, fold);
    let (left, top, right, bottom) = table;
    let half = side / 2.0;
    let mut ordered: Vec<&FramedCell<'_>> = cells.iter().collect();
    ordered.sort_by_key(|cell| (cell.place.row, cell.place.column));
    Some(TableHandles {
        page,
        table,
        move_handle: (left - side, top - side, left, top),
        resize_handle: (right, bottom, right + side, bottom + side),
        rows: row_inserters(cells, table, half),
        columns: column_inserters(cells, first, table, half),
        cell: first.start(),
        cells: ordered
            .into_iter()
            .map(|cell| TableCellBox {
                frame: (
                    cell.frame.left,
                    cell.frame.top,
                    cell.frame.right,
                    cell.frame.bottom,
                ),
                cell: cell.start(),
            })
            .collect(),
    })
}

/// The inserters of rows of the table whose framed cells are `cells` and whose grid has the box
/// `table`, with circles `half` points from their centers to their edges: one at the top of each
/// row, which adds a row below the row before it, or above the first row, and one at the bottom
/// of the last row.
fn row_inserters(cells: &[FramedCell<'_>], table: HandleBox, half: f64) -> Vec<TableInserter> {
    let mut rows: BTreeMap<usize, (f64, &FramedCell<'_>)> = BTreeMap::new();
    for cell in cells {
        let entry = rows.entry(cell.place.row).or_insert((cell.frame.top, cell));
        if (cell.frame.top, cell.place.column) < (entry.0, entry.1.place.column) {
            *entry = (cell.frame.top, cell);
        }
    }
    let x = table.0 - half;
    let inserter = |at: f64, cell: &FramedCell<'_>, after: bool| TableInserter {
        kind: TableLineKind::Row,
        at,
        circle: (x - half, at - half, x + half, at + half),
        cell: cell.start(),
        after,
    };
    let mut found = Vec::new();
    let mut before: Option<&FramedCell<'_>> = None;
    for (top, cell) in rows.values() {
        found.push(match before {
            Some(above) => inserter(*top, above, true),
            None => inserter(*top, cell, false),
        });
        before = Some(cell);
    }
    if let Some(last) = before {
        found.push(inserter(table.3, last, true));
    }
    found
}

/// The inserters of columns of the table whose framed cells are `cells`, whose first cell is
/// `first` and whose grid has the box `table`, with circles `half` points from their centers to
/// their edges: one at the left line of the first row's first cell, which adds a column on its
/// left, and one at the right line of each cell of that row, which adds a column on its right.
fn column_inserters(
    cells: &[FramedCell<'_>],
    first: &FramedCell<'_>,
    table: HandleBox,
    half: f64,
) -> Vec<TableInserter> {
    let mut row: Vec<&FramedCell<'_>> = (cells.iter())
        .filter(|cell| cell.place.row == first.place.row)
        .collect();
    row.sort_by(|a, b| a.frame.left.total_cmp(&b.frame.left));
    let y = table.1 - half;
    let inserter = |at: f64, cell: &FramedCell<'_>, after: bool| TableInserter {
        kind: TableLineKind::Column,
        at,
        circle: (at - half, y - half, at + half, y + half),
        cell: cell.start(),
        after,
    };
    let mut found: Vec<TableInserter> = row.first().map_or_else(Vec::new, |cell| {
        vec![inserter(cell.frame.left, cell, false)]
    });
    found.extend(
        row.iter()
            .map(|cell| inserter(cell.frame.right, cell, true)),
    );
    found
}

#[cfg(test)]
mod tests;
