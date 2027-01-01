//! The controls that the chrome shows on the pages, as Word does: the mini toolbar over a
//! selection that the pointer made and over the page menu, the Layout Options beside the
//! selected picture, the Paste Options below a paste, and the card of the tracked change that a
//! click chose.

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    anchored, deferred, div, point, px,
};
use gpui_component::{
    Disableable as _, Selectable as _,
    button::{Button, ButtonVariants as _},
};

use f_office::Length;

use super::command::{
    BORDER_WIDTHS, Command, Rgb, border_width_label, picture_style_command, picture_style_face,
    picture_styles,
};
use super::icons::Icon;
use super::palette::STANDARD_COLORS;
use super::toolbar::Control;
use super::{ChromeState, EditorShell, heading, icon_button, surface, tagged};
use crate::contract::{
    EditorCommand, ObjectAction, ObjectChange, ObjectKind, ObjectWrap, PasteFormat, PictureBorder,
    PictureStyle,
};
use crate::i18n::{MessageKey, t};
use crate::objects::ObjectOnPage;
use crate::on_page::{MiniToolbarPlace, PasteOptionsPlace};
use crate::theme::{ChromeTheme, size};

/// The space between the mini toolbar and what it lies over, in CSS pixels.
const MINI_GAP: f32 = 8.0;

/// The height of the mini toolbar of text, in CSS pixels.
const MINI_HEIGHT: f32 = 76.0;

/// The space between the line of a tracked change and its card, in CSS pixels.
const CARD_GAP: f32 = 6.0;

/// The space between the selected object and the Layout Options button, in CSS pixels, as in
/// Word.
const LAYOUT_GAP: f32 = 12.0;

/// The side of the Layout Options button, in CSS pixels.
const LAYOUT_SIDE: f32 = 28.0;

/// The side of a wrap's button in the Layout Options, in CSS pixels.
const WRAP_SIDE: f32 = 40.0;

/// The width and the height of a tile of the picture styles, in CSS pixels.
const STYLE_TILE: (f32, f32) = (52.0, 40.0);

/// The color and the width of a border that the person gives by the other of the two: black, and
/// three quarters of a point, the width of a line that the markup gives none.
const FIRST_BORDER_COLOR: &str = "000000";
const FIRST_BORDER_WIDTH: Length = Length::from_units(Length::UNITS_PER_POINT * 3 / 4);

/// The controls of the mini toolbar of text, in its two rows.
const MINI_ROWS: [&[Control]; 2] = [
    &[
        Control::Font,
        Control::SizeBox,
        Control::Grow,
        Control::Shrink,
        Control::PaintFormat,
    ],
    &[
        Control::Bold,
        Control::Italic,
        Control::Underline,
        Control::Highlight,
        Control::TextColor,
        Control::BulletedList,
        Control::NumberedList,
    ],
];

/// The wraps that Word lists under With Text Wrapping, in its order.
const TEXT_WRAPS: [ObjectWrap; 6] = [
    ObjectWrap::Square,
    ObjectWrap::Tight,
    ObjectWrap::Through,
    ObjectWrap::TopAndBottom,
    ObjectWrap::Behind,
    ObjectWrap::InFront,
];

/// The name and the icon of a wrap.
pub(crate) const fn wrap_face(wrap: ObjectWrap) -> (MessageKey, Icon) {
    match wrap {
        ObjectWrap::Square => (MessageKey::EditorObjectWrapSquare, Icon::WrapSquare),
        ObjectWrap::Tight => (MessageKey::EditorObjectWrapTight, Icon::WrapTight),
        ObjectWrap::Through => (MessageKey::EditorObjectWrapThrough, Icon::WrapThrough),
        ObjectWrap::TopAndBottom => (
            MessageKey::EditorObjectWrapTopAndBottom,
            Icon::WrapTopAndBottom,
        ),
        ObjectWrap::Behind => (MessageKey::EditorObjectWrapBehind, Icon::WrapBehind),
        ObjectWrap::InFront => (MessageKey::EditorObjectWrapInFront, Icon::WrapInFront),
        // The session's list of the wraps has no other one.
        _ => (MessageKey::EditorObjectWrapInLine, Icon::WrapInLine),
    }
}

