//! The text that the comments mark, through the undos of this copy. An undo of a deletion puts
//! the text back as new characters, and the shared positions of a comment's range still name the
//! deleted ones, so the comment would mark nothing. This copy therefore keeps, for each of its
//! steps that took marked text away, what each such comment marked before the step
//! ([`MarkedHistory`]), and the undo of the step puts the ranges on the characters that came
//! back. The new range goes into the shared document, so that every copy shows it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use loro::cursor::{Cursor, Side};
use loro::event::Diff;
use loro::{
    ContainerID, Counter, CounterSpan, Frontiers, LoroDoc, LoroMap, TextDelta, UndoManager,
};

use crate::CollabError;
use crate::comments::{put_range, range_at};
use crate::store::COMMENTS;

/// The most steps that a copy keeps: many more than the undo history, whose steps join some.
const STEPS_MOST: usize = 1_000;

/// The text that a comment marks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Marked {
    /// The text container that holds it.
    container: ContainerID,
    /// Its first character's index and the index after its last one.
    from: usize,
    to: usize,
    text: String,
}

/// The texts that the comments of one version mark, by the comments' IDs; a comment that marks
/// none is not among them.
type MarkedTexts = BTreeMap<String, Marked>;

/// A step of this copy that took away text that a comment marks.
#[derive(Debug)]
struct Step {
    /// The counter of the step's first operation.
    start: Counter,
    /// The version before the step.
    before: Frontiers,
    /// What the comments whose text it changed marked in that version.
    marked: MarkedTexts,
}

/// A place in this copy's history: its next operation, the version, and what the comments mark.
pub(crate) struct Place {
    start: Counter,
    before: Frontiers,
    marked: MarkedTexts,
}

/// The steps of this copy that took marked text away.
#[derive(Default)]
pub(crate) struct MarkedHistory {
    steps: VecDeque<Step>,
    /// The operations of the step that the undo manager took back last.
    popped: Arc<Mutex<Option<CounterSpan>>>,
}

impl MarkedHistory {
    /// The history of the undo manager `undo`, which tells it which step an undo takes back.
    pub(crate) fn of(undo: &mut UndoManager) -> Self {
        let history = Self::default();
        let popped = Arc::clone(&history.popped);
        undo.set_on_pop(Some(Box::new(move |_, span, _| {
            *popped.lock().unwrap_or_else(PoisonError::into_inner) = Some(span);
        })));
        history
    }

    /// The place of `doc` before a step, with the comments `ids`.
    pub(crate) fn place<'a>(doc: &LoroDoc, ids: impl Iterator<Item = &'a String>) -> Place {
        Place {
            start: next_counter(doc),
            before: doc.oplog_frontiers(),
            marked: marked_texts(doc, ids),
        }
    }

    /// Keeps the step from `place` to the current version of `doc`, when it took marked text away.
    pub(crate) fn note(&mut self, doc: &LoroDoc, place: Place) {
        let Place {
            start,
            before,
            mut marked,
        } = place;
        let now = marked_texts(doc, marked.keys());
        marked.retain(|id, was| now.get(id).is_none_or(|is| !is.text.contains(&was.text)));
        if marked.is_empty() {
            return;
        }
        if self.steps.len() == STEPS_MOST {
            self.steps.pop_front();
        }
        self.steps.push_back(Step {
            start,
            before,
            marked,
        });
    }

    /// Puts the ranges of the comments back that the step marked which the last undo or redo of
    /// `doc` took back. Returns whether it wrote one.
    pub(crate) fn restore(&mut self, doc: &LoroDoc) -> Result<bool, CollabError> {
        let popped = self
            .popped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(span) = popped else {
            return Ok(false);
        };
        let map = doc.get_map(COMMENTS);
        let mut wrote = false;
        // The first of the writes that one step joins has what the comments marked before it.
        let mut settled = BTreeMap::new();
        let within = |step: &Step| (span.start..span.end).contains(&step.start);
        for step in self.steps.iter().filter(|step| within(step)) {
            let left: Vec<(&String, &Marked)> = step
                .marked
                .iter()
                .filter(|(id, _)| settled.insert((*id).clone(), ()).is_none())
                .collect();
            if left.is_empty() {
                continue;
            }
            let changes = doc.diff(&step.before, &doc.oplog_frontiers())?;
            for (id, was) in left {
                let delta = changes.iter().find_map(|(container, diff)| match diff {
                    Diff::Text(delta) if *container == was.container => Some(delta.as_slice()),
                    _ => None,
                });
                let Some((from, to)) = place_now(was, delta.unwrap_or_default()) else {
                    continue;
                };
                wrote |= put_marked((doc, &map), id, was, (from, to))?;
            }
        }
        self.steps.retain(|step| !within(step));
        Ok(wrote)
    }
}

