//! The content of a story as both sides of the bridge read it: its blocks, each paragraph as
//! the runs of its characters with their marks and as the properties of the paragraph and of
//! its mark, and each table by its ID. The edit engine's source gives it through its readers,
//! and the shared document through its texts and maps, so that the bridge compares the two
//! sides in one form.

use std::collections::BTreeMap;

use f_office::LinkTarget;
use f_office::transaction::{
    MarkupText, NodeKey, ParagraphElements, PropertyElement, SourceDocument, StoryKey, TextSpan,
};

use crate::drawing::{
    FLOATING_DELETED, FLOATING_INSERTED, FLOATING_KEY, FLOATING_MEMBERS, HeldObject,
};
use crate::moves::halves_of;
use crate::stamp::{DELETED, INSERTED, Stamp, revision_value};
use crate::stories::{Reading, keyed_object, object_parts, without_own_margins};

/// The keys and values of the marks of one character, or of the properties of a paragraph.
pub(crate) type Marks = BTreeMap<String, String>;

/// The paragraph mark: the character that ends each paragraph of a story's text.
pub(crate) const PARAGRAPH_MARK: char = '\u{2029}';

/// The character that stands for a table in a story's text.
pub(crate) const TABLE_MARK: char = '\u{E000}';

/// The key of the mark of the hyperlink that holds a character.
pub(crate) const LINK: &str = "k";

/// The key of the mark of the characters that a field shows as its result, such as the number of a
/// caption: its value is the instruction of the field. A field of the first version has none: each
/// copy has it in its file.
pub(crate) const FIELD: &str = "f";

/// The key of the mark of the element that a character stands for, such as a picture.
pub(crate) const OBJECT: &str = "o";

/// The character of a text that stands for an object, such as a drawing or the mark of a note.
pub(crate) const OBJECT_CHARACTER: char = '\u{FFFC}';

/// The elements that stand in the text as another character.
const CHARACTERS: [(&str, char); 4] = [("tab", '\t'), ("ptab", '\t'), ("br", '\n'), ("cr", '\n')];

/// The local name of the element that `markup` is; none for markup that does not read.
pub(crate) fn element_name(markup: &str) -> Option<String> {
    MarkupText::of(markup).map(|markup| markup.name().to_owned())
}

/// Whether the character `ch` stands for the object of the value `value`: a tab, a line break or
/// the object replacement character, as the engine gives it. The mark of two equal objects beside
/// each other also reaches the text that another person typed between them, which stands for none.
pub(crate) fn stands_for(ch: char, value: &str) -> bool {
    let own = element_name(object_parts(value).1);
    let known = CHARACTERS
        .iter()
        .find(|(element, _)| own.as_deref() == Some(*element));
    ch == known.map_or(OBJECT_CHARACTER, |(_, known)| *known)
}

/// The key of the mark of a paragraph mark that names its paragraph.
pub(crate) const PARAGRAPH_ID: &str = "pid";

/// The key of the mark of a table's character that names its table.
pub(crate) const TABLE_ID: &str = "tid";

/// The prefix of the key of a property of a paragraph (`w:pPr`).
pub(crate) const PARAGRAPH_KEY: &str = "p:";

/// The prefix of the key of a property of a paragraph's mark (`w:pPr/w:rPr`).
pub(crate) const MARK_KEY: &str = "m:";

/// The separator between the keys of the stories of an object and its markup in the value of its
/// mark ([`crate::stories::keyed_object`]). No markup holds it.
pub(crate) const NOTE_SEPARATOR: char = '\u{1f}';

/// The local names of the marks of notes, which the first version of a shared document leaves
/// out.
const NOTE_MARKS: [&str; 4] = [
    "footnoteReference",
    "endnoteReference",
    "footnoteRef",
    "endnoteRef",
];

/// The end of the name of the property of a paragraph that ends a section.
const SECTION: &str = ":sectPr";

/// The separator of the parts of the value of a link mark.
const LINK_SEPARATOR: char = '\u{1f}';

/// Characters of one story with the same marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) chars: Vec<char>,
    pub(crate) marks: Marks,
}

