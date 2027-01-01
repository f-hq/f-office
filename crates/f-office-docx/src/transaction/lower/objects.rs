//! The edits of a picture or a shape on its page: its size, its turn, its place, its wrap, its
//! crop, its order, its alternative text, another picture in its place, and its deletion. Each
//! names the `w:drawing` element of the drawing, which keeps its key through all of them.
//! Word records none of them as a tracked change but the deletion, and the move of a drawing
//! that stands in line with the text, which is a deletion and an insertion.

use std::fmt::Write as _;

use f_office_drawingml::shape::turned_clockwise;
use f_office_units::scale::{FULL_TURN, QUARTER_TURN};
use f_office_units::{Edges, Length};
use f_office_xml::{NodeKey, XmlPart, escaped};

use super::super::markup::{check_unlocked, elements, elements_within, index_in_parent};
use super::super::object_layout::{ObjectPosition, WrapPoint};
use super::super::objects::{
    ObjectOrder, ObjectParts, ObjectPlace, ObjectWrap, around, child, extent, holds_more,
    is_behind, number, order, paragraph_of, rotation, run_of, wrap,
};
use super::super::stories::{box_contents, story_of};
use super::super::{BlockChange, Edit, EditPosition, EditRange, Refusal, SourceDocument, StoryKey};
use super::picture::{ImageFile, emus, in_file, scaled};
use super::revisions::{RevisionStamp, prefix, track_attrs};
use super::shapes::{axes, position_of};
use super::tracked::refusal;
use super::{Work, check_range, first_key, text_map};
use crate::ns::{A, ASVG, MC, R, SVG_BLIP_URI, W, WP, WP14};
use crate::params::{
    CROP_WHOLE, FIRST_OBJECT_ORDER, OBJECT_ORDER_STEP, OBJECT_TEXT_DISTANCE, WRAP_POLYGON_WHOLE,
};
use crate::text::OBJECT_REPLACEMENT;
use crate::text_source::{Affinity, TextSourceMap};

/// The elements of an anchor that say how the text flows around it.
const WRAPS: [&str; 5] = [
    "wrapNone",
    "wrapSquare",
    "wrapTight",
    "wrapThrough",
    "wrapTopAndBottom",
];

/// The children that an inline and an anchor have in common, in the order of the schemas.
const SHARED: [(&str, &str); 5] = [
    (WP, "extent"),
    (WP, "effectExtent"),
    (WP, "docPr"),
    (WP, "cNvGraphicFramePr"),
    (A, "graphic"),
];

/// How far the bounds of a frame of `width` by `height` turned by `rotation` reach past the box
/// that a drawing keeps in the text, at each side across and down: the box is the frame, with
/// its width and height swapped where the nearest whole quarter turn is odd.
pub(super) fn reach((width, height): (i64, i64), rotation: i64) -> (i64, i64) {
    let turned = |point| turned_clockwise(point, [0, 0], rotation).unwrap_or(point);
    let ([ax, ay], [bx, by]) = (turned([width, 0]), turned([0, height]));
    let nearest = (rotation.rem_euclid(FULL_TURN) + QUARTER_TURN / 2) / QUARTER_TURN;
    let (across, down) = if nearest % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    };
    (
        ((ax.abs() + bx.abs() - across) / 2).max(0),
        ((ay.abs() + by.abs() - down) / 2).max(0),
    )
}

