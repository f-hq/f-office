//! Groups of drawings: several floating pictures, shapes and groups put into one drawing, each in
//! its place, and a group taken apart again. The picture, the shape or the inner group of a
//! member stays the element that it is, so that the text of a text box stays the same story.

use f_office_drawingml::shape::turned_clockwise;
use f_office_units::{
    Edges, Length, div_round_i128,
    scale::{FULL_TURN, QUARTER_TURN},
};
use f_office_xml::{NodeKey, XmlPart, escaped};

use super::super::object_layout::GroupMember;
use super::super::objects::{
    ObjectKind, ObjectParts, ObjectPlace, around, child, extent, is_on, number, order,
    paragraph_of, rotation, wrap,
};
use super::super::stories::story_of;
use super::super::{BlockChange, Refusal};
use super::objects::reach;
use super::picture::emus;
use super::shapes::{Frame, FrameContent, FrameName, Standing};
use super::{Work, first_key};
use crate::ns::{A, PIC, W, WP, WPG, WPS};

/// The fewest drawings of a group.
const FEWEST_MEMBERS: usize = 2;

/// The children of a group that are none of its drawings.
const GROUP_PROPERTIES: [&str; 4] = ["cNvPr", "cNvGrpSpPr", "grpSpPr", "extLst"];

/// The attributes of an anchor that keep the text away from a drawing.
const DISTANCES: [&str; 4] = ["distT", "distB", "distL", "distR"];

/// The frame of a drawing before its turn, in EMU from an edge that several count from.
#[derive(Clone, Copy, Debug)]
struct Place {
    left: i64,
    top: i64,
    width: i64,
    height: i64,
    /// Its clockwise turn about its middle.
    turn: i64,
}

impl Place {
    /// The edges of what it covers once it is turned.
    fn bounds(self) -> Edges<i64> {
        let (across, down) = reach((self.width, self.height), self.turn);
        let (width, height) = if is_sideways(self.turn) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let (left, top) = (
            self.left + (self.width - width) / 2,
            self.top + (self.height - height) / 2,
        );
        Edges {
            left: left - across,
            top: top - down,
            right: left + width + across,
            bottom: top + height + down,
        }
    }
}

/// Whether the quarter turn that `turn` is nearest to lays a drawing on its side.
const fn is_sideways(turn: i64) -> bool {
    (turn.rem_euclid(FULL_TURN) + QUARTER_TURN / 2) / QUARTER_TURN % 2 == 1
}

/// The transform of a group: its frame on the page, and the frame that its drawings count in.
#[derive(Clone, Copy, Debug)]
struct Transform {
    size: (i64, i64),
    from: (i64, i64),
    inner: (i64, i64),
    turn: i64,
    flips: (bool, bool),
}

/// The two numbers of the child `local` of the transform `transform`.
fn pair(part: &XmlPart, transform: NodeKey, local: &str, names: [&str; 2]) -> Option<(i64, i64)> {
    let node = child(part, transform, (A, local))?;
    Some((number(part, node, names[0]), number(part, node, names[1])))
}

impl Transform {
    /// The transform `node` of a group of `part` whose frame has the size `size`.
    fn of(part: &XmlPart, node: Option<NodeKey>, size: (i64, i64)) -> Self {
        let flip = |local| node.is_some_and(|node| is_on(part, node, local));
        Self {
            size,
            from: node
                .and_then(|node| pair(part, node, "chOff", ["x", "y"]))
                .unwrap_or_default(),
            inner: node
                .and_then(|node| pair(part, node, "chExt", ["cx", "cy"]))
                .unwrap_or(size),
            turn: node.map_or(0, |node| number(part, node, "rot")),
            flips: (flip("flipH"), flip("flipV")),
        }
    }

