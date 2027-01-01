//! What an update claims (**Claim**): whom each tracked change, comment and reply that it writes
//! names as its author. The room takes an update only when each claim is the sender's own, so
//! that no one writes in the name of another.
//!
//! The claims are the values that the update's operations write, whether another operation wins
//! over them or not. An operation also writes a value again that is not the sender's: the undo
//! of a rejection brings text back with its author's stamp, and a cell that moves takes its text
//! along. Such a value is no claim when the document held it before on the same text. On other
//! text it is one, so that no one puts another person's stamp on words of their own.

use std::collections::{BTreeSet, HashMap, HashSet};

use f_office::transaction::{
    ChangeScope, EditPosition, EditRange, SourceDocument, TrackedChange, TrackedChangeKind,
};
use loro::cursor::{PosType, Side};
use loro::{
    Container, ContainerID, ContainerTrait as _, ExportMode, Frontiers, ID, IdSpan, JsonChange,
    JsonMapOp, JsonOp, JsonOpContent, JsonTextOp, LoroDoc, LoroValue, TextDelta, VersionVector,
};

use crate::CollabError;
use crate::bridge::Bridge;
use crate::comments::{CommentContent, is_content_key};
use crate::content::{PARAGRAPH_ID, PARAGRAPH_MARK};
use crate::doc::is_first_actor;
use crate::drawing::{FLOATING_DELETED, FLOATING_INSERTED, FLOATING_KEY};
use crate::stamp::{
    Attribution, DELETED, INSERTED, MARK_DELETED, MARK_INSERTED, MARK_REVISION, MarkedTexts,
    PARAGRAPH_REVISION, RUN_REVISION, holds, is_revision_key, marked_texts, revision_of,
};
use crate::store::{COMMENTS, configure, map_at, string_of, string_values};

/// A value that an operation writes: a tracked change of characters or of a property, or the
/// content of a comment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Written {
    /// The key of the mark or of the map: for a comment, its ID.
    key: String,
    value: String,
    /// The text whose characters it marks; none for a value of a map.
    text: Option<ContainerID>,
    comment: bool,
}

impl Written {
    /// The value that the operation `op` writes, if it is one.
    fn of(op: &JsonOp) -> Option<Self> {
        match &op.content {
            JsonOpContent::Text(JsonTextOp::Mark {
                style_key,
                style_value: LoroValue::String(value),
                ..
            }) if is_revision_key(style_key) => Some(Self {
                key: style_key.clone(),
                value: value.to_string(),
                text: Some(op.container.clone()),
                comment: false,
            }),
            JsonOpContent::Map(JsonMapOp::Insert {
                key,
                value: LoroValue::String(value),
            }) => {
                let comment = matches!(
                    &op.container,
                    ContainerID::Root { name, .. } if name.as_str() == COMMENTS
                );
                let read = if comment {
                    is_content_key(key)
                } else {
                    is_revision_key(key)
                };
                read.then(|| Self {
                    key: key.clone(),
                    value: value.to_string(),
                    text: None,
                    comment,
                })
            }
            _ => None,
        }
    }

    /// Whom it names; no one for a value of another form, which no copy reads.
    fn attribution(&self) -> Attribution {
        let stamp = if self.comment {
            CommentContent::parse(&self.value).map(|content| content.stamp())
        } else {
            revision_of(&self.value).map(|(stamp, _)| stamp)
        };
        stamp.map_or_else(Attribution::unverified, |stamp| stamp.attribution())
    }

    /// Its name among the values that the document held: a comment by its ID too, since a
    /// comment of the same content under another ID is another comment.
    fn name(&self) -> (String, String) {
        (self.key.clone(), self.value.clone())
    }
}

