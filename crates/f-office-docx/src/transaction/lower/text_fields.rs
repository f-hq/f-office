//! The edit that makes a stretch of the text of a paragraph the result of a field, or plain text
//! again, with which a copy of a document takes a field that another copy made.

use f_office_xml::{NodeKey, escaped};

use super::super::markup::{check_unlocked, index_in_parent, w_name};
use super::super::text_fields::fields_of;
use super::super::{BlockChange, EditRange, Refusal};
use super::order::w_prefix;
use super::{Work, check_range};
use crate::ns::W;
use crate::text_source::Affinity;

impl Work<'_> {
    /// Makes the text of `range` the result of a field of the instruction `instruction`, or takes
    /// the fields away that edits made and whose results `range` meets.
    pub(super) fn set_field(
        &mut self,
        range: EditRange,
        instruction: Option<&str>,
    ) -> Result<(), Refusal> {
        let paragraph = range.start.paragraph;
        if range.end.paragraph != paragraph {
            return Err(Refusal::AcrossContainers);
        }
        let bytes = range.start.offset..range.end.offset;
        check_range(&self.text_map(paragraph)?, &bytes)?;
        check_unlocked(&self.part, paragraph)?;
        if bytes.is_empty() {
            return if instruction.is_some() {
                Err(Refusal::InvalidValue)
            } else {
                Ok(())
            };
        }
        self.split_runs_at(paragraph, bytes.end, Affinity::Before)?;
        self.split_runs_at(paragraph, bytes.start, Affinity::After)?;
        let map = self.text_map(paragraph)?;
        let runs = self.runs_in(&map, &bytes);
        let touched = |field: &[NodeKey]| field.iter().any(|run| runs.contains(run));
        let fields = fields_of(&self.part, paragraph);
        match instruction {
            None => {
                let gone = (fields.into_iter())
                    .filter(|held| held.field.added && touched(&held.runs))
                    .flat_map(|held| held.marks);
                for mark in gone.collect::<Vec<_>>() {
                    let run = self.part.parent(mark).ok_or(Refusal::NotEditable)?;
                    self.remove(mark)?;
                    self.remove_emptied(vec![run])?;
                }
            }
            Some(instruction) => {
                let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
                    return Err(Refusal::NotEditable);
                };
                if instruction.trim().is_empty() || fields.iter().any(|held| touched(&held.runs)) {
                    return Err(Refusal::InvalidValue);
                }
                self.begin_field(*first, instruction)?;
                self.end_field(*last)?;
            }
        }
        self.changes
            .record(BlockChange::Changed { node: paragraph });
        Ok(())
    }

    /// Puts the start of a field of the instruction `instruction` before the run `run`, in the
    /// tracked changes that hold it.
    fn begin_field(&mut self, run: NodeKey, instruction: &str) -> Result<(), Refusal> {
        let parent = self.part.parent(run).ok_or(Refusal::NotEditable)?;
        let at = index_in_parent(&self.part, run).ok_or(Refusal::NotEditable)?;
        let w = w_prefix(&w_name(&self.part, parent, "r")?)?;
        let markup = format!(
            concat!(
                r#"<{w}r><{w}fldChar {w}fldCharType="begin"/></{w}r>"#,
                r#"<{w}r><{w}instrText xml:space="preserve">{text}</{w}instrText></{w}r>"#,
                r#"<{w}r><{w}fldChar {w}fldCharType="separate"/></{w}r>"#
            ),
            w = w,
            text = escaped(instruction),
        );
        let keys = self.part.replace_children(parent, at..at, &markup)?;
        let deleted = self.is_in_deletion(run);
        for key in keys {
            self.name_texts(key, deleted)?;
        }
        Ok(())
    }

    /// Puts the end of a field after the run `run`.
    fn end_field(&mut self, run: NodeKey) -> Result<(), Refusal> {
        let parent = self.part.parent(run).ok_or(Refusal::NotEditable)?;
        let at = index_in_parent(&self.part, run).ok_or(Refusal::NotEditable)? + 1;
        let w = w_prefix(&w_name(&self.part, parent, "r")?)?;
        let markup = format!(r#"<{w}r><{w}fldChar {w}fldCharType="end"/></{w}r>"#);
        self.part.replace_children(parent, at..at, &markup)?;
        Ok(())
    }

    /// Whether a tracked deletion holds the run `run`.
    fn is_in_deletion(&self, run: NodeKey) -> bool {
        let mut at = self.part.parent(run);
        while let Some(node) = at.filter(|node| !self.part.is(*node, W, "p")) {
            if self.part.is(node, W, "del") {
                return true;
            }
            at = self.part.parent(node);
        }
        false
    }
}
