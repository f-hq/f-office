//! The stories of the document besides its body as the shared document holds them (**Shared
//! story**): the headers, the footers, the notes and the texts of the text boxes. Each is a text
//! and a map of paragraphs like the body, in the root map `stories` under a key of its own, which
//! every copy knows it by: the name of its part for a header or a footer of the first version,
//! the ID of a note, the number of a text box, and an ID of the copy that made it for a new one.
//! The character of a text that stands for a drawing or for the reference to a note names the
//! stories that it holds, so that a story goes and comes back with its character. The headers and
//! the footers that copies gave to sections are in the root map `margins`.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use f_office::transaction::{
    Affinity, Block, Commit, Edit, EditPosition, HeaderPages, MarkupText, NodeKey, PropertyOwner,
    SourceDocument, StoryKey, TextField, XmlPart,
};
use loro::{LoroDoc, LoroMap, LoroValue, ValueOrContainer};

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost, Place};
use crate::content::{NOTE_SEPARATOR, OBJECT, OBJECT_CHARACTER, Paragraph, complete};
use crate::groups::Groups;
use crate::media::{FirstPictures, Media};
use crate::moves::MoveNames;
use crate::stamp::Pen;
use crate::store::{COMMENTS, MARGINS, STORIES, Story, map_at, string_of};

/// The namespace of relationships, whose attribute `id` names the part of a header or a footer.
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The local names of the references of a section to its headers and its footers.
const MARGIN_REFERENCES: [&str; 2] = ["headerReference", "footerReference"];

/// The key of the last section of the body among the sections of the margins.
const LAST_SECTION: &str = "last";

/// The separator of the parts of the key of a margin.
const MARGIN_SEPARATOR: char = '/';

/// How the bridge reads the engine's paragraphs into the form of the shared document.
pub(crate) struct Reading<'r> {
    /// Whether the reading leaves tracked changes out.
    pub(crate) plain: bool,
    /// Whether it is the reading of a document's first version, which knows no story but the
    /// body: it leaves the marks of notes out, and a drawing keeps the text of its text boxes.
    pub(crate) first: bool,
    /// The keys of the stories by their elements.
    pub(crate) stories: &'r HashMap<NodeKey, String>,
    /// The IDs of the relationships by which the sections of the first version name their headers
    /// and footers, which every copy has.
    pub(crate) margins: &'r BTreeSet<String>,
    /// The stories that the reading met and that have no key yet.
    pub(crate) unknown: RefCell<Vec<StoryKey>>,
    /// The tracked moves.
    pub(crate) moves: MoveNames<'r>,
    /// The IDs of the floating drawings.
    pub(crate) floating: &'r HashMap<NodeKey, String>,
    /// Their groups.
    pub(crate) groups: &'r Groups,
    /// The floating drawings that the reading met and that have no ID yet.
    pub(crate) unnamed: RefCell<Vec<NodeKey>>,
    /// The pictures of the first version; none while the reading is one of the first version for
    /// a form that knows no floating drawing and names no picture.
    pub(crate) pictures: Option<&'r FirstPictures>,
    /// The pictures of the copy.
    pub(crate) media: &'r Media,
    /// The elements that begin the fields of an agent's file that the file before it lacks; none
    /// for the source of a copy, which tells the fields that edits made itself.
    pub(crate) new_fields: Option<&'r HashSet<NodeKey>>,
}

impl Reading<'_> {
    /// Whether the shared document holds the field `field`, which no copy has in its file.
    pub(crate) fn shares(&self, field: &TextField) -> bool {
        let new = self
            .new_fields
            .map_or(field.added, |new| new.contains(&field.node));
        new && !self.plain && !self.first
    }
}

/// The value of the mark of a character that stands for an object with the markup `shell`, whose
/// stories have the keys `keys`.
pub(crate) fn keyed_object(keys: &[String], shell: &str) -> String {
    format!("{}{NOTE_SEPARATOR}{shell}", keys.join(" "))
}

/// The keys of the stories of the object of the mark `value`, and its markup without them.
pub(crate) fn object_parts(value: &str) -> (Vec<&str>, &str) {
    match value.split_once(NOTE_SEPARATOR) {
        Some((keys, shell)) => (keys.split(' ').collect(), shell),
        None => (Vec::new(), value),
    }
}

/// The kind of `story` as the start of its key names it.
const fn kind_of(story: StoryKey) -> &'static str {
    match story {
        StoryKey::Header(_) => "header",
        StoryKey::Footer(_) => "footer",
        StoryKey::Footnote(_) => "footnote",
        StoryKey::Endnote(_) => "endnote",
        _ => "textbox",
    }
}

