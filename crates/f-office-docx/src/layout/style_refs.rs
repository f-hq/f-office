//! `STYLEREF` fields: the text of the paragraphs and runs of each style on each page of the
//! body, and the text that a field in a header or footer takes from it.

use std::ops::Range;
use std::rc::Rc;

use crate::body::Sections;
use crate::body::{Content, Paragraph, ParagraphId, StyleRef};
use crate::numbering::{Label, ReferenceKind};
use crate::styles::Styles;

use super::{Layout, SectionLayout, decisions};

/// What a `STYLEREF` field without a name shows.
const NO_STYLE_NAME: &str = "Error! No style name given.";

/// What a `STYLEREF` field shows when no text of the body has its style.
const NO_STYLED_TEXT: &str = "Error! No text of specified style in document.";

/// The text of one paragraph of the body, by style.
#[derive(Debug, Default)]
struct Styled {
    /// The paragraph style ID.
    style: Option<String>,
    /// The text of the paragraph.
    text: String,
    /// The character style ID and the text of each stretch of runs with one.
    runs: Vec<(String, String)>,
    /// The paragraph's number in its list, at its own level.
    number: Option<i64>,
    /// The paragraph number that a `STYLEREF` field with `\n` shows: the rendered pattern of
    /// the paragraph's level without trailing periods, as for a `REF` field with `\n`.
    pattern: Option<String>,
}

impl Styled {
    /// The text that a `STYLEREF` field of the style `id` takes from the paragraph: its text
    /// when it has that paragraph style, else the text of its first stretch of runs of that
    /// character style without the spaces around it; `None` when it has neither.
    fn text_of(&self, id: &str) -> Option<&str> {
        if self.style.as_deref() == Some(id) {
            return Some(self.text.as_str());
        }
        self.runs
            .iter()
            .find(|(style, _)| style == id)
            .map(|(_, text)| text.trim_matches([' ', '\u{a0}']))
    }
}

/// The styled text of the body, with the pages that each paragraph has lines on.
#[derive(Debug, Default)]
pub(super) struct StyledPages {
    paragraphs: Vec<Styled>,
    /// The page index and the paragraph index of each paragraph on each of its pages, in the
    /// order of the body.
    pages: Vec<(usize, usize)>,
}

impl StyledPages {
    /// The text that a `STYLEREF` field shows on page `page`: the text of the paragraph that
    /// [`Self::find`] finds, or with `\n` its paragraph number, which is 0 when the paragraph
    /// has no list number. None keeps the stored result: also a list number whose pattern
    /// gives no text.
    fn text(&self, styles: &Styles, field: &StyleRef, page: usize) -> Option<String> {
        let (index, text) = self.find(styles, field, page)?;
        if field.number {
            let paragraph = self.paragraphs.get(index)?;
            return match paragraph.number {
                None => Some("0".to_owned()),
                Some(_) => paragraph.pattern.clone(),
            };
        }
        Some(text.to_owned())
    }

    /// The paragraph that a `STYLEREF` field finds on page `page`, by its index, with its text
    /// of the style: the first text of the style on the page, or the last one with `\l`, or
    /// else the last one before the page, or else the first one after it.
    fn find(&self, styles: &Styles, field: &StyleRef, page: usize) -> Option<(usize, &str)> {
        let id = styles.id_in_field(field.style.as_deref()?)?;
        let found = |index: usize| -> Option<(usize, &str)> {
            Some((index, self.paragraphs.get(index)?.text_of(id)?))
        };
        let on = |p: &&(usize, usize), wanted: fn(usize, usize) -> bool| wanted(p.0, page);
        let mut here = self
            .pages
            .iter()
            .filter(|p| on(p, |a, b| a == b))
            .filter_map(|p| found(p.1));
        let first = if field.last {
            here.next_back()
        } else {
            here.next()
        };
        first
            .or_else(|| {
                self.pages
                    .iter()
                    .rev()
                    .filter(|p| on(p, |a, b| a < b))
                    .find_map(|p| found(p.1))
            })
            .or_else(|| {
                self.pages
                    .iter()
                    .filter(|p| on(p, |a, b| a > b))
                    .find_map(|p| found(p.1))
            })
    }

    /// The entries of the pages in `pages` whose paragraphs a header or footer can show, by
    /// `keys`, with their pages, in the order of the body.
    fn shown_on<'s>(
        &'s self,
        keys: &'s StoryStyles,
        pages: Range<usize>,
    ) -> impl Iterator<Item = (usize, Shown<'s>)> {
        self.pages
            .iter()
            .filter(move |(page, _)| pages.contains(page))
            .filter_map(|&(page, index)| Some((page, keys.shown(self.paragraphs.get(index)?)?)))
    }

    /// Whether the headers and footers of every page show with `reflowed` what they show with
    /// this styled text, which `reflowed` replaces from page `first` of the whole document: the
    /// styled text that a reflow recorded on the pages that it laid out from there, from
    /// `first` to `new_end`, in place of the pages from `first` to `old_end` (to the end when
    /// `None`). It holds when the paragraphs that `keys` can show stand on the same pages with
    /// the same text, and the pages that the reflow moved hold none of them. What the reflow
    /// recorded on the page where it found the layout as it was counts for none of its pages.
    pub(super) fn shows_as(
        &self,
        reflowed: &Self,
        keys: &StoryStyles,
        first: usize,
        (old_end, new_end): (Option<usize>, usize),
    ) -> bool {
        let replaced = first..old_end.unwrap_or(usize::MAX);
        self.shown_on(keys, replaced)
            .eq(reflowed.shown_on(keys, first..new_end))
            && old_end.is_none_or(|end| {
                end == new_end || self.shown_on(keys, end..usize::MAX).next().is_none()
            })
    }

    /// The chapter number on page `page`: the number of the first numbered paragraph of the
    /// heading style of `level` on the page, or else of the last one before it.
    fn chapter(&self, styles: &Styles, level: u8, page: usize) -> Option<i64> {
        let name = format!("heading {level}");
        let id = styles.id_of(&name);
        let number = |p: &(usize, usize)| {
            let paragraph = self.paragraphs.get(p.1)?;
            paragraph
                .number
                .filter(|_| paragraph.style.as_deref() == Some(id))
        };
        self.pages
            .iter()
            .filter(|p| p.0 == page)
            .find_map(number)
            .or_else(|| {
                self.pages
                    .iter()
                    .rev()
                    .filter(|p| p.0 < page)
                    .find_map(number)
            })
    }
}

