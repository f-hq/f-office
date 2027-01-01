//! The table dialogs and the table items of the menus against the editor's own session: Split
//! cells, Delete cells and Text direction, the header row box of Table properties, the toggle of
//! Repeat header rows, Backspace and Delete on selected cells and Ctrl+Shift+Enter in a table;
//! which of the table items each editing mode and role offers, and where the dialogs open, in a
//! small window and a common one; and the return of the keyboard to the document after OK,
//! Cancel and Escape on each table dialog.

use f_office_editor::chrome::EditorShell;
use f_office_editor::chrome::command::Command;
use f_office_editor::chrome::menus::{checked, enabled};
use f_office_editor::contract::{
    CellDeletion, CellTextDirection, EditingAccess, EditingMode, EditorCommand, NodeKey, Selection,
    SourceDocument, TableEdit, TablePart, UiDialog,
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

use super::{
    SessionDoc, W, body_blocks, click, dialog, key, main_xml, open_session, retype, run, run_on,
    size_of_table, state,
};

/// The body's tables, in their order.
fn tables(source: &SourceDocument) -> Vec<NodeKey> {
    let part = source.main();
    body_blocks(source)
        .into_iter()
        .filter(|&block| part.is(block, W, "tbl"))
        .collect()
}

/// The rows and the columns of the body's first table, and the cells of each of its rows.
fn shape(doc: &Entity<SessionDoc>, cx: &mut VisualTestContext) -> ((usize, usize), Vec<usize>) {
    doc.read_with(cx, |doc, _| {
        let source = doc.session.source();
        let table = *tables(source).first().expect("a table");
        let rows = source.table_elements(table).expect("the table reads").rows;
        (
            size_of_table(source, table),
            rows.iter().map(|row| row.cells.len()).collect(),
        )
    })
}

/// Puts the caret at the start of the cell in the row `row` and the column `column` of the
/// body's first table.
fn caret_in_cell(doc: &Entity<SessionDoc>, row: usize, column: usize, cx: &mut VisualTestContext) {
    doc.update(cx, |doc, cx| {
        let source = doc.session.source();
        let table = *tables(source).first().expect("a table");
        let rows = source.table_elements(table).expect("the table reads").rows;
        let cell = rows
            .get(row)
            .and_then(|row| row.cells.get(column))
            .expect("the cell")
            .cell;
        let start = source.cell_contents(cell).expect("the cell's text").start;
        doc.session
            .dispatch(EditorCommand::SetSelection(Selection::caret(start)))
            .expect("the caret moves");
        cx.notify();
    });
    cx.run_until_parked();
}

/// Selects the caret's cell as a whole cell, as a press near a cell's left side does.
fn select_cell(doc: &Entity<SessionDoc>, cx: &mut VisualTestContext) {
    let cell = doc.read_with(cx, |doc, _| {
        doc.session
            .table_part_selection(TablePart::Cells)
            .expect("the caret is in a cell")
    });
    run_on(doc, EditorCommand::SetSelection(cell), cx);
}

/// Whether the document has the keyboard.
fn in_document(doc: &Entity<SessionDoc>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| doc.read(cx).focus.is_focused(window))
}

/// A document with a table of `rows` rows and `columns` columns after a paragraph, with the
/// caret in its first cell.
fn with_table<'a>(
    cx: &'a mut TestAppContext,
    rows: usize,
    columns: usize,
) -> (
    Entity<EditorShell>,
    Entity<SessionDoc>,
    &'a mut VisualTestContext,
) {
    let (shell, doc, cx) = open_session(cx, "Intro");
    run(
        &shell,
        EditorCommand::InsertTable {
            rows,
            cols: columns,
        },
        cx,
    );
    (shell, doc, cx)
}

