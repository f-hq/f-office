use f_office_opc::{Limits, Package};

use super::{AuthorOrder, AuthorPalette, ChangeLine, ChangeMark, InlineChange};
use crate::params::{MOVE_COLOR, ORDERED_AUTHOR_COLORS, ORDERED_AUTHOR_FILLS};
use crate::parts::PartTrees;
use crate::reader::settings::ReaderSettings;
use crate::revisions::MarkupMode;
use crate::testing::{self, DOCUMENT, WordParts};

/// An insertion by `author` of one word.
fn insertion(id: usize, author: &str) -> String {
    format!(r#"<w:ins w:id="{id}" w:author="{author}"><w:r><w:t>x</w:t></w:r></w:ins>"#)
}

/// A package whose people part names Xray, Kilo and Bravo; whose body holds a header
/// reference, then a deletion by Kilo, an insertion by Bravo and a format change by Golf; whose
/// header holds an insertion by Charlie; whose comments part holds comments by Echo and Delta,
/// in that order, and one by Kilo; and whose footnotes hold an insertion by Foxtrot.
fn package() -> Package {
    let people = r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:person w15:author="Xray"/><w15:person w15:author="Kilo"/><w15:person w15:author="Bravo"/></w15:people>"#;
    let body = format!(
        r#"<w:p><w:del w:id="1" w:author="Kilo"><w:r><w:delText>x</w:delText></w:r></w:del>{}<w:r><w:rPr><w:b/><w:rPrChange w:id="3" w:author="Golf"><w:rPr/></w:rPrChange></w:rPr><w:t>y</w:t></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="rIdHeader"/></w:sectPr>"#,
        insertion(2, "Bravo")
    );
    let comments = r#"<w:comment w:id="7" w:author="Echo"><w:p/></w:comment><w:comment w:id="5" w:author="Delta"><w:p/></w:comment><w:comment w:id="6" w:author="Kilo"><w:p/></w:comment>"#;
    let bytes = testing::docx(&body)
        .relationship(DOCUMENT, "rIdPeople", "people", "people.xml")
        .part("word/people.xml", people)
        .word_part(
            "rIdHeader",
            "header",
            "header1.xml",
            "hdr",
            &format!("<w:p>{}</w:p>", insertion(4, "Charlie")),
        )
        .word_part(
            "rIdComments",
            "comments",
            "comments.xml",
            "comments",
            comments,
        )
        .word_part(
            "rIdNotes",
            "footnotes",
            "footnotes.xml",
            "footnotes",
            &format!(
                r#"<w:footnote w:id="1"><w:p>{}</w:p></w:footnote>"#,
                insertion(8, "Foxtrot")
            ),
        )
        .zip()
        .unwrap();
    Package::open(&bytes, &Limits::default()).unwrap()
}

fn order() -> AuthorOrder {
    let package = package();
    let mut warnings = crate::Warnings::new();
    let relationships = crate::parts::relationships(&package, DOCUMENT, &mut warnings).unwrap();
    AuthorOrder::read(&package, &mut PartTrees::default(), DOCUMENT, relationships)
}

#[test]
fn numbers_the_people_part_then_the_body_the_headers_the_comments_and_the_notes() {
    let order = order();
    let names = [
        "Xray", "Kilo", "Bravo", "Golf", "Charlie", "Echo", "Delta", "Foxtrot",
    ];
    for (number, name) in names.iter().enumerate() {
        assert_eq!(order.number(name), number, "{name}");
    }
    assert_eq!(order.number("Nobody"), names.len());
    assert_eq!(order.comments.get("5").map(String::as_str), Some("Delta"));
}

#[test]
fn keeps_the_trees_of_the_parts_that_a_reader_reads_and_not_the_people_part() {
    let package = package();
    let mut warnings = crate::Warnings::new();
    let relationships = crate::parts::relationships(&package, DOCUMENT, &mut warnings).unwrap();
    let mut trees = PartTrees::default();
    let _ = AuthorOrder::read(&package, &mut trees, DOCUMENT, relationships);
    for part in [
        DOCUMENT,
        "word/header1.xml",
        "word/comments.xml",
        "word/footnotes.xml",
    ] {
        assert!(trees.kept(part).is_some(), "{part}");
    }
    assert!(trees.kept("word/people.xml").is_none());
}

#[test]
fn takes_the_colors_and_fills_of_the_list_in_order_and_again_after_the_last() {
    let settings = ReaderSettings::base().with_markup_mode(MarkupMode::AllMarkup);
    let palette = settings.author_palette(order);
    let kilo = palette.markup("Kilo");
    assert_eq!(kilo.text, ORDERED_AUTHOR_COLORS[1]);
    assert_eq!(kilo.line, ORDERED_AUTHOR_COLORS[1]);
    assert_eq!(kilo.fill, ORDERED_AUTHOR_FILLS[1]);
    assert_eq!(palette.comment_markup("5"), palette.markup("Delta"));
    // The author numbered 20 takes the first color again.
    let names: Vec<String> = (0..=20).map(|number| format!("Author {number}")).collect();
    let numbered = AuthorOrder {
        numbers: names.iter().cloned().zip(0..).collect(),
        names,
        ..AuthorOrder::default()
    };
    let palette = AuthorPalette::new(numbered);
    assert_eq!(palette.markup("Author 20"), palette.markup("Author 0"));
}

#[test]
fn marks_moves_in_green_with_two_lines_and_other_changes_in_the_author_color() {
    let settings = ReaderSettings::base().with_markup_mode(MarkupMode::AllMarkup);
    let palette = settings.author_palette(order);
    assert_eq!(
        palette.change_mark(InlineChange::MovedAway, "Kilo"),
        ChangeMark {
            color: MOVE_COLOR,
            line: ChangeLine::DoubleThrough
        }
    );
    assert_eq!(
        palette.change_mark(InlineChange::MovedHere, "Kilo"),
        ChangeMark {
            color: MOVE_COLOR,
            line: ChangeLine::DoubleUnder
        }
    );
    assert_eq!(
        palette.change_mark(InlineChange::Deleted, "Bravo"),
        ChangeMark {
            color: ORDERED_AUTHOR_COLORS[2],
            line: ChangeLine::Through
        }
    );
}

#[test]
fn reads_no_order_without_the_markup() {
    let unread = || -> AuthorOrder { panic!("the order is read") };
    let settings = ReaderSettings::base().with_markup_mode(MarkupMode::NoMarkup);
    let _ = settings.author_palette(unread);
}
