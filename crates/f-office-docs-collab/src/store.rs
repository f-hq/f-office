//! Where the shared document keeps a document in Loro. The body is the root text `body`, and
//! the properties of its paragraphs are maps in the root map `paragraphs`, one for each
//! paragraph's ID. A paragraph is its characters and then its paragraph mark, which carries the
//! paragraph's ID as a mark; a table is one character that carries the table's ID, and its grid
//! is a map in the root map `tables`. The properties of a run are marks of its characters, one
//! for each child of its properties, by the child's qualified name. A table cell's story is a
//! text and a map of paragraphs of the same form in the cell's map, and so is each story besides
//! the body, a header, a footer, a note or the text of a text box, in the root map `stories`.

use std::collections::HashSet;
use std::ops::Range;

use loro::cursor::PosType;
use loro::{
    Container, ExpandType, LoroDoc, LoroMap, LoroText, LoroValue, StyleConfig, StyleConfigMap,
    TextDelta, ValueOrContainer,
};

use crate::CollabError;
use crate::anchors::with_hidden;
use crate::content::{
    BlockContent, FIELD, LINK, Marks, OBJECT, PARAGRAPH_ID, PARAGRAPH_MARK, Paragraph, TABLE_ID,
    TABLE_MARK, stands_for,
};
use crate::diff::{Change, HEAVY, LIGHT, aligned, diff, differing_stretches};
use crate::drawing::{self, changes, is_drawing_key, is_floating, is_object_part};
use crate::stamp::{DELETED, INSERTED, MARK_INSERTED, Pen, shown_value};
use crate::table::CELLS;

/// The root text of the body.
pub(crate) const BODY: &str = "body";

/// The root map of the properties of the body's paragraphs.
pub(crate) const BODY_PARAGRAPHS: &str = "paragraphs";

/// The root map of the tables.
pub(crate) const TABLES: &str = "tables";

/// The root map of the comments.
pub(crate) const COMMENTS: &str = "comments";

/// The root map of the document's own values.
pub(crate) const META: &str = "meta";

/// The root map of the definitions of the styles part and the numbering part that copies wrote.
pub(crate) const DEFINITIONS: &str = "definitions";

/// The root map of the settings of the whole document that copies wrote.
pub(crate) const SETTINGS: &str = "settings";

/// The root map of the stories besides the body, each a map like that of a cell's story, by its
/// key ([`crate::stories`]).
pub(crate) const STORIES: &str = "stories";

/// The root map of the headers and the footers that copies gave to sections.
pub(crate) const MARGINS: &str = "margins";

/// The key of a story's text in the map that holds the story.
pub(crate) const STORY_TEXT: &str = "text";

/// The key of a story's map of paragraphs in the map that holds the story.
pub(crate) const STORY_PARAGRAPHS: &str = "paragraphs";

/// Sets the expansion of the marks of `doc`: the marks of a run's properties grow over the text
/// typed after them, as typing at the end of bold text in Word makes bold text, and the marks
/// of a link, an object, a paragraph's ID, a table's ID and a tracked change never grow.
pub(crate) fn configure(doc: &LoroDoc) {
    let mut styles = StyleConfigMap::new();
    let own = [
        LINK,
        FIELD,
        OBJECT,
        PARAGRAPH_ID,
        TABLE_ID,
        INSERTED,
        DELETED,
    ]
    .map(str::to_owned);
    for key in own.into_iter().chain(drawing::mark_part_keys()) {
        styles.insert(
            key.as_str().into(),
            StyleConfig {
                expand: ExpandType::None,
            },
        );
    }
    doc.config_text_style(styles);
    doc.config_default_text_style(Some(StyleConfig {
        expand: ExpandType::After,
    }));
}

/// A story of the shared document: its text and the map of its paragraphs' properties.
#[derive(Clone, Debug)]
pub(crate) struct Story {
    pub(crate) text: LoroText,
    pub(crate) paragraphs: LoroMap,
}

impl Story {
    /// The body of `doc`.
    pub(crate) fn body(doc: &LoroDoc) -> Self {
        Self {
            text: doc.get_text(BODY),
            paragraphs: doc.get_map(BODY_PARAGRAPHS),
        }
    }

    /// The story that the map `holder` holds, made when it has none.
    pub(crate) fn ensure_in(holder: &LoroMap) -> Result<Self, CollabError> {
        Ok(Self {
            text: holder.ensure_mergeable_text(STORY_TEXT)?,
            paragraphs: holder.ensure_mergeable_map(STORY_PARAGRAPHS)?,
        })
    }

