//! The markup of a drawing read as its parts (**Object part**): what each edit of a picture or a
//! shape changes alone, such as its size or the text that describes it, and the shell, the rest
//! of the markup. Copies of a document that share its edits compare and send a drawing so, and
//! two people who change different parts of it both keep their change.
//!
//! The markup is read as text, by the local names of its elements: a copy gets it without the
//! part that it stood in, whose root element may declare its prefixes.

use std::ops::Range;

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
}

impl ObjectPart {
    /// Every part.
    pub const ALL: [Self; 9] = [
        Self::Size,
        Self::Reach,
        Self::Turn,
        Self::Crop,
        Self::Description,
        Self::Order,
        Self::Place,
        Self::Wrap,
        Self::Picture,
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
const SLOTS: [(char, Slot); 13] = [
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
];

/// The letter of the place of the drawing's number in a shell.
const NUMBER: char = 'n';

/// The markup of a drawing as its parts and its shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectMarkup {
    /// The markup with [`PLACE`] and a letter where each piece of a part and the number stand.
    shell: String,
    /// Its number (`wp:docPr/@id`), which each copy of a document gives its own.
    number: String,
    values: [String; ObjectPart::ALL.len()],
}

impl ObjectMarkup {
    /// The parts of the drawing (`w:drawing`) that the element `markup` is or holds; none for
    /// markup without one and for a drawing that is no inline and no anchor of the schemas.
    #[must_use]
    pub fn of(markup: &str) -> Option<Self> {
        Reader::new(markup).read()
    }

    /// The markup without its parts and without its number (`wp:docPr/@id`), which two drawings
    /// share when only those differ.
    #[must_use]
    pub fn shell(&self) -> &str {
        &self.shell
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

/// The local name of the qualified name `name`.
fn local(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, local)| local)
}

/// The place of the letter `letter` in a shell.
fn place(letter: char) -> String {
    format!("{PLACE}{letter}")
}

/// The length of the tag at the start of `text`, whose values may hold a `>` between quotes.
fn tag_length(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, ch) in text.char_indices() {
        if quote.is_some() {
            quote = quote.filter(|open| *open != ch);
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if ch == '>' {
            return Some(at + 1);
        }
    }
    None
}

/// Takes the attribute `name` out of `attributes`, and gives its value.
fn take<'m>(attributes: &mut Vec<(&'m str, &'m str)>, name: &str) -> Option<&'m str> {
    let at = attributes.iter().position(|(known, _)| *known == name)?;
    Some(attributes.remove(at).1)
}

/// An element of markup by its bytes.
#[derive(Clone, Debug)]
struct Element<'m> {
    /// Its qualified name.
    name: &'m str,
    /// All of it.
    whole: Range<usize>,
    /// Its start tag.
    tag: Range<usize>,
    /// What it holds.
    content: Range<usize>,
}

/// A tag of markup, or something else between `<` and `>`.
enum Tag<'m> {
    Start { name: &'m str, empty: bool },
    End,
    Other,
}

/// The reader of the markup of a drawing.
struct Reader<'m> {
    source: &'m str,
    number: String,
    values: [String; ObjectPart::ALL.len()],
    /// The stretches of the markup that give way in the shell, with what takes their place.
    cuts: Vec<(Range<usize>, String)>,
}

impl<'m> Reader<'m> {
    fn new(markup: &'m str) -> Self {
        Self {
            source: markup,
            number: String::new(),
            values: Default::default(),
            cuts: Vec::new(),
        }
    }

