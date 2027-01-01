//! Tests of moved text while the document tracks its changes: the two halves of the move within
//! ranges of one name, over the marks of paragraphs too; the author's own insertion, which moves
//! without a new change; and the review of one half, which takes the other one, so that the text
//! ends at one place.

use std::ops::Range;

use super::super::{
    Edit, EditPosition, EditRange, HistoryMode, PasteFormat, PropertyOwner, RevisionMark,
    SourceDocument, TrackedChangeKind,
};
use super::package::{
    Applied, all_paragraphs, apply_checked, apply_checked_at, apply_checked_by, body,
    open_accepted, word_package,
};
use crate::testing::WordParts;
use crate::text_source::Affinity;

/// The place of a byte in the text of a paragraph: the index of the paragraph and the byte.
type Place = (usize, usize);

/// The revision date of the moves.
const DATE: &str = "2026-12-31T10:11:12Z";

/// Three paragraphs of text.
const TEXT: &str = concat!(
    r#"<w:p><w:r><w:t xml:space="preserve">one two three</w:t></w:r></w:p>"#,
    "<w:p><w:r><w:t>four</w:t></w:r></w:p>",
    "<w:p><w:r><w:t>five</w:t></w:r></w:p>"
);

/// A package that tracks its changes, whose body is `body`.
fn tracking(body: &str) -> Vec<u8> {
    word_package(body, |builder| {
        builder.word_part(
            "rIdSettings",
            "settings",
            "settings.xml",
            "settings",
            "<w:trackRevisions/>",
        )
    })
}

fn place(source: &SourceDocument, (index, offset): Place, affinity: Affinity) -> EditPosition {
    EditPosition::new(all_paragraphs(source)[index], offset, affinity)
}

/// The edits that move the text from `from` to `to`, to the place `at`.
fn move_of(source: &SourceDocument, (from, to): (Place, Place), at: Place) -> Vec<Edit> {
    let range = EditRange::new(
        place(source, from, Affinity::After),
        place(source, to, Affinity::Before),
    );
    let fragment = source.copy(range).unwrap();
    vec![
        Edit::Paste {
            range: EditRange::caret(place(source, at, Affinity::After)),
            fragment,
            format: PasteFormat::KeepSource,
        },
        Edit::FinishMove {
            from: range,
            to: EditRange::new(
                place(source, at, Affinity::Before),
                place(source, at, Affinity::After),
            ),
        },
    ]
}

/// The document whose body is `text` after a tracked move by Alice.
fn moved(text: &str, range: (Place, Place), at: Place) -> Applied {
    apply_checked_at(&tracking(text), (Some("Alice"), Some(DATE)), |source| {
        move_of(source, range, at)
    })
}

/// The text that a reader sees with every change accepted (`accept`) or rejected in the
/// document of `applied`, reviewed at the bytes `at` of the paragraph `index` only.
fn reviewed(applied: &Applied, accept: bool, index: usize, at: Range<usize>) -> (String, String) {
    let after = apply_checked(&applied.bytes, |source| {
        let range = EditRange::new(
            place(source, (index, at.start), Affinity::After),
            place(source, (index, at.end), Affinity::Before),
        );
        vec![if accept {
            Edit::AcceptRevisions { range, scope: None }
        } else {
            Edit::RejectRevisions { range, scope: None }
        }]
    });
    (after.source.plain_text(None), body(&after.source))
}

#[test]
fn a_moved_word_becomes_the_two_halves_of_one_move() {
    let applied = moved(TEXT, ((0, 4), (0, 8)), (1, 4));
    let xml = body(&applied.source);
    for part in ["moveFrom", "moveTo"] {
        for element in [
            format!("<w:{part} "),
            format!("<w:{part}RangeStart "),
            format!("<w:{part}RangeEnd "),
        ] {
            assert_eq!(xml.matches(&element).count(), 1, "{element} in {xml}");
        }
    }
    let names: Vec<&str> = xml.split("w:name=\"").skip(1).collect();
    let names: Vec<&str> = names
        .iter()
        .map(|at| at.split('"').next().unwrap())
        .collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[0], names[1], "the halves share the name of the move");
    assert!(!xml.contains("w:delText") && !xml.contains("<w:ins ") && !xml.contains("<w:del "));
}

