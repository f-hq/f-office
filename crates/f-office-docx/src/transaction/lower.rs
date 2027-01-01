//! The edits of a transaction on the XML of a version of a document's main part: the text of a
//! `w:t` element replaced in its bytes, tabs and breaks written as elements, the runs and the
//! containers of runs split at a place, paragraphs split and joined, and what a deleted range
//! holds removed or kept at its place. Each edit records what it changed and how it moved the
//! places of the text; a refused edit leaves the transaction to be dropped whole.

mod captions;
pub(super) mod clipboard;
mod comments;
pub(super) mod definitions;
mod elements;
pub(crate) mod fields;
mod focus;
pub(super) mod format;
mod groups;
pub(super) mod lists;
mod merge_look;
pub(super) mod moves;
pub(crate) mod numbers;
mod object_layouts;
mod object_parts;
mod objects;
pub(crate) mod order;
pub(crate) mod people;
pub(crate) mod picture;
mod picture_look;
mod records;
pub(crate) mod review;
mod reviewing;
mod revise;
pub(crate) mod revisions;
pub(crate) mod rewrite;
pub(super) mod rich;
pub(crate) mod settings;
mod shapes;
pub(super) mod shared_definitions;
pub(super) mod stories;
pub(super) mod table;
pub(crate) mod tags;
mod text_fields;
pub(crate) mod toc;
mod tracked;

use records::Recorded;

use std::ops::Range;

use f_office_xml::{NodeKey, XmlPart, escaped};

use super::markup::{
    check_no_paragraph_break, check_removable, check_unlocked, index_in_parent, is_marker,
    is_paragraph, mark_deleted, markers_within, needs_preserve, next_block, previous_block,
    w_child, w_name,
};
use super::shown::{Display, reader_of, showing_all};
use super::text_fields::fields_of;
use super::{
    BlockChange, CellDeletion, ChangeSet, Edit, EditDefinitions, EditPosition, EditRange,
    PositionMap, Refusal, SourceParts, TextChange,
};
use crate::ns::{W, W14, XML};
use crate::revisions::MarkupMode;
use crate::text_source::{Affinity, Changes, Piece, SourcePosition, Stop, TextSourceMap};
use crate::transaction::Formats;
use moves::Unmarked;
use numbers::NextNumbers;

/// A transaction at work on its copy of the version. Each edit works on the part whose story its
/// places name, which [`Work::focus`] makes the part at work.
pub(super) struct Work<'d> {
    /// The part at work: the main part, or the part of another story.
    part: XmlPart,
    /// The main part while another part is at work.
    main: Option<XmlPart>,
    /// The main part before the transaction.
    before: XmlPart,
    /// The number of the changes of the text and of the blocks that the copies of the text boxes
    /// followed ([`Work::follow_text_boxes`]).
    followed: (usize, usize),
    /// The other parts of the source in the transaction's version.
    parts: SourceParts,
    markup_mode: MarkupMode,
    definitions: &'d EditDefinitions,
    numbers: NextNumbers,
    changes: ChangeSet,
    positions: PositionMap,
    selection: Option<EditRange>,
    /// The revision author of the source, if one is set.
    author: Option<&'d str>,
    /// The revision date of the source, if one is set.
    date: Option<&'d str>,
    /// Whether the transaction's version tracks its changes.
    tracking: bool,
    /// Whether the transaction tracks its edits whatever its version's switch says (**Own
    /// tracking**).
    own_tracking: bool,
    /// The first ID of the lists and the abstract lists that the edits add, when they take IDs
    /// of the source's own.
    first_list_id: Option<u32>,
    /// The styles, the numbering and the theme of the source, with which it reads the look of
    /// its text; none for a transaction that only reads.
    formats: Option<&'d Formats>,
    /// Whether the transaction comes from outside the editing, whose edits are never tracked.
    outside: bool,
    /// What the edits did to the halves of moves of the part at work.
    half_moves: Unmarked,
    /// How the source shows its text, for a transaction from outside the editing whose places
    /// are those of the shown text while the source shows another.
    display: Option<Display>,
}

/// What a finished transaction did.
pub(super) struct Done {
    pub(super) changes: ChangeSet,
    pub(super) positions: PositionMap,
    pub(super) selection: Option<EditRange>,
    pub(super) numbers: NextNumbers,
    /// Whether the version after the transaction tracks its changes.
    pub(super) tracking: bool,
}

/// Whether the edit `edit` is one that a document that tracks its changes records as a tracked
/// change: every edit but the definition of a style, a new header or footer, the edit of a
/// definition of the styles or the numbering part, the switch of tracked changes, the review of
/// tracked changes, the edits of comments and the edits of the look of a drawing, which Word
/// records no change of.
const fn is_tracked(edit: &Edit) -> bool {
    !lays_out(edit)
        && !matches!(
            edit,
            Edit::AddStyle { .. }
                | Edit::SetDefinition { .. }
                | Edit::SetTrackRevisions { .. }
                | Edit::InsertHeader { .. }
                | Edit::InsertFooter { .. }
                | Edit::RemoveHeader { .. }
                | Edit::RemoveFooter { .. }
                | Edit::SetOwnFirstPage { .. }
                | Edit::SetEvenAndOddHeaders { .. }
                | Edit::AcceptRevisions { .. }
                | Edit::RejectRevisions { .. }
                | Edit::ReviewAll { .. }
                | Edit::CommentOnRevision { .. }
                | Edit::AddComment { .. }
                | Edit::ReplyToComment { .. }
                | Edit::SetCommentParagraphId { .. }
                | Edit::ResolveComment { .. }
                | Edit::DeleteComment { .. }
                | Edit::MoveComment { .. }
                | Edit::SetRevisions { .. }
                | Edit::SetField { .. }
                | Edit::ResizeObject { .. }
                | Edit::RotateObject { .. }
                | Edit::SetObjectWrap { .. }
                | Edit::CropPicture { .. }
                | Edit::ReorderObject { .. }
                | Edit::SetAltText { .. }
                | Edit::ReplacePicture { .. }
                | Edit::InsertFloating { .. }
                | Edit::RemoveFloating { .. }
                | Edit::SetPictureFiles { .. }
                | Edit::SetObjectPart { .. }
        )
}

/// Whether the edit `edit` changes the layout or the look of drawings or their groups.
const fn lays_out(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::SetWrapPoints { .. }
            | Edit::SetObjectPosition { .. }
            | Edit::SetTextWrapping { .. }
            | Edit::KeepAspect { .. }
            | Edit::SetPictureStyle { .. }
            | Edit::SetPictureBorder { .. }
            | Edit::GroupObjects { .. }
            | Edit::UngroupObject { .. }
    )
}

/// Whether the edit `edit` has a tracked form, which it takes while the document tracks its
/// changes.
const fn has_tracked_form(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::ReplaceText { .. }
            | Edit::ReplaceParagraphs { .. }
            | Edit::SplitParagraph { .. }
            | Edit::MergeParagraphs { .. }
            | Edit::SetRunProperties { .. }
            | Edit::ClearRunProperties { .. }
            | Edit::SetMarkProperties { .. }
            | Edit::SetParagraphProperties { .. }
            | Edit::ClearParagraphProperties { .. }
            | Edit::CopyFormatting { .. }
            | Edit::SetList { .. }
            | Edit::ChangeListLevel { .. }
            | Edit::NewList { .. }
            | Edit::InsertFootnote { .. }
            | Edit::InsertEndnote { .. }
            | Edit::InsertPicture { .. }
            | Edit::InsertShape { .. }
            | Edit::InsertCaption { .. }
            | Edit::MoveObject { .. }
            | Edit::DeleteObject { .. }
            | Edit::Paste { .. }
            | Edit::InsertTable { .. }
            | Edit::InsertRows { .. }
            | Edit::DeleteRows { .. }
            | Edit::DeleteTable { .. }
            | Edit::DeleteCells {
                deletion: CellDeletion::EntireRows,
                ..
            }
            | Edit::FinishMove { .. }
    )
}

/// Whether the edit `edit` can change a version that tracks its changes: it is not tracked, or
/// it has a tracked form.
pub(super) const fn runs_while_tracking(edit: &Edit) -> bool {
    !is_tracked(edit) || has_tracked_form(edit)
}

/// Whether the edit `edit` writes a comment of the revision author.
const fn writes_comment(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::AddComment { .. } | Edit::CommentOnRevision { .. } | Edit::ReplyToComment { .. }
    )
}

