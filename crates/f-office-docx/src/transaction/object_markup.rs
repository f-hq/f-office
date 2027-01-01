//! The markup of a drawing read as its parts (**Object part**): what each edit of a picture or a
//! shape changes alone, such as its size or the text that describes it, and the shell, the rest
//! of the markup. Copies of a document that share its edits compare and send a drawing so, and
//! two people who change different parts of it both keep their change.

use std::ops::Range;

use f_office_xml::NodeId;

use super::markup_text::{MarkupText, declares};

/// One thing that the markup of a drawing says and that an edit changes alone (**Object part**).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ObjectPart {
    /// Its width and its height (`wp:extent`, the size of its content, and a size relative to an
    /// area of the page).
    Size,
    /// The room around it for its effects and for the corners of a turned frame
    /// (`wp:effectExtent`).
    Reach,
    /// Its turn (`a:xfrm/@rot`).
    Turn,
    /// The part of its picture that each side cuts off (`a:srcRect`).
    Crop,
    /// The text that describes it (`wp:docPr/@descr`).
    Description,
    /// Its place in the order of the floating drawings (`relativeHeight`).
    Order,
    /// Its place on the page (`wp:positionH` and `wp:positionV`).
    Place,
    /// How the text flows around it.
    Wrap,
    /// Its picture (`a:blip`).
    Picture,
    /// Whether its width and its height keep their ratio (`wp:cNvGraphicFramePr`).
    Ratio,
    /// The form, the fill, the border and the effects of its content, as a style of a picture sets
    /// them together.
    Look,
}

impl ObjectPart {
    /// Every part.
    pub const ALL: [Self; 11] = [
        Self::Size,
        Self::Reach,
        Self::Turn,
        Self::Crop,
        Self::Description,
        Self::Order,
        Self::Place,
        Self::Wrap,
        Self::Picture,
        Self::Ratio,
        Self::Look,
    ];
}

/// The separator of the pieces of the value of a part that stand at several places of the
/// markup. No markup holds it.
pub(super) const PIECE: char = '\u{1f}';

/// The character before the letter of a place in a shell. No markup holds it.
const PLACE: char = '\u{1e}';

/// A place of a shell where a piece of a part's value stands: the part, the number of the piece,
/// and the attribute that holds it, if one does.
type Slot = (ObjectPart, usize, Option<&'static str>);

/// The places of a shell, each by the letter after [`PLACE`].
const SLOTS: [(char, Slot); 15] = [
    ('a', (ObjectPart::Wrap, 0, None)),
    ('b', (ObjectPart::Place, 0, Some("simplePos"))),
    ('c', (ObjectPart::Order, 0, Some("relativeHeight"))),
    ('d', (ObjectPart::Place, 1, None)),
    ('e', (ObjectPart::Size, 0, None)),
    ('f', (ObjectPart::Reach, 0, None)),
    ('g', (ObjectPart::Wrap, 1, None)),
    ('h', (ObjectPart::Description, 0, Some("descr"))),
    ('i', (ObjectPart::Picture, 0, None)),
    ('j', (ObjectPart::Crop, 0, None)),
    ('k', (ObjectPart::Turn, 0, Some("rot"))),
    ('l', (ObjectPart::Size, 1, None)),
    ('m', (ObjectPart::Size, 2, None)),
    ('o', (ObjectPart::Ratio, 0, None)),
    ('p', (ObjectPart::Look, 0, None)),
];

/// The letter of the place of the drawing's number in a shell.
const NUMBER: char = 'n';

/// The markup of a drawing as its parts and its shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectMarkup {
    /// The markup with [`PLACE`] and a letter where each piece of a part and the number stand.
    shell: String,
    /// The shell without the declarations of namespaces.
    undeclared_shell: String,
    /// Its number (`wp:docPr/@id`), which each copy of a document gives its own.
    number: String,
    values: [String; ObjectPart::ALL.len()],
}

impl ObjectMarkup {
    /// The parts of the drawing (`w:drawing`) that the element `markup` is or holds; none for
    /// markup without one and for a drawing that is no inline and no anchor of the schemas.
    #[must_use]
    pub fn of(markup: &str) -> Option<Self> {
        Reading::new(&MarkupText::of(markup)?).read()
    }

