//! The pictures and shapes of a source as an editor handles them (**Placed object**): what the
//! markup of a drawing (`w:drawing`) says of its size, its turn, its wrap, its crop, its order
//! and its alternative text, and the choices that the edits of a drawing take.

use std::ops::Range;
use std::sync::Arc;

use f_office_units::scale::FULL_TURN;
use f_office_units::{Edges, Length};
use f_office_xml::{NodeKey, XmlPart};

use super::EditPosition;
use super::markup::{index_in_parent, w_child};
use crate::ns::{A, C, PIC, W, WP, WPG, WPS};
use crate::on_off;

/// The file of a picture that the markup of an object names by the ID of a relationship
/// (**Object file**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObjectFile {
    /// The ID that the markup names it by (`r:embed`).
    pub id: String,
    /// The extension of its name, such as `png`.
    pub extension: String,
    /// Its bytes.
    pub data: Arc<[u8]>,
}

impl ObjectFile {
    /// The file `data` of the extension `extension` that markup names by `id`.
    #[must_use]
    pub const fn new(id: String, extension: String, data: Arc<[u8]>) -> Self {
        Self {
            id,
            extension,
            data,
        }
    }
}

/// What a drawing shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectKind {
    /// A picture (`pic:pic`).
    Picture,
    /// A shape or a text box (`wps:wsp`).
    Shape,
    /// A group of shapes and pictures (`wpg:wgp`).
    Group,
    /// A chart (`c:chart`).
    Chart,
    /// Another graphic, such as a SmartArt drawing or a canvas.
    Other,
}

/// How the text flows around a drawing (**Object wrap**), as Word's Layout Options list it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectWrap {
    /// In line with the text (`wp:inline`).
    InLine,
    /// Around the drawing's box (`wp:wrapSquare`).
    Square,
    /// Along the drawing's outline (`wp:wrapTight`).
    Tight,
    /// Along the drawing's outline and into its open parts (`wp:wrapThrough`).
    Through,
    /// Above and below the drawing only (`wp:wrapTopAndBottom`).
    TopAndBottom,
    /// Over the drawing, which lies behind the text.
    Behind,
    /// Under the drawing, which lies in front of the text.
    InFront,
}

impl ObjectWrap {
    /// Whether a drawing with this wrap floats beside the text's lines.
    #[must_use]
    pub const fn floats(self) -> bool {
        !matches!(self, Self::InLine)
    }
}

/// How far an edit moves a drawing in the order of the drawings that lie over each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectOrder {
    /// Before the next drawing in front of it.
    Forward,
    /// Behind the next drawing behind it.
    Backward,
    /// Before every drawing.
    Front,
    /// Behind every drawing.
    Back,
}

/// Where an edit puts a drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectPlace {
    /// In line with the text at a place.
    InText(EditPosition),
    /// Floating, held by a paragraph, and moving with its text.
    WithText {
        /// The paragraph that holds the drawing.
        paragraph: NodeKey,
        /// The left edge of the drawing from the left edge of the paragraph's column.
        left: Length,
        /// The top of the drawing from the top of the paragraph.
        top: Length,
    },
    /// Floating at a fixed place of the page that shows a paragraph.
    OnPage {
        /// The paragraph that holds the drawing.
        paragraph: NodeKey,
        /// The left edge of the drawing from the left edge of the page.
        left: Length,
        /// The top of the drawing from the top of the page.
        top: Length,
    },
}

/// What the markup of a drawing says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObjectProperties {
    /// What it shows.
    pub kind: ObjectKind,
    /// Its width before its turn (`wp:extent/@cx`).
    pub width: Length,
    /// Its height before its turn (`wp:extent/@cy`).
    pub height: Length,
    /// Its clockwise turn about its middle in 60,000ths of a degree, from 0 up to a full turn.
    pub rotation: i64,
    /// How the text flows around it.
    pub wrap: ObjectWrap,
    /// Whether it moves with the text: true in line with it, and for a floating one whose
    /// height on the page counts from its paragraph or its line.
    pub moves_with_text: bool,
    /// The part of its picture that each side cuts off (`a:srcRect`), in 1,000ths of a percent
    /// of the picture's side; negative where the frame reaches past the picture.
    pub crop: Edges<i64>,
    /// Its place in the order of the floating drawings (`relativeHeight`); 0 in line.
    pub order: u32,
    /// The text that describes it (`wp:docPr/@descr`), empty when it has none.
    pub alt: String,
    /// Whether a tracked change deleted it.
    pub deleted: bool,
    /// Whether it is a shape that holds text of its own, as a text box does (`wps:txbx`).
    pub holds_text: bool,
}

/// A picture or a shape on a page of a laid out document (**Placed object**): its element, its
/// place and what its markup says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlacedObject {
    /// The element of the drawing (`w:drawing`), which its edits name. It stays through every
    /// edit of the drawing.
    pub node: NodeKey,
    /// The paragraph that holds it.
    pub paragraph: NodeKey,
    /// The edges of its frame on the page before its turn about the frame's middle.
    pub bounds: Edges<Length>,
    /// What its markup says of it.
    pub properties: ObjectProperties,
}