/// Split cells opens with Word's two columns and one row, splits the caret's cell by the
/// numbers that the person typed with OK or Enter, and keeps a number that is no count open with
/// its message.
#[gpui::test]
fn split_cells_splits_the_caret_s_cell_by_the_typed_counts(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 2, 2);
    run(&shell, EditorCommand::OpenSplitCells, cx);
    assert_eq!(dialog(&shell, cx), Some(UiDialog::SplitCells));
    click(cx, "dialog-ok");
    assert_eq!(dialog(&shell, cx), None);
    assert_eq!(
        shape(&doc, cx).1,
        [3, 2],
        "OK splits the cell into Word's two columns"
    );
    assert!(in_document(&doc, cx));

    run(&shell, EditorCommand::OpenSplitCells, cx);
    retype(cx, "split-cells-columns", "0");
    click(cx, "dialog-ok");
    assert_eq!(
        dialog(&shell, cx),
        Some(UiDialog::SplitCells),
        "no count keeps the dialog open"
    );
    assert!(cx.debug_bounds("dialog-message").is_some());
    retype(cx, "split-cells-columns", "1");
    retype(cx, "split-cells-rows", "2");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(dialog(&shell, cx), None, "Enter applies");
    let ((rows, _), _) = shape(&doc, cx);
    assert_eq!(rows, 3, "one column of two rows adds a row to the table");
}

/// Merge cells before split starts on, as in Word's record of Split Cells: on a selected row of
/// two cells, OK merges them first and splits the one cell into two, and with the box off each
/// cell splits into two. On one cell the box takes no click and the split merges nothing.
#[gpui::test]
fn split_cells_merges_a_block_first_unless_the_box_is_off(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 2, 2);
    let select_row = |doc: &Entity<SessionDoc>, cx: &mut VisualTestContext| {
        let row = doc.read_with(cx, |doc, _| {
            doc.session
                .table_part_selection(TablePart::Rows)
                .expect("the caret is in a row")
        });
        run_on(doc, EditorCommand::SetSelection(row), cx);
    };
    select_row(&doc, cx);
    run(&shell, EditorCommand::OpenSplitCells, cx);
    click(cx, "dialog-ok");
    assert_eq!(
        shape(&doc, cx).1,
        [2, 2],
        "the row's two cells merge, then split in two"
    );

    caret_in_cell(&doc, 0, 0, cx);
    select_row(&doc, cx);
    run(&shell, EditorCommand::OpenSplitCells, cx);
    click(cx, "split-cells-merge");
    click(cx, "dialog-ok");
    assert_eq!(
        shape(&doc, cx).1,
        [4, 2],
        "without the merge each cell splits in two"
    );

    caret_in_cell(&doc, 1, 0, cx);
    run(&shell, EditorCommand::OpenSplitCells, cx);
    click(cx, "split-cells-merge");
    click(cx, "dialog-ok");
    assert_eq!(
        shape(&doc, cx).1,
        [4, 3],
        "one cell splits in two; its box took no click"
    );
}

/// Delete cells offers Word's four choices, which the arrow keys walk, deletes by the chosen
/// one with Enter, and Backspace on selected cells opens it, while Delete clears the cells, as
/// in Word.
#[gpui::test]
fn delete_cells_deletes_by_the_chosen_way_and_backspace_opens_it(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 2, 3);
    run(&shell, EditorCommand::OpenDeleteCells, cx);
    assert_eq!(dialog(&shell, cx), Some(UiDialog::DeleteCells));
    let offered = state(&shell, cx).table.expect("in a table").deletions;
    assert_eq!(offered, CellDeletion::ALL, "in Editing every way");
    cx.simulate_keystrokes("down down down enter");
    cx.run_until_parked();
    assert_eq!(dialog(&shell, cx), None);
    assert_eq!(
        shape(&doc, cx).0,
        (2, 2),
        "the fourth choice deletes the entire column"
    );

    // The view sends Delete and Backspace as these commands.
    run_on(&doc, EditorCommand::InsertText("x".to_owned()), cx);
    select_cell(&doc, cx);
    run_on(&doc, EditorCommand::DeleteForward, cx);
    assert_eq!(dialog(&shell, cx), None, "Delete opens no dialog");
    let text = doc.read_with(cx, |doc, _| doc.text());
    assert!(!text.contains('x'), "Delete clears the cell: {text:?}");
    assert_eq!(shape(&doc, cx).0, (2, 2));

    select_cell(&doc, cx);
    run_on(&doc, EditorCommand::DeleteBackward, cx);
    assert_eq!(
        dialog(&shell, cx),
        Some(UiDialog::DeleteCells),
        "Backspace on selected cells opens Delete cells"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!((dialog(&shell, cx), shape(&doc, cx).0), (None, (2, 2)));
    assert!(in_document(&doc, cx));
}

