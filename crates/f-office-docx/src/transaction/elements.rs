//! The source read and written as its blocks and the elements of its properties: the blocks of
//! the body and of a table cell, each paragraph's own properties, its mark's properties and the
//! properties of the run of each piece of its text, and the properties and the grid of a table.
//! A copy of the document that shares its edits with other copies reads the source this way, and
//! writes it back with [`Edit::SetPropertyElement`](super::Edit::SetPropertyElement),
//! [`Edit::SetGridColumns`](super::Edit::SetGridColumns) and
//! [`Edit::InsertObject`](super::Edit::InsertObject), so that every property of the file, also
//! one that no other edit names, reaches every copy as it was written.

use std::ops::Range;

use f_office_xml::{NodeKey, XmlPart};

use super::lower::moves::{is_half, move_names};
use super::lower::review::REVISION_LOCALS;
use super::markup::{body_of, w_child};
use super::objects::ObjectParts;
use super::stories::object_shell;
use super::text_fields::{TextField, fields_of};
use super::{EditRange, Refusal, SourceDocument, StoryKey};
use crate::LinkTarget;
use crate::ns::{R, W};
use crate::text_source::Stop;

/// A block of the content of the body or of a table cell (**Block**): a paragraph or a table, in
/// the order of the text. The blocks within a content control or custom XML around blocks are
/// blocks of the place that holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Block {
    /// A paragraph (`w:p`) whose text reads, as [`SourceDocument::paragraphs`] lists it.
    Paragraph(NodeKey),
    /// A table (`w:tbl`).
    Table(NodeKey),
}

/// One child element of an element of properties, such as `w:b` of a run's properties
/// (**Property element**): its qualified name as the document writes it and its markup, with
/// all that it holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct PropertyElement {
    /// The qualified name, such as `w:b`.
    pub name: String,
    /// The element as XML text, with all that it holds. A tracked change that it is or holds
    /// has no annotation number (`w:id`) here, which each copy of a document gives its own, and
    /// one that it is has no author and no date, which `revision` gives.
    pub xml: String,
    /// Who made the tracked change that the element is, such as `w:rPrChange`, and when; none
    /// for another element.
    pub revision: Option<RevisionMark>,
}

impl PropertyElement {
    /// The element `name` written as `xml`.
    #[must_use]
    pub fn new(name: impl Into<String>, xml: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            xml: xml.into(),
            revision: None,
        }
    }
}

/// Who made a tracked change and when (**Revision mark**), as the change's element says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct RevisionMark {
    /// The author (`w:author`), empty for a change without one.
    pub author: String,
    /// The date (`w:date`), when the change has one.
    pub date: Option<String>,
    /// The name of the move (`w:name` of its two ranges) of which the change is a half: content
    /// that is moved away or here stands within a range of that name.
    pub moved: Option<String>,
}

impl RevisionMark {
    /// The mark of a change by `author` on `date`.
    #[must_use]
    pub fn new(author: impl Into<String>, date: Option<String>) -> Self {
        Self {
            author: author.into(),
            date,
            moved: None,
        }
    }

    /// The mark as that of a half of the move `name`.
    #[must_use]
    pub fn of_move(self, name: impl Into<String>) -> Self {
        Self {
            moved: Some(name.into()),
            ..self
        }
    }

    /// The name of the move that an edit writes the change as a half of: a move's ranges need a
    /// date, and a change without one is no half.
    pub(super) fn move_name(&self) -> Option<&str> {
        self.moved.as_deref().filter(|_| self.date.is_some())
    }

    /// The mark of the tracked change `node` of `part`.
    fn of(part: &XmlPart, node: NodeKey) -> Self {
        Self::new(
            part.attribute(node, Some(W), "author").unwrap_or_default(),
            part.attribute(node, Some(W), "date").map(str::to_owned),
        )
    }
}

/// The hyperlink that holds a piece of a paragraph's text: where it goes and the tip that it
/// shows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpanLink {
    /// Where it goes.
    pub target: LinkTarget,
    /// The tip that it shows when the pointer rests on it (`w:tooltip`).
    pub tooltip: Option<String>,
}