/// The markup `xml` of the properties of a section without its references to headers and
/// footers whose relationships are not among `known`: those that a copy made, whose names are its
/// own.
pub(crate) fn without_own_margins(xml: &str, known: &BTreeSet<String>) -> String {
    split_margins(xml, known).0
}

/// The markup `xml` of the properties of a section without the references to the headers and the
/// footers that a copy made, and those references.
fn split_margins(xml: &str, known: &BTreeSet<String>) -> (String, String) {
    let is_own = |name: &str, id: Option<&str>| {
        MARGIN_REFERENCES.contains(&name) && !id.is_some_and(|id| known.contains(id))
    };
    MarkupText::of(xml).map_or_else(
        || (xml.to_owned(), String::new()),
        |markup| markup.split_children(is_own),
    )
}

/// The markup `xml` of the properties of a section with the references `own` at its start, where
/// the references to headers and footers stand.
fn with_margins(xml: &str, own: &str) -> String {
    MarkupText::of(xml).map_or_else(|| xml.to_owned(), |markup| markup.with_first_children(own))
}

/// The markup of the properties of the last section of `source`, without the references to the
/// headers and the footers that copies made: empty for a document without them.
pub(crate) fn last_section(source: &SourceDocument, known: &BTreeSet<String>) -> String {
    let section = source.last_section();
    section.map_or_else(String::new, |section| {
        without_own_margins(&section.xml, known)
    })
}

/// The markup `xml` of the properties of a section without the element that gives its first page
/// a header and a footer of its own (`w:titlePg`).
fn without_title_page(xml: &str) -> String {
    MarkupText::of(xml).map_or_else(
        || xml.to_owned(),
        |markup| markup.split_children(|name, _| name == "titlePg").0,
    )
}

/// The entry of the map of margins that holds the markup of the properties of the last section,
/// once a copy changed them: they stand in no paragraph.
const LAST_SECTION_ENTRY: &str = "section";

/// That markup in `doc`.
pub(crate) fn shared_section(doc: &LoroDoc) -> Option<String> {
    string_of(doc.get_map(MARGINS).get(LAST_SECTION_ENTRY)?.as_value())
}

/// The start of the key of the entry of the map of margins that says whether the first page of a
/// section has a header and a footer of its own, once a copy turned that off or on again while
/// another copy had given that page one: the key of the section follows it.
const FIRST_PAGE_SWITCH: &str = "first-page";

/// The entry of the map of margins that says whether the even pages have headers and footers of
/// their own, once a copy turned that off or on again while another copy had given those pages
/// one.
const EVEN_PAGES_SWITCH: &str = "even-pages";

/// The key of the switch of the first page of the section of the key `section`.
fn first_page_switch(section: &str) -> String {
    format!("{FIRST_PAGE_SWITCH}{MARGIN_SEPARATOR}{section}")
}

/// What the switch of the key `key` in the map of margins `shared` says; none before a copy wrote
/// it.
fn switch_of(shared: &LoroMap, key: &str) -> Option<bool> {
    match shared.get(key)? {
        ValueOrContainer::Value(LoroValue::Bool(on)) => Some(on),
        _ => None,
    }
}

/// The keys of the sections of the switches of the first pages in the map of margins `shared`.
fn switched_sections(shared: &LoroMap) -> BTreeSet<String> {
    let prefix = format!("{FIRST_PAGE_SWITCH}{MARGIN_SEPARATOR}");
    let mut found = BTreeSet::new();
    shared.for_each(|key, _| {
        if let Some(section) = key.strip_prefix(&prefix) {
            found.insert(section.to_owned());
        }
    });
    found
}

/// The IDs of the relationships by which the sections of `part` name their headers and footers.
pub(crate) fn margin_ids(part: &XmlPart) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut stack: Vec<NodeKey> = part.root_element().ok().into_iter().collect();
    while let Some(node) = stack.pop() {
        let is_margin = part
            .name(node)
            .is_some_and(|name| MARGIN_REFERENCES.contains(&name.local));
        if is_margin && let Some(id) = part.attribute(node, Some(RELATIONSHIPS), "id") {
            found.insert(id.to_owned());
        }
        stack.extend(part.children(node));
    }
    found
}

/// A header or a footer that a copy gave to a section, as its key names it.
struct Margin<'k> {
    /// The ID of the paragraph that ends the section, or [`LAST_SECTION`].
    section: &'k str,
    header: bool,
    pages: HeaderPages,
}

