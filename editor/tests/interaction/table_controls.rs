//! The controls of a table on the pages, as in Word: the move handle and the resize handle that
//! show while the pointer is over the table; a press on the move handle, which selects the table,
//! and its drag, which moves the table; a drag of the resize handle, which moves its right side;
//! the inserters beside the table's lines, which add a row or a column and select it; the places
//! beside the table's rows, above its columns and near the left sides of its cells, which select
//! rows, columns and cells; a drag from one cell into another, which selects whole cells; Delete,
//! which clears the selected cells; Backspace, which deletes the selected rows; Tab from a
//! selected cell; the menus of the selected parts; and the marks of tracked rows.

use f_office_docs::{TableHandles, TableLineKind};
use f_office_editor::contract::{EditingMode, EditorCommand, MarkupDisplay, TablePart, UiDialog};
use f_office_editor::cursors::{SELECT_CELL, SELECT_COLUMN, SELECT_ROW};
use f_office_editor::view::{EditorView, PageMenuItem, PointerShape, TableControlBounds};
use gpui::{
    Bounds, CursorStyle, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};

use crate::support::{dispatch, open, secondary_key, selection, text, with_body};
use crate::table_lines::{hover, press_and_move, release, scale, shape, table_view, window_point};

/// How far a drag moves the pointer, in pixels of the window.
const DRAG: f32 = 30.0;

