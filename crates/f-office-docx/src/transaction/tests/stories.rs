//! Tests of the stories besides the body: the text of a header, a footer, a note and a text box
//! takes the edits of the body with their undo, their tracked changes and the relationships of
//! its own part; the edits that make a story add its part, its reference and its styles; and
//! what Word turns off in a story is refused.

use f_office_units::Length;

use super::super::{
    Affinity, BreakKind, Edit, EditPosition, EditRange, HeaderPages, HistoryMode, ObjectPlace,
    PasteFormat, Refusal, RunProperty, SourceDocument, StoryKey,
};
use super::package::{
    Applied, apply_checked, apply_checked_by, assert_valid, open, open_accepted, part_text,
    word_package, written,
};
use crate::LinkTarget;
use crate::testing::{Builder, WordParts};

/// A text box as Word writes it, with the text `text`, in its line when `inline`: once for its
/// own reader and once for a reader of the older drawing format.
fn text_box(text: &str, inline: bool) -> String {
    let content = format!("<w:txbxContent><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent>");
    let shape = format!(
        r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx>{content}</wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>"#
    );
    let drawing = if inline {
        format!(
            r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:docPr id="7" name="Box"/>{shape}</wp:inline>"#
        )
    } else {
        format!(
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="914400" cy="457200"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Box"/>{shape}</wp:anchor>"#
        )
    };
    format!(
        r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>{drawing}</w:drawing></mc:Choice><mc:Fallback><w:pict><v:rect style="width:72pt;height:36pt"><v:textbox>{content}</v:textbox></v:rect></w:pict></mc:Fallback></mc:AlternateContent>"#
    )
}

/// The notes of a part of footnotes or endnotes whose elements are `element`: Word's separators
/// and a note 1 with the text `text`.
fn notes(element: &str, mark: &str, text: &str) -> String {
    format!(
        r#"<w:{element} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{element}><w:{element} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{element}><w:{element} w:id="1"><w:p><w:r><w:{mark}/></w:r><w:r><w:t xml:space="preserve"> {text}</w:t></w:r></w:p></w:{element}>"#
    )
}

/// A package with every kind of story: a body with a footnote, an endnote and a text box, a
/// header, a footer, and their texts.
fn every_story() -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:r><w:t>Body</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> text</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p><w:p><w:r>{}</w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdHeader"/><w:footerReference w:type="default" r:id="rIdFooter"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>End</w:t></w:r></w:p>"#,
        text_box("Boxed", false)
    );
    word_package(&body, |builder: Builder| {
        let paragraph = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
        builder
            .word_part(
                "rIdHeader",
                "header",
                "header1.xml",
                "hdr",
                &paragraph("Head"),
            )
            .word_part(
                "rIdFooter",
                "footer",
                "footer1.xml",
                "ftr",
                &paragraph("Foot"),
            )
            .word_part(
                "rIdNotes",
                "footnotes",
                "footnotes.xml",
                "footnotes",
                &notes("footnote", "footnoteRef", "Note"),
            )
            .word_part(
                "rIdEnds",
                "endnotes",
                "endnotes.xml",
                "endnotes",
                &notes("endnote", "endnoteRef", "Last"),
            )
    })
}

