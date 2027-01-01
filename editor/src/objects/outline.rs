//! The edit of the outline that the text follows around a drawing whose wrap is tight or through
//! (**Wrap point**), as Word's Edit Wrap Points does it: a thin red line with a black square at
//! each corner. A drag of a corner moves it, a drag of the line between two corners makes a new
//! one there, a press of a corner with Ctrl takes it away, and Escape goes back to the text. Each
//! of them is one undo step.

use std::f64::consts::FRAC_PI_4;

use f_office_docs::Rect;
use gpui::{Context, CursorStyle, Modifiers};

use super::geometry::{Frame, Place};
use super::{DRAG_START, EDGE_REACH, HANDLE_REACH, frame_of};
use crate::contract::{
    EditorCommand, ObjectAction, ObjectChange, ObjectWrap, PlacedObject, WrapPoint,
};
use crate::view::EditorView;

/// The width and the height of a drawing in the units of its wrap points.
const WHOLE: f64 = 21_600.0;

/// The fewest corners of an outline.
const FEWEST: usize = 3;

/// The edit of the outline of the selected object, while it is on.
#[derive(Clone, Debug, Default)]
pub(super) struct OutlineMode {
    drag: Option<OutlineDrag>,
}

impl OutlineMode {
    pub(super) const fn drags(&self) -> bool {
        self.drag.is_some()
    }
}

/// A drag of a corner.
#[derive(Clone, Debug)]
struct OutlineDrag {
    /// The corners now.
    points: Vec<WrapPoint>,
    /// Which one the drag moves.
    index: usize,
    /// Where the press was, in the viewport's CSS pixels.
    pressed: Place,
    /// How far the corner lies from the press, in points of the page.
    off: Place,
    page: usize,
    moves: bool,
}

/// What of an outline lies under a point.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// The corner of this index.
    Corner(usize),
    /// The line from the corner of this index to the next one, at this place.
    Line(usize, Place),
}

/// The frame on which the corners of the outline of `object` count, in points of its page: the
/// pages let the text flow around the frame before its turn, and around the lying frame of an
/// object that a turn lays on its side.
fn outline_frame(object: &PlacedObject) -> Frame {
    let frame = frame_of(object);
    let (across, down) = (frame.turn.to_radians().cos(), frame.turn.to_radians().sin());
    let lies = down.abs() > FRAC_PI_4.sin() && across.abs() < FRAC_PI_4.cos();
    let size = if lies {
        (frame.size.1, frame.size.0)
    } else {
        frame.size
    };
    Frame {
        size,
        turn: 0.0,
        ..frame
    }
}

/// The place of `point` on `frame`.
fn place_of(frame: &Frame, point: WrapPoint) -> Place {
    let share = |at: i64, side: f64| (at as f64 / WHOLE - 0.5) * side;
    frame.out((share(point.x, frame.size.0), share(point.y, frame.size.1)))
}

/// The point of the outline at `place` of `frame`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a place on a page lies far inside the range of a wrap point"
)]
fn point_at(frame: &Frame, place: Place) -> WrapPoint {
    let local = frame.local(place);
    let share = |at: f64, side: f64| ((at / side + 0.5) * WHOLE).round() as i64;
    WrapPoint {
        x: share(local.0, frame.size.0),
        y: share(local.1, frame.size.1),
    }
}