/// A paragraph: its ID in the shared document, when its mark has one, the runs of its
/// characters and its properties, of the paragraph by the key prefix [`PARAGRAPH_KEY`] and of
/// its mark by [`MARK_KEY`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Paragraph {
    pub(crate) id: Option<String>,
    pub(crate) runs: Vec<Run>,
    pub(crate) properties: Marks,
}

impl Paragraph {
    /// Its characters, in their order.
    pub(crate) fn chars(&self) -> impl Iterator<Item = char> + '_ {
        self.runs.iter().flat_map(|run| run.chars.iter().copied())
    }

    /// The number of its characters.
    pub(crate) fn len(&self) -> usize {
        self.runs.iter().map(|run| run.chars.len()).sum()
    }

    /// The marks of each of its characters, in their order.
    pub(crate) fn char_marks(&self) -> Vec<&Marks> {
        self.runs
            .iter()
            .flat_map(|run| std::iter::repeat_n(&run.marks, run.chars.len()))
            .collect()
    }

    /// Adds characters with `marks`, joined to the last run when its marks are the same.
    pub(crate) fn push(&mut self, chars: impl IntoIterator<Item = char>, marks: Marks) {
        let chars: Vec<char> = chars.into_iter().collect();
        if chars.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.marks == marks => last.chars.extend(chars),
            _ => self.runs.push(Run { chars, marks }),
        }
    }
}

/// A block of a story.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlockContent {
    Paragraph(Paragraph),
    /// A table, by its ID in the shared document; none for a table of the source that the
    /// shared document does not hold yet.
    Table(Option<String>),
}

impl BlockContent {
    /// Its characters in its story's text: a paragraph's characters and its mark, or a table's
    /// character.
    pub(crate) fn story_chars(&self) -> Vec<char> {
        match self {
            Self::Paragraph(paragraph) => {
                let mut chars: Vec<char> = paragraph.chars().collect();
                chars.push(PARAGRAPH_MARK);
                chars
            }
            Self::Table(_) => vec![TABLE_MARK],
        }
    }

    /// The number of its characters in its story's text.
    pub(crate) fn story_len(&self) -> usize {
        match self {
            Self::Paragraph(paragraph) => paragraph.len() + 1,
            Self::Table(_) => 1,
        }
    }
}

/// What a block is, without its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    Paragraph,
    Table,
}

impl BlockContent {
    /// What it is.
    pub(crate) const fn kind(&self) -> BlockKind {
        match self {
            Self::Paragraph(_) => BlockKind::Paragraph,
            Self::Table(_) => BlockKind::Table,
        }
    }

    /// Its items in the form that the edit engine holds: each character of a paragraph with
    /// the markup of the object that it stands for, then the paragraph's end, or the table.
    pub(crate) fn items(&self) -> Vec<Item> {
        match self {
            Self::Paragraph(paragraph) => {
                let mut items: Vec<Item> = paragraph
                    .runs
                    .iter()
                    .flat_map(|run| {
                        let object = run.marks.get(OBJECT).cloned().map(HeldObject::new);
                        run.chars
                            .iter()
                            .map(move |ch| Item::Char(*ch, object.clone()))
                    })
                    .collect();
                items.push(Item::End);
                items
            }
            Self::Table(id) => vec![Item::Table(id.clone())],
        }
    }
}

/// One item of a story in the form that the edit engine holds (**Story item**): a character
/// of a paragraph's text with the markup of the object that it stands for, if any, the end of
/// a paragraph, which every paragraph of the engine has, or a table by its ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Char(char, Option<HeldObject>),
    End,
    Table(Option<String>),
}

/// The items of `blocks`, one block after the other.
pub(crate) fn items_of(blocks: &[BlockContent]) -> Vec<Item> {
    blocks.iter().flat_map(BlockContent::items).collect()
}