/// The child element of `node` with the name `local` in the namespace `namespace`.
pub(super) fn child(
    part: &XmlPart,
    node: NodeKey,
    (namespace, local): (&str, &str),
) -> Option<NodeKey> {
    part.children(node)
        .find(|child| part.is(*child, namespace, local))
}

/// The elements of a drawing that its edits change.
#[derive(Clone, Copy, Debug)]
pub(super) struct ObjectParts {
    /// The `wp:inline` or the `wp:anchor` of the drawing.
    pub(super) holder: NodeKey,
    /// Whether the holder is a `wp:anchor`.
    pub(super) anchored: bool,
    /// What the drawing shows.
    pub(super) kind: ObjectKind,
    /// The picture, shape or group within its graphic.
    pub(super) content: Option<NodeKey>,
    /// The properties that hold the turn and the size of the content.
    pub(super) shape: Option<NodeKey>,
}

impl ObjectParts {
    /// The elements of the drawing `drawing` (`w:drawing`) of `part`; none for another element
    /// and for a drawing without an inline or an anchor.
    pub(super) fn of(part: &XmlPart, drawing: NodeKey) -> Option<Self> {
        if !part.is(drawing, W, "drawing") || part.parent(drawing).is_none() {
            return None;
        }
        let (holder, anchored) = match child(part, drawing, (WP, "anchor")) {
            Some(anchor) => (anchor, true),
            None => (child(part, drawing, (WP, "inline"))?, false),
        };
        let data = child(part, holder, (A, "graphic"))
            .and_then(|graphic| child(part, graphic, (A, "graphicData")));
        let found = |name: (&str, &str)| data.and_then(|data| child(part, data, name));
        let (kind, content, shape) = if let Some(picture) = found((PIC, "pic")) {
            (ObjectKind::Picture, Some(picture), Some((PIC, "spPr")))
        } else if let Some(shape) = found((WPS, "wsp")) {
            (ObjectKind::Shape, Some(shape), Some((WPS, "spPr")))
        } else if let Some(group) = found((WPG, "wgp")) {
            (ObjectKind::Group, Some(group), Some((WPG, "grpSpPr")))
        } else if found((C, "chart")).is_some() {
            (ObjectKind::Chart, None, None)
        } else {
            (ObjectKind::Other, None, None)
        };
        Some(Self {
            holder,
            anchored,
            kind,
            content,
            shape: content
                .zip(shape)
                .and_then(|(content, name)| child(part, content, name)),
        })
    }

    /// The transform of the drawing's content (`a:xfrm`).
    pub(super) fn transform(self, part: &XmlPart) -> Option<NodeKey> {
        child(part, self.shape?, (A, "xfrm"))
    }

    /// The fill of the drawing's picture (`pic:blipFill`).
    pub(super) fn fill(self, part: &XmlPart) -> Option<NodeKey> {
        child(part, self.content?, (PIC, "blipFill"))
    }
}

/// The whole number of the attribute `local` of `node`, or 0.
pub(super) fn number(part: &XmlPart, node: NodeKey, local: &str) -> i64 {
    part.attribute(node, None, local)
        .and_then(f_office_drawingml::integer)
        .unwrap_or(0)
}

/// The size of a drawing's frame in EMU (`wp:extent`).
pub(super) fn extent(part: &XmlPart, holder: NodeKey) -> (i64, i64) {
    let side = |extent, local| {
        part.attribute(extent, None, local)
            .and_then(f_office_drawingml::emus)
            .unwrap_or(0)
    };
    child(part, holder, (WP, "extent"))
        .map_or((0, 0), |extent| (side(extent, "cx"), side(extent, "cy")))
}

/// The turn of the content of `parts` in 60,000ths of a degree, from 0 up to a full turn.
pub(super) fn rotation(part: &XmlPart, parts: ObjectParts) -> i64 {
    parts
        .transform(part)
        .map_or(0, |transform| number(part, transform, "rot"))
        .rem_euclid(FULL_TURN)
}

/// The wrap of the drawing of `parts`.
pub(super) fn wrap(part: &XmlPart, parts: ObjectParts) -> ObjectWrap {
    if !parts.anchored {
        return ObjectWrap::InLine;
    }
    let has = |local| child(part, parts.holder, (WP, local)).is_some();
    if has("wrapSquare") {
        ObjectWrap::Square
    } else if has("wrapTight") {
        ObjectWrap::Tight
    } else if has("wrapThrough") {
        ObjectWrap::Through
    } else if has("wrapTopAndBottom") {
        ObjectWrap::TopAndBottom
    } else if is_behind(part, parts.holder) {
        ObjectWrap::Behind
    } else {
        ObjectWrap::InFront
    }
}

/// Whether the anchor `anchor` lies behind the text (`behindDoc`).
pub(super) fn is_behind(part: &XmlPart, anchor: NodeKey) -> bool {
    is_on(part, anchor, "behindDoc")
}

/// Whether the attribute `local` of `node` says yes.
pub(super) fn is_on(part: &XmlPart, node: NodeKey, local: &str) -> bool {
    part.attribute(node, None, local).and_then(on_off::read) == Some(true)
}

