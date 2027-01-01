//! The edit that says which tracked changes hold a range of a paragraph's content
//! (`Edit::SetRevisions`): a copy of the document that shares its edits with other copies writes
//! the tracked insertions and deletions of another copy with it. The tracked changes that hold
//! the range split at its ends, those within go and leave their runs, and new ones wrap the
//! runs, one for each stretch of runs next to each other in one element.

use f_office_xml::NodeKey;

use super::moves::is_half;
use super::revisions::{RevisionStamp, prefix, track_attrs};
use super::tags::rename_element_tags;
use super::{Work, check_range, first_key, piece_of};
use crate::ns::W;
use crate::source_tree::SourceTree;
use crate::text_source::{Affinity, SourcePosition, TextSourceMap};
use crate::transaction::elements::INSERTED;
use crate::transaction::markup::{check_unlocked, index_in_parent};
use crate::transaction::{BlockChange, EditRange, Refusal, RevisionMark};

/// The tracked changes that hold runs.
pub(super) const HOLDERS: [&str; 4] = ["ins", "del", "moveFrom", "moveTo"];

/// The text elements of a run by their names in shown and in deleted text.
const TEXTS: [(&str, &str); 2] = [("t", "delText"), ("instrText", "delInstrText")];

impl Work<'_> {
    /// Makes the content of `range` content that `inserted` inserted and `deleted` deleted.
    pub(super) fn set_revisions(
        &mut self,
        range: EditRange,
        inserted: Option<&RevisionMark>,
        deleted: Option<&RevisionMark>,
    ) -> Result<(), Refusal> {
        let paragraph = range.start.paragraph;
        if range.end.paragraph != paragraph {
            return Err(Refusal::AcrossContainers);
        }
        let bytes = range.start.offset..range.end.offset;
        check_range(&self.text_map(paragraph)?, &bytes)?;
        check_unlocked(&self.part, paragraph)?;
        if bytes.is_empty() {
            return Ok(());
        }
        let runs = self.free_runs(paragraph, &bytes)?;
        for run in &runs {
            let is_deleted = deleted.is_some_and(|mark| mark.move_name().is_none());
            self.name_texts(*run, is_deleted)?;
        }
        for stretch in self.stretches_of(&runs) {
            self.mark_stretch(&stretch, inserted, deleted)?;
        }
        self.changes
            .record(BlockChange::Changed { node: paragraph });
        Ok(())
    }

    /// The runs of `paragraph` that hold the bytes `bytes` of its text, split at the ends of
    /// the bytes and out of the tracked changes that held them.
    pub(super) fn free_runs(
        &mut self,
        paragraph: NodeKey,
        bytes: &std::ops::Range<usize>,
    ) -> Result<Vec<NodeKey>, Refusal> {
        self.split_runs_at(paragraph, bytes.end, Affinity::Before)?;
        self.split_runs_at(paragraph, bytes.start, Affinity::After)?;
        let runs = self.runs_of_range(paragraph, bytes)?;
        if let (Some(first), Some(last)) = (runs.first(), runs.last()) {
            self.isolate(*first, *last)?;
        }
        for run in &runs {
            check_unlocked(&self.part, *run)?;
            self.free_run(*run)?;
        }
        Ok(runs)
    }

    /// `runs` in stretches of runs that stand next to each other in one element.
    pub(super) fn stretches_of(&self, runs: &[NodeKey]) -> Vec<Vec<NodeKey>> {
        runs.chunk_by(|run, next| self.is_next(*run, *next))
            .map(<[NodeKey]>::to_vec)
            .collect()
    }

    /// Wraps the runs `stretch`, which no tracked change holds, in an insertion by `inserted`
    /// and in a deletion by `deleted`, which stands within the insertion, each a half of a move
    /// when its mark names one.
    pub(super) fn mark_stretch(
        &mut self,
        stretch: &[NodeKey],
        inserted: Option<&RevisionMark>,
        deleted: Option<&RevisionMark>,
    ) -> Result<(), Refusal> {
        let deletion = match deleted {
            Some(mark) => self.wrap_marked(stretch, ["del", "moveFrom"], mark)?,
            None => None,
        };
        if let Some(mark) = inserted {
            match deletion {
                Some(deletion) => self.wrap_marked(&[deletion], INSERTED, mark)?,
                None => self.wrap_marked(stretch, INSERTED, mark)?,
            };
        }
        Ok(())
    }

    /// Wraps `nodes` in the first of the tracked changes `locals` by `mark`, or in the second as a
    /// half of the move that `mark` names.
    fn wrap_marked(
        &mut self,
        nodes: &[NodeKey],
        [alone, half]: [&str; 2],
        mark: &RevisionMark,
    ) -> Result<Option<NodeKey>, Refusal> {
        let Some(name) = mark.move_name() else {
            return self.wrap(nodes, alone, mark);
        };
        let change = self.wrap(nodes, half, mark)?;
        self.half_moves
            .changes
            .extend(change.map(|change| (change, name.to_owned())));
        Ok(change)
    }

    /// Splits the run that holds the byte `offset` of the text of `paragraph` there, when text
    /// of it stands on both sides.
    pub(super) fn split_runs_at(
        &mut self,
        paragraph: NodeKey,
        offset: usize,
        affinity: Affinity,
    ) -> Result<(), Refusal> {
        let map = self.text_map(paragraph)?;
        let (element, index) = match map.position(offset, affinity).ok_or(Refusal::OffText)? {
            SourcePosition::Text { node, .. } => {
                let (index, piece) = piece_of(&map, node)?;
                let element = piece.node;
                let local = offset - piece.start;
                let container = self.part.parent(element).ok_or(Refusal::NotEditable)?;
                (container, self.split_piece(&map, index, local)?)
            }
            SourcePosition::Beside { element, after } => {
                let container = self.part.parent(element).ok_or(Refusal::NotEditable)?;
                let index = index_in_parent(&self.part, element).ok_or(Refusal::NotEditable)?;
                (container, index + usize::from(after))
            }
            SourcePosition::Empty { .. } => return Ok(()),
        };
        if self.part.is(element, W, "r") {
            let parent = self.part.parent(element).ok_or(Refusal::NotEditable)?;
            self.split_up(element, index, parent)?;
        }
        Ok(())
    }

    /// The runs of `paragraph` that hold the bytes `bytes` of its text, in order, with the runs
    /// without text between them, and those beside them that the same tracked change holds, such
    /// as the marks of a deleted field.
    pub(super) fn runs_of_range(
        &self,
        paragraph: NodeKey,
        bytes: &std::ops::Range<usize>,
    ) -> Result<Vec<NodeKey>, Refusal> {
        let map = self.text_map(paragraph)?;
        let runs = self.runs_within(paragraph);
        let spans: Vec<Option<(usize, usize)>> =
            runs.iter().map(|run| self.run_span(&map, *run)).collect();
        let held = |span: &Option<(usize, usize)>| {
            span.is_some_and(|(from, to)| from < bytes.end && bytes.start < to)
        };
        let Some(mut first) = spans.iter().position(held) else {
            return Err(Refusal::NotEditable);
        };
        let mut last = spans.iter().rposition(held).unwrap_or(first);
        let beside = |index: usize, other: usize| {
            let (Some(run), Some(next), Some(None)) =
                (runs.get(index), runs.get(other), spans.get(other))
            else {
                return false;
            };
            let holder = self.holder(*run);
            holder.is_some() && holder == self.holder(*next)
        };
        while first
            .checked_sub(1)
            .is_some_and(|before| beside(first, before))
        {
            first -= 1;
        }
        while beside(last, last + 1) {
            last += 1;
        }
        Ok(runs.get(first..=last).unwrap_or_default().to_vec())
    }

    /// The bytes of the text of `map` that the run `run` holds, none for a run without text.
    fn run_span(&self, map: &TextSourceMap, run: NodeKey) -> Option<(usize, usize)> {
        let walk = map.walk();
        let of_run = |node: NodeKey| self.part.parent(node) == Some(run);
        walk.pieces
            .iter()
            .filter(|piece| of_run(piece.node))
            .map(|piece| (piece.start, piece.end()))
            .chain(
                walk.stops
                    .iter()
                    .filter(|stop| of_run(stop.node))
                    .map(|stop| (stop.at, stop.at + stop.width)),
            )
            .filter(|(from, to)| from < to)
            .reduce(|(from, to), (start, end)| (from.min(start), to.max(end)))
    }

    /// The outermost tracked change that holds `run` within its paragraph.
    pub(super) fn holder(&self, run: NodeKey) -> Option<NodeKey> {
        let mut found = None;
        let mut at = self.part.parent(run);
        while let Some(node) = at.filter(|node| !self.part.is(*node, W, "p")) {
            if HOLDERS.iter().any(|local| self.part.is(node, W, local)) {
                found = Some(node);
            }
            at = self.part.parent(node);
        }
        found
    }

    /// Splits the tracked changes that hold `last` after it and those that hold `first` before
    /// it, so that each lies on one side.
    pub(super) fn isolate(&mut self, first: NodeKey, last: NodeKey) -> Result<(), Refusal> {
        for (run, after) in [(last, true), (first, false)] {
            let Some(host) = self.holder(run).and_then(|holder| self.part.parent(holder)) else {
                continue;
            };
            let container = self.part.parent(run).ok_or(Refusal::NotEditable)?;
            let index = index_in_parent(&self.part, run).ok_or(Refusal::NotEditable)?;
            self.split_up(container, index + usize::from(after), host)?;
        }
        Ok(())
    }

    /// Takes away each tracked change that holds `run`, whose content goes where it stood.
    pub(super) fn free_run(&mut self, run: NodeKey) -> Result<(), Refusal> {
        while let Some(holder) = self.holder(run) {
            self.half_moves.frees |= is_half(&self.part, holder);
            self.half_moves.changes.remove(&holder);
            let parent = self.part.parent(holder).ok_or(Refusal::NotEditable)?;
            let at = index_in_parent(&self.part, holder).ok_or(Refusal::NotEditable)?;
            let content: Vec<NodeKey> = self.part.children(holder).collect();
            for (index, child) in content.into_iter().enumerate() {
                self.part.move_node(child, parent, at + index)?;
            }
            self.remove(holder)?;
        }
        Ok(())
    }

    /// Whether `next` is the first element after `node` among the children of one parent.
    fn is_next(&self, node: NodeKey, next: NodeKey) -> bool {
        self.part.parent(node).is_some_and(|parent| {
            self.part
                .element_children(parent)
                .skip_while(|child| *child != node)
                .nth(1)
                == Some(next)
        })
    }

    /// Names the text elements of `run` as those of deleted text (`deleted`) or of shown text.
    pub(super) fn name_texts(&mut self, run: NodeKey, deleted: bool) -> Result<(), Refusal> {
        for (shown, gone) in TEXTS {
            let (from, to) = if deleted {
                (shown, gone)
            } else {
                (gone, shown)
            };
            let named: Vec<NodeKey> = self
                .part
                .element_children(run)
                .filter(|child| self.part.is(*child, W, from))
                .collect();
            for text in named {
                let index = index_in_parent(&self.part, text).ok_or(Refusal::NotEditable)?;
                let bytes = self.part.node_bytes(text);
                let renamed = rename_element_tags(&bytes, &(0..bytes.len()), from, to);
                self.part
                    .replace_children(run, index..index + 1, &renamed)?;
            }
        }
        Ok(())
    }

    /// Wraps `nodes`, which stand next to each other, in a tracked change `local` by the author
    /// and on the date of `mark`, and gives it.
    pub(super) fn wrap(
        &mut self,
        nodes: &[NodeKey],
        local: &str,
        mark: &RevisionMark,
    ) -> Result<Option<NodeKey>, Refusal> {
        let Some(first) = nodes.first() else {
            return Ok(None);
        };
        let parent = self.part.parent(*first).ok_or(Refusal::NotEditable)?;
        let at = index_in_parent(&self.part, *first).ok_or(Refusal::NotEditable)?;
        let w = prefix(&self.part, *first).map_err(|_| Refusal::NotEditable)?;
        let id = self
            .numbers
            .take_annotation()
            .ok_or(Refusal::NoFreeNumber)?;
        let stamp = RevisionStamp {
            author: &mark.author,
            date: mark.date.as_deref(),
        };
        let markup = format!("<{w}:{local} {}></{w}:{local}>", track_attrs(&w, id, stamp));
        let keys = self.part.replace_children(parent, at..at, &markup)?;
        let holder = first_key(&keys)?;
        for (index, node) in nodes.iter().enumerate() {
            self.part.move_node(*node, holder, index)?;
        }
        Ok(Some(holder))
    }
}