    /// The story that the map `holder` holds, if any.
    pub(crate) fn in_map(holder: &LoroMap) -> Option<Self> {
        Some(Self {
            text: text_at(holder, STORY_TEXT)?,
            paragraphs: map_at(holder, STORY_PARAGRAPHS)?,
        })
    }

    /// The number of characters of its text.
    pub(crate) fn len(&self) -> usize {
        self.text.len_unicode()
    }

    /// Its blocks whose characters are `range` of its text, which starts and ends at blocks.
    pub(crate) fn read(&self, range: Range<usize>) -> Result<Vec<BlockContent>, CollabError> {
        let mut blocks = Vec::new();
        let mut paragraph = Paragraph::default();
        for item in self
            .text
            .slice_delta(range.start, range.end, PosType::Unicode)?
        {
            let TextDelta::Insert { insert, attributes } = item else {
                continue;
            };
            let attributes = attributes.unwrap_or_default();
            let run_marks = run_marks(&attributes);
            for ch in insert.chars() {
                match ch {
                    PARAGRAPH_MARK => {
                        let mut done = std::mem::take(&mut paragraph);
                        // An undo may bring a paragraph mark back without its ID: the paragraph
                        // has its mark, whose ID is empty until a write names it.
                        let id = string_of(attributes.get(PARAGRAPH_ID)).unwrap_or_default();
                        done.properties = self.properties(&id);
                        done.id = Some(id);
                        blocks.push(BlockContent::Paragraph(done));
                    }
                    TABLE_MARK if attributes.contains_key(TABLE_ID) => {
                        if !paragraph.runs.is_empty() {
                            blocks.push(BlockContent::Paragraph(std::mem::take(&mut paragraph)));
                        }
                        blocks.push(BlockContent::Table(string_of(attributes.get(TABLE_ID))));
                    }
                    _ => {
                        let mut marks = run_marks.clone();
                        if marks
                            .get(OBJECT)
                            .is_some_and(|value| !stands_for(ch, value))
                        {
                            marks.remove(OBJECT);
                        }
                        paragraph.push([ch], marks);
                    }
                }
            }
        }
        if !paragraph.runs.is_empty() {
            blocks.push(BlockContent::Paragraph(paragraph));
        }
        Ok(blocks)
    }

    /// All its blocks.
    pub(crate) fn read_all(&self) -> Result<Vec<BlockContent>, CollabError> {
        self.read(0..self.len())
    }

    /// The properties of the paragraph `id` as the edit engine holds them.
    fn properties(&self, id: &str) -> Marks {
        shown_values(&self.stored_properties(id))
    }

    /// The properties of the paragraph `id` as the map holds them.
    pub(crate) fn stored_properties(&self, id: &str) -> Marks {
        map_at(&self.paragraphs, id).map_or_else(Marks::new, |map| string_values(&map))
    }

    /// Makes the blocks of the characters from `start` on, `old` as it reads them, the blocks
    /// `new` of the source: the characters that both share stay, the others are deleted and
    /// inserted, then the marks and the properties of the paragraphs that differ are set, and a
    /// new paragraph mark or table character takes a new ID from `pen`. Gives the blocks as
    /// the story holds them now, with their IDs.
    pub(crate) fn write(
        &self,
        start: usize,
        old: &[BlockContent],
        new: &[BlockContent],
        pen: &mut Pen<'_>,
    ) -> Result<Vec<BlockContent>, CollabError> {
        let new_chars: Vec<char> = new.iter().flat_map(BlockContent::story_chars).collect();
        let mut shift = 0isize;
        let mut fresh = Vec::new();
        for Change {
            old: at,
            delete,
            insert,
        } in block_diff(old, new)
        {
            let place = offset(start + at, shift);
            if delete > 0 {
                self.text.delete(place, delete)?;
            }
            let inserted: String = new_chars
                .get(insert.clone())
                .unwrap_or_default()
                .iter()
                .collect();
            if !inserted.is_empty() {
                self.text.insert(place, &inserted)?;
                fresh.push(insert.clone());
            }
            shift += signed(insert.len()) - signed(delete);
        }
        self.write_marks(start, new, &fresh, pen)?;
        let written = self.read(start..start + new_chars.len())?;
        let mut end = start;
        for (block, source) in written.iter().zip(new) {
            end += source.story_len();
            if let (BlockContent::Paragraph(stored), BlockContent::Paragraph(wanted)) =
                (block, source)
                && let Some(id) = &stored.id
            {
                let held = self.properties(id);
                let wanted = with_hidden(&wanted.properties, (id, &held), &pen.hidden);
                if !same_values(&held, &wanted) {
                    let id = self.own_id(id, end - 1, pen)?;
                    self.write_properties(&id, &wanted, pen)?;
                }
            }
        }
        self.read(start..start + new_chars.len())
    }

