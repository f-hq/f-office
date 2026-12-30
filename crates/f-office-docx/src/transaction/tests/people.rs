//! Tests of the people part that an edit writes for a new author of a tracked change or a
//! comment: the authors that the document has come first, in the order that gives them their
//! colors, then the new one; an author whom the part names adds nothing; an entry holds the
//! name alone; and an undo takes the part back, which [`apply_checked_by`] checks for each edit.

use super::super::{Edit, EditPosition, EditRange, SourceDocument};
use super::package::{all_paragraphs, apply_checked_by, open, part_text, word_package};
use crate::authors::AuthorOrder;
use crate::testing::DOCUMENT;
use crate::text_source::Affinity;

/// The people part of the tests' packages.
const PEOPLE: &str = "word/people.xml";

/// A body with an insertion by Zoe, a deletion by Bob and plain text.
const CHANGED: &str = concat!(
    r#"<w:p><w:ins w:id="1" w:author="Zoe"><w:r><w:t>new</w:t></w:r></w:ins>"#,
    r#"<w:del w:id="2" w:author="Bob"><w:r><w:delText>old</w:delText></w:r></w:del>"#,
    r#"<w:r><w:t xml:space="preserve"> text</w:t></w:r></w:p>"#,
);

/// The edit that comments on the first two characters of the first paragraph of `source`.
fn comment(source: &SourceDocument) -> Edit {
    let paragraph = all_paragraphs(source)[0];
    Edit::AddComment {
        range: EditRange::new(
            EditPosition::new(paragraph, 0, Affinity::After),
            EditPosition::new(paragraph, 2, Affinity::Before),
        ),
        text: "Why?".to_owned(),
        date: None,
    }
}

