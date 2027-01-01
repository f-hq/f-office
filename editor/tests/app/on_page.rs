//! The scenes of the controls and the drags on the pages: the mini toolbar, the page menus with
//! their search field, the paste options, Word's Font and Paragraph dialogs, the drag of selected
//! text, and the selected picture with its handles, its layout options, its crop mode, its menu,
//! and its line after a tracked deletion.

use std::io::Cursor;

use f_office_editor::contract::{
    EditingMode, EditorCommand, ObjectAction, ObjectWrap, TriState, UiDialog,
};
use gpui::{
    AppContext as _, HeadlessAppContext, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Point, point, px,
};

use super::{AppState, OpenApp, ThemeMode, offset, run, select, settle, state, suggest};

/// A scene of the pages at 1280 pixels.
pub(super) const fn scene(
    name: &'static str,
    shows: &'static str,
    act: fn(&mut HeadlessAppContext, &OpenApp) -> String,
) -> AppState {
    AppState {
        name,
        shows,
        width: 1280.0,
        theme: ThemeMode::Light,
        embedded: false,
        act,
    }
}

/// The scenes, in the order of the sheet.
pub(super) fn states() -> Vec<AppState> {
    vec![
        scene(
            "mini-toolbar",
            "The mini toolbar over words that the pointer selected",
            |cx, app| {
                drag_over_goals(cx, app);
                assert!(state(cx, app).controls.mini.is_some());
                "the toolbar shows after the release".to_owned()
            },
        ),
        AppState {
            theme: ThemeMode::Dark,
            ..scene(
                "mini-toolbar-dark",
                "The mini toolbar in the dark theme",
                |cx, app| {
                    drag_over_goals(cx, app);
                    assert!(state(cx, app).controls.mini.is_some());
                    "the toolbar takes the theme's colors".to_owned()
                },
            )
        },
        scene(
            "menu-selected-text",
            "A right click on selected words: the menu, and the mini toolbar over it",
            |cx, app| {
                drag_over_goals(cx, app);
                let at = text_point(cx, app, offset(1, "goals") + 2);
                select(cx, app, offset(1, "goals"), offset(1, "of the next"));
                press(cx, app, at, MouseButton::Right);
                assert!(state(cx, app).controls.mini.is_some());
                "the menu is open".to_owned()
            },
        ),
        scene(
            "menu-tracked-change",
            "A right click on a suggested insertion: Accept insertion, Reject insertion",
            |cx, app| {
                suggest(cx, app);
                let range = state(cx, app).review.changes[0].range;
                let place = cx.read_entity(&app.view, |view, _| {
                    view.doc()
                        .text_place_of(range.start)
                        .and_then(|place| view.viewport().caret_box_at(place))
                });
                let caret = place.expect("the change shows on the page");
                let at = in_window(cx, app, (caret.left + 6.0, caret.top + caret.height / 2.0));
                press(cx, app, at, MouseButton::Right);
                "the menu names the kind of the change".to_owned()
            },
        ),
        scene(
            "text-drag",
            "Selected words on their way to another place, with the caret of the drop",
            |cx, app| {
                select(cx, app, offset(1, "goals"), offset(1, "of the next"));
                let from = text_point(cx, app, offset(1, "goals") + 2);
                select(cx, app, offset(1, "goals"), offset(1, "of the next"));
                let to = text_point(cx, app, offset(3, "page"));
                select(cx, app, offset(1, "goals"), offset(1, "of the next"));
                start_drag(cx, app, from, to);
                "the text stays until the release".to_owned()
            },
        ),
        scene(
            "paste-options",
            "The paste options, open below pasted words",
            |cx, app| {
                select(cx, app, 0, "Quarterly".len());
                run(cx, app, EditorCommand::Copy);
                let end = offset(3, "Measure") + "Measure every page against Word".len();
                select(cx, app, end, end);
                let fragment = cx
                    .read_entity(&app.view, |view, _| {
                        let source = view.doc().source();
                        let first = source.paragraphs()[0];
                        source.copy(first_bytes(first, "Quarterly".len()))
                    })
                    .expect("the words copy");
                run(cx, app, EditorCommand::Paste(fragment));
                run(cx, app, EditorCommand::TogglePasteOptions);
                let paste = state(cx, app).controls.paste;
                assert!(paste.expect("the paste options show").open);
                "the source's formatting is on".to_owned()
            },
        ),
        scene(
            "picture-selected",
            "A selected picture in line: its handles, its turn handle and its layout options",
            |cx, app| {
                choose_picture(cx, app);
                click_layout_options(cx, app);
                "the layout options are open".to_owned()
            },
        ),
        scene(
            "picture-square-turned",
            "A picture with the text around it, turned by 30 degrees",
            |cx, app| {
                choose_picture(cx, app);
                change(cx, app, ObjectAction::Wrap(ObjectWrap::Square));
                let turn = 1_800_000;
                let object = state(cx, app).controls.object.expect("the picture").1;
                assert_eq!(object.properties.wrap, ObjectWrap::Square);
                turn_picture(cx, app, turn);
                let object = state(cx, app).controls.object.expect("the picture").1;
                assert!((object.properties.rotation - turn).abs() < 120_000);
                "the handles turn with it".to_owned()
            },
        ),
        scene(
            "picture-crop",
            "The crop mode: the cut parts in shade and the black handles",
            |cx, app| {
                choose_picture(cx, app);
                change(cx, app, ObjectAction::Crop);
                let from = picture_point(cx, app, (1.0, 0.5));
                let to = picture_point(cx, app, (0.7, 0.5));
                drag(cx, app, from, to);
                let object = state(cx, app).controls.object.expect("the picture").1;
                assert!(object.cropping);
                "the crop waits for Enter".to_owned()
            },
        ),
        scene(
            "picture-cropped-turned",
            "A cropped picture that is turned by 30 degrees",
            |cx, app| {
                choose_picture(cx, app);
                change(cx, app, ObjectAction::Wrap(ObjectWrap::Square));
                change(cx, app, ObjectAction::Crop);
                let from = picture_point(cx, app, (1.0, 0.5));
                let to = picture_point(cx, app, (0.7, 0.5));
                drag(cx, app, from, to);
                // The second choice of Crop keeps the crop.
                change(cx, app, ObjectAction::Crop);
                turn_picture(cx, app, 1_800_000);
                let object = state(cx, app).controls.object.expect("the picture").1;
                assert!(!object.cropping);
                assert!(object.properties.crop.right > 0, "the crop stays");
                assert!(object.properties.rotation > 0, "and the turn");
                "the part inside the crop turns".to_owned()
            },
        ),
        scene(
            "picture-menu",
            "A right click on a picture in line: its menu and its mini toolbar",
            |cx, app| {
                choose_picture(cx, app);
                let at = picture_point(cx, app, (0.3, 0.4));
                press(cx, app, at, MouseButton::Right);
                assert!(state(cx, app).controls.mini.is_some());
                "a picture in line has no order".to_owned()
            },
        ),
        scene(
            "picture-alt-text",
            "The dialog of a picture's alt text",
            |cx, app| {
                choose_picture(cx, app);
                run(cx, app, EditorCommand::OpenAltText);
                let dialog = state(cx, app).view.active_dialog;
                assert_eq!(dialog, Some(UiDialog::AltText));
                "the dialog is open".to_owned()
            },
        ),
        scene(
            "picture-deleted",
            "A picture deleted while suggesting: it stays, with a line through its middle",
            |cx, app| {
                choose_picture(cx, app);
                run(
                    cx,
                    app,
                    EditorCommand::SetEditingMode(EditingMode::Suggesting),
                );
                run(cx, app, EditorCommand::DeleteSelection);
                let changes = state(cx, app).review.changes.len();
                assert_eq!(changes, 1, "one tracked deletion");
                "the change is in the review".to_owned()
            },
        ),
    ]
}