    /// Sets the marks of the characters from `start` on, which hold the characters of `new`,
    /// to the marks of `new`, and gives each paragraph mark and table character without an ID a
    /// new one from `pen`. The characters of `new` in the ranges `fresh` came with this write.
    fn write_marks(
        &self,
        start: usize,
        new: &[BlockContent],
        fresh: &[Range<usize>],
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let length: usize = new.iter().map(BlockContent::story_len).sum();
        let stored = self.char_attributes(start..start + length)?;
        let wanted = wanted_marks(new);
        self.write_ids(start, &stored, pen)?;
        for key in written_keys(&stored, &wanted) {
            let target: Vec<Option<Option<String>>> = wanted
                .iter()
                .map(|marks| marks.map(|marks| marks.get(key).cloned()))
                .collect();
            let current: Vec<Option<Option<String>>> = target
                .iter()
                .zip(&stored)
                .enumerate()
                .map(|(index, (target, (ch, attributes)))| {
                    let held = || {
                        let value = attributes.get(key)?;
                        let is_fresh = fresh.iter().any(|range| range.contains(&index));
                        let is_marked = target.as_ref().is_some_and(Option::is_some);
                        if is_marked && is_fresh && pen.is_namesake(key, value) {
                            return None;
                        }
                        if key == OBJECT {
                            if !stands_for(*ch, value) {
                                return None;
                            }
                            let shown = shown_values(attributes).remove(OBJECT)?;
                            let wanted = target.iter().flatten().next();
                            // The markup of a drawing may write the same in another order.
                            let same = wanted.filter(|wanted| drawing::same(&shown, wanted));
                            return Some(same.cloned().unwrap_or(shown));
                        }
                        shown_value(key, value)
                    };
                    target.as_ref().map(|_| held())
                })
                .collect();
            for (from, to) in differing_stretches(&current, &target) {
                let range = start + from..start + to;
                let value = target.get(from).cloned().flatten().flatten();
                let held = stored.get(from..to).unwrap_or_default();
                // A new object may also stand where a part of an old one beside it still reaches.
                let is_held =
                    |(_, held): &(char, Marks)| held.keys().any(|key| is_drawing_key(key));
                if key == OBJECT && held.iter().any(is_held) {
                    for (at, (_, held)) in range.zip(held) {
                        self.write_object(at, held, value.as_deref())?;
                    }
                    continue;
                }
                match value {
                    Some(value) => {
                        let text: String = held.iter().map(|(ch, _)| *ch).collect();
                        self.text.mark(range, key, pen.sign(key, &value, &text))?;
                    }
                    None => self.text.unmark(range, key)?,
                }
            }
        }
        Ok(())
    }

    /// Makes the object of the character `at` of the text, whose marks are `held`, that of the
    /// value `wanted`, or none: of a drawing that stays, only the parts that differ change.
    fn write_object(
        &self,
        at: usize,
        held: &Marks,
        wanted: Option<&str>,
    ) -> Result<(), CollabError> {
        for (key, value) in changes(OBJECT, held, wanted) {
            match value {
                Some(value) => self.text.mark(at..at + 1, &key, value)?,
                None => self.text.unmark(at..at + 1, &key)?,
            }
        }
        Ok(())
    }

    /// Gives each paragraph mark and table character from `start` on, `stored` as the text
    /// holds them, that has no ID a new one from `pen`.
    fn write_ids(
        &self,
        start: usize,
        stored: &[(char, Marks)],
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        for (index, (ch, attributes)) in stored.iter().enumerate() {
            let key = match *ch {
                PARAGRAPH_MARK => PARAGRAPH_ID,
                TABLE_MARK => TABLE_ID,
                _ => continue,
            };
            if !attributes.contains_key(key) {
                let at = start + index;
                self.text.mark(at..at + 1, key, pen.id())?;
            }
        }
        Ok(())
    }