/// A piece of a paragraph's text with the properties of the run that holds it (**Text span**):
/// the text of one `w:t`, or one character that an element stands for, such as a tab, a break or
/// an object in its text line.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextSpan {
    /// The bytes of the paragraph's text that it holds.
    pub range: Range<usize>,
    /// The children of the properties of the run that holds it (`w:rPr`), in their order.
    pub run: Vec<PropertyElement>,
    /// The hyperlink that holds it.
    pub link: Option<SpanLink>,
    /// The field whose result it belongs to.
    pub field: Option<TextField>,
    /// The markup of the element that the span's one character stands for, other than a tab
    /// written as text.
    pub object: Option<String>,
    /// That element.
    pub element: Option<NodeKey>,
    /// The drawing (`w:drawing`) that the element is or holds, if any.
    pub drawing: Option<NodeKey>,
    /// The stories that the element holds or names: the texts of the text boxes of a drawing,
    /// without those in the text of another, or the note of a reference.
    pub stories: Vec<StoryKey>,
    /// The markup of an element with such stories without what belongs to them: the text boxes
    /// hold no text, and the reference names no note. [`super::Edit::InsertObject`] makes the
    /// element with new stories of it.
    pub shell: Option<String>,
    /// Whether a container of runs other than a hyperlink holds it: a content control, a smart
    /// tag, a simple field or custom XML.
    pub contained: bool,
    /// Who inserted it or moved it here, when a tracked change says so.
    pub inserted: Option<RevisionMark>,
    /// Who deleted it or moved it away, when a tracked change says so.
    pub deleted: Option<RevisionMark>,
}

/// A drawing that a paragraph holds beside its text, since it floats on its page (**Floating
/// object**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FloatingObject {
    /// The drawing (`w:drawing`).
    pub drawing: NodeKey,
    /// The markup of the element of its run that is the drawing or holds it.
    pub xml: String,
    /// The texts of its text boxes, without those in the text of another.
    pub stories: Vec<StoryKey>,
    /// The markup without the texts of its text boxes, when it has some ([`TextSpan::shell`]).
    pub shell: Option<String>,
    /// Who inserted it or moved it here, when a tracked change says so.
    pub inserted: Option<RevisionMark>,
    /// Who deleted it or moved it away, when a tracked change says so.
    pub deleted: Option<RevisionMark>,
}

/// A paragraph of the source as its text and the elements of its properties (**Paragraph
/// elements**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphElements {
    /// Its text ([`super::TextSourceMap::text`]).
    pub text: String,
    /// The children of its properties (`w:pPr`) but the properties of its mark, in their order.
    pub properties: Vec<PropertyElement>,
    /// The children of the properties of its mark (`w:pPr/w:rPr`), in their order.
    pub mark: Vec<PropertyElement>,
    /// The pieces of its text, in the order of the text, which hold every byte of it.
    pub spans: Vec<TextSpan>,
    /// The drawings that it holds and that float, in their order.
    pub floating: Vec<FloatingObject>,
}

/// How a cell takes part in a vertical merge of a table's cells (`w:vMerge`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VerticalMerge {
    /// It is in none.
    #[default]
    None,
    /// It starts one (`w:val="restart"`).
    Restart,
    /// It continues the one of the cell above.
    Continue,
}

/// A cell of a row of a table's grid as [`super::Edit::SetRowGrid`] sets it (**Grid slot**): a
/// cell of the row or a new empty one, the columns of the grid that it spans and its vertical
/// merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GridSlot {
    /// The cell of the row (`w:tc`) that stands there, or none for a new empty cell.
    pub cell: Option<NodeKey>,
    /// The columns of the grid that it spans, one or more.
    pub span: usize,
    /// Its vertical merge.
    pub merge: VerticalMerge,
}

impl GridSlot {
    /// The cell `cell`, or a new one, spanning `span` columns with the vertical merge `merge`.
    #[must_use]
    pub const fn new(cell: Option<NodeKey>, span: usize, merge: VerticalMerge) -> Self {
        Self { cell, span, merge }
    }
}

