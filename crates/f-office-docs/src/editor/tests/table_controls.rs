//! The commands of Word's table controls in the session: the selection of a cell, a row, a
//! column or the whole table and the block of cells that it takes, which says which of Word's
//! table menus it opens; Merge Cells; Distribute Rows and Columns, which take the whole table at a
//! caret; the AutoFit choices; and the resize and the move of the whole table by its handles,
//! each one step of the history.

use f_office::transaction::{Refusal, TablePart};

use super::*;

/// A session of a blank document with a table of three rows and three columns, the caret in
/// the middle cell.
pub(super) fn three_by_three() -> EditorSession {
    let mut session = EditorSession::blank().unwrap();
    run(
        &mut session,
        EditorCommand::InsertTable { rows: 3, cols: 3 },
    );
    select(&mut session, 4, 0, 0);
    session
}

/// The rows, the columns, the number of cells and the part of the selection's cell block.
fn block(session: &EditorSession) -> ((usize, usize), (usize, usize), usize, TablePart) {
    let block = session.selected_cell_block().unwrap();
    (block.rows, block.columns, block.cells.len(), block.part)
}

#[test]
fn a_selection_of_a_cell_row_column_or_table_takes_its_part_of_the_table() {
    let mut session = three_by_three();
    assert_eq!(block(&session), ((1, 1), (1, 2), 1, TablePart::Cells));
    for (part, expected) in [
        (TablePart::Cells, ((1, 1), (1, 2), 1, TablePart::Cells)),
        (TablePart::Rows, ((1, 1), (0, 3), 3, TablePart::Rows)),
        (TablePart::Columns, ((0, 2), (1, 2), 3, TablePart::Columns)),
        (TablePart::Table, ((0, 2), (0, 3), 9, TablePart::Table)),
    ] {
        select(&mut session, 4, 0, 0);
        let selection = session.table_part_selection(part).unwrap();
        assert_eq!(selection.cells, Some(part));
        run(&mut session, EditorCommand::SetSelection(selection));
        assert_eq!(block(&session), expected, "{part:?}");
    }
    select(&mut session, 9, 0, 0);
    assert_eq!(
        session.selected_cell_block(),
        None,
        "the paragraph after the table"
    );
    assert_eq!(session.table_part_selection(TablePart::Table), None);
}

#[test]
fn a_selected_column_is_deleted_and_merged_whole() {
    let mut session = three_by_three();
    let column = session.table_part_selection(TablePart::Columns).unwrap();
    run(&mut session, EditorCommand::SetSelection(column));
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::DeleteColumn),
    );
    assert_eq!(main_xml(&session).matches("<w:tc>").count(), 6);
    run(&mut session, EditorCommand::Undo);
    select(&mut session, 4, 0, 0);
    let column = session.table_part_selection(TablePart::Columns).unwrap();
    run(&mut session, EditorCommand::SetSelection(column));
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::MergeCells),
    );
    let xml = main_xml(&session);
    assert_eq!(xml.matches(r#"<w:vMerge w:val="restart"/>"#).count(), 1);
    assert_eq!(xml.matches("<w:vMerge/>").count(), 2);
    run(&mut session, EditorCommand::Undo);
    select(&mut session, 4, 0, 0);
    assert_eq!(
        session.dispatch(EditorCommand::EditTable(TableEdit::MergeCells)),
        Err(EditRefusal::Refused(Refusal::InvalidValue)),
        "one cell does not merge"
    );
}

#[test]
fn a_caret_in_a_vertical_merge_takes_its_rows_and_one_outside_takes_its_cell() {
    let mut session = three_by_three();
    let rows = |session: &EditorSession| main_xml(session).matches("</w:tr>").count();
    let middle = Selection::new(place(&session, 1, 0), place(&session, 4, 0));
    run(&mut session, EditorCommand::SetSelection(middle));
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::MergeCells),
    );
    select(&mut session, 1, 0, 0);
    assert_eq!(block(&session), ((0, 1), (1, 2), 2, TablePart::Cells));
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::InsertRowBelow),
    );
    assert_eq!(rows(&session), 5, "a row below each row of the merge");
    run(&mut session, EditorCommand::Undo);
    let last = session.source().paragraphs().len() - 2;
    select(&mut session, last, 0, 0);
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::InsertRowBelow),
    );
    assert_eq!(rows(&session), 4, "a row below the cell outside the merge");
}

#[test]
fn distribute_takes_the_whole_table_at_a_caret_and_keeps_the_selection() {
    let mut session = three_by_three();
    let caret = session.selection();
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::DistributeRows { height_twips: 500 }),
    );
    assert_eq!(session.selection(), caret);
    assert_eq!(
        main_xml(&session)
            .matches(r#"<w:trHeight w:val="500"/>"#)
            .count(),
        3
    );
    run(&mut session, EditorCommand::Undo);
    assert!(!main_xml(&session).contains("w:trHeight"), "one step");
    assert_eq!(session.selection(), caret);
}