/// The changes of `doc` from the version `from` on, in an order in which each comes after those
/// that it needs.
pub(crate) fn changes_since(
    doc: &LoroDoc,
    from: &VersionVector,
) -> Result<Vec<JsonChange>, CollabError> {
    let mut changes = doc
        .export_json_updates_without_peer_compression(from, &doc.oplog_vv())?
        .changes;
    changes.sort_by_key(|change| (change.lamport, change.id.peer));
    Ok(changes)
}

/// The characters of the text `text` of `doc` that the mark `key` with the value `value`
/// holds, each with its place and its ID.
fn held_chars(
    doc: &LoroDoc,
    text: &ContainerID,
    (key, value): (&str, &str),
) -> Vec<(usize, ID, char)> {
    let mut found = Vec::new();
    let Some(Container::Text(text)) = doc.get_container(text.clone()) else {
        return found;
    };
    let mut at = 0;
    for item in text.to_delta() {
        let TextDelta::Insert { insert, attributes } = item else {
            continue;
        };
        let holds = string_of(attributes.unwrap_or_default().get(key)).as_deref() == Some(value);
        for ch in insert.chars() {
            if holds && let Some(id) = text.get_cursor(at, Side::Middle).and_then(|at| at.id) {
                found.push((at, id, ch));
            }
            at += 1;
        }
    }
    found
}

/// The stretches of the characters `after` that are not among the characters `before`.
fn new_stretches(before: &HashSet<ID>, after: &[(usize, ID, char)]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut open = String::new();
    let mut next = 0;
    for (at, _, ch) in after.iter().filter(|(_, id, _)| !before.contains(id)) {
        if *at != next && !open.is_empty() {
            found.insert(std::mem::take(&mut open));
        }
        open.push(*ch);
        next = at + 1;
    }
    if !open.is_empty() {
        found.insert(open);
    }
    found
}

/// Whether `stretch` is texts of `known`, each whole, one after the other: an undo may bring
/// back several that then stand next to each other.
fn joins(known: &BTreeSet<String>, stretch: &str) -> bool {
    let mut ends = BTreeSet::from([0]);
    while let Some(at) = ends.pop_first() {
        if at == stretch.len() {
            return true;
        }
        let rest = stretch.get(at..).unwrap_or_default();
        ends.extend(
            known
                .iter()
                .filter(|text| !text.is_empty() && rest.starts_with(text.as_str()))
                .map(|text| at + text.len()),
        );
    }
    false
}

/// The stretches of the text `text` of `doc` that each tracked change holds.
fn marked(doc: &LoroDoc, text: &ContainerID) -> MarkedTexts {
    match doc.get_container(text.clone()) {
        Some(Container::Text(text)) => marked_texts(&text),
        _ => MarkedTexts::new(),
    }
}

/// The characters, by their number, of a text that newly carries the stamp of a tracked change
/// that held the texts `known`, and that never carried it: `chars` are those that carry it now
/// and did not before. Each stretch of the others is a part of a known text, or whole known
/// texts.
fn strays(known: &BTreeSet<String>, chars: &[(usize, ID, char)]) -> Vec<usize> {
    let mut found = Vec::new();
    for stretch in chars.chunk_by(|one, next| one.0 + 1 == next.0) {
        let text: String = stretch.iter().map(|(_, _, ch)| ch).collect();
        if holds(known, &text) {
            continue;
        }
        let mut rest = text.as_str();
        let mut index = 0;
        while !rest.is_empty() {
            let whole = known
                .iter()
                .filter(|text| !text.is_empty() && rest.starts_with(text.as_str()))
                .max_by_key(|text| text.len());
            let taken = if let Some(whole) = whole {
                whole.chars().count()
            } else {
                found.extend(stretch.get(index).map(|(at, _, _)| *at));
                1
            };
            index += taken;
            let mut left = rest.chars();
            left.by_ref().take(taken).for_each(drop);
            rest = left.as_str();
        }
    }
    found
}