/// Text direction starts from the cell's direction, turns the cell with the chosen one, and an
/// OK without a change changes nothing.
#[gpui::test]
fn text_direction_turns_the_cell_from_its_own_direction(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 2, 2);
    let direction = |doc: &Entity<SessionDoc>, cx: &mut VisualTestContext| {
        doc.read_with(cx, |doc, _| doc.session.cell_text_direction())
    };
    assert_eq!(direction(&doc, cx), Some(None), "a new cell is horizontal");
    run(&shell, EditorCommand::OpenTextDirection, cx);
    assert_eq!(dialog(&shell, cx), Some(UiDialog::TextDirection));
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(dialog(&shell, cx), None);
    assert_eq!(
        direction(&doc, cx),
        Some(Some(CellTextDirection::TopToBottom))
    );

    let before = main_xml(&doc, cx);
    run(&shell, EditorCommand::OpenTextDirection, cx);
    assert_eq!(
        state(&shell, cx).table.and_then(|table| table.direction),
        Some(CellTextDirection::TopToBottom),
        "the dialog starts from the cell's direction"
    );
    click(cx, "dialog-ok");
    assert_eq!(dialog(&shell, cx), None);
    assert!(main_xml(&doc, cx) == before, "an OK without a change");
}

/// Repeat header rows turns on the rows from the top of the table to the caret's row, with a
/// check mark while they repeat; the box of Table properties does the same; and below the
/// header rows the toggle is off, as in Word.
#[gpui::test]
fn repeat_header_rows_turns_with_the_toggle_and_table_properties(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 3, 2);
    let toggle = Command::Editor(EditorCommand::ToggleHeaderRows);
    let now = |shell: &Entity<EditorShell>, cx: &mut VisualTestContext| {
        let state = state(shell, cx);
        (enabled(&toggle, &state), checked(&toggle, &state))
    };
    assert_eq!(now(&shell, cx), (true, Some(false)));
    run(&shell, EditorCommand::ToggleHeaderRows, cx);
    assert_eq!(now(&shell, cx), (true, Some(true)));
    assert!(main_xml(&doc, cx).contains("<w:tblHeader/>"));
    run(&shell, EditorCommand::Undo, cx);
    assert_eq!(now(&shell, cx), (true, Some(false)), "one undo step");

    run(&shell, EditorCommand::OpenTableProperties, cx);
    click(cx, "table-header-rows");
    click(cx, "dialog-ok");
    assert_eq!(dialog(&shell, cx), None);
    assert_eq!(now(&shell, cx), (true, Some(true)));

    caret_in_cell(&doc, 2, 0, cx);
    run(&shell, EditorCommand::ToggleHeaderRows, cx);
    assert_eq!(
        now(&shell, cx),
        (false, Some(false)),
        "the third row does not join the first row's header"
    );
}

/// Ctrl+Shift+Enter in a table splits it above the caret's row, as Word's Split Table does.
#[gpui::test]
fn ctrl_shift_enter_splits_the_table_above_the_caret_s_row(cx: &mut TestAppContext) {
    let (_, doc, cx) = with_table(cx, 3, 2);
    caret_in_cell(&doc, 1, 0, cx);
    cx.simulate_keystrokes(&key("secondary-shift-enter"));
    cx.run_until_parked();
    let sizes = doc.read_with(cx, |doc, _| {
        let source = doc.session.source();
        (tables(source).into_iter())
            .map(|table| size_of_table(source, table))
            .collect::<Vec<_>>()
    });
    assert_eq!(sizes, [(1, 2), (2, 2)]);
}

/// The table commands of the menus, the keys and the dialogs.
const TABLE_ITEMS: [EditorCommand; 6] = [
    EditorCommand::OpenSplitCells,
    EditorCommand::OpenDeleteCells,
    EditorCommand::OpenTextDirection,
    EditorCommand::EditTable(TableEdit::SplitTable),
    EditorCommand::ToggleHeaderRows,
    EditorCommand::EditTable(TableEdit::MergeCells),
];

