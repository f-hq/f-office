//! The text of a text box whose body warps it (`a:prstTxWarp`): its glyphs drawn as filled
//! paths, stroked along their outlines when the text has an outline, whose ink fills the area
//! between the warp's rails. The box's text is laid out as it is without the warp, and each of
//! its runs gives the outlines of its glyphs at their places on the device ([`WarpedRun`]); the
//! box of the ink of all of them then maps onto the band between the rails, a point its share
//! across that box along each rail and its share down the box of the way from the top rail to
//! the bottom one.

use f_office_drawingml::effect::{ShadowColor, ShadowOffset};
use f_office_drawingml::warp::TextWarp;
use f_office_paint::{
    FillRule, GlyphRun, Group, Item, Outline, PathCommand, PathItem, Point, Rgb, fill_commands,
};
use f_office_units::{Edges, Length};
use f_office_warnings::Warnings;

use super::decisions::nearest_twip_half_down;
use super::shadow::stroked_picture;
use super::text_path::{Place, outline_stroke};
use crate::floating::TextPathRails;
use crate::grid::Device;
use crate::text::{DrawnShadow, ShadowForm};

/// One run of the text of a warped text box, as its line draws it on the device: the outlines
/// of its glyphs at their places, the color that fills them, the line along them and the shadow
/// that they cast, and the run's baseline, by which a line that the box does not show leaves the
/// run out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WarpedRun {
    pub(super) commands: Vec<PathCommand>,
    /// The color that fills the glyphs, or none for text without a fill.
    pub(super) fill: Option<Rgb>,
    /// The line along the glyphs' outlines, over their fill, or none.
    pub(super) outline: Option<Outline>,
    /// The shadow that the glyphs cast, before their fill, or none.
    pub(super) shadow: Option<DrawnShadow>,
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

/// The frame of the warp of a box whose edges are `edges` and whose text keeps `pads` inside
/// them, on `device`: each edge on its nearest whole twip, then inside it by its pad rounded to
/// the nearest whole twip, an exact half twip down, then on its nearest dot, a half up. The pad
/// of a DrawingML box is its inset with half its outline's width, so the warped ink stops half
/// the outline's width inside the box when the insets are zero.
pub(super) fn frame(edges: Edges<Length>, pads: Edges<Length>, device: &Device) -> Edges<Length> {
    let edges = edges.map(|edge| edge.nearest_whole(Length::UNITS_PER_TWIP));
    let pads = pads.map(nearest_twip_half_down);
    Edges {
        left: device.snap(edges.left + pads.left),
        top: device.snap(edges.top + pads.top),
        right: device.snap(edges.right - pads.right),
        bottom: device.snap(edges.bottom - pads.bottom),
    }
}

/// The items of the runs `runs` of a text box's text that `warp` draws in the frame `frame`
/// ([`frame`]): for each run with glyph outlines, the shadow that they cast ([`shadow_item`]),
/// one path of them in its fill's color, filled by the even-odd rule, and over it the outline of
/// the stroke of its line along them, each
/// half the line's width thick on both sides with round ends and joins, all mapped from the box
/// of the ink of all the runs onto the band between the warp's two straight rails. The paths
/// are the outlines as output draws them, each quadratic curve as its cubic curve
/// ([`fill_commands`]); the ink box takes their points and the control points of their curves,
/// and the line keeps its width as written. `None` when the warp has no two straight rails in
/// the frame, or when a point lands beyond the range of a length; no item when the runs have no
/// ink. The reader warned of an adjust value whose formula does not read
/// ([`crate::floating::text_warp`]), so the rails' warnings here are not kept again.
pub(super) fn items(
    warp: &TextWarp,
    runs: &[WarpedRun],
    frame: Edges<Length>,
) -> Option<Vec<Item>> {
    let outlines: Vec<Vec<PathCommand>> = (runs.iter())
        .map(|run| fill_commands(&run.commands))
        .collect();
    let Some(ink) = ink_box(&outlines) else {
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
    let mut drawn = Vec::new();
    for (run, outline) in runs.iter().zip(&outlines) {
        let commands = (outline.iter())
            .map(|command| mapped(*command, &point))
            .collect::<Option<Vec<_>>>()?;
        drawn.extend(run_items(run, commands));
    }
    Some(drawn)
}

/// The items of the run `run` whose glyphs' outlines, warped, are `commands`: the shadow that
/// they cast ([`shadow_item`]), the outlines filled in the run's fill color by the even-odd
/// rule, and over them the outline of the stroke of the run's line along them, half its width
/// thick on each side with round ends and joins, filled in its color by the nonzero rule; none
/// when the run has no outline.
fn run_items(run: &WarpedRun, commands: Vec<PathCommand>) -> Vec<Item> {
    if commands.is_empty() {
        return Vec::new();
    }
    let shadow = run.shadow.and_then(|shadow| shadow_item(&commands, shadow));
    let stroke = run.outline.map(|line| {
        Item::Path(PathItem {
            commands: outline_stroke(&commands, line.width.div_round(2)),
            color: line.color,
            fill_rule: FillRule::NonZero,
        })
    });
    let fill = run.fill.map(|color| {
        Item::Path(PathItem {
            commands,
            color,
            fill_rule: FillRule::EvenOdd,
        })
    });
    shadow.into_iter().chain(fill).chain(stroke).collect()
}

/// The shadow `shadow` that warped glyphs whose outlines are `commands` cast: a sharp shadow of
/// paths as the outlines moved by its offset and filled in its color, and a shadow of a picture
/// as the effect picture of the outlines, stroked by the text outline's width, moved, blurred
/// and in its color at its opacity ([`stroked_picture`]), each by the even-odd rule of the
/// glyphs' fill. `None` when the picture has no place.
fn shadow_item(commands: &[PathCommand], shadow: DrawnShadow) -> Option<Item> {
    match shadow.form {
        ShadowForm::Paths => {
            let mut moved = commands.to_vec();
            for p in moved.iter_mut().flat_map(PathCommand::points_mut) {
                p.x += shadow.across;
                p.y += shadow.down;
            }
            Some(Item::Path(PathItem {
                commands: moved,
                color: shadow.color,
                fill_rule: FillRule::EvenOdd,
            }))
        }
        ShadowForm::Picture {
            blur,
            opacity,
            outline_width,
        } => stroked_picture(
            commands,
            FillRule::EvenOdd,
            outline_width,
            ShadowOffset {
                across: shadow.across,
                down: shadow.down,
            },
            blur,
            ShadowColor {
                rgb: shadow.color,
                opacity,
            },
        ),
    }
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

/// The box of the points of the outlines `outlines`, with the control points of their curves;
/// `None` when they have no point.
fn ink_box(outlines: &[Vec<PathCommand>]) -> Option<Edges<Length>> {
    let mut points = outlines.iter().flatten().flat_map(|c| match *c {
        PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![p],
        PathCommand::QuadTo(c, p) => vec![c, p],
        PathCommand::CubicTo(c, d, p) => vec![c, d, p],
        PathCommand::Close => Vec::new(),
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
        [PathCommand::MoveTo(start), PathCommand::LineTo(end)] => {
            Some([*start, *end].map(|p| [(p.x - frame.left).units(), (p.y - frame.top).units()]))
        }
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
