//! The bridge between the edit engine's copy of a document and the shared document
//! (**Collaboration bridge**). It knows, for each block of the body, the engine's element and
//! the ID and the length of the block in the shared document's text, for each table its element
//! and the IDs of its rows, columns and cells, and for each cell its table and its key.
//!
//! A local commit goes into the shared document as the changes of the blocks that it touched:
//! the bridge finds the blocks of the body between the first and the last block that changed,
//! the cells, the tables and the stories besides the body whose own elements changed, and writes the engine's content of
//! each over what the shared document holds there, character by character. A remote update
//! comes into the engine the other way: the bridge reads the blocks of the shared document
//! around the characters that the update changed, and makes the engine's blocks there hold
//! them with as few edits as it can, outside the engine's history, so that the layout lays out
//! only the paragraphs that changed.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use f_office::transaction::{
    Affinity, Block, BlockChange, ChangeSet, Commit, Edit, EditPosition, GridSlot, NodeKey,
    PropertyOwner, SourceDocument, StoryKey, TextField,
};
use loro::{ContainerID, ContainerTrait, Index, LoroDoc, LoroText};

use crate::CollabError;
use crate::anchors::Hidden;
use crate::comments::Comments;
use crate::content::{BlockContent, BlockKind, Marks, Paragraph, complete, paragraph_of};
use crate::definitions::{self, BaseDefinitions, Writing};
use crate::delta::CollabDelta;
use crate::diff::diff;
use crate::drawing::is_floating;
use crate::engine::{
    EngineBlock, block_node, engine_blocks, format_edits, object_edits, property_edit, text_edits,
};
use crate::groups::Groups;
use crate::media::{FirstPictures, Media};
use crate::stamp::Pen;
use crate::store::{COMMENTS, STORIES, Story, TABLES, signed, stored_chars};
use crate::stories::{margin_ids, named_story};
use crate::table::{
    CellKey, EngineTable, SharedTable, TableIds, cell_story, engine_table, ensure_cell_story,
    shared_table, table_ids, write_cell_entry, write_table,
};

/// The origin of the commits that write the engine's changes into the shared document, whose
/// events the bridge does not take back.
pub(crate) const ENGINE_ORIGIN: &str = "f-office/engine";

/// The edit engine as the bridge drives it: its source, and transactions outside its history.
pub(crate) trait EngineHost {
    /// The current version of the source.
    fn source(&self) -> &SourceDocument;

    /// Runs `edits` as one transaction outside the source's history.
    ///
    /// # Errors
    ///
    /// Returns the engine's refusal.
    fn transact(&mut self, edits: &[Edit]) -> Result<Commit, CollabError>;

    /// Sets the revision author of the source, whose name a new comment takes.
    fn set_author(&mut self, author: Option<String>);
}

impl EngineHost for SourceDocument {
    fn source(&self) -> &SourceDocument {
        self
    }

    fn transact(&mut self, edits: &[Edit]) -> Result<Commit, CollabError> {
        self.apply(edits, None, f_office::transaction::HistoryMode::Outside)
            .map_err(CollabError::from)
    }

    fn set_author(&mut self, author: Option<String>) {
        self.set_revision_author(author);
    }
}

/// A block of a story of the engine as the shared document holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) node: NodeKey,
    kind: BlockKind,
    /// The ID of its paragraph mark or of its table; none for a paragraph that the shared
    /// document holds without a paragraph mark.
    pub(crate) id: Option<String>,
    /// The number of its characters in the story's text.
    len: usize,
}

impl Entry {
    /// The entry of the engine's block `node`, which holds `content` as the shared document
    /// reads it.
    fn of(node: NodeKey, content: &BlockContent) -> Self {
        let (kind, id) = match content {
            BlockContent::Paragraph(paragraph) => (BlockKind::Paragraph, paragraph.id.clone()),
            BlockContent::Table(id) => (BlockKind::Table, id.clone()),
        };
        Self {
            node,
            kind,
            id,
            len: stored_chars(content).len(),
        }
    }

    /// The entry of an empty paragraph that the shared document does not hold.
    const fn implied(node: NodeKey) -> Self {
        Self {
            node,
            kind: BlockKind::Paragraph,
            id: None,
            len: 0,
        }
    }

    /// Whether the story's text ends it with a character of its own: a paragraph mark or a
    /// table's character.
    const fn ended(&self) -> bool {
        matches!(self.kind, BlockKind::Table) || self.id.is_some()
    }

    /// Whether it is a paragraph whose paragraph mark the story's text holds.
    const fn marked_paragraph(&self) -> bool {
        matches!(self.kind, BlockKind::Paragraph) && self.id.is_some()
    }

    /// The number of its characters before its paragraph mark, when the story's text holds
    /// one.
    const fn text_len(&self) -> usize {
        if self.id.is_some() {
            self.len.saturating_sub(1)
        } else {
            self.len
        }
    }

    /// The offset in it of the character `index` of the story's text, when it starts at the
    /// character `start` and the character falls in its text or at the end of it.
    fn offset_of(&self, start: usize, index: usize) -> Option<usize> {
        (start..=start + self.text_len())
            .contains(&index)
            .then(|| index - start)
    }
}

/// A table of the engine as the shared document holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    node: NodeKey,
    ids: TableIds,
}

/// Where a story of the engine stands: the body, a table cell, or a story besides the body.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    Body,
    Cell(NodeKey),
    /// Another story than the body.
    Story(StoryKey),
}

impl Place {
    /// The blocks of the story in `source`.
    fn blocks(self, source: &SourceDocument) -> Result<Vec<Block>, CollabError> {
        match self {
            Self::Body => Ok(source.body_blocks()),
            Self::Cell(cell) => Ok(source.cell_blocks(cell)?),
            Self::Story(story) => Ok(source.story_blocks(story)),
        }
    }
}

/// Whether the part `name` holds relationships.
fn relationships(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rels"))
}

/// Whether the part `name` is one that the edits of comments change: a comments part, or the
/// list of the people in them.
fn comment_part(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.starts_with("comments") || file == "people.xml"
}

/// Whether the part `name` lists the content types of the package's parts, which a new part
/// changes.
fn content_types(name: &str) -> bool {
    name == "[Content_Types].xml"
}

/// Whether the part `name` is the file of a picture, whose bytes the shared document names.
fn picture_part(name: &str) -> bool {
    let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
    folder.rsplit('/').next() == Some("media")
}

/// Whether the part `name` is the styles part, the numbering part or the settings part of
/// `source`, whose definitions and switch of Track Changes the shared document holds.
fn defining_part(source: &SourceDocument, name: &str) -> bool {
    [
        source.styles_part(),
        source.numbering_part(),
        source.settings_part(),
    ]
    .iter()
    .any(|part| part.as_deref() == Some(name))
}

/// Whether the mark of the paragraph `node` of `source` is deleted by a tracked change.
fn has_deleted_mark(source: &SourceDocument, node: NodeKey) -> bool {
    source.paragraph_elements(node).is_ok_and(|elements| {
        elements.mark.iter().any(|element| {
            element.revision.is_some()
                && (element.name.ends_with(":del") || element.name.ends_with(":moveFrom"))
        })
    })
}

/// Whether the edit `edit` leaves the blocks of its story as they were: text replaced within one
/// paragraph, or an object put into one.
fn keeps_blocks(edit: &Edit) -> bool {
    match edit {
        Edit::ReplaceText { range, .. } => range.start.paragraph == range.end.paragraph,
        Edit::InsertObject { .. } | Edit::SetRevisions { .. } | Edit::RemoveFloating { .. } => true,
        _ => false,
    }
}

/// What a local commit changed: blocks of the body, tables by their own elements, cells, and
/// stories besides the body.
#[derive(Default)]
struct Dirty {
    body: HashSet<NodeKey>,
    /// The tables whose own elements changed, each by the engine's table that holds them.
    tables: BTreeMap<String, NodeKey>,
    cells: BTreeMap<(String, CellKey), NodeKey>,
    stories: BTreeSet<(String, StoryKey)>,
}

/// What a remote update can change besides the texts and the tables.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Other {
    /// The headers or the footers of a section, or the properties of the last section.
    Margins,
    Comments,
    /// The definitions or the settings.
    Definitions,
}

/// What a remote update changed, from its deltas.
#[derive(Default)]
struct Work {
    /// The characters of the body's text that changed, in the text after the update: from the
    /// first to the end of the last.
    hull: Option<(usize, usize)>,
    paragraphs: BTreeSet<String>,
    tables: BTreeSet<String>,
    cells: BTreeSet<(String, CellKey)>,
    /// The stories besides the body that changed.
    stories: BTreeSet<String>,
    /// What else changed.
    others: BTreeSet<Other>,
    /// Whether the copy reads the whole document again.
    all: bool,
}

