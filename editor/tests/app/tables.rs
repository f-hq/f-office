//! The scenes of the controls of a table on the pages: the handles while the pointer is over
//! the table, in the light and the dark theme; the inserter at a row's line; selected cells with
//! the mini toolbar; the menu of a selected row; the menu of a cell and the Split cells, Delete
//! cells and Text direction dialogs, in the light and the dark theme; the table after Split
//! cells, Text direction, a drag of a selected cell and Ctrl+Shift+Enter; and the cells of a row
//! that a suggestion inserted.

use f_office_editor::contract::{
    CellTextDirection, EditingMode, EditorCommand, TableEdit, TablePart, UiDialog,
};
use gpui::{
    AppContext as _, HeadlessAppContext, Modifiers, MouseButton, MouseMoveEvent, PlatformInput,
    Point, point, px,
};

use super::on_page::{dispatch, drag, in_window, key, press};
use super::{AppState, OpenApp, PARAGRAPHS, ThemeMode, offset, run, select, state};

/// The texts of the table's cells, a row to a line.
const CELLS: [[&str; 3]; 3] = [
    ["Goal", "Owner", "Date"],
    ["Editor", "Ada", "March"],
    ["Pages", "Ben", "April"],
];

/// A scene of the table at 1280 pixels in `theme`.
const fn scene(
    name: &'static str,
    shows: &'static str,
    theme: ThemeMode,
    act: fn(&mut HeadlessAppContext, &OpenApp) -> String,
) -> AppState {
    AppState {
        name,
        shows,
        width: 1280.0,
        theme,
        embedded: false,
        act,
    }
}

