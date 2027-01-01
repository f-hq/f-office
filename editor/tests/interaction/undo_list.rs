//! The lists of the toolbar's Undo and Redo buttons and the status bar's Insert and Overtype, on
//! the real shell: the names of the steps, the steps that the pointer and the keys mark, one
//! gesture that takes them all, the keyboard that goes back to the document, and what each
//! editing mode, role, story and window size shows.

use f_office_docs_collab::CollabDoc;
use f_office_editor::chrome::EditorShell;
use f_office_editor::chrome::step_list::step_label;
use f_office_editor::contract::{
    Affinity, EditPosition, EditStep, EditingAccess, EditingMode, EditorCommand, HeaderPages,
    MarkupDisplay, Selection, TableEdit,
};
use f_office_editor::doc::{DocSession, load_test_fonts};
use f_office_editor::i18n::Catalog;
use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, px, size};

use crate::support::{ShellRig, dispatch, open_shell, place_caret, plain, select, selection, text};

/// Clicks the middle of the element `name`, which must show.
fn click_on(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} shows"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn marked(shell: &Entity<EditorShell>, cx: &mut VisualTestContext) -> Option<(usize, usize)> {
    shell.read_with(cx, |shell, cx| shell.marked_steps(cx))
}

fn document_has_focus(rig: &ShellRig, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window))
}

/// What the lists of Undo and Redo say, the nearest step first.
fn labels(rig: &ShellRig, cx: &mut VisualTestContext) -> (Vec<String>, Vec<String>) {
    let (undo, redo) = rig.view.read_with(cx, |view, _| {
        let session = view.session();
        (session.undo_list(usize::MAX), session.redo_list(usize::MAX))
    });
    cx.update(|_, cx| {
        let said = |steps: Vec<EditStep>| {
            (steps.iter().map(|step| step_label(step, cx).to_string())).collect()
        };
        (said(undo), said(redo))
    })
}

/// A shell with "one two", and after it typed text, a bold word, a table and a new row.
fn edited(cx: &mut TestAppContext) -> (ShellRig, &mut VisualTestContext) {
    let (rig, cx) = open_shell(cx, &plain(&["one two"]));
    place_caret(&rig.view, cx, 7);
    cx.simulate_input(" three");
    select(&rig.view, cx, 0, 3);
    dispatch(&rig.view, cx, EditorCommand::ToggleBold);
    place_caret(&rig.view, cx, 13);
    dispatch(
        &rig.view,
        cx,
        EditorCommand::InsertTable { rows: 1, cols: 1 },
    );
    let row = EditorCommand::EditTable(TableEdit::InsertRowBelow);
    dispatch(&rig.view, cx, row);
    (rig, cx)
}