impl Work {
    fn of(deltas: &[CollabDelta]) -> Self {
        let mut work = Self::default();
        for delta in deltas {
            match delta {
                CollabDelta::Body {
                    start,
                    removed,
                    inserted,
                } => work.splice(*start, *removed, *inserted),
                CollabDelta::Paragraph { id } => {
                    work.paragraphs.insert(id.clone());
                }
                CollabDelta::Table { id } => {
                    work.tables.insert(id.clone());
                }
                CollabDelta::Cell { table, row, column } => {
                    work.cells.insert((
                        table.clone(),
                        CellKey {
                            row: row.clone(),
                            column: column.clone(),
                        },
                    ));
                }
                CollabDelta::Story { id } => {
                    work.stories.insert(id.clone());
                }
                CollabDelta::Margins => work.note(Other::Margins),
                CollabDelta::Comment { .. } => work.note(Other::Comments),
                CollabDelta::Definition { .. } | CollabDelta::Settings => {
                    work.note(Other::Definitions);
                }
                CollabDelta::Document => work.all = true,
            }
        }
        work
    }

    fn note(&mut self, other: Other) {
        self.others.insert(other);
    }

    /// Whether the update changed `other`, or the copy reads the whole document again.
    fn has(&self, other: Other) -> bool {
        self.all || self.others.contains(&other)
    }

    /// Takes in that `removed` characters from `start` gave way to `inserted`, in the text as
    /// the changes before left it.
    fn splice(&mut self, start: usize, removed: usize, inserted: usize) {
        let end = start + inserted;
        self.hull = Some(match self.hull {
            None => (start, end),
            Some((first, last)) => {
                let moved = |at: usize| {
                    if at <= start {
                        at
                    } else if at >= start + removed {
                        at - removed + inserted
                    } else {
                        start
                    }
                };
                (moved(first).min(start), moved(last).max(end))
            }
        });
    }
}

/// What is left of the blocks of a story once their text is that of the shared document.
#[derive(Default)]
struct Pass<'w> {
    /// The edits of the formatting, the tracked changes and the drawings in the text.
    format: Vec<Edit>,
    /// The tables with their IDs.
    tables: Vec<(NodeKey, String)>,
    /// The keys of the stories of new objects.
    stories: Vec<String>,
    /// The paragraphs that hold floating drawings, or are to hold some, as they are to be.
    floating: Vec<(NodeKey, &'w Paragraph)>,
    entries: Vec<Entry>,
}

/// The bridge of one copy (**Collaboration bridge**).
#[derive(Clone, Debug, Default)]
pub(crate) struct Bridge {
    body: Vec<Entry>,
    /// The engine's tables by the IDs of the shared tables that they hold: one for an ID, or
    /// several (**twins**) after several copies brought the character of one table back, which
    /// then stands in the text more than once.
    tables: HashMap<String, Vec<Known>>,
    table_of: HashMap<NodeKey, String>,
    /// The IDs of the tables with twins that this copy wrote, whose twins the engine does not
    /// hold so yet.
    pub(crate) stale_tables: BTreeSet<String>,
    cells: HashMap<NodeKey, (String, CellKey)>,
    /// The engine's stories besides the body by their keys in the shared document: one for a
    /// key, or several (**twins**) after several copies brought the character of one note back,
    /// which then stands in the text more than once.
    pub(crate) stories: HashMap<String, Vec<StoryKey>>,
    /// The keys of the stories with twins that this copy wrote, whose twins the engine does not
    /// hold so yet.
    pub(crate) stale: BTreeSet<String>,
    /// Whether this copy wrote a cell that the shared document did not hold, such as one whose
    /// column an undo of another copy took away: a comment that lost its place with the cell may
    /// have it again.
    pub(crate) revived: bool,
    /// The key of each of those stories by its element.
    pub(crate) story_ids: HashMap<NodeKey, String>,
    /// The IDs of the relationships of the headers and the footers of the first version's
    /// sections.
    pub(crate) margin_ids: BTreeSet<String>,
    /// The markup of the properties of the first version's last section.
    pub(crate) first_section: String,
    /// Whether the bridge writes the first version without its stories besides the body.
    pub(crate) first: bool,
    /// The keys of the stories that the engine's document has and the shared one does not hold
    /// yet, which [`Bridge::write_born`] writes.
    pub(crate) born: Vec<String>,
    /// Whether the shared document holds none of the tracked changes of its first version, since
    /// its form is the first and the file had some: then the bridge neither reads nor writes
    /// tracked changes and comments.
    pub(crate) plain: bool,
    pub(crate) comments: Comments,
    /// The definitions and the switch of Track Changes of the first version.
    pub(crate) base: BaseDefinitions,
    /// The IDs of the tracked moves in the shared document by the names by which the engine knows
    /// them, but for those whose names tell their IDs.
    pub(crate) moves: BTreeMap<String, String>,
    /// The IDs of the floating drawings in the shared document by their elements.
    pub(crate) floating: HashMap<NodeKey, String>,
    /// What the copy knows of their groups.
    pub(crate) groups: Groups,
    /// Where the floating drawings stood that this copy moved, by their IDs.
    pub(crate) moved: BTreeMap<String, (String, Marks)>,
    /// The paragraphs that hold a floating drawing which another paragraph shows.
    pub(crate) hidden: Hidden,
    /// The pictures of the first version, which keep the IDs of the file: none while the bridge
    /// writes the first version for the forms that know no floating drawing.
    pub(crate) pictures: Option<FirstPictures>,
    /// The pictures of the copy.
    pub(crate) media: Media,
    /// The fields of an agent's file that the file before it lacks ([`crate::stories::Reading::new_fields`]).
    pub(crate) new_fields: Option<HashSet<NodeKey>>,
}

impl Bridge {
    /// Writes the body of `source` and its tables into the empty shared document `doc`, without
    /// the stories besides the body ([`Self::write_first_stories`]), and
    /// gives the bridge of the two. The same source and the same IDs give the same operations,
    /// so that each copy can know the IDs of a document's first version.
    pub(crate) fn import(
        doc: &LoroDoc,
        source: &SourceDocument,
        pen: &mut Pen<'_>,
    ) -> Result<Self, CollabError> {
        let mut bridge = Self {
            first: true,
            margin_ids: margin_ids(source.main()),
            ..Self::default()
        };
        let nodes = source.body_blocks();
        let story = Story::body(doc);
        let stored: &[BlockContent] = &[];
        let entries = bridge.write_story(
            (doc, source),
            &story,
            (0, stored),
            &nodes,
            (None, None),
            pen,
        )?;
        bridge.body = entries;
        bridge.base = BaseDefinitions::of(source);
        Ok(bridge)
    }

    /// Makes the shared document `doc` hold the whole body of `source` and its tables, as the
    /// edits of an agent that wrote a new file do: each block that both share keeps its IDs,
    /// and the characters of the others change one by one. `comments` are the comments of the
    /// shared document by their IDs in the file that the agent read, `read` the file with its
    /// bridge, none for one without stories besides the body, `first` the bridge of the first
    /// version and `pictures` those of its pictures that the file names as it does. The new stories come after it
    /// ([`Self::write_born`]).
    pub(crate) fn rewrite(
        doc: &LoroDoc,
        source: &SourceDocument,
        (comments, read, first): (Comments, Option<&(SourceDocument, Self)>, &Self),
        pictures: FirstPictures,
        pen: &mut Pen<'_>,
    ) -> Result<Self, CollabError> {
        let mut bridge = Self {
            comments,
            margin_ids: first.margin_ids.clone(),
            first_section: first.first_section.clone(),
            media: first.media.clone(),
            pictures: Some(pictures),
            new_fields: Some(new_fields(source, read.map(|(was, _)| was))),
            ..Self::default()
        };
        if let Some((was, known)) = read {
            bridge.know_as_in(source, (was, known));
            pen.hidden = known.hidden.of_drawings(&bridge.floating).kept();
        }
        let story = Story::body(doc);
        let stored = story.read_all()?;
        let nodes = source.body_blocks();
        let entries = bridge.write_story(
            (doc, source),
            &story,
            (0, &stored),
            &nodes,
            (None, None),
            pen,
        )?;
        bridge.body = entries;
        let known: BTreeMap<String, StoryKey> = bridge
            .stories
            .iter()
            .filter_map(|(id, stories)| Some((id.clone(), *stories.first()?)))
            .collect();
        for (id, story) in known {
            bridge.write_named((doc, source), &id, story, pen)?;
        }
        bridge.write_margins(doc, source, pen)?;
        bridge.write_comments(doc, source, pen)?;
        Ok(bridge)
    }