#[test]
fn a_moved_word_shows_at_both_places_until_a_review() {
    let applied = moved(TEXT, ((0, 4), (0, 8)), (1, 4));
    assert_eq!(
        applied.source.plain_text(None),
        "one two three\nfourtwo \nfive"
    );
    let kinds: Vec<TrackedChangeKind> = (applied.source.tracked_changes().into_iter())
        .map(|change| change.kind)
        .collect();
    assert_eq!(
        kinds,
        [TrackedChangeKind::MoveFrom, TrackedChangeKind::MoveTo]
    );
    let accepted = open_accepted(&applied.bytes);
    assert_eq!(accepted.plain_text(None), "one three\nfourtwo \nfive");
}

#[test]
fn a_review_of_either_half_takes_the_whole_move() {
    let applied = moved(TEXT, ((0, 4), (0, 8)), (1, 4));
    for (index, at) in [(0, 4..8), (0, 5..5), (1, 4..8), (1, 6..6)] {
        let (text, xml) = reviewed(&applied, true, index, at.clone());
        assert_eq!(text, "one three\nfourtwo \nfive", "{index} {at:?}");
        assert!(!xml.contains("w:move"), "{xml}");
        let (text, xml) = reviewed(&applied, false, index, at.clone());
        assert_eq!(text, "one two three\nfour\nfive", "{index} {at:?}");
        assert!(!xml.contains("w:move"), "{xml}");
    }
    // A review of a part of a half leaves the rest of the move.
    let (text, xml) = reviewed(&applied, true, 1, 4..5);
    assert_eq!(text, "one two three\nfourtwo \nfive");
    assert!(xml.contains("<w:moveFrom ") && xml.contains("<w:moveTo "));
}

#[test]
fn moved_paragraphs_take_their_marks_along() {
    // From the start of the first paragraph to the start of the second: the whole paragraph.
    let applied = moved(TEXT, ((0, 0), (1, 0)), (2, 0));
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:moveFrom ").count(), 2, "{xml}");
    assert_eq!(xml.matches("<w:moveTo ").count(), 2, "{xml}");
    assert_eq!(
        applied.source.plain_text(None),
        "one two three\nfour\none two three\nfive"
    );
    assert_eq!(
        open_accepted(&applied.bytes).plain_text(None),
        "four\none two three\nfive"
    );
}

#[test]
fn a_review_of_a_moved_paragraph_leaves_it_at_one_place() {
    let applied = moved(TEXT, ((0, 0), (1, 0)), (2, 0));
    for (index, at) in [(0, 0..13), (2, 0..13)] {
        // The range over the paragraph and its mark.
        for accept in [true, false] {
            let after = apply_checked(&applied.bytes, |source| {
                let range = EditRange::new(
                    place(source, (index, at.start), Affinity::After),
                    place(source, (index + 1, 0), Affinity::Before),
                );
                vec![if accept {
                    Edit::AcceptRevisions { range, scope: None }
                } else {
                    Edit::RejectRevisions { range, scope: None }
                }]
            });
            let want = if accept {
                "four\none two three\nfive"
            } else {
                "one two three\nfour\nfive"
            };
            assert_eq!(after.source.plain_text(None), want, "{index} {accept}");
            let xml = body(&after.source);
            assert!(!xml.contains("w:move"), "{index} {accept}: {xml}");
        }
    }
}

#[test]
fn each_listed_change_of_a_moved_paragraph_reviews_the_whole_move() {
    let applied = moved(TEXT, ((0, 0), (1, 0)), (2, 0));
    let count = applied.source.tracked_changes().len();
    assert_eq!(count, 2, "a change for each half");
    for index in 0..count {
        for (accept, want) in [
            (true, "four\none two three\nfive"),
            (false, "one two three\nfour\nfive"),
        ] {
            let after = apply_checked(&applied.bytes, |source| {
                let change = &source.tracked_changes()[index];
                let (range, scope) = (change.shown, Some(change.kind.scope()));
                vec![if accept {
                    Edit::AcceptRevisions { range, scope }
                } else {
                    Edit::RejectRevisions { range, scope }
                }]
            });
            assert_eq!(after.source.plain_text(None), want, "{index} {accept}");
            let xml = body(&after.source);
            assert!(!xml.contains("w:move"), "{index} {accept}: {xml}");
        }
    }
}

