//! The edits of Word's Layout dialog and of its wrap points: where a floating drawing stands and
//! what it counts from, the sides and the distances of the text around it, the corners of the
//! outline that the text follows, and whether its width and height keep their ratio.

use f_office_units::{Edges, Length};
use f_office_xml::NodeKey;

use super::super::Refusal;
use super::super::markup::index_in_parent;
use super::super::object_layout::{
    OUTLINED_WRAPS, ObjectPosition, SIDED_WRAPS, SIDES, WrapPoint, WrapSides, name_of, one_of,
};
use super::super::objects::{ObjectWrap, child, wrap};
use super::shapes::distances as side_distances;
use super::{Work, first_key};
use crate::ns::{A, WP};

impl Work<'_> {
    /// The anchor of the floating drawing `object`.
    fn anchor_to_edit(&self, object: NodeKey) -> Result<NodeKey, Refusal> {
        let parts = self.object_parts(object)?;
        parts
            .anchored
            .then_some(parts.holder)
            .ok_or(Refusal::NotEditable)
    }

    /// Puts the floating drawing `object` at `position`, with its choices.
    pub(super) fn set_object_position(
        &mut self,
        object: NodeKey,
        position: &ObjectPosition,
    ) -> Result<(), Refusal> {
        let anchor = self.anchor_to_edit(object)?;
        self.set_positions(anchor, position)?;
        for (local, on) in [
            ("locked", position.lock_anchor),
            ("allowOverlap", position.allow_overlap),
            ("layoutInCell", position.in_cell),
        ] {
            let value = if on { "1" } else { "0" };
            self.part.set_attribute(anchor, None, local, value)?;
        }
        self.object_changed(object)
    }

    /// Lets the text run on `sides` of the floating drawing `object`, `distances` away from its
    /// edges. A wrap without text beside the drawing takes both sides alone.
    pub(super) fn set_text_wrapping(
        &mut self,
        object: NodeKey,
        sides: WrapSides,
        distances: Edges<Length>,
    ) -> Result<(), Refusal> {
        let anchor = self.anchor_to_edit(object)?;
        let distances = side_distances(distances).ok_or(Refusal::InvalidValue)?;
        let own = one_of(&self.part, anchor, &SIDED_WRAPS);
        match own {
            Some(own) => {
                let name = name_of(&SIDES, sides).ok_or(Refusal::InvalidValue)?;
                self.part.set_attribute(own, None, "wrapText", name)?;
            }
            None if sides == WrapSides::Both => {}
            None => return Err(Refusal::InvalidValue),
        }
        for (local, distance) in distances {
            let distance = distance.to_string();
            self.part.set_attribute(anchor, None, local, &distance)?;
            // The wrap may hold the distances once more.
            if let Some(own) = own
                && self.part.attribute(own, None, local).is_some()
            {
                self.part.set_attribute(own, None, local, &distance)?;
            }
        }
        self.object_changed(object)
    }

    /// Lets the text follow the outline of the corners `points` around the drawing `object`, whose
    /// wrap has an outline, or the drawing's whole frame without `points`.
    pub(super) fn set_wrap_points(
        &mut self,
        object: NodeKey,
        points: Option<&[WrapPoint]>,
    ) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let anchor = parts.holder;
        let held = wrap(&self.part, parts);
        if !matches!(held, ObjectWrap::Tight | ObjectWrap::Through) {
            return Err(Refusal::NotEditable);
        }
        let own = one_of(&self.part, anchor, &OUTLINED_WRAPS).ok_or(Refusal::NoSuchElement)?;
        let outline = match points {
            None => self.whole_outline(anchor),
            Some(points) => {
                let fits =
                    |at: &WrapPoint| i32::try_from(at.x).is_ok() && i32::try_from(at.y).is_ok();
                // An outline has three corners or more.
                let [first, _, _, ..] = points else {
                    return Err(Refusal::InvalidValue);
                };
                if !points.iter().all(fits) {
                    return Err(Refusal::InvalidValue);
                }
                let corners: Vec<WrapPoint> = points.iter().chain([first]).copied().collect();
                self.outline_markup(anchor, &corners, true)
            }
        };
        let old = child(&self.part, own, (WP, "wrapPolygon"));
        let at = old
            .and_then(|old| index_in_parent(&self.part, old))
            .unwrap_or(0);
        let end = at + usize::from(old.is_some());
        self.part.replace_children(own, at..end, &outline)?;
        self.object_changed(object)
    }

    /// Keeps the ratio of the width and the height of the drawing `object` through a change of one
    /// of them, or not.
    pub(super) fn keep_aspect(&mut self, object: NodeKey, on: bool) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let frame = match child(&self.part, parts.holder, (WP, "cNvGraphicFramePr")) {
            Some(frame) => frame,
            None if !on => return Ok(()),
            None => {
                let markup =
                    self.drawn_element(parts.holder, (WP, "wp", "cNvGraphicFramePr"), "", "");
                let after = child(&self.part, parts.holder, (WP, "docPr"))
                    .and_then(|own| index_in_parent(&self.part, own))
                    .ok_or(Refusal::NoSuchElement)?;
                let holder = parts.holder;
                let keys = (self.part).replace_children(holder, after + 1..after + 1, &markup)?;
                first_key(&keys)?
            }
        };
        let locks = match child(&self.part, frame, (A, "graphicFrameLocks")) {
            Some(locks) => locks,
            None if !on => return Ok(()),
            None => {
                let markup = self.drawn_element(frame, (A, "a", "graphicFrameLocks"), "", "");
                first_key(&self.part.replace_children(frame, 0..0, &markup)?)?
            }
        };
        if on {
            (self.part).set_attribute(locks, None, "noChangeAspect", "1")?;
        } else {
            (self.part).remove_attribute(locks, None, "noChangeAspect")?;
        }
        self.object_changed(object)
    }
}
