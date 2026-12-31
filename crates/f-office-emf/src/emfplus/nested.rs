//! The drawing of an EMF+ image that holds an EMF file (MS-EMFPLUS 2.2.2.27) by
//! `DrawImagePoints`: the nested file plays as a picture of its own, with its canvas in the place
//! that the landing of the source rectangle on the destination gives it.

use f_office_paint::{FillRule, GroupClip};

use crate::geometry::Point;
use crate::player::page_box;
use crate::{Clipped, Drawing, Frame};

use super::EpBudget;
use super::draw::{EpFigure, closed_commands};
use super::image::{EpMetafile, MetafileKind};
use super::read::EpRect;

/// The most metafiles inside one another that the player plays: the image of a metafile in a
/// file that lies this deep fails closed.
pub(super) const MAX_NESTED_METAFILES: usize = 4;

/// The drawings of the EMF or placeable WMF file of `metafile` drawn from `source`, in the units
/// of its canvas, onto the upright rectangle whose top-left, top-right and bottom-left corners on
/// the page are `corners`, cut at that rectangle. For an EMF file the canvas is its frame in its
/// reference device's pixels, one pixel larger across and down; for a placeable WMF file the
/// canvas is the bounding box of its placeable header. The file plays onto the place that the
/// source's landing on the rectangle gives the canvas. `depth` counts the files around the one
/// that draws the image, and `budget` limits the total records and drawings across the play and
/// all of its nested plays. `None` for a destination that is not an upright rectangle of a size,
/// a source of no size, a nest deeper than [`MAX_NESTED_METAFILES`], an exhausted budget, and a
/// nested file that the player does not play whole.
pub(super) fn metafile_drawings(
    metafile: &EpMetafile,
    source: EpRect,
    corners: [Point; 3],
    depth: usize,
    budget: &mut EpBudget,
) -> Option<Vec<Drawing>> {
    if depth + 1 >= MAX_NESTED_METAFILES {
        return None;
    }
    budget.take_nested_play()?;
    let [top_left, top_right, bottom_left] = corners;
    let (width, height) = (top_right.x - top_left.x, bottom_left.y - top_left.y);
    let (rise, lean) = (top_right.y - top_left.y, bottom_left.x - top_left.x);
    let sized = width > 0.0 && height > 0.0 && source.w > 0.0 && source.h > 0.0;
    if !(rise == 0.0 && lean == 0.0 && sized) {
        return None;
    }
    let (left, top, span_x, span_y) = match metafile.kind {
        MetafileKind::Emf => {
            let canvas = super::canvas_header(&metafile.file)?.frame;
            (
                canvas.left,
                canvas.top,
                canvas.right - canvas.left,
                canvas.bottom - canvas.top,
            )
        }
        MetafileKind::WmfPlaceable => {
            let placed = crate::wmf::placeable_size(&metafile.file)?;
            (
                f64::from(placed.left),
                f64::from(placed.top),
                f64::from(placed.across),
                f64::from(placed.down),
            )
        }
    };
    let (across, down) = (width / source.w, height / source.h);
    let place = page_box(
        top_left.x + (left - source.x) * across,
        top_left.y + (top - source.y) * down,
        span_x * across,
        span_y * down,
    )?;
    let frame = Frame {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
    };
    let drawings = match metafile.kind {
        MetafileKind::Emf => super::play_canvas(&metafile.file, frame, depth + 1, budget)?.value,
        MetafileKind::WmfPlaceable => {
            let played = crate::wmf::play_wmf(&metafile.file, frame)?.value;
            budget.take_drawings(played.len())?;
            played
        }
    };
    let figure = EpFigure {
        points: vec![
            top_left,
            top_right,
            Point::new(top_right.x, bottom_left.y),
            bottom_left,
        ],
        closed: true,
    };
    Some(vec![Drawing::Clipped(Clipped {
        clip: GroupClip {
            commands: closed_commands(&[figure])?,
            fill_rule: FillRule::NonZero,
        },
        drawings,
    })])
}
