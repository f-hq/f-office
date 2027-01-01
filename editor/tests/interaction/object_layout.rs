//! Shapes, wrap points, groups, the Layout dialog, picture styles and captions through the real
//! window, as a person makes them with the pointer and the keyboard: each is one named step of
//! the undo history, each dialog gives the keyboard back to the document, and neither a reader
//! nor a person who may only comment can make one.

use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use f_office_docx::Target;
use f_office_docx::package_check::PackageCheck;
use f_office_editor::chrome::command::{Command, SHAPES, picture_style_command};
use f_office_editor::chrome::step_list::step_label;
use f_office_editor::chrome::{ChromeTarget as _, ObjectOnPage};
use f_office_editor::contract::{
    AcrossAlign, AxisPlace, DocHost, DownAlign, DownFrom, EditStep, EditingAccess, EditingMode,
    EditorCommand, HostAction, HostCapabilities, NullHost, ObjectAction, ObjectKind, ObjectStep,
    ObjectWrap, PictureStyle, ShapeKind, StoryKey, SyncStatus, UiDialog, WrapPoint,
};
use f_office_editor::host::AppHost;
use f_office_editor::view::PageMenuItem;
use gpui::{
    Focusable as _, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px, size,
};

use crate::support::{
    NamedHost, ShellRig, open_shell, open_shell_of, place_caret, plain, secondary_modifiers, text,
};

fn run(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext, command: EditorCommand) {
    let shell = rig.shell.clone();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.run(Command::Editor(command), window, cx);
        });
    });
    cx.run_until_parked();
}

fn act(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext, action: ObjectAction) {
    run(rig, cx, EditorCommand::ChangeSelectedObject(action));
}

