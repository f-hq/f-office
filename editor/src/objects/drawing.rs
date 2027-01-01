//! The drawing of the selected object over the pages, as Word draws it: the frame, its eight
//! round handles and the turn handle over it; while a drag lasts the object at its new place;
//! and in the crop mode the whole picture with its cut parts shaded and the black handles of
//! the crop.

use std::f64::consts::PI;
use std::sync::Arc;

use f_office_docs::Rect;
use f_office_fonts::FontDb;
use f_office_paint::Page;
use gpui::{
    Bounds, ContentMask, Corners, Hsla, Pixels, Point, RenderImage, Window, black, fill, px, rgb,
    white,
};

use super::TURN_STEM;
use super::geometry::{Frame, Handle, Place};
use crate::theme::LIGHT;
use crate::viewport::image_of_page;
use crate::viewport::paint::{Brush, PageImage, PagePaint, paint_page_image, window_bounds};

/// The gray of the frame, of the ring of a handle and of the turn handle.
const FRAME_GRAY: u32 = 0x0066_6666;

/// The side of a round handle, in CSS pixels.
const HANDLE_SIDE: f64 = 10.0;

/// The width of the ring of a round handle, in CSS pixels.
const HANDLE_RING: f64 = 1.5;

/// The radius of the turning arrow of the turn handle, in CSS pixels.
const TURN_RADIUS: f64 = 7.0;

/// The width of the line of the turning arrow, in CSS pixels.
const TURN_LINE: f64 = 2.0;

/// The length of an arm of a crop handle at a corner, and of the bar at a side's middle, in CSS
/// pixels.
const CROP_ARM: f64 = 22.0;

/// The thickness of a crop handle, in CSS pixels.
const CROP_THICK: f64 = 5.0;

/// The shade over the parts of a picture that its crop cuts off, and its opacity.
const CROP_SHADE: (u32, f32) = (0x0040_4040, 0.65);

/// The opacity of the white over an object that a drag moves, which lets it look lighter than the
/// object at its place.
const GHOST_VEIL: f32 = 0.3;

/// The blue of the anchor beside the paragraph that holds a floating object.
const ANCHOR_BLUE: u32 = 0x0000_78D4;

/// The height of the anchor, in CSS pixels.
const ANCHOR_HEIGHT: f64 = 14.0;

/// The distance of the anchor's middle from the text at its right, in CSS pixels.
const ANCHOR_GAP: f64 = 16.0;

/// The width of the line of an outline that the text follows, in CSS pixels.
const OUTLINE_LINE: f64 = 1.0;

/// The side of the square at a corner of that outline, in CSS pixels.
const OUTLINE_CORNER: f64 = 6.0;

/// The object of a page at its new place while a drag lasts.
#[derive(Clone)]
pub(crate) struct Ghost {
    /// What shows the object's page.
    pub(crate) image: PageImage,
    /// The page's box.
    pub(crate) page: Rect,
    /// The object's box on the page.
    pub(crate) from: Rect,
    /// Its box now.
    pub(crate) to: Rect,
}

/// The crop mode of the selected picture.
#[derive(Clone)]
pub(crate) struct CropDrawing {
    /// The frame of the whole picture.
    pub(crate) whole: Frame,
    /// The whole picture's drawing and its box.
    pub(crate) picture: Option<(Arc<RenderImage>, Rect)>,
}

/// What the pages show over the selected object, in the viewport's CSS pixels.
#[derive(Clone)]
pub(crate) struct ObjectDrawing {
    /// The object's frame, or in the crop mode the frame of the part that stays.
    pub(crate) frame: Frame,
    /// The crop mode, while it is on.
    pub(crate) crop: Option<CropDrawing>,
    /// The corners of the outline that the text follows, while its edit is on.
    pub(crate) outline: Option<Vec<Place>>,
    /// The frames of the other selected objects.
    pub(crate) others: Vec<Frame>,
    /// Whether the frame has its handles.
    pub(crate) handles: bool,
    /// Whether it has the turn handle.
    pub(crate) turns: bool,
    /// The object at its new place while a drag lasts.
    pub(crate) ghost: Option<Ghost>,
    /// Where in the text the release puts an object in line.
    pub(crate) drop: Option<Rect>,
    /// The left end of the first line of the paragraph that holds a floating object.
    pub(crate) anchor: Option<Rect>,
}

