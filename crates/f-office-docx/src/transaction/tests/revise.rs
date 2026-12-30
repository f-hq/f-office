//! Tests of the edits that write another copy's tracked changes and comments: the tracked
//! insertion and deletion of a range, set, taken away and split; a tracked change of a property
//! by a named author; the date of a tracked edit; an edit from outside the editing, which a
//! document that tracks its changes does not track; and a comment's marks moved.

use std::ops::Range;
use std::sync::Arc;

use f_office_xml::{Limits, XmlPart};

use super::super::{
    Edit, EditDefinitions, EditPosition, EditRange, HistoryMode, PropertyOwner, Refusal,
    RevisionMark, SourceDocument,
};
use super::package::{apply_checked_by, body as package_body, word_package};
use super::{body, document, paragraphs};
use crate::MarkupMode;
use crate::text_source::Affinity;

/// A source of the body `xml`, whose deleted text is part of its text.
fn marked(xml: &str) -> SourceDocument {
    let bytes = Arc::from(document(xml).into_bytes());
    let part = XmlPart::parse(bytes, &Limits::default(), &[]).unwrap();
    SourceDocument::new(part, MarkupMode::InlineMarkup, EditDefinitions::default())
}

/// The bytes `bytes` of the first paragraph of `source`.
fn bytes_of(source: &SourceDocument, bytes: Range<usize>) -> EditRange {
    let paragraph = paragraphs(source.main())[0];
    EditRange::new(
        EditPosition::new(paragraph, bytes.start, Affinity::After),
        EditPosition::new(paragraph, bytes.end, Affinity::Before),
    )
}

/// The mark of `author` on a fixed date.
fn by(author: &str) -> RevisionMark {
    RevisionMark::new(author, Some("2026-12-30T10:00:00Z".to_owned()))
}

/// Sets the tracked changes of the bytes `bytes` of the first paragraph of `source`.
fn set(
    source: &mut SourceDocument,
    bytes: Range<usize>,
    inserted: Option<&str>,
    deleted: Option<&str>,
) -> Result<(), Refusal> {
    let edit = Edit::SetRevisions {
        range: bytes_of(source, bytes),
        inserted: inserted.map(by),
        deleted: deleted.map(by),
    };
    source
        .apply(&[edit], None, HistoryMode::Outside)
        .map(|_| ())
}

/// Each span of the first paragraph of `source`: its text, who inserted it and who deleted it.
fn spans(source: &SourceDocument) -> Vec<(String, String, String)> {
    let paragraph = paragraphs(source.main())[0];
    let text = source.text(paragraph).unwrap().text().to_owned();
    let author = |mark: &Option<RevisionMark>| {
        mark.as_ref()
            .map_or_else(String::new, |mark| mark.author.clone())
    };
    source
        .paragraph_elements(paragraph)
        .unwrap()
        .spans
        .iter()
        .map(|span| {
            (
                text[span.range.clone()].to_owned(),
                author(&span.inserted),
                author(&span.deleted),
            )
        })
        .collect()
}

