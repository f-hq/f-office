//! The tracked moves of the shared document (**Shared move**). Text that moved is, as Word keeps
//! it, at both places: suggested to be deleted where it was and inserted where it stands now. Each
//! of the two tracked changes says the ID of the move in its stamp, so that every copy writes them
//! as the two halves of one move, and a copy that reads only insertions and deletions still reads
//! them. An edit engine knows a move by the name of its ranges (`w:name`), which each copy gives
//! its own: the bridge keeps the names whose IDs they do not tell.

use std::cell::RefCell;
use std::collections::BTreeMap;

use f_office::transaction::{Edit, PropertyElement, RevisionMark};

use crate::bridge::Bridge;
use crate::stamp::{Pen, Stamp, revision_value};
use crate::stories::Reading;

/// The start of the name by which the engine knows a move of another copy: the ID follows it.
const NAME: &str = "move";

/// The start of the ID of a move of the document's first version: its name follows it.
const FIRST: &str = "f:";

/// The halves of a move among the properties of a paragraph's mark, each with the tracked change
/// that it is in the shared document.
const HALVES: [(&str, &str); 2] = [("moveTo", "ins"), ("moveFrom", "del")];

/// Whether `id` is an ID that a copy gives ([`Pen::id`]).
pub(crate) fn is_copy_id(id: &str) -> bool {
    /// More digits than an actor or a count has.
    const MOST: usize = 24;
    id.len() <= MOST
        && id.split_once('.').is_some_and(|(actor, count)| {
            let is_actor = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
            !actor.is_empty()
                && !count.is_empty()
                && actor.bytes().all(is_actor)
                && count.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// The moves that a reading of the engine's paragraphs meets.
pub(crate) struct MoveNames<'r> {
    /// The IDs of the moves by the names that do not tell them.
    known: &'r BTreeMap<String, String>,
    /// The names of moves that the reading met and that have no ID yet.
    pub(crate) unknown: RefCell<Vec<String>>,
}

impl<'r> MoveNames<'r> {
    pub(crate) const fn new(known: &'r BTreeMap<String, String>) -> Self {
        Self {
            known,
            unknown: RefCell::new(Vec::new()),
        }
    }

    /// The ID of the move `name`, if it has one yet.
    fn id_of(&self, name: &str) -> Option<String> {
        if let Some(id) = self.known.get(name) {
            return Some(id.clone());
        }
        let own = name.strip_prefix(NAME).filter(|id| is_copy_id(id));
        if own.is_none() {
            self.unknown.borrow_mut().push(name.to_owned());
        }
        own.map(str::to_owned)
    }

    /// The stamp of the tracked change `mark` of the engine.
    pub(crate) fn stamp(&self, mark: &RevisionMark) -> Stamp {
        Stamp {
            moved: mark.moved.as_deref().and_then(|name| self.id_of(name)),
            ..Stamp::shown(mark)
        }
    }

    /// The name and the value of the property that the half of a move `element`, one of the
    /// properties `all` of a paragraph's mark, is in the shared document; none for another
    /// element.
    pub(crate) fn half(
        &self,
        element: &PropertyElement,
        all: &[PropertyElement],
    ) -> Option<(String, String)> {
        let mark = element
            .revision
            .as_ref()
            .filter(|mark| mark.moved.is_some())?;
        let (prefix, local) = element.name.split_once(':')?;
        let (_, own) = HALVES.iter().find(|(half, _)| *half == local)?;
        let name = format!("{prefix}:{own}");
        // A mark that someone inserted and someone else moved here keeps both.
        if all.iter().any(|other| other.name == name) {
            return None;
        }
        let value = revision_value(&self.stamp(mark), Some(&format!("<{name}/>")));
        Some((name, value))
    }
}

/// The name of the element that the tracked change `name` by `mark` of a paragraph's mark is in the
/// engine: that of a half of a move, or its own.
pub(crate) fn element_of(name: &str, mark: &RevisionMark) -> String {
    let half = mark.moved.as_ref().and_then(|_| {
        let (prefix, local) = name.split_once(':')?;
        let (half, _) = HALVES.iter().find(|(_, own)| *own == local)?;
        Some(format!("{prefix}:{half}"))
    });
    half.unwrap_or_else(|| name.to_owned())
}

impl Bridge {
    /// Gives each of the moves `unknown` of the engine an ID of the copy of `pen`, or the one that
    /// every copy gives a move of the first version.
    pub(crate) fn know_moves(&mut self, unknown: Vec<String>, pen: &mut Pen<'_>) {
        for name in unknown {
            if !self.moves.contains_key(&name) {
                let id = if pen.writes_first() {
                    format!("{FIRST}{name}")
                } else {
                    pen.id()
                };
                self.moves.insert(name, id);
            }
        }
    }

    /// The name by which the engine knows the move `id`.
    fn move_name(&self, id: &str) -> String {
        let mut known = self.moves.iter();
        let name = known.find(|(_, known)| *known == id).map(|(name, _)| name);
        name.cloned()
            .or_else(|| id.strip_prefix(FIRST).map(str::to_owned))
            .unwrap_or_else(|| format!("{NAME}{id}"))
    }

    /// Makes the tracked changes of `edits`, which name their moves by their IDs, name them as the
    /// engine does.
    pub(crate) fn name_moves(&self, edits: &mut [Edit]) {
        for edit in edits {
            let marks = match edit {
                Edit::SetRevisions {
                    inserted, deleted, ..
                }
                | Edit::InsertFloating {
                    inserted, deleted, ..
                } => [inserted.as_mut(), deleted.as_mut()],
                Edit::SetPropertyRevision { mark, .. } => [Some(mark), None],
                _ => continue,
            };
            for mark in marks.into_iter().flatten() {
                mark.moved = mark.moved.as_deref().map(|id| self.move_name(id));
            }
        }
    }
}

/// How `reading` reads the property elements `elements` of a paragraph's mark: each half of a move
/// by its name and its value in the shared document.
pub(crate) fn halves_of(
    elements: &[PropertyElement],
    reading: &Reading<'_>,
) -> Vec<Option<(String, String)>> {
    let half = |element: &PropertyElement| {
        let shared = (!reading.plain).then_some(element)?;
        reading.moves.half(shared, elements)
    };
    elements.iter().map(half).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use f_office::transaction::RevisionMark;

    use super::{MoveNames, element_of, is_copy_id};

    #[test]
    fn a_name_tells_the_id_of_another_copy_s_move_and_no_other() {
        let known = BTreeMap::from([("move7".to_owned(), "b.1".to_owned())]);
        let names = MoveNames::new(&known);
        let id = |name: &str| names.stamp(&RevisionMark::default().of_move(name)).moved;
        assert_eq!(id("move7").as_deref(), Some("b.1"));
        assert_eq!(id("move1a.3").as_deref(), Some("1a.3"));
        assert_eq!(id("move8"), None);
        assert_eq!(*names.unknown.borrow(), ["move8"]);
        for id in ["", "1a", "1a.", ".3", "1A.3", "f:move1", "1a.3\"", "1a.3.4"] {
            assert!(!is_copy_id(id), "{id}");
        }
    }

    #[test]
    fn a_mark_of_a_move_is_its_half_in_the_engine() {
        let plain = RevisionMark::new("Ada", None);
        let moved = plain.clone().of_move("1a.3");
        assert_eq!(element_of("w:ins", &plain), "w:ins");
        assert_eq!(element_of("w:ins", &moved), "w:moveTo");
        assert_eq!(element_of("w:del", &moved), "w:moveFrom");
        assert_eq!(element_of("w:rPrChange", &moved), "w:rPrChange");
    }
}
