//! The comments of the shared document: the root map `comments` holds, for each comment and each
//! reply, its content, which never changes, by the comment's ID, and beside it the range that a
//! thread marks and whether the thread is resolved. A range is two shared positions, so that it
//! keeps its text while others edit around it. A comment that goes takes its three values out
//! of the map, and a reply whose comment went counts as gone.
//!
//! The bridge knows the ID (`w:id`) that the edit engine gave each comment. The first version's
//! comments are those of the file, and each copy gives a new comment an ID of its own; the DOCX
//! file of a version gets its IDs from the shared document alone, in one order.

use std::collections::{BTreeMap, BTreeSet};

use f_office::transaction::{
    Affinity, CommentThread, Commit, Edit, EditPosition, EditRange, NodeKey, SourceDocument,
    ThreadComment, named_number,
};
use loro::cursor::{Cursor, Side};
use loro::{LoroDoc, LoroMap, LoroValue, ValueOrContainer};
use serde::{Deserialize, Serialize};

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost};
use crate::stamp::{Attribution, Pen, Stamp};
use crate::store::{COMMENTS, string_of};

/// The separator of a comment's ID and the name of one of its values.
const SEPARATOR: char = '\u{1f}';

/// The name of the value that holds the range that a comment marks.
pub(crate) const RANGE: &str = "range";

/// The name of the value that says whether a comment's thread is resolved.
pub(crate) const RESOLVED: &str = "resolved";

/// The content of a comment or a reply, which never changes: its stamp, its text and, for a
/// reply, the ID of the comment that it answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CommentContent {
    user_id: Option<String>,
    connector_id: Option<String>,
    verified: bool,
    author_name: String,
    date: String,
    text: String,
    parent: Option<String>,
    /// Its paragraph ID (`w14:paraId`), by which every save of the file knows it; none for a
    /// comment of a file that gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paragraph_id: Option<String>,
}

impl CommentContent {
    /// The content of the comment `comment`, a reply to the comment `parent` if any, signed by
    /// `pen`.
    fn of(comment: &ThreadComment, parent: Option<&str>, pen: &mut Pen<'_>) -> Self {
        let stamp = pen.sign_stamp(Stamp {
            author_name: comment.author.clone(),
            date: comment.date.clone().unwrap_or_default(),
            ..Stamp::default()
        });
        Self {
            user_id: stamp.user_id,
            connector_id: stamp.connector_id,
            verified: stamp.verified,
            author_name: stamp.author_name,
            date: stamp.date,
            text: comment.text.clone(),
            parent: parent.map(str::to_owned),
            paragraph_id: comment.paragraph_id.clone(),
        }
    }

    /// Its paragraph ID, if its value gives one.
    pub(crate) fn paragraph_id(&self) -> Option<&str> {
        self.paragraph_id.as_deref()
    }

    /// The content of the value `value`, if it is one.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        serde_json::from_str(value).ok()
    }

    /// Its text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// The ID of the comment that it answers, for a reply.
    pub(crate) fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    /// Its stamp.
    pub(crate) fn stamp(&self) -> Stamp {
        Stamp {
            user_id: self.user_id.clone(),
            connector_id: self.connector_id.clone(),
            verified: self.verified,
            author_name: self.author_name.clone(),
            date: self.date.clone(),
            moved: None,
        }
    }

    /// Whether the engine's comment `comment` has its author, its date and its text.
    fn is(&self, comment: &ThreadComment) -> bool {
        let shown = self.stamp().unsigned();
        shown.author_name == comment.author
            && shown.date == comment.date.as_deref().unwrap_or_default()
            && self.text == comment.text
    }
}

/// The comment that the key `key` of the map of comments belongs to.
pub(crate) fn comment_of_key(key: &str) -> &str {
    key.split_once(SEPARATOR).map_or(key, |(id, _)| id)
}

/// Whether the key `key` of the map of comments holds the content of a comment.
pub(crate) fn is_content_key(key: &str) -> bool {
    !key.contains(SEPARATOR)
}

