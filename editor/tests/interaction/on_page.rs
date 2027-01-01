//! The controls and the drags on the pages, as Word has them: the mini toolbar over a selection
//! that the pointer made, the paste options below a paste, the drag of the selected text, and
//! the selected picture with its handles, its wraps, its crop mode and its menu. Each drag is
//! one undo step.

use std::io::Cursor;

use f_office_editor::chrome::ObjectOnPage;
use f_office_editor::contract::{EditorCommand, ObjectAction, ObjectWrap, PasteFormat, UiDialog};
use f_office_editor::view::{EditorView, PageMenuItem, PointerShape};
use gpui::{
    CursorStyle, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};

use crate::support::{
    bold_runs, can_undo, caret_point, character_point, dispatch, open, place_caret, plain, select,
    selection, text,
};

/// Presses at `from`, moves to `to` in three steps, and releases there.
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for step in 1..=3 {
        let part = step as f32 / 3.0;
        let at = point(
            from.x + (to.x - from.x) * part,
            from.y + (to.y - from.y) * part,
        );
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn shows_mini_toolbar(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.page_controls().mini.is_some())
}

fn paste_format(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Option<PasteFormat> {
    view.read_with(cx, |view, _| {
        view.page_controls().paste.map(|paste| paste.format)
    })
}

/// A document of three paragraphs with a picture of 64 by 48 pixels after the text of the first.
fn with_picture(cx: &mut TestAppContext) -> (Entity<EditorView>, &mut VisualTestContext) {
    let (view, cx) = open(cx, &plain(&["Before", "Middle", "After"]));
    place_caret(&view, cx, "Before".len());
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(64, 48, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the test encodes its picture");
    let filename = Some("chart.png".to_owned());
    dispatch(&view, cx, EditorCommand::InsertImage { bytes, filename });
    (view, cx)
}

/// Selects the picture of [`with_picture`] with a click on its middle.
fn choose_picture(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> ObjectOnPage {
    let at = character_point(view, cx, "Before".len());
    click(cx, at);
    object(view, cx).expect("the click selects the picture")
}

fn object(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Option<ObjectOnPage> {
    view.read_with(cx, |view, _| view.object_on_page())
}

/// The point of the window `(across, down)` of the way over the box of the selected picture.
fn on_picture(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    (across, down): (f32, f32),
) -> Point<Pixels> {
    view.read_with(cx, |view, _| {
        let (bounds, _) = view.page_controls().object.expect("a selected picture");
        point(
            bounds.origin.x + bounds.size.width * across,
            bounds.origin.y + bounds.size.height * down,
        )
    })
}

#[gpui::test]
fn a_selection_with_the_pointer_shows_the_mini_toolbar_until_a_key(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    let from = caret_point(&view, cx, 4);
    let to = caret_point(&view, cx, 7);
    select(&view, cx, 4, 7);
    assert!(
        !shows_mini_toolbar(&view, cx),
        "a selection without the pointer"
    );
    place_caret(&view, cx, 0);
    drag(cx, from, to);
    assert_eq!(selection(&view, cx), 4..7);
    assert!(shows_mini_toolbar(&view, cx));
    cx.simulate_keystrokes("escape");
    assert!(!shows_mini_toolbar(&view, cx), "Escape takes it away");
    assert_eq!(selection(&view, cx), 4..7, "and keeps the selection");

    // From the other end, so that the press does not count as a double click on the same place.
    place_caret(&view, cx, 0);
    drag(cx, to, from);
    assert!(shows_mini_toolbar(&view, cx));
    cx.simulate_input("x");
    assert_eq!(text(&view, cx), "one x three");
    assert!(!shows_mini_toolbar(&view, cx), "typing takes it away");
}

#[gpui::test]
fn the_selected_text_moves_with_a_drag_in_one_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two", "end"]));
    let on_two = character_point(&view, cx, 5);
    let at_end = caret_point(&view, cx, 11);
    select(&view, cx, 4, 7);
    drag(cx, on_two, at_end);
    let moved = text(&view, cx);
    assert!(moved.starts_with("one"), "{moved}");
    assert!(moved.trim_end().ends_with("two"), "{moved}");
    let chosen = selection(&view, cx);
    assert_eq!(moved[chosen].trim(), "two", "the moved text stays selected");
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), "one two\nend");
    assert!(!can_undo(&view, cx), "the move was one step");
}

#[gpui::test]
fn a_click_in_the_selected_text_places_the_caret(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    let on_two = caret_point(&view, cx, 5);
    select(&view, cx, 4, 7);
    click(cx, on_two);
    assert_eq!(selection(&view, cx), 5..5);
    assert_eq!(text(&view, cx), "one two three");
}

#[gpui::test]
fn the_paste_options_apply_in_place_and_one_undo_takes_the_paste(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two", "end"]));
    select(&view, cx, 4, 7);
    dispatch(&view, cx, EditorCommand::ToggleBold);
    dispatch(&view, cx, EditorCommand::Copy);
    place_caret(&view, cx, 11);
    cx.simulate_keystrokes(&crate::support::secondary_key("secondary-v"));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one two\nend two");
    assert_eq!(bold_runs(&view, cx), ["two", "two"]);
    assert_eq!(paste_format(&view, cx), Some(PasteFormat::KeepSource));

    dispatch(
        &view,
        cx,
        EditorCommand::SetPasteFormat(PasteFormat::TextOnly),
    );
    assert_eq!(text(&view, cx), "one two\nend two");
    assert_eq!(bold_runs(&view, cx), ["two"], "the pasted text is plain");
    assert_eq!(paste_format(&view, cx), Some(PasteFormat::TextOnly));
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), "one two\nend", "one undo takes the paste");
    assert_eq!(paste_format(&view, cx), None);
}

