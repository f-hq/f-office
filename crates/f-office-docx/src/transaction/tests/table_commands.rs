//! Tests of the edits of Word's table commands beside the table controls: rows and tables
//! deleted while the document tracks its changes, Split Cells, Delete Cells, Split Table, Repeat
//! Header Rows and the text direction of cells.

use std::fmt::Write as _;

use super::super::{
    Block, CellAlignment, CellDeletion, CellProperty, CellTextDirection, Edit, EditPosition,
    HistoryMode, NewTable, NodeKey, Refusal, SourceDocument, VerticalMerge,
};
use super::package::{Applied, all_paragraphs, apply_checked, apply_checked_by, body, open};
use super::table_controls::{AFTER, AUTHOR, cell, package, paragraph_of, row, table, tracking};
use crate::text_source::Affinity;

/// The text of the cell `cell` of `source`: the text of each paragraph, `-` for none, with `+`
/// between paragraphs and `[table]` for a table.
fn cell_text(source: &SourceDocument, cell: NodeKey) -> String {
    let blocks = source.cell_blocks(cell).unwrap();
    let texts: Vec<String> = (blocks.iter())
        .map(|block| match block {
            Block::Paragraph(paragraph) => {
                let text = source.text(*paragraph).unwrap().text().to_owned();
                if text.is_empty() {
                    "-".to_owned()
                } else {
                    text
                }
            }
            _ => "[table]".to_owned(),
        })
        .collect();
    texts.join("+")
}

/// Each table of the body of `source`, one after the other: the widths of the columns of its
/// grid, then each row after a bar, with the columns that it leaves out before its cells
/// (`<N`), each cell's text, span (`:N`) and vertical merge (`^` for a start, `_` for one that
/// goes on), and the columns that it leaves out after them (`>N`).
fn shape(source: &SourceDocument) -> String {
    let mut tables = Vec::new();
    for block in source.body_blocks() {
        let Block::Table(node) = block else {
            continue;
        };
        let elements = source.table_elements(node).unwrap();
        let columns: Vec<String> = elements.columns.iter().map(u32::to_string).collect();
        let mut text = columns.join(",");
        for row in &elements.rows {
            text.push_str(" |");
            if row.before > 0 {
                let _ = write!(text, " <{}", row.before);
            }
            for cell in &row.cells {
                let _ = write!(text, " {}", cell_text(source, cell.cell));
                if cell.span > 1 {
                    let _ = write!(text, ":{}", cell.span);
                }
                match cell.merge {
                    VerticalMerge::Restart => text.push('^'),
                    VerticalMerge::Continue => text.push('_'),
                    _ => {}
                }
            }
            if row.after > 0 {
                let _ = write!(text, " >{}", row.after);
            }
        }
        tables.push(text);
    }
    tables.join(" // ")
}

/// The kinds of the blocks of the body of `source`: `p` for a paragraph, `tbl` for a table.
fn kinds(source: &SourceDocument) -> Vec<&'static str> {
    (source.body_blocks().iter())
        .map(|block| match block {
            Block::Paragraph(_) => "p",
            _ => "tbl",
        })
        .collect()
}

/// The refusal of the edit that `edit` gives for the source of the package `original`, by the
/// revision author `author`.
fn refusal(
    original: &[u8],
    author: Option<&str>,
    edit: impl FnOnce(&SourceDocument) -> Edit,
) -> Refusal {
    let mut source = open(original);
    source.set_revision_author(author.map(str::to_owned));
    let edit = edit(&source);
    source.apply(&[edit], None, HistoryMode::New).unwrap_err()
}

/// The paragraph of the caret after the commit of `applied`.
fn caret(applied: &Applied) -> Option<NodeKey> {
    applied.commit.selection.map(|range| range.start.paragraph)
}