#[gpui::test]
fn a_click_on_the_third_step_takes_three_steps_and_the_redo_list_gives_them_back(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = edited(cx);
    let all = ["Insert row below", "Insert table", "Bold", "Typing “three”"];
    assert_eq!(labels(&rig, cx).0, all);
    let end = text(&rig.view, cx);

    click_on(cx, "undo-list");
    assert_eq!(marked(&rig.shell, cx), Some((1, 4)), "the nearest step");
    let third = cx.debug_bounds("step-2").expect("the third step");
    cx.simulate_mouse_move(third.center(), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(marked(&rig.shell, cx), Some((3, 4)));
    click_on(cx, "step-2");
    assert_eq!(marked(&rig.shell, cx), None, "the click closes the list");
    assert!(document_has_focus(&rig, cx));
    assert_eq!(text(&rig.view, cx), "one two three");
    let (undo, redo) = labels(&rig, cx);
    assert_eq!(undo, all[3..]);
    assert_eq!(redo, ["Bold", "Insert table", "Insert row below"]);

    click_on(cx, "redo-list");
    cx.simulate_keystrokes("down down down down up down enter");
    cx.run_until_parked();
    assert_eq!(text(&rig.view, cx), end);
    assert_eq!(labels(&rig, cx), (all.map(str::to_owned).to_vec(), vec![]));
    assert!(document_has_focus(&rig, cx));
}

#[gpui::test]
fn escape_and_a_press_elsewhere_close_the_list_and_give_the_keyboard_back(cx: &mut TestAppContext) {
    let (rig, cx) = edited(cx);
    let before = labels(&rig, cx);
    for close in ["escape", "press", "arrow"] {
        click_on(cx, "undo-list");
        assert!(marked(&rig.shell, cx).is_some(), "{close}");
        assert!(
            !document_has_focus(&rig, cx),
            "the list takes the arrow keys"
        );
        match close {
            "escape" => cx.simulate_keystrokes("escape"),
            "press" => {
                let canvas = rig.view.read_with(cx, |view, _| view.canvas_bounds());
                cx.simulate_click(canvas.center(), Modifiers::none());
            }
            _ => click_on(cx, "undo-list"),
        }
        cx.run_until_parked();
        assert_eq!(marked(&rig.shell, cx), None, "{close}");
        assert!(document_has_focus(&rig, cx), "{close}");
        assert_eq!(labels(&rig, cx), before, "{close} takes no step");
    }
    // The keys of Undo close it too, and take one step.
    click_on(cx, "undo-list");
    cx.simulate_keystrokes(&crate::support::secondary_key("secondary-z"));
    cx.run_until_parked();
    assert_eq!(marked(&rig.shell, cx), None);
    assert_eq!(labels(&rig, cx).0, before.0[1..]);
}

/// The stories in which the lists and the pill are checked.
const STORIES: [&str; 3] = ["body", "table", "header"];

/// Goes into `story` and types there.
fn enter(rig: &ShellRig, cx: &mut VisualTestContext, story: &str) {
    // The end of the text lies in no table.
    let end = text(&rig.view, cx).len();
    place_caret(&rig.view, cx, end);
    match story {
        "table" => dispatch(
            &rig.view,
            cx,
            EditorCommand::InsertTable { rows: 2, cols: 2 },
        ),
        "header" => dispatch(
            &rig.view,
            cx,
            EditorCommand::InsertHeader(HeaderPages::Default),
        ),
        _ => {}
    }
    cx.simulate_input("ab");
    cx.run_until_parked();
}

#[gpui::test]
fn the_lists_and_the_pill_follow_the_mode_the_role_the_story_and_the_window(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = open_shell(cx, &plain(&["alpha beta", "gamma"]));
    for (width, height) in [(768.0, 600.0), (1280.0, 720.0)] {
        cx.simulate_resize(size(px(width), px(height)));
        for story in STORIES {
            for (access, mode) in [
                (EditingAccess::Edit, EditingMode::Editing),
                (EditingAccess::Edit, EditingMode::Suggesting),
                (EditingAccess::Edit, EditingMode::Viewing),
                (EditingAccess::Comment, EditingMode::Suggesting),
                (EditingAccess::View, EditingMode::Viewing),
            ] {
                let cell = format!("{width}x{height} {story} {access:?} {mode:?}");
                rig.view.update(cx, |view, cx| {
                    view.set_editing_access(EditingAccess::Edit, cx);
                });
                dispatch(
                    &rig.view,
                    cx,
                    EditorCommand::SetEditingMode(EditingMode::Editing),
                );
                enter(&rig, cx, story);
                rig.view.update(cx, |view, cx| {
                    view.set_editing_access(access, cx);
                });
                dispatch(&rig.view, cx, EditorCommand::SetEditingMode(mode));
                let before = text(&rig.view, cx);

                click_on(cx, "undo-list");
                if mode == EditingMode::Viewing {
                    assert_eq!(marked(&rig.shell, cx), None, "{cell}: no list");
                    assert!(cx.debug_bounds("overtype-pill").is_none(), "{cell}");
                    rig.shell
                        .update_in(cx, |shell, window, cx| shell.focus_document(window, cx));
                    continue;
                }
                let list = cx.debug_bounds("step-list").expect("the list shows");
                assert!(
                    list.left() >= px(0.0)
                        && list.right() <= px(width)
                        && list.bottom() <= px(height),
                    "{cell}: the list is cut: {list:?}"
                );
                let (undo, _) = labels(&rig, cx);
                assert!(undo.iter().all(|label| !label.trim().is_empty()), "{cell}");
                assert_eq!(undo[0], "Typing “ab”", "{cell}");
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                assert!(document_has_focus(&rig, cx), "{cell}");
                assert_eq!(text(&rig.view, cx), before, "{cell}");

                let pill = cx.debug_bounds("overtype-pill").expect("the pill shows");
                let words = cx.debug_bounds("word-count-pill").expect("the count shows");
                let pages = cx.debug_bounds("page-zoom-pill").expect("the pages show");
                assert!(
                    words.right() < pill.left() && pill.right() < pages.left(),
                    "{cell}: the pills lie over each other"
                );
                click_on(cx, "overtype-pill");
                assert!(document_has_focus(&rig, cx), "{cell}");
                click_on(cx, "overtype-pill");
            }
        }
    }
}

#[gpui::test]
fn the_pill_types_over_and_the_insert_key_changes_nothing(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["abcd", "next"]));
    place_caret(&rig.view, cx, 1);
    let overtype = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |view, _| view.session().view_state().overtype)
    };
    cx.simulate_keystrokes("insert");
    cx.run_until_parked();
    assert!(!overtype(cx), "as Word has it, the key switches nothing");
    // The title has the keyboard before the click, and the document after it.
    click_on(cx, "title");
    assert!(!document_has_focus(&rig, cx));
    click_on(cx, "overtype-pill");
    assert!(overtype(cx) && document_has_focus(&rig, cx));
    cx.simulate_input("XYZ!?");
    cx.run_until_parked();
    assert_eq!(text(&rig.view, cx), "aXYZ!?\nnext");
    dispatch(&rig.view, cx, EditorCommand::Undo);
    assert_eq!(text(&rig.view, cx), "abcd\nnext", "one step");
    click_on(cx, "overtype-pill");
    place_caret(&rig.view, cx, 1);
    cx.simulate_input("X");
    cx.run_until_parked();
    assert_eq!(text(&rig.view, cx), "aXbcd\nnext");
}