/// The key of the value `name` of the comment `id`.
pub(crate) fn key_of(id: &str, name: &str) -> String {
    format!("{id}{SEPARATOR}{name}")
}

/// A comment of the shared document.
struct SharedComment {
    content: CommentContent,
    range: Option<(Vec<u8>, Vec<u8>)>,
    resolved: bool,
}

/// The comments of the shared document `doc` by their IDs, without those of another form and
/// the replies whose comment went.
fn shared_comments(doc: &LoroDoc) -> BTreeMap<String, SharedComment> {
    let map = doc.get_map(COMMENTS);
    let mut found = BTreeMap::new();
    map.for_each(|key, value| {
        let ValueOrContainer::Value(LoroValue::String(value)) = value else {
            return;
        };
        if is_content_key(key)
            && let Some(content) = CommentContent::parse(&value)
        {
            let comment = SharedComment {
                content,
                range: range_at(&map, key),
                resolved: resolved_at(&map, key),
            };
            found.insert(key.to_owned(), comment);
        }
    });
    let first: BTreeSet<String> = found
        .iter()
        .filter(|(_, comment)| comment.content.parent.is_none())
        .map(|(id, _)| id.clone())
        .collect();
    found.retain(|_, comment| {
        comment
            .content
            .parent
            .as_ref()
            .is_none_or(|parent| first.contains(parent))
    });
    found
}

/// Whether `id` is a paragraph ID as a file writes one: eight hexadecimal digits of a number from
/// 1 to below 2^31.
pub(crate) fn is_paragraph_id(id: &str) -> bool {
    /// The digits of a paragraph ID.
    const DIGITS: usize = 8;
    id.len() == DIGITS
        && id.bytes().all(|digit| digit.is_ascii_hexdigit())
        && u32::from_str_radix(id, 16)
            .is_ok_and(|number| (1..=i32::MAX.unsigned_abs()).contains(&number))
}

/// The paragraph ID of each comment of `shared`, the same ones in every copy: the one that it says,
/// or one that its ID in the shared document gives where it says none, and where two say one.
fn paragraph_ids(shared: &BTreeMap<String, SharedComment>) -> BTreeMap<String, String> {
    let said = |comment: &SharedComment| {
        let id = comment
            .content
            .paragraph_id()
            .filter(|id| is_paragraph_id(id));
        id.map(str::to_ascii_uppercase)
    };
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for id in shared.values().filter_map(said) {
        *count.entry(id).or_default() += 1;
    }
    let mut taken: BTreeSet<String> = count.keys().cloned().collect();
    let mut found = BTreeMap::new();
    for (id, comment) in shared {
        let own = said(comment).filter(|own| count.get(own) == Some(&1));
        let own = own.unwrap_or_else(|| {
            let mut number = named_number(id);
            let mut free = format!("{number:08X}");
            while !taken.insert(free.clone()) {
                number = number % i32::MAX.unsigned_abs() + 1;
                free = format!("{number:08X}");
            }
            free
        });
        found.insert(id.clone(), own);
    }
    found
}

/// Whether the thread of the comment `id` of `map` is resolved.
fn resolved_at(map: &LoroMap, id: &str) -> bool {
    matches!(
        map.get(&key_of(id, RESOLVED)),
        Some(ValueOrContainer::Value(LoroValue::Bool(true)))
    )
}

/// The shared positions of the range of the comment `id` of `map`: the length of the first in
/// four bytes, then the two.
pub(crate) fn range_at(map: &LoroMap, id: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let ValueOrContainer::Value(LoroValue::Binary(bytes)) = map.get(&key_of(id, RANGE))? else {
        return None;
    };
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
    let (start, end) = rest.split_at_checked(length)?;
    Some((start.to_vec(), end.to_vec()))
}

/// The value of the range from the shared position `start` to `end`.
fn range_value(start: &[u8], end: &[u8]) -> LoroValue {
    let length = u32::try_from(start.len()).unwrap_or(u32::MAX);
    let bytes = [&length.to_le_bytes(), start, end].concat();
    LoroValue::Binary(bytes.into())
}