    /// Writes the changes `changes` of a commit whose source hides tracked changes, `source`
    /// being its shown text, as [`Self::write_commit`] does: a change of a paragraph that such a
    /// source shows may be one of the paragraphs with deleted marks before it, whose content it
    /// shows as its own.
    pub(crate) fn write_shown_commit(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        changes: &ChangeSet,
        pen: &mut Pen<'_>,
    ) -> Result<bool, CollabError> {
        let mut changes = changes.clone();
        let mut touched: HashSet<NodeKey> = changes
            .text
            .iter()
            .map(|change| change.paragraph)
            .chain(changes.blocks.iter().copied().map(BlockChange::node))
            .collect();
        let mut stories: Vec<StoryKey> = touched
            .iter()
            .filter_map(|node| source.story_of(*node))
            .chain([StoryKey::Body])
            .collect();
        stories.sort_unstable();
        stories.dedup();
        let nodes: Vec<Option<NodeKey>> = stories
            .into_iter()
            .flat_map(|story| {
                let blocks = source.story_blocks(story).into_iter().map(block_node);
                blocks.chain([None])
            })
            .collect();
        for pair in nodes.windows(2).rev() {
            let [Some(before), Some(after)] = pair else {
                continue;
            };
            if touched.contains(after)
                && !touched.contains(before)
                && has_deleted_mark(source, *before)
            {
                touched.insert(*before);
                changes.blocks.push(BlockChange::Changed { node: *before });
            }
        }
        self.write_commit(doc, source, &changes, pen)
    }

    /// Writes the changes `changes` of a commit of `source` into the shared document `doc`, and
    /// says whether the commit changed the styles, the numbering or the settings, whose
    /// definitions [`Self::write_definitions`] writes after it.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NotShared`] for a commit that changed what the shared document
    /// does not hold: a part other than relationships, the content types, the files of pictures, those of the headers,
    /// the footers and the notes, the styles, the numbering, the settings and those of the
    /// comments, a comment of
    /// the first version that a shared document of the first form does not hold, or any commit
    /// that leaves Word's switch of Track Changes on in such a document, which holds no tracked
    /// changes.
    pub(crate) fn write_commit(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        changes: &ChangeSet,
        pen: &mut Pen<'_>,
    ) -> Result<bool, CollabError> {
        let commented = changes.parts.iter().any(|part| comment_part(part));
        let defined = changes.parts.iter().any(|part| defining_part(source, part));
        let shared = |part: &String| {
            relationships(part)
                || content_types(part)
                || source.is_story_part(part)
                || picture_part(part)
                || defining_part(source, part)
                || (!self.plain && comment_part(part))
        };
        if !changes.parts.iter().all(shared)
            || (commented && !self.comments.keeps_unshared(source))
            || (self.plain && source.tracks_revisions())
        {
            return Err(CollabError::NotShared);
        }
        if changes
            .blocks
            .iter()
            .any(|block| !matches!(block, BlockChange::Changed { .. }))
        {
            pen.learn(doc);
        }
        let left = self.left_behind(source);
        let touched: Vec<NodeKey> = changes
            .text
            .iter()
            .map(|change| change.paragraph)
            .chain(changes.blocks.iter().copied().map(BlockChange::node))
            .chain(left)
            .collect();
        let held = self.drawings_in(doc, source, &touched);
        self.write_touched(doc, source, &touched, pen)?;
        let holds = self.drawings_in(doc, source, &touched);
        self.note_moves(held, &holds);
        // A change of the settings may turn the even pages' own headers and footers on or off.
        if defined
            || touched
                .iter()
                .any(|node| node.part() != 0 || source.is_section(*node))
        {
            self.write_margins(doc, source, pen)?;
        }
        self.prune(source);
        if commented || !self.comments.is_empty() {
            self.write_comments(doc, source, pen)?;
        }
        Ok(defined)
    }

    /// Writes the blocks, the tables, the cells and the stories of `source` that hold the elements
    /// `touched` into the shared document `doc`.
    pub(crate) fn write_touched(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        touched: &[NodeKey],
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        pen.hidden = self.hidden.kept();
        let nodes = source.body_blocks();
        let body_nodes: HashSet<NodeKey> = self
            .body
            .iter()
            .map(|entry| entry.node)
            .chain(nodes.iter().copied().filter_map(block_node))
            .collect();
        let mut dirty = Dirty::default();
        for node in touched {
            self.classify(source, *node, &body_nodes, &mut dirty);
        }
        self.write_body(doc, source, &nodes, &dirty.body, pen)?;
        for (id, node) in &dirty.tables {
            if !attached(source, *node) {
                continue;
            }
            let cells: BTreeSet<CellKey> = dirty
                .cells
                .keys()
                .filter(|(table, _)| table == id)
                .map(|(_, key)| key.clone())
                .collect();
            self.write_table_of((doc, source), *node, id, Some(&cells), pen)?;
        }
        for ((id, key), cell) in &dirty.cells {
            if !dirty.tables.contains_key(id) && attached(source, *cell) {
                self.write_cell((doc, source), id, key, *cell, pen)?;
            }
        }
        for (id, story) in &dirty.stories {
            if source.has_story(*story) {
                self.write_named((doc, source), id, *story, pen)?;
            }
        }
        Ok(())
    }

    /// Writes into the shared document `doc` the definitions and the switch of Track Changes
    /// of `source` that differ from those that it holds, after a commit that changed them.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] when `doc` holds a definition of another form, and the
    /// CRDT's errors.
    pub(crate) fn write_definitions(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
    ) -> Result<(), CollabError> {
        definitions::write(doc, source, &self.base, Writing::All)
    }

    /// Adds to `dirty` what the change of the element `node` changed: the table whose own
    /// element it is or holds it outside a cell, the cell whose story holds it, the story besides
    /// the body that holds it, or the block of the body that holds it.
    fn classify(
        &self,
        source: &SourceDocument,
        node: NodeKey,
        body: &HashSet<NodeKey>,
        dirty: &mut Dirty,
    ) {
        let part = source.part_of(node);
        let mut at = Some(node);
        while let Some(current) = at {
            if let Some(id) = self.story_ids.get(&current) {
                let story = self.story_at(id, current);
                dirty.stories.extend(story.map(|story| (id.clone(), story)));
                return;
            }
            if let Some(id) = self.table_of.get(&current) {
                dirty.tables.insert(id.clone(), current);
                return;
            }
            if let Some((id, key)) = self.cells.get(&current) {
                dirty.cells.insert((id.clone(), key.clone()), current);
                return;
            }
            if body.contains(&current) {
                dirty.body.insert(current);
                return;
            }
            at = part.parent(current);
        }
    }

    /// Writes the blocks of the body from the first that changed to the last into the shared
    /// document: those whose element is new, moved or in `dirty`.
    fn write_body(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        nodes: &[Block],
        dirty: &HashSet<NodeKey>,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let keys: Vec<Option<NodeKey>> = nodes.iter().copied().map(block_node).collect();
        let same = |entry: &Entry, key: Option<&Option<NodeKey>>| {
            key.copied().flatten() == Some(entry.node) && !dirty.contains(&entry.node)
        };
        let mut first = 0;
        while let Some(entry) = self.body.get(first)
            && first < keys.len()
            && same(entry, keys.get(first))
        {
            first += 1;
        }
        let mut tail = 0;
        while tail < self.body.len() - first && tail < keys.len() - first {
            let old = self.body.get(self.body.len() - 1 - tail);
            let new = keys.get(keys.len() - 1 - tail);
            if !old.is_some_and(|entry| same(entry, new)) {
                break;
            }
            tail += 1;
        }
        // An empty paragraph that the shared document leaves out, as after a table that ends
        // the body, stands on its own once a block before it changes, so it goes with them.
        while tail > 0
            && self
                .body
                .get(self.body.len() - tail)
                .is_some_and(|entry| !entry.ended())
        {
            tail -= 1;
        }
        if first == self.body.len() && first == keys.len() {
            return Ok(());
        }
        while first > 0 && !self.body.get(first - 1).is_some_and(Entry::ended) {
            first -= 1;
        }
        let (old_end, new_end) = (self.body.len() - tail, keys.len() - tail);
        let start = lengths(self.body.get(..first));
        let length = lengths(self.body.get(first..old_end));
        let story = Story::body(doc);
        let stored = story.read(start..start + length)?;
        let around = (
            first
                .checked_sub(1)
                .and_then(|index| self.body.get(index))
                .map(|entry| entry.kind),
            self.body.get(old_end).map(|entry| entry.kind),
        );
        let region = nodes.get(first..new_end).ok_or(CollabError::Diverged)?;
        let entries =
            self.write_story((doc, source), &story, (start, &stored), region, around, pen)?;
        self.body.splice(first..old_end, entries);
        Ok(())
    }

