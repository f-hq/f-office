//! The line that closes a table below a plain last row (`PlainRowClosing`).

use super::rects_600;
use crate::layout::testing::{NORMAL, p, pass_with, table, target_at};
use crate::numbering::Numbering;
use crate::quirks::{PlainRowClosing, TableLines};

/// The borders of a table whose every line is single, 1.5 pt (12.5 dots) wide and of the
/// color `auto`, with the closing line of the color `bottom`.
fn borders(bottom: &str) -> String {
    let line = r#"w:val="single" w:sz="12""#;
    format!(
        r#"<w:tblBorders><w:top {line}/><w:left {line}/><w:bottom {line} w:color="{bottom}"/><w:right {line}/><w:insideH {line}/><w:insideV {line}/></w:tblBorders>"#
    )
}

/// The rectangles of the first page of `body` in mode 15 at 600 dots per inch, with Word for
/// Windows' table lines and the closing line of `closing`.
fn rects(body: &str, closing: PlainRowClosing) -> Vec<(i64, i64, i64, i64)> {
    let target = target_at(600, |p| {
        p.with_variant(TableLines::RoundsCenters)
            .with_variant(closing)
    });
    rects_600(&pass_with(body, (NORMAL, Some(15)), None, Numbering::default(), target).list)
}

/// The top of the lowest line across of a table of one column of 2,000 twips (833 dots), in
/// dots: of the rectangles more than 800 dots wide.
fn closing_top(body: &str, closing: PlainRowClosing) -> i64 {
    rects(body, closing)
        .into_iter()
        .filter(|r| r.2 > 800)
        .map(|r| r.1)
        .max()
        .unwrap()
}

/// A table of one column of 2,000 twips with `borders` and a row of the exact height 404 twips
/// for each cell's properties of `cells`.
fn body(borders: &str, cells: &[&str]) -> String {
    let height = r#"<w:trHeight w:val="404" w:hRule="exact"/>"#;
    let cells: Vec<String> = cells
        .iter()
        .map(|props| format!("<w:tcPr>{props}</w:tcPr>{}", p("a")))
        .collect();
    let rows: Vec<[&str; 1]> = cells.iter().map(|cell| [cell.as_str()]).collect();
    let rows: Vec<(&str, &[&str])> = rows.iter().map(|row| (height, &row[..])).collect();
    table(borders, &[2000], &rows)
}

#[test]
fn starts_the_closing_line_below_a_plain_row_its_width_rounded_up_above_its_end() {
    // The row's bottom lies 404 twips below its top, at 768.33 dots, and the closing line ends
    // at the nearest dot of that bottom plus its width, 780.83, so at 781. Its width in whole
    // dots puts its top at 769; rounded to the nearest dot, a half up, 13 dots put it at 768,
    // drawn 12 dots thick. The side lines end at its top, and the corners fill it.
    let body = body(&borders("auto"), &[""]);
    let drawn = rects(&body, PlainRowClosing::DrawnWidth);
    let nearest = rects(&body, PlainRowClosing::NearestWidth);
    for line in [(612, 769, 822, 12), (600, 612, 12, 157), (600, 769, 12, 12)] {
        assert!(drawn.contains(&line), "{line:?} in {drawn:?}");
    }
    for line in [(612, 768, 822, 12), (600, 612, 12, 156), (600, 768, 12, 12)] {
        assert!(nearest.contains(&line), "{line:?} in {nearest:?}");
    }
}

#[test]
fn starts_the_closing_line_below_a_row_like_the_row_above_its_width_rounded_up() {
    let body = body(&borders("auto"), &["", ""]);
    assert_eq!(
        closing_top(&body, PlainRowClosing::NearestWidth),
        closing_top(&body, PlainRowClosing::DrawnWidth) - 1
    );
}

#[test]
fn keeps_the_closing_line_of_a_color_or_below_a_row_with_a_diagonal_or_other_sides() {
    // A black closing line, a cell of the last row that names a diagonal side as `nil`, and a
    // row above whose cell sets its left side at 3 pt each keep the line at its drawn width.
    let thick = r#"<w:tcBorders><w:left w:val="single" w:sz="24"/></w:tcBorders>"#;
    let diagonal = r#"<w:tcBorders><w:tl2br w:val="nil"/></w:tcBorders>"#;
    for body in [
        body(&borders("000000"), &["", ""]),
        body(&borders("auto"), &["", diagonal]),
        body(&borders("auto"), &[thick, ""]),
    ] {
        assert_eq!(
            closing_top(&body, PlainRowClosing::NearestWidth),
            closing_top(&body, PlainRowClosing::DrawnWidth),
            "{body}"
        );
    }
}