#[test]
fn a_move_within_a_paragraph_and_back_before_the_text() {
    let applied = moved(TEXT, ((0, 8), (0, 13)), (0, 0));
    assert_eq!(
        applied.source.plain_text(None),
        "threeone two three\nfour\nfive"
    );
    assert_eq!(
        open_accepted(&applied.bytes).plain_text(None),
        "threeone two \nfour\nfive"
    );
    let (text, _) = reviewed(&applied, false, 0, 2..2);
    assert_eq!(text, "one two three\nfour\nfive");
}

#[test]
fn an_own_insertion_moves_without_a_trace_at_its_old_place() {
    let text = concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">one </w:t></w:r>"#,
        r#"<w:ins w:id="1" w:author="Alice"><w:r><w:t>new</w:t></w:r></w:ins></w:p>"#,
        "<w:p><w:r><w:t>four</w:t></w:r></w:p>"
    );
    let applied = moved(text, ((0, 4), (0, 7)), (1, 4));
    let xml = body(&applied.source);
    assert!(!xml.contains("w:move") && !xml.contains("<w:del "), "{xml}");
    assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
    assert_eq!(applied.source.plain_text(None), "one \nfournew");
}

#[test]
fn a_move_is_plain_while_the_document_tracks_nothing() {
    let applied = apply_checked(&word_package(TEXT, |builder| builder), |source| {
        move_of(source, ((0, 4), (0, 8)), (1, 4))
    });
    assert_eq!(applied.source.plain_text(None), "one three\nfourtwo \nfive");
    assert!(!body(&applied.source).contains("w:move"));
}

#[test]
fn a_move_without_a_date_is_a_deletion_and_an_insertion() {
    let applied = apply_checked_by(&tracking(TEXT), Some("Alice"), |source| {
        move_of(source, ((0, 4), (0, 8)), (1, 4))
    });
    let xml = body(&applied.source);
    assert!(!xml.contains("w:move"), "{xml}");
    assert!(xml.contains("<w:del ") && xml.contains("<w:ins "), "{xml}");
}

#[test]
fn a_move_in_the_view_without_changes_hides_what_moved_away() {
    let original = tracking(TEXT);
    let mut source = open_accepted(&original);
    source.set_revision_author(Some("Alice".to_owned()));
    source.set_revision_date(Some(DATE.to_owned()));
    let edits = move_of(&source, ((0, 4), (0, 8)), (1, 4));
    let commit = source.apply(&edits, None, HistoryMode::New).unwrap();
    assert_eq!(source.plain_text(None), "one three\nfourtwo \nfive");
    let end = commit
        .positions
        .map(place(&source, (0, 13), Affinity::Before));
    assert_eq!(end.offset, 9, "the places after the text move");
    assert!(body(&source).contains("<w:moveFrom "));
}

/// The edit that makes the bytes `bytes` of the paragraph `index` a half of the move `name` by
/// Bo: inserted there for `inserted`, and else deleted there.
fn half(
    source: &SourceDocument,
    (index, bytes): (usize, Range<usize>),
    (name, inserted): (&str, bool),
) -> Edit {
    let mark = RevisionMark::new("Bo", Some(DATE.to_owned())).of_move(name);
    let (own, other) = (inserted.then(|| mark.clone()), (!inserted).then_some(mark));
    Edit::SetRevisions {
        range: EditRange::new(
            place(source, (index, bytes.start), Affinity::After),
            place(source, (index, bytes.end), Affinity::Before),
        ),
        inserted: own,
        deleted: other,
    }
}

/// The name of a move of another copy.
const NAME: &str = "move1a.3";

