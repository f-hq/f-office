//! The order of the paragraphs of the body of a source document and the table cells that hold
//! them, through which an editor moves its caret and its selection, and what a paragraph's own
//! properties say of its list and its indents, which the editor's keys read.

use std::cmp::Ordering;

use f_office_xml::{ChildKeys, NodeKey, XmlPart};

use super::lower::joins_next_in;
use super::markup::{body_of, mark_deleted, w_child};
use super::{
    Block, CellBlock, CellTextDirection, EditPosition, EditRange, FirstLine, ListPlace, Refusal,
    SourceDocument, TablePart, VerticalMerge,
};
use crate::ns::W;
use crate::revisions::MarkupMode;
use crate::text_source::{Affinity, is_other_story};

/// The elements of WordprocessingML in a paragraph or a run that its text holds as it reads, or
/// that take no place in it, besides runs, insertions and line breaks.
const PLAIN: [&str; 8] = [
    "rPr",
    "t",
    "tab",
    "cr",
    "bookmarkStart",
    "bookmarkEnd",
    "proofErr",
    "lastRenderedPageBreak",
];

/// What a node is to [`SourceDocument::paragraphs`] when the elements that hold it hold
/// paragraphs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// A paragraph (`w:p`) of no other story whose deleted mark does not join it to the next
    /// one: one of the paragraphs.
    Paragraph,
    /// An element of no other story that is no paragraph itself: the paragraphs within it are
    /// among them.
    Holder,
    /// Any other node, whose paragraphs are not among them.
    Neither,
}

/// The paragraphs of [`SourceDocument::paragraphs`] from a place on, in reading order. The walk
/// keeps the children still to read of each element from the outermost to the innermost, so
/// that each step looks only at the nodes between one paragraph and the next.
struct ReadingOrder<'a> {
    document: &'a SourceDocument,
    /// The markup mode in which the paragraphs are read.
    mode: MarkupMode,
    /// The children still to read of each element on the path to the place, the innermost
    /// last.
    levels: Vec<ChildKeys<'a>>,
}

impl<'a> ReadingOrder<'a> {
    /// The paragraphs within `node` in the markup mode `mode`.
    fn within(document: &'a SourceDocument, node: NodeKey, mode: MarkupMode) -> Self {
        Self {
            document,
            mode,
            levels: vec![document.part_of(node).children(node)],
        }
    }

    /// The paragraphs after `paragraph` within `outer`; none when `outer` does not hold
    /// `paragraph`.
    fn after(document: &'a SourceDocument, outer: NodeKey, paragraph: NodeKey) -> Option<Self> {
        let part = document.part_of(outer);
        let mut levels = Vec::new();
        let mut node = paragraph;
        while node != outer {
            let parent = part.parent(node)?;
            let mut rest = part.children(parent);
            rest.find(|child| *child == node)?;
            levels.push(rest);
            node = parent;
        }
        levels.reverse();
        Some(Self {
            document,
            mode: document.markup(),
            levels,
        })
    }
}

impl Iterator for ReadingOrder<'_> {
    type Item = NodeKey;

    fn next(&mut self) -> Option<NodeKey> {
        loop {
            let Some(child) = self.levels.last_mut()?.next() else {
                self.levels.pop();
                continue;
            };
            match self.document.reading_in(child, self.mode) {
                Reading::Paragraph => return Some(child),
                Reading::Holder => {
                    self.levels
                        .push(self.document.part_of(child).children(child));
                }
                Reading::Neither => {}
            }
        }
    }
}

impl SourceDocument {
    /// The paragraphs of the body in reading order, those of the cells of its tables among
    /// them, as the text of each reads: without the paragraphs of other stories, such as those
    /// of text boxes, and without a paragraph whose deleted mark joins it to the next one in the
    /// markup mode, whose text the next one reads.
    #[must_use]
    pub fn paragraphs(&self) -> Vec<NodeKey> {
        self.body()
            .map_or_else(Vec::new, |body| self.paragraphs_in(body))
    }

