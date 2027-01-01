//! The stories besides the body in the pages' text of the last layout: the headers, the footers,
//! the notes and the texts of the text boxes. The session maps a position of the document's
//! source in one of them to the place of the pages' text that shows it and back, as it maps the
//! body's, so that the caret, the selection and the other people's carets show in every story.
//! A header or a footer shows its paragraphs on each page that it heads; the place on the page
//! of the person's last press in that story comes first.

use std::collections::HashMap;

use f_office::transaction::{Affinity, EditPosition, HeaderPages, NodeKey, SectionPlace, StoryKey};
use f_office_docx::{EditableLayoutEngine, TextLine, TextStory};

use super::{DocSession, body_place};

/// Points in one twip.
const POINTS_PER_TWIP: f64 = 1.0 / 20.0;

/// The room around the content of a page while the white space between the pages is hidden, in
/// points.
const PART_ROOM: f64 = 4.0;

/// The height that a page without content shows while the white space is hidden, in points.
const EMPTY_PART: f64 = 14.0;

/// What one page shows of its header and its footer (**Page margins**), which the chrome of the
/// header and the footer draws and a double click in a margin opens.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMargins {
    /// The height, in points down from the page's top, of the line under the header: the top
    /// margin, or the foot of the header's text where that reaches lower.
    pub header_line: f64,
    /// The height of the line over the footer: the page's height less the bottom margin, or the
    /// head of the footer's text where that reaches higher.
    pub footer_line: f64,
    /// The header that the page shows, none where it shows none.
    pub header: Option<StoryKey>,
    /// The footer that the page shows.
    pub footer: Option<StoryKey>,
    /// The pages of its section that the page is of, as the headers and the footers tell them
    /// apart.
    pub pages: HeaderPages,
    /// The section of the page's first paragraph of the body.
    pub section: Option<SectionPlace>,
    /// The first place of the body on the page.
    pub body_start: Option<EditPosition>,
    /// Whether the page's header comes from a section before the page's own (Word's Same as
    /// Previous).
    pub header_from_before: bool,
    /// Whether the page's footer comes from a section before the page's own.
    pub footer_from_before: bool,
    /// Whether the even pages have headers and footers of their own (Word's Different Odd &
    /// Even Pages).
    pub even_pages: bool,
}

impl PageMargins {
    /// The margin that the height `y`, in points down from the page's top, lies in: the header's
    /// above its line, the footer's below its line, and none in the body between.
    #[must_use]
    pub fn margin_at(&self, y: f64) -> Option<bool> {
        if y < self.header_line {
            Some(true)
        } else if y > self.footer_line {
            Some(false)
        } else {
            None
        }
    }

    /// The header (`header`) or the footer that the page shows, none where it shows none.
    #[must_use]
    pub const fn shown(&self, header: bool) -> Option<StoryKey> {
        if header { self.header } else { self.footer }
    }

    /// The label of the header (`header`) or of the footer as Word hangs it on its line: the
    /// pages that it shows on where the section or the document tells them apart, and the
    /// section in a document of more than one, such as `First Page Header -Section 2-`.
    #[must_use]
    pub fn label(&self, header: bool) -> MarginLabel {
        let pages = match self.pages {
            HeaderPages::First => MarginPages::First,
            HeaderPages::Even => MarginPages::Even,
            _ if self.even_pages => MarginPages::Odd,
            _ => MarginPages::Any,
        };
        MarginLabel {
            header,
            pages,
            section: self
                .section
                .filter(|section| section.count > 1)
                .map(|section| section.index + 1),
        }
    }
}

/// The pages that a label of a header or a footer names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarginPages {
    /// Every page of the section: `Header`.
    Any,
    /// The first page: `First Page Header`.
    First,
    /// The odd pages, while the even ones have their own: `Odd Page Header`.
    Odd,
    /// The even pages: `Even Page Header`.
    Even,
}

/// The label of a header or a footer on its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarginLabel {
    /// Whether it labels a header, and else a footer.
    pub header: bool,
    /// The pages that it names.
    pub pages: MarginPages,
    /// The number of the section, from 1, in a document of more than one.
    pub section: Option<usize>,
}

/// Where the paragraphs of the stories besides the body stand in the pages' text of one layout.
#[derive(Debug, Default)]
pub(super) struct StoryPlaces {
    /// For each paragraph of the source in a story besides the body, the paragraphs of the
    /// pages' text that show it, as their story and their index in it, in the order of the text.
    shown: HashMap<NodeKey, Vec<(TextStory, usize)>>,
}