    /// The engine's blocks `nodes` of `source`, whose new stories and floating drawings take a name
    /// from `pen`, with those stories.
    fn read_named(
        &mut self,
        source: &SourceDocument,
        nodes: &[Block],
        pen: &mut Pen<'_>,
    ) -> Result<(Vec<EngineBlock>, Vec<StoryKey>), CollabError> {
        let mut unknown = Vec::new();
        loop {
            let reading = self.reading();
            let table_id = |node: NodeKey| self.table_of.get(&node).cloned();
            let blocks = engine_blocks(source, nodes, &table_id, &reading)?;
            let (stories, drawings) = (reading.unknown.take(), reading.unnamed.take());
            let moves = reading.moves.unknown.take();
            if stories.is_empty() && drawings.is_empty() && moves.is_empty() {
                return Ok((blocks, unknown));
            }
            self.know_moves(moves, pen);
            // A new floating drawing may hold text boxes, which the next reading finds.
            self.name_drawings(source, &drawings, pen);
            self.name_stories(&stories, pen);
            unknown.extend(stories);
        }
    }

    /// Writes the engine's blocks `nodes`, which stand between blocks of the kinds `around`,
    /// into `story` over its blocks `stored` from the character `start`, writes each table
    /// among them that the shared document does not hold yet, and gives their entries.
    pub(crate) fn write_story(
        &mut self,
        (doc, source): (&LoroDoc, &SourceDocument),
        story: &Story,
        (start, stored): (usize, &[BlockContent]),
        nodes: &[Block],
        around: (Option<BlockKind>, Option<BlockKind>),
        pen: &mut Pen<'_>,
    ) -> Result<Vec<Entry>, CollabError> {
        let (engine, unknown) = self.read_named(source, nodes, pen)?;
        let held = held(&engine, around);
        let new: Vec<BlockContent> = engine
            .iter()
            .zip(&held)
            .filter(|(_, held)| **held)
            .map(|(block, _)| block.content.clone())
            .collect();
        let mut written = story.write(start, stored, &new, pen)?.into_iter();
        let mut entries = Vec::with_capacity(engine.len());
        let mut new_tables = Vec::new();
        for (block, held) in engine.iter().zip(held) {
            if !held {
                entries.push(Entry::implied(block.node));
                continue;
            }
            let content = written.next().ok_or(CollabError::Diverged)?;
            if let BlockContent::Table(Some(id)) = &content
                && self.table_of.get(&block.node) != Some(id)
            {
                new_tables.push((block.node, id.clone()));
            }
            entries.push(Entry::of(block.node, &content));
        }
        for (node, id) in new_tables {
            self.write_table_of((doc, source), node, &id, None, pen)?;
        }
        for story in unknown {
            let id = story
                .element()
                .and_then(|node| self.story_ids.get(&node).cloned());
            if let Some(id) = id {
                self.write_named((doc, source), &id, story, pen)?;
            }
        }
        Ok(entries)
    }

    /// Writes the engine's table `node` into the shared table `id`: its grid, its properties
    /// and the story of each cell that is new, that moved to another key or that is among
    /// `cells`, or of every cell without `cells`.
    fn write_table_of(
        &mut self,
        (doc, source): (&LoroDoc, &SourceDocument),
        node: NodeKey,
        id: &str,
        cells: Option<&BTreeSet<CellKey>>,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let tables = doc.get_map(TABLES);
        let engine = engine_table(source, node, self.plain)?;
        let known = self
            .known(id, node)
            .map_or_default(|known| known.ids.clone());
        let shared = shared_table(&tables, id);
        let table = table_ids(&engine, &known, shared.as_ref(), &mut || pen.id());
        let returned = write_table(&tables, id, &engine, &table, pen)?;
        self.remember(node, id, &known, &table);
        self.written(id);
        for cell in engine.rows.iter().flat_map(|row| &row.cells) {
            let Some(key) = table.cells.get(&cell.node) else {
                continue;
            };
            // A cell that is new, or that moved to the key of another cell, as a cell that
            // another row gives up, or a merged cell once its own column went, brings its story.
            let fresh = known.cells.get(&cell.node) != Some(key) || returned.contains(&key.key());
            if fresh || cells.is_none_or(|cells| cells.contains(key)) {
                self.write_cell((doc, source), id, key, cell.node, pen)?;
            }
        }
        Ok(())
    }

    /// Writes the story of the engine's cell `cell` into the story of the cell `key` of the
    /// shared table `id`.
    fn write_cell(
        &mut self,
        (doc, source): (&LoroDoc, &SourceDocument),
        id: &str,
        key: &CellKey,
        cell: NodeKey,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let tables = doc.get_map(TABLES);
        self.written(id);
        // The twin that holds the cell, which a cell that the bridge does not know yet takes
        // from the table's first engine table.
        let holder = self.tables.get(id).and_then(|all| {
            let holds = all.iter().find(|known| known.ids.cells.contains_key(&cell));
            holds.or_else(|| all.first()).map(|known| known.node)
        });
        if let Some(node) = holder {
            let engine = engine_table(source, node, self.plain)?;
            if let Some(found) = engine
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .find(|other| other.node == cell)
            {
                write_cell_entry(&tables, id, key, found, pen)?;
            }
        }
        self.revived |= cell_story(&tables, id, key).is_none();
        let story = ensure_cell_story(&tables, id, key)?;
        let stored = story.read_all()?;
        let nodes = source.cell_blocks(cell)?;
        self.write_story(
            (doc, source),
            &story,
            (0, &stored),
            &nodes,
            (None, None),
            pen,
        )?;
        Ok(())
    }

    /// What the bridge knows of the engine's table `node` as the shared table `id`.
    fn known(&self, id: &str, node: NodeKey) -> Option<&Known> {
        self.tables.get(id)?.iter().find(|known| known.node == node)
    }

    /// Notes that this copy wrote the shared table `id`, whose twins then follow what it wrote.
    fn written(&mut self, id: &str) {
        if self.tables.get(id).is_some_and(|all| all.len() > 1) {
            self.stale_tables.insert(id.to_owned());
        }
    }

    /// Knows the engine's table `node` as the shared table `id` with the IDs `table`, beside the
    /// twins that it may have, and forgets the cells of the IDs `before` that it no longer holds.
    fn remember(&mut self, node: NodeKey, id: &str, before: &TableIds, table: &TableIds) {
        // The table was known by another ID: that ID and its cells no longer name it.
        if let Some(other) = self
            .table_of
            .get(&node)
            .filter(|other| *other != id)
            .cloned()
        {
            self.forget_node(&other, node);
        }
        for (cell, key) in &before.cells {
            if !table.cells.contains_key(cell) {
                self.forget_cell(*cell, (id, key));
            }
        }
        for (cell, key) in &table.cells {
            self.cells.insert(*cell, (id.to_owned(), key.clone()));
        }
        self.table_of.insert(node, id.to_owned());
        let known = Known {
            node,
            ids: table.clone(),
        };
        let all = self.tables.entry(id.to_owned()).or_default();
        match all.iter_mut().find(|other| other.node == node) {
            Some(other) => *other = known,
            None => all.push(known),
        }
    }

    /// Forgets the tables, the cells and the stories that are no longer in the document.
    fn prune(&mut self, source: &SourceDocument) {
        self.prune_stories(source);
        self.floating.retain(|node, _| attached(source, *node));
        self.groups.prune(|node| attached(source, node));
        let gone: Vec<(String, NodeKey)> = self
            .tables
            .iter()
            .flat_map(|(id, all)| all.iter().map(move |known| (id, known.node)))
            .filter(|(_, node)| !attached(source, *node))
            .map(|(id, node)| (id.clone(), node))
            .collect();
        for (id, node) in gone {
            self.forget_node(&id, node);
        }
    }

    /// Forgets the engine's table `node` as one that holds the shared table `id`, and its cells.
    fn forget_node(&mut self, id: &str, node: NodeKey) {
        let Some(all) = self.tables.get_mut(id) else {
            return;
        };
        let (gone, kept): (Vec<Known>, Vec<Known>) =
            all.drain(..).partition(|known| known.node == node);
        if kept.is_empty() {
            self.tables.remove(id);
        } else {
            *all = kept;
        }
        for known in &gone {
            self.forget_known(id, known);
        }
    }

    /// Forgets the engine's table of `known` as the shared table `id`, and its cells.
    fn forget_known(&mut self, id: &str, known: &Known) {
        self.table_of.remove(&known.node);
        for (cell, key) in &known.ids.cells {
            self.forget_cell(*cell, (id, key));
        }
    }