/// The scenes, in the order of the sheet.
pub(super) fn states() -> Vec<AppState> {
    vec![
        scene(
            "table-handles-light",
            "The pointer over a table: its move handle and its resize handle",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                hover_middle_cell(cx, app);
                let shown = cx.read_entity(&app.view, |view, _| view.table_control_bounds());
                let inserter = shown.expect("the handles show").inserter;
                assert!(inserter.is_none(), "no inserter away from the lines");
                "both handles show at the table's corners".to_owned()
            },
        ),
        scene(
            "table-handles-dark",
            "The table's handles in the dark theme",
            ThemeMode::Dark,
            |cx, app| {
                insert_table(cx, app);
                hover_middle_cell(cx, app);
                let shown = cx.read_entity(&app.view, |view, _| view.table_control_bounds());
                assert!(shown.is_some(), "the handles show");
                "the handles take the theme's colors".to_owned()
            },
        ),
        scene(
            "table-row-col-inserter",
            "The pointer beside the line between two rows: the inserter and its double line",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                hover_middle_cell(cx, app);
                let at = row_inserter_point(cx, app);
                hover(cx, app, at);
                let shown = cx.read_entity(&app.view, |view, _| view.table_control_bounds());
                let inserter = shown.expect("the handles show").inserter;
                assert!(inserter.is_some(), "the inserter shows at the line");
                "a click there adds a row below the first".to_owned()
            },
        ),
        scene(
            "table-cells-selected",
            "Four cells selected by a drag, with the mini toolbar",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let from = cell_point(cx, app, (0, 0), (0.5, 0.5));
                let to = cell_point(cx, app, (1, 1), (0.5, 0.5));
                drag(cx, app, from, to);
                let part = selected_part(cx, app);
                assert_eq!(part, Some((TablePart::Cells, 4)));
                assert!(
                    state(cx, app).controls.mini.is_some(),
                    "the mini toolbar shows"
                );
                "the cells fill whole, without a caret".to_owned()
            },
        ),
        scene(
            "table-context-menu",
            "A right click in a selected row: the menu of a row",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let beside = cell_point(cx, app, (1, 0), (0.0, 0.5));
                let beside = point(beside.x - px(6.0), beside.y);
                press(cx, app, beside, MouseButton::Left);
                assert_eq!(selected_part(cx, app), Some((TablePart::Rows, 3)));
                let inside = cell_point(cx, app, (1, 1), (0.5, 0.5));
                press(cx, app, inside, MouseButton::Right);
                let open = cx.read_entity(&app.view, |view, _| view.page_menu_open());
                assert!(open, "the menu is open");
                "the row stays selected under its menu".to_owned()
            },
        ),
        scene(
            "table-cell-menu-light",
            "A right click in a cell: Word's menu of a cell, with Delete cells, Split cells and \
             Text direction",
            ThemeMode::Light,
            cell_menu,
        ),
        scene(
            "table-cell-menu-dark",
            "The menu of a cell in the dark theme",
            ThemeMode::Dark,
            cell_menu,
        ),
        scene(
            "table-split-cells-light",
            "Split cells: Word's two columns and one row, with Merge cells before split off for \
             one cell",
            ThemeMode::Light,
            |cx, app| table_dialog(cx, app, EditorCommand::OpenSplitCells, UiDialog::SplitCells),
        ),
        scene(
            "table-split-cells-dark",
            "Split cells in the dark theme",
            ThemeMode::Dark,
            |cx, app| table_dialog(cx, app, EditorCommand::OpenSplitCells, UiDialog::SplitCells),
        ),
        scene(
            "table-delete-cells-light",
            "Delete cells: Word's four choices, Shift cells left chosen",
            ThemeMode::Light,
            |cx, app| {
                table_dialog(
                    cx,
                    app,
                    EditorCommand::OpenDeleteCells,
                    UiDialog::DeleteCells,
                )
            },
        ),
        scene(
            "table-delete-cells-dark",
            "Delete cells in the dark theme",
            ThemeMode::Dark,
            |cx, app| {
                table_dialog(
                    cx,
                    app,
                    EditorCommand::OpenDeleteCells,
                    UiDialog::DeleteCells,
                )
            },
        ),
        scene(
            "table-text-direction-light",
            "Text direction: horizontal, the two turns and the two East Asian ways",
            ThemeMode::Light,
            |cx, app| {
                let open = EditorCommand::OpenTextDirection;
                table_dialog(cx, app, open, UiDialog::TextDirection)
            },
        ),
        scene(
            "table-text-direction-dark",
            "Text direction in the dark theme",
            ThemeMode::Dark,
            |cx, app| {
                let open = EditorCommand::OpenTextDirection;
                table_dialog(cx, app, open, UiDialog::TextDirection)
            },
        ),
        scene(
            "table-cell-split",
            "After Split cells: the middle cell is two cells",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let middle = cell_point(cx, app, (1, 1), (0.5, 0.5));
                press(cx, app, middle, MouseButton::Left);
                let split = TableEdit::SplitCells {
                    columns: 2,
                    rows: 1,
                    merge: false,
                };
                run(cx, app, EditorCommand::EditTable(split));
                let cells = cx.read_entity(&app.view, |view, _| {
                    view.viewport()
                        .table_handles(0, 15.0)
                        .first()
                        .map(|table| table.cells.len())
                });
                assert_eq!(cells, Some(10), "the middle row has four cells");
                "the middle row holds four cells".to_owned()
            },
        ),
        scene(
            "table-text-turned",
            "After Text direction: the middle cell's text runs from the bottom up",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let middle = cell_point(cx, app, (1, 1), (0.5, 0.5));
                press(cx, app, middle, MouseButton::Left);
                let turn = TableEdit::TextDirection {
                    direction: Some(CellTextDirection::BottomToTop),
                };
                run(cx, app, EditorCommand::EditTable(turn));
                let direction =
                    cx.read_entity(&app.view, |view, _| view.session().cell_text_direction());
                assert_eq!(direction, Some(Some(CellTextDirection::BottomToTop)));
                "\"Ada\" reads from the bottom up".to_owned()
            },
        ),
        scene(
            "table-cells-moved",
            "After a drag of a selected cell: its text stands in the cell of the release, and \
             its own cell is empty",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let first = cell_point(cx, app, (0, 0), (0.5, 0.5));
                press(cx, app, first, MouseButton::Left);
                let whole = cx.read_entity(&app.view, |view, _| {
                    view.session().table_part_selection(TablePart::Cells)
                });
                run(
                    cx,
                    app,
                    EditorCommand::SetSelection(whole.expect("in a cell")),
                );
                let last = cell_point(cx, app, (2, 2), (0.5, 0.5));
                drag(cx, app, first, last);
                let body = cx.read_entity(&app.view, |view, _| view.doc().flat_text().to_string());
                assert!(!body.contains("Goal\nOwner"), "Goal's cell is empty");
                assert!(body.contains("Ben\nGoal\n"), "Goal takes April's place");
                "\"Goal\" moved to the last cell in one undo step".to_owned()
            },
        ),
        scene(
            "table-split",
            "After Ctrl+Shift+Enter in the second row: two tables with a paragraph between them",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                let second = cell_point(cx, app, (1, 0), (0.5, 0.5));
                press(cx, app, second, MouseButton::Left);
                key(cx, app, "ctrl-shift-enter");
                let tables = cx.read_entity(&app.view, |view, _| {
                    view.viewport().table_handles(0, 15.0).len()
                });
                assert_eq!(tables, 2, "two tables on the page");
                "the first row stands alone above the paragraph".to_owned()
            },
        ),
        scene(
            "table-tracked-rows",
            "A row inserted while suggesting: its cells marked, and its card in the review",
            ThemeMode::Light,
            |cx, app| {
                insert_table(cx, app);
                run(
                    cx,
                    app,
                    EditorCommand::SetEditingMode(EditingMode::Suggesting),
                );
                let in_first = cell_point(cx, app, (0, 0), (0.5, 0.5));
                press(cx, app, in_first, MouseButton::Left);
                run(cx, app, EditorCommand::EditTable(TableEdit::InsertRowBelow));
                let marks = cx.read_entity(&app.view, |view, _| view.tracked_row_bounds());
                assert_eq!(marks.len(), 3, "the three cells of the new row");
                assert!(marks.iter().all(|(_, inserted)| *inserted));
                assert!(
                    !state(cx, app).review.changes.is_empty(),
                    "the review lists it"
                );
                "the new row's cells show as inserted".to_owned()
            },
        ),
    ]
}