/// The styles whose text the headers and footers of a document can show, by their IDs: the
/// styles that their `STYLEREF` fields name, and the heading styles whose numbers start the page
/// numbers of a section with chapter numbers.
#[derive(Debug, Default)]
pub(super) struct StoryStyles {
    /// The styles that the `STYLEREF` fields of the headers and footers name.
    texts: Vec<String>,
    /// The heading styles of the chapter numbers of the sections.
    chapters: Vec<String>,
    /// The default paragraph style, which a paragraph that names no style has.
    default: Option<String>,
}

impl StoryStyles {
    /// The styles whose text the headers and footers of `sections` can show.
    pub(super) fn of(sections: &Sections<SectionLayout>, styles: &Styles) -> Self {
        let mut keys = Self {
            default: styles.default_paragraph_style().map(str::to_owned),
            ..Self::default()
        };
        let add = |ids: &mut Vec<String>, id: &str| {
            if !ids.iter().any(|known| known == id) {
                ids.push(id.to_owned());
            }
        };
        for layout in sections {
            let stories = [&layout.headers, &layout.footers]
                .into_iter()
                .flat_map(|stories| [&stories.default, &stories.first, &stories.even])
                .flatten();
            for story in stories {
                for name in crate::body::named_styles(&story.blocks) {
                    if let Some(id) = styles.id_in_field(&name) {
                        add(&mut keys.texts, id);
                    }
                }
            }
            if let Some(chapter) = layout.section.chapter {
                let name = format!("heading {}", chapter.level);
                add(&mut keys.chapters, styles.id_of(&name));
            }
        }
        keys
    }

    /// Whether a header or footer can show text or the number of `paragraph`: its style, the
    /// style of its mark or of one of its runs is one that a `STYLEREF` field names, or its
    /// style is the heading style of a chapter number.
    pub(super) fn show(&self, paragraph: &Paragraph) -> bool {
        let named = |style: Option<&str>| {
            style.is_some_and(|style| self.texts.iter().any(|id| id == style))
        };
        let style = paragraph.props.style.as_deref().or(self.default.as_deref());
        named(style)
            || named(paragraph.props.mark_style.as_deref())
            || paragraph.runs.iter().any(|run| named(run.style.as_deref()))
            || style.is_some_and(|style| self.chapters.iter().any(|id| id == style))
    }

    /// What a header or footer can show of `styled`: the text that a `STYLEREF` field of each
    /// style that it names takes from it ([`Styled::text_of`]), with its number, when one
    /// takes any; else the number of a chapter heading; `None` when it shows nothing of it.
    fn shown<'s>(&self, styled: &'s Styled) -> Option<Shown<'s>> {
        let texts: Vec<Option<&str>> = self.texts.iter().map(|id| styled.text_of(id)).collect();
        if texts.iter().any(Option::is_some) {
            return Some(Shown::Text {
                texts,
                number: styled.number,
                pattern: styled.pattern.as_deref(),
            });
        }
        let style = styled.style.as_deref();
        self.chapters
            .iter()
            .any(|id| style == Some(id.as_str()))
            .then_some(Shown::Chapter(style, styled.number))
    }
}

/// What a header or footer can show of a paragraph of the body besides its number, kept from one
/// layout of the paragraph to the next ([`Layout::story_shown`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StoryShown {
    /// The paragraph's style.
    style: Option<String>,
    /// The text that a `STYLEREF` field of each of the **story styles** takes from it.
    texts: Vec<Option<String>>,
}

/// What a header or footer can show of a paragraph ([`StoryStyles::shown`]).
#[derive(Debug, PartialEq)]
enum Shown<'s> {
    /// The paragraph's style or that of one of its runs is one that a `STYLEREF` field names:
    /// the text that a field of each style of the **story styles** takes from it, and its
    /// number and the pattern of its number, which a field with `\n` shows.
    Text {
        texts: Vec<Option<&'s str>>,
        number: Option<i64>,
        pattern: Option<&'s str>,
    },
    /// The paragraph is a chapter heading of this style and number.
    Chapter(Option<&'s str>, Option<i64>),
}

/// Appends `text` of character style `style` to `runs`, joining it onto the previous stretch
/// when `previous` carried the same style.
fn push_styled_run(
    runs: &mut Vec<(String, String)>,
    previous: Option<&str>,
    style: &str,
    text: &str,
) {
    match runs.last_mut() {
        Some((last, joined)) if last == style && previous == Some(style) => {
            joined.push_str(text);
        }
        _ => runs.push((style.to_owned(), text.to_owned())),
    }
}

/// The text of a paragraph and of its runs with a character style, with `field_text` giving
/// the text of each field that the layout computes, as the paragraph's own lines show it.
fn styled(paragraph: &Paragraph, field_text: impl Fn(&Content) -> String) -> Styled {
    let mut out = Styled {
        style: paragraph.props.style.clone(),
        ..Styled::default()
    };
    // The character style of the last run with text. Text of another style, or of none, ends
    // a stretch.
    let mut previous: Option<&str> = None;
    for run in &paragraph.runs {
        let mut text = String::new();
        for content in &run.content {
            push_text(&mut text, content, &field_text);
        }
        out.text.push_str(&text);
        if let Some(style) = run.style.as_deref() {
            push_styled_run(&mut out.runs, previous, style, &text);
        }
        if !text.is_empty() || run.style.is_some() {
            previous = run.style.as_deref();
        }
    }
    // A paragraph mark carrying a character style (`w:pPr/w:rPr/w:rStyle`) behaves as a
    // trailing line break (`\n`) of that character style on a normal paragraph, or as an empty
    // section-break character (`""`) when the paragraph carries `<w:sectPr>`, joining a
    // contiguous trailing run of the same style or forming its own stretch.
    if let Some(style) = paragraph.props.mark_style.as_deref() {
        let mark = if paragraph.props.internal.ends_section() {
            ""
        } else {
            "\n"
        };
        push_styled_run(&mut out.runs, previous, style, mark);
    }
    out
}

