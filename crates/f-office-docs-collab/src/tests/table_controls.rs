//! Tables in a room: a table inserted in a cell of another table, which every copy holds and
//! types in; the edits of Word's table controls of one copy (merged cells, distributed and
//! fitted columns, a resized and a moved table) while another types in a cell; and a table and
//! rows that a person suggests, which every copy shows marked and which an acceptance keeps and
//! a rejection takes away; and a table that stands twice, whose twins every copy keeps equal.

use f_office::transaction::{
    CellDeletion, CellProperty, CellTextDirection, TableFit, VerticalMerge,
};
use loro::{LoroText, LoroValue, TextDelta};

use crate::content::{TABLE_ID, TABLE_MARK};
use crate::store::BODY;

use super::review::{ADA, BO, room as review_room, sign_in, suggest};
use super::*;

/// The first paragraph of the cell at `row` and `column` of the table `table` of `source`.
fn cell_paragraph(
    source: &SourceDocument,
    table: NodeKey,
    (row, column): (usize, usize),
) -> NodeKey {
    let cell = source.table_elements(table).unwrap().rows[row].cells[column].cell;
    cell_paragraphs(source, cell)[0]
}

/// The first paragraph of the cell at `row` and `column` of the first table of `client`.
fn first_table_cell(client: &Client, place: (usize, usize)) -> NodeKey {
    let source = client.source();
    cell_paragraph(source, tables(source)[0], place)
}

/// The first table within the cell at `row` and `column` of the first table of `source`.
fn inner_table(source: &SourceDocument, (row, column): (usize, usize)) -> NodeKey {
    let outer = tables(source)[0];
    let cell = source.table_elements(outer).unwrap().rows[row].cells[column].cell;
    let blocks = source.cell_blocks(cell).unwrap();
    let found = blocks.into_iter().find_map(|block| match block {
        Block::Table(node) => Some(node),
        _ => None,
    });
    found.unwrap()
}

/// The edit that types `text` at the start of `paragraph` of `client`.
fn typed(client: &Client, paragraph: NodeKey, text: &str) -> Edit {
    Edit::ReplaceText {
        range: EditRange::caret(typing(client.source(), paragraph, 0)),
        text: text.to_owned(),
    }
}

#[test]
fn a_table_inserted_in_a_cell_reaches_every_copy_and_takes_their_edits() {
    let mut room = Room::new(&document(&["one"], Some((2, 2))), &[1, 2]);
    let paragraph = first_table_cell(&room.clients[0], (0, 1));
    let at = EditPosition::new(paragraph, 0, Affinity::After);
    let table = NewTable::new(2, 2, 3000);
    edit(room.client(0), Edit::InsertTable { at, table });
    room.sync();
    room.check();
    let source = room.clients[1].source();
    let deep = cell_paragraph(source, inner_table(source, (0, 1)), (1, 1));
    let change = typed(&room.clients[1], deep, "deep");
    edit(room.client(1), change);
    room.sync();
    room.check();
    assert!(dump(room.clients[0].source()).contains("\"deep\""));
    let source = room.clients[0].source();
    let cell = source.cell_of(cell_paragraph(source, inner_table(source, (0, 1)), (0, 0)));
    let (first, last) = (cell.unwrap(), cell.unwrap());
    edit(room.client(0), Edit::DeleteRows { first, last });
    room.sync();
    room.check();
    let source = room.clients[1].source();
    let rows = source
        .table_elements(inner_table(source, (0, 1)))
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 1);
}