    /// The bytes `range` of the markup.
    fn text(&self, range: Range<usize>) -> &'m str {
        self.source.get(range).unwrap_or("")
    }

    /// The next tag, comment or other thing in `<` and `>` from the byte `at` on, with its bytes.
    fn next_tag(&self, at: usize) -> Option<(Range<usize>, Tag<'m>)> {
        let start = at + self.source.get(at..)?.find('<')?;
        let rest = self.source.get(start..)?;
        for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
            if rest.starts_with(open) {
                let end = start + rest.find(close)? + close.len();
                return Some((start..end, Tag::Other));
            }
        }
        let length = tag_length(rest)?;
        let tag = rest.get(..length)?;
        let range = start..start + length;
        if tag.starts_with("</") {
            return Some((range, Tag::End));
        }
        let name = tag
            .trim_start_matches('<')
            .split(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '>'))
            .next()?;
        let empty = tag.ends_with("/>");
        Some((range, Tag::Start { name, empty }))
    }

    /// The elements that stand in the bytes `range`, without those within them; none when the
    /// markup does not read.
    fn elements(&self, range: Range<usize>) -> Option<Vec<Element<'m>>> {
        let mut found = Vec::new();
        let mut open: Option<(&'m str, Range<usize>)> = None;
        let (mut at, mut depth) = (range.start, 0usize);
        while let Some((tag, kind)) = self.next_tag(at).filter(|(tag, _)| tag.end <= range.end) {
            at = tag.end;
            match kind {
                Tag::Other => {}
                Tag::Start { name, empty } => {
                    if depth == 0 && empty {
                        found.push(Element {
                            name,
                            whole: tag.clone(),
                            content: tag.end..tag.end,
                            tag,
                        });
                        continue;
                    }
                    if depth == 0 {
                        open = Some((name, tag));
                    }
                    depth += usize::from(!empty);
                }
                Tag::End => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        let (name, start) = open.take()?;
                        found.push(Element {
                            name,
                            whole: start.start..tag.end,
                            content: start.end..tag.start,
                            tag: start,
                        });
                    }
                }
            }
        }
        (depth == 0).then_some(found)
    }

    /// The first element `name` in the order of the markup.
    fn first(&self, name: &str) -> Option<Element<'m>> {
        let mut at = 0;
        loop {
            let (tag, kind) = self.next_tag(at)?;
            if let Tag::Start { name: found, .. } = kind
                && local(found) == name
            {
                return self.closed(tag.start);
            }
            at = tag.end;
        }
    }

    /// The element that starts at the byte `start`, whatever follows it.
    fn closed(&self, start: usize) -> Option<Element<'m>> {
        let (tag, Tag::Start { name, empty }) = self.next_tag(start)? else {
            return None;
        };
        if empty {
            return Some(Element {
                name,
                whole: tag.clone(),
                content: tag.end..tag.end,
                tag,
            });
        }
        let (mut at, mut depth) = (tag.end, 1usize);
        loop {
            let (next, kind) = self.next_tag(at)?;
            at = next.end;
            match kind {
                Tag::Start { empty: false, .. } => depth += 1,
                Tag::End if depth == 1 => {
                    return Some(Element {
                        name,
                        whole: start..next.end,
                        content: tag.end..next.start,
                        tag,
                    });
                }
                Tag::End => depth -= 1,
                Tag::Start { .. } | Tag::Other => {}
            }
        }
    }

    /// The attributes of the start tag `tag` with their values as the markup holds them.
    fn attributes(&self, tag: Range<usize>) -> Option<Vec<(&'m str, &'m str)>> {
        let tag = self.text(tag);
        let inner = tag.strip_prefix('<')?.strip_suffix('>')?;
        let inner = inner.strip_suffix('/').unwrap_or(inner);
        let mut rest = inner
            .find(char::is_whitespace)
            .and_then(|at| inner.get(at..))
            .unwrap_or("")
            .trim();
        let mut found = Vec::new();
        while !rest.is_empty() {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|ch| matches!(ch, '"' | '\''))?;
            let (value, after) = after.get(1..)?.split_once(quote)?;
            found.push((name.trim(), value));
            rest = after.trim();
        }
        Some(found)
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
        self.cuts.push((range, new));
    }

    /// Writes the start tag of `element` again with the attributes `own` and then `places`.
    fn cut_tag(&mut self, element: &Element<'m>, own: &[(&str, &str)], places: &str) {
        let mut tag = format!("<{}", element.name);
        for (name, value) in own {
            push_attribute(&mut tag, name, value);
        }
        tag.push_str(places);
        let empty = self.text(element.tag.clone()).ends_with("/>");
        tag.push_str(if empty { "/>" } else { ">" });
        self.cut(element.tag.clone(), tag);
    }

    /// Reads the drawing.
    fn read(mut self) -> Option<ObjectMarkup> {
        let drawing = self.first("drawing")?;
        let holder = self
            .elements(drawing.content)?
            .into_iter()
            .find(|child| matches!(local(child.name), "anchor" | "inline"))?;
        self.read_holder(&holder)?;
        self.cuts.sort_by_key(|(range, _)| range.start);
        let mut shell = String::with_capacity(self.source.len());
        let mut at = 0;
        for (range, new) in &self.cuts {
            shell.push_str(self.source.get(at..range.start)?);
            shell.push_str(new);
            at = range.end;
        }
        shell.push_str(self.source.get(at..)?);
        Some(ObjectMarkup {
            shell,
            number: self.number,
            values: self.values,
        })
    }

    /// Reads the inline or the anchor `holder` of the drawing.
    fn read_holder(&mut self, holder: &Element<'m>) -> Option<()> {
        self.read_attributes(holder)?;
        let children = self.elements(holder.content.clone())?;
        let at = |name: &str| children.iter().position(|child| local(child.name) == name);
        let (extent, own) = (at("extent")?, at("docPr")?);
        let reach = at("effectExtent").filter(|reach| *reach == extent + 1);
        if own <= reach.unwrap_or(extent) {
            return None;
        }
        let extent = children.get(extent)?;
        let reach = reach.and_then(|reach| children.get(reach));
        let own = children.get(own)?;
        self.read_place(holder, (extent, reach), own);
        self.read_names(own)?;
        self.read_graphic(children.get(at("graphic")?)?)?;
        // A size relative to an area of the page stands last.
        let mut relative = String::new();
        let sizes = children
            .iter()
            .filter(|child| matches!(local(child.name), "sizeRelH" | "sizeRelV"));
        for child in sizes {
            relative.push_str(self.text(child.whole.clone()));
            self.cut(child.whole.clone(), String::new());
        }
        self.keep(ObjectPart::Size, 2, &relative);
        self.cut(holder.content.end..holder.content.end, place('m'));
        Some(())
    }

    /// Reads the attributes of the inline or the anchor `holder`.
    fn read_attributes(&mut self, holder: &Element<'m>) -> Option<()> {
        let mut held = self.attributes(holder.tag.clone())?;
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
        Some(())
    }

    /// Reads what stands in `holder` before the properties `own` of the drawing: its place before
    /// its size `extent`, the room `reach` after that, and then its wrap.
    fn read_place(
        &mut self,
        holder: &Element<'m>,
        (extent, reach): (&Element<'m>, Option<&Element<'m>>),
        own: &Element<'m>,
    ) {
        let start = holder.content.start;
        let size = extent.whole.clone();
        let after = reach.map_or(size.end, |reach| reach.whole.end);
        self.keep(ObjectPart::Place, 1, self.text(start..size.start));
        self.keep(ObjectPart::Reach, 0, self.text(size.end..after));
        self.keep(ObjectPart::Size, 0, self.text(size));
        self.keep(ObjectPart::Wrap, 1, self.text(after..own.whole.start));
        let places: String = ['d', 'e', 'f', 'g'].into_iter().map(place).collect();
        self.cut(start..own.whole.start, places);
    }

    /// Reads the number and the description of the drawing from its properties `own`.
    fn read_names(&mut self, own: &Element<'m>) -> Option<()> {
        let mut held = self.attributes(own.tag.clone())?;
        take(&mut held, "id")
            .unwrap_or("")
            .clone_into(&mut self.number);
        let described = take(&mut held, "descr").unwrap_or("");
        self.keep(ObjectPart::Description, 0, described);
        let places: String = [NUMBER, 'h'].into_iter().map(place).collect();
        self.cut_tag(own, &held, &places);
        Some(())
    }

    /// Reads the picture, the shape or the group within the graphic `graphic`.
    fn read_graphic(&mut self, graphic: &Element<'m>) -> Option<()> {
        let data = self
            .elements(graphic.content.clone())?
            .into_iter()
            .find(|child| local(child.name) == "graphicData");
        let content = data.and_then(|data| {
            self.elements(data.content)?
                .into_iter()
                .find(|child| matches!(local(child.name), "pic" | "wsp" | "wgp"))
        });
        let Some(content) = content else {
            return Some(());
        };
        let is_picture = local(content.name) == "pic";
        for child in self.elements(content.content)? {
            match local(child.name) {
                "blipFill" if is_picture => self.read_fill(&child)?,
                "spPr" | "grpSpPr" => self.read_shape(&child)?,
                _ => {}
            }
        }
        Some(())
    }

    /// Reads the fill `fill` of a picture.
    fn read_fill(&mut self, fill: &Element<'m>) -> Option<()> {
        let children = self.elements(fill.content.clone())?;
        let Some(blip) = children.iter().find(|child| local(child.name) == "blip") else {
            return Some(());
        };
        self.keep(ObjectPart::Picture, 0, self.text(blip.whole.clone()));
        let places: String = ['i', 'j'].into_iter().map(place).collect();
        self.cut(blip.whole.clone(), places);
        let crops = children
            .iter()
            .filter(|child| local(child.name) == "srcRect");
        for crop in crops {
            self.keep(ObjectPart::Crop, 0, self.text(crop.whole.clone()));
            self.cut(crop.whole.clone(), String::new());
        }
        Some(())
    }

    /// Reads the transform of the properties `shape` of a drawing's content.
    fn read_shape(&mut self, shape: &Element<'m>) -> Option<()> {
        let children = self.elements(shape.content.clone())?;
        let Some(transform) = children.iter().find(|child| local(child.name) == "xfrm") else {
            return Some(());
        };
        let mut own = self.attributes(transform.tag.clone())?;
        self.keep(ObjectPart::Turn, 0, take(&mut own, "rot").unwrap_or(""));
        self.cut_tag(transform, &own, &place('k'));
        let size = self
            .elements(transform.content.clone())?
            .into_iter()
            .find(|child| local(child.name) == "ext");
        if let Some(size) = size {
            self.keep(ObjectPart::Size, 1, self.text(size.whole.clone()));
            self.cut(size.whole, place('l'));
        }
        Some(())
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