/// The names of the pages of a margin in its key.
const PAGES: [(HeaderPages, &str); 3] = [
    (HeaderPages::Default, "default"),
    (HeaderPages::First, "first"),
    (HeaderPages::Even, "even"),
];

/// The names of the two kinds of margins in a key, each with whether it is a header.
const MARGIN_KINDS: [(bool, &str); 2] = [(true, "header"), (false, "footer")];

impl<'k> Margin<'k> {
    fn key(&self) -> String {
        let kind = MARGIN_KINDS
            .iter()
            .find(|(header, _)| *header == self.header)
            .map_or("header", |(_, name)| *name);
        let pages = PAGES
            .iter()
            .find(|(pages, _)| *pages == self.pages)
            .map_or("default", |(_, name)| *name);
        format!(
            "{kind}{MARGIN_SEPARATOR}{pages}{MARGIN_SEPARATOR}{}",
            self.section
        )
    }

    fn parse(key: &'k str) -> Option<Self> {
        let mut parts = key.splitn(3, MARGIN_SEPARATOR);
        let (kind, name, section) = (parts.next()?, parts.next()?, parts.next()?);
        let header = MARGIN_KINDS.iter().find(|(_, known)| *known == kind)?.0;
        let pages = PAGES.iter().find(|(_, known)| *known == name)?.0;
        Some(Self {
            section,
            header,
            pages,
        })
    }

    /// The edit that gives the section of `at` the margin, or takes it from it.
    const fn edit(&self, at: EditPosition, gives: bool) -> Edit {
        let pages = self.pages;
        match (gives, self.header) {
            (true, true) => Edit::InsertHeader { at, pages },
            (true, false) => Edit::InsertFooter { at, pages },
            (false, true) => Edit::RemoveHeader { at, pages },
            (false, false) => Edit::RemoveFooter { at, pages },
        }
    }
}

/// Between the key of a margin and the actor that gave it, in an entry of the map of margins:
/// each actor writes an entry of its own, so that its undo takes back its own alone, and the
/// margin stays while another's stands.
const GIVER_SEPARATOR: char = '\u{1f}';

/// The entries of the map of margins `shared`, each with the key of its margin.
fn margin_entries(shared: &LoroMap) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    shared.for_each(|entry, _| {
        if let Some((key, _)) = entry.rsplit_once(GIVER_SEPARATOR) {
            entries.push((key.to_owned(), entry.to_owned()));
        }
    });
    entries
}

