//! New drawings: a basic shape, a line, an arrow or a text box with Word's look of a new one, in
//! the text or floating in front of it, and the frame of every drawing that an edit makes.

use std::fmt::Write as _;

use f_office_units::{Edges, Length};
use f_office_xml::{NodeKey, escaped};

use super::super::markup::{check_unlocked, w_name};
use super::super::object_layout::{
    ACROSS, ACROSS_SIDES, AcrossFrom, AxisPlace, DOWN, DOWN_SIDES, DownFrom, NewShape,
    ObjectPosition, ShapeKind, name_of,
};
use super::super::objects::ObjectPlace;
use super::super::stories::{box_contents, story_of};
use super::super::{BlockChange, EditPosition, EditRange, Refusal, StoryKey};
use super::picture::{emus, in_file};
use super::{Work, check_range, first_key};
use crate::ns::{A, MC, PIC, R, W, WP, WPG, WPS};
use crate::params::OBJECT_TEXT_DISTANCE;
use crate::text::OBJECT_REPLACEMENT;
use crate::text_source::Affinity;

/// The look of a shape with an area: the outline, the fill and the font of the theme that Word
/// gives a new one.
const AREA_STYLE: &str = concat!(
    r#"<wps:style><a:lnRef idx="2"><a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr></a:lnRef>"#,
    r#"<a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef>"#,
    r#"<a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></wps:style>"#,
);

/// The look of a line.
const LINE_STYLE: &str = concat!(
    r#"<wps:style><a:lnRef idx="1"><a:schemeClr val="accent1"/></a:lnRef>"#,
    r#"<a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef>"#,
    r#"<a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></wps:style>"#,
);

/// The fill and the outline of a text box.
const BOX_LOOK: &str = concat!(
    r#"<a:solidFill><a:schemeClr val="lt1"/></a:solidFill>"#,
    r#"<a:ln w="6350"><a:solidFill><a:prstClr val="black"/></a:solidFill></a:ln>"#,
);

/// The head of an arrow.
const ARROW_HEAD: &str = r#"<a:ln><a:tailEnd type="triangle"/></a:ln>"#;

/// The properties of the text of a shape whose text stands at `anchor` of its height.
fn text_body(anchor: &str) -> String {
    format!(
        concat!(
            r#"<wps:bodyPr rot="0" spcFirstLastPara="0" vertOverflow="overflow" horzOverflow="overflow" vert="horz" wrap="square""#,
            r#" lIns="91440" tIns="45720" rIns="91440" bIns="45720" numCol="1" spcCol="0" rtlCol="0" fromWordArt="0""#,
            r#" anchor="{}" anchorCtr="0" forceAA="0" compatLnSpc="1"><a:prstTxWarp prst="textNoShape"><a:avLst/></a:prstTxWarp><a:noAutofit/></wps:bodyPr>"#,
        ),
        anchor
    )
}

impl ShapeKind {
    /// The name of its form in DrawingML (`a:prstGeom/@prst`).
    const fn preset(self) -> &'static str {
        match self {
            Self::Rectangle | Self::TextBox => "rect",
            Self::RoundedRectangle => "roundRect",
            Self::Oval => "ellipse",
            Self::Line => "line",
            Self::Arrow => "straightConnector1",
        }
    }

    /// The name that Word gives a new one, before its number.
    const fn name(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::RoundedRectangle => "Rectangle: Rounded Corners",
            Self::Oval => "Oval",
            Self::Line => "Straight Connector",
            Self::Arrow => "Straight Arrow Connector",
            Self::TextBox => "Text Box",
        }
    }

    /// Whether it is a line without an area.
    const fn is_line(self) -> bool {
        matches!(self, Self::Line | Self::Arrow)
    }
}

impl NewShape {
    /// Whether its size is one that a file holds: a line may be level or upright.
    fn fits(&self) -> bool {
        let side = |length| length == Length::ZERO || in_file(length);
        if self.kind.is_line() {
            side(self.width) && side(self.height) && self.width + self.height > Length::ZERO
        } else {
            in_file(self.width) && in_file(self.height)
        }
    }

