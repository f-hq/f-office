//! The headers, the footers and the notes after a step of the source that changed one of them:
//! the engine reads them again from the source's own parts, so that each paragraph keeps its
//! identity and names its element, and lays out again the pages that show what changed: those of
//! the sections that show a changed header or footer, from the first of them on, and those of the
//! blocks that refer to a changed note.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use f_office_fonts::FontDb;
use f_office_xml::{NodeKey, XmlPart};

use crate::ArtPictures;
use crate::Error;
use crate::body::{
    Block, Content, NoteId, Notes, ParagraphId, Sections, all_paragraphs, paragraphs_mut,
};
use crate::editable_layout::tail::merge_updates;
use crate::editable_layout::{
    DirtyBlocks, DocFeatureFlags, EditableLayoutEngine, IncrementalEditUpdate, ReflowStart,
    first_dirty,
};
use crate::layout::{PartStory, ReflowReason, SectionLayout};
use crate::ns::{REL_ENDNOTES, REL_FOOTNOTES};
use crate::source_span::SourceSpan;
use crate::text_addresses;
use crate::transaction::SourceDocument;
use crate::{NoteKind, ParsedDocx};

/// The headers, the footers and the notes that the engine lays out with.
pub(super) struct StoriesKept {
    sections: Sections<SectionLayout>,
    notes: Rc<Notes>,
    endnotes: Rc<Notes>,
}

/// What a step changed among the headers, the footers and the notes.
#[derive(Default)]
pub(super) struct StoriesChanged {
    /// The names of the parts of the headers and the footers that changed.
    parts: HashSet<Rc<str>>,
    /// The notes that changed.
    notes: HashSet<(NoteKind, NoteId)>,
}

impl StoriesChanged {
    /// Whether nothing changed that a page shows.
    fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.notes.is_empty()
    }
}

/// The identities of the paragraphs of `blocks`, which the reader read from `part`, by their
/// elements.
fn identities(part: &XmlPart, blocks: &[Block], ids: &mut HashMap<NodeKey, ParagraphId>) {
    ids.extend(
        all_paragraphs(blocks)
            .into_iter()
            .filter_map(|paragraph| Some((paragraph.source.key(part)?, paragraph.id))),
    );
}

/// Makes the paragraphs of `blocks` name their elements in `part` by their keys, and gives those
/// of `ids` the identities that they had.
fn bind(part: &XmlPart, blocks: &mut [Block], ids: &HashMap<NodeKey, ParagraphId>) {
    for paragraph in paragraphs_mut(blocks) {
        paragraph.source.bind(part);
        for run in &mut paragraph.runs {
            run.source.bind(part);
        }
        if let Some(id) = paragraph.source.key(part).and_then(|key| ids.get(&key)) {
            paragraph.id = *id;
        }
    }
}

/// The headers and the footers of `section`.
fn margins(section: &SectionLayout) -> impl Iterator<Item = &PartStory> {
    [&section.headers, &section.footers]
        .into_iter()
        .flat_map(|stories| [&stories.default, &stories.first, &stories.even])
        .flatten()
}

/// The headers and the footers of `section`, to change.
fn margins_mut(section: &mut SectionLayout) -> impl Iterator<Item = &mut PartStory> {
    [&mut section.headers, &mut section.footers]
        .into_iter()
        .flat_map(|stories| [&mut stories.default, &mut stories.first, &mut stories.even])
        .flatten()
}

/// Makes the paragraphs of the headers and the footers of `sections` name their elements in the
/// parts of `source`, with the identities of `ids`.
fn bind_sections(
    source: &SourceDocument,
    sections: &mut Sections<SectionLayout>,
    ids: &HashMap<NodeKey, ParagraphId>,
) {
    let mut bound: HashMap<Rc<str>, Rc<[Block]>> = HashMap::new();
    sections.for_each_mut(|section| {
        for story in margins_mut(section) {
            let Some(part) = source.part_named(&story.part) else {
                continue;
            };
            let blocks = bound.entry(Rc::clone(&story.part)).or_insert_with(|| {
                let mut blocks = story.blocks.to_vec();
                bind(part, &mut blocks, ids);
                Rc::from(blocks)
            });
            story.blocks = Rc::clone(blocks);
        }
    });
}

