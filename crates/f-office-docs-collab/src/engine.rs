//! The edit engine's side of the bridge: the blocks of a story of the engine's source with
//! their content, and the edits that make a stretch of them hold the blocks of the shared
//! document. The edits change as little as they can, so that what the shared document does not
//! hold, such as a bookmark in a paragraph, stays where no character around it changes.
//!
//! The text edits come first, in one transaction: the items of the stretch, each character, the
//! end of each paragraph and each table, are compared with the items that the shared document
//! holds, and each change of the shortest edit becomes edits of the engine, the last change
//! first, so that the places of the earlier changes stay where they were. The formatting edits
//! of the paragraphs come in a second transaction, once the paragraphs and their text are those
//! of the shared document.

use f_office::LinkTarget;
use f_office::transaction::{
    Affinity, Block, Edit, EditPosition, EditRange, NewTable, NodeKey, ObjectPart,
    ParagraphElements, PropertyOwner, SourceDocument,
};

use crate::CollabError;
use crate::content::{
    BlockContent, BlockKind, FIELD, Item, LINK, MARK_KEY, Marks, OBJECT, PARAGRAPH_KEY, Paragraph,
    items_of, link_of, paragraph_of,
};
use crate::diff::{Change, diff, differing_stretches};
use crate::drawing::changed_parts;
use crate::media::Media;
use crate::moves::element_of;
use crate::stamp::{DELETED, INSERTED, is_revision_key, revision_of};
use crate::stories::{Reading, object_parts};

/// The width in twips of the one column of a table that the bridge adds, before the table takes
/// the grid of the shared document.
const NEW_TABLE_WIDTH: u32 = 1440;

/// A block of a story of the engine's source with its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EngineBlock {
    pub(crate) node: NodeKey,
    pub(crate) content: BlockContent,
    /// Whether a tracked change deleted some of its text.
    deleted: bool,
    /// Its floating drawings that a tracked change deleted.
    deleted_floating: Vec<NodeKey>,
}

/// The element of the block `block`.
pub(crate) fn block_node(block: Block) -> Option<NodeKey> {
    match block {
        Block::Paragraph(node) | Block::Table(node) => Some(node),
        _ => None,
    }
}

/// The blocks `blocks` of the source `source` with their content, each table with the ID that
/// `table_id` gives its element, as `reading` reads them.
pub(crate) fn engine_blocks(
    source: &SourceDocument,
    blocks: &[Block],
    table_id: &dyn Fn(NodeKey) -> Option<String>,
    reading: &Reading<'_>,
) -> Result<Vec<EngineBlock>, CollabError> {
    blocks
        .iter()
        .map(|block| match *block {
            Block::Paragraph(node) => {
                let elements = source.paragraph_elements(node)?;
                Ok(EngineBlock {
                    node,
                    deleted: elements.spans.iter().any(|span| span.deleted.is_some()),
                    deleted_floating: elements
                        .floating
                        .iter()
                        .filter(|object| object.deleted.is_some())
                        .map(|object| object.drawing)
                        .collect(),
                    content: BlockContent::Paragraph(paragraph_of(source, &elements, reading)),
                })
            }
            Block::Table(node) => Ok(EngineBlock {
                node,
                content: BlockContent::Table(table_id(node)),
                deleted: false,
                deleted_floating: Vec::new(),
            }),
            _ => Err(CollabError::NotShared),
        })
        .collect()
}

/// The stretch of blocks that the text edits change, with the place of each item.
struct Stretch<'a> {
    blocks: &'a [EngineBlock],
    starts: Vec<usize>,
}

impl<'a> Stretch<'a> {
    fn new(blocks: &'a [EngineBlock]) -> Self {
        let mut starts = Vec::with_capacity(blocks.len() + 1);
        let mut at = 0;
        for block in blocks {
            starts.push(at);
            at += block.content.story_len();
        }
        starts.push(at);
        Self { blocks, starts }
    }