/// The range of the first `length` bytes of the paragraph `paragraph`.
fn first_bytes(paragraph: f_office_editor::contract::NodeKey, length: usize) -> super::EditRange {
    super::EditRange::new(
        super::EditPosition::new(paragraph, 0, super::Affinity::After),
        super::EditPosition::new(paragraph, length, super::Affinity::Before),
    )
}

pub(super) fn dispatch(cx: &mut HeadlessAppContext, app: &OpenApp, event: PlatformInput) {
    cx.update_window(app.handle, |_, window, cx| {
        window.dispatch_event(event, cx);
    })
    .expect("the window takes the event");
    settle(cx, app.handle);
}

fn down(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    position: Point<gpui::Pixels>,
    (button, modifiers): (MouseButton, Modifiers),
) {
    let event = MouseDownEvent {
        button,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    dispatch(cx, app, PlatformInput::MouseDown(event));
}

fn up(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    position: Point<gpui::Pixels>,
    (button, modifiers): (MouseButton, Modifiers),
) {
    let event = MouseUpEvent {
        button,
        position,
        modifiers,
        click_count: 1,
    };
    dispatch(cx, app, PlatformInput::MouseUp(event));
}

/// A press and a release of `button` at `at`.
pub(super) fn press(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    at: Point<gpui::Pixels>,
    button: MouseButton,
) {
    down(cx, app, at, (button, Modifiers::none()));
    up(cx, app, at, (button, Modifiers::none()));
}

/// Presses `name`, a key of GPUI's notation.
pub(super) fn key(cx: &mut HeadlessAppContext, app: &OpenApp, name: &'static str) {
    let keystroke = Keystroke::parse(name).expect("a key");
    cx.update_window(app.handle, |_, window, cx| {
        window.dispatch_keystroke(keystroke, cx);
    })
    .expect("the window takes the key");
    settle(cx, app.handle);
}

/// A right click at the caret in "goals", with nothing selected: the page menu opens, with the
/// keyboard in its search field.
fn open_menu_at_goals(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let at = text_point(cx, app, offset(1, "goals") + 2);
    press(cx, app, at, MouseButton::Right);
    let open = cx.read_entity(&app.view, |view, _| view.page_menu_open());
    assert!(open, "the page menu is open");
}

/// The words in the search field of the open page menu.
fn menu_search_words(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    cx.read_entity(&app.view, |view, cx| view.page_menu_search_words(cx))
        .expect("the page menu has its search field")
        .to_string()
}

/// A scene of the pages at 1280 pixels in the dark theme.
const fn dark_scene(
    name: &'static str,
    shows: &'static str,
    act: fn(&mut HeadlessAppContext, &OpenApp) -> String,
) -> AppState {
    AppState {
        theme: ThemeMode::Dark,
        ..scene(name, shows, act)
    }
}

/// Opens Word's Font dialog for "goals of the next".
fn open_font_at_goals(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    select(cx, app, offset(1, "goals"), offset(1, "of the next"));
    run(cx, app, EditorCommand::OpenFont);
    let dialog = state(cx, app).view.active_dialog;
    assert_eq!(dialog, Some(UiDialog::Font));
    "the dialog starts from the selection's formats".to_owned()
}

/// Opens Word's Paragraph dialog for the paragraph of "goals".
fn open_paragraph_at_goals(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let at = offset(1, "goals");
    select(cx, app, at, at);
    run(cx, app, EditorCommand::OpenParagraph);
    let dialog = state(cx, app).view.active_dialog;
    assert_eq!(dialog, Some(UiDialog::Paragraph));
    "the dialog starts from the paragraph's formats".to_owned()
}

/// The scenes of the page menu's search field and of Word's Font and Paragraph dialogs, with the
/// states after them.
pub(super) fn menu_and_dialog_states() -> Vec<AppState> {
    vec![
        dark_scene(
            "menu-dark",
            "The page menu in the dark theme, with its search field and the row of paste icons",
            |cx, app| {
                open_menu_at_goals(cx, app);
                assert_eq!(menu_search_words(cx, app), "");
                "the search field is empty".to_owned()
            },
        ),
        scene(
            "menu-search",
            "The page menu searched for \"para\": only Paragraph… is left",
            |cx, app| {
                open_menu_at_goals(cx, app);
                super::type_text(cx, app.handle, "para");
                assert_eq!(menu_search_words(cx, app), "para");
                "the search field has the keyboard".to_owned()
            },
        ),
        dark_scene(
            "menu-search-dark",
            "The searched page menu in the dark theme",
            |cx, app| {
                open_menu_at_goals(cx, app);
                super::type_text(cx, app.handle, "para");
                "the menu takes the theme's colors".to_owned()
            },
        ),
        scene(
            "menu-search-empty",
            "The page menu searched for words that no item has: its line that nothing matches",
            |cx, app| {
                open_menu_at_goals(cx, app);
                super::type_text(cx, app.handle, "zzz");
                let open = cx.read_entity(&app.view, |view, _| view.page_menu_open());
                assert!(open, "the menu stays open");
                "no item matches".to_owned()
            },
        ),
        scene(
            "menu-search-enter",
            "Enter in the searched page menu: the Paragraph dialog that its item opens",
            |cx, app| {
                open_menu_at_goals(cx, app);
                super::type_text(cx, app.handle, "para");
                key(cx, app, "enter");
                let open = cx.read_entity(&app.view, |view, _| view.page_menu_open());
                assert!(!open, "the menu is closed");
                let dialog = state(cx, app).view.active_dialog;
                assert_eq!(dialog, Some(UiDialog::Paragraph));
                "the item runs".to_owned()
            },
        ),
        scene(
            "font-dialog",
            "Word's Font dialog for selected words",
            open_font_at_goals,
        ),
        dark_scene(
            "font-dialog-dark",
            "The Font dialog in the dark theme",
            open_font_at_goals,
        ),
        scene(
            "font-dialog-closed",
            "After Escape in the Font dialog: the selection again, with no change",
            |cx, app| {
                open_font_at_goals(cx, app);
                key(cx, app, "escape");
                let after = state(cx, app);
                assert_eq!(after.view.active_dialog, None);
                assert_eq!(after.format.small_caps, TriState::Off, "nothing changed");
                "the selection stays".to_owned()
            },
        ),
        scene(
            "paragraph-dialog",
            "Word's Paragraph dialog for the paragraph at the caret",
            open_paragraph_at_goals,
        ),
        dark_scene(
            "paragraph-dialog-dark",
            "The Paragraph dialog in the dark theme",
            open_paragraph_at_goals,
        ),
        scene(
            "paragraph-dialog-applied",
            "After a left indent of 1\" and Enter in the Paragraph dialog: the paragraph moves right",
            |cx, app| {
                open_paragraph_at_goals(cx, app);
                super::type_text(cx, app.handle, "1");
                key(cx, app, "enter");
                let after = state(cx, app);
                assert_eq!(after.view.active_dialog, None);
                assert_eq!(after.format.indent_start_twips, Some(1440));
                "the indent is 1 inch".to_owned()
            },
        ),
    ]
}

/// A press at `from` and the way to `to`, without the release.
fn start_drag(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    from: Point<gpui::Pixels>,
    to: Point<gpui::Pixels>,
) {
    start_drag_with(cx, app, (from, to), Modifiers::none());
}

/// [`start_drag`] with `modifiers` held.
fn start_drag_with(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    (from, to): (Point<gpui::Pixels>, Point<gpui::Pixels>),
    modifiers: Modifiers,
) {
    down(cx, app, from, (MouseButton::Left, modifiers));
    for part in [0.3, 0.7, 1.0] {
        let position = point(
            from.x + (to.x - from.x) * part,
            from.y + (to.y - from.y) * part,
        );
        let event = MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers,
        };
        dispatch(cx, app, PlatformInput::MouseMove(event));
    }
}