#[test]
fn the_table_controls_of_one_copy_reach_every_copy_while_another_types() {
    let mut room = Room::new(&document(&["one"], Some((2, 3))), &[1, 2]);
    let before = texts(room.clients[0].source());
    let steps: [fn(&Client) -> Edit; 6] = [
        |client| Edit::MergeCells {
            first: first_table_cell(client, (0, 0)),
            last: first_table_cell(client, (0, 1)),
        },
        |client| Edit::DistributeColumns {
            first: first_table_cell(client, (1, 0)),
            last: first_table_cell(client, (1, 2)),
        },
        |client| Edit::FitTable {
            table: first_table_cell(client, (1, 0)),
            fit: TableFit::Window,
        },
        |client| Edit::ResizeTable {
            table: first_table_cell(client, (1, 0)),
            width: 6000,
        },
        |client| Edit::MoveTable {
            table: first_table_cell(client, (1, 0)),
            x: 720,
            y: 240,
        },
        |client| Edit::FitTable {
            table: first_table_cell(client, (1, 0)),
            fit: TableFit::FixedWidths,
        },
    ];
    for (index, step) in steps.iter().enumerate() {
        let change = step(&room.clients[0]);
        edit(room.client(0), change);
        let cell = first_table_cell(&room.clients[1], (1, 1));
        let change = typed(&room.clients[1], cell, "x");
        edit(room.client(1), change);
        room.sync();
        room.check();
        assert_eq!(
            texts(room.clients[0].source()),
            before,
            "step {index} keeps the body's paragraphs"
        );
    }
    let dumped = dump(room.clients[1].source());
    // The merged cell spans two columns (`cell 0 2`), and the table floats.
    assert!(
        dumped.contains("tblpPr") && dumped.contains("cell 0 2"),
        "{dumped}"
    );
}

#[test]
fn a_suggested_table_reaches_every_copy_marked_and_a_rejection_takes_it_away() {
    let mut room = review_room(&["one two"]);
    let before = texts(room.clients[0].source());
    let paragraph = body_paragraphs(room.clients[0].source())[0];
    let at = EditPosition::new(paragraph, 3, Affinity::Before);
    let table = NewTable::new(2, 2, 4000);
    suggest(room.client(0), Edit::InsertTable { at, table });
    room.sync();
    room.check();
    let source = room.clients[1].source();
    assert_eq!(tables(source).len(), 2);
    let rows = source.table_elements(tables(source)[0]).unwrap().rows;
    let marked = |row: &f_office::transaction::RowElements| {
        row.properties
            .iter()
            .any(|property| property.name == "w:ins")
    };
    assert!(rows.len() == 2 && rows.iter().all(marked));
    edit(
        room.client(1),
        Edit::ReviewAll {
            author: None,
            accept: false,
        },
    );
    room.sync();
    room.check();
    assert_eq!(texts(room.clients[0].source()), before);
    assert_eq!(tables(room.clients[0].source()).len(), 1);
}

/// A merged cell whose own column another copy deleted keeps its text, and what is typed in it, in
/// every copy when a row goes: the cell then stands under the key of a column that is left.
#[test]
fn a_merged_cell_keeps_its_text_when_its_column_and_then_a_row_go() {
    let mut room = Room::new(&document(&["one"], Some((2, 3))), &[1, 2, 3]);
    let merge = Edit::MergeCells {
        first: first_table_cell(&room.clients[0], (0, 0)),
        last: first_table_cell(&room.clients[0], (0, 1)),
    };
    edit(room.client(0), merge);
    room.sync();
    room.check();
    let first = first_table_cell(&room.clients[1], (1, 0));
    let last = first;
    edit(room.client(1), Edit::DeleteColumns { first, last });
    room.sync();
    room.check();
    let client = &room.clients[2];
    let own = typed(client, first_table_cell(client, (0, 0)), "typed ");
    edit(room.client(2), own);
    let first = first_table_cell(&room.clients[2], (1, 0));
    let last = first;
    edit(room.client(2), Edit::DeleteRows { first, last });
    room.sync();
    room.check();
    for client in &room.clients {
        let text = client.source().text(first_table_cell(client, (0, 0)));
        assert!(text.unwrap().text().starts_with("typed "));
    }
}

