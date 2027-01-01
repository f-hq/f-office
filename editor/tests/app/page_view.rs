//! The scenes of what the view shows over, beside and between the pages: the formatting marks,
//! the pages without the white space between them, the change bars beside tracked text, rows and
//! pictures, and the name of a style that is not one of the toolbar's.

use f_office_editor::contract::{
    ChangeScope, EditingMode, EditorCommand, HeaderPages, MarkupDisplay, ObjectAction, ObjectWrap,
    ReviewPanelMode, TableEdit, TrackedChange,
};
use gpui::{AppContext as _, HeadlessAppContext, MouseButton};

use super::on_page::{choose_picture, picture_point, press, scene};
use super::{AppState, OpenApp, ThemeMode, offset, run, select, state, suggest, type_text};

/// `scene` in the dark theme under the name `name`.
fn dark(name: &'static str, scene: AppState) -> AppState {
    AppState {
        name,
        theme: ThemeMode::Dark,
        ..scene
    }
}

/// The scenes, in the order of the sheet.
pub(super) fn states() -> Vec<AppState> {
    let marks = || {
        scene(
            "formatting-marks",
            "Show formatting marks: spaces, a tab, a page break, paragraphs and table cells",
            show_marks,
        )
    };
    let hidden = || {
        scene(
            "white-space-hidden",
            "Two pages without the white space between them: a line between their texts",
            hide_white_space,
        )
    };
    let bars = || {
        scene(
            "change-bars-simple",
            "Simple Markup with the panel closed: bars beside the edited line, the inserted row \
             and the place of a deleted picture",
            |cx, app| {
                track_changes(cx, app);
                run(
                    cx,
                    app,
                    EditorCommand::SetMarkupDisplay(MarkupDisplay::Simple),
                );
                "the edited lines show without the panel".to_owned()
            },
        )
    };
    let card = || {
        scene(
            "floating-picture-card",
            "A click on a floating picture deleted while suggesting: its own card on the page and \
             in the panel, beside the card of a replaced word",
            |cx, app| {
                delete_floating_picture(cx, app);
                "the card reviews the picture alone".to_owned()
            },
        )
    };
    vec![
        card(),
        dark("floating-picture-card-dark", card()),
        scene(
            "floating-picture-accepted",
            "After Accept on the card of the deleted floating picture: the picture is gone, and \
             the replaced word still waits",
            |cx, app| {
                let change = delete_floating_picture(cx, app);
                run(
                    cx,
                    app,
                    EditorCommand::AcceptChange(change.shown, change.scope()),
                );
                let review = state(cx, app).review;
                assert_eq!(review.changes.len(), 2, "the replaced word stays");
                assert!(state(cx, app).controls.change.is_none());
                "the other suggestion stays".to_owned()
            },
        ),
        marks(),
        dark("formatting-marks-dark", marks()),
        hidden(),
        dark("white-space-hidden-dark", hidden()),
        scene(
            "change-bars-all",
            "All Markup with the panel closed: bars beside the edited line, the inserted row and \
             the deleted picture",
            |cx, app| {
                track_changes(cx, app);
                "the same lines as in Simple Markup".to_owned()
            },
        ),
        bars(),
        dark("change-bars-simple-dark", bars()),
        scene(
            "header-style-name",
            "The caret in a header: the toolbar names the style Header",
            |cx, app| {
                run(cx, app, EditorCommand::InsertHeader(HeaderPages::Default));
                let format = state(cx, app).format;
                assert_eq!(format.style_name.as_deref(), Some("Header"));
                "the style box is not blank".to_owned()
            },
        ),
    ]
}

/// Puts the caret after the first paragraph's text.
fn after_title(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let end = offset(1, "") - 1;
    select(cx, app, end, end);
}

fn show_marks(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    after_title(cx, app);
    run(cx, app, EditorCommand::SplitParagraph);
    type_text(cx, app.handle, "Owner\tGrace Hopper");
    run(cx, app, EditorCommand::InsertTable { rows: 2, cols: 3 });
    type_text(cx, app.handle, "Goal of the week");
    run(cx, app, EditorCommand::ToggleFormattingMarks);
    let marks = cx.read_entity(&app.view, |view, _| view.shown_formatting_marks().len());
    assert!(marks > 20, "{marks} marks");
    "the marks lie over the page".to_owned()
}

fn hide_white_space(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let end = offset(3, "") - 1;
    select(cx, app, end, end);
    run(cx, app, EditorCommand::InsertPageBreak);
    run(cx, app, EditorCommand::ToggleWhiteSpace);
    assert!(state(cx, app).view.hide_white_space);
    "the second page follows the first below a line".to_owned()
}

/// Replaces a word and deletes a floating picture, both tracked, and clicks the picture, whose
/// card then shows; gives the picture's change.
fn delete_floating_picture(cx: &mut HeadlessAppContext, app: &OpenApp) -> TrackedChange {
    suggest(cx, app);
    choose_picture(cx, app);
    let wrap = ObjectAction::Wrap(ObjectWrap::Square);
    run(cx, app, EditorCommand::ChangeSelectedObject(wrap));
    let on = picture_point(cx, app, (0.3, 0.4));
    run(
        cx,
        app,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    run(cx, app, EditorCommand::DeleteSelection);
    press(cx, app, on, MouseButton::Left);
    let state = state(cx, app);
    assert!(state.controls.change.is_some(), "the card is open");
    // The replaced word is a deletion and an insertion.
    assert_eq!(state.review.changes.len(), 3);
    (state.review.changes.iter())
        .find(|change| matches!(change.scope(), ChangeScope::Drawing(_)))
        .cloned()
        .expect("the picture is a change of its own")
}

/// An edited line, an inserted table row and a deleted picture, each tracked, with the panel
/// closed.
fn track_changes(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let mode = EditorCommand::SetEditingMode;
    suggest(cx, app);
    choose_picture(cx, app);
    run(cx, app, mode(EditingMode::Suggesting));
    run(cx, app, EditorCommand::DeleteSelection);
    run(cx, app, mode(EditingMode::Editing));
    after_title(cx, app);
    run(cx, app, EditorCommand::SplitParagraph);
    run(cx, app, EditorCommand::InsertTable { rows: 2, cols: 2 });
    type_text(cx, app.handle, "First");
    run(cx, app, mode(EditingMode::Suggesting));
    run(cx, app, EditorCommand::EditTable(TableEdit::InsertRowBelow));
    run(
        cx,
        app,
        EditorCommand::SetReviewPanel(ReviewPanelMode::Hidden),
    );
}