    /// The place on the page, from the top left of the group's frame, of a drawing in the group
    /// that stands at `held` there, with whether it is flipped once more across and down.
    fn place(&self, held: Place) -> Option<Place> {
        let scaled = |value: i64, size: i64, inner: i64| {
            if inner == 0 {
                return Some(value);
            }
            let value = i128::from(value) * i128::from(size);
            i64::try_from(div_round_i128(value, i128::from(inner))).ok()
        };
        let across = |value| scaled(value, self.size.0, self.inner.0);
        let down = |value| scaled(value, self.size.1, self.inner.1);
        // A drawing on its side grows across where the group grows down.
        let (width, height) = if is_sideways(held.turn) {
            (down(held.width)?, across(held.height)?)
        } else {
            (across(held.width)?, down(held.height)?)
        };
        // Twice the middle, which keeps a half.
        let mut middle = [
            across(2 * (held.left - self.from.0) + held.width)?,
            down(2 * (held.top - self.from.1) + held.height)?,
        ];
        let whole = [2 * self.size.0, 2 * self.size.1];
        if self.flips.0 {
            middle[0] = whole[0] - middle[0];
        }
        if self.flips.1 {
            middle[1] = whole[1] - middle[1];
        }
        let center = [self.size.0, self.size.1];
        let [x, y] = turned_clockwise(middle, center, self.turn).unwrap_or(middle);
        let own = if self.flips.0 == self.flips.1 {
            held.turn
        } else {
            -held.turn
        };
        Some(Place {
            left: (x - width) / 2,
            top: (y - height) / 2,
            width,
            height,
            turn: (own + self.turn).rem_euclid(FULL_TURN),
        })
    }
}

/// A drawing that goes into a group.
#[derive(Clone, Copy, Debug)]
struct Member {
    object: NodeKey,
    parts: ObjectParts,
    /// The picture, the shape or the group in it.
    content: NodeKey,
    place: Place,
    order: u32,
}

/// A drawing in a group.
#[derive(Clone, Copy, Debug)]
struct Inside {
    content: FrameContent,
    /// The element that holds its names.
    names: Option<NodeKey>,
    /// Its transform (`a:xfrm`).
    transform: NodeKey,
}

/// The place `place` moved by the two distances in EMU.
fn moved(place: ObjectPlace, (across, down): (i64, i64)) -> Result<ObjectPlace, Refusal> {
    let by = |from: Length, by| Length::from_emus(emus(from) + by).ok_or(Refusal::InvalidValue);
    Ok(match place {
        ObjectPlace::InText(_) => return Err(Refusal::InvalidValue),
        ObjectPlace::WithText {
            paragraph,
            left,
            top,
        } => ObjectPlace::WithText {
            paragraph,
            left: by(left, across)?,
            top: by(top, down)?,
        },
        ObjectPlace::OnPage {
            paragraph,
            left,
            top,
        } => ObjectPlace::OnPage {
            paragraph,
            left: by(left, across)?,
            top: by(top, down)?,
        },
    })
}