    /// The block that holds the item `at` and the item's place in it.
    fn locate(&self, at: usize) -> Result<(usize, usize), CollabError> {
        let index = self
            .starts
            .partition_point(|start| *start <= at)
            .checked_sub(1)
            .filter(|index| *index < self.blocks.len())
            .ok_or(CollabError::Diverged)?;
        let start = self.starts.get(index).copied().unwrap_or(0);
        Ok((index, at - start))
    }

    fn block(&self, index: usize) -> Result<&EngineBlock, CollabError> {
        self.blocks.get(index).ok_or(CollabError::Diverged)
    }

    fn kind(&self, index: usize) -> Option<BlockKind> {
        self.blocks.get(index).map(|block| block.content.kind())
    }

    fn paragraph(&self, index: usize) -> Result<(NodeKey, &Paragraph), CollabError> {
        match self.block(index) {
            Ok(EngineBlock {
                node,
                content: BlockContent::Paragraph(paragraph),
                ..
            }) => Ok((*node, paragraph)),
            _ => Err(CollabError::Diverged),
        }
    }

    /// The place of the character `offset` of the paragraph `index`, on the side `affinity`.
    fn place(
        &self,
        index: usize,
        offset: usize,
        affinity: Affinity,
    ) -> Result<EditPosition, CollabError> {
        let (node, paragraph) = self.paragraph(index)?;
        let bytes = paragraph.chars().take(offset).map(char::len_utf8).sum();
        Ok(EditPosition::new(node, bytes, affinity))
    }

    /// The place at the end of the text of the paragraph `index`.
    fn end_of(&self, index: usize) -> Result<EditPosition, CollabError> {
        let length = self.paragraph(index)?.1.len();
        self.place(index, length, Affinity::Before)
    }

    /// The edit that removes the text from the character `from` of the paragraph `first` to
    /// the character `to` of the paragraph `last`.
    fn removal(
        &self,
        (first, from): (usize, usize),
        (last, to): (usize, usize),
    ) -> Result<Edit, CollabError> {
        Ok(Edit::ReplaceText {
            range: EditRange::new(
                self.place(first, from, Affinity::After)?,
                self.place(last, to, Affinity::Before)?,
            ),
            text: String::new(),
        })
    }

    fn table_edit(&self, index: usize) -> Result<Edit, CollabError> {
        Ok(Edit::DeleteTable {
            table: self.block(index)?.node,
        })
    }

    fn table_item(&self, index: usize) -> Result<Item, CollabError> {
        match &self.block(index)?.content {
            BlockContent::Table(id) => Ok(Item::Table(id.clone())),
            BlockContent::Paragraph(_) => Err(CollabError::Diverged),
        }
    }

    fn paragraphs_in(&self, range: std::ops::Range<usize>) -> Vec<usize> {
        range
            .filter(|index| self.kind(*index) == Some(BlockKind::Paragraph))
            .collect()
    }
}

/// The text edits that make the blocks `old` of the engine hold the blocks `new`, both in the
/// form that the engine holds, each story's paragraphs with their ends and with a paragraph
/// after each table. A new table comes as a table of one cell, which takes its grid after. The
/// tracked changes of a paragraph with deleted text go first when its text changes, since no
/// edit writes text next to deleted text, and the formatting edits set them again. The edits
/// of the changes go from the last change to the first, except the edits of a change whose
/// items go to the start of the paragraph after the tables at the start of the story: the text
/// of a later change may start there too, so they go before the edits of every later change.
/// A new drawing brings its pictures from `media`.
pub(crate) fn text_edits(
    old: &[EngineBlock],
    new: &[BlockContent],
    media: &Media,
) -> Result<Vec<Edit>, CollabError> {
    let old_items: Vec<Item> = old.iter().flat_map(|block| block.content.items()).collect();
    let new_items = items_of(new);
    let stretch = Stretch::new(old);
    let changes = changes(&old_items, &new_items);
    let mut edits = freeing_edits(&stretch, &changes)?;
    let freeing = edits.len();
    for change in changes.into_iter().rev() {
        let inserted = new_items.get(change.insert.clone()).unwrap_or_default();
        let from = edits.len();
        if change_edits(&stretch, (change.old, change.delete), inserted, &mut edits)? {
            // A transaction moves a place past the text that an earlier edit wrote there, so
            // that the change's items come before the later change's text only when they go
            // in first.
            let own = edits.split_off(from);
            let later = edits.split_off(freeing);
            edits.extend(own);
            edits.extend(later);
        }
    }
    for edit in &mut edits {
        if let Edit::InsertObject { xml, files, .. } = edit {
            *files = media.files_of(xml);
        }
    }
    Ok(edits)
}