/// Adds to `blocks`, which stand between the block `previous` and the block `next` of their
/// story, the empty paragraphs that the edit engine holds where the shared document has none:
/// one between two tables, one after a table that ends the story, and one in a story that holds
/// nothing. A story of the shared document may come to such a form when copies delete the
/// paragraphs there at once, and every copy reads it the same way.
pub(crate) fn complete(
    previous: Option<BlockKind>,
    blocks: Vec<BlockContent>,
    next: Option<BlockKind>,
) -> Vec<BlockContent> {
    let mut completed = Vec::with_capacity(blocks.len() + 1);
    let mut last = previous;
    for block in blocks {
        if last == Some(BlockKind::Table) && block.kind() == BlockKind::Table {
            completed.push(BlockContent::Paragraph(Paragraph::default()));
        }
        last = Some(block.kind());
        completed.push(block);
    }
    let ends_open = matches!(
        (last, next),
        (Some(BlockKind::Table), None | Some(BlockKind::Table)) | (None, None)
    );
    if ends_open {
        completed.push(BlockContent::Paragraph(Paragraph::default()));
    }
    completed
}

/// The value of the link mark of a character in the hyperlink `target` with the tip `tooltip`.
pub(crate) fn link_value(target: &LinkTarget, tooltip: Option<&str>) -> String {
    let (kind, address) = match target {
        LinkTarget::External(address) => ('e', address.as_str()),
        LinkTarget::Bookmark(name) => ('b', name.as_str()),
        _ => ('e', ""),
    };
    format!("{kind}{address}{LINK_SEPARATOR}{}", tooltip.unwrap_or(""))
}

/// The hyperlink of the link mark `value`: where it goes and its tip.
pub(crate) fn link_of(value: &str) -> Option<(LinkTarget, Option<String>)> {
    let (head, tooltip) = value.split_once(LINK_SEPARATOR)?;
    let mut chars = head.chars();
    let kind = chars.next()?;
    let address = chars.as_str().to_owned();
    let target = match kind {
        'e' => LinkTarget::External(address),
        'b' => LinkTarget::Bookmark(address),
        _ => return None,
    };
    let tooltip = (!tooltip.is_empty()).then(|| tooltip.to_owned());
    Some((target, tooltip))
}

/// Whether `markup` is a tab or a break with no attribute, which a text edit writes for the
/// character `ch` of its text.
fn plain_object(markup: &str, ch: char) -> bool {
    let local = match ch {
        '\t' => "tab",
        '\n' => "br",
        _ => return false,
    };
    markup
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix("/>"))
        .and_then(|name| name.split_once(':'))
        .is_some_and(|(prefix, own)| !prefix.contains(' ') && own == local)
}

/// The value of the property element `element` as the edit engine holds it: its markup, or that
/// of a tracked change with its author and its date; none for a tracked change that the shared
/// document does not hold (`plain`).
pub(crate) fn element_value(element: &PropertyElement, plain: bool) -> Option<String> {
    match &element.revision {
        None => Some(element.xml.clone()),
        Some(_) if plain => None,
        Some(mark) => Some(revision_value(&Stamp::shown(mark), Some(&element.xml))),
    }
}

/// Whether the span `span` is the mark of a note.
fn is_note_mark(span: &TextSpan) -> bool {
    let name = span.object.as_deref().and_then(element_name);
    name.is_some_and(|name| NOTE_MARKS.contains(&name.as_str()))
}

/// The value of an object of the markup `markup` with the stories `stories`, which is the element
/// `element` of `source`, or is or holds the drawing `drawing`: its stories by their keys and the markup `shell` without
/// them, or the whole markup while a story has no key, which `reading` then keeps; its pictures
/// by their names.
fn object_value(
    (source, [drawing, element]): (&SourceDocument, [Option<NodeKey>; 2]),
    (markup, stories, shell): (&str, &[StoryKey], Option<&str>),
    reading: &Reading<'_>,
) -> String {
    let named = |markup: &str| match (drawing, element, reading.pictures) {
        (Some(drawing), _, Some(first)) => {
            let scope = own_scope(source, drawing);
            let markup = MarkupText::of(markup)
                .map_or_else(|| markup.to_owned(), |markup| markup.declared(&scope));
            reading
                .media
                .shared_markup((source, first), drawing, &markup)
        }
        // An older picture stands as the file writes it.
        (None, Some(element), Some(first)) => {
            (reading.media).shared_markup((source, first), element, markup)
        }
        _ => markup.to_owned(),
    };
    let Some(shell) = shell.filter(|_| !reading.first) else {
        return named(markup);
    };
    let key = |story: &StoryKey| {
        let known = story
            .element()
            .and_then(|node| reading.stories.get(&node).cloned());
        if known.is_none() {
            reading.unknown.borrow_mut().push(*story);
        }
        known
    };
    let keys: Vec<Option<String>> = stories.iter().map(key).collect();
    match keys.into_iter().collect::<Option<Vec<String>>>() {
        Some(keys) => keyed_object(&keys, &named(shell)),
        None => markup.to_owned(),
    }
}