/// The handles of the view's table on the first page, in points of the page.
fn handles(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> TableHandles {
    view.read_with(cx, |view, _| view.viewport().table_handles(0, 15.0))
        .into_iter()
        .next()
        .expect("the first page holds the table")
}

/// The window's boxes of the controls that the last frame drew.
fn controls(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Option<TableControlBounds> {
    view.read_with(cx, |view, _| view.table_control_bounds())
}

/// The window's boxes of the controls that the last frame drew, which must show.
fn shown_controls(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> TableControlBounds {
    controls(view, cx).expect("the handles show")
}

/// The middle of `bounds`.
fn middle(bounds: Bounds<Pixels>) -> Point<Pixels> {
    bounds.center()
}

/// Moves the pointer over the middle of the view's table.
fn hover_table(view: &Entity<EditorView>, cx: &mut VisualTestContext) {
    let (left, top, right, bottom) = handles(view, cx).table;
    let inside = window_point(
        view,
        cx,
        (f64::midpoint(left, right), f64::midpoint(top, bottom)),
    );
    hover(cx, inside);
}

/// Presses and releases the main button at `at`.
fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    release(cx, at);
}

/// A selected part of a table: its **Table part**, its first and last row, its first grid
/// column and the one after its last, and its count of cells.
type SelectedPart = (TablePart, (usize, usize), (usize, usize), usize);

/// The part of the table that the session's selection selects.
fn selected_part(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Option<SelectedPart> {
    view.read_with(cx, |view, _| {
        let session = view.session();
        let part = session.selection().cells?;
        let block = session.selected_cell_block()?;
        Some((part, block.rows, block.columns, block.cells.len()))
    })
}

/// The point `pixels` CSS pixels at the zoom left of the table's left side, level with the
/// middle of the first cell of row `row`.
fn beside_row(view: &Entity<EditorView>, cx: &mut VisualTestContext, row: usize) -> Point<Pixels> {
    let table = handles(view, cx);
    let (_, top, _, bottom) = table.cells[row * 2].frame;
    let gap = 5.0 / scale(view, cx);
    window_point(view, cx, (table.table.0 - gap, f64::midpoint(top, bottom)))
}

/// The page box of cell `index` of the view's table, in the order of its rows.
fn cell(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    index: usize,
) -> (f64, f64, f64, f64) {
    handles(view, cx).cells[index].frame
}

/// The middle of cell `index`, in the window.
fn in_cell(view: &Entity<EditorView>, cx: &mut VisualTestContext, index: usize) -> Point<Pixels> {
    let (left, top, right, bottom) = cell(view, cx, index);
    window_point(
        view,
        cx,
        (f64::midpoint(left, right), f64::midpoint(top, bottom)),
    )
}

/// The labels of the table's groups of the page menu: the groups after New comment and before
/// Clear formatting.
fn table_menu(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        let groups = view.page_menu();
        groups
            .iter()
            .filter(|group| {
                group.iter().all(|(item, _)| {
                    !matches!(
                        item,
                        PageMenuItem::Cut
                            | PageMenuItem::Font
                            | PageMenuItem::InsertLink
                            | PageMenuItem::NewComment
                            | PageMenuItem::ClearFormatting
                    )
                })
            })
            .map(|group| {
                group
                    .iter()
                    .map(|(item, enabled)| {
                        if *enabled {
                            item.label().to_owned()
                        } else {
                            format!("[{}]", item.label())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect()
    })
}

/// Runs `item` of the page menu.
fn run_item(view: &Entity<EditorView>, cx: &mut VisualTestContext, item: PageMenuItem) {
    view.update_in(cx, |view, window, cx| {
        view.run_page_menu_item(item, window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_pointer_over_a_table_shows_its_handles_and_the_resize_shape_over_the_resize_handle(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    assert_eq!(
        controls(&view, cx),
        None,
        "no handles before the pointer comes"
    );
    hover_table(&view, cx);
    let TableControlBounds {
        move_handle,
        resize_handle,
        inserter,
    } = controls(&view, cx).expect("the handles show while the pointer is over the table");
    assert_eq!(inserter, None, "no inserter away from the table's lines");
    let page_scale = scale(&view, cx);
    let side = f64::from(f32::from(move_handle.size.width));
    assert!(
        (side - 15.0).abs() < 0.5,
        "a handle is 15 pixels across at the zoom {page_scale}: {side}"
    );
    let (_, top, _, bottom) = handles(&view, cx).table;
    let table_top = window_point(&view, cx, (0.0, top)).y;
    let table_bottom = window_point(&view, cx, (0.0, bottom)).y;
    assert!(
        move_handle.bottom() <= table_top + px(0.5)
            && resize_handle.top() >= table_bottom - px(0.5),
        "the move handle stands above the table's top and the resize handle below its bottom"
    );

    hover(cx, middle(resize_handle));
    assert_eq!(shape(&view, cx).style, CursorStyle::ResizeUpLeftDownRight);
    hover(cx, middle(move_handle));
    assert_eq!(shape(&view, cx).style, CursorStyle::Move);
    assert!(
        controls(&view, cx).is_some(),
        "the handles stay while the pointer is on one"
    );

    let left = handles(&view, cx).table.0;
    let far_below = window_point(&view, cx, (left, bottom + 120.0));
    hover(cx, far_below);
    assert_eq!(controls(&view, cx), None, "the handles go with the pointer");

    dispatch(
        &view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    hover_table(&view, cx);
    assert_eq!(
        controls(&view, cx),
        None,
        "no handles while the session only shows the document"
    );
}

#[gpui::test]
fn each_control_of_a_table_keeps_its_pointer_shape_while_a_press_on_it_lasts(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    hover_table(&view, cx);
    let TableControlBounds {
        move_handle,
        resize_handle,
        ..
    } = shown_controls(&view, cx);
    let gap = 5.0 / scale(&view, cx);
    let (left, top, right, bottom) = cell(&view, cx, 1);
    let above_column = window_point(&view, cx, (f64::midpoint(left, right), top - gap));
    let near_left_side = window_point(&view, cx, (left + gap, f64::midpoint(top, bottom)));
    let beside = beside_row(&view, cx, 0);
    for (name, at, style) in [
        ("the move handle", middle(move_handle), CursorStyle::Move),
        (
            "the resize handle",
            middle(resize_handle),
            CursorStyle::ResizeUpLeftDownRight,
        ),
        ("beside a row", beside, CursorStyle::Custom(&SELECT_ROW)),
        (
            "above a column",
            above_column,
            CursorStyle::Custom(&SELECT_COLUMN),
        ),
        (
            "near a cell's left side",
            near_left_side,
            CursorStyle::Custom(&SELECT_CELL),
        ),
    ] {
        let over = |whole_window| PointerShape {
            style,
            whole_window,
        };
        hover(cx, at);
        assert_eq!(shape(&view, cx), over(false), "{name}");
        let away = point(at.x + px(DRAG), at.y + px(DRAG));
        press_and_move(cx, at, away);
        assert_eq!(shape(&view, cx), over(true), "a press on {name} lasts");
        // Back to where it began, so that the release changes nothing.
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        release(cx, at);
        assert_eq!(shape(&view, cx), over(false), "after the press on {name}");
    }

    let circle = handles(&view, cx).rows[1].circle;
    let on_inserter = (
        f64::midpoint(circle.0, circle.2),
        f64::midpoint(circle.1, circle.3),
    );
    let on_inserter = window_point(&view, cx, on_inserter);
    hover(cx, on_inserter);
    assert!(shown_controls(&view, cx).inserter.is_some());
    assert_eq!(shape(&view, cx).style, CursorStyle::Arrow, "an inserter");

    dispatch(
        &view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    hover(cx, beside);
    assert_eq!(
        shape(&view, cx).style,
        CursorStyle::Custom(&SELECT_ROW),
        "the rows select in every mode"
    );
}

#[gpui::test]
fn a_press_on_the_move_handle_selects_the_table_and_its_drag_moves_the_table_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let before = handles(&view, cx).table;
    let typed = text(&view, cx);
    hover_table(&view, cx);
    let grip = middle(shown_controls(&view, cx).move_handle);
    click(cx, grip);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Table, (0, 1), (0, 2), 4)),
        "a click on the move handle selects the whole table"
    );
    assert_eq!(text(&view, cx), typed, "and changes nothing");

    let to = point(grip.x + px(DRAG), grip.y + px(DRAG));
    press_and_move(cx, grip, to);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    release(cx, to);
    assert_eq!(
        handles(&view, cx).table,
        before,
        "Escape ends the drag without a move"
    );

    press_and_move(cx, grip, to);
    release(cx, to);
    let after = handles(&view, cx).table;
    let moved = f64::from(DRAG) / scale(&view, cx);
    assert!(
        after.0 - before.0 > moved / 2.0 && after.1 - before.1 > moved / 2.0,
        "the table moves right and down with the pointer: {before:?} to {after:?}, {moved} pt"
    );
    assert_eq!(text(&view, cx), typed, "its text stays");
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(
        handles(&view, cx).table,
        before,
        "one Undo puts the table back"
    );
}

#[gpui::test]
fn a_drag_of_the_resize_handle_moves_the_tables_right_side_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let before = handles(&view, cx).table;
    hover_table(&view, cx);
    let grip = middle(shown_controls(&view, cx).resize_handle);
    let to = point(grip.x - px(DRAG), grip.y);
    press_and_move(cx, grip, to);
    assert!(
        shape(&view, cx).whole_window,
        "the resize shape holds over the whole window during the drag"
    );
    release(cx, to);
    let after = handles(&view, cx).table;
    let moved = f64::from(DRAG) / scale(&view, cx);
    assert!(
        ((before.2 - after.2) - moved).abs() < 1.0,
        "the right side follows the pointer: {before:?} to {after:?}, {moved} pt"
    );
    assert!(
        (after.0 - before.0).abs() < 0.05 && (after.3 - before.3).abs() < 0.05,
        "the left side and the rows' heights stay: {before:?} to {after:?}"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(
        handles(&view, cx).table,
        before,
        "one Undo gives back the width"
    );
}

#[gpui::test]
fn an_inserter_adds_a_row_or_a_column_at_its_line_and_selects_it(cx: &mut TestAppContext) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let table = handles(&view, cx);
    let between_rows = *table
        .rows
        .iter()
        .find(|inserter| {
            inserter.kind == TableLineKind::Row
                && inserter.after
                && inserter.at < table.table.3 - 1.0
        })
        .expect("an inserter at the line between the rows");
    let (left, _, right, _) = between_rows.circle;
    let at = window_point(&view, cx, (f64::midpoint(left, right), between_rows.at));
    hover(cx, at);
    let inserter = shown_controls(&view, cx).inserter;
    assert!(
        inserter.is_some(),
        "the inserter shows at the line near the pointer"
    );
    click(cx, at);
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\n", "A\nB\n\n\n"),
        "a row below the first row"
    );
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Rows, (1, 1), (0, 2), 2)),
        "the new row is selected"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), typed);

    let table = handles(&view, cx);
    let between_columns = *table
        .columns
        .iter()
        .find(|inserter| inserter.after && inserter.at < table.table.2 - 1.0)
        .expect("an inserter at the line between the columns");
    let (_, top, _, bottom) = between_columns.circle;
    let at = window_point(&view, cx, (between_columns.at, f64::midpoint(top, bottom)));
    hover(cx, at);
    click(cx, at);
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\nC\nD\n", "A\n\nB\nC\n\nD\n"),
        "a column right of the first column"
    );
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Columns, (0, 1), (1, 2), 2)),
        "the new column is selected"
    );
}