/// Makes the comment `id` of `map` mark the text from the shared position `start` to `end`.
pub(crate) fn put_range(
    map: &LoroMap,
    id: &str,
    start: &[u8],
    end: &[u8],
) -> Result<(), CollabError> {
    map.insert(&key_of(id, RANGE), range_value(start, end))?;
    Ok(())
}

/// The comments that a copy's bridge knows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Comments {
    /// The engine's ID of each comment and reply of the shared document that the engine holds,
    /// by its ID in the shared document.
    known: BTreeMap<String, String>,
    /// The engine's threads that the shared document does not hold, since its form was the
    /// first when it began: the first version's.
    unshared: Vec<CommentThread>,
}

impl Comments {
    /// Whether it knows no comment.
    pub(crate) fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// The IDs in the shared document of the comments and the replies that it knows.
    pub(crate) fn ids(&self) -> impl Iterator<Item = &String> {
        self.known.keys()
    }

    /// Takes the first version's comments, which `source` holds, as ones that the shared
    /// document does not hold.
    pub(crate) fn leave_out(&mut self, source: &SourceDocument) {
        self.known.clear();
        self.unshared = source.comment_threads();
    }

    /// Whether `source` holds the threads that the shared document does not hold as they were.
    pub(crate) fn keeps_unshared(&self, source: &SourceDocument) -> bool {
        if self.unshared.is_empty() {
            return true;
        }
        let threads = source.comment_threads();
        self.unshared.iter().all(|thread| {
            threads.iter().any(|now| {
                now.comment == thread.comment
                    && now.replies == thread.replies
                    && now.resolved == thread.resolved
            })
        })
    }

    /// Whether the engine's comment `engine` is one that the shared document does not hold.
    fn is_unshared(&self, engine: &str) -> bool {
        self.unshared
            .iter()
            .any(|thread| thread.comment.id == engine)
    }

    /// The comments of `doc` that the comments of `source`, a file that an agent made from the
    /// version that these know, still hold: those with their ID, author, date and text.
    pub(crate) fn kept_in(&self, doc: &LoroDoc, source: &SourceDocument) -> Self {
        let shared = shared_comments(doc);
        let threads = source.comment_threads();
        let held = |engine: &String, content: &CommentContent| {
            threads
                .iter()
                .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies))
                .any(|comment| comment.id == *engine && content.is(comment))
        };
        let known = shared
            .iter()
            .filter_map(|(id, comment)| {
                let engine = self.known.get(id)?;
                held(engine, &comment.content).then(|| (id.clone(), engine.clone()))
            })
            .collect();
        Self {
            known,
            unshared: self.unshared.clone(),
        }
    }

    /// The ID in the shared document of the engine's comment `engine`.
    pub(crate) fn shared_id(&self, engine: &str) -> Option<String> {
        self.known
            .iter()
            .find(|(_, own)| *own == engine)
            .map(|(id, _)| id.clone())
    }
}

/// The places of the start and the end of `range`, whatever side of its character each is on.
fn places(range: EditRange) -> [(NodeKey, usize); 2] {
    [range.start, range.end].map(|at| (at.paragraph, at.offset))
}

/// The IDs of the comments and the replies of `threads` in the engine.
fn engine_ids(threads: &[CommentThread]) -> BTreeSet<String> {
    threads
        .iter()
        .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies))
        .map(|comment| comment.id.clone())
        .collect()
}

impl Bridge {
    /// The shared position of the place `position` of `source`: the character before the place,
    /// on its right, for a place that keeps the text before it, and else the character after
    /// the place, on its left, so that text typed at the place by others goes after or before
    /// it. A place at the end of the text has no character after it: that of the last paragraph
    /// after a table, whose mark the text gets with its first change, stays where it is by the
    /// table before it.
    pub(crate) fn encode_position(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        position: EditPosition,
    ) -> Result<Vec<u8>, CollabError> {
        let (text, index) = self.text_place(doc, source, position)?;
        let is_end = index == text.len_unicode();
        let (index, side) = match index.checked_sub(1) {
            Some(before) if position.affinity == Affinity::Before || is_end => {
                (before, Side::Right)
            }
            _ => (index, Side::Left),
        };
        let cursor = text.get_cursor(index, side).ok_or(CollabError::NotShared)?;
        Ok(cursor.encode())
    }