impl Bridge {
    /// How the bridge reads the engine's paragraphs now.
    pub(crate) fn reading(&self) -> Reading<'_> {
        Reading {
            plain: self.plain,
            first: self.first,
            stories: &self.story_ids,
            margins: &self.margin_ids,
            unknown: RefCell::new(Vec::new()),
            moves: MoveNames::new(&self.moves),
            floating: &self.floating,
            groups: &self.groups,
            unnamed: RefCell::new(Vec::new()),
            pictures: self.pictures.as_ref(),
            media: &self.media,
            new_fields: self.new_fields.as_ref(),
        }
    }

    /// Knows the engine's story `story` as the shared story `id`.
    pub(crate) fn know(&mut self, id: &str, story: StoryKey) {
        let Some(node) = story.element() else { return };
        if let Some(old) = self.story_ids.insert(node, id.to_owned())
            && old != id
            && let Some(stories) = self.stories.get_mut(&old)
        {
            stories.retain(|other| *other != story);
        }
        let stories = self.stories.entry(id.to_owned()).or_default();
        if !stories.contains(&story) {
            stories.push(story);
        }
    }

    /// The stories of `source` that the bridge knows as `id`.
    pub(crate) fn held_stories(&self, source: &SourceDocument, id: &str) -> Vec<StoryKey> {
        let known = self.stories.get(id).into_iter().flatten().copied();
        known.filter(|story| source.has_story(*story)).collect()
    }

    /// The story of the element `node`, which the bridge knows as `id`.
    pub(crate) fn story_at(&self, id: &str, node: NodeKey) -> Option<StoryKey> {
        let mut known = self.stories.get(id)?.iter().copied();
        known.find(|story| story.element() == Some(node))
    }

    /// Makes the engine's document hold what else follows from what this copy wrote: the twins of
    /// the stories and of the tables that it wrote, the one place of each floating drawing, and the comments of the cells that it brought
    /// back. Gives the commits.
    pub(crate) fn sync_written(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
    ) -> Result<Vec<Commit>, CollabError> {
        let (mut commits, mut synced) = (Vec::new(), HashSet::new());
        for id in std::mem::take(&mut self.stale) {
            self.sync_named(doc, host, &id, (&mut commits, &mut synced))?;
        }
        self.sync_stale_tables(doc, host, (&mut commits, &mut synced))?;
        self.settle_drawings(doc, host, &mut commits)?;
        let commented = !doc.get_map(COMMENTS).is_empty();
        if std::mem::take(&mut self.revived) && commented && !self.plain {
            self.sync_comments(doc, host, &mut commits)?;
        }
        Ok(commits)
    }

    /// Gives each of the stories `unknown` a key of the copy of `pen`.
    pub(crate) fn name_stories(&mut self, unknown: &[StoryKey], pen: &mut Pen<'_>) {
        for story in unknown {
            let id = format!("{}:{}", kind_of(*story), pen.id());
            self.know(&id, *story);
        }
    }

    /// Knows the stories of the first version `source` by their keys: a header and a footer by
    /// the name of its part, a note by its ID and a text box by its number in the document.
    pub(crate) fn know_first_stories(&mut self, source: &SourceDocument) {
        self.margin_ids = margin_ids(source.main());
        self.first_section = last_section(source, &self.margin_ids);
        let mut boxes = 0;
        for story in source.stories() {
            let name = match story {
                StoryKey::Header(_) | StoryKey::Footer(_) => {
                    source.story_part(story).map(str::to_owned)
                }
                StoryKey::Footnote(_) | StoryKey::Endnote(_) => {
                    source.note_id(story).map(str::to_owned)
                }
                StoryKey::TextBox(_) => {
                    boxes += 1;
                    Some(boxes.to_string())
                }
                _ => None,
            };
            if let Some(name) = name {
                self.know(&format!("{}:{name}", kind_of(story)), story);
            }
        }
    }

    /// Knows the stories of `source`, a file that an agent made of the file `was`, by the keys that
    /// `known` knows those of `was` by: a header, a footer and a note by its name in the file, and
    /// a text box by its place among the text boxes, or by its text once the agent added or
    /// removed one.
    pub(crate) fn know_as_in(
        &mut self,
        source: &SourceDocument,
        (was, known): (&SourceDocument, &Self),
    ) {
        type Name<'s> = (&'static str, Option<&'s str>);
        fn name(source: &SourceDocument, story: StoryKey) -> Name<'_> {
            let name = source.story_part(story).filter(|_| !story.is_note());
            (kind_of(story), source.note_id(story).or(name))
        }
        let is_box = |story: &StoryKey| matches!(story, StoryKey::TextBox(_));
        let (old_boxes, old): (Vec<StoryKey>, Vec<StoryKey>) =
            was.stories().into_iter().partition(is_box);
        let (new_boxes, new): (Vec<StoryKey>, Vec<StoryKey>) =
            source.stories().into_iter().partition(is_box);
        let mut pairs = Vec::new();
        for story in new.into_iter().filter(|story| *story != StoryKey::Body) {
            let same = |other: &&StoryKey| name(was, **other) == name(source, story);
            pairs.extend(old.iter().find(same).map(|old| (*old, story)));
        }
        if old_boxes.len() == new_boxes.len() {
            pairs.extend(old_boxes.into_iter().zip(new_boxes));
        } else {
            let texts = |source: &SourceDocument, boxes: &[StoryKey]| -> Vec<String> {
                let text = |story: &StoryKey| source.plain_text(source.story_range(*story));
                boxes.iter().map(text).collect()
            };
            let (old_texts, new_texts) = (texts(was, &old_boxes), texts(source, &new_boxes));
            let mut taken = 0;
            for (text, story) in new_texts.iter().zip(new_boxes) {
                let found = old_texts
                    .iter()
                    .skip(taken)
                    .position(|old| old == text)
                    .map(|at| taken + at);
                if let Some(at) = found {
                    pairs.extend(old_boxes.get(at).map(|old| (*old, story)));
                    taken = at + 1;
                }
            }
        }
        for (old, story) in pairs {
            let id = old
                .element()
                .and_then(|node| known.story_ids.get(&node).cloned());
            if let Some(id) = id {
                self.know(&id, story);
            }
        }
        self.know_drawings_as_in(source, (was, known));
        self.moves.clone_from(&known.moves);
    }

    /// Writes the stories of the first version `source` into the shared document `doc`, whose
    /// body holds the first version without them, and the characters of the body and of its
    /// tables that name them. The same first version and the same IDs give the same operations.
    pub(crate) fn write_first_stories(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        self.first = false;
        self.know_first_stories(source);
        let mut named = Vec::new();
        for paragraph in source.paragraphs() {
            if source.text(paragraph)?.text().contains(OBJECT_CHARACTER) {
                named.push(paragraph);
            }
        }
        self.write_touched(doc, source, &named, pen)?;
        for story in source.stories() {
            let id = story
                .element()
                .and_then(|node| self.story_ids.get(&node).cloned());
            if let Some(id) = id {
                self.write_named((doc, source), &id, story, pen)?;
            }
        }
        self.write_born((doc, source), pen)?;
        Ok(())
    }

    /// Writes the engine's story `story` into the shared story `id`, or keeps it for
    /// [`Self::write_born`] when `doc` has none.
    pub(crate) fn write_named(
        &mut self,
        (doc, source): (&LoroDoc, &SourceDocument),
        id: &str,
        story: StoryKey,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let Some(shared) = named_story(doc, id) else {
            if !self.born.iter().any(|born| born == id) {
                self.born.push(id.to_owned());
            }
            return Ok(());
        };
        let stored = shared.read_all()?;
        let nodes = source.story_blocks(story);
        self.write_story(
            (doc, source),
            &shared,
            (0, &stored),
            &nodes,
            (None, None),
            pen,
        )?;
        if self.held_stories(source, id).len() > 1 {
            self.stale.insert(id.to_owned());
        }
        Ok(())
    }

    /// Writes the new stories of `source` into the shared document `doc`, and says whether there
    /// were any. They go in a commit of their own that no undo takes back: the undo of a new
    /// note or a new header takes away the character or the section's entry that names it, and
    /// where another copy brought that back in the meantime, the story still has its text.
    pub(crate) fn write_born(
        &mut self,
        (doc, source): (&LoroDoc, &SourceDocument),
        pen: &mut Pen<'_>,
    ) -> Result<bool, CollabError> {
        let mut wrote = false;
        // A new story may hold another, such as a note with a text box.
        while !self.born.is_empty() {
            for id in std::mem::take(&mut self.born) {
                if let Some(story) = self.held_stories(source, &id).first().copied() {
                    Story::ensure_in(&doc.get_map(STORIES).ensure_mergeable_map(&id)?)?;
                    self.write_named((doc, source), &id, story, pen)?;
                    wrote = true;
                }
            }
        }
        Ok(wrote)
    }

    /// Writes the properties of the last section of `source`, once they are others than `doc` has.
    fn write_section(&mut self, doc: &LoroDoc, source: &SourceDocument) -> Result<(), CollabError> {
        let section = last_section(source, &self.margin_ids);
        if section != *shared_section(doc).as_ref().unwrap_or(&self.first_section) {
            doc.get_map(MARGINS).insert(LAST_SECTION_ENTRY, section)?;
        }
        Ok(())
    }

    /// Writes the properties of the last section of `source`, and the headers and the footers
    /// that its sections name and that the first version did not have, and takes from `doc`
    /// those of its sections that they name no more.
    pub(crate) fn write_margins(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        self.write_section(doc, source)?;
        let shared = doc.get_map(MARGINS);
        let entries = margin_entries(&shared);
        let standing = self.standing_margins(source);
        let mut held = BTreeSet::new();
        for margin in source.section_margins() {
            let id = margin
                .story
                .element()
                .and_then(|node| self.story_ids.get(&node).cloned());
            if id.as_deref().is_some_and(|id| Margin::parse(id).is_none()) {
                // A header of the first version.
                continue;
            }
            let Some(section) = self.section_key(margin.end) else {
                continue;
            };
            let key = Margin {
                section: &section,
                header: matches!(margin.story, StoryKey::Header(_)),
                pages: margin.pages,
            }
            .key();
            if id.as_deref() != Some(&key) {
                self.know(&key, margin.story);
                self.write_named((doc, source), &key, margin.story, pen)?;
            }
            if !entries.iter().any(|(given, _)| *given == key) {
                let entry = format!("{key}{GIVER_SEPARATOR}{}", doc.peer_id());
                shared.insert(&entry, true)?;
            }
            held.insert(key);
        }
        for (key, entry) in entries {
            let ours = Margin::parse(&key).is_some_and(|margin| self.has_section(margin.section));
            if ours && !held.contains(&key) && !standing.contains(&key) {
                shared.delete(&entry)?;
            }
        }
        self.write_switches(&shared, source, &standing)
    }

    /// The keys of the margins that the sections of `source` name as the first version did. A
    /// section has one header and one footer for a kind of pages, so one of the first version
    /// stands before one that a copy gave the section there, as when a copy gives a section a
    /// new header while the undo of another brings its first one back. The entry of the new one
    /// stays, and the section takes it when a redo takes the first one away again; a person who
    /// removes the header of the section removes both.
    fn standing_margins(&self, source: &SourceDocument) -> BTreeSet<String> {
        let mut standing = BTreeSet::new();
        for margin in source.section_margins() {
            let known = (margin.story.element()).and_then(|node| self.story_ids.get(&node));
            let first = known.is_some_and(|id| Margin::parse(id).is_none());
            if first && let Some(section) = self.section_key(margin.end) {
                let margin = Margin {
                    section: &section,
                    header: matches!(margin.story, StoryKey::Header(_)),
                    pages: margin.pages,
                };
                standing.insert(margin.key());
            }
        }
        standing
    }

    /// Writes the switches of the first and the even pages of `source` where they differ from
    /// what the map of margins `shared` says of them. A section whose first page a copy gave a
    /// header or a footer, and the even pages once a copy gave them one, take an entry that says
    /// whether those pages have their own, so that a copy that turns that off, or on again,
    /// reaches the others while the headers and the footers of those pages stay named. Without
    /// an entry those pages have their own, as the copy that gave them one made them. A margin
    /// of `standing`, before which one of the first version stands, says nothing.
    fn write_switches(
        &self,
        shared: &LoroMap,
        source: &SourceDocument,
        standing: &BTreeSet<String>,
    ) -> Result<(), CollabError> {
        let given: Vec<(String, HeaderPages)> = margin_entries(shared)
            .iter()
            .filter(|(key, _)| !standing.contains(key))
            .filter_map(|(key, _)| {
                Margin::parse(key).map(|margin| (margin.section.to_owned(), margin.pages))
            })
            .collect();
        let mut sections = switched_sections(shared);
        sections.extend(
            given
                .iter()
                .filter(|(_, pages)| *pages == HeaderPages::First)
                .map(|(section, _)| section.clone()),
        );
        for section in sections {
            let Some(at) = self.place_in_section(source, &section) else {
                continue;
            };
            let own = source
                .section_at(at)
                .is_some_and(|place| place.own_first_page);
            let key = first_page_switch(&section);
            if switch_of(shared, &key).unwrap_or(true) != own {
                shared.insert(&key, own)?;
            }
        }
        let said = switch_of(shared, EVEN_PAGES_SWITCH);
        let even_given = given.iter().any(|(_, pages)| *pages == HeaderPages::Even);
        let own = source.tells_even_pages();
        if (even_given || said.is_some()) && said.unwrap_or(true) != own {
            shared.insert(EVEN_PAGES_SWITCH, own)?;
        }
        Ok(())
    }

    /// Makes the first and the even pages of the engine's document have headers and footers of
    /// their own as the switches of the map of margins `shared` say, once a copy wrote them.
    fn sync_switches(
        &self,
        shared: &LoroMap,
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        for section in switched_sections(shared) {
            let on = switch_of(shared, &first_page_switch(&section));
            let at = self.place_in_section(host.source(), &section);
            let (Some(on), Some(at)) = (on, at) else {
                continue;
            };
            let held = host.source().section_at(at);
            if held.is_some_and(|place| place.own_first_page != on) {
                commits.push(host.transact(&[Edit::SetOwnFirstPage { at, on }])?);
            }
        }
        if let Some(on) = switch_of(shared, EVEN_PAGES_SWITCH)
            && host.source().tells_even_pages() != on
        {
            commits.push(host.transact(&[Edit::SetEvenAndOddHeaders { on }])?);
        }
        Ok(())
    }

    /// The key of the section that the paragraph `end` ends, or of the last section.
    fn section_key(&self, end: Option<NodeKey>) -> Option<String> {
        match end {
            None => Some(LAST_SECTION.to_owned()),
            Some(end) => self.paragraph_id(end),
        }
    }

    /// Whether the body has the section of the key `section`.
    fn has_section(&self, section: &str) -> bool {
        section == LAST_SECTION || self.paragraph_node(section).is_some()
    }

    /// Makes the last section of the engine's document have the properties that the shared
    /// document `doc` gives it. A header or a footer of the first page (`own_page`) gives the
    /// section a first page of its own, whether those properties say so or not: another copy's
    /// page setup at the same time may have taken their place.
    fn sync_section(
        &self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        own_page: bool,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        let wanted = shared_section(doc).unwrap_or_else(|| self.first_section.clone());
        let held = host.source().last_section();
        let held = held.map_or_else(String::new, |section| section.xml);
        let (left, own) = split_margins(&held, &self.margin_ids);
        let same = if own_page {
            without_title_page(&left) == without_title_page(&wanted)
        } else {
            left == wanted
        };
        if same {
            return Ok(());
        }
        let markup = with_margins(&wanted, &own);
        let named = if markup.is_empty() { &held } else { &markup };
        let name = MarkupText::of(named).map_or("", |markup| markup.qualified_name());
        commits.push(host.transact(&[Edit::SetPropertyElement {
            owner: PropertyOwner::Body,
            name: name.to_owned(),
            xml: (!markup.is_empty()).then_some(markup),
        }])?);
        Ok(())
    }

    /// Makes the sections of the engine's document name the headers and the footers that the
    /// shared document `doc` gives them, and no other that a copy made.
    pub(crate) fn sync_margins(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let shared = doc.get_map(MARGINS);
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        for (key, _) in margin_entries(&shared) {
            if Margin::parse(&key).is_some_and(|margin| self.has_section(margin.section)) {
                wanted.insert(key);
            }
        }
        let of_first_page = |margin: Margin<'_>| {
            margin.section == LAST_SECTION && margin.pages == HeaderPages::First
        };
        // Where a switch says whether the first page has its own, the switch sets it below.
        let switched = switch_of(&shared, &first_page_switch(LAST_SECTION)).is_some();
        let own_page = |wanted: &BTreeSet<String>| {
            let mut margins = wanted.iter().filter_map(|key| Margin::parse(key));
            switched || margins.any(of_first_page)
        };
        self.sync_section(doc, host, own_page(&wanted), commits)?;
        let standing = self.standing_margins(host.source());
        if !wanted.is_disjoint(&standing) {
            wanted.retain(|key| !standing.contains(key));
            self.sync_section(doc, host, own_page(&wanted), commits)?;
        }
        let made = |bridge: &Self| bridge.stories.keys().any(|id| Margin::parse(id).is_some());
        if wanted.is_empty() && !made(self) {
            return self.sync_switches(&shared, host, commits);
        }
        let mut named = BTreeSet::new();
        for margin in host.source().section_margins() {
            let id = margin
                .story
                .element()
                .and_then(|node| self.story_ids.get(&node).cloned());
            named.extend(id.filter(|id| Margin::parse(id).is_some()));
        }
        // One that the section names and does not show, since its properties that came from
        // another copy do not tell the first or the even pages apart, is given again; one whose
        // pages a switch turned off stays as it is.
        named.retain(|key: &String| {
            let shown = Margin::parse(key).is_some_and(|margin| {
                let at = self.place_in_section(host.source(), margin.section);
                let shown = |at| (host.source()).shown_margin(at, margin.pages, margin.header);
                at.and_then(shown).is_some()
            });
            let off = Margin::parse(key).is_some_and(|margin| {
                let switch = match margin.pages {
                    HeaderPages::First => first_page_switch(margin.section),
                    HeaderPages::Even => EVEN_PAGES_SWITCH.to_owned(),
                    _ => return false,
                };
                switch_of(&shared, &switch) == Some(false)
            });
            shown || off || !wanted.contains(key)
        });
        for (key, gives) in named
            .difference(&wanted)
            .map(|key| (key, false))
            .chain(wanted.difference(&named).map(|key| (key, true)))
        {
            let Some(margin) = Margin::parse(key) else {
                continue;
            };
            let Some(at) = self.place_in_section(host.source(), margin.section) else {
                continue;
            };
            commits.push(host.transact(&[margin.edit(at, gives)])?);
            // The section names one of its own now, so that is the one that it shows.
            let source = host.source();
            let made = gives
                .then(|| source.shown_margin(at, margin.pages, margin.header))
                .flatten()
                .and_then(|start| source.story_of(start.paragraph));
            if let Some(story) = made {
                self.know(key, story);
                self.sync_named(doc, host, key, (commits, synced))?;
            }
        }
        // A margin given again turns its pages on, which a switch may turn off.
        self.sync_switches(&shared, host, commits)
    }

    /// A place of the body in the section of the key `section`.
    fn place_in_section(&self, source: &SourceDocument, section: &str) -> Option<EditPosition> {
        if section == LAST_SECTION {
            return source
                .whole()
                .map(|whole| EditPosition::new(whole.end.paragraph, 0, Affinity::After));
        }
        let paragraph = self.paragraph_node(section)?;
        Some(EditPosition::new(paragraph, 0, Affinity::After))
    }

    /// Makes the engine's story that the bridge knows as `id` hold the shared story; one that the
    /// shared document does not hold yet, and one that the engine lacks, stay as they are.
    pub(crate) fn sync_named(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        id: &str,
        (commits, synced): (&mut Vec<Commit>, &mut HashSet<String>),
    ) -> Result<(), CollabError> {
        let stories = self.held_stories(host.source(), id);
        if stories.is_empty() {
            return Ok(());
        }
        let Some(shared) = named_story(doc, id) else {
            return Ok(());
        };
        if !synced.insert(id.to_owned()) {
            return Ok(());
        }
        let wanted = complete(None, shared.read_all()?, None);
        for story in stories {
            let blocks: Vec<Block> = host.source().story_blocks(story);
            let count = blocks.len();
            self.sync_story(
                doc,
                host,
                (Place::Story(story), blocks, 0, count),
                &wanted,
                (&mut *commits, &mut *synced),
            )?;
        }
        Ok(())
    }

    /// Knows the stories of the objects of the engine's paragraph `node` by the keys that the
    /// objects of `wanted`, which holds the same characters, name, and gives the keys of those
    /// that it did not know so.
    pub(crate) fn adopt(
        &mut self,
        source: &SourceDocument,
        node: NodeKey,
        wanted: &Paragraph,
    ) -> Result<Vec<String>, CollabError> {
        let named = |value: &String| value.contains(NOTE_SEPARATOR);
        let values: Vec<&String> = wanted
            .char_marks()
            .into_iter()
            .filter_map(|marks| marks.get(OBJECT))
            .filter(|value| named(value))
            .collect();
        if values.is_empty() {
            return Ok(Vec::new());
        }
        let elements = source.paragraph_elements(node)?;
        let objects: Vec<&[StoryKey]> = elements
            .spans
            .iter()
            .filter(|span| !span.stories.is_empty())
            .map(|span| span.stories.as_slice())
            .collect();
        let mut found = Vec::new();
        for (value, stories) in values.into_iter().zip(objects) {
            for (id, story) in object_parts(value).0.into_iter().zip(stories) {
                let known = story
                    .element()
                    .is_some_and(|node| self.story_ids.get(&node).map(String::as_str) == Some(id));
                if !known {
                    self.know(id, *story);
                    found.push(id.to_owned());
                }
            }
        }
        Ok(found)
    }

    /// Forgets the stories that the engine's document lacks.
    pub(crate) fn prune_stories(&mut self, source: &SourceDocument) {
        self.stories.retain(|_, stories| {
            stories.retain(|story| source.has_story(*story));
            !stories.is_empty()
        });
        let stories = &self.stories;
        self.story_ids.retain(|node, id| {
            let mut known = stories.get(id).into_iter().flatten();
            known.any(|story| story.element() == Some(*node))
        });
    }
}