pub(super) fn drag(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    from: Point<gpui::Pixels>,
    to: Point<gpui::Pixels>,
) {
    drag_with(cx, app, (from, to), Modifiers::none());
}

/// A drag of the main button between two points with `modifiers` held.
pub(super) fn drag_with(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    ends: (Point<gpui::Pixels>, Point<gpui::Pixels>),
    modifiers: Modifiers,
) {
    start_drag_with(cx, app, ends, modifiers);
    up(cx, app, ends.1, (MouseButton::Left, modifiers));
}

/// The point of the window at the place `at` of the pages' view.
pub(super) fn in_window(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    at: (f64, f64),
) -> Point<gpui::Pixels> {
    let origin = cx.read_entity(&app.view, |view, _| view.canvas_bounds().origin);
    point(origin.x + px(at.0 as f32), origin.y + px(at.1 as f32))
}

/// The point just right of the caret at `at` of the body's text. It moves the caret there.
pub(super) fn text_point(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    at: usize,
) -> Point<gpui::Pixels> {
    select(cx, app, at, at);
    let caret = cx
        .read_entity(&app.view, |view, _| view.viewport().caret_box())
        .expect("the caret is on a page");
    in_window(cx, app, (caret.left + 0.5, caret.top + caret.height / 2.0))
}