/// Makes the paragraphs of `notes`, which the reader read from the part of the relationship type
/// `kind`, name their elements in the parts of `source`, with the identities of `ids`.
fn bind_notes(
    source: &SourceDocument,
    kind: &str,
    notes: &mut Rc<Notes>,
    ids: &HashMap<NodeKey, ParagraphId>,
) {
    let Some(part) = source.part_of_type(kind) else {
        return;
    };
    for blocks in Rc::make_mut(notes).by_id.values_mut() {
        bind(part, blocks, ids);
    }
}

/// Makes the paragraphs of the headers, the footers and the notes of `parsed` name their elements
/// in the parts of `source`, which the reader read them from: a paragraph that the reader read
/// from the bytes of its part names its element by its place, which only its own part knows.
pub(super) fn bind_stories(parsed: &mut ParsedDocx, source: &SourceDocument) {
    let ids = HashMap::new();
    bind_sections(source, &mut parsed.sections, &ids);
    bind_notes(source, REL_FOOTNOTES, &mut parsed.notes, &ids);
    bind_notes(source, REL_ENDNOTES, &mut parsed.endnotes, &ids);
}

/// The notes of the kind `kind` that differ between `old` and `new`.
fn changed_notes(
    kind: NoteKind,
    (old, new): (&Notes, &Notes),
    changed: &mut HashSet<(NoteKind, NoteId)>,
) {
    let ids = old.by_id.keys().chain(new.by_id.keys());
    changed.extend(
        ids.filter(|id| old.by_id.get(id) != new.by_id.get(id))
            .map(|id| (kind, *id)),
    );
}

/// Whether a paragraph of `block`, in a table too, refers to one of `notes`.
fn refers_to(block: &Block, notes: &HashSet<(NoteKind, NoteId)>) -> bool {
    all_paragraphs(std::slice::from_ref(block))
        .into_iter()
        .flat_map(|paragraph| &paragraph.runs)
        .flat_map(|run| &run.content)
        .any(|content| match content {
            Content::FootnoteReference(id, _) => notes.contains(&(NoteKind::Footnote, *id)),
            Content::EndnoteReference(id, _) => notes.contains(&(NoteKind::Endnote, *id)),
            _ => false,
        })
}

/// Adds to `changed` the parts of the headers and the footers that the sections `old` and `new`
/// do not both show with the same blocks.
fn changed_margins(old: &SectionLayout, new: &SectionLayout, changed: &mut HashSet<Rc<str>>) {
    let of = |section: &SectionLayout, part: &Rc<str>| {
        margins(section)
            .find(|story| story.part == *part)
            .map(|story| Rc::clone(&story.blocks))
    };
    for story in margins(old).chain(margins(new)) {
        if of(old, &story.part) != of(new, &story.part) {
            changed.insert(Rc::clone(&story.part));
        }
    }
}

impl EditableLayoutEngine {
    /// The keys of the paragraphs of the headers, the footers and the notes as they are laid out.
    fn story_identities(&self) -> HashMap<NodeKey, ParagraphId> {
        let source = &self.projection.source;
        let mut ids = HashMap::new();
        for story in self.parsed.sections.iter().flat_map(margins) {
            if let Some(part) = source.part_named(&story.part) {
                identities(part, &story.blocks, &mut ids);
            }
        }
        for (kind, notes) in [
            (REL_FOOTNOTES, &self.parsed.notes),
            (REL_ENDNOTES, &self.parsed.endnotes),
        ] {
            if let Some(part) = source.part_of_type(kind) {
                for blocks in notes.by_id.values() {
                    identities(part, blocks, &mut ids);
                }
            }
        }
        ids
    }

    /// The runs of blocks of the body, each from its first to the end of its last, whose pages
    /// show one of the stories `changed`, in order.
    fn blocks_showing(&self, changed: &StoriesChanged) -> Vec<(usize, usize)> {
        let blocks = &self.parsed.body.blocks;
        let mut shown = Vec::new();
        let mut start = 0usize;
        for section in &self.parsed.sections {
            let end = section.end.min(blocks.len());
            if margins(section).any(|story| changed.parts.contains(&story.part)) {
                // A page's checkpoint holds the room that its header leaves, so the layout starts
                // with the page before the section, whose end starts the section's first page.
                shown.push((start.saturating_sub(1), end));
            }
            start = end;
        }
        if !changed.notes.is_empty() {
            // The pages after a reference go on being laid out until the notes on them are those
            // that they had.
            let refers = |(index, block)| refers_to(block, &changed.notes).then_some(index);
            let referring = blocks.iter().enumerate().filter_map(refers);
            shown.extend(referring.map(|index| (index, index + 1)));
            let is_endnote = |(kind, _): &(NoteKind, NoteId)| *kind == NoteKind::Endnote;
            if changed.notes.iter().any(is_endnote) {
                // The endnotes flow after the last block.
                shown.push((blocks.len().saturating_sub(1), blocks.len()));
            }
        }
        shown.retain(|(first, end)| first < end);
        shown.sort_unstable();
        let mut runs: Vec<(usize, usize)> = Vec::with_capacity(shown.len());
        for (first, end) in shown {
            match runs.last_mut() {
                Some((_, last)) if first <= *last => *last = end.max(*last),
                _ => runs.push((first, end)),
            }
        }
        runs
    }

