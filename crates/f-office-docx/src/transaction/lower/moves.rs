//! Moved text (`Edit::FinishMove`), and its two halves in a review. Text that moves while the
//! document tracks its changes stays where it was, moved away (`w:moveFrom`), and stands at its
//! new place moved to there (`w:moveTo`), each half within the marks of a range, whose name the
//! two halves share (ECMA-376 Part 1, 17.13.5). A review that takes a whole half takes the other
//! one too, so that the text ends at one place.

use std::collections::{BTreeMap, BTreeSet};

use f_office_xml::{NodeKey, XmlPart};

use super::revisions::{RevisionStamp, prefix, track_attrs};
use super::tracked::MarkChange;
use super::{Work, first_key, joins};
use crate::ns::W;
use crate::source_tree::SourceTree;
use crate::transaction::markup::{check_unlocked, index_in_parent, next_block, w_child};
use crate::transaction::stories::story_of;
use crate::transaction::{BlockChange, EditPosition, EditRange, Refusal, RevisionMark};

/// A half of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    /// Where the text was.
    From,
    /// Where it stands now.
    To,
}

impl Half {
    /// Its tracked change, the start and the end of its range.
    const fn names(self) -> [&'static str; 3] {
        match self {
            Self::From => ["moveFrom", "moveFromRangeStart", "moveFromRangeEnd"],
            Self::To => ["moveTo", "moveToRangeStart", "moveToRangeEnd"],
        }
    }

    const fn mark(self) -> MarkChange {
        match self {
            Self::From => MarkChange::MovedAway,
            Self::To => MarkChange::MovedHere,
        }
    }
}

/// The tracked changes and the marks of the ranges of one move, in the order of the part.
#[derive(Debug, Default)]
struct Move {
    from: BTreeSet<NodeKey>,
    to: BTreeSet<NodeKey>,
    markers: Vec<NodeKey>,
}

/// The elements in `node` in the order of the text: the mark of a paragraph, which its
/// properties hold, stands at the paragraph's end.
fn in_text_order(part: &XmlPart, node: NodeKey) -> Vec<NodeKey> {
    let mut children: Vec<NodeKey> = part.element_children(node).collect();
    if part.is(node, W, "p") && children.first().is_some_and(|of| part.is(*of, W, "pPr")) {
        children.rotate_left(1);
    }
    children
}

/// The moves of `part` by the names of their ranges.
fn moves(part: &XmlPart, root: NodeKey) -> BTreeMap<String, Move> {
    let mut found: BTreeMap<String, Move> = BTreeMap::new();
    // The open ranges: the half, the ID that its two marks share, and its name.
    let mut open: Vec<(Half, String, String)> = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        for half in [Half::From, Half::To] {
            let [change, start, end] = half.names();
            let id = || {
                let id = part.attribute(node, Some(W), "id");
                id.unwrap_or_default().to_owned()
            };
            if part.is(node, W, start) {
                let name = part.attribute(node, Some(W), "name").unwrap_or_default();
                open.push((half, id(), name.to_owned()));
                found.entry(name.to_owned()).or_default().markers.push(node);
            } else if part.is(node, W, end) {
                let id = id();
                if let Some(at) = open
                    .iter()
                    .rposition(|(of, own, _)| *of == half && *own == id)
                {
                    let (_, _, name) = open.remove(at);
                    found.entry(name).or_default().markers.push(node);
                }
            } else if part.is(node, W, change)
                && let Some((_, _, name)) = open.iter().rev().find(|(of, _, _)| *of == half)
            {
                let one = found.entry(name.clone()).or_default();
                match half {
                    Half::From => one.from.insert(node),
                    Half::To => one.to.insert(node),
                };
            }
        }
        stack.extend(in_text_order(part, node).into_iter().rev());
    }
    found
}