/// The place of the anchor `anchor` in the order of the drawings (`relativeHeight`).
pub(super) fn order(part: &XmlPart, anchor: NodeKey) -> u32 {
    u32::try_from(number(part, anchor, "relativeHeight")).unwrap_or(0)
}

/// The paragraph that holds `node`, the nearest around it.
pub(crate) fn paragraph_of(part: &XmlPart, node: NodeKey) -> Option<NodeKey> {
    let mut at = part.parent(node);
    while let Some(element) = at {
        if part.is(element, W, "p") {
            return Some(element);
        }
        at = part.parent(element);
    }
    None
}

/// The nearest element around `node` within its paragraph with one of the names `names` of
/// WordprocessingML.
pub(super) fn around(part: &XmlPart, node: NodeKey, names: &[&str]) -> Option<NodeKey> {
    let mut at = part.parent(node);
    while let Some(element) = at.filter(|element| !part.is(*element, W, "p")) {
        if names.iter().any(|local| part.is(element, W, local)) {
            return Some(element);
        }
        at = part.parent(element);
    }
    None
}

/// What the markup of the drawing `drawing` of `part` says of it; none for an element that is
/// no drawing with an inline or an anchor.
pub(crate) fn properties(part: &XmlPart, drawing: NodeKey) -> Option<ObjectProperties> {
    let parts = ObjectParts::of(part, drawing)?;
    let (width, height) = extent(part, parts.holder);
    let from = child(part, parts.holder, (WP, "positionV"))
        .and_then(|position| part.attribute(position, None, "relativeFrom"));
    let cut = parts
        .fill(part)
        .and_then(|fill| child(part, fill, (A, "srcRect")));
    let side = |local| cut.map_or(0, |cut| number(part, cut, local));
    Some(ObjectProperties {
        kind: parts.kind,
        width: Length::from_emus(width)?,
        height: Length::from_emus(height)?,
        rotation: rotation(part, parts),
        wrap: wrap(part, parts),
        moves_with_text: !parts.anchored || matches!(from, Some("paragraph" | "line")),
        crop: Edges {
            left: side("l"),
            top: side("t"),
            right: side("r"),
            bottom: side("b"),
        },
        order: if parts.anchored {
            order(part, parts.holder)
        } else {
            0
        },
        alt: child(part, parts.holder, (WP, "docPr"))
            .and_then(|own| part.attribute(own, None, "descr"))
            .unwrap_or_default()
            .to_owned(),
        deleted: around(part, drawing, &["del", "moveFrom"]).is_some(),
        holds_text: parts.kind == ObjectKind::Shape
            && parts
                .content
                .is_some_and(|shape| child(part, shape, (WPS, "txbx")).is_some()),
    })
}

/// The run that holds `node`.
pub(super) fn run_of(part: &XmlPart, node: NodeKey) -> Option<NodeKey> {
    around(part, node, &["r"])
}

/// Whether the run `run` holds something beside its properties and `node`.
pub(super) fn holds_more(part: &XmlPart, run: NodeKey, node: NodeKey) -> bool {
    let properties = w_child(part, run, "rPr");
    part.children(run)
        .any(|child| child != node && Some(child) != properties && part.name(child).is_some())
}

/// The drawings within `nodes`, in their order, without those in the text of another.
fn outer_drawings(part: &XmlPart, nodes: &[NodeKey]) -> Vec<NodeKey> {
    let mut found = Vec::new();
    let mut stack: Vec<NodeKey> = nodes.iter().rev().copied().collect();
    while let Some(node) = stack.pop() {
        if part.is(node, W, "drawing") {
            found.push(node);
            continue;
        }
        let from = stack.len();
        stack.extend(part.children(node));
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    found
}

/// Puts `markup` in place of the children `range` of `parent`. The drawings in them that stand in
/// `markup` unchanged stay the elements that they are, so that a selection of one and the stories
/// of its text boxes stay.
pub(super) fn replace_keeping_drawings(
    part: &mut XmlPart,
    parent: NodeKey,
    range: Range<usize>,
    markup: &str,
) -> Result<(), f_office_xml::Error> {
    let replaced: Vec<NodeKey> = part
        .children(parent)
        .skip(range.start)
        .take(range.len())
        .collect();
    let old = outer_drawings(part, &replaced);
    if old.is_empty() || markup.is_empty() {
        return part.replace_children(parent, range, markup).map(drop);
    }
    let written = part.replace_children(parent, range.end..range.end, markup)?;
    let new = outer_drawings(part, &written);
    let mut next = 0;
    for old in old {
        let bytes = part.node_bytes(old);
        let mut left = new.iter().enumerate().skip(next);
        let Some((at, new)) = left.find(|(_, new)| part.node_bytes(**new) == bytes) else {
            // It is gone, or it changed.
            continue;
        };
        next = at + 1;
        let new = *new;
        if let Some(holder) = part.parent(new)
            && let Some(at) = index_in_parent(part, new)
        {
            part.replace_children(holder, at..at + 1, "")?;
            part.move_node(old, holder, at)?;
        }
    }
    part.replace_children(parent, range, "").map(drop)
}
