//! The stories of a document's source (**Story**): the body, the headers and the footers, the
//! notes, and the text boxes in any of them. Each part of the source has a number that the keys
//! of its nodes hold, so that the key of a paragraph names its part, and the elements that hold
//! the paragraph name its story. Everything that reads or edits the text of the body reads and
//! edits the text of the others the same way.

use f_office_xml::{NodeKey, XmlPart};

use super::markup::{body_of, elements, is_paragraph, w_child};
use super::navigation::path;
use super::query::section_of;
use super::{Affinity, Block, EditPosition, EditRange, HeaderPages, SourceDocument, SourceParts};
use crate::body::alternate_branch;
use crate::ns::{MC, R, REL_ENDNOTES, REL_FOOTNOTES, REL_SETTINGS, W};
use crate::on_off::on_unless_off;
use crate::parts::PartTrees;
use crate::sources::StoryKey;

/// The ends of the types of the relationships of the parts that hold stories, in the order of
/// [`SourceDocument::stories`].
const STORY_PARTS: [&str; 4] = ["/header", "/footer", REL_FOOTNOTES, REL_ENDNOTES];

/// The story of `part` that holds `node` most closely, or whose element it is: none for a node
/// of no story, such as one of a comment or of the separator of the notes.
pub(super) fn story_of(part: &XmlPart, node: NodeKey) -> Option<StoryKey> {
    let mut at = Some(node);
    while let Some(element) = at {
        if let Some(story) = StoryKey::held_by(part, element) {
            return Some(story);
        }
        at = part.parent(element);
    }
    None
}

/// The element of `part` that holds the paragraphs of `story`, while the current version of the
/// part has it.
pub(super) fn holder(part: &XmlPart, story: StoryKey) -> Option<NodeKey> {
    match story.element() {
        None => body_of(part),
        Some(node) => {
            (StoryKey::held_by(part, node) == Some(story) && is_held(part, node)).then_some(node)
        }
    }
}

/// Whether the element `node` is in the tree of `part`, which an element within one that an edit
/// took out is not.
fn is_held(part: &XmlPart, node: NodeKey) -> bool {
    let mut top = node;
    while let Some(parent) = part.parent(top) {
        top = parent;
    }
    part.root_element().is_ok_and(|root| root == top)
}

/// The contents of the text boxes (`w:txbxContent`) within `node`, in order, without those in the
/// text of another text box.
pub(super) fn box_contents(part: &XmlPart, node: NodeKey) -> Vec<NodeKey> {
    let mut found = Vec::new();
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if part.is(at, W, "txbxContent") {
            found.push(at);
            continue;
        }
        let from = stack.len();
        stack.extend(part.children(at));
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    found
}

/// The markup of the element `node` of `part` without what belongs to its stories: its text
/// boxes hold no text, and a reference names no note.
pub(super) fn object_shell(part: &XmlPart, node: NodeKey) -> Option<String> {
    // A copy of the part costs a few references.
    let mut bare = part.clone();
    for content in box_contents(part, node) {
        let count = bare.child_count(content);
        bare.replace_children(content, 0..count, "").ok()?;
    }
    if NOTE_REFERENCES.iter().any(|local| part.is(node, W, local)) {
        bare.remove_attribute(node, Some(W), "id").ok()?;
    }
    String::from_utf8(bare.node_bytes(node)).ok()
}

/// The elements that refer to a note.
const NOTE_REFERENCES: [&str; 2] = ["footnoteReference", "endnoteReference"];

/// The properties of the sections of `part`, the main part (`w:sectPr`), in the order of the
/// sections.
pub(super) fn sections_of(part: &XmlPart) -> Vec<NodeKey> {
    let mut found: Vec<NodeKey> = elements(part)
        .filter(|node| part.is(*node, W, "sectPr"))
        .collect();
    // The walk of the elements keeps no order.
    found.sort_by_cached_key(|node| path(part, *node));
    found
}