/// The rejection of a suggested row that starts a vertical merge starts the merge in the row
/// below it, in every copy and in the file.
#[test]
fn a_rejected_row_hands_its_merge_to_the_next() {
    let mut room = review_room(&["one"]);
    let below = |client: &Client, count| Edit::InsertRows {
        cell: first_table_cell(client, (0, 0)),
        below: true,
        count,
    };
    let rows = below(&room.clients[0], 2);
    edit(room.client(0), rows);
    let row = below(&room.clients[0], 1);
    suggest(room.client(0), row);
    let merge = Edit::MergeCells {
        first: first_table_cell(&room.clients[0], (1, 0)),
        last: first_table_cell(&room.clients[0], (3, 0)),
    };
    edit(room.client(0), merge);
    room.sync();
    room.check();
    let (author, accept) = (None, false);
    edit(room.client(1), Edit::ReviewAll { author, accept });
    room.sync();
    room.check();
    let source = room.clients[0].source();
    let rows = source.table_elements(tables(source)[0]).unwrap().rows;
    let merges: Vec<VerticalMerge> = rows.iter().map(|row| row.cells[0].merge).collect();
    let wanted = [
        VerticalMerge::None,
        VerticalMerge::Restart,
        VerticalMerge::Continue,
    ];
    assert_eq!(merges, wanted);
}

#[test]
fn suggested_rows_reach_every_copy_and_an_acceptance_keeps_them() {
    let mut room = review_room(&["one"]);
    let cell = room.clients[0]
        .source()
        .cell_of(first_table_cell(&room.clients[0], (0, 1)));
    suggest(
        room.client(0),
        Edit::InsertRows {
            cell: cell.unwrap(),
            below: true,
            count: 2,
        },
    );
    room.sync();
    room.check();
    assert_ne!(room.clients[1].source().tracked_changes(), []);
    edit(
        room.client(1),
        Edit::ReviewAll {
            author: None,
            accept: true,
        },
    );
    room.sync();
    room.check();
    let source = room.clients[0].source();
    assert_eq!(
        source.table_elements(tables(source)[0]).unwrap().rows.len(),
        3
    );
    assert_eq!(source.tracked_changes(), []);
}

/// The ID that the first table's character of the text `text` holds.
fn first_table_id(text: &LoroText) -> LoroValue {
    let found = text.to_delta().into_iter().find_map(|item| match item {
        TextDelta::Insert { insert, attributes } if insert.contains(TABLE_MARK) => {
            attributes.and_then(|marks| marks.get(TABLE_ID).cloned())
        }
        _ => None,
    });
    found.unwrap()
}

#[test]
fn an_edit_of_a_table_that_stands_twice_reaches_both_twins() {
    let mut room = Room::new(&document(&["one"], Some((1, 2))), &[1, 2]);
    // The character of the table stands once more at the start of the body, as after several
    // copies brought it back.
    let other = room.clients[0].doc().loro().fork();
    let known = other.oplog_vv();
    let body = other.get_text(BODY);
    let id = first_table_id(&body);
    body.insert(0, &TABLE_MARK.to_string()).unwrap();
    body.mark(0..1, TABLE_ID, id).unwrap();
    other.commit();
    let update = other.export(loro::ExportMode::updates(&known)).unwrap();
    for copy in 0..2 {
        room.deliver(copy, std::slice::from_ref(&update));
    }
    room.check();
    assert_eq!(tables(room.clients[1].source()).len(), 2, "both twins show");
    // Each copy types in another twin; every twin of every copy takes both texts.
    for (copy, twin, text) in [(0, 0, "first "), (1, 1, "second ")] {
        let source = room.clients[copy].source();
        let paragraph = cell_paragraph(source, tables(source)[twin], (0, 1));
        let change = typed(&room.clients[copy], paragraph, text);
        edit(room.client(copy), change);
        room.sync();
        room.check();
        for (index, client) in room.clients.iter().enumerate() {
            let source = client.source();
            for table in tables(source) {
                let paragraph = cell_paragraph(source, table, (0, 1));
                let held = source.text(paragraph).unwrap().text().to_owned();
                assert!(
                    held.starts_with(text),
                    "copy {index} after {text:?}: {held:?}"
                );
            }
        }
    }
}

/// The cell at `row` and `column` of the first table of `client`.
fn first_table_cell_node(client: &Client, (row, column): (usize, usize)) -> NodeKey {
    let source = client.source();
    let rows = source.table_elements(tables(source)[0]).unwrap().rows;
    rows[row].cells[column].cell
}

