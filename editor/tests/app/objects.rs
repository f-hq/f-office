//! The scenes of shapes, wrap points, groups, the Layout dialog, picture styles and captions, in
//! the light and the dark theme.

use f_office_editor::chrome::command_table::TopMenu;
use f_office_editor::contract::{
    EditorCommand, ObjectAction, ObjectChange, ObjectWrap, PictureBorder, PictureStyle, ShapeKind,
    UiDialog,
};
use gpui::{AppContext as _, HeadlessAppContext, Modifiers, MouseButton, point, px};

use super::on_page::{
    change, choose_picture, drag, drag_with, in_window, picture_point, press, scene,
};
use super::{AppState, OpenApp, ThemeMode, click, offset, run, select, settle, state};

/// Where the toolbar of 1440 pixels has its button of shapes.
const SHAPES_AT: (f32, f32) = (986.0, 78.0);

/// The tabs of the Layout dialog, from the middle of the window.
const WRAPPING_TAB: f32 = -95.0;
const SIZE_TAB: f32 = -18.0;
const TABS: f32 = -144.0;

/// `scene` in the light theme, and again under `dark` in the dark one.
fn both(dark: &'static str, scene: AppState) -> [AppState; 2] {
    let again = AppState {
        name: dark,
        theme: ThemeMode::Dark,
        ..scene
    };
    [scene, again]
}

