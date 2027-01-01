//! The look of a picture: a style of Word's gallery, which is its form, its border and its effects
//! together, and a border alone.

use f_office_drawingml::shape::turned_clockwise;
use f_office_units::Edges;
use f_office_xml::NodeKey;

use super::super::Refusal;
use super::super::markup::index_in_parent;
use super::super::object_layout::{PictureBorder, PictureStyle};
use super::super::objects::{ObjectKind, ObjectParts, child, extent, rotation};
use super::objects::reach;
use super::picture::{emus, in_file};
use super::{Work, first_key};
use crate::ns::{A, WP};
use crate::params::CROP_WHOLE;

/// The form of a picture without a style.
const PLAIN: &str = r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#;

/// The elements of a picture's properties that stand after its border.
const AFTER_BORDER: [&str; 5] = ["effectLst", "effectDag", "scene3d", "sp3d", "extLst"];

impl PictureStyle {
    /// What stands in the properties of a picture of the style after its transform, as Word
    /// writes it.
    const fn look(self) -> &'static str {
        match self {
            Self::SimpleFrameWhite => concat!(
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FFFFFF"><a:shade val="85000"/></a:srgbClr></a:solidFill>"#,
                r#"<a:ln w="88900" cap="sq"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:miter lim="800000"/></a:ln>"#,
                r#"<a:effectLst><a:outerShdw blurRad="55000" dist="18000" dir="5400000" algn="tl" rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="40000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
                r#"<a:scene3d><a:camera prst="orthographicFront"/><a:lightRig rig="twoPt" dir="t"><a:rot lat="0" lon="0" rev="7200000"/></a:lightRig></a:scene3d>"#,
                r#"<a:sp3d><a:bevelT w="25400" h="19050"/><a:contourClr><a:srgbClr val="FFFFFF"/></a:contourClr></a:sp3d>"#,
            ),
            Self::DropShadowRectangle => concat!(
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln><a:noFill/></a:ln>"#,
                r#"<a:effectLst><a:outerShdw blurRad="292100" dist="139700" dir="2700000" algn="tl" rotWithShape="0"><a:srgbClr val="333333"><a:alpha val="65000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
            ),
            Self::ReflectedRoundedRectangle => concat!(
                r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 8594"/></a:avLst></a:prstGeom>"#,
                r#"<a:solidFill><a:srgbClr val="FFFFFF"><a:shade val="85000"/></a:srgbClr></a:solidFill><a:ln><a:noFill/></a:ln>"#,
                r#"<a:effectLst><a:reflection blurRad="12700" stA="38000" endPos="28000" dist="5000" dir="5400000" sy="-100000" algn="bl" rotWithShape="0"/></a:effectLst>"#,
            ),
            Self::SoftEdgeRectangle => concat!(
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln><a:noFill/></a:ln>"#,
                r#"<a:effectLst><a:softEdge rad="112500"/></a:effectLst>"#,
            ),
            Self::CenterShadowRectangle => concat!(
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln><a:noFill/></a:ln>"#,
                r#"<a:effectLst><a:outerShdw blurRad="190500" algn="tl" rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="70000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
            ),
            Self::SoftEdgeOval => concat!(
                r#"<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:ln><a:noFill/></a:ln>"#,
                r#"<a:effectLst><a:softEdge rad="112500"/></a:effectLst>"#,
            ),
        }
    }

    /// The number of the attribute `name` of its look, 0 when it has none.
    fn number(self, name: &str) -> i64 {
        let opening = format!(r#" {name}=""#);
        let value = self.look().split_once(&opening);
        let value = value.and_then(|(_, rest)| rest.split_once('"'));
        value.and_then(|(value, _)| value.parse().ok()).unwrap_or(0)
    }

    /// The room that its border and its effects take around a picture `height` high, in EMU: half
    /// of the border on each side, and past it the blur of the shadow, which the shadow's place
    /// moves, or below the picture the part of its reflection.
    fn room(self, height: i64) -> Edges<i64> {
        let (border, blur) = (self.number("w") / 2, self.number("blurRad"));
        let (distance, turn) = (self.number("dist"), self.number("dir"));
        let shown = self.number("endPos");
        if shown > 0 {
            return Edges {
                bottom: border + blur + distance + height * shown / CROP_WHOLE,
                ..Edges::default()
            };
        }
        let [across, down] = turned_clockwise([distance, 0], [0, 0], turn).unwrap_or_default();
        let side = |moved: i64| (border + blur + moved).max(border);
        Edges {
            left: side(-across),
            top: side(-down),
            right: side(across),
            bottom: side(down),
        }
    }
}