/// The edits that take away the tracked changes of the paragraphs with deleted text or a deleted
/// floating drawing that `changes` touch.
fn freeing_edits(stretch: &Stretch<'_>, changes: &[Change]) -> Result<Vec<Edit>, CollabError> {
    let mut edits = Vec::new();
    let mut next = 0;
    for change in changes {
        let first = stretch.locate(change.old)?.0.saturating_sub(1);
        let mut last = match stretch.locate(change.old + change.delete) {
            Ok((last, _)) => last,
            Err(_) => stretch.blocks.len().saturating_sub(1),
        };
        // A change at tables with no paragraph before them puts its text at the start of the
        // paragraph after them.
        while stretch.kind(last) == Some(BlockKind::Table) && last + 1 < stretch.blocks.len() {
            last += 1;
        }
        for index in first.max(next)..=last {
            // A drawing takes no place in a range: it comes again with the floating ones.
            let floating = stretch.block(index)?.deleted_floating.iter();
            edits.extend(floating.map(|object| Edit::RemoveFloating { object: *object }));
            if stretch.block(index)?.deleted {
                edits.push(set_revisions(
                    EditRange::new(
                        stretch.place(index, 0, Affinity::After)?,
                        stretch.end_of(index)?,
                    ),
                    None,
                    None,
                ));
            }
        }
        next = next.max(last + 1);
    }
    Ok(edits)
}

/// The edit that makes the content of `range` inserted by the change of the shown value
/// `inserted` and deleted by that of `deleted`.
fn set_revisions(range: EditRange, inserted: Option<&str>, deleted: Option<&str>) -> Edit {
    let mark = |value: Option<&str>| Some(revision_of(value?)?.0.mark());
    Edit::SetRevisions {
        range,
        inserted: mark(inserted),
        deleted: mark(deleted),
    }
}

/// The edit that sets the property `name` of `owner` to the value `value` as the edit engine
/// holds it, or removes it.
pub(crate) fn property_edit(owner: PropertyOwner, name: &str, value: Option<&String>) -> Edit {
    let name = name.to_owned();
    let revision = value
        .filter(|_| is_revision_key(&name))
        .and_then(|value| revision_of(value));
    match revision {
        Some((stamp, xml)) => {
            let mark = stamp.mark();
            let element = element_of(&name, &mark);
            let xml = if element == name {
                xml.unwrap_or_default().to_owned()
            } else {
                format!("<{element}/>")
            };
            Edit::SetPropertyRevision {
                owner,
                name: element,
                xml,
                mark,
            }
        }
        None => Edit::SetPropertyElement {
            owner,
            name,
            xml: value.cloned(),
        },
    }
}

/// The changes that make the items `old` the items `new`. A change of whole paragraphs right
/// after a paragraph's end has no block of its own to go in when it reaches the end of the
/// items, or when it inserts before a table, so it moves one item to the left, to the end of
/// that paragraph's text: the same items, with the end that it followed last among those it
/// removes and inserts. A change that then touches the change before it joins it, so that no
/// two changes edit one place of the engine.
fn changes(old: &[Item], new: &[Item]) -> Vec<Change> {
    let is_end = |item: Option<&Item>| item == Some(&Item::End);
    let mut changes: Vec<Change> = Vec::new();
    for mut change in diff(old, new) {
        let end = change.old + change.delete;
        let after_end = change
            .old
            .checked_sub(1)
            .is_some_and(|before| is_end(old.get(before)));
        let removes_ends =
            change.delete == 0 || is_end(end.checked_sub(1).and_then(|last| old.get(last)));
        let inserts_ends = change.insert.is_empty()
            || is_end(
                change
                    .insert
                    .end
                    .checked_sub(1)
                    .and_then(|last| new.get(last)),
            );
        let blockless = match old.get(end) {
            None => true,
            Some(Item::Table(_)) => change.delete == 0,
            Some(_) => false,
        };
        if after_end && removes_ends && inserts_ends && blockless && change.insert.start > 0 {
            change.old -= 1;
            change.insert = change.insert.start - 1..change.insert.end - 1;
        }
        match changes.last_mut() {
            Some(last) if last.old + last.delete == change.old => {
                last.delete += change.delete;
                last.insert = last.insert.start..change.insert.end;
            }
            _ => changes.push(change),
        }
    }
    changes
}

