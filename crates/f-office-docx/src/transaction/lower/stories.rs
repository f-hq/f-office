//! The edits that make a story: the header or the footer of a section, and a footnote or an
//! endnote with its reference in the text. Each makes the part that holds the story when the
//! source has none, with its relationship, its content type and what Word writes beside it: the
//! separators of the notes with their list in the settings, and the styles of the new paragraph
//! and of the marks. A note leaves the source with the last reference to it, and the copy of a
//! text box that a reader of the older drawing format shows follows the text of the box.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use f_office_xml::{NodeKey, XmlPart, escaped};

use super::super::markup::{elements, is_paragraph, w_child, w_name};
use super::definitions::BuiltInStyle;
use super::order::{self, SECTION, w_prefix};
use super::{Work, first_key, text_map};
use crate::kinds::{self, Kind};
use crate::ns::{MC, R, REL_ENDNOTES, REL_FOOTNOTES, W};
use crate::sources::StoryKey;
use crate::text::OBJECT_REPLACEMENT;
use crate::text_source::Affinity;
use crate::transaction::navigation::path;
use crate::transaction::query::section_of;
use crate::transaction::stories::{
    box_contents, has_own_first_page, holder, sections_of, story_of,
};
use crate::transaction::{BlockChange, Edit, EditPosition, EditRange, Refusal, RevisionMark};

/// The pages of a section that a header or a footer of its own stands on (`w:type`,
/// `ST_HdrFtr`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HeaderPages {
    /// Every page that has no other: every odd page once even pages have their own.
    #[default]
    Default,
    /// The first page of the section, which then has a header and a footer of its own
    /// (`w:titlePg`).
    First,
    /// The even pages, which then have a header and a footer of their own in every section
    /// (`w:evenAndOddHeaders`).
    Even,
}

impl HeaderPages {
    /// The pages of the value `name` of `w:type`.
    pub(in crate::transaction) fn of_name(name: &str) -> Option<Self> {
        [Self::Default, Self::First, Self::Even]
            .into_iter()
            .find(|pages| pages.name() == name)
    }

    /// The value of `w:type`.
    const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::First => "first",
            Self::Even => "even",
        }
    }
}

/// A header or a footer: the names that its markup takes.
struct Margin {
    kind: Kind,
    /// The local name of the root element of its part.
    root: &'static str,
    /// The local name of the reference of a section to it.
    reference: &'static str,
    style: BuiltInStyle,
}

const HEADER: Margin = Margin {
    kind: kinds::HEADER,
    root: "hdr",
    reference: "headerReference",
    style: BuiltInStyle::Header,
};

const FOOTER: Margin = Margin {
    kind: kinds::FOOTER,
    root: "ftr",
    reference: "footerReference",
    style: BuiltInStyle::Footer,
};

/// A footnote or an endnote: the names that its markup takes.
struct Note {
    kind: Kind,
    /// The end of the type of the main part's relationship to its part.
    relationship: &'static str,
    /// The local name of its element.
    element: &'static str,
    /// The local name of the reference to it in the text.
    reference: &'static str,
    /// The local name of its own mark.
    mark: &'static str,
    /// The local name of the settings that list its separators.
    settings: &'static str,
    text_style: BuiltInStyle,
    mark_style: BuiltInStyle,
}

const FOOTNOTE: Note = Note {
    kind: kinds::FOOTNOTES,
    relationship: REL_FOOTNOTES,
    element: "footnote",
    reference: "footnoteReference",
    mark: "footnoteRef",
    settings: "footnotePr",
    text_style: BuiltInStyle::FootnoteText,
    mark_style: BuiltInStyle::FootnoteReference,
};

const ENDNOTE: Note = Note {
    kind: kinds::ENDNOTES,
    relationship: REL_ENDNOTES,
    element: "endnote",
    reference: "endnoteReference",
    mark: "endnoteRef",
    settings: "endnotePr",
    text_style: BuiltInStyle::EndnoteText,
    mark_style: BuiltInStyle::EndnoteReference,
};

/// The IDs that Word gives the separator of the notes and the separator of a note that goes on
/// from the page before.
const SEPARATORS: [(&str, &str); 2] = [("-1", "separator"), ("0", "continuationSeparator")];

/// The XML declaration that Word writes.
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";

