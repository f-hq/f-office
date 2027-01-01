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

/// Merge Cells is off for one cell, as in Word, and on for a row of three.
#[test]
fn merge_cells_needs_a_block_of_two_cells_or_more() {
    let mut session = three_by_three();
    assert!(!session.can_edit_table(TableEdit::MergeCells));
    assert!(
        session
            .dispatch(EditorCommand::EditTable(TableEdit::MergeCells))
            .is_err()
    );
    let row = session.table_part_selection(TablePart::Rows).unwrap();
    run(&mut session, EditorCommand::SetSelection(row));
    assert!(session.can_edit_table(TableEdit::MergeCells));
}

/// Split Cells, Delete Cells of entire rows and shifted left, and Split Table.
const SOME_TABLE_EDITS: [TableEdit; 4] = [
    TableEdit::SplitCells {
        columns: 2,
        rows: 1,
        merge: false,
    },
    TableEdit::DeleteCells {
        deletion: CellDeletion::EntireRows,
    },
    TableEdit::DeleteCells {
        deletion: CellDeletion::ShiftLeft,
    },
    TableEdit::SplitTable,
];

#[test]
fn the_table_edits_run_in_editing() {
    let session = three_by_three();
    for edit in SOME_TABLE_EDITS {
        assert!(session.can_edit_table(edit), "{edit:?} in Editing");
    }
}