/// The place nearest to `at` on the line from `start` to `end`, and how far `at` lies from it.
fn nearest_on(start: Place, end: Place, at: Place) -> (Place, f64) {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let length = dx * dx + dy * dy;
    let share = if length > 0.0 {
        (((at.0 - start.0) * dx + (at.1 - start.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let near = (start.0 + share * dx, start.1 + share * dy);
    (near, (near.0 - at.0).hypot(near.1 - at.1))
}

/// The part of the closed outline of the corners `places` under `at`: a corner before a line,
/// and the nearest of each.
fn part_at(places: &[Place], at: Place) -> Option<Part> {
    let away = |place: &Place| (place.0 - at.0).hypot(place.1 - at.1);
    let corner = places
        .iter()
        .enumerate()
        .map(|(index, place)| (index, away(place)))
        .filter(|(_, away)| *away <= HANDLE_REACH)
        .min_by(|one, other| one.1.total_cmp(&other.1));
    if let Some((index, _)) = corner {
        return Some(Part::Corner(index));
    }
    let ends = places.iter().skip(1).chain(places.first());
    places
        .iter()
        .zip(ends)
        .enumerate()
        .map(|(index, (start, end))| (index, nearest_on(*start, *end, at)))
        .filter(|(_, (_, away))| *away <= EDGE_REACH)
        .min_by(|one, other| one.1.1.total_cmp(&other.1.1))
        .map(|(index, (near, _))| Part::Line(index, near))
}

impl EditorView {
    /// Whether the edit of the outline of the selected object is on. A change of its wrap to one
    /// without an outline, as an undo can make, ends it.
    pub(crate) fn edits_outline(&self) -> bool {
        self.objects.outline.is_some()
            && self
                .selected_object()
                .is_some_and(|(_, object)| has_outline(&object))
    }

    /// Starts the edit of the outline of the selected object, or ends it.
    pub(super) fn toggle_outline(&mut self, object: &PlacedObject) {
        if self.objects.outline.take().is_none()
            && self.edits()
            && self.objects.also.is_empty()
            && has_outline(object)
            && !object.properties.deleted
        {
            // A card or a toolbar over the pages would take the Escape that ends the edit.
            self.hide_page_controls();
            self.objects.crop = None;
            self.objects.outline = Some(OutlineMode::default());
        }
    }

    /// The corners of the outline of `object`: those of its markup, or those of its frame.
    fn corners_of(&self, object: &PlacedObject) -> Vec<WrapPoint> {
        let held = self.doc.source().wrap_points(object.node);
        held.map(|(points, _)| points)
            .filter(|points| points.len() >= FEWEST)
            .unwrap_or_else(|| {
                let whole = WHOLE as i64;
                [(0, 0), (whole, 0), (whole, whole), (0, whole)]
                    .map(|(x, y)| WrapPoint { x, y })
                    .to_vec()
            })
    }

    /// The outline of the selected object while its edit is on: its page, its frame and its
    /// corners now.
    fn shown_outline(&self) -> Option<(usize, PlacedObject, Vec<WrapPoint>)> {
        let mode = self.objects.outline.as_ref()?;
        let (page, object) = self.selected_object()?;
        if !has_outline(&object) {
            return None;
        }
        let points = match &mode.drag {
            Some(drag) => drag.points.clone(),
            None => self.corners_of(&object),
        };
        Some((page, object, points))
    }

    /// The corners of the outline in the viewport's CSS pixels while its edit is on.
    #[must_use]
    pub fn outline_on_page(&self) -> Option<Vec<(f64, f64)>> {
        let (page, object, points) = self.shown_outline()?;
        let frame = outline_frame(&object);
        points
            .into_iter()
            .map(|point| {
                let (left, top) = place_of(&frame, point);
                let spot = Rect {
                    left,
                    top,
                    width: 0.0,
                    height: 0.0,
                };
                let shown = self.viewport.page_rect_in_viewport(page, spot)?;
                Some((shown.left, shown.top))
            })
            .collect()
    }

    /// Takes a press at the viewport point `at` while the edit of an outline is on; whether the
    /// outline took it. A press away from the outline ends the edit.
    pub(crate) fn press_outline(
        &mut self,
        at: Place,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((page, object, mut points)) = self.shown_outline() else {
            self.objects.outline = None;
            return false;
        };
        let part = self
            .outline_on_page()
            .and_then(|places| part_at(&places, at));
        let Some(part) = part else {
            self.objects.outline = None;
            cx.notify();
            return false;
        };
        if modifiers.secondary(cx) {
            if let Part::Corner(index) = part
                && points.len() > FEWEST
            {
                points.remove(index);
                self.set_corners(&object, points, cx);
            }
            return true;
        }
        let frame = outline_frame(&object);
        let Some(from) = self.viewport.point_on_page(page, at) else {
            return true;
        };
        let index = match part {
            Part::Corner(index) => index,
            Part::Line(index, near) => {
                let Some(near) = self.viewport.point_on_page(page, near) else {
                    return true;
                };
                points.insert(index + 1, point_at(&frame, near));
                index + 1
            }
        };
        let held = points
            .get(index)
            .map_or(from, |held| place_of(&frame, *held));
        if let Some(mode) = &mut self.objects.outline {
            mode.drag = Some(OutlineDrag {
                points,
                index,
                pressed: at,
                off: (held.0 - from.0, held.1 - from.1),
                page,
                moves: false,
            });
        }
        true
    }

    /// Moves the corner that the drag holds to the viewport point `at`.
    pub(super) fn drag_outline(&mut self, at: Place, cx: &mut Context<Self>) {
        let Some((page, object)) = self.selected_object() else {
            return;
        };
        let to = self.viewport.point_on_page(page, at);
        let drag = self
            .objects
            .outline
            .as_mut()
            .and_then(|mode| mode.drag.as_mut());
        let (Some(drag), Some(to)) = (drag, to) else {
            return;
        };
        drag.moves |= (at.0 - drag.pressed.0).hypot(at.1 - drag.pressed.1) >= DRAG_START;
        if drag.moves
            && drag.page == page
            && let Some(corner) = drag.points.get_mut(drag.index)
        {
            let to = (to.0 + drag.off.0, to.1 + drag.off.1);
            *corner = point_at(&outline_frame(&object), to);
            cx.notify();
        }
    }

    /// Ends the drag of a corner and keeps the outline in one undo step, when the corner moved.
    pub(super) fn release_outline(&mut self, cx: &mut Context<Self>) -> bool {
        let drag = self
            .objects
            .outline
            .as_mut()
            .and_then(|mode| mode.drag.take());
        let Some(drag) = drag else {
            return false;
        };
        cx.notify();
        if drag.moves
            && let Some((_, object)) = self.selected_object()
        {
            self.set_corners(&object, drag.points, cx);
        }
        true
    }

    /// Whether a drag of a corner lasts.
    pub(super) fn drags_outline(&self) -> bool {
        (self.objects.outline.as_ref()).is_some_and(OutlineMode::drags)
    }

    /// Ends a drag of a corner without a change; whether one lasted.
    pub(super) fn cancel_outline_drag(&mut self) -> bool {
        (self.objects.outline.as_mut())
            .and_then(|mode| mode.drag.take())
            .is_some()
    }

    fn set_corners(
        &mut self,
        object: &PlacedObject,
        points: Vec<WrapPoint>,
        cx: &mut Context<Self>,
    ) {
        if points == self.corners_of(object) {
            return;
        }
        self.begin_input();
        // A refusal shows as the view's refusal.
        let _ = self.change_object(
            object.node,
            vec![ObjectChange::WrapPoints(Some(points))],
            cx,
        );
    }

    /// The pointer's shape over the outline while its edit is on, and whether a drag lasts.
    pub(super) fn outline_shape(&self, at: Place) -> Option<(CursorStyle, bool)> {
        let mode = self.objects.outline.as_ref()?;
        if mode.drags() {
            return Some((CursorStyle::Move, true));
        }
        let part = part_at(&self.outline_on_page()?, at)?;
        Some((
            match part {
                Part::Corner(_) => CursorStyle::Move,
                Part::Line(..) => CursorStyle::Crosshair,
            },
            false,
        ))
    }

    /// Whether the selected object can start the edit of its outline now.
    pub(crate) fn can_edit_outline(&self, object: &PlacedObject) -> bool {
        self.can_lay_out(ObjectAction::EditWrapPoints)
            && self.objects.also.is_empty()
            && has_outline(object)
    }

    /// Whether the person may make `action` of the selected object in this mode and this role.
    pub(crate) fn can_lay_out(&self, action: ObjectAction) -> bool {
        let command = EditorCommand::ChangeSelectedObject(action);
        self.edits() && !self.doc.session().is_turned_off(&command)
    }
}

/// Whether the text follows an outline around `object`.
pub(crate) fn has_outline(object: &PlacedObject) -> bool {
    let own = &object.properties;
    matches!(own.wrap, ObjectWrap::Tight | ObjectWrap::Through)
        && own.width.units() > 0
        && own.height.units() > 0
}

#[cfg(test)]
mod tests {
    use super::{Part, WrapPoint, nearest_on, part_at, place_of, point_at};
    use crate::objects::geometry::Frame;

    const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];

    #[test]
    fn a_corner_comes_before_the_lines_that_meet_there() {
        assert_eq!(part_at(&SQUARE, (4.0, 0.0)), Some(Part::Corner(0)));
        assert_eq!(part_at(&SQUARE, (98.0, 97.0)), Some(Part::Corner(2)));
        assert_eq!(part_at(&SQUARE, (50.0, 50.0)), None);
    }

    #[test]
    fn a_line_gives_its_first_corner_and_the_last_one_closes_the_outline() {
        let upper = Part::Line(0, (50.0, 0.0));
        assert_eq!(part_at(&SQUARE, (50.0, 3.0)), Some(upper));
        let left = Part::Line(3, (0.0, 40.0));
        assert_eq!(part_at(&SQUARE, (-2.0, 40.0)), Some(left));
        let past = nearest_on((0.0, 0.0), (100.0, 0.0), (130.0, 0.0));
        assert_eq!(past, ((100.0, 0.0), 30.0));
    }

    #[test]
    fn a_point_goes_to_its_place_on_the_frame_and_back() {
        let frame = Frame {
            middle: (200.0, 100.0),
            size: (100.0, 50.0),
            turn: 0.0,
        };
        for (x, y, at) in [
            (0, 0, (150.0, 75.0)),
            (21_600, 21_600, (250.0, 125.0)),
            (-2_160, 10_800, (140.0, 100.0)),
        ] {
            let point = WrapPoint { x, y };
            assert_eq!(place_of(&frame, point), at);
            assert_eq!(point_at(&frame, at), point);
        }
    }
}
