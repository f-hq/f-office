//! What the tabs of Word's Layout dialog, its wrap points and its picture styles say of a drawing,
//! as the markup holds it, and the values that the edits of each take.

use std::sync::Arc;

use f_office_units::{Edges, Length};
use f_office_xml::{NodeKey, XmlPart};

use super::SourceDocument;
use super::markup::elements_within;
use super::object_files::file_id;
use super::objects::{ObjectKind, ObjectParts, ObjectPlace, child, number};
use crate::ns::{A, ASVG, PIC, WP, WPG, WPS};
use crate::on_off;

/// A basic shape that an edit draws (**New shape**), by its name in Word's gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShapeKind {
    /// A rectangle.
    Rectangle,
    /// A rectangle with rounded corners.
    RoundedRectangle,
    /// An oval.
    Oval,
    /// A line between two corners of its frame.
    Line,
    /// A line with an arrow head at its end.
    Arrow,
    /// A box that holds text, which an edit can write at once.
    TextBox,
}

/// A shape that an edit draws, with Word's look of a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewShape {
    /// What it is.
    pub kind: ShapeKind,
    /// Its width; zero for an upright line.
    pub width: Length,
    /// Its height; zero for a level line.
    pub height: Length,
    /// Whether its left and right sides change places, as for a line that runs to the left.
    pub flip_across: bool,
    /// Whether its top and bottom change places, as for a line that runs upward.
    pub flip_down: bool,
}

impl NewShape {
    /// The shape `kind` of `width` by `height`.
    #[must_use]
    pub const fn new(kind: ShapeKind, width: Length, height: Length) -> Self {
        Self {
            kind,
            width,
            height,
            flip_across: false,
            flip_down: false,
        }
    }

    /// The shape with its sides or its top and bottom in each other's place.
    #[must_use]
    pub const fn flipped(mut self, across: bool, down: bool) -> Self {
        self.flip_across = across;
        self.flip_down = down;
        self
    }
}

/// A corner of the outline along which text wraps around a drawing (**Wrap point**), from the top
/// left corner of its frame: 21,600 is its whole width across and its whole height down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrapPoint {
    /// The place across.
    pub x: i64,
    /// The place down.
    pub y: i64,
}

/// A drawing that goes into a group (**Group member**), with the place of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GroupMember {
    /// The drawing (`w:drawing`).
    pub object: NodeKey,
    /// The left edge of its frame before its turn, from an edge that every member counts from,
    /// such as the left edge of the page.
    pub left: Length,
    /// The top of its frame before its turn, counted likewise.
    pub top: Length,
}

impl GroupMember {
    /// The drawing `object`, whose frame lies at `left` and `top`.
    #[must_use]
    pub const fn new(object: NodeKey, left: Length, top: Length) -> Self {
        Self { object, left, top }
    }
}

/// An area of the page from which the place of a drawing across counts
/// (`wp:positionH/@relativeFrom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AcrossFrom {
    /// The text between the margins.
    Margin,
    /// The page.
    Page,
    /// The column of the text that holds the drawing.
    Column,
    /// The character at which it stands.
    Character,
    /// The left margin.
    LeftMargin,
    /// The right margin.
    RightMargin,
    /// The margin at the spine.
    InsideMargin,
    /// The margin at the outer edge.
    OutsideMargin,
}

/// An area of the page from which the place of a drawing down counts
/// (`wp:positionV/@relativeFrom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DownFrom {
    /// The text between the margins.
    Margin,
    /// The page.
    Page,
    /// The paragraph that holds the drawing, with which it then moves.
    Paragraph,
    /// The line at which it stands, with which it then moves.
    Line,
    /// The top margin.
    TopMargin,
    /// The bottom margin.
    BottomMargin,
    /// The margin that Word calls the inside one.
    InsideMargin,
    /// The margin that Word calls the outside one.
    OutsideMargin,
}

