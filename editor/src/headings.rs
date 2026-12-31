//! The triangles beside the headings on the pages (**Collapsed heading**), as in Word: a
//! collapsed heading always shows one, and a heading with text below it shows one while the
//! pointer is on its lines. A click collapses or expands the heading.

use f_office::HeadingSection;
use f_office_docs::{Rect, TextPlace, TextRange};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::chrome::command::first_line_twips;
use crate::chrome::icons::Icon;
use crate::contract::{Affinity, EditPosition, EditorCommand, NodeKey};
use crate::i18n::{MessageKey, t};
use crate::overlays::OverlayColors;
use crate::view::EditorView;

/// The side of the box that takes the click on a triangle, in CSS pixels.
const TOGGLE_SIDE: f64 = 20.0;

/// The side of the triangle's drawing, in CSS pixels.
const TRIANGLE_SIDE: f32 = 18.0;

/// The space between the box of a triangle and the heading's text, in CSS pixels.
const TOGGLE_GAP: f64 = 2.0;

/// The CSS pixels of a twip at 100% zoom: 96 to the inch of 1,440 twips.
const PIXELS_PER_TWIP: f64 = 96.0 / 1440.0;

/// A heading on a page near the viewport that can show its triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeadingOnPage {
    section: HeadingSection,
    /// The box of its triangle in the viewport.
    toggle: Rect,
    /// The top and the bottom of its lines in the viewport.
    lines: (f64, f64),
    /// The right edge of its text.
    right: f64,
}

impl HeadingOnPage {
    /// Whether the pointer at `at` is on the heading's lines or on the triangle beside them.
    fn under(&self, at: (f64, f64)) -> bool {
        (self.toggle.left..=self.right).contains(&at.0)
            && (self.lines.0.min(self.toggle.top)..=self.lines.1.max(self.toggle.bottom()))
                .contains(&at.1)
    }
}

impl EditorView {
    /// The heading with text below it that holds the selection's focus.
    pub(crate) fn heading_here(&self) -> Option<HeadingSection> {
        let focus = self.doc.session().selection().focus.paragraph;
        (self.doc.heading_sections().iter())
            .find(|section| section.paragraph == focus && section.has_content)
            .copied()
    }

    /// The headings with text below them on the pages near the viewport.
    fn headings_on_pages(&self) -> Vec<HeadingOnPage> {
        if self.viewport.paper_only() || self.doc.heading_sections().is_empty() {
            return Vec::new();
        }
        let Some(shown) = self.near_paragraphs() else {
            return Vec::new();
        };
        (self.doc.heading_sections().iter())
            .filter(|section| section.has_content)
            .filter(|section| {
                (self.doc.body_paragraph_of(section.paragraph))
                    .is_some_and(|paragraph| shown.contains(&paragraph))
            })
            .filter_map(|section| self.heading_on_page(*section))
            .collect()
    }

    fn heading_on_page(&self, section: HeadingSection) -> Option<HeadingOnPage> {
        let place = |offset, affinity| -> Option<TextPlace> {
            let at = EditPosition::new(section.paragraph, offset, affinity);
            self.doc.text_place_of(at)
        };
        let start = place(0, Affinity::After)?;
        let first = self.viewport.caret_box_at(start)?;
        let end = self.doc.source().text(section.paragraph).ok()?.text().len();
        let boxes = place(end, Affinity::Before)
            .and_then(|end| TextRange::between(start, end))
            .map(|range| self.viewport.range_boxes(range))
            .unwrap_or_default();
        let edge = |of: fn(&Rect) -> f64, pick: fn(f64, f64) -> f64, first: f64| {
            boxes.iter().map(of).fold(first, pick)
        };
        let text_left = edge(|rect| rect.left, f64::min, first.left);
        let left = text_left - self.label_width(section.paragraph);
        Some(HeadingOnPage {
            section,
            toggle: Rect {
                left: left - TOGGLE_GAP - TOGGLE_SIDE,
                top: first.top + (first.height - TOGGLE_SIDE) / 2.0,
                width: TOGGLE_SIDE,
                height: TOGGLE_SIDE,
            },
            lines: (first.top, edge(Rect::bottom, f64::max, first.bottom())),
            right: edge(Rect::right, f64::max, first.left),
        })
    }

    /// The space that the number of the list paragraph `paragraph` takes before its text, in
    /// CSS pixels: the hanging part of its indent; 0 for a paragraph without a number.
    fn label_width(&self, paragraph: NodeKey) -> f64 {
        let Ok(format) = self.doc.source().mark_format(paragraph) else {
            return 0.0;
        };
        let hanging = (format.list_kind.is_some())
            .then(|| first_line_twips(&format))
            .flatten()
            .map_or(0, |first| first.min(0).saturating_neg());
        f64::from(hanging) * PIXELS_PER_TWIP * self.viewport.zoom()
    }

    /// Takes the pointer at the viewport point `at` for the heading under it, whose triangle
    /// then shows.
    pub(crate) fn hover_headings(&mut self, at: (f64, f64), cx: &mut Context<Self>) {
        let under = (self.headings_on_pages().into_iter())
            .find(|heading| heading.under(at))
            .map(|heading| heading.section.paragraph);
        if self.hovered_heading != under {
            self.hovered_heading = under;
            cx.notify();
        }
    }

    /// Whether the viewport point `at` lies on a triangle that shows.
    pub(crate) fn over_heading_toggle(&self, at: (f64, f64)) -> bool {
        (self.shown_headings().iter()).any(|heading| {
            let toggle = heading.toggle;
            (toggle.left..=toggle.right()).contains(&at.0)
                && (toggle.top..=toggle.bottom()).contains(&at.1)
        })
    }

    /// The headings whose triangle shows now.
    fn shown_headings(&self) -> Vec<HeadingOnPage> {
        let mut shown = self.headings_on_pages();
        shown.retain(|heading| {
            heading.section.collapsed || self.hovered_heading == Some(heading.section.paragraph)
        });
        shown
    }

    /// The triangles that show now, as elements placed over the canvas. The page is white in
    /// both themes, and so the triangles have the color of the text on it.
    pub(crate) fn heading_toggles(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        (self.shown_headings().into_iter().enumerate())
            .map(|(index, heading)| Self::heading_toggle(index, &heading, cx))
            .collect()
    }

    fn heading_toggle(index: usize, heading: &HeadingOnPage, cx: &Context<Self>) -> AnyElement {
        let HeadingSection {
            paragraph,
            collapsed,
            ..
        } = heading.section;
        let (icon, name) = if collapsed {
            (Icon::CaretRight, MessageKey::EditorHeadingExpand)
        } else {
            (Icon::CaretDownRight, MessageKey::EditorHeadingCollapse)
        };
        #[expect(clippy::cast_possible_truncation, reason = "places in the window")]
        let place = |value: f64| px(value as f32);
        div()
            .id(("heading-toggle", index))
            .debug_selector(move || format!("heading-toggle-{index}"))
            .absolute()
            .left(place(heading.toggle.left))
            .top(place(heading.toggle.top))
            .size(place(TOGGLE_SIDE))
            .flex()
            .items_center()
            .justify_center()
            .aria_label(t(cx, name))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |view, _, window, cx| {
                view.collapse_heading(paragraph, !collapsed, window, cx);
            }))
            .child(icon.element(TRIANGLE_SIDE, OverlayColors::light().caret))
            .into_any_element()
    }

    fn collapse_heading(
        &mut self,
        heading: NodeKey,
        collapsed: bool,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_page_controls();
        let command = EditorCommand::SetHeadingCollapsed { heading, collapsed };
        if self.dispatch(command, cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }
}