#[test]
fn only_the_tracked_table_edits_run_in_suggesting() {
    let mut session = three_by_three();
    session.set_revision_author(Some("Reviewer".to_owned()));
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    let rows = TableEdit::DeleteCells {
        deletion: CellDeletion::EntireRows,
    };
    assert_eq!(
        (session.can_edit_table(rows), session.can_delete_cells()),
        (true, true),
        "a tracked deletion of rows"
    );
    for edit in SOME_TABLE_EDITS.into_iter().filter(|&edit| edit != rows) {
        assert_eq!(
            (
                session.can_edit_table(edit),
                session.dispatch(EditorCommand::EditTable(edit))
            ),
            (
                false,
                Err(EditRefusal::Refused(
                    f_office::transaction::Refusal::UntrackedEdit
                ))
            ),
            "{edit:?} has no tracked form, and the session refuses what the menus turn off"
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
fn no_table_edit_runs_for_a_commenter() {
    let mut session = three_by_three();
    session.set_editing_access(EditingAccess::Comment);
    let rows = TableEdit::DeleteCells {
        deletion: CellDeletion::EntireRows,
    };
    assert_eq!(
        (session.can_edit_table(rows), session.can_delete_cells()),
        (false, false),
        "a commenter changes no table"
    );
    for dialog in TABLE_DIALOGS {
        assert!(!session.can_open_table_dialog(dialog), "{dialog:?}");
    }
    assert_eq!(
        session.dispatch(EditorCommand::OpenDeleteCells),
        Err(EditRefusal::NotAllowed)
    );
}

#[test]
fn no_table_edit_runs_in_viewing() {
    let mut session = three_by_three();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    assert!(!session.can_edit_table(TableEdit::SplitTable));
    assert_eq!(
        session.dispatch(EditorCommand::OpenTextDirection),
        Err(EditRefusal::NotAllowed)
    );
}

#[test]
fn no_table_edit_runs_away_from_the_tables() {
    let mut session = three_by_three();
    select(&mut session, 9, 0, 0);
    assert!(!session.can_edit_table(TableEdit::SplitTable));
    assert!(!session.can_open_table_dialog(UiDialog::SplitCells));
    assert_eq!(
        session.dispatch(EditorCommand::OpenSplitCells),
        Err(EditRefusal::InvalidPosition)
    );
    assert_eq!(session.cell_text_direction(), None);
}

/// The dialogs of the table cells.
const TABLE_DIALOGS: [UiDialog; 3] = [
    UiDialog::SplitCells,
    UiDialog::DeleteCells,
    UiDialog::TextDirection,
];

#[test]
fn the_dialogs_open_in_a_table_and_text_direction_reads_the_cell() {
    let mut session = three_by_three();
    assert!(
        !session.can_open_table_dialog(UiDialog::PageSetup),
        "no other dialog is a table's"
    );
    for (command, dialog) in [
        (EditorCommand::OpenSplitCells, UiDialog::SplitCells),
        (EditorCommand::OpenDeleteCells, UiDialog::DeleteCells),
        (EditorCommand::OpenTextDirection, UiDialog::TextDirection),
    ] {
        assert!(session.can_open_table_dialog(dialog), "{dialog:?}");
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

#[test]
fn the_toggle_of_repeat_header_rows_and_table_properties_set_the_header_rows_in_one_step() {
    let mut session = three_by_three();
    let headers = |session: &EditorSession| main_xml(session).matches("<w:tblHeader/>").count();
    assert_eq!(
        session.dispatch(EditorCommand::ToggleHeaderRows),
        Err(EditRefusal::InvalidPosition),
        "below a row that does not repeat"
    );
    select(&mut session, 1, 0, 0);
    run(&mut session, EditorCommand::ToggleHeaderRows);
    assert_eq!((headers(&session), session.header_rows()), (1, Some(true)));
    run(&mut session, EditorCommand::ToggleHeaderRows);
    assert_eq!(headers(&session), 0);
    run(
        &mut session,
        EditorCommand::SetCellSize {
            height_twips: Some(900),
            width_twips: None,
            header_rows: Some(true),
        },
    );
    let height =
        |session: &EditorSession| main_xml(session).contains(r#"<w:trHeight w:val="900"/>"#);
    assert_eq!((headers(&session), height(&session)), (1, true));
    run(&mut session, EditorCommand::Undo);
    assert_eq!(
        (headers(&session), height(&session)),
        (0, false),
        "one undo takes both back"
    );
}

/// The text of each cell of the session's first table, row after row, `-` for an empty cell.
fn cell_texts(session: &EditorSession) -> Vec<String> {
    let source = session.source();
    let table = (source.body_blocks().into_iter())
        .find_map(|block| match block {
            f_office::transaction::Block::Table(table) => Some(table),
            _ => None,
        })
        .unwrap();
    let rows = source.table_elements(table).unwrap().rows;
    rows.iter()
        .flat_map(|row| row.cells.iter())
        .map(|cell| {
            let range = source.cell_contents(cell.cell).unwrap();
            let text = source.plain_text(Some(range));
            if text.is_empty() {
                "-".to_owned()
            } else {
                text
            }
        })
        .collect()
}

/// A 3 by 3 table whose cells hold the letters A to I.
fn lettered() -> EditorSession {
    let mut session = three_by_three();
    for (index, letter) in ["A", "B", "C", "D", "E", "F", "G", "H", "I"]
        .iter()
        .enumerate()
    {
        select(&mut session, index, 0, 0);
        run(
            &mut session,
            EditorCommand::InsertText((*letter).to_owned()),
        );
    }
    session
}

#[test]
fn a_drag_of_selected_cells_moves_their_contents_into_the_cells_at_the_drop_in_one_step() {
    let mut session = lettered();
    select(&mut session, 0, 0, 0);
    let first = session.selection().focus;
    select(&mut session, 1, 0, 0);
    let second = session.selection().focus;
    let block = Selection::of_cells(
        first,
        EditPosition::new(second.paragraph, 1, Affinity::Before),
        TablePart::Cells,
    );
    run(&mut session, EditorCommand::SetSelection(block));
    assert_eq!(session.selected_cell_block().unwrap().cells.len(), 2);
    let to = EditPosition::new(paragraph(&session, 7), 0, Affinity::After);
    assert_eq!(session.cell_drop(to).map(|cells| cells.len()), Some(2));
    run(
        &mut session,
        EditorCommand::MoveSelection { to, copy: false },
    );
    assert_eq!(
        cell_texts(&session),
        ["-", "-", "C", "D", "E", "F", "G", "A", "B"]
    );
    let block = session.selected_cell_block().unwrap();
    assert_eq!(
        (block.rows, block.columns, block.part),
        ((2, 2), (1, 3), TablePart::Cells)
    );
    run(&mut session, EditorCommand::Undo);
    assert_eq!(
        cell_texts(&session),
        ["A", "B", "C", "D", "E", "F", "G", "H", "I"],
        "one undo takes the move back"
    );
}

#[test]
fn a_drop_of_cells_in_them_or_away_from_the_table_is_none_and_ctrl_copies() {
    let mut session = lettered();
    select(&mut session, 0, 0, 0);
    let cell = session.table_part_selection(TablePart::Cells).unwrap();
    run(&mut session, EditorCommand::SetSelection(cell));
    let inside = EditPosition::new(paragraph(&session, 0), 0, Affinity::After);
    assert_eq!(
        session.cell_drop(inside),
        None,
        "a drop in the block itself"
    );
    select(&mut session, 1, 0, 0);
    let cell = session.table_part_selection(TablePart::Cells).unwrap();
    run(&mut session, EditorCommand::SetSelection(cell));
    let after = EditPosition::new(paragraph(&session, 9), 0, Affinity::After);
    assert_eq!(session.cell_drop(after), None, "a drop after the table");
    let corner = EditPosition::new(paragraph(&session, 8), 0, Affinity::After);
    run(
        &mut session,
        EditorCommand::MoveSelection {
            to: corner,
            copy: true,
        },
    );
    assert_eq!(
        cell_texts(&session),
        ["A", "B", "C", "D", "E", "F", "G", "H", "B"],
        "a drag with Ctrl held copies"
    );
}