    /// Forgets the engine's cell `cell` as the cell `key` of the shared table `id`, unless the
    /// bridge knows it by now as a cell of another table or at another key, as a cell of the
    /// rows that a split of a table moved to the new table.
    fn forget_cell(&mut self, cell: NodeKey, (id, key): (&str, &CellKey)) {
        if self
            .cells
            .get(&cell)
            .is_some_and(|(owner, held)| owner == id && held == key)
        {
            self.cells.remove(&cell);
        }
    }

    /// Makes the engine's table `node`, which held the content of the shared table `id` whose
    /// entry is gone, the table of one cell that a new read of the shared document gives: the
    /// table is forgotten, and the story that holds it, a cell, another story or the body, takes
    /// it again.
    fn replace_gone_table(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (id, node): (&str, NodeKey),
        done: (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        done.1.insert(id.to_owned());
        let holder = self.holding(host.source(), node);
        self.forget_node(id, node);
        match holder {
            Some(Holding::Cell(table, key, cell)) => {
                return self.sync_cell(doc, host, (&table, &key, cell), done);
            }
            Some(Holding::Story(story, _)) => return self.sync_named(doc, host, &story, done),
            None => {}
        }
        let index = self
            .body
            .iter()
            .position(|entry| entry.node == node)
            .ok_or(CollabError::Diverged)?;
        let region = self.grown_to_paragraphs(index, index + 1);
        self.sync_body_between(doc, host, region, done)
    }

    /// Makes the engine's document hold the definitions and the switch of Track Changes of the
    /// shared document `doc` when `work` names them, with one transaction outside its history,
    /// whose commit goes to `commits`.
    fn sync_definitions(
        &self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        work: &Work,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        if !(work.has(Other::Definitions)) {
            return Ok(());
        }
        let edits = definitions::edits(doc, host.source(), &self.base)?;
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        Ok(())
    }

    /// Makes the engine's document hold the changes `deltas` of the shared document `doc`,
    /// with transactions outside its history, and gives their commits.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Diverged`] when the engine's document is not the one that the
    /// bridge knows, and the engine's refusals.
    pub(crate) fn apply(
        &mut self,
        doc: &LoroDoc,
        deltas: &[CollabDelta],
        host: &mut dyn EngineHost,
    ) -> Result<Vec<Commit>, CollabError> {
        let mut work = Work::of(deltas);
        if work.all {
            work.tables = shared_ids(doc);
        }
        let mut commits = Vec::new();
        // The definitions come first, so that the body's paragraphs find the styles and the
        // lists that they name.
        self.sync_definitions(doc, host, &work, &mut commits)?;
        let mut synced = HashSet::new();
        self.sync_body(doc, host, &work, (&mut commits, &mut synced))?;
        self.sync_tables(doc, host, &work, (&mut commits, &mut synced))?;
        self.sync_stories(doc, host, &work, (&mut commits, &mut synced))?;
        self.prune(host.source());
        self.settle_drawings(doc, host, &mut commits)?;
        // A comment moves with its text, and one whose text was gone comes back with it.
        let commented = !self.comments.is_empty() || !doc.get_map(COMMENTS).is_empty();
        if !self.plain && (work.has(Other::Comments) || commented) {
            self.sync_comments(doc, host, &mut commits)?;
        }
        Ok(commits)
    }

    /// Makes the tables and the cells that `work` names hold those of the shared document, but
    /// those that `synced` has already.
    fn sync_tables(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        work: &Work,
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        for id in &work.tables {
            if synced.contains(id) {
                continue;
            }
            let cells: BTreeSet<CellKey> = work
                .cells
                .iter()
                .filter(|(table, _)| table == id)
                .map(|(_, key)| key.clone())
                .collect();
            let cells = (!work.all).then_some(&cells);
            self.sync_known_table(doc, host, (id, cells), (commits, synced))?;
        }
        for (id, key) in &work.cells {
            if work.tables.contains(id) || synced.contains(id) {
                continue;
            }
            for cell in self.cell_nodes(id, key) {
                if attached(host.source(), cell) {
                    self.sync_cell(doc, host, (id, key, cell), (commits, synced))?;
                }
            }
        }
        Ok(())
    }

    /// Makes the engine's tables of the shared table `id`, which the bridge knows, hold it, with
    /// the stories of the cells `cells`, or of every cell without `cells`.
    fn sync_known_table(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (id, cells): (&str, Option<&BTreeSet<CellKey>>),
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let Some(twins) = self.tables.get(id).cloned() else {
            return Ok(());
        };
        if live_table(doc, id).is_some() {
            let first = twins
                .iter()
                .find(|known| attached(host.source(), known.node));
            if let Some(known) = first {
                self.sync_table(doc, host, (id, known.node, cells), (commits, synced))?;
            }
            return Ok(());
        }
        // The table's shared entry went while this copy held its content: each of its engine's
        // tables takes the one cell that a new read of the shared document gives it.
        for known in twins {
            if attached(host.source(), known.node) && !known.ids.cells.is_empty() {
                self.replace_gone_table(doc, host, (id, known.node), (commits, synced))?;
            }
        }
        Ok(())
    }

    /// Makes the twins of the tables that this copy wrote hold what it wrote.
    pub(crate) fn sync_stale_tables(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        for id in std::mem::take(&mut self.stale_tables) {
            let mut twins = self.tables.get(&id).into_iter().flatten();
            let first = twins.find(|known| attached(host.source(), known.node));
            if let Some(node) = first.map(|known| known.node) {
                self.sync_table(doc, host, (&id, node, None), (commits, synced))?;
            }
        }
        Ok(())
    }

    /// Makes the headers, the footers, the notes and the text boxes that `work` names hold those
    /// of the shared document, but those that `synced` has already.
    fn sync_stories(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        work: &Work,
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let body_changed = work.hull.is_some() || !work.paragraphs.is_empty();
        if work.has(Other::Margins) || body_changed {
            self.sync_margins(doc, host, (commits, synced))?;
        }
        let stories: Vec<String> = if work.all {
            self.stories
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            work.stories.iter().cloned().collect()
        };
        for id in stories {
            self.sync_named(doc, host, &id, (commits, synced))?;
        }
        Ok(())
    }

    /// The engine's cells of the key `key` of the table `id`, one in each of its twins.
    fn cell_nodes(&self, id: &str, key: &CellKey) -> Vec<NodeKey> {
        let twins = self.tables.get(id).into_iter().flatten();
        twins
            .filter_map(|known| {
                let mut cells = known.ids.cells.iter();
                cells
                    .find(|(_, other)| *other == key)
                    .map(|(node, _)| *node)
            })
            .collect()
    }

    /// Makes the blocks of the engine's body around the characters that `work` names hold the
    /// blocks of the shared document there.
    fn sync_body(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        work: &Work,
        done: (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let Some(region) = self.body_region(work, self.body_shift(doc)) else {
            return Ok(());
        };
        self.sync_body_between(doc, host, region, done)
    }

    /// How far the shared document moved the end of the body's text since the engine's body
    /// took it.
    fn body_shift(&self, doc: &LoroDoc) -> isize {
        signed(Story::body(doc).len()) - signed(lengths(Some(&self.body)))
    }

    /// Makes the blocks of the engine's body from `first` to the end of `last` hold the blocks
    /// of the shared document there.
    fn sync_body_between(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (first, last): (usize, usize),
        done: (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let story = Story::body(doc);
        let shift = self.body_shift(doc);
        let start = lengths(self.body.get(..first));
        let length = lengths(self.body.get(first..last));
        let end = (start + length)
            .checked_add_signed(shift)
            .ok_or(CollabError::Diverged)?;
        let around = (
            first
                .checked_sub(1)
                .and_then(|index| self.body.get(index))
                .map(|entry| entry.kind),
            self.body.get(last).map(|entry| entry.kind),
        );
        let wanted = complete(around.0, story.read(start..end)?, around.1);
        let nodes = host.source().body_blocks();
        let known = nodes.len() == self.body.len()
            && nodes
                .iter()
                .zip(&self.body)
                .all(|(block, entry)| block_node(*block) == Some(entry.node));
        if !known {
            return Err(CollabError::Diverged);
        }
        let entries =
            self.sync_story(doc, host, (Place::Body, nodes, first, last), &wanted, done)?;
        self.body.splice(first..last, entries);
        Ok(())
    }

    /// The blocks of the body, from the first to the end of the last, whose characters or
    /// properties `work` names, grown so that the stretch starts at a paragraph after a block
    /// that the text ends, or at the story's start, and ends with a paragraph mark or at the
    /// story's end; `shift` is how far the update moved the end of the body's text.
    fn body_region(&self, work: &Work, shift: isize) -> Option<(usize, usize)> {
        let count = self.body.len();
        if work.all || (work.hull.is_none() && shift != 0) {
            return Some((0, count));
        }
        let (mut first, mut last) = work
            .hull
            .map_or((count, 0), |hull| self.hull_blocks(hull, shift));
        for index in work
            .paragraphs
            .iter()
            .flat_map(|id| self.paragraph_indexes(id))
        {
            first = first.min(index);
            last = last.max(index + 1);
        }
        (first < last).then(|| self.grown_to_paragraphs(first, last))
    }

    /// The blocks of the body from the one before the character `from` to the end of the one
    /// that holds the character `to`, which is in the text after an update that moved the end
    /// of the body's text by `shift`.
    fn hull_blocks(&self, (from, to): (usize, usize), shift: isize) -> (usize, usize) {
        let count = self.body.len();
        let mut starts = Vec::with_capacity(count);
        let mut at = 0;
        for entry in &self.body {
            starts.push(at);
            at += entry.len;
        }
        let total = at;
        let block_at = |place: usize| {
            (place < total).then(|| {
                starts
                    .partition_point(|start| *start <= place)
                    .saturating_sub(1)
            })
        };
        let to = to.checked_add_signed(-shift).unwrap_or(0);
        let first = from.checked_sub(1).map_or(0, |before| {
            block_at(before).unwrap_or(count.saturating_sub(1))
        });
        let last = block_at(to).map_or(count, |index| index + 1);
        (first, last)
    }

    /// The indexes of the body's blocks that are paragraphs with the ID `id`: one, or several
    /// after several copies brought one paragraph back.
    fn paragraph_indexes<'a>(&'a self, id: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.body
            .iter()
            .enumerate()
            .filter(move |(_, entry)| entry.marked_paragraph() && entry.id.as_deref() == Some(id))
            .map(|(index, _)| index)
    }

    /// The blocks from `first` to `last`, grown so that they start at a paragraph after a block
    /// that the text ends, or at the story's start, and end with a paragraph mark or at the
    /// story's end.
    fn grown_to_paragraphs(&self, mut first: usize, mut last: usize) -> (usize, usize) {
        let count = self.body.len();
        let opens = |index: usize| {
            self.body
                .get(index)
                .is_some_and(|entry| matches!(entry.kind, BlockKind::Paragraph))
                && index
                    .checked_sub(1)
                    .and_then(|before| self.body.get(before))
                    .is_some_and(Entry::ended)
        };
        while first > 0 && !opens(first) {
            first -= 1;
        }
        let closed = |end: usize| {
            end.checked_sub(1)
                .and_then(|index| self.body.get(index))
                .is_some_and(Entry::marked_paragraph)
        };
        while last < count && !closed(last) {
            last += 1;
        }
        (first, last.min(count))
    }

    /// Makes the blocks from `first` to `last` of the engine's story at `place`, whose blocks
    /// are `before`, hold `wanted`: the text edits in one transaction, the formatting edits in a
    /// second, then the grid and the cells of each table there that the engine did not hold as
    /// that table. Gives the entries of the blocks.
    pub(crate) fn sync_story(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (place, before, first, last): (Place, Vec<Block>, usize, usize),
        wanted: &[BlockContent],
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<Vec<Entry>, CollabError> {
        let region = before.get(first..last).ok_or(CollabError::Diverged)?;
        let old = engine_blocks(
            host.source(),
            region,
            &|node| self.table_of.get(&node).cloned(),
            &self.reading(),
        )?;
        let edits = text_edits(&old, wanted, &self.media)?;
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        // Edits within paragraphs leave the story's blocks as they were, so that the story is
        // read again only after edits that add, split, join or remove blocks.
        let count = before.len();
        let after = if edits.iter().all(keeps_blocks) {
            before
        } else {
            place.blocks(host.source())?
        };
        if after.len() + (last - first) != count + wanted.len() {
            return Err(CollabError::Diverged);
        }
        let region = after
            .get(first..first + wanted.len())
            .ok_or(CollabError::Diverged)?;
        let Pass {
            mut format,
            tables,
            mut stories,
            floating,
            entries,
        } = self.compare(host.source(), region, wanted)?;
        if !format.is_empty() {
            self.name_moves(&mut format);
            commits.push(host.transact(&format)?);
        }
        // The edits of the tracked changes of a range reach the floating drawings in it too, so that
        // these come last, read again.
        for (node, wanted) in floating {
            stories.extend(self.sync_floating(host, (node, wanted), commits)?);
        }
        for (node, id) in tables {
            if self.table_of.get(&node) != Some(&id) {
                self.sync_table(doc, host, (&id, node, None), (commits, synced))?;
            }
        }
        for id in stories {
            // A story whose character came back is another element of the engine.
            synced.remove(&id);
            self.sync_named(doc, host, &id, (commits, synced))?;
        }
        Ok(entries)
    }

    /// What is left to make the blocks `region` of `source`, whose text is that of `wanted`, hold
    /// `wanted`.
    fn compare<'w>(
        &mut self,
        source: &SourceDocument,
        region: &[Block],
        wanted: &'w [BlockContent],
    ) -> Result<Pass<'w>, CollabError> {
        let mut pass = Pass::default();
        for (block, content) in region.iter().zip(wanted) {
            match (*block, content) {
                (Block::Paragraph(node), BlockContent::Paragraph(paragraph)) => {
                    pass.stories.extend(self.adopt(source, node, paragraph)?);
                    let elements = source.paragraph_elements(node)?;
                    let engine = paragraph_of(source, &elements, &self.reading());
                    pass.format.extend(format_edits(node, &engine, paragraph)?);
                    let pair = (&engine, paragraph);
                    let objects = object_edits(&elements, pair, &self.media);
                    pass.format.extend(objects);
                    let holds = !elements.floating.is_empty()
                        || paragraph.properties.keys().any(|key| is_floating(key));
                    pass.floating.extend(holds.then_some((node, paragraph)));
                }
                (Block::Table(node), BlockContent::Table(Some(id))) => {
                    pass.tables.push((node, id.clone()));
                }
                _ => return Err(CollabError::Diverged),
            }
            let node = block_node(*block).ok_or(CollabError::Diverged)?;
            pass.entries.push(Entry::of(node, content));
        }
        Ok(pass)
    }

    /// Makes the engine's table `node` and each of its twins hold the shared table `id`, as
    /// [`Bridge::sync_twin`] says.
    fn sync_table(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (id, node, cells): (&str, NodeKey, Option<&BTreeSet<CellKey>>),
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        self.sync_twin(doc, host, (id, node, cells), (commits, synced))?;
        let twins: Vec<NodeKey> = self
            .tables
            .get(id)
            .into_iter()
            .flatten()
            .map(|known| known.node)
            .filter(|twin| *twin != node)
            .collect();
        for twin in twins {
            if attached(host.source(), twin) {
                self.sync_twin(doc, host, (id, twin, cells), (commits, synced))?;
            }
        }
        Ok(())
    }

    /// Makes the engine's table `node` hold the shared table `id`: its rows, its grid, its
    /// properties, then the story of each cell that is new or among `cells`, or of every cell
    /// without `cells`.
    fn sync_twin(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (id, node, cells): (&str, NodeKey, Option<&BTreeSet<CellKey>>),
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        synced.insert(id.to_owned());
        let known = self
            .known(id, node)
            .map_or_default(|known| known.ids.clone());
        let Some(shared) = live_table(doc, id) else {
            self.remember(node, id, &known, &known);
            return Ok(());
        };
        let engine = engine_table(host.source(), node, self.plain)?;
        let edits = row_edits(&engine, &known, &shared)?;
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        let engine = engine_table(host.source(), node, self.plain)?;
        let edits = grid_edits(node, &engine, &known, &shared)?;
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        let engine = engine_table(host.source(), node, self.plain)?;
        let table = grid_ids(&engine, &shared)?;
        let edits = table_property_edits(node, &engine, &shared);
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        self.remember(node, id, &known, &table);
        for (row, wanted) in engine.rows.iter().zip(&shared.rows) {
            for (cell, slot) in row.cells.iter().zip(&wanted.slots) {
                let fresh = known.cells.get(&cell.node) != Some(&slot.key);
                if fresh || cells.is_none_or(|cells| cells.contains(&slot.key)) {
                    self.sync_cell(doc, host, (id, &slot.key, cell.node), (commits, synced))?;
                }
            }
        }
        Ok(())
    }

    /// Makes the story of the engine's cell `cell` hold the story of the cell `key` of the
    /// shared table `id`.
    fn sync_cell(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (id, key, cell): (&str, &CellKey, NodeKey),
        done: (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let content = match cell_story(&doc.get_map(TABLES), id, key) {
            Some(story) => story.read_all()?,
            None => Vec::new(),
        };
        let wanted = complete(None, content, None);
        let blocks = host.source().cell_blocks(cell)?;
        let count = blocks.len();
        self.sync_story(
            doc,
            host,
            (Place::Cell(cell), blocks, 0, count),
            &wanted,
            done,
        )?;
        Ok(())
    }
}

impl Bridge {
    /// The story that holds the paragraph `paragraph` of `source`, if the shared document holds
    /// it.
    pub(crate) fn story_of(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        paragraph: NodeKey,
    ) -> Option<Story> {
        self.story_with_entries(doc, source, paragraph)
            .ok()
            .map(|(story, _)| story)
    }

    /// The text of the story that holds the paragraph of `position` and the place of
    /// `position` among its characters.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NotShared`] for a paragraph that the shared document does not
    /// hold.
    pub(crate) fn text_place(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        position: EditPosition,
    ) -> Result<(LoroText, usize), CollabError> {
        let paragraph = position.paragraph;
        let (Story { text, .. }, entries) = self.story_with_entries(doc, source, paragraph)?;
        let mut start = 0;
        for entry in entries.iter() {
            if entry.node == paragraph {
                let own = source.text(paragraph)?;
                let chars = own
                    .text()
                    .get(..position.offset)
                    .ok_or(CollabError::NotShared)?
                    .chars()
                    .count();
                return Ok((text, start + chars));
            }
            start += entry.len;
        }
        Err(CollabError::NotShared)
    }

    /// The story of `doc` that holds the paragraph `paragraph` of `source`, with its entries.
    pub(crate) fn story_with_entries(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        paragraph: NodeKey,
    ) -> Result<(Story, Cow<'_, [Entry]>), CollabError> {
        if self.body.iter().any(|entry| entry.node == paragraph) {
            return Ok((Story::body(doc), Cow::Borrowed(self.body.as_slice())));
        }
        let (story, blocks) = match self.holding(source, paragraph) {
            Some(Holding::Cell(id, key, cell)) => (
                cell_story(&doc.get_map(TABLES), &id, &key),
                source.cell_blocks(cell)?,
            ),
            Some(Holding::Story(id, story)) => (named_story(doc, &id), source.story_blocks(story)),
            None => return Err(CollabError::NotShared),
        };
        let story = story.ok_or(CollabError::NotShared)?;
        let entries = entries_of(&story, &blocks)?;
        Ok((story, Cow::Owned(entries)))
    }

    /// The value of the property `key` of the paragraph `paragraph` of `source`, or of its mark,
    /// as `doc` stores it; none when `doc` holds none.
    pub(crate) fn stored_property(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        paragraph: NodeKey,
        key: &str,
    ) -> Option<String> {
        let (story, entries) = self.story_with_entries(doc, source, paragraph).ok()?;
        let entry = entries.iter().find(|entry| entry.node == paragraph)?;
        story.stored_properties(entry.id.as_deref()?).remove(key)
    }

    /// The place of the source at the character `index` of the text `container`, on the side
    /// `affinity`: in the paragraph that holds it, at the start of the paragraph after a
    /// table's character, or at the end of the last paragraph for the end of the text, past
    /// its mark, where the character of a mark that another copy took away and wrote again
    /// stands.
    pub(crate) fn source_place(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        (container, index): (&ContainerID, usize),
        affinity: Affinity,
    ) -> Option<EditPosition> {
        let entries = self.story_entries(doc, source, container)?;
        let mut start = 0;
        let mut after_table = false;
        for entry in entries.iter() {
            let paragraph = matches!(entry.kind, BlockKind::Paragraph);
            match (paragraph, entry.offset_of(start, index)) {
                (true, _) if after_table => {
                    return paragraph_place(source, entry.node, 0, affinity);
                }
                (true, Some(offset)) => {
                    return paragraph_place(source, entry.node, offset, affinity);
                }
                (true, None) => {}
                (false, _) => after_table |= start == index,
            }
            start += entry.len;
        }
        let last = entries
            .last()
            .filter(|entry| matches!(entry.kind, BlockKind::Paragraph))?;
        (index == start)
            .then(|| paragraph_place(source, last.node, last.text_len(), affinity))
            .flatten()
    }

    /// The entries of the story whose text is `container`: the body's, a cell's, or those of a
    /// story besides the body.
    fn story_entries(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        container: &ContainerID,
    ) -> Option<Cow<'_, [Entry]>> {
        if *container == Story::body(doc).text.id() {
            return Some(Cow::Borrowed(&self.body));
        }
        let keys = path_keys(&doc.get_path_to_container(container)?);
        if let [stories, id, ..] = keys.as_slice()
            && stories == STORIES
        {
            let story = *self.held_stories(source, id).first()?;
            let blocks = source.story_blocks(story);
            return entries_of(&named_story(doc, id)?, &blocks)
                .ok()
                .map(Cow::Owned);
        }
        let [tables, id, cells, key, ..] = keys.as_slice() else {
            return None;
        };
        if tables != TABLES || cells != crate::table::CELLS {
            return None;
        }
        let key = CellKey::parse(key)?;
        let mut cells = self.cell_nodes(id, &key).into_iter();
        let cell = cells.find(|cell| attached(source, *cell))?;
        let story = cell_story(&doc.get_map(TABLES), id, &key)?;
        let blocks = source.cell_blocks(cell).ok()?;
        entries_of(&story, &blocks).ok().map(Cow::Owned)
    }

    /// The cell or the story besides the body that holds the paragraph `paragraph` of `source`
    /// most closely.
    fn holding(&self, source: &SourceDocument, paragraph: NodeKey) -> Option<Holding> {
        let part = source.part_of(paragraph);
        let mut at = part.parent(paragraph);
        while let Some(current) = at {
            if let Some((id, key)) = self.cells.get(&current) {
                return Some(Holding::Cell(id.clone(), key.clone(), current));
            }
            if let Some(id) = self.story_ids.get(&current) {
                return Some(Holding::Story(id.clone(), self.story_at(id, current)?));
            }
            at = part.parent(current);
        }
        None
    }

    /// The ID in the shared document of the paragraph `node` of the body.
    pub(crate) fn paragraph_id(&self, node: NodeKey) -> Option<String> {
        let entry = self.body.iter().find(|entry| entry.node == node)?;
        entry.id.clone().filter(|id| !id.is_empty())
    }

    /// The engine's paragraph of the body with the ID `id`.
    pub(crate) fn paragraph_node(&self, id: &str) -> Option<NodeKey> {
        let index = self.paragraph_indexes(id).next()?;
        self.body.get(index).map(|entry| entry.node)
    }
}

/// What holds a paragraph outside the body itself.
enum Holding {
    /// A cell, with the ID of its table and its key.
    Cell(String, CellKey, NodeKey),
    /// A story besides the body, with its key.
    Story(String, StoryKey),
}

/// The shared table `id` of `doc` when it holds a row and a column. A table without them, or
/// whose entry is gone, is the table of one cell that the bridge adds for it.
fn live_table(doc: &LoroDoc, id: &str) -> Option<SharedTable> {
    shared_table(&doc.get_map(TABLES), id)
        .filter(|shared| !shared.rows.is_empty() && !shared.columns.is_empty())
}

/// The place of `source` after the character `offset` of the paragraph `paragraph`, on the
/// side `affinity`, or at its end when it holds fewer characters.
fn paragraph_place(
    source: &SourceDocument,
    paragraph: NodeKey,
    offset: usize,
    affinity: Affinity,
) -> Option<EditPosition> {
    let text = source.text(paragraph).ok()?;
    let bytes = text
        .text()
        .char_indices()
        .nth(offset)
        .map_or(text.text().len(), |(byte, _)| byte);
    Some(EditPosition::new(paragraph, bytes, affinity))
}

/// The entries of the engine's blocks `nodes`, all those of a story that is `story` in the shared
/// document.
fn entries_of(story: &Story, nodes: &[Block]) -> Result<Vec<Entry>, CollabError> {
    let wanted = complete(None, story.read_all()?, None);
    if nodes.len() != wanted.len() {
        return Err(CollabError::Diverged);
    }
    nodes
        .iter()
        .zip(&wanted)
        .map(|(block, content)| {
            block_node(*block)
                .map(|node| Entry::of(node, content))
                .ok_or(CollabError::Diverged)
        })
        .collect()
}

/// The keys of the path `path` from its root, with the root's name first.
fn path_keys(path: &[(ContainerID, Index)]) -> Vec<String> {
    let mut keys = Vec::with_capacity(path.len() + 1);
    if let Some((ContainerID::Root { name, .. }, _)) = path.first() {
        keys.push(name.to_string());
    }
    for (_, index) in path.iter().skip(1) {
        if let Index::Key(key) = index {
            keys.push(key.to_string());
        }
    }
    keys
}

/// The sum of the lengths of `entries`.
fn lengths(entries: Option<&[Entry]>) -> usize {
    entries.map_or(0, |entries| entries.iter().map(|entry| entry.len).sum())
}

/// Whether the element `node` is in the current version of its part of `source`.
pub(crate) fn attached(source: &SourceDocument, node: NodeKey) -> bool {
    let part = source.part_of(node);
    let Ok(root) = part.root_element() else {
        return false;
    };
    let mut at = Some(node);
    while let Some(current) = at {
        if current == root {
            return true;
        }
        at = part.parent(current);
    }
    false
}

/// The IDs of the tables of the shared document `doc`.
fn shared_ids(doc: &LoroDoc) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    doc.get_map(TABLES).for_each(|key, _| {
        ids.insert(key.to_owned());
    });
    ids
}