impl Work<'_> {
    /// The drawing of `member` with its place, when a group takes it: a floating picture, shape or
    /// group.
    fn member(&self, member: &GroupMember) -> Result<Member, Refusal> {
        let object = member.object;
        let parts = self.object_parts(object)?;
        let content = parts
            .content
            .filter(|_| parts.anchored && parts.shape.is_some())
            .ok_or(Refusal::NotEditable)?;
        let (width, height) = extent(&self.part, parts.holder);
        Ok(Member {
            object,
            parts,
            content,
            place: Place {
                left: emus(member.left),
                top: emus(member.top),
                width,
                height,
                turn: rotation(&self.part, parts),
            },
            order: order(&self.part, parts.holder),
        })
    }

    /// Puts the drawings `members` into one group whose frame, which covers them all, stands at
    /// `at`. Each keeps its place beside the others and its order from the back to the front.
    /// The group takes the order and the wrap of the front one. Drawings of which one is
    /// suggested and another is not, or that two people suggested, form no group, so that a
    /// review of one tells of it alone.
    pub(super) fn group_objects(
        &mut self,
        members: &[GroupMember],
        at: ObjectPlace,
    ) -> Result<(), Refusal> {
        let mut drawings = Vec::with_capacity(members.len());
        for member in members {
            drawings.push(self.member(member)?);
        }
        drawings.sort_by_key(|member| (member.order, member.object));
        let twice = (drawings.iter().zip(drawings.iter().skip(1)))
            .any(|(one, next)| one.object == next.object);
        let front = *drawings.last().ok_or(Refusal::InvalidValue)?;
        if twice || drawings.len() < FEWEST_MEMBERS {
            return Err(Refusal::InvalidValue);
        }
        let holder = self.holder_of(at)?;
        let story = story_of(&self.part, holder);
        let inserted = around(&self.part, front.object, &["ins", "moveTo"]);
        let author = |change: Option<NodeKey>| {
            change.map(|change| (self.part).attribute(change, Some(W), "author"))
        };
        for member in &drawings {
            let own = around(&self.part, member.object, &["ins", "moveTo"]);
            if story_of(&self.part, member.object) != story || author(own) != author(inserted) {
                return Err(Refusal::NotEditable);
            }
        }
        let bounds: Vec<Edges<i64>> = drawings.iter().map(|own| own.place.bounds()).collect();
        let least = |side: fn(&Edges<i64>) -> i64| bounds.iter().map(side).min().unwrap_or(0);
        let most = |side: fn(&Edges<i64>) -> i64| bounds.iter().map(side).max().unwrap_or(0);
        let (left, top) = (least(|own| own.left), least(|own| own.top));
        let size = (
            (most(|own| own.right) - left).max(1),
            (most(|own| own.bottom) - top).max(1),
        );
        let fits = |side| Length::from_emus(side).is_some_and(super::picture::in_file);
        if !fits(size.0) || !fits(size.1) {
            return Err(Refusal::InvalidValue);
        }
        let (cx, cy) = size;
        let empty = format!(
            concat!(
                r#"<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/>"#,
                r#"<a:chOff x="0" y="0"/><a:chExt cx="{cx}" cy="{cy}"/></a:xfrm></wpg:grpSpPr></wpg:wgp>"#
            ),
            cx = cx,
            cy = cy,
        );
        let frame = Frame {
            content: FrameContent::Group,
            name: FrameName::Numbered("Group"),
            alt: "",
            size,
        };
        let standing = Standing::As(inserted);
        let group = self.insert_drawing(at, (&frame, &empty), standing)?;
        let parts = ObjectParts::of(&self.part, group).ok_or(Refusal::NoSuchElement)?;
        let inside = parts.content.ok_or(Refusal::NoSuchElement)?;
        self.take_flow(front.parts.holder, parts.holder)?;
        let front_order = front.order.to_string();
        (self.part).set_attribute(parts.holder, None, "relativeHeight", &front_order)?;
        for member in drawings {
            let place = (member.place.left - left, member.place.top - top);
            self.put_into(inside, member, place)?;
        }
        Ok(())
    }

    /// Gives the anchor `to` the wrap of the anchor `from` and its distances from the text. An
    /// outline of one drawing is none of another, so the wrap follows the whole frame.
    pub(super) fn take_flow(&mut self, from: NodeKey, to: NodeKey) -> Result<(), Refusal> {
        let drawing = self.part.parent(from).ok_or(Refusal::NoSuchElement)?;
        let parts = ObjectParts::of(&self.part, drawing).ok_or(Refusal::NoSuchElement)?;
        self.set_wrap(to, wrap(&self.part, parts))?;
        for local in DISTANCES {
            if let Some(value) = self.part.attribute(from, None, local) {
                let value = value.to_owned();
                self.part.set_attribute(to, None, local, &value)?;
            }
        }
        Ok(())
    }

    /// Moves the picture, the shape or the group of `member` into the group `inside` at `place`,
    /// and takes its own frame away.
    fn put_into(
        &mut self,
        inside: NodeKey,
        member: Member,
        place: (i64, i64),
    ) -> Result<(), Refusal> {
        let Member {
            object,
            parts,
            content,
            place: held,
            ..
        } = member;
        self.object_changed(object)?;
        let transform = self
            .ensured_transform(parts, (held.width, held.height))?
            .ok_or(Refusal::NotEditable)?;
        self.set_offset(transform, place)?;
        let end = self.part.child_count(inside);
        if parts.kind == ObjectKind::Group {
            let inner = self.drawn_element(inside, (WPG, "wpg", "grpSp"), "", "");
            let inner = first_key(&self.part.replace_children(inside, end..end, &inner)?)?;
            self.move_children(content, inner)?;
            self.name_inside(inner, (WPG, "wpg"), parts)?;
        } else {
            self.part.move_node(content, inside, end)?;
            if parts.kind == ObjectKind::Shape {
                self.name_inside(content, (WPS, "wps"), parts)?;
            } else {
                self.describe_picture(content, parts)?;
            }
        }
        let unit = self.object_unit(object);
        let outer = self.part.parent(unit).ok_or(Refusal::NotEditable)?;
        self.remove(unit)?;
        self.remove_emptied(vec![outer])
    }

    /// Puts the top left corner of the transform `transform` at `place`.
    fn set_offset(&mut self, transform: NodeKey, place: (i64, i64)) -> Result<(), Refusal> {
        let offset = child(&self.part, transform, (A, "off")).ok_or(Refusal::NotEditable)?;
        for (local, value) in [("x", place.0), ("y", place.1)] {
            (self.part).set_attribute(offset, None, local, &value.to_string())?;
        }
        Ok(())
    }

    /// The name, the number and the description of the drawing of `parts` as attributes.
    fn names_of(&self, parts: ObjectParts) -> String {
        let own = child(&self.part, parts.holder, (WP, "docPr"));
        let value = |local| own.and_then(|own| self.part.attribute(own, None, local));
        let mut names = Vec::new();
        for local in ["id", "name", "descr"] {
            if let Some(value) = value(local) {
                names.push(format!(r#"{local}="{}""#, escaped(value)));
            }
        }
        names.join(" ")
    }

    /// Gives the shape or the inner group `content`, of a namespace with its prefix, the name and
    /// the description of the drawing of `parts`.
    fn name_inside(
        &mut self,
        content: NodeKey,
        (namespace, prefix): (&'static str, &str),
        parts: ObjectParts,
    ) -> Result<(), Refusal> {
        if let Some(old) = child(&self.part, content, (namespace, "cNvPr")) {
            self.remove(old)?;
        }
        let names = self.names_of(parts);
        let own = self.drawn_element(content, (namespace, prefix, "cNvPr"), &names, "");
        self.part.replace_children(content, 0..0, &own)?;
        Ok(())
    }

    /// Gives the picture `picture` the description of the drawing of `parts` when it has none.
    fn describe_picture(&mut self, picture: NodeKey, parts: ObjectParts) -> Result<(), Refusal> {
        let own = child(&self.part, picture, (PIC, "nvPicPr"))
            .and_then(|names| child(&self.part, names, (PIC, "cNvPr")));
        let held = child(&self.part, parts.holder, (WP, "docPr"))
            .and_then(|own| self.part.attribute(own, None, "descr"))
            .map(str::to_owned);
        if let (Some(own), Some(held)) = (own, held)
            && self.part.attribute(own, None, "descr").is_none()
        {
            self.part.set_attribute(own, None, "descr", &held)?;
        }
        Ok(())
    }

    /// Takes the group `object`, whose frame stands at `at`, apart: each drawing in it floats at
    /// the place that it had, with the wrap of the group, and in the order that it had.
    pub(super) fn ungroup_object(
        &mut self,
        object: NodeKey,
        at: ObjectPlace,
    ) -> Result<(), Refusal> {
        let parts = self.object_parts(object)?;
        let group = parts
            .content
            .filter(|_| parts.anchored && parts.kind == ObjectKind::Group)
            .ok_or(Refusal::NotEditable)?;
        let holder = self.holder_of(at)?;
        if story_of(&self.part, holder) != story_of(&self.part, object) {
            return Err(Refusal::NotEditable);
        }
        let is_property =
            |node: NodeKey| (GROUP_PROPERTIES.iter()).any(|local| self.part.is(node, WPG, local));
        let inside: Vec<NodeKey> = (self.part.children(group))
            .filter(|node| self.part.name(*node).is_some() && !is_property(*node))
            .collect();
        let size = extent(&self.part, parts.holder);
        let transform = Transform::of(&self.part, parts.transform(&self.part), size);
        let first = order(&self.part, parts.holder);
        self.make_order_room(parts.holder, (first, inside.len()))?;
        self.object_changed(object)?;
        let inserted = around(&self.part, object, &["ins", "moveTo"]);
        for (index, node) in inside.into_iter().enumerate() {
            let front = u32::try_from(index).map_err(|_| Refusal::NoFreeNumber)?;
            let front = first.checked_add(front).ok_or(Refusal::NoFreeNumber)?;
            self.take_out(node, (&transform, at), (parts.holder, front, inserted))?;
        }
        let unit = self.object_unit(object);
        let outer = self.part.parent(unit).ok_or(Refusal::NotEditable)?;
        self.remove(unit)?;
        self.remove_emptied(vec![outer])
    }

    /// Moves each floating drawing in front of the anchor `group`, whose order is `first`, so far
    /// to the front that `count` drawings can take the place of the group.
    fn make_order_room(
        &mut self,
        group: NodeKey,
        (first, count): (u32, usize),
    ) -> Result<(), Refusal> {
        let more = u32::try_from(count.saturating_sub(1)).map_err(|_| Refusal::NoFreeNumber)?;
        let last = first.checked_add(more).ok_or(Refusal::NoFreeNumber)?;
        let above: Vec<(u32, NodeKey)> = (self.floating_order().into_iter())
            .filter(|(order, anchor)| *order > first && *anchor != group)
            .collect();
        if above.iter().all(|(order, _)| *order > last) {
            return Ok(());
        }
        for (order, anchor) in above {
            let order = order.checked_add(more).ok_or(Refusal::NoFreeNumber)?;
            (self.part).set_attribute(anchor, None, "relativeHeight", &order.to_string())?;
            self.object_changed(anchor)?;
        }
        Ok(())
    }

    /// What the drawing `node` in a group is, its names and its transform.
    fn inside_of(&self, node: NodeKey) -> Result<Inside, Refusal> {
        let (content, names, shape) = if self.part.is(node, PIC, "pic") {
            let names = child(&self.part, node, (PIC, "nvPicPr"));
            let names = names.and_then(|names| child(&self.part, names, (PIC, "cNvPr")));
            (FrameContent::Picture, names, (PIC, "spPr"))
        } else if self.part.is(node, WPS, "wsp") {
            let names = child(&self.part, node, (WPS, "cNvPr"));
            (FrameContent::Shape, names, (WPS, "spPr"))
        } else if self.part.is(node, WPG, "grpSp") {
            let names = child(&self.part, node, (WPG, "cNvPr"));
            (FrameContent::Group, names, (WPG, "grpSpPr"))
        } else {
            return Err(Refusal::NotEditable);
        };
        let transform = child(&self.part, node, shape)
            .and_then(|shape| child(&self.part, shape, (A, "xfrm")))
            .ok_or(Refusal::NotEditable)?;
        Ok(Inside {
            content,
            names,
            transform,
        })
    }

    /// The place of the drawing of the transform `own` in its group.
    fn place_inside(&self, own: NodeKey) -> Place {
        let of = |local, names| pair(&self.part, own, local, names).unwrap_or_default();
        let ((left, top), (width, height)) = (of("off", ["x", "y"]), of("ext", ["cx", "cy"]));
        Place {
            left,
            top,
            width,
            height,
            turn: number(&self.part, own, "rot"),
        }
    }

    /// Gives the drawing `node` in a group of the transform `transform`, whose frame stands at
    /// `at`, a frame of its own with the wrap of the anchor `group`, the order `front` and the
    /// tracked change `inserted`.
    fn take_out(
        &mut self,
        node: NodeKey,
        (transform, at): (&Transform, ObjectPlace),
        (group, front, inserted): (NodeKey, u32, Option<NodeKey>),
    ) -> Result<(), Refusal> {
        let inside = self.inside_of(node)?;
        let place = transform.place(self.place_inside(inside.transform));
        let place = place.ok_or(Refusal::InvalidValue)?;
        let said = |local| {
            let value = (inside.names).and_then(|names| self.part.attribute(names, None, local));
            value.unwrap_or_default().to_owned()
        };
        let (name, alt) = (said("name"), said("descr"));
        let frame = Frame {
            content: inside.content,
            name: if name.is_empty() {
                FrameName::Numbered("Object")
            } else {
                FrameName::Kept(&name)
            },
            alt: &alt,
            size: (place.width, place.height),
        };
        let empty = if inside.content == FrameContent::Group {
            "<wpg:wgp/>"
        } else {
            ""
        };
        let at = moved(at, (place.left, place.top))?;
        let drawing = self.insert_drawing(at, (&frame, empty), Standing::As(inserted))?;
        self.fill_frame(drawing, node, &inside)?;
        self.turn_out(inside.transform, place, transform.flips)?;
        let parts = ObjectParts::of(&self.part, drawing).ok_or(Refusal::NoSuchElement)?;
        let size = (place.width, place.height);
        self.set_reach(parts, (size, 0), (size, place.turn))?;
        self.take_flow(group, parts.holder)?;
        (self.part).set_attribute(parts.holder, None, "relativeHeight", &front.to_string())?;
        let paragraph = paragraph_of(&self.part, drawing).ok_or(Refusal::NoSuchParagraph)?;
        self.changes
            .record(BlockChange::Changed { node: paragraph });
        Ok(())
    }

    /// Moves the drawing `node` of a group into the new frame `drawing`, which takes its names.
    fn fill_frame(
        &mut self,
        drawing: NodeKey,
        node: NodeKey,
        inside: &Inside,
    ) -> Result<(), Refusal> {
        let data = child(&self.part, drawing, (WP, "anchor"))
            .and_then(|anchor| child(&self.part, anchor, (A, "graphic")))
            .and_then(|graphic| child(&self.part, graphic, (A, "graphicData")))
            .ok_or(Refusal::NoSuchElement)?;
        if inside.content == FrameContent::Group {
            let whole = child(&self.part, data, (WPG, "wgp")).ok_or(Refusal::NoSuchElement)?;
            self.move_children(node, whole)?;
        } else {
            self.part.move_node(node, data, 0)?;
        }
        // The frame of a picture has the names beside those of the picture.
        match inside
            .names
            .filter(|_| inside.content != FrameContent::Picture)
        {
            Some(names) => self.remove(names),
            None => Ok(()),
        }
    }

    /// Moves the children of `from` into the empty element `to`.
    fn move_children(&mut self, from: NodeKey, to: NodeKey) -> Result<(), Refusal> {
        let children: Vec<NodeKey> = self.part.children(from).collect();
        for (index, child) in children.into_iter().enumerate() {
            self.part.move_node(child, to, index)?;
        }
        Ok(())
    }

    /// Gives the transform `own` of a drawing that came out of a group its size and its turn at
    /// `place`, and the flips `flips` of the group once more.
    fn turn_out(&mut self, own: NodeKey, place: Place, flips: (bool, bool)) -> Result<(), Refusal> {
        self.set_offset(own, (0, 0))?;
        self.set_number(own, "rot", place.turn)?;
        for (local, flips) in [("flipH", flips.0), ("flipV", flips.1)] {
            if flips {
                let on = !is_on(&self.part, own, local);
                self.set_number(own, local, i64::from(on))?;
            }
        }
        match child(&self.part, own, (A, "ext")) {
            Some(ext) => self.set_size(ext, (place.width, place.height)),
            None => Ok(()),
        }
    }
}