/// The text of the paragraph `paragraph` of `part` in the markup mode `markup`.
pub(super) fn text_map(
    part: &XmlPart,
    paragraph: NodeKey,
    markup: MarkupMode,
) -> Result<TextSourceMap, Refusal> {
    if !is_paragraph(part, paragraph) || (joins(markup) && joins_next(part, paragraph)) {
        return Err(Refusal::NoSuchParagraph);
    }
    let segments = segments(part, paragraph, markup);
    TextSourceMap::of_segments(part, &segments, markup).ok_or(Refusal::NoSuchParagraph)
}

/// Whether the reader joins paragraphs whose marks are deleted in `markup`.
fn joins(markup: MarkupMode) -> bool {
    Changes::of(markup) == Changes::Accepted
}

/// Whether the paragraph `paragraph` gives its content to the next one: its mark is deleted
/// and the next block is a paragraph.
fn joins_next(part: &XmlPart, paragraph: NodeKey) -> bool {
    mark_deleted(part, paragraph)
        && next_block(part, paragraph).is_some_and(|next| part.is(next, W, "p"))
}

/// Whether the paragraph `paragraph` gives its content to the next one in `markup`, which then
/// reads it.
pub(super) fn joins_next_in(part: &XmlPart, paragraph: NodeKey, markup: MarkupMode) -> bool {
    joins(markup) && joins_next(part, paragraph)
}

/// The paragraphs whose content the paragraph `paragraph` reads, in order, itself the last:
/// the paragraphs right before it whose deleted marks join them to it, in `markup`.
pub(super) fn segments(part: &XmlPart, paragraph: NodeKey, markup: MarkupMode) -> Vec<NodeKey> {
    let mut found = vec![paragraph];
    if joins(markup) {
        let mut at = previous_block(part, paragraph);
        while let Some(before) =
            at.filter(|node| part.is(*node, W, "p") && mark_deleted(part, *node))
        {
            found.push(before);
            at = previous_block(part, before);
        }
    }
    found.reverse();
    found
}

/// Whether the paragraph of `map` holds no text and no element that stands in its text.
fn is_empty(map: &TextSourceMap) -> bool {
    map.text().is_empty() && map.walk().stops.is_empty()
}

/// The piece of `map` that holds the text node `node`, with its index.
fn piece_of(map: &TextSourceMap, node: NodeKey) -> Result<(usize, &Piece<NodeKey>), Refusal> {
    map.walk()
        .pieces
        .iter()
        .enumerate()
        .find(|(index, _)| map.piece_nodes(*index).iter().any(|(key, _)| *key == node))
        .ok_or(Refusal::OffText)
}

/// The piece `index` of `map`.
fn piece(map: &TextSourceMap, index: usize) -> Result<&Piece<NodeKey>, Refusal> {
    map.walk().pieces.get(index).ok_or(Refusal::OffText)
}

/// The first of the keys `keys` of new nodes.
fn first_key(keys: &[NodeKey]) -> Result<NodeKey, Refusal> {
    keys.first()
        .copied()
        .ok_or(Refusal::Xml(f_office_xml::Error::NoSuchNode))
}

/// Checks that `range` lies in the text of `map` on boundaries of its characters.
fn check_range(map: &TextSourceMap, range: &Range<usize>) -> Result<(), Refusal> {
    let text = map.text();
    if range.start > range.end {
        return Err(Refusal::Backward);
    }
    if range.end > text.len()
        || !text.is_char_boundary(range.start)
        || !text.is_char_boundary(range.end)
    {
        return Err(Refusal::OffText);
    }
    Ok(())
}

/// A `w:t` element `name` that holds `text`, with `xml:space="preserve"` where its text needs it
/// to read as it is.
fn text_element(name: &str, text: &str) -> String {
    let space = if needs_preserve(text) || text.contains('\t') {
        " xml:space=\"preserve\""
    } else {
        ""
    };
    format!("<{name}{space}>{}</{name}>", escaped(text))
}

/// One part of the text of an edit: text, a tab or a break.
#[derive(Clone, Copy)]
enum Inserted<'t> {
    Text(&'t str),
    Element(&'static str),
}

impl Inserted<'_> {
    /// The bytes that it takes in a paragraph's text.
    const fn len(self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Element(_) => 1,
        }
    }
}

/// The parts of `text`: its text between tabs and line feeds, each tab and each line feed.
fn inserted_parts(text: &str) -> Vec<Inserted<'_>> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (at, ch) in text.match_indices(['\t', '\n']) {
        if start < at {
            parts.push(Inserted::Text(&text[start..at]));
        }
        parts.push(Inserted::Element(if ch == "\t" { "tab" } else { "br" }));
        start = at + 1;
    }
    if start < text.len() {
        parts.push(Inserted::Text(&text[start..]));
    }
    parts
}

/// The elements of a paragraph that hold its properties, which stand before its content and
/// which a split element copies.
const PROPERTIES: [&str; 6] = [
    "rPr",
    "pPr",
    "sdtPr",
    "sdtEndPr",
    "smartTagPr",
    "customXmlPr",
];

/// The elements that hold runs which an edit may split in two, each half with the element's
/// attributes and properties.
const SPLITTABLE: [&str; 9] = [
    "r",
    "hyperlink",
    "smartTag",
    "customXml",
    "ins",
    "del",
    "moveTo",
    "moveFrom",
    "dir",
];

/// The elements that hold runs and go when an edit leaves them without content.
const EMPTIED: [&str; 10] = [
    "r",
    "hyperlink",
    "smartTag",
    "customXml",
    "ins",
    "del",
    "moveTo",
    "moveFrom",
    "fldSimple",
    "dir",
];

/// The elements of a paragraph's mark properties that a run's properties do not hold: the
/// tracked changes of the mark and the record of its earlier properties.
const MARK_ONLY: [&str; 5] = ["ins", "del", "moveFrom", "moveTo", "rPrChange"];

/// The elements that a deleted range removes where it holds them, though they take no text of
/// the paragraph: pictures and other objects, symbols and hyphens.
const REMOVED_STOPS: [&str; 5] = [
    "w:drawing",
    "w:object",
    "w:sym",
    "w:noBreakHyphen",
    "w:softHyphen",
];

/// The run properties that the mark of a new paragraph takes from the place where a split
/// ends the paragraph before it.
#[derive(Clone, Copy, Debug)]
enum CaretMark {
    /// No run holds the place: the mark keeps the properties of the paragraph's mark.
    Kept,
    /// A run holds the place: the mark takes the run's properties, or none for `None`.
    Run(Option<NodeKey>),
}

/// What a deletion of a range of a paragraph's text changes, found before it changes anything.
struct Deletion {
    /// Each piece of text that the range takes text of, with the bytes of its text.
    texts: Vec<(usize, Range<usize>)>,
    /// The elements that it removes.
    removed: Vec<NodeKey>,
}

impl Deletion {
    fn of(part: &XmlPart, map: &TextSourceMap, range: &Range<usize>) -> Self {
        let walk = map.walk();
        let texts = walk
            .pieces
            .iter()
            .enumerate()
            .filter_map(|(index, piece)| {
                let start = range.start.max(piece.start);
                let end = range.end.min(piece.end());
                (start < end).then(|| (index, start - piece.start..end - piece.start))
            })
            .collect();
        let mut removed: Vec<NodeKey> = walk
            .stops
            .iter()
            .filter(|stop| !part.is(stop.node, W, "t"))
            .filter(|stop| {
                let whole =
                    stop.width > 0 && range.start <= stop.at && stop.at + stop.width <= range.end;
                let inside = range.start < stop.at && stop.at < range.end;
                whole || (inside && REMOVED_STOPS.contains(&stop.element))
            })
            .map(|stop| stop.node)
            .collect();
        for node in whole_fields(part, map, range) {
            if !removed.contains(&node) {
                removed.push(node);
            }
        }
        Self { texts, removed }
    }
}

/// The marks and codes of the fields that lie whole in `range` of the text of `map`, whose
/// results the range takes: a deleted field goes with its code.
fn whole_fields(part: &XmlPart, map: &TextSourceMap, range: &Range<usize>) -> Vec<NodeKey> {
    fields(part, &map.walk().stops)
        .into_iter()
        .filter(|field| holds(range, field))
        .flatten()
        .map(|stop| stop.node)
        .filter(|node| part.is(*node, W, "fldChar") || part.is(*node, W, "instrText"))
        .collect()
}

/// The stops of each complex field among `stops`, from its begin mark to its end mark, with
/// the stops of the fields nested in it.
fn fields<'s>(part: &XmlPart, stops: &'s [Stop<NodeKey>]) -> Vec<&'s [Stop<NodeKey>]> {
    let mut open = Vec::new();
    let mut found = Vec::new();
    for (index, stop) in stops.iter().enumerate() {
        match part.attribute(stop.node, Some(W), "fldCharType") {
            Some("begin") => open.push(index),
            Some("end") => found.extend(open.pop().and_then(|begin| stops.get(begin..=index))),
            _ => {}
        }
    }
    found
}