    /// The markup without its parts and without its number (`wp:docPr/@id`), which two drawings
    /// share when only those differ.
    #[must_use]
    pub fn shell(&self) -> &str {
        &self.shell
    }

    /// The shell without its declarations of namespaces, which say where the drawing stood and not
    /// what it is.
    #[must_use]
    pub fn undeclared_shell(&self) -> &str {
        &self.undeclared_shell
    }

    /// The value of the part `part`, empty when the drawing has none.
    #[must_use]
    pub fn value(&self, part: ObjectPart) -> &str {
        self.values.get(part as usize).map_or("", String::as_str)
    }

    /// Gives the part `part` the value `value` of the same part of another drawing with the same
    /// shell.
    pub fn set(&mut self, part: ObjectPart, value: impl Into<String>) {
        if let Some(held) = self.values.get_mut(part as usize) {
            *held = value.into();
        }
    }

    /// The markup of the drawing with its parts.
    #[must_use]
    pub fn markup(&self) -> String {
        let mut out = String::with_capacity(self.shell.len());
        let mut pieces = self.shell.split(PLACE);
        out.push_str(pieces.next().unwrap_or(""));
        for piece in pieces {
            let mut rest = piece.chars();
            let letter = rest.next();
            if letter == Some(NUMBER) && !self.number.is_empty() {
                push_attribute(&mut out, "id", &self.number);
            }
            if let Some((_, slot)) = SLOTS.iter().find(|(known, _)| Some(*known) == letter) {
                let value = piece_of(self.value(slot.0), slot.1);
                match slot.2 {
                    Some(_) if value.is_empty() => {}
                    Some(attribute) => push_attribute(&mut out, attribute, value),
                    None => out.push_str(value),
                }
            }
            out.push_str(rest.as_str());
        }
        out
    }
}

/// The piece `index` of the value `value` of a part.
pub(super) fn piece_of(value: &str, index: usize) -> &str {
    value.split(PIECE).nth(index).unwrap_or("")
}

/// Writes the attribute `name` with the value `value`, as markup holds it, to `out`.
fn push_attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    // A value that stood between apostrophes may hold a quotation mark.
    out.push_str(&value.replace('"', "&quot;"));
    out.push('"');
}

/// The place of the letter `letter` in a shell.
fn place(letter: char) -> String {
    format!("{PLACE}{letter}")
}

/// Takes the attribute `name` out of `attributes`, and gives its value.
fn take<'m>(attributes: &mut Vec<(&'m str, &'m str)>, name: &str) -> Option<&'m str> {
    let at = attributes.iter().position(|(known, _)| *known == name)?;
    Some(attributes.remove(at).1)
}

/// A stretch of markup with the text that takes its place.
type Cut = (Range<usize>, String);

/// The reading of the markup of a drawing into its parts.
struct Reading<'r, 'm> {
    reader: &'r MarkupText<'m>,
    number: String,
    values: [String; ObjectPart::ALL.len()],
    /// The stretches of the markup that give way in the shell, with what takes their place.
    cuts: Vec<Cut>,
    /// Those that give way in the shell without declarations of namespaces.
    undeclared_cuts: Vec<Cut>,
}

impl<'r, 'm> Reading<'r, 'm> {
    fn new(markup: &'r MarkupText<'m>) -> Self {
        Self {
            reader: markup,
            number: String::new(),
            values: Default::default(),
            cuts: Vec::new(),
            undeclared_cuts: Vec::new(),
        }
    }

    /// The attributes of the element `node` by their names, with their values as the markup holds
    /// them.
    fn attributes(&self, node: NodeId) -> Vec<(&'m str, &'m str)> {
        let own = self.reader.attributes(node).into_iter();
        own.map(|own| (own.name, own.value)).collect()
    }

    /// The first child of `node` whose local name is one of `locals`.
    fn child(&self, node: NodeId, locals: &[&str]) -> Option<NodeId> {
        let mut children = self.reader.children(node).into_iter();
        children.find(|child| locals.contains(&self.reader.local(*child)))
    }