#[gpui::test]
fn a_click_on_a_pill_over_the_page_leaves_the_caret_where_it_is(cx: &mut TestAppContext) {
    let long = ["A line of the page."; 60];
    let (rig, cx) = open_shell(cx, &plain(&long));
    cx.simulate_resize(size(px(768.0), px(600.0)));
    cx.run_until_parked();
    place_caret(&rig.view, cx, 3);
    for pill in [
        "page-zoom-pill-page",
        "overtype-pill",
        "overtype-pill",
        "word-count-pill",
    ] {
        let at = cx.debug_bounds(pill).expect("the pill shows").center();
        let page = rig
            .view
            .read_with(cx, |view, _| view.page_window_bounds(0))
            .expect("the first page");
        assert!(page.contains(&at), "{pill} lies over the page");
        click_on(cx, pill);
        assert_eq!(selection(&rig.view, cx), 3..3, "{pill}");
    }
}

#[gpui::test]
fn every_language_names_the_steps_and_the_two_modes(cx: &mut TestAppContext) {
    let (rig, cx) = edited(cx);
    let english = labels(&rig, cx).0;
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../locales");
    let mut languages = 0;
    for file in std::fs::read_dir(folder).expect("the catalogs' folder") {
        let path = file.expect("a catalog").path();
        let locale = path.file_stem().expect("a language").to_string_lossy();
        let json = std::fs::read_to_string(&path).expect("the catalog reads");
        let catalog = Catalog::from_json(&*locale, &json, Vec::new()).expect("the catalog parses");
        cx.update(|_, cx| Catalog::set(cx, catalog));
        cx.run_until_parked();
        let said = labels(&rig, cx).0;
        assert!(said[3].contains("three"), "{locale}: {said:?}");
        assert!(cx.debug_bounds("overtype-pill").is_some(), "{locale}");
        let translated = said
            .iter()
            .zip(&english)
            .filter(|(one, other)| one != other);
        let all = if &*locale == "en" { 0 } else { said.len() };
        assert_eq!(translated.count(), all, "{locale}: {said:?}");
        languages += 1;
    }
    assert_eq!(languages, 18);
}