#[test]
fn the_table_commands_of_one_copy_reach_every_copy_while_another_types() {
    let mut room = Room::new(&document(&["one"], Some((3, 3))), &[1, 2]);
    let steps: [fn(&Client) -> Edit; 7] = [
        |client| Edit::SplitCells {
            first: first_table_cell(client, (0, 0)),
            last: first_table_cell(client, (0, 0)),
            columns: 2,
            rows: 2,
            merge: false,
        },
        |client| Edit::DeleteCells {
            first: first_table_cell(client, (0, 1)),
            last: first_table_cell(client, (0, 1)),
            deletion: CellDeletion::ShiftLeft,
        },
        |client| Edit::DeleteCells {
            first: first_table_cell(client, (2, 2)),
            last: first_table_cell(client, (2, 2)),
            deletion: CellDeletion::ShiftUp,
        },
        |client| Edit::SetHeaderRows {
            first: first_table_cell(client, (0, 0)),
            last: first_table_cell(client, (0, 0)),
            repeat: true,
        },
        |client| Edit::SetCellProperties {
            cells: vec![first_table_cell_node(client, (2, 0))],
            properties: vec![CellProperty::TextDirection(Some(
                CellTextDirection::BottomToTop,
            ))],
        },
        |client| Edit::SplitCells {
            first: first_table_cell(client, (2, 0)),
            last: first_table_cell(client, (2, 1)),
            columns: 1,
            rows: 1,
            merge: true,
        },
        |client| Edit::SplitTable {
            cell: first_table_cell(client, (2, 0)),
        },
    ];
    for (index, step) in steps.iter().enumerate() {
        let change = step(&room.clients[0]);
        edit(room.client(0), change);
        let cell = first_table_cell(&room.clients[1], (1, 1));
        let change = typed(&room.clients[1], cell, "x");
        edit(room.client(1), change);
        room.sync();
        room.check();
        let source = room.clients[1].source();
        assert!(!tables(source).is_empty(), "step {index}");
    }
    let source = room.clients[0].source();
    assert_eq!(tables(source).len(), 2, "the split table stands as two");
    let dumped = dump(room.clients[1].source());
    assert!(
        dumped.contains("tblHeader") && dumped.contains("btLr"),
        "{dumped}"
    );
}

#[test]
fn a_split_table_and_deleted_cells_of_one_copy_meet_the_typing_of_another_in_each_order() {
    for first in 0..2 {
        let mut room = Room::new(&document(&["one"], Some((3, 2))), &[1, 2]);
        let split = Edit::SplitTable {
            cell: first_table_cell(&room.clients[0], (1, 0)),
        };
        // The text goes into a row that stays in the first table. The rows from the split down
        // reach the room as the rows of a new table, so text that another copy types in them
        // before it takes the split stays with the rows that went.
        let above = typed(
            &room.clients[1],
            first_table_cell(&room.clients[1], (0, 1)),
            "a-",
        );
        edit(room.client(0), split);
        edit(room.client(1), above);
        let updates: Vec<Vec<Vec<u8>>> = (0..2).map(|index| room.take(index)).collect();
        let second = 1 - first;
        room.deliver(second, &updates[first]);
        room.deliver(first, &updates[second]);
        room.check();
        let source = room.clients[0].source();
        assert_eq!(tables(source).len(), 2, "order {first}");
        assert!(dump(source).contains("a-r0c1"), "order {first}");
        let source = room.clients[1].source();
        let lower = source.table_elements(tables(source)[1]).unwrap().rows;
        let cell = cell_paragraphs(source, lower[1].cells[1].cell)[0];
        let below = typed(&room.clients[1], cell, "b-");
        edit(room.client(1), below);
        room.sync();
        room.check();
        assert!(dump(room.clients[0].source()).contains("b-r2c1"));
        let cell = first_table_cell(&room.clients[0], (0, 0));
        let deleted = Edit::DeleteCells {
            first: cell,
            last: cell,
            deletion: CellDeletion::ShiftUp,
        };
        edit(room.client(0), deleted);
        let change = typed(
            &room.clients[1],
            first_table_cell(&room.clients[1], (0, 1)),
            "c-",
        );
        edit(room.client(1), change);
        room.sync();
        room.check();
        assert!(dump(room.clients[1].source()).contains("c-a-r0c1"));
    }
}

