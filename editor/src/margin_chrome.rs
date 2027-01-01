//! The marks of the headers and the footers on the pages (**Margin chrome**), as Word draws them
//! while the caret stands in a header or a footer: a dashed line across each page under the
//! header and over the footer, a tag on each line that names its header or footer (such as
//! `First Page Header -Section 2-`, with `Same as Previous` at the right where an earlier
//! section gives it), and a veil of the paper's white over the body. While the caret stands
//! elsewhere, the veil lies over the headers and the footers instead. Beside the tag of the
//! open header or footer stand its options, as Google Docs keeps them on the page: Different
//! first page, Different odd & even pages, Remove header or footer, and Close.
//!
//! The marks take Word's shapes and places and the colors, radii and type of the F-Office
//! design system: the tags and the options in the window's theme, and the line and the veil,
//! which lie on the paper that stays white in both themes, as on a light surface.

use f_office_docs::Rect;
use gpui::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, Styled as _, Window, div, fill, px,
};
use gpui_component::Sizable as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;

use crate::contract::{EditorCommand, HeaderPages, StoryKey};
use crate::doc::{MarginLabel, MarginPages, PageMargins, page_of};
use crate::i18n::{Arg, MessageKey, t, t_fmt};
use crate::theme::{ChromeTheme, LIGHT, Palette, size};
use crate::view::EditorView;
use crate::viewport::paint::window_bounds;

/// The share of the paper's white over the text that the person does not edit, as Word dims it:
/// black text shows as the gray of 128, the body while a header or a footer is open and the
/// headers and the footers while the body is.
const VEIL_OPACITY: f32 = 0.5;

/// The length of each dash of the lines and of each gap between two, in pixels, as Word's.
const DASH: f64 = 3.0;

/// The height of a tag and of the row of options beside it, in pixels, as Word's tag.
const TAG_HEIGHT: f64 = 20.0;

/// The room between a page's side and the tag next to it, in pixels.
const TAG_INSET: f64 = 4.0;

/// What the margin chrome draws on the pages near the viewport, in the viewport's pixels.
#[derive(Debug)]
pub(crate) struct MarginChrome {
    /// The design system's colors of the window's theme, which the tags and the options take.
    palette: &'static Palette,
    /// The boxes under the veil.
    veils: Vec<Rect>,
    /// The dashed lines, each one pixel high across its page.
    lines: Vec<Rect>,
    /// The rows of the tags, one on each line.
    rows: Vec<MarginRow>,
}

/// The tags on one line of a page, and the options of the open header or footer.
#[derive(Debug)]
struct MarginRow {
    /// The box across the page that the row takes: below the header's line, above the
    /// footer's.
    place: Rect,
    /// The label of the tag at the left.
    label: MarginLabel,
    /// Whether the tag `Same as Previous` stands at the right.
    same_as_previous: bool,
    /// The options beside the tag, on the line of the header or the footer of the caret.
    options: Option<MarginOptions>,
}

/// The state of the options of the open header or footer.
#[derive(Clone, Copy, Debug)]
struct MarginOptions {
    /// The page whose header or footer they are.
    page: usize,
    /// Whether the options are a header's, and else a footer's.
    header: bool,
    /// The pages of its section that the header or the footer shows on.
    pages: HeaderPages,
    /// Whether the first page of its section has its own (Different first page).
    own_first_page: bool,
    /// Whether the even pages have their own (Different odd & even pages).
    even_pages: bool,
}

impl MarginChrome {
    /// Paints the veils and the dashed lines over the pages of the viewport whose top left
    /// corner is at `origin` in the window.
    pub(crate) fn paint(&self, window: &mut Window, origin: gpui::Point<gpui::Pixels>) {
        let veil = Hsla::white().opacity(VEIL_OPACITY);
        for &place in &self.veils {
            window.paint_quad(fill(window_bounds(origin, place), veil));
        }
        // The line lies on the paper, which stays white in both themes, so it takes the muted
        // ink of the light theme.
        let ink = LIGHT.muted.hsla();
        for line in &self.lines {
            let mut left = line.left;
            while left < line.right() {
                let dash = Rect {
                    left,
                    top: line.top,
                    width: DASH.min(line.right() - left),
                    height: line.height,
                };
                window.paint_quad(fill(window_bounds(origin, dash), ink));
                left += 2.0 * DASH;
            }
        }
    }
}