/// Adds to `text` what a `STYLEREF` field shows of one piece of a paragraph's content: its
/// text, the text of a field that the layout computes, a tab character for a tab and a line
/// feed for a line break, which the field's text keeps as a tab and a break. Positional tabs,
/// page and column breaks, check boxes, note references, pictures, drawings, equation marks and
/// the codes and marks of fields, bookmarks and comments add nothing.
fn push_text(text: &mut String, content: &Content, field_text: &impl Fn(&Content) -> String) {
    match content {
        Content::Text(piece) => text.push_str(piece),
        Content::Tab => text.push('\t'),
        Content::LineBreak | Content::ClearingBreak => text.push('\n'),
        Content::PageNumber
        | Content::PageCount
        | Content::Date(_)
        | Content::DocProperty(_)
        | Content::FileName(_)
        | Content::StyleRef(_)
        | Content::PageRef(_)
        | Content::NumberRef(_)
        | Content::If(_) => text.push_str(&field_text(content)),
        _ => {}
    }
}

impl Layout<'_> {
    /// Notes that a paragraph of the body, with the label of its list number, has a line on
    /// the page being filled.
    pub(super) fn note_styled(&mut self, paragraph: &Paragraph, label: Option<&Label>) {
        let number = label.map(|label| label.value);
        let page = self.first_page + self.output.pages.len();
        if let (Some(chapter), Some(number)) = (self.section.chapter, number) {
            let name = format!("heading {}", chapter.level);
            if paragraph.props.style.as_deref() == Some(self.styles.id_of(&name)) {
                self.output.chapter_number = Some(number);
            }
        }
        // The record is taken out while the text of the paragraph's computed fields is
        // computed, which reads the layout, and put back after.
        if let Some(mut record) = self.output.styled.take() {
            record.note(paragraph, page, || Styled {
                number,
                pattern: label
                    .and_then(|label| label.reference.reference(ReferenceKind::Pattern, None)),
                ..self.styled_text(paragraph)
            });
            self.output.styled = Some(record);
        }
    }

    /// The text of `paragraph` by style, without its number, a paragraph that names no style
    /// with the default one.
    fn styled_text(&self, paragraph: &Paragraph) -> Styled {
        let default = self.styles.default_paragraph_style();
        let dates = || {
            let (_, run) = self
                .styles
                .paragraph(paragraph.props.style.as_deref(), None);
            run.lang.as_deref().map(crate::dates::DateLanguage::of_tag)
        };
        Styled {
            style: (paragraph.props.style.as_deref().or(default)).map(str::to_owned),
            ..styled(paragraph, |content| self.field_text(content, dates()))
        }
    }

    /// What a header or footer can show of `paragraph` besides its number; none when it can
    /// show nothing of it ([`StoryStyles::show`]).
    pub(super) fn story_shown(&self, paragraph: &Paragraph) -> Option<Box<StoryShown>> {
        let keys = self.story_styles();
        keys.show(paragraph).then(|| {
            let styled = self.styled_text(paragraph);
            let text_of = |id: &String| styled.text_of(id).map(str::to_owned);
            Box::new(StoryShown {
                texts: keys.texts.iter().map(text_of).collect(),
                style: styled.style,
            })
        })
    }

    /// Gives the headers and footers of a reflow's pages the shown styled text `shown`, the
    /// styled text of the pages that the headers and footers of the cached pages show, and says
    /// whether it holds for them: whether they show with it what they show with the styled text
    /// that the reflow recorded on its pages, from page `first` of the whole document to
    /// `new_end`, in place of the cached pages from `first` to `old_end` (to the end when
    /// `None`). Then every header and footer of the document shows what it showed.
    pub(super) fn take_shown_styles(
        &mut self,
        shown: super::HeaderStyles,
        first: usize,
        ends: (Option<usize>, usize),
    ) -> bool {
        let reflowed = self.output.styled.take().map(Record::finish);
        let holds = match (&shown.0, &reflowed) {
            (Some(shown), Some(reflowed)) => {
                shown.shows_as(reflowed, self.story_styles(), first, ends)
            }
            (None, None) => true,
            _ => false,
        };
        self.output.style_pages = shown.0;
        holds
    }

    /// The styles whose text the headers and footers of the layout's sections can show.
    pub(super) fn story_styles(&self) -> &StoryStyles {
        self.story_styles
            .get_or_init(|| StoryStyles::of(&self.sections, self.styles))
    }

    /// The chapter number that page numbers start with: in a header or footer, the number of
    /// the chapter heading of its page, and in the body, the number of the last chapter
    /// heading so far. `None` when the section has no chapter numbers or no numbered chapter
    /// heading is found.
    pub(super) fn chapter_prefix(&self) -> Option<String> {
        let chapter = self.section.chapter?;
        let number = match &self.style_page {
            Some((pages, page)) => pages.chapter(self.styles, chapter.level, *page),
            None => self.output.chapter_number,
        }?;
        Some(format!("{number}{}", chapter.separator.char()))
    }

    /// The text of a `STYLEREF` field in a header or footer, or its stored result elsewhere or
    /// when no text of the style is found. Where the quirks say so, a no-break space of the
    /// text taken from the page shows as a plain space, and the spaces at the end of a
    /// paragraph's text are left out.
    pub(super) fn style_ref_text(&self, field: &StyleRef) -> String {
        let found = self
            .style_page
            .as_ref()
            .filter(|_| !field.keeps_stored)
            .and_then(|(pages, page)| pages.text(self.styles, field, *page));
        found.map_or_else(
            || field.stored.clone(),
            |text| decisions::style_ref_text(&text),
        )
    }

    /// The error text that a `STYLEREF` field in a header or footer shows, and `None` where it
    /// finds a paragraph or a run of its style, also one without shown text. A field without a
    /// name says so. A name that the styles part does not hold asks for the style, and a style
    /// that no text of the body and its tables has gives the third text. A heading level names a
    /// built-in style, which no document lacks. Text in a text box, a footnote or the header
    /// itself does not count.
    pub(super) fn style_ref_error(&self, field: &StyleRef) -> Option<String> {
        let (pages, page) = self.style_page.as_ref()?;
        let Some(name) = field.style.as_deref() else {
            return Some(NO_STYLE_NAME.to_owned());
        };
        if pages.find(self.styles, field, *page).is_some() {
            return None;
        }
        Some(if self.styles.holds_named(name) {
            NO_STYLED_TEXT.to_owned()
        } else {
            format!(
                "Error! Use the Home tab to apply {name} to the text that you want to appear here."
            )
        })
    }

    /// Takes the record of styled text back to `record` and the number of the last chapter
    /// heading back to `chapter_number`, which a mark noted before a trial. The paragraphs of a
    /// trial that the layout takes back then leave no entry and no chapter number on the page
    /// that their lines left, so a header's `STYLEREF` field and a page number with its chapter
    /// show only what stays on the page.
    pub(super) fn back_to_styled(
        &mut self,
        record: Option<RecordMark>,
        chapter_number: Option<i64>,
    ) {
        if let (Some(kept), Some(record)) = (self.output.styled.as_mut(), record) {
            kept.rewind(record);
        }
        self.output.chapter_number = chapter_number;
    }
}