impl ObjectDrawing {
    /// Paints it over the pages of a viewport whose top left corner is `origin`; `caret` is the
    /// color of the drop's place in the text.
    pub(crate) fn paint(&self, window: &mut Window, origin: Point<Pixels>, caret: Hsla) {
        let brush = Brush { origin };
        if let Some(crop) = &self.crop {
            self.paint_crop(crop, &brush, window);
            return;
        }
        if let Some(corners) = &self.outline {
            paint_outline(corners, &brush, window);
            return;
        }
        if let Some(ghost) = &self.ghost {
            ghost.paint(origin, window);
        }
        if let Some(line) = self.anchor {
            paint_anchor(line, &brush, window);
        }
        let gray: Hsla = rgb(FRAME_GRAY).into();
        brush.outline(window, &self.frame, gray);
        for other in &self.others {
            brush.outline(window, other, gray);
        }
        if self.turns {
            self.paint_turn_handle(&brush, gray, window);
        }
        if self.handles {
            for handle in Handle::ALL {
                brush.knob(window, self.frame.handle(handle), gray);
            }
        }
        if let Some(drop) = self.drop {
            window.paint_quad(fill(
                window_bounds(origin, Rect { width: 2.0, ..drop }),
                caret,
            ));
        }
    }

    /// Paints the stem and the turning arrow of the turn handle, which turn with the frame.
    fn paint_turn_handle(&self, brush: &Brush, color: Hsla, window: &mut Window) {
        let frame = &self.frame;
        let top = -frame.size.1 / 2.0;
        let middle = top - TURN_STEM;
        brush.line(
            window,
            &[
                frame.out((0.0, top)),
                frame.out((0.0, middle + TURN_RADIUS + 4.0)),
            ],
            (1.0, color),
        );
        // The arrow runs clockwise over three quarters of a turn, from the upper left.
        let (from, sweep) = (-0.75 * PI, 1.6 * PI);
        let on = |angle: f64, radius: f64| {
            frame.out((radius * angle.cos(), middle + radius * angle.sin()))
        };
        let arc: Vec<Place> = (0..=24)
            .map(|step| on(from + sweep * f64::from(step) / 24.0, TURN_RADIUS))
            .collect();
        brush.line(window, &arc, (TURN_LINE, color));
        let end = from + sweep;
        brush.area(
            window,
            &[
                on(end - 0.1, TURN_RADIUS - 4.5),
                on(end - 0.1, TURN_RADIUS + 4.5),
                on(end + 0.75, TURN_RADIUS),
            ],
            color,
        );
    }

    /// Paints the crop mode: the whole picture, the shade over the parts that go, and the
    /// handles of the part that stays.
    fn paint_crop(&self, crop: &CropDrawing, brush: &Brush, window: &mut Window) {
        if let Some((image, place)) = &crop.picture {
            let bounds = window_bounds(brush.origin, *place);
            // A failed upload leaves the picture as the page shows it.
            let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
        }
        let (shade, opacity) = CROP_SHADE;
        let shade = Hsla::from(rgb(shade)).opacity(opacity);
        for part in cut_parts(&crop.whole, &self.frame) {
            brush.area(window, &part, shade);
        }
        let gray: Hsla = rgb(FRAME_GRAY).into();
        brush.outline(window, &crop.whole, gray);
        for handle in Handle::ALL {
            for bar in crop_handle(&self.frame, handle) {
                // A white edge keeps the black handle apart from a dark picture.
                brush.area(window, &corners_of(&self.frame, grown(bar)), white());
                brush.area(window, &corners_of(&self.frame, bar), black());
            }
        }
    }
}

/// Paints the closed outline of `corners` as a thin red line with a black square at each corner.
/// The pages are white in both themes, so both colors are those of the light one.
fn paint_outline(corners: &[Place], brush: &Brush, window: &mut Window) {
    let closed: Vec<Place> = corners.iter().chain(corners.first()).copied().collect();
    let line = (OUTLINE_LINE, LIGHT.negative.hsla());
    brush.line(window, &closed, line);
    for (left, top) in corners {
        let square = Rect {
            left: left - OUTLINE_CORNER / 2.0,
            top: top - OUTLINE_CORNER / 2.0,
            width: OUTLINE_CORNER,
            height: OUTLINE_CORNER,
        };
        window.paint_quad(fill(window_bounds(brush.origin, square), LIGHT.ink.hsla()));
    }
}