    /// Each character of `range` of the text with its marks that have a value.
    fn char_attributes(&self, range: Range<usize>) -> Result<Vec<(char, Marks)>, CollabError> {
        let mut chars = Vec::with_capacity(range.len());
        for item in self
            .text
            .slice_delta(range.start, range.end, PosType::Unicode)?
        {
            if let TextDelta::Insert { insert, attributes } = item {
                let marks: Marks = attributes
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|(key, value)| match value {
                        LoroValue::String(value) => Some((key, value.to_string())),
                        _ => None,
                    })
                    .collect();
                chars.extend(insert.chars().map(|ch| (ch, marks.clone())));
            }
        }
        Ok(chars)
    }

    /// The ID of the paragraph mark at the character `at`, `id`, or a new one from `pen` that
    /// it gives the mark when another paragraph mark has the same: two copies that undo one
    /// deletion each bring its marks back with their IDs.
    fn own_id(&self, id: &str, at: usize, pen: &mut Pen<'_>) -> Result<String, CollabError> {
        let holders: usize = self
            .text
            .to_delta()
            .into_iter()
            .filter_map(|item| match item {
                TextDelta::Insert {
                    insert,
                    attributes: Some(attributes),
                } if string_of(attributes.get(PARAGRAPH_ID)).as_deref() == Some(id) => {
                    Some(insert.chars().count())
                }
                _ => None,
            })
            .sum();
        if holders < 2 {
            return Ok(id.to_owned());
        }
        let own = pen.id();
        self.text.mark(at..at + 1, PARAGRAPH_ID, own.as_str())?;
        Ok(own)
    }

    /// Makes the properties of the paragraph `id` those of `wanted`.
    fn write_properties(
        &self,
        id: &str,
        wanted: &Marks,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let map = self.paragraphs.ensure_mergeable_map(id)?;
        write_values(&map, wanted, pen)
    }
}

/// The stories of `doc`: its body, its tables' cells and the stories besides the body.
pub(crate) fn stories(doc: &LoroDoc) -> Vec<Story> {
    let mut found = vec![Story::body(doc)];
    doc.get_map(TABLES).for_each(|_, table| {
        if let ValueOrContainer::Container(Container::Map(table)) = table
            && let Some(cells) = map_at(&table, CELLS)
        {
            cells.for_each(|_, cell| {
                if let ValueOrContainer::Container(Container::Map(cell)) = cell {
                    found.extend(Story::in_map(&cell));
                }
            });
        }
    });
    doc.get_map(STORIES).for_each(|_, story| {
        if let ValueOrContainer::Container(Container::Map(story)) = story {
            found.extend(Story::in_map(&story));
        }
    });
    found
}

/// The IDs of the paragraph marks of `text`.
pub(crate) fn paragraph_ids(text: &LoroText) -> HashSet<String> {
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

/// The marks that the characters of `new` are to hold, in their order: the marks of each
/// character of a paragraph's text, and none for each paragraph mark and table character, whose
/// marks are their IDs.
fn wanted_marks(new: &[BlockContent]) -> Vec<Option<&Marks>> {
    let mut wanted = Vec::new();
    for block in new {
        if let BlockContent::Paragraph(paragraph) = block {
            wanted.extend(paragraph.char_marks().into_iter().map(Some));
        }
        wanted.push(None);
    }
    wanted
}

/// The keys of the marks that the characters hold, `stored` as the text holds them, or are to
/// hold, `wanted`, other than the IDs and the parts of drawings, in the order of their first use.
fn written_keys<'a>(stored: &'a [(char, Marks)], wanted: &[Option<&'a Marks>]) -> Vec<&'a str> {
    let mut keys: Vec<&str> = Vec::new();
    for ((_, attributes), marks) in stored.iter().zip(wanted) {
        let held = attributes
            .keys()
            .filter(|key| !matches!(key.as_str(), PARAGRAPH_ID | TABLE_ID));
        for key in held.chain(marks.iter().flat_map(|marks| marks.keys())) {
            if !is_object_part(key) && !keys.contains(&key.as_str()) {
                keys.push(key.as_str());
            }
        }
    }
    keys
}

/// The characters of the block `block` as a story's text holds them: a paragraph without an
/// ID has no paragraph mark.
pub(crate) fn stored_chars(block: &BlockContent) -> Vec<char> {
    match block {
        BlockContent::Paragraph(paragraph) if paragraph.id.is_none() => paragraph.chars().collect(),
        other => other.story_chars(),
    }
}

/// A character of a story with what tells it from an equal one beside it: the tracked change
/// that inserted it, and its other marks.
#[derive(Clone, Debug)]
struct Placed<'a> {
    ch: char,
    inserted: Option<&'a str>,
    marks: Option<&'a Marks>,
}

impl PartialEq for Placed<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.ch == other.ch && self.inserted == other.inserted
    }
}

