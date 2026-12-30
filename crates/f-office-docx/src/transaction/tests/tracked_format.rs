//! Tests of the tracked form of the edits of formatting: the record of the properties before the
//! change, which the rejection puts back and the acceptance drops; one record for all the
//! changes of a place, which goes when the text looks as before; no record within an insertion
//! of the author; and the listed changes, each of which a review takes alone.

use super::super::{
    ChangeScope, Edit, EditPosition, EditRange, FormatChange, HistoryMode, ListPlace,
    ParagraphProperty, RunProperty, SourceDocument, TrackedChangeKind, TriState,
};
use super::package::{all_paragraphs, apply_checked_by, body, open, word_package};
use crate::Alignment;
use crate::testing::WordParts;
use crate::text_source::Affinity;

const AUTHOR: &str = "Alice";

/// The record of a run's properties by Alice, with the properties `saved`.
fn run_record(id: u32, saved: &str) -> String {
    format!(r#"<w:rPrChange w:id="{id}" w:author="Alice"><w:rPr>{saved}</w:rPr></w:rPrChange>"#)
}

/// The record of a paragraph's properties by Alice, with the properties `saved`.
fn paragraph_record(id: u32, saved: &str) -> String {
    format!(r#"<w:pPrChange w:id="{id}" w:author="Alice"><w:pPr>{saved}</w:pPr></w:pPrChange>"#)
}

/// A package that tracks its changes, whose body is `body`, with one list.
fn package(body: &str) -> Vec<u8> {
    word_package(body, |builder| {
        builder
            .word_part("rIdSettings", "settings", "settings.xml", "settings", "<w:trackRevisions/>")
            .word_part(
                "rIdNumbering",
                "numbering",
                "numbering.xml",
                "numbering",
                concat!(
                    r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/></w:lvl></w:abstractNum>"#,
                    r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#
                ),
            )
    })
}

/// The range from the byte `from` of the paragraph `first` of `source` to the byte `to` of the
/// paragraph `last`.
fn span(
    source: &SourceDocument,
    (first, from): (usize, usize),
    (last, to): (usize, usize),
) -> EditRange {
    let paragraphs = all_paragraphs(source);
    EditRange::new(
        EditPosition::new(paragraphs[first], from, Affinity::After),
        EditPosition::new(paragraphs[last], to, Affinity::Before),
    )
}

/// The edit that sets `properties` on the bytes `from` to `to` of the first paragraph.
fn run_format(
    source: &SourceDocument,
    (from, to): (usize, usize),
    properties: Vec<RunProperty>,
) -> Edit {
    Edit::SetRunProperties {
        range: span(source, (0, from), (0, to)),
        properties,
    }
}

/// The edit that sets `properties` on the paragraphs `first` to `last`.
fn paragraph_format(
    source: &SourceDocument,
    (first, last): (usize, usize),
    properties: Vec<ParagraphProperty>,
) -> Edit {
    Edit::SetParagraphProperties {
        range: span(source, (first, 0), (last, 0)),
        properties,
    }
}

/// The author of an edit, and what gives the edit.
type Step<'e> = (&'e str, &'e dyn Fn(&SourceDocument) -> Edit);

/// The source of the body `original` after the edits of `author` that `edits` gives, each a
/// transaction of its own, the last as [`apply_checked_by`] checks it.
fn after(original: &str, steps: &[Step<'_>]) -> SourceDocument {
    let mut bytes = package(original);
    let mut source = open(&bytes);
    for (author, edit) in steps {
        let applied = apply_checked_by(&bytes, Some(author), |source| vec![edit(source)]);
        bytes = applied.bytes;
        source = applied.source;
    }
    source
}

/// The body after the review of the listed change `index` of `source`.
fn reviewed(source: &mut SourceDocument, index: usize, accept: bool) -> String {
    let change = source.tracked_changes().remove(index);
    let (range, scope) = (change.shown, Some(change.kind.scope()));
    let edit = if accept {
        Edit::AcceptRevisions { range, scope }
    } else {
        Edit::RejectRevisions { range, scope }
    };
    body_after(source, edit)
}

/// The body of `source` after `edit`, which `source` then takes back.
fn body_after(source: &mut SourceDocument, edit: Edit) -> String {
    source.apply(&[edit], None, HistoryMode::New).unwrap();
    let after = body(source);
    source.undo().unwrap();
    after
}

const BOLD: &[RunProperty] = &[RunProperty::Bold(Some(true))];
const NOT_BOLD: &[RunProperty] = &[RunProperty::Bold(Some(false))];
const PLAIN: &str = "<w:p><w:r><w:t>one two</w:t></w:r></w:p>";

#[test]
fn bold_text_records_what_it_was_and_the_review_keeps_or_takes_it_back() {
    let mut source = after(
        PLAIN,
        &[(AUTHOR, &|s| run_format(s, (0, 3), BOLD.to_vec()))],
    );
    let record = run_record(0, "");
    assert_eq!(
        body(&source),
        format!(
            r#"<w:p><w:r><w:rPr><w:b/>{record}</w:rPr><w:t>one</w:t></w:r><w:r><w:t xml:space="preserve"> two</w:t></w:r></w:p>"#
        )
    );
    let accepted = reviewed(&mut source, 0, true);
    assert!(
        accepted.contains("<w:rPr><w:b/></w:rPr><w:t>one"),
        "{accepted}"
    );
    let rejected = reviewed(&mut source, 0, false);
    assert!(
        !rejected.contains("<w:b/>") && !rejected.contains("rPrChange"),
        "{rejected}"
    );
}

#[test]
fn a_second_change_keeps_the_first_properties_and_a_rejection_puts_them_back() {
    let colored = r#"<w:p><w:r><w:rPr><w:color w:val="FF0000"/></w:rPr><w:t>one</w:t></w:r></w:p>"#;
    let mut source = after(
        colored,
        &[
            (AUTHOR, &|s| run_format(s, (0, 3), BOLD.to_vec())),
            (AUTHOR, &|s| {
                run_format(
                    s,
                    (0, 3),
                    vec![RunProperty::Color(Some("00FF00".to_owned()))],
                )
            }),
        ],
    );
    let text = body(&source);
    assert_eq!(text.matches("<w:rPrChange ").count(), 1, "{text}");
    assert!(
        text.contains(r#"<w:rPr><w:color w:val="FF0000"/></w:rPr></w:rPrChange>"#),
        "{text}"
    );
    assert_eq!(reviewed(&mut source, 0, false), colored);
}

#[test]
fn a_change_that_is_taken_back_leaves_no_record() {
    let steps: [Step<'_>; 2] = [
        (AUTHOR, &|s| run_format(s, (0, 7), BOLD.to_vec())),
        (AUTHOR, &|s| run_format(s, (0, 7), NOT_BOLD.to_vec())),
    ];
    assert_eq!(body(&after(PLAIN, &steps)), PLAIN);
    let steps: [Step<'_>; 2] = [
        (AUTHOR, &|s| {
            paragraph_format(
                s,
                (0, 0),
                vec![ParagraphProperty::Alignment(Some(Alignment::Center))],
            )
        }),
        (AUTHOR, &|s| {
            paragraph_format(
                s,
                (0, 0),
                vec![ParagraphProperty::Alignment(Some(Alignment::Start))],
            )
        }),
    ];
    assert_eq!(
        body(&after(PLAIN, &steps)).replace("<w:pPr></w:pPr>", ""),
        PLAIN
    );
}

#[test]
fn bold_off_stays_a_change_where_the_style_is_bold() {
    let strong = r#"<w:p><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>one</w:t></w:r></w:p>"#;
    let italic = vec![RunProperty::Italic(Some(true))];
    let source = after(
        strong,
        &[
            (AUTHOR, &|s| run_format(s, (0, 3), italic.clone())),
            (AUTHOR, &|s| {
                run_format(
                    s,
                    (0, 3),
                    vec![
                        RunProperty::Italic(Some(false)),
                        RunProperty::Bold(Some(false)),
                    ],
                )
            }),
        ],
    );
    assert!(
        body(&source).contains(r#"<w:b w:val="0"/>"#),
        "{}",
        body(&source)
    );
    assert_eq!(source.tracked_changes().len(), 1);
}

#[test]
fn formatting_that_changes_nothing_records_nothing() {
    let bold = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>one</w:t></w:r></w:p>";
    let source = after(bold, &[(AUTHOR, &|s| run_format(s, (0, 3), BOLD.to_vec()))]);
    assert_eq!(body(&source), bold);
}

#[test]
fn an_insertion_of_the_author_takes_formatting_without_a_record_and_another_ones_with_one() {
    let inserted =
        r#"<w:p><w:ins w:id="1" w:author="Alice"><w:r><w:t>one</w:t></w:r></w:ins></w:p>"#;
    let bold: &dyn Fn(&SourceDocument) -> Edit = &|s| run_format(s, (0, 3), BOLD.to_vec());
    let own = body(&after(inserted, &[(AUTHOR, bold)]));
    assert!(
        own.contains("<w:b/>") && !own.contains("rPrChange"),
        "{own}"
    );
    let theirs = body(&after(inserted, &[("Bob", bold)]));
    assert!(
        theirs.contains(r#"<w:rPrChange w:id="2" w:author="Bob">"#),
        "{theirs}"
    );
}

#[test]
fn a_change_by_another_author_takes_the_record_with_the_first_properties() {
    let mut source = after(
        PLAIN,
        &[
            ("Bob", &|s| run_format(s, (0, 7), BOLD.to_vec())),
            (AUTHOR, &|s| {
                run_format(s, (0, 7), vec![RunProperty::Italic(Some(true))])
            }),
        ],
    );
    let changes = source.tracked_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].author, AUTHOR);
    assert_eq!(
        changes[0].formats,
        [FormatChange::Bold(true), FormatChange::Italic(true)]
    );
    assert_eq!(
        reviewed(&mut source, 0, false).replace("<w:rPr></w:rPr>", ""),
        PLAIN
    );
}

#[test]
fn a_paragraph_records_its_style_its_alignment_and_its_indent_beside_its_mark() {
    let original = concat!(
        r#"<w:p><w:pPr><w:spacing w:after="80"/><w:rPr><w:i/></w:rPr></w:pPr>"#,
        "<w:r><w:t>one</w:t></w:r></w:p>"
    );
    let mut source = after(
        original,
        &[(AUTHOR, &|s| {
            paragraph_format(
                s,
                (0, 0),
                vec![
                    ParagraphProperty::Style(Some("Heading1".to_owned())),
                    ParagraphProperty::Alignment(Some(Alignment::Center)),
                    ParagraphProperty::IndentStart(Some(720)),
                ],
            )
        })],
    );
    let record = paragraph_record(0, r#"<w:spacing w:after="80"/>"#);
    assert_eq!(
        body(&source),
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:spacing w:after="80"/><w:ind w:left="720"/><w:jc w:val="center"/><w:rPr><w:i/></w:rPr>{record}</w:pPr><w:r><w:t>one</w:t></w:r></w:p>"#
        )
    );
    let changes = source.tracked_changes();
    assert_eq!(changes[0].kind, TrackedChangeKind::ParagraphFormatting);
    assert_eq!(
        changes[0].formats,
        [
            FormatChange::Style(Some("Heading1".to_owned())),
            FormatChange::Alignment(Some(Alignment::Center)),
            FormatChange::Indents,
        ]
    );
    assert_eq!(reviewed(&mut source, 0, false), original);
    assert!(!reviewed(&mut source, 0, true).contains("pPrChange"));
}

#[test]
fn a_list_goes_on_and_off_as_a_change_of_the_paragraph() {
    let on: &dyn Fn(&SourceDocument) -> Edit = &|s| Edit::SetList {
        range: span(s, (0, 0), (0, 0)),
        list: Some(ListPlace::new(1, 0)),
    };
    let off: &dyn Fn(&SourceDocument) -> Edit = &|s| Edit::SetList {
        range: span(s, (0, 0), (0, 0)),
        list: None,
    };
    let mut source = after(PLAIN, &[(AUTHOR, on)]);
    assert_eq!(
        source.tracked_changes()[0].formats,
        [FormatChange::List(true)]
    );
    assert_eq!(
        reviewed(&mut source, 0, false).replace("<w:pPr></w:pPr>", ""),
        PLAIN
    );
    assert_eq!(body(&after(PLAIN, &[(AUTHOR, on), (AUTHOR, off)])), PLAIN);
}

#[test]
fn enter_in_an_empty_list_item_takes_it_out_of_the_list_as_a_change() {
    let item = concat!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>"#,
        "</w:p>"
    );
    let mut source = after(
        item,
        &[(AUTHOR, &|s| Edit::SplitParagraph {
            at: EditPosition::new(all_paragraphs(s)[0], 0, Affinity::After),
        })],
    );
    assert_eq!(all_paragraphs(&source).len(), 1);
    let changes = source.tracked_changes();
    assert_eq!(changes[0].formats, [FormatChange::List(false)]);
    assert_eq!(reviewed(&mut source, 0, false), item);
}

#[test]
fn the_review_of_a_listed_change_leaves_the_other_changes_on_its_text() {
    let original = concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">one </w:t></w:r>"#,
        r#"<w:ins w:id="7" w:author="Bob"><w:r><w:t>two</w:t></w:r></w:ins></w:p>"#
    );
    let mut source = after(
        original,
        &[
            (AUTHOR, &|s| {
                paragraph_format(
                    s,
                    (0, 0),
                    vec![ParagraphProperty::Alignment(Some(Alignment::End))],
                )
            }),
            (AUTHOR, &|s| run_format(s, (0, 3), BOLD.to_vec())),
        ],
    );
    let kinds = |source: &SourceDocument| -> Vec<TrackedChangeKind> {
        source
            .tracked_changes()
            .iter()
            .map(|change| change.kind)
            .collect()
    };
    let all = [
        TrackedChangeKind::ParagraphFormatting,
        TrackedChangeKind::Formatting,
        TrackedChangeKind::Insertion,
    ];
    assert_eq!(kinds(&source), all);
    for (index, kind) in all.into_iter().enumerate() {
        for accept in [true, false] {
            let left = reviewed(&mut source, index, accept);
            let holds = [
                left.contains("pPrChange"),
                left.contains("rPrChange"),
                left.contains("<w:ins "),
            ];
            let wanted: Vec<bool> = all.iter().map(|other| *other != kind).collect();
            assert_eq!(holds.to_vec(), wanted, "{kind:?} {accept}: {left}");
        }
    }
    // A range without a scope takes them all, as Word's Accept does on a selection.
    let range = span(&source, (0, 0), (0, 7));
    source
        .apply(
            &[Edit::AcceptRevisions { range, scope: None }],
            None,
            HistoryMode::New,
        )
        .unwrap();
    assert_eq!(kinds(&source), []);
}

#[test]
fn a_rejection_keeps_the_tracked_change_of_a_formatted_mark() {
    let original = concat!(
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="4" w:author="Bob"/></w:rPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p>"#,
        "<w:p><w:r><w:t>two</w:t></w:r></w:p>"
    );
    let mut source = after(
        original,
        &[(AUTHOR, &|s| Edit::SetMarkProperties {
            paragraph: all_paragraphs(s)[0],
            properties: BOLD.to_vec(),
        })],
    );
    let text = body(&source);
    let mark = r#"<w:ins w:id="4" w:author="Bob"/>"#;
    assert!(
        text.contains(&format!("{mark}<w:b/>{}", run_record(5, ""))),
        "{text}"
    );
    let edit = Edit::ReviewAll {
        author: Some(AUTHOR.to_owned()),
        accept: false,
    };
    assert_eq!(body_after(&mut source, edit), original);
}

/// The edit of Enter at the byte `offset` of the first paragraph.
fn entered(source: &SourceDocument, offset: usize) -> Edit {
    Edit::SplitParagraph {
        at: EditPosition::new(all_paragraphs(source)[0], offset, Affinity::Before),
    }
}

#[test]
fn both_halves_of_a_split_keep_the_record_of_their_formatting() {
    let center = vec![ParagraphProperty::Alignment(Some(Alignment::Center))];
    let reject = || Edit::ReviewAll {
        author: None,
        accept: false,
    };
    let mut tracked = after(
        PLAIN,
        &[
            (AUTHOR, &|s| paragraph_format(s, (0, 0), center.clone())),
            (AUTHOR, &|s| entered(s, 3)),
        ],
    );
    assert_eq!(body(&tracked).matches("<w:pPrChange ").count(), 2);
    let rejected = body_after(&mut tracked, reject());
    assert!(!rejected.contains("w:jc"), "{rejected}");
    // Enter by someone who does not track their edits.
    let centered = after(
        PLAIN,
        &[(AUTHOR, &|s| paragraph_format(s, (0, 0), center.clone()))],
    );
    let mut plain = open(&word_package(&body(&centered), |builder| builder));
    let split = entered(&plain, 3);
    plain.apply(&[split], None, HistoryMode::New).unwrap();
    assert_eq!(plain.tracked_changes()[0].text, "one\n two");
    let rejected = body_after(&mut plain, reject());
    assert!(!rejected.contains("w:jc"), "{rejected}");
    assert_eq!(all_paragraphs(&plain).len(), 2);
}

#[test]
fn enter_at_the_end_of_a_heading_is_taken_back_with_its_style() {
    let heading = concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>one</w:t></w:r></w:p>"#,
        "<w:p><w:r><w:t>two</w:t></w:r></w:p>"
    );
    let mut source = after(heading, &[(AUTHOR, &|s| entered(s, 3))]);
    let edit = Edit::ReviewAll {
        author: None,
        accept: false,
    };
    assert_eq!(body_after(&mut source, edit), heading);
}

#[test]
fn enter_in_bold_text_changes_the_standing_mark_as_a_suggestion_alone() {
    let bold = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>one two</w:t></w:r></w:p>";
    let reject = || Edit::ReviewAll {
        author: None,
        accept: false,
    };
    for offset in [3, 7] {
        let mut source = after(bold, &[(AUTHOR, &|s| entered(s, offset))]);
        let paragraph = all_paragraphs(&source)[1];
        let mark = source.mark_format(paragraph).unwrap().bold;
        // At the end, text typed in the new paragraph goes on in bold.
        assert_eq!(mark == TriState::On, offset == 7);
        let rejected = body_after(&mut source, reject());
        assert!(!rejected.contains("rPrChange"), "{rejected}");
        assert_eq!(
            rejected.matches("<w:b/>").count(),
            rejected.matches("<w:r>").count(),
            "{rejected}"
        );
    }
}

#[test]
fn a_rejected_deletion_of_formatted_text_brings_the_text_back_as_it_was() {
    let mut source = after(
        PLAIN,
        &[
            (AUTHOR, &|s| run_format(s, (0, 3), BOLD.to_vec())),
            (AUTHOR, &|s| Edit::ReplaceText {
                range: span(s, (0, 0), (0, 3)),
                text: String::new(),
            }),
        ],
    );
    let text = body(&source);
    assert!(text.contains("<w:delText>one</w:delText>"), "{text}");
    assert!(text.contains("rPrChange"), "{text}");
    let edit = Edit::ReviewAll {
        author: None,
        accept: false,
    };
    let rejected = body_after(&mut source, edit);
    assert!(!rejected.contains("<w:b/>"), "{rejected}");
    assert!(!rejected.contains("rPrChange"), "{rejected}");
}

#[test]
fn neighbors_with_the_same_change_make_one_and_others_their_own() {
    let three = concat!(
        "<w:p><w:r><w:t>one</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>two</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>three</w:t></w:r></w:p>"
    );
    let center = vec![ParagraphProperty::Alignment(Some(Alignment::Center))];
    let mut source = after(
        three,
        &[
            (AUTHOR, &|s| Edit::SetParagraphProperties {
                range: span(s, (0, 0), (1, 3)),
                properties: center.clone(),
            }),
            (AUTHOR, &|s| Edit::SetRunProperties {
                range: span(s, (0, 0), (2, 5)),
                properties: BOLD.to_vec(),
            }),
        ],
    );
    let listed: Vec<(TrackedChangeKind, String)> = source
        .tracked_changes()
        .into_iter()
        .map(|change| (change.kind, change.text))
        .collect();
    assert_eq!(
        listed,
        [
            (
                TrackedChangeKind::ParagraphFormatting,
                "one\ntwo".to_owned()
            ),
            (TrackedChangeKind::Formatting, "one\ntwo\nthree".to_owned()),
        ]
    );
    let characters = source.tracked_changes().remove(1);
    let authors = source
        .review_authors(characters.shown, Some(ChangeScope::Characters))
        .unwrap();
    assert_eq!(authors.into_iter().collect::<Vec<_>>(), [AUTHOR]);
    assert!(!reviewed(&mut source, 1, false).contains("rPrChange"));
    assert!(!reviewed(&mut source, 0, true).contains("pPrChange"));
}

#[test]
fn copied_and_cleared_formatting_is_tracked_too() {
    let original = concat!(
        "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>one</w:t></w:r></w:p>",
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>two</w:t></w:r></w:p>"#
    );
    let copy: &dyn Fn(&SourceDocument) -> Edit = &|s| Edit::CopyFormatting {
        from: EditPosition::new(all_paragraphs(s)[0], 0, Affinity::After),
        to: span(s, (1, 0), (1, 3)),
        paragraphs: true,
    };
    let clear_runs: &dyn Fn(&SourceDocument) -> Edit = &|s| Edit::ClearRunProperties {
        range: span(s, (1, 0), (1, 3)),
    };
    let clear_paragraph: &dyn Fn(&SourceDocument) -> Edit = &|s| Edit::ClearParagraphProperties {
        range: span(s, (1, 0), (1, 3)),
    };
    for steps in [vec![copy], vec![clear_runs, clear_paragraph]] {
        let steps: Vec<_> = steps.into_iter().map(|step| (AUTHOR, step)).collect();
        let mut source = after(original, &steps);
        assert_eq!(source.tracked_changes().len(), 2, "{}", body(&source));
        let edit = Edit::ReviewAll {
            author: None,
            accept: false,
        };
        assert_eq!(body_after(&mut source, edit), original);
    }
}