/// The edits of one change: `delete` items from the item `at` give way to the items
/// `inserted`. Gives whether the items went to the start of the paragraph after the tables at
/// the start of the story.
fn change_edits(
    stretch: &Stretch<'_>,
    (at, delete): (usize, usize),
    inserted: &[Item],
    edits: &mut Vec<Edit>,
) -> Result<bool, CollabError> {
    let (first, from) = stretch.locate(at)?;
    if delete == 0 {
        return match stretch.kind(first) {
            Some(BlockKind::Paragraph) => {
                insert(
                    stretch.place(first, from, Affinity::After)?,
                    inserted,
                    edits,
                );
                Ok(false)
            }
            _ => insert_before_table(stretch, first, first.checked_sub(1), inserted, edits),
        };
    }
    let (last, to) = stretch.locate(at + delete)?;
    match (stretch.kind(first), stretch.kind(last)) {
        (Some(BlockKind::Paragraph), Some(BlockKind::Paragraph)) => {
            edits.push(stretch.removal((first, from), (last, to))?);
            insert(
                stretch.place(first, from, Affinity::After)?,
                inserted,
                edits,
            );
        }
        (Some(BlockKind::Paragraph), _) if from > 0 => {
            let Some((Item::End, body)) = inserted.split_last() else {
                return Err(CollabError::Diverged);
            };
            remove_tail(stretch, (first, from), last, edits)?;
            insert(stretch.place(first, from, Affinity::After)?, body, edits);
        }
        (Some(BlockKind::Table), Some(BlockKind::Paragraph)) => {
            if to > 0 {
                edits.push(stretch.removal((last, 0), (last, to))?);
            }
            let target = remove_into(stretch, first, last, edits)?;
            insert(stretch.place(target, 0, Affinity::After)?, inserted, edits);
        }
        _ => match remove_run(stretch, first, last, edits)? {
            Removed::Gone => {
                return insert_before_table(stretch, last, first.checked_sub(1), inserted, edits);
            }
            Removed::Kept { own, through } => {
                for table in first..own {
                    edits.push(stretch.table_edit(table)?);
                }
                match inserted.split_last() {
                    Some((Item::End, body)) => {
                        for table in through + 1..last {
                            edits.push(stretch.table_edit(table)?);
                        }
                        let to = stretch.paragraph(through)?.1.len();
                        edits.push(stretch.removal((own, 0), (through, to))?);
                        insert(stretch.place(own, 0, Affinity::After)?, body, edits);
                    }
                    _ => recreate_tables(stretch, own, last, inserted, edits)?,
                }
            }
        },
    }
    Ok(false)
}

/// What the removal of a run of whole blocks before a table did.
enum Removed {
    /// The blocks went.
    Gone,
    /// Nothing yet: no paragraph comes before the run, so its first paragraph `own` stays, and
    /// `through` is its last paragraph.
    Kept { own: usize, through: usize },
}

/// Removes the text of the paragraph `first` from the character `from` and the blocks after it
/// up to the block `end`, keeping the paragraph's end.
fn remove_tail(
    stretch: &Stretch<'_>,
    (first, from): (usize, usize),
    end: usize,
    edits: &mut Vec<Edit>,
) -> Result<(), CollabError> {
    let last_paragraph = stretch.paragraphs_in(first + 1..end).last().copied();
    let through = last_paragraph.unwrap_or(first);
    let to = stretch.paragraph(through)?.1.len();
    if through != first || from < to {
        edits.push(stretch.removal((first, from), (through, to))?);
    }
    for table in through + 1..end {
        edits.push(stretch.table_edit(table)?);
    }
    Ok(())
}