/// What the chrome keeps of the controls on the pages.
#[derive(Default)]
pub(super) struct OnPageState {
    /// Whether the Layout Options are open.
    layout_open: bool,
    /// Whether the picture styles are open, in the place of the Layout Options.
    styles_open: bool,
}

/// `part` in the window with its corner `anchor` at `at`, moved into the window where it does
/// not fit. It takes the clicks on it, and leaves the wheel to the page under it, which scrolls
/// and zooms as if `part` were not there.
fn placed(at: gpui::Point<Pixels>, anchor: Anchor, part: impl IntoElement) -> AnyElement {
    deferred(
        anchored()
            .position(at)
            .anchor(anchor)
            .snap_to_window_with_margin(px(8.0))
            .child(div().block_mouse_except_scroll().child(part)),
    )
    .into_any_element()
}

/// A round mark of a choice of which one holds, as Word's radio buttons.
fn radio(on: bool, cx: &App) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    div()
        .size(px(14.0))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(palette.muted.hsla())
        .flex()
        .items_center()
        .justify_center()
        .children(on.then(|| div().size(px(8.0)).rounded_full().bg(palette.accent.hsla())))
}

impl EditorShell {
    /// The controls on the pages now.
    pub(super) fn render_page_controls(
        &mut self,
        state: &ChromeState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let controls = &state.controls;
        let object = controls.object.as_ref();
        let plain = |object: &ObjectOnPage| {
            !(object.cropping || object.outlining || object.dragged) && object.count == 1
        };
        if object.is_none_or(|(_, object)| !plain(object)) {
            self.on_page.layout_open = false;
            self.on_page.styles_open = false;
        }
        let mut parts = Vec::new();
        if let Some((bounds, object)) = object
            && plain(object)
            && self.available(&Command::Editor(wrap_command(ObjectWrap::InLine)), cx)
            && !object.properties.deleted
        {
            parts.extend(self.render_layout_options(*bounds, object, state, cx));
        }
        if let Some(paste) = controls.paste {
            parts.push(self.render_paste_options(paste, cx));
        }
        if let Some(change) = controls.change
            && let Some(card) = self.render_change_card(change.change, state, window, cx)
        {
            let at = point(
                change.anchor.origin.x,
                change.anchor.bottom() + px(CARD_GAP),
            );
            parts.push(placed(at, Anchor::TopLeft, card));
        }
        // The picture styles that the toolbar opens take its place.
        if let Some(mini) = controls.mini
            && !self.on_page.styles_open
        {
            let body = match object {
                Some((_, object)) => self.render_object_toolbar(object, state, cx),
                None => self.render_mini_toolbar(state, cx),
            };
            parts.push(Self::place_mini_toolbar(mini, state.controls.view, body));
        }
        parts
    }

    /// Puts the mini toolbar over its anchor, or below it where the pages have no room over it.
    fn place_mini_toolbar(
        mini: MiniToolbarPlace,
        view: Bounds<Pixels>,
        body: AnyElement,
    ) -> AnyElement {
        let anchor = mini.anchor;
        let over = anchor.origin.y - px(MINI_GAP);
        if mini.over_menu || over - px(MINI_HEIGHT) >= view.origin.y {
            return placed(point(anchor.origin.x, over), Anchor::BottomLeft, body);
        }
        let below = anchor.bottom() + px(MINI_GAP);
        placed(point(anchor.origin.x, below), Anchor::TopLeft, body)
    }

