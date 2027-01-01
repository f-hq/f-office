//! Moved text (`Edit::FinishMove`), and its two halves in a review. Text that moves while the
//! document tracks its changes stays where it was, moved away (`w:moveFrom`), and stands at its
//! new place moved to there (`w:moveTo`), each half within the marks of a range, whose name the
//! two halves share (ECMA-376 Part 1, 17.13.5). A review that takes a whole half takes the other
//! one too, so that the text ends at one place.

use std::collections::{BTreeMap, BTreeSet};

use f_office_xml::{NodeKey, XmlPart, escaped};

use super::revise::HOLDERS;
use super::revisions::{RevisionStamp, prefix, track_attrs};
use super::tracked::MarkChange;
use super::{Work, joins};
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

/// One half of a move: its tracked changes and the marks of its range, in the order of the text.
#[derive(Debug, Default)]
struct HalfMove {
    changes: Vec<NodeKey>,
    markers: Vec<NodeKey>,
}

/// The two halves of a move.
#[derive(Debug, Default)]
struct Move {
    from: HalfMove,
    to: HalfMove,
}

impl Move {
    const fn half(&mut self, half: Half) -> &mut HalfMove {
        match half {
            Half::From => &mut self.from,
            Half::To => &mut self.to,
        }
    }
}

/// What the edits did to the halves of moves of the part at work since the marks of the ranges
/// were put around them last ([`Work::settle_moves`]).
#[derive(Debug, Default)]
pub(super) struct Unmarked {
    /// The tracked changes that became halves of moves, each with the name of its move.
    pub(super) changes: BTreeMap<NodeKey, String>,
    /// Whether an edit took a half of a move away from its content.
    pub(super) frees: bool,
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

/// The moves of `part` by the names of their ranges; a tracked change of `marked` belongs to the
/// move that it says, whatever range holds it.
fn moves(
    part: &XmlPart,
    root: NodeKey,
    marked: &BTreeMap<NodeKey, String>,
) -> BTreeMap<String, Move> {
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
            let mut limit = |name: String| {
                let one = found.entry(name).or_default();
                one.half(half).markers.push(node);
            };
            if part.is(node, W, start) {
                let name = part.attribute(node, Some(W), "name").unwrap_or_default();
                open.push((half, id(), name.to_owned()));
                limit(name.to_owned());
            } else if part.is(node, W, end) {
                let id = id();
                if let Some(at) = open
                    .iter()
                    .rposition(|(of, own, _)| *of == half && *own == id)
                {
                    limit(open.remove(at).2);
                }
            } else if part.is(node, W, change) {
                let around = open.iter().rev().find(|(of, _, _)| *of == half);
                let name = marked.get(&node).or(around.map(|(_, _, name)| name));
                if let Some(name) = name {
                    let one = found.entry(name.clone()).or_default();
                    one.half(half).changes.push(node);
                }
            }
        }
        stack.extend(in_text_order(part, node).into_iter().rev());
    }
    found
}

/// The name of the move of each tracked change of `part` that is a half of one.
pub(in crate::transaction) fn move_names(part: &XmlPart) -> BTreeMap<NodeKey, String> {
    let Ok(root) = part.root_element() else {
        return BTreeMap::new();
    };
    let mut names = BTreeMap::new();
    for (name, one) in moves(part, root, &BTreeMap::new()) {
        let changes = one.from.changes.into_iter().chain(one.to.changes);
        names.extend(changes.map(|node| (node, name.clone())));
    }
    names
}