impl EditorView {
    /// What the margin chrome draws now on the pages of the viewport's last frame.
    pub(crate) fn margin_chrome(&self, cx: &App) -> MarginChrome {
        let mut chrome = MarginChrome {
            palette: ChromeTheme::palette(cx),
            veils: Vec::new(),
            lines: Vec::new(),
            rows: Vec::new(),
        };
        let Some(frame) = self.viewport.frame() else {
            return chrome;
        };
        if self.viewport.hides_white_space() {
            // The headers and the footers are hidden with the white space.
            return chrome;
        }
        let session = self.doc.session();
        let active = session.active_story();
        let open = matches!(active, StoryKey::Header(_) | StoryKey::Footer(_));
        // A document without headers and footers needs no veil, nor a reading of its pages.
        if !open && session.source().section_margins().is_empty() {
            return chrome;
        }
        let caret_page = self
            .viewport
            .selection()
            .and_then(|(_, focus)| page_of(focus.story));
        for shown in &frame.pages {
            let page = shown.index;
            let (Some(place), Some(margins)) =
                (self.viewport.page_box(page), self.doc.page_margins(page))
            else {
                continue;
            };
            let Some(points) = self.viewport.page_rect_in_viewport(page, unit_square()) else {
                continue;
            };
            // The viewport's pixels down from the page's top of a height in points.
            let down = |y: f64| (place.top + y * points.height).round();
            let (header_line, footer_line) = (down(margins.header_line), down(margins.footer_line));
            let band = |top: f64, bottom: f64| Rect {
                left: place.left,
                top,
                width: place.width,
                height: (bottom - top).max(0.0),
            };
            if !open {
                if margins.header.is_some() {
                    chrome.veils.push(band(place.top, header_line));
                }
                if margins.footer.is_some() {
                    chrome.veils.push(band(footer_line, place.bottom()));
                }
                continue;
            }
            chrome.veils.push(band(header_line, footer_line));
            for (header, line) in [(true, header_line), (false, footer_line)] {
                chrome.lines.push(Rect {
                    left: place.left,
                    top: line,
                    width: place.width,
                    height: 1.0,
                });
                let top = if header {
                    line
                } else {
                    line + 1.0 - TAG_HEIGHT
                };
                let here = caret_page == Some(page) && margins.shown(header) == Some(active);
                chrome.rows.push(MarginRow {
                    place: Rect {
                        left: place.left,
                        top,
                        width: place.width,
                        height: TAG_HEIGHT,
                    },
                    label: margins.label(header),
                    same_as_previous: if header {
                        margins.header_from_before
                    } else {
                        margins.footer_from_before
                    },
                    options: here.then(|| options_of(&margins, page, header)),
                });
            }
        }
        chrome
    }

    /// The elements of the tags and the options of `chrome`, over the pages of the viewport.
    pub(crate) fn margin_elements(
        &self,
        chrome: &MarginChrome,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = chrome.palette;
        chrome
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let mut left = div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(6.0))
                    .child(tag(label_text(row.label, cx), palette));
                if let Some(options) = row.options {
                    left = left.child(self.options_element(options, palette, cx));
                }
                let place = row.place;
                div()
                    .absolute()
                    .left(px(place.left as f32))
                    .top(px(place.top as f32))
                    .w(px(place.width as f32))
                    .h(px(place.height as f32))
                    .px(px(TAG_INSET as f32))
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .debug_selector(move || format!("margin-row-{index}"))
                    .child(left)
                    .children(
                        row.same_as_previous
                            .then(|| tag(t(cx, MessageKey::EditorStorySameAsPrevious), palette)),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// The options of the open header or footer, on a strip of the design system's panel
    /// (`palette`): its two switches, Remove and Close, whose controls take the component kit's
    /// theme. A press on them stays theirs, and puts no caret into the page under them.
    fn options_element(
        &self,
        options: MarginOptions,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let MarginOptions {
            page,
            header,
            pages,
            own_first_page,
            even_pages,
        } = options;
        let remove = if header {
            (
                MessageKey::EditorStoryRemoveHeader,
                EditorCommand::RemoveHeader(pages),
            )
        } else {
            (
                MessageKey::EditorStoryRemoveFooter,
                EditorCommand::RemoveFooter(pages),
            )
        };
        let run = |command: EditorCommand| {
            cx.listener(
                move |view: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx| {
                    let _ = view.dispatch(command.clone(), cx);
                },
            )
        };
        let switch = |id: &'static str, label: MessageKey, on: bool, command: EditorCommand| {
            named(
                id,
                Checkbox::new(id)
                    .xsmall()
                    .label(t(cx, label))
                    .checked(on)
                    .on_click(cx.listener(move |view: &mut Self, _: &bool, _, cx| {
                        view.switch_margins(command.clone(), (page, header), cx);
                    })),
            )
        };
        let button = |id: &'static str, label: MessageKey, command: EditorCommand| {
            named(
                id,
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(t(cx, label))
                    .on_click(run(command)),
            )
        };
        div()
            .id("margin-options")
            .debug_selector(|| "margin-options".to_owned())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .h(px(TAG_HEIGHT as f32))
            .px(px(8.0))
            .rounded(px(size::SMALL_RADIUS))
            .bg(palette.panel.hsla())
            .border_1()
            .border_color(palette.line.hsla())
            .text_size(px(size::CAPTION_TEXT))
            .text_color(palette.ink.hsla())
            .child(switch(
                "margin-first-page",
                MessageKey::EditorStoryDifferentFirstPage,
                own_first_page,
                EditorCommand::SetOwnFirstPage(!own_first_page),
            ))
            .child(switch(
                "margin-even-pages",
                MessageKey::EditorStoryDifferentOddEven,
                even_pages,
                EditorCommand::SetEvenAndOddHeaders(!even_pages),
            ))
            .child(button("margin-remove", remove.0, remove.1))
            .child(button(
                "margin-close",
                MessageKey::EditorStoryClose,
                EditorCommand::LeaveStory,
            ))
            .into_any_element()
    }
}

