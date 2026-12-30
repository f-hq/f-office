//! Whether an update is one that a commenter may send (**Commenter update**). A commenter
//! suggests and comments, and changes nothing else: with every tracked change of theirs
//! rejected, the document reads as before, character by character and property by property.
//!
//! The room does not trust the editor that wrote the update, so the check reads what the update
//! makes of the room's own document: what each text, each paragraph, the comments and the form
//! hold before it and after it. A change of anything else is none that a commenter makes. What
//! the operations of the update write is read too, where another operation wins over them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use loro::cursor::{Cursor, PosType, Side};
use loro::event::Diff;
use loro::{
    Container, ContainerID, JsonOpContent, JsonTextOp, LoroDoc, LoroMap, LoroText, LoroValue,
    TextDelta, ValueOrContainer, VersionVector,
};

use crate::CollabError;
use crate::attributions::changes_since;
use crate::comments::{
    CommentContent, RANGE, RESOLVED, comment_of_key, is_content_key, key_of, range_at,
};
use crate::content::{
    MARK_KEY, Marks, OBJECT, PARAGRAPH_ID, PARAGRAPH_KEY, PARAGRAPH_MARK, TABLE_ID,
};
use crate::delta::{keys_of, path_keys};
use crate::doc::{BASE_ACTOR, is_raise};
use crate::stamp::{Attribution, DELETED, INSERTED, MARK_DELETED, MARK_INSERTED, revision_of};
use crate::stamp::{Stamp, is_revision_key};
use crate::store::{
    BODY, BODY_PARAGRAPHS, COMMENTS, META, STORY_PARAGRAPHS, STORY_TEXT, Story, TABLES, map_at,
    string_of,
};
use crate::table::CELLS;

/// The elements that a character of a suggestion may stand for: a tab and a line break.
const PLAIN_OBJECTS: [(char, &str); 2] = [('\t', "<w:tab/>"), ('\n', "<w:br/>")];

/// The local name of the element of a paragraph's section, which no suggestion brings.
const SECTION: &str = "sectPr";

/// The marks of one character.
type Attributes = BTreeMap<String, LoroValue>;

/// A story of the shared document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Body,
    /// The cell of a key in the table of an ID.
    Cell(String, String),
}

impl Place {
    /// Its story in `doc`, if `doc` holds it.
    fn story(&self, doc: &LoroDoc) -> Option<Story> {
        match self {
            Self::Body => Some(Story::body(doc)),
            Self::Cell(table, cell) => {
                let cells = map_at(&map_at(&doc.get_map(TABLES), table)?, CELLS)?;
                Story::in_map(&map_at(&cells, cell)?)
            }
        }
    }
}

/// The story whose text the keys `keys` lead to.
fn place_of(keys: &[&str]) -> Option<Place> {
    match keys {
        [BODY] => Some(Place::Body),
        [TABLES, table, CELLS, cell, STORY_TEXT] => {
            Some(Place::Cell((*table).to_owned(), (*cell).to_owned()))
        }
        _ => None,
    }
}

/// What an update changed of a story.
#[derive(Clone, Debug, Default)]
struct Touched {
    text: Vec<TextDelta>,
    /// The IDs of the paragraphs whose properties changed.
    paragraphs: BTreeSet<String>,
}

/// What an update changed of the shared document.
#[derive(Clone, Debug, Default)]
struct Seen {
    stories: BTreeMap<Place, Touched>,
    comments: BTreeSet<String>,
    meta: bool,
    /// Whether it changed something else, such as a table.
    other: bool,
    /// The texts and the maps that it changed.
    containers: HashSet<ContainerID>,
}

