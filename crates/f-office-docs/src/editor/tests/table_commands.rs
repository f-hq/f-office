//! The commands of Word's table commands beside the table controls in the session: Split Cells,
//! Delete Cells, Split Table, Repeat Header Rows and Text Direction, each one step of the
//! history, on the block of cells that the selection takes.

use f_office::transaction::{CellDeletion, CellTextDirection, TablePart};

use super::table_controls::three_by_three;
use super::*;

/// Runs the table edit `edit` in `session`.
fn edit_table(session: &mut EditorSession, edit: TableEdit) {
    run(session, EditorCommand::EditTable(edit));
}

#[test]
fn split_cells_and_delete_cells_change_the_cell_of_the_caret_in_one_step() {
    let mut session = three_by_three();
    let cells = |session: &EditorSession| main_xml(session).matches("<w:tc>").count();
    edit_table(
        &mut session,
        TableEdit::SplitCells {
            columns: 2,
            rows: 1,
            merge: true,
        },
    );
    assert_eq!(cells(&session), 10);
    run(&mut session, EditorCommand::Undo);
    assert_eq!(cells(&session), 9);
    select(&mut session, 4, 0, 0);
    edit_table(
        &mut session,
        TableEdit::DeleteCells {
            deletion: CellDeletion::ShiftLeft,
        },
    );
    assert_eq!(cells(&session), 8);
    assert!(main_xml(&session).contains(r#"<w:gridAfter w:val="1"/>"#));
}

#[test]
fn split_table_makes_two_tables_with_a_paragraph_between_them() {
    let mut session = three_by_three();
    edit_table(&mut session, TableEdit::SplitTable);
    let xml = main_xml(&session);
    assert_eq!(xml.matches("<w:tbl>").count(), 2);
    assert!(xml.contains("</w:tbl><w:p/><w:tbl>"), "{xml}");
    assert_eq!(session.selection().focus.paragraph, paragraph(&session, 3));
}

#[test]
fn repeat_header_rows_runs_at_the_top_of_the_table_and_below_its_header_rows() {
    let mut session = three_by_three();
    select(&mut session, 7, 0, 0);
    assert_eq!(
        session.header_rows(),
        None,
        "below a row that does not repeat"
    );
    select(&mut session, 1, 0, 0);
    assert_eq!(session.header_rows(), Some(false));
    edit_table(&mut session, TableEdit::RepeatHeaderRows { repeat: true });
    assert_eq!(session.header_rows(), Some(true));
    select(&mut session, 4, 0, 0);
    assert_eq!(session.header_rows(), Some(false), "below the header row");
    select(&mut session, 9, 0, 0);
    assert_eq!(session.header_rows(), None, "away from the table");
}

#[test]
fn text_direction_turns_each_cell_of_the_selection() {
    let mut session = three_by_three();
    let turned = |session: &EditorSession| {
        (main_xml(session).matches(r#"<w:textDirection w:val="btLr"/>"#)).count()
    };
    let direction = |direction| TableEdit::TextDirection { direction };
    edit_table(
        &mut session,
        direction(Some(CellTextDirection::BottomToTop)),
    );
    assert_eq!(turned(&session), 1);
    let row = session.table_part_selection(TablePart::Rows).unwrap();
    run(&mut session, EditorCommand::SetSelection(row));
    edit_table(
        &mut session,
        direction(Some(CellTextDirection::BottomToTop)),
    );
    assert_eq!(turned(&session), 3);
    edit_table(&mut session, direction(None));
    assert_eq!(turned(&session), 0);
}