/// The menu of the middle cell, which a right click in it opens.
fn cell_menu(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    insert_table(cx, app);
    let middle = cell_point(cx, app, (1, 1), (0.5, 0.5));
    press(cx, app, middle, MouseButton::Right);
    let items: Vec<&'static str> = cx.read_entity(&app.view, |view, _| {
        (view.page_menu().into_iter().flatten())
            .map(|(item, _)| item.label())
            .collect()
    });
    for item in ["Delete cells…", "Split cells…", "Text direction…"] {
        assert!(items.contains(&item), "{item} in {items:?}");
    }
    "the menu of a cell, in Word's order".to_owned()
}

/// Opens a table dialog with `open` at the caret in the middle cell.
fn table_dialog(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    open: EditorCommand,
    shown: UiDialog,
) -> String {
    insert_table(cx, app);
    let middle = cell_point(cx, app, (1, 1), (0.5, 0.5));
    press(cx, app, middle, MouseButton::Left);
    run(cx, app, open);
    assert_eq!(state(cx, app).view.active_dialog, Some(shown));
    "the dialog opens over the window, with OK and Cancel".to_owned()
}

/// Inserts a table of three rows and three columns at the end of the plan's first paragraph,
/// fills its cells, and moves the pointer away.
fn insert_table(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let end = offset(1, "week.") + "week.".len();
    select(cx, app, end, end);
    run(cx, app, EditorCommand::InsertTable { rows: 3, cols: 3 });
    for (index, text) in CELLS.iter().flatten().enumerate() {
        if index > 0 {
            key(cx, app, "tab");
        }
        run(cx, app, EditorCommand::InsertText((*text).to_owned()));
    }
    hover(cx, app, point(px(4.0), px(4.0)));
    let body = cx.read_entity(&app.view, |view, _| view.doc().flat_text().to_string());
    assert!(
        body.contains("Goal\nOwner\nDate\n"),
        "the table holds its text"
    );
    assert!(body.contains(PARAGRAPHS[2]), "the rest of the plan follows");
}

/// Moves the pointer to `at` with no button held.
fn hover(cx: &mut HeadlessAppContext, app: &OpenApp, at: Point<gpui::Pixels>) {
    let event = MouseMoveEvent {
        position: at,
        pressed_button: None,
        modifiers: Modifiers::none(),
    };
    dispatch(cx, app, PlatformInput::MouseMove(event));
}

/// Moves the pointer to the middle of the table's middle cell.
fn hover_middle_cell(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let middle = cell_point(cx, app, (1, 1), (0.5, 0.5));
    hover(cx, app, middle);
}

/// The window point `(across, down)` of the way over the frame of the cell of row `row` and
/// column `column` of the table.
fn cell_point(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    (row, column): (usize, usize),
    (across, down): (f64, f64),
) -> Point<gpui::Pixels> {
    let place = cx.read_entity(&app.view, |view, _| {
        let viewport = view.viewport();
        let handles = viewport.table_handles(0, 15.0).into_iter().next()?;
        let (left, top, right, bottom) = handles.cells.get(row * 3 + column)?.frame;
        let page = viewport.page_box(0)?;
        let scale = page.width / view.doc().page_sizes().first()?.0;
        Some((
            page.left + (left + (right - left) * across) * scale,
            page.top + (top + (bottom - top) * down) * scale,
        ))
    });
    in_window(cx, app, place.expect("the table is on the first page"))
}

/// The window point of the inserter at the line between the table's first two rows.
fn row_inserter_point(cx: &mut HeadlessAppContext, app: &OpenApp) -> Point<gpui::Pixels> {
    let place = cx.read_entity(&app.view, |view, _| {
        let viewport = view.viewport();
        let handles = viewport.table_handles(0, 15.0).into_iter().next()?;
        let inserter = handles.rows.get(1)?;
        let (left, _, right, _) = inserter.circle;
        let page = viewport.page_box(0)?;
        let scale = page.width / view.doc().page_sizes().first()?.0;
        Some((
            page.left + f64::midpoint(left, right) * scale,
            page.top + inserter.at * scale,
        ))
    });
    in_window(cx, app, place.expect("the table is on the first page"))
}

/// The part of the table that the selection selects, with its count of cells.
fn selected_part(cx: &mut HeadlessAppContext, app: &OpenApp) -> Option<(TablePart, usize)> {
    cx.read_entity(&app.view, |view, _| {
        let session = view.session();
        let part = session.selection().cells?;
        Some((part, session.selected_cell_block()?.cells.len()))
    })
}