impl Seen {
    /// Takes the change `diff` of the container that the keys `keys` lead to.
    fn take(&mut self, keys: &[&str], diff: &Diff<'_>) {
        let (place, rest) = match keys {
            [BODY] => (Place::Body, &[STORY_TEXT][..]),
            [BODY_PARAGRAPHS, rest @ ..] if rest.len() < 2 => {
                return self.take_paragraphs(Place::Body, rest, diff);
            }
            [TABLES, table, CELLS, cell, rest @ ..] => {
                (Place::Cell((*table).to_owned(), (*cell).to_owned()), rest)
            }
            [COMMENTS] => {
                if let Diff::Map(map) = diff {
                    self.comments
                        .extend(map.updated.keys().map(ToString::to_string));
                    return;
                }
                self.other = true;
                return;
            }
            [META] => {
                self.meta = true;
                return;
            }
            _ => {
                self.other = true;
                return;
            }
        };
        match (rest, diff) {
            ([STORY_TEXT], Diff::Text(items)) => {
                self.stories
                    .entry(place)
                    .or_default()
                    .text
                    .clone_from(items);
            }
            ([STORY_PARAGRAPHS, rest @ ..], _) if rest.len() < 2 => {
                self.take_paragraphs(place, rest, diff);
            }
            _ => self.other = true,
        }
    }

    /// Takes the change `diff` of the map of the paragraphs of the story `place`, or of the map
    /// of the paragraph that `rest` names.
    fn take_paragraphs(&mut self, place: Place, rest: &[&str], diff: &Diff<'_>) {
        let Diff::Map(map) = diff else {
            self.other = true;
            return;
        };
        let paragraphs = &mut self.stories.entry(place).or_default().paragraphs;
        match rest.first() {
            Some(id) => {
                paragraphs.insert((*id).to_owned());
            }
            None => paragraphs.extend(map.updated.keys().map(ToString::to_string)),
        }
    }
}

/// The property values that a document holds, by key and by the element that they are, without
/// the author of a tracked change. A suggestion takes its look from the text around it, and so
/// brings no value of its own, which the edit engine of another copy might not read.
#[derive(Default)]
struct Looks(Option<HashSet<(String, String)>>);

/// The key and the element of the value `value` of the property `key`: a paragraph's mark and a
/// run have the same properties.
fn look_of(key: &str, value: &str) -> (String, String) {
    let element = if is_revision_key(key) {
        revision_of(value).and_then(|(_, xml)| xml).unwrap_or(value)
    } else {
        value
    };
    let key = key.strip_prefix(MARK_KEY).unwrap_or(key);
    (key.to_owned(), element.to_owned())
}

impl Looks {
    /// Whether `doc` holds the value `value` of the property `key`.
    fn hold(&mut self, doc: &LoroDoc, key: &str, value: &str) -> bool {
        self.0
            .get_or_insert_with(|| looks_in(doc))
            .contains(&look_of(key, value))
    }
}

/// The property values that `doc` holds.
fn looks_in(doc: &LoroDoc) -> HashSet<(String, String)> {
    let mut found = HashSet::new();
    let mut stories = vec![Story::body(doc)];
    doc.get_map(TABLES).for_each(|_, table| {
        if let ValueOrContainer::Container(Container::Map(table)) = table
            && let Some(cells) = map_at(&table, CELLS)
        {
            cells.for_each(|_, cell| {
                if let ValueOrContainer::Container(Container::Map(cell)) = cell {
                    stories.extend(Story::in_map(&cell));
                }
            });
        }
    });
    for story in stories {
        for item in story.text.to_delta() {
            if let TextDelta::Insert {
                attributes: Some(attributes),
                ..
            } = item
            {
                found.extend(attributes.iter().filter_map(|(key, value)| {
                    Some(look_of(key, string_of(Some(value))?.as_str()))
                }));
            }
        }
        story.paragraphs.for_each(|_, paragraph| {
            if let ValueOrContainer::Container(Container::Map(paragraph)) = paragraph {
                let values = crate::store::string_values(&paragraph);
                found.extend(values.iter().map(|(key, value)| look_of(key, value)));
            }
        });
    }
    found
}

/// Whether every character of `text` is one that a DOCX file holds and that ends no paragraph.
fn is_text(text: &str) -> bool {
    text.chars().all(|ch| match ch {
        '\t' | '\n' => true,
        '\r' | PARAGRAPH_MARK | '\u{FFFE}' | '\u{FFFF}' => false,
        ch => ch >= ' ',
    })
}