impl Work<'_> {
    /// Takes the text of `from` away, whose copy the edits before put at `to`, and gives the
    /// range of the copy. While the edits are tracked, the text and its copy become the two
    /// halves of a move. Text that a tracked change holds already, such as the author's own
    /// insertion, and text that goes to another story, is deleted and its copy inserted, and so
    /// is all text without a revision date, which the marks of a move's ranges need. Both
    /// ranges are places of the version before the transaction.
    pub(super) fn finish_move(
        &mut self,
        from: EditRange,
        copied_to: EditRange,
    ) -> Result<EditRange, Refusal> {
        let from = self.positions.map_range(from);
        let to = self.positions.map_range(copied_to);
        let date = self.date.filter(|_| self.tracks()).map(str::to_owned);
        if date.is_none() || !self.is_movable(from, to)? {
            if self.tracks() {
                self.replace_tracked(from, "")?;
            } else {
                self.replace(from, "")?;
            }
            return Ok(self.positions.map_range(copied_to));
        }
        let mark = RevisionMark::new(self.revision_author()?.to_owned(), date);
        let number = (self.numbers.take_annotation()).ok_or(Refusal::NoFreeNumber)?;
        let name = format!("move{number}");
        // The copy first: its marks move no place of the text.
        self.mark_half(Half::To, to, (&mark, &name))?;
        self.mark_half(Half::From, from, (&mark, &name))?;
        Ok(to)
    }

    /// Whether the text of `from` can move to `to` as a tracked move.
    fn is_movable(&self, from: EditRange, to: EditRange) -> Result<bool, Refusal> {
        let story = |at: EditPosition| story_of(&self.part, at.paragraph);
        if story(from.start) != story(to.start) {
            return Ok(false);
        }
        let paragraphs = self.range_paragraphs(from)?;
        let in_one_place = (paragraphs.iter().zip(paragraphs.iter().skip(1)))
            .all(|(before, after)| next_block(&self.part, *before) == Some(*after));
        if !in_one_place {
            return Err(Refusal::UntrackedEdit);
        }
        // A view without the deleted text reads paragraphs that a deletion joins as one, which
        // the deletion's own edit keeps in step.
        if paragraphs.len() > 1 && joins(self.markup_mode) {
            return Ok(false);
        }
        for (at, paragraph) in paragraphs.iter().enumerate() {
            let bytes = self.bytes_in(from, *paragraph)?;
            if !bytes.is_empty() {
                let runs = self.runs_of_range(*paragraph, &bytes)?;
                if runs.iter().any(|run| self.holder(*run).is_some()) {
                    return Ok(false);
                }
            }
            let has_changed_mark = w_child(&self.part, *paragraph, "pPr")
                .and_then(|properties| w_child(&self.part, properties, "rPr"))
                .is_some_and(|mark| {
                    ["ins", "del", "moveFrom", "moveTo"]
                        .iter()
                        .any(|local| w_child(&self.part, mark, local).is_some())
                });
            if at + 1 < paragraphs.len() && has_changed_mark {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The bytes of the text of `paragraph` that `range` holds.
    fn bytes_in(
        &self,
        range: EditRange,
        paragraph: NodeKey,
    ) -> Result<std::ops::Range<usize>, Refusal> {
        let start = if paragraph == range.start.paragraph {
            range.start.offset
        } else {
            0
        };
        let end = if paragraph == range.end.paragraph {
            range.end.offset
        } else {
            self.text_map(paragraph)?.text().len()
        };
        Ok(start..end)
    }

    /// Makes the content of `range` the half `half` of the move `name` by `mark`: its runs, the
    /// marks of the paragraphs that it runs over, and the marks of the range around them.
    fn mark_half(
        &mut self,
        half: Half,
        range: EditRange,
        (mark, name): (&RevisionMark, &str),
    ) -> Result<(), Refusal> {
        let [local, _, _] = half.names();
        let paragraphs = self.range_paragraphs(range)?;
        let last = paragraphs.len().saturating_sub(1);
        let mut holders = Vec::new();
        for (at, &paragraph) in paragraphs.iter().enumerate() {
            check_unlocked(&self.part, paragraph)?;
            let bytes = self.bytes_in(range, paragraph)?;
            let length = self.text_map(paragraph)?.text().len();
            if !bytes.is_empty() {
                for run in self.free_runs(paragraph, &bytes)? {
                    self.name_texts(run, false)?;
                }
                let runs = self.runs_of_range(paragraph, &bytes)?;
                for stretch in self.stretches_of(&runs) {
                    holders.extend(self.wrap(&stretch, local, mark)?);
                }
            }
            if at < last {
                self.track_mark(paragraph, half.mark())?;
            }
            // A view without the deleted text loses what moved away.
            let hidden = length.saturating_sub(self.text_map(paragraph)?.text().len());
            if hidden > 0 {
                let left = bytes.len().saturating_sub(hidden);
                self.text_changed(paragraph, bytes, left);
            } else {
                self.changes
                    .record(BlockChange::Changed { node: paragraph });
            }
        }
        self.mark_ends(half, &paragraphs, &holders, (mark, name))
    }

    /// Puts the marks of the range `name` of the half `half` around its tracked changes
    /// `holders` in `paragraphs`, up to the start of the last paragraph when the range goes
    /// over the mark before it.
    fn mark_ends(
        &mut self,
        half: Half,
        paragraphs: &[NodeKey],
        holders: &[NodeKey],
        (mark, name): (&RevisionMark, &str),
    ) -> Result<(), Refusal> {
        let (Some(&first), Some(&last)) = (paragraphs.first(), paragraphs.last()) else {
            return Ok(());
        };
        let [_, start, end] = half.names();
        let w = prefix(&self.part, first).map_err(|_| Refusal::NotEditable)?;
        let id = (self.numbers.take_annotation()).ok_or(Refusal::NoFreeNumber)?;
        let stamp = RevisionStamp {
            author: &mark.author,
            date: mark.date.as_deref(),
        };
        let within = |work: &Self, node: NodeKey, paragraph: NodeKey| {
            let mut at = Some(node);
            while let Some(of) = at.filter(|of| *of != paragraph) {
                at = work.part.parent(of);
            }
            at.is_some()
        };
        let closing = holders.last().copied();
        let (parent, index) = match closing.filter(|node| within(self, *node, last)) {
            Some(node) => self.place_of(node, true)?,
            None => (last, self.properties_count(last)),
        };
        let markup = format!(r#"<{w}:{end} {w}:id="{id}"/>"#);
        self.part.replace_children(parent, index..index, &markup)?;
        let opening = holders.first().copied();
        let (parent, index) = match opening.filter(|node| within(self, *node, first)) {
            Some(node) => self.place_of(node, false)?,
            None => (first, self.part.child_count(first)),
        };
        let attributes = track_attrs(&w, id, stamp);
        let markup = format!(r#"<{w}:{start} {attributes} {w}:name="{name}"/>"#);
        let keys = self.part.replace_children(parent, index..index, &markup)?;
        first_key(&keys).map(|_| ())
    }

    /// The parent of `node` and the index before it, or after it for `after`.
    fn place_of(&self, node: NodeKey, after: bool) -> Result<(NodeKey, usize), Refusal> {
        let parent = self.part.parent(node).ok_or(Refusal::NotEditable)?;
        let index = index_in_parent(&self.part, node).ok_or(Refusal::NotEditable)?;
        Ok((parent, index + usize::from(after)))
    }

    /// The moves of which the review of `found` takes a whole half: for each, the tracked
    /// changes of its other half and the marks of its ranges.
    pub(super) fn other_halves(&self, found: &BTreeSet<NodeKey>) -> (Vec<NodeKey>, Vec<NodeKey>) {
        let (mut others, mut markers) = (Vec::new(), Vec::new());
        let holds_move = found.iter().any(|node| {
            [Half::From, Half::To]
                .iter()
                .any(|half| self.part.is(*node, W, half.names()[0]))
        });
        let Some(root) = self.part.root_element().ok().filter(|_| holds_move) else {
            return (others, markers);
        };
        for one in moves(&self.part, root).into_values() {
            let taken = |half: &BTreeSet<NodeKey>| !half.is_empty() && half.is_subset(found);
            if one.from.is_empty() || one.to.is_empty() {
                continue;
            }
            if taken(&one.from) || taken(&one.to) {
                others.extend(one.from.union(&one.to).filter(|node| !found.contains(node)));
                markers.extend(one.markers);
            }
        }
        (others, markers)
    }

    /// Reviews the tracked changes `others` with their paragraphs, the last paragraph first, and
    /// takes the marks `markers` of their ranges away, as a review of one half of a move does
    /// with the other. `range` is a place of the text, which moves with the review.
    pub(super) fn review_other_halves(
        &mut self,
        (others, markers): (Vec<NodeKey>, Vec<NodeKey>),
        range: EditRange,
        accept: bool,
    ) -> Result<EditRange, Refusal> {
        let mut paragraphs: Vec<(NodeKey, BTreeSet<NodeKey>)> = Vec::new();
        for node in others {
            let paragraph = self.paragraph_of(node).ok_or(Refusal::NotEditable)?;
            match paragraphs.iter_mut().find(|(known, _)| *known == paragraph) {
                Some((_, found)) => {
                    found.insert(node);
                }
                None => paragraphs.push((paragraph, BTreeSet::from([node]))),
            }
        }
        let mut range = range;
        for (paragraph, mut found) in paragraphs.into_iter().rev() {
            found.retain(|node| self.part.parent(*node).is_some());
            if self.part.parent(paragraph).is_none() || found.is_empty() {
                continue;
            }
            let met = (vec![paragraph], found, vec![paragraph]);
            if let Some(step) = self.review_met(met, accept)? {
                range = step.map_range(range);
            }
        }
        for marker in markers {
            if self.part.parent(marker).is_some() {
                self.remove(marker)?;
            }
        }
        Ok(range)
    }
}