impl Ghost {
    /// Paints the object's part of its page, stretched to its new box.
    fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        if self.from.width <= 0.0 || self.from.height <= 0.0 {
            return;
        }
        let across = self.to.width / self.from.width;
        let down = self.to.height / self.from.height;
        let moved = |rect: Rect| Rect {
            left: self.to.left + (rect.left - self.from.left) * across,
            top: self.to.top + (rect.top - self.from.top) * down,
            width: rect.width * across,
            height: rect.height * down,
        };
        let image = match &self.image {
            PageImage::Drawing { strips, place } => PageImage::Drawing {
                strips: strips.clone(),
                place: moved(*place),
            },
            PageImage::Preview(image) => PageImage::Preview(image.clone()),
        };
        let page = PagePaint {
            part: self.page,
            place: moved(self.page),
            image: Some(image),
        };
        let mask = ContentMask {
            bounds: window_bounds(origin, self.to),
        };
        window.with_content_mask(Some(mask), |window| {
            paint_page_image(window, origin, &page);
            window.paint_quad(fill(
                window_bounds(origin, self.to),
                white().opacity(GHOST_VEIL),
            ));
        });
    }
}

/// Paints the anchor in the margin beside `line`, the left end of a line of text: a ring, a stem
/// with a stock, and the arms.
fn paint_anchor(line: Rect, brush: &Brush, window: &mut Window) {
    let blue: Hsla = rgb(ANCHOR_BLUE).into();
    let middle = line.left - ANCHOR_GAP;
    let top = line.top + (line.height - ANCHOR_HEIGHT) / 2.0;
    let at = |across: f64, down: f64| (middle + across, top + down);
    let arc = |(across, down): Place, radius: f64, (from, to): (f64, f64)| -> Vec<Place> {
        (0..=16)
            .map(|step| from + (to - from) * f64::from(step) / 16.0)
            .map(|angle| at(across + radius * angle.cos(), down + radius * angle.sin()))
            .collect()
    };
    let pen = (1.5, blue);
    brush.line(window, &arc((0.0, 2.0), 1.75, (0.0, 2.0 * PI)), pen);
    brush.line(window, &[at(0.0, 3.75), at(0.0, ANCHOR_HEIGHT - 0.5)], pen);
    brush.line(window, &[at(-3.0, 5.5), at(3.0, 5.5)], pen);
    brush.line(window, &arc((0.0, 7.75), 5.5, (0.05 * PI, 0.95 * PI)), pen);
}

/// The corners of the box `local` of `frame`, given from the frame's middle along its sides, on
/// the page in the order of their drawing.
fn corners_of(frame: &Frame, local: Rect) -> [Place; 4] {
    [
        (local.left, local.top),
        (local.right(), local.top),
        (local.right(), local.bottom()),
        (local.left, local.bottom()),
    ]
    .map(|corner| frame.out(corner))
}

/// `bar` with an edge of one pixel around it.
fn grown(bar: Rect) -> Rect {
    Rect {
        left: bar.left - 1.0,
        top: bar.top - 1.0,
        width: bar.width + 2.0,
        height: bar.height + 2.0,
    }
}

/// The parts of the picture `whole` outside `kept`, which turned as it did: above and below it
/// over the whole width, and at its left and right.
fn cut_parts(whole: &Frame, kept: &Frame) -> Vec<[Place; 4]> {
    let all = Rect {
        left: -whole.size.0 / 2.0,
        top: -whole.size.1 / 2.0,
        width: whole.size.0,
        height: whole.size.1,
    };
    let middle = whole.local(kept.middle);
    let left = (middle.0 - kept.size.0 / 2.0).max(all.left);
    let right = (middle.0 + kept.size.0 / 2.0).min(all.right());
    let top = (middle.1 - kept.size.1 / 2.0).max(all.top);
    let bottom = (middle.1 + kept.size.1 / 2.0).min(all.bottom());
    let part = |left: f64, top: f64, right: f64, bottom: f64| Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    };
    [
        part(all.left, all.top, all.right(), top),
        part(all.left, bottom, all.right(), all.bottom()),
        part(all.left, top, left, bottom),
        part(right, top, all.right(), bottom),
    ]
    .into_iter()
    .filter(|part| part.width > 0.0 && part.height > 0.0)
    .map(|part| corners_of(whole, part))
    .collect()
}

