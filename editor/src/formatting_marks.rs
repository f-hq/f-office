//! The formatting marks over the pages, as Word draws them while Show/Hide ¶ is on: a middle dot
//! for a space, an arrow for a tab, a pilcrow at the end of a paragraph and a currency sign at
//! the end of a table cell. The viewer core gives the marks of a page from its text map; the
//! view keeps those of the pages near the viewport while their layout stays, so that a frame
//! that changes no page, such as a blink of the caret, reads no page again. They lie over the
//! paper, which is white in both themes, and so take the light palette.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use f_office_docs::{FormattingMark, FormattingMarkKind, Rect};
use gpui::{
    App, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun, Window, fill, px,
};

use crate::i18n::{MessageKey, t};
use crate::theme::LIGHT;
use crate::view::EditorView;
use crate::viewport::Viewport;
use crate::viewport::paint::{Brush, window_bounds};
use crate::work::{self, Counter};

/// The diameter of a space's dot, as a share of the mark's size.
const DOT: f64 = 0.14;

/// How far the middle of a dot or an arrow lies above the baseline, as a share of the size.
const MIDDLE: f64 = 0.28;

/// The longest arrow of a tab, and the length of a line break's arrow, as shares of the size.
const ARROW: f64 = 0.9;

/// The room between an arrow and the edges of its tab, and how far its head reaches back and to
/// each side, as shares of the size.
const HEAD: f64 = 0.16;

/// The width of the lines of an arrow, as a share of the size.
const PEN: f64 = 0.06;

/// The room between the end of the text and the sign of its end, as a share of the size.
const END_ROOM: f64 = 0.06;

/// The length of the dotted line on each side of the name of a page or column break, and the
/// distance between its dots, as shares of the size.
const BREAK_LINE: f64 = 3.0;
const BREAK_STEP: f64 = 0.3;

/// The size of the name of a break, as a share of the mark's size.
const NAME: f64 = 0.7;

/// The layout revision that the marks of a page were read from, and the marks.
type ReadPage = (u64, Rc<Vec<FormattingMark>>);

/// The marks of the pages near the viewport, each page's with the layout revision that it was
/// read from.
#[derive(Default)]
pub(crate) struct ReadMarks {
    pages: RefCell<HashMap<usize, ReadPage>>,
}

/// The formatting marks of one frame, each with its page's box and the scale of its points.
#[derive(Default)]
pub(crate) struct MarksDrawing {
    pages: Vec<(Rect, Rc<Vec<FormattingMark>>)>,
    scale: f64,
    height: f64,
}

/// The sign that stands for `kind` as text; none for the ones that lines and dots draw.
const fn sign(kind: FormattingMarkKind) -> Option<&'static str> {
    match kind {
        FormattingMarkKind::NoBreakSpace => Some("\u{b0}"),
        FormattingMarkKind::Paragraph => Some("\u{b6}"),
        FormattingMarkKind::Cell => Some("\u{a4}"),
        _ => None,
    }
}

impl ReadMarks {
    /// The marks of `page` in the layout that `viewport` shows.
    fn of_page(&self, viewport: &Viewport, page: usize) -> Option<Rc<Vec<FormattingMark>>> {
        let revision = viewport.page_version(page)?.layout_revision;
        let mut pages = self.pages.borrow_mut();
        if let Some((read, marks)) = pages.get(&page)
            && *read == revision
        {
            return Some(Rc::clone(marks));
        }
        if !viewport.has_page_text(page) {
            return None;
        }
        work::count(Counter::FormattingMarkPages, 1);
        let marks = Rc::new(viewport.formatting_marks(page));
        pages.insert(page, (revision, Rc::clone(&marks)));
        Some(marks)
    }
}

impl EditorView {
    /// The formatting marks of the pages near the viewport while the view shows them.
    pub(crate) fn formatting_marks_drawing(&self) -> MarksDrawing {
        let near: Vec<usize> = self
            .viewport
            .frame()
            .filter(|_| self.doc.session().view_state().show_formatting_marks)
            .map(|frame| frame.pages.iter().map(|shown| shown.index).collect())
            .unwrap_or_default();
        self.marks
            .pages
            .borrow_mut()
            .retain(|page, _| near.contains(page));
        MarksDrawing {
            pages: near
                .into_iter()
                .filter_map(|page| {
                    Some((
                        self.viewport.page_box(page)?,
                        self.marks.of_page(&self.viewport, page)?,
                    ))
                })
                .collect(),
            scale: self.viewport.pixels_per_point().unwrap_or_default(),
            height: self.viewport.viewport_height(),
        }
    }

    /// The formatting marks that the next frame shows on the pages near the viewport, in the
    /// order of the text of each page.
    #[must_use]
    pub fn shown_formatting_marks(&self) -> Vec<FormattingMark> {
        self.formatting_marks_drawing()
            .pages
            .iter()
            .flat_map(|(_, marks)| marks.iter().copied())
            .collect()
    }
}

impl MarksDrawing {
    /// Paints the marks that meet a viewport whose top left corner is `origin`.
    pub(crate) fn paint(&self, window: &mut Window, origin: Point<Pixels>, cx: &mut App) {
        for (page, marks) in &self.pages {
            for mark in marks.iter() {
                let placed = Placed {
                    left: page.left + mark.left * self.scale,
                    right: page.left + mark.right * self.scale,
                    baseline: page.top + mark.baseline * self.scale,
                    size: mark.size * self.scale,
                    color: LIGHT.muted.hsla(),
                };
                if placed.baseline > 0.0 && placed.baseline - placed.size < self.height {
                    placed.paint(mark.kind, window, origin, cx);
                }
            }
        }
    }
}