#[gpui::test]
fn a_press_beside_a_row_selects_it_and_delete_and_backspace_clear_and_delete_it(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let first = beside_row(&view, cx, 0);
    let second = beside_row(&view, cx, 1);
    press_and_move(cx, first, second);
    release(cx, second);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Rows, (0, 1), (0, 2), 4)),
        "a drag down beside the rows selects both"
    );
    click(cx, first);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Rows, (0, 0), (0, 2), 2)),
        "a click beside the first row selects it"
    );
    cx.simulate_keystrokes("delete");
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\n", "\n\n"),
        "Delete clears the selected row's cells"
    );
    assert_eq!(
        selected_part(&view, cx).map(|(part, ..)| part),
        Some(TablePart::Rows),
        "the row stays selected"
    );
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\n", ""),
        "Backspace deletes the selected row"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), typed);
}

#[gpui::test]
fn a_press_above_a_column_selects_it_and_near_a_cell_s_left_side_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let (left, top, right, _) = cell(&view, cx, 1);
    let gap = 5.0 / scale(&view, cx);
    let above = window_point(&view, cx, (f64::midpoint(left, right), top - gap));
    click(cx, above);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Columns, (0, 1), (1, 2), 2)),
        "a click above the second column selects it"
    );
    cx.simulate_keystrokes("delete");
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\nC\nD\n", "A\n\nC\n\n"),
        "Delete clears the column's cells"
    );
    dispatch(&view, cx, EditorCommand::Undo);

    let (left, top, _, bottom) = cell(&view, cx, 3);
    let near_left = window_point(&view, cx, (left + gap, f64::midpoint(top, bottom)));
    click(cx, near_left);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Cells, (1, 1), (1, 2), 1)),
        "a click near the left side of the last cell selects that cell"
    );
    cx.simulate_keystrokes("shift-tab");
    let c = typed.find("\nC\n").expect("C's cell") + 1;
    assert_eq!(
        (selection(&view, cx), selected_part(&view, cx)),
        (c..c + 1, None),
        "Shift+Tab selects the contents of the cell before, as in Word"
    );
}