/// The namespaces of the prefixes at the element `node` of `source` that the root element of its
/// part does not declare: a copy has the same root elements.
fn own_scope(source: &SourceDocument, node: NodeKey) -> Vec<(String, String)> {
    let part = source.part_of(node);
    let Ok(root) = part.root_element() else {
        return Vec::new();
    };
    let everywhere = part.namespaces_in_scope(root);
    let mut own = part.namespaces_in_scope(node);
    own.retain(|(prefix, uri)| {
        !prefix.is_empty()
            && !everywhere
                .iter()
                .any(|known| (&known.0, &known.1) == (prefix, uri))
    });
    own
}

/// The marks of the characters of the text span `span` of `source`, as `reading` reads them.
fn span_marks(
    source: &SourceDocument,
    span: &TextSpan,
    chars: &[char],
    reading: &Reading<'_>,
) -> Marks {
    let plain = reading.plain;
    let mut marks: Marks = span
        .run
        .iter()
        .filter_map(|element| Some((element.name.clone(), element_value(element, plain)?)))
        .collect();
    for (key, mark) in [(INSERTED, &span.inserted), (DELETED, &span.deleted)] {
        if let Some(mark) = mark.as_ref().filter(|_| !plain) {
            marks.insert(
                key.to_owned(),
                revision_value(&reading.moves.stamp(mark), None),
            );
        }
    }
    if let Some(link) = &span.link {
        marks.insert(
            LINK.to_owned(),
            link_value(&link.target, link.tooltip.as_deref()),
        );
    }
    if let Some(field) = span.field.as_ref().filter(|field| reading.shares(field)) {
        marks.insert(FIELD.to_owned(), field.instruction.clone());
    }
    if let (Some(markup), [ch]) = (&span.object, chars)
        && !plain_object(markup, *ch)
    {
        let object = (
            markup.as_str(),
            span.stories.as_slice(),
            span.shell.as_deref(),
        );
        marks.insert(
            OBJECT.to_owned(),
            object_value((source, [span.drawing, span.element]), object, reading),
        );
    }
    marks
}

/// The properties of a paragraph as keys: its own by [`PARAGRAPH_KEY`] and its mark's by
/// [`MARK_KEY`], as `reading` reads them.
fn property_keys(
    own: &[PropertyElement],
    mark: &[PropertyElement],
    reading: &Reading<'_>,
) -> Marks {
    let keyed = |prefix: &str, elements: &[PropertyElement]| {
        elements
            .iter()
            .zip(halves_of(elements, reading))
            .filter_map(|(element, half)| {
                if let Some((name, value)) = half {
                    return Some((format!("{prefix}{name}"), value));
                }
                let mut value = element_value(element, reading.plain)?;
                if element.name.ends_with(SECTION) {
                    value = without_own_margins(&value, reading.margins);
                }
                Some((format!("{prefix}{}", element.name), value))
            })
            .collect::<Vec<_>>()
    };
    keyed(PARAGRAPH_KEY, own)
        .into_iter()
        .chain(keyed(MARK_KEY, mark))
        .collect()
}