/// The counter of the next operation of this copy of `doc`.
fn next_counter(doc: &LoroDoc) -> Counter {
    doc.oplog_vv().get(&doc.peer_id()).copied().unwrap_or(0)
}

/// The texts that the comments `ids` of `doc` mark now.
fn marked_texts<'a>(doc: &LoroDoc, ids: impl Iterator<Item = &'a String>) -> MarkedTexts {
    let map = doc.get_map(COMMENTS);
    ids.filter_map(|id| Some((id.clone(), marked_text(doc, &map, id)?)))
        .collect()
}

/// The text that the comment `id` of `map` marks now, if it marks any.
fn marked_text(doc: &LoroDoc, map: &LoroMap, id: &str) -> Option<Marked> {
    let (start, end) = range_at(map, id)?;
    let index = |shared: &[u8]| {
        let cursor = Cursor::decode(shared).ok()?;
        let found = doc.get_cursor_pos(&cursor).ok()?.current;
        let after = cursor.id.is_some() && cursor.side == Side::Right && found.side == Side::Right;
        Some((cursor.container, found.pos + usize::from(after)))
    };
    let ((container, from), (other, to)) = (index(&start)?, index(&end)?);
    if container != other || from >= to {
        return None;
    }
    let text = doc.get_text(container.clone()).slice(from, to).ok()?;
    Some(Marked {
        container,
        from,
        to,
        text,
    })
}

/// The walk through the changes of the container of a marked text.
struct Walk<'a> {
    was: &'a Marked,
    /// The place in the text before the changes and in the text now.
    then: usize,
    now: usize,
    /// The number of characters that went at this place, and those that came.
    gone: usize,
    came: String,
    /// The marked text now, from its first character that is there to its last.
    found: Option<(usize, usize)>,
}

impl Walk<'_> {
    /// Adds `length` characters of the marked text from the place `from` now.
    fn add(&mut self, from: usize, length: usize) {
        let start = self.found.map_or(from, |(start, _)| start);
        self.found = Some((start, from + length));
    }

    /// The marked characters among the next `length` of the text before the changes, as the
    /// places of the first and after the last from here.
    fn marked_in(&self, length: usize) -> Option<(usize, usize)> {
        let from = self.was.from.max(self.then);
        let to = self.was.to.min(self.then.saturating_add(length));
        (from < to).then(|| (from - self.then, to - self.then))
    }

    /// Goes over `length` characters that stayed.
    fn keep(&mut self, length: usize) {
        self.settle();
        if let Some((from, to)) = self.marked_in(length) {
            self.add(self.now + from, to - from);
        }
        self.then = self.then.saturating_add(length);
        self.now = self.now.saturating_add(length);
    }

    /// Goes over the characters that went and came at this place: those of the marked text are
    /// at the same place among the ones that came, or else where their words are.
    fn settle(&mut self) {
        let came = std::mem::take(&mut self.came);
        if let Some((from, to)) = self.marked_in(self.gone) {
            let skipped = self.then + from - self.was.from;
            let lost: String = (self.was.text.chars())
                .skip(skipped)
                .take(to - from)
                .collect();
            let straight = came.chars().skip(from).take(to - from).eq(lost.chars());
            let at = if straight {
                Some(from)
            } else {
                came.split_once(&lost)
                    .map(|(before, _)| before.chars().count())
            };
            if let Some(at) = at {
                self.add(self.now + at, to - from);
            }
        }
        self.then += std::mem::take(&mut self.gone);
        self.now += came.chars().count();
    }
}