/// The record of styled text that a body layout keeps while it fills its pages.
#[derive(Debug, Default)]
pub(super) struct Record {
    styled: StyledPages,
    /// The paragraph whose lines are being placed, by its ID, to know a paragraph that goes on
    /// to the next page. A copy of the paragraph is the same paragraph, and another paragraph
    /// in the place in memory of a dropped copy is not.
    current: Option<ParagraphId>,
}

impl Record {
    /// Notes that a line of `paragraph` stands on page `page`. The paragraph whose lines the
    /// record noted last gets the page in its entry; another paragraph gets an entry of its
    /// own, which `entry` makes.
    fn note(&mut self, paragraph: &Paragraph, page: usize, entry: impl FnOnce() -> Styled) {
        let index = match self.styled.pages.last() {
            Some(&(_, last)) if self.current == Some(paragraph.id) => last,
            _ => {
                self.current = Some(paragraph.id);
                self.styled.paragraphs.push(entry());
                self.styled.paragraphs.len() - 1
            }
        };
        if self.styled.pages.last() != Some(&(page, index)) {
            self.styled.pages.push((page, index));
        }
    }

    /// What the record holds now, for a mark of the layout.
    pub(super) fn mark(&self) -> RecordMark {
        RecordMark {
            paragraphs: self.styled.paragraphs.len(),
            pages: self.styled.pages.len(),
            current: self.current,
        }
    }

    /// Forgets what the record noted after `mark`, as a trial that the layout takes back noted
    /// it. The record only adds entries to its two lists and changes none, so their lengths
    /// and the paragraph whose lines it placed last give back what it held.
    pub(super) fn rewind(&mut self, mark: RecordMark) {
        self.styled.paragraphs.truncate(mark.paragraphs);
        self.styled.pages.truncate(mark.pages);
        self.current = mark.current;
    }

    pub(super) fn finish(self) -> Rc<StyledPages> {
        Rc::new(self.styled)
    }
}

/// What the record of styled text held at a mark of the layout: the lengths of its two lists
/// and the paragraph whose lines it placed last ([`Record::mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RecordMark {
    paragraphs: usize,
    pages: usize,
    current: Option<ParagraphId>,
}

#[cfg(test)]
mod tests {
    use f_office_xml::{Document, Limits};

    use super::{Record, StoryStyles, Styled, StyledPages};
    use crate::body::Paragraph;
    use crate::layout::testing::{
        find_all, lay_out_with_header, on_base, on_base_with, pass_with, with_layout,
    };
    use crate::ns::W;
    use crate::numbering::Numbering;
    use crate::quirks::{StyleRefNoBreakSpace, StyleRefTrailingSpaces};
    use crate::reader::PartReader;
    use crate::styles::Styles;
    use crate::testing::WordParts as _;

