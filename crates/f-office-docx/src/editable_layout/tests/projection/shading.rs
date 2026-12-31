//! Tests of shaded paragraphs at the tops of pages: the pages that an edit lays out again from a
//! page's checkpoint are those of a layout from scratch.

use super::*;

/// The paragraph properties of a shading in at-least spacing, which puts room above the text.
const SHADED: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="DDDDDD"/><w:spacing w:line="400" w:lineRule="atLeast"/>"#;

/// A shaded paragraph that did not fit on the page before starts its shading at the top of the
/// page, over the room that at-least spacing puts above its first line, also when a later
/// paragraph of the page changes and the page lays out again from its checkpoint; beside side
/// lines, with paragraphs of several lines, and after paragraphs without a shading.
#[test]
fn a_shading_that_moved_to_the_next_page_stays_there_after_an_edit() {
    let borders = concat!(
        r#"<w:pBdr><w:left w:val="single" w:sz="8" w:space="4" w:color="FF0000"/>"#,
        r#"<w:right w:val="single" w:sz="8" w:space="4" w:color="FF0000"/></w:pBdr>"#,
    );
    let bordered = format!("{borders}{SHADED}");
    let kept = format!("<w:keepLines/>{SHADED}");
    for (what, properties, words, every) in [
        ("one line", SHADED, 3, 1),
        ("several lines", SHADED, 40, 1),
        ("lines kept together", kept.as_str(), 40, 1),
        ("side lines", bordered.as_str(), 3, 1),
        ("beside plain paragraphs", SHADED, 3, 2),
    ] {
        let body: String = (0..90)
            .map(|index| {
                let plain = paragraph(index, words);
                if index % every == 0 {
                    plain.replacen("<w:p>", &format!("<w:p><w:pPr>{properties}</w:pPr>"), 1)
                } else {
                    plain
                }
            })
            .collect();
        let (mut engine, fonts, art) = open(&body);
        let fonts = (&fonts, &art);
        assert!(engine.pages().len() > 2, "{what}");
        for index in [89, 60, 45] {
            let (key, _) = paragraph_of(&mut engine, index);
            let grown = Edit::ReplaceText {
                range: EditRange::caret(at(key, 0)),
                text: "More words that take another line of the page. ".repeat(4),
            };
            let update = edit(&mut engine, &[grown], fonts);
            assert!(!update.fast_path, "{what}: {update:?}");
            check_fresh(&mut engine, fonts);
        }
    }
}