/// The text of `story`, each paragraph's after a line feed from the one before.
fn text_of(source: &SourceDocument, story: StoryKey) -> String {
    source
        .story_paragraphs(story)
        .into_iter()
        .map(|paragraph| source.text(paragraph).unwrap().text().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The texts of the stories of `source`, in their order.
fn texts(source: &SourceDocument) -> Vec<String> {
    let stories = source.stories();
    stories
        .into_iter()
        .map(|story| text_of(source, story))
        .collect()
}

/// The end of the text of `story`.
fn end_of(source: &SourceDocument, story: StoryKey) -> EditPosition {
    source.story_range(story).unwrap().end
}

fn typed(at: EditPosition, text: &str) -> Edit {
    Edit::ReplaceText {
        range: EditRange::caret(at),
        text: text.to_owned(),
    }
}

#[test]
fn a_source_gives_every_story_with_its_text() {
    let source = open(&every_story());
    assert_eq!(
        texts(&source),
        [
            "Body\u{fffc} text\u{fffc}\n\n\nEnd",
            "Boxed",
            "Head",
            "Foot",
            "\u{fffc} Note",
            "\u{fffc} Last"
        ]
    );
    let kinds: Vec<&str> = source
        .stories()
        .into_iter()
        .map(|story| match story {
            StoryKey::Body => "body",
            StoryKey::Header(_) => "header",
            StoryKey::Footer(_) => "footer",
            StoryKey::Footnote(_) => "footnote",
            StoryKey::Endnote(_) => "endnote",
            StoryKey::TextBox(_) => "box",
        })
        .collect();
    assert_eq!(
        kinds,
        ["body", "box", "header", "footer", "footnote", "endnote"]
    );
    for story in source.stories() {
        let paragraph = source.story_paragraphs(story)[0];
        assert_eq!(source.story_of(paragraph), Some(story));
        assert!(source.has_story(story));
        assert_eq!(source.story_start(story).unwrap().paragraph, paragraph);
    }
}

/// One edit of each kind that a person makes in a text, in every story: the package that holds
/// it has no fault, undo takes it back byte for byte, and no other story changes.
#[test]
fn every_story_takes_the_edits_of_the_body() {
    let original = every_story();
    let stories = open(&original).stories();
    for (index, story) in stories.into_iter().enumerate() {
        let before = texts(&open(&original));
        let Applied { source, bytes, .. } = apply_checked(&original, |source| {
            let own = source.stories()[index];
            let range = source.story_range(own).unwrap();
            let end = range.end;
            vec![
                typed(end, " more words"),
                Edit::SetRunProperties {
                    range: EditRange::new(range.start, end),
                    properties: vec![RunProperty::Bold(Some(true))],
                },
                Edit::SplitParagraph { at: end },
                typed(end, "!"),
            ]
        });
        let _ = story;
        let after = texts(&source);
        for (other, (before, after)) in before.iter().zip(&after).enumerate() {
            if other == index {
                assert_eq!(after, &format!("{before}!\n more words"), "story {index}");
            } else {
                assert_eq!(after, before, "story {other} after an edit of {index}");
            }
        }
        assert_eq!(texts(&open(&bytes)), after);
        let own = source.stories()[index];
        let first = source.story_start(own).unwrap();
        let bold = source.selection_format(EditRange::caret(first)).unwrap();
        assert_eq!(bold.bold, super::super::TriState::On, "story {index}");
    }
}

/// A suggestion in every story is a tracked change of its author, which a review of the whole
/// document takes back with the places of the text.
#[test]
fn every_story_takes_tracked_changes_and_their_review() {
    let original = every_story();
    let before = texts(&open(&original));
    for accept in [true, false] {
        let mut source = open(&original);
        source.set_revision_author(Some("Ada".to_owned()));
        source.set_own_tracking(true);
        let edits: Vec<Edit> = source
            .stories()
            .into_iter()
            .map(|story| typed(end_of(&source, story), " new"))
            .collect();
        source.apply(&edits, None, HistoryMode::New).unwrap();
        for story in source.stories() {
            let changes = source.tracked_changes_in(story);
            assert_eq!(changes.len(), 1, "{story:?}");
            assert_eq!(
                (changes[0].text.as_str(), changes[0].author.as_str()),
                (" new", "Ada")
            );
        }
        let ends: Vec<EditPosition> = source
            .stories()
            .into_iter()
            .map(|story| end_of(&source, story))
            .collect();
        let review = Edit::ReviewAll {
            author: None,
            accept,
        };
        let commit = source.apply(&[review], None, HistoryMode::New).unwrap();
        let expected: Vec<String> = before
            .iter()
            .map(|text| {
                if accept {
                    format!("{text} new")
                } else {
                    text.clone()
                }
            })
            .collect();
        assert_eq!(texts(&source), expected);
        for (story, end) in source.stories().into_iter().zip(ends) {
            assert_eq!(
                commit.positions.map(end),
                end_of(&source, story),
                "{story:?}"
            );
        }
        assert_valid(&written(&original, &source));
    }
}

/// A source that hides tracked changes moves the places of every story through an undo.
#[test]
fn a_hidden_deletion_in_a_header_undoes_with_its_places() {
    let mut source = open_accepted(&every_story());
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let header = source.stories()[2];
    let range = source.story_range(header).unwrap();
    let cut = Edit::ReplaceText {
        range: EditRange::new(
            EditPosition::new(range.start.paragraph, 1, Affinity::After),
            EditPosition::new(range.start.paragraph, 3, Affinity::Before),
        ),
        text: String::new(),
    };
    source.apply(&[cut], None, HistoryMode::New).unwrap();
    assert_eq!(text_of(&source, header), "Hd");
    source.undo().unwrap();
    assert_eq!(text_of(&source, header), "Head");
    let shown = source.set_markup_mode(crate::MarkupMode::InlineMarkup);
    assert_eq!(shown.positions.map(range.end), range.end);
}

#[test]
fn a_link_in_a_header_names_a_relationship_of_the_header() {
    let original = every_story();
    let link = |source: &SourceDocument| {
        let header = source.stories()[2];
        vec![Edit::SetHyperlink {
            range: source.story_range(header).unwrap(),
            target: LinkTarget::External("https://example.org/a".to_owned()),
            style: None,
            tooltip: None,
        }]
    };
    let Applied { source, bytes, .. } = apply_checked(&original, link);
    let relationships = part_text(&bytes, "word/_rels/header1.xml.rels").unwrap();
    assert!(relationships.contains("https://example.org/a"));
    assert!(
        !part_text(&bytes, "word/_rels/document.xml.rels")
            .unwrap()
            .contains("example.org")
    );
    let header = source.stories()[2];
    let start = source.story_start(header).unwrap();
    let shown = source.selection_format(EditRange::caret(start)).unwrap();
    assert_eq!(
        shown.active_link_url.as_deref(),
        Some("https://example.org/a")
    );
    let copied = source.copy(source.story_range(header).unwrap()).unwrap();
    assert!(copied.html.contains("https://example.org/a"));
    let removed = apply_checked(&bytes, |source| {
        vec![Edit::RemoveHyperlink {
            range: source.story_range(source.stories()[2]).unwrap(),
            style: None,
        }]
    });
    let left = part_text(&removed.bytes, "word/_rels/header1.xml.rels").unwrap();
    assert!(!left.contains("example.org"), "{left}");
}

/// Format Painter takes the look of the body into a header, and leaves nothing else there.
#[test]
fn the_look_of_the_body_goes_into_a_header() {
    let body = r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>look</w:t></w:r></w:p>"#;
    let original = word_package(body, |builder| builder);
    let with_header = apply_checked(&original, |source| {
        vec![Edit::InsertHeader {
            at: source.start().unwrap(),
            pages: HeaderPages::Default,
        }]
    });
    let typed_in = apply_checked(&with_header.bytes, |source| {
        vec![typed(end_of(source, source.stories()[1]), "Head")]
    });
    let Applied { source, .. } = apply_checked(&typed_in.bytes, |source| {
        vec![Edit::CopyFormatting {
            from: source.start().unwrap(),
            to: source.story_range(source.stories()[1]).unwrap(),
            paragraphs: true,
        }]
    });
    let header = source.stories()[1];
    assert_eq!(source.story_paragraphs(header).len(), 1);
    let shown = source
        .selection_format(source.story_range(header).unwrap())
        .unwrap();
    assert_eq!(shown.italic, super::super::TriState::On);
    assert_eq!(shown.alignment, Some(crate::Alignment::Center));
}

/// The text of a text box changes in both of its copies, which another program may read.
#[test]
fn the_older_copy_of_a_text_box_follows_its_text() {
    for inline in [true, false] {
        let original = word_package(
            &format!("<w:p><w:r>{}</w:r></w:p>", text_box("Boxed", inline)),
            |builder| builder,
        );
        let Applied { source, .. } = apply_checked(&original, |source| {
            let own = source.stories()[1];
            vec![typed(end_of(source, own), " text")]
        });
        let xml = String::from_utf8(source.main().to_bytes()).unwrap();
        assert_eq!(xml.matches("Boxed text</w:t>").count(), 2, "{xml}");
        assert_eq!(source.stories().len(), 2);
    }
}

#[test]
fn a_range_of_two_stories_is_refused() {
    let original = every_story();
    let mut source = open(&original);
    let stories = source.stories();
    for first in &stories {
        for second in stories.iter().filter(|second| *second != first) {
            let range = EditRange::new(
                source.story_start(*first).unwrap(),
                end_of(&source, *second),
            );
            let edits = [
                Edit::ReplaceText {
                    range,
                    text: String::new(),
                },
                Edit::SetRunProperties {
                    range,
                    properties: vec![RunProperty::Bold(Some(true))],
                },
            ];
            for edit in edits {
                let refused = source.apply(&[edit], None, HistoryMode::New);
                assert_eq!(refused.unwrap_err(), Refusal::AcrossContainers);
            }
            assert!(source.paragraphs_of(range).is_err());
        }
    }
    assert_eq!(written(&original, &source), original);
}

/// Word turns off a comment, a note, a page break and the header and footer of a section in every
/// story but the body.
#[test]
fn a_story_refuses_what_word_turns_off_in_it() {
    let mut source = open(&every_story());
    source.set_revision_author(Some("Ada".to_owned()));
    for story in source.stories() {
        let at = source.story_start(story).unwrap();
        let pages = HeaderPages::Default;
        let edits = [
            Edit::AddComment {
                range: source.story_range(story).unwrap(),
                text: "why".to_owned(),
                date: None,
            },
            Edit::InsertFootnote { at },
            Edit::InsertEndnote { at },
            Edit::InsertHeader { at, pages },
            Edit::InsertFooter { at, pages },
            Edit::InsertBreak {
                at,
                kind: BreakKind::Page,
            },
            Edit::InsertBreak {
                at,
                kind: BreakKind::Column,
            },
        ];
        for edit in edits {
            let done = source.apply(std::slice::from_ref(&edit), None, HistoryMode::New);
            if story == StoryKey::Body {
                assert!(done.is_ok(), "{edit:?}: {done:?}");
                source.undo().unwrap();
            } else {
                assert_eq!(
                    done.unwrap_err(),
                    Refusal::NotInStory,
                    "{edit:?} in {story:?}"
                );
            }
        }
        let line = Edit::InsertBreak {
            at,
            kind: BreakKind::Line,
        };
        source.apply(&[line], None, HistoryMode::New).unwrap();
        source.undo().unwrap();
    }
}

/// Checks that the section of `source` names a header or a footer `kind` for the pages `name`,
/// and that the section, the settings and the styles of its file `bytes` say what goes with it.
fn check_margin_markup(source: &SourceDocument, bytes: &[u8], (kind, name): (&str, &str)) {
    let section = super::package::section(source);
    let reference = format!(r#"<w:{kind}Reference w:type="{name}" r:id="#);
    assert!(section.contains(&reference), "{section}");
    assert_eq!(section.contains("<w:titlePg/>"), name == "first");
    let settings = part_text(bytes, "word/settings.xml").unwrap_or_default();
    assert_eq!(settings.contains("evenAndOddHeaders"), name == "even");
    let styles = part_text(bytes, "word/styles.xml").unwrap();
    assert!(styles.contains(&format!(r#"<w:name w:val="{kind}"/>"#)));
}

/// The edit that gives a footer (`footer`) or a header.
const fn margin(footer: bool, at: EditPosition, pages: HeaderPages) -> Edit {
    if footer {
        Edit::InsertFooter { at, pages }
    } else {
        Edit::InsertHeader { at, pages }
    }
}

#[test]
fn a_new_header_adds_its_part_its_reference_and_its_style() {
    let original = word_package("<w:p><w:r><w:t>one</w:t></w:r></w:p>", |builder| builder);
    for footer in [false, true] {
        for (pages, name) in [
            (HeaderPages::Default, "default"),
            (HeaderPages::First, "first"),
            (HeaderPages::Even, "even"),
        ] {
            let make = |at| margin(footer, at, pages);
            let Applied {
                bytes,
                source,
                commit,
            } = apply_checked(&original, |source| vec![make(source.start().unwrap())]);
            let caret = commit.selection.unwrap().start;
            let story = source.story_of(caret.paragraph).unwrap();
            let (kind, part) = match story {
                StoryKey::Footer(_) => ("footer", "word/footer1.xml"),
                _ => ("header", "word/header1.xml"),
            };
            assert_eq!(kind == "footer", footer);
            assert_eq!(source.story_part(story), Some(part));
            check_margin_markup(&source, &bytes, (kind, name));
            // The section shows the header now, so the same edit makes none, and opens it.
            let again = apply_checked(&bytes, |source| vec![make(source.start().unwrap())]);
            assert_eq!(again.source.stories().len(), 2);
            assert_eq!(
                again
                    .source
                    .story_of(again.commit.selection.unwrap().start.paragraph),
                Some(again.source.stories()[1])
            );
        }
    }
}

/// Different First Page and Different Odd & Even turn off as Word's switches do: the section
/// loses `w:titlePg` and the settings `w:evenAndOddHeaders`, and the headers of those pages stay
/// named, so that turning the switch on again shows them. The section of a place says so.
#[test]
fn the_switches_of_the_first_and_the_even_pages_turn_off_and_keep_their_headers() {
    let original = word_package("<w:p><w:r><w:t>one</w:t></w:r></w:p>", |builder| builder);
    for (pages, name) in [(HeaderPages::First, "first"), (HeaderPages::Even, "even")] {
        let given = apply_checked(&original, |source| {
            vec![margin(false, source.start().unwrap(), pages)]
        });
        check_section_place(&given.source, pages);
        let off = apply_checked(&given.bytes, |source| vec![switch(source, pages, false)]);
        check_switched_off_markup(&off, name);
        check_switched_off_reading(&off.source, pages);
        // Turned on again, the section shows the header that it kept.
        let on = apply_checked(&off.bytes, |source| vec![switch(source, pages, true)]);
        check_switched_on(&on, pages, name);
    }
}

/// The edit that turns the switch of the pages `pages` of `source`'s first section on or off
/// (`on`): Different First Page for the first page, Different Odd & Even for the even pages.
fn switch(source: &SourceDocument, pages: HeaderPages, on: bool) -> Edit {
    if pages == HeaderPages::First {
        let at = source.start().unwrap();
        Edit::SetOwnFirstPage { at, on }
    } else {
        Edit::SetEvenAndOddHeaders { on }
    }
}

/// Checks that the one section of `source` gives the pages `pages` a header of their own.
fn check_section_place(source: &SourceDocument, pages: HeaderPages) {
    let place = source.section_at(source.start().unwrap()).unwrap();
    assert_eq!((place.index, place.count, place.end), (0, 1, None));
    assert_eq!(place.own_first_page, pages == HeaderPages::First);
    assert_eq!(source.tells_even_pages(), pages == HeaderPages::Even);
}

/// Checks that the markup of `off` turns the switch off and keeps the header `name` named.
fn check_switched_off_markup(off: &Applied, name: &str) {
    let section = super::package::section(&off.source);
    assert!(!section.contains("titlePg"), "{section}");
    let reference = format!(r#"<w:headerReference w:type="{name}" r:id="#);
    assert!(section.contains(&reference), "{section}");
    let settings = part_text(&off.bytes, "word/settings.xml").unwrap_or_default();
    assert!(!settings.contains("evenAndOddHeaders"), "{settings}");
}

/// Checks that `source`, with the switch of the pages `pages` off, shows their header no more
/// and still lists it.
fn check_switched_off_reading(source: &SourceDocument, pages: HeaderPages) {
    let start = source.start().unwrap();
    assert!(!source.section_at(start).unwrap().own_first_page);
    assert!(!source.tells_even_pages());
    assert_eq!(source.shown_margin(start, pages, true), None);
    let listed = source.section_margins().iter().any(|m| m.pages == pages);
    assert!(listed);
}

/// Checks that `on`, with the switch of the pages `pages` on again, shows their header `name`,
/// and that the same switch then changes nothing.
fn check_switched_on(on: &Applied, pages: HeaderPages, name: &str) {
    check_margin_markup(&on.source, &on.bytes, ("header", name));
    let start = on.source.start().unwrap();
    assert!(on.source.shown_margin(start, pages, true).is_some());
    assert_eq!(on.source.stories().len(), 2);
    let same = apply_checked(&on.bytes, |source| vec![switch(source, pages, true)]);
    assert_eq!(same.bytes, on.bytes);
}

/// A section without a header of its own shows that of the section before it, which the edit
/// opens.
#[test]
fn a_header_of_an_earlier_section_is_opened_and_not_made_again() {
    let original = every_story();
    let mut source = open(&original);
    let last = *source.paragraphs().last().unwrap();
    let edit = Edit::InsertHeader {
        at: EditPosition::new(last, 0, Affinity::After),
        pages: HeaderPages::Default,
    };
    let commit = source.apply(&[edit], None, HistoryMode::New).unwrap();
    let story = source
        .story_of(commit.selection.unwrap().start.paragraph)
        .unwrap();
    assert_eq!(text_of(&source, story), "Head");
    assert_eq!(source.stories().len(), 6);
}

/// Checks that the file `bytes` has Word's part for its first note of the kind `kind`, with the
/// two separators, and that the settings list them.
fn check_note_markup(bytes: &[u8], kind: &str) {
    let part = part_text(bytes, &format!("word/{kind}s.xml")).unwrap();
    for expected in [
        format!(r#"<w:{kind} w:type="separator" w:id="-1">"#),
        format!(r#"<w:{kind} w:type="continuationSeparator" w:id="0">"#),
        r#"w:id="1">"#.to_owned(),
    ] {
        assert!(part.contains(&expected), "{part}");
    }
    let settings = part_text(bytes, "word/settings.xml").unwrap();
    let listed = format!(r#"<w:{kind}Pr><w:{kind} w:id="-1"/>"#);
    assert!(settings.contains(&listed), "{settings}");
}

#[test]
fn a_new_note_has_word_s_parts_and_its_caret_after_the_mark() {
    let original = word_package("<w:p><w:r><w:t>one two</w:t></w:r></w:p>", |builder| {
        builder
    });
    for endnote in [false, true] {
        let kind = if endnote { "endnote" } else { "footnote" };
        let make = |at: EditPosition| {
            if endnote {
                Edit::InsertEndnote { at }
            } else {
                Edit::InsertFootnote { at }
            }
        };
        let Applied {
            bytes,
            source,
            commit,
        } = apply_checked(&original, |source| {
            let paragraph = source.paragraphs()[0];
            vec![make(EditPosition::new(paragraph, 3, Affinity::Before))]
        });
        assert_eq!(texts(&source), ["one\u{fffc} two", "\u{fffc} "]);
        let caret = commit.selection.unwrap().start;
        assert_eq!(caret.offset, 4);
        let story = source.story_of(caret.paragraph).unwrap();
        check_note_reference(&source, story);
        check_note_markup(&bytes, kind);
        // Typed text goes on in the note.
        let on = apply_checked(&bytes, |source| {
            vec![typed(end_of(source, source.stories()[1]), "Seen.")]
        });
        assert_eq!(texts(&on.source)[1], "\u{fffc} Seen.");
    }
}

/// Checks that the note `story` of `source` has its reference at the fourth character of the
/// first paragraph: the reference is the character after its start and before its end, and no
/// other.
fn check_note_reference(source: &SourceDocument, story: StoryKey) {
    assert!(story.is_note());
    let paragraph = source.paragraphs()[0];
    let place = source.note_place(story).unwrap();
    assert_eq!((place.paragraph, place.offset), (paragraph, 6));
    let at = |offset, affinity| source.note_at(EditPosition::new(paragraph, offset, affinity));
    assert_eq!(at(3, Affinity::After), Some(story));
    assert_eq!(at(6, Affinity::Before), Some(story));
    assert_eq!(
        (at(3, Affinity::Before), at(6, Affinity::After)),
        (None, None)
    );
}

/// A suggested note is one insertion of its author in the text and one in the note, and its
/// rejection takes the note out of the file.
#[test]
fn a_suggested_note_goes_with_its_rejection() {
    let original = word_package("<w:p><w:r><w:t>one two</w:t></w:r></w:p>", |builder| {
        builder
    });
    let mut source = open(&original);
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let at = EditPosition::new(source.paragraphs()[0], 3, Affinity::Before);
    source
        .apply(&[Edit::InsertFootnote { at }], None, HistoryMode::New)
        .unwrap();
    assert_valid(&written(&original, &source));
    for story in source.stories() {
        let changes = source.tracked_changes_in(story);
        assert_eq!(changes.len(), 1, "{story:?}");
        assert_eq!(changes[0].author, "Ada");
    }
    let review = Edit::ReviewAll {
        author: None,
        accept: false,
    };
    source.apply(&[review], None, HistoryMode::New).unwrap();
    assert_eq!(texts(&source), ["one two"]);
    assert_valid(&written(&original, &source));
}

/// A note leaves the file with its reference, its places go to where the reference stood, and
/// undo brings it back.
#[test]
fn a_note_goes_with_its_last_reference() {
    let original = every_story();
    let Applied { source, commit, .. } = apply_checked(&original, |source| {
        let paragraph = source.paragraphs()[0];
        vec![Edit::ReplaceText {
            range: EditRange::new(
                EditPosition::new(paragraph, 2, Affinity::After),
                EditPosition::new(paragraph, 9, Affinity::Before),
            ),
            text: String::new(),
        }]
    });
    assert_eq!(
        texts(&source),
        [
            "Boext\u{fffc}\n\n\nEnd",
            "Boxed",
            "Head",
            "Foot",
            "\u{fffc} Last"
        ]
    );
    let before = open(&original);
    let note = before.stories()[4];
    let place = commit.positions.map(end_of(&before, note));
    assert_eq!((place.paragraph, place.offset), (source.paragraphs()[0], 2));
}

/// A name of a style in another language is the style's own ID.
#[test]
fn a_note_takes_the_styles_that_the_document_names_so() {
    let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Standard"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Funotentext"><w:name w:val="footnote text"/></w:style><w:style w:type="character" w:styleId="Funotenzeichen"><w:name w:val="footnote reference"/></w:style>"#;
    let original = super::package::word_package_styled(
        "<w:p><w:r><w:t>eins</w:t></w:r></w:p>",
        styles,
        |builder| builder,
    );
    let Applied { bytes, .. } = apply_checked_by(&original, None, |source| {
        vec![Edit::InsertFootnote {
            at: source.whole().unwrap().end,
        }]
    });
    let notes = part_text(&bytes, "word/footnotes.xml").unwrap();
    assert!(
        notes.contains(r#"<w:pStyle w:val="Funotentext"/>"#),
        "{notes}"
    );
    assert!(
        notes.contains(r#"<w:rStyle w:val="Funotenzeichen"/>"#),
        "{notes}"
    );
    let styles = part_text(&bytes, "word/styles.xml").unwrap();
    assert!(!styles.contains("FootnoteText"));
}

/// A copied reference to a note brings the text of its note with its look and its link, as a
/// note of its own; the reference stays out of a story that holds no note.
#[test]
fn a_copied_reference_brings_its_note() {
    let notes = r#"<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> A </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t></w:r></w:p></w:footnote>"#;
    let original = word_package(
        r#"<w:p><w:r><w:t>One</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> two</w:t></w:r></w:p><w:p><w:r><w:t>End</w:t></w:r></w:p>"#,
        |builder: Builder| {
            builder.word_part("rIdNotes", "footnotes", "footnotes.xml", "footnotes", notes)
        },
    );
    let copied = {
        let source = open(&original);
        let first = source.story_paragraphs(StoryKey::Body)[0];
        source
            .copy(EditRange::new(
                EditPosition::new(first, 0, Affinity::After),
                EditPosition::new(first, 6, Affinity::Before),
            ))
            .unwrap()
    };
    assert_eq!(copied.plain_text, "One");
    let paste = |at| Edit::Paste {
        range: EditRange::caret(at),
        fragment: copied.clone(),
        format: PasteFormat::KeepSource,
    };
    let applied = apply_checked(&original, |source| {
        vec![paste(end_of(source, StoryKey::Body))]
    });
    let after = open(&applied.bytes);
    assert_eq!(
        texts(&after),
        [
            "One\u{fffc} two\nEndOne\u{fffc}",
            "\u{fffc} A bold\nSecond",
            "\u{fffc} A bold\nSecond"
        ]
    );
    let notes = part_text(&applied.bytes, "word/footnotes.xml").unwrap();
    assert_eq!(notes.matches("<w:b/>").count(), 2, "{notes}");

    let applied = apply_checked(&original, |source| {
        vec![paste(end_of(source, source.stories()[1]))]
    });
    assert_eq!(
        texts(&open(&applied.bytes)),
        ["One\u{fffc} two\nEnd", "\u{fffc} A bold\nSecondOne"]
    );
}

/// A paste that takes the look of the text around it keeps the raised number of a note, and the
/// text of the note takes the look of the new note.
#[test]
fn a_merged_reference_keeps_its_raised_number() {
    let notes = r#"<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t xml:space="preserve"> Large</w:t></w:r></w:p></w:footnote>"#;
    let original = word_package(
        r#"<w:p><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>One</w:t></w:r><w:r><w:rPr><w:sz w:val="40"/><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="1"/></w:r></w:p><w:p><w:r><w:t>End</w:t></w:r></w:p>"#,
        |builder: Builder| {
            builder.word_part("rIdNotes", "footnotes", "footnotes.xml", "footnotes", notes)
        },
    );
    let applied = apply_checked(&original, |source| {
        let first = source.story_paragraphs(StoryKey::Body)[0];
        let end = source.text(first).unwrap().text().len();
        let copied = EditRange::new(
            EditPosition::new(first, 0, Affinity::After),
            EditPosition::new(first, end, Affinity::Before),
        );
        vec![Edit::Paste {
            range: EditRange::caret(end_of(source, StoryKey::Body)),
            fragment: source.copy(copied).unwrap(),
            format: PasteFormat::Merge,
        }]
    });
    assert_eq!(
        texts(&open(&applied.bytes))[0],
        "One\u{fffc}\nEndOne\u{fffc}"
    );
    let body = part_text(&applied.bytes, "word/document.xml").unwrap();
    assert_eq!(body.matches(r#"<w:sz w:val="40"/>"#).count(), 2, "{body}");
    assert_eq!(body.matches("superscript").count(), 2, "{body}");
    let notes = part_text(&applied.bytes, "word/footnotes.xml").unwrap();
    assert_eq!(notes.matches(r#"<w:sz w:val="40"/>"#).count(), 1, "{notes}");
}

/// A text box holds no other text box, so a drawing with one does not move into its own text.
#[test]
fn a_text_box_does_not_move_into_a_text_box() {
    let mut source = open(&every_story());
    let part = source.main();
    let object = super::super::markup::elements(part)
        .find(|node| part.is(*node, crate::ns::W, "drawing"))
        .unwrap();
    let inside = source.story_start(source.stories()[1]).unwrap();
    for to in [
        ObjectPlace::InText(inside),
        ObjectPlace::OnPage {
            paragraph: inside.paragraph,
            left: Length::ZERO,
            top: Length::ZERO,
        },
    ] {
        let refusal = source
            .apply(&[Edit::MoveObject { object, to }], None, HistoryMode::New)
            .unwrap_err();
        assert_eq!(refusal, Refusal::NotInStory);
    }
}