/// The names of the people part of `bytes`, in its order.
fn people(bytes: &[u8]) -> Vec<String> {
    let xml = part_text(bytes, PEOPLE).unwrap();
    xml.split(r#"<w15:person w15:author=""#)
        .skip(1)
        .map(|rest| rest.split_once(r#""/>"#).unwrap().0.to_owned())
        .collect()
}

/// The authors of the package `bytes` in the order in which a new reader numbers them.
fn numbered(bytes: &[u8]) -> Vec<String> {
    let limits = f_office_opc::Limits::default();
    let package = f_office_opc::Package::open(bytes, &limits).unwrap();
    let mut warnings = crate::Warnings::new();
    let relationships = crate::parts::relationships(&package, DOCUMENT, &mut warnings).unwrap();
    let mut trees = crate::parts::PartTrees::default();
    AuthorOrder::read(&package, &mut trees, DOCUMENT, relationships)
        .names()
        .to_vec()
}

/// The package [`CHANGED`] with a people part of the entries `entries`.
fn with_people(entries: &str) -> Vec<u8> {
    let xml = format!(
        r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">{entries}</w15:people>"#
    );
    word_package(CHANGED, |builder| {
        builder
            .relationship(DOCUMENT, "rIdPeople", "people", "people.xml")
            .part(PEOPLE, xml)
    })
}

#[test]
fn a_new_author_comes_after_the_authors_that_the_document_has() {
    let original = word_package(CHANGED, |builder| builder);
    let before = numbered(&original);
    assert_eq!(before, ["Zoe", "Bob"]);
    let applied = apply_checked_by(&original, Some("Alice"), |source| vec![comment(source)]);
    assert_eq!(people(&applied.bytes), ["Zoe", "Bob", "Alice"]);
    assert_eq!(numbered(&applied.bytes), ["Zoe", "Bob", "Alice"]);
}

#[test]
fn a_comment_names_its_author_in_a_document_without_authors() {
    let original = word_package("<w:p><w:r><w:t>text</w:t></w:r></w:p>", |builder| builder);
    let applied = apply_checked_by(&original, Some("A & \"B\""), |source| vec![comment(source)]);
    let xml = part_text(&applied.bytes, PEOPLE).unwrap();
    assert!(
        xml.contains(r#"<w15:person w15:author="A &amp; &quot;B&quot;"/>"#),
        "{xml}"
    );
    assert!(!xml.contains("presenceInfo"), "{xml}");
    assert_eq!(numbered(&applied.bytes), ["A & \"B\""]);
}

#[test]
fn an_author_with_markup_keeps_the_place_that_the_markup_gives() {
    let original = word_package(CHANGED, |builder| builder);
    let applied = apply_checked_by(&original, Some("Zoe"), |source| vec![comment(source)]);
    assert_eq!(people(&applied.bytes), ["Zoe", "Bob"]);
}

#[test]
fn the_entries_of_the_part_stay_and_the_authors_that_it_lacks_follow() {
    let original = with_people(
        r#"<w15:person w15:author="Xray"><w15:presenceInfo w15:providerId="None" w15:userId="Xray"/></w15:person><w15:person w15:author="Bob"/>"#,
    );
    let applied = apply_checked_by(&original, Some("Alice"), |source| vec![comment(source)]);
    let xml = part_text(&applied.bytes, PEOPLE).unwrap();
    assert!(
        xml.contains(r#"w15:userId="Xray"/></w15:person><w15:person w15:author="Bob"/><w15:person w15:author="Zoe"/><w15:person w15:author="Alice"/></w15:people>"#),
        "{xml}"
    );
    assert_eq!(numbered(&applied.bytes), ["Xray", "Bob", "Zoe", "Alice"]);
}

#[test]
fn an_author_whom_the_part_names_leaves_it_as_it_is() {
    let original = with_people(r#"<w15:person w15:author="Alice"/>"#);
    let applied = apply_checked_by(&original, Some("Alice"), |source| vec![comment(source)]);
    assert_eq!(
        part_text(&applied.bytes, PEOPLE),
        part_text(&original, PEOPLE)
    );
    assert!(
        !applied
            .commit
            .changes
            .parts
            .iter()
            .any(|part| part == PEOPLE)
    );
}

#[test]
fn a_tracked_edit_names_its_author_and_a_plain_edit_names_nobody() {
    let typed = |source: &SourceDocument| Edit::ReplaceText {
        range: EditRange::caret(EditPosition::new(
            all_paragraphs(source)[0],
            0,
            Affinity::After,
        )),
        text: "New ".to_owned(),
    };
    let original = word_package("<w:p><w:r><w:t>text</w:t></w:r></w:p>", |builder| builder);
    let plain = apply_checked_by(&original, Some("Alice"), |source| vec![typed(source)]);
    assert_eq!(part_text(&plain.bytes, PEOPLE), None);
    let mut source = open(&original);
    source.set_revision_author(Some("Alice".to_owned()));
    source.set_own_tracking(true);
    let edit = typed(&source);
    source
        .apply(&[edit], None, super::super::HistoryMode::New)
        .unwrap();
    let bytes = super::package::written(&original, &source);
    super::package::assert_valid(&bytes);
    assert_eq!(people(&bytes), ["Alice"]);
}

#[test]
fn the_people_entries_give_each_author_with_the_account_that_word_recorded() {
    let original = with_people(concat!(
        r#"<w15:person w15:author="Xray"><w15:presenceInfo w15:providerId="AD" w15:userId="S::xray@example.com::0000"/></w15:person>"#,
        r#"<w15:person w15:author="Bob"/><w15:person/>"#,
    ));
    let entries = open(&original).people_entries();
    let found: Vec<(&str, Option<(&str, &str)>)> = entries
        .iter()
        .map(|entry| {
            let account = entry
                .account
                .as_ref()
                .map(|account| (account.provider.as_str(), account.user.as_str()));
            (entry.author.as_str(), account)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("Xray", Some(("AD", "S::xray@example.com::0000"))),
            ("Bob", None)
        ]
    );
    let plain = word_package("<w:p><w:r><w:t>text</w:t></w:r></w:p>", |builder| builder);
    assert_eq!(open(&plain).people_entries(), Vec::new());
}

#[test]
fn the_email_of_an_account_is_the_address_that_its_id_holds() {
    let original = with_people(concat!(
        r#"<w15:person w15:author="A"><w15:presenceInfo w15:providerId="AD" w15:userId="S::a@example.com::5e7a"/></w15:person>"#,
        r#"<w15:person w15:author="B"><w15:presenceInfo w15:providerId="Windows Live" w15:userId="9f1c2b3a4d5e6f70"/></w15:person>"#,
        r#"<w15:person w15:author="C"><w15:presenceInfo w15:providerId="None" w15:userId="C"/></w15:person>"#,
        r#"<w15:person w15:author="D"><w15:presenceInfo w15:providerId="PeoplePicker" w15:userId="d@example.org"/></w15:person>"#,
        r#"<w15:person w15:author="E"><w15:presenceInfo w15:providerId="AD" w15:userId="S::e@nodot::1"/></w15:person>"#,
    ));
    let emails: Vec<Option<String>> = open(&original)
        .people_entries()
        .iter()
        .map(|entry| {
            let account = entry.account.as_ref()?;
            account.email().map(str::to_owned)
        })
        .collect();
    assert_eq!(
        emails,
        [
            Some("a@example.com".to_owned()),
            None,
            None,
            Some("d@example.org".to_owned()),
            None
        ]
    );
}