impl Work<'_> {
    /// Makes one edit of a drawing.
    pub(super) fn object(&mut self, edit: &Edit) -> Result<(), Refusal> {
        match edit {
            Edit::ResizeObject {
                object,
                width,
                height,
            } => self.resize_object(*object, (*width, *height)),
            Edit::RotateObject { object, rotation } => self.rotate_object(*object, *rotation),
            Edit::MoveObject { object, to } => self.move_object(*object, *to),
            Edit::SetObjectWrap { object, wrap, at } => self.wrap_object(*object, *wrap, *at),
            Edit::CropPicture {
                object,
                crop,
                width,
                height,
            } => {
                self.crop_picture(*object, *crop)?;
                self.resize_object(*object, (*width, *height))
            }
            Edit::ReorderObject { object, order } => self.reorder_object(*object, *order),
            Edit::SetAltText { object, text } => self.set_alt_text(*object, text),
            Edit::ReplacePicture { object, file } => self.replace_picture(*object, file),
            Edit::DeleteObject { object } => self.delete_object(*object),
            Edit::SetWrapPoints { object, points } => {
                self.set_wrap_points(*object, points.as_deref())
            }
            Edit::SetObjectPosition { object, position } => {
                self.set_object_position(*object, position)
            }
            Edit::SetTextWrapping {
                object,
                sides,
                distances,
            } => self.set_text_wrapping(*object, *sides, *distances),
            Edit::KeepAspect { object, on } => self.keep_aspect(*object, *on),
            Edit::SetPictureStyle { object, style } => self.set_picture_style(*object, *style),
            Edit::SetPictureBorder { object, border } => {
                self.set_picture_border(*object, border.as_ref())
            }
            Edit::GroupObjects { members, at } => self.group_objects(members, *at),
            Edit::UngroupObject { object, at } => self.ungroup_object(*object, *at),
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// The elements of the drawing `object`, which the document shows and no lock holds.
    pub(super) fn object_parts(&self, object: NodeKey) -> Result<ObjectParts, Refusal> {
        let parts = ObjectParts::of(&self.part, object).ok_or(Refusal::NoSuchElement)?;
        check_unlocked(&self.part, object)?;
        if around(&self.part, object, &["del", "moveFrom"]).is_some() {
            return Err(Refusal::NotEditable);
        }
        Ok(parts)
    }

    /// Records that the paragraph of the drawing `object` changed, with its text as it was.
    pub(super) fn object_changed(&mut self, object: NodeKey) -> Result<(), Refusal> {
        let node = paragraph_of(&self.part, object).ok_or(Refusal::NoSuchParagraph)?;
        self.changes.record(BlockChange::Changed { node });
        Ok(())
    }

    /// The markup of an element `local` of `namespace` among the children of `at`, with the
    /// prefix that the namespace has there, or else with `prefix`, which it declares.
    pub(super) fn drawn_element(
        &self,
        at: NodeKey,
        (namespace, prefix, local): (&'static str, &str, &str),
        attributes: &str,
        inner: &str,
    ) -> String {
        let (name, declaration) = match self.part.qualified_name(at, namespace, local) {
            Some(name) => (name, String::new()),
            None => (
                format!("{prefix}:{local}"),
                format!(r#" xmlns:{prefix}="{}""#, self.parts.namespace(namespace)),
            ),
        };
        let space = if attributes.is_empty() { "" } else { " " };
        if inner.is_empty() {
            format!("<{name}{declaration}{space}{attributes}/>")
        } else {
            format!("<{name}{declaration}{space}{attributes}>{inner}</{name}>")
        }
    }

    /// Sets the attribute `local` of `node` to `value`, or removes it for zero.
    pub(super) fn set_number(
        &mut self,
        node: NodeKey,
        local: &str,
        value: i64,
    ) -> Result<(), Refusal> {
        if value == 0 {
            self.part.remove_attribute(node, None, local)?;
        } else {
            self.part
                .set_attribute(node, None, local, &value.to_string())?;
        }
        Ok(())
    }

    /// The transform of the content of `parts`, added when the content has none, with the size
    /// `size`; none for a drawing whose content has no transform of its own, such as a chart.
    pub(super) fn ensured_transform(
        &mut self,
        parts: ObjectParts,
        (width, height): (i64, i64),
    ) -> Result<Option<NodeKey>, Refusal> {
        let Some(shape) = parts.shape else {
            return Ok(None);
        };
        if let Some(transform) = parts.transform(&self.part) {
            return Ok(Some(transform));
        }
        let off = self.drawn_element(shape, (A, "a", "off"), r#"x="0" y="0""#, "");
        let size = format!(r#"cx="{width}" cy="{height}""#);
        let ext = self.drawn_element(shape, (A, "a", "ext"), &size, "");
        let transform = self.drawn_element(shape, (A, "a", "xfrm"), "", &format!("{off}{ext}"));
        let keys = self.part.replace_children(shape, 0..0, &transform)?;
        first_key(&keys).map(Some)
    }

    /// Gives the effect extent of `parts` room for the bounds of the drawing turned by
    /// `rotation` at the size `size`, in place of the room for `before`, the size and the turn
    /// that it had: what the drawing's effects take stays.
    pub(super) fn set_reach(
        &mut self,
        parts: ObjectParts,
        before: ((i64, i64), i64),
        (size, rotation): ((i64, i64), i64),
    ) -> Result<(), Refusal> {
        let old = reach(before.0, before.1);
        let new = reach(size, rotation);
        let own = child(&self.part, parts.holder, (WP, "effectExtent"));
        if old == new || (own.is_none() && new == (0, 0)) {
            return Ok(());
        }
        let node = if let Some(node) = own {
            node
        } else {
            let markup = self.drawn_element(
                parts.holder,
                (WP, "wp", "effectExtent"),
                r#"l="0" t="0" r="0" b="0""#,
                "",
            );
            let after = child(&self.part, parts.holder, (WP, "extent"))
                .and_then(|extent| index_in_parent(&self.part, extent))
                .ok_or(Refusal::NoSuchElement)?;
            let keys = self
                .part
                .replace_children(parts.holder, after + 1..after + 1, &markup)?;
            first_key(&keys)?
        };
        for (local, old, new) in [
            ("l", old.0, new.0),
            ("t", old.1, new.1),
            ("r", old.0, new.0),
            ("b", old.1, new.1),
        ] {
            let value = (number(&self.part, node, local) - old).max(0) + new;
            self.part
                .set_attribute(node, None, local, &value.to_string())?;
        }
        Ok(())
    }

    /// Gives the drawing `object` the width and the height `size` before its turn. A size
    /// relative to an area of the page goes.
    fn resize_object(
        &mut self,
        object: NodeKey,
        (width, height): (Length, Length),
    ) -> Result<(), Refusal> {
        if !in_file(width) || !in_file(height) {
            return Err(Refusal::InvalidValue);
        }
        let parts = self.object_parts(object)?;
        let size = (emus(width).max(1), emus(height).max(1));
        let before = extent(&self.part, parts.holder);
        let own = child(&self.part, parts.holder, (WP, "extent")).ok_or(Refusal::NoSuchElement)?;
        self.set_size(own, size)?;
        if let Some(transform) = self.ensured_transform(parts, size)?
            && let Some(ext) = child(&self.part, transform, (A, "ext"))
        {
            self.set_size(ext, size)?;
        }
        let turn = rotation(&self.part, parts);
        self.set_reach(parts, (before, turn), (size, turn))?;
        for local in ["sizeRelH", "sizeRelV"] {
            if let Some(relative) = child(&self.part, parts.holder, (WP14, local)) {
                self.remove(relative)?;
            }
        }
        self.object_changed(object)
    }

    /// Sets the width and the height that `node` holds (`cx` and `cy`).
    pub(super) fn set_size(
        &mut self,
        node: NodeKey,
        (width, height): (i64, i64),
    ) -> Result<(), Refusal> {
        self.part
            .set_attribute(node, None, "cx", &width.to_string())?;
        self.part
            .set_attribute(node, None, "cy", &height.to_string())?;
        Ok(())
    }

    /// Turns the drawing `object` to `to` 60,000ths of a degree clockwise about its middle.
    fn rotate_object(&mut self, object: NodeKey, to: i64) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let size = extent(&self.part, parts.holder);
        let from = rotation(&self.part, parts);
        let to = to.rem_euclid(FULL_TURN);
        let transform = self
            .ensured_transform(parts, size)?
            .ok_or(Refusal::NotEditable)?;
        self.set_number(transform, "rot", to)?;
        self.set_reach(parts, (size, from), (size, to))?;
        self.object_changed(object)
    }

    /// Moves the drawing `object` to `to`: along the text, or on its page with its wrap kept,
    /// or square for a drawing that stood in line.
    fn move_object(&mut self, object: NodeKey, to: ObjectPlace) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        self.check_fits(object, to)?;
        match to {
            ObjectPlace::InText(at) => {
                if parts.anchored {
                    self.stand_in_line(object, parts)?;
                }
                let at = self.positions.map(at);
                self.move_in_text(object, at)
            }
            ObjectPlace::WithText { .. } | ObjectPlace::OnPage { .. } => {
                if parts.anchored {
                    self.set_positions(parts.holder, &position_of(to)?)?;
                } else {
                    self.set_anchored(object, parts, (ObjectWrap::Square, to))?;
                }
                self.hold_by_paragraph(object, to)?;
                self.object_changed(object)
            }
        }
    }

    /// Refuses the place `to` for the drawing `object` when its story cannot hold it: a note and
    /// a text box, its own among them, hold no other text box.
    fn check_fits(&self, object: NodeKey, to: ObjectPlace) -> Result<(), Refusal> {
        let paragraph = match to {
            ObjectPlace::InText(at) => self.positions.map(at).paragraph,
            ObjectPlace::WithText { paragraph, .. } | ObjectPlace::OnPage { paragraph, .. } => {
                paragraph
            }
        };
        let takes_boxes = matches!(
            story_of(&self.part, paragraph),
            None | Some(StoryKey::Body | StoryKey::Header(_) | StoryKey::Footer(_))
        );
        if takes_boxes || box_contents(&self.part, object).is_empty() {
            Ok(())
        } else {
            Err(Refusal::NotInStory)
        }
    }

    /// Lets the text flow around the drawing `object` as `to` says. A drawing that stood in
    /// line needs the place `at` on its page, and one that floats keeps its place without one.
    fn wrap_object(
        &mut self,
        object: NodeKey,
        to: ObjectWrap,
        at: Option<ObjectPlace>,
    ) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        if let Some(place) = at {
            self.check_fits(object, place)?;
        }
        match (parts.anchored, to.floats()) {
            (false, false) => return Ok(()),
            (true, false) => return self.stand_in_line(object, parts),
            (false, true) => {
                let place = at.ok_or(Refusal::InvalidValue)?;
                self.set_anchored(object, parts, (to, place))?;
                self.hold_by_paragraph(object, place)?;
            }
            (true, true) => {
                self.set_wrap(parts.holder, to)?;
                if let Some(place) = at {
                    self.set_positions(parts.holder, &position_of(place)?)?;
                    self.hold_by_paragraph(object, place)?;
                }
            }
        }
        self.object_changed(object)
    }

    /// The byte of the text of `paragraph` where the drawing `object` stands.
    fn object_offset(&self, paragraph: NodeKey, object: NodeKey) -> Result<usize, Refusal> {
        offset_in(&self.part, &self.text_map(paragraph)?, object).ok_or(Refusal::NotEditable)
    }

    /// The element of its run that holds the drawing `object` ([`object_unit`]).
    pub(super) fn object_unit(&self, object: NodeKey) -> NodeKey {
        object_unit(&self.part, object)
    }

    /// The markup of the wrap `wrap` among the children of the anchor `anchor`.
    pub(super) fn wrap_markup(&self, anchor: NodeKey, wrap: ObjectWrap) -> String {
        let sides = r#"wrapText="bothSides""#;
        let local = match wrap {
            ObjectWrap::InLine | ObjectWrap::Behind | ObjectWrap::InFront => {
                return self.drawn_element(anchor, (WP, "wp", "wrapNone"), "", "");
            }
            ObjectWrap::TopAndBottom => {
                return self.drawn_element(anchor, (WP, "wp", "wrapTopAndBottom"), "", "");
            }
            ObjectWrap::Square => {
                return self.drawn_element(anchor, (WP, "wp", "wrapSquare"), sides, "");
            }
            ObjectWrap::Tight => "wrapTight",
            ObjectWrap::Through => "wrapThrough",
        };
        let outline = self.whole_outline(anchor);
        self.drawn_element(anchor, (WP, "wp", local), sides, &outline)
    }

    /// The markup of the outline of the whole frame of a drawing among the children of the wrap of
    /// the anchor `anchor`.
    pub(super) fn whole_outline(&self, anchor: NodeKey) -> String {
        let whole = WRAP_POLYGON_WHOLE;
        let corners = [(0, 0), (0, whole), (whole, whole), (whole, 0), (0, 0)];
        self.outline_markup(anchor, &corners.map(|(x, y)| WrapPoint { x, y }), false)
    }

    /// The markup of the outline of the corners `corners`, the first again at the end, which a
    /// person edited or not.
    pub(super) fn outline_markup(
        &self,
        anchor: NodeKey,
        corners: &[WrapPoint],
        edited: bool,
    ) -> String {
        let mut points = String::new();
        for (index, WrapPoint { x, y }) in corners.iter().enumerate() {
            let name = if index == 0 { "start" } else { "lineTo" };
            let at = format!(r#"x="{x}" y="{y}""#);
            points.push_str(&self.drawn_element(anchor, (WP, "wp", name), &at, ""));
        }
        let edited = format!(r#"edited="{}""#, u8::from(edited));
        self.drawn_element(anchor, (WP, "wp", "wrapPolygon"), &edited, &points)
    }

    /// Sets the wrap of the anchor `anchor` to `to`, which floats. An outline that the anchor
    /// has stays between the two wraps along an outline.
    pub(super) fn set_wrap(&mut self, anchor: NodeKey, to: ObjectWrap) -> Result<(), Refusal> {
        let behind = matches!(to, ObjectWrap::Behind);
        self.part
            .set_attribute(anchor, None, "behindDoc", if behind { "1" } else { "0" })?;
        let old = WRAPS
            .iter()
            .find_map(|local| child(&self.part, anchor, (WP, local)));
        let outline = old
            .filter(|_| matches!(to, ObjectWrap::Tight | ObjectWrap::Through))
            .and_then(|old| child(&self.part, old, (WP, "wrapPolygon")));
        let markup = self.wrap_markup(anchor, to);
        let index = match old {
            Some(old) => index_in_parent(&self.part, old),
            None => child(&self.part, anchor, (WP, "docPr"))
                .and_then(|own| index_in_parent(&self.part, own)),
        }
        .ok_or(Refusal::NoSuchElement)?;
        let keys = self.part.replace_children(anchor, index..index, &markup)?;
        if let Some(outline) = outline {
            let new = first_key(&keys)?;
            if let Some(whole) = child(&self.part, new, (WP, "wrapPolygon")) {
                self.remove(whole)?;
            }
            self.part.move_node(outline, new, 0)?;
        }
        if let Some(old) = old {
            self.remove(old)?;
        }
        Ok(())
    }

    /// The markup of the two places of the anchor `anchor` at `position`.
    fn positions_markup(
        &self,
        anchor: NodeKey,
        position: &ObjectPosition,
    ) -> Result<String, Refusal> {
        let mut markup = String::new();
        for (local, (from, kind, value)) in axes(position)? {
            let own = self.drawn_element(anchor, (WP, "wp", kind), "", &value);
            let from = format!(r#"relativeFrom="{from}""#);
            markup.push_str(&self.drawn_element(anchor, (WP, "wp", local), &from, &own));
        }
        Ok(markup)
    }

    /// Puts the anchor `anchor` at `position`: its two places, and the choices between two
    /// forms of one, give way to it.
    pub(super) fn set_positions(
        &mut self,
        anchor: NodeKey,
        position: &ObjectPosition,
    ) -> Result<(), Refusal> {
        let markup = self.positions_markup(anchor, position)?;
        let start = child(&self.part, anchor, (WP, "simplePos"))
            .and_then(|simple| index_in_parent(&self.part, simple))
            .map_or(0, |index| index + 1);
        let end = child(&self.part, anchor, (WP, "extent"))
            .and_then(|extent| index_in_parent(&self.part, extent))
            .filter(|end| *end >= start)
            .ok_or(Refusal::NoSuchElement)?;
        self.part.replace_children(anchor, start..end, &markup)?;
        self.part.set_attribute(anchor, None, "simplePos", "0")?;
        Ok(())
    }

    /// Makes the inline drawing `object` float at `place` with the wrap `wrap`, in front of
    /// every other floating drawing.
    fn set_anchored(
        &mut self,
        object: NodeKey,
        parts: ObjectParts,
        (wrap, place): (ObjectWrap, ObjectPlace),
    ) -> Result<(), Refusal> {
        let paragraph = paragraph_of(&self.part, object).ok_or(Refusal::NoSuchParagraph)?;
        let offset = self.object_offset(paragraph, object)?;
        let before = self.text_map(paragraph)?.text().len();
        let order = self.order_above()?;
        let behind = u8::from(matches!(wrap, ObjectWrap::Behind));
        let side = emus(OBJECT_TEXT_DISTANCE);
        let mut attributes = format!(r#"distT="0" distB="0" distL="{side}" distR="{side}""#);
        let _ = write!(
            attributes,
            r#" simplePos="0" relativeHeight="{order}" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1""#
        );
        let anchor = self.new_holder(object, "anchor", &attributes)?;
        let mut head = self.drawn_element(anchor, (WP, "wp", "simplePos"), r#"x="0" y="0""#, "");
        head.push_str(&self.positions_markup(anchor, &position_of(place)?)?);
        let mut index = self.part.replace_children(anchor, 0..0, &head)?.len();
        for name in SHARED {
            if name.1 == "docPr" {
                let markup = self.wrap_markup(anchor, wrap);
                self.part.replace_children(anchor, index..index, &markup)?;
                index += 1;
            }
            if let Some(node) = child(&self.part, parts.holder, name) {
                self.part.move_node(node, anchor, index)?;
                index += 1;
            }
        }
        self.remove(parts.holder)?;
        let after = self.text_map(paragraph)?.text().len();
        self.text_changed(paragraph, offset..offset + before.saturating_sub(after), 0);
        Ok(())
    }

    /// Makes the floating drawing `object` stand in line where its run stands, as one more
    /// object of its paragraph's text.
    fn stand_in_line(&mut self, object: NodeKey, parts: ObjectParts) -> Result<(), Refusal> {
        let paragraph = paragraph_of(&self.part, object).ok_or(Refusal::NoSuchParagraph)?;
        let offset = self.object_offset(paragraph, object)?;
        let before = self.text_map(paragraph)?.text().len();
        let attributes = r#"distT="0" distB="0" distL="0" distR="0""#;
        let inline = self.new_holder(object, "inline", attributes)?;
        for name in SHARED {
            if let Some(node) = child(&self.part, parts.holder, name) {
                let count = self.part.child_count(inline);
                self.part.move_node(node, inline, count)?;
            }
        }
        self.remove(parts.holder)?;
        let after = self.text_map(paragraph)?.text().len();
        self.text_changed(paragraph, offset..offset, after.saturating_sub(before));
        Ok(())
    }

    /// Adds an empty holder `local` with `attributes` to the drawing `object`.
    fn new_holder(
        &mut self,
        object: NodeKey,
        local: &str,
        attributes: &str,
    ) -> Result<NodeKey, Refusal> {
        let markup = self.drawn_element(object, (WP, "wp", local), attributes, "");
        let count = self.part.child_count(object);
        let keys = self.part.replace_children(object, count..count, &markup)?;
        first_key(&keys)
    }

    /// Moves the run of the floating drawing `object` to the start of the paragraph that
    /// `place` names, when another one holds it. A drawing that a tracked change inserted
    /// stays an insertion of its author there.
    fn hold_by_paragraph(&mut self, object: NodeKey, place: ObjectPlace) -> Result<(), Refusal> {
        let (ObjectPlace::WithText { paragraph, .. } | ObjectPlace::OnPage { paragraph, .. }) =
            place
        else {
            return Err(Refusal::InvalidValue);
        };
        if paragraph_of(&self.part, object) == Some(paragraph) {
            return Ok(());
        }
        self.text_map(paragraph)?;
        check_unlocked(&self.part, paragraph)?;
        self.object_changed(object)?;
        let run = self.own_run(object)?;
        let outer = self.part.parent(run).ok_or(Refusal::NotEditable)?;
        let index = self.properties_count(paragraph);
        if let Some(inserted) = around(&self.part, object, &["ins", "moveTo"]) {
            let copy = self.part.copy_node(inserted, false, paragraph, index)?;
            self.renumber(copy)?;
            self.part.move_node(run, copy, 0)?;
        } else {
            self.part.move_node(run, paragraph, index)?;
        }
        self.remove_emptied(vec![outer])
    }

    /// The run that holds the drawing `object` and nothing else: its run is split before and
    /// after it.
    pub(super) fn own_run(&mut self, object: NodeKey) -> Result<NodeKey, Refusal> {
        let unit = self.object_unit(object);
        let run = run_of(&self.part, object).ok_or(Refusal::NotEditable)?;
        if self.part.parent(unit) != Some(run) {
            return Err(Refusal::NotEditable);
        }
        if !holds_more(&self.part, run, unit) {
            return Ok(run);
        }
        let index = index_in_parent(&self.part, unit).ok_or(Refusal::NotEditable)?;
        if index + 1 < self.part.child_count(run) {
            self.split_element(run, index + 1)?;
        }
        if index > self.properties_count(run) {
            self.split_element(run, index)?;
        }
        run_of(&self.part, object).ok_or(Refusal::NotEditable)
    }

    /// Moves the inline drawing `object` to `at`. While the edits are tracked the drawing is
    /// deleted where it stood and a copy is inserted at `at`, unless the revision author
    /// inserted it.
    fn move_in_text(&mut self, object: NodeKey, at: EditPosition) -> Result<(), Refusal> {
        let from = paragraph_of(&self.part, object).ok_or(Refusal::NoSuchParagraph)?;
        let map = self.text_map(at.paragraph)?;
        check_range(&map, &(at.offset..at.offset))?;
        let start = self.object_offset(from, object)?;
        let width = crate::text::OBJECT_REPLACEMENT.len_utf8();
        if from == at.paragraph && (start..=start + width).contains(&at.offset) {
            return self.object_changed(object);
        }
        if self.tracks() && !self.is_own_object(object)? {
            return self.move_tracked(object, at);
        }
        let run = self.insert_own_run(at, &|_| String::new())?;
        let unit = self.object_unit(object);
        let old = self.part.parent(unit).ok_or(Refusal::NotEditable)?;
        let count = self.part.child_count(run);
        self.part.move_node(unit, run, count)?;
        self.remove_emptied(vec![old])?;
        self.text_changed(from, start..start + width, 0);
        let offset = if from == at.paragraph && at.offset > start {
            at.offset - width
        } else {
            at.offset
        };
        self.text_changed(at.paragraph, offset..offset, width);
        Ok(())
    }

    /// Whether the revision author inserted the drawing `object`.
    fn is_own_object(&self, object: NodeKey) -> Result<bool, Refusal> {
        let author = self.revision_author()?;
        Ok(around(&self.part, object, &["ins", "moveTo"])
            .is_some_and(|ins| self.part.attribute(ins, Some(W), "author") == Some(author)))
    }

    /// Inserts a copy of the inline drawing `object` at `at` as a tracked insertion, and marks
    /// the drawing deleted.
    fn move_tracked(&mut self, object: NodeKey, at: EditPosition) -> Result<(), Refusal> {
        let run = self.insert_own_run(at, &|_| String::new())?;
        let unit = self.object_unit(object);
        let count = self.part.child_count(run);
        let copy = self.part.copy_node(unit, true, run, count)?;
        let own: Vec<NodeKey> = elements_within(&self.part, copy)
            .filter(|node| self.part.is(*node, WP, "docPr"))
            .collect();
        for node in own {
            let id = self.numbers.take_drawing().ok_or(Refusal::NoFreeNumber)?;
            self.part.set_attribute(node, None, "id", &id.to_string())?;
        }
        let outer = self.part.parent(run).ok_or(Refusal::NotEditable)?;
        let index = index_in_parent(&self.part, run).ok_or(Refusal::NotEditable)?;
        // The insertion stands beside the tracked changes that hold its place, not in them.
        let host = self.lifted_host(outer)?;
        let index = if host == outer {
            index
        } else {
            self.split_up(outer, index, host)?
        };
        let inserted = self.new_change((host, index), "ins")?;
        self.part.move_node(run, inserted, 0)?;
        self.remove_emptied(vec![outer])?;
        let width = crate::text::OBJECT_REPLACEMENT.len_utf8();
        self.text_changed(at.paragraph, at.offset..at.offset, width);
        self.delete_object(object)
    }

    /// Adds an empty tracked change `local` of the revision author among the children of
    /// `parent` at `index`.
    fn new_change(
        &mut self,
        (parent, index): (NodeKey, usize),
        local: &str,
    ) -> Result<NodeKey, Refusal> {
        let stamp = RevisionStamp {
            author: self.revision_author()?,
            date: self.date,
        };
        let w = prefix(&self.part, parent).map_err(|fault| refusal(fault.into()))?;
        let id = self
            .numbers
            .take_annotation()
            .ok_or(Refusal::NoFreeNumber)?;
        let markup = format!("<{w}:{local} {}/>", track_attrs(&w, id, stamp));
        let keys = self.part.replace_children(parent, index..index, &markup)?;
        first_key(&keys)
    }

    /// Deletes the drawing `object`: marked deleted while the edits are tracked, unless the
    /// revision author inserted it, else with the run that it leaves empty.
    fn delete_object(&mut self, object: NodeKey) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let paragraph = paragraph_of(&self.part, object).ok_or(Refusal::NoSuchParagraph)?;
        let before = self.text_map(paragraph)?.text().len();
        let offset = self.object_offset(paragraph, object)?;
        if self.tracks() && !self.is_own_object(object)? {
            let run = self.own_run(object)?;
            let outer = self.part.parent(run).ok_or(Refusal::NotEditable)?;
            let index = index_in_parent(&self.part, run).ok_or(Refusal::NotEditable)?;
            let deleted = self.new_change((outer, index), "del")?;
            self.part.move_node(run, deleted, 0)?;
        } else {
            self.release_picture(parts);
            let unit = self.object_unit(object);
            let run = self.part.parent(unit).ok_or(Refusal::NotEditable)?;
            self.remove(unit)?;
            self.remove_emptied(vec![run])?;
        }
        let after = self.text_map(paragraph)?.text().len();
        self.text_changed(paragraph, offset..offset + before.saturating_sub(after), 0);
        Ok(())
    }

    /// Records that the drawing of `parts` names the relationships of its picture no more.
    pub(super) fn release_picture(&mut self, parts: ObjectParts) {
        let named: Vec<String> = parts
            .fill(&self.part)
            .into_iter()
            .flat_map(|fill| elements_within(&self.part, fill))
            .filter_map(|node| self.part.attribute(node, Some(R), "embed"))
            .map(str::to_owned)
            .collect();
        for id in named {
            self.parts.release_relationship(&id);
        }
    }

    /// Cuts the picture of the drawing `object` at each side by `crop`, in 1,000ths of a
    /// percent of the picture's side.
    fn crop_picture(&mut self, object: NodeKey, crop: Edges<i64>) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let fill = parts.fill(&self.part).ok_or(Refusal::NoSuchElement)?;
        let sides = [crop.left, crop.top, crop.right, crop.bottom];
        if sides
            .iter()
            .any(|side| i32::try_from(*side).is_err() || *side >= CROP_WHOLE)
            || crop.left + crop.right >= CROP_WHOLE
            || crop.top + crop.bottom >= CROP_WHOLE
        {
            return Err(Refusal::InvalidValue);
        }
        let own = child(&self.part, fill, (A, "srcRect"));
        if sides == [0; 4] {
            if let Some(own) = own {
                self.remove(own)?;
            }
            return self.object_changed(object);
        }
        let own = if let Some(own) = own {
            own
        } else {
            let markup = self.drawn_element(fill, (A, "a", "srcRect"), "", "");
            let at = child(&self.part, fill, (A, "blip"))
                .and_then(|blip| index_in_parent(&self.part, blip))
                .map_or(0, |index| index + 1);
            first_key(&self.part.replace_children(fill, at..at, &markup)?)?
        };
        for (local, side) in ["l", "t", "r", "b"].into_iter().zip(sides) {
            self.set_number(own, local, side)?;
        }
        self.object_changed(object)
    }

    /// The floating drawings of the part at work from the back to the front, with the place of
    /// each in their order.
    pub(super) fn floating_order(&self) -> Vec<(u32, NodeKey)> {
        let mut found: Vec<(u32, NodeKey)> = Vec::new();
        for node in elements(&self.part).filter(|node| self.part.is(*node, WP, "anchor")) {
            found.push((order(&self.part, node), node));
        }
        found.sort_by_key(|(order, _)| *order);
        found
    }

    /// A place in the order of the drawings before every floating one.
    pub(super) fn order_above(&self) -> Result<u32, Refusal> {
        self.floating_order()
            .last()
            .map_or(Some(FIRST_OBJECT_ORDER), |(top, _)| {
                (*top)
                    .max(FIRST_OBJECT_ORDER)
                    .checked_add(OBJECT_ORDER_STEP)
            })
            .ok_or(Refusal::NoFreeNumber)
    }

    /// Moves the floating drawing `object` in the order of the drawings on its side of the
    /// text.
    fn reorder_object(&mut self, object: NodeKey, to: ObjectOrder) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        if !wrap(&self.part, parts).floats() {
            return Err(Refusal::NotEditable);
        }
        let behind = is_behind(&self.part, parts.holder);
        let mut layer: Vec<(u32, NodeKey)> = self
            .floating_order()
            .into_iter()
            .filter(|(_, anchor)| is_behind(&self.part, *anchor) == behind)
            .collect();
        let from = layer
            .iter()
            .position(|(_, anchor)| *anchor == parts.holder)
            .ok_or(Refusal::NoSuchElement)?;
        let last = layer.len() - 1;
        let place = match to {
            ObjectOrder::Forward => (from + 1).min(last),
            ObjectOrder::Backward => from.saturating_sub(1),
            ObjectOrder::Front => last,
            ObjectOrder::Back => 0,
        };
        if place == from {
            return Ok(());
        }
        // The drawings between the two places move by one, and the numbers stay in their
        // places; each number above its last keeps the order for equal numbers too.
        let numbers: Vec<u32> = layer.iter().map(|(order, _)| *order).collect();
        let moved = layer.remove(from);
        layer.insert(place, moved);
        let mut below: Option<u32> = None;
        for ((old, anchor), number) in layer.into_iter().zip(numbers) {
            let number = match below {
                Some(below) if number <= below => {
                    below.checked_add(1).ok_or(Refusal::NoFreeNumber)?
                }
                _ => number,
            };
            below = Some(number);
            if number != old {
                self.part
                    .set_attribute(anchor, None, "relativeHeight", &number.to_string())?;
                self.object_changed(anchor)?;
            }
        }
        Ok(())
    }

    /// Describes the drawing `object` by `text`; an empty text removes the description.
    fn set_alt_text(&mut self, object: NodeKey, text: &str) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let own = child(&self.part, parts.holder, (WP, "docPr")).ok_or(Refusal::NoSuchElement)?;
        if text.trim().is_empty() {
            self.part.remove_attribute(own, None, "descr")?;
        } else {
            self.part.set_attribute(own, None, "descr", text)?;
        }
        self.object_changed(object)
    }

    /// Shows the picture `image` in place of the picture of the drawing `object`, at the width
    /// that it has and whole, with the height that the new picture's aspect gives.
    fn replace_picture(&mut self, object: NodeKey, image: &ImageFile) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let fill = parts.fill(&self.part).ok_or(Refusal::NoSuchElement)?;
        let blip = child(&self.part, fill, (A, "blip")).ok_or(Refusal::NoSuchElement)?;
        self.release_picture(parts);
        let (extension, content_type) = image.extension_and_type();
        let name = self.add_media(image.data(), extension, content_type)?;
        let relationship = self.parts.add_story_relationship("image", &name, false)?;
        self.part
            .set_attribute(blip, Some(R), "embed", &relationship)?;
        self.part.remove_attribute(blip, Some(R), "link")?;
        if let Some(extensions) = child(&self.part, blip, (A, "extLst")) {
            self.remove(extensions)?;
        }
        if let Some(svg) = image.svg_data() {
            let svg_name = self.add_media(svg, "svg", "image/svg+xml")?;
            let id = self
                .parts
                .add_story_relationship("image", &svg_name, false)?;
            let r = match self.part.qualified_name(blip, R, "embed") {
                Some(name) => name,
                None => format!(r#"xmlns:r="{}" r:embed"#, self.parts.namespace(R)),
            };
            let own = format!(
                r#"<asvg:svgBlip xmlns:asvg="{ASVG}" {r}="{}"/>"#,
                escaped(&id)
            );
            let uri = format!(r#"uri="{SVG_BLIP_URI}""#);
            let ext = self.drawn_element(blip, (A, "a", "ext"), &uri, &own);
            let list = self.drawn_element(blip, (A, "a", "extLst"), "", &ext);
            let count = self.part.child_count(blip);
            self.part.replace_children(blip, count..count, &list)?;
        }
        self.crop_picture(object, Edges::default())?;
        let width =
            Length::from_emus(extent(&self.part, parts.holder).0).ok_or(Refusal::InvalidValue)?;
        let height = scaled(image.size().1, width, image.size().0);
        self.resize_object(object, (width, height))
    }
}

/// The element of its run that holds the drawing `object` of `part`: the alternate content
/// around it, whose other branch shows it to an older reader, or the drawing itself.
fn object_unit(part: &XmlPart, object: NodeKey) -> NodeKey {
    let mut unit = object;
    let mut at = part.parent(object);
    while let Some(element) = at.filter(|element| !part.is(*element, W, "r")) {
        if part.is(element, MC, "AlternateContent") {
            unit = element;
        }
        at = part.parent(element);
    }
    unit
}

/// The byte of the text of `map` where the drawing `object` of `part` stands.
fn offset_in(part: &XmlPart, map: &TextSourceMap, object: NodeKey) -> Option<usize> {
    let unit = object_unit(part, object);
    let stop = map.walk().stops.iter().find(|stop| stop.node == unit)?;
    Some(stop.at)
}

impl SourceDocument {
    /// The range of the character that stands for the drawing `object` in the text of its
    /// paragraph; none for a floating one, which takes no place in the text.
    #[must_use]
    pub fn object_range(&self, object: NodeKey) -> Option<EditRange> {
        let part = self.part_of(object);
        if ObjectParts::of(part, object)?.anchored {
            return None;
        }
        let paragraph = paragraph_of(part, object)?;
        let map = text_map(part, paragraph, self.markup_mode).ok()?;
        let start = offset_in(part, &map, object)?;
        let end = start + OBJECT_REPLACEMENT.len_utf8();
        let side = |offset, affinity| EditPosition {
            paragraph,
            offset,
            affinity,
        };
        Some(EditRange::new(
            side(start, Affinity::After),
            side(end, Affinity::Before),
        ))
    }
}