/// A cell of a row of a table's grid (**Cell elements**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CellElements {
    /// The cell (`w:tc`).
    pub cell: NodeKey,
    /// The first column of the grid that it spans.
    pub start: usize,
    /// The columns of the grid that it spans.
    pub span: usize,
    /// Its vertical merge.
    pub merge: VerticalMerge,
    /// The children of its properties (`w:tcPr`), in their order, but its span and its
    /// vertical merge (`w:gridSpan` and `w:vMerge`), which `span` and `merge` give.
    pub properties: Vec<PropertyElement>,
}

/// A row of a table's grid (**Row elements**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RowElements {
    /// The row (`w:tr`).
    pub row: NodeKey,
    /// The columns of the grid that it leaves out before its cells (`w:gridBefore`).
    pub before: usize,
    /// The columns of the grid that it leaves out after its cells (`w:gridAfter`).
    pub after: usize,
    /// The children of its properties (`w:trPr`), in their order, but the columns that it
    /// leaves out (`w:gridBefore` and `w:gridAfter`), which `before` and `after` give.
    pub properties: Vec<PropertyElement>,
    /// The children of its exceptions of the table's properties (`w:tblPrEx`), in their order.
    pub exceptions: Vec<PropertyElement>,
    /// Its cells, in their order.
    pub cells: Vec<CellElements>,
}

/// A table of the source as its grid and the elements of its properties (**Table elements**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TableElements {
    /// The children of its properties (`w:tblPr`), in their order.
    pub properties: Vec<PropertyElement>,
    /// The width of each column of its grid in twips (`w:gridCol/@w:w`), 0 where none is
    /// written.
    pub columns: Vec<u32>,
    /// Its rows, in their order.
    pub rows: Vec<RowElements>,
}

/// What an edit of one property element changes (**Property owner**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PropertyOwner {
    /// The properties of each run of the range (`w:rPr`), split where the range starts and
    /// ends, and of the mark of each paragraph whose mark the range holds, as
    /// [`super::Edit::SetRunProperties`] takes them.
    Runs(EditRange),
    /// The properties of the mark of a paragraph (`w:pPr/w:rPr`).
    Mark(NodeKey),
    /// The properties of a paragraph (`w:pPr`), but those of its mark.
    Paragraph(NodeKey),
    /// The properties of the table cell (`w:tcPr`) that is the node or holds it.
    Cell(NodeKey),
    /// The properties of the table row (`w:trPr`) that is the node or holds it.
    Row(NodeKey),
    /// The exceptions of the table's properties (`w:tblPrEx`) of the table row that is the node
    /// or holds it.
    RowExceptions(NodeKey),
    /// The properties of the table (`w:tblPr`) that is the node or holds it.
    Table(NodeKey),
    /// The body, whose one property is the properties of the document's last section
    /// (`w:sectPr`), as [`SourceDocument::last_section`] gives them.
    Body,
}

impl SourceDocument {
    /// The properties of the document's last section (`w:sectPr`), which stand at the end of the
    /// body and not in a paragraph; none for a document without them.
    #[must_use]
    pub fn last_section(&self) -> Option<PropertyElement> {
        let part = self.main();
        property_element(part, w_child(part, body_of(part)?, "sectPr")?)
    }
}

/// The children of the element `properties` of `part`, in their order, as property elements.
pub(super) fn property_elements(
    part: &XmlPart,
    properties: Option<NodeKey>,
) -> Vec<PropertyElement> {
    property_elements_where(part, properties, |_| true)
}

/// The children of the element `properties` of `part`, in their order, as property elements,
/// but those of WordprocessingML whose local names `left_out` holds.
pub(super) fn property_elements_without(
    part: &XmlPart,
    properties: Option<NodeKey>,
    left_out: &[&str],
) -> Vec<PropertyElement> {
    property_elements_where(part, properties, |child| {
        !left_out.iter().any(|local| part.is(child, W, local))
    })
}

/// The children of the element `properties` of `part` that `keep` keeps, in their order, as
/// property elements.
fn property_elements_where(
    part: &XmlPart,
    properties: Option<NodeKey>,
    keep: impl Fn(NodeKey) -> bool,
) -> Vec<PropertyElement> {
    let Some(properties) = properties else {
        return Vec::new();
    };
    part.children(properties)
        .filter(|child| part.name(*child).is_some() && keep(*child))
        .filter_map(|child| property_element(part, child))
        .collect()
}

