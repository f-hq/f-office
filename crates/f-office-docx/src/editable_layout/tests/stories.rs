//! The headers, the footers and the notes after edits of the document's source: the pages are
//! those of a layout from scratch, and an edit of one lays out the pages that show it alone.

use std::fmt::Write as _;

use super::projection::check_fresh_written;
use super::*;
use crate::testing::WordParts;
use crate::text_map::TextStory;
use crate::text_source::Affinity;
use crate::transaction::{
    Edit, EditPosition, EditRange, HeaderPages, HistoryMode, RunProperty, StoryKey,
};

/// The size and the margins of a page, as the inside of a section's `w:sectPr`.
const PAGE: &str = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#;

/// The styles of the documents, with those that Word gives a footnote.
const STYLES: &str = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="20"/></w:rPr></w:style><w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="EndnoteText"><w:name w:val="endnote text"/><w:basedOn w:val="Normal"/></w:style><w:style w:type="character" w:styleId="EndnoteReference"><w:name w:val="endnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>"#;

/// `count` paragraphs of the body, of which each seventh refers to the next footnote after the
/// first `notes` ones.
fn paragraphs(count: usize, notes: &mut usize, refers: bool) -> String {
    let mut text = String::new();
    for index in 0..count {
        let words = "words of the body ".repeat(1 + index % 9);
        let run = format!(r#"<w:r><w:t xml:space="preserve">{index:03} {words}</w:t></w:r>"#);
        let reference = if refers && index % 7 == 3 {
            *notes += 1;
            format!(r#"<w:r><w:footnoteReference w:id="{notes}"/></w:r>"#)
        } else {
            String::new()
        };
        text.push_str("<w:p>");
        text.push_str(&run);
        text.push_str(&reference);
        text.push_str("</w:p>");
    }
    text
}

/// A document of three sections of some pages, of which the first two have a header of their own
/// and the third shows that of the second, with one footer, and with footnotes and an endnote
/// when `refers`.
fn document(refers: bool) -> Vec<u8> {
    let mut notes = 0;
    let first = paragraphs(60, &mut notes, refers);
    let second = paragraphs(50, &mut notes, refers);
    let third = paragraphs(40, &mut notes, refers);
    let end = |references: &str| {
        format!("<w:p><w:pPr><w:sectPr>{references}{PAGE}</w:sectPr></w:pPr></w:p>")
    };
    let last = if refers {
        r#"<w:r><w:endnoteReference w:id="1"/></w:r>"#
    } else {
        ""
    };
    let body = format!(
        r"{first}{}{second}{}{third}<w:p><w:r><w:t>End</w:t></w:r>{last}</w:p><w:sectPr>{PAGE}</w:sectPr>",
        end(
            r#"<w:headerReference w:type="default" r:id="h1"/><w:footerReference w:type="default" r:id="f1"/>"#
        ),
        end(r#"<w:headerReference w:type="default" r:id="h2"/>"#),
    );
    let paragraph = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let note = |element: &str, id: usize, text: &str| {
        format!(
            r#"<w:{element} w:id="{id}"><w:p><w:r><w:{element}Ref/></w:r><w:r><w:t xml:space="preserve"> {text}</w:t></w:r></w:p></w:{element}>"#
        )
    };
    let footnotes: String = (1..=notes)
        .map(|id| note("footnote", id, "a note of the text"))
        .collect();
    let mut types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#.to_owned();
    for (part, kind) in [
        ("document", "document.main"),
        ("styles", "styles"),
        ("settings", "settings"),
        ("header1", "header"),
        ("header2", "header"),
        ("footer1", "footer"),
        ("footnotes", "footnotes"),
        ("endnotes", "endnotes"),
    ] {
        if !refers && part.ends_with("notes") {
            continue;
        }
        write!(
            types,
            r#"<Override PartName="/word/{part}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
        )
        .unwrap();
    }
    types.push_str("</Types>");
    let built = crate::testing::docx(&body)
        .part(crate::testing::CONTENT_TYPES_PART, types)
        .word_part("st1", "styles", "styles.xml", "styles", STYLES)
        .word_part(
            "h1",
            "header",
            "header1.xml",
            "hdr",
            &paragraph("First header"),
        )
        .word_part(
            "h2",
            "header",
            "header2.xml",
            "hdr",
            &paragraph("Second header"),
        )
        .word_part(
            "f1",
            "footer",
            "footer1.xml",
            "ftr",
            &paragraph("The footer"),
        )
        .word_part("s1", "settings", "settings.xml", "settings", "");
    if !refers {
        return built.zip().unwrap();
    }
    let endnote = note("endnote", 1, "the last word");
    built
        .word_part("n1", "footnotes", "footnotes.xml", "footnotes", &footnotes)
        .word_part("e1", "endnotes", "endnotes.xml", "endnotes", &endnote)
        .zip()
        .unwrap()
}

/// The engine of `bytes` with its fonts, of which `last_shown` is the last page shown.
fn open(bytes: &[u8], last_shown: Option<usize>) -> (EditableLayoutEngine, FontDb, ArtPictures) {
    let (fonts, art) = (test_fonts(), ArtPictures::default());
    let options = Options {
        markup_mode: crate::MarkupMode::NoMarkup,
        ..Options::default()
    };
    let engine =
        EditableLayoutEngine::open_bytes(bytes, options, (&fonts, &art), last_shown).unwrap();
    (engine, fonts, art)
}

/// `text` typed at the end of `story`.
fn typed(engine: &EditableLayoutEngine, story: StoryKey, text: &str) -> Edit {
    let end = engine.source().story_range(story).unwrap().end;
    Edit::ReplaceText {
        range: EditRange::caret(end),
        text: text.to_owned(),
    }
}

fn commit(
    engine: &mut EditableLayoutEngine,
    edits: &[Edit],
    fonts: (&FontDb, &ArtPictures),
) -> IncrementalEditUpdate {
    engine
        .edit(edits, (None, HistoryMode::New), fonts)
        .unwrap()
        .1
}

#[test]
fn an_edit_in_every_story_shows_the_pages_of_a_fresh_layout() {
    let bytes = document(true);
    let (mut engine, fonts, art) = open(&bytes, None);
    let fonts = (&fonts, &art);
    let stories = engine.source().stories();
    let picked = [1, 2, 3, 4, 9, 20, stories.len() - 1];
    for index in picked {
        let story = stories[index];
        let short = typed(&engine, story, " and more");
        commit(&mut engine, &[short], fonts);
        check_fresh_written(&mut engine, fonts, &bytes);
        // Several lines move the text of the pages that show the story.
        let long = typed(&engine, story, &" some more words".repeat(30));
        let end = engine.source().story_range(story).unwrap().end;
        commit(
            &mut engine,
            &[long, Edit::SplitParagraph { at: end }],
            fonts,
        );
        check_fresh_written(&mut engine, fonts, &bytes);
        engine.undo(fonts).unwrap().unwrap();
        check_fresh_written(&mut engine, fonts, &bytes);
        engine.redo(fonts).unwrap().unwrap();
        check_fresh_written(&mut engine, fonts, &bytes);
        engine.undo(fonts).unwrap().unwrap();
        engine.undo(fonts).unwrap().unwrap();
        check_fresh_written(&mut engine, fonts, &bytes);
    }
}

/// An edit of the header of the second section, which the third shows too, lays out the pages of
/// the two, and none of the first section.
#[test]
fn an_edit_of_a_header_lays_out_the_sections_that_show_it() {
    let bytes = document(false);
    let (mut engine, fonts, art) = open(&bytes, None);
    let fonts = (&fonts, &art);
    let pages = engine.pages().len();
    let before = engine.pages().to_vec();
    let stories = engine.source().stories();
    let edit = typed(&engine, stories[2], " typed");
    let update = commit(&mut engine, &[edit], fonts);
    let changed: Vec<usize> = (0..pages)
        .filter(|page| engine.pages()[*page] != before[*page])
        .collect();
    let first = changed[0];
    assert!(first > 0);
    assert_eq!(changed, (first..pages).collect::<Vec<_>>());
    assert!(update.reflowed_pages <= pages - first + 1, "{update:?}");
    assert!(update.laid_out_blocks.start > 40, "{update:?}");
    // The header of the first section stands on its pages alone, and the layout ends there.
    let edit = typed(&engine, stories[1], " typed");
    let update = commit(&mut engine, &[edit], fonts);
    assert!(update.reflowed_pages <= first + 1, "{update:?} of {pages}");
    check_fresh_written(&mut engine, fonts, &bytes);
}

/// Each new story shows at once: a header and a footer of each kind, and notes whose references
/// move the numbers of those after them.
#[test]
fn a_new_story_shows_on_its_pages() {
    let bytes = document(true);
    let (mut engine, fonts, art) = open(&bytes, None);
    let fonts = (&fonts, &art);
    let paragraphs = engine.source().paragraphs();
    let at = |index: usize| EditPosition::new(paragraphs[index], 3, Affinity::Before);
    let last = paragraphs.len() - 1;
    let edits = [
        Edit::InsertFootnote { at: at(5) },
        Edit::InsertEndnote { at: at(70) },
        Edit::InsertHeader {
            at: at(last),
            pages: HeaderPages::First,
        },
        Edit::InsertFooter {
            at: at(0),
            pages: HeaderPages::Even,
        },
    ];
    for edit in edits {
        let (made, _) = engine
            .edit(std::slice::from_ref(&edit), (None, HistoryMode::New), fonts)
            .unwrap();
        check_fresh_written(&mut engine, fonts, &bytes);
        let caret = made.selection.unwrap().end;
        let text = Edit::ReplaceText {
            range: EditRange::caret(caret),
            text: "New words here.".to_owned(),
        };
        commit(&mut engine, &[text], fonts);
        check_fresh_written(&mut engine, fonts, &bytes);
    }
    for _ in 0..8 {
        engine.undo(fonts).unwrap().unwrap();
    }
    check_fresh_written(&mut engine, fonts, &bytes);
    // A cut of text with references takes their notes from the pages.
    let cut = Edit::ReplaceText {
        range: EditRange::new(at(2), at(12)),
        text: String::new(),
    };
    commit(&mut engine, &[cut], fonts);
    check_fresh_written(&mut engine, fonts, &bytes);
}

/// The first note of a document adds its part and lists its separators in the settings, and still
/// reads only the changed text again; a note before it renumbers it, and undo takes every
/// page back.
#[test]
fn the_first_notes_of_a_document_read_only_what_changed() {
    let bytes = document(false);
    let (mut engine, fonts, art) = open(&bytes, None);
    let fonts = (&fonts, &art);
    let paragraphs = engine.source().paragraphs();
    let at = |index: usize| EditPosition::new(paragraphs[index], 3, Affinity::Before);
    let edits = [
        Edit::InsertFootnote { at: at(90) },
        Edit::InsertFootnote { at: at(5) },
        Edit::InsertEndnote { at: at(70) },
    ];
    for edit in edits {
        let update = commit(&mut engine, &[edit], fonts);
        assert_ne!(update.reflow_reason, Some(ReflowReason::Document));
        check_fresh_written(&mut engine, fonts, &bytes);
    }
    for _ in 0..3 {
        engine.undo(fonts).unwrap().unwrap();
        check_fresh_written(&mut engine, fonts, &bytes);
    }
}

/// The text that the layout shows of every story maps to the paragraphs of the source, before
/// and after an edit, so that a click in a header finds its place.
#[test]
fn the_shown_text_of_every_story_names_its_source() {
    let bytes = document(true);
    let (mut engine, fonts, art) = open(&bytes, None);
    let fonts = (&fonts, &art);
    for round in 0..2 {
        let mut found = std::collections::HashSet::new();
        let source = engine.source();
        let pages = engine.pages().len();
        let shown = [TextStory::Body, TextStory::Endnotes, TextStory::Footnotes]
            .into_iter()
            .chain((0..pages).map(|page| TextStory::Header { page }))
            .chain((0..pages).map(|page| TextStory::Footer { page }));
        for paragraph in shown.flat_map(|story| engine.text_map().story(story)) {
            let Some(element) = source.source_paragraph(&paragraph.head) else {
                continue;
            };
            let story = source.story_of(element).unwrap();
            found.insert(story);
            let map = source.shown_map(&paragraph.head, &paragraph.text).unwrap();
            assert_eq!(map.paragraph(), element);
            let end = u32::try_from(paragraph.text.len()).unwrap();
            let place = map.edit_position(end, Affinity::Before);
            assert_eq!(
                place.offset,
                source.text(element).unwrap().text().len(),
                "round {round}: {:?}",
                paragraph.text
            );
        }
        let stories: std::collections::HashSet<StoryKey> = source.stories().into_iter().collect();
        assert_eq!(found, stories);
        let edits: Vec<Edit> = source
            .stories()
            .into_iter()
            .map(|story| typed(&engine, story, " x"))
            .collect();
        commit(&mut engine, &edits, fonts);
    }
}

/// With a viewport, an edit of a header lays out the shown pages at once and leaves the others to
/// the tail reflow, whose pages are those of a fresh layout too.
#[test]
fn an_edit_of_a_header_leaves_the_pages_after_the_viewport_to_the_tail() {
    let bytes = document(false);
    let (mut engine, fonts, art) = open(&bytes, Some(0));
    let fonts = (&fonts, &art);
    while engine.pending_tail_page().is_some() {
        engine.step_tail_reflow(4, fonts).unwrap();
    }
    let footer = engine.source().stories()[3];
    assert!(matches!(footer, StoryKey::Footer(_)));
    let bold = Edit::SetRunProperties {
        range: engine.source().story_range(footer).unwrap(),
        properties: vec![RunProperty::Bold(Some(true))],
    };
    let update = commit(&mut engine, &[bold], fonts);
    assert!(update.reflowed_pages <= 3, "{update:?}");
    while engine.pending_tail_page().is_some() {
        engine.step_tail_reflow(4, fonts).unwrap();
    }
    check_fresh_written(&mut engine, fonts, &bytes);
}