    /// The place of `source` that the shared position `shared` names now; none when its text is
    /// gone.
    pub(crate) fn resolve_position(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        shared: &[u8],
    ) -> Result<Option<EditPosition>, CollabError> {
        let cursor = Cursor::decode(shared).map_err(|_| CollabError::Malformed)?;
        let Ok(found) = doc.get_cursor_pos(&cursor) else {
            return Ok(None);
        };
        // A cursor without a character is one at the end of the text.
        let (index, affinity) = if cursor.id.is_some() && cursor.side == Side::Right {
            let after = usize::from(found.current.side == Side::Right);
            (found.current.pos + after, Affinity::Before)
        } else {
            (found.current.pos, Affinity::After)
        };
        Ok(self.source_place(doc, source, (&cursor.container, index), affinity))
    }

    /// The attribution of the engine's comment or reply `engine`; none when the shared document
    /// does not hold it.
    pub(crate) fn comment_attribution(&self, doc: &LoroDoc, engine: &str) -> Option<Attribution> {
        let id = self.comments.shared_id(engine)?;
        let content = string_of(doc.get_map(COMMENTS).get(&id)?.as_value())?;
        Some(CommentContent::parse(&content)?.stamp().attribution())
    }

    /// The range of `source` that a comment with the shared positions `range` marks; none when
    /// its text is gone or its positions are none. A range that ends before it starts, since
    /// all of its text went, is a caret at its start.
    fn comment_range(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        range: Option<&(Vec<u8>, Vec<u8>)>,
    ) -> Option<EditRange> {
        let (start, end) = range?;
        let place = |shared: &[u8]| self.resolve_position(doc, source, shared).ok().flatten();
        let (start, end) = (place(start)?, place(end)?);
        let backward = if start.paragraph == end.paragraph {
            end.offset < start.offset
        } else {
            // The text that stands first tells which paragraph does.
            let paragraphs = source.paragraphs();
            let first = paragraphs
                .iter()
                .find(|one| [start.paragraph, end.paragraph].contains(one));
            first == Some(&end.paragraph)
        };
        Some(if backward {
            EditRange::new(start, start)
        } else {
            EditRange::new(start, end)
        })
    }