/// Takes the stamps of tracked changes off the characters of `doc` that the operations since
/// `before`, those of an undo, put them on although no version held them so: the undo brings
/// back a range, and with it text beside the text that the change held. Gives whether it wrote.
/// `past` keeps what it reads of the document's past for the next undo.
pub(crate) fn take_strays(
    doc: &LoroDoc,
    before: &VersionVector,
    past: &mut Option<Past>,
) -> Result<bool, CollabError> {
    let written: HashSet<Written> = changes_since(doc, before)?
        .iter()
        .flat_map(|change| change.ops.iter().filter_map(Written::of))
        .filter(|written| matches!(written.key.as_str(), INSERTED | DELETED))
        .collect();
    if written.is_empty() {
        return Ok(false);
    }
    let earlier = doc.fork_at(&doc.vv_to_frontiers(before))?;
    configure(&earlier);
    let past = past.get_or_insert_with(Past::new);
    past.follow(&earlier)?;
    let mut wrote = false;
    for written in written {
        let Some(id) = &written.text else { continue };
        let Some(Container::Text(text)) = doc.get_container(id.clone()) else {
            continue;
        };
        let name = (written.key.as_str(), written.value.as_str());
        let held: HashSet<ID> = held_chars(&earlier, id, name)
            .into_iter()
            .map(|(_, id, _)| id)
            .collect();
        let mut new = held_chars(doc, id, name);
        new.retain(|(_, id, _)| !held.contains(id));
        let none = BTreeSet::new();
        let known = past.texts.get(&written.name()).unwrap_or(&none);
        for at in strays(known, &new) {
            text.unmark(at..at + 1, name.0)?;
            wrote = true;
        }
    }
    Ok(wrote)
}

/// The document's past, played once more: each text that each tracked change held at any time.
pub(crate) struct Past {
    doc: LoroDoc,
    texts: MarkedTexts,
}

impl Past {
    fn new() -> Self {
        let doc = LoroDoc::new();
        configure(&doc);
        Self {
            doc,
            texts: MarkedTexts::new(),
        }
    }

    /// Plays the operations of `doc` that it did not play yet, and keeps the texts before each
    /// operation that may take some away.
    fn follow(&mut self, doc: &LoroDoc) -> Result<(), CollabError> {
        for change in changes_since(doc, &self.doc.oplog_vv())? {
            let peer = change.id.peer;
            let mut from = change.id.counter;
            let mut touched: HashSet<ContainerID> = HashSet::new();
            for op in &change.ops {
                let JsonOpContent::Text(content) = &op.content else {
                    continue;
                };
                let takes = match content {
                    JsonTextOp::Delete { .. } => true,
                    JsonTextOp::Mark { style_key, .. } => is_revision_key(style_key),
                    _ => false,
                };
                if takes && op.counter > from {
                    self.play(doc, IdSpan::new(peer, from, op.counter), &touched)?;
                    from = op.counter;
                }
                touched.insert(op.container.clone());
            }
            let length = i32::try_from(change.op_len()).map_err(|_| CollabError::Malformed)?;
            let end = change.id.counter + length;
            self.play(doc, IdSpan::new(peer, from, end), &touched)?;
        }
        Ok(())
    }

    /// Takes the operations `span` of `doc`, and keeps what the tracked changes of the texts
    /// `touched` hold then.
    fn play(
        &mut self,
        doc: &LoroDoc,
        span: IdSpan,
        touched: &HashSet<ContainerID>,
    ) -> Result<(), CollabError> {
        let update = doc.export(ExportMode::updates_in_range(vec![span]))?;
        self.doc.import(&update)?;
        for text in touched {
            for (name, stretches) in marked(&self.doc, text) {
                self.texts.entry(name).or_default().extend(stretches);
            }
        }
        Ok(())
    }
}

/// Values that operations write, in their order, and for each the last operation of each actor
/// that writes it.
type Writes = (Vec<Written>, HashMap<Written, HashMap<u64, ID>>);