/// The side of its area at which a drawing stands across.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AcrossAlign {
    /// At the left.
    Left,
    /// In the middle.
    Center,
    /// At the right.
    Right,
    /// At the spine.
    Inside,
    /// At the outer edge.
    Outside,
}

/// The side of its area at which a drawing stands down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DownAlign {
    /// At the top.
    Top,
    /// In the middle.
    Center,
    /// At the bottom.
    Bottom,
    /// At the side that Word calls the inside one.
    Inside,
    /// At the side that Word calls the outside one.
    Outside,
}

/// Where a drawing stands in its area: at a distance from its start, or at one of its sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisPlace<S> {
    /// At this distance from the left edge or the top of the area (`wp:posOffset`).
    Offset(Length),
    /// At this side of the area (`wp:align`).
    Align(S),
}

/// The Position tab of a floating drawing (**Object position**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObjectPosition {
    /// Its place across, and the area that it counts from.
    pub across: (AcrossFrom, AxisPlace<AcrossAlign>),
    /// Its place down, and the area that it counts from. It moves with its text when it counts
    /// from the paragraph or the line.
    pub down: (DownFrom, AxisPlace<DownAlign>),
    /// Whether the paragraph that holds it stays the same when it moves (`locked`).
    pub lock_anchor: bool,
    /// Whether it may lie over another floating drawing (`allowOverlap`).
    pub allow_overlap: bool,
    /// Whether it counts from the cell of a table that holds it (`layoutInCell`).
    pub in_cell: bool,
}

impl ObjectPosition {
    /// The place `across` and `down` with Word's choices for a new drawing: it may lie over
    /// others, counts from its cell, and its anchor is free.
    #[must_use]
    pub const fn new(
        across: (AcrossFrom, AxisPlace<AcrossAlign>),
        down: (DownFrom, AxisPlace<DownAlign>),
    ) -> Self {
        Self {
            across,
            down,
            lock_anchor: false,
            allow_overlap: true,
            in_cell: true,
        }
    }
}

/// The sides of a drawing on which text runs beside it (`wrapText`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WrapSides {
    /// On both.
    #[default]
    Both,
    /// On the left alone.
    Left,
    /// On the right alone.
    Right,
    /// On the wider one alone.
    Largest,
}

/// The border that an edit gives a picture (**Picture border**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureBorder {
    /// Its color as six hexadecimal digits, such as `FF0000`.
    pub color: String,
    /// Its width.
    pub width: Length,
}

impl PictureBorder {
    /// A border of the color `color`, `width` wide.
    #[must_use]
    pub const fn new(color: String, width: Length) -> Self {
        Self { color, width }
    }
}

/// A style of Word's Picture Styles gallery, by its name there (**Picture style**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureStyle {
    /// `Simple Frame, White`.
    SimpleFrameWhite,
    /// `Drop Shadow Rectangle`.
    DropShadowRectangle,
    /// `Reflected Rounded Rectangle`.
    ReflectedRoundedRectangle,
    /// `Soft Edge Rectangle`.
    SoftEdgeRectangle,
    /// `Center Shadow Rectangle`.
    CenterShadowRectangle,
    /// `Soft Edge Oval`.
    SoftEdgeOval,
}

impl PictureStyle {
    /// Every style, in the order of Word's gallery.
    pub const ALL: [Self; 6] = [
        Self::SimpleFrameWhite,
        Self::DropShadowRectangle,
        Self::ReflectedRoundedRectangle,
        Self::SoftEdgeRectangle,
        Self::CenterShadowRectangle,
        Self::SoftEdgeOval,
    ];
}

/// Where the caption of a figure or a table goes (**New caption**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptionPlace {
    /// In a paragraph of its own above the block `block`, a paragraph or a table.
    Above(NodeKey),
    /// In a paragraph of its own below the block `block`.
    Below(NodeKey),
    /// In a text box of its own, as Word puts the caption of a floating drawing: as wide as the
    /// drawing `object` and at the place `at`.
    Beside {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// Where the box goes.
        at: ObjectPlace,
    },
}