#[gpui::test]
fn a_drag_from_one_cell_into_another_selects_whole_cells_which_delete_clears(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let (from, to) = (in_cell(&view, cx, 0), in_cell(&view, cx, 3));
    press_and_move(cx, from, to);
    release(cx, to);
    assert_eq!(
        selected_part(&view, cx),
        Some((TablePart::Cells, (0, 1), (0, 2), 4)),
        "the drag selects the four cells"
    );
    cx.simulate_keystrokes("delete");
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\nC\nD\n", "\n\n\n\n"),
        "Delete clears every selected cell in one undo step"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), typed);
}

/// Selects the cell that holds the caret as a whole cell.
fn select_caret_cell(view: &Entity<EditorView>, cx: &mut VisualTestContext) {
    let whole = view.read_with(cx, |view, _| {
        view.session().table_part_selection(TablePart::Cells)
    });
    let whole = whole.expect("the caret is in a cell");
    dispatch(view, cx, EditorCommand::SetSelection(whole));
}

/// A press in a selected cell and a drag to another cell moves the cell's contents there in
/// one undo step, with the arrow and the caret of a drop while it lasts, and Ctrl copies them; a
/// press in the selected cell without a move places the caret.
#[gpui::test]
fn a_drag_of_selected_cells_moves_their_contents_to_the_cell_of_the_release(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let (in_a, in_d) = (in_cell(&view, cx, 0), in_cell(&view, cx, 3));
    click(cx, in_a);
    select_caret_cell(&view, cx);
    press_and_move(cx, in_a, in_d);
    assert_eq!(shape(&view, cx).style, CursorStyle::Arrow, "a drop shows");
    release(cx, in_d);
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\nC\nD\n", "\nB\nC\nA\n"),
        "A's contents take D's place, and A's cell is empty"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), typed, "one undo step");

    let (in_b, in_c) = (in_cell(&view, cx, 1), in_cell(&view, cx, 2));
    click(cx, in_b);
    select_caret_cell(&view, cx);
    let ctrl = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.simulate_mouse_down(in_b, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(in_c, MouseButton::Left, ctrl);
    cx.simulate_mouse_up(in_c, MouseButton::Left, ctrl);
    cx.run_until_parked();
    assert_eq!(
        text(&view, cx),
        typed.replace("A\nB\nC\nD\n", "A\nB\nB\nD\n"),
        "Ctrl copies B's contents into C"
    );

    click(cx, in_b);
    select_caret_cell(&view, cx);
    // A pause, so that the next press is no double click.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    click(cx, in_b);
    assert_eq!(selected_part(&view, cx), None, "a click places the caret");
}