/// The reader of the claims of a document's updates: a copy of the document, which takes each
/// update in place of the document, and the values that the document held.
pub(crate) struct Claims {
    copy: LoroDoc,
    /// The version of the document that `held` covers.
    known: VersionVector,
    /// Each value that an operation of the document wrote.
    held: HashSet<(String, String)>,
    /// Those of them that the first version came with.
    imported: HashSet<(String, String)>,
    past: Option<Past>,
}

impl Claims {
    /// The reader for the updates of `doc`.
    pub(crate) fn of(doc: &LoroDoc) -> Result<Self, CollabError> {
        let mut claims = Self {
            copy: forked(doc),
            known: VersionVector::new(),
            held: HashSet::new(),
            imported: HashSet::new(),
            past: None,
        };
        claims.learn(doc, true)?;
        Ok(claims)
    }

    /// Learns the values that the operations of `doc` wrote since the version that it knows. Only
    /// the first reading (`whole`) takes values as the first version's: the document held all of
    /// those when it loaded, whatever actor a later operation names.
    fn learn(&mut self, doc: &LoroDoc, whole: bool) -> Result<(), CollabError> {
        for change in changes_since(doc, &self.known)? {
            let written = change.ops.iter().filter_map(Written::of);
            let names: Vec<_> = written.map(|written| written.name()).collect();
            if whole && is_first_actor(change.id.peer) {
                self.imported.extend(names.iter().cloned());
            }
            self.held.extend(names);
        }
        self.known = doc.oplog_vv();
        Ok(())
    }

    /// Makes the copy hold what `doc` holds: the operations that it lacks, or a new copy when
    /// it holds those of an update that the document did not take.
    pub(crate) fn follow(&mut self, doc: &LoroDoc) -> Result<(), CollabError> {
        let held = doc.oplog_vv();
        if held != self.known {
            self.learn(doc, false)?;
        }
        let own = self.copy.oplog_vv();
        if !held.includes_vv(&own) {
            self.copy = forked(doc);
        } else if own != held {
            self.copy.import(&doc.export(ExportMode::updates(&own))?)?;
        }
        Ok(())
    }

    /// The tracked changes and the comments that the first version came with, by key and value.
    pub(crate) const fn imported(&self) -> &HashSet<(String, String)> {
        &self.imported
    }

    /// The copy, which takes an update in place of the document.
    pub(crate) const fn copy(&self) -> &LoroDoc {
        &self.copy
    }

    /// The claims of the update `update` of the document `doc`, which the copy holds; `None`
    /// when the update needs operations that the document lacks.
    pub(crate) fn read(
        &mut self,
        doc: &LoroDoc,
        update: &[u8],
    ) -> Result<Option<Vec<Attribution>>, CollabError> {
        let before = self.copy.oplog_vv();
        let status = self
            .copy
            .import(update)
            .map_err(|_| CollabError::Malformed)?;
        if status.pending.is_some() {
            return Ok(None);
        }
        let (found, mut writers) = self.written_since(&before)?;
        let mut claims = Vec::new();
        for written in found {
            let writers: Vec<ID> = writers
                .remove(&written)
                .map_or_default(|ids| ids.into_values().collect());
            if !self.is_kept(doc, &written, &writers)? {
                claims.push((written.name(), written.attribution()));
            }
        }
        // One tracked change may mark several texts, and is one claim.
        let mut named = HashSet::new();
        claims.retain(|(name, _)| named.insert(name.clone()));
        Ok(Some(claims.into_iter().map(|(_, claim)| claim).collect()))
    }

