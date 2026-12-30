//! Tests of the definitions of the styles part and the numbering part one by one: the markup of
//! each by its key; a definition put in place of another, added after the last of its kind, an
//! abstract list before the lists, and removed; a numbering part that the edit makes; markup of
//! another key refused; and a second copy of a document that takes the definitions that a new
//! list and a new style added in the first copy, and then holds the same definitions.

use super::super::{
    BuiltInStyle, DefinitionKey, Edit, EditPosition, EditRange, HistoryMode, LevelDefinition,
    ListDefinition, Refusal,
};
use super::package::{all_paragraphs, apply_checked, open, part_text, word_package};
use crate::testing::WordParts;
use crate::text_source::Affinity;

/// A numbering part of one abstract list `0` and one list `1` of it.
const NUMBERING: &str = concat!(
    r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum>"#,
    r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#,
);

/// A style `Quote` as a definition's markup.
const QUOTE: &str = r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/></w:style>"#;

/// The package of one paragraph with the tests' styles and the numbering part [`NUMBERING`].
fn numbered() -> Vec<u8> {
    word_package("<w:p><w:r><w:t>text</w:t></w:r></w:p>", |builder| {
        builder.word_part(
            "rIdNumbering",
            "numbering",
            "numbering.xml",
            "numbering",
            NUMBERING,
        )
    })
}

/// The keys of the definitions of the source of `bytes`, in their order.
fn keys(bytes: &[u8]) -> Vec<DefinitionKey> {
    open(bytes)
        .definition_markup()
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

#[test]
fn the_definitions_are_the_styles_then_the_abstract_lists_and_the_lists_by_their_ids() {
    let style = |id: &str| DefinitionKey::Style(id.to_owned());
    assert_eq!(
        keys(&numbered()),
        [
            style("Normal"),
            style("Heading1"),
            style("DefaultParagraphFont"),
            style("Strong"),
            style("Hyperlink"),
            style("TableGrid"),
            DefinitionKey::AbstractList("0".to_owned()),
            DefinitionKey::List("1".to_owned()),
        ]
    );
    let source = open(&numbered());
    let markup = source.definition_markup();
    let list = markup
        .iter()
        .find(|(key, _)| *key == DefinitionKey::List("1".to_owned()))
        .map(|(_, markup)| markup.as_str());
    assert_eq!(
        list,
        Some(r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#)
    );
}

#[test]
fn a_definition_takes_the_place_of_its_key_or_comes_after_the_last_of_its_kind() {
    let changed = r#"<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/><w:i/></w:rPr></w:style>"#;
    let applied = apply_checked(&numbered(), |_| {
        vec![
            Edit::SetDefinition {
                key: DefinitionKey::Style("Strong".to_owned()),
                xml: Some(changed.to_owned()),
            },
            Edit::SetDefinition {
                key: DefinitionKey::Style("Quote".to_owned()),
                xml: Some(QUOTE.to_owned()),
            },
            Edit::SetDefinition {
                key: DefinitionKey::AbstractList("3".to_owned()),
                xml: Some(
                    r#"<w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>"#
                        .to_owned(),
                ),
            },
            Edit::SetDefinition {
                key: DefinitionKey::Style("TableGrid".to_owned()),
                xml: None,
            },
        ]
    });
    let styles = part_text(&applied.bytes, "word/styles.xml").unwrap();
    assert!(styles.contains(&format!(
        r#"{changed}<w:style w:type="character" w:styleId="Hyperlink">"#
    )));
    assert!(styles.ends_with(&format!("</w:style>{QUOTE}</w:styles>")));
    assert!(!styles.contains("TableGrid"));
    let numbering = part_text(&applied.bytes, "word/numbering.xml").unwrap();
    assert!(numbering.contains(
        r#"</w:abstractNum><w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum><w:num w:numId="1">"#
    ));
    assert_eq!(
        applied.commit.changes.parts,
        ["word/numbering.xml", "word/styles.xml"]
    );
}

#[test]
fn a_list_makes_the_numbering_part_and_a_removal_of_a_missing_definition_changes_nothing() {
    let original = word_package("<w:p><w:r><w:t>text</w:t></w:r></w:p>", |builder| builder);
    let applied = apply_checked(&original, |_| {
        vec![
            Edit::SetDefinition {
                key: DefinitionKey::List("1".to_owned()),
                xml: Some(r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#.to_owned()),
            },
            Edit::SetDefinition {
                key: DefinitionKey::AbstractList("0".to_owned()),
                xml: Some(r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>"#.to_owned()),
            },
            Edit::SetDefinition {
                key: DefinitionKey::Style("Missing".to_owned()),
                xml: None,
            },
        ]
    });
    let numbering = part_text(&applied.bytes, "word/numbering.xml").unwrap();
    assert!(numbering.ends_with(r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#));
    assert_eq!(
        applied.commit.changes.parts,
        [
            "[Content_Types].xml",
            "word/_rels/document.xml.rels",
            "word/numbering.xml"
        ]
    );
}

#[test]
fn markup_of_another_key_or_of_two_elements_is_refused_and_changes_nothing() {
    let original = numbered();
    let mut source = open(&original);
    let before = source.definition_markup();
    for xml in [
        QUOTE.to_owned(),
        format!("{QUOTE}{QUOTE}"),
        r#"<w:num w:numId="7"/>"#.to_owned(),
    ] {
        let refused = source.apply(
            &[Edit::SetDefinition {
                key: DefinitionKey::Style("Other".to_owned()),
                xml: Some(xml),
            }],
            None,
            HistoryMode::New,
        );
        assert!(refused.is_err());
    }
    let refused = source.apply(
        &[Edit::SetDefinition {
            key: DefinitionKey::Style("Normal".to_owned()),
            xml: Some(QUOTE.to_owned()),
        }],
        None,
        HistoryMode::New,
    );
    assert_eq!(refused.err(), Some(Refusal::InvalidValue));
    assert_eq!(source.definition_markup(), before);
    assert_eq!(source.changed_parts(), Vec::new());
}

#[test]
fn a_second_copy_takes_the_new_definitions_of_the_first_and_holds_the_same() {
    let original = numbered();
    let mut first = open(&original);
    let paragraph = all_paragraphs(&first)[0];
    let caret = EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After));
    first
        .apply(
            &[
                Edit::AddStyle {
                    style: BuiltInStyle::Heading(3),
                },
                Edit::NewList {
                    range: caret,
                    list: ListDefinition::new(vec![LevelDefinition::new(
                        "bullet",
                        "o",
                        1,
                        (720, 360),
                    )]),
                },
            ],
            None,
            HistoryMode::New,
        )
        .unwrap();
    let mut second = open(&original);
    let known = second.definition_markup();
    let edits: Vec<Edit> = first
        .definition_markup()
        .into_iter()
        .filter(|definition| !known.contains(definition))
        .map(|(key, xml)| Edit::SetDefinition {
            key,
            xml: Some(xml),
        })
        .collect();
    assert_eq!(edits.len(), 3);
    second.apply(&edits, None, HistoryMode::Outside).unwrap();
    assert_eq!(second.definition_markup(), first.definition_markup());
}
