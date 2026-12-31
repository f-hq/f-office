//! The drawing of the controls of a table over the pages, in the editor's palette: the move
//! handle, a square with a four-headed arrow; the resize handle, an empty square; the inserter
//! under the pointer, a circle with a plus and a double line along its line of the table; and
//! during a drag of a handle the dashed outline of the table's new box.

use f_office_docs::Rect;
use gpui::{
    BorderStyle, Corners, Edges, Hsla, PathBuilder, Pixels, Point, Window, point, px, quad,
};

use super::Control;
use crate::theme::{Palette, size};
use crate::viewport::paint::window_bounds;

/// The width of the lines of the handles and of their icons, in CSS pixels.
const LINE: f64 = 1.0;

/// How far an arm of the four-headed arrow reaches from the handle's middle, in CSS pixels.
const ARM: f64 = 5.0;

/// The length and the half width of a head of the four-headed arrow, in CSS pixels.
const HEAD: (f64, f64) = (2.5, 2.0);

/// How far an arm of the inserter's plus reaches from the circle's middle, in CSS pixels.
const PLUS: f64 = 3.5;

/// The gap between the two lines of an inserter's double line, in CSS pixels.
const DOUBLE_GAP: f64 = 1.0;

/// The inserter under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InserterDrawing {
    /// The box of its circle.
    pub(crate) circle: Rect,
    /// Its line of the table, a box of no height for a row line or of no width for a column
    /// line.
    pub(crate) line: Rect,
    /// Whether its line runs across the table, between rows.
    pub(crate) across: bool,
}

/// What the pages show of the controls of a table, in the viewport's CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TableControlsDrawing {
    /// The box of the move handle.
    pub(crate) move_handle: Rect,
    /// The box of the resize handle.
    pub(crate) resize_handle: Rect,
    /// The control under the pointer, which shows the fill of a control under the pointer.
    pub(crate) hot: Option<Control>,
    /// The inserter under the pointer.
    pub(crate) inserter: Option<InserterDrawing>,
    /// The table's box after the drag of a handle, while the drag lasts.
    pub(crate) outline: Option<Rect>,
}

impl TableControlsDrawing {
    /// Paints it over the pages of a viewport whose top left corner is `origin`, in the colors
    /// of `palette`.
    pub(crate) fn paint(&self, window: &mut Window, origin: Point<Pixels>, palette: &Palette) {
        let brush = Brush { origin };
        let (ink, accent) = (palette.ink.hsla(), palette.accent.hsla());
        let fill_of = |hot: bool| {
            if hot {
                palette.hover.hsla()
            } else {
                palette.panel.hsla()
            }
        };
        let border = palette.muted.hsla();
        if let Some(outline) = self.outline {
            window.paint_quad(gpui::outline(
                window_bounds(origin, outline),
                border,
                BorderStyle::Dashed,
            ));
        }
        let corner = Corners::all(px(size::SMALL_RADIUS));
        let width = Edges::all(px(LINE as f32));
        for (place, hot) in [
            (self.move_handle, self.hot == Some(Control::Move)),
            (self.resize_handle, self.hot == Some(Control::Resize)),
        ] {
            window.paint_quad(quad(
                window_bounds(origin, place),
                corner,
                fill_of(hot),
                width,
                border,
                BorderStyle::Solid,
            ));
        }
        brush.four_arrows(window, middle(self.move_handle), ink);
        if let Some(inserter) = self.inserter {
            brush.double_line(window, &inserter, accent);
            let circle = window_bounds(origin, inserter.circle);
            window.paint_quad(quad(
                circle,
                Corners::all(circle.size.width / 2.0),
                palette.panel.hsla(),
                width,
                accent,
                BorderStyle::Solid,
            ));
            let (x, y) = middle(inserter.circle);
            brush.line(window, &[(x - PLUS, y), (x + PLUS, y)], accent);
            brush.line(window, &[(x, y - PLUS), (x, y + PLUS)], accent);
        }
    }
}

/// The middle of `place`.
fn middle(place: Rect) -> (f64, f64) {
    (
        place.left + place.width / 2.0,
        place.top + place.height / 2.0,
    )
}

/// Paints paths in the viewport whose top left corner is `origin`.
struct Brush {
    origin: Point<Pixels>,
}

impl Brush {
    fn at(&self, (x, y): (f64, f64)) -> Point<Pixels> {
        point(self.origin.x + px(x as f32), self.origin.y + px(y as f32))
    }

    /// The line through `places`, [`LINE`] wide.
    fn line(&self, window: &mut Window, places: &[(f64, f64)], color: Hsla) {
        let mut builder = PathBuilder::stroke(px(LINE as f32));
        for (index, place) in places.iter().enumerate() {
            if index == 0 {
                builder.move_to(self.at(*place));
            } else {
                builder.line_to(self.at(*place));
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }

    /// The area inside `places`.
    fn area(&self, window: &mut Window, places: &[(f64, f64)], color: Hsla) {
        let mut builder = PathBuilder::fill();
        for (index, place) in places.iter().enumerate() {
            if index == 0 {
                builder.move_to(self.at(*place));
            } else {
                builder.line_to(self.at(*place));
            }
        }
        builder.close();
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }

    /// The four-headed arrow of the move handle around `(x, y)`: two crossed lines, each end
    /// with a head.
    fn four_arrows(&self, window: &mut Window, (x, y): (f64, f64), color: Hsla) {
        let (length, half) = HEAD;
        self.line(window, &[(x - ARM, y), (x + ARM, y)], color);
        self.line(window, &[(x, y - ARM), (x, y + ARM)], color);
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let tip = (x + dx * (ARM + 0.5), y + dy * (ARM + 0.5));
            let base = (tip.0 - dx * length, tip.1 - dy * length);
            self.area(
                window,
                &[
                    tip,
                    (base.0 - dy * half, base.1 - dx * half),
                    (base.0 + dy * half, base.1 + dx * half),
                ],
                color,
            );
        }
    }

    /// The double line of `inserter` along its line of the table.
    fn double_line(&self, window: &mut Window, inserter: &InserterDrawing, color: Hsla) {
        let line = inserter.line;
        let offset = (DOUBLE_GAP + LINE) / 2.0;
        for side in [-offset, offset] {
            let ends = if inserter.across {
                [
                    (line.left, line.top + side),
                    (line.left + line.width, line.top + side),
                ]
            } else {
                [
                    (line.left + side, line.top),
                    (line.left + side, line.top + line.height),
                ]
            };
            self.line(window, &ends, color);
        }
    }
}