    /// The values that the operations of the copy since `before` write, in their order, and for
    /// each the last operation of each actor that writes it.
    fn written_since(&self, before: &VersionVector) -> Result<Writes, CollabError> {
        // Each value in the order of the operations, with those that write it.
        let mut found: Vec<Written> = Vec::new();
        let mut writers: HashMap<Written, HashMap<u64, ID>> = HashMap::new();
        for change in changes_since(&self.copy, before)? {
            for op in &change.ops {
                let Some(written) = Written::of(op) else {
                    continue;
                };
                let id = ID::new(change.id.peer, op.counter);
                let known = writers.entry(written.clone()).or_default();
                if known.is_empty() {
                    found.push(written);
                }
                known.insert(change.id.peer, id);
            }
        }
        // What an actor's operations leave is what counts: a later one may take a stamp off
        // again, as that of an undo that brought back too much.
        let after = self.copy.oplog_vv();
        for writers in writers.values_mut() {
            for (peer, id) in writers {
                if let Some(end) = after.get(peer) {
                    id.counter = end - 1;
                }
            }
        }
        Ok((found, writers))
    }

    /// Whether the value `written`, which the operations `writers` of an update write, is one
    /// that the document `doc` held before, and stands on text that it stood on before.
    fn is_kept(
        &mut self,
        doc: &LoroDoc,
        written: &Written,
        writers: &[ID],
    ) -> Result<bool, CollabError> {
        if !self.held.contains(&written.name()) {
            return Ok(false);
        }
        let Some(text) = &written.text else {
            return Ok(true);
        };
        let name = (written.key.as_str(), written.value.as_str());
        if !matches!(name.0, crate::stamp::INSERTED | crate::stamp::DELETED) {
            return Ok(true);
        }
        let before: HashSet<ID> = held_chars(doc, text, name)
            .into_iter()
            .map(|(_, id, _)| id)
            .collect();
        let mut new = new_stretches(&before, &held_chars(&self.copy, text, name));
        if new.is_empty() {
            // The marks show nothing new, since the text held them or others win over them:
            // what counts is the text that the writer put them on.
            for writer in writers {
                let version = self.copy.fork_at(&Frontiers::from(*writer))?;
                new.extend(new_stretches(&before, &held_chars(&version, text, name)));
            }
        }
        if new.is_empty() {
            return Ok(true);
        }
        let past = self.past.get_or_insert_with(Past::new);
        past.follow(doc)?;
        let known = past.texts.get(&written.name());
        Ok(known.is_some_and(|known| {
            new.iter()
                .all(|stretch| holds(known, stretch) || joins(known, stretch))
        }))
    }
}

/// A copy of `doc` that reads its marks as `doc` does.
fn forked(doc: &LoroDoc) -> LoroDoc {
    let copy = doc.fork();
    configure(&copy);
    copy
}

/// The key of the shared document that marks the characters of a tracked change of the kind
/// `kind`; none for a kind whose changes mark no characters.
fn key_of(kind: TrackedChangeKind) -> Option<&'static str> {
    match kind {
        TrackedChangeKind::Insertion | TrackedChangeKind::MoveTo => Some(INSERTED),
        TrackedChangeKind::Deletion | TrackedChangeKind::MoveFrom => Some(DELETED),
        TrackedChangeKind::Formatting => Some(RUN_REVISION),
        _ => None,
    }
}

impl Bridge {
    /// The attribution of the tracked change `change` of `source`, the source with its shown
    /// text; none when the shared document does not hold it, or holds it with the attributions
    /// of several people, so that nobody is named for the text of another.
    pub(crate) fn change_attribution(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        change: &TrackedChange,
    ) -> Option<Attribution> {
        let mut found: Option<Attribution> = None;
        for value in self.change_values(doc, source, change)? {
            let attribution = revision_of(&value)?.0.attribution();
            if found.as_ref().is_some_and(|known| *known != attribution) {
                return None;
            }
            found = Some(attribution);
        }
        found
    }