#[gpui::test]
fn a_click_on_a_picture_selects_it_and_a_corner_resizes_it(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    let before = choose_picture(&view, cx);
    let from = on_picture(&view, cx, (1.0, 1.0));
    let to = on_picture(&view, cx, (1.5, 1.5));
    drag(cx, from, to);
    let after = object(&view, cx).expect("the picture stays selected");
    let ratio = after.place.width / before.place.width;
    assert!((ratio - 1.5).abs() < 0.05, "{ratio}");
    let shape = |object: &ObjectOnPage| object.place.width / object.place.height;
    assert!(
        (shape(&after) - shape(&before)).abs() < 0.02,
        "a corner keeps the shape"
    );
    dispatch(&view, cx, EditorCommand::Undo);
    let bounds = choose_picture(&view, cx).place;
    assert!((bounds.width - before.place.width).abs() < 0.5, "one undo");
}

#[gpui::test]
fn a_drag_moves_a_floating_picture_and_escape_ends_the_drag(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    choose_picture(&view, cx);
    let wrap = ObjectAction::Wrap(ObjectWrap::Square);
    dispatch(&view, cx, EditorCommand::ChangeSelectedObject(wrap));
    let before = object(&view, cx).expect("the picture stays selected");
    assert_eq!(before.properties.wrap, ObjectWrap::Square);

    let from = on_picture(&view, cx, (0.5, 0.5));
    let to = point(from.x + px(90.0), from.y + px(40.0));
    drag(cx, from, to);
    let after = object(&view, cx).expect("the picture stays selected");
    assert!(
        (after.place.left - before.place.left - 90.0).abs() < 1.0,
        "{after:?}"
    );
    assert!(
        (after.place.top - before.place.top - 40.0).abs() < 1.0,
        "{after:?}"
    );

    let from = on_picture(&view, cx, (0.5, 0.5));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let to = point(from.x + px(60.0), from.y);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let ended = object(&view, cx).expect("the picture stays selected");
    assert!((ended.place.left - after.place.left).abs() < 0.5);
}

