//! Tests of the edits of Word's table commands beside the table controls: rows and tables
//! deleted while the document tracks its changes, Split Cells, Delete Cells, Split Table, Repeat
//! Header Rows and the text direction of cells.

use super::super::{Edit, EditPosition, HistoryMode, NewTable, Refusal};
use super::package::{all_paragraphs, apply_checked_by, body, open};
use super::table_controls::{AFTER, AUTHOR, paragraph_of, row, table, tracking};
use crate::text_source::Affinity;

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

#[test]
fn rows_deleted_while_tracking_stay_marked_until_a_review_takes_or_keeps_them() {
    let rows = [row(&["A", "B"]), row(&["C", "D"]), row(&["E", "F"])];
    let original = tracked_table(&rows);
    let applied = apply_checked_by(&original, Some(AUTHOR), |source| {
        vec![Edit::DeleteRows {
            first: paragraph_of(source, "C"),
            last: paragraph_of(source, "D"),
        }]
    });
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:tr>").count(), 3, "{xml}");
    assert_eq!(xml.matches(r#"<w:trPr><w:del w:id="#).count(), 1, "{xml}");
    assert_eq!(xml.matches("<w:delText>").count(), 2, "{xml}");
    assert!(xml.contains(r#"w:author="Alice""#));
    assert!(xml.contains("<w:delText>C</w:delText>"));
    let caret = applied.commit.selection.map(|range| range.start.paragraph);
    assert_eq!(caret, Some(paragraph_of(&applied.source, "E")));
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
    assert!(xml.contains(r#"<w:del w:id="#) && xml.contains(r#"w:author="Bob""#));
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
    assert_eq!(xml.matches(r#"<w:trPr><w:del w:id="#).count(), 2, "{xml}");
    let caret = applied.commit.selection.map(|range| range.start.paragraph);
    assert_eq!(caret, Some(paragraph_of(&applied.source, "after")));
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
    let mut untracked = open(&tracked_table(&[row(&["A", "B"])]));
    let a = paragraph_of(&untracked, "A");
    assert_eq!(
        untracked.apply(
            &[Edit::DeleteRows { first: a, last: a }],
            None,
            HistoryMode::New
        ),
        Err(Refusal::MissingRevisionAuthor)
    );
}