/// Whether the name and the date of `stamp` are ones that a DOCX file holds.
fn is_written(stamp: &Stamp) -> bool {
    !stamp.author_name.trim().is_empty() && is_text(&stamp.author_name) && is_text(&stamp.date)
}

/// The characters `range` of `text` with their marks.
fn chars_of(text: &LoroText, range: Range<usize>) -> Result<Vec<(char, Attributes)>, CollabError> {
    let mut found = Vec::with_capacity(range.len());
    if range.is_empty() {
        return Ok(found);
    }
    for item in text.slice_delta(range.start, range.end, PosType::Unicode)? {
        if let TextDelta::Insert { insert, attributes } = item {
            let marks: Attributes = attributes
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, value)| *value != LoroValue::Null)
                .collect();
            found.extend(insert.chars().map(|ch| (ch, marks.clone())));
        }
    }
    Ok(found)
}

/// The IDs of the paragraph marks of `text`.
fn paragraph_ids(text: &LoroText) -> HashSet<String> {
    text.to_delta()
        .into_iter()
        .filter_map(|item| match item {
            TextDelta::Insert { insert, attributes } if insert.contains(PARAGRAPH_MARK) => {
                string_of(attributes?.get(PARAGRAPH_ID))
            }
            _ => None,
        })
        .collect()
}

/// The properties of the paragraph `id` of `story`; none when they hold what is no string.
fn properties(story: Option<&Story>, id: &str) -> Option<Marks> {
    let Some(story) = story else {
        return Some(Marks::new());
    };
    match story.paragraphs.get(id) {
        None => Some(Marks::new()),
        Some(ValueOrContainer::Container(Container::Map(map))) => {
            let values = crate::store::string_values(&map);
            (values.len() == map.len()).then_some(values)
        }
        Some(_) => None,
    }
}

/// The reader of one update of the commenter `actor`: the room's document before it and after
/// it.
struct Check<'a> {
    before: &'a LoroDoc,
    after: &'a LoroDoc,
    actor: &'a Attribution,
    /// The tracked changes and the comments of the first version, by key and value, which no
    /// one in the room made.
    imported: &'a HashSet<(String, String)>,
    looks: Looks,
}