#[gpui::test]
fn a_floating_picture_shows_the_move_shape_and_one_in_the_line_a_hand(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    choose_picture(&view, cx);
    let shape = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        view.read_with(cx, |view, _| view.pointer_shape())
    };
    let hover = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
    };
    for (wrap, over, dragged) in [
        (
            ObjectWrap::InLine,
            CursorStyle::OpenHand,
            CursorStyle::ClosedHand,
        ),
        (ObjectWrap::Square, CursorStyle::Move, CursorStyle::Move),
        (ObjectWrap::InFront, CursorStyle::Move, CursorStyle::Move),
    ] {
        let change = EditorCommand::ChangeSelectedObject(ObjectAction::Wrap(wrap));
        dispatch(&view, cx, change);
        let chosen = object(&view, cx).expect("the picture stays selected");
        assert_eq!(chosen.properties.wrap, wrap);
        let at = on_picture(&view, cx, (0.5, 0.5));
        hover(cx, at);
        let over_view = PointerShape {
            style: over,
            whole_window: false,
        };
        assert_eq!(shape(cx), over_view, "over the picture, {wrap:?}");
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        let to = point(at.x + px(30.0), at.y + px(10.0));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        let over_window = PointerShape {
            style: dragged,
            whole_window: true,
        };
        assert_eq!(shape(cx), over_window, "during its drag, {wrap:?}");
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());

        for (place, style) in [
            ((0.0, 0.0), CursorStyle::ResizeUpLeftDownRight),
            ((1.0, 0.0), CursorStyle::ResizeUpRightDownLeft),
            ((1.0, 0.5), CursorStyle::ResizeLeftRight),
            ((0.5, 1.0), CursorStyle::ResizeUpDown),
        ] {
            let handle = on_picture(&view, cx, place);
            hover(cx, handle);
            assert_eq!(shape(cx).style, style, "the handle at {place:?}, {wrap:?}");
        }
    }
}

#[gpui::test]
fn the_crop_mode_keeps_a_crop_on_enter_and_drops_it_on_escape(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    let before = choose_picture(&view, cx);
    let crop = || EditorCommand::ChangeSelectedObject(ObjectAction::Crop);
    let none = before.properties.crop;
    dispatch(&view, cx, crop());
    assert!(object(&view, cx).expect("the picture").cropping);
    let from = on_picture(&view, cx, (1.0, 0.5));
    let to = on_picture(&view, cx, (0.75, 0.5));
    drag(cx, from, to);
    cx.simulate_keystrokes("escape");
    let dropped = object(&view, cx).expect("the picture");
    assert!(!dropped.cropping);
    assert_eq!(dropped.properties.crop, none, "Escape keeps no crop");

    dispatch(&view, cx, crop());
    drag(cx, from, to);
    cx.simulate_keystrokes("enter");
    let cropped = object(&view, cx).expect("the picture");
    assert!(!cropped.cropping);
    assert_ne!(cropped.properties.crop, none, "Enter keeps the crop");
    let ratio = cropped.place.width / before.place.width;
    assert!((ratio - 0.75).abs() < 0.05, "{ratio}");
}

#[gpui::test]
fn the_menu_of_a_picture_orders_and_wraps_it(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    choose_picture(&view, cx);
    let enabled = |view: &Entity<EditorView>, cx: &mut VisualTestContext, item: PageMenuItem| {
        let items = view.read_with(cx, |view, _| view.page_menu());
        items
            .into_iter()
            .flatten()
            .find(|(own, _)| *own == item)
            .map(|(_, enabled)| enabled)
    };
    assert_eq!(enabled(&view, cx, PageMenuItem::BringMenu), Some(false));
    assert_eq!(enabled(&view, cx, PageMenuItem::SendMenu), Some(false));
    assert_eq!(enabled(&view, cx, PageMenuItem::WrapMenu), Some(true));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let wrap = PageMenuItem::Wrap(ObjectWrap::Behind);
            view.run_page_menu_item(wrap, window, cx);
        });
    });
    cx.run_until_parked();
    let floating = object(&view, cx).expect("the picture stays selected");
    assert_eq!(floating.properties.wrap, ObjectWrap::Behind);
    assert_eq!(enabled(&view, cx, PageMenuItem::BringMenu), Some(true));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_page_menu_item(PageMenuItem::EditAltText, window, cx);
        });
    });
    let dialog = view.read_with(cx, |view, _| {
        view.doc().session().view_state().active_dialog
    });
    assert_eq!(dialog, Some(UiDialog::AltText));
}

#[gpui::test]
fn delete_takes_the_selected_picture_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx) = with_picture(cx);
    let with = text(&view, cx);
    choose_picture(&view, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(text(&view, cx), "Before\nMiddle\nAfter");
    assert_eq!(object(&view, cx), None);
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), with);
    let size = choose_picture(&view, cx).properties.width;
    assert!(size.units() > 0);
}