    /// The paragraphs within `node` in reading order, as [`Self::paragraphs`] gives those of
    /// the body.
    pub(super) fn paragraphs_in(&self, node: NodeKey) -> Vec<NodeKey> {
        ReadingOrder::within(self, node, self.markup()).collect()
    }

    /// The paragraphs within `holder`, the element of a story, as [`Self::paragraphs`] gives
    /// those of the body, in the markup mode `mode`.
    pub(super) fn paragraphs_shown_in(&self, holder: NodeKey, mode: MarkupMode) -> Vec<NodeKey> {
        ReadingOrder::within(self, holder, mode).collect()
    }

    /// The blocks within `node`, the body or a table cell, in reading order: each paragraph of
    /// [`Self::paragraphs`] and each table among its children, and those within the elements
    /// among them that hold blocks, such as content controls, but not those within its tables.
    pub(super) fn blocks_within(&self, node: NodeKey) -> Vec<Block> {
        let part = self.part_of(node);
        let mut found = Vec::new();
        let mut stack: Vec<ChildKeys<'_>> = vec![part.children(node)];
        while let Some(level) = stack.last_mut() {
            let Some(child) = level.next() else {
                stack.pop();
                continue;
            };
            if part.is(child, W, "tbl") {
                found.push(Block::Table(child));
                continue;
            }
            match self.reading(child) {
                Reading::Paragraph => found.push(Block::Paragraph(child)),
                Reading::Holder => stack.push(part.children(child)),
                Reading::Neither => {}
            }
        }
        found
    }

    /// The paragraphs of [`Self::paragraphs`] from the paragraph where `range` starts to the
    /// paragraph where it ends. The walk reads only the nodes between the two, so its work
    /// grows with the range and the depth of its ends, not with the document.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchParagraph`] when the start names no paragraph of a story, or the
    /// end none of that story, and
    /// [`Refusal::Backward`] when the range ends in a paragraph before the one where it starts.
    pub fn paragraphs_of(&self, range: EditRange) -> Result<Vec<NodeKey>, Refusal> {
        let (first, last) = (range.start.paragraph, range.end.paragraph);
        let body = self.holder_of(first).ok_or(Refusal::NoSuchParagraph)?;
        if !self.is_paragraph_in(body, first) || !self.is_paragraph_in(body, last) {
            return Err(Refusal::NoSuchParagraph);
        }
        let part = self.part_of(first);
        if path(part, first) > path(part, last) {
            return Err(Refusal::Backward);
        }
        let mut found = vec![first];
        if first != last {
            let after = ReadingOrder::after(self, body, first).ok_or(Refusal::NoSuchParagraph)?;
            for paragraph in after {
                found.push(paragraph);
                if paragraph == last {
                    return Ok(found);
                }
            }
            return Err(Refusal::NoSuchParagraph);
        }
        Ok(found)
    }