/// Whether the shared document holds each of the engine's blocks `blocks`, which stand between
/// blocks of the kinds `around`: all but an empty paragraph without properties where the shared
/// document reads one without holding it, between two tables, after a table at the end of the
/// story and alone in a story.
fn held(
    blocks: &[EngineBlock],
    (previous, next): (Option<BlockKind>, Option<BlockKind>),
) -> Vec<bool> {
    let kinds: Vec<BlockKind> = blocks.iter().map(|block| block.content.kind()).collect();
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let BlockContent::Paragraph(paragraph) = &block.content else {
                return true;
            };
            if paragraph.len() > 0 || !paragraph.properties.is_empty() {
                return true;
            }
            let before = match index.checked_sub(1) {
                Some(index) => kinds.get(index).copied(),
                None => previous,
            };
            let after = if index + 1 == blocks.len() {
                next
            } else {
                kinds.get(index + 1).copied()
            };
            !matches!(
                (before, after),
                (Some(BlockKind::Table), Some(BlockKind::Table) | None) | (None, None)
            )
        })
        .collect()
}

/// The edits that make the rows of the engine's table `engine`, whose IDs `known` holds, the
/// rows of `shared`: new rows go in next to their neighbors before the rows that went are
/// removed, so that the table keeps a row.
fn row_edits(
    engine: &EngineTable,
    known: &TableIds,
    shared: &SharedTable,
) -> Result<Vec<Edit>, CollabError> {
    let old: Vec<String> = if known.rows.len() == engine.rows.len() {
        known.rows.clone()
    } else {
        (0..engine.rows.len())
            .map(|index| format!("\u{0}{index}"))
            .collect()
    };
    let wanted: Vec<String> = shared.rows.iter().map(|row| row.id.clone()).collect();
    let first_cell = |index: usize| {
        engine
            .rows
            .get(index)
            .and_then(|row| row.cells.first())
            .map(|cell| cell.node)
            .ok_or(CollabError::Diverged)
    };
    let mut edits = Vec::new();
    for change in diff(&old, &wanted).into_iter().rev() {
        let count = change.insert.len();
        if count > 0 {
            let (cell, below) = match change.old.checked_sub(1) {
                Some(before) => (first_cell(before)?, true),
                None => (first_cell(change.old)?, false),
            };
            edits.push(Edit::InsertRows { cell, below, count });
        }
        if change.delete > 0 {
            edits.push(Edit::DeleteRows {
                first: first_cell(change.old)?,
                last: first_cell(change.old + change.delete - 1)?,
            });
        }
    }
    Ok(edits)
}