/// Where the text of `was` is after the changes `delta` of its container: from its first
/// character that is there to its last. The characters that an undo put back count as those that
/// were deleted there, beside which they stand in the changes. None when no character of it is
/// there.
fn place_now(was: &Marked, delta: &[TextDelta]) -> Option<(usize, usize)> {
    let mut walk = Walk {
        was,
        then: 0,
        now: 0,
        gone: 0,
        came: String::new(),
        found: None,
    };
    for change in delta {
        match change {
            TextDelta::Insert { insert, .. } => walk.came.push_str(insert),
            TextDelta::Delete { delete } => walk.gone += delete,
            TextDelta::Retain { retain, .. } => walk.keep(*retain),
        }
    }
    // The rest of the text has no change.
    walk.keep(usize::MAX);
    walk.found
}

/// Makes the comment `id` of `map` mark the characters from `from` to `to` of the container of
/// `was`, unless it marks them. Returns whether it wrote them.
fn put_marked(
    (doc, map): (&LoroDoc, &LoroMap),
    id: &str,
    was: &Marked,
    (from, to): (usize, usize),
) -> Result<bool, CollabError> {
    let is = marked_text(doc, map, id);
    let there = is.is_some_and(|is| (is.from, is.to) == (from, to));
    // A comment that went with the step's change has no range to put back.
    if there || range_at(map, id).is_none() {
        return Ok(false);
    }
    let text = doc.get_text(was.container.clone());
    let (Some(start), Some(end)) = (
        text.get_cursor(from, Side::Left),
        text.get_cursor(to - 1, Side::Right),
    ) else {
        return Ok(false);
    };
    put_range(map, id, &start.encode(), &end.encode())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(from: usize, text: &str, delta: &[TextDelta]) -> Option<(usize, usize)> {
        let was = Marked {
            container: ContainerID::new_root("body", loro::ContainerType::Text),
            from,
            to: from + text.chars().count(),
            text: text.to_owned(),
        };
        place_now(&was, delta)
    }

    fn keep(retain: usize) -> TextDelta {
        TextDelta::Retain {
            retain,
            attributes: None,
        }
    }

    fn come(text: &str) -> TextDelta {
        TextDelta::Insert {
            insert: text.to_owned(),
            attributes: None,
        }
    }

    const fn go(delete: usize) -> TextDelta {
        TextDelta::Delete { delete }
    }

    #[test]
    fn a_marked_text_is_found_again_after_the_changes_around_and_in_it() {
        // "one two three", with a comment on "two".
        assert_eq!(place(4, "two", &[]), Some((4, 7)));
        assert_eq!(place(4, "two", &[come("ab")]), Some((6, 9)));
        assert_eq!(place(4, "two", &[keep(8), go(5)]), Some((4, 7)));
        // It went and came back alone, in either order, with its neighbors, and with the words of
        // another person.
        assert_eq!(
            place(4, "two", &[keep(4), go(3), come("two")]),
            Some((4, 7))
        );
        assert_eq!(
            place(4, "two", &[keep(4), come("two"), go(3)]),
            Some((4, 7))
        );
        let whole = [go(13), come("one two three")];
        assert_eq!(place(4, "two", &whole), Some((4, 7)));
        let more = [go(13), come("Zwölf: one two three")];
        assert_eq!(place(4, "two", &more), Some((11, 14)));
        // A part of it went and came back.
        let part = [keep(5), go(2), come("wo")];
        assert_eq!(place(4, "two", &part), Some((4, 7)));
        // All of it is still gone, or a part is.
        assert_eq!(place(4, "two", &[keep(4), go(3)]), None);
        assert_eq!(place(4, "two", &[keep(4), go(2)]), Some((4, 5)));
    }
}