    /// The paragraphs that formatting or format inspection over `range` applies to:
    /// [`Self::paragraphs_of`], excluding a trailing `range.end.paragraph` when the range ends
    /// at its byte 0 without entering its text ([`EditRange::ends_at_paragraph_start`]).
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::paragraphs_of`].
    pub fn formatted_paragraphs_of(&self, range: EditRange) -> Result<Vec<NodeKey>, Refusal> {
        let mut found = self.paragraphs_of(range)?;
        if range.ends_at_paragraph_start() && found.len() > 1 {
            found.pop();
        }
        Ok(found)
    }

    /// Whether `node` is one of the paragraphs of a story ([`Self::story_paragraphs`]), from `node` and the elements that hold it
    /// alone.
    pub(super) fn is_paragraph(&self, node: NodeKey) -> bool {
        self.holder_of(node)
            .is_some_and(|holder| self.is_paragraph_in(holder, node))
    }

    /// Whether `node` is a paragraph that the body `body` reads: a paragraph whose text reads,
    /// within `body` through elements that hold paragraphs.
    fn is_paragraph_in(&self, body: NodeKey, node: NodeKey) -> bool {
        if self.reading(node) != Reading::Paragraph {
            return false;
        }
        let part = self.part_of(node);
        let mut at = node;
        while let Some(parent) = part.parent(at) {
            if parent == body {
                return true;
            }
            if self.reading(parent) != Reading::Holder {
                return false;
            }
            at = parent;
        }
        false
    }

    /// The body of the main part (`w:body`): the first of its kind among the children of the
    /// root.
    pub(super) fn body(&self) -> Option<NodeKey> {
        body_of(self.main())
    }

    /// What `node` is to [`Self::paragraphs`] when the elements that hold it hold paragraphs.
    fn reading(&self, node: NodeKey) -> Reading {
        self.reading_in(node, self.markup())
    }

    /// [`Self::reading`] in the markup mode `mode`.
    fn reading_in(&self, node: NodeKey, mode: MarkupMode) -> Reading {
        let part = self.part_of(node);
        if part.name(node).is_none() || is_other_story(part, node) {
            return Reading::Neither;
        }
        if !part.is(node, W, "p") {
            return Reading::Holder;
        }
        if joins_next_in(part, node, mode) {
            Reading::Neither
        } else {
            Reading::Paragraph
        }
    }

    /// The last of [`Self::paragraphs`] at or within `node`, when the elements that hold it
    /// hold paragraphs.
    fn last_paragraph_of(&self, node: NodeKey) -> Option<NodeKey> {
        match self.reading(node) {
            Reading::Paragraph => return Some(node),
            Reading::Neither => return None,
            Reading::Holder => {}
        }
        let children: Vec<NodeKey> = self.part_of(node).children(node).collect();
        children
            .into_iter()
            .rev()
            .find_map(|child| self.last_paragraph_of(child))
    }

    /// The paragraph of [`Self::paragraphs`] right before `paragraph`, one of them, within
    /// `body`.
    fn previous_paragraph(&self, body: NodeKey, paragraph: NodeKey) -> Option<NodeKey> {
        let part = self.part_of(paragraph);
        let mut node = paragraph;
        while node != body {
            let parent = part.parent(node)?;
            let before: Vec<NodeKey> = part
                .children(parent)
                .take_while(|child| *child != node)
                .collect();
            let found = before
                .into_iter()
                .rev()
                .find_map(|child| self.last_paragraph_of(child));
            if found.is_some() {
                return found;
            }
            node = parent;
        }
        None
    }

    /// The table cell (`w:tc`) that holds `paragraph` most closely, if any.
    #[must_use]
    pub fn cell_of(&self, paragraph: NodeKey) -> Option<NodeKey> {
        let part = self.part_of(paragraph);
        let mut node = part.parent(paragraph)?;
        loop {
            if is_other_story(part, node) || part.is(node, W, "body") {
                return None;
            }
            if part.is(node, W, "tc") {
                return Some(node);
            }
            node = part.parent(node)?;
        }
    }

    /// The table (`w:tbl`) whose row holds the cell `cell`, if `cell` is a cell of a row.
    #[must_use]
    pub fn table_of(&self, cell: NodeKey) -> Option<NodeKey> {
        let part = self.part_of(cell);
        let row = part.parent(cell).filter(|row| part.is(*row, W, "tr"))?;
        part.parent(row).filter(|table| part.is(*table, W, "tbl"))
    }

    /// The place of the cell `cell` in its table: the index of its row among the table's rows
    /// and its own index among the cells of its row, each from 0; none when `cell` is not a
    /// cell of a row of a table.
    #[must_use]
    pub fn cell_index(&self, cell: NodeKey) -> Option<(usize, usize)> {
        let part = self.part_of(cell);
        let row = part.parent(cell).filter(|row| part.is(*row, W, "tr"))?;
        let table = part.parent(row).filter(|table| part.is(*table, W, "tbl"))?;
        let index = |parent: NodeKey, node: NodeKey, local: &str| {
            part.children(parent)
                .filter(|child| part.is(*child, W, local))
                .position(|child| child == node)
        };
        Some((index(table, row, "tr")?, index(row, cell, "tc")?))
    }

    /// How the table cell `cell` (`w:tc`) takes part in a vertical merge (`w:vMerge` of its
    /// properties): it starts one, goes on with the one of the cell above, or is in none. None
    /// when `cell` is no table cell.
    #[must_use]
    pub fn vertical_merge(&self, cell: NodeKey) -> Option<VerticalMerge> {
        (self.part_of(cell).is(cell, W, "tc")).then(|| self.reading_work(cell).vertical_merge(cell))
    }

    /// The turned direction of the text of the table cell `cell` (`w:textDirection` of its
    /// properties), as the cell draws it, for the choice that Word's Text Direction shows:
    /// none for upright text. None of the outer option when `cell` is no table cell.
    #[must_use]
    pub fn cell_text_direction(&self, cell: NodeKey) -> Option<Option<CellTextDirection>> {
        (self.part_of(cell).is(cell, W, "tc"))
            .then(|| self.reading_work(cell).cell_text_direction(cell))
    }

    /// The block of the cells of one table from the cell that holds `first` to the cell that
    /// holds `last` that `part` takes (**Cell block**): for [`TablePart::Cells`] the cells
    /// between the two, grown until every cell that they touch lies among them whole, across
    /// the columns of the grid that it spans and down the rows of its vertical merge; for
    /// [`TablePart::Rows`] the whole rows of the two, for [`TablePart::Columns`] their whole
    /// columns, and for [`TablePart::Table`] the whole table. When one of them lies in a table
    /// within a cell of the other's table, the cell of that table that holds it counts.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchElement`] when `first` or `last` lies in no table cell, and
    /// [`Refusal::AcrossContainers`] when no table holds both, as when they lie in two stories.
    pub fn cell_block(
        &self,
        first: NodeKey,
        last: NodeKey,
        part: TablePart,
    ) -> Result<CellBlock, Refusal> {
        if first.part() != last.part() {
            return Err(Refusal::AcrossContainers);
        }
        self.reading_work(first).cell_block(first, last, part)
    }

    /// Whether the paragraph `paragraph` stands in its story itself and holds text, tabs and
    /// line breaks alone, so that its text ([`Self::text`]) is all of its content: no field,
    /// hyperlink, note reference, comment, content control, symbol, equation, object or page
    /// break, no deleted content, and no end of a section.
    #[must_use]
    pub fn holds_plain_text(&self, paragraph: NodeKey) -> bool {
        let part = self.part_of(paragraph);
        let holder = self.holder_of(paragraph);
        if holder.is_none() || part.parent(paragraph) != holder {
            return false;
        }
        let mut stack: Vec<NodeKey> = part.children(paragraph).collect();
        while let Some(node) = stack.pop() {
            if part.name(node).is_none() {
                continue;
            }
            let named = |locals: &[&str]| locals.iter().any(|local| part.is(node, W, local));
            if part.is(node, W, "pPr") {
                if mark_deleted(part, paragraph) || w_child(part, node, "sectPr").is_some() {
                    return false;
                }
            } else if named(&["r", "ins"]) {
                stack.extend(part.children(node));
            } else if part.is(node, W, "br") {
                let kind = part.attribute(node, Some(W), "type");
                if kind.is_some_and(|kind| kind != "textWrapping") {
                    return false;
                }
            } else if !named(&PLAIN) {
                return false;
            }
        }
        true
    }

    /// The order of the places `first` and `second` in the text: by the order of their
    /// paragraphs in the part, and in one paragraph by their bytes and then their sides. Places
    /// of two parts are in the order in which the source read the parts, the main part first.
    #[must_use]
    pub fn order(&self, first: EditPosition, second: EditPosition) -> Ordering {
        if first.paragraph != second.paragraph {
            let parts = first.paragraph.part().cmp(&second.paragraph.part());
            if parts.is_ne() {
                return parts;
            }
            let part = self.part_of(first.paragraph);
            return path(part, first.paragraph).cmp(&path(part, second.paragraph));
        }
        let side = |affinity: Affinity| matches!(affinity, Affinity::After);
        first
            .offset
            .cmp(&second.offset)
            .then(side(first.affinity).cmp(&side(second.affinity)))
    }

    /// The range between the places `anchor` and `focus`, in either order.
    #[must_use]
    pub fn range_between(&self, anchor: EditPosition, focus: EditPosition) -> EditRange {
        if self.order(anchor, focus) == Ordering::Greater {
            EditRange::new(focus, anchor)
        } else {
            EditRange::new(anchor, focus)
        }
    }

    /// The place at the start of the text of the body's first paragraph.
    #[must_use]
    pub fn start(&self) -> Option<EditPosition> {
        self.start_within(self.body()?)
    }

    /// The place at the start of the text of the first paragraph within `holder`, the element
    /// of a story.
    pub(super) fn start_within(&self, holder: NodeKey) -> Option<EditPosition> {
        let first = ReadingOrder::within(self, holder, self.markup()).next()?;
        Some(EditPosition::new(first, 0, Affinity::After))
    }

    /// The range of the whole text of the body, from the start of its first paragraph to the
    /// end of its last.
    #[must_use]
    pub fn whole(&self) -> Option<EditRange> {
        self.whole_within(self.body()?)
    }

    /// The range of the whole text within `holder`, the element of a story.
    pub(super) fn whole_within(&self, holder: NodeKey) -> Option<EditRange> {
        let first = ReadingOrder::within(self, holder, self.markup()).next()?;
        let part = self.part_of(holder);
        let children: Vec<NodeKey> = part.children(holder).collect();
        let last = children
            .into_iter()
            .rev()
            .find_map(|child| self.last_paragraph_of(child))?;
        self.span_of(&[first, last])
    }

    /// The range from the start of the first of `paragraphs` to the end of the last.
    fn span_of(&self, paragraphs: &[NodeKey]) -> Option<EditRange> {
        let (first, last) = (*paragraphs.first()?, *paragraphs.last()?);
        let end = self.text(last).ok()?.text().len();
        Some(EditRange::new(
            EditPosition::new(first, 0, Affinity::After),
            EditPosition::new(last, end, Affinity::Before),
        ))
    }

    /// The paragraph whose text its story reads right before that of `paragraph`, in the same
    /// container: none for the first paragraph of the story or of a table cell, and for a
    /// paragraph right after a table.
    #[must_use]
    pub fn paragraph_before(&self, paragraph: NodeKey) -> Option<NodeKey> {
        let body = self.holder_of(paragraph)?;
        if !self.is_paragraph_in(body, paragraph) {
            return None;
        }
        let before = self.previous_paragraph(body, paragraph)?;
        self.adjacent(before, paragraph).then_some(before)
    }

    /// The paragraph whose text its story reads right after that of `paragraph`, in the same
    /// container: none for the last paragraph of the story or of a table cell, and for a
    /// paragraph right before a table.
    #[must_use]
    pub fn paragraph_after(&self, paragraph: NodeKey) -> Option<NodeKey> {
        let body = self.holder_of(paragraph)?;
        if !self.is_paragraph_in(body, paragraph) {
            return None;
        }
        let after = ReadingOrder::after(self, body, paragraph)?.next()?;
        self.adjacent(paragraph, after).then_some(after)
    }

    /// Whether the paragraphs `first` and `second`, one right after the other in reading order,
    /// stand in one container: a table between them would put its own paragraphs between them.
    fn adjacent(&self, first: NodeKey, second: NodeKey) -> bool {
        self.cell_of(first) == self.cell_of(second)
    }

    /// The range of the whole text of the table cell `cell`, from the start of its first
    /// paragraph to the end of its last.
    #[must_use]
    pub fn cell_contents(&self, cell: NodeKey) -> Option<EditRange> {
        let paragraphs = self.paragraphs_in(cell);
        self.span_of(&paragraphs)
    }

    /// The cell after `cell` in its table, in the order of its rows, as the Tab key moves:
    /// none in the table's last cell.
    #[must_use]
    pub fn next_cell(&self, cell: NodeKey) -> Option<NodeKey> {
        let cells = self.cells_beside(cell)?;
        let at = cells.iter().position(|own| *own == cell)?;
        cells.get(at + 1).copied()
    }

    /// The cell before `cell` in its table, as Shift+Tab moves: none in the table's first cell.
    #[must_use]
    pub fn previous_cell(&self, cell: NodeKey) -> Option<NodeKey> {
        let cells = self.cells_beside(cell)?;
        let at = cells.iter().position(|own| *own == cell)?;
        cells.get(at.checked_sub(1)?).copied()
    }

    /// The cells of the table of `cell`, row after row, without those of tables within them.
    fn cells_beside(&self, cell: NodeKey) -> Option<Vec<NodeKey>> {
        let part = self.part_of(cell);
        let row = part.parent(cell)?;
        let table = part.parent(row)?;
        Some(
            part.children(table)
                .filter(|row| part.is(*row, W, "tr"))
                .flat_map(|row| part.children(row).filter(|cell| part.is(*cell, W, "tc")))
                .collect(),
        )
    }

    /// The list of the paragraph's own list reference (`w:pPr/w:numPr`) at its level: none
    /// when it has none or names the list `0`, which takes it out of a list.
    #[must_use]
    pub fn own_list(&self, paragraph: NodeKey) -> Option<ListPlace> {
        let part = self.part_of(paragraph);
        let reference =
            own_properties(part, paragraph).and_then(|pr| w_child(part, pr, "numPr"))?;
        let value = |local: &str| {
            w_child(part, reference, local)
                .and_then(|child| part.attribute(child, Some(W), "val"))
                .and_then(|value| value.trim().parse::<u32>().ok())
        };
        let list = value("numId").filter(|list| *list != 0)?;
        let level = value("ilvl").and_then(|level| u8::try_from(level).ok());
        Some(ListPlace::new(list, level.unwrap_or(0)))
    }

    /// The paragraph's own indent of its start side in twips, and of its first line
    /// (`w:pPr/w:ind`), each none when the paragraph does not set it.
    #[must_use]
    pub fn own_indents(&self, paragraph: NodeKey) -> (Option<i32>, Option<FirstLine>) {
        let part = self.part_of(paragraph);
        let Some(indent) = own_properties(part, paragraph).and_then(|pr| w_child(part, pr, "ind"))
        else {
            return (None, None);
        };
        let twips = |local: &str| {
            part.attribute(indent, Some(W), local)
                .and_then(|value| value.trim().parse::<i32>().ok())
        };
        let start = twips("start").or_else(|| twips("left"));
        let unsigned = |local: &str| twips(local).and_then(|value| u32::try_from(value).ok());
        let first = unsigned("hanging")
            .map(FirstLine::Hanging)
            .or_else(|| unsigned("firstLine").map(FirstLine::Indent));
        (start, first)
    }
}

/// The paragraph's own properties (`w:pPr`).
fn own_properties(part: &XmlPart, paragraph: NodeKey) -> Option<NodeKey> {
    w_child(part, paragraph, "pPr")
}

/// The place of `node` in the part's tree: the index of each element from the top among its
/// siblings, which orders nodes as the document does.
pub(super) fn path(part: &XmlPart, node: NodeKey) -> Vec<usize> {
    let mut indexes = Vec::new();
    let mut at = node;
    while let Some(parent) = part.parent(at) {
        indexes.push(
            part.children(parent)
                .position(|child| child == at)
                .unwrap_or(0),
        );
        at = parent;
    }
    indexes.reverse();
    indexes
}
