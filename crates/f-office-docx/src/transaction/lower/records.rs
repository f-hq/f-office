//! The tracked form of the edits of formatting (**tracking policy**): the record of the
//! properties before a change of a run's, a mark's or a paragraph's properties (`w:rPrChange`
//! and `w:pPrChange`), which the rejection of the change puts back.
//!
//! Properties hold one record, so the record keeps the properties before the first change that
//! is still open, under the author of the last one. Properties that show what they showed
//! before that change take the recorded ones back and lose the record. What the revision author
//! inserted needs no record, since the rejection of the insertion takes its formatting along.

use f_office_xml::NodeKey;

use super::format::{PARAGRAPH_OWN, RUN_OWN};
use super::order::{PARAGRAPH, RUN, rank_of};
use super::revisions::{RevisionStamp, prefix, track_attrs};
use super::tracked::refusal;
use super::{Work, first_key};
use crate::ns::W;
use crate::source_tree::{MarkupTree as _, SourceTree as _};
use crate::transaction::Refusal;
use crate::transaction::markup::w_child;

/// The properties that a change of formatting records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Recorded {
    /// The properties of a run (`w:rPr`).
    Run,
    /// The properties of a paragraph's mark (`w:pPr/w:rPr`).
    Mark,
    /// The properties of a paragraph (`w:pPr`).
    Paragraph,
}

impl Recorded {
    /// The local names of the properties and of their record.
    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Run | Self::Mark => ("rPr", "rPrChange"),
            Self::Paragraph => ("pPr", "pPrChange"),
        }
    }

    /// The order of the children of the properties, and those that a record leaves out.
    const fn children(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Self::Run | Self::Mark => (RUN, &RUN_OWN),
            Self::Paragraph => (PARAGRAPH, &PARAGRAPH_OWN),
        }
    }
}

impl Work<'_> {
    /// Changes the properties `properties` of `paragraph` or of its content by `change`, and
    /// records what they were while the edits of the transaction are tracked.
    pub(super) fn recorded(
        &mut self,
        (paragraph, properties): (NodeKey, NodeKey),
        kind: Recorded,
        change: impl FnOnce(&mut Self) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        if !self.tracks() || self.is_own_insertion(paragraph, properties, kind)? {
            return change(self);
        }
        let before = self.properties_markup(properties, kind);
        change(self)?;
        if self.properties_markup(properties, kind) == before {
            return Ok(());
        }
        self.record_change((paragraph, properties), kind, &before)
    }

    /// The markup of the properties `properties` as a record of them holds it: their elements
    /// alone, in the order of the schemas, whatever the file has between them and in which order.
    fn properties_markup(&self, properties: NodeKey, kind: Recorded) -> String {
        let (order, own) = kind.children();
        let mut elements: Vec<NodeKey> = self
            .part
            .element_children(properties)
            .filter(|child| !own.iter().any(|local| self.part.is(*child, W, local)))
            .collect();
        elements.sort_by_key(|child| rank_of(&self.part, *child, order));
        elements
            .into_iter()
            .map(|child| self.part.markup(child).into_owned())
            .collect()
    }

    /// Whether the revision author inserted what the properties `properties` format: the run,
    /// or the mark of `paragraph`.
    fn is_own_insertion(
        &self,
        paragraph: NodeKey,
        properties: NodeKey,
        kind: Recorded,
    ) -> Result<bool, Refusal> {
        let author = self.revision_author()?;
        if kind != Recorded::Run {
            return Ok(self.mark_inserted_by(paragraph, author));
        }
        let mut at = self.part.parent(properties);
        while let Some(node) = at.filter(|node| *node != paragraph) {
            if (self.part.is(node, W, "ins") || self.part.is(node, W, "moveTo"))
                && self.part.attribute(node, Some(W), "author") == Some(author)
            {
                return Ok(true);
            }
            at = self.part.parent(node);
        }
        Ok(false)
    }

    /// Writes the record of the change of `properties`, whose markup was `before` the change:
    /// with the properties of the record that they hold, if they hold one, and none when they
    /// show again what those show.
    fn record_change(
        &mut self,
        (paragraph, properties): (NodeKey, NodeKey),
        kind: Recorded,
        before: &str,
    ) -> Result<(), Refusal> {
        let (local, record) = kind.names();
        let earlier = w_child(&self.part, properties, record);
        let saved = earlier.and_then(|earlier| w_child(&self.part, earlier, local));
        let original = match (earlier, saved) {
            (Some(_), Some(saved)) => self.properties_markup(saved, kind),
            (Some(_), None) => String::new(),
            (None, _) => before.to_owned(),
        };
        if let Some(earlier) = earlier {
            if self.properties_markup(properties, kind) == original {
                return self.remove(earlier);
            }
            let alike = saved.is_some_and(|saved| {
                self.formats.is_some_and(|formats| {
                    formats.show_alike(
                        &self.part,
                        paragraph,
                        (properties, saved),
                        kind == Recorded::Paragraph,
                    )
                })
            });
            if let (true, Some(saved)) = (alike, saved) {
                return self.take_recorded(properties, (earlier, saved), kind);
            }
            self.remove(earlier)?;
        }
        let w = prefix(&self.part, properties).map_err(|fault| refusal(fault.into()))?;
        let id = self
            .numbers
            .take_annotation()
            .ok_or(Refusal::NoFreeNumber)?;
        let stamp = RevisionStamp {
            author: self.revision_author()?,
            date: self.date,
        };
        let markup = format!(
            "<{w}:{record} {}><{w}:{local}>{original}</{w}:{local}></{w}:{record}>",
            track_attrs(&w, id, stamp)
        );
        let end = self.part.child_count(properties);
        let keys = self.part.replace_children(properties, end..end, &markup)?;
        first_key(&keys).map(drop)
    }

    /// Gives the properties `properties` the children of `saved`, which their record `earlier`
    /// holds, in place of those that the record is of, and removes the record.
    fn take_recorded(
        &mut self,
        properties: NodeKey,
        (earlier, saved): (NodeKey, NodeKey),
        kind: Recorded,
    ) -> Result<(), Refusal> {
        let (order, own) = kind.children();
        self.copy_children(Some(saved), properties, order, (own, own))?;
        self.remove(earlier)
    }
}