    /// Adds `piece` to the value of `part`, after the pieces before it.
    fn keep(&mut self, part: ObjectPart, index: usize, piece: &str) {
        if let Some(value) = self.values.get_mut(part as usize) {
            let held = value.matches(PIECE).count();
            value.extend(std::iter::repeat_n(PIECE, index.saturating_sub(held)));
            value.push_str(piece);
        }
    }

    /// Puts `new` in place of the bytes `range` in the shell.
    fn cut(&mut self, range: Range<usize>, new: String) {
        self.undeclared_cuts.push((range.clone(), new.clone()));
        self.cuts.push((range, new));
    }

    /// Writes the start tag of the element `node` again with the attributes `own` and then
    /// `places`.
    fn cut_tag(&mut self, node: NodeId, own: &[(&str, &str)], places: &str) {
        let (name, end) = (
            self.reader.qualified(node),
            if self.reader.is_empty(node) {
                "/>"
            } else {
                ">"
            },
        );
        let write = |declared: bool| {
            let mut tag = format!("<{name}");
            for (name, value) in own {
                if declared || !declares(name) {
                    push_attribute(&mut tag, name, value);
                }
            }
            tag + places + end
        };
        let range = self.reader.tag(node);
        self.undeclared_cuts.push((range.clone(), write(false)));
        self.cuts.push((range, write(true)));
    }

    /// Reads the drawing.
    fn read(mut self) -> Option<ObjectMarkup> {
        let drawing = self.reader.first("drawing")?;
        let holder = self.child(drawing, &["anchor", "inline"])?;
        self.read_holder(holder)?;
        // Those that stand in another stretch went with it.
        let mut declarations = self.reader.declarations();
        declarations.retain(|own| {
            let mut cuts = self.undeclared_cuts.iter();
            !cuts.any(|(cut, _)| cut.contains(&own.start))
        });
        let declarations = declarations.into_iter().map(|own| (own, String::new()));
        self.undeclared_cuts.extend(declarations);
        Some(ObjectMarkup {
            shell: self.reader.with_cuts(self.cuts),
            undeclared_shell: self.reader.with_cuts(self.undeclared_cuts),
            number: self.number,
            values: self.values,
        })
    }

    /// Reads the inline or the anchor `holder` of the drawing.
    fn read_holder(&mut self, holder: NodeId) -> Option<()> {
        self.read_attributes(holder);
        let children = self.reader.children(holder);
        let at = |name: &str| {
            let mut locals = children.iter().map(|child| self.reader.local(*child));
            locals.position(|local| local == name)
        };
        let (extent, own) = (at("extent")?, at("docPr")?);
        let reach = at("effectExtent").filter(|reach| *reach == extent + 1);
        if own <= reach.unwrap_or(extent) {
            return None;
        }
        let graphic = *children.get(at("graphic")?)?;
        let extent = *children.get(extent)?;
        let reach = reach.and_then(|reach| children.get(reach)).copied();
        let own = *children.get(own)?;
        self.read_place(holder, (extent, reach), own);
        self.read_names(own);
        self.read_ratio(holder, own);
        self.read_graphic(graphic);
        // A size relative to an area of the page stands last.
        let mut relative = String::new();
        for child in children {
            if matches!(self.reader.local(child), "sizeRelH" | "sizeRelV") {
                let whole = self.reader.whole(child);
                relative.push_str(self.reader.text(whole.clone()));
                self.cut(whole, String::new());
            }
        }
        self.keep(ObjectPart::Size, 2, &relative);
        let end = self.reader.content(holder).end;
        self.cut(end..end, place('m'));
        Some(())
    }

    /// Reads the attributes of the inline or the anchor `holder`.
    fn read_attributes(&mut self, holder: NodeId) {
        let mut held = self.attributes(holder);
        for (name, part) in [
            ("relativeHeight", ObjectPart::Order),
            ("simplePos", ObjectPart::Place),
        ] {
            self.keep(part, 0, take(&mut held, name).unwrap_or(""));
        }
        let (own, wraps): (Vec<_>, Vec<_>) = held
            .into_iter()
            .partition(|(name, _)| *name == "xmlns" || name.contains(':'));
        let mut wrap = String::new();
        for (name, value) in wraps {
            push_attribute(&mut wrap, name, value);
        }
        self.keep(ObjectPart::Wrap, 0, &wrap);
        let places: String = ['a', 'b', 'c'].into_iter().map(place).collect();
        self.cut_tag(holder, &own, &places);
    }