/// A cell 3,000 twips wide that holds a paragraph for each of `texts`.
fn cell_of(texts: &[&str]) -> String {
    let paragraphs = texts.iter().fold(String::new(), |mut all, text| {
        let _ = write!(all, "<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
        all
    });
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{paragraphs}</w:tc>"#)
}

/// The body of the package `bytes` after a review of all its tracked changes: an acceptance
/// when `accept`, else a rejection.
fn reviewed(bytes: &[u8], accept: bool) -> String {
    let mut source = open(bytes);
    source.set_revision_author(Some(AUTHOR.to_owned()));
    source
        .apply(
            &[Edit::ReviewAll {
                author: None,
                accept,
            }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    // The review keeps the properties of a row that held only the reviewed mark, as it keeps
    // every emptied property element, and an empty one means what none does.
    body(&source).replace("<w:trPr></w:trPr>", "")
}

/// A package that tracks its changes and holds a table of two columns with the rows `rows`,
/// then the paragraph after it.
fn tracked_table(rows: &[String]) -> Vec<u8> {
    tracking(&format!("{}{AFTER}", table(&[3000, 3000], "", rows)))
}

/// Three rows of two cells, and the same table with the middle row deleted while the document
/// tracks its changes.
fn middle_row_deleted() -> ([String; 3], Applied) {
    let rows = [row(&["A", "B"]), row(&["C", "D"]), row(&["E", "F"])];
    let original = tracked_table(&rows);
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::DeleteRows {
            first: paragraph_of(source, "C"),
            last: paragraph_of(source, "D"),
        }]
    });
    (rows, applied)
}

#[test]
fn rows_deleted_while_tracking_stay_marked_as_deleted_rows() {
    let (_, applied) = middle_row_deleted();
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:tr>").count(), 3, "{xml}");
    assert_eq!(xml.matches(r#"<w:trPr><w:del w:id=""#).count(), 1, "{xml}");
    assert_eq!(xml.matches("<w:delText>").count(), 2, "{xml}");
    assert!(xml.contains(r#"w:author="Alice""#));
    assert!(xml.contains("<w:delText>C</w:delText>"));
    assert_eq!(caret(&applied), Some(paragraph_of(&applied.source, "E")));
}

#[test]
fn a_review_takes_or_keeps_rows_deleted_while_tracking() {
    let (rows, applied) = middle_row_deleted();
    assert_eq!(
        reviewed(&applied.bytes, false),
        table(&[3000, 3000], "", &rows) + AFTER
    );
    let kept = [rows[0].clone(), rows[2].clone()];
    assert_eq!(
        reviewed(&applied.bytes, true),
        table(&[3000, 3000], "", &kept) + AFTER
    );
}

#[test]
fn a_row_that_the_revision_author_inserted_goes_at_once_and_another_is_marked() {
    let rows = [row(&["A", "B"])];
    let original = tracked_table(&rows);
    let inserted = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::InsertRows {
            cell: paragraph_of(source, "A"),
            below: true,
            count: 1,
        }]
    });
    let deleted = apply_checked_by(&inserted.bytes, Some(AUTHOR), |source| {
        let new_row = all_paragraphs(source)[2];
        vec![Edit::DeleteRows {
            first: new_row,
            last: new_row,
        }]
    });
    assert_eq!(
        body(&deleted.source),
        table(&[3000, 3000], "", &rows) + AFTER
    );
    let by_bob = apply_checked_by(&inserted.bytes, Some("Bob"), |source| {
        let new_row = all_paragraphs(source)[2];
        vec![Edit::DeleteRows {
            first: new_row,
            last: new_row,
        }]
    });
    let xml = body(&by_bob.source);
    assert_eq!(xml.matches("<w:tr>").count(), 2, "{xml}");
    assert!(xml.contains(r#"<w:del w:id=""#) && xml.contains(r#"w:author="Bob""#));
    assert_eq!(
        reviewed(&by_bob.bytes, true),
        table(&[3000, 3000], "", &rows) + AFTER
    );
}

#[test]
fn a_table_deleted_while_tracking_marks_each_row_and_an_acceptance_takes_it_away() {
    let rows = [row(&["A", "B"]), row(&["C", "D"])];
    let original = tracked_table(&rows);
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::DeleteTable {
            table: paragraph_of(source, "D"),
        }]
    });
    let xml = body(&applied.source);
    assert_eq!(xml.matches(r#"<w:trPr><w:del w:id=""#).count(), 2, "{xml}");
    assert_eq!(
        caret(&applied),
        Some(paragraph_of(&applied.source, "after"))
    );
    assert_eq!(reviewed(&applied.bytes, true), AFTER);
    assert_eq!(
        reviewed(&applied.bytes, false),
        table(&[3000, 3000], "", &rows) + AFTER
    );
    let again = apply_checked_by(&applied.bytes, Some(AUTHOR), |source| {
        vec![Edit::DeleteRows {
            first: paragraph_of(source, "A"),
            last: paragraph_of(source, "A"),
        }]
    });
    assert_eq!(body(&again.source), xml);
}

#[test]
fn a_table_whose_rows_the_revision_author_inserted_goes_at_once() {
    let original = tracking("<w:p><w:r><w:t>beforeafter</w:t></w:r></w:p>");
    let inserted = apply_checked_by(&original, Some(AUTHOR), |source| {
        let paragraph = all_paragraphs(source)[0];
        vec![Edit::InsertTable {
            at: EditPosition::new(paragraph, 6, Affinity::Before),
            table: NewTable::new(1, 2, 6000),
        }]
    });
    let deleted = apply_checked_by(&inserted.bytes, Some(AUTHOR), |source| {
        let cell = all_paragraphs(source)[1];
        vec![Edit::DeleteTable { table: cell }]
    });
    assert!(!body(&deleted.source).contains("<w:tbl>"));
    let without_author = refusal(&tracked_table(&[row(&["A", "B"])]), None, |source| {
        let a = paragraph_of(source, "A");
        Edit::DeleteRows { first: a, last: a }
    });
    assert_eq!(without_author, Refusal::MissingRevisionAuthor);
}

/// The shape of the package `bytes` after an acceptance of all its tracked changes.
fn accepted_shape(bytes: &[u8]) -> String {
    let mut source = open(bytes);
    source.set_revision_author(Some(AUTHOR.to_owned()));
    let review = Edit::ReviewAll {
        author: None,
        accept: true,
    };
    source.apply(&[review], None, HistoryMode::New).unwrap();
    shape(&source)
}

#[test]
fn an_acceptance_of_deleted_rows_keeps_the_vertical_merges_of_the_rows_that_stay() {
    let merged = |text: &str, merge: &str| cell(text, 3000, merge);
    let rows = [
        merged("A", r#"<w:vMerge w:val="restart"/>"#) + &cell("B1", 3000, ""),
        merged("", "<w:vMerge/>") + &cell("B2", 3000, ""),
        merged("", "<w:vMerge/>") + &cell("B3", 3000, ""),
        merged("", "<w:vMerge/>") + &cell("B4", 3000, ""),
        merged("E", "") + &cell("B5", 3000, ""),
    ];
    let original = tracked_table(&rows);
    let delete = |source: &SourceDocument, text: &str| Edit::DeleteRows {
        first: paragraph_of(source, text),
        last: paragraph_of(source, text),
    };
    // The merge loses its first row and a row within it: the first row that stays starts it.
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![delete(source, "B1"), delete(source, "B3")]
    });
    assert_eq!(
        accepted_shape(&applied.bytes),
        "3000,3000 | -^ B2 | -_ B4 | E B5"
    );
    // The merge keeps one row: it is none.
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![
            delete(source, "B2"),
            delete(source, "B3"),
            delete(source, "B4"),
        ]
    });
    assert_eq!(accepted_shape(&applied.bytes), "3000,3000 | A B1 | E B5");
}