    /// Its element in a drawing, whose text box holds `text`.
    fn markup(&self, text: &str) -> String {
        let flip = |on: bool, name: &str| {
            if on {
                format!(r#" {name}="1""#)
            } else {
                String::new()
            }
        };
        let kind = self.kind;
        let properties = format!(
            r#"<wps:spPr><a:xfrm{}{}><a:off x="0" y="0"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="{}"><a:avLst/></a:prstGeom>"#,
            flip(self.flip_across, "flipH"),
            flip(self.flip_down, "flipV"),
            emus(self.width),
            emus(self.height),
            kind.preset(),
        );
        let (own, look, rest) = match kind {
            ShapeKind::TextBox => (
                r#"<wps:cNvSpPr txBox="1"/>"#,
                BOX_LOOK,
                format!("<wps:txbx>{text}</wps:txbx>{}", text_body("t")),
            ),
            ShapeKind::Line => ("<wps:cNvCnPr/>", "", format!("{LINE_STYLE}<wps:bodyPr/>")),
            ShapeKind::Arrow => (
                "<wps:cNvCnPr/>",
                ARROW_HEAD,
                format!("{LINE_STYLE}<wps:bodyPr/>"),
            ),
            _ => (
                "<wps:cNvSpPr/>",
                "",
                format!("{AREA_STYLE}{}", text_body("ctr")),
            ),
        };
        format!("<wps:wsp>{own}{properties}{look}</wps:spPr>{rest}</wps:wsp>")
    }
}

/// The frame of a drawing that an edit makes: what stands around its shape or its group.
pub(super) struct Frame<'f> {
    /// What it holds.
    pub(super) content: FrameContent,
    /// Its name.
    pub(super) name: FrameName<'f>,
    /// The text that describes it.
    pub(super) alt: &'f str,
    /// Its size in EMU.
    pub(super) size: (i64, i64),
}

/// The name of a new frame.
#[derive(Clone, Copy, Debug)]
pub(super) enum FrameName<'f> {
    /// A name that takes the number of the drawing, as Word names a new one.
    Numbered(&'f str),
    /// A name that the drawing had.
    Kept(&'f str),
}

/// The tracked change that a new drawing stands in.
#[derive(Clone, Copy, Debug)]
pub(super) enum Standing {
    /// An insertion of the revision author while the edits are tracked.
    New,
    /// A copy of the insertion that held what the drawing now holds, or none.
    As(Option<NodeKey>),
}

/// What a new frame holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameContent {
    /// A shape (`wps:wsp`).
    Shape,
    /// A group (`wpg:wgp`).
    Group,
    /// A picture (`pic:pic`), which every reader of a drawing knows.
    Picture,
}

/// The position of `place`, a place on its page.
pub(super) fn position_of(place: ObjectPlace) -> Result<ObjectPosition, Refusal> {
    let (across, down, left, top) = match place {
        ObjectPlace::InText(_) => return Err(Refusal::InvalidValue),
        ObjectPlace::WithText { left, top, .. } => {
            (AcrossFrom::Column, DownFrom::Paragraph, left, top)
        }
        ObjectPlace::OnPage { left, top, .. } => (AcrossFrom::Page, DownFrom::Page, left, top),
    };
    Ok(ObjectPosition::new(
        (across, AxisPlace::Offset(left)),
        (down, AxisPlace::Offset(top)),
    ))
}