    /// Reads what stands in `holder` before the properties `own` of the drawing: its place before
    /// its size `extent`, the room `reach` after that, and then its wrap.
    fn read_place(
        &mut self,
        holder: NodeId,
        (extent, reach): (NodeId, Option<NodeId>),
        own: NodeId,
    ) {
        let markup = self.reader;
        let start = markup.content(holder).start;
        let size = markup.whole(extent);
        let after = reach.map_or(size.end, |reach| markup.whole(reach).end);
        let end = markup.whole(own).start;
        self.keep(ObjectPart::Place, 1, markup.text(start..size.start));
        self.keep(ObjectPart::Reach, 0, markup.text(size.end..after));
        self.keep(ObjectPart::Size, 0, markup.text(size));
        self.keep(ObjectPart::Wrap, 1, markup.text(after..end));
        let places: String = ['d', 'e', 'f', 'g'].into_iter().map(place).collect();
        self.cut(start..end, places);
    }

    /// Reads the number and the description of the drawing from its properties `own`.
    fn read_names(&mut self, own: NodeId) {
        let mut held = self.attributes(own);
        take(&mut held, "id")
            .unwrap_or("")
            .clone_into(&mut self.number);
        let described = take(&mut held, "descr").unwrap_or("");
        self.keep(ObjectPart::Description, 0, described);
        let places: String = [NUMBER, 'h'].into_iter().map(place).collect();
        self.cut_tag(own, &held, &places);
    }

    /// Reads the locks of the frame of `holder`, which stand after the properties `own` of the
    /// drawing.
    fn read_ratio(&mut self, holder: NodeId, own: NodeId) {
        let range = if let Some(frame) = self.child(holder, &["cNvGraphicFramePr"]) {
            let whole = self.reader.whole(frame);
            self.keep(ObjectPart::Ratio, 0, self.reader.text(whole.clone()));
            whole
        } else {
            let end = self.reader.whole(own).end;
            end..end
        };
        self.cut(range, place('o'));
    }

    /// Reads the picture, the shape or the group within the graphic `graphic`.
    fn read_graphic(&mut self, graphic: NodeId) {
        let data = self.child(graphic, &["graphicData"]);
        let Some(content) = data.and_then(|data| self.child(data, &["pic", "wsp", "wgp"])) else {
            return;
        };
        let is_picture = self.reader.local(content) == "pic";
        for child in self.reader.children(content) {
            match self.reader.local(child) {
                "blipFill" if is_picture => self.read_fill(child),
                "spPr" | "grpSpPr" => self.read_shape(child),
                _ => {}
            }
        }
    }

    /// Reads the fill `fill` of a picture.
    fn read_fill(&mut self, fill: NodeId) {
        let Some(blip) = self.child(fill, &["blip"]) else {
            return;
        };
        let whole = self.reader.whole(blip);
        self.keep(ObjectPart::Picture, 0, self.reader.text(whole.clone()));
        let places: String = ['i', 'j'].into_iter().map(place).collect();
        self.cut(whole, places);
        for child in self.reader.children(fill) {
            if self.reader.local(child) == "srcRect" {
                let whole = self.reader.whole(child);
                self.keep(ObjectPart::Crop, 0, self.reader.text(whole.clone()));
                self.cut(whole, String::new());
            }
        }
    }

    /// Reads the transform of the properties `shape` of a drawing's content.
    fn read_shape(&mut self, shape: NodeId) {
        let Some(transform) = self.child(shape, &["xfrm"]) else {
            return;
        };
        let mut own = self.attributes(transform);
        self.keep(ObjectPart::Turn, 0, take(&mut own, "rot").unwrap_or(""));
        self.cut_tag(transform, &own, &place('k'));
        if let Some(size) = self.child(transform, &["ext"]) {
            let whole = self.reader.whole(size);
            self.keep(ObjectPart::Size, 1, self.reader.text(whole.clone()));
            self.cut(whole, place('l'));
        }
        let look = self.reader.whole(transform).end..self.reader.content(shape).end;
        self.keep(ObjectPart::Look, 0, self.reader.text(look.clone()));
        self.cut(look, place('p'));
    }
}