/// The references to notes in `part`, each with the kind of its note and its ID.
fn references(part: &XmlPart) -> BTreeMap<(&'static str, String), NodeKey> {
    let mut found = BTreeMap::new();
    for node in elements(part) {
        for note in [&FOOTNOTE, &ENDNOTE] {
            if part.is(node, W, note.reference)
                && let Some(id) = part.attribute(node, Some(W), "id")
            {
                found.entry((note.reference, id.to_owned())).or_insert(node);
            }
        }
    }
    found
}

/// The place in the text of `part` of the reference `node` to a note.
fn place_of(part: &XmlPart, node: NodeKey, work: &Work<'_>) -> Option<EditPosition> {
    let mut at = node;
    while !is_paragraph(part, at) {
        at = part.parent(at)?;
    }
    let map = text_map(part, at, work.markup_mode).ok()?;
    let stop = map.walk().stops.iter().find(|stop| stop.node == node)?;
    Some(EditPosition::new(at, stop.at, Affinity::Before))
}

impl Work<'_> {
    /// Makes one edit that makes a story, and gives the caret in it.
    pub(super) fn make_story(&mut self, edit: &Edit) -> Result<EditRange, Refusal> {
        let caret = match edit {
            Edit::InsertHeader { at, pages } => {
                let at = self.positions.map(*at);
                self.insert_margin(at.paragraph, *pages, &HEADER)
            }
            Edit::InsertFooter { at, pages } => {
                let at = self.positions.map(*at);
                self.insert_margin(at.paragraph, *pages, &FOOTER)
            }
            Edit::RemoveHeader { at, pages } | Edit::RemoveFooter { at, pages } => {
                let at = self.positions.map(*at);
                let header = matches!(edit, Edit::RemoveHeader { .. });
                let margin = if header { &HEADER } else { &FOOTER };
                self.remove_margin(at.paragraph, *pages, margin)?;
                return Ok(EditRange::caret(at));
            }
            Edit::SetOwnFirstPage { at, on } => {
                let at = self.positions.map(*at);
                let section = self.section_of(at.paragraph)?;
                self.set_own_first_page(section, *on)?;
                return Ok(EditRange::caret(at));
            }
            Edit::InsertFootnote { at } => {
                let at = self.positions.map(*at);
                self.insert_note(at, &FOOTNOTE)
            }
            Edit::InsertEndnote { at } => {
                let at = self.positions.map(*at);
                self.insert_note(at, &ENDNOTE)
            }
            _ => Err(Refusal::NoSuchElement),
        }?;
        Ok(EditRange::caret(caret))
    }

    /// Gives the section of `paragraph` the header or the footer `margin` on the pages `pages`,
    /// and gives the caret at its start: the one that the section shows there, its own or that
    /// of the last section before it that has one, or else a new one with one empty paragraph.
    /// The section and the document then tell those pages apart.
    fn insert_margin(
        &mut self,
        paragraph: NodeKey,
        pages: HeaderPages,
        margin: &Margin,
    ) -> Result<EditPosition, Refusal> {
        let section = self.section_of(paragraph)?;
        match pages {
            HeaderPages::Default => {}
            HeaderPages::First => self.set_own_first_page(section, true)?,
            HeaderPages::Even => self.set_even_pages(true)?,
        }
        // An edit from outside gives the section the one that another copy gave it, whatever the
        // sections before it show here.
        let shown = if self.outside {
            self.own_margin(section, pages, margin)
                .and_then(|own| self.margin_start(own))
        } else {
            self.shown_margin(section, pages, margin)
        };
        if let Some(caret) = shown {
            return Ok(caret);
        }
        let style = self.style_id(margin.style)?;
        let name = {
            let folder = self
                .parts
                .main()
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            self.parts
                .free_name(folder, margin.kind.relationship, "xml")
        };
        let root = margin.root;
        let (w, r) = (self.parts.namespace(W), self.parts.namespace(R));
        let part = self.parts.add_xml(
            &name,
            &format!(
                r#"{DECLARATION}<w:{root} xmlns:w="{w}" xmlns:r="{r}"><w:p><w:pPr><w:pStyle w:val="{}"/></w:pPr></w:p></w:{root}>"#,
                escaped(&style)
            ),
        )?;
        let story = part.root_element()?;
        let first = part.children(story).next();
        self.parts
            .ensure_override(&name, margin.kind.content_type)?;
        let id = self
            .parts
            .add_relationship(margin.kind.relationship, &name, false)?;
        let reference = w_name(&self.part, section, margin.reference)?;
        let w = w_prefix(&reference)?;
        let named = match self.part.qualified_name(section, R, "id") {
            Some(name) if name.contains(':') => name,
            _ => format!(r#"xmlns:r="{r}" r:id"#),
        };
        let markup = format!(
            r#"<{reference} {w}type="{}" {named}="{}"/>"#,
            pages.name(),
            escaped(&id)
        );
        let index = self.ordered_index(section, SECTION, margin.reference);
        self.part.replace_children(section, index..index, &markup)?;
        self.changes.record(BlockChange::Changed { node: section });
        let first = first.ok_or(Refusal::NoSuchParagraph)?;
        self.changes.record(BlockChange::Inserted { node: first });
        Ok(EditPosition::new(first, 0, Affinity::After))
    }

    /// The caret at the start of the header, or of the footer, that the section of `paragraph`
    /// shows on the pages `pages`, once the section and the document tell those pages apart.
    pub(in crate::transaction) fn open_margin(
        &self,
        paragraph: NodeKey,
        pages: HeaderPages,
        header: bool,
    ) -> Option<EditPosition> {
        let section = section_of(&self.part, paragraph)?;
        let told_apart = match pages {
            HeaderPages::Default => true,
            HeaderPages::First => self.has_own_first_page(section),
            HeaderPages::Even => self.tells_even_pages(),
        };
        let margin = if header { &HEADER } else { &FOOTER };
        told_apart
            .then(|| self.shown_margin(section, pages, margin))
            .flatten()
    }

    /// Whether the first page of the section `section` has a header and a footer of its own.
    fn has_own_first_page(&self, section: NodeKey) -> bool {
        has_own_first_page(&self.part, section)
    }

    /// The caret at the start of the header or the footer `margin` that the section `section`
    /// shows on the pages `pages`: its own, or that of the last section before it that has one.
    fn shown_margin(
        &self,
        section: NodeKey,
        pages: HeaderPages,
        margin: &Margin,
    ) -> Option<EditPosition> {
        let part = &self.part;
        let mut shown = None;
        for node in sections_of(part) {
            shown = self.own_margin(node, pages, margin).or(shown);
            if node == section {
                break;
            }
        }
        self.margin_start(shown?)
    }

    /// The reference of the section `section` itself to a header or a footer `margin` on the
    /// pages `pages`.
    fn own_margin(&self, section: NodeKey, pages: HeaderPages, margin: &Margin) -> Option<NodeKey> {
        let part = &self.part;
        part.children(section).find(|child| {
            part.is(*child, W, margin.reference)
                && part.attribute(*child, Some(W), "type").unwrap_or("default") == pages.name()
        })
    }

    /// The caret at the start of the header or the footer that the reference `reference` names.
    fn margin_start(&self, reference: NodeKey) -> Option<EditPosition> {
        let id = self.part.attribute(reference, Some(R), "id")?;
        let (_, name, _) = self.parts.relationship(id)?;
        let story = self.parts.xml(&name)?;
        let root = story.root_element().ok()?;
        let first = elements(story)
            .filter(|node| is_paragraph(story, *node) && *node != root)
            .min_by_key(|node| path(story, *node))?;
        Some(EditPosition::new(first, 0, Affinity::After))
    }

    /// Takes the header or the footer `margin` on the pages `pages` from the section of
    /// `paragraph`, which then shows that of a section before it, or none.
    fn remove_margin(
        &mut self,
        paragraph: NodeKey,
        pages: HeaderPages,
        margin: &Margin,
    ) -> Result<(), Refusal> {
        let section = self.section_of(paragraph)?;
        if let Some(reference) = self.own_margin(section, pages, margin) {
            self.remove(reference)?;
            self.changes.record(BlockChange::Changed { node: section });
        }
        Ok(())
    }

    /// Takes out of the source each header and each footer that an edit made and that no section
    /// names any more. One that the document had stays in the file, as Word leaves it.
    pub(super) fn drop_unnamed_margins(&mut self, before: &XmlPart) -> Result<(), Refusal> {
        if !self.parts.adds_margins() {
            return Ok(());
        }
        // Only a change of a section, or of a paragraph that ended one, takes a name away.
        let ended_section = |node: NodeKey| {
            w_child(before, node, "pPr")
                .is_some_and(|properties| w_child(before, properties, "sectPr").is_some())
        };
        let may_drop = self.changes.blocks.iter().any(|change| {
            let node = change.node();
            node.part() == 0
                && (matches!(change, BlockChange::Removed { .. })
                    || self.part.is(node, W, "sectPr")
                    || ended_section(node))
        });
        if !may_drop {
            return Ok(());
        }
        let made = self.parts.made_margins();
        if made.is_empty() {
            return Ok(());
        }
        let part = &self.part;
        let named: BTreeSet<&str> = elements(part)
            .filter(|node| {
                [&HEADER, &FOOTER]
                    .iter()
                    .any(|margin| part.is(*node, W, margin.reference))
            })
            .filter_map(|node| part.attribute(node, Some(R), "id"))
            .collect();
        let gone: Vec<(String, String)> = made
            .into_iter()
            .filter(|(id, _)| !named.contains(id.as_str()))
            .collect();
        for (_, name) in gone {
            if let Some(part) = self.parts.xml(&name) {
                for node in elements(part).filter(|node| is_paragraph(part, *node)) {
                    self.changes.record(BlockChange::Removed { node });
                }
            }
            self.parts.remove_added(&name)?;
        }
        Ok(())
    }

    /// Gives the first page of the section `section` a header and a footer of its own, as Word
    /// writes it (`<w:titlePg/>`), or takes that from it, which leaves no `w:titlePg`.
    fn set_own_first_page(&mut self, section: NodeKey, on: bool) -> Result<(), Refusal> {
        if self.has_own_first_page(section) != on {
            self.set_toggle(section, SECTION, "titlePg", on.then_some(true))?;
            self.changes.record(BlockChange::Changed { node: section });
        }
        Ok(())
    }

    /// Inserts a note of the kind `note` with its reference at `at`, and gives the caret in it
    /// after its mark and the space that Word writes there. While the edits are tracked, the
    /// reference and the text of the note are insertions of the revision author.
    fn insert_note(&mut self, at: EditPosition, note: &Note) -> Result<EditPosition, Refusal> {
        let mark_style = self.style_id(note.mark_style)?;
        let run = self.insert_own_run(at, &|w| format!("<{w}{}/>", note.reference))?;
        let properties = if let Some(properties) = w_child(&self.part, run, "rPr") {
            properties
        } else {
            let markup = self.w_element(run, "rPr", &[])?;
            let keys = self.part.replace_children(run, 0..0, &markup)?;
            first_key(&keys)?
        };
        self.set_value(properties, order::RUN, "rStyle", Some(&mark_style))?;
        let reference = w_child(&self.part, run, note.reference).ok_or(Refusal::NoSuchElement)?;
        let paragraph = self.make_note(reference, note)?;
        let width = OBJECT_REPLACEMENT.len_utf8();
        self.text_changed(at.paragraph, at.offset..at.offset, width);
        let end = width + 1;
        if self.tracks() {
            let mark = self.own_mark()?;
            for (paragraph, from, to) in [
                (at.paragraph, at.offset, at.offset + width),
                (paragraph, 0, end),
            ] {
                self.focus(paragraph)?;
                let range = EditRange::new(
                    EditPosition::new(paragraph, from, Affinity::After),
                    EditPosition::new(paragraph, to, Affinity::Before),
                );
                self.set_revisions(range, Some(&mark), None)?;
            }
        }
        Ok(EditPosition::new(paragraph, end, Affinity::Before))
    }

    /// Makes the note that the new reference `reference` names, when it is a reference to a note
    /// without an ID.
    pub(super) fn make_referenced_note(&mut self, reference: NodeKey) -> Result<(), Refusal> {
        for note in [&FOOTNOTE, &ENDNOTE] {
            if self.part.is(reference, W, note.reference)
                && self.part.attribute(reference, Some(W), "id").is_none()
            {
                self.make_note(reference, note)?;
            }
        }
        Ok(())
    }

    /// Makes the note of the reference `reference` of any ID, and gives its paragraph, which holds
    /// its mark and a space; none for another element.
    pub(super) fn note_for(&mut self, reference: NodeKey) -> Result<Option<NodeKey>, Refusal> {
        for note in [&FOOTNOTE, &ENDNOTE] {
            if self.part.is(reference, W, note.reference) {
                return self.make_note(reference, note).map(Some);
            }
        }
        Ok(None)
    }

    /// Makes a note of the kind `note` for the reference `reference`, which takes its ID, and
    /// gives its paragraph, which holds its mark and a space.
    fn make_note(&mut self, reference: NodeKey, note: &Note) -> Result<NodeKey, Refusal> {
        let text_style = self.style_id(note.text_style)?;
        let mark_style = self.style_id(note.mark_style)?;
        let name = self.notes_part(note)?;
        let notes = self.parts.xml(&name).ok_or(Refusal::NoSuchPart)?;
        let root = notes.root_element()?;
        let id = notes
            .children(root)
            .filter_map(|child| {
                let id = notes.attribute(child, Some(W), "id")?;
                id.trim().parse::<i64>().ok()
            })
            .fold(0, i64::max)
            .checked_add(1)
            .filter(|id| i32::try_from(*id).is_ok())
            .ok_or(Refusal::NoFreeNumber)?
            .to_string();
        self.part.set_attribute(reference, Some(W), "id", &id)?;
        let w = self.parts.namespace(W);
        let notes = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        let count = notes.child_count(root);
        let keys = notes.replace_children(
            root,
            count..count,
            &format!(
                r#"<w:{element} xmlns:w="{w}" w:id="{id}"><w:p><w:pPr><w:pStyle w:val="{}"/></w:pPr><w:r><w:rPr><w:rStyle w:val="{}"/></w:rPr><w:{}/></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r></w:p></w:{element}>"#,
                escaped(&text_style),
                escaped(&mark_style),
                note.mark,
                element = note.element,
            ),
        )?;
        let story = first_key(&keys)?;
        let paragraph = notes
            .children(story)
            .next()
            .ok_or(Refusal::NoSuchParagraph)?;
        self.changes
            .record(BlockChange::Inserted { node: paragraph });
        Ok(paragraph)
    }

    /// The mark of a tracked change of the revision author on the revision date.
    pub(super) fn own_mark(&self) -> Result<RevisionMark, Refusal> {
        let date = self.date.map(str::to_owned);
        Ok(RevisionMark::new(self.revision_author()?, date))
    }

    /// The name of the part of the notes of the kind `note`, which the edit adds with Word's two
    /// separators and their list in the settings when the source has none.
    fn notes_part(&mut self, note: &Note) -> Result<String, Refusal> {
        if let Some(name) = self.parts.part_by_type(note.relationship) {
            return Ok(name);
        }
        let name = self.word_part_name(note.kind.relationship);
        let (w, r) = (self.parts.namespace(W), self.parts.namespace(R));
        let root = note.kind.relationship;
        let element = note.element;
        let mut separators = String::new();
        let mut list = String::new();
        for (id, kind) in SEPARATORS {
            let _ = write!(
                separators,
                r#"<w:{element} w:type="{kind}" w:id="{id}"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:{kind}/></w:r></w:p></w:{element}>"#
            );
            let _ = write!(list, r#"<w:{element} w:id="{id}"/>"#);
        }
        self.parts.add_xml(
            &name,
            &format!(
                r#"{DECLARATION}<w:{root} xmlns:w="{w}" xmlns:r="{r}">{separators}</w:{root}>"#
            ),
        )?;
        self.parts.ensure_override(&name, note.kind.content_type)?;
        self.parts
            .add_relationship(note.kind.relationship, &name, false)?;
        self.list_separators(note.settings, element, &list)?;
        Ok(name)
    }

    /// Takes out of the source each note whose last reference the transaction removed from the
    /// main part, as `before` held it: Word keeps no note without a reference. A place in the
    /// note goes to where its reference stood.
    pub(super) fn drop_unreferenced_notes(&mut self, before: &XmlPart) -> Result<(), Refusal> {
        let width = OBJECT_REPLACEMENT.len_utf8();
        let may_remove = self
            .changes
            .text
            .iter()
            .any(|change| change.paragraph.part() == 0 && change.range.len() >= width)
            || self.changes.blocks.iter().any(|change| {
                change.node().part() == 0 && matches!(change, BlockChange::Removed { .. })
            });
        if !may_remove || !self.parts.has_notes() {
            return Ok(());
        }
        let held = references(before);
        if held.is_empty() {
            return Ok(());
        }
        let now = references(&self.part);
        for ((reference, id), node) in held {
            if now.contains_key(&(reference, id.clone())) {
                continue;
            }
            let note = if reference == FOOTNOTE.reference {
                &FOOTNOTE
            } else {
                &ENDNOTE
            };
            let place = place_of(before, node, self).map(|place| self.positions.map(place));
            self.remove_note(note, &id, place)?;
        }
        Ok(())
    }

    /// Removes the note of the kind `note` and the ID `id`, whose places go to `place`.
    fn remove_note(
        &mut self,
        note: &Note,
        id: &str,
        place: Option<EditPosition>,
    ) -> Result<(), Refusal> {
        let Some(name) = self.parts.part_by_type(note.relationship) else {
            return Ok(());
        };
        let Some(notes) = self.parts.xml(&name) else {
            return Ok(());
        };
        let root = notes.root_element()?;
        let Some((index, element)) = notes.children(root).enumerate().find(|(_, child)| {
            notes.attribute(*child, Some(W), "id") == Some(id)
                && StoryKey::held_by(notes, *child).is_some_and(StoryKey::is_note)
        }) else {
            return Ok(());
        };
        let paragraphs: Vec<(NodeKey, usize)> = elements(notes)
            .filter(|node| is_paragraph(notes, *node))
            .filter(|node| story_of(notes, *node).and_then(StoryKey::element) == Some(element))
            .map(|node| {
                let length =
                    text_map(notes, node, self.markup_mode).map_or(0, |map| map.text().len());
                (node, length)
            })
            .collect();
        let notes = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        notes.replace_children(root, index..index + 1, "")?;
        for (paragraph, length) in paragraphs {
            if let Some(place) = place {
                self.positions.replaced(paragraph, 0..length, 0);
                self.positions
                    .moved((paragraph, 0), (place.paragraph, place.offset), false);
            }
            self.changes
                .record(BlockChange::Removed { node: paragraph });
        }
        Ok(())
    }

    /// Makes the copy of each text box of the part at work whose text changed since the last
    /// call hold the text of the box: Word writes a text box
    /// twice, for its own reader (`mc:Choice`) and for a reader of the older drawing format
    /// (`mc:Fallback`).
    pub(super) fn follow_text_boxes(&mut self) -> Result<(), Refusal> {
        if !self.numbers.has_drawing() {
            return Ok(());
        }
        let number = self.part.number();
        let (texts, blocks) = self.followed;
        let touched: BTreeSet<NodeKey> = self
            .changes
            .text
            .iter()
            .skip(texts)
            .map(|change| change.paragraph)
            .chain(
                self.changes
                    .blocks
                    .iter()
                    .skip(blocks.min(self.changes.blocks.len()))
                    .map(|change| change.node()),
            )
            .filter(|node| node.part() == number)
            .collect();
        self.followed = (self.changes.text.len(), self.changes.blocks.len());
        let boxes: BTreeSet<NodeKey> = touched
            .into_iter()
            .filter_map(|node| match story_of(&self.part, node)? {
                story @ StoryKey::TextBox(_) => holder(&self.part, story),
                _ => None,
            })
            .collect();
        for content in boxes {
            self.copy_to_fallback(content)?;
        }
        Ok(())
    }

    /// Makes the fallback of the choice that holds the text box content `content` hold a copy
    /// of its paragraphs, when both hold as many text boxes.
    fn copy_to_fallback(&mut self, content: NodeKey) -> Result<(), Refusal> {
        let part = &self.part;
        let mut choice = content;
        while !part.is(choice, MC, "Choice") {
            match part.parent(choice) {
                Some(parent) => choice = parent,
                None => return Ok(()),
            }
        }
        let Some(fallback) = part.parent(choice).and_then(|both| {
            part.children(both)
                .find(|child| part.is(*child, MC, "Fallback"))
        }) else {
            return Ok(());
        };
        let (own, copies) = (box_contents(part, choice), box_contents(part, fallback));
        let at = own.iter().position(|own| *own == content);
        let Some(copy) = at
            .filter(|_| own.len() == copies.len())
            .and_then(|at| copies.get(at).copied())
        else {
            return Ok(());
        };
        let children: Vec<NodeKey> = part.children(content).collect();
        let count = part.child_count(copy);
        self.part.replace_children(copy, 0..count, "")?;
        for (index, child) in children.into_iter().enumerate() {
            self.part.copy_node(child, true, copy, index)?;
        }
        Ok(())
    }
}
