//! Collapsed headings: the pages are those of the document without the blocks that the headings
//! hide, expanding gives the pages of before, and the hidden blocks follow the edits.

use std::collections::BTreeSet;

use super::*;

/// A heading of the outline level `level`.
fn heading(level: u8, text: &str) -> String {
    format!(
        "<w:p><w:pPr><w:outlineLvl w:val=\"{level}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
    )
}

/// Text, a chapter with a table and two sections, and a second chapter.
fn chapters() -> String {
    format!(
        "{}{}{}{TABLE}{}{}{}{}{}{}",
        paragraphs_body(2),
        heading(0, "Chapter one"),
        paragraphs_body(30),
        heading(1, "Section one"),
        paragraphs_body(20),
        heading(1, "Section two"),
        paragraphs_body(20),
        heading(0, "Chapter two"),
        paragraphs_body(20),
    )
}

/// The headings of `engine` with their texts, levels and whether they are collapsed.
fn headings(engine: &EditableLayoutEngine) -> Vec<(String, u8, bool)> {
    engine
        .heading_sections()
        .into_iter()
        .map(|section| {
            let text = engine.source().text(section.paragraph).unwrap();
            (text.text().to_owned(), section.level, section.collapsed)
        })
        .collect()
}

fn collapse(
    engine: &mut EditableLayoutEngine,
    texts: &[&str],
    fonts: (&FontDb, &ArtPictures),
) -> IncrementalEditUpdate {
    let keys: BTreeSet<NodeKey> = engine
        .heading_sections()
        .into_iter()
        .map(|section| section.paragraph)
        .filter(|key| texts.contains(&engine.source().text(*key).unwrap().text()))
        .collect();
    assert_eq!(keys.len(), texts.len());
    engine.set_collapsed_headings(keys, fonts).unwrap()
}

/// The texts of the paragraphs with a line on the pages of `engine`, in order.
fn shown(engine: &EditableLayoutEngine) -> Vec<String> {
    let mut found: Vec<usize> = Vec::new();
    for page in 0..engine.pages().len() {
        for line in engine.text_map().page(page) {
            if line.story == TextStory::Body && found.last() != Some(&line.paragraph) {
                found.push(line.paragraph);
            }
        }
    }
    found
        .into_iter()
        .map(|index| {
            let head = engine
                .text_map()
                .story_heads_in(TextStory::Body, index..index + 1)
                .pop()
                .unwrap();
            let key = engine.source().source_paragraph(&head).unwrap();
            engine.source().text(key).unwrap().text().to_owned()
        })
        .collect()
}

#[test]
fn a_collapsed_heading_hides_its_section_and_its_subsections() {
    let (mut engine, fonts, art) = open(&chapters());
    let fonts = (&fonts, &art);
    let before = engine.pages().to_vec();
    let main = engine.source().main().to_bytes();
    let version = engine.source().version();
    collapse(&mut engine, &["Chapter one"], fonts);
    assert_eq!(engine.source().main().to_bytes(), main);
    assert_eq!(engine.source().version(), version);
    assert!(engine.pages().len() < before.len());
    let after = shown(&engine);
    assert_eq!(after.get(2).unwrap(), "Chapter one");
    assert_eq!(after.get(3).unwrap(), "Chapter two");
    assert_eq!(after.len(), 2 + 1 + 1 + 20);
}

#[test]
fn an_expanded_heading_gives_back_the_pages_of_before() {
    let (mut engine, fonts, art) = open(&chapters());
    let fonts = (&fonts, &art);
    let (before, all) = (engine.pages().to_vec(), shown(&engine));
    collapse(&mut engine, &["Chapter one"], fonts);
    collapse(&mut engine, &[], fonts);
    assert_eq!(shown(&engine), all);
    assert_eq!(engine.pages(), before);
    check_fresh(&mut engine, fonts);
}

