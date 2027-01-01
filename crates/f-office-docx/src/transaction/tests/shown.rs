//! Tests of the switch of the markup mode and of the edits that work the same in each mode: the
//! places of the text move to the text of the other mode and back, an undo in another mode
//! moves them too, a listed change is reviewed and answered by its shown text in every mode,
//! and the review of all the changes takes those of every story, or those of one author.

use super::super::{BlockChange, Edit, EditPosition, EditRange, HistoryMode, SourceDocument};
use super::package::{
    all_paragraphs, apply_checked, apply_checked_by, body, open, open_accepted, part_text,
    word_package,
};
use crate::MarkupMode;
use crate::testing::DOCUMENT;
use crate::text_source::Affinity;

/// A body with an insertion by Zoe and a deletion by Bob in one paragraph, a paragraph whose
/// mark Bob deleted, the paragraph that it joins, and a paragraph without a change.
const CHANGED: &str = concat!(
    r#"<w:p><w:r><w:t>a</w:t></w:r>"#,
    r#"<w:ins w:id="1" w:author="Zoe"><w:r><w:t>bcd</w:t></w:r></w:ins>"#,
    r#"<w:del w:id="2" w:author="Bob"><w:r><w:delText>xyz</w:delText></w:r></w:del>"#,
    r#"<w:r><w:t>e</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:rPr><w:del w:id="3" w:author="Bob"/></w:rPr></w:pPr>"#,
    r#"<w:r><w:t>one</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t>two</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t>end</w:t></w:r></w:p>"#,
);

/// The place of the byte `offset` of the text of the paragraph `index` of `source`.
fn place(source: &SourceDocument, index: usize, offset: usize) -> EditPosition {
    EditPosition::new(all_paragraphs(source)[index], offset, Affinity::After)
}

/// `position` as the index of its paragraph and its byte.
fn read(source: &SourceDocument, position: EditPosition) -> (usize, usize) {
    let index = all_paragraphs(source)
        .iter()
        .position(|paragraph| *paragraph == position.paragraph)
        .unwrap();
    (index, position.offset)
}

/// The texts of the paragraphs that `source` reads in its markup mode.
fn texts(source: &SourceDocument) -> Vec<String> {
    source
        .paragraphs()
        .into_iter()
        .map(|paragraph| source.text(paragraph).unwrap().text().to_owned())
        .collect()
}

#[test]
fn the_places_of_the_text_move_to_the_text_of_the_other_mode_and_back() {
    let mut source = open(&word_package(CHANGED, |builder| builder));
    assert_eq!(texts(&source), ["abcdxyze", "one", "two", "end"]);
    let places = [(0, 2), (0, 5), (0, 8), (1, 2), (2, 1), (3, 1)]
        .map(|(index, offset)| place(&source, index, offset));
    let commit = source.set_markup_mode(MarkupMode::NoMarkup);
    assert_eq!(texts(&source), ["abcde", "onetwo", "end"]);
    let moved = places.map(|at| commit.positions.map(at));
    assert_eq!(
        moved.map(|at| read(&source, at)),
        [(0, 2), (0, 4), (0, 5), (2, 2), (2, 4), (3, 1)]
    );
    let back = source.set_markup_mode(MarkupMode::AllMarkup);
    let moved = moved.map(|at| read(&source, back.positions.map(at)));
    // A place in the hidden text went to where that text lies, at one of its ends.
    assert!(matches!(moved[1], (0, 4 | 7)), "{moved:?}");
    assert_eq!(
        [moved[0], moved[2], moved[3], moved[4], moved[5]],
        [(0, 2), (0, 8), (1, 2), (2, 1), (3, 1)]
    );
}

#[test]
fn a_switch_of_the_markup_mode_makes_no_version() {
    let mut source = open(&word_package(CHANGED, |builder| builder));
    let version = source.version();
    let commit = source.set_markup_mode(MarkupMode::NoMarkup);
    assert_eq!((commit.before, commit.after), (version, version));
    assert_eq!(source.version(), version);
}