/// A copy of the shared document of a room.
fn join(state: &[u8]) -> DocSession {
    let (fonts, face_count) = load_test_fonts();
    DocSession::open_room(fonts, face_count, state, None).expect("the copy joins the room")
}

/// The body text of `doc` with every tracked change accepted.
fn accepted(doc: &mut DocSession) -> String {
    let show = EditorCommand::SetMarkupDisplay;
    doc.dispatch(show(MarkupDisplay::None)).expect("no markup");
    let text = doc.source().plain_text(None);
    doc.dispatch(show(MarkupDisplay::All)).expect("all markup");
    text
}

/// In a live room, typing over and the undo of several steps take back the person's own steps
/// alone, and both copies hold the same text.
#[test]
fn in_a_live_room_the_list_holds_the_person_s_own_steps() {
    let state = CollabDoc::from_docx(&plain(&["abcd", "other"]))
        .and_then(|doc| doc.export_snapshot())
        .expect("a shared document");
    let (mut ada, mut ben) = (join(&state), join(&state));
    ada.set_revision_author(Some("Ada".to_owned()));
    let pass = |from: &mut DocSession, to: &mut DocSession| {
        if let Some(update) = from.take_room_update().expect("the copy follows") {
            to.apply_room_update(&update).expect("the copy takes it");
        }
    };
    let caret = |doc: &DocSession, paragraph: usize, offset: usize| {
        let at = EditPosition::new(
            doc.source().paragraphs()[paragraph],
            offset,
            Affinity::After,
        );
        EditorCommand::SetSelection(Selection::new(at, at))
    };
    let typed = |text: &str| EditorCommand::InsertText(text.to_owned());

    for command in [
        caret(&ada, 0, 1),
        EditorCommand::ToggleOvertype,
        typed("X"),
        typed("Y"),
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
        typed("Z"),
        EditorCommand::InsertText("!".to_owned()),
    ] {
        ada.dispatch(command).expect("Ada's command runs");
    }
    pass(&mut ada, &mut ben);
    assert_eq!(accepted(&mut ada), "aXYZ!\nother");
    assert_eq!(accepted(&mut ben), "aXYZ!\nother");

    // Ben's step comes between Ada's steps and her undo, and stays.
    for command in [caret(&ben, 1, 0), typed("Ben's ")] {
        ben.dispatch(command).expect("Ben's command runs");
    }
    pass(&mut ben, &mut ada);
    let typing = |text: &str| EditStep::Typing(text.to_owned());
    let steps = ada.session().undo_list(usize::MAX);
    assert_eq!(steps, [typing("Z!"), typing("XY")]);
    assert_eq!(ben.session().undo_list(usize::MAX), [typing("Ben's ")]);
    ada.dispatch(EditorCommand::UndoSteps(2))
        .expect("both steps go");
    pass(&mut ada, &mut ben);
    assert_eq!(accepted(&mut ada), "abcd\nBen's other");
    assert_eq!(accepted(&mut ben), "abcd\nBen's other");
    let undone = ada.session().redo_list(usize::MAX);
    assert_eq!(undone, [typing("XY"), typing("Z!")]);
    ada.dispatch(EditorCommand::RedoSteps(9)).expect("the redo");
    pass(&mut ada, &mut ben);
    assert_eq!(accepted(&mut ben), "aXYZ!\nBen's other");
}
