//! Tests of the commands on several selected ranges: a column of text, or what a drag with the
//! command key adds.

use f_office::transaction::{EditRange, ListKind};

use super::*;

/// A session on the paragraphs "One two three" and "Four five six" with "two" and "five"
/// selected, the second as the selection.
fn two_words() -> EditorSession {
    let mut session = session_of(concat!(
        "<w:p><w:r><w:t>One two three</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>Four five six</w:t></w:r></w:p>",
    ));
    choose(&mut session);
    session
}

fn choose(session: &mut EditorSession) {
    let two = span(session, 0, 4, 7);
    let five = span(session, 1, 5, 9);
    run(
        session,
        EditorCommand::SetSelections {
            main: Selection::of(five),
            others: vec![two],
        },
    );
}

fn span(session: &EditorSession, paragraph: usize, from: usize, to: usize) -> EditRange {
    let node = session.source().paragraphs()[paragraph];
    EditRange::new(
        EditPosition::new(node, from, Affinity::After),
        EditPosition::new(node, to, Affinity::Before),
    )
}

#[test]
fn a_format_goes_to_each_range_in_one_step() {
    let mut session = two_words();
    run(&mut session, EditorCommand::ToggleBold);
    assert_eq!(session.selection_format().bold, TriState::On);
    assert_eq!(session.other_ranges().len(), 1);
    for (paragraph, from, to, bold) in [
        (0, 4, 7, TriState::On),
        (1, 5, 9, TriState::On),
        (0, 0, 3, TriState::Off),
        (1, 10, 13, TriState::Off),
    ] {
        select(&mut session, paragraph, from, to);
        assert_eq!(session.other_ranges(), []);
        assert_eq!(session.selection_format().bold, bold);
    }
}

#[test]
fn a_bold_and_a_plain_range_both_turn_bold_and_each_undo_takes_one_step() {
    let mut session = two_words();
    select(&mut session, 1, 5, 9);
    run(&mut session, EditorCommand::ToggleBold);
    choose(&mut session);
    assert_eq!(session.selection_format().bold, TriState::Mixed);
    run(&mut session, EditorCommand::ToggleBold);
    assert_eq!(session.selection_format().bold, TriState::On);
    run(&mut session, EditorCommand::Undo);
    run(&mut session, EditorCommand::Undo);
    assert!(!session.can_undo());
}

#[test]
fn a_copy_takes_each_range_and_a_cut_and_a_delete_remove_them_in_one_step() {
    let mut session = two_words();
    assert_eq!(session.word_count().words, 2);
    let copied = session.dispatch(EditorCommand::Copy).unwrap();
    let CommandOutcome::Clipboard { payload, mutated } = copied else {
        panic!("a copy gives the clipboard its text");
    };
    assert_eq!((payload.plain_text.as_str(), mutated), ("two\nfive", false));
    for command in [EditorCommand::Cut, EditorCommand::DeleteBackward] {
        choose(&mut session);
        run(&mut session, command);
        assert_eq!(text(&session), "One  three\nFour  six");
        assert_eq!(session.other_ranges(), []);
        assert_eq!(session.selection().focus.offset, 5);
        run(&mut session, EditorCommand::Undo);
        assert_eq!(text(&session), "One two three\nFour five six");
    }
}

#[test]
fn a_paragraph_format_a_list_and_an_indent_go_to_the_paragraphs_of_each_range() {
    let mut session = two_words();
    run(&mut session, EditorCommand::ToggleNumberedList);
    assert_eq!(
        session.selection_format().list_kind,
        Some(ListKind::Numbered)
    );
    let paragraphs = session.source().paragraphs();
    let list = |at: usize| {
        session
            .source()
            .own_list(paragraphs[at])
            .map(|place| place.list)
    };
    assert!(list(0).is_some() && list(0) == list(1));
    run(&mut session, EditorCommand::Undo);
    assert_eq!(session.selection_format().list_kind, None);
    choose(&mut session);
    run(&mut session, EditorCommand::IncreaseIndent);
    assert_eq!(session.selection_format().indent_start_twips, Some(720));
}

#[test]
fn a_typed_text_takes_the_selection_and_ranges_that_share_text_are_refused() {
    let mut session = two_words();
    run(&mut session, EditorCommand::InsertText("5".to_owned()));
    assert_eq!(text(&session), "One two three\nFour 5 six");
    let one = span(&session, 0, 0, 7);
    let other = span(&session, 0, 4, 9);
    let refused = session.dispatch(EditorCommand::SetSelections {
        main: Selection::of(one),
        others: vec![other],
    });
    assert_eq!(refused, Err(EditRefusal::InvalidPosition));
}