fn drag_over_goals(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let from = text_point(cx, app, offset(1, "goals"));
    let to = text_point(cx, app, offset(1, "of the next"));
    drag(cx, app, from, to);
}

pub(super) fn change(cx: &mut HeadlessAppContext, app: &OpenApp, action: ObjectAction) {
    run(cx, app, EditorCommand::ChangeSelectedObject(action));
}

/// The point `(across, down)` of the way over the box of the selected picture.
pub(super) fn picture_point(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    (across, down): (f32, f32),
) -> Point<gpui::Pixels> {
    let (bounds, _) = state(cx, app).controls.object.expect("a selected picture");
    point(
        bounds.origin.x + bounds.size.width * across,
        bounds.origin.y + bounds.size.height * down,
    )
}

/// Turns the selected picture by `turn` 60,000ths of a degree with its turn handle.
fn turn_picture(cx: &mut HeadlessAppContext, app: &OpenApp, turn: i64) {
    let middle = picture_point(cx, app, (0.5, 0.5));
    let top = picture_point(cx, app, (0.5, 0.0));
    let from = point(top.x, top.y - px(30.0));
    let radius = f32::from(middle.y - from.y);
    let angle = (turn as f32 / 60_000.0).to_radians();
    let to = point(
        middle.x + px(radius * angle.sin()),
        middle.y - px(radius * angle.cos()),
    );
    drag(cx, app, from, to);
}