    /// The mini toolbar of the selected text: two rows of the toolbar's own controls, and the
    /// styles and a new comment beside them.
    fn render_mini_toolbar(&mut self, state: &ChromeState, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let rule = || div().w(px(1.0)).h(px(56.0)).bg(palette.line.hsla());
        let mut rows = div().flex().flex_col().gap_1();
        for row in MINI_ROWS {
            let mut line = div().flex().flex_row().items_center().gap(px(2.0));
            for control in row {
                line = line.child(self.render_mini_control(*control, state, cx));
            }
            rows = rows.child(line);
        }
        let comment = Command::Editor(EditorCommand::OpenCommentDraft);
        let label = t(cx, MessageKey::EditorCmdNewComment);
        let on = self.available(&comment, cx);
        let comment = icon_button("mini-comment", Icon::Comments, label, on, cx).on_click(
            cx.listener(move |shell, _, window, cx| shell.run(comment.clone(), window, cx)),
        );
        surface(cx)
            .id("mini-toolbar")
            .debug_selector(|| "mini-toolbar".to_owned())
            .p_1()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(rows)
            .child(rule())
            .child(self.render_mini_control(Control::Style, state, cx))
            .child(rule())
            .child(comment)
            .into_any_element()
    }

    /// The mini toolbar of the selected picture or shape: Crop, for a picture, and the Layout
    /// Options' wraps.
    fn render_object_toolbar(
        &self,
        object: &ObjectOnPage,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let button = |id: &'static str, key: MessageKey, icon: Icon, command: EditorCommand| {
            let command = Command::Editor(command);
            Button::new(id)
                .ghost()
                .h(px(size::BUTTON))
                .px_2()
                .disabled(!super::menus::enabled(&command, state))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(icon.element(size::ICON, palette.ink.hsla()))
                        .child(t(cx, key)),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(command.clone(), window, cx);
                }))
        };
        let crop = (object.properties.kind == ObjectKind::Picture).then(|| {
            button(
                "mini-crop",
                MessageKey::EditorObjectCrop,
                Icon::Crop,
                EditorCommand::ChangeSelectedObject(ObjectAction::Crop),
            )
            .selected(object.cropping)
        });
        let styles = Command::Editor(picture_style_command(None));
        let styles = (object.properties.kind == ObjectKind::Picture).then(|| {
            tagged(
                "mini-picture-styles",
                Button::new("mini-picture-styles")
                    .ghost()
                    .h(px(size::BUTTON))
                    .px_2()
                    .disabled(!super::menus::enabled(&styles, state))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(Icon::PictureStyles.element(size::ICON, palette.ink.hsla()))
                            .child(t(cx, MessageKey::EditorObjectPictureStyles)),
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.on_page.styles_open = true;
                        shell.on_page.layout_open = false;
                        cx.notify();
                    })),
            )
        });
        let alt = button(
            "mini-alt-text",
            MessageKey::EditorObjectAltText,
            Icon::Edit,
            EditorCommand::OpenAltText,
        );
        surface(cx)
            .id("picture-toolbar")
            .debug_selector(|| "picture-toolbar".to_owned())
            .p_1()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .children(styles)
            .children(crop)
            .child(alt)
            .into_any_element()
    }

    /// The Layout Options button at the top right of the selected object, inside the pages'
    /// view, and its open pane.
    fn render_layout_options(
        &self,
        bounds: Bounds<Pixels>,
        object: &ObjectOnPage,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let view = state.controls.view;
        let palette = ChromeTheme::palette(cx);
        if bounds.bottom() < view.origin.y || bounds.origin.y > view.bottom() {
            return Vec::new();
        }
        let top = bounds
            .origin
            .y
            .max(view.origin.y + px(MINI_GAP))
            .min(view.bottom() - px(LAYOUT_SIDE + MINI_GAP));
        let left = (bounds.right() + px(LAYOUT_GAP)).min(view.right() - px(LAYOUT_SIDE + MINI_GAP));
        let open = self.on_page.layout_open;
        let button = surface(cx)
            .id("layout-options")
            .debug_selector(|| "layout-options".to_owned())
            .size(px(LAYOUT_SIDE))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when_open(open, palette.active.hsla())
            .tooltip_text(t(cx, MessageKey::EditorObjectLayoutOptions))
            .child(Icon::WrapSquare.element(size::ICON, palette.ink.hsla()))
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.on_page.layout_open = !shell.on_page.layout_open;
                shell.on_page.styles_open = false;
                cx.notify();
            }));
        let mut parts = vec![placed(point(left, top), Anchor::TopLeft, button)];
        if open {
            let pane = self.render_layout_pane(object, state, cx);
            let at = point(left + px(LAYOUT_SIDE + 4.0), top);
            parts.push(placed(at, Anchor::TopLeft, pane));
        } else if self.on_page.styles_open
            && super::menus::enabled(&Command::Editor(picture_style_command(None)), state)
        {
            let pane = self.render_styles_pane(object, cx);
            let at = point(left + px(LAYOUT_SIDE + 4.0), top);
            parts.push(placed(at, Anchor::TopLeft, pane));
        }
        parts
    }

    /// The pane of the Layout Options: the wraps, and whether the object moves with its text.
    fn render_layout_pane(
        &self,
        object: &ObjectOnPage,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let own = &object.properties;
        let choice = |wrap: ObjectWrap| {
            let (key, icon) = wrap_face(wrap);
            Button::new(SharedString::from(format!("wrap-{wrap:?}")))
                .ghost()
                .p_0()
                .size(px(WRAP_SIDE))
                .tooltip(t(cx, key))
                .selected(own.wrap == wrap)
                .child(icon.flat(size::LARGE_ICON, cx))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(Command::Editor(wrap_command(wrap)), window, cx);
                }))
        };
        let floats = own.wrap.floats();
        let row = |with_text: bool, key: MessageKey, id: &'static str| {
            let on = own.moves_with_text == with_text && floats;
            let ink = if floats {
                palette.ink.hsla()
            } else {
                palette.ink.hsla().opacity(size::OFF)
            };
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .text_color(ink)
                .child(radio(on, cx))
                .child(t(cx, key))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    if floats {
                        let action = ObjectAction::MoveWithText(with_text);
                        let command = EditorCommand::ChangeSelectedObject(action);
                        shell.run(Command::Editor(command), window, cx);
                    }
                }))
        };
        let close = icon_button(
            "layout-close",
            Icon::Close,
            t(cx, MessageKey::CommonClose),
            true,
            cx,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.on_page.layout_open = false;
            cx.notify();
        }));
        let layout = Command::Editor(EditorCommand::OpenObjectLayout);
        let more = tagged(
            "layout-more",
            Button::new("layout-more")
                .ghost()
                .h(px(size::BUTTON))
                .px_1()
                .disabled(!super::menus::enabled(&layout, state))
                .label(t(cx, MessageKey::EditorObjectMoreLayoutOptions))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(layout.clone(), window, cx);
                })),
        );
        let title = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t(cx, MessageKey::EditorObjectLayoutOptions)),
            )
            .child(close);
        surface(cx)
            .id("layout-pane")
            .debug_selector(|| "layout-pane".to_owned())
            .w(px(196.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(title)
            .child(heading(MessageKey::EditorObjectWrapInLine, cx))
            .child(choice(ObjectWrap::InLine))
            .child(heading(MessageKey::EditorObjectWithTextWrapping, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .children(TEXT_WRAPS.map(choice)),
            )
            .child(row(
                true,
                MessageKey::EditorObjectMoveWithText,
                "move-with-text",
            ))
            .child(row(
                false,
                MessageKey::EditorObjectFixPosition,
                "fix-position",
            ))
            .child(more)
            .into_any_element()
    }

    /// The pane of the picture styles: a tile for each look, and the colors and the widths of the
    /// picture's border. A new color keeps the width of the border, and a new width its color.
    fn render_styles_pane(&self, object: &ObjectOnPage, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let tiles = picture_styles().map(|style| {
            let (name, label) = picture_style_face(style);
            let id = SharedString::from(format!("picture-style-{name}"));
            tagged_by(
                id.clone(),
                Button::new(id)
                    .ghost()
                    .p_0()
                    .w(px(STYLE_TILE.0))
                    .h(px(STYLE_TILE.1))
                    .tooltip(t(cx, label))
                    .child(style_tile(style, cx))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        let command = picture_style_command(style);
                        shell.run(Command::Editor(command), window, cx);
                    })),
            )
        });
        let border = object.border.clone();
        let (color, width) = border.map_or_else(
            || (FIRST_BORDER_COLOR.to_owned(), FIRST_BORDER_WIDTH),
            |border| (border.color, border.width),
        );
        let black = Rgb::from_hex(FIRST_BORDER_COLOR);
        let standard = STANDARD_COLORS.iter().map(|(rgb, _)| *rgb);
        let colors = black.into_iter().chain(standard).map(|rgb| {
            let value = rgb.hex();
            let id = SharedString::from(format!("picture-border-{value}"));
            let chosen = object.border.is_some() && value.eq_ignore_ascii_case(&color);
            div()
                .id(id.clone())
                .debug_selector(move || id.to_string())
                .size(px(18.0))
                .rounded(px(size::SMALL_RADIUS))
                .border_1()
                .border_color(if chosen {
                    palette.accent.hsla()
                } else {
                    palette.line.hsla()
                })
                .bg(gpui::rgb(rgb.0))
                .cursor_pointer()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let border = PictureBorder::new(value.clone(), width);
                    shell.run(Command::Editor(border_command(Some(border))), window, cx);
                }))
        });
        let widths = BORDER_WIDTHS.map(|eighths| {
            let length = Length::from_units(Length::UNITS_PER_POINT * i64::from(eighths) / 8);
            let color = color.clone();
            let id = SharedString::from(format!("picture-border-width-{eighths}"));
            tagged_by(
                id.clone(),
                Button::new(id)
                    .ghost()
                    .h(px(24.0))
                    .px_1()
                    .selected(object.border.is_some() && length == width)
                    .label(border_width_label(eighths))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        let border = PictureBorder::new(color.clone(), length);
                        shell.run(Command::Editor(border_command(Some(border))), window, cx);
                    })),
            )
        });
        let none = tagged(
            "picture-border-none",
            Button::new("picture-border-none")
                .ghost()
                .h(px(24.0))
                .px_1()
                .label(t(cx, MessageKey::EditorBorderNone))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.run(Command::Editor(border_command(None)), window, cx);
                })),
        );
        let close = icon_button(
            "styles-close",
            Icon::Close,
            t(cx, MessageKey::CommonClose),
            true,
            cx,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.on_page.styles_open = false;
            cx.notify();
        }));
        let row = || div().flex().flex_row().flex_wrap().gap_1();
        surface(cx)
            .id("styles-pane")
            .debug_selector(|| "styles-pane".to_owned())
            .w(px(266.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t(cx, MessageKey::EditorObjectPictureStyles)),
                    )
                    .child(close),
            )
            .child(row().children(tiles))
            .child(heading(MessageKey::EditorObjectPictureBorder, cx))
            .child(row().children(colors))
            .child(row().children(widths))
            .child(div().flex().flex_row().child(none))
            .into_any_element()
    }

    /// The Paste Options button below the end of the pasted text, and its open list.
    fn render_paste_options(&self, paste: PasteOptionsPlace, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let ink = palette.ink.hsla();
        let button = surface(cx)
            .id("paste-options")
            .debug_selector(|| "paste-options".to_owned())
            .h(px(24.0))
            .px_1()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .when_open(paste.open, palette.active.hsla())
            .tooltip_text(t(cx, MessageKey::EditorPasteOptions))
            .child(Icon::Clipboard.element(size::SMALL_ICON, ink))
            .child(div().text_size(px(size::LABEL_TEXT)).child("(Ctrl)"))
            .child(Icon::ChevronDown.element(size::ARROW_ICON, ink))
            .on_click(cx.listener(|shell, _, window, cx| {
                let toggle = Command::Editor(EditorCommand::TogglePasteOptions);
                shell.run(toggle, window, cx);
            }));
        let row = |format: PasteFormat, key: MessageKey, icon: Icon, id: &'static str| {
            let shown = if paste.format == format {
                palette.active.hsla()
            } else {
                palette.panel.hsla()
            };
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(size::RADIUS_CONTROL))
                .bg(shown)
                .hover(|row| row.bg(palette.hover.hsla()))
                .cursor_pointer()
                .child(icon.element(size::ICON, ink))
                .child(t(cx, key))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let command = EditorCommand::SetPasteFormat(format);
                    shell.run(Command::Editor(command), window, cx);
                }))
        };
        let list = paste.open.then(|| {
            surface(cx)
                .id("paste-list")
                .debug_selector(|| "paste-list".to_owned())
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .px_2()
                        .text_size(px(size::LABEL_TEXT))
                        .text_color(palette.muted.hsla())
                        .child(t(cx, MessageKey::EditorPasteOptions)),
                )
                .child(row(
                    PasteFormat::KeepSource,
                    MessageKey::EditorPasteKeepSource,
                    Icon::PasteSource,
                    "paste-keep-source",
                ))
                .child(row(
                    PasteFormat::Merge,
                    MessageKey::EditorPasteMerge,
                    Icon::PasteMerge,
                    "paste-merge",
                ))
                .child(row(
                    PasteFormat::TextOnly,
                    MessageKey::EditorPasteTextOnly,
                    Icon::PasteText,
                    "paste-text-only",
                ))
        });
        let at = point(paste.anchor.origin.x, paste.anchor.bottom() + px(4.0));
        let part = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(tagged("paste-chip", button))
            .children(list);
        placed(at, Anchor::TopLeft, part)
    }
}