impl Work<'_> {
    /// The elements of the picture of the drawing `object`, with its properties.
    fn picture_parts(&self, object: NodeKey) -> Result<(ObjectParts, NodeKey), Refusal> {
        let parts = self.object_parts(object)?;
        match parts.shape {
            Some(shape) if parts.kind == ObjectKind::Picture => Ok((parts, shape)),
            _ => Err(Refusal::NotEditable),
        }
    }

    /// Gives the picture of the drawing `object` the style `style`, or the look of a picture
    /// without one.
    pub(super) fn set_picture_style(
        &mut self,
        object: NodeKey,
        style: Option<PictureStyle>,
    ) -> Result<(), Refusal> {
        let (parts, shape) = self.picture_parts(object)?;
        let size = extent(&self.part, parts.holder);
        self.ensured_transform(parts, size)?;
        let look = style.map_or(PLAIN, PictureStyle::look);
        self.put_look(shape, &self.with_drawing_prefix(shape, look))?;
        let room = style.map_or_else(Edges::default, |style| style.room(size.1));
        self.set_room(parts, size, room)?;
        self.object_changed(object)
    }

    /// Gives the picture of the drawing `object` the border `border`, or takes its border away.
    pub(super) fn set_picture_border(
        &mut self,
        object: NodeKey,
        border: Option<&PictureBorder>,
    ) -> Result<(), Refusal> {
        let (_, shape) = self.picture_parts(object)?;
        let markup = match border {
            None => "<a:ln><a:noFill/></a:ln>".to_owned(),
            Some(PictureBorder { color, width }) => {
                if f_office_paint::Rgb::from_hex(color).is_none() || !in_file(*width) {
                    return Err(Refusal::InvalidValue);
                }
                format!(
                    r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                    emus(*width),
                    color.to_ascii_uppercase()
                )
            }
        };
        let markup = self.with_drawing_prefix(shape, &markup);
        let old = child(&self.part, shape, (A, "ln"));
        let at = old
            .and_then(|old| index_in_parent(&self.part, old))
            .or_else(|| {
                self.part.children(shape).position(|node| {
                    (AFTER_BORDER.iter()).any(|local| self.part.is(node, A, local))
                })
            })
            .unwrap_or_else(|| self.part.child_count(shape));
        let end = at + usize::from(old.is_some());
        self.part.replace_children(shape, at..end, &markup)?;
        self.object_changed(object)
    }

    /// The markup `markup` of elements of DrawingML, written with the prefix `a`, with the prefix
    /// that the namespace has among the children of `at`.
    fn with_drawing_prefix(&self, at: NodeKey, markup: &str) -> String {
        match self.part.qualified_name(at, A, "x") {
            Some(name) if name == "a:x" => markup.to_owned(),
            Some(name) => {
                let prefix = name.trim_end_matches('x');
                let opened = markup.replace("<a:", &format!("<{prefix}"));
                opened.replace("</a:", &format!("</{prefix}"))
            }
            // No picture stands where its own namespace has no prefix.
            None => markup.to_owned(),
        }
    }

    /// Puts `look` in place of what stands after the transform of the properties `shape`.
    pub(super) fn put_look(&mut self, shape: NodeKey, look: &str) -> Result<(), Refusal> {
        let start = child(&self.part, shape, (A, "xfrm"))
            .and_then(|transform| index_in_parent(&self.part, transform))
            .map_or(0, |index| index + 1);
        let end = self.part.child_count(shape);
        self.part.replace_children(shape, start..end, look)?;
        Ok(())
    }

    /// Gives the drawing of `parts` and of the size `size` the room `room` around it for its
    /// effects, beside what its turn takes.
    fn set_room(
        &mut self,
        parts: ObjectParts,
        size: (i64, i64),
        room: Edges<i64>,
    ) -> Result<(), Refusal> {
        let turn = rotation(&self.part, parts);
        let (across, down) = reach(size, turn);
        let sides = [
            ("l", room.left + across),
            ("t", room.top + down),
            ("r", room.right + across),
            ("b", room.bottom + down),
        ];
        let node = match child(&self.part, parts.holder, (WP, "effectExtent")) {
            Some(node) => node,
            None if sides.iter().all(|(_, side)| *side == 0) => return Ok(()),
            None => {
                let none = r#"l="0" t="0" r="0" b="0""#;
                let name = (WP, "wp", "effectExtent");
                let markup = self.drawn_element(parts.holder, name, none, "");
                let after = child(&self.part, parts.holder, (WP, "extent"))
                    .and_then(|extent| index_in_parent(&self.part, extent))
                    .ok_or(Refusal::NoSuchElement)?;
                let range = after + 1..after + 1;
                first_key(&self.part.replace_children(parts.holder, range, &markup)?)?
            }
        };
        for (local, side) in sides {
            (self.part).set_attribute(node, None, local, &side.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use f_office_units::Edges;

    use super::PictureStyle;

    #[test]
    fn a_style_keeps_room_for_its_border_its_shadow_and_its_reflection() {
        let edges = |left, top, right, bottom| Edges {
            left,
            top,
            right,
            bottom,
        };
        // The shadow lies down and to the right, a quarter and an eighth of a turn.
        for (style, wanted) in [
            (
                PictureStyle::SimpleFrameWhite,
                edges(99_450, 81_450, 99_450, 117_450),
            ),
            (
                PictureStyle::DropShadowRectangle,
                edges(193_317, 193_317, 390_883, 390_883),
            ),
            (
                PictureStyle::CenterShadowRectangle,
                edges(190_500, 190_500, 190_500, 190_500),
            ),
            (
                PictureStyle::ReflectedRoundedRectangle,
                edges(0, 0, 0, 297_700),
            ),
            (PictureStyle::SoftEdgeOval, edges(0, 0, 0, 0)),
        ] {
            assert_eq!(style.room(1_000_000), wanted, "{style:?}");
        }
    }
}