#[test]
fn the_pages_are_those_of_the_document_without_the_hidden_blocks() {
    let (mut engine, fonts, art) = open(&chapters());
    collapse(&mut engine, &["Chapter one"], (&fonts, &art));
    let without = format!(
        "{}{}{}{}",
        paragraphs_body(2),
        heading(0, "Chapter one"),
        heading(0, "Chapter two"),
        paragraphs_body(20)
    );
    let (plain, ..) = open(&without);
    assert_eq!(engine.pages().len(), plain.pages().len());
    let tops = |engine: &EditableLayoutEngine| -> Vec<(Length, Length)> {
        let lines = engine.text_map().page(0);
        lines.iter().map(|line| (line.top, line.height)).collect()
    };
    assert_eq!(tops(&engine), tops(&plain));
}

#[test]
fn headings_tell_their_state() {
    let (mut engine, fonts, art) = open(&chapters());
    let fonts = (&fonts, &art);
    collapse(&mut engine, &["Chapter one", "Section two"], fonts);
    let of = |text: &str, level, collapsed| (text.to_owned(), level, collapsed);
    assert_eq!(
        headings(&engine),
        [
            of("Chapter one", 0, true),
            of("Section one", 1, false),
            of("Section two", 1, true),
            of("Chapter two", 0, false),
        ]
    );

    // The section keeps its own state when the chapter opens.
    collapse(&mut engine, &["Section two"], fonts);
    let texts = shown(&engine);
    let at = texts.iter().position(|text| text == "Section two").unwrap();
    assert_eq!(texts.get(at + 1).unwrap(), "Chapter two");
    assert!(texts.iter().any(|text| text == "first cell"));
}

#[test]
fn a_hidden_paragraph_names_the_headings_over_it() {
    let (mut engine, fonts, art) = open(&chapters());
    collapse(&mut engine, &["Chapter one", "Section two"], (&fonts, &art));
    let all = paragraphs(engine.source().main());
    let over = |index: usize| -> Vec<String> {
        engine
            .headings_over(all[index])
            .into_iter()
            .map(|key| engine.source().text(key).unwrap().text().to_owned())
            .collect()
    };
    assert_eq!(over(2), Vec::<String>::new(), "the heading itself shows");
    assert_eq!(over(5), ["Chapter one"]);
    // A paragraph of a cell of the hidden table.
    assert_eq!(over(3 + 30 + 1), ["Chapter one"]);
    assert_eq!(over(all.len() - 25), ["Chapter one", "Section two"]);
    assert_eq!(over(all.len() - 1), Vec::<String>::new());
}

#[test]
fn hidden_blocks_follow_the_edits() {
    let (mut engine, fonts, art) = open(&chapters());
    let fonts = (&fonts, &art);
    collapse(&mut engine, &["Chapter one"], fonts);
    let hidden = shown(&engine);
    let all = paragraphs(engine.source().main());

    // An edit of shown text, and one of hidden text, keep the section hidden.
    let typed = |key, text: &str| Edit::ReplaceText {
        range: EditRange::caret(at(key, 0)),
        text: text.to_owned(),
    };
    let update = edit(&mut engine, &[typed(all[0], "X")], fonts);
    assert!(update.fast_path, "typing stays fast: {update:?}");
    edit(&mut engine, &[typed(all[6], "Y")], fonts);
    edit(&mut engine, &[typed(all[3 + 30 + 1], "Z")], fonts);
    let after = shown(&engine);
    assert_eq!(after.get(1..), hidden.get(1..));

    // A paragraph split off the heading goes into its section.
    edit(
        &mut engine,
        &[Edit::SplitParagraph { at: at(all[3], 3) }],
        fonts,
    );
    assert_eq!(shown(&engine).get(1..), hidden.get(1..));

    // Without its heading, the section shows; an undo hides it again.
    let end = engine.source().text(all[1]).unwrap().text().len();
    let title = engine.source().text(all[2]).unwrap().text().len();
    edit(
        &mut engine,
        &[Edit::ReplaceText {
            range: EditRange::new(at(all[1], end), at(all[2], title)),
            text: String::new(),
        }],
        fonts,
    );
    assert!(shown(&engine).len() > 80);
    engine.undo(fonts).unwrap().unwrap();
    assert_eq!(shown(&engine).get(1..), hidden.get(1..));
    collapse(&mut engine, &[], fonts);
    check_fresh(&mut engine, fonts);
}