/// The command that gives the selected object the wrap `wrap`.
const fn wrap_command(wrap: ObjectWrap) -> EditorCommand {
    EditorCommand::ChangeSelectedObject(ObjectAction::Wrap(wrap))
}

/// The command that gives the selected picture the border `border`.
fn border_command(border: Option<PictureBorder>) -> EditorCommand {
    EditorCommand::ChangeSelectedObject(ObjectAction::Change(vec![ObjectChange::PictureBorder(
        border,
    )]))
}

/// A small picture of the look `style`: a plain block for a picture, in the style's frame.
fn style_tile(style: Option<PictureStyle>, cx: &App) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    let (ink, soft) = (palette.muted.hsla(), palette.muted.hsla().opacity(0.35));
    let shade = |across: f32, down: f32, blur: f32| gpui::BoxShadow {
        color: ink,
        offset: point(px(across), px(down)),
        blur_radius: px(blur),
        spread_radius: px(0.0),
        inset: false,
    };
    let block = div().w(px(34.0)).h(px(22.0)).bg(ink);
    let soft_block = |block: gpui::Div| block.bg(soft).flex().items_center().justify_center();
    let inner = || div().w(px(26.0)).h(px(14.0)).bg(ink);
    match style {
        Some(PictureStyle::SimpleFrameWhite) => div()
            .p(px(3.0))
            .bg(palette.paper.hsla())
            .border_1()
            .border_color(palette.line.hsla())
            .child(inner()),
        Some(PictureStyle::DropShadowRectangle) => block.shadow(vec![shade(3.0, 3.0, 3.0)]),
        Some(PictureStyle::CenterShadowRectangle) => block.shadow(vec![shade(0.0, 0.0, 4.0)]),
        Some(PictureStyle::ReflectedRoundedRectangle) => div()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .child(block.h(px(20.0)).rounded(px(4.0)))
            .child(div().w(px(34.0)).h(px(6.0)).rounded_t(px(4.0)).bg(soft)),
        Some(PictureStyle::SoftEdgeRectangle) => soft_block(block).child(inner()),
        Some(PictureStyle::SoftEdgeOval) => {
            soft_block(block.rounded_full()).child(inner().rounded_full())
        }
        _ => block,
    }
}

/// `part` with the name `id` for the tests, as [`tagged`] gives a name that is not made here.
fn tagged_by(id: SharedString, part: impl IntoElement) -> gpui::Div {
    div().debug_selector(move || id.to_string()).child(part)
}

/// The looks that the buttons on the pages share.
trait PageButton: Sized {
    /// The back of the button while what it opens is open.
    fn when_open(self, open: bool, back: gpui::Hsla) -> Self;
    /// The name that a hover shows.
    fn tooltip_text(self, text: SharedString) -> Self;
}

impl PageButton for gpui::Stateful<gpui::Div> {
    fn when_open(self, open: bool, back: gpui::Hsla) -> Self {
        if open { self.bg(back) } else { self }
    }

    fn tooltip_text(self, text: SharedString) -> Self {
        self.tooltip(move |window, cx| {
            gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
        })
    }
}
