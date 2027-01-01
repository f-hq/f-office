//! The review of a floating picture that a tracked change deleted: its card in the panel, its
//! card beside the picture that a click selects, and its items in the picture's page menu, each of
//! which takes the picture's change alone and gives the keyboard back to the document.

use std::io::Cursor;

use f_office_editor::contract::{
    ChangeScope, EditingMode, EditorCommand, ObjectAction, ObjectWrap, TrackedChangeKind,
};
use f_office_editor::view::{EditorView, PageMenuItem};
use gpui::{Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext};

use crate::support::{
    NamedHost, ShellRig, character_point, dispatch, open_shell_of, place_caret, plain, select, text,
};

/// The point of the window on the middle of the only drawing of the first page.
fn picture_point(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.read_with(cx, |view, _| {
        let drawing = view.doc().placed_objects(0).remove(0);
        let bounds = drawing.bounds.map(|edge| edge.points_f64());
        let bounds = f_office_docs::Rect {
            left: bounds.left,
            top: bounds.top,
            width: bounds.right - bounds.left,
            height: bounds.bottom - bounds.top,
        };
        let at = view
            .viewport()
            .page_rect_in_viewport(0, bounds)
            .expect("the page shows the picture");
        let origin = view.canvas_bounds().origin;
        gpui::point(
            origin.x + gpui::px((at.left + at.width / 2.0) as f32),
            origin.y + gpui::px((at.top + at.height / 2.0) as f32),
        )
    })
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn click_on(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx.debug_bounds(name);
    click(cx, bounds.unwrap_or_else(|| panic!("no {name}")).center());
}

/// A document whose first paragraph has the suggested deletion of its first word and of its
/// floating picture.
fn with_deleted_picture(cx: &mut TestAppContext) -> (ShellRig<NamedHost>, &mut VisualTestContext) {
    let (rig, cx) = open_shell_of(cx, &plain(&["Alpha beta", "Gamma"]), NamedHost::default());
    let view = &rig.view;
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(96, 64, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the test encodes its picture");
    place_caret(view, cx, 0);
    dispatch(
        view,
        cx,
        EditorCommand::InsertImage {
            bytes,
            filename: None,
        },
    );
    let at = character_point(view, cx, 0);
    click(cx, at);
    let wrap = ObjectAction::Wrap(ObjectWrap::TopAndBottom);
    dispatch(view, cx, EditorCommand::ChangeSelectedObject(wrap));
    dispatch(
        view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    dispatch(view, cx, EditorCommand::DeleteSelection);
    select(view, cx, 0, 5);
    dispatch(view, cx, EditorCommand::DeleteSelection);
    let end = text(view, cx).len();
    place_caret(view, cx, end);
    (rig, cx)
}

/// The kinds of the tracked changes, and whether each is a floating picture's.
fn changes(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
) -> Vec<(TrackedChangeKind, bool)> {
    view.read_with(cx, |view, _| {
        let drawn = |scope| matches!(scope, ChangeScope::Drawing(_));
        (view.review_items().changes.iter())
            .map(|change| (change.kind, drawn(change.scope())))
            .collect()
    })
}

fn writes_in_document(rig: &ShellRig<NamedHost>, cx: &mut VisualTestContext) -> bool {
    let focus = cx.update(|_, cx| gpui::Focusable::focus_handle(rig.view.read(cx), cx));
    cx.update(|window, _| focus.is_focused(window))
}

const DELETED: TrackedChangeKind = TrackedChangeKind::Deletion;

#[gpui::test]
fn the_panel_s_card_of_a_deleted_floating_picture_reviews_the_picture_alone(
    cx: &mut TestAppContext,
) {
    // The card of the text comes first: a floating picture has no place in the text.
    for (button, pictures) in [("review-accept-1", 0), ("review-reject-1", 1)] {
        let (rig, cx) = with_deleted_picture(cx);
        let view = &rig.view;
        assert_eq!(changes(view, cx), [(DELETED, false), (DELETED, true)]);
        click_on(cx, button);
        assert_eq!(changes(view, cx), [(DELETED, false)], "{button}");
        let left = view.read_with(cx, |view, _| view.doc().placed_objects(0));
        assert_eq!(left.len(), pictures, "{button}");
        assert!(left.iter().all(|picture| !picture.properties.deleted));
        assert!(writes_in_document(&rig, cx), "{button}");
        dispatch(view, cx, EditorCommand::Undo);
        assert_eq!(changes(view, cx).len(), 2, "one undo step");
    }
}

#[gpui::test]
fn a_click_on_a_deleted_floating_picture_shows_its_card(cx: &mut TestAppContext) {
    let (rig, cx) = with_deleted_picture(cx);
    let view = &rig.view;
    assert!(cx.debug_bounds("change-card").is_none());
    let at = picture_point(view, cx);
    click(cx, at);
    assert!(cx.debug_bounds("change-card").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("change-card").is_none());
    assert!(writes_in_document(&rig, cx));

    click(cx, at);
    click_on(cx, "change-card-reject");
    assert_eq!(changes(view, cx), [(DELETED, false)]);
    assert!(cx.debug_bounds("change-card").is_none());
    assert!(writes_in_document(&rig, cx));
}

#[gpui::test]
fn the_page_menu_of_a_deleted_floating_picture_reviews_it(cx: &mut TestAppContext) {
    let (rig, cx) = with_deleted_picture(cx);
    let view = &rig.view;
    let at = picture_point(view, cx);
    click(cx, at);
    let items = view.read_with(cx, |view, _| view.page_menu().concat());
    for item in [
        PageMenuItem::AcceptChange(DELETED),
        PageMenuItem::RejectChange(DELETED),
    ] {
        assert!(items.contains(&(item, true)));
    }
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_page_menu_item(PageMenuItem::AcceptChange(DELETED), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(changes(view, cx), [(DELETED, false)]);
    let mode = EditorCommand::SetEditingMode(EditingMode::Viewing);
    dispatch(view, cx, EditorCommand::Undo);
    dispatch(view, cx, mode);
    let at = picture_point(view, cx);
    click(cx, at);
    let items = view.read_with(cx, |view, _| view.page_menu().concat());
    assert!(
        items.contains(&(PageMenuItem::AcceptChange(DELETED), false)),
        "Viewing"
    );
}