    #[test]
    fn finds_the_chapter_heading_on_a_page_or_before_it() {
        let xml = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/></w:style></w:styles>"#
        );
        let doc = Document::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let styles = Styles::read(&mut PartReader::new(&doc), doc.root().unwrap());
        let paragraph = |style: &str, number| Styled {
            style: Some(style.into()),
            number,
            ..Styled::default()
        };
        // Chapter 1 on page 0, a numbered paragraph of another style on page 1, chapter 2 on
        // page 2, and an unnumbered heading on pages 2 and 3.
        let pages = StyledPages {
            paragraphs: vec![
                paragraph("H1", Some(1)),
                paragraph("Body", Some(7)),
                paragraph("H1", Some(2)),
                paragraph("H1", None),
            ],
            pages: vec![(0, 0), (1, 1), (2, 2), (2, 3), (3, 3)],
        };
        let chapters: Vec<Option<i64>> =
            (0..4).map(|page| pages.chapter(&styles, 1, page)).collect();
        assert_eq!(chapters, [Some(1), Some(1), Some(2), Some(2)]);
        assert_eq!(pages.chapter(&styles, 2, 2), None);
    }

    /// A reflow shows in the headers what they showed when a heading's text changes outside the
    /// stretch of the character style that a header's field names, and not when that stretch
    /// changes or the heading moves to another page. What the reflow noted on the page where it
    /// found the old layout counts for none of its pages.
    #[test]
    fn a_reflow_shows_what_the_headers_showed_while_the_named_stretches_stay() {
        let keys = StoryStyles {
            texts: vec!["Number".into()],
            ..StoryStyles::default()
        };
        let heading = |text: &str, number: &str| Styled {
            style: Some("Heading".into()),
            text: text.into(),
            runs: vec![("Number".into(), number.into())],
            ..Styled::default()
        };
        let body = || Styled {
            text: "Body".into(),
            ..Styled::default()
        };
        // Headings on pages 0 and 2, and a paragraph of body text on page 1.
        let old = StyledPages {
            paragraphs: vec![heading("1 One", "1"), body(), heading("2 Two", "2")],
            pages: vec![(0, 0), (1, 1), (2, 2)],
        };
        // A reflow of page 2, which found the old layout at page 3, where it noted a heading.
        let reflow = |text: &str, number: &str| StyledPages {
            paragraphs: vec![heading(text, number), heading("3 Three", "3")],
            pages: vec![(2, 0), (3, 1)],
        };
        let page_2 = (Some(3), 3);
        assert!(old.shows_as(&reflow("2 Two, typed", "2"), &keys, 2, page_2));
        assert!(!old.shows_as(&reflow("4 Two", "4"), &keys, 2, page_2));
        // A reflow of pages 1 and 2 into one page, which moves the heading of page 2.
        let moved = StyledPages {
            paragraphs: vec![body(), heading("2 Two", "2")],
            pages: vec![(1, 0), (1, 1)],
        };
        assert!(!old.shows_as(&moved, &keys, 1, (Some(3), 2)));
    }

    #[test]
    fn gives_another_paragraph_in_the_place_of_the_last_one_an_entry_of_its_own() {
        let mut record = Record::default();
        // One place in memory holds a paragraph and then another one, as when the layout drops
        // the copy of an endnote and the copy of the next endnote takes its place.
        let mut place = Paragraph::empty();
        record.note(&place, 0, Styled::default);
        record.note(&place, 1, Styled::default);
        place = Paragraph::empty();
        record.note(&place, 1, Styled::default);
        assert_eq!(record.styled.paragraphs.len(), 2);
        assert_eq!(record.styled.pages, [(0, 0), (1, 0), (1, 1)]);
    }

    #[test]
    fn forgets_at_a_rewind_what_a_trial_noted_and_which_paragraph_it_placed_last() {
        let (text, heading) = (Paragraph::empty(), Paragraph::empty());
        let mut record = Record::default();
        record.note(&text, 0, Styled::default);
        // A trial places the heading on page 0, and the layout takes it back and places it on
        // page 1, as a chain of kept paragraphs and rows does when its rows do not fit.
        let mark = record.mark();
        record.note(&heading, 0, Styled::default);
        record.rewind(mark);
        record.note(&heading, 1, Styled::default);
        assert_eq!(record.styled.paragraphs.len(), 2);
        assert_eq!(record.styled.pages, [(0, 0), (1, 1)]);
    }

    #[test]
    fn a_rewind_of_the_layout_takes_back_the_styled_text_and_the_chapter_number_of_a_trial() {
        with_layout(|layout| {
            layout.output.styled = Some(Record::default());
            layout.note_styled(&Paragraph::empty(), None);
            let before = layout.output.styled.as_ref().map(Record::mark);
            let mark = layout.mark();
            // A trial places a chapter heading on the page, and the layout takes it back.
            layout.note_styled(&Paragraph::empty(), None);
            layout.output.chapter_number = Some(2);
            layout.rewind(&mark);
            assert_eq!(layout.output.styled.as_ref().map(Record::mark), before);
            assert_eq!(layout.output.chapter_number, None);
        });
    }

    #[test]
    fn takes_the_text_that_the_layout_gives_the_computed_fields_of_a_paragraph() {
        use crate::body::{Content, DocProperty, Run};
        let paragraph = Paragraph {
            runs: vec![Run {
                content: vec![
                    Content::Text("C1 ".into()),
                    Content::DocProperty(Box::new(DocProperty {
                        name: "P".into(),
                        picture: None,
                        code: None,
                        stored: "P1".into(),
                    })),
                    Content::Text(" ".into()),
                    Content::PageNumber,
                    Content::Text(" C2".into()),
                ],
                ..Run::default()
            }],
            ..Paragraph::empty()
        };
        with_layout(|layout| {
            layout.output.styled = Some(Record::default());
            layout.note_styled(&paragraph, None);
            let record = layout.output.styled.take().unwrap();
            // The property that the document lacks shows its stored result, and the page
            // number shows the number of the page that the paragraph is on.
            assert_eq!(record.styled.paragraphs[0].text, "C1 P1 1 C2");
        });
    }

    #[test]
    fn gives_a_tab_for_a_tab_and_a_break_for_a_line_break_and_nothing_for_a_positional_tab() {
        use crate::body::{Content, Run};
        let content = vec![
            Content::Text("A".into()),
            Content::Tab,
            Content::Text("B".into()),
            Content::PositionTab {
                kind: crate::props::TabKind::Right,
                leader: None,
            },
            Content::Text("C".into()),
            Content::LineBreak,
            Content::Text("D".into()),
            Content::ColumnBreak,
            Content::Bookmark("x".into()),
            Content::Text("E".into()),
        ];
        let paragraph = Paragraph {
            runs: vec![Run {
                content,
                ..Run::default()
            }],
            ..Paragraph::empty()
        };
        let styled = super::styled(&paragraph, |_| String::new());
        assert_eq!(styled.text, "A\tBC\nDE");
    }

    #[test]
    fn leaves_out_the_spaces_around_text_of_a_character_style() {
        let xml = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Number"><w:name w:val="Number"/></w:style></w:styles>"#
        );
        let doc = Document::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let styles = Styles::read(&mut PartReader::new(&doc), doc.root().unwrap());
        let pages = StyledPages {
            paragraphs: vec![Styled {
                text: " 25.\tWord".into(),
                runs: vec![("Number".into(), " 25\u{a0}".into())],
                ..Styled::default()
            }],
            pages: vec![(0, 0)],
        };
        let field = crate::body::StyleRef {
            style: Some("Number".into()),
            ..crate::body::StyleRef::default()
        };
        assert_eq!(pages.text(&styles, &field, 0).as_deref(), Some("25"));
    }

    #[test]
    fn gives_the_paragraph_number_zero_to_a_paragraph_without_a_list_number() {
        let xml = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Number"><w:name w:val="Number"/></w:style></w:styles>"#
        );
        let doc = Document::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let styles = Styles::read(&mut PartReader::new(&doc), doc.root().unwrap());
        let paragraph = |number, pattern: Option<&str>| Styled {
            text: "3.\tWord".into(),
            runs: vec![("Number".into(), "3".into())],
            number,
            pattern: pattern.map(Into::into),
            ..Styled::default()
        };
        let field = crate::body::StyleRef {
            style: Some("Number".into()),
            number: true,
            stored: "1".into(),
            ..crate::body::StyleRef::default()
        };
        // A typed number: the field gives 0.
        let pages = StyledPages {
            paragraphs: vec![paragraph(None, None)],
            pages: vec![(0, 0)],
        };
        assert_eq!(pages.text(&styles, &field, 0).as_deref(), Some("0"));
        // A list number gives the pattern of its level.
        let pages = StyledPages {
            paragraphs: vec![paragraph(Some(5), Some("3.5"))],
            pages: vec![(0, 0)],
        };
        assert_eq!(pages.text(&styles, &field, 0).as_deref(), Some("3.5"));
        // A pattern without text keeps the stored result, which the caller shows for none.
        let pages = StyledPages {
            paragraphs: vec![paragraph(Some(5), None)],
            pages: vec![(0, 0)],
        };
        assert_eq!(pages.text(&styles, &field, 0), None);
        // Without `\n`, the text of the style.
        let field = crate::body::StyleRef {
            number: false,
            ..field
        };
        assert_eq!(pages.text(&styles, &field, 0).as_deref(), Some("3"));
    }

    #[test]
    fn ends_a_stretch_of_a_character_style_at_other_text() {
        let run = |style: Option<&str>, text: &str| crate::body::Run {
            style: style.map(Into::into),
            content: vec![crate::body::Content::Text(text.into())],
            ..crate::body::Run::default()
        };
        let paragraph = Paragraph {
            runs: vec![
                run(Some("Number"), "31"),
                run(None, ". Other text "),
                run(Some("Number"), "6"),
                run(Some("Number"), ".18"),
            ],
            ..Paragraph::empty()
        };
        let styled = super::styled(&paragraph, |_| String::new());
        let runs: Vec<&str> = styled.runs.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(runs, ["31", "6.18"]);
    }

    #[test]
    fn a_header_page_number_takes_the_chapter_of_its_page_without_a_styleref_field() {
        // "heading 1" is numbered with list 2, and the page holds chapters 1 and 2. The section
        // numbers its pages with chapters, and its header holds only a page number, which takes
        // the first chapter heading of its page from the styled text of the page: "1-1", where
        // a page number in the body takes the last chapter heading so far.
        let style = r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr></w:style>"#;
        let heading = |text: &str| {
            format!(
                r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
            )
        };
        let body = format!(
            r#"{}{}<w:sectPr><w:pgNumType w:chapStyle="1"/></w:sectPr>"#,
            heading("A"),
            heading("B")
        );
        let header =
            r#"<w:p><w:fldSimple w:instr=" PAGE "><w:r><w:t>9</w:t></w:r></w:fldSimple></w:p>"#;
        let numbering = format!(
            r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
        );
        let doc = Document::parse(numbering.as_bytes(), &Limits::default()).unwrap();
        let numbering = Numbering::read(
            &mut PartReader::new(&doc),
            doc.root().unwrap(),
            crate::reader::settings::ReaderSettings::base(),
        );
        let pass = pass_with(&body, (style, None), Some(header), numbering, on_base());
        let texts: Vec<String> = pass
            .list
            .pages()
            .iter()
            .flat_map(f_office_paint::Page::items)
            .filter_map(|item| match item {
                f_office_paint::Item::Glyphs(run) => Some(run.text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|text| text == "1-1"), "{texts:?}");
    }

    #[test]
    fn lays_out_the_tab_and_the_line_break_of_the_paragraph_that_a_header_field_shows() {
        // The header shows the paragraph of the style "Ref": "a", a tab, "b", a line break and
        // "c". As in the body, "b" stands at the first default tab stop, and "c" starts a
        // second line at the margin.
        let style =
            r#"<w:style w:type="paragraph" w:styleId="Ref"><w:name w:val="Ref"/></w:style>"#;
        let header = r#"<w:p><w:r><w:t>H</w:t></w:r><w:fldSimple w:instr=" STYLEREF Ref "><w:r><w:t>Z</w:t></w:r></w:fldSimple></w:p>"#;
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Ref"/></w:pPr><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t></w:r></w:p>"#;
        let list = lay_out_with_header(body, style, None, Some(header));
        // Each character once in the header and once in the body, the header's first.
        let places = |ch: char| {
            let mut found = find_all(&list, ch);
            found.sort_by_key(|&(page, _, y)| (page, y));
            assert_eq!(found.len(), 2, "{ch}");
            (found[0], found[1])
        };
        let ((_, h, h_y), (a, b, c)) = (
            find_all(&list, 'H')[0],
            (places('a'), places('b'), places('c')),
        );
        assert_eq!(find_all(&list, 'Z'), Vec::new());
        assert_eq!((a.0.2, b.0.2), (h_y, h_y));
        assert_eq!(b.0.1, b.1.1);
        assert_eq!((c.0.1, c.1.1), (h, a.1.1));
        assert!(c.0.2 > h_y);
        assert_eq!(c.0.2 - h_y, c.1.2 - a.1.2);
    }

    #[test]
    fn shows_a_no_break_space_of_the_page_s_text_as_a_plain_space_where_the_quirk_says_so() {
        // The header shows the paragraph of the style "Ref", whose two words a no-break space
        // joins. The body keeps its no-break space; the header shows a plain space.
        let style =
            r#"<w:style w:type="paragraph" w:styleId="Ref"><w:name w:val="Ref"/></w:style>"#;
        let header = r#"<w:p><w:fldSimple w:instr=" STYLEREF Ref "><w:r><w:t>Z</w:t></w:r></w:fldSimple></w:p>"#;
        let body =
            "<w:p><w:pPr><w:pStyle w:val=\"Ref\"/></w:pPr><w:r><w:t>a\u{a0}b</w:t></w:r></w:p>";
        let spaces = |rule| {
            let target = on_base_with(|p| p.with_variant(rule));
            let pass = pass_with(
                body,
                (style, None),
                Some(header),
                Numbering::default(),
                target,
            );
            (
                find_all(&pass.list, '\u{a0}').len(),
                find_all(&pass.list, 'b').len(),
            )
        };
        assert_eq!(spaces(StyleRefNoBreakSpace::Plain), (1, 2));
    }

    #[test]
    fn leaves_out_the_spaces_at_the_end_of_the_page_s_paragraph_where_the_quirk_says_so() {
        // The header shows the paragraph of the style "Ref", whose text ends in two spaces. The
        // body keeps them; the header leaves them out.
        let style =
            r#"<w:style w:type="paragraph" w:styleId="Ref"><w:name w:val="Ref"/></w:style>"#;
        let header = r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:fldSimple w:instr=" STYLEREF Ref "><w:r><w:t>Z</w:t></w:r></w:fldSimple></w:p>"#;
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Ref"/></w:pPr><w:r><w:t xml:space="preserve">ab  </w:t></w:r></w:p>"#;
        let glyphs = |rule| {
            let target = on_base_with(|p| p.with_variant(rule));
            let pass = pass_with(
                body,
                (style, None),
                Some(header),
                Numbering::default(),
                target,
            );
            (
                find_all(&pass.list, ' ').len(),
                find_all(&pass.list, 'b').len(),
            )
        };
        assert_eq!(glyphs(StyleRefTrailingSpaces::Dropped), (2, 2));
    }

    #[test]
    fn copies_paragraph_mark_character_style_as_line_break_in_styleref() {
        let style = r#"<w:style w:type="character" w:styleId="CharRef"><w:name w:val="CharRef"/></w:style>"#;
        let header = r#"<w:p><w:pPr><w:spacing w:before="240" w:after="240"/></w:pPr><w:fldSimple w:instr=" STYLEREF CharRef "><w:r><w:t>Z</w:t></w:r></w:fldSimple><w:r><w:t> AFTER</w:t></w:r></w:p>"#;
        let lay = |body: &str| {
            let pass = pass_with(
                body,
                (style, None),
                Some(header),
                Numbering::default(),
                on_base_with(Clone::clone),
            );
            (
                crate::layout::testing::find(&pass.list, 'A').2,
                crate::layout::testing::find(&pass.list, 'F').2,
            )
        };
        // Contiguous mark rStyle appends a soft line break: AFTER sits one line below Alpha.
        let (a1, f1) = lay(
            r#"<w:p><w:pPr><w:rPr><w:rStyle w:val="CharRef"/></w:rPr></w:pPr><w:r><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:t>Alpha</w:t></w:r></w:p>"#,
        );
        // Without mark rStyle, AFTER stays on the same baseline as Alpha.
        let (a2, f2) = lay(
            r#"<w:p><w:r><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:t>Alpha</w:t></w:r></w:p>"#,
        );
        // Non-contiguous mark rStyle (plain trailing run) does not append a break to the first stretch.
        let (a3, f3) = lay(
            r#"<w:p><w:pPr><w:rPr><w:rStyle w:val="CharRef"/></w:rPr></w:pPr><w:r><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:t>Alpha</w:t></w:r><w:r><w:t> tail</w:t></w:r></w:p>"#,
        );
        assert!(f1 > a1);
        assert_eq!(a2, f2);
        assert_eq!(a3, f3);
        // Mark-only paragraph matches STYLEREF with a single line break (ignoring later paragraphs).
        let mark_only = pass_with(
            r#"<w:p><w:pPr><w:rPr><w:rStyle w:val="CharRef"/></w:rPr></w:pPr><w:r><w:t>plain</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:t>Later</w:t></w:r></w:p>"#,
            (style, None),
            Some(header),
            Numbering::default(),
            on_base_with(Clone::clone),
        );
        assert_eq!(crate::layout::testing::find(&mark_only.list, 'F').2, f1);
        // A paragraph ending with <w:sectPr> ends in a section break rather than a paragraph mark,
        // so its mark rStyle matches as empty text without adding a line break.
        let (a4, f4) = lay(
            r#"<w:p><w:pPr><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:sectPr/></w:pPr><w:r><w:rPr><w:rStyle w:val="CharRef"/></w:rPr><w:t>Alpha</w:t></w:r></w:p>"#,
        );
        assert_eq!(a4, f4);
    }

    /// The text of the header `header` on the target, in a document of the styles `styles` and a
    /// body of the line "B1" and `body`.
    fn header_shows(header: &str, styles: &str, body: &str) -> String {
        let page = concat!(
            r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" "#,
            r#"w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#
        );
        let reference = crate::tests::HEADER_REFERENCE;
        let bytes = crate::testing::docx(&format!(
            "<w:p><w:r><w:t>B1</w:t></w:r></w:p>{body}<w:sectPr>{reference}{page}</w:sectPr>"
        ))
        .word_part("h1", "header", "h1.xml", "hdr", header)
        .word_part("st", "styles", "styles.xml", "styles", styles)
        .zip()
        .unwrap();
        let package =
            f_office_opc::Package::open(&bytes, &f_office_opc::Limits::default()).unwrap();
        let fonts = (
            &crate::layout::testing::Fake as &dyn crate::Fonts,
            &crate::ArtPictures::new(),
        );
        let list = crate::layout(&package, fonts, &crate::Options::default())
            .unwrap()
            .value;
        let top = f_office_units::Length::from_points(72).unwrap();
        list.pages()[0]
            .painted()
            .into_iter()
            .filter_map(|item| match item {
                f_office_paint::Painted::Glyphs(run) => Some(run),
                _ => None,
            })
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .filter(|glyph| glyph.y < top)
                    .filter_map(|glyph| run.glyph_text(glyph))
            })
            .collect()
    }

    /// The text that the header shows for the field code `code` with the stored result "Z9".
    fn header_text(code: &str, styles: &str, body: &str) -> String {
        let header = format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Z9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        );
        header_shows(&header, styles, body)
    }

    /// A paragraph style "Ref One", with a heading of level 1 whose ID no digit names.
    const REF_AND_HEADING: &str = r#"<w:style w:type="paragraph" w:styleId="RefOne"><w:name w:val="Ref One"/></w:style><w:style w:type="paragraph" w:styleId="Top"><w:name w:val="heading 1"/></w:style>"#;

    #[test]
    fn says_in_a_header_that_the_document_lacks_the_named_style() {
        let used = r#"<w:p><w:pPr><w:pStyle w:val="Top"/></w:pPr><w:r><w:t>S1</w:t></w:r></w:p>"#;
        let missing = |name: &str| {
            format!(
                "Error! Use the Home tab to apply {name} to the text that you want to appear here."
            )
        };
        for (code, name) in [
            (r#"STYLEREF "Nowhere""#, "Nowhere"),
            (r#"STYLEREF "Nowhere" \* MERGEFORMAT"#, "Nowhere"),
            (r#"STYLEREF "Nowhere" \n"#, "Nowhere"),
            (r#"STYLEREF "Nowhere" \l"#, "Nowhere"),
            (r#"STYLEREF "Nowhere" \w"#, "Nowhere"),
            ("STYLEREF \"\u{6807}\u{9898} 1\"", "\u{6807}\u{9898} 1"),
            ("STYLEREF \u{6807}\u{9898}1", "\u{6807}\u{9898}1"),
        ] {
            assert_eq!(
                header_text(code, REF_AND_HEADING, used),
                missing(name),
                "{code}"
            );
        }
        assert_eq!(
            header_text("STYLEREF", REF_AND_HEADING, used),
            "Error! No style name given."
        );
        // A built-in heading that the styles part lacks has no name there, but its level names
        // it.
        assert_eq!(
            header_text(r#"STYLEREF "heading 1""#, "", ""),
            missing("heading 1")
        );
        assert_eq!(header_text("STYLEREF 1", "", ""), super::NO_STYLED_TEXT);
    }

    #[test]
    fn says_in_a_header_that_no_text_has_the_named_style() {
        let one =
            |inner: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="RefOne"/></w:pPr>{inner}</w:p>"#);
        let named = r#"STYLEREF "Ref One""#;
        for code in [
            named,
            r#"STYLEREF "Ref One" \n"#,
            "STYLEREF 1",
            "STYLEREF 2",
        ] {
            assert_eq!(
                header_text(code, REF_AND_HEADING, ""),
                super::NO_STYLED_TEXT,
                "{code}"
            );
        }
        // Text in a table cell counts, and so does a paragraph without text, which shows nothing.
        let cell = format!(
            "<w:tbl><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl><w:p/>",
            one("<w:r><w:t>S1</w:t></w:r>")
        );
        assert_eq!(header_text(named, REF_AND_HEADING, &cell), "S1");
        assert_eq!(header_text(named, REF_AND_HEADING, &one("")), "");
        // The level of a heading finds the heading's text, whatever the style's ID.
        let heading =
            r#"<w:p><w:pPr><w:pStyle w:val="Top"/></w:pPr><w:r><w:t>S1</w:t></w:r></w:p>"#;
        assert_eq!(header_text("STYLEREF 1", REF_AND_HEADING, heading), "S1");
        // A form that is not written keeps the stored result where the text exists.
        let kept = r#"STYLEREF "Ref One" \r"#;
        let text = one("<w:r><w:t>S1</w:t></w:r>");
        assert_eq!(header_text(kept, REF_AND_HEADING, &text), "Z9");
    }

    #[test]
    fn finds_the_named_style_in_a_header_as_the_target_does() {
        let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="RefOne"><w:name w:val="Ref One"/><w:aliases w:val="Alias A,Alias B"/></w:style>"#;
        let one = |props: &str| {
            format!(
                r#"<w:p><w:pPr><w:pStyle w:val="RefOne"/>{props}</w:pPr><w:r><w:t>S1</w:t></w:r></w:p>"#
            )
        };
        // Its name, one alias of two, the name with one alias, and curly quotes.
        for code in [
            r#"STYLEREF "REF one""#,
            r#"STYLEREF "Alias A""#,
            r#"STYLEREF "Alias B""#,
            r#"STYLEREF "Ref One,Alias A""#,
            "STYLEREF \u{201C}Ref One\u{201D}",
        ] {
            assert_eq!(header_text(code, styles, &one("")), "S1", "{code}");
        }
        // The ID names nothing, and a name with a space needs quotes.
        for (code, name) in [("STYLEREF RefOne", "RefOne"), ("STYLEREF Ref One", "")] {
            let error = format!(
                "Error! Use the Home tab to apply {name} to the text that you want to appear here."
            );
            assert_eq!(header_text(code, styles, &one("")), error, "{code}");
        }
        // A paragraph in a frame counts, and one that names no style has the default style.
        let frame = r#"<w:framePr w:w="3000" w:wrap="around" w:vAnchor="text" w:hAnchor="margin" w:x="4000" w:y="600"/>"#;
        let named = r#"STYLEREF "Ref One""#;
        assert_eq!(header_text(named, styles, &one(frame)), "S1");
        assert_eq!(header_text("STYLEREF Normal", styles, ""), "B1");
    }

    /// The condition of an `IF` field reads the stored result of a field that finds no text.
    #[test]
    fn keeps_the_stored_result_in_the_code_of_an_if_field() {
        let nested = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> IF </w:instrText></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> STYLEREF "Ref One" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:instrText xml:space="preserve"> = "" "Y" "N" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Q</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
        let header = format!("<w:p>{nested}</w:p>");
        assert_eq!(header_shows(&header, REF_AND_HEADING, ""), "Y");
    }
}
