//! Tests of the collapsed headings of the view.

use f_office::transaction::{EditRange, FindQuery};
use f_office::{ArtPictures, EditableLayoutEngine, FontDatabase};
use f_office_docx::Options;

use super::*;

/// A session whose host lays out the pages, which the collapsed headings change.
type PagedSession = EditorSession<LayoutHost>;

/// A chapter with a paragraph and a section, and a second chapter.
fn chapters() -> PagedSession {
    let heading = |level: u8, text: &str| {
        format!(
            "<w:p><w:pPr><w:outlineLvl w:val=\"{level}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let body = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let body = format!(
        "{}{}{}{}{}{}",
        heading(0, "Chapter one"),
        body("Alpha words"),
        heading(1, "Section"),
        body("Beta words"),
        heading(0, "Chapter two"),
        body("Gamma words"),
    );
    let bytes = package(&body, &[]);
    let (fonts, art) = (FontDatabase::new(), ArtPictures::default());
    let engine =
        EditableLayoutEngine::open_bytes(&bytes, Options::default(), (&fonts, &art), None).unwrap();
    let mut session = PagedSession::new(LayoutHost::new(engine, fonts, art), bytes).unwrap();
    select(&mut session, 5, 0, 0);
    session
}

fn collapse(session: &mut PagedSession, index: usize, collapsed: bool) -> CommandOutcome {
    let heading = paragraph(session, index);
    run(
        session,
        EditorCommand::SetHeadingCollapsed { heading, collapsed },
    )
}

/// The indices of the paragraphs of the collapsed headings.
fn collapsed(session: &PagedSession) -> Vec<usize> {
    let all = session.source().paragraphs();
    (session.heading_sections().iter())
        .filter(|section| section.collapsed)
        .map(|section| {
            let at = all.iter().position(|key| *key == section.paragraph);
            at.unwrap()
        })
        .collect()
}

#[test]
fn a_collapse_changes_the_view_alone() {
    let mut session = chapters();
    let before = (main_xml(&session), session.source().version());
    let words = session.word_count();
    assert_eq!(collapse(&mut session, 0, true), CommandOutcome::ViewUpdated);
    assert_eq!(collapse(&mut session, 0, true), CommandOutcome::NoOp);
    assert_eq!(collapsed(&session), [0]);
    assert_eq!((main_xml(&session), session.source().version()), before);
    assert_eq!(session.word_count(), words);
    assert!(!session.can_undo());
    assert_eq!(session.selection().focus, place(&session, 5, 0));
}

#[test]
fn every_heading_collapses_at_once_and_for_a_reader_too() {
    let mut session = chapters();
    // A paragraph of body text collapses nothing.
    assert_eq!(collapse(&mut session, 1, true), CommandOutcome::NoOp);
    run(&mut session, EditorCommand::SetAllHeadingsCollapsed(true));
    assert_eq!(collapsed(&session), [0, 2, 4]);
    run(&mut session, EditorCommand::SetAllHeadingsCollapsed(false));
    assert_eq!(collapsed(&session), [0_usize; 0]);

    // Whoever only reads the document can collapse its headings too.
    let viewing = EditorCommand::SetEditingMode(EditingMode::Viewing);
    run(&mut session, viewing);
    assert_eq!(collapse(&mut session, 0, true), CommandOutcome::ViewUpdated);
}

#[test]
fn a_caret_that_the_collapse_hides_goes_to_the_heading() {
    let mut session = chapters();
    select(&mut session, 3, 2, 5);
    collapse(&mut session, 0, true);
    assert_eq!(collapsed(&session), [0]);
    assert_eq!(
        session.selection(),
        Selection::caret(place(&session, 0, "Chapter one".len()))
    );
}

#[test]
fn a_selection_in_hidden_text_expands_the_headings_over_it() {
    let mut session = chapters();
    run(&mut session, EditorCommand::SetAllHeadingsCollapsed(true));
    run(
        &mut session,
        EditorCommand::SetFindQuery(FindQuery::new("Beta".to_owned())),
    );
    run(&mut session, EditorCommand::FindNext);
    assert_eq!(collapsed(&session), [4], "the match shows");
    assert_eq!(session.selection().focus.paragraph, paragraph(&session, 3));
}

#[test]
fn an_undo_in_hidden_text_expands_the_headings_over_it() {
    let mut session = chapters();
    select(&mut session, 1, 0, 0);
    type_text(&mut session, "New ");
    select(&mut session, 4, 0, 0);
    collapse(&mut session, 0, true);
    run(&mut session, EditorCommand::Undo);
    assert_eq!(collapsed(&session), [0_usize; 0]);
}

#[test]
fn a_selection_from_shown_over_hidden_text_keeps_it_hidden() {
    let mut session = chapters();
    run(&mut session, EditorCommand::SetAllHeadingsCollapsed(true));
    run(&mut session, EditorCommand::SelectAll);
    let ends = (paragraph(&session, 0), paragraph(&session, 5));
    let selection = Selection::of(EditRange::new(
        EditPosition::new(ends.0, 0, Affinity::After),
        EditPosition::new(ends.1, 5, Affinity::Before),
    ));
    // The last paragraph lies below the second chapter, which stays collapsed.
    run(&mut session, EditorCommand::SetSelection(selection));
    assert_eq!(collapsed(&session), [0, 2, 4]);
}