/// How much the character `old` and the character `new` differ as one character before and
/// after an edit; none when they are not one: an edit makes no text that stands an insertion,
/// or another person's, but an acceptance makes an insertion text that stands.
fn difference(old: &Placed<'_>, new: &Placed<'_>) -> Option<u32> {
    let accepted = match (old.inserted, new.inserted) {
        (Some(_), None) => 2,
        (old, new) if old == new => 0,
        _ => return None,
    };
    (old.ch == new.ch).then(|| accepted + u32::from(old.marks != new.marks))
}

/// What the character `placed` weighs when it comes or goes: text that stands stays while a
/// suggestion changes around it, also when the suggestion has the same letters.
const fn burden(placed: &Placed<'_>) -> u64 {
    if placed.inserted.is_some() {
        LIGHT
    } else {
        HEAVY
    }
}

/// The characters of `block`, with its paragraph mark when `ended`.
fn placed(block: &BlockContent, ended: bool) -> Vec<Placed<'_>> {
    let plain = |ch| Placed {
        ch,
        inserted: None,
        marks: None,
    };
    let BlockContent::Paragraph(paragraph) = block else {
        return vec![plain(TABLE_MARK)];
    };
    let mut found: Vec<Placed<'_>> = paragraph
        .chars()
        .zip(paragraph.char_marks())
        .map(|(ch, marks)| Placed {
            ch,
            inserted: marks.get(INSERTED).map(String::as_str),
            marks: Some(marks),
        })
        .collect();
    if ended {
        found.push(Placed {
            ch: PARAGRAPH_MARK,
            inserted: paragraph.properties.get(MARK_INSERTED).map(String::as_str),
            marks: Some(&paragraph.properties),
        });
    }
    found
}

/// Whether the text holds the paragraph mark of the block `block` as it reads it.
const fn is_ended(block: &BlockContent) -> bool {
    !matches!(block, BlockContent::Paragraph(paragraph) if paragraph.id.is_none())
}

/// The characters of a block, which is the same block before and after an edit when it holds
/// the same text. An empty paragraph is like every other one, so that it tells nothing of the
/// blocks beside it.
struct Whole<'a>(&'a [Placed<'a>]);

impl PartialEq for Whole<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && !matches!(self.0, [one] if one.ch == PARAGRAPH_MARK)
    }
}

/// The blocks of the characters `blocks`, to compare whole.
fn wholes<'a>(blocks: &'a [Vec<Placed<'a>>]) -> Vec<Whole<'a>> {
    blocks.iter().map(|block| Whole(block)).collect()
}

/// The changes that make the characters of the blocks `new` of the characters of the blocks
/// `old`, as the text holds them: blocks with text that both share stay whole, and the characters
/// of the stretches of blocks between them are compared one by one. The places are those of the
/// characters of all the blocks, one after the other.
pub(crate) fn block_diff(old: &[BlockContent], new: &[BlockContent]) -> Vec<Change> {
    let old: Vec<Vec<Placed<'_>>> = old
        .iter()
        .map(|block| placed(block, is_ended(block)))
        .collect();
    let new: Vec<Vec<Placed<'_>>> = new.iter().map(|block| placed(block, true)).collect();
    let starts = |keys: &[Vec<Placed<'_>>]| {
        let mut at = 0;
        let mut starts = Vec::with_capacity(keys.len() + 1);
        for key in keys {
            starts.push(at);
            at += key.len();
        }
        starts.push(at);
        starts
    };
    let (old_starts, new_starts) = (starts(&old), starts(&new));
    let mut changes = Vec::new();
    for stretch in diff(&wholes(&old), &wholes(&new)) {
        let place = |starts: &[usize], index: usize| starts.get(index).copied().unwrap_or(0);
        let old_from = place(&old_starts, stretch.old);
        let new_from = place(&new_starts, stretch.insert.start);
        let left: Vec<Placed<'_>> = old
            .get(stretch.old..stretch.old + stretch.delete)
            .unwrap_or_default()
            .concat();
        let right: Vec<Placed<'_>> = new.get(stretch.insert.clone()).unwrap_or_default().concat();
        changes.extend(char_diff(&left, &right).into_iter().map(|change| Change {
            old: change.old + old_from,
            delete: change.delete,
            insert: change.insert.start + new_from..change.insert.end + new_from,
        }));
    }
    changes
}

/// The changes that make the characters `new` of the characters `old`: none when only their
/// marks differ, and by the characters alone when the two are too long to weigh.
fn char_diff(old: &[Placed<'_>], new: &[Placed<'_>]) -> Vec<Change> {
    let chars = |placed: &[Placed<'_>]| -> Vec<char> { placed.iter().map(|one| one.ch).collect() };
    let (left, right) = (chars(old), chars(new));
    if left == right {
        return Vec::new();
    }
    aligned(old, new, difference, burden).unwrap_or_else(|| diff(&left, &right))
}

/// The place `at` moved by `shift`.
fn offset(at: usize, shift: isize) -> usize {
    at.saturating_add_signed(shift)
}

/// `value` as a signed count.
pub(crate) fn signed(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

/// The values `stored` as the edit engine holds them, each floating drawing with its parts.
pub(crate) fn shown_values(stored: &Marks) -> Marks {
    let mut shown = stored
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), shown_value(key, value)?)))
        .collect();
    drawing::fold(&mut shown);
    shown
}