impl Check<'_> {
    /// Whether the value `value` of a tracked change, one of a property when `property`, is
    /// signed by the commenter in a form that a DOCX file holds.
    fn signs(&self, value: Option<&LoroValue>, property: bool) -> bool {
        string_of(value).is_some_and(|value| {
            revision_of(&value).is_some_and(|(stamp, xml)| {
                stamp.attribution() == *self.actor
                    && xml.is_some() == property
                    && is_written(&stamp)
            })
        })
    }

    /// Whether what `found` signed and the document holds as the value `value` of `key` is the
    /// commenter's, to take back. A guest owns what any guest made, since they have no account
    /// that tells one from another, but nothing that came with the file, which has no account
    /// either.
    fn is_own(&self, found: &Attribution, key: &str, value: &str) -> bool {
        let known = if self.actor.verified {
            self.actor.user_id.is_some()
        } else {
            *self.actor == Attribution::unverified()
        };
        known && found == self.actor && !self.imported.contains(&(key.to_owned(), value.to_owned()))
    }

    /// Whether the tracked change `key` of the value `value` is the commenter's, to take back.
    fn owns(&self, key: &str, value: Option<&LoroValue>) -> bool {
        string_of(value).is_some_and(|value| {
            revision_of(&value)
                .is_some_and(|(stamp, _)| self.is_own(&stamp.attribution(), key, &value))
        })
    }

    /// Whether the deletion `old` of something that stays may become `new`: the commenter
    /// suggests it, or takes their own suggestion back.
    fn deletes(&self, old: Option<&LoroValue>, new: Option<&LoroValue>, property: bool) -> bool {
        let key = if property { MARK_DELETED } else { DELETED };
        old == new
            || ((old.is_none() || self.owns(key, old))
                && (new.is_none() || self.signs(new, property)))
    }

    /// Whether the change `touched` of the story `place` is one of a commenter.
    fn story(&mut self, place: &Place, touched: &Touched) -> Result<bool, CollabError> {
        let Some(after) = place.story(self.after) else {
            return Ok(false);
        };
        let before = place.story(self.before);
        let mut paragraphs = touched.paragraphs.clone();
        let (mut old, mut new) = (0, 0);
        let mut unwritten = BTreeSet::new();
        for item in &touched.text {
            let allowed = match item {
                TextDelta::Retain { retain, attributes } => {
                    let (from, to) = (old, new);
                    old += retain;
                    new += retain;
                    attributes.is_none()
                        || self.keeps(before.as_ref(), (from..old, &after, to..new))?
                }
                TextDelta::Insert { insert, .. } => {
                    let from = new;
                    new += insert.chars().count();
                    unwritten.extend(self.unwritten(&after, from..new)?);
                    self.inserts(&after, from..new, &mut paragraphs)?
                }
                TextDelta::Delete { delete } => {
                    let from = old;
                    old += delete;
                    if let Some(before) = &before {
                        unwritten.extend(self.unwritten(before, from..old)?);
                    }
                    self.removes(before.as_ref(), from..old, &mut paragraphs)?
                }
            };
            if !allowed {
                return Ok(false);
            }
        }
        paragraphs.retain(|id| !unwritten.contains(id));
        if paragraphs.is_empty() {
            return Ok(true);
        }
        let held = before
            .as_ref()
            .map_or_default(|story| paragraph_ids(&story.text));
        let left = paragraph_ids(&after.text);
        Ok(paragraphs.iter().all(|id| {
            self.paragraph(
                (properties(before.as_ref(), id), held.contains(id)),
                (properties(Some(&after), id), left.contains(id)),
            )
        }))
    }

    /// Whether the commenter suggests to insert the character `ch` of the story `story` with the
    /// marks `marks`.
    fn suggests(&self, story: &Story, (ch, marks): &(char, Attributes)) -> bool {
        if *ch != PARAGRAPH_MARK {
            return self.signs(marks.get(INSERTED), false);
        }
        let id = string_of(marks.get(PARAGRAPH_ID)).unwrap_or_default();
        let inserted = properties(Some(story), &id)
            .and_then(|held| held.get(MARK_INSERTED).map(|value| value.as_str().into()));
        self.signs(inserted.as_ref(), true)
    }

    /// The IDs of the paragraphs whose marks are among the characters `range` of the story `story`
    /// and which the story need not hold: those of a paragraph without properties that holds
    /// nothing but the commenter's suggestions, where the edit engine has an empty paragraph
    /// anyway: alone in the story, or between a table and another or the story's end
    /// ([`complete`](crate::content::complete)). The first suggestion there writes the
    /// paragraph's mark, and its withdrawal takes the mark away.
    fn unwritten(&self, story: &Story, range: Range<usize>) -> Result<Vec<String>, CollabError> {
        let mut found = Vec::new();
        if !story
            .text
            .slice_delta(range.start, range.end, PosType::Unicode)?
            .iter()
            .any(|item| matches!(item, TextDelta::Insert { insert, .. } if insert.contains(PARAGRAPH_MARK)))
        {
            return Ok(found);
        }
        let chars = chars_of(&story.text, 0..story.len())?;
        let is_own = |one: &&(char, Attributes)| self.suggests(story, one);
        let is_table = |next: Option<&(char, Attributes)>| {
            next.is_none_or(|(_, marks)| marks.contains_key(TABLE_ID))
        };
        for at in range {
            let Some((PARAGRAPH_MARK, marks)) = chars.get(at) else {
                continue;
            };
            let (left, right) = (chars.get(..at), chars.get(at + 1..));
            if let Some(id) = string_of(marks.get(PARAGRAPH_ID))
                && properties(Some(story), &id).is_some_and(|held| held.is_empty())
                && is_table(
                    left.unwrap_or_default()
                        .iter()
                        .rev()
                        .find(|one| !is_own(one)),
                )
                && is_table(right.unwrap_or_default().iter().find(|one| !is_own(one)))
            {
                found.push(id);
            }
        }
        Ok(found)
    }

    /// Whether the characters `old` of the story `before`, now the characters `new` of `after`,
    /// changed in no more than the commenter's suggestion to delete them.
    fn keeps(
        &self,
        before: Option<&Story>,
        (old, after, new): (Range<usize>, &Story, Range<usize>),
    ) -> Result<bool, CollabError> {
        let Some(before) = before else {
            return Ok(false);
        };
        let old = chars_of(&before.text, old)?;
        let new = chars_of(&after.text, new)?;
        Ok(old.len() == new.len()
            && old.iter().zip(&new).all(|((_, old), (_, new))| {
                let rest = |marks: &Attributes| {
                    let mut rest = marks.clone();
                    rest.remove(DELETED);
                    rest
                };
                self.deletes(old.get(DELETED), new.get(DELETED), false) && rest(old) == rest(new)
            }))
    }

    /// Whether the characters `range` of the story `story` are ones that the commenter suggests
    /// to insert. The paragraphs whose marks are among them go to `paragraphs`.
    fn inserts(
        &mut self,
        story: &Story,
        range: Range<usize>,
        paragraphs: &mut BTreeSet<String>,
    ) -> Result<bool, CollabError> {
        for (ch, marks) in chars_of(&story.text, range)? {
            if marks.contains_key(TABLE_ID) {
                return Ok(false);
            }
            if ch == PARAGRAPH_MARK {
                // The paragraph's properties say who inserted its mark.
                match string_of(marks.get(PARAGRAPH_ID)) {
                    Some(id) if !id.is_empty() => paragraphs.insert(id),
                    _ => return Ok(false),
                };
                continue;
            }
            if !is_text(ch.encode_utf8(&mut [0; 4]))
                || !self.signs(marks.get(INSERTED), false)
                || !marks
                    .iter()
                    .all(|(key, value)| self.is_look(ch, key, value))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the inserted character `ch` may have the mark `key` of the value `value`.
    fn is_look(&mut self, ch: char, key: &str, value: &LoroValue) -> bool {
        // A deletion of another person's reaches the characters that come between those that it
        // marks; the operations of the update itself write none ([`writes_own_marks`]).
        if matches!(key, INSERTED | DELETED) {
            return true;
        }
        let Some(value) = string_of(Some(value)) else {
            return false;
        };
        if key == OBJECT {
            return PLAIN_OBJECTS.contains(&(ch, value.as_str()));
        }
        key != PARAGRAPH_ID && self.looks.hold(self.before, key, &value)
    }

    /// Whether the characters `range` of the story `story`, which are gone, are the commenter's
    /// own suggestion, which no one else suggested to delete.
    fn removes(
        &self,
        story: Option<&Story>,
        range: Range<usize>,
        paragraphs: &mut BTreeSet<String>,
    ) -> Result<bool, CollabError> {
        let Some(story) = story else {
            return Ok(false);
        };
        for (ch, marks) in chars_of(&story.text, range)? {
            if ch == PARAGRAPH_MARK {
                match string_of(marks.get(PARAGRAPH_ID)) {
                    Some(id) => paragraphs.insert(id),
                    None => return Ok(false),
                };
                continue;
            }
            let deleted = marks.get(DELETED);
            if marks.contains_key(TABLE_ID)
                || !self.owns(INSERTED, marks.get(INSERTED))
                || (deleted.is_some() && !self.owns(DELETED, deleted))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether a paragraph may go from the properties `old` to `new`, each with whether the
    /// story's text has its mark: another person's gets or loses the commenter's suggestion to
    /// delete its mark alone, and one that comes or goes is the commenter's suggestion.
    fn paragraph(
        &mut self,
        (old, held): (Option<Marks>, bool),
        (new, left): (Option<Marks>, bool),
    ) -> bool {
        let (Some(old), Some(new)) = (old, new) else {
            return false;
        };
        let value = |marks: &Marks, key: &str| marks.get(key).map(|value| value.as_str().into());
        let [old_ins, new_ins] = [&old, &new].map(|marks| value(marks, MARK_INSERTED));
        let [old_del, new_del] = [&old, &new].map(|marks| value(marks, MARK_DELETED));
        let own = held && self.owns(MARK_INSERTED, old_ins.as_ref());
        match (held, left) {
            // A paragraph that came and went within the update leaves its properties behind.
            (false, false) => old.is_empty() || old == new,
            (true, false) => {
                own && (old_del.is_none() || self.owns(MARK_DELETED, old_del.as_ref()))
            }
            _ if held && !own => {
                let rest = |marks: &Marks| {
                    let mut rest = marks.clone();
                    rest.remove(MARK_DELETED);
                    rest
                };
                self.deletes(old_del.as_ref(), new_del.as_ref(), true) && rest(&old) == rest(&new)
            }
            _ => {
                let deleted = if held {
                    self.deletes(old_del.as_ref(), new_del.as_ref(), true)
                } else {
                    new_del.is_none() || self.signs(new_del.as_ref(), true)
                };
                deleted
                    && self.signs(new_ins.as_ref(), true)
                    && new
                        .iter()
                        .filter(|(key, value)| old.get(*key) != Some(value))
                        .all(|(key, value)| self.is_property(key, value))
            }
        }
    }

    /// Whether a paragraph that the commenter suggests may have the property `key` of the value
    /// `value`.
    fn is_property(&mut self, key: &str, value: &str) -> bool {
        match key {
            MARK_INSERTED => is_element(value, "<w:ins/>"),
            MARK_DELETED => is_element(value, "<w:del/>"),
            _ => {
                let section = key
                    .strip_prefix(PARAGRAPH_KEY)
                    .and_then(|name| name.rsplit(':').next())
                    == Some(SECTION);
                !section && self.looks.hold(self.before, key, value)
            }
        }
    }

    /// Whether the change of the comment `id` is one of a commenter: a comment or a reply of
    /// their own that comes, goes with no reply of another person, or gets another text or
    /// range, and a thread that anyone resolves or reopens.
    fn comment(&self, id: &str) -> bool {
        let maps = [self.before, self.after].map(|doc| doc.get_map(COMMENTS));
        let [old, new] = maps.each_ref().map(|map| content_at(map, id));
        let (Ok(old), Ok(new)) = (old, new) else {
            return false;
        };
        let [old_map, new_map] = &maps;
        let value = old_value(&maps, id);
        let own =
            |content: &CommentContent| self.is_own(&content.stamp().attribution(), id, &value);
        let content = match (&old, &new) {
            (None, None) => false,
            (Some(old), None) => own(old) && !maps.iter().any(|map| self.answered(map, id)),
            (None, Some(new)) => self.writes(new) && is_answer(new_map, new),
            (Some(old), Some(new)) => {
                old == new || (own(old) && self.writes(new) && old.parent() == new.parent())
            }
        };
        let ranged = self.marks_the_same(old_map, new_map, id)
            || (old.as_ref().is_none_or(own) && is_range(new_map, id) == new.is_some());
        content && ranged && is_state(new_map, id, new.as_ref())
    }

    /// Whether the comment `id` marks in `new` what it marks in `old`: the same range, or one
    /// that differs by the commenter's suggestions alone, as text typed at its end does.
    fn marks_the_same(&self, old: &LoroMap, new: &LoroMap, id: &str) -> bool {
        let key = key_of(id, RANGE);
        if old.get(&key).as_ref().and_then(value_of) == new.get(&key).as_ref().and_then(value_of) {
            return true;
        }
        let (Some(old), Some(new)) = (range_at(old, id), range_at(new, id)) else {
            return false;
        };
        self.is_same_place(&old.0, &new.0) && self.is_same_place(&old.1, &new.1)
    }

    /// Whether nothing but the commenter's suggestions stands between the shared positions
    /// `old` and `new`.
    fn is_same_place(&self, old: &[u8], new: &[u8]) -> bool {
        let place = |shared: &[u8]| {
            let cursor = Cursor::decode(shared).ok()?;
            let found = self.after.get_cursor_pos(&cursor).ok()?.current;
            let after =
                cursor.id.is_some() && cursor.side == Side::Right && found.side == Side::Right;
            Some((cursor.container, found.pos + usize::from(after)))
        };
        let (Some((text, old)), Some((other, new))) = (place(old), place(new)) else {
            return false;
        };
        let story = self.after.get_path_to_container(&text).and_then(|path| {
            let keys = keys_of(&text, &path);
            place_of(&keys.iter().map(String::as_str).collect::<Vec<_>>())?.story(self.after)
        });
        text == other
            && story.is_some_and(|story| {
                let range = old.min(new)..old.max(new);
                let unwritten = self.unwritten(&story, range.clone()).unwrap_or_default();
                let is_free = |one: &(char, Attributes)| {
                    self.suggests(&story, one)
                        || string_of(one.1.get(PARAGRAPH_ID))
                            .is_some_and(|id| unwritten.contains(&id))
                };
                chars_of(&story.text, range).is_ok_and(|chars| chars.iter().all(is_free))
            })
    }

    /// Whether the commenter wrote `content`, in a form that a DOCX file holds.
    fn writes(&self, content: &CommentContent) -> bool {
        let stamp = content.stamp();
        stamp.attribution() == *self.actor && is_written(&stamp) && is_text(content.text())
    }

    /// Whether another person replied to the comment `id` of `map`.
    fn answered(&self, map: &LoroMap, id: &str) -> bool {
        crate::store::string_values(map)
            .iter()
            .filter(|(key, _)| is_content_key(key))
            .filter_map(|(_, value)| CommentContent::parse(value))
            .any(|content| {
                content.parent() == Some(id) && content.stamp().attribution() != *self.actor
            })
    }
}

/// The value of the content of the comment `id` of the first of `maps`, empty for none.
fn old_value([old, _]: &[LoroMap; 2], id: &str) -> String {
    old.get(id)
        .and_then(|value| string_of(value.as_value()))
        .unwrap_or_default()
}

/// Whether the element of the tracked change `value` is `element`.
fn is_element(value: &str, element: &str) -> bool {
    revision_of(value).is_some_and(|(_, xml)| xml == Some(element))
}

/// The value `value` when it is no container.
fn value_of(value: &ValueOrContainer) -> Option<LoroValue> {
    value.as_value().cloned()
}

/// The content of the comment `id` of `map`, none when it holds none; an error for a value of
/// another form.
fn content_at(map: &LoroMap, id: &str) -> Result<Option<CommentContent>, ()> {
    match map.get(id) {
        None => Ok(None),
        Some(ValueOrContainer::Value(LoroValue::String(value))) => {
            CommentContent::parse(&value).map(Some).ok_or(())
        }
        Some(_) => Err(()),
    }
}

/// Whether `content` is a comment, or a reply to a comment of `map`.
fn is_answer(map: &LoroMap, content: &CommentContent) -> bool {
    content.parent().is_none_or(|parent| {
        is_content_key(parent)
            && matches!(content_at(map, parent), Ok(Some(parent)) if parent.parent().is_none())
    })
}

/// Whether the comment `id` of `map` marks a range whose two positions read.
fn is_range(map: &LoroMap, id: &str) -> bool {
    range_at(map, id)
        .is_some_and(|(start, end)| Cursor::decode(&start).is_ok() && Cursor::decode(&end).is_ok())
}

/// Whether the values of the comment `id` of `map` beside its content `content` are those of a
/// thread's comment, or none for a reply and for a comment that is gone.
fn is_state(map: &LoroMap, id: &str, content: Option<&CommentContent>) -> bool {
    let state = map.get(&key_of(id, RESOLVED));
    let bare = state.is_none() && map.get(&key_of(id, RANGE)).is_none();
    match content {
        Some(content) if content.parent().is_none() => {
            is_range(map, id)
                && state.is_none_or(|state| {
                    matches!(state, ValueOrContainer::Value(LoroValue::Bool(_)))
                })
        }
        _ => bare,
    }
}

/// Whether each operation of `after` since the version `from` is one that a commenter's edits
/// make: one of a text or of a map, by a copy's actor, whose tracked changes of characters are
/// signed by `check`'s commenter, and whose container `seen` names, or shows what it showed.
fn writes_own_marks(
    check: &Check<'_>,
    from: &VersionVector,
    seen: &Seen,
) -> Result<bool, CollabError> {
    let mut read = HashSet::new();
    for change in changes_since(check.after, from)? {
        if change.id.peer == BASE_ACTOR {
            return Ok(false);
        }
        for op in &change.ops {
            match &op.content {
                JsonOpContent::Text(JsonTextOp::Mark {
                    style_key,
                    style_value,
                    ..
                }) => {
                    let taken = *style_value == LoroValue::Null;
                    if matches!(style_key.as_str(), INSERTED | DELETED)
                        && !taken
                        && !check.signs(Some(style_value), false)
                    {
                        return Ok(false);
                    }
                }
                JsonOpContent::Text(_) | JsonOpContent::Map(_) => {}
                _ => return Ok(false),
            }
            if !seen.containers.contains(&op.container)
                && read.insert(op.container.clone())
                && !is_same(check, &op.container)
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Whether the container `id`, whose change no event told, is in the document, where it shows
/// what it showed, or holds the same on both sides, such as one of a table that went.
fn is_same(check: &Check<'_>, id: &ContainerID) -> bool {
    if check.after.get_path_to_container(id).is_some() {
        return true;
    }
    match (
        check.before.get_container(id.clone()),
        check.after.get_container(id.clone()),
    ) {
        (Some(Container::Text(old)), Some(Container::Text(new))) => {
            old.to_delta() == new.to_delta()
        }
        // The undo of a split takes away the properties of the paragraph that it made.
        (Some(Container::Map(old)), Some(Container::Map(new))) => {
            old.get_deep_value() == new.get_deep_value()
                || (new.is_empty()
                    && old
                        .get(MARK_INSERTED)
                        .is_some_and(|value| check.owns(MARK_INSERTED, value.as_value())))
        }
        _ => false,
    }
}

/// Whether the update `update` of the document `before` is one that the commenter `actor` may
/// send; none when it needs operations that the document lacks. `copy` holds what `before`
/// holds, and takes the update in its place, and `imported` are the tracked changes and the
/// comments of the first version.
pub(crate) fn is_commenter_update(
    before: &LoroDoc,
    (copy, imported): (&LoroDoc, &HashSet<(String, String)>),
    update: &[u8],
    actor: &Attribution,
) -> Result<Option<bool>, CollabError> {
    let from = copy.oplog_vv();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let sink = Arc::clone(&seen);
    let events = copy.subscribe_root(Arc::new(move |event| {
        let mut seen = sink.lock().unwrap_or_else(PoisonError::into_inner);
        for diff in &event.events {
            seen.containers.insert(diff.target.clone());
            let keys = path_keys(diff);
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            seen.take(&keys, &diff.diff);
        }
    }));
    let status = copy.import(update).map_err(|_| CollabError::Malformed)?;
    drop(events);
    if status.pending.is_some() {
        return Ok(None);
    }
    let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
    let mut check = Check {
        before,
        after: copy,
        actor,
        imported,
        looks: Looks::default(),
    };
    if seen.other
        || (seen.meta && !is_raise(before, copy))
        || !writes_own_marks(&check, &from, &seen)?
    {
        return Ok(Some(false));
    }
    for (place, touched) in &seen.stories {
        if !check.story(place, touched)? {
            return Ok(Some(false));
        }
    }
    let comments: BTreeSet<&str> = seen
        .comments
        .iter()
        .map(|key| comment_of_key(key))
        .collect();
    let named = seen.comments.iter().all(|key| {
        let id = comment_of_key(key);
        is_content_key(key) || *key == key_of(id, RANGE) || *key == key_of(id, RESOLVED)
    });
    Ok(Some(named && comments.iter().all(|id| check.comment(id))))
}
