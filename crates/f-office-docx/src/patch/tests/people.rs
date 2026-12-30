//! Tests of the people part that a list writes for the authors of its tracked changes and its
//! comments: after the authors that the document has, by name alone, once every other
//! operation is done.

use super::comments::{add_root_comment, apply_bytes, assert_package_valid};
use super::{File, has_part, part_text, path, replace_text};
use crate::patch::{EditOptions, Operation, Payload, Position, TrackChanges, Verb};
use crate::testing::DOCUMENT;

const PEOPLE: &str = "word/people.xml";
const RELATIONSHIPS: &str = "word/_rels/document.xml.rels";

/// A paragraph with a change of Zoe and one without a change.
const BODY: &str = concat!(
    r#"<w:p><w:ins w:id="1" w:author="Zoe"><w:r><w:t>new</w:t></w:r></w:ins></w:p>"#,
    "<w:p><w:r><w:t>Hello world</w:t></w:r></w:p>",
);

/// The options of a list whose tracked changes are Alice's.
fn tracked() -> EditOptions {
    EditOptions {
        track_changes: Some(TrackChanges::new("Alice".to_owned())),
        ..EditOptions::default()
    }
}

/// The names of the people part of `bytes`, in its order.
fn people(bytes: &[u8]) -> Vec<String> {
    part_text(bytes, PEOPLE)
        .split(r#"<w15:person w15:author=""#)
        .skip(1)
        .map(|rest| rest.split_once(r#""/>"#).unwrap().0.to_owned())
        .collect()
}

/// The operation that adds `value` last in the element `element` of the part `part`.
fn append(part: &str, element: &str, value: &str) -> Operation {
    let mut operation = super::with_value(super::at(Verb::Add, path(element)), value);
    operation.part = Some(part.to_owned());
    operation.pos = Some(Position::Append);
    operation
}

#[test]
fn the_authors_of_a_list_come_after_those_of_the_document() {
    let file = File::new(BODY);
    let list = [
        replace_text("p2", "world", "there"),
        add_root_comment("p1", None, "Bob", "Why?"),
    ];
    let bytes = apply_bytes(&file.bytes, &list, &tracked());
    assert_eq!(people(&bytes), ["Zoe", "Alice", "Bob"]);
    assert_package_valid(&bytes);
    // Another list of the same authors leaves the part as it is.
    let again = [add_root_comment("p1", None, "Bob", "And this?")];
    let after = apply_bytes(&bytes, &again, &tracked());
    assert_eq!(part_text(&after, PEOPLE), part_text(&bytes, PEOPLE));
}

#[test]
fn a_list_without_a_tracked_change_or_a_comment_names_nobody() {
    let file = File::new(BODY);
    let direct = [replace_text("p2", "world", "there")];
    let bytes = apply_bytes(&file.bytes, &direct, &EditOptions::default());
    assert!(!has_part(&bytes, PEOPLE));
    // The settings of tracked changes alone write no change.
    let bytes = apply_bytes(&file.bytes, &[], &tracked());
    assert!(!has_part(&bytes, PEOPLE));
}

#[test]
fn the_people_part_takes_an_id_that_no_relationship_of_the_list_has() {
    let file = File::new(BODY);
    let link = r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/>"#;
    let list = [
        append(RELATIONSHIPS, "Relationships", link),
        replace_text("p2", "world", "there"),
    ];
    let bytes = apply_bytes(&file.bytes, &list, &tracked());
    let relationships = part_text(&bytes, RELATIONSHIPS);
    assert_eq!(relationships.matches(r#"Id="rId1""#).count(), 1);
    assert!(relationships.contains(r#"Id="rId2""#), "{relationships}");
    assert_eq!(people(&bytes), ["Zoe", "Alice"]);
    assert_package_valid(&bytes);
}

#[test]
fn a_people_part_that_the_list_replaces_takes_the_authors_that_it_lacks() {
    let file = File::new(BODY);
    let named = apply_bytes(
        &file.bytes,
        &[replace_text("p2", "world", "there")],
        &tracked(),
    );
    let mut replace = Operation::new(Verb::Replace);
    replace.part = Some(PEOPLE.to_owned());
    replace.payload = Some(Payload::Value(
        r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:person w15:author="Xray"/></w15:people>"#
            .to_owned(),
    ));
    let list = [replace, replace_text("p2", "Hello", "Bye")];
    let bytes = apply_bytes(&named, &list, &tracked());
    assert_eq!(people(&bytes), ["Xray", "Zoe", "Alice"]);
}

#[test]
fn a_list_that_removes_the_people_part_gets_no_new_one() {
    let file = File::new(BODY);
    let named = apply_bytes(
        &file.bytes,
        &[replace_text("p2", "world", "there")],
        &tracked(),
    );
    let mut remove = Operation::new(Verb::Remove);
    remove.part = Some(PEOPLE.to_owned());
    let list = [remove, replace_text("p2", "Hello", "Bye")];
    let bytes = apply_bytes(&named, &list, &tracked());
    assert!(!has_part(&bytes, PEOPLE));
    assert!(part_text(&bytes, DOCUMENT).contains("Bye"));
}