/// The floating drawings of the elements `elements` of `source` as properties of their paragraph,
/// each with the tracked changes that inserted and deleted it. One without an ID yet is left out,
/// and `reading` keeps it.
fn floating_keys(
    source: &SourceDocument,
    elements: &ParagraphElements,
    reading: &Reading<'_>,
) -> Marks {
    let mut found = Marks::new();
    if reading.pictures.is_none() {
        return found;
    }
    for object in &elements.floating {
        let key = reading.floating.get(&object.drawing);
        let key = key.map(|id| format!("{FLOATING_KEY}{id}"));
        // Two copies that let one drawing float at the same time leave it twice with one ID.
        let Some(key) = key.filter(|key| !found.contains_key(key)) else {
            reading.unnamed.borrow_mut().push(object.drawing);
            continue;
        };
        for (name, mark) in [
            (FLOATING_INSERTED, &object.inserted),
            (FLOATING_DELETED, &object.deleted),
        ] {
            if let Some(mark) = mark.as_ref().filter(|_| !reading.plain) {
                found.insert(
                    format!("{key}{name}"),
                    revision_value(&reading.moves.stamp(mark), None),
                );
            }
        }
        let markup = (
            object.xml.as_str(),
            object.stories.as_slice(),
            object.shell.as_deref(),
        );
        let value = object_value((source, [Some(object.drawing), None]), markup, reading);
        let id = key.strip_prefix(FLOATING_KEY).unwrap_or(&key);
        if let Some(members) = reading.groups.value(id) {
            found.insert(format!("{key}{FLOATING_MEMBERS}"), members);
        }
        found.insert(key, value);
    }
    found
}

/// The paragraph that the elements `elements` of `source` give, as `reading` reads them.
pub(crate) fn paragraph_of(
    source: &SourceDocument,
    elements: &ParagraphElements,
    reading: &Reading<'_>,
) -> Paragraph {
    let mut paragraph = Paragraph {
        id: None,
        runs: Vec::new(),
        properties: property_keys(&elements.properties, &elements.mark, reading),
    };
    paragraph
        .properties
        .extend(floating_keys(source, elements, reading));
    let text = elements.text.as_str();
    let mut at = 0;
    for span in &elements.spans {
        if span.range.start > at
            && let Some(gap) = text.get(at..span.range.start)
        {
            paragraph.push(gap.chars(), Marks::new());
        }
        if reading.first && is_note_mark(span) {
            at = at.max(span.range.end);
            continue;
        }
        let start = span.range.start.max(at);
        if let Some(piece) = text.get(start..span.range.end) {
            let chars: Vec<char> = piece.chars().collect();
            let marks = span_marks(source, span, &chars, reading);
            paragraph.push(chars, marks);
        }
        at = at.max(span.range.end);
    }
    if let Some(rest) = text.get(at..) {
        paragraph.push(rest.chars(), Marks::new());
    }
    paragraph
}

#[cfg(test)]
mod tests {
    use f_office::LinkTarget;

    use super::{link_of, link_value, plain_object, stands_for};

    #[test]
    fn a_letter_between_two_objects_stands_for_none() {
        let note = "footnote:3\u{1f}<w:footnoteReference/>";
        for (ch, value, wanted) in [
            ('\u{FFFC}', "<w:drawing><wp:inline/></w:drawing>", true),
            ('\u{FFFC}', note, true),
            ('\n', r#"<w:br w:type="page"/>"#, true),
            ('\t', "<w:ptab/>", true),
            ('\t', "<w:drawing/>", false),
            ('a', note, false),
            ('\u{FFFC}', "<w:cr/>", false),
        ] {
            assert_eq!(stands_for(ch, value), wanted, "{ch:?} {value}");
        }
    }

    #[test]
    fn a_link_mark_keeps_its_target_and_its_tip() {
        let external = LinkTarget::External("https://example.com/#a".to_owned());
        let value = link_value(&external, Some("tip"));
        assert_eq!(link_of(&value), Some((external, Some("tip".to_owned()))));
        let bookmark = LinkTarget::Bookmark("here".to_owned());
        assert_eq!(
            link_of(&link_value(&bookmark, None)),
            Some((bookmark, None))
        );
    }

    #[test]
    fn only_a_tab_and_a_break_without_attributes_are_plain() {
        assert!(plain_object("<w:tab/>", '\t'));
        assert!(plain_object("<w:br/>", '\n'));
        assert!(!plain_object(r#"<w:br w:type="page"/>"#, '\n'));
        assert!(!plain_object("<w:cr/>", '\n'));
        assert!(!plain_object("<w:tab/>", '\n'));
    }
}