/// `control` in a box that its `id` names for the tests' lookups of its place.
fn named(id: &'static str, control: impl gpui::IntoElement) -> gpui::Div {
    div().debug_selector(move || id.to_owned()).child(control)
}

/// The options of the header (`header`) or of the footer that `margins` of the page `page` show.
fn options_of(margins: &PageMargins, page: usize, header: bool) -> MarginOptions {
    MarginOptions {
        page,
        header,
        pages: margins.pages,
        own_first_page: margins
            .section
            .is_some_and(|section| section.own_first_page),
        even_pages: margins.even_pages,
    }
}

/// A box of one point by one point at a page's top left corner, whose box in the viewport gives
/// the zoom.
const fn unit_square() -> Rect {
    Rect {
        left: 0.0,
        top: 0.0,
        width: 1.0,
        height: 1.0,
    }
}

/// The text of the tag of `label`, in Word's words.
fn label_text(label: MarginLabel, cx: &Context<EditorView>) -> SharedString {
    let key = match (label.pages, label.header) {
        (MarginPages::Any, true) => MessageKey::EditorStoryHeader,
        (MarginPages::Any, false) => MessageKey::EditorStoryFooter,
        (MarginPages::First, true) => MessageKey::EditorStoryFirstPageHeader,
        (MarginPages::First, false) => MessageKey::EditorStoryFirstPageFooter,
        (MarginPages::Odd, true) => MessageKey::EditorStoryOddPageHeader,
        (MarginPages::Odd, false) => MessageKey::EditorStoryOddPageFooter,
        (MarginPages::Even, true) => MessageKey::EditorStoryEvenPageHeader,
        (MarginPages::Even, false) => MessageKey::EditorStoryEvenPageFooter,
    };
    let name = t(cx, key);
    match label.section {
        Some(number) => t_fmt(
            cx,
            MessageKey::EditorStoryInSection,
            &[("label", Arg::Str(&name)), ("number", Arg::Uint(number))],
        ),
        None => name,
    }
}

/// A tag with `text` in the shape of Word's tag, in the design system's colors `palette`: muted
/// text on the bar's fill in a one-pixel line, with the small radius and caption text.
fn tag(text: SharedString, palette: &Palette) -> gpui::Div {
    div()
        .flex_none()
        .h(px(TAG_HEIGHT as f32))
        .px(px(6.0))
        .rounded(px(size::SMALL_RADIUS))
        .border_1()
        .border_color(palette.line.hsla())
        .bg(palette.bar.hsla())
        .text_color(palette.muted.hsla())
        .text_size(px(size::CAPTION_TEXT))
        .line_height(px((TAG_HEIGHT - 2.0) as f32))
        .whitespace_nowrap()
        .child(text)
}