impl StoryPlaces {
    /// The places of the stories besides the body in the layout of `engine`.
    pub(super) fn of(engine: &EditableLayoutEngine) -> Self {
        let source = engine.source();
        let mut shown: HashMap<NodeKey, Vec<(TextStory, usize)>> = HashMap::new();
        for (story, heads) in engine.text_map().story_heads() {
            if story == TextStory::Body {
                continue;
            }
            for (index, head) in heads.iter().enumerate() {
                if let Some(key) = source.source_paragraph(head) {
                    shown.entry(key).or_default().push((story, index));
                }
            }
        }
        Self { shown }
    }

    /// The paragraph of the pages' text that shows the source's paragraph `paragraph`: the one
    /// on the page `page` when the story shows it there, and else the first.
    pub(super) fn shown(
        &self,
        paragraph: NodeKey,
        page: Option<usize>,
    ) -> Option<(TextStory, usize)> {
        let places = self.shown.get(&paragraph)?;
        page.and_then(|page| {
            places
                .iter()
                .find(|(story, _)| page_of(*story) == Some(page))
        })
        .or_else(|| places.first())
        .copied()
    }
}

impl DocSession {
    /// Puts the caret's place in a header, a footer or a text box on the page `page` from now
    /// on, where the story shows on many pages, as a press there does.
    pub fn set_story_page(&self, page: usize) {
        self.story_page.set(Some(page));
    }

    /// What the page `page` of the last layout shows of its header and its footer; none for a
    /// page that the layout does not have. Each page is read once for a layout.
    #[must_use]
    pub fn page_margins(&self, page: usize) -> Option<PageMargins> {
        if let Some(found) = self.page_margins.borrow().get(&page) {
            return Some(found.clone());
        }
        let found = self.read_page_margins(page)?;
        self.page_margins.borrow_mut().insert(page, found.clone());
        Some(found)
    }

    /// The first place of the body on the page `page`, at the start of the first paragraph of
    /// the body that has a line there.
    #[must_use]
    pub fn body_start_on(&self, page: usize) -> Option<EditPosition> {
        let (_, on) = self.story_paragraphs_on(TextStory::Body, &[page]);
        self.edit_position_of(body_place(on?.start, 0))
    }

    /// The part of the page `page` that shows while the white space between the pages is hidden,
    /// from its top to its bottom in points: from the head of its text and its drawings to their
    /// foot, without the header and the footer, with [`PART_ROOM`] around them. A page without
    /// content shows the height of a line under its top margin.
    #[must_use]
    pub fn page_part(&self, page: usize) -> (f64, f64) {
        let engine = self.session.host().engine();
        let Some(height) = engine
            .pages()
            .get(page)
            .map(|page| page.height().points_f64())
        else {
            return (0.0, 0.0);
        };
        let lines = self.text_maps(&[page]).pop().unwrap_or_default();
        let running = |line: &&TextLine| {
            !matches!(
                line.story,
                TextStory::Header { .. } | TextStory::Footer { .. }
            )
        };
        let text = lines.iter().filter(running).map(|line| {
            let (top, size) = (line.top, line.height);
            line.turn.as_ref().map_or((top, top + size), |turn| {
                let width = line.column.1 - line.column.0;
                let (at, size) = turn.box_on_page((line.column.0, top), (width, size));
                (at.1, at.1 + size.1)
            })
        });
        let drawings = engine
            .placed_objects(page)
            .into_iter()
            .map(|object| (object.bounds.top, object.bounds.bottom));
        let content = text
            .chain(drawings)
            .map(|(top, bottom)| (top.points_f64(), bottom.points_f64()))
            .reduce(|all, one| (all.0.min(one.0), all.1.max(one.1)));
        let (top, bottom) = content.unwrap_or_else(|| {
            let setup = self.source().page_setup(self.session.selection().focus);
            let top = f64::from(setup.margin_top_twips.unsigned_abs()) * POINTS_PER_TWIP;
            (top, top + EMPTY_PART)
        });
        (
            (top - PART_ROOM).clamp(0.0, height),
            (bottom + PART_ROOM).clamp(0.0, height),
        )
    }