    /// The values of the shared document that hold the tracked change `change` of `source`: of
    /// its characters and marks, or of the paragraphs whose formatting it changes.
    fn change_values(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        change: &TrackedChange,
    ) -> Option<Vec<String>> {
        if let ChangeScope::Drawing(_) = change.scope() {
            return Some(self.drawing_values(doc, source, change));
        }
        if let Some(key) = key_of(change.kind) {
            return self.character_values(doc, source, (change.shown, key));
        }
        let paragraphs = source.formatted_paragraphs_of(change.shown).ok()?;
        Some(
            paragraphs
                .into_iter()
                .filter_map(|paragraph| {
                    self.stored_property(doc, source, paragraph, PARAGRAPH_REVISION)
                })
                .collect(),
        )
    }

    /// The values of the tracked change `change` of its floating drawings, which the properties
    /// of their paragraph hold.
    fn drawing_values(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        change: &TrackedChange,
    ) -> Vec<String> {
        let name = match change.kind {
            TrackedChangeKind::Insertion | TrackedChangeKind::MoveTo => FLOATING_INSERTED,
            _ => FLOATING_DELETED,
        };
        let drawings = change.drawings.iter();
        drawings
            .filter_map(|drawing| {
                let key = format!("{FLOATING_KEY}{}{name}", self.floating.get(drawing)?);
                self.stored_property(doc, source, source.paragraph_around(*drawing)?, &key)
            })
            .collect()
    }

    /// The values of the mark `key` on the characters of the range `range` of `source`.
    fn character_values(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        (range, key): (EditRange, &str),
    ) -> Option<Vec<String>> {
        let EditRange { start, end, .. } = range;
        let (text, from) = self.text_place(doc, source, start).ok()?;
        let to = self
            .text_place(doc, source, end)
            .ok()
            .filter(|(other, _)| other.id() == text.id())
            .map_or(from, |(_, to)| to)
            .max(from + 1);
        let mut values = Vec::new();
        for item in text.slice_delta(from, to, PosType::Unicode).ok()? {
            let TextDelta::Insert { insert, attributes } = item else {
                continue;
            };
            let attributes = attributes.unwrap_or_default();
            // The properties of a paragraph hold the change of its mark.
            let value = if insert.contains(PARAGRAPH_MARK) {
                string_of(attributes.get(PARAGRAPH_ID))
                    .and_then(|id| self.mark_change(doc, source, start, &id, key))
            } else {
                string_of(attributes.get(key))
            };
            values.extend(value);
        }
        Some(values)
    }

    /// The value of the tracked change `key` of the mark of the paragraph `id`, in the story of
    /// the place `at` of `source`.
    fn mark_change(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        at: EditPosition,
        id: &str,
        key: &str,
    ) -> Option<String> {
        let story = self.story_of(doc, source, at.paragraph)?;
        let key = match key {
            INSERTED => MARK_INSERTED,
            DELETED => MARK_DELETED,
            RUN_REVISION => MARK_REVISION,
            _ => return None,
        };
        string_values(&map_at(&story.paragraphs, id)?).remove(key)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use loro::ID;

    use super::{joins, strays};

    #[test]
    fn a_character_beside_known_texts_is_a_stray() {
        let known = BTreeSet::from(["ab".to_owned(), "cde".to_owned()]);
        let of = |text: &str| {
            let chars: Vec<_> = text
                .chars()
                .enumerate()
                .filter(|(_, ch)| *ch != ' ')
                .map(|(at, ch)| (at, ID::new(1, 0), ch))
                .collect();
            strays(&known, &chars)
        };
        assert_eq!(of("ab cd e"), [0; 0]);
        assert_eq!(of("abcde"), [0; 0]);
        assert_eq!(of("\u{2029}ab"), [0]);
        assert_eq!(of("abxcde y"), [2, 7]);
    }

    #[test]
    fn only_whole_texts_join() {
        let known = BTreeSet::from(["ab".to_owned(), "abc".to_owned(), "de".to_owned()]);
        for (stretch, wanted) in [
            ("abde", true),
            ("abcde", true),
            ("abd", false),
            ("ba", false),
        ] {
            assert_eq!(joins(&known, stretch), wanted, "{stretch}");
        }
    }
}