/// The three paragraphs with a word of the first and the whole second as the halves of [`NAME`].
fn with_two_halves() -> Applied {
    apply_checked(&word_package(TEXT, |builder| builder), |source| {
        vec![
            half(source, (0, 4..8), (NAME, false)),
            half(source, (1, 0..4), (NAME, true)),
        ]
    })
}

#[test]
fn the_halves_of_another_copys_move_stand_within_ranges_of_its_name() {
    let first = with_two_halves();
    let xml = body(&first.source);
    for part in ["moveFrom", "moveTo"] {
        for mark in [" ", "RangeStart ", "RangeEnd "] {
            let element = format!("<w:{part}{mark}");
            assert_eq!(xml.matches(&element).count(), 1, "{element} in {xml}");
        }
    }
    assert_eq!(xml.matches(r#"w:name="move1a.3""#).count(), 2, "{xml}");
    let named = |source: &SourceDocument, index: usize| {
        let elements = source.paragraph_elements(all_paragraphs(source)[index]);
        let spans = elements.unwrap().spans.into_iter();
        let marks = spans.filter_map(|span| span.inserted.or(span.deleted));
        marks.filter_map(|mark| mark.moved).collect::<Vec<_>>()
    };
    assert_eq!(
        (named(&first.source, 0), named(&first.source, 1)),
        (vec![NAME.to_owned()], vec![NAME.to_owned()])
    );
}

#[test]
fn a_range_of_a_move_follows_the_text_of_its_half() {
    let first = with_two_halves();
    // More text of the same half widens its range, and a part that goes leaves the rest.
    let wider = apply_checked(&first.bytes, |source| {
        vec![
            half(source, (2, 0..4), (NAME, true)),
            Edit::SetRevisions {
                range: EditRange::new(
                    place(source, (0, 4), Affinity::After),
                    place(source, (0, 6), Affinity::Before),
                ),
                inserted: None,
                deleted: None,
            },
        ]
    });
    let xml = body(&wider.source);
    assert_eq!(xml.matches("<w:moveToRangeStart ").count(), 1, "{xml}");
    assert_eq!(xml.matches("<w:moveTo ").count(), 2, "{xml}");
    assert!(
        xml.rsplit("</w:moveTo>")
            .next()
            .unwrap()
            .starts_with("<w:moveToRangeEnd ")
    );
    assert_eq!(xml.matches("<w:moveFromRangeStart ").count(), 1, "{xml}");
    // The last part of a half takes its range with it.
    let gone = apply_checked(&wider.bytes, |source| {
        vec![Edit::SetRevisions {
            range: EditRange::new(
                place(source, (0, 0), Affinity::After),
                place(source, (0, 13), Affinity::Before),
            ),
            inserted: None,
            deleted: None,
        }]
    });
    let xml = body(&gone.source);
    assert!(!xml.contains("w:moveFrom"), "{xml}");
    assert_eq!(xml.matches("<w:moveToRange").count(), 2, "{xml}");
}

#[test]
fn a_moved_mark_of_another_copy_stands_within_the_range() {
    let applied = apply_checked(&word_package(TEXT, |builder| builder), |source| {
        vec![
            half(source, (0, 0..13), ("move1a.3", false)),
            Edit::SetPropertyRevision {
                owner: PropertyOwner::Mark(all_paragraphs(source)[0]),
                name: "w:moveFrom".to_owned(),
                xml: "<w:moveFrom/>".to_owned(),
                mark: RevisionMark::new("Bo", Some(DATE.to_owned())).of_move("move1a.3"),
            },
        ]
    });
    let xml = body(&applied.source);
    assert_eq!(xml.matches("<w:moveFromRangeStart ").count(), 1, "{xml}");
    assert!(xml.contains("</w:p><w:p><w:moveFromRangeEnd "), "{xml}");
    let elements = applied
        .source
        .paragraph_elements(all_paragraphs(&applied.source)[0]);
    let mark = elements.unwrap().mark.remove(0).revision.unwrap();
    assert_eq!(mark.moved.as_deref(), Some("move1a.3"));
}