/// A caption that an edit inserts: its label, its number from a field, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewCaption {
    /// The label, such as `Figure`, which also names the sequence of the numbers.
    pub label: String,
    /// The text after the number, as written, such as `: A map`; it may be empty.
    pub text: String,
    /// Where it goes.
    pub place: CaptionPlace,
}

impl NewCaption {
    /// The caption of the label `label` with `text` after its number at `place`.
    #[must_use]
    pub const fn new(label: String, text: String, place: CaptionPlace) -> Self {
        Self { label, text, place }
    }
}

/// The file of a picture as its document holds it, to save on its own (**Saved picture**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SavedPicture {
    /// The bytes, those of the file that the document holds, without the picture's crop and
    /// effects.
    pub data: Arc<[u8]>,
    /// The extension of its name, such as `png`.
    pub extension: String,
    /// Its media type, such as `image/png`.
    pub content_type: &'static str,
}

/// The names of the areas across in the markup.
pub(super) const ACROSS: [(AcrossFrom, &str); 8] = [
    (AcrossFrom::Margin, "margin"),
    (AcrossFrom::Page, "page"),
    (AcrossFrom::Column, "column"),
    (AcrossFrom::Character, "character"),
    (AcrossFrom::LeftMargin, "leftMargin"),
    (AcrossFrom::RightMargin, "rightMargin"),
    (AcrossFrom::InsideMargin, "insideMargin"),
    (AcrossFrom::OutsideMargin, "outsideMargin"),
];

/// The names of the areas down in the markup.
pub(super) const DOWN: [(DownFrom, &str); 8] = [
    (DownFrom::Margin, "margin"),
    (DownFrom::Page, "page"),
    (DownFrom::Paragraph, "paragraph"),
    (DownFrom::Line, "line"),
    (DownFrom::TopMargin, "topMargin"),
    (DownFrom::BottomMargin, "bottomMargin"),
    (DownFrom::InsideMargin, "insideMargin"),
    (DownFrom::OutsideMargin, "outsideMargin"),
];

/// The names of the sides across in the markup.
pub(super) const ACROSS_SIDES: [(AcrossAlign, &str); 5] = [
    (AcrossAlign::Left, "left"),
    (AcrossAlign::Center, "center"),
    (AcrossAlign::Right, "right"),
    (AcrossAlign::Inside, "inside"),
    (AcrossAlign::Outside, "outside"),
];

/// The names of the sides down in the markup.
pub(super) const DOWN_SIDES: [(DownAlign, &str); 5] = [
    (DownAlign::Top, "top"),
    (DownAlign::Center, "center"),
    (DownAlign::Bottom, "bottom"),
    (DownAlign::Inside, "inside"),
    (DownAlign::Outside, "outside"),
];

/// The names of the sides of a wrap in the markup.
pub(super) const SIDES: [(WrapSides, &str); 4] = [
    (WrapSides::Both, "bothSides"),
    (WrapSides::Left, "left"),
    (WrapSides::Right, "right"),
    (WrapSides::Largest, "largest"),
];

/// The value that `names` gives the name `name`.
fn named<T: Copy>(names: &[(T, &str)], name: &str) -> Option<T> {
    let found = names.iter().find(|(_, known)| *known == name.trim());
    found.map(|(value, _)| *value)
}

