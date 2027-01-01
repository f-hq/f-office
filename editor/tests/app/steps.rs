//! The scenes of the history's lists and of Overtype: the open list of Undo with three steps
//! marked, the list of Redo after them, the lists off in Viewing, and the status bar's pill in
//! Insert and in Overtype.

use f_office_editor::chrome::step_list::StepsOf;
use f_office_editor::contract::{EditingMode, EditorCommand, TableEdit};
use gpui::{AppContext as _, HeadlessAppContext, Keystroke};

use super::on_page::scene;
use super::{AppState, OpenApp, ThemeMode, offset, run, select, settle, state, typed};

/// `light`, and the same scene in the dark theme under `dark`.
fn both(light: AppState, dark: &'static str) -> [AppState; 2] {
    let of_dark = AppState {
        name: dark,
        theme: ThemeMode::Dark,
        ..light
    };
    [light, of_dark]
}

/// The scenes, in the order of the sheet.
pub(super) fn states() -> Vec<AppState> {
    let mut states = Vec::new();
    states.extend(both(
        scene(
            "undo-list-light",
            "The open list of Undo: three steps marked, and the line that counts them",
            |cx, app| {
                edit(cx, app);
                open_list(cx, app, StepsOf::Undo, 2);
                assert_eq!(marked(cx, app), Some((3, 6)));
                "a click on the third step takes three steps back".to_owned()
            },
        ),
        "undo-list-dark",
    ));
    states.push(AppState {
        width: 768.0,
        ..scene(
            "redo-list-narrow",
            "The open list of Redo in a window of 768 pixels, after three steps went back",
            |cx, app| {
                edit(cx, app);
                run(cx, app, EditorCommand::UndoSteps(3));
                open_list(cx, app, StepsOf::Redo, 0);
                assert_eq!(marked(cx, app), Some((1, 3)));
                "the step that went back last comes first".to_owned()
            },
        )
    });
    states.push(scene(
        "undo-off-in-viewing",
        "Viewing after an edit: Undo and its list are off, and no pill says Insert",
        |cx, app| {
            edit(cx, app);
            run(cx, app, EditorCommand::SetEditingMode(EditingMode::Viewing));
            open_list(cx, app, StepsOf::Undo, 0);
            assert_eq!(marked(cx, app), None, "the list stays closed");
            assert!(state(cx, app).can_undo, "the steps stay");
            "the history waits for Editing".to_owned()
        },
    ));
    states.extend(both(
        scene(
            "overtype-light",
            "Overtype: its pill beside the word count, and a word typed over another",
            |cx, app| {
                let at = offset(0, "plan");
                select(cx, app, at, at);
                run(cx, app, EditorCommand::ToggleOvertype);
                run(cx, app, typed("goal"));
                assert!(state(cx, app).view.overtype);
                let text = cx.read_entity(&app.view, |view, _| view.snapshot().text.to_string());
                assert!(text.starts_with("Quarterly goal\n"), "{text}");
                "the heading reads Quarterly goal".to_owned()
            },
        ),
        "overtype-dark",
    ));
    states
}

/// Makes six steps: typed text, a bold word, a deleted word, a table, a row and a color.
fn edit(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let end = offset(0, "plan") + "plan".len();
    select(cx, app, end, end);
    run(cx, app, typed(" for spring"));
    select(cx, app, 0, "Quarterly".len());
    run(cx, app, EditorCommand::ToggleItalic);
    run(
        cx,
        app,
        EditorCommand::SetTextColor(Some("156082".to_owned())),
    );
    run(cx, app, EditorCommand::DeleteSelection);
    run(cx, app, EditorCommand::InsertTable { rows: 1, cols: 2 });
    run(cx, app, EditorCommand::EditTable(TableEdit::InsertRowBelow));
}

/// Opens the list of `of` and marks `more` steps besides the nearest with the arrow key.
fn open_list(cx: &mut HeadlessAppContext, app: &OpenApp, of: StepsOf, more: usize) {
    let shell = &app.shell;
    cx.update_window(app.handle, |_, _, cx| {
        shell.update(cx, |shell, cx| shell.open_step_list(of, cx));
    })
    .expect("the window is open");
    settle(cx, app.handle);
    for _ in 0..more {
        let down = Keystroke::parse("down").expect("a key");
        cx.update_window(app.handle, |_, window, cx| {
            window.dispatch_keystroke(down, cx);
        })
        .expect("the window takes the key");
        settle(cx, app.handle);
    }
}

fn marked(cx: &mut HeadlessAppContext, app: &OpenApp) -> Option<(usize, usize)> {
    cx.read_entity(&app.shell, |shell, cx| shell.marked_steps(cx))
}
