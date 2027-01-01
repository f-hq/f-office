//! Tests of the edits that Word's table controls make: the block of cells that a selection
//! takes, Merge Cells, Distribute Columns, the AutoFit choices, the resize of the whole table,
//! the move of a table to a floating place, and a table and rows inserted while the document
//! tracks its changes.

use std::fmt::Write as _;

use super::super::{
    Edit, EditPosition, HistoryMode, NewTable, Refusal, SourceDocument, TableFit, TablePart,
    VerticalMerge,
};
use super::package::{
    all_paragraphs, apply_checked, apply_checked_by, body, open, read_texts, word_package,
};
use crate::testing::WordParts;
use crate::text_source::Affinity;

/// A cell `width` twips wide that holds the paragraph of `text`, or an empty paragraph for no
/// text, with the properties `more` after its width.
pub(super) fn cell(text: &str, width: u32, more: &str) -> String {
    let paragraph = if text.is_empty() {
        "<w:p/>".to_owned()
    } else {
        format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>{more}</w:tcPr>{paragraph}</w:tc>"#)
}

/// A table whose grid has columns of the widths `widths` and whose rows hold `rows`, with the
/// table properties `properties` after its style.
pub(super) fn table(widths: &[u32], properties: &str, rows: &[String]) -> String {
    let grid = widths.iter().fold(String::new(), |mut all, width| {
        let _ = write!(all, r#"<w:gridCol w:w="{width}"/>"#);
        all
    });
    let rows = rows.iter().fold(String::new(), |mut all, row| {
        let _ = write!(all, "<w:tr>{row}</w:tr>");
        all
    });
    format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>{properties}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>"#
    )
}

/// A row of cells 3,000 twips wide that hold `texts`.
pub(super) fn row(texts: &[&str]) -> String {
    texts.iter().map(|text| cell(text, 3000, "")).collect()
}

/// The paragraph after a table, which a body must end with.
pub(super) const AFTER: &str = "<w:p><w:r><w:t>after</w:t></w:r></w:p>";

/// The package of a body that holds `table` and the paragraph after it.
pub(super) fn package(table: &str) -> Vec<u8> {
    word_package(&format!("{table}{AFTER}"), |builder| builder)
}

/// The first paragraph of the cell whose text is `text`, among the paragraphs of `source`.
pub(super) fn paragraph_of(source: &SourceDocument, text: &str) -> f_office_xml::NodeKey {
    let found = all_paragraphs(source)
        .into_iter()
        .find(|paragraph| source.text(*paragraph).is_ok_and(|map| map.text() == text));
    found.unwrap_or_else(|| panic!("no paragraph {text}"))
}

/// A 3 by 3 table of letters, its first column vertically merged over its first two rows and
/// its last cell of the second row spanning two columns.
fn merged_table() -> String {
    table(
        &[3000, 3000, 3000],
        "",
        &[
            cell("A", 3000, r#"<w:vMerge w:val="restart"/>"#) + &row(&["B", "C"]),
            cell("", 3000, "<w:vMerge/>") + &cell("E", 6000, r#"<w:gridSpan w:val="2"/>"#),
            row(&["G", "H", "I"]),
        ],
    )
}

#[test]
fn a_block_of_cells_grows_over_the_merges_that_it_touches() {
    let source = open(&package(&merged_table()));
    let (b, e) = (paragraph_of(&source, "B"), paragraph_of(&source, "E"));
    let block = source.cell_block(b, b, TablePart::Cells).unwrap();
    assert_eq!(
        (block.rows, block.columns, block.part),
        ((0, 0), (1, 2), TablePart::Cells)
    );
    let block = source.cell_block(b, e, TablePart::Cells).unwrap();
    assert_eq!((block.rows, block.columns), ((0, 1), (1, 3)));
    assert_eq!(block.cells.len(), 3);
    let (a, h) = (paragraph_of(&source, "A"), paragraph_of(&source, "H"));
    let block = source.cell_block(a, a, TablePart::Cells).unwrap();
    assert_eq!((block.rows, block.columns), ((0, 1), (0, 1)));
    let block = source.cell_block(h, a, TablePart::Cells).unwrap();
    assert_eq!(
        (block.rows, block.columns, block.part),
        ((0, 2), (0, 3), TablePart::Table)
    );
}

#[test]
fn a_cell_says_how_it_takes_part_in_a_vertical_merge() {
    let source = open(&package(&merged_table()));
    let cell = |text| source.cell_of(paragraph_of(&source, text)).unwrap();
    assert_eq!(
        source.vertical_merge(cell("A")),
        Some(VerticalMerge::Restart)
    );
    let continued = source.previous_cell(cell("E")).unwrap();
    assert_eq!(
        source.vertical_merge(continued),
        Some(VerticalMerge::Continue)
    );
    assert_eq!(source.vertical_merge(cell("B")), Some(VerticalMerge::None));
    assert_eq!(source.vertical_merge(paragraph_of(&source, "B")), None);
}

#[test]
fn the_block_of_one_cell_outside_a_vertical_merge_is_the_cell_in_its_columns() {
    let source = open(&package(&merged_table()));
    let e = paragraph_of(&source, "E");
    let block = source.cell_block(e, e, TablePart::Cells).unwrap();
    assert_eq!(
        (block.rows, block.columns, block.part),
        ((1, 1), (1, 3), TablePart::Cells)
    );
    assert_eq!(block.cells.len(), 1);
    // A row that leaves out the first column of the grid, and a row in a content control.
    let shifted = format!(
        r#"<w:trPr><w:gridBefore w:val="1"/></w:trPr>{}"#,
        row(&["K"])
    );
    let wrapped = format!(
        "<w:sdt><w:sdtContent><w:tr>{}</w:tr></w:sdtContent></w:sdt></w:tbl>",
        row(&["M", "N"])
    );
    let rows = table(&[3000, 3000], "", &[row(&["J", "L"]), shifted]).replace("</w:tbl>", &wrapped);
    let one_row = table(&[3000, 3000], "", &[row(&["P", "Q"])]);
    let one_column = table(&[3000], "", &[row(&["R"]), row(&["S"])]);
    let one_cell = table(&[3000], "", &[row(&["T"])]);
    let source = open(&package(&format!(
        "{rows}<w:p/>{one_row}<w:p/>{one_column}<w:p/>{one_cell}"
    )));
    let block = |text| {
        let at = paragraph_of(&source, text);
        let block = source.cell_block(at, at, TablePart::Cells).unwrap();
        (block.rows, block.columns, block.part)
    };
    assert_eq!(block("K"), ((1, 1), (1, 2), TablePart::Rows));
    assert_eq!(block("N"), ((2, 2), (1, 2), TablePart::Cells));
    assert_eq!(block("Q"), ((0, 0), (1, 2), TablePart::Columns));
    assert_eq!(block("S"), ((1, 1), (0, 1), TablePart::Rows));
    assert_eq!(block("T"), ((0, 0), (0, 1), TablePart::Table));
}

#[test]
fn whole_rows_columns_and_the_table_say_what_part_they_take() {
    let source = open(&package(&merged_table()));
    let (b, h) = (paragraph_of(&source, "B"), paragraph_of(&source, "H"));
    let rows = source.cell_block(h, h, TablePart::Rows).unwrap();
    assert_eq!(
        (rows.rows, rows.columns, rows.part),
        ((2, 2), (0, 3), TablePart::Rows)
    );
    assert_eq!(rows.cells.len(), 3);
    let columns = source.cell_block(h, h, TablePart::Columns).unwrap();
    assert_eq!(columns.columns, (1, 3));
    assert_eq!(columns.part, TablePart::Columns);
    let whole = source.cell_block(b, b, TablePart::Table).unwrap();
    assert_eq!(
        (whole.rows, whole.columns, whole.part),
        ((0, 2), (0, 3), TablePart::Table)
    );
    assert_eq!(whole.cells.len(), 8);
}

#[test]
fn a_block_across_a_table_within_a_cell_takes_the_cell_that_holds_it() {
    let inner = table(&[1500], "", &[cell("inner", 1500, "")]);
    let outer = table(
        &[3000, 3000],
        "",
        &[format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{inner}<w:p/></w:tc>{}"#,
            cell("right", 3000, "")
        )],
    );
    let source = open(&package(&outer));
    let (inside, right) = (
        paragraph_of(&source, "inner"),
        paragraph_of(&source, "right"),
    );
    let block = source.cell_block(inside, right, TablePart::Cells).unwrap();
    assert_eq!(
        (block.rows, block.columns, block.part),
        ((0, 0), (0, 2), TablePart::Table)
    );
    let after = all_paragraphs(&source)
        .into_iter()
        .find(|paragraph| {
            source
                .text(*paragraph)
                .is_ok_and(|map| map.text() == "after")
        })
        .unwrap();
    assert_eq!(
        source.cell_block(right, after, TablePart::Cells),
        Err(Refusal::NoSuchElement)
    );
}

#[test]
fn merged_cells_of_a_row_hold_their_texts_on_lines_of_their_own() {
    let original = package(&table(
        &[3000, 3000, 3000],
        "",
        &[row(&["A", "", "C"]), row(&["D", "E", "F"])],
    ));
    let applied = apply_checked(&original, |source| {
        let (a, c) = (paragraph_of(source, "A"), paragraph_of(source, "C"));
        vec![Edit::MergeCells { first: c, last: a }]
    });
    let merged = concat!(
        r#"<w:tc><w:tcPr><w:tcW w:w="9000" w:type="dxa"/><w:gridSpan w:val="3"/></w:tcPr>"#,
        "<w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc>",
    );
    assert_eq!(
        body(&applied.source),
        table(
            &[3000, 3000, 3000],
            "",
            &[merged.to_owned(), row(&["D", "E", "F"])]
        ) + AFTER
    );
    assert_eq!(
        read_texts(&applied.bytes),
        ["A", "C", "D", "E", "F", "after"]
    );
    let first = paragraph_of(&applied.source, "A");
    let caret = applied.commit.selection.map(|range| range.start);
    assert_eq!(caret, Some(EditPosition::new(first, 0, Affinity::After)));
}

#[test]
fn merged_rows_start_a_vertical_merge_and_an_empty_first_cell_gives_way() {
    let original = package(&table(
        &[3000, 3000, 3000],
        "",
        &[row(&["", "B", "C"]), row(&["D", "E", "F"])],
    ));
    let applied = apply_checked(&original, |source| {
        let (b, d) = (paragraph_of(source, "B"), paragraph_of(source, "D"));
        vec![Edit::MergeCells { first: b, last: d }]
    });
    let top = concat!(
        r#"<w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr>"#,
        "<w:p><w:r><w:t>B</w:t></w:r></w:p><w:p><w:r><w:t>D</w:t></w:r></w:p><w:p><w:r><w:t>E</w:t></w:r></w:p></w:tc>",
    );
    let below = concat!(
        r#"<w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr>"#,
        "<w:p/></w:tc>",
    );
    assert_eq!(
        body(&applied.source),
        table(
            &[3000, 3000, 3000],
            "",
            &[
                format!("{top}{}", cell("C", 3000, "")),
                format!("{below}{}", cell("F", 3000, ""))
            ]
        ) + AFTER
    );
}

#[test]
fn one_cell_and_a_ragged_block_cannot_merge() {
    let mut source = open(&package(&merged_table()));
    let b = paragraph_of(&source, "B");
    assert_eq!(
        source.apply(
            &[Edit::MergeCells { first: b, last: b }],
            None,
            HistoryMode::New
        ),
        Err(Refusal::InvalidValue)
    );
    let ragged = table(
        &[3000, 3000],
        "",
        &[
            row(&["A", "B"]),
            format!(
                r#"<w:trPr><w:gridAfter w:val="1"/></w:trPr>{}"#,
                row(&["C"])
            ),
        ],
    );
    let mut source = open(&package(&ragged));
    let (b, c) = (paragraph_of(&source, "B"), paragraph_of(&source, "C"));
    assert_eq!(
        source.apply(
            &[Edit::MergeCells { first: b, last: c }],
            None,
            HistoryMode::New
        ),
        Err(Refusal::InvalidValue)
    );
}

#[test]
fn distributed_columns_share_their_width_and_the_table_keeps_it() {
    let rows = [
        cell("A", 2000, "") + &cell("B", 4000, "") + &cell("C", 3001, ""),
        cell("D", 2000, "") + &cell("E", 4000, "") + &cell("F", 3001, ""),
    ];
    let original = package(&table(&[2000, 4000, 3001], "", &rows));
    let applied = apply_checked(&original, |source| {
        let (a, f) = (paragraph_of(source, "A"), paragraph_of(source, "F"));
        vec![Edit::DistributeColumns { first: a, last: f }]
    });
    let shared = [
        cell("A", 3001, "") + &cell("B", 3000, "") + &cell("C", 3000, ""),
        cell("D", 3001, "") + &cell("E", 3000, "") + &cell("F", 3000, ""),
    ];
    assert_eq!(
        body(&applied.source),
        table(&[3001, 3000, 3000], "", &shared) + AFTER
    );
}

#[test]
fn autofit_sets_the_widths_of_the_table_and_its_cells() {
    let original = package(&table(
        &[3000, 6000],
        r#"<w:tblW w:w="9000" w:type="dxa"/>"#,
        &[row(&["A", "B"])],
    ));
    let fitted = |fit: TableFit| {
        let applied = apply_checked(&original, |source| {
            vec![Edit::FitTable {
                table: paragraph_of(source, "A"),
                fit,
            }]
        });
        body(&applied.source)
    };
    let contents = fitted(TableFit::Contents);
    assert!(contents.contains(r#"<w:tblW w:w="0" w:type="auto"/>"#));
    assert_eq!(
        contents
            .matches(r#"<w:tcW w:w="0" w:type="auto"/>"#)
            .count(),
        2
    );
    let window = fitted(TableFit::Window);
    assert!(window.contains(r#"<w:tblW w:w="5000" w:type="pct"/>"#));
    assert!(window.contains(r#"<w:tcW w:w="1666" w:type="pct"/>"#));
    assert!(window.contains(r#"<w:tcW w:w="3333" w:type="pct"/>"#));
    let fixed = fitted(TableFit::FixedWidths);
    assert!(fixed.contains(r#"<w:tblW w:w="9000" w:type="dxa"/><w:tblLayout w:type="fixed"/>"#));
    assert!(fixed.contains(r#"<w:tcW w:w="6000" w:type="dxa"/>"#));
}

/// The package of a table of the cells `A` and `B` whose grid columns have the widths
/// `widths`, as the file writes them.
fn table_of_grid(widths: [&str; 2]) -> Vec<u8> {
    let markup = table(&[1111, 2222], "", &[row(&["A", "B"])])
        .replace(r#"w:w="1111""#, &format!(r#"w:w="{}""#, widths[0]))
        .replace(r#"w:w="2222""#, &format!(r#"w:w="{}""#, widths[1]));
    package(&markup)
}

/// The body of `original` after the one edit that `edit` makes of its paragraph `A`.
fn body_after(
    original: &[u8],
    edit: &dyn Fn(f_office_xml::NodeKey) -> Edit,
) -> Result<String, Refusal> {
    let mut source = open(original);
    let a = paragraph_of(&source, "A");
    source
        .apply(&[edit(a)], None, HistoryMode::New)
        .map(|_| body(&source))
}

#[test]
fn a_grid_width_beyond_the_range_of_a_number_reads_as_none_in_autofit_and_resize() {
    let huge = table_of_grid;
    let run = body_after;
    let fit = |fit: TableFit| move |table| Edit::FitTable { table, fit };
    let resize = |table| Edit::ResizeTable { table, width: 9000 };
    for original in [
        huge(["1000000000000000000", "3000"]),
        huge(["9223372036854775807", "9223372036854775807"]),
    ] {
        let contents = run(&original, &fit(TableFit::Contents)).unwrap_or_default();
        assert_eq!(contents.matches(r#"w:w="0" w:type="auto""#).count(), 3);
        assert!(run(&original, &fit(TableFit::Window)).is_ok());
        assert_eq!(
            run(&original, &fit(TableFit::FixedWidths)),
            Err(Refusal::InvalidValue)
        );
        assert_eq!(run(&original, &resize), Err(Refusal::InvalidValue));
    }
    let window = run(
        &huge(["1000000000000000000", "3000"]),
        &fit(TableFit::Window),
    )
    .unwrap_or_default();
    assert!(window.contains(r#"<w:tcW w:w="0" w:type="pct"/>"#));
    assert!(window.contains(r#"<w:tcW w:w="5000" w:type="pct"/>"#));
}

#[test]
fn a_resized_table_keeps_the_shares_of_its_columns() {
    let original = package(&table(
        &[3000, 6000],
        r#"<w:tblW w:w="9000" w:type="dxa"/>"#,
        &[row(&["A", "B"])],
    ));
    let applied = apply_checked(&original, |source| {
        vec![Edit::ResizeTable {
            table: paragraph_of(source, "B"),
            width: 6001,
        }]
    });
    let rows = [cell("A", 2000, "") + &cell("B", 4001, "")];
    assert_eq!(
        body(&applied.source),
        table(&[2000, 4001], r#"<w:tblW w:w="6001" w:type="dxa"/>"#, &rows) + AFTER
    );
    let mut source = open(&original);
    let a = paragraph_of(&source, "A");
    assert_eq!(
        source.apply(
            &[Edit::ResizeTable {
                table: a,
                width: 100
            }],
            None,
            HistoryMode::New
        ),
        Err(Refusal::InvalidValue)
    );
}

#[test]
fn a_moved_table_on_its_line_becomes_a_floating_table_and_a_floating_one_moves() {
    let original = package(&table(&[3000], "", &[row(&["A"])]));
    let applied = apply_checked(&original, |source| {
        vec![Edit::MoveTable {
            table: paragraph_of(source, "A"),
            x: 720,
            y: -240,
        }]
    });
    let place = concat!(
        r#"<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" "#,
        r#"w:horzAnchor="text" w:tblpX="720" w:tblpY="-240"/>"#,
    );
    assert_eq!(
        body(&applied.source),
        table(&[3000], place, &[row(&["A"])]) + AFTER
    );
    let moved = apply_checked(&applied.bytes, |source| {
        vec![Edit::MoveTable {
            table: paragraph_of(source, "A"),
            x: -720,
            y: 480,
        }]
    });
    let place = place
        .replace(r#"w:tblpX="720""#, r#"w:tblpX="0""#)
        .replace(r#"w:tblpY="-240""#, r#"w:tblpY="240""#);
    assert_eq!(
        body(&moved.source),
        table(&[3000], &place, &[row(&["A"])]) + AFTER
    );
    let aligned = r#"<w:tblpPr w:horzAnchor="margin" w:tblpXSpec="center" w:tblpY="10"/>"#;
    let mut source = open(&package(&table(&[3000], aligned, &[row(&["A"])])));
    let a = paragraph_of(&source, "A");
    assert_eq!(
        source.apply(
            &[Edit::MoveTable {
                table: a,
                x: 10,
                y: 10
            }],
            None,
            HistoryMode::New
        ),
        Err(Refusal::NotEditable)
    );
}

/// The revision author of the tests' tracked edits.
pub(super) const AUTHOR: &str = "Alice";

/// A package that tracks its changes, whose body is `body`.
pub(super) fn tracking(body: &str) -> Vec<u8> {
    word_package(body, |builder| {
        builder.word_part(
            "rIdSettings",
            "settings",
            "settings.xml",
            "settings",
            "<w:trackRevisions/>",
        )
    })
}

#[test]
fn a_table_inserted_while_tracking_marks_its_rows_and_marks_inserted() {
    let original = tracking("<w:p><w:r><w:t>beforeafter</w:t></w:r></w:p>");
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        let paragraph = all_paragraphs(source)[0];
        vec![Edit::InsertTable {
            at: EditPosition::new(paragraph, 6, Affinity::Before),
            table: NewTable::new(2, 2, 6000),
        }]
    });
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:trPr><w:ins ").count(), 2);
    assert_eq!(xml.matches("<w:pPr><w:rPr><w:ins ").count(), 5);
    assert!(xml.contains(r#"w:author="Alice""#));
    let mut rejected = open(&applied.bytes);
    rejected.set_revision_author(Some(AUTHOR.to_owned()));
    rejected
        .apply(
            &[Edit::ReviewAll {
                author: None,
                accept: false,
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    assert_eq!(
        body(&rejected),
        "<w:p><w:r><w:t>before</w:t></w:r><w:r><w:t>after</w:t></w:r></w:p>"
    );
    let mut accepted = open(&applied.bytes);
    accepted.set_revision_author(Some(AUTHOR.to_owned()));
    accepted
        .apply(
            &[Edit::ReviewAll {
                author: None,
                accept: true,
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    let kept = body(&accepted);
    assert!(!kept.contains("w:ins"));
    assert_eq!(kept.matches("<w:tr>").count(), 2);
}

#[test]
fn rows_inserted_while_tracking_are_marked_and_a_rejection_takes_them_away() {
    let rows = [row(&["A", "B"])];
    let original = tracking(&format!("{}{AFTER}", table(&[3000, 3000], "", &rows)));
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::InsertRows {
            cell: paragraph_of(source, "B"),
            below: true,
            count: 2,
        }]
    });
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:trPr><w:ins ").count(), 2);
    assert_eq!(xml.matches("<w:pPr><w:rPr><w:ins ").count(), 4);
    let mut rejected = open(&applied.bytes);
    rejected.set_revision_author(Some(AUTHOR.to_owned()));
    rejected
        .apply(
            &[Edit::ReviewAll {
                author: None,
                accept: false,
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    assert_eq!(body(&rejected), table(&[3000, 3000], "", &rows) + AFTER);
}

#[test]
fn a_deletion_of_the_rows_that_go_on_with_a_merge_ends_it() {
    let rows = [row(&["A", "B"]), row(&["C", "D"]), row(&["E", "F"])];
    let original = package(&table(&[3000, 3000], "", &rows));
    let merged = apply_checked(&original, |source| {
        let (a, c) = (paragraph_of(source, "A"), paragraph_of(source, "C"));
        vec![Edit::MergeCells { first: a, last: c }]
    });
    let applied = apply_checked(&merged.bytes, |source| {
        let d = paragraph_of(source, "D");
        vec![Edit::DeleteRows { first: d, last: d }]
    });
    let top = "<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>\
        <w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc>";
    let expected = [format!("{top}{}", cell("B", 3000, "")), row(&["E", "F"])];
    assert_eq!(
        body(&applied.source),
        table(&[3000, 3000], "", &expected) + AFTER
    );
}

#[test]
fn an_acceptance_of_rows_of_a_table_within_a_cell_names_that_table_and_its_cell() {
    let rows = [row(&["A", "B"])];
    let original = tracking(&format!("{}{AFTER}", table(&[3000, 3000], "", &rows)));
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::InsertTable {
            at: EditPosition::new(paragraph_of(source, "B"), 0, Affinity::After),
            table: NewTable::new(1, 1, 2000),
        }]
    });
    let mut accepted = open(&applied.bytes);
    accepted.set_revision_author(Some(AUTHOR.to_owned()));
    let commit = accepted
        .apply(
            &[Edit::ReviewAll {
                author: None,
                accept: true,
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    let part = accepted.main();
    let named: Vec<&str> = (commit.changes.blocks.iter())
        .filter_map(|change| part.name(change.node()).map(|name| name.local))
        .collect();
    assert!(
        named.iter().filter(|name| **name == "tbl").count() >= 2,
        "{named:?}"
    );
    assert!(named.contains(&"tc"), "{named:?}");
}

#[test]
fn a_new_row_keeps_the_columns_that_the_cells_of_its_row_span() {
    let rows = [cell("A", 6000, r#"<w:gridSpan w:val="2"/>"#) + &cell("B", 3000, "")];
    let original = package(&table(&[3000, 3000, 3000], "", &rows));
    let applied = apply_checked(&original, |source| {
        let a = paragraph_of(source, "A");
        vec![Edit::InsertRows {
            cell: a,
            below: true,
            count: 1,
        }]
    });
    let new = cell("", 6000, r#"<w:gridSpan w:val="2"/>"#) + &cell("", 3000, "");
    let expected = [rows[0].clone(), new];
    assert_eq!(
        body(&applied.source),
        table(&[3000, 3000, 3000], "", &expected) + AFTER
    );
}