fn object(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> Option<ObjectOnPage> {
    rig.view.read_with(cx, |view, _| view.object_on_page())
}

fn chosen(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> ObjectOnPage {
    object(rig, cx).expect("an object is selected")
}

fn drawings(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> usize {
    rig.view
        .read_with(cx, |view, _| view.doc().source().drawings().len())
}

fn last_step(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> (EditStep, String) {
    rig.view.read_with(cx, |view, cx| {
        let step = view.session().undo_list(1).remove(0);
        let label = step_label(&step, cx).to_string();
        (step, label)
    })
}

fn dialog(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> Option<UiDialog> {
    rig.view
        .read_with(cx, |view, _| view.session().view_state().active_dialog)
}

fn document_has_focus(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window))
}

/// The point of the window at the place `at` of the pages' view.
fn in_window(
    rig: &ShellRig<impl AppHost>,
    cx: &mut VisualTestContext,
    at: (f64, f64),
) -> Point<Pixels> {
    let origin = rig
        .view
        .read_with(cx, |view, _| view.canvas_bounds().origin);
    point(origin.x + px(at.0 as f32), origin.y + px(at.1 as f32))
}

/// The point `(across, down)` of the way over the box of the selected object.
fn on_object(
    rig: &ShellRig<impl AppHost>,
    cx: &mut VisualTestContext,
    (across, down): (f64, f64),
) -> Point<Pixels> {
    let place = chosen(rig, cx).place;
    let at = (
        place.left + place.width * across,
        place.top + place.height * down,
    );
    in_window(rig, cx, at)
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} shows"));
    press(cx, bounds.center(), Modifiers::none());
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, by: (f32, f32)) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for part in [0.4, 0.8, 1.0] {
        let at = point(from.x + px(by.0 * part), from.y + px(by.1 * part));
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    let to = point(from.x + px(by.0), from.y + px(by.1));
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

/// Selects the text of the field `selector` and types `value` into it.
fn fill(cx: &mut VisualTestContext, selector: &'static str, value: &str) {
    click(cx, selector);
    cx.simulate_keystrokes(&crate::support::secondary_key("secondary-a"));
    cx.simulate_input(value);
    cx.run_until_parked();
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(192, 96, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the test encodes its picture");
    bytes
}

/// Inserts a picture, and floats it with the text along its outline.
fn add_picture(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) {
    place_caret(&rig.view, cx, 3);
    let filename = Some("map.png".to_owned());
    let bytes = png();
    run(rig, cx, EditorCommand::InsertImage { bytes, filename });
    let at = crate::support::character_point(&rig.view, cx, 3);
    press(cx, at, Modifiers::none());
    act(rig, cx, ObjectAction::Wrap(ObjectWrap::Tight));
    assert_eq!(chosen(rig, cx).properties.wrap, ObjectWrap::Tight);
}

fn corners(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> Vec<(f64, f64)> {
    let shown = rig.view.read_with(cx, |view, _| view.outline_on_page());
    shown.expect("the outline shows")
}

fn points(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> Vec<WrapPoint> {
    rig.view.read_with(cx, |view, _| {
        let source = view.doc().source();
        let object = source.drawings()[0];
        source
            .wrap_points(object)
            .expect("the wrap has an outline")
            .0
    })
}

/// Keeps the file `docx` in the folder that `SHELL_FILES` names, to open and inspect in
/// Microsoft Word (`SHELL_FILES=DIR cargo test --features work-counters --test interaction object_layout`).
fn keep(docx: &[u8]) {
    static NUMBER: AtomicUsize = AtomicUsize::new(0);
    if let Some(folder) = std::env::var_os("SHELL_FILES") {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(&folder).join(format!("window-{number:02}.docx"));
        std::fs::write(path, docx).expect("the folder takes the file");
    }
}

/// The document writes a file without a finding of the package check.
fn is_sound(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) {
    let docx = rig
        .view
        .read_with(cx, |view, _| view.session().to_docx_bytes())
        .expect("the document writes");
    keep(&docx);
    let found = PackageCheck::of(Target::default())
        .expect("the checks of the target")
        .check(&docx, &f_office::Limits::default())
        .expect("the file reads");
    assert!(found.is_empty(), "{found:?}");
}

#[gpui::test]
fn each_shape_of_the_toolbar_floats_and_a_text_box_takes_the_caret(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph", "Another"]));
    for (index, kind) in SHAPES.into_iter().enumerate() {
        place_caret(&rig.view, cx, 3);
        click(cx, "insert-shape");
        let row = match kind {
            ShapeKind::Rectangle => "shape-rectangle",
            ShapeKind::RoundedRectangle => "shape-roundedRectangle",
            ShapeKind::Oval => "shape-oval",
            ShapeKind::Line => "shape-line",
            ShapeKind::Arrow => "shape-arrow",
            _ => "shape-textBox",
        };
        click(cx, row);
        assert_eq!(drawings(&rig, cx), index + 1, "{kind:?}");
        assert_eq!(last_step(&rig, cx).0, EditStep::Shape(kind));
        assert!(document_has_focus(&rig, cx), "{kind:?}");
        if kind != ShapeKind::TextBox {
            let own = chosen(&rig, cx).properties;
            assert_eq!(
                (own.kind, own.wrap),
                (ObjectKind::Shape, ObjectWrap::InFront)
            );
        }
    }
    cx.simulate_input("inside");
    cx.run_until_parked();
    let (story, inside) = rig.view.read_with(cx, |view, _| {
        let session = view.session();
        let at = session.selection().focus.paragraph;
        let text = session.source().text(at).expect("the text box has text");
        (session.active_story(), text.text().to_owned())
    });
    assert!(matches!(story, StoryKey::TextBox(_)), "{story:?}");
    assert_eq!(inside, "inside");
    assert_eq!(last_step(&rig, cx).1, "Typing “inside”");
    is_sound(&rig, cx);
}

#[gpui::test]
fn wrap_points_move_appear_and_go_each_in_one_step_and_escape_brings_the_caret(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph of some length", "Another"]));
    add_picture(&rig, cx);
    act(&rig, cx, ObjectAction::EditWrapPoints);
    assert!(chosen(&rig, cx).outlining);
    let whole = points(&rig, cx);
    let shown = corners(&rig, cx);
    assert_eq!(shown.len(), whole.len());

    // A drag of a corner moves it alone, as far as the pointer went.
    let from = in_window(&rig, cx, shown[0]);
    drag(cx, from, (-20.0, 12.0));
    let moved = points(&rig, cx);
    assert_eq!(moved.len(), whole.len());
    assert_eq!(moved[1..], whole[1..]);
    let now = corners(&rig, cx)[0];
    assert!((now.0 - shown[0].0 + 20.0).abs() < 1.0, "{now:?}");
    assert!((now.1 - shown[0].1 - 12.0).abs() < 1.0, "{now:?}");
    let (step, label) = last_step(&rig, cx);
    assert_eq!(step, EditStep::Object(ObjectStep::WrapPoints));
    assert_eq!(label, "Edit wrap polygon");

    // A drag of the line between two corners makes a new one there.
    let shown = corners(&rig, cx);
    let middle = (
        f64::midpoint(shown[1].0, shown[2].0),
        f64::midpoint(shown[1].1, shown[2].1),
    );
    let from = in_window(&rig, cx, middle);
    drag(cx, from, (18.0, 0.0));
    let grown = points(&rig, cx);
    assert_eq!(grown.len(), whole.len() + 1);
    assert_eq!((grown[1], grown[3]), (moved[1], moved[2]));

    // A press of the line alone makes none, and one with Ctrl on a corner takes it away.
    let first = corners(&rig, cx);
    let between = (
        f64::midpoint(first[0].0, first[1].0),
        f64::midpoint(first[0].1, first[1].1),
    );
    let at = in_window(&rig, cx, between);
    press(cx, at, Modifiers::none());
    assert_eq!(points(&rig, cx), grown);
    let control = secondary_modifiers(cx);
    let at = in_window(&rig, cx, first[2]);
    press(cx, at, control);
    assert_eq!(points(&rig, cx), moved);
    run(&rig, cx, EditorCommand::Undo);
    assert_eq!(points(&rig, cx), grown, "one step");
    run(&rig, cx, EditorCommand::Redo);

    // An outline keeps three corners.
    for _ in 0..whole.len() + 2 {
        let at = corners(&rig, cx)[0];
        let at = in_window(&rig, cx, at);
        press(cx, at, control);
    }
    assert_eq!(points(&rig, cx).len(), 3);

    // Escape ends a drag first, without a change, and then the edit with the choice.
    let before = points(&rig, cx);
    let at = corners(&rig, cx)[0];
    let from = in_window(&rig, cx, at);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let to = point(from.x + px(30.0), from.y);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(points(&rig, cx), before);
    assert!(chosen(&rig, cx).outlining);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(object(&rig, cx), None);
    assert!(document_has_focus(&rig, cx));
    let length = text(&rig.view, cx).len();
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(text(&rig.view, cx).len(), length + 1, "the caret is back");
    is_sound(&rig, cx);
}

/// The card of a suggested shape closes when the edit of its outline starts, so that the first
/// Escape ends the edit.
#[gpui::test]
fn one_escape_ends_the_edit_of_the_outline_of_a_suggested_shape(cx: &mut TestAppContext) {
    let docx = plain(&["One paragraph of some length", "Another"]);
    let (rig, cx) = open_shell_of(cx, &docx, NamedHost::default());
    run(
        &rig,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    place_caret(&rig.view, cx, 3);
    run(&rig, cx, EditorCommand::InsertShape(ShapeKind::Rectangle));
    act(&rig, cx, ObjectAction::Wrap(ObjectWrap::Tight));
    let at = on_object(&rig, cx, (0.5, 0.5));
    press(cx, at, Modifiers::none());
    assert!(
        cx.debug_bounds("change-card").is_some(),
        "the click shows it"
    );
    act(&rig, cx, ObjectAction::EditWrapPoints);
    assert!(chosen(&rig, cx).outlining);
    assert!(cx.debug_bounds("change-card").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(object(&rig, cx), None);
}

#[gpui::test]
fn only_a_wrap_along_an_outline_has_points_to_edit(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph of some length", "Another"]));
    add_picture(&rig, cx);
    for (wrap, on) in [
        (ObjectWrap::Tight, true),
        (ObjectWrap::Through, true),
        (ObjectWrap::Square, false),
        (ObjectWrap::TopAndBottom, false),
        (ObjectWrap::Behind, false),
        (ObjectWrap::InLine, false),
    ] {
        act(&rig, cx, ObjectAction::Wrap(wrap));
        assert_eq!(chosen(&rig, cx).can_outline, on, "{wrap:?}");
        act(&rig, cx, ObjectAction::EditWrapPoints);
        assert_eq!(chosen(&rig, cx).outlining, on, "{wrap:?}");
        if on {
            act(&rig, cx, ObjectAction::EditWrapPoints);
            assert!(!chosen(&rig, cx).outlining, "the command ends its mode");
        }
    }
    // An undo to a wrap without an outline ends the mode too.
    act(&rig, cx, ObjectAction::Wrap(ObjectWrap::Square));
    act(&rig, cx, ObjectAction::Wrap(ObjectWrap::Tight));
    act(&rig, cx, ObjectAction::EditWrapPoints);
    run(&rig, cx, EditorCommand::Undo);
    assert!(object(&rig, cx).is_none_or(|object| !object.outlining));
}

/// Draws a rectangle and an oval beside it, with the oval selected.
fn add_two_shapes(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) {
    place_caret(&rig.view, cx, 3);
    run(rig, cx, EditorCommand::InsertShape(ShapeKind::Rectangle));
    run(rig, cx, EditorCommand::InsertShape(ShapeKind::Oval));
    let from = on_object(rig, cx, (0.5, 0.5));
    drag(cx, from, (160.0, 40.0));
}

#[gpui::test]
fn ctrl_and_a_click_select_several_objects_that_move_group_and_go_together(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph", "Another"]));
    add_two_shapes(&rig, cx);
    let oval = chosen(&rig, cx);
    assert!(!oval.can_group, "one object forms no group");
    let other = in_window(
        &rig,
        cx,
        (
            oval.place.left - 160.0 + oval.place.width / 2.0,
            oval.place.top - 40.0 + oval.place.height / 2.0,
        ),
    );
    let control = secondary_modifiers(cx);
    press(cx, other, control);
    let both = chosen(&rig, cx);
    assert_eq!((both.count, both.can_group), (2, true));

    // A drag of one moves both, in one step.
    let from = on_object(&rig, cx, (0.5, 0.5));
    drag(cx, from, (24.0, 30.0));
    let after = chosen(&rig, cx);
    assert_eq!(after.count, 2);
    assert!((after.place.left - both.place.left - 24.0).abs() < 1.0);
    run(&rig, cx, EditorCommand::Undo);

    // A click with Ctrl on a selected one takes it from them.
    let at = in_window(
        &rig,
        cx,
        (
            oval.place.left + oval.place.width / 2.0,
            oval.place.top + oval.place.height / 2.0,
        ),
    );
    press(cx, at, Modifiers::none());
    press(cx, other, control);
    assert_eq!(chosen(&rig, cx).count, 2);
    press(cx, other, control);
    assert_eq!(chosen(&rig, cx).count, 1);
    press(cx, other, control);

    act(&rig, cx, ObjectAction::Group);
    assert_eq!(drawings(&rig, cx), 1);
    let group = chosen(&rig, cx);
    assert_eq!(group.properties.kind, ObjectKind::Group);
    assert!(group.can_ungroup && !group.can_group);
    assert_eq!(last_step(&rig, cx).1, "Group");
    is_sound(&rig, cx);
    act(&rig, cx, ObjectAction::Ungroup);
    assert_eq!(drawings(&rig, cx), 2);
    assert_eq!(chosen(&rig, cx).count, 2, "its parts are selected");
    assert_eq!(last_step(&rig, cx).1, "Ungroup");

    // The keyboard deletes both, and one undo brings both back.
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert_eq!(drawings(&rig, cx), 0);
    run(&rig, cx, EditorCommand::Undo);
    assert_eq!(drawings(&rig, cx), 2);
    is_sound(&rig, cx);
}

#[gpui::test]
fn the_layout_dialog_changes_what_the_person_changed_in_one_step(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph of some length", "Another"]));
    add_picture(&rig, cx);
    let before = chosen(&rig, cx);
    let steps = |rig: &ShellRig, cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |view, _| view.session().undo_list(50).len())
    };
    let made = steps(&rig, cx);
    run(&rig, cx, EditorCommand::OpenObjectLayout);
    assert_eq!(dialog(&rig, cx), Some(UiDialog::ObjectLayout));
    // OK alone changes nothing and makes no step.
    click(cx, "dialog-ok");
    assert_eq!(dialog(&rig, cx), None);
    assert_eq!(steps(&rig, cx), made);

    run(&rig, cx, EditorCommand::OpenObjectLayout);
    click(cx, "layout-lock-anchor");
    click(cx, "layout-overlap");
    fill(cx, "layout-across-offset", "2\"");
    click(cx, "layout-tab-wrapping");
    fill(cx, "layout-distance-left", "0.5\"");
    click(cx, "layout-tab-size");
    // The ratio of an inserted picture is locked: the height follows the width.
    fill(cx, "layout-width", "1\"");
    fill(cx, "layout-rotation", "30");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(dialog(&rig, cx), None, "Enter applies");
    assert!(document_has_focus(&rig, cx));
    assert_eq!(steps(&rig, cx), made + 1, "one step");
    assert_eq!(last_step(&rig, cx).1, "Layout");
    let after = chosen(&rig, cx).properties;
    let inches = |length: f_office::Length| length.points_f64() / 72.0;
    assert!((inches(after.width) - 1.0).abs() < 0.001);
    assert!((inches(after.height) - 0.5).abs() < 0.001, "{after:?}");
    assert_eq!(after.rotation, 30 * 60_000);
    let layout = rig.view.read_with(cx, |view, _| view.object_layout());
    let layout = layout.expect("the layout of the picture");
    let position = layout.position.expect("a position");
    assert!(position.lock_anchor && !position.allow_overlap);
    assert!((inches(layout.distances.left) - 0.5).abs() < 0.001);
    is_sound(&rig, cx);

    // A side of the page in place of a distance puts the picture there.
    run(&rig, cx, EditorCommand::OpenObjectLayout);
    click(cx, "layout-across-side-kind");
    click(cx, "layout-down-side-kind");
    click(cx, "dialog-ok");
    let layout = rig.view.read_with(cx, |view, _| view.object_layout());
    let position = layout
        .and_then(|layout| layout.position)
        .expect("a position");
    assert_eq!(position.across.1, AxisPlace::Align(AcrossAlign::Left));
    assert_eq!(
        position.down,
        (DownFrom::Margin, AxisPlace::Align(DownAlign::Top))
    );

    // Reset gives the picture its own size and no turn.
    run(&rig, cx, EditorCommand::OpenObjectLayout);
    click(cx, "layout-tab-size");
    click(cx, "layout-reset");
    click(cx, "dialog-ok");
    let own = chosen(&rig, cx).properties;
    assert_eq!(
        (own.width, own.height),
        (before.properties.width, before.properties.height)
    );
    assert_eq!(own.rotation, 0);

    // A length that does not read keeps the dialog open with a message, and Escape closes it.
    run(&rig, cx, EditorCommand::OpenObjectLayout);
    click(cx, "layout-tab-size");
    fill(cx, "layout-height", "tall");
    click(cx, "dialog-ok");
    assert!(cx.debug_bounds("dialog-message").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(dialog(&rig, cx), None);
    assert!(document_has_focus(&rig, cx));
}

#[gpui::test]
fn move_object_with_text_leaves_the_object_where_it_is(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph of some length", "Another"]));
    add_picture(&rig, cx);
    let from = on_object(&rig, cx, (0.5, 0.5));
    drag(cx, from, (80.0, 60.0));
    let before = chosen(&rig, cx);
    for with_text in [false, true] {
        run(&rig, cx, EditorCommand::OpenObjectLayout);
        click(cx, "layout-with-text");
        click(cx, "dialog-ok");
        let after = chosen(&rig, cx);
        assert_eq!(after.properties.moves_with_text, with_text);
        assert!(
            (after.place.top - before.place.top).abs() < 1.0,
            "{after:?}"
        );
        assert!((after.place.left - before.place.left).abs() < 1.0);
    }
}

#[gpui::test]
fn an_object_in_line_opens_the_layout_dialog_on_its_wrapping(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph of some length", "Another"]));
    add_picture(&rig, cx);
    act(&rig, cx, ObjectAction::Wrap(ObjectWrap::InLine));
    run(&rig, cx, EditorCommand::OpenObjectLayout);
    assert!(cx.debug_bounds("layout-wrap-Square").is_some());
    assert!(cx.debug_bounds("layout-distance-top").is_none());
    click(cx, "layout-tab-position");
    assert!(cx.debug_bounds("layout-needs-wrapping").is_some());
    click(cx, "layout-tab-wrapping");
    click(cx, "layout-wrap-Square");
    assert!(cx.debug_bounds("layout-distance-top").is_some());
    click(cx, "dialog-ok");
    assert_eq!(chosen(&rig, cx).properties.wrap, ObjectWrap::Square);
}

/// A host that keeps the actions that it gets, for a person of the access `access`.
struct Recorder {
    actions: Rc<RefCell<Vec<HostAction>>>,
    access: Rc<Cell<EditingAccess>>,
}

impl DocHost for Recorder {
    fn capabilities(&self) -> HostCapabilities {
        NullHost::default().capabilities()
    }

    fn document_title(&self) -> &str {
        "Test"
    }

    fn sync_status(&self) -> SyncStatus {
        SyncStatus::Saved
    }

    fn send_action(&mut self, action: HostAction) {
        self.actions.borrow_mut().push(action);
    }

    fn save_docx(&mut self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

impl AppHost for Recorder {
    fn editing_access(&self) -> EditingAccess {
        self.access.get()
    }
}

#[gpui::test]
fn a_picture_takes_each_style_and_a_border_and_saves_its_own_file(cx: &mut TestAppContext) {
    let actions: Rc<RefCell<Vec<HostAction>>> = Rc::default();
    let host = Recorder {
        actions: Rc::clone(&actions),
        access: Rc::default(),
    };
    let (rig, cx) = open_shell_of(
        cx,
        &plain(&["One paragraph of some length", "Another"]),
        host,
    );
    add_picture(&rig, cx);
    let at = on_object(&rig, cx, (0.5, 0.5));
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    click(cx, "mini-picture-styles");
    assert!(cx.debug_bounds("styles-pane").is_some());
    for name in [
        "picture-style-simpleFrameWhite",
        "picture-style-dropShadowRectangle",
        "picture-style-reflectedRoundedRectangle",
        "picture-style-softEdgeRectangle",
        "picture-style-centerShadowRectangle",
        "picture-style-softEdgeOval",
        "picture-style-none",
    ] {
        click(cx, name);
        let step = last_step(&rig, cx).0;
        assert_eq!(step, EditStep::Object(ObjectStep::PictureStyle), "{name}");
        assert!(cx.debug_bounds("styles-pane").is_some(), "the pane stays");
    }
    click(cx, "picture-border-C00000");
    click(cx, "picture-border-width-24");
    let border = chosen(&rig, cx).border.expect("a border");
    assert_eq!(
        (border.color.as_str(), border.width.points_f64()),
        ("C00000", 3.0)
    );
    assert_eq!(last_step(&rig, cx).1, "Picture border");
    is_sound(&rig, cx);
    click(cx, "picture-border-none");
    assert_eq!(chosen(&rig, cx).border, None);

    let view = rig.view.clone();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_page_menu_item(PageMenuItem::SavePicture, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(*actions.borrow(), [HostAction::SavePicture]);
    let saved = rig.view.read_with(cx, |view, _| view.selected_picture());
    let saved = saved.expect("the picture's file");
    assert_eq!(
        (saved.data.as_ref(), saved.extension.as_str()),
        (&png()[..], "png")
    );
}

#[gpui::test]
fn a_caption_goes_below_a_picture_and_above_a_table_with_the_next_number(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph", "Another"]));
    add_picture(&rig, cx);
    act(&rig, cx, ObjectAction::Wrap(ObjectWrap::InLine));
    run(&rig, cx, EditorCommand::OpenInsertCaption);
    assert_eq!(dialog(&rig, cx), Some(UiDialog::InsertCaption));
    cx.simulate_input("A map");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(dialog(&rig, cx), None);
    assert!(document_has_focus(&rig, cx));
    let shown = text(&rig.view, cx);
    assert!(shown.contains("\nFigure 1 A map\nAnother"), "{shown:?}");
    assert_eq!(last_step(&rig, cx).1, "Insert caption");

    let end = text(&rig.view, cx).len();
    place_caret(&rig.view, cx, end);
    run(&rig, cx, EditorCommand::InsertTable { rows: 1, cols: 2 });
    run(&rig, cx, EditorCommand::OpenInsertCaption);
    click(cx, "dialog-ok");
    let shown = text(&rig.view, cx);
    assert!(shown.contains("Table 1"), "{shown:?}");
    is_sound(&rig, cx);
}

#[gpui::test]
fn a_floating_picture_gets_its_caption_in_a_box_below_it(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["One paragraph", "Another"]));
    add_picture(&rig, cx);
    run(&rig, cx, EditorCommand::OpenInsertCaption);
    click(cx, "dialog-cancel");
    assert_eq!(drawings(&rig, cx), 1, "Cancel inserts nothing");
    assert!(document_has_focus(&rig, cx));
    run(&rig, cx, EditorCommand::OpenInsertCaption);
    click(cx, "dialog-ok");
    assert_eq!(drawings(&rig, cx), 2);
    is_sound(&rig, cx);
}

/// The commands of this slice, each of which changes the document.
fn new_commands() -> Vec<EditorCommand> {
    let mut commands: Vec<EditorCommand> = SHAPES.map(EditorCommand::InsertShape).to_vec();
    commands.extend([
        EditorCommand::OpenInsertCaption,
        EditorCommand::OpenObjectLayout,
        picture_style_command(Some(PictureStyle::SoftEdgeOval)),
        EditorCommand::ChangeSelectedObject(ObjectAction::EditWrapPoints),
        EditorCommand::ChangeSelectedObject(ObjectAction::Group),
        EditorCommand::ChangeSelectedObject(ObjectAction::Ungroup),
    ]);
    commands
}

/// The role and state matrix: in each mode of each role and at both sizes, a control is on
/// exactly when the person can use it, the page menu fits the window, and a command that is off
/// changes nothing.
#[gpui::test]
fn viewing_and_commenting_turn_every_new_control_off(cx: &mut TestAppContext) {
    for (access, modes) in [
        (
            EditingAccess::Edit,
            &[
                (EditingMode::Editing, true),
                (EditingMode::Suggesting, true),
                (EditingMode::Viewing, false),
            ][..],
        ),
        (
            EditingAccess::Comment,
            &[
                (EditingMode::Suggesting, false),
                (EditingMode::Viewing, false),
            ][..],
        ),
        (EditingAccess::View, &[(EditingMode::Viewing, false)][..]),
    ] {
        for (width, height) in [(768.0, 600.0), (1280.0, 720.0)] {
            let role: Rc<Cell<EditingAccess>> = Rc::default();
            let host = Recorder {
                actions: Rc::default(),
                access: Rc::clone(&role),
            };
            let mut cx = cx.clone();
            let docx = plain(&["One paragraph of some length", "Another"]);
            let (rig, cx) = open_shell_of(&mut cx, &docx, host);
            add_picture(&rig, cx);
            cx.simulate_resize(size(px(width), px(height)));
            role.set(access);
            rig.hosted.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            for (mode, on) in modes {
                run(&rig, cx, EditorCommand::SetEditingMode(*mode));
                check_cell(&rig, cx, (access, *mode, *on), (width, height));
            }
        }
    }
}

fn check_cell(
    rig: &ShellRig<Recorder>,
    cx: &mut VisualTestContext,
    (access, mode, on): (EditingAccess, EditingMode, bool),
    window: (f32, f32),
) {
    let cell = format!("{access:?} {mode:?} {window:?}");
    let state = rig
        .hosted
        .read_with(cx, |hosted, cx| hosted.chrome_state(cx));
    assert!(
        state.controls.object.is_some(),
        "{cell}: the picture stays selected"
    );
    for command in new_commands() {
        let shown =
            f_office_editor::chrome::command_enabled(&Command::Editor(command.clone()), &state);
        let groups = matches!(
            command,
            EditorCommand::ChangeSelectedObject(ObjectAction::Group | ObjectAction::Ungroup)
        );
        assert_eq!(shown, on && !groups, "{cell}: {command:?}");
    }
    let save = Command::Host(HostAction::SavePicture);
    assert!(
        f_office_editor::chrome::command_enabled(&save, &state),
        "{cell}: a reader saves it"
    );
    let menu: Vec<(PageMenuItem, bool)> = rig.view.read_with(cx, |view, _| {
        view.page_menu().into_iter().flatten().collect()
    });
    for (item, shown) in menu {
        let expected = match item {
            PageMenuItem::PictureStyleMenu
            | PageMenuItem::InsertCaption
            | PageMenuItem::MoreLayoutOptions => on,
            PageMenuItem::GroupMenu => false,
            PageMenuItem::SavePicture => true,
            _ => continue,
        };
        assert_eq!(shown, expected, "{cell}: {item:?}");
    }
    if on {
        // The dialog lies whole in the window, and Escape leaves everything as it was.
        for (command, id) in [
            (EditorCommand::OpenObjectLayout, UiDialog::ObjectLayout),
            (EditorCommand::OpenInsertCaption, UiDialog::InsertCaption),
        ] {
            run(rig, cx, command);
            assert_eq!(dialog(rig, cx), Some(id), "{cell}");
            let bounds = cx.debug_bounds("dialog").expect("the dialog shows");
            assert!(bounds.origin.y >= px(0.0), "{cell}: {bounds:?}");
            assert!(bounds.right() <= px(window.0), "{cell}: {bounds:?}");
            assert!(bounds.bottom() <= px(window.1), "{cell}: {bounds:?}");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(document_has_focus(rig, cx), "{cell}");
        }
        return;
    }
    let bytes = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |view, _| view.doc().source().version())
    };
    let before = bytes(cx);
    for command in new_commands() {
        rig.view.update(cx, |view, cx| {
            let _ = view.dispatch(command.clone(), cx);
            if view.session().view_state().active_dialog.is_some() {
                let _ = view.dispatch(EditorCommand::CloseDialog, cx);
            }
        });
        assert_eq!(bytes(cx), before, "{cell}: {command:?}");
    }
    assert!(!chosen(rig, cx).outlining, "{cell}");
}