/// Whether `node` is a tracked change.
pub(super) fn is_revision(part: &XmlPart, node: NodeKey) -> bool {
    REVISION_LOCALS.iter().any(|local| part.is(node, W, local))
}

/// The tracked changes within `node`, itself among them.
pub(super) fn revisions_within(part: &XmlPart, node: NodeKey) -> Vec<NodeKey> {
    let mut found = Vec::new();
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if is_revision(part, at) {
            found.push(at);
        }
        stack.extend(
            part.children(at)
                .filter(|child| part.name(*child).is_some()),
        );
    }
    found
}

/// The element `node` of `part` as a property element.
fn property_element(part: &XmlPart, node: NodeKey) -> Option<PropertyElement> {
    let revisions = revisions_within(part, node);
    if revisions.is_empty() {
        let markup = String::from_utf8(part.node_bytes(node)).ok()?;
        return Some(PropertyElement::new(written_name(&markup)?, markup));
    }
    // A copy of the part costs a few references, and gives the element as it is without what
    // belongs to this copy of the document alone.
    let mut bare = part.clone();
    for change in &revisions {
        bare.remove_attribute(*change, Some(W), "id").ok()?;
    }
    let revision = is_revision(part, node).then(|| RevisionMark::of(part, node));
    if revision.is_some() {
        for local in ["author", "date"] {
            bare.remove_attribute(node, Some(W), local).ok()?;
        }
    }
    let markup = String::from_utf8(bare.node_bytes(node)).ok()?;
    Some(PropertyElement {
        name: written_name(&markup)?,
        xml: markup,
        revision,
    })
}