/// Backspace on selected cells opens Delete cells and changes nothing, and Ctrl+Shift+Enter in
/// a table splits it above the caret's row, as in Word.
#[gpui::test]
fn backspace_on_selected_cells_opens_delete_cells_and_ctrl_shift_enter_splits_the_table(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let in_a = in_cell(&view, cx, 0);
    click(cx, in_a);
    select_caret_cell(&view, cx);
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    let dialog = view.read_with(cx, |view, _| view.session().view_state().active_dialog);
    assert_eq!(dialog, Some(UiDialog::DeleteCells));
    assert_eq!(text(&view, cx), typed);
    dispatch(&view, cx, EditorCommand::CloseDialog);

    let in_c = in_cell(&view, cx, 2);
    click(cx, in_c);
    cx.simulate_keystrokes(&secondary_key("secondary-shift-enter"));
    cx.run_until_parked();
    assert_eq!(
        (text(&view, cx), handles(&view, cx).cells.len()),
        (typed.replace("B\nC", "B\n\nC"), 2),
        "a paragraph between a table of the first row and one of the second"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), typed, "one undo step");
}

#[gpui::test]
fn the_page_menu_gives_the_items_of_the_selected_cells_rows_columns_or_table(
    cx: &mut TestAppContext,
) {
    let (view, cx) = table_view(cx);
    let typed = text(&view, cx);
    let in_a = in_cell(&view, cx, 0);
    click(cx, in_a);
    assert_eq!(
        table_menu(&view, cx),
        [
            "Insert",
            "Delete cells…, Split cells…",
            "Borders",
            "Text direction…, Table properties…"
        ],
        "the menu of a cell, as Word's"
    );
    let first_row = beside_row(&view, cx, 0);
    click(cx, first_row);
    assert_eq!(
        table_menu(&view, cx),
        [
            "Insert",
            "Delete row",
            "Merge cells",
            "Distribute rows evenly, Distribute columns evenly",
            "Borders",
            "Text direction…, Table properties…"
        ],
        "the menu of a row"
    );
    run_item(&view, cx, PageMenuItem::MergeCells);
    assert_eq!(
        (handles(&view, cx).cells.len(), text(&view, cx)),
        (3, typed.clone()),
        "Merge cells makes one cell of the row's two, which holds both their paragraphs"
    );
    dispatch(&view, cx, EditorCommand::Undo);

    hover_table(&view, cx);
    let grip = middle(shown_controls(&view, cx).move_handle);
    click(cx, grip);
    assert_eq!(
        table_menu(&view, cx),
        [
            "Insert",
            "Delete table",
            "Distribute rows evenly, Distribute columns evenly",
            "Borders, AutoFit",
            "Insert caption…",
            "Text direction…, Table properties…"
        ],
        "the menu of the whole table"
    );
    let wide = handles(&view, cx).table;
    run_item(&view, cx, PageMenuItem::AutoFitContents);
    let fitted = handles(&view, cx).table;
    assert!(
        fitted.2 - fitted.0 < wide.2 - wide.0,
        "AutoFit contents makes the table as narrow as its text: {wide:?} to {fitted:?}"
    );
    run_item(&view, cx, PageMenuItem::AutoFitWindow);
    let window_wide = handles(&view, cx).table;
    assert!(
        (window_wide.2 - window_wide.0) - (wide.2 - wide.0) > -1.0,
        "AutoFit window makes it as wide as the space between the margins: {window_wide:?}"
    );
}