#[cfg(test)]
mod tests {
    use super::{ObjectMarkup, ObjectPart};

    /// An anchored picture as Word writes one, in the branch for its own reader.
    const ANCHOR: &str = concat!(
        r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>"#,
        r#"<wp:anchor distT="0" distB="0" simplePos="0" relativeHeight="251658240" behindDoc="0" wp14:anchorId="1A">"#,
        r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>10</wp:posOffset></wp:positionH>"#,
        r#"<wp:extent cx="100" cy="50"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/>"#,
        r#"<wp:docPr id="7" name="Picture 7" descr='a > "b"'/><wp:cNvGraphicFramePr/>"#,
        r#"<a:graphic><a:graphicData uri="u"><pic:pic><pic:nvPicPr/><pic:blipFill><a:blip r:embed="rId5"/><a:srcRect l="10"/><a:stretch/></pic:blipFill>"#,
        r#"<pic:spPr><a:xfrm rot="60000"><a:off x="0" y="0"/><a:ext cx="100" cy="50"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic>"#,
        r#"<wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>0</wp14:pctWidth></wp14:sizeRelH></wp:anchor>"#,
        r#"</w:drawing></mc:Choice><mc:Fallback><w:pict/></mc:Fallback></mc:AlternateContent>"#,
    );

    #[test]
    fn the_parts_of_an_anchor_are_what_its_edits_change() {
        let read = ObjectMarkup::of(ANCHOR).unwrap();
        for (part, wanted) in [
            (ObjectPart::Order, "251658240"),
            (ObjectPart::Description, r#"a > "b""#),
            (ObjectPart::Turn, "60000"),
            (ObjectPart::Picture, r#"<a:blip r:embed="rId5"/>"#),
            (ObjectPart::Crop, r#"<a:srcRect l="10"/>"#),
            (
                ObjectPart::Reach,
                r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            ),
            (
                ObjectPart::Wrap,
                "\u{20}distT=\"0\" distB=\"0\" behindDoc=\"0\"\u{1f}<wp:wrapSquare wrapText=\"bothSides\"/>",
            ),
        ] {
            assert_eq!(read.value(part), wanted, "{part:?}");
        }
    }

    #[test]
    fn the_shell_holds_neither_the_parts_nor_the_number() {
        let read = ObjectMarkup::of(ANCHOR).unwrap();
        assert!(read.value(ObjectPart::Size).contains("pctWidth"));
        assert!(read.value(ObjectPart::Place).contains("posOffset"));
        assert!(read.shell().contains("wp14:anchorId"));
        assert!(!read.shell().contains("251658240"));
        assert!(!read.shell().contains(r#"id="7""#));
        assert!(read.markup().contains(r#" id="7""#));
    }

    #[test]
    fn the_markup_of_the_parts_reads_as_the_same_parts() {
        let read = ObjectMarkup::of(ANCHOR).unwrap();
        let written = read.markup();
        assert!(
            written.contains(r#"descr="a > &quot;b&quot;""#),
            "{written}"
        );
        let again = ObjectMarkup::of(&written).unwrap();
        assert_eq!(again.shell(), read.shell());
        assert_eq!(again.markup(), written);
    }

    #[test]
    fn a_part_that_goes_leaves_the_shell_as_it_was() {
        let mut read = ObjectMarkup::of(ANCHOR).unwrap();
        for part in [
            ObjectPart::Crop,
            ObjectPart::Turn,
            ObjectPart::Description,
            ObjectPart::Reach,
        ] {
            read.set(part, "");
        }
        let written = read.markup();
        assert!(!written.contains("srcRect") && !written.contains("descr"));
        assert_eq!(ObjectMarkup::of(&written).unwrap(), read);
    }

    #[test]
    fn markup_of_no_drawing_has_no_parts() {
        for markup in [
            "<w:br w:type=\"page\"/>",
            "<w:drawing/>",
            "<w:drawing><wp:inline/></w:drawing>",
            "<w:drawing><wp:inline",
            "",
        ] {
            assert!(ObjectMarkup::of(markup).is_none(), "{markup}");
        }
    }
}