/// The edits that make the columns of the engine's table `node`, `engine`, and the cells of each
/// of its rows those of `shared`, each cell of the engine that the shared table holds by its
/// key kept and the others new.
fn grid_edits(
    node: NodeKey,
    engine: &EngineTable,
    known: &TableIds,
    shared: &SharedTable,
) -> Result<Vec<Edit>, CollabError> {
    if engine.rows.len() != shared.rows.len() {
        return Err(CollabError::Diverged);
    }
    let mut edits = Vec::new();
    if engine.columns != shared.widths {
        edits.push(Edit::SetGridColumns {
            table: node,
            widths: shared.widths.clone(),
        });
    }
    for (row, wanted) in engine.rows.iter().zip(&shared.rows) {
        let slots: Vec<GridSlot> = wanted
            .slots
            .iter()
            .map(|slot| {
                let cell = row
                    .cells
                    .iter()
                    .find(|cell| known.cells.get(&cell.node) == Some(&slot.key))
                    .map(|cell| cell.node);
                GridSlot::new(cell, slot.span, slot.merge)
            })
            .collect();
        let same = row.before == wanted.before
            && row.after == wanted.after
            && row.cells.len() == slots.len()
            && row.cells.iter().zip(&slots).all(|(cell, slot)| {
                slot.cell == Some(cell.node) && cell.span == slot.span && cell.merge == slot.merge
            });
        if !same {
            edits.push(Edit::SetRowGrid {
                row: row.node,
                before: wanted.before,
                cells: slots,
                after: wanted.after,
            });
        }
    }
    Ok(edits)
}