/// The stories of `part` in reading order, each before the text boxes in it: of alternate
/// content, those of the branch that F-Office shows.
pub(super) fn stories_of(part: &XmlPart) -> Vec<StoryKey> {
    let mut found = Vec::new();
    let mut stack: Vec<NodeKey> = part.root_element().ok().into_iter().collect();
    while let Some(node) = stack.pop() {
        found.extend(StoryKey::held_by(part, node));
        if part.is(node, MC, "AlternateContent") {
            stack.extend(alternate_branch(part, node));
            continue;
        }
        let from = stack.len();
        stack.extend(
            part.children(node)
                .filter(|child| part.name(*child).is_some()),
        );
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    found
}

/// The paragraph of `part`, the main part, that ends the section of the properties `section`;
/// none for the last section of the body, whose properties stand in no paragraph.
pub(super) fn section_end(part: &XmlPart, section: NodeKey) -> Option<NodeKey> {
    part.parent(section)
        .filter(|properties| part.is(*properties, W, "pPr"))
        .and_then(|properties| part.parent(properties))
}

/// Whether the first page of the section of the properties `section` of `part` has a header and
/// a footer of its own (`w:titlePg`).
pub(super) fn has_own_first_page(part: &XmlPart, section: NodeKey) -> bool {
    w_child(part, section, "titlePg")
        .is_some_and(|node| on_unless_off(part.attribute(node, Some(W), "val")))
}

/// Whether the settings part `part` gives the even pages headers and footers of their own
/// (`w:evenAndOddHeaders`).
pub(super) fn tells_even_pages(part: &XmlPart) -> bool {
    part.root_element().is_ok_and(|root| {
        part.children(root).any(|child| {
            part.is(child, W, "evenAndOddHeaders")
                && on_unless_off(part.attribute(child, Some(W), "val"))
        })
    })
}

/// The section of the body that a place of the body lies in (**Section place**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SectionPlace {
    /// Its index among the sections of the body, from 0.
    pub index: usize,
    /// The number of the sections of the body.
    pub count: usize,
    /// The paragraph that ends it; none for the last section of the body.
    pub end: Option<NodeKey>,
    /// Whether its first page has a header and a footer of its own (`w:titlePg`).
    pub own_first_page: bool,
}

/// A header or a footer that a section names itself (**Section margin**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SectionMargin {
    /// The paragraph that ends the section; none for the last section of the body.
    pub end: Option<NodeKey>,
    /// The pages of the section that show it.
    pub pages: HeaderPages,
    /// The header or the footer.
    pub story: StoryKey,
}

impl SourceParts {
    /// The names of the parts that hold stories besides the main part: the headers, the footers,
    /// the footnotes and the endnotes, each once.
    pub(crate) fn text_parts(&self) -> Vec<String> {
        STORY_PARTS
            .iter()
            .flat_map(|kind| self.parts_by_type(kind))
            .collect()
    }
}

impl SourceDocument {
    /// The part of the current version whose nodes have keys like `node`: the main part, or the
    /// part beside it that has the key's number. The main part answers for a key of no part, and
    /// knows no node of it.
    #[must_use]
    pub fn part_of(&self, node: NodeKey) -> &XmlPart {
        match node.part() {
            0 => self.main(),
            number => self
                .parts
                .xml_numbered(number)
                .unwrap_or_else(|| self.main()),
        }
    }

    /// The part of the name `name` beside the main part, if the source read it.
    pub(crate) fn part_named(&self, name: &str) -> Option<&XmlPart> {
        self.parts.xml(name)
    }

    /// The part that the main part's first relationship whose type ends in `kind` names.
    pub(crate) fn part_of_type(&self, kind: &str) -> Option<&XmlPart> {
        self.parts.xml(&self.parts.part_by_type(kind)?)
    }

    /// Whether the part `name`, which an edit changed, added or removed, holds a header, a footer
    /// or the notes of the current version, is the relationships part of one, or was one of a
    /// header or a footer that the edit took away: edits remove no other part.
    #[must_use]
    pub fn is_story_part(&self, name: &str) -> bool {
        self.holds_story(name) || !self.parts.holds(name)
    }

    /// Whether the element `node` is the properties of a section of the body (`w:sectPr`).
    #[must_use]
    pub fn is_section(&self, node: NodeKey) -> bool {
        node.part() == 0 && self.main().is(node, W, "sectPr")
    }

    /// Whether the part `name` of the current version holds a header, a footer or the notes, or
    /// is the relationships part of one.
    pub(crate) fn holds_story(&self, name: &str) -> bool {
        let name = name.trim_start_matches('/');
        self.parts.text_parts().iter().any(|part| {
            part.eq_ignore_ascii_case(name)
                || f_office_opc::relationships_part(part).eq_ignore_ascii_case(name)
        })
    }

    /// The trees of the parts that hold the headers, the footers and the notes of the current
    /// version, whose nodes have the keys of the parts, for a reader of them.
    pub(crate) fn story_trees(&self) -> PartTrees {
        let mut trees = PartTrees::default();
        for name in self.parts.text_parts() {
            if let Some(part) = self.parts.xml(&name)
                && let Ok(root) = part.root_element()
                && let Ok(mut doc) = part.document_of(root)
            {
                doc.strip_namespace_attributes(crate::ns::NOTE);
                trees.keep(&name, doc);
            }
        }
        trees
    }