/// The name that `names` gives the value `value`.
pub(super) fn name_of<T: Copy + PartialEq>(
    names: &[(T, &'static str)],
    value: T,
) -> Option<&'static str> {
    let found = names.iter().find(|(known, _)| *known == value);
    found.map(|(_, name)| *name)
}

/// The elements of a wrap that text runs beside.
pub(super) const SIDED_WRAPS: [&str; 3] = ["wrapSquare", "wrapTight", "wrapThrough"];

/// The elements of a wrap along an outline.
pub(super) const OUTLINED_WRAPS: [&str; 2] = ["wrapTight", "wrapThrough"];

/// The child of the anchor `anchor` of `part` with one of the names `locals`.
pub(super) fn one_of(part: &XmlPart, anchor: NodeKey, locals: &[&str]) -> Option<NodeKey> {
    (locals.iter()).find_map(|local| child(part, anchor, (WP, local)))
}

/// The text of the element `node` of `part`.
fn text_of(part: &XmlPart, node: NodeKey) -> String {
    let texts = part.children(node).filter_map(|child| part.text(child));
    texts.fold(String::new(), |all, text| all + &text)
}

/// The place of the position `position` of `part`, whose sides `sides` names; none for one that
/// counts in parts of its area, which the markup of Word 2010 and later can hold.
fn axis_place<S: Copy>(
    part: &XmlPart,
    position: NodeKey,
    sides: &[(S, &str)],
) -> Option<AxisPlace<S>> {
    if let Some(offset) = child(part, position, (WP, "posOffset")) {
        let offset = text_of(part, offset).trim().parse().ok()?;
        return Length::from_emus(offset).map(AxisPlace::Offset);
    }
    let side = child(part, position, (WP, "align"))?;
    named(sides, &text_of(part, side)).map(AxisPlace::Align)
}

impl SourceDocument {
    /// The anchor of the floating drawing `object`, with its part.
    fn anchor_of(&self, object: NodeKey) -> Option<(&XmlPart, NodeKey)> {
        let part = self.part_of(object);
        let parts = ObjectParts::of(part, object)?;
        parts.anchored.then_some((part, parts.holder))
    }

    /// The Position tab of the floating drawing `object`: none for another one, and for one whose
    /// place is a part of its area.
    #[must_use]
    pub fn object_position(&self, object: NodeKey) -> Option<ObjectPosition> {
        let (part, anchor) = self.anchor_of(object)?;
        let (across, down) = (
            child(part, anchor, (WP, "positionH"))?,
            child(part, anchor, (WP, "positionV"))?,
        );
        let from = |position| part.attribute(position, None, "relativeFrom");
        let says = |local| part.attribute(anchor, None, local).and_then(on_off::read);
        Some(ObjectPosition {
            across: (
                named(&ACROSS, from(across)?)?,
                axis_place(part, across, &ACROSS_SIDES)?,
            ),
            down: (
                named(&DOWN, from(down)?)?,
                axis_place(part, down, &DOWN_SIDES)?,
            ),
            lock_anchor: says("locked") == Some(true),
            allow_overlap: says("allowOverlap") != Some(false),
            in_cell: says("layoutInCell") != Some(false),
        })
    }

    /// The sides on which text runs beside the floating drawing `object`, and how far it stays
    /// from each edge; the sides are both where its wrap has none.
    #[must_use]
    pub fn text_wrapping(&self, object: NodeKey) -> Option<(WrapSides, Edges<Length>)> {
        let (part, anchor) = self.anchor_of(object)?;
        let sides = one_of(part, anchor, &SIDED_WRAPS)
            .and_then(|wrap| part.attribute(wrap, None, "wrapText"))
            .and_then(|name| named(&SIDES, name))
            .unwrap_or_default();
        let side = |local| Length::from_emus(number(part, anchor, local)).unwrap_or(Length::ZERO);
        let distances = Edges {
            left: side("distL"),
            top: side("distT"),
            right: side("distR"),
            bottom: side("distB"),
        };
        Some((sides, distances))
    }

    /// The corners of the outline along which text wraps around the drawing `object`, in order
    /// and the first not again at the end, and whether someone edited them: none for a drawing
    /// whose wrap has no outline.
    #[must_use]
    pub fn wrap_points(&self, object: NodeKey) -> Option<(Vec<WrapPoint>, bool)> {
        let (part, anchor) = self.anchor_of(object)?;
        let wrap = one_of(part, anchor, &OUTLINED_WRAPS)?;
        let outline = child(part, wrap, (WP, "wrapPolygon"))?;
        let mut points: Vec<WrapPoint> = part
            .children(outline)
            .filter(|node| part.is(*node, WP, "start") || part.is(*node, WP, "lineTo"))
            .map(|node| WrapPoint {
                x: number(part, node, "x"),
                y: number(part, node, "y"),
            })
            .collect();
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        let edited = part.attribute(outline, None, "edited");
        Some((points, edited.and_then(on_off::read) == Some(true)))
    }

    /// Whether a change of the width of the drawing `object` changes its height with it
    /// (`noChangeAspect`).
    #[must_use]
    pub fn keeps_aspect(&self, object: NodeKey) -> bool {
        let part = self.part_of(object);
        ObjectParts::of(part, object)
            .and_then(|parts| child(part, parts.holder, (WP, "cNvGraphicFramePr")))
            .and_then(|frame| child(part, frame, (A, "graphicFrameLocks")))
            .and_then(|locks| part.attribute(locks, None, "noChangeAspect"))
            .and_then(on_off::read)
            == Some(true)
    }

    /// The elements that hold the properties of the shape or the picture of the drawing `object`,
    /// and, for a group, those of each drawing in it, from the back to the front: each stays the
    /// element that it is when a drawing goes into a group or comes out of it. None for a drawing
    /// without one, such as a chart.
    #[must_use]
    pub fn drawn_shapes(&self, object: NodeKey) -> Option<(NodeKey, Vec<NodeKey>)> {
        let part = self.part_of(object);
        let parts = ObjectParts::of(part, object)?;
        let shape_of = |node| {
            let names = [(PIC, "spPr"), (WPS, "spPr"), (WPG, "grpSpPr")];
            names.into_iter().find_map(|name| child(part, node, name))
        };
        let inside = (parts.kind == ObjectKind::Group)
            .then_some(parts.content)
            .flatten()
            .map_or_else(Vec::new, |group| {
                part.children(group).filter_map(shape_of).collect()
            });
        Some((parts.shape?, inside))
    }

    /// The border of the picture of the drawing `object`: none without one, and for one whose line
    /// has no plain color of its own, such as a color of the theme.
    #[must_use]
    pub fn picture_border(&self, object: NodeKey) -> Option<PictureBorder> {
        let part = self.part_of(object);
        let parts = ObjectParts::of(part, object)?;
        let line = child(part, parts.shape?, (A, "ln"))?;
        let fill = child(part, line, (A, "solidFill"))?;
        let color = part.attribute(child(part, fill, (A, "srgbClr"))?, None, "val")?;
        Some(PictureBorder {
            color: color.to_owned(),
            width: Length::from_emus(number(part, line, "w"))?,
        })
    }

    /// The file of the picture of the drawing `object`, as Word saves it with Save as Picture:
    /// none for a drawing that shows no picture and for one whose file the document only links to.
    #[must_use]
    pub fn saved_picture(&self, object: NodeKey) -> Option<SavedPicture> {
        let part = self.part_of(object);
        let fill = ObjectParts::of(part, object)?.fill(part)?;
        // The vector form of a picture is the file that someone inserted; the other form beside it
        // is for readers that lack it.
        let blip = child(part, fill, (A, "blip"))?;
        let vector = elements_within(part, blip).find(|node| part.is(*node, ASVG, "svgBlip"));
        let id = file_id(part, vector.unwrap_or(blip))?;
        let name = self.parts.target_of(self.part_name(object), id)?;
        let data = self.picture_bytes(&name)?;
        let (extension, content_type) =
            super::lower::clipboard::media_extension_and_type(&name, &data);
        Some(SavedPicture {
            data,
            extension,
            content_type,
        })
    }
}