/// The values of a closed set with their names in the markup.
type Names<T> = [(T, &'static str)];

/// The place along one side of the page in the markup: the name of its area, of the element that
/// says where in it, and the text of that element.
pub(super) type Axis = (&'static str, &'static str, String);

/// The place `place` along one side of the page in the markup.
fn axis<F: Copy + PartialEq, S: Copy + PartialEq>(
    (from, place): (F, AxisPlace<S>),
    (areas, sides): (&Names<F>, &Names<S>),
) -> Result<Axis, Refusal> {
    let from = name_of(areas, from).ok_or(Refusal::InvalidValue)?;
    Ok(match place {
        AxisPlace::Offset(offset) => {
            // The schema's type of an offset is a whole number of 32 bits.
            let offset = i32::try_from(emus(offset)).map_err(|_| Refusal::InvalidValue)?;
            (from, "posOffset", offset.to_string())
        }
        AxisPlace::Align(side) => {
            let side = name_of(sides, side).ok_or(Refusal::InvalidValue)?;
            (from, "align", side.to_owned())
        }
    })
}

/// The elements of the two places of `position` by their names.
pub(super) fn axes(position: &ObjectPosition) -> Result<[(&'static str, Axis); 2], Refusal> {
    Ok([
        (
            "positionH",
            axis(position.across, (&ACROSS, &ACROSS_SIDES))?,
        ),
        ("positionV", axis(position.down, (&DOWN, &DOWN_SIDES))?),
    ])
}

impl Work<'_> {
    /// Draws the shape `shape` at `place`, and gives the caret in a new text box.
    pub(super) fn insert_shape(
        &mut self,
        place: ObjectPlace,
        shape: &NewShape,
    ) -> Result<Option<EditRange>, Refusal> {
        if !shape.fits() {
            return Err(Refusal::InvalidValue);
        }
        let holder = self.holder_of(place)?;
        let text = if shape.kind == ShapeKind::TextBox {
            let (content, paragraph) = (
                w_name(&self.part, holder, "txbxContent")?,
                w_name(&self.part, holder, "p")?,
            );
            format!("<{content}><{paragraph}/></{content}>")
        } else {
            String::new()
        };
        let frame = Frame {
            content: FrameContent::Shape,
            name: FrameName::Numbered(shape.kind.name()),
            alt: "",
            size: (emus(shape.width), emus(shape.height)),
        };
        let object = self.insert_drawing(place, (&frame, &shape.markup(&text)), Standing::New)?;
        let content = box_contents(&self.part, object).first().copied();
        let first = content.and_then(|content| self.part.children(content).next());
        Ok(first
            .map(|paragraph| EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After))))
    }

    /// The paragraph that holds a new drawing at `place`, whose story takes one: a note and a text
    /// box hold no shape, as Word turns its shapes off there.
    pub(super) fn holder_of(&self, place: ObjectPlace) -> Result<NodeKey, Refusal> {
        let paragraph = match place {
            ObjectPlace::InText(at) => self.positions.map(at).paragraph,
            ObjectPlace::WithText { paragraph, .. } | ObjectPlace::OnPage { paragraph, .. } => {
                paragraph
            }
        };
        self.text_map(paragraph)?;
        check_unlocked(&self.part, paragraph)?;
        match story_of(&self.part, paragraph) {
            None | Some(StoryKey::Body | StoryKey::Header(_) | StoryKey::Footer(_)) => {
                Ok(paragraph)
            }
            Some(_) => Err(Refusal::NotInStory),
        }
    }

    /// Puts a new drawing of the frame `frame` around `content` at `place`, in front of every
    /// other floating drawing, in the tracked change that `standing` says, and gives its element.
    pub(super) fn insert_drawing(
        &mut self,
        place: ObjectPlace,
        (frame, content): (&Frame<'_>, &str),
        standing: Standing,
    ) -> Result<NodeKey, Refusal> {
        let holder = self.holder_of(place)?;
        let markup = self.drawing_markup(holder, place, (frame, content))?;
        let run = if let ObjectPlace::InText(at) = place {
            let at = self.positions.map(at);
            check_range(&self.text_map(at.paragraph)?, &(at.offset..at.offset))?;
            let run = self.insert_own_run(at, &|_| markup.clone())?;
            let width = OBJECT_REPLACEMENT.len_utf8();
            self.text_changed(at.paragraph, at.offset..at.offset, width);
            if self.tracks() {
                let side = |offset, affinity| EditPosition::new(at.paragraph, offset, affinity);
                let range = EditRange::new(
                    side(at.offset, Affinity::After),
                    side(at.offset + width, Affinity::Before),
                );
                let mark = self.own_mark()?;
                self.set_revisions(range, Some(&mark), None)?;
            }
            run
        } else {
            let index = self.properties_count(holder);
            let name = w_name(&self.part, holder, "r")?;
            let keys = self.part.replace_children(
                holder,
                index..index,
                &format!("<{name}>{markup}</{name}>"),
            )?;
            let run = first_key(&keys)?;
            match standing {
                Standing::New if self.tracks() => {
                    let mark = self.own_mark()?;
                    self.mark_stretch(&[run], Some(&mark), None)?;
                }
                Standing::As(Some(inserted)) => {
                    let copy = self.part.copy_node(inserted, false, holder, index)?;
                    self.renumber(copy)?;
                    self.part.move_node(run, copy, 0)?;
                }
                _ => {}
            }
            self.changes.record(BlockChange::Changed { node: holder });
            run
        };
        let properties = self.run_properties(run)?;
        self.set_child(properties, super::order::RUN, "noProof", &[])?;
        super::super::markup::elements_within(&self.part, run)
            .find(|node| self.part.is(*node, W, "drawing"))
            .ok_or(Refusal::NoSuchElement)
    }

    /// The markup of a new drawing of `frame` around `content` in a run of `paragraph` at
    /// `place`, which declares the namespaces of its content itself.
    fn drawing_markup(
        &mut self,
        paragraph: NodeKey,
        place: ObjectPlace,
        (frame, content): (&Frame<'_>, &str),
    ) -> Result<String, Refusal> {
        let id = self.numbers.take_drawing().ok_or(Refusal::NoFreeNumber)?;
        let drawing = w_name(&self.part, paragraph, "drawing")?;
        let (requires, uri) = match frame.content {
            FrameContent::Shape => ("wps", WPS),
            FrameContent::Group => ("wpg", WPG),
            FrameContent::Picture => ("", self.parts.namespace(PIC)),
        };
        let name = match frame.name {
            FrameName::Numbered(name) => format!("{name} {id}"),
            FrameName::Kept(name) => name.to_owned(),
        };
        let (cx, cy) = frame.size;
        let size = format!(
            r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#
        );
        let alt = if frame.alt.is_empty() {
            String::new()
        } else {
            format!(r#" descr="{}""#, escaped(frame.alt))
        };
        let rest = format!(
            concat!(
                r#"<wp:docPr id="{id}" name="{name}"{alt}/><wp:cNvGraphicFramePr/>"#,
                r#"<a:graphic><a:graphicData uri="{uri}">{content}</a:graphicData></a:graphic>"#
            ),
            id = id,
            name = escaped(&name),
            alt = alt,
            uri = uri,
            content = content,
        );
        let held = if matches!(place, ObjectPlace::InText(_)) {
            format!(
                r#"<wp:inline distT="0" distB="0" distL="0" distR="0">{size}{rest}</wp:inline>"#
            )
        } else {
            self.anchor_markup(place, &size, &rest)?
        };
        let mut scope = vec![
            ("wp", self.parts.namespace(WP)),
            ("a", self.parts.namespace(A)),
            ("r", self.parts.namespace(R)),
        ];
        match frame.content {
            FrameContent::Shape => scope.push(("wps", WPS)),
            FrameContent::Group => scope.extend([("wps", WPS), ("wpg", WPG)]),
            FrameContent::Picture => scope.push(("pic", self.parts.namespace(PIC))),
        }
        let scope = (scope.iter()).fold(String::new(), |mut all, (prefix, uri)| {
            let _ = write!(all, r#" xmlns:{prefix}="{uri}""#);
            all
        });
        if frame.content == FrameContent::Picture {
            return Ok(format!("<{drawing}{scope}>{held}</{drawing}>"));
        }
        Ok(format!(
            concat!(
                r#"<mc:AlternateContent xmlns:mc="{mc}"{scope}><mc:Choice Requires="{requires}">"#,
                r#"<{drawing}>{held}</{drawing}></mc:Choice></mc:AlternateContent>"#
            ),
            mc = MC,
            scope = scope,
            requires = requires,
            drawing = drawing,
            held = held,
        ))
    }

    /// The anchor of a new drawing at `place`, in front of the text and of every other floating
    /// drawing, around its `size` and the `rest` of its elements.
    fn anchor_markup(&self, place: ObjectPlace, size: &str, rest: &str) -> Result<String, Refusal> {
        let order = self.order_above()?;
        let distance = emus(OBJECT_TEXT_DISTANCE);
        let mut markup = format!(
            concat!(
                r#"<wp:anchor distT="0" distB="0" distL="{side}" distR="{side}" simplePos="0" relativeHeight="{order}""#,
                r#" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#
            ),
            side = distance,
            order = order,
        );
        for (local, (from, kind, value)) in axes(&position_of(place)?)? {
            let _ = write!(
                markup,
                r#"<wp:{local} relativeFrom="{from}"><wp:{kind}>{value}</wp:{kind}></wp:{local}>"#
            );
        }
        let _ = write!(markup, "{size}<wp:wrapNone/>{rest}</wp:anchor>");
        Ok(markup)
    }
}

/// The distances `distances` of the text from each side of a drawing as its attributes, when a
/// file can hold them.
pub(super) fn distances(distances: Edges<Length>) -> Option<[(&'static str, i64); 4]> {
    let sides = [
        ("distT", distances.top),
        ("distB", distances.bottom),
        ("distL", distances.left),
        ("distR", distances.right),
    ];
    let fits = |length: Length| length == Length::ZERO || in_file(length);
    sides
        .iter()
        .all(|(_, side)| fits(*side))
        .then(|| sides.map(|(name, side)| (name, emus(side))))
}