/// Removes the blocks from `first` up to the paragraph `next`, whose content then starts the
/// paragraph that the function gives: `next` itself, or the run's first paragraph when no
/// paragraph comes before the run.
fn remove_into(
    stretch: &Stretch<'_>,
    first: usize,
    next: usize,
    edits: &mut Vec<Edit>,
) -> Result<usize, CollabError> {
    let paragraphs = stretch.paragraphs_in(first..next);
    let before = first
        .checked_sub(1)
        .filter(|index| stretch.kind(*index) == Some(BlockKind::Paragraph));
    match (paragraphs.first(), paragraphs.last(), before) {
        (None, _, _) | (_, None, _) => {
            for table in first..next {
                edits.push(stretch.table_edit(table)?);
            }
            Ok(next)
        }
        (Some(_), Some(last), Some(before)) => {
            edits.push(Edit::ReplaceText {
                range: EditRange::new(stretch.end_of(before)?, stretch.end_of(*last)?),
                text: String::new(),
            });
            for table in last + 1..next {
                edits.push(stretch.table_edit(table)?);
            }
            Ok(next)
        }
        (Some(own), Some(_), None) => {
            for table in first..*own {
                edits.push(stretch.table_edit(table)?);
            }
            edits.push(stretch.removal((*own, 0), (next, 0))?);
            Ok(*own)
        }
    }
}

/// Removes the whole blocks from `first` up to the table `table`, when a paragraph comes before
/// them or none of them is a paragraph.
fn remove_run(
    stretch: &Stretch<'_>,
    first: usize,
    table: usize,
    edits: &mut Vec<Edit>,
) -> Result<Removed, CollabError> {
    let paragraphs = stretch.paragraphs_in(first..table);
    let (Some(own), Some(last)) = (paragraphs.first().copied(), paragraphs.last().copied()) else {
        for index in first..table {
            edits.push(stretch.table_edit(index)?);
        }
        return Ok(Removed::Gone);
    };
    let before = first
        .checked_sub(1)
        .filter(|index| stretch.kind(*index) == Some(BlockKind::Paragraph));
    if let Some(before) = before {
        edits.push(Edit::ReplaceText {
            range: EditRange::new(stretch.end_of(before)?, stretch.end_of(last)?),
            text: String::new(),
        });
        for index in last + 1..table {
            edits.push(stretch.table_edit(index)?);
        }
        return Ok(Removed::Gone);
    }
    Ok(Removed::Kept { own, through: last })
}

/// Inserts `inserted`, whole blocks, before the table `table`, after the block `before` that
/// stays: at the end of that paragraph, after a new paragraph end, or, when no paragraph comes
/// before the table, at the start of the first paragraph after the tables there, which the
/// tables are made again in front of. Gives whether the items went to that paragraph.
fn insert_before_table(
    stretch: &Stretch<'_>,
    table: usize,
    before: Option<usize>,
    inserted: &[Item],
    edits: &mut Vec<Edit>,
) -> Result<bool, CollabError> {
    let Some((Item::End, body)) = inserted.split_last() else {
        return if inserted.is_empty() {
            Ok(false)
        } else {
            Err(CollabError::Diverged)
        };
    };
    if let Some(before) = before.filter(|index| stretch.kind(*index) == Some(BlockKind::Paragraph))
    {
        let mut items = Vec::with_capacity(inserted.len());
        items.push(Item::End);
        items.extend(body.iter().cloned());
        insert(stretch.end_of(before)?, &items, edits);
        return Ok(false);
    }
    let mut next = table;
    let mut items = inserted.to_vec();
    while stretch.kind(next) == Some(BlockKind::Table) {
        edits.push(stretch.table_edit(next)?);
        items.push(stretch.table_item(next)?);
        next += 1;
    }
    insert(stretch.place(next, 0, Affinity::After)?, &items, edits);
    Ok(true)
}