    /// The name of the part beside the main part that holds `story`; none for a story of the
    /// main part.
    #[must_use]
    pub fn story_part(&self, story: StoryKey) -> Option<&str> {
        self.parts.name_numbered(story.element()?.part())
    }

    /// The stories of the source, each before the text boxes in it: the body, the headers, the
    /// footers, the footnotes and the endnotes, those of a part in the order of the part. It
    /// walks every node of the parts that hold stories.
    #[must_use]
    pub fn stories(&self) -> Vec<StoryKey> {
        let mut found = stories_of(self.main());
        for name in self.parts.text_parts() {
            if let Some(part) = self.parts.xml(&name) {
                found.extend(stories_of(part));
            }
        }
        found
    }

    /// The story that holds the element `node` most closely, or whose element it is; none for an
    /// element of no story, such as one of a comment.
    #[must_use]
    pub fn story_of(&self, node: NodeKey) -> Option<StoryKey> {
        story_of(self.part_of(node), node)
    }

    /// Whether the current version has the story `story`.
    #[must_use]
    pub fn has_story(&self, story: StoryKey) -> bool {
        self.holder(story).is_some()
    }

    /// The element that holds the paragraphs of `story`.
    pub(super) fn holder(&self, story: StoryKey) -> Option<NodeKey> {
        let part = story
            .element()
            .map_or_else(|| self.main(), |node| self.part_of(node));
        holder(part, story)
    }

    /// The element that holds the paragraphs of the story that holds `node`.
    pub(super) fn holder_of(&self, node: NodeKey) -> Option<NodeKey> {
        self.holder(self.story_of(node)?)
    }

    /// The blocks of `story`, in the order of the text; none for a story that the current version
    /// lacks.
    #[must_use]
    pub fn story_blocks(&self, story: StoryKey) -> Vec<Block> {
        self.holder(story)
            .map_or_else(Vec::new, |holder| self.blocks_within(holder))
    }

    /// The paragraphs of `story` in reading order, as [`Self::paragraphs`] gives those of the
    /// body.
    #[must_use]
    pub fn story_paragraphs(&self, story: StoryKey) -> Vec<NodeKey> {
        self.holder(story)
            .map_or_else(Vec::new, |holder| self.paragraphs_in(holder))
    }

    /// The place at the start of the text of `story`.
    #[must_use]
    pub fn story_start(&self, story: StoryKey) -> Option<EditPosition> {
        self.start_within(self.holder(story)?)
    }

    /// The range of the whole text of `story`, from the start of its first paragraph to the end
    /// of its last.
    #[must_use]
    pub fn story_range(&self, story: StoryKey) -> Option<EditRange> {
        self.whole_within(self.holder(story)?)
    }

    /// The place in the body right after the reference to the note `note`; none for another
    /// story, and for a note that the body does not refer to.
    #[must_use]
    pub fn note_place(&self, note: StoryKey) -> Option<EditPosition> {
        let element = note.element().filter(|_| note.is_note())?;
        let id = self.part_of(element).attribute(element, Some(W), "id")?;
        let local = match note {
            StoryKey::Footnote(_) => "footnoteReference",
            _ => "endnoteReference",
        };
        let part = self.main();
        let reference = elements(part).find(|node| {
            part.is(*node, W, local) && part.attribute(*node, Some(W), "id") == Some(id)
        })?;
        let mut paragraph = reference;
        while !is_paragraph(part, paragraph) {
            paragraph = part.parent(paragraph)?;
        }
        let map = self.text(paragraph).ok()?;
        let stop = map
            .walk()
            .stops
            .iter()
            .find(|stop| stop.node == reference)?;
        let end = stop.at + stop.width;
        Some(EditPosition::new(paragraph, end, Affinity::Before))
    }

    /// The start of the header, or of the footer, that the section of the place `at` of the body
    /// shows on the pages `pages`: its own, or that of the last section before it that has one.
    /// None where it shows none, and while the section or the document does not tell those pages
    /// apart.
    #[must_use]
    pub fn shown_margin(
        &self,
        at: EditPosition,
        pages: HeaderPages,
        header: bool,
    ) -> Option<EditPosition> {
        self.reading_work(at.paragraph)
            .open_margin(at.paragraph, pages, header)
    }