/// The IDs of the engine's table `engine` once it holds the grid of `shared`.
fn grid_ids(engine: &EngineTable, shared: &SharedTable) -> Result<TableIds, CollabError> {
    let mut cells = HashMap::new();
    for (row, wanted) in engine.rows.iter().zip(&shared.rows) {
        if row.cells.len() != wanted.slots.len() {
            return Err(CollabError::Diverged);
        }
        for (cell, slot) in row.cells.iter().zip(&wanted.slots) {
            cells.insert(cell.node, slot.key.clone());
        }
    }
    Ok(TableIds {
        rows: shared.rows.iter().map(|row| row.id.clone()).collect(),
        columns: shared.columns.clone(),
        cells,
    })
}

/// The edits that make the properties of the engine's table `node`, `engine`, of its rows and of
/// its cells those of `shared`, whose grid it holds.
fn table_property_edits(node: NodeKey, engine: &EngineTable, shared: &SharedTable) -> Vec<Edit> {
    let mut edits = owner_edits(
        PropertyOwner::Table(node),
        &engine.properties,
        &shared.properties,
    );
    for (row, wanted) in engine.rows.iter().zip(&shared.rows) {
        edits.extend(owner_edits(
            PropertyOwner::Row(row.node),
            &row.properties,
            &wanted.properties,
        ));
        edits.extend(owner_edits(
            PropertyOwner::RowExceptions(row.node),
            &row.exceptions,
            &wanted.exceptions,
        ));
        for (cell, slot) in row.cells.iter().zip(&wanted.slots) {
            edits.extend(owner_edits(
                PropertyOwner::Cell(cell.node),
                &cell.properties,
                &slot.properties,
            ));
        }
    }
    edits
}

/// The edits that make the properties `current` of `owner` the properties `wanted`.
fn owner_edits(owner: PropertyOwner, current: &Marks, wanted: &Marks) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (name, markup) in wanted {
        if current.get(name) != Some(markup) {
            edits.push(property_edit(owner, name, Some(markup)));
        }
    }
    for name in current.keys() {
        if !wanted.contains_key(name) {
            edits.push(property_edit(owner, name, None));
        }
    }
    edits
}

/// The elements that begin the fields of `source`, a file that an agent made of the document `was`,
/// which `was` does not have from its own file: each of those stays one in the agent's file, first
/// one of the same instruction in a paragraph of the same text, and then one of the same
/// instruction anywhere.
fn new_fields(source: &SourceDocument, was: Option<&SourceDocument>) -> HashSet<NodeKey> {
    let said = |source: &SourceDocument, (paragraph, field): (NodeKey, TextField)| {
        let text = source.text(paragraph);
        let text = text.map_or_else(|_| String::new(), |map| map.text().to_owned());
        (field, text)
    };
    let of = |source: &SourceDocument| -> Vec<(TextField, String)> {
        let fields = source.text_fields().into_iter();
        fields.map(|field| said(source, field)).collect()
    };
    let mut held: Vec<(TextField, String)> = was.map_or_default(of);
    held.retain(|(field, _)| !field.added);
    let mut new = of(source);
    for same_text in [true, false] {
        new.retain(|(field, text)| {
            let found = held.iter().position(|(own, place)| {
                own.instruction == field.instruction && (!same_text || place == text)
            });
            if let Some(at) = found {
                held.remove(at);
            }
            found.is_none()
        });
    }
    new.into_iter().map(|(field, _)| field.node).collect()
}