pub(super) fn states() -> Vec<AppState> {
    [
        both(
            "wrap-points-dark",
            scene(
                "wrap-points",
                "Edit wrap points: a thin red outline with a black square at each corner",
                edit_outline,
            ),
        ),
        both(
            "insert-shape-list-dark",
            AppState {
                width: 1440.0,
                ..scene(
                    "insert-shape-list",
                    "The toolbar's list of shapes with the text box",
                    |cx, app| {
                        open_shapes(cx, app);
                        "six items, each with its icon".to_owned()
                    },
                )
            },
        ),
        both(
            "insert-menu-shapes-dark",
            scene(
                "insert-menu-shapes",
                "Insert > Shapes: the same six items as on the toolbar",
                |cx, app| {
                    open_insert_menu(cx, app);
                    for _ in 0..2 {
                        press_key(cx, app, "down");
                    }
                    press_key(cx, app, "down");
                    press_key(cx, app, "right");
                    "the submenu is open".to_owned()
                },
            ),
        ),
        both(
            "text-box-new-dark",
            scene(
                "text-box-new",
                "A new text box with the caret in it, and words typed there",
                |cx, app| {
                    select(cx, app, offset(1, "This plan"), offset(1, "This plan"));
                    run(cx, app, EditorCommand::InsertShape(ShapeKind::TextBox));
                    super::type_text(cx, app.handle, "side note");
                    settle(cx, app.handle);
                    "the words stand in the box".to_owned()
                },
            ),
        ),
        both(
            "objects-selected-dark",
            scene(
                "objects-selected",
                "Three selected objects: a frame around each and no handles",
                |cx, app| {
                    choose_three(cx, app);
                    let object = state(cx, app).controls.object.expect("a shape").1;
                    assert!(object.count == 3 && object.can_group);
                    "Group can run".to_owned()
                },
            ),
        ),
        both(
            "objects-grouped-dark",
            scene(
                "objects-grouped",
                "The three objects as one group, with its handles and its menu",
                |cx, app| {
                    choose_three(cx, app);
                    change(cx, app, ObjectAction::Group);
                    let at = picture_point(cx, app, (0.15, 0.3));
                    press(cx, app, at, MouseButton::Right);
                    let object = state(cx, app).controls.object.expect("the group").1;
                    assert!(object.can_ungroup);
                    "Ungroup can run".to_owned()
                },
            ),
        ),
        both(
            "layout-position-dark",
            scene(
                "layout-position",
                "The Layout dialog: the Position tab",
                |cx, app| {
                    open_layout(cx, app, None);
                    "lists, lengths and four choices".to_owned()
                },
            ),
        ),
        both(
            "layout-wrapping-dark",
            scene(
                "layout-wrapping",
                "The Layout dialog: the Text wrapping tab",
                |cx, app| {
                    open_layout(cx, app, Some(WRAPPING_TAB));
                    "the wraps, the sides and the distances".to_owned()
                },
            ),
        ),
        both(
            "layout-size-dark",
            scene(
                "layout-size",
                "The Layout dialog: the Size tab",
                |cx, app| {
                    open_layout(cx, app, Some(SIZE_TAB));
                    "the size, the turn, the lock and the picture's own size".to_owned()
                },
            ),
        ),
        both(
            "picture-styles-dark",
            scene(
                "picture-styles",
                "The picture styles and the border, open beside a picture with a soft shadow",
                |cx, app| {
                    choose_picture(cx, app);
                    change(cx, app, ObjectAction::Wrap(ObjectWrap::Square));
                    let style = ObjectChange::PictureStyle(Some(PictureStyle::DropShadowRectangle));
                    change(cx, app, ObjectAction::Change(vec![style]));
                    open_styles(cx, app);
                    "seven looks, ten colors and nine widths".to_owned()
                },
            ),
        ),
        both(
            "picture-border-dark",
            scene(
                "picture-border",
                "A picture with a red border of three points, whose color and width are marked",
                |cx, app| {
                    choose_picture(cx, app);
                    let width = f_office::Length::from_points(3).expect("three points");
                    let border = PictureBorder::new("C00000".to_owned(), width);
                    let border = ObjectChange::PictureBorder(Some(border));
                    change(cx, app, ObjectAction::Change(vec![border]));
                    open_styles(cx, app);
                    "the border shows on the page".to_owned()
                },
            ),
        ),
        both(
            "insert-caption-dark",
            scene(
                "insert-caption",
                "The Insert caption dialog of a picture",
                |cx, app| {
                    choose_picture(cx, app);
                    run(cx, app, EditorCommand::OpenInsertCaption);
                    super::type_text(cx, app.handle, "sales");
                    let dialog = state(cx, app).view.active_dialog;
                    assert_eq!(dialog, Some(UiDialog::InsertCaption));
                    settle(cx, app.handle);
                    "below the picture".to_owned()
                },
            ),
        ),
        both(
            "caption-inserted-dark",
            scene(
                "caption-inserted",
                "The caption below its picture, numbered by its field",
                |cx, app| {
                    choose_picture(cx, app);
                    let caption = EditorCommand::InsertCaption {
                        label: "Figure".to_owned(),
                        text: "sales by quarter".to_owned(),
                        above: false,
                        place: None,
                    };
                    run(cx, app, caption);
                    "the caption has its own style".to_owned()
                },
            ),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn open_insert_menu(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let shell = &app.shell;
    cx.update_window(app.handle, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.open_menu(TopMenu::Insert, window, cx));
    })
    .expect("the window opens the menu");
    settle(cx, app.handle);
}

fn press_key(cx: &mut HeadlessAppContext, app: &OpenApp, key: &'static str) {
    let key = gpui::Keystroke::parse(key).expect("the test names a key");
    cx.update_window(app.handle, |_, window, cx| {
        window.dispatch_keystroke(key, cx);
    })
    .expect("the window takes the key");
    settle(cx, app.handle);
}

/// A click at the point (`across`, `down`) of the window, as far from its middle.
fn click_from_middle(cx: &mut HeadlessAppContext, app: &OpenApp, (across, down): (f32, f32)) {
    let middle = cx
        .update_window(app.handle, |_, window, _| window.viewport_size().center())
        .expect("the window is open");
    let (left, top) = (f32::from(middle.x) + across, f32::from(middle.y) + down);
    click(cx, app.handle, left, top);
    settle(cx, app.handle);
}

fn open_shapes(cx: &mut HeadlessAppContext, app: &OpenApp) {
    click(cx, app.handle, SHAPES_AT.0, SHAPES_AT.1);
    settle(cx, app.handle);
}

/// A picture with the text along its outline, one corner of which a drag pulled out.
fn edit_outline(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    choose_picture(cx, app);
    change(cx, app, ObjectAction::Wrap(ObjectWrap::Tight));
    change(cx, app, ObjectAction::EditWrapPoints);
    let corners = |cx: &mut HeadlessAppContext| {
        cx.read_entity(&app.view, |view, _| view.outline_on_page())
            .expect("the outline shows")
    };
    let shown = corners(cx);
    // The right side, which the third and the last corner end.
    let middle = (
        f64::midpoint(shown[2].0, shown[3].0),
        f64::midpoint(shown[2].1, shown[3].1),
    );
    let from = in_window(cx, app, middle);
    drag(cx, app, from, point(from.x + px(60.0), from.y));
    let now = corners(cx);
    assert_eq!(now.len(), shown.len() + 1, "the drag made a corner");
    "the text follows the new corner".to_owned()
}

/// A rectangle, an oval and an arrow beside each other, all selected.
fn choose_three(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let at = offset(1, "This plan");
    let mut middles = Vec::new();
    for (index, kind) in [ShapeKind::Rectangle, ShapeKind::Oval, ShapeKind::Arrow]
        .into_iter()
        .enumerate()
    {
        select(cx, app, at, at);
        run(cx, app, EditorCommand::InsertShape(kind));
        let from = picture_point(cx, app, (0.5, 0.5));
        let to = point(from.x + px(150.0 * index as f32 + 60.0), from.y + px(90.0));
        drag(cx, app, from, to);
        middles.push(to);
    }
    let control = if cfg!(target_os = "macos") {
        Modifiers::command()
    } else {
        Modifiers::control()
    };
    for middle in middles.iter().take(2) {
        drag_with(cx, app, (*middle, *middle), control);
    }
}

fn open_layout(cx: &mut HeadlessAppContext, app: &OpenApp, tab: Option<f32>) {
    choose_picture(cx, app);
    change(cx, app, ObjectAction::Wrap(ObjectWrap::Square));
    run(cx, app, EditorCommand::OpenObjectLayout);
    if let Some(tab) = tab {
        click_from_middle(cx, app, (tab, TABS));
    }
    let dialog = state(cx, app).view.active_dialog;
    assert_eq!(dialog, Some(UiDialog::ObjectLayout));
}

fn open_styles(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let at = picture_point(cx, app, (0.3, 0.4));
    press(cx, app, at, MouseButton::Right);
    // The picture's toolbar lies over the point of the press, with the styles first.
    click(
        cx,
        app.handle,
        f32::from(at.x) + 40.0,
        f32::from(at.y) - 26.0,
    );
    settle(cx, app.handle);
}