/// Whether `node` is a half of a move.
pub(in crate::transaction) fn is_half(part: &XmlPart, node: NodeKey) -> bool {
    [Half::From, Half::To]
        .iter()
        .any(|half| part.is(node, W, half.names()[0]))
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
        self.settle_moves()?;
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

    /// Makes the content of `range` the half `half` of the move `name` by `mark`: its runs and the
    /// marks of the paragraphs that it runs over.
    fn mark_half(
        &mut self,
        half: Half,
        range: EditRange,
        (mark, name): (&RevisionMark, &str),
    ) -> Result<(), Refusal> {
        let [local, _, _] = half.names();
        let paragraphs = self.range_paragraphs(range)?;
        let last = paragraphs.len().saturating_sub(1);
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
                    let change = self.wrap(&stretch, local, mark)?;
                    let change = change.map(|change| (change, name.to_owned()));
                    self.half_moves.changes.extend(change);
                }
            }
            if at < last {
                self.track_mark(paragraph, half.mark())?;
                let change = w_child(&self.part, paragraph, "pPr")
                    .and_then(|properties| w_child(&self.part, properties, "rPr"))
                    .and_then(|properties| w_child(&self.part, properties, local));
                let change = change.map(|change| (change, name.to_owned()));
                self.half_moves.changes.extend(change);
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
        Ok(())
    }

    /// Puts the marks of the ranges of the moves around the tracked changes that the edits made
    /// halves of them ([`Unmarked`]), in the part at work, and takes away the marks around
    /// those that an edit freed of their last one.
    pub(super) fn settle_moves(&mut self) -> Result<(), Refusal> {
        let Unmarked {
            changes: marked,
            frees,
        } = std::mem::take(&mut self.half_moves);
        if marked.is_empty() && !frees {
            return Ok(());
        }
        let named: BTreeSet<&String> = marked.values().collect();
        let found = moves(&self.part, self.part.root_element()?, &marked);
        for (name, one) in found {
            for (half, one) in [(Half::From, one.from), (Half::To, one.to)] {
                let is_left = one.changes.is_empty()
                    && one.markers.iter().any(|marker| {
                        let paragraph = self.paragraph_of(*marker);
                        paragraph.is_some_and(|node| {
                            self.changes
                                .blocks
                                .iter()
                                .any(|change| change.node() == node)
                        })
                    });
                if !named.contains(&name) && !is_left {
                    continue;
                }
                for marker in one.markers {
                    self.record_paragraph_of(marker);
                    self.remove(marker)?;
                }
                if let (Some(first), Some(last)) = (one.changes.first(), one.changes.last()) {
                    self.mark_range(half, (*first, *last), &name)?;
                }
            }
        }
        Ok(())
    }

    /// Puts the marks of the range `name` of the half `half` around its tracked changes from
    /// `first` to `last`. That of a paragraph's mark stands between the paragraph's content and
    /// the next paragraph's.
    fn mark_range(
        &mut self,
        half: Half,
        (first, last): (NodeKey, NodeKey),
        name: &str,
    ) -> Result<(), Refusal> {
        let [_, start, end] = half.names();
        let w = prefix(&self.part, first).map_err(|_| Refusal::NotEditable)?;
        let id = (self.numbers.take_annotation()).ok_or(Refusal::NoFreeNumber)?;
        let stamp = RevisionStamp {
            author: self
                .part
                .attribute(first, Some(W), "author")
                .unwrap_or_default(),
            date: self.part.attribute(first, Some(W), "date"),
        };
        let attributes = track_attrs(&w, id, stamp);
        let markup = format!(
            r#"<{w}:{start} {attributes} {w}:name="{}"/>"#,
            escaped(name)
        );
        let (parent, index) = match self.marked_paragraph(first) {
            Some(paragraph) => (paragraph, self.part.child_count(paragraph)),
            None => self.place_of(self.outermost_change(first), false)?,
        };
        self.part.replace_children(parent, index..index, &markup)?;
        self.record_paragraph_of(parent);
        let (parent, index) = match self.marked_paragraph(last) {
            Some(paragraph) => match next_block(&self.part, paragraph) {
                Some(next) if self.part.is(next, W, "p") => (next, self.properties_count(next)),
                _ => (paragraph, self.part.child_count(paragraph)),
            },
            None => self.place_of(self.outermost_change(last), true)?,
        };
        let markup = format!(r#"<{w}:{end} {w}:id="{id}"/>"#);
        self.part.replace_children(parent, index..index, &markup)?;
        self.record_paragraph_of(parent);
        Ok(())
    }

    /// The paragraph whose mark the tracked change `change` holds, when it stands in the
    /// properties of one.
    fn marked_paragraph(&self, change: NodeKey) -> Option<NodeKey> {
        let properties = self.part.parent(change)?;
        let is_mark = self.part.is(properties, W, "rPr");
        is_mark.then(|| self.paragraph_of(change)).flatten()
    }

    /// The outermost of the tracked changes that stand in each other around `change`.
    fn outermost_change(&self, change: NodeKey) -> NodeKey {
        let mut outer = change;
        while let Some(parent) = self.part.parent(outer).filter(|parent| {
            let mut holders = HOLDERS.iter();
            holders.any(|local| self.part.is(*parent, W, local))
        }) {
            outer = parent;
        }
        outer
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
        let holds_move = found.iter().any(|node| is_half(&self.part, *node));
        let Some(root) = self.part.root_element().ok().filter(|_| holds_move) else {
            return (others, markers);
        };
        for Move { from, to } in moves(&self.part, root, &BTreeMap::new()).into_values() {
            if from.changes.is_empty() || to.changes.is_empty() {
                continue;
            }
            let taken = |half: &HalfMove| half.changes.iter().all(|node| found.contains(node));
            if taken(&from) || taken(&to) {
                let changes: BTreeSet<NodeKey> =
                    from.changes.into_iter().chain(to.changes).collect();
                others.extend(changes.into_iter().filter(|node| !found.contains(node)));
                markers.extend(from.markers.into_iter().chain(to.markers));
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