#[test]
fn an_undo_and_a_redo_in_another_mode_move_the_places_of_that_mode() {
    let mut source = open(&word_package(CHANGED, |builder| builder));
    let caret = EditRange::caret(place(&source, 0, 8));
    let typed = Edit::ReplaceText {
        range: caret,
        text: "!!".to_owned(),
    };
    source
        .apply(&[typed], Some(caret), HistoryMode::New)
        .unwrap();
    source.set_markup_mode(MarkupMode::NoMarkup);
    assert_eq!(texts(&source)[0], "abcde!!");
    let before_hidden = place(&source, 0, 3);
    let undone = source.undo().unwrap();
    assert_eq!(texts(&source)[0], "abcde");
    assert_eq!(read(&source, undone.positions.map(before_hidden)), (0, 3));
    let selection = undone.selection.unwrap();
    assert_eq!(read(&source, selection.end), (0, 5));
    let redone = source.redo().unwrap();
    assert_eq!(texts(&source)[0], "abcde!!");
    assert_eq!(read(&source, redone.selection.unwrap().end), (0, 7));
}

/// Without markup, the paragraphs on both sides of the table stand in the next one.
#[test]
fn a_table_that_goes_leaves_the_caret_and_each_place_in_the_text_that_shows() {
    let marked = |text: &str| {
        format!(
            r#"<w:p><w:pPr><w:rPr><w:del w:id="3" w:author="Bob"/></w:rPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let table = concat!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid>",
        "<w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"
    );
    let end = "<w:p><w:r><w:t>end</w:t></w:r></w:p>";
    let original = word_package(
        &format!("{}{table}{}{end}", marked("one"), marked("two")),
        |builder| builder,
    );
    for tracked in [true, false] {
        let mut source = open(&original);
        source.set_markup_mode(MarkupMode::NoMarkup);
        assert_eq!(texts(&source), ["one", "cell", "twoend"]);
        let places = [(0, 1), (1, 2), (3, 4)].map(|(index, offset)| place(&source, index, offset));
        source.set_own_tracking(tracked);
        source.set_revision_author(Some("Ada".to_owned()));
        let table = places[1].paragraph;
        let commit = source
            .apply(&[Edit::DeleteTable { table }], None, HistoryMode::New)
            .unwrap();
        let shown = |at: EditPosition| {
            (
                source.text(at.paragraph).unwrap().text().to_owned(),
                at.offset,
            )
        };
        let caret = shown(commit.selection.unwrap().end);
        let moved = places.map(|at| shown(commit.positions.map(at)));
        let at = |text: &str, offset: usize| (text.to_owned(), offset);
        if tracked {
            assert_eq!(caret, at("twoend", 0));
            assert_eq!(moved[2], at("twoend", 4));
        } else {
            assert_eq!(caret, at("onetwoend", 3));
            assert_eq!(moved, [1, 3, 7].map(|offset| at("onetwoend", offset)));
        }
    }
}

/// Without markup, the text of a paragraph whose mark is deleted stands in the next one.
#[test]
fn an_undo_and_a_redo_in_another_mode_name_the_paragraph_whose_text_the_next_one_showed() {
    let mut source = open(&word_package(CHANGED, |builder| builder));
    let first = source.paragraphs()[1];
    source.set_markup_mode(MarkupMode::NoMarkup);
    let typed = Edit::ReplaceText {
        range: EditRange::caret(place(&source, 2, 1)),
        text: "!!".to_owned(),
    };
    source.apply(&[typed], None, HistoryMode::New).unwrap();
    assert_eq!(texts(&source), ["abcde", "o!!netwo", "end"]);
    source.set_markup_mode(MarkupMode::AllMarkup);
    let changed = BlockChange::Changed { node: first };
    let undone = source.undo().unwrap();
    assert_eq!(source.text(first).unwrap().text(), "one");
    assert!(undone.changes.blocks.contains(&changed));
    let redone = source.redo().unwrap();
    assert_eq!(source.text(first).unwrap().text(), "o!!ne");
    assert!(redone.changes.blocks.contains(&changed));
}

#[test]
fn a_change_that_the_mode_hides_lists_with_its_shown_text_and_is_reviewed_by_it() {
    let original = word_package(CHANGED, |builder| builder);
    for accept in [true, false] {
        let review = |source: &SourceDocument| {
            let changes = source.tracked_changes();
            let texts: Vec<&str> = changes.iter().map(|change| change.text.as_str()).collect();
            assert_eq!(texts, ["bcd", "xyz", "\n"]);
            let range = changes[1].shown;
            if accept {
                Edit::AcceptRevisions { range, scope: None }
            } else {
                Edit::RejectRevisions { range, scope: None }
            }
        };
        let shown = apply_checked(&original, |source| vec![review(source)]);
        let mut hidden = open_accepted(&original);
        let edit = review(&hidden);
        let end = place(&hidden, 0, 5);
        let commit = hidden.apply(&[edit], None, HistoryMode::New).unwrap();
        assert_eq!(body(&hidden), body(&shown.source));
        let (text, at) = if accept {
            ("abcde", 5)
        } else {
            ("abcdxyze", 8)
        };
        assert_eq!(texts(&hidden)[0], text);
        assert_eq!(read(&hidden, commit.positions.map(end)), (0, at));
    }
}

#[test]
fn a_reply_to_a_deletion_marks_its_exact_text_in_every_mode() {
    let original = word_package(CHANGED, |builder| builder);
    let reply = |source: &SourceDocument| Edit::CommentOnRevision {
        range: source.tracked_changes()[1].shown,
        text: "Why?".to_owned(),
        date: None,
    };
    let shown = apply_checked_by(&original, Some("Ada"), |source| vec![reply(source)]);
    let mut hidden = open_accepted(&original);
    hidden.set_revision_author(Some("Ada".to_owned()));
    let edit = reply(&hidden);
    hidden.apply(&[edit], None, HistoryMode::New).unwrap();
    assert_eq!(body(&hidden), body(&shown.source));
    for source in [&shown.source, &hidden] {
        let xml = body(source);
        let start = xml.find("<w:commentRangeStart").unwrap();
        let end = xml.find("<w:commentRangeEnd").unwrap();
        let marked = &xml[start..end];
        assert!(marked.contains("<w:delText>xyz</w:delText>"), "{xml}");
        assert!(!marked.contains("<w:t>"), "{xml}");
        let threads = source.comment_threads();
        assert_eq!(
            threads[0].shown.map(|on| (on.start.offset, on.end.offset)),
            Some((4, 7))
        );
    }
}

/// The package of [`CHANGED`] with a table whose row Bob inserted, a text box and a header with
/// an insertion of each author, and a change of the last section by Bob.
fn every_story() -> Vec<u8> {
    let change = |id: u32, author: &str| {
        format!(
            r#"<w:ins w:id="{id}" w:author="{author}"><w:r><w:t>{author}{id}</w:t></w:r></w:ins>"#
        )
    };
    let boxed = format!(
        concat!(
            r#"<w:p><w:r><w:pict><v:rect xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"style="width:100pt;height:50pt"><v:textbox><w:txbxContent><w:p>{}{}</w:p>"#,
            r#"</w:txbxContent></v:textbox></v:rect></w:pict></w:r></w:p>"#
        ),
        change(20, "Zoe"),
        change(21, "Bob")
    );
    let table = concat!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>"#,
        r#"<w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>"#,
        r#"<w:tr><w:tc><w:p><w:r><w:t>kept</w:t></w:r></w:p></w:tc></w:tr>"#,
        r#"<w:tr><w:trPr><w:ins w:id="30" w:author="Bob"/></w:trPr>"#,
        r#"<w:tc><w:p><w:r><w:t>row</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
    );
    let header = format!(
        r#"<w:hdr xmlns:w="{}"><w:p>{}{}</w:p></w:hdr>"#,
        crate::ns::W,
        change(40, "Zoe"),
        change(41, "Bob")
    );
    word_package(&format!("{CHANGED}{table}{boxed}<w:p/>"), |builder| {
        builder
            .relationship(DOCUMENT, "rIdHeader", "header", "header1.xml")
            .part("word/header1.xml", header)
    })
}