/// Whether the values `held` are the values `wanted`, a drawing by what its markup says.
fn same_values(held: &Marks, wanted: &Marks) -> bool {
    held.len() == wanted.len()
        && held
            .iter()
            .zip(wanted)
            .all(|((key, held), (name, wanted))| {
                key == name && (held == wanted || (is_floating(key) && drawing::same(held, wanted)))
            })
}

/// Makes the strings of `map` those of `wanted`, each value that changes signed by `pen`. A
/// tracked change of a form that the edit engine does not take stays.
pub(crate) fn write_values(
    map: &LoroMap,
    wanted: &Marks,
    pen: &mut Pen<'_>,
) -> Result<(), CollabError> {
    let held = string_values(map);
    let stored = shown_values(&held);
    let drawings = stored.keys().filter(|key| !wanted.contains_key(*key));
    for key in wanted.keys().chain(drawings).filter(|key| is_floating(key)) {
        for (key, value) in changes(key, &held, wanted.get(key).map(String::as_str)) {
            match value {
                Some(value) => map.insert(&key, value)?,
                None => map.delete(&key)?,
            }
        }
    }
    for (key, value) in wanted.iter().filter(|(key, _)| !is_floating(key)) {
        if stored.get(key) != Some(value) {
            map.insert(key, pen.sign(key, value, ""))?;
        }
    }
    for key in stored.keys().filter(|key| !is_floating(key)) {
        if !wanted.contains_key(key) {
            map.delete(key)?;
        }
    }
    Ok(())
}

/// The marks of a run's characters among the marks `attributes` of a piece of a text, as the
/// edit engine holds them.
fn run_marks<'a>(attributes: impl IntoIterator<Item = (&'a String, &'a LoroValue)>) -> Marks {
    let mut marks = attributes
        .into_iter()
        .filter(|(key, _)| !matches!(key.as_str(), PARAGRAPH_ID | TABLE_ID))
        .filter_map(|(key, value)| match value {
            LoroValue::String(value) => Some((key.clone(), shown_value(key, value)?)),
            _ => None,
        })
        .collect();
    drawing::fold(&mut marks);
    marks
}

/// The string of `value`, if it is one.
pub(crate) fn string_of(value: Option<&LoroValue>) -> Option<String> {
    match value? {
        LoroValue::String(value) => Some(value.to_string()),
        _ => None,
    }
}

/// The values of `map` that are strings, by key.
pub(crate) fn string_values(map: &LoroMap) -> Marks {
    let mut values = Marks::new();
    map.for_each(|key, value| {
        if let ValueOrContainer::Value(LoroValue::String(value)) = value {
            values.insert(key.to_owned(), value.to_string());
        }
    });
    values
}

/// The map at the key `key` of `map`, if any.
pub(crate) fn map_at(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Map(found)) => Some(found),
        _ => None,
    }
}

/// The text at the key `key` of `map`, if any.
pub(crate) fn text_at(map: &LoroMap, key: &str) -> Option<LoroText> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Text(found)) => Some(found),
        _ => None,
    }
}