/// Removes the paragraph `kept` and the tables from there up to the first paragraph after the
/// table `table`, whose content the paragraph `kept` then takes, and makes the tables again in
/// front of it after `inserted`, since the engine keeps a paragraph before a table at the start
/// of a story.
fn recreate_tables(
    stretch: &Stretch<'_>,
    kept: usize,
    table: usize,
    inserted: &[Item],
    edits: &mut Vec<Edit>,
) -> Result<(), CollabError> {
    let mut next = table;
    let mut items = inserted.to_vec();
    while stretch.kind(next) == Some(BlockKind::Table) {
        items.push(stretch.table_item(next)?);
        next += 1;
    }
    edits.push(stretch.removal((kept, 0), (next, 0))?);
    insert(stretch.place(kept, 0, Affinity::After)?, &items, edits);
    Ok(())
}

/// Inserts the items `items` at `at`, in their order: text, objects, the end of a paragraph as
/// a split and a table as a new table of one cell. A transaction reads the place of each edit
/// after the edits before it, and a place that text went in at moves after that text, so each
/// item goes in at `at` after the items before it.
fn insert(at: EditPosition, items: &[Item], edits: &mut Vec<Edit>) {
    let at = EditPosition::new(at.paragraph, at.offset, Affinity::After);
    let mut text = String::new();
    let flush = |text: &mut String, edits: &mut Vec<Edit>| {
        if !text.is_empty() {
            edits.push(Edit::ReplaceText {
                range: EditRange::caret(at),
                text: std::mem::take(text),
            });
        }
    };
    for item in items {
        match item {
            Item::Char(ch, None) => text.push(*ch),
            Item::Char(_, Some(object)) => {
                flush(&mut text, edits);
                edits.push(Edit::InsertObject {
                    at,
                    xml: object_parts(&object.value).1.to_owned(),
                    files: Vec::new(),
                });
            }
            Item::End => {
                flush(&mut text, edits);
                edits.push(Edit::SplitParagraph { at });
            }
            Item::Table(_) => {
                flush(&mut text, edits);
                edits.push(Edit::InsertTable {
                    at,
                    table: NewTable::new(1, 1, NEW_TABLE_WIDTH),
                });
            }
        }
    }
    flush(&mut text, edits);
}

/// The byte where each character of `paragraph` starts, and its length at the end.
fn byte_places(paragraph: &Paragraph) -> Vec<usize> {
    let mut places = Vec::with_capacity(paragraph.len() + 1);
    let mut at = 0;
    for ch in paragraph.chars() {
        places.push(at);
        at += ch.len_utf8();
    }
    places.push(at);
    places
}

/// The formatting edits that make the paragraph `node`, which holds `engine`, hold the marks
/// and the properties of `wanted`, whose text is the same: its hyperlinks, the properties of
/// the runs of each character and the properties of the paragraph and of its mark.
pub(crate) fn format_edits(
    node: NodeKey,
    engine: &Paragraph,
    wanted: &Paragraph,
) -> Result<Vec<Edit>, CollabError> {
    if !engine.chars().eq(wanted.chars()) {
        return Err(CollabError::Diverged);
    }
    let places = byte_places(engine);
    let range = |from: usize, to: usize| {
        let byte = |index: usize| places.get(index).copied().unwrap_or(0);
        EditRange::new(
            EditPosition::new(node, byte(from), Affinity::After),
            EditPosition::new(node, byte(to), Affinity::Before),
        )
    };
    let (engine_marks, wanted_marks) = (engine.char_marks(), wanted.char_marks());
    let mut edits = link_edits(&engine_marks, &wanted_marks, &range);
    let relinked = !edits.is_empty() && engine_marks.iter().any(|marks| is_revised(marks));
    if relinked {
        // A hyperlink goes around and within no tracked change: they go first and come again.
        edits.insert(0, set_revisions(range(0, engine_marks.len()), None, None));
    }
    for key in mark_keys(&engine_marks, &wanted_marks) {
        let current: Vec<Option<&String>> =
            engine_marks.iter().map(|marks| marks.get(key)).collect();
        let target: Vec<Option<&String>> =
            wanted_marks.iter().map(|marks| marks.get(key)).collect();
        for (from, to) in differing_stretches(&current, &target) {
            edits.push(property_edit(
                PropertyOwner::Runs(range(from, to)),
                key,
                target.get(from).copied().flatten(),
            ));
        }
    }
    let current = if relinked {
        vec![(None, None); engine_marks.len()]
    } else {
        revisions(&engine_marks)
    };
    let target = revisions(&wanted_marks);
    for (from, to) in differing_stretches(&current, &target) {
        let (inserted, deleted) = target.get(from).copied().unwrap_or_default();
        edits.push(set_revisions(range(from, to), inserted, deleted));
    }
    let revised = relinked || current != target;
    set_fields((&engine_marks, &wanted_marks), revised, &range, &mut edits);
    edits.extend(property_edits(node, &engine.properties, &wanted.properties));
    Ok(edits)
}

