//! What a paste does with the text that it put into the document: the look of the text around
//! it (**Merge formatting**), and the marks of its insertion while the edits are tracked.

use f_office_xml::NodeKey;

use super::order::{PARAGRAPH, RUN, rank_of};
use super::{MARK_ONLY, Work, piece_of};
use crate::ns::W;
use crate::text_source::{Affinity, SourcePosition};
use crate::transaction::markup::w_child;
use crate::transaction::{EditPosition, EditRange, Refusal, RevisionMark};

/// The run properties that stress a part of a text, which it keeps when it takes the look of
/// the text around it.
const EMPHASIS: [&str; 5] = ["b", "bCs", "i", "iCs", "u"];

/// The run properties that raise the number of a note, which it keeps in every look.
const NOTE_NUMBER: [&str; 2] = ["rStyle", "vertAlign"];

impl Work<'_> {
    /// Marks the text from `start` to `end`, which a paste put there, inserted by the revision
    /// author, with the marks of the paragraphs between the two places, which the split of the
    /// place and the copies of the fragment's paragraphs made.
    pub(super) fn mark_pasted(
        &mut self,
        start: EditPosition,
        end: EditPosition,
    ) -> Result<(), Refusal> {
        let mark = RevisionMark::new(
            self.revision_author()?.to_owned(),
            self.date.map(str::to_owned),
        );
        for paragraph in self.range_paragraphs(EditRange::new(start, end))? {
            let from = if paragraph == start.paragraph {
                start.offset
            } else {
                0
            };
            let last = paragraph == end.paragraph;
            let to = if last {
                end.offset
            } else {
                self.text_map(paragraph)?.text().len()
            };
            let range = EditRange::new(
                EditPosition::new(paragraph, from, Affinity::After),
                EditPosition::new(paragraph, to, Affinity::Before),
            );
            self.set_revisions(range, Some(&mark), None)?;
            if !last {
                self.mark_inserted(paragraph)?;
            }
        }
        Ok(())
    }

    /// Gives the paragraphs `pasted` the look of the place `at` (**Merge formatting**): each
    /// takes the properties of the paragraph of the place, and keeps its own list when that
    /// paragraph is in none; its runs take the properties of the text at the place, and keep
    /// the bold, the italic and the underline that a part of the pasted text has.
    pub(super) fn merge_look(
        &mut self,
        at: EditPosition,
        pasted: &[NodeKey],
    ) -> Result<(), Refusal> {
        let paragraph = w_child(&self.part, at.paragraph, "pPr");
        for own in pasted {
            self.merge_paragraph(*own, paragraph)?;
        }
        let place = self.place_properties(at)?;
        let runs: Vec<NodeKey> = pasted
            .iter()
            .flat_map(|own| self.runs_within(*own))
            .collect();
        let kept: Vec<&str> = EMPHASIS
            .into_iter()
            .filter(|local| {
                let with = runs
                    .iter()
                    .filter(|run| self.emphasis(**run, local).is_some());
                (1..runs.len()).contains(&with.count())
            })
            .collect();
        for run in runs {
            let refers = self.part.children(run).any(|child| {
                ["footnoteReference", "endnoteReference"]
                    .iter()
                    .any(|local| self.part.is(child, W, local))
            });
            let kept = if refers { &NOTE_NUMBER[..] } else { &kept };
            self.merge_run(run, place, kept)?;
        }
        Ok(())
    }

    /// Gives the paragraph `own` the properties `look`, or none, with its own list when `look`
    /// names none.
    fn merge_paragraph(&mut self, own: NodeKey, look: Option<NodeKey>) -> Result<(), Refusal> {
        let old = w_child(&self.part, own, "pPr");
        let in_list = look.is_some_and(|look| w_child(&self.part, look, "numPr").is_some());
        let list = old
            .filter(|_| !in_list)
            .and_then(|old| w_child(&self.part, old, "numPr"));
        let new = match look {
            Some(look) => {
                let new = self.part.copy_node(look, true, own, 0)?;
                self.remove_children(new, &["rPr", "sectPr", "pPrChange"])?;
                Some(new)
            }
            None => None,
        };
        if let Some(list) = list {
            // Without a look the list alone stays of the paragraph's own properties.
            if let Some(new) = new {
                self.move_in_order(list, new, PARAGRAPH)?;
            } else if let Some(old) = old {
                let others: Vec<NodeKey> = self
                    .part
                    .children(old)
                    .filter(|child| *child != list)
                    .collect();
                for other in others {
                    self.remove(other)?;
                }
                return Ok(());
            }
        }
        old.map_or(Ok(()), |old| self.remove(old))
    }

    /// Gives the run `run` the properties `look`, or none, with the properties `kept` that it
    /// has itself.
    fn merge_run(
        &mut self,
        run: NodeKey,
        look: Option<NodeKey>,
        kept: &[&str],
    ) -> Result<(), Refusal> {
        let old = w_child(&self.part, run, "rPr");
        let emphasis: Vec<NodeKey> = kept
            .iter()
            .filter_map(|local| self.emphasis(run, local))
            .collect();
        let Some(look) = look else {
            let others: Vec<NodeKey> = old.map_or_else(Vec::new, |old| {
                let children = self.part.children(old);
                children.filter(|child| !emphasis.contains(child)).collect()
            });
            for other in others {
                self.remove(other)?;
            }
            return old.map_or(Ok(()), |old| self.remove_if_empty(old));
        };
        let new = self.part.copy_node(look, true, run, 0)?;
        self.remove_children(new, &MARK_ONLY)?;
        for node in emphasis {
            let rank = rank_of(&self.part, node, RUN);
            let same = self
                .part
                .children(new)
                .find(|child| rank_of(&self.part, *child, RUN) == rank);
            if let Some(same) = same {
                self.remove(same)?;
            }
            self.move_in_order(node, new, RUN)?;
        }
        self.remove_if_empty(new)?;
        old.map_or(Ok(()), |old| self.remove(old))
    }

    /// Moves the element `node` among the children of `parent`, to its place in `order`.
    fn move_in_order(
        &mut self,
        node: NodeKey,
        parent: NodeKey,
        order: &[&str],
    ) -> Result<(), Refusal> {
        let rank = rank_of(&self.part, node, order);
        let index = self
            .part
            .children(parent)
            .position(|child| rank_of(&self.part, child, order) > rank)
            .unwrap_or_else(|| self.part.child_count(parent));
        self.part.move_node(node, parent, index)?;
        Ok(())
    }

    /// The emphasis `local` that the run `run` has of its own: the element, unless its value
    /// turns it off.
    fn emphasis(&self, run: NodeKey, local: &str) -> Option<NodeKey> {
        let own = w_child(&self.part, run, "rPr")?;
        w_child(&self.part, own, local).filter(|own| {
            !matches!(
                self.part.attribute(*own, Some(W), "val"),
                Some("0" | "false" | "off" | "none")
            )
        })
    }

    /// The properties of the run before the place `at`, or of the run after it at the start of
    /// a paragraph, or of the mark of an empty paragraph; none when it has none.
    fn place_properties(&self, at: EditPosition) -> Result<Option<NodeKey>, Refusal> {
        let map = self.text_map(at.paragraph)?;
        let affinity = if at.offset == 0 {
            Affinity::After
        } else {
            Affinity::Before
        };
        let node = match map.position(at.offset, affinity).ok_or(Refusal::OffText)? {
            SourcePosition::Text { node, .. } => piece_of(&map, node)?.1.node,
            SourcePosition::Beside { element, .. } => element,
            SourcePosition::Empty { .. } => {
                return Ok(w_child(&self.part, at.paragraph, "pPr")
                    .and_then(|properties| w_child(&self.part, properties, "rPr")));
            }
        };
        let run = if self.part.is(node, W, "r") {
            Some(node)
        } else {
            self.run_of(node)
        };
        Ok(run.and_then(|run| w_child(&self.part, run, "rPr")))
    }
}