    /// The stories that the element `node` in the text holds or names: the texts of its text
    /// boxes that F-Office shows, without those in the text of another, or the note that it
    /// refers to.
    pub(super) fn object_stories(&self, node: NodeKey) -> Vec<StoryKey> {
        if let Some(note) = self.note_of(node) {
            return vec![note];
        }
        let part = self.part_of(node);
        let shown = if part.is(node, MC, "AlternateContent") {
            alternate_branch(part, node)
        } else {
            Some(node)
        };
        shown
            .map_or_else(Vec::new, |shown| box_contents(part, shown))
            .into_iter()
            .filter_map(|content| StoryKey::held_by(part, content))
            .collect()
    }

    /// The ID of the note `note` (`w:id`), which names it in its part and in its reference; none
    /// for another story.
    #[must_use]
    pub fn note_id(&self, note: StoryKey) -> Option<&str> {
        let element = note.element().filter(|_| note.is_note())?;
        self.part_of(element).attribute(element, Some(W), "id")
    }

    /// The headers and the footers that the sections of the body name themselves (**Section
    /// margin**), in the order of the sections, each with the paragraph that ends its section,
    /// none for the last.
    #[must_use]
    pub fn section_margins(&self) -> Vec<SectionMargin> {
        let part = self.main();
        let mut found = Vec::new();
        for section in sections_of(part) {
            let end = section_end(part, section);
            for reference in part.children(section) {
                let header = part.is(reference, W, "headerReference");
                if !header && !part.is(reference, W, "footerReference") {
                    continue;
                }
                let pages = part
                    .attribute(reference, Some(W), "type")
                    .map_or(Some(HeaderPages::Default), HeaderPages::of_name);
                let story = part
                    .attribute(reference, Some(R), "id")
                    .and_then(|id| self.parts.relationship(id))
                    .and_then(|(_, name, _)| self.parts.xml(&name))
                    .and_then(|part| StoryKey::held_by(part, part.root_element().ok()?));
                if let (Some(pages), Some(story)) = (pages, story) {
                    found.push(SectionMargin { end, pages, story });
                }
            }
        }
        found
    }

    /// The section of the body that the place `at` of the body lies in (**Section place**); none
    /// for a place of another story, and for a body without the properties of a section.
    #[must_use]
    pub fn section_at(&self, at: EditPosition) -> Option<SectionPlace> {
        let part = self.main();
        if at.paragraph.part() != 0 {
            return None;
        }
        let section = section_of(part, at.paragraph)?;
        let sections = sections_of(part);
        let index = sections.iter().position(|node| *node == section)?;
        Some(SectionPlace {
            index,
            count: sections.len(),
            end: section_end(part, section),
            own_first_page: has_own_first_page(part, section),
        })
    }

    /// Whether the even pages of every section have headers and footers of their own
    /// (`w:evenAndOddHeaders` of the settings part).
    #[must_use]
    pub fn tells_even_pages(&self) -> bool {
        self.part_of_type(REL_SETTINGS)
            .is_some_and(tells_even_pages)
    }

    /// The note whose reference is the character on the side of its affinity of the place `at`
    /// in the text: the character before it for [`Affinity::Before`], the one after it for
    /// [`Affinity::After`], as a double click on the reference's mark finds it. None where that
    /// character is no reference to a note.
    #[must_use]
    pub fn note_at(&self, at: EditPosition) -> Option<StoryKey> {
        let map = self.text(at.paragraph).ok()?;
        let offset = at.offset as usize;
        map.walk()
            .stops
            .iter()
            .filter(|stop| stop.width > 0)
            .filter(|stop| match at.affinity {
                Affinity::Before => stop.at + stop.width == offset,
                Affinity::After => stop.at == offset,
            })
            .find_map(|stop| self.note_of(stop.node))
    }

    /// The note that the reference `reference` in the text names: none for another element, and
    /// for a reference to no note.
    #[must_use]
    pub fn note_of(&self, reference: NodeKey) -> Option<StoryKey> {
        let part = self.part_of(reference);
        let kind = if part.is(reference, W, "footnoteReference") {
            REL_FOOTNOTES
        } else if part.is(reference, W, "endnoteReference") {
            REL_ENDNOTES
        } else {
            return None;
        };
        self.note_with(kind, part.attribute(reference, Some(W), "id")?)
    }

    /// The note with the ID `id` in the part of the relationship type that ends in `kind`.
    pub(super) fn note_with(&self, kind: &str, id: &str) -> Option<StoryKey> {
        let notes = self.parts.xml(&self.parts.part_by_type(kind)?)?;
        let root = notes.root_element().ok()?;
        notes
            .children(root)
            .filter(|note| notes.attribute(*note, Some(W), "id") == Some(id))
            .find_map(|note| StoryKey::held_by(notes, note))
    }
}