/// The shown values of the insertion and of the deletion of each character of the marks `marks`.
fn revisions<'a>(marks: &[&'a Marks]) -> Vec<(Option<&'a str>, Option<&'a str>)> {
    marks
        .iter()
        .map(|marks| {
            (
                marks.get(INSERTED).map(String::as_str),
                marks.get(DELETED).map(String::as_str),
            )
        })
        .collect()
}

/// Whether a tracked change inserted or deleted a character of the marks `marks`.
fn is_revised(marks: &Marks) -> bool {
    marks.contains_key(INSERTED) || marks.contains_key(DELETED)
}

/// The edits that make the characters whose marks are `engine` hold the hyperlinks of the
/// characters whose marks are `wanted`, where `range` is the range of the characters from
/// one to the end of another.
fn link_edits(
    engine: &[&Marks],
    wanted: &[&Marks],
    range: &impl Fn(usize, usize) -> EditRange,
) -> Vec<Edit> {
    let link_of_char = |marks: &&Marks| marks.get(LINK).cloned();
    let engine_links: Vec<Option<String>> = engine.iter().map(link_of_char).collect();
    let wanted_links: Vec<Option<String>> = wanted.iter().map(link_of_char).collect();
    let mut edits = Vec::new();
    if engine_links == wanted_links {
        return edits;
    }
    if engine_links.iter().any(Option::is_some) {
        edits.push(Edit::RemoveHyperlink {
            range: range(0, engine.len()),
            style: None,
        });
    }
    for (from, to, value) in runs_of(&wanted_links) {
        if let Some((target, tooltip)) = value.as_deref().and_then(link_of) {
            edits.push(hyperlink(range(from, to), target, tooltip));
        }
    }
    edits
}

/// Makes `edits`, which give the characters whose marks are `engine` the other marks of `wanted`,
/// give them its fields too. Each tracked change holds the whole of a field or none of it, so the
/// fields go first and come again when the tracked changes change (`revised`).
fn set_fields(
    (engine, wanted): (&[&Marks], &[&Marks]),
    revised: bool,
    range: &impl Fn(usize, usize) -> EditRange,
    edits: &mut Vec<Edit>,
) {
    let field_of_char = |marks: &&Marks| marks.get(FIELD).cloned();
    let held: Vec<Option<String>> = engine.iter().map(field_of_char).collect();
    let new: Vec<Option<String>> = wanted.iter().map(field_of_char).collect();
    let has = |fields: &[Option<String>]| fields.iter().any(Option::is_some);
    if held == new && !(revised && has(&held)) {
        return;
    }
    if has(&held) {
        let edit = Edit::SetField {
            range: range(0, engine.len()),
            instruction: None,
        };
        edits.insert(0, edit);
    }
    for (from, to, instruction) in runs_of(&new) {
        edits.push(Edit::SetField {
            range: range(from, to),
            instruction,
        });
    }
}