/// A mark in the viewport, in CSS pixels.
struct Placed {
    left: f64,
    right: f64,
    baseline: f64,
    size: f64,
    color: Hsla,
}

impl Placed {
    fn paint(
        &self,
        kind: FormattingMarkKind,
        window: &mut Window,
        origin: Point<Pixels>,
        cx: &mut App,
    ) {
        let brush = Brush { origin };
        match kind {
            FormattingMarkKind::Space => self.dot(window, origin),
            FormattingMarkKind::Tab => {
                let room = self.size * HEAD / 2.0;
                let end = self.right - room;
                let start = (self.left + room).max(end - self.size * ARROW);
                self.arrow(&brush, window, (start, end));
            }
            FormattingMarkKind::LineBreak => self.back_arrow(&brush, window),
            FormattingMarkKind::PageBreak => {
                self.named_break(MessageKey::EditorCmdPageBreak, window, origin, cx);
            }
            FormattingMarkKind::ColumnBreak => {
                self.named_break(MessageKey::EditorCmdColumnBreak, window, origin, cx);
            }
            kind => {
                if let Some(sign) = sign(kind) {
                    self.sign(sign, window, origin, cx);
                }
            }
        }
    }

    fn middle(&self) -> f64 {
        self.baseline - self.size * MIDDLE
    }

    fn dot(&self, window: &mut Window, origin: Point<Pixels>) {
        self.dot_at((self.left + self.right) / 2.0, window, origin);
    }

    /// A dot with its middle at `x`, at the middle of the text.
    fn dot_at(&self, x: f64, window: &mut Window, origin: Point<Pixels>) {
        let size = (self.size * DOT).max(1.0);
        let place = Rect {
            left: x - size / 2.0,
            top: self.middle() - size / 2.0,
            width: size,
            height: size,
        };
        let round = px(size as f32 / 2.0);
        window.paint_quad(fill(window_bounds(origin, place), self.color).corner_radii(round));
    }

    /// An arrow from the first to the second of `ends` at the middle of the text.
    fn arrow(&self, brush: &Brush, window: &mut Window, (from, to): (f64, f64)) {
        let (y, pen) = (self.middle(), (self.size * PEN).max(1.0));
        let head = self.size * HEAD * (to - from).signum();
        let side = self.size * HEAD;
        brush.line(window, &[(from, y), (to, y)], (pen, self.color));
        let tip = [(to - head, y - side), (to, y), (to - head, y + side)];
        brush.line(window, &tip, (pen, self.color));
    }

    /// The arrow of a line break: down after the text and back to the left.
    fn back_arrow(&self, brush: &Brush, window: &mut Window) {
        let from = self.right + self.size * END_ROOM;
        let to = from + self.size * ARROW;
        let pen = (self.size * PEN).max(1.0);
        let top = self.baseline - self.size * (MIDDLE + ARROW / 2.0);
        brush.line(window, &[(to, top), (to, self.middle())], (pen, self.color));
        self.arrow(brush, window, (to, from));
    }

    /// The name of a page or column break after the text, with a dotted line on each side.
    fn named_break(
        &self,
        name: MessageKey,
        window: &mut Window,
        origin: Point<Pixels>,
        cx: &mut App,
    ) {
        let size = self.size * NAME;
        let name = self.shaped(t(cx, name), size, window);
        let length = self.size * BREAK_LINE;
        let start = self.right + self.size * END_ROOM;
        let after = start + length + f64::from(f32::from(name.width));
        self.dots((start, start + length), window, origin);
        self.write(&name, start + length, window, origin, cx);
        self.dots((after, after + length), window, origin);
    }

    /// A dotted line from the first to the second of `ends`.
    fn dots(&self, (from, to): (f64, f64), window: &mut Window, origin: Point<Pixels>) {
        let step = self.size * BREAK_STEP;
        let mut x = from + step / 2.0;
        while step > 0.0 && x < to - step / 2.0 {
            self.dot_at(x, window, origin);
            x += step;
        }
    }

    /// `text` in the font of the window at `size` and in the color of the marks.
    fn shaped(&self, text: SharedString, size: f64, window: &Window) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(text, px(size as f32), &[run], None)
    }

    /// Paints `line` on the baseline of the mark from `left`.
    fn write(
        &self,
        line: &ShapedLine,
        left: f64,
        window: &mut Window,
        origin: Point<Pixels>,
        cx: &mut App,
    ) {
        let top = self.baseline - f64::from(f32::from(line.ascent));
        let at = Brush { origin }.at((left, top));
        let height = line.ascent + line.descent;
        // A sign that does not paint leaves the page as it is.
        let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
    }

    /// `sign` over the room of its character, or after the text.
    fn sign(&self, sign: &'static str, window: &mut Window, origin: Point<Pixels>, cx: &mut App) {
        let line = self.shaped(SharedString::from(sign), self.size, window);
        let width = f64::from(f32::from(line.width));
        let left = if self.right > self.left {
            (self.left + self.right - width) / 2.0
        } else {
            self.right + self.size * END_ROOM
        };
        self.write(&line, left, window, origin, cx);
    }
}
