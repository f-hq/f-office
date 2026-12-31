//! The scenes of Word's gestures on the pages: a column and several ranges of selected text, the
//! locked paint format, a tracked move with its card, the card of a suggested change, and
//! collapsed headings.

use f_office_editor::contract::{
    BuiltInStyle, EditingMode, EditorCommand, PaintFormat, TrackedChangeKind,
};
use gpui::{
    AppContext as _, HeadlessAppContext, Modifiers, MouseButton, MouseMoveEvent, PlatformInput,
};

use super::on_page::{dispatch, drag, drag_with, in_window, press, scene, text_point};
use super::{AppState, OpenApp, ThemeMode, offset, run, select, state, suggest};

/// `scene` in the light theme, and in the dark theme under `dark`.
fn both(scene: AppState, dark: &'static str) -> [AppState; 2] {
    let of_dark = AppState {
        name: dark,
        theme: ThemeMode::Dark,
        ..scene
    };
    [scene, of_dark]
}

/// The scenes, in the order of the sheet.
pub(super) fn states() -> Vec<AppState> {
    let mut states = vec![
        scene(
            "selected-column",
            "A column of text that Alt and a drag selected over the lines of the list",
            |cx, app| {
                let from = text_point(cx, app, offset(2, "the editor"));
                let to = text_point(cx, app, offset(4, "of the next"));
                drag_with(cx, app, (from, to), Modifiers::alt());
                let others = other_ranges(cx, app);
                assert_eq!(others, 2, "a range on each of the three lines");
                "each line has its part of the column".to_owned()
            },
        ),
        scene(
            "selected-ranges",
            "Words that Ctrl and a drag added to the selection, made bold in one step",
            |cx, app| {
                let ctrl = cx.update(|cx| Modifiers::secondary_key(cx));
                let words = [("goals", " of the next"), ("owner", " and a date")];
                for (index, (first, after)) in words.into_iter().enumerate() {
                    let from = text_point_kept(cx, app, offset(1, first));
                    let to = text_point_kept(cx, app, offset(1, after));
                    let held = if index == 0 { Modifiers::none() } else { ctrl };
                    drag_with(cx, app, (from, to), held);
                }
                assert_eq!(other_ranges(cx, app), 1);
                run(cx, app, EditorCommand::ToggleBold);
                "both words are bold".to_owned()
            },
        ),
    ];
    states.extend(both(
        scene(
            "paint-format-locked",
            "The paint format after a double click: it painted two words and stays on",
            |cx, app| {
                select(cx, app, 0, "Quarterly".len());
                run(cx, app, EditorCommand::LockPaintFormat);
                for word in ["quarter", "date"] {
                    let at = text_point_kept(cx, app, offset(1, word) + 2);
                    press(cx, app, at, MouseButton::Left);
                }
                let paint = state(cx, app).view.paint_format;
                assert_eq!(paint, PaintFormat::Locked);
                "the button stays pressed until Escape".to_owned()
            },
        ),
        "paint-format-locked-dark",
    ));
    states.extend(both(
        scene(
            "change-card",
            "The card of a suggested word below a click on it: its author, Accept and Reject",
            |cx, app| {
                suggest(cx, app);
                let range = (state(cx, app).review.changes.last())
                    .expect("the suggestion")
                    .range;
                let place = cx.read_entity(&app.view, |view, _| {
                    (view.doc().text_place_of(range.start))
                        .and_then(|place| view.viewport().caret_box_at(place))
                });
                let caret = place.expect("the change shows on the page");
                let at = (caret.left + 8.0, caret.top + caret.height / 2.0);
                let at = in_window(cx, app, at);
                press(cx, app, at, MouseButton::Left);
                assert!(state(cx, app).controls.change.is_some());
                "the card is open".to_owned()
            },
        ),
        "change-card-dark",
    ));
    states.extend(both(
        scene(
            "tracked-move",
            "Words dragged while suggesting: a double line through them, a double line under \
             them at their new place, and the card of the move",
            tracked_move,
        ),
        "tracked-move-dark",
    ));
    states.extend(both(
        scene(
            "heading-collapsed",
            "A collapsed heading with its triangle, and the next heading right below it",
            |cx, app| {
                two_chapters(cx, app);
                let toggled = collapse_first(cx, app);
                assert!(toggled, "the first heading is collapsed");
                "the text below the heading takes no room".to_owned()
            },
        ),
        "heading-collapsed-dark",
    ));
    states.push(scene(
        "heading-hover",
        "The pointer on a heading: the triangle that collapses it",
        |cx, app| {
            two_chapters(cx, app);
            let position = text_point(cx, app, offset(0, "plan"));
            let event = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::none(),
            };
            dispatch(cx, app, PlatformInput::MouseMove(event));
            "the triangle shows beside the first heading".to_owned()
        },
    ));
    states
}

/// How many ranges are selected besides the selection.
fn other_ranges(cx: &mut HeadlessAppContext, app: &OpenApp) -> usize {
    cx.read_entity(&app.view, |view, _| view.session().other_ranges().len())
}

/// The point at `at` of the body's text, which leaves the selection as it is.
fn text_point_kept(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    at: usize,
) -> gpui::Point<gpui::Pixels> {
    let caret = cx.read_entity(&app.view, |view, _| {
        (view.doc().flat_offset_to_edit_position(at))
            .and_then(|position| view.doc().text_place_of(position))
            .and_then(|place| view.viewport().caret_box_at(place))
    });
    let caret = caret.expect("the text is on a page");
    in_window(cx, app, (caret.left + 0.5, caret.top + caret.height / 2.0))
}

fn tracked_move(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let mode = EditorCommand::SetEditingMode;
    run(cx, app, mode(EditingMode::Suggesting));
    let words = (offset(1, "goals"), offset(1, "of the next"));
    let from = text_point_kept(cx, app, words.0 + 2);
    let to = text_point_kept(cx, app, offset(1, "has an owner"));
    select(cx, app, words.0, words.1);
    drag(cx, app, from, to);
    let kinds: Vec<TrackedChangeKind> = (state(cx, app).review.changes.iter())
        .map(|change| change.kind)
        .collect();
    assert_eq!(
        kinds,
        [TrackedChangeKind::MoveFrom, TrackedChangeKind::MoveTo]
    );
    // Away from where the drag began, whose quick second press would select a word.
    let moved_away = text_point_kept(cx, app, words.1 - 2);
    press(cx, app, moved_away, MouseButton::Left);
    assert!(state(cx, app).controls.change.is_some());
    "one move with two halves".to_owned()
}

/// Makes the second item of the list a heading of the first level.
fn two_chapters(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let at = offset(3, "every");
    select(cx, app, at, at);
    run(cx, app, EditorCommand::ToggleBulletedList);
    let heading = EditorCommand::ApplyStyle(BuiltInStyle::Heading(1));
    run(cx, app, heading);
}

/// Collapses the first heading; whether it then is.
fn collapse_first(cx: &mut HeadlessAppContext, app: &OpenApp) -> bool {
    let first = |cx: &mut HeadlessAppContext| {
        cx.read_entity(&app.view, |view, _| {
            view.session().heading_sections().first().copied()
        })
        .expect("the document has a heading")
    };
    let heading = first(cx).paragraph;
    let collapsed = true;
    run(
        cx,
        app,
        EditorCommand::SetHeadingCollapsed { heading, collapsed },
    );
    first(cx).collapsed
}