/// The keys of the marks of the characters of `engine` and `wanted` that set run properties,
/// in the order of their first use.
fn mark_keys<'a>(engine: &[&'a Marks], wanted: &[&'a Marks]) -> Vec<&'a String> {
    let mut keys: Vec<&String> = Vec::new();
    for key in engine.iter().chain(wanted).flat_map(|marks| marks.keys()) {
        if !matches!(key.as_str(), LINK | FIELD | OBJECT | INSERTED | DELETED)
            && !keys.contains(&key)
        {
            keys.push(key);
        }
    }
    keys
}

/// The name of the element that the property `name` of the value `value` is in the engine.
fn held_name(name: &str, value: &str) -> String {
    let revision = revision_of(value).filter(|_| is_revision_key(name));
    revision.map_or_else(
        || name.to_owned(),
        |(stamp, _)| element_of(name, &stamp.mark()),
    )
}

/// The edits that make the properties `current` of the paragraph `node` the properties
/// `wanted`.
fn property_edits(node: NodeKey, current: &Marks, wanted: &Marks) -> Vec<Edit> {
    let mut edits = Vec::new();
    let owner_of = |key: &str| -> Option<(PropertyOwner, String)> {
        key.strip_prefix(PARAGRAPH_KEY)
            .map(|name| (PropertyOwner::Paragraph(node), name.to_owned()))
            .or_else(|| {
                key.strip_prefix(MARK_KEY)
                    .map(|name| (PropertyOwner::Mark(node), name.to_owned()))
            })
    };
    for (key, value) in wanted {
        if current.get(key) != Some(value)
            && let Some((owner, name)) = owner_of(key)
        {
            // What was inserted and becomes moved is another element, and the other way around.
            let held = current.get(key).map(|held| held_name(&name, held));
            if let Some(held) = held.filter(|held| *held != held_name(&name, value)) {
                edits.push(property_edit(owner, &held, None));
            }
            edits.push(property_edit(owner, &name, Some(value)));
        }
    }
    for (key, value) in current {
        if !wanted.contains_key(key)
            && let Some((owner, name)) = owner_of(key)
        {
            edits.push(property_edit(owner, &held_name(&name, value), None));
        }
    }
    edits
}

/// The edit that makes the text of `range` a hyperlink to `target` with the tip `tooltip`.
fn hyperlink(range: EditRange, target: LinkTarget, tooltip: Option<String>) -> Edit {
    Edit::SetHyperlink {
        range,
        target,
        style: None,
        tooltip,
    }
}

/// The edits that give the drawing `drawing` the parts `parts`, whose pictures come from
/// `media`.
pub(crate) fn part_edits(
    drawing: NodeKey,
    parts: Vec<(ObjectPart, String)>,
    media: &Media,
) -> Vec<Edit> {
    parts
        .into_iter()
        .map(|(part, value)| Edit::SetObjectPart {
            object: drawing,
            part,
            files: media.files_of(&value),
            value,
        })
        .collect()
}

/// The edits that make the drawings in the text of the paragraph of the elements `elements`,
/// which holds `engine`, those of `wanted`, whose objects are the same but for their parts.
pub(crate) fn object_edits(
    elements: &ParagraphElements,
    (engine, wanted): (&Paragraph, &Paragraph),
    media: &Media,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    let places = byte_places(engine);
    let marks = engine.char_marks().into_iter().zip(wanted.char_marks());
    for (at, (held, wanted)) in places.into_iter().zip(marks) {
        let (Some(held), Some(wanted)) = (held.get(OBJECT), wanted.get(OBJECT)) else {
            continue;
        };
        let drawing = elements.spans.iter().find(|span| span.range.start == at);
        if let Some(drawing) = drawing.and_then(|span| span.drawing)
            && let Some(parts) = changed_parts(held, wanted)
        {
            edits.extend(part_edits(drawing, parts, media));
        }
    }
    edits
}

/// The runs of equal values of `values` that hold a value, with where each starts and ends.
fn runs_of(values: &[Option<String>]) -> Vec<(usize, usize, Option<String>)> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < values.len() {
        let value = values.get(index).cloned().flatten();
        let start = index;
        while index < values.len() && values.get(index).cloned().flatten() == value {
            index += 1;
        }
        if value.is_some() {
            runs.push((start, index, value));
        }
    }
    runs
}