    /// Makes the comments of the shared document `doc` those of `source`: new ones, signed by
    /// `pen`, the ones that went, the resolved states and the ranges that differ.
    pub(crate) fn write_comments(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let map = doc.get_map(COMMENTS);
        let threads = source.comment_threads();
        let held = engine_ids(&threads);
        let gone: Vec<String> = self
            .comments
            .known
            .iter()
            .filter(|(_, engine)| !held.contains(*engine))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.comments.known.remove(&id);
            for key in [key_of(&id, RANGE), key_of(&id, RESOLVED), id] {
                if map.get(&key).is_some() {
                    map.delete(&key)?;
                }
            }
        }
        for thread in &threads {
            if !self.comments.is_unshared(&thread.comment.id) {
                self.write_thread((doc, &map), source, thread, pen)?;
            }
        }
        Ok(())
    }

    /// Makes the comment of the thread `thread` and its replies those of the map `map`.
    fn write_thread(
        &mut self,
        (doc, map): (&LoroDoc, &LoroMap),
        source: &SourceDocument,
        thread: &CommentThread,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        let id = self.write_comment(map, &thread.comment, None, pen)?;
        for reply in &thread.replies {
            self.write_comment(map, reply, Some(&id), pen)?;
        }
        if resolved_at(map, &id) != thread.resolved {
            map.insert(&key_of(&id, RESOLVED), thread.resolved)?;
        }
        // A thread whose marks went with their text keeps the range that it had.
        let Some(range) = thread.range else {
            return Ok(());
        };
        let marked = self.comment_range(doc, source, range_at(map, &id).as_ref());
        if marked.map(places) != Some(places(range)) {
            let start =
                EditPosition::new(range.start.paragraph, range.start.offset, Affinity::After);
            let end = EditPosition::new(range.end.paragraph, range.end.offset, Affinity::Before);
            let start = self.encode_position(doc, source, start)?;
            let end = self.encode_position(doc, source, end)?;
            put_range(map, &id, &start, &end)?;
        }
        Ok(())
    }

    /// The ID in the map `map` of the engine's comment `comment`, a reply to `parent` if any,
    /// which it writes when it is new.
    fn write_comment(
        &mut self,
        map: &LoroMap,
        comment: &ThreadComment,
        parent: Option<&str>,
        pen: &mut Pen<'_>,
    ) -> Result<String, CollabError> {
        if let Some(id) = self.comments.shared_id(&comment.id) {
            return Ok(id);
        }
        let id = pen.id();
        let content = CommentContent::of(comment, parent, pen);
        let value = serde_json::to_string(&content).map_err(|_| CollabError::Malformed)?;
        map.insert(&id, value)?;
        self.comments.known.insert(id.clone(), comment.id.clone());
        Ok(id)
    }

    /// Makes the engine's comments those of the shared document `doc`: those that went, new
    /// ones in the order of their dates, the resolved states and the ranges that differ. The
    /// name of the copy's own author comes back after the comments of others.
    pub(crate) fn sync_comments(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        let mut shared = shared_comments(doc);
        // A thread whose text is gone, such as with its table, has no place in the engine.
        let gone: BTreeSet<String> = shared
            .iter()
            .filter(|(_, comment)| comment.content.parent.is_none())
            .filter(|(_, comment)| {
                self.comment_range(doc, host.source(), comment.range.as_ref())
                    .is_none()
            })
            .map(|(id, _)| id.clone())
            .collect();
        shared.retain(|id, comment| {
            !gone.contains(id)
                && comment
                    .content
                    .parent
                    .as_ref()
                    .is_none_or(|parent| !gone.contains(parent))
        });
        self.remove_comments(&shared, host, commits)?;
        // The engine takes a comment away with the cells that held it, also one that left them in
        // the same update. What the shared document still holds of these is new to it again.
        let held = engine_ids(&host.source().comment_threads());
        self.comments
            .known
            .retain(|_, engine| held.contains(engine));
        let mut new: Vec<(&String, &SharedComment)> = shared
            .iter()
            .filter(|(id, _)| !self.comments.known.contains_key(*id))
            .collect();
        new.sort_by_key(|(id, comment)| {
            (
                comment.content.parent.is_some(),
                comment.content.date.clone(),
                (*id).clone(),
            )
        });
        let paragraphs = paragraph_ids(&shared);
        self.settle_paragraph_ids((&shared, &paragraphs), host, commits)?;
        if !new.is_empty() {
            let author = host.source().revision_author().map(str::to_owned);
            let added = new.into_iter().try_for_each(|(id, comment)| {
                commits.push(self.add_shared((doc, id), comment, host)?);
                self.name_paragraph((id, paragraphs.get(id)), host, commits)
            });
            host.set_author(author);
            added?;
        }
        self.settle_threads(doc, &shared, host, commits)
    }

    /// Gives the engine's comment of the shared comment `id` the paragraph ID `wanted`, which only
    /// a paragraph of this copy's own may hold already.
    fn name_paragraph(
        &self,
        (id, wanted): (&str, Option<&String>),
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        if let (Some(comment), Some(paragraph_id)) = (self.comments.known.get(id), wanted) {
            let edit = Edit::SetCommentParagraphId {
                comment: comment.clone(),
                paragraph_id: paragraph_id.clone(),
            };
            match host.transact(&[edit]) {
                Ok(commit) => commits.push(commit),
                Err(CollabError::Engine(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Gives each comment that the engine holds the paragraph ID that `paragraphs` gives it, where
    /// the shared comments `shared` say one: another copy's comment may say the same.
    fn settle_paragraph_ids(
        &self,
        (shared, paragraphs): (&BTreeMap<String, SharedComment>, &BTreeMap<String, String>),
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        let threads = host.source().comment_threads();
        let held: BTreeMap<&String, Option<String>> = threads
            .iter()
            .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies))
            .map(|comment| {
                let id = comment.paragraph_id.as_deref();
                (&comment.id, id.map(str::to_ascii_uppercase))
            })
            .collect();
        for (id, engine) in &self.comments.known {
            let says = shared.get(id);
            let says = says.is_some_and(|comment| comment.content.paragraph_id().is_some());
            let wanted = paragraphs.get(id).filter(|_| says);
            if wanted.is_some() && held.get(engine).is_some_and(|held| held.as_ref() != wanted) {
                self.name_paragraph((id, wanted), host, commits)?;
            }
        }
        Ok(())
    }

    /// Removes the engine's comments that `shared` no longer holds.
    fn remove_comments(
        &mut self,
        shared: &BTreeMap<String, SharedComment>,
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        let gone: Vec<(String, String)> = self
            .comments
            .known
            .iter()
            .filter(|(id, _)| !shared.contains_key(*id))
            .map(|(id, engine)| (id.clone(), engine.clone()))
            .collect();
        for (id, engine) in gone {
            // The removal of a comment takes its replies with it.
            if engine_ids(&host.source().comment_threads()).contains(&engine) {
                commits.push(host.transact(&[Edit::DeleteComment { comment: engine }])?);
            }
            self.comments.known.remove(&id);
        }
        Ok(())
    }

    /// Adds the shared comment `comment` of the ID `id` to the engine.
    fn add_shared(
        &mut self,
        (doc, id): (&LoroDoc, &str),
        comment: &SharedComment,
        host: &mut dyn EngineHost,
    ) -> Result<Commit, CollabError> {
        let stamp = comment.content.stamp().unsigned();
        let text = comment.content.text.clone();
        let mark = stamp.mark();
        let edit = match &comment.content.parent {
            Some(parent) => Edit::ReplyToComment {
                comment: self
                    .comments
                    .known
                    .get(parent)
                    .cloned()
                    .ok_or(CollabError::Diverged)?,
                text,
                date: mark.date,
            },
            None => Edit::AddComment {
                range: self
                    .comment_range(doc, host.source(), comment.range.as_ref())
                    .ok_or(CollabError::Diverged)?,
                text,
                date: mark.date,
            },
        };
        // The engine takes no comment without a name.
        let author = if mark.author.trim().is_empty() {
            crate::stamp::UNNAMED.to_owned()
        } else {
            mark.author
        };
        let before = engine_ids(&host.source().comment_threads());
        host.set_author(Some(author));
        let commit = host.transact(&[edit])?;
        let engine = engine_ids(&host.source().comment_threads())
            .into_iter()
            .find(|engine| !before.contains(engine))
            .ok_or(CollabError::Diverged)?;
        self.comments.known.insert(id.to_owned(), engine);
        Ok(commit)
    }

    /// Makes the resolved state and the range of each of the engine's threads those of
    /// `shared`.
    fn settle_threads(
        &self,
        doc: &LoroDoc,
        shared: &BTreeMap<String, SharedComment>,
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        let mut edits = Vec::new();
        for thread in host.source().comment_threads() {
            let engine = thread.comment.id;
            let Some(comment) = self
                .comments
                .shared_id(&engine)
                .and_then(|id| shared.get(&id))
            else {
                continue;
            };
            if comment.resolved != thread.resolved {
                edits.push(Edit::ResolveComment {
                    comment: engine.clone(),
                    resolved: comment.resolved,
                });
            }
            let wanted = self.comment_range(doc, host.source(), comment.range.as_ref());
            let place =
                |range: EditRange| [range.start, range.end].map(|at| (at.paragraph, at.offset));
            if let Some(range) = wanted
                && thread.range.map(place) != Some(place(range))
            {
                edits.push(Edit::MoveComment {
                    comment: engine,
                    range,
                });
            }
        }
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        Ok(())
    }
}