    /// The place of the body at the end of the last paragraph of the body that has a line on
    /// the page `page`.
    fn body_end_on(&self, page: usize) -> Option<EditPosition> {
        let (_, on) = self.story_paragraphs_on(TextStory::Body, &[page]);
        let last = on?.end.checked_sub(1)?;
        let start = self.edit_position_of(body_place(last, 0))?;
        Some(EditPosition::new(start.paragraph, 0, Affinity::After))
    }

    /// Reads what the page `page` shows of its header and its footer from the lines of its text.
    fn read_page_margins(&self, page: usize) -> Option<PageMargins> {
        let engine = self.session.host().engine();
        let height = engine.pages().get(page)?.height().points_f64();
        let lines = self.text_maps(&[page]).pop().unwrap_or_default();
        let source = self.source();
        let body_start = self.body_start_on(page);
        let setup = body_start.map(|at| source.page_setup(at));
        let section = body_start.and_then(|at| source.section_at(at));
        let top = setup.map_or(0.0, |setup| {
            f64::from(setup.margin_top_twips.unsigned_abs()) * POINTS_PER_TWIP
        });
        let bottom = setup.map_or(height, |setup| {
            height - f64::from(setup.margin_bottom_twips.unsigned_abs()) * POINTS_PER_TWIP
        });
        let header_story = TextStory::Header { page };
        let footer_story = TextStory::Footer { page };
        let header_foot = lines_of(&lines, header_story)
            .map(|line| (line.top + line.height).points_f64())
            .fold(top, f64::max);
        let footer_head = lines_of(&lines, footer_story)
            .map(|line| line.top.points_f64())
            .fold(bottom, f64::min);
        let header = self.story_shown(&lines, header_story);
        let footer = self.story_shown(&lines, footer_story);
        let margins = source.section_margins();
        let named = |story: Option<StoryKey>| {
            margins
                .iter()
                .find(|margin| Some(margin.story) == story)
                .copied()
        };
        let pages = named(header)
            .or_else(|| named(footer))
            .map_or_else(|| self.pages_of(page, section), |margin| margin.pages);
        let from_before = |story: Option<StoryKey>| {
            let own = section.map(|section| section.end);
            named(story).is_some_and(|margin| Some(margin.end) != own)
        };
        Some(PageMargins {
            header_line: header_foot,
            footer_line: footer_head,
            header,
            footer,
            pages,
            section,
            body_start,
            header_from_before: from_before(header),
            footer_from_before: from_before(footer),
            even_pages: source.tells_even_pages(),
        })
    }

    /// The story of the document that the story `story` of the pages' text shows in `lines`.
    fn story_shown(&self, lines: &[TextLine], story: TextStory) -> Option<StoryKey> {
        let index = lines_of(lines, story).next()?.paragraph;
        let shown = self.story_paragraphs_in(story, index..index + 1).pop()?;
        let paragraph = self.source().source_paragraph(&shown.head)?;
        self.source().story_of(paragraph)
    }

    /// The pages of its section that the page `page`, which shows no header and no footer, is
    /// of: the first page of a section whose first page has its own, an even page once the even
    /// pages have their own, and else the others. The page's place among the pages counts its
    /// parity.
    fn pages_of(&self, page: usize, section: Option<SectionPlace>) -> HeaderPages {
        let source = self.source();
        let first = section.is_some_and(|section| {
            section.own_first_page
                && page.checked_sub(1).is_none_or(|before| {
                    self.body_end_on(before)
                        .and_then(|at| source.section_at(at))
                        .is_none_or(|earlier| earlier.index != section.index)
                })
        });
        if first {
            HeaderPages::First
        } else if source.tells_even_pages() && page % 2 == 1 {
            HeaderPages::Even
        } else {
            HeaderPages::Default
        }
    }
}

/// The lines of `story` among `lines`.
fn lines_of(lines: &[TextLine], story: TextStory) -> impl Iterator<Item = &TextLine> {
    lines.iter().filter(move |line| line.story == story)
}

/// The page of a story that lies on one page, a header, a footer, a frame or a text box; none
/// for a story that runs over the pages.
#[must_use]
pub const fn page_of(story: TextStory) -> Option<usize> {
    match story {
        TextStory::Header { page }
        | TextStory::Footer { page }
        | TextStory::Frame { page, .. }
        | TextStory::TextBox { page, .. } => Some(page),
        TextStory::Body | TextStory::Footnotes | TextStory::Endnotes => None,
    }
}