/// The names of the authors whose changes `xml` holds, each once, in alphabetical order.
fn authors_in(xml: &str) -> Vec<String> {
    let mut authors: Vec<String> = xml
        .split(r#"w:author=""#)
        .skip(1)
        .filter_map(|rest| rest.split('"').next().map(str::to_owned))
        .collect();
    authors.sort();
    authors.dedup();
    authors
}

/// Reviews all the changes of a document with changes in every story, and checks that none is
/// left and that the body starts with the paragraphs `first`. Gives the body and the header.
fn review_every_story(accept: bool, first: [&str; 3]) -> [String; 2] {
    let done = apply_checked(&every_story(), |_| {
        vec![Edit::ReviewAll {
            author: None,
            accept,
        }]
    });
    assert_eq!(done.source.tracked_changes(), []);
    assert_eq!(texts(&done.source)[..3], first);
    let stories = [
        body(&done.source),
        part_text(&done.bytes, "word/header1.xml").unwrap(),
    ];
    for xml in &stories {
        assert_eq!(authors_in(xml), Vec::<String>::new(), "{xml}");
    }
    stories
}

#[test]
fn accept_all_takes_the_changes_of_every_story() {
    let [xml, header] = review_every_story(true, ["abcde", "onetwo", "end"]);
    assert!(header.contains("Zoe40"));
    assert!(xml.contains("Bob21"));
    assert!(xml.contains("<w:t>row</w:t>"));
    assert!(!xml.contains("<w:t>xyz</w:t>"));
}

#[test]
fn reject_all_takes_the_changes_of_every_story() {
    let [xml, header] = review_every_story(false, ["axyze", "one", "two"]);
    assert!(!header.contains("Zoe40"));
    assert!(!xml.contains("Bob21"));
    assert!(!xml.contains("<w:t>row</w:t>"));
    assert!(xml.contains("<w:t>xyz</w:t>"));
}

#[test]
fn a_review_of_one_author_leaves_the_changes_of_the_others() {
    let original = every_story();
    for (author, other) in [("Zoe", "Bob"), ("Bob", "Zoe")] {
        for accept in [true, false] {
            let done = apply_checked(&original, |_| {
                vec![Edit::ReviewAll {
                    author: Some(author.to_owned()),
                    accept,
                }]
            });
            assert_eq!(authors_in(&body(&done.source)), [other]);
            let header = part_text(&done.bytes, "word/header1.xml").unwrap();
            assert_eq!(authors_in(&header), [other]);
        }
    }
}

#[test]
fn a_review_of_all_the_changes_is_the_same_in_every_mode_and_keeps_each_place_at_its_text() {
    let original = every_story();
    for accept in [true, false] {
        let edit = [Edit::ReviewAll {
            author: None,
            accept,
        }];
        let mut shown = open(&original);
        shown.apply(&edit, None, HistoryMode::New).unwrap();
        let mut hidden = open_accepted(&original);
        // Before the "n" of "end", the paragraph after the joined ones.
        let at = place(&hidden, 3, 1);
        let commit = hidden.apply(&edit, None, HistoryMode::New).unwrap();
        assert_eq!(body(&hidden), body(&shown));
        let at = commit.positions.map(at);
        let text = hidden.text(at.paragraph).unwrap().text().to_owned();
        assert_eq!((text.as_str(), at.offset), ("end", 1));
        hidden.undo().unwrap();
        assert_eq!(body(&hidden), body(&open(&original)));
    }
}

#[test]
fn a_review_of_an_author_without_a_change_changes_nothing() {
    let done = apply_checked(&every_story(), |_| {
        vec![Edit::ReviewAll {
            author: Some("Nobody".to_owned()),
            accept: true,
        }]
    });
    assert_eq!(body(&done.source), body(&open(&every_story())));
}
