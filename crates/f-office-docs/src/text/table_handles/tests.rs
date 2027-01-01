//! The handles of a table, from the frames of its cells: the move and resize squares on its
//! corners and the inserters of rows and columns on its lines, as Word draws them around a table
//! while the pointer is over it.

use f_office::{CellFrame, CellPlace, LineTextEnd, TextLine, TextStory};

use super::super::Texts;
use super::super::tests::{line, paragraph, pt};
use super::{TableHandles, TableInserter};
use crate::TableLineKind;

/// A line of the empty paragraph `paragraph` of the body in the cell at `row` and `column` of
/// table `table`, whose frame lies between the grid lines `sides` and from `top` down to
/// `bottom`.
fn framed(
    (table, paragraph): (usize, usize),
    (row, column): (usize, usize),
    sides: (i64, i64),
    (top, bottom): (i64, i64),
) -> TextLine {
    TextLine {
        column: (pt(sides.0 + 5), pt(sides.1 - 5)),
        cell: Some(CellPlace { table, row, column }),
        cell_frame: Some(CellFrame::new(
            (pt(sides.0), pt(sides.1)),
            (pt(top), pt(bottom)),
            1,
            pt(2),
        )),
        ..line(
            (TextStory::Body, paragraph),
            &[],
            (sides.0 + 5, top + 2),
            LineTextEnd::Paragraph,
        )
    }
}

/// A table of two rows from 100 to 130 and to 160 points and of two columns from 72 to 172 and
/// to 300 points, and a second table of one cell below it, one empty paragraph in each cell.
fn tables() -> Texts {
    let mut texts = Texts::new(1);
    texts.set_story(TextStory::Body, (0..5).map(|_| paragraph("")).collect());
    texts.set_page(
        0,
        &[
            framed((1, 0), (1, 1), (72, 172), (100, 130)),
            framed((1, 1), (1, 2), (172, 300), (100, 130)),
            framed((1, 2), (2, 1), (72, 172), (130, 160)),
            framed((1, 3), (2, 2), (172, 300), (130, 160)),
            framed((2, 4), (1, 1), (72, 200), (200, 220)),
        ],
    );
    texts
}

/// The line, the circle, the paragraph of the cell and the side of an inserter.
fn parts(inserter: &TableInserter) -> (f64, (f64, f64, f64, f64), usize, bool) {
    (
        inserter.at,
        inserter.circle,
        inserter.cell.at.paragraph,
        inserter.after,
    )
}

#[test]
fn the_move_and_resize_handles_lie_outside_the_corners_of_each_table() {
    let handles = tables().table_handles(0, 10.0);
    let boxes: Vec<_> = (handles.iter())
        .map(|found| (found.table, found.move_handle, found.resize_handle))
        .collect();
    assert_eq!(
        boxes,
        [
            (
                (72.0, 100.0, 300.0, 160.0),
                (62.0, 90.0, 72.0, 100.0),
                (300.0, 160.0, 310.0, 170.0)
            ),
            (
                (72.0, 200.0, 200.0, 220.0),
                (62.0, 190.0, 72.0, 200.0),
                (200.0, 220.0, 210.0, 230.0)
            ),
        ]
    );
    let cells: Vec<usize> = handles
        .iter()
        .map(|found| found.cell.at.paragraph)
        .collect();
    assert_eq!(cells, [0, 4]);
}

#[test]
fn the_inserters_of_rows_lie_left_of_the_table_on_each_line_between_rows() {
    let handles: Vec<TableHandles> = tables().table_handles(0, 10.0);
    let rows: Vec<_> = handles[0].rows.iter().map(parts).collect();
    assert_eq!(
        rows,
        [
            (100.0, (62.0, 95.0, 72.0, 105.0), 0, false),
            (130.0, (62.0, 125.0, 72.0, 135.0), 0, true),
            (160.0, (62.0, 155.0, 72.0, 165.0), 2, true),
        ]
    );
    assert!((handles[0].rows.iter()).all(|inserter| inserter.kind == TableLineKind::Row));
}