#[test]
fn a_text_direction_turns_the_cells_in_the_order_of_their_properties_and_none_takes_it_away() {
    let original = package(&table(&[3000, 3000], "", &[row(&["A", "B"])]));
    let turned = apply_checked(&original, |source| {
        vec![Edit::SetCellProperties {
            cells: vec![paragraph_of(source, "A"), paragraph_of(source, "B")],
            properties: vec![
                CellProperty::VerticalAlignment(Some(CellAlignment::Center)),
                CellProperty::TextDirection(Some(CellTextDirection::BottomToTop)),
            ],
        }]
    });
    let xml = body(&turned.source);
    let turned_cell = r#"<w:textDirection w:val="btLr"/><w:vAlign w:val="center"/>"#;
    assert_eq!(xml.matches(turned_cell).count(), 2, "{xml}");
    let names = [
        (CellTextDirection::TopToBottom, "tbRl"),
        (CellTextDirection::EastAsianTopToBottom, "tbRlV"),
        (CellTextDirection::EastAsianHorizontal, "lrTbV"),
    ];
    for (direction, name) in names {
        let again = apply_checked(&turned.bytes, |source| {
            vec![Edit::SetCellProperties {
                cells: vec![paragraph_of(source, "A")],
                properties: vec![CellProperty::TextDirection(Some(direction))],
            }]
        });
        let own = format!(r#"<w:textDirection w:val="{name}"/>"#);
        assert!(body(&again.source).contains(&own), "{name}");
    }
    let upright = apply_checked(&turned.bytes, |source| {
        vec![Edit::SetCellProperties {
            cells: vec![paragraph_of(source, "A")],
            properties: vec![CellProperty::TextDirection(None)],
        }]
    });
    assert_eq!(body(&upright.source).matches("w:textDirection").count(), 1);
}

#[test]
fn a_cell_reads_its_text_direction_as_it_draws_it() {
    let names = [
        ("tbRl", Some(CellTextDirection::TopToBottom)),
        ("rl", Some(CellTextDirection::TopToBottom)),
        ("btLr", Some(CellTextDirection::BottomToTop)),
        ("tbRlV", Some(CellTextDirection::EastAsianTopToBottom)),
        ("rlV", Some(CellTextDirection::EastAsianTopToBottom)),
        ("lrTbV", Some(CellTextDirection::EastAsianHorizontal)),
        ("tbV", Some(CellTextDirection::EastAsianHorizontal)),
        ("lrTb", None),
        ("tb", None),
        ("lr", None),
        ("tbLrV", None),
        ("lrV", None),
        ("sideways", None),
    ];
    let cells = names
        .iter()
        .enumerate()
        .fold(String::new(), |mut all, (at, (name, _))| {
            let more = format!(r#"<w:textDirection w:val="{name}"/>"#);
            all.push_str(&cell(&format!("C{at}"), 600, &more));
            all
        });
    let widths = vec![600; names.len() + 1];
    let plain = cell("plain", 600, "");
    let source = open(&package(&table(&widths, "", &[format!("{cells}{plain}")])));
    for (at, (name, direction)) in names.iter().enumerate() {
        let paragraph = paragraph_of(&source, &format!("C{at}"));
        let cell = source.cell_of(paragraph).unwrap();
        assert_eq!(source.cell_text_direction(cell), Some(*direction), "{name}");
    }
    let paragraph = paragraph_of(&source, "plain");
    let cell = source.cell_of(paragraph).unwrap();
    assert_eq!(source.cell_text_direction(cell), Some(None));
    assert_eq!(source.cell_text_direction(paragraph), None, "no cell");
}

#[test]
fn header_rows_start_at_the_top_of_the_table_and_stop_with_the_header_rows_below_them() {
    let rows = [row(&["A", "B"]), row(&["C", "D"]), row(&["E", "F"])];
    let original = package(&table(&[3000, 3000], "", &rows));
    let header = "<w:trPr><w:tblHeader/></w:trPr>";
    let two = apply_checked(&original, |source| {
        vec![Edit::SetHeaderRows {
            first: paragraph_of(source, "A"),
            last: paragraph_of(source, "C"),
            repeat: true,
        }]
    });
    assert_eq!(body(&two.source).matches(header).count(), 2);
    assert_eq!(caret(&two), Some(paragraph_of(&two.source, "A")));
    let below_plain = refusal(&original, None, |source| {
        let e = paragraph_of(source, "E");
        Edit::SetHeaderRows {
            first: e,
            last: e,
            repeat: true,
        }
    });
    assert_eq!(below_plain, Refusal::InvalidValue);
    let three = apply_checked(&two.bytes, |source| {
        let e = paragraph_of(source, "E");
        vec![Edit::SetHeaderRows {
            first: e,
            last: e,
            repeat: true,
        }]
    });
    assert_eq!(body(&three.source).matches(header).count(), 3);
    let one = apply_checked(&three.bytes, |source| {
        let c = paragraph_of(source, "C");
        vec![Edit::SetHeaderRows {
            first: c,
            last: c,
            repeat: false,
        }]
    });
    assert_eq!(body(&one.source).matches(header).count(), 1);
}

#[test]
fn a_split_table_moves_the_rows_from_the_cell_down_to_a_new_table_after_an_empty_paragraph() {
    let rows = [
        cell("A", 3000, r#"<w:vMerge w:val="restart"/>"#) + &cell("B", 3000, ""),
        cell("", 3000, "<w:vMerge/>") + &cell("D", 3000, ""),
        cell("", 3000, "<w:vMerge/>") + &cell("F", 3000, ""),
    ];
    let original = package(&table(&[3000, 3000], r#"<w:jc w:val="center"/>"#, &rows));
    let split = apply_checked(&original, |source| {
        vec![Edit::SplitTable {
            cell: paragraph_of(source, "D"),
        }]
    });
    assert_eq!(
        shape(&split.source),
        "3000,3000 | A B // 3000,3000 | -^ D | -_ F"
    );
    assert_eq!(kinds(&split.source), ["tbl", "p", "tbl", "p"]);
    let xml = body(&split.source);
    let between = concat!(
        r#"</w:tbl><w:p/><w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>"#,
        r#"<w:jc w:val="center"/></w:tblPr><w:tblGrid>"#
    );
    assert!(xml.contains(between), "{xml}");
    let Some(Block::Paragraph(new)) = split.source.body_blocks().get(1).copied() else {
        panic!("a paragraph between the tables");
    };
    assert_eq!(caret(&split), Some(new));
    let before = apply_checked(&original, |source| {
        vec![Edit::SplitTable {
            cell: paragraph_of(source, "B"),
        }]
    });
    assert_eq!(kinds(&before.source), ["p", "tbl", "p"]);
    assert_eq!(shape(&before.source), shape(&open(&original)));
}

#[test]
fn shift_cells_left_moves_the_cells_on_the_right_and_the_grid_takes_their_sides() {
    let rows = [
        cell("A", 1000, "") + &cell("B", 2000, "") + &cell("C", 3000, ""),
        cell("D", 1000, "") + &cell("E", 2000, "") + &cell("F", 3000, ""),
    ];
    let original = package(&table(&[1000, 2000, 3000], "", &rows));
    let shifted = apply_checked(&original, |source| {
        let b = paragraph_of(source, "B");
        vec![Edit::DeleteCells {
            first: b,
            last: b,
            deletion: CellDeletion::ShiftLeft,
        }]
    });
    assert_eq!(
        shape(&shifted.source),
        "1000,2000,1000,2000 | A C:2 >1 | D E F:2"
    );
    assert_eq!(caret(&shifted), Some(paragraph_of(&shifted.source, "C")));
    let whole_row = apply_checked(&original, |source| {
        vec![Edit::DeleteCells {
            first: paragraph_of(source, "A"),
            last: paragraph_of(source, "C"),
            deletion: CellDeletion::ShiftLeft,
        }]
    });
    assert_eq!(shape(&whole_row.source), "1000,2000,3000 | D E F");
}

#[test]
fn shift_cells_up_moves_the_cells_below_up_with_empty_cells_at_the_bottom() {
    let rows = [row(&["A", "B"]), row(&["C", "D"]), row(&["E", "F"])];
    let original = package(&table(&[3000, 3000], "", &rows));
    let shifted = apply_checked(&original, |source| {
        let a = paragraph_of(source, "A");
        vec![Edit::DeleteCells {
            first: a,
            last: a,
            deletion: CellDeletion::ShiftUp,
        }]
    });
    assert_eq!(shape(&shifted.source), "3000,3000 | C B | E D | - F");
    assert_eq!(caret(&shifted), Some(paragraph_of(&shifted.source, "C")));
    let across = [
        row(&["A", "B"]),
        cell("C", 6000, r#"<w:gridSpan w:val="2"/>"#),
    ];
    let refused = refusal(
        &package(&table(&[3000, 3000], "", &across)),
        None,
        |source| {
            let a = paragraph_of(source, "A");
            Edit::DeleteCells {
                first: a,
                last: a,
                deletion: CellDeletion::ShiftUp,
            }
        },
    );
    assert_eq!(refused, Refusal::InvalidValue);
}

#[test]
fn delete_cells_of_whole_rows_or_columns_deletes_the_rows_or_the_columns() {
    let rows = [row(&["A", "B"]), row(&["C", "D"])];
    let original = package(&table(&[3000, 3000], "", &rows));
    let delete = |deletion| {
        apply_checked(&original, |source| {
            let a = paragraph_of(source, "A");
            vec![Edit::DeleteCells {
                first: a,
                last: a,
                deletion,
            }]
        })
    };
    assert_eq!(
        shape(&delete(CellDeletion::EntireRows).source),
        "3000,3000 | C D"
    );
    assert_eq!(
        shape(&delete(CellDeletion::EntireColumns).source),
        "3000 | B | D"
    );
}

#[test]
fn split_cells_across_share_the_width_and_the_blocks_of_the_cell() {
    let rows = [
        cell_of(&["a", "b", "c"]) + &cell("B", 3000, ""),
        row(&["C", "D"]),
    ];
    let original = package(&table(&[3000, 3000], "", &rows));
    let split = apply_checked(&original, |source| {
        let a = paragraph_of(source, "a");
        vec![Edit::SplitCells {
            first: a,
            last: a,
            columns: 2,
            rows: 1,
            merge: true,
        }]
    });
    assert_eq!(shape(&split.source), "1500,1500,3000 | a b+c B | C:2 D");
    assert_eq!(caret(&split), Some(paragraph_of(&split.source, "a")));
    let xml = body(&split.source);
    assert_eq!(
        xml.matches(r#"<w:tcW w:w="1500" w:type="dxa"/>"#).count(),
        2
    );
}

#[test]
fn split_cells_down_adds_rows_over_which_the_other_cells_of_the_row_merge() {
    let original = package(&table(&[3000, 3000], "", &[row(&["A", "B"])]));
    let split = apply_checked(&original, |source| {
        let a = paragraph_of(source, "A");
        vec![Edit::SplitCells {
            first: a,
            last: a,
            columns: 1,
            rows: 2,
            merge: true,
        }]
    });
    assert_eq!(shape(&split.source), "3000,3000 | A B^ | - -_");
}

#[test]
fn split_cells_after_a_merge_give_the_cells_back_in_the_order_of_the_text() {
    let rows = [row(&["A", "B"]), row(&["C", "D"])];
    let original = package(&table(&[3000, 3000], "", &rows));
    let split = apply_checked(&original, |source| {
        vec![Edit::SplitCells {
            first: paragraph_of(source, "A"),
            last: paragraph_of(source, "D"),
            columns: 2,
            rows: 2,
            merge: true,
        }]
    });
    assert_eq!(shape(&split.source), "3000,3000 | A B | C D");
}

#[test]
fn split_cells_of_a_vertical_merge_share_its_rows_and_need_a_count_that_divides_them() {
    let rows = [
        cell("A", 3000, r#"<w:vMerge w:val="restart"/>"#) + &cell("B", 3000, ""),
        cell("", 3000, "<w:vMerge/>") + &cell("D", 3000, ""),
    ];
    let original = package(&table(&[3000, 3000], "", &rows));
    let split = |rows| {
        move |source: &SourceDocument| {
            let a = paragraph_of(source, "A");
            Edit::SplitCells {
                first: a,
                last: a,
                columns: 1,
                rows,
                merge: false,
            }
        }
    };
    let two = apply_checked(&original, |source| vec![split(2)(source)]);
    assert_eq!(shape(&two.source), "3000,3000 | A B | - D");
    assert_eq!(refusal(&original, None, split(3)), Refusal::InvalidValue);
    assert_eq!(refusal(&original, None, split(0)), Refusal::InvalidValue);
}

#[test]
fn the_table_commands_without_a_tracked_form_are_refused_while_the_document_tracks_changes() {
    let original = tracked_table(&[row(&["A", "B"]), row(&["C", "D"])]);
    let commands: [fn(NodeKey) -> Edit; 5] = [
        |a| Edit::SplitCells {
            first: a,
            last: a,
            columns: 2,
            rows: 1,
            merge: false,
        },
        |a| Edit::DeleteCells {
            first: a,
            last: a,
            deletion: CellDeletion::ShiftLeft,
        },
        |a| Edit::SplitTable { cell: a },
        |a| Edit::SetHeaderRows {
            first: a,
            last: a,
            repeat: true,
        },
        |a| Edit::SetCellProperties {
            cells: vec![a],
            properties: vec![CellProperty::TextDirection(Some(
                CellTextDirection::TopToBottom,
            ))],
        },
    ];
    for command in commands {
        let refused = refusal(&original, Some(AUTHOR), |source| {
            command(paragraph_of(source, "C"))
        });
        assert_eq!(refused, Refusal::UntrackedEdit);
    }
    let rows_deleted = apply_checked_by(&original, Some(AUTHOR), |source| {
        let c = paragraph_of(source, "C");
        vec![Edit::DeleteCells {
            first: c,
            last: c,
            deletion: CellDeletion::EntireRows,
        }]
    });
    let xml = body(&rows_deleted.source);
    assert_eq!(xml.matches(r#"<w:trPr><w:del w:id=""#).count(), 1, "{xml}");
}