/// The shared story `id` of `doc`, if it holds one.
pub(crate) fn named_story(doc: &LoroDoc, id: &str) -> Option<Story> {
    Story::in_map(&map_at(&doc.get_map(STORIES), id)?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use f_office::transaction::HeaderPages;

    use super::{Margin, keyed_object, object_parts, without_own_margins};

    #[test]
    fn an_object_names_its_stories_before_its_markup() {
        let keys = ["footnote:3".to_owned(), "textbox:1a.2".to_owned()];
        let value = keyed_object(&keys, "<w:drawing/>");
        assert_eq!(
            object_parts(&value),
            (vec!["footnote:3", "textbox:1a.2"], "<w:drawing/>")
        );
        assert_eq!(object_parts("<w:cr/>"), (Vec::new(), "<w:cr/>"));
    }

    #[test]
    fn a_margin_is_its_key() {
        for header in [true, false] {
            for pages in [HeaderPages::Default, HeaderPages::First, HeaderPages::Even] {
                let key = Margin {
                    section: "1a.2",
                    header,
                    pages,
                }
                .key();
                let read = Margin::parse(&key).unwrap();
                assert_eq!(
                    (read.section, read.header, read.pages),
                    ("1a.2", header, pages)
                );
            }
        }
        assert!(Margin::parse("header:word/header1.xml").is_none());
        assert!(Margin::parse("header/other/last").is_none());
    }

    #[test]
    fn a_section_keeps_the_margins_of_the_first_version_alone() {
        let known = BTreeSet::from(["rId7".to_owned()]);
        let xml = r#"<w:sectPr><w:headerReference w:type="default" r:id="rId7"/><w:footerReference w:type="first" r:id="rId70"/><w:pgSz w:w="1"/></w:sectPr>"#;
        assert_eq!(
            without_own_margins(xml, &known),
            r#"<w:sectPr><w:headerReference w:type="default" r:id="rId7"/><w:pgSz w:w="1"/></w:sectPr>"#
        );
    }
}