#[test]
fn the_inserters_of_columns_lie_above_the_table_on_each_line_of_its_first_row() {
    let handles = tables().table_handles(0, 10.0);
    let columns: Vec<_> = handles[0].columns.iter().map(parts).collect();
    assert_eq!(
        columns,
        [
            (72.0, (67.0, 90.0, 77.0, 100.0), 0, false),
            (172.0, (167.0, 90.0, 177.0, 100.0), 0, true),
            (300.0, (295.0, 90.0, 305.0, 100.0), 1, true),
        ]
    );
    assert!((handles[0].columns.iter()).all(|inserter| inserter.kind == TableLineKind::Column));
}

#[test]
fn the_handles_carry_the_frames_of_the_tables_cells_by_rows_and_columns() {
    let handles = tables().table_handles(0, 10.0);
    let cells: Vec<_> = (handles[0].cells.iter())
        .map(|found| (found.frame, found.cell.at.paragraph))
        .collect();
    assert_eq!(
        cells,
        [
            ((72.0, 100.0, 172.0, 130.0), 0),
            ((172.0, 100.0, 300.0, 130.0), 1),
            ((72.0, 130.0, 172.0, 160.0), 2),
            ((172.0, 130.0, 300.0, 160.0), 3),
        ]
    );
    let other: Vec<_> = (handles[1].cells.iter())
        .map(|found| found.cell.at.paragraph)
        .collect();
    assert_eq!(other, [4]);
}

#[test]
fn a_page_without_a_framed_cell_has_no_handles() {
    let mut texts = Texts::new(2);
    texts.set_story(TextStory::Body, vec![paragraph("")]);
    assert_eq!(texts.table_handles(1, 10.0), []);
}

#[test]
fn the_rows_of_a_table_give_their_heights_by_their_rule() {
    let texts = tables();
    let place = tables().table_handles(0, 10.0)[0].rows[2].cell;
    assert_eq!(texts.row_heights(place), Some(vec![Some(28.0), Some(28.0)]));
    let other = tables().table_handles(0, 10.0)[1].cell;
    assert_eq!(texts.row_heights(other), Some(vec![Some(18.0)]));
}

#[test]
fn distribute_rows_takes_the_mean_of_the_heights_of_the_rows() {
    let mut texts = Texts::new(1);
    texts.set_story(TextStory::Body, (0..3).map(|_| paragraph("")).collect());
    texts.set_page(
        0,
        &[
            framed((1, 0), (1, 1), (72, 300), (100, 130)),
            framed((1, 1), (2, 1), (72, 300), (130, 170)),
            framed((1, 2), (3, 1), (72, 300), (170, 181)),
        ],
    );
    let place = texts.table_handles(0, 10.0)[0].cell;
    // The rows are 28, 38 and 9 points high by their rule.
    assert_eq!(
        texts.distributed_row_height(place, Some((0, 1))),
        Some(33.0)
    );
    assert_eq!(texts.distributed_row_height(place, None), Some(25.0));
    assert_eq!(texts.distributed_row_height(place, Some((1, 3))), None);
}

/// The paragraphs of the places of the cells of the tables on page 0 of `texts`, in the order
/// of the handles.
fn cell_paragraphs(texts: &Texts) -> Vec<usize> {
    (texts.table_handles(0, 10.0).iter())
        .flat_map(|found| found.cells.iter().map(|cell| cell.cell.at.paragraph))
        .collect()
}

#[test]
fn the_handles_of_a_page_follow_its_lines_and_the_side_of_the_handles() {
    let mut texts = tables();
    let first = texts.table_handles(0, 10.0);
    assert_eq!(texts.table_handles(0, 10.0), first);
    assert_eq!(
        texts.table_handles(0, 20.0)[0].move_handle,
        (52.0, 80.0, 72.0, 100.0),
        "handles of another side, as at another zoom"
    );
    texts.set_page(0, &[framed((2, 4), (1, 1), (72, 200), (200, 220))]);
    assert_eq!(cell_paragraphs(&texts), [4], "the page's new lines");
    assert!(texts.splice_story(TextStory::Body, 0..0, vec![paragraph("")], &[]));
    assert_eq!(
        cell_paragraphs(&texts),
        [5],
        "a paragraph before the table moves the paragraphs of its cells"
    );
    texts.sync_pages(1, &[0]);
    assert_eq!(
        texts.table_handles(0, 10.0),
        [],
        "a page whose text map the sync dropped"
    );
}
