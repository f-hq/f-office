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

#[test]
fn the_table_edits_run_in_editing_and_only_the_tracked_ones_in_suggesting() {
    let mut session = three_by_three();
    let split = TableEdit::SplitCells {
        columns: 2,
        rows: 1,
        merge: false,
    };
    let rows = TableEdit::DeleteCells {
        deletion: CellDeletion::EntireRows,
    };
    let left = TableEdit::DeleteCells {
        deletion: CellDeletion::ShiftLeft,
    };
    for edit in [split, rows, left, TableEdit::SplitTable] {
        assert!(session.can_edit_table(edit), "{edit:?} in Editing");
    }
    session.set_revision_author(Some("Reviewer".to_owned()));
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    assert!(session.can_edit_table(rows), "a tracked deletion of rows");
    assert!(session.can_delete_cells());
    for edit in [split, left, TableEdit::SplitTable] {
        assert!(
            !session.can_edit_table(edit),
            "{edit:?} has no tracked form"
        );
        assert_eq!(
            session.dispatch(EditorCommand::EditTable(edit)),
            Err(EditRefusal::Refused(
                f_office::transaction::Refusal::UntrackedEdit
            )),
            "the session refuses what the menus turn off"
        );
    }
    assert_eq!(
        session.dispatch(EditorCommand::OpenSplitCells),
        Err(EditRefusal::Refused(
            f_office::transaction::Refusal::UntrackedEdit
        ))
    );
    run(&mut session, EditorCommand::OpenDeleteCells);
    assert_eq!(
        session.view_state().active_dialog,
        Some(UiDialog::DeleteCells)
    );
}

#[test]
fn no_table_edit_runs_in_viewing_for_a_commenter_or_away_from_the_tables() {
    let mut session = three_by_three();
    session.set_editing_access(EditingAccess::Comment);
    let rows = TableEdit::DeleteCells {
        deletion: CellDeletion::EntireRows,
    };
    assert!(
        !session.can_edit_table(rows),
        "a commenter changes no table"
    );
    assert!(!session.can_delete_cells());
    assert_eq!(
        session.dispatch(EditorCommand::OpenDeleteCells),
        Err(EditRefusal::NotAllowed)
    );
    session.set_editing_access(EditingAccess::Edit);
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    assert!(!session.can_edit_table(TableEdit::SplitTable));
    assert_eq!(
        session.dispatch(EditorCommand::OpenTextDirection),
        Err(EditRefusal::NotAllowed)
    );
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Editing),
    );
    select(&mut session, 9, 0, 0);
    assert!(!session.can_edit_table(TableEdit::SplitTable));
    assert_eq!(
        session.dispatch(EditorCommand::OpenSplitCells),
        Err(EditRefusal::InvalidPosition)
    );
    assert_eq!(session.cell_text_direction(), None);
}

#[test]
fn the_dialogs_open_in_a_table_and_text_direction_reads_the_cell() {
    let mut session = three_by_three();
    for (command, dialog) in [
        (EditorCommand::OpenSplitCells, UiDialog::SplitCells),
        (EditorCommand::OpenDeleteCells, UiDialog::DeleteCells),
        (EditorCommand::OpenTextDirection, UiDialog::TextDirection),
    ] {
        run(&mut session, command);
        assert_eq!(session.view_state().active_dialog, Some(dialog));
    }
    assert_eq!(session.cell_text_direction(), Some(None));
    for direction in CellTextDirection::ALL {
        edit_table(
            &mut session,
            TableEdit::TextDirection {
                direction: Some(direction),
            },
        );
        assert_eq!(session.cell_text_direction(), Some(Some(direction)));
    }
}

#[test]
fn ctrl_shift_enter_splits_the_table_and_backspace_on_cells_opens_delete_cells() {
    let mut session = three_by_three();
    run(&mut session, EditorCommand::InsertColumnBreak);
    assert_eq!(main_xml(&session).matches("<w:tbl>").count(), 2);
    assert!(!main_xml(&session).contains("w:type=\"column\""));
    run(&mut session, EditorCommand::Undo);
    select(&mut session, 4, 0, 0);
    let cell = session.table_part_selection(TablePart::Cells).unwrap();
    run(&mut session, EditorCommand::SetSelection(cell));
    run(&mut session, EditorCommand::DeleteBackward);
    assert_eq!(
        session.view_state().active_dialog,
        Some(UiDialog::DeleteCells)
    );
    assert_eq!(main_xml(&session).matches("<w:tc>").count(), 9);
    let row = session.table_part_selection(TablePart::Rows).unwrap();
    run(&mut session, EditorCommand::SetSelection(row));
    run(&mut session, EditorCommand::DeleteBackward);
    assert_eq!(
        main_xml(&session).matches("<w:tc>").count(),
        6,
        "Backspace on a whole row deletes the row"
    );
}