    /// Reads the headers, the footers and the notes of the current version of the source again
    /// when `changed` names a part of one, puts them in place, and gives those that they replaced
    /// with what changed; none when no step changed one.
    pub(super) fn swap_stories(
        &mut self,
        changed: &[&str],
    ) -> Result<Option<(StoriesKept, StoriesChanged)>, Error> {
        let source = &self.projection.source;
        if !changed.iter().any(|name| source.holds_story(name)) {
            return Ok(None);
        }
        let ids = self.story_identities();
        let parts = &self.parsed.body.sections;
        let mut sections =
            self.parsed
                .sections_again(&self.package, parts, source.story_trees())?;
        let (mut notes, mut endnotes) = self
            .parsed
            .notes_again(&self.package, source.story_trees())
            .map(|(notes, endnotes)| (Rc::new(notes), Rc::new(endnotes)))?;
        bind_sections(source, &mut sections, &ids);
        bind_notes(source, REL_FOOTNOTES, &mut notes, &ids);
        bind_notes(source, REL_ENDNOTES, &mut endnotes, &ids);
        let mut found = StoriesChanged::default();
        for (old, new) in self.parsed.sections.iter().zip(&sections) {
            changed_margins(old, new, &mut found.parts);
        }
        changed_notes(
            NoteKind::Footnote,
            (&self.parsed.notes, &notes),
            &mut found.notes,
        );
        changed_notes(
            NoteKind::Endnote,
            (&self.parsed.endnotes, &endnotes),
            &mut found.notes,
        );
        let kept = StoriesKept {
            sections: std::mem::replace(&mut self.parsed.sections, sections),
            notes: std::mem::replace(&mut self.parsed.notes, notes),
            endnotes: std::mem::replace(&mut self.parsed.endnotes, endnotes),
        };
        Ok(Some((kept, found)))
    }

    /// Puts the headers, the footers and the notes `kept` in place again.
    pub(super) fn restore_stories(&mut self, kept: StoriesKept) {
        self.parsed.sections = kept.sections;
        self.parsed.notes = kept.notes;
        self.parsed.endnotes = kept.endnotes;
    }

    /// Lays out again the pages that show the headers, the footers and the notes `changed`: those
    /// of the sections and of the blocks that show one of them; none when no page shows one.
    pub(super) fn lay_out_stories(
        &mut self,
        changed: &StoriesChanged,
        (fonts, art): (&FontDb, &ArtPictures),
    ) -> Option<IncrementalEditUpdate> {
        if changed.is_empty() {
            return None;
        }
        self.doc_flags = DocFeatureFlags::of(&self.parsed, &[&self.parsed.body.blocks]);
        let runs = self.blocks_showing(changed);
        if runs.is_empty() {
            return None;
        }
        self.text_map
            .upsert_paragraphs(text_addresses::margin_and_note_paragraphs(
                &self.parsed.sections,
                (&self.parsed.notes, &self.parsed.endnotes),
            ));
        if self.checkpoints.is_empty() {
            return Some(self.run_full_layout(ReflowReason::Body, (fonts, art)));
        }
        let mut update = None;
        for (first, end) in runs {
            let dirty = DirtyBlocks::of_splice(first, (end - first, end - first), None, 0);
            let shown = if first == 0 && !changed.parts.is_empty() {
                let pause = self.viewport_horizon.map(|last| last.saturating_add(1));
                self.reflow_pass(0, ReflowStart::BodyStart, (dirty, pause), (fonts, art))
            } else {
                self.reflow_dirty_range(first_dirty(first, None), dirty, (fonts, art))
            };
            update = Some(merge_updates(update, shown));
        }
        update
    }
}

impl SourceSpan {
    /// Makes the span name its element in `part`, which the reader read, by its key.
    fn bind(&mut self, part: &XmlPart) {
        if let Some(key) = self.key(part) {
            self.set_key(key, part);
        }
    }
}