/// Which of [`TABLE_ITEMS`] each mode and role offers, at 768 by 600 pixels and at 1280 by 720:
/// every one but Merge cells, which needs more cells, in Editing; in Suggesting only Delete
/// cells, whose dialog then offers only the entire row, whose deletion a suggestion records;
/// none while a person views, nor for a commenter. Each dialog that opens lies whole in the
/// window, and a refused one does not open.
#[gpui::test]
fn the_table_items_follow_the_mode_and_the_role_in_small_windows(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 3, 3);
    let cases = [
        (
            EditingAccess::Edit,
            EditingMode::Editing,
            [true, true, true, true, true, false],
        ),
        (
            EditingAccess::Edit,
            EditingMode::Suggesting,
            [false, true, false, false, false, false],
        ),
        (EditingAccess::Edit, EditingMode::Viewing, [false; 6]),
        (EditingAccess::Comment, EditingMode::Suggesting, [false; 6]),
        (EditingAccess::View, EditingMode::Viewing, [false; 6]),
    ];
    for (width, height) in [(768.0, 600.0), (1280.0, 720.0)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        for (access, mode, expected) in cases {
            doc.update(cx, |doc, cx| {
                doc.session.set_editing_access(access);
                cx.notify();
            });
            run_on(&doc, EditorCommand::SetEditingMode(mode), cx);
            let now = state(&shell, cx);
            assert_eq!(now.view.editing_mode, mode);
            let offered = TABLE_ITEMS.map(|item| enabled(&Command::Editor(item), &now));
            let case = format!("{access:?} {mode:?} at {width} by {height}");
            assert_eq!(offered, expected, "{case}");
            for (open, offered) in TABLE_ITEMS.into_iter().zip(offered).take(3) {
                run(&shell, open.clone(), cx);
                let Some(open_dialog) = dialog(&shell, cx) else {
                    assert!(!offered, "{case}: {open:?} opens");
                    continue;
                };
                assert!(offered, "{case}: {open:?} opens no dialog");
                let surface = cx.debug_bounds("dialog").expect("the dialog draws");
                assert!(
                    surface.left() >= px(0.0)
                        && surface.top() >= px(0.0)
                        && surface.right() <= px(width)
                        && surface.bottom() <= px(height),
                    "{case}: {open_dialog:?} at {surface:?}"
                );
                if open_dialog == UiDialog::DeleteCells && mode == EditingMode::Suggesting {
                    let ways = state(&shell, cx).table.expect("in a table").deletions;
                    assert_eq!(ways, [CellDeletion::EntireRows], "{case}");
                }
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                assert_eq!(dialog(&shell, cx), None, "{case}: Escape closes");
            }
        }
        doc.update(cx, |doc, cx| {
            doc.session.set_editing_access(EditingAccess::Edit);
            cx.notify();
        });
        run_on(
            &doc,
            EditorCommand::SetEditingMode(EditingMode::Editing),
            cx,
        );
    }
}

/// OK, Cancel and Escape on each table dialog close it and give the keyboard back to the
/// document.
#[gpui::test]
fn ok_cancel_and_escape_give_the_keyboard_back_to_the_document(cx: &mut TestAppContext) {
    let (shell, doc, cx) = with_table(cx, 4, 4);
    for open in [
        EditorCommand::OpenSplitCells,
        EditorCommand::OpenDeleteCells,
        EditorCommand::OpenTextDirection,
    ] {
        for how in ["ok", "cancel", "escape"] {
            caret_in_cell(&doc, 0, 0, cx);
            run(&shell, open.clone(), cx);
            assert!(dialog(&shell, cx).is_some(), "{open:?} opens");
            assert!(!in_document(&doc, cx), "{open:?} takes the keyboard");
            match how {
                "ok" => click(cx, "dialog-ok"),
                "cancel" => click(cx, "dialog-cancel"),
                _ => {
                    cx.simulate_keystrokes("escape");
                    cx.run_until_parked();
                }
            }
            assert_eq!(dialog(&shell, cx), None, "{how} closes {open:?}");
            assert!(
                in_document(&doc, cx),
                "{how} on {open:?} gives the keyboard back"
            );
        }
    }
}