/// The spans that `expected` names.
fn expected(expected: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    expected
        .iter()
        .map(|(text, inserted, deleted)| {
            (
                (*text).to_owned(),
                (*inserted).to_owned(),
                (*deleted).to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_range_becomes_a_tracked_insertion_and_a_deletion_within_it() {
    let mut source = marked("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>abcdef</w:t></w:r></w:p>");
    set(&mut source, 1..5, Some("Ada"), None).unwrap();
    set(&mut source, 2..3, Some("Ada"), Some("Bo")).unwrap();
    assert_eq!(
        spans(&source),
        expected(&[
            ("a", "", ""),
            ("b", "Ada", ""),
            ("c", "Ada", "Bo"),
            ("de", "Ada", ""),
            ("f", "", ""),
        ])
    );
    let xml = body(&source);
    assert!(xml.contains("<w:delText>c</w:delText>"), "{xml}");
    assert!(
        xml.contains(r#"w:author="Bo" w:date="2026-12-30T10:00:00Z""#),
        "{xml}"
    );
}

#[test]
fn a_cleared_range_leaves_the_text_and_no_empty_change() {
    let mut source = marked(concat!(
        r#"<w:p><w:r><w:t>a</w:t></w:r><w:del w:id="1" w:author="Bo"><w:r><w:delText>bcd</w:delText></w:r></w:del>"#,
        r#"<w:ins w:id="2" w:author="Ada"><w:r><w:t>e</w:t></w:r></w:ins></w:p>"#,
    ));
    set(&mut source, 2..3, None, None).unwrap();
    assert_eq!(
        spans(&source),
        expected(&[
            ("a", "", ""),
            ("b", "", "Bo"),
            ("c", "", ""),
            ("d", "", "Bo"),
            ("e", "Ada", ""),
        ])
    );
    set(&mut source, 0..5, None, None).unwrap();
    let xml = body(&source);
    assert!(
        !xml.contains("<w:ins") && !xml.contains("<w:del"),
        "a change stays: {xml}"
    );
    assert_eq!(super::texts(&source), ["abcde"]);
}

#[test]
fn the_revisions_of_a_link_stay_within_it() {
    let mut source = marked(concat!(
        r#"<w:p><w:r><w:t>a</w:t></w:r><w:hyperlink w:anchor="x"><w:r><w:t>bc</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:t>d</w:t></w:r></w:p>"#,
    ));
    set(&mut source, 0..3, None, Some("Bo")).unwrap();
    assert_eq!(
        spans(&source),
        expected(&[("a", "", "Bo"), ("bc", "", "Bo"), ("d", "", "")])
    );
    let xml = body(&source);
    assert!(
        xml.contains(r#"<w:hyperlink w:anchor="x"><w:del "#),
        "{xml}"
    );
}

#[test]
fn a_tracked_change_of_a_property_takes_its_author_and_a_number_of_its_own() {
    let mut source =
        marked(r#"<w:p><w:ins w:id="7" w:author="Z"><w:r><w:t>ab</w:t></w:r></w:ins></w:p>"#);
    let edit = Edit::SetPropertyRevision {
        owner: PropertyOwner::Runs(bytes_of(&source, 0..2)),
        name: "w:rPrChange".to_owned(),
        xml: "<w:rPrChange><w:rPr/></w:rPrChange>".to_owned(),
        mark: by("Ada"),
    };
    source.apply(&[edit], None, HistoryMode::Outside).unwrap();
    let xml = body(&source);
    assert!(xml.contains(r#"w:id="8""#), "{xml}");
    let elements = source
        .paragraph_elements(paragraphs(source.main())[0])
        .unwrap();
    let change = &elements.spans[0].run[0];
    assert_eq!(change.revision, Some(by("Ada")));
    assert_eq!(change.xml, "<w:rPrChange><w:rPr/></w:rPrChange>");
}

#[test]
fn a_property_that_is_no_tracked_change_takes_no_author() {
    let mut source = marked("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    let edit = Edit::SetPropertyRevision {
        owner: PropertyOwner::Runs(bytes_of(&source, 0..2)),
        name: "w:b".to_owned(),
        xml: "<w:b/>".to_owned(),
        mark: by("Ada"),
    };
    assert_eq!(
        source.apply(&[edit], None, HistoryMode::Outside),
        Err(Refusal::InvalidValue)
    );
}

#[test]
fn a_tracked_edit_records_the_revision_date() {
    let mut source = marked("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_revision_date(Some("2026-12-30T10:00:00Z".to_owned()));
    source.set_own_tracking(true);
    let typed = |source: &SourceDocument| Edit::ReplaceText {
        range: bytes_of(source, 1..2),
        text: "X".to_owned(),
    };
    source
        .apply(&[typed(&source)], None, HistoryMode::New)
        .unwrap();
    let xml = body(&source);
    assert_eq!(xml.matches(r#"w:date="2026-12-30T10:00:00Z""#).count(), 2);
}

#[test]
fn an_edit_from_outside_the_editing_is_not_tracked() {
    let mut source = marked("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let edit = Edit::ReplaceText {
        range: bytes_of(&source, 1..2),
        text: "X".to_owned(),
    };
    source.apply(&[edit], None, HistoryMode::Outside).unwrap();
    assert_eq!(body(&source), "<w:p><w:r><w:t>aX</w:t></w:r></w:p>");
}

#[test]
fn a_comment_moves_with_its_replies() {
    let plain = word_package("<w:p><w:r><w:t>Part one</w:t></w:r></w:p>", |builder| {
        builder
    });
    let steps: [&dyn Fn(&SourceDocument) -> Edit; 3] = [
        &|source| Edit::AddComment {
            range: bytes_of(source, 0..4),
            text: "Check".to_owned(),
            date: None,
        },
        &|_| Edit::ReplyToComment {
            comment: "0".to_owned(),
            text: "Done".to_owned(),
            date: None,
        },
        &|source| Edit::MoveComment {
            comment: "0".to_owned(),
            range: bytes_of(source, 5..8),
        },
    ];
    let mut bytes = plain;
    for step in steps {
        bytes = apply_checked_by(&bytes, Some("Ada"), |source| vec![step(source)]).bytes;
    }
    let xml = package_body(&super::package::open(&bytes));
    assert!(
        xml.contains(concat!(
            r#"<w:commentRangeStart w:id="0"/><w:commentRangeStart w:id="1"/><w:r><w:t>one</w:t></w:r>"#,
            r#"<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>"#,
        )),
        "{xml}"
    );
    assert_eq!(xml.matches("<w:commentRangeStart").count(), 2, "{xml}");
}

#[test]
fn deleted_text_that_goes_takes_its_tracked_change_along() {
    let mut source = marked(
        r#"<w:p><w:del w:id="1" w:author="Bo"><w:r><w:delText>gone</w:delText></w:r></w:del></w:p>"#,
    );
    let whole = bytes_of(&source, 0..4);
    let edit = |range, text: &str| Edit::ReplaceText {
        range,
        text: text.to_owned(),
    };
    source
        .apply(&[edit(whole, "")], None, HistoryMode::Outside)
        .unwrap();
    assert_eq!(body(&source), "<w:p></w:p>");
    let start = bytes_of(&source, 0..0);
    source
        .apply(&[edit(start, "new")], None, HistoryMode::Outside)
        .unwrap();
    assert_eq!(
        spans(&source),
        [("new".into(), String::new(), String::new())]
    );
}

#[test]
fn text_goes_in_beside_a_text_element_without_text() {
    for (xml, at, wanted) in [
        (
            "<w:p><w:r><w:t>a</w:t></w:r><w:r><w:t/></w:r></w:p>",
            1,
            "ab",
        ),
        ("<w:p><w:r><w:t/></w:r></w:p>", 0, "b"),
    ] {
        let mut source = marked(xml);
        let edit = Edit::ReplaceText {
            range: bytes_of(&source, at..at),
            text: "b".to_owned(),
        };
        source.apply(&[edit], None, HistoryMode::New).unwrap();
        let paragraph = paragraphs(source.main())[0];
        assert_eq!(source.text(paragraph).unwrap().text(), wanted);
    }
}