/// The bars of the crop handle `handle` of `frame`, inside it, from its middle along its sides:
/// two arms at a corner and one bar at a side's middle.
fn crop_handle(frame: &Frame, handle: Handle) -> Vec<Rect> {
    let half = (frame.size.0 / 2.0, frame.size.1 / 2.0);
    // The arms of a small picture leave room between them.
    let arm = |side: f64| CROP_ARM.min(side / 3.0);
    let start = |along: i8, half: f64, length: f64| match along {
        -1 => -half,
        1 => half - length,
        _ => -length / 2.0,
    };
    let bar = |width: f64, height: f64| Rect {
        left: start(handle.x, half.0, width),
        top: start(handle.y, half.1, height),
        width,
        height,
    };
    let across = bar(arm(frame.size.0), CROP_THICK);
    let down = bar(CROP_THICK, arm(frame.size.1));
    if handle.is_corner() {
        vec![across, down]
    } else if handle.x == 0 {
        vec![across]
    } else {
        vec![down]
    }
}

/// The marks of a selected picture or shape.
impl Brush {
    /// The outline of `frame`, one pixel wide.
    fn outline(&self, window: &mut Window, frame: &Frame, color: Hsla) {
        if frame.turn == 0.0 {
            let place = window_bounds(self.origin, frame.upright());
            window.paint_quad(gpui::outline(place, color, gpui::BorderStyle::Solid));
            return;
        }
        let half = (frame.size.0 / 2.0, frame.size.1 / 2.0);
        let mut corners = corners_of(
            frame,
            Rect {
                left: -half.0,
                top: -half.1,
                width: frame.size.0,
                height: frame.size.1,
            },
        )
        .to_vec();
        corners.extend(corners.first().copied());
        self.line(window, &corners, (1.0, color));
    }

    /// A round white handle with a ring of `color` at `place`.
    fn knob(&self, window: &mut Window, place: Place, color: Hsla) {
        let bounds: Bounds<Pixels> = window_bounds(
            self.origin,
            Rect {
                left: place.0 - HANDLE_SIDE / 2.0,
                top: place.1 - HANDLE_SIDE / 2.0,
                width: HANDLE_SIDE,
                height: HANDLE_SIDE,
            },
        );
        window.paint_quad(gpui::quad(
            bounds,
            px(HANDLE_SIDE as f32 / 2.0),
            white(),
            px(HANDLE_RING as f32),
            color,
            gpui::BorderStyle::Solid,
        ));
    }
}

/// The drawing of `page` at `dpi` pixels per inch, clear outside `inside`, a frame in points of
/// the page; none when it cannot be drawn.
pub(crate) fn image_within(
    page: &Page,
    fonts: &FontDb,
    dpi: u32,
    inside: Frame,
) -> Option<Arc<RenderImage>> {
    let scale = 72.0 / f64::from(dpi);
    image_of_page(page, fonts, dpi, |x, y| {
        inside.holds(((f64::from(x) + 0.5) * scale, (f64::from(y) + 0.5) * scale))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(rect: (f64, f64, f64, f64), turn: f64) -> Frame {
        let (left, top, width, height) = rect;
        Frame::of(
            Rect {
                left,
                top,
                width,
                height,
            },
            turn,
        )
    }

    #[test]
    fn the_shade_covers_the_picture_but_for_the_part_that_stays() {
        let whole = frame((0.0, 0.0, 100.0, 80.0), 0.0);
        let kept = frame((20.0, 10.0, 50.0, 40.0), 0.0);
        let area = |part: &[Place; 4]| (part[2].0 - part[0].0) * (part[2].1 - part[0].1);
        let parts = cut_parts(&whole, &kept);
        assert_eq!(parts.len(), 4);
        assert_eq!(parts.iter().map(area).sum::<f64>(), 8000.0 - 2000.0);
        assert!(cut_parts(&whole, &whole).is_empty());
    }

    #[test]
    fn the_crop_handles_lie_inside_the_part_that_stays() {
        let kept = frame((0.0, 0.0, 200.0, 100.0), 0.0);
        let count: usize = Handle::ALL
            .into_iter()
            .map(|handle| crop_handle(&kept, handle).len())
            .sum();
        assert_eq!(count, 4 * 2 + 4);
        for handle in Handle::ALL {
            for bar in crop_handle(&kept, handle) {
                assert!(bar.left >= -100.0 && bar.right() <= 100.0, "{bar:?}");
                assert!(bar.top >= -50.0 && bar.bottom() <= 50.0, "{bar:?}");
            }
        }
    }
}