#[test]
fn a_resize_a_move_and_an_autofit_of_a_table_keep_the_selection_and_are_one_step_each() {
    let mut session = three_by_three();
    let caret = session.selection();
    let before = main_xml(&session);
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::ResizeTable { width_twips: 6000 }),
    );
    assert_eq!(
        main_xml(&session)
            .matches(r#"<w:gridCol w:w="2000"/>"#)
            .count(),
        3
    );
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::MoveTable {
            x_twips: 720,
            y_twips: 360,
        }),
    );
    let xml = main_xml(&session);
    assert!(xml.contains(r#"w:tblpX="720" w:tblpY="360""#), "{xml}");
    run(
        &mut session,
        EditorCommand::EditTable(TableEdit::AutoFitWindow),
    );
    assert!(main_xml(&session).contains(r#"<w:tblW w:w="5000" w:type="pct"/>"#));
    assert_eq!(session.selection(), caret);
    for _ in 0..3 {
        run(&mut session, EditorCommand::Undo);
    }
    assert_eq!(main_xml(&session), before, "each command is one step");
}

/// Selects the part `part` of the table at the middle cell of `session`'s table.
fn select_part(session: &mut EditorSession, part: TablePart) {
    select(session, 4, 0, 0);
    let selection = session.table_part_selection(part).unwrap();
    run(session, EditorCommand::SetSelection(selection));
}

/// A table of three rows and three columns whose cells each hold "ab".
fn filled_three_by_three() -> EditorSession {
    let mut session = three_by_three();
    for index in 0..9 {
        select(&mut session, index, 0, 0);
        type_text(&mut session, "ab");
    }
    session
}

/// How many cells of `session`'s table still hold their "ab".
fn filled(session: &EditorSession) -> usize {
    text(session).matches("ab").count()
}

/// How many cells `session`'s table has.
fn cells(session: &EditorSession) -> usize {
    main_xml(session).matches("<w:tc>").count()
}

#[test]
fn delete_clears_selected_rows_and_backspace_deletes_them() {
    let mut session = filled_three_by_three();
    let rows = |session: &EditorSession| main_xml(session).matches("</w:tr>").count();
    select_part(&mut session, TablePart::Rows);
    run(&mut session, EditorCommand::DeleteForward);
    assert_eq!(
        (filled(&session), rows(&session)),
        (6, 3),
        "the row's cells are empty"
    );
    assert_eq!(
        session.selection().cells,
        Some(TablePart::Rows),
        "and stay selected"
    );
    run(&mut session, EditorCommand::DeleteBackward);
    assert_eq!(rows(&session), 2, "Backspace deletes the selected row");
    run(&mut session, EditorCommand::Undo);
    run(&mut session, EditorCommand::Undo);
    assert_eq!(filled(&session), 9, "each is one step");
}

#[test]
fn backspace_deletes_selected_columns_and_tables_and_opens_delete_cells_on_selected_cells() {
    let mut session = filled_three_by_three();
    select_part(&mut session, TablePart::Columns);
    run(&mut session, EditorCommand::DeleteBackward);
    assert_eq!(cells(&session), 6, "Backspace deletes the selected column");
    run(&mut session, EditorCommand::Undo);
    select_part(&mut session, TablePart::Table);
    run(&mut session, EditorCommand::DeleteBackward);
    assert!(
        !main_xml(&session).contains("<w:tbl>"),
        "and the selected table"
    );
    run(&mut session, EditorCommand::Undo);
    let two = Selection::new(place(&session, 3, 0), place(&session, 4, 0));
    run(&mut session, EditorCommand::SetSelection(two));
    let block = session.table_part_selection(TablePart::Cells).unwrap();
    run(&mut session, EditorCommand::SetSelection(block));
    run(&mut session, EditorCommand::DeleteBackward);
    assert_eq!(
        (
            filled(&session),
            cells(&session),
            session.view_state().active_dialog
        ),
        (9, 9, Some(UiDialog::DeleteCells)),
        "Backspace on other cells opens Delete Cells, as in Word, and changes nothing"
    );
}

#[test]
fn selected_cells_count_the_words_of_their_own_cells_only() {
    let mut session = filled_three_by_three();
    let corners = Selection::new(place(&session, 0, 0), place(&session, 4, 1));
    run(&mut session, EditorCommand::SetSelection(corners));
    assert_eq!(
        session.word_count().words,
        5,
        "a range counts each cell between its ends"
    );
    let block = session.table_part_selection(TablePart::Cells).unwrap();
    run(&mut session, EditorCommand::SetSelection(block));
    let counts = session.word_count();
    assert_eq!(
        (counts.words, counts.chars_no_spaces, counts.paragraphs),
        (4, 8, 4),
        "the block of two rows and two columns leaves out the third cell of the first row"
    );
    run(&mut session, EditorCommand::DeleteForward);
    let counts = session.word_count();
    assert_eq!(
        (counts.words, counts.chars_with_spaces, counts.pages),
        (0, 0, 1),
        "empty selected cells count nothing, and not the whole body"
    );
}