/// Whether `range` holds the field of the stops `field` whole, and some of its result.
fn holds(range: &Range<usize>, field: &[Stop<NodeKey>]) -> bool {
    let (Some(begin), Some(end)) = (field.first(), field.last()) else {
        return false;
    };
    range.start <= begin.at && end.at <= range.end && begin.at < range.end && range.start < end.at
}

impl<'d> Work<'d> {
    /// The transaction on a copy of the version of `part` and `parts`, which tracks its
    /// changes when `tracking`.
    pub(super) fn new(
        (part, parts): (XmlPart, SourceParts),
        (markup, definitions): (MarkupMode, &'d EditDefinitions),
        numbers: NextNumbers,
        tracking: bool,
    ) -> Self {
        Self {
            before: part.clone(),
            followed: (0, 0),
            part,
            main: None,
            parts,
            markup_mode: markup,
            definitions,
            numbers,
            changes: ChangeSet::new(),
            positions: PositionMap::default(),
            selection: None,
            author: None,
            date: None,
            tracking,
            own_tracking: false,
            first_list_id: None,
            formats: None,
            outside: false,
            half_moves: Unmarked::default(),
            display: None,
        }
    }

    /// The transaction, whose tracked changes record the revision author `author` and the
    /// revision date `date`.
    pub(super) fn with_author(self, author: Option<&'d str>, date: Option<&'d str>) -> Self {
        Self {
            author,
            date,
            ..self
        }
    }

    /// The transaction, which reads the look of the text with `formats`.
    pub(super) fn with_formats(self, formats: &'d Formats) -> Self {
        Self {
            formats: Some(formats),
            ..self
        }
    }

    /// The transaction, whose edits are never tracked when it comes from `outside` the editing,
    /// and whose places are then those of the shown text, whatever the source shows.
    pub(super) fn with_outside(self, outside: bool) -> Self {
        let display = outside
            .then(|| Display::of((&self.part, &self.parts), self.markup_mode))
            .flatten();
        let markup_mode = if display.is_some() {
            showing_all(self.markup_mode)
        } else {
            self.markup_mode
        };
        Self {
            markup_mode,
            outside,
            display,
            ..self
        }
    }

    /// The transaction, which tracks its edits whatever its version's switch says while
    /// `own_tracking` (**Own tracking**).
    pub(super) fn with_own_tracking(self, own_tracking: bool) -> Self {
        Self {
            own_tracking,
            ..self
        }
    }

    /// The transaction, whose new lists and abstract lists take the lowest free IDs from
    /// `first_list_id` on when it gives one.
    pub(super) fn with_first_list_id(self, first_list_id: Option<u32>) -> Self {
        Self {
            first_list_id,
            ..self
        }
    }

    /// Whether the edits of the transaction become tracked changes: its version tracks its
    /// changes, or the writer tracks their own edits, and it comes from the editing.
    const fn tracks(&self) -> bool {
        !self.outside && (self.tracking || self.own_tracking)
    }

    /// Checks that the edit `edit` may change the source as the source tracks its changes or
    /// not: an edit of the content of a version that tracks its changes needs a revision
    /// author, and a tracked form.
    fn check_tracking(&self, edit: &Edit) -> Result<(), Refusal> {
        if !self.tracks() || !is_tracked(edit) {
            return Ok(());
        }
        self.revision_author()?;
        if has_tracked_form(edit) {
            Ok(())
        } else {
            Err(Refusal::UntrackedEdit)
        }
    }

    /// Ends the transaction: the copies of the text boxes follow them, and each note without a
    /// reference and each new header or footer without a section goes.
    pub(super) fn finish(mut self) -> Result<(XmlPart, SourceParts, Done), Refusal> {
        self.leave_focus()?;
        self.follow_text_boxes()?;
        let before = self.before.clone();
        self.drop_unreferenced_notes(&before)?;
        self.drop_unnamed_margins(&before)?;
        self.changes.parts = self.parts.take_touched();
        if let Some(display) = self.display.take() {
            let parts = (&self.part, &self.parts);
            self.positions = display.show(parts, &mut self.changes, &self.positions);
            self.selection = None;
        }
        Ok((
            self.part,
            self.parts,
            Done {
                changes: self.changes,
                positions: self.positions,
                selection: self.selection,
                numbers: self.numbers,
                tracking: self.tracking,
            },
        ))
    }

    /// Makes one edit, its places found where the earlier edits of the transaction moved them.
    /// An edit that moves no text, such as a style definition, a table's sizes and borders or
    /// the switch of tracked changes, leaves the selection where the edits before left it.
    pub(super) fn edit(&mut self, edit: &Edit) -> Result<(), Refusal> {
        self.enter_story_of(edit)?;
        self.check_tracking(edit)?;
        if writes_comment(edit) || (self.tracks() && has_tracked_form(edit)) {
            self.name_author()?;
        }
        if let Some(selection) = self.lower(edit)? {
            self.selection = Some(selection);
        }
        Ok(())
    }

    /// Makes one edit and gives the selection after it: none when it moves no text.
    fn lower(&mut self, edit: &Edit) -> Result<Option<EditRange>, Refusal> {
        match edit {
            Edit::ReplaceText { .. }
            | Edit::ReplaceParagraphs { .. }
            | Edit::SplitParagraph { .. }
            | Edit::MergeParagraphs { .. } => {
                (self.edit_text(edit)).map(|at| Some(EditRange::caret(at)))
            }
            Edit::SetRunProperties { .. }
            | Edit::ClearRunProperties { .. }
            | Edit::SetParagraphProperties { .. }
            | Edit::ClearParagraphProperties { .. }
            | Edit::CopyFormatting { .. } => self.format(edit).map(Some),
            Edit::SetMarkProperties {
                paragraph,
                properties,
            } => self.format_mark(*paragraph, properties).map(|()| None),
            Edit::AddStyle { style } => self.add_style(*style).map(|()| None),
            Edit::SetDefinition { key, xml } => {
                self.set_definition(key, xml.as_deref()).map(|()| None)
            }
            Edit::SetList { .. } | Edit::ChangeListLevel { .. } | Edit::NewList { .. } => {
                self.list(edit).map(Some)
            }
            Edit::InsertTable { .. }
            | Edit::InsertRows { .. }
            | Edit::InsertColumns { .. }
            | Edit::DeleteRows { .. }
            | Edit::DeleteColumns { .. }
            | Edit::DeleteTable { .. }
            | Edit::SetCellProperties { .. }
            | Edit::MergeCells { .. }
            | Edit::SplitCells { .. }
            | Edit::DeleteCells { .. }
            | Edit::SplitTable { .. }
            | Edit::SetHeaderRows { .. } => self.table(edit).map(Some),
            Edit::ResizeTableColumn { .. }
            | Edit::ResizeTableRow { .. }
            | Edit::SetCellSize { .. }
            | Edit::SetCellBorders { .. }
            | Edit::DistributeColumns { .. }
            | Edit::FitTable { .. }
            | Edit::ResizeTable { .. }
            | Edit::MoveTable { .. } => self.table_look(edit).map(|()| None),
            Edit::InsertBreak { .. }
            | Edit::SetHyperlink { .. }
            | Edit::RemoveHyperlink { .. }
            | Edit::InsertPicture { .. }
            | Edit::SetSectionProperties { .. } => self.rich(edit).map(Some),
            Edit::InsertHeader { .. }
            | Edit::InsertFooter { .. }
            | Edit::RemoveHeader { .. }
            | Edit::RemoveFooter { .. }
            | Edit::SetOwnFirstPage { .. }
            | Edit::InsertFootnote { .. }
            | Edit::InsertEndnote { .. } => self.make_story(edit).map(Some),
            Edit::SetEvenAndOddHeaders { on } => self.set_even_pages(*on).map(|()| None),
            Edit::ResizeObject { .. }
            | Edit::RotateObject { .. }
            | Edit::MoveObject { .. }
            | Edit::SetObjectWrap { .. }
            | Edit::CropPicture { .. }
            | Edit::ReorderObject { .. }
            | Edit::SetAltText { .. }
            | Edit::ReplacePicture { .. }
            | Edit::SetWrapPoints { .. }
            | Edit::SetObjectPosition { .. }
            | Edit::SetTextWrapping { .. }
            | Edit::KeepAspect { .. }
            | Edit::SetPictureStyle { .. }
            | Edit::SetPictureBorder { .. }
            | Edit::GroupObjects { .. }
            | Edit::UngroupObject { .. }
            | Edit::DeleteObject { .. } => self.object(edit).map(|()| None),
            Edit::SetField { .. } | Edit::InsertShape { .. } | Edit::InsertCaption { .. } => {
                self.insert_drawn(edit)
            }
            Edit::Paste { .. } | Edit::FinishMove { .. } => self.clipboard(edit).map(Some),
            Edit::SetPropertyElement { .. }
            | Edit::SetPropertyRevision { .. }
            | Edit::SetGridColumns { .. }
            | Edit::SetRowGrid { .. }
            | Edit::InsertObject { .. } => self.elements(edit),
            Edit::InsertFloating { .. }
            | Edit::RemoveFloating { .. }
            | Edit::SetPictureFiles { .. }
            | Edit::SetObjectPart { .. } => self.shared_object(edit).map(|()| None),
            Edit::SetTrackRevisions { .. }
            | Edit::AcceptRevisions { .. }
            | Edit::RejectRevisions { .. }
            | Edit::ReviewAll { .. }
            | Edit::SetRevisions { .. } => self.revise(edit),
            Edit::CommentOnRevision { .. }
            | Edit::AddComment { .. }
            | Edit::ReplyToComment { .. }
            | Edit::SetCommentParagraphId { .. }
            | Edit::ResolveComment { .. }
            | Edit::MoveComment { .. }
            | Edit::DeleteComment { .. } => self.comment(edit).map(|()| None),
        }
    }

    /// Makes one edit of the clipboard: a paste, or the end of a move of text. Gives the range of
    /// the new text.
    fn clipboard(&mut self, edit: &Edit) -> Result<EditRange, Refusal> {
        match edit {
            Edit::Paste {
                range,
                fragment,
                format,
            } => {
                let range = self.positions.map_range(*range);
                self.paste(range, fragment, *format)
            }
            Edit::FinishMove { from, to } => self.finish_move(*from, *to),
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// Makes one edit that draws a shape, writes a caption or makes text the result of a field, and
    /// gives the caret in a new text.
    fn insert_drawn(&mut self, edit: &Edit) -> Result<Option<EditRange>, Refusal> {
        match edit {
            Edit::InsertShape { at, shape } => self.insert_shape(*at, shape),
            Edit::InsertCaption { caption } => self.insert_caption(caption).map(Some),
            Edit::SetField { range, instruction } => {
                let range = self.positions.map_range(*range);
                self.set_field(range, instruction.as_deref()).map(|()| None)
            }
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// Makes one edit of the tracked changes: tracking on or off, a review of a range or of the
    /// whole document, and the tracked changes that hold a range. Gives the range over the same
    /// text after the review of a range, and no selection after the others.
    fn revise(&mut self, edit: &Edit) -> Result<Option<EditRange>, Refusal> {
        match edit {
            Edit::SetTrackRevisions { on } => self.set_track_revisions(*on).map(|()| None),
            Edit::AcceptRevisions { range, scope } | Edit::RejectRevisions { range, scope } => {
                let accept = matches!(edit, Edit::AcceptRevisions { .. });
                let range = self.positions.map_range(*range);
                self.review_range(range, *scope, accept).map(Some)
            }
            Edit::ReviewAll { author, accept } => {
                self.review_all(author.as_deref(), *accept).map(|()| None)
            }
            Edit::SetRevisions {
                range,
                inserted,
                deleted,
            } => {
                let range = self.positions.map_range(*range);
                self.set_revisions(range, inserted.as_ref(), deleted.as_ref())
                    .map(|()| None)
            }
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// Makes one edit of the text and its paragraphs, and gives the caret after it.
    fn edit_text(&mut self, edit: &Edit) -> Result<EditPosition, Refusal> {
        match edit {
            Edit::ReplaceText { range, text } => {
                let range = self.positions.map_range(*range);
                if self.tracks() {
                    self.replace_tracked(range, text)
                } else {
                    self.replace(range, text)
                }
            }
            Edit::ReplaceParagraphs { range, paragraphs } => {
                let range = self.positions.map_range(*range);
                self.replace_paragraphs(range, paragraphs)
            }
            Edit::SplitParagraph { at } => {
                let at = self.positions.map(*at);
                self.split(at)
            }
            Edit::MergeParagraphs { first, second } => self.merge(*first, *second),
            _ => Err(Refusal::NoSuchParagraph),
        }
    }

    fn text_map(&self, paragraph: NodeKey) -> Result<TextSourceMap, Refusal> {
        text_map(&self.part, paragraph, self.markup_mode)
    }

    /// Records that the bytes `range` of the text of `paragraph` gave way to `inserted` bytes.
    fn text_changed(&mut self, paragraph: NodeKey, range: Range<usize>, inserted: usize) {
        self.positions.replaced(paragraph, range.clone(), inserted);
        self.changes.text.push(TextChange {
            paragraph,
            range,
            inserted,
        });
        self.changes
            .record(BlockChange::Changed { node: paragraph });
    }

    /// Removes `node` from its parent.
    fn remove(&mut self, node: NodeKey) -> Result<(), Refusal> {
        let parent = self.part.parent(node).ok_or(Refusal::NoSuchParagraph)?;
        let index = index_in_parent(&self.part, node).ok_or(Refusal::NoSuchParagraph)?;
        self.part.replace_children(parent, index..index + 1, "")?;
        Ok(())
    }

    /// Puts `text` in place of the text of `range`. New text takes the place of the first
    /// character that it replaces, with that character's run, before the range goes.
    fn replace(&mut self, range: EditRange, text: &str) -> Result<EditPosition, Refusal> {
        check_no_paragraph_break(text)?;
        let EditRange { start, end } = range;
        let one = start.paragraph == end.paragraph;
        if one && start.offset > end.offset {
            return Err(Refusal::Backward);
        }
        let collapsed = one && start.offset == end.offset;
        let affinity = if collapsed {
            start.affinity
        } else {
            Affinity::After
        };
        let caret = self.insert(EditPosition { affinity, ..start }, text)?;
        if collapsed {
            return Ok(caret);
        }
        let from = start.offset + text.len();
        if one {
            self.delete_in(start.paragraph, from..end.offset + text.len())?;
        } else {
            self.delete_across((start.paragraph, from), (end.paragraph, end.offset))?;
        }
        Ok(caret)
    }

    /// Puts the text `paragraphs` in place of the text of `range`, with a paragraph's end
    /// between each two of them: all of the text first, as one replacement, and then the ends
    /// from the last to the first, so that the paragraph where the range starts keeps its
    /// identity. The new ends look like the new text, and the end after it keeps its look.
    fn replace_paragraphs(
        &mut self,
        range: EditRange,
        paragraphs: &[String],
    ) -> Result<EditPosition, Refusal> {
        for text in paragraphs {
            check_no_paragraph_break(text)?;
        }
        let text = paragraphs.concat();
        let caret = if self.tracks() {
            self.replace_tracked(range, &text)?
        } else {
            self.replace(range, &text)?
        };
        let look = self.caret_properties(&self.text_map(caret.paragraph)?, caret)?;
        let mut after = caret;
        let mut end = caret.offset;
        let ends = paragraphs.get(1..).unwrap_or_default().iter().rev();
        for (index, text) in ends.enumerate() {
            end = end.checked_sub(text.len()).ok_or(Refusal::OffText)?;
            let at = EditPosition::new(caret.paragraph, end, Affinity::Before);
            check_unlocked(&self.part, at.paragraph)?;
            let new = if self.tracks() {
                self.split_tracked(at, false)?
            } else {
                self.split_at(at, false)?
            };
            if index == 0 {
                after = EditPosition::typing(new.paragraph, text.len());
                self.look_like_text(at.paragraph, look)?;
            }
        }
        Ok(after)
    }

    /// Inserts `text` at `at` and gives the place after it.
    fn insert(&mut self, at: EditPosition, text: &str) -> Result<EditPosition, Refusal> {
        let map = self.text_map(at.paragraph)?;
        check_range(&map, &(at.offset..at.offset))?;
        if text.is_empty() {
            return Ok(at);
        }
        let mut offset = at.offset;
        let mut affinity = at.affinity;
        for part in inserted_parts(text) {
            self.insert_part(EditPosition::new(at.paragraph, offset, affinity), part)?;
            offset += part.len();
            affinity = Affinity::Before;
        }
        self.text_changed(at.paragraph, at.offset..at.offset, text.len());
        Ok(EditPosition::new(at.paragraph, offset, Affinity::Before))
    }

    /// Inserts one part of an edit's text at `at`.
    fn insert_part(&mut self, at: EditPosition, part: Inserted<'_>) -> Result<(), Refusal> {
        let map = self.text_map(at.paragraph)?;
        match self.insertion_place(&map, at)? {
            SourcePosition::Text { node, .. } => {
                let (index, piece) = piece_of(&map, node)?;
                let local = at.offset - piece.start;
                match part {
                    Inserted::Text(text) => self.edit_piece(&map, index, local..local, text),
                    Inserted::Element(_) => {
                        let run = self.part.parent(piece.node).ok_or(Refusal::NotEditable)?;
                        let at = self.split_piece(&map, index, local)?;
                        self.insert_markup(run, at, part)
                    }
                }
            }
            SourcePosition::Beside { element, after } => {
                let parent = self.part.parent(element).ok_or(Refusal::NotEditable)?;
                let index = index_in_parent(&self.part, element).ok_or(Refusal::NotEditable)?;
                self.insert_markup(parent, index + usize::from(after), part)
            }
            SourcePosition::Empty { paragraph } => self.insert_run(paragraph, part),
        }
    }

    /// The place of the source where an insertion at `at` goes: a place in the text of a `w:t`
    /// element or beside an element, on the side of `at`'s affinity where that side is
    /// editable text, else on the other side.
    fn insertion_place(
        &self,
        map: &TextSourceMap,
        at: EditPosition,
    ) -> Result<SourcePosition, Refusal> {
        let other = match at.affinity {
            Affinity::Before => Affinity::After,
            Affinity::After => Affinity::Before,
        };
        for affinity in [at.affinity, other] {
            let place = map.position(at.offset, affinity).ok_or(Refusal::OffText)?;
            if self.editable_place(map, place)? {
                return Ok(place);
            }
        }
        Err(Refusal::NotEditable)
    }

    /// Whether an insertion may go at `place`: in the text of a `w:t` element or beside an
    /// element that the document shows as it stands, or at the end of an empty paragraph,
    /// outside locked content.
    fn editable_place(&self, map: &TextSourceMap, place: SourcePosition) -> Result<bool, Refusal> {
        let node = match place {
            SourcePosition::Text { node, .. } => {
                let element = piece_of(map, node)?.1.node;
                if !self.is_live(element) {
                    return Ok(false);
                }
                element
            }
            SourcePosition::Beside { element, .. } => {
                if !self.is_shown(element) {
                    return Ok(false);
                }
                element
            }
            SourcePosition::Empty { paragraph } => paragraph,
        };
        check_unlocked(&self.part, node)?;
        Ok(true)
    }

    /// Whether the text element `node` holds text that the document shows as it stands: a
    /// `w:t` element outside a deletion and outside text that a move took away.
    fn is_live(&self, node: NodeKey) -> bool {
        self.part.is(node, W, "t") && self.is_shown(node)
    }

    /// Whether the document shows the element `node` of a paragraph as it stands: it is
    /// outside a deletion and outside content that a move took away.
    fn is_shown(&self, node: NodeKey) -> bool {
        let mut at = self.part.parent(node);
        while let Some(parent) = at.filter(|parent| !self.part.is(*parent, W, "p")) {
            if self.part.is(parent, W, "del") || self.part.is(parent, W, "moveFrom") {
                return false;
            }
            at = self.part.parent(parent);
        }
        true
    }

    /// Inserts the part `part` of an edit's text among the children of `parent` at `index`: in
    /// a run as a `w:t` element or a tab or break element, elsewhere in a new run.
    fn insert_markup(
        &mut self,
        parent: NodeKey,
        index: usize,
        part: Inserted<'_>,
    ) -> Result<(), Refusal> {
        let inner = self.part_markup(parent, part)?;
        let markup = if self.part.is(parent, W, "r") {
            inner
        } else {
            let run = w_name(&self.part, parent, "r")?;
            format!("<{run}>{inner}</{run}>")
        };
        self.part.replace_children(parent, index..index, &markup)?;
        Ok(())
    }

    /// The markup of the part `part` of an edit's text among the children of `at`.
    fn part_markup(&self, at: NodeKey, part: Inserted<'_>) -> Result<String, Refusal> {
        Ok(match part {
            Inserted::Text(text) => text_element(&w_name(&self.part, at, "t")?, text),
            Inserted::Element(local) => format!("<{}/>", w_name(&self.part, at, local)?),
        })
    }

    /// Inserts the part `part` of an edit's text into the empty paragraph `paragraph`, in a new
    /// run with the properties of the paragraph's mark, as text typed into an empty paragraph
    /// takes them.
    fn insert_run(&mut self, paragraph: NodeKey, part: Inserted<'_>) -> Result<(), Refusal> {
        let name = w_name(&self.part, paragraph, "r")?;
        let inner = self.part_markup(paragraph, part)?;
        let count = self.part.child_count(paragraph);
        let keys = self.part.replace_children(
            paragraph,
            count..count,
            &format!("<{name}>{inner}</{name}>"),
        )?;
        let run = first_key(&keys)?;
        let mark = w_child(&self.part, paragraph, "pPr")
            .and_then(|properties| w_child(&self.part, properties, "rPr"));
        if let Some(mark) = mark {
            let copy = self.part.copy_node(mark, true, run, 0)?;
            self.remove_children(copy, &MARK_ONLY)?;
        }
        Ok(())
    }

    /// Removes the children `w:{local}` of `node` for each name of `locals`.
    fn remove_children(&mut self, node: NodeKey, locals: &[&str]) -> Result<(), Refusal> {
        let gone: Vec<NodeKey> = self
            .part
            .children(node)
            .filter(|child| locals.iter().any(|local| self.part.is(*child, W, local)))
            .collect();
        for child in gone {
            self.remove(child)?;
        }
        Ok(())
    }

    /// Puts `new` in place of the bytes `local` of the read text of the piece `index` of `map`.
    /// A `w:t` element whose text is written as it reads keeps the bytes of the rest of its
    /// text; another, whose space the reader trims or whose tabs and line ends it reads as
    /// spaces, is written again as its new text reads. It takes `xml:space="preserve"` when
    /// its new text needs it.
    fn edit_piece(
        &mut self,
        map: &TextSourceMap,
        index: usize,
        local: Range<usize>,
        new: &str,
    ) -> Result<(), Refusal> {
        let piece = piece(map, index)?;
        let element = piece.node;
        let elem = &piece.elem;
        let nodes = map.piece_nodes(index);
        let written: usize = nodes
            .iter()
            .map(|(node, _)| self.part.text(*node).map_or(0, |text| text.len()))
            .sum();
        let edited = [&elem.text[..local.start], new, &elem.text[local.end..]].concat();
        let as_written =
            elem.lead == 0 && elem.trimmed.len() == written && elem.text == elem.trimmed;
        if elem.preserve || as_written {
            let raw =
                elem.lead + elem.raw_offset(local.start)..elem.lead + elem.raw_offset(local.end);
            self.replace_written(element, nodes, raw, new)?;
        } else {
            let count = self.part.child_count(element);
            self.part
                .replace_children(element, 0..count, &escaped(&edited))?;
        }
        if !elem.preserve && needs_preserve(&edited) {
            self.part
                .set_attribute(element, Some(XML), "space", "preserve")?;
        }
        Ok(())
    }

    /// Puts `new` in place of the bytes `raw` of the written text of the `w:t` element
    /// `element`, whose text nodes are `nodes`, each with where it starts.
    fn replace_written(
        &mut self,
        element: NodeKey,
        nodes: &[(NodeKey, usize)],
        raw: Range<usize>,
        new: &str,
    ) -> Result<(), Refusal> {
        let Some(first) = nodes.first() else {
            if !new.is_empty() {
                self.part.replace_children(element, 0..0, &escaped(new))?;
            }
            return Ok(());
        };
        for (node, start) in nodes.iter().rev() {
            let length = self.part.text(*node).map_or(0, |text| text.len());
            let (from, to) = (raw.start.max(*start), raw.end.min(start + length));
            if from < to {
                self.part
                    .replace_text(*node, from - start..to - start, "")?;
            }
        }
        let (node, start) = nodes
            .iter()
            .rev()
            .find(|(_, start)| *start <= raw.start)
            .unwrap_or(first);
        let offset = raw.start - start;
        self.part.replace_text(*node, offset..offset, new)?;
        Ok(())
    }

    /// Splits the element of the piece `index` of `map` at the byte `local` of its read text,
    /// and gives the index among its parent's children of the place between the halves. The
    /// second half is an element of the same name that holds the rest of the text as it reads.
    fn split_piece(
        &mut self,
        map: &TextSourceMap,
        index: usize,
        local: usize,
    ) -> Result<usize, Refusal> {
        let piece = piece(map, index)?;
        let element = piece.node;
        let parent = self.part.parent(element).ok_or(Refusal::NotEditable)?;
        let at = index_in_parent(&self.part, element).ok_or(Refusal::NotEditable)?;
        if local == 0 {
            return Ok(at);
        }
        let length = piece.elem.text.len();
        if local >= length {
            return Ok(at + 1);
        }
        let tail = piece.elem.text[local..].to_owned();
        let own = self.part.name(element).map(|name| name.local);
        let name = w_name(&self.part, parent, own.unwrap_or("t"))?;
        self.edit_piece(map, index, local..length, "")?;
        self.part
            .replace_children(parent, at + 1..at + 1, &text_element(&name, &tail))?;
        Ok(at + 1)
    }

    /// Deletes the bytes `range` of the text of `paragraph`: the text of its `w:t` elements,
    /// the tabs and breaks, and the pictures, symbols and whole fields that it holds; the marks
    /// of bookmarks, comments and fields that it does not hold whole stay. A run or a container
    /// of runs that it leaves empty goes.
    fn delete_in(&mut self, paragraph: NodeKey, range: Range<usize>) -> Result<(), Refusal> {
        let map = self.text_map(paragraph)?;
        check_range(&map, &range)?;
        if range.is_empty() {
            return Ok(());
        }
        let deletion = Deletion::of(&self.part, &map, &range);
        let mut touched = Vec::new();
        for (index, _) in &deletion.texts {
            touched.push(piece(&map, *index)?.node);
        }
        for node in touched.iter().chain(&deletion.removed) {
            check_unlocked(&self.part, *node)?;
        }
        for (index, local) in deletion.texts.iter().rev() {
            self.edit_piece(&map, *index, local.clone(), "")?;
        }
        for node in deletion.removed {
            touched.extend(self.part.parent(node));
            self.remove(node)?;
        }
        self.remove_emptied(touched)?;
        self.text_changed(paragraph, range, 0);
        Ok(())
    }

    /// Removes each of `nodes` that is a `w:t` or `w:delText` element without text, or an element of
    /// [`EMPTIED`] without content, and the elements around each that it leaves so.
    fn remove_emptied(&mut self, nodes: Vec<NodeKey>) -> Result<(), Refusal> {
        let mut stack = nodes;
        while let Some(node) = stack.pop() {
            if self.part.parent(node).is_none() || !self.emptied(node) {
                continue;
            }
            stack.extend(self.part.parent(node));
            self.remove(node)?;
        }
        Ok(())
    }

    /// Whether `node` is a `w:t` or `w:delText` element without text, or an element of [`EMPTIED`] whose
    /// children are its properties only.
    fn emptied(&self, node: NodeKey) -> bool {
        if self.part.is(node, W, "t") || self.part.is(node, W, "delText") {
            return self
                .part
                .children(node)
                .all(|child| self.part.text(child).is_some_and(|text| text.is_empty()));
        }
        EMPTIED.iter().any(|local| self.part.is(node, W, local))
            && self.part.children(node).all(|child| {
                PROPERTIES.iter().any(|local| self.part.is(child, W, local))
                    || self
                        .part
                        .text(child)
                        .is_some_and(|text| text.trim().is_empty())
            })
    }

    /// Deletes the text from the byte `from` of `first` to the byte `to` of `last`, a later
    /// paragraph of the same container: the end of `first`, the start of `last` and every
    /// element between them go, the markers of the elements between go to `first`, and the rest
    /// of `last` joins `first`.
    fn delete_across(
        &mut self,
        (first, from): (NodeKey, usize),
        (last, to): (NodeKey, usize),
    ) -> Result<(), Refusal> {
        let between = self.between(first, last)?;
        self.check_unjoined(first)?;
        self.check_unjoined(last)?;
        let length = self.text_map(first)?.text().len();
        self.delete_in(first, from..length)?;
        self.delete_in(last, 0..to)?;
        for node in between {
            self.remove_between(node, (first, from))?;
        }
        self.join(first, last)
    }

    /// The nodes between the paragraphs `first` and `last`, which stand in this order in one
    /// container.
    fn between(&self, first: NodeKey, last: NodeKey) -> Result<Vec<NodeKey>, Refusal> {
        let parent = self.part.parent(first).ok_or(Refusal::NoSuchParagraph)?;
        if self.part.parent(last) != Some(parent) {
            return Err(Refusal::AcrossContainers);
        }
        let children: Vec<NodeKey> = self.part.children(parent).collect();
        let at = |node| children.iter().position(|child| *child == node);
        match (at(first), at(last)) {
            (Some(start), Some(end)) if start < end => {
                Ok(children.get(start + 1..end).unwrap_or_default().to_vec())
            }
            _ => Err(Refusal::Backward),
        }
    }

    /// Removes `node`, an element between the paragraphs of a deleted range, whose markers go
    /// to the paragraph `first`, and whose paragraphs' places go to the byte `at` of it. A
    /// marker itself stays where it is.
    fn remove_between(
        &mut self,
        node: NodeKey,
        (first, at): (NodeKey, usize),
    ) -> Result<(), Refusal> {
        if is_marker(&self.part, node) {
            return Ok(());
        }
        if self.part.name(node).is_some() {
            check_removable(&self.part, node)?;
            check_unlocked(&self.part, node)?;
            for marker in markers_within(&self.part, node) {
                let count = self.part.child_count(first);
                self.part.move_node(marker, first, count)?;
            }
            for paragraph in self.paragraphs_within(node) {
                let length = self.text_map(paragraph).map_or(0, |map| map.text().len());
                self.positions.replaced(paragraph, 0..length, 0);
                self.positions.moved((paragraph, 0), (first, at), false);
            }
            self.changes.record(BlockChange::Removed { node });
        }
        self.remove(node)
    }

    /// The paragraphs within `node`, itself among them, in order.
    fn paragraphs_within(&self, node: NodeKey) -> Vec<NodeKey> {
        let mut found = Vec::new();
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if self.part.is(at, W, "p") {
                found.push(at);
            }
            let mut children: Vec<NodeKey> = self.part.children(at).collect();
            children.reverse();
            stack.extend(children);
        }
        found
    }

    /// The place of the text where the content of `paragraph` starts: its own start, or its start
    /// in the paragraph that the deleted marks from it on join it to.
    fn shown_start(&self, paragraph: NodeKey) -> (NodeKey, usize) {
        let mode = self.markup_mode;
        let reader = reader_of(&self.part, paragraph, mode).unwrap_or(paragraph);
        let before = segments(&self.part, reader, mode)
            .into_iter()
            .take_while(|segment| *segment != paragraph)
            .map(|segment| {
                let text = TextSourceMap::of(&self.part, segment, mode);
                text.text().len()
            })
            .sum();
        (reader, before)
    }

    /// Moves the places of the paragraph `above`, whose deleted mark now joins it to the
    /// paragraph `reader`, to the start of the text of `reader`, each given with the bytes of
    /// its text before.
    fn read_with_next(
        &mut self,
        (above, length): (NodeKey, usize),
        (reader, after): (NodeKey, usize),
    ) {
        let total = length + after;
        self.positions.regrouped(
            vec![(above, length), (reader, after)],
            vec![(reader, total)],
            (total, 0),
        );
        self.changes.record(BlockChange::Changed { node: reader });
    }

    /// Checks that `paragraph` is joined to no other paragraph by deleted marks.
    fn check_unjoined(&self, paragraph: NodeKey) -> Result<(), Refusal> {
        let joined = joins(self.markup_mode)
            && (segments(&self.part, paragraph, self.markup_mode).len() > 1
                || joins_next(&self.part, paragraph));
        if joined {
            return Err(Refusal::JoinedParagraph);
        }
        Ok(())
    }

    /// Joins the paragraph `second` to the paragraph `first` before it in its container, as
    /// the Backspace key at its start does.
    fn merge(&mut self, first: NodeKey, second: NodeKey) -> Result<EditPosition, Refusal> {
        self.text_map(first)?;
        self.text_map(second)?;
        if self.tracks() {
            // The deleted mark goes between `first` and the first paragraph whose content
            // `second` reads.
            let next = segments(&self.part, second, self.markup_mode)
                .first()
                .copied()
                .unwrap_or(second);
            if next_block(&self.part, first) != Some(next) {
                return Err(Refusal::AcrossContainers);
            }
            check_unlocked(&self.part, first)?;
            check_unlocked(&self.part, next)?;
            return self.merge_tracked(first, next).map(|(caret, _)| caret);
        }
        self.check_unjoined(first)?;
        self.check_unjoined(second)?;
        if next_block(&self.part, first) != Some(second) {
            return Err(Refusal::AcrossContainers);
        }
        check_unlocked(&self.part, first)?;
        check_unlocked(&self.part, second)?;
        let length = self.text_map(first)?.text().len();
        self.join(first, second)?;
        Ok(EditPosition::new(first, length, Affinity::Before))
    }

    /// Moves the content of `second` to the end of `first` and removes `second`. The joined
    /// paragraph keeps the properties of `first`, and ends the section that `second` ended
    /// when `first` ends none; an empty `first` takes the properties of `second` when `second`
    /// has text or `first` has no properties.
    fn join(&mut self, first: NodeKey, second: NodeKey) -> Result<(), Refusal> {
        let map = self.text_map(first)?;
        let length = map.text().len();
        let adopts =
            is_empty(&map) && (!is_empty(&self.text_map(second)?) || self.has_no_properties(first));
        let content: Vec<NodeKey> = self
            .part
            .children(second)
            .filter(|child| !self.part.is(*child, W, "pPr"))
            .collect();
        self.join_properties(first, second, adopts)?;
        for child in content {
            let count = self.part.child_count(first);
            self.part.move_node(child, first, count)?;
        }
        self.positions.moved((second, 0), (first, length), false);
        self.changes.record(BlockChange::Changed { node: first });
        self.changes.record(BlockChange::Removed { node: second });
        self.remove(second)
    }

    /// Whether `paragraph` has no paragraph properties.
    fn has_no_properties(&self, paragraph: NodeKey) -> bool {
        w_child(&self.part, paragraph, "pPr")
            .is_none_or(|properties| self.part.child_count(properties) == 0)
    }

    /// Gives the joined paragraph `first` its properties: those of `second` when `adopts`,
    /// else its own with the section end of `second` when it ends no section itself.
    fn join_properties(
        &mut self,
        first: NodeKey,
        second: NodeKey,
        adopts: bool,
    ) -> Result<(), Refusal> {
        let theirs = w_child(&self.part, second, "pPr");
        if adopts {
            if let Some(own) = w_child(&self.part, first, "pPr") {
                self.remove(own)?;
            }
            if let Some(theirs) = theirs {
                self.part.move_node(theirs, first, 0)?;
            }
            return Ok(());
        }
        let section = theirs.and_then(|theirs| w_child(&self.part, theirs, "sectPr"));
        let own = w_child(&self.part, first, "pPr");
        let ends = own
            .and_then(|own| w_child(&self.part, own, "sectPr"))
            .is_some();
        if let (Some(section), false) = (section, ends) {
            let own = match own {
                Some(own) => own,
                None => self.new_properties(first)?,
            };
            let index = self.before_change_record(own);
            self.part.move_node(section, own, index)?;
        }
        Ok(())
    }

    /// Adds empty paragraph properties to `paragraph`, and gives them.
    fn new_properties(&mut self, paragraph: NodeKey) -> Result<NodeKey, Refusal> {
        let name = w_name(&self.part, paragraph, "pPr")?;
        let keys = self
            .part
            .replace_children(paragraph, 0..0, &format!("<{name}/>"))?;
        first_key(&keys)
    }

    /// The index among the children of the paragraph properties `properties` before its
    /// record of earlier properties (`w:pPrChange`), the last child that it may have.
    fn before_change_record(&self, properties: NodeKey) -> usize {
        let children: Vec<NodeKey> = self.part.children(properties).collect();
        children
            .iter()
            .position(|child| self.part.is(*child, W, "pPrChange"))
            .unwrap_or(children.len())
    }

    /// Ends the paragraph at `at` and starts a new paragraph after it with the content after
    /// `at`, as the Enter key does: the paragraph keeps its identity and the content before
    /// `at`, and the new paragraph takes its properties with its mark and section end, the
    /// properties of the text at `at` for its mark, and at the end of the paragraph the style
    /// that follows the paragraph's style. An empty list item leaves its list instead, as the
    /// key does, unless the transaction comes from outside the editing, which splits it like any
    /// paragraph.
    fn split(&mut self, at: EditPosition) -> Result<EditPosition, Refusal> {
        let map = self.text_map(at.paragraph)?;
        check_range(&map, &(at.offset..at.offset))?;
        self.check_unjoined(at.paragraph)?;
        check_unlocked(&self.part, at.paragraph)?;
        if !self.outside && is_empty(&map) && self.outdent_or_leave_list(at.paragraph)? {
            return Ok(at);
        }
        if self.tracks() {
            return self.split_tracked(at, true);
        }
        self.split_keeping_list(at)
    }

    /// Splits the paragraph at `at` into two paragraphs without leaving a list when empty.
    fn split_keeping_list(&mut self, at: EditPosition) -> Result<EditPosition, Refusal> {
        self.split_at(at, true)
    }

    /// Splits the paragraph at `at` into two paragraphs. At the end of the paragraph's text,
    /// the new paragraph takes the style that follows the paragraph's style when `follows`, as
    /// the Enter key does. Else its mark keeps the look of the paragraph's mark, which it is.
    fn split_at(&mut self, at: EditPosition, follows: bool) -> Result<EditPosition, Refusal> {
        let paragraph = at.paragraph;
        let map = self.text_map(paragraph)?;
        check_range(&map, &(at.offset..at.offset))?;
        self.check_unjoined(paragraph)?;
        check_unlocked(&self.part, paragraph)?;
        let at_end = follows && at.offset == map.text().len();
        let caret = if follows {
            self.caret_properties(&map, at)?
        } else {
            CaretMark::Kept
        };
        let boundary = self.boundary(paragraph, &map, at)?;
        let fields = if self.numbers.has_new_field() {
            fields_of(&self.part, paragraph)
        } else {
            Vec::new()
        };
        let new = self.new_paragraph_after(paragraph, caret, at_end)?;
        let moving: Vec<NodeKey> = self.part.children(paragraph).skip(boundary).collect();
        for child in moving {
            let count = self.part.child_count(new);
            self.part.move_node(child, new, count)?;
        }
        self.drop_split_fields(fields)?;
        self.positions.moved((paragraph, at.offset), (new, 0), true);
        self.changes
            .record(BlockChange::Changed { node: paragraph });
        self.changes.record(BlockChange::Inserted { node: new });
        Ok(EditPosition::new(new, 0, Affinity::After))
    }

    /// Promotes an empty nested list item (`ilvl > 0`) by one level, or removes the list at top
    /// level (`ilvl == 0`), matching Google Docs; returns whether `paragraph` was in a list.
    fn outdent_or_leave_list(&mut self, paragraph: NodeKey) -> Result<bool, Refusal> {
        let Some(level) = self.list_level(paragraph) else {
            return Ok(false);
        };
        if level > 0 {
            self.change_level(paragraph, -1)?;
        } else {
            self.set_list(paragraph, None)?;
        }
        Ok(true)
    }

    /// The run properties of the text at `at`, which the mark of a new paragraph after `at`
    /// takes.
    fn caret_properties(
        &self,
        map: &TextSourceMap,
        at: EditPosition,
    ) -> Result<CaretMark, Refusal> {
        let place = map
            .position(at.offset, Affinity::Before)
            .ok_or(Refusal::OffText)?;
        let element = match place {
            SourcePosition::Text { node, .. } => piece_of(map, node)?.1.node,
            SourcePosition::Beside { element, .. } => element,
            SourcePosition::Empty { .. } => return Ok(CaretMark::Kept),
        };
        let run = self
            .part
            .parent(element)
            .filter(|parent| self.part.is(*parent, W, "r"));
        Ok(run.map_or(CaretMark::Kept, |run| {
            CaretMark::Run(w_child(&self.part, run, "rPr"))
        }))
    }

    /// Splits the runs and the containers of runs of `paragraph` at `at`, and gives the index
    /// among its children from which the content after `at` stands.
    fn boundary(
        &mut self,
        paragraph: NodeKey,
        map: &TextSourceMap,
        at: EditPosition,
    ) -> Result<usize, Refusal> {
        match map
            .position(at.offset, at.affinity)
            .ok_or(Refusal::OffText)?
        {
            SourcePosition::Empty { .. } => Ok(self.part.child_count(paragraph)),
            SourcePosition::Text { node, .. } => {
                let (index, piece) = piece_of(map, node)?;
                let container = self.part.parent(piece.node).ok_or(Refusal::NotEditable)?;
                let local = at.offset - piece.start;
                let inner = self.split_piece(map, index, local)?;
                self.split_up(container, inner, paragraph)
            }
            SourcePosition::Beside { element, after } => {
                let container = self.part.parent(element).ok_or(Refusal::NotEditable)?;
                let index = index_in_parent(&self.part, element).ok_or(Refusal::NotEditable)?;
                self.split_up(container, index + usize::from(after), paragraph)
            }
        }
    }

    /// Splits each element from `container` up to the paragraph `paragraph` at the place
    /// before its child `index`, and gives the place's index among the paragraph's children.
    fn split_up(
        &mut self,
        mut container: NodeKey,
        mut index: usize,
        paragraph: NodeKey,
    ) -> Result<usize, Refusal> {
        while container != paragraph {
            let parent = self.part.parent(container).ok_or(Refusal::NotEditable)?;
            let at = index_in_parent(&self.part, container).ok_or(Refusal::NotEditable)?;
            index = if index <= self.properties_count(container) {
                at
            } else if index >= self.part.child_count(container) {
                at + 1
            } else {
                self.split_element(container, index)?;
                at + 1
            };
            container = parent;
        }
        Ok(index)
    }

    /// The number of the children at the start of `element` that hold its properties, with
    /// the whitespace between them: the index of its first child of content.
    fn properties_count(&self, element: NodeKey) -> usize {
        self.part
            .children(element)
            .take_while(|child| {
                PROPERTIES
                    .iter()
                    .any(|local| self.part.is(*child, W, local))
                    || self
                        .part
                        .text(*child)
                        .is_some_and(|text| text.trim().is_empty())
            })
            .count()
    }

    /// Splits `element` before its child `index`: a copy with its attributes and properties
    /// follows it and takes the children from `index` on. A copy of a tracked change takes a
    /// new number.
    fn split_element(&mut self, element: NodeKey, index: usize) -> Result<(), Refusal> {
        if !SPLITTABLE
            .iter()
            .any(|local| self.part.is(element, W, local))
        {
            return Err(Refusal::NotEditable);
        }
        let parent = self.part.parent(element).ok_or(Refusal::NotEditable)?;
        let at = index_in_parent(&self.part, element).ok_or(Refusal::NotEditable)?;
        let copy = self.part.copy_node(element, false, parent, at + 1)?;
        let properties: Vec<NodeKey> = self
            .part
            .children(element)
            .take(self.properties_count(element))
            .filter(|child| self.part.name(*child).is_some())
            .collect();
        for (place, property) in properties.into_iter().enumerate() {
            let copied = self.part.copy_node(property, true, copy, place)?;
            self.renumber_within(copied)?;
        }
        if self.part.attribute(element, Some(W), "id").is_some() {
            self.renumber(copy)?;
        }
        let moving: Vec<NodeKey> = self.part.children(element).skip(index).collect();
        for child in moving {
            let count = self.part.child_count(copy);
            self.part.move_node(child, copy, count)?;
        }
        Ok(())
    }

    /// Gives the element `node` a new annotation number (`w:id`).
    fn renumber(&mut self, node: NodeKey) -> Result<(), Refusal> {
        let number = (self.numbers.take_annotation())
            .ok_or(Refusal::NoFreeNumber)?
            .to_string();
        self.part.set_attribute(node, Some(W), "id", &number)?;
        Ok(())
    }

    /// Gives each element within `node`, itself among them, that has an annotation number,
    /// such as the record of a change of properties in a copy of the properties, a new one.
    fn renumber_within(&mut self, node: NodeKey) -> Result<(), Refusal> {
        let mut numbered = Vec::new();
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if self.part.attribute(at, Some(W), "id").is_some() {
                numbered.push(at);
            }
            stack.extend(
                self.part
                    .children(at)
                    .filter(|child| self.part.name(*child).is_some()),
            );
        }
        numbered
            .into_iter()
            .try_for_each(|element| self.renumber(element))
    }

    /// Adds a paragraph after `paragraph` with its attributes, its properties with their
    /// formatting record, its section end, the mark properties `caret` where a run held the
    /// place of the split, and, at the end of the paragraph, the style that follows its style.
    /// While the edits are tracked, its mark is the one that stood there: it takes the
    /// properties and the style at the end of the paragraph alone, as changes of formatting. The paragraph keeps its own identity attributes, which the new one does not
    /// take.
    fn new_paragraph_after(
        &mut self,
        paragraph: NodeKey,
        caret: CaretMark,
        at_end: bool,
    ) -> Result<NodeKey, Refusal> {
        let parent = self
            .part
            .parent(paragraph)
            .ok_or(Refusal::NoSuchParagraph)?;
        let at = index_in_parent(&self.part, paragraph).ok_or(Refusal::NoSuchParagraph)?;
        let new = self.part.copy_node(paragraph, false, parent, at + 1)?;
        self.part.remove_attribute(new, Some(W14), "paraId")?;
        self.part.remove_attribute(new, Some(W14), "textId")?;
        let properties = match w_child(&self.part, paragraph, "pPr") {
            Some(properties) => {
                let copy = self.part.copy_node(properties, true, new, 0)?;
                self.renumber_within(copy)?;
                self.order_children(copy, order::PARAGRAPH)?;
                self.remove_children(properties, &["sectPr"])?;
                copy
            }
            None => self.new_properties(new)?,
        };
        if let CaretMark::Run(run) = caret {
            if !self.tracks() {
                self.set_mark(properties, run)?;
            } else if at_end {
                self.change_mark(new, properties, run)?;
            }
        }
        if at_end {
            self.recorded((new, properties), Recorded::Paragraph, |work| {
                work.follow_style(properties)
            })?;
        }
        if self.part.child_count(properties) == 0 {
            self.remove(properties)?;
        }
        Ok(new)
    }

    /// Gives the mark of `paragraph`, whose properties are `properties`, the formatting of the run
    /// properties `run` as a change of its formatting, so that text typed at it goes on as the
    /// text before it and a rejection gives the mark its formatting back.
    fn change_mark(
        &mut self,
        paragraph: NodeKey,
        properties: NodeKey,
        run: Option<NodeKey>,
    ) -> Result<(), Refusal> {
        let mark = self.ensure_child(properties, order::PARAGRAPH, "rPr")?;
        self.recorded((paragraph, mark), Recorded::Mark, |work| {
            work.copy_children(run, mark, order::RUN, (&MARK_ONLY, &MARK_ONLY))
        })?;
        self.remove_if_empty(mark)
    }

    /// Gives the paragraph properties `properties` the mark properties of the run properties
    /// `run`, or none for `None`.
    fn set_mark(&mut self, properties: NodeKey, run: Option<NodeKey>) -> Result<(), Refusal> {
        self.remove_children(properties, &["rPr"])?;
        let Some(run) = run else {
            return Ok(());
        };
        let children: Vec<NodeKey> = self.part.children(properties).collect();
        let index = children
            .iter()
            .position(|child| {
                self.part.is(*child, W, "sectPr") || self.part.is(*child, W, "pPrChange")
            })
            .unwrap_or(children.len());
        let copy = self.part.copy_node(run, true, properties, index)?;
        self.remove_children(copy, &MARK_ONLY)?;
        self.order_children(copy, order::RUN)
    }

    /// Stably reorders the children of a newly copied properties element `parent` into ECMA-376
    /// schema `order` when the copied source had out-of-order children.
    fn order_children(&mut self, parent: NodeKey, order: &[&str]) -> Result<(), Refusal> {
        let children: Vec<NodeKey> = self.part.children(parent).collect();
        let rank = |node: NodeKey| {
            order
                .iter()
                .position(|&item| self.part.is(node, W, item))
                .unwrap_or(order.len())
        };
        if children.is_sorted_by_key(|&node| rank(node)) {
            return Ok(());
        }
        let mut desired: Vec<(usize, usize, NodeKey)> = children
            .into_iter()
            .enumerate()
            .map(|(idx, node)| (rank(node), idx, node))
            .collect();
        desired.sort_by_key(|&(r, idx, _)| (r, idx));
        for (target, (_, _, node)) in desired.into_iter().enumerate() {
            if self.part.children(parent).nth(target) != Some(node) {
                self.part.move_node(node, parent, target)?;
            }
        }
        Ok(())
    }

    /// Gives the paragraph properties `properties` the style that follows their style, when
    /// the styles part names another.
    fn follow_style(&mut self, properties: NodeKey) -> Result<(), Refusal> {
        let style = w_child(&self.part, properties, "pStyle");
        let current = style
            .and_then(|style| self.part.attribute(style, Some(W), "val"))
            .map(str::to_owned)
            .or_else(|| self.definitions.default_paragraph.clone());
        let Some(current) = current else {
            return Ok(());
        };
        let Some(following) = self.definitions.following.get(&current).cloned() else {
            return Ok(());
        };
        if following == current {
            return Ok(());
        }
        if self.definitions.default_paragraph.as_deref() == Some(following.as_str()) {
            if let Some(style) = style {
                self.remove(style)?;
            }
            return Ok(());
        }
        let style = if let Some(style) = style {
            style
        } else {
            let name = w_name(&self.part, properties, "pStyle")?;
            let keys = self
                .part
                .replace_children(properties, 0..0, &format!("<{name}/>"))?;
            first_key(&keys)?
        };
        self.part.set_attribute(style, Some(W), "val", &following)?;
        Ok(())
    }
}
