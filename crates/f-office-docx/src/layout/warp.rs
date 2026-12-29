//! The text of a text box whose body warps it (`a:prstTxWarp`): its glyphs drawn as filled
//! paths whose ink fills the area between the warp's rails. The box's text is laid out as it
//! is without the warp, and each of its runs gives the outlines of its glyphs at their places
//! on the device ([`WarpedRun`]); the box of the ink of all of them then maps onto the band
//! between the rails, a point its share across that box along each rail and its share down the
//! box of the way from the top rail to the bottom one.

use f_office_drawingml::warp::TextWarp;
use f_office_paint::{FillRule, GlyphRun, Group, Item, PathCommand, PathItem, Point, Rgb};
use f_office_units::{Edges, Length};
use f_office_warnings::Warnings;

use super::text_path::Place;
use crate::floating::TextPathRails;
use crate::grid::Device;

/// One run of the text of a warped text box, as its line draws it on the device: the outlines
/// of its glyphs at their places, the color that fills them, and the run's baseline, by which a
/// line that the box does not show leaves the run out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WarpedRun {
    pub(super) commands: Vec<PathCommand>,
    pub(super) color: Rgb,
    pub(super) baseline: Length,
}

impl WarpedRun {
    /// Moves the run down the page by `dy`.
    pub(super) fn move_down(&mut self, dy: Length) {
        let down = |p: &mut Point| p.y += dy;
        for command in &mut self.commands {
            match command {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => down(p),
                PathCommand::QuadTo(c, p) => {
                    down(c);
                    down(p);
                }
                PathCommand::CubicTo(c, d, p) => {
                    down(c);
                    down(d);
                    down(p);
                }
                PathCommand::Close => {}
            }
        }
        self.baseline += dy;
    }
}

/// The frame of the warp of a box whose text area is `area` on `device`: each edge on its
/// nearest dot, a half up. The text area of a DrawingML box lies inside the inner edge of its
/// outline by its insets, so the warped ink stops half the outline's width inside the box when
/// the insets are zero.
pub(super) fn frame(area: Edges<Length>, device: &Device) -> Edges<Length> {
    Edges {
        left: device.snap(area.left),
        top: device.snap(area.top),
        right: device.snap(area.right),
        bottom: device.snap(area.bottom),
    }
}

/// The items of the runs `runs` of a text box's text that `warp` draws in the frame `frame`
/// ([`frame`]): for each run with an outline, one path of its glyphs' outlines in its color,
/// filled by the even-odd rule, mapped from the box of the ink of all the runs onto the band
/// between the warp's two straight rails. The ink box takes the points of the outlines and the
/// control points of their curves. `None` when the warp has no two straight rails in the frame,
/// or when a point lands beyond the range of a length; no item when the runs have no ink. The
/// reader warned of an adjust value whose formula does not read ([`crate::floating::text_warp`]),
/// so the rails' warnings here are not kept again.
pub(super) fn items(warp: &TextWarp, runs: &[WarpedRun], frame: Edges<Length>) -> Option<Vec<Item>> {
    let Some(ink) = ink_box(runs) else {
        return Some(Vec::new());
    };
    let rails = straight_rails(&warp.rails(frame, &mut Warnings::default())?, frame)?;
    let place = Place::turned(frame, rails, 0)?;
    let across = i128::from((ink.right - ink.left).units());
    let down = i128::from((ink.bottom - ink.top).units());
    if across <= 0 || down <= 0 {
        return Some(Vec::new());
    }
    let point = |p: Point| {
        place.point(
            [i128::from((p.x - ink.left).units()), across],
            [i128::from((ink.bottom - p.y).units()), down],
        )
    };
    runs.iter()
        .filter(|run| !run.commands.is_empty())
        .map(|run| {
            let commands = (run.commands.iter())
                .map(|command| mapped(*command, &point))
                .collect::<Option<Vec<_>>>()?;
            Some(Item::Path(PathItem {
                commands,
                color: run.color,
                fill_rule: FillRule::EvenOdd,
            }))
        })
        .collect()
}

/// The items of the unwarped text `items` of a warped text box as the page keeps them: each
/// glyph run without a fill and without an outline, which output writes as text that shows
/// nothing and carries the text for search and copy, inside the groups that hold it; the other
/// items of the text, such as its fills and lines, are left out.
pub(super) fn hidden_text(items: Vec<Item>) -> Vec<Item> {
    items
        .into_iter()
        .filter_map(|item| match item {
            Item::Glyphs(run) => Some(Item::Glyphs(GlyphRun {
                outline: None,
                filled: false,
                ..run
            })),
            Item::Group(group) => {
                let items = hidden_text(group.items);
                (!items.is_empty()).then(|| Item::Group(Group { items, ..group }))
            }
            Item::Rect(_)
            | Item::Path(_)
            | Item::Gradient(_)
            | Item::Tiling(_)
            | Item::Image(_) => None,
        })
        .collect()
}

/// The command `command` with each of its points mapped by `point`.
fn mapped(command: PathCommand, point: &impl Fn(Point) -> Option<Point>) -> Option<PathCommand> {
    Some(match command {
        PathCommand::MoveTo(p) => PathCommand::MoveTo(point(p)?),
        PathCommand::LineTo(p) => PathCommand::LineTo(point(p)?),
        PathCommand::QuadTo(c, p) => PathCommand::QuadTo(point(c)?, point(p)?),
        PathCommand::CubicTo(c, d, p) => PathCommand::CubicTo(point(c)?, point(d)?, point(p)?),
        PathCommand::Close => PathCommand::Close,
    })
}

/// The box of the points of the outlines of `runs`, with the control points of their curves;
/// `None` when they have no point.
fn ink_box(runs: &[WarpedRun]) -> Option<Edges<Length>> {
    let mut points = runs.iter().flat_map(|run| &run.commands).flat_map(|c| {
        match *c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![p],
            PathCommand::QuadTo(c, p) => vec![c, p],
            PathCommand::CubicTo(c, d, p) => vec![c, d, p],
            PathCommand::Close => Vec::new(),
        }
    });
    let first = points.next()?;
    Some(points.fold(
        Edges {
            left: first.x,
            top: first.y,
            right: first.x,
            bottom: first.y,
        },
        |ink, p| Edges {
            left: ink.left.min(p.x),
            top: ink.top.min(p.y),
            right: ink.right.max(p.x),
            bottom: ink.bottom.max(p.y),
        },
    ))
}

/// The rails `rails`, each a move and one straight line on the page, as rails in the coordinates
/// of `frame` in half-EMUs from its top left corner; `None` unless there are two such rails.
fn straight_rails(rails: &[Vec<PathCommand>], frame: Edges<Length>) -> Option<TextPathRails> {
    let ends = |rail: &Vec<PathCommand>| match rail.as_slice() {
        [PathCommand::MoveTo(start), PathCommand::LineTo(end)] => Some([*start, *end].map(|p| {
            [
                (p.x - frame.left).units(),
                (p.y - frame.top).units(),
            ]
        })),
        _ => None,
    };
    let [top, bottom] = rails else {
        return None;
    };
    Some(TextPathRails::new(
        ends(top)?,
        ends(bottom)?,
        [frame.width().units(), frame.height().units()],
    ))
}

#[cfg(test)]
mod tests;