#[gpui::test]
fn the_pages_mark_the_cells_of_tracked_rows_in_all_markup_only(cx: &mut TestAppContext) {
    let (view, cx) = table_view(cx);
    assert!(
        view.read_with(cx, |view, _| view.tracked_row_bounds())
            .is_empty(),
        "no tracked row yet"
    );
    // A tracked change names its author, as the host's signed-in person.
    view.update(cx, |view, cx| {
        view.set_revision_author(Some("Ada".to_owned()), cx)
    });
    dispatch(
        &view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    let in_a = in_cell(&view, cx, 0);
    click(cx, in_a);
    run_item(&view, cx, PageMenuItem::InsertRowBelow);
    assert!(
        text(&view, cx).contains("A\nB\n\n\nC\n"),
        "a row below the first"
    );
    let marks = view.read_with(cx, |view, _| view.tracked_row_bounds());
    assert_eq!(
        marks
            .iter()
            .map(|(_, inserted)| *inserted)
            .collect::<Vec<_>>(),
        [true, true],
        "the two cells of the inserted row show as inserted"
    );
    let changes = view.read_with(cx, |view, _| view.review_items().changes.len());
    assert!(changes > 0, "the review lists the inserted row");
    dispatch(
        &view,
        cx,
        EditorCommand::SetMarkupDisplay(MarkupDisplay::Simple),
    );
    assert!(
        view.read_with(cx, |view, _| view.tracked_row_bounds())
            .is_empty(),
        "Simple Markup shows the document with the change accepted"
    );
}

/// A table of three rows of two cells: the first as written, the second inserted and the third
/// deleted by a tracked change of its row (`w:trPr`).
pub(crate) const TRACKED_ROWS: &str = "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
    <w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>\
    <w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc>\
    <w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr>\
    <w:tr><w:trPr><w:ins w:id=\"1\" w:author=\"Ada\" w:date=\"2026-12-30T10:00:00Z\"/></w:trPr>\
    <w:tc><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc>\
    <w:tc><w:p><w:r><w:t>D</w:t></w:r></w:p></w:tc></w:tr>\
    <w:tr><w:trPr><w:del w:id=\"2\" w:author=\"Ada\" w:date=\"2026-12-30T10:00:00Z\"/></w:trPr>\
    <w:tc><w:p><w:r><w:t>E</w:t></w:r></w:p></w:tc>\
    <w:tc><w:p><w:r><w:t>F</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";

#[gpui::test]
fn the_pages_mark_the_inserted_and_the_deleted_rows_of_a_file(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &with_body(TRACKED_ROWS));
    let marks = view.read_with(cx, |view, _| view.tracked_row_bounds());
    assert_eq!(
        marks
            .iter()
            .map(|(_, inserted)| *inserted)
            .collect::<Vec<_>>(),
        [true, true, false, false],
        "the cells of the inserted row, then those of the deleted row"
    );
    let (inserted, deleted) = (marks[0].0, marks[2].0);
    assert!(
        inserted.bottom() <= deleted.top() + px(0.5),
        "each mark covers its own row"
    );
}

#[gpui::test]
fn the_tracked_rows_of_a_table_in_a_cell_show_until_the_changes_are_accepted(
    cx: &mut TestAppContext,
) {
    let inner = TRACKED_ROWS
        .strip_suffix("<w:p/>")
        .expect("the table ends with a paragraph");
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"7000\"/></w:tblGrid>\
         <w:tr><w:tc>{inner}<w:p/></w:tc></w:tr></w:tbl><w:p/>"
    );
    let (view, cx) = open(cx, &with_body(&body));
    let marks = |view: &Entity<EditorView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.tracked_row_bounds())
            .into_iter()
            .map(|(_, inserted)| inserted)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        marks(&view, cx),
        [true, true, false, false],
        "the cells of the tracked rows of the table in the cell"
    );
    dispatch(&view, cx, EditorCommand::AcceptAllChanges(None));
    assert_eq!(
        marks(&view, cx),
        Vec::<bool>::new(),
        "an accepted row is a row of the table"
    );
}