fn click_layout_options(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let corner = picture_point(cx, app, (1.0, 0.0));
    let at = point(corner.x + px(12.0 + 14.0), corner.y + px(14.0));
    press(cx, app, at, MouseButton::Left);
}

/// Inserts a picture after the second paragraph's text, and selects it with a click.
pub(super) fn choose_picture(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let at = offset(1, "This plan");
    select(cx, app, at, at);
    let filename = Some("chart.png".to_owned());
    let bytes = chart();
    run(cx, app, EditorCommand::InsertImage { bytes, filename });
    let start = text_point(cx, app, at);
    let caret = cx
        .read_entity(&app.view, |view, _| view.viewport().caret_box())
        .expect("the caret is on a page");
    // The picture stands on the baseline, over the caret's lower half.
    let on = point(
        start.x + px(40.0),
        start.y + px(caret.height as f32 / 2.0 - 20.0),
    );
    press(cx, app, on, MouseButton::Left);
    assert!(
        state(cx, app).controls.object.is_some(),
        "the click selects the picture"
    );
}

/// A picture of a chart of four bars, 300 by 180 pixels.
fn chart() -> Vec<u8> {
    let bars = [(40, 60), (100, 120), (160, 90), (220, 150)];
    let picture = image::RgbImage::from_fn(300, 180, |x, y| {
        let bar = bars
            .iter()
            .any(|&(left, height)| (left..left + 40).contains(&x) && y >= 170 - height && y < 170);
        if bar {
            image::Rgb([0x3A, 0x6E, 0xB5])
        } else {
            image::Rgb([0xE8, 0xEE, 0xF6])
        }
    });
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the test encodes its picture");
    bytes
}