#[test]
fn suggested_row_deletions_reach_every_copy_marked_and_a_review_keeps_or_takes_them() {
    for accept in [false, true] {
        let mut room = Room::new(&document(&["one"], Some((3, 2))), &[1, 2]);
        sign_in(room.client(0), "Ada", Some(ADA));
        sign_in(room.client(1), "Bo", Some(BO));
        let first = room.clients[0]
            .source()
            .cell_of(first_table_cell(&room.clients[0], (1, 0)))
            .unwrap();
        let last = room.clients[0]
            .source()
            .cell_of(first_table_cell(&room.clients[0], (2, 1)))
            .unwrap();
        suggest(room.client(0), Edit::DeleteRows { first, last });
        room.sync();
        room.check();
        let source = room.clients[1].source();
        let rows = source.table_elements(tables(source)[0]).unwrap().rows;
        let deleted = |row: &f_office::transaction::RowElements| {
            row.properties
                .iter()
                .any(|property| property.name == "w:del")
        };
        assert_eq!(rows.len(), 3, "the rows stay while they are suggested");
        assert_eq!(rows.iter().filter(|row| deleted(row)).count(), 2);
        edit(
            room.client(1),
            Edit::ReviewAll {
                author: None,
                accept,
            },
        );
        room.sync();
        room.check();
        let source = room.clients[0].source();
        let rows = source.table_elements(tables(source)[0]).unwrap().rows;
        assert_eq!(rows.len(), if accept { 1 } else { 3 }, "accept {accept}");
        assert!(!rows.iter().any(deleted));
        assert_eq!(source.tracked_changes(), []);
    }
}

/// The other copy takes the new place of the comment and the deletion of its old row at once.
#[test]
fn a_comment_that_left_a_row_stays_on_every_copy_when_the_row_goes() {
    let mut room = Room::new(&document(&["one"], Some((2, 2))), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Bo", Some(BO));
    let paragraph = first_table_cell(&room.clients[0], (0, 0));
    let at = |paragraph| EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After));
    edit(
        room.client(0),
        Edit::AddComment {
            range: at(paragraph),
            text: "Here?".to_owned(),
            date: None,
        },
    );
    room.sync();
    let source = room.clients[0].source();
    let comment = source.comment_threads()[0].comment.id.clone();
    let range = at(body_paragraphs(source)[0]);
    let cell = source.cell_of(paragraph).unwrap();
    edit(room.client(0), Edit::MoveComment { comment, range });
    edit(
        room.client(0),
        Edit::DeleteRows {
            first: cell,
            last: cell,
        },
    );
    room.sync();
    room.check();
    assert_eq!(room.clients[1].source().comment_threads().len(), 1);
}

#[test]
fn a_deleted_table_goes_from_every_copy() {
    let mut room = Room::new(&document(&["one"], Some((1, 2))), &[1, 2]);
    let table = tables(room.clients[0].source())[0];
    edit(room.client(0), Edit::DeleteTable { table });
    room.sync();
    room.check();
    assert_eq!(tables(room.clients[1].source()), []);
}

#[test]
fn a_suggested_deletion_of_a_table_reaches_every_copy_and_an_acceptance_takes_it_away() {
    let mut room = review_room(&["one"]);
    let table = tables(room.clients[0].source())[0];
    suggest(room.client(0), Edit::DeleteTable { table });
    room.sync();
    room.check();
    assert_eq!(tables(room.clients[1].source()).len(), 1);
    assert_ne!(room.clients[1].source().tracked_changes(), []);
    edit(
        room.client(1),
        Edit::ReviewAll {
            author: None,
            accept: true,
        },
    );
    room.sync();
    room.check();
    assert_eq!(tables(room.clients[0].source()), []);
}