/// The qualified name of the element that `markup` starts with.
fn written_name(markup: &str) -> Option<String> {
    let rest = markup.trim_start().strip_prefix('<')?;
    let end = rest.find(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')?;
    rest.get(..end)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// The element `local` of the namespace of WordprocessingML that is `node` or holds it, below the
/// paragraph that holds `node`.
fn enclosing(part: &XmlPart, node: NodeKey, local: &str) -> Option<NodeKey> {
    let mut at = Some(node);
    while let Some(element) = at {
        if part.is(element, W, "p") {
            return None;
        }
        if part.is(element, W, local) {
            return Some(element);
        }
        at = part.parent(element);
    }
    None
}

/// The containers of runs other than a hyperlink.
const OTHER_CONTAINERS: [&str; 4] = ["sdt", "smartTag", "fldSimple", "customXml"];

/// The elements of a tracked insertion or move to a place.
pub(super) const INSERTED: [&str; 2] = ["ins", "moveTo"];

/// The elements of a tracked deletion or move away from a place.
const DELETED: [&str; 2] = ["del", "moveFrom"];

/// The innermost element of `locals` that holds `node` within its paragraph.
fn enclosing_revision(part: &XmlPart, node: NodeKey, locals: [&str; 2]) -> Option<NodeKey> {
    let mut at = part.parent(node);
    while let Some(element) = at.filter(|element| !part.is(*element, W, "p")) {
        if locals.iter().any(|local| part.is(element, W, local)) {
            return Some(element);
        }
        at = part.parent(element);
    }
    None
}

/// The first drawing (`w:drawing`) that the element `node` of `part` is or holds.
fn drawing_in(part: &XmlPart, node: NodeKey) -> Option<NodeKey> {
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if part.is(at, W, "drawing") {
            return Some(at);
        }
        let from = stack.len();
        stack.extend(part.children(at));
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    None
}

impl SourceDocument {
    /// The name of the move of which the tracked change `change` of `part` is a half, if any.
    fn move_name(&self, part: &XmlPart, change: NodeKey) -> Option<String> {
        if !is_half(part, change) {
            return None;
        }
        let mut known = self.moves.borrow_mut();
        if let Some((_, names)) = known.iter().find(|(read, _)| read.is_version(part)) {
            return names.get(&change).cloned();
        }
        let names = move_names(part);
        let name = names.get(&change).cloned();
        known.retain(|(read, _)| read.number() != part.number());
        known.push((part.clone(), names));
        name
    }

    /// The mark of the innermost element of `locals` that holds `node` within its paragraph.
    fn revision_around(
        &self,
        part: &XmlPart,
        node: NodeKey,
        locals: [&str; 2],
    ) -> Option<RevisionMark> {
        let change = enclosing_revision(part, node, locals)?;
        Some(RevisionMark {
            moved: self.move_name(part, change),
            ..RevisionMark::of(part, change)
        })
    }

    /// The properties `mark` of a paragraph's mark as property elements, each half of a move with
    /// the name of the move.
    fn mark_elements(&self, part: &XmlPart, mark: Option<NodeKey>) -> Vec<PropertyElement> {
        let mut elements = property_elements(part, mark);
        for half in [INSERTED[1], DELETED[1]] {
            let change = mark.and_then(|mark| w_child(part, mark, half));
            let Some(name) = change.and_then(|change| self.move_name(part, change)) else {
                continue;
            };
            let of_half = |element: &&mut PropertyElement| {
                element.name.rsplit(':').next() == Some(half) && element.revision.is_some()
            };
            if let Some(element) = elements.iter_mut().find(of_half) {
                let revision = element.revision.take();
                element.revision = revision.map(|mark| mark.of_move(name));
            }
        }
        elements
    }

    /// The blocks of the body, in the order of the text.
    #[must_use]
    pub fn body_blocks(&self) -> Vec<Block> {
        self.body()
            .map_or_else(Vec::new, |body| self.blocks_within(body))
    }

    /// The blocks of the table cell `cell` (`w:tc`), in the order of the text.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchElement`] when `cell` is no table cell.
    pub fn cell_blocks(&self, cell: NodeKey) -> Result<Vec<Block>, Refusal> {
        if !self.part_of(cell).is(cell, W, "tc") {
            return Err(Refusal::NoSuchElement);
        }
        Ok(self.blocks_within(cell))
    }

    /// The paragraph `paragraph` of the current version as its text and the elements of its
    /// properties.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchParagraph`] for an element that is no paragraph of the text.
    pub fn paragraph_elements(&self, paragraph: NodeKey) -> Result<ParagraphElements, Refusal> {
        let map = self.text(paragraph)?;
        let part = self.part_of(paragraph);
        let own = w_child(part, paragraph, "pPr");
        let mark = own.and_then(|own| w_child(part, own, "rPr"));
        let properties = property_elements_where(part, own, |child| Some(child) != mark);
        let walk = map.walk();
        let has_field = |stop: &Stop<NodeKey>| part.is(stop.node, W, "fldChar");
        let fields = if walk.stops.iter().any(has_field) {
            fields_of(part, paragraph)
        } else {
            Vec::new()
        };
        let field_of = |node: NodeKey| {
            let run = part.parent(node)?;
            let held = fields.iter().find(|held| held.runs.contains(&run))?;
            Some(held.field.clone())
        };
        let mut spans: Vec<TextSpan> = Vec::new();
        for piece in &walk.pieces {
            if piece.end() == piece.start {
                continue;
            }
            let contained = piece.containers.iter().any(|container| {
                OTHER_CONTAINERS
                    .iter()
                    .any(|local| part.is(*container, W, local))
            });
            let link = piece
                .containers
                .iter()
                .rev()
                .find(|container| part.is(**container, W, "hyperlink"))
                .and_then(|link| self.span_link(part, *link));
            spans.push(TextSpan {
                range: piece.start..piece.end(),
                run: Self::run_elements(part, piece.run),
                link,
                field: field_of(piece.node),
                object: None,
                element: None,
                drawing: None,
                stories: Vec::new(),
                shell: None,
                contained,
                inserted: self.revision_around(part, piece.node, INSERTED),
                deleted: self.revision_around(part, piece.node, DELETED),
            });
        }
        for stop in walk.stops.iter().filter(|stop| stop.width > 0) {
            let is_text = part.is(stop.node, W, "t");
            let run = part.parent(stop.node).filter(|run| part.is(*run, W, "r"));
            let object = (!is_text)
                .then(|| String::from_utf8(part.node_bytes(stop.node)).ok())
                .flatten();
            let contained = OTHER_CONTAINERS
                .iter()
                .any(|local| enclosing(part, stop.node, local).is_some());
            let link =
                enclosing(part, stop.node, "hyperlink").and_then(|link| self.span_link(part, link));
            let stories = self.object_stories(stop.node);
            let shell = (!stories.is_empty())
                .then(|| object_shell(part, stop.node))
                .flatten();
            spans.push(TextSpan {
                range: stop.at..stop.at + stop.width,
                run: Self::run_elements(part, run),
                link,
                field: field_of(stop.node),
                element: (!is_text).then_some(stop.node),
                object,
                drawing: drawing_in(part, stop.node),
                stories,
                shell,
                contained,
                inserted: self.revision_around(part, stop.node, INSERTED),
                deleted: self.revision_around(part, stop.node, DELETED),
            });
        }
        spans.sort_by_key(|span| span.range.start);
        let floating = walk
            .stops
            .iter()
            .filter(|stop| stop.width == 0)
            .filter_map(|stop| self.floating_object(part, stop.node))
            .collect();
        Ok(ParagraphElements {
            text: map.text().to_owned(),
            properties,
            mark: self.mark_elements(part, mark),
            spans,
            floating,
        })
    }

    /// The floating drawing that the element `node` of `part` is or holds, if any.
    fn floating_object(&self, part: &XmlPart, node: NodeKey) -> Option<FloatingObject> {
        let drawing = drawing_in(part, node)?;
        if !ObjectParts::of(part, drawing)?.anchored {
            return None;
        }
        let stories = self.object_stories(node);
        let shell = (!stories.is_empty())
            .then(|| object_shell(part, node))
            .flatten();
        Some(FloatingObject {
            drawing,
            xml: String::from_utf8(part.node_bytes(node)).ok()?,
            stories,
            shell,
            inserted: self.revision_around(part, node, INSERTED),
            deleted: self.revision_around(part, node, DELETED),
        })
    }

    /// The children of the properties of the run `run`, if any.
    fn run_elements(part: &XmlPart, run: Option<NodeKey>) -> Vec<PropertyElement> {
        property_elements(part, run.and_then(|run| w_child(part, run, "rPr")))
    }

    /// Where the hyperlink `link` goes and the tip that it shows: the target of its
    /// relationship, with its location in it after a `#`, or its bookmark.
    fn span_link(&self, part: &XmlPart, link: NodeKey) -> Option<SpanLink> {
        let anchor = part.attribute(link, Some(W), "anchor");
        let target = match part
            .attribute(link, Some(R), "id")
            .and_then(|id| self.relationship_target(link, id))
        {
            Some(address) => LinkTarget::External(match anchor {
                Some(anchor) => format!("{address}#{anchor}"),
                None => address,
            }),
            None => LinkTarget::Bookmark(anchor?.to_owned()),
        };
        let tooltip = part.attribute(link, Some(W), "tooltip").map(str::to_owned);
        Some(SpanLink { target, tooltip })
    }

    /// The table `table` (`w:tbl`) of the current version as its grid and the elements of its
    /// properties.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchElement`] when `table` is no table.
    pub fn table_elements(&self, table: NodeKey) -> Result<TableElements, Refusal> {
        if !self.part_of(table).is(table, W, "tbl") {
            return Err(Refusal::NoSuchElement);
        }
        Ok(self.reading_work(table).table_elements(table))
    }

    /// The number of rows at the top of the table `table` (`w:tbl`) of the current version that
    /// repeat at the top of each page that it goes on to (**Header row**): the rows from the
    /// first whose `w:tblHeader` is on, up to the first that does not repeat.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchElement`] when `table` is no table.
    pub fn header_row_count(&self, table: NodeKey) -> Result<usize, Refusal> {
        if !self.part_of(table).is(table, W, "tbl") {
            return Err(Refusal::NoSuchElement);
        }
        Ok(self.reading_work(table).header_row_count(table))
    }
}
