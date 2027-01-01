//! Tests of the names of the history's steps, of the undo and redo of several steps, and of
//! Overtype, whose typed text takes the place of the characters after the caret.

use super::*;
use f_office::MarkupMode;
use f_office::transaction::{ChangeScope, EditRange};

/// What the list of the Undo button names, the last step first.
fn undo_list(session: &EditorSession) -> Vec<EditStep> {
    session.undo_list(usize::MAX)
}

fn typing(text: &str) -> EditStep {
    EditStep::Typing(text.to_owned())
}

fn command(kind: EditorCommandKind) -> EditStep {
    EditStep::Command(kind)
}

/// Puts the caret at the byte `offset` of the first paragraph.
fn caret(session: &mut EditorSession, offset: usize) {
    select(session, 0, offset, offset);
}

/// A session of "Hello world" after six steps, and their names, the last first.
fn six_steps() -> (EditorSession, [EditStep; 6]) {
    let mut session = session_of("<w:p><w:r><w:t>Hello world</w:t></w:r></w:p>");
    assert_eq!(undo_list(&session), []);
    caret(&mut session, 11);
    for letter in ["Q", "R"] {
        type_text(&mut session, letter);
    }
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::ToggleBold);
    caret(&mut session, 0);
    run(&mut session, EditorCommand::DeleteForward);
    run(&mut session, EditorCommand::SplitParagraph);
    run(
        &mut session,
        EditorCommand::InsertTable { rows: 1, cols: 2 },
    );
    let merge = TableEdit::InsertRowBelow;
    run(&mut session, EditorCommand::EditTable(merge));
    let all = [
        EditStep::Table(merge),
        command(EditorCommandKind::InsertTable),
        typing(""),
        command(EditorCommandKind::DeleteForward),
        command(EditorCommandKind::ToggleBold),
        typing("QR"),
    ];
    (session, all)
}

#[test]
fn each_step_has_a_name_which_undo_moves_to_the_redo_list() {
    let (mut session, all) = six_steps();
    assert_eq!(undo_list(&session), all);
    assert_eq!(session.undo_list(2), all[..2]);

    run(&mut session, EditorCommand::UndoSteps(4));
    assert_eq!(undo_list(&session), all[4..]);
    let undone: Vec<EditStep> = all[..4].iter().rev().cloned().collect();
    assert_eq!(session.redo_list(usize::MAX), undone);
    run(&mut session, EditorCommand::RedoSteps(3));
    assert_eq!(undo_list(&session), all[1..]);
}

#[test]
fn more_steps_than_are_left_take_all_of_them_and_then_none_is_left() {
    let (mut session, _) = six_steps();
    run(&mut session, EditorCommand::UndoSteps(99));
    assert_eq!(text(&session), "Hello world");
    assert_eq!(undo_list(&session), []);
    assert_eq!(
        session.dispatch(EditorCommand::UndoSteps(1)),
        Err(EditRefusal::NothingToUndo)
    );
    assert_eq!(
        session.dispatch(EditorCommand::RedoSteps(0)),
        Err(EditRefusal::NothingToRedo)
    );
}

#[test]
fn a_composition_and_the_new_row_of_tab_have_their_own_names() {
    let mut session = session_of("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    let preedit = |text: &str| EditorCommand::ImePreedit {
        text: text.to_owned(),
        cursor_utf8: None,
    };
    run(&mut session, preedit("に"));
    // A command while the composition is open commits it first, as typed text.
    run(&mut session, EditorCommand::SelectAll);
    run(&mut session, EditorCommand::ToggleItalic);
    assert_eq!(
        undo_list(&session),
        [command(EditorCommandKind::ToggleItalic), typing("に")]
    );
    caret(&mut session, 0);
    run(
        &mut session,
        EditorCommand::InsertTable { rows: 1, cols: 1 },
    );
    run(&mut session, EditorCommand::InsertTab);
    assert_eq!(
        session.undo_list(1),
        [EditStep::Table(TableEdit::InsertRowBelow)]
    );
}

#[test]
fn a_format_of_typed_text_is_a_step_of_its_own() {
    let mut session = session_of("<w:p><w:r><w:t></w:t></w:r></w:p>");
    for letter in ["1", ".", " "] {
        type_text(&mut session, letter);
    }
    assert_eq!(text(&session), "", "the marker made a list");
    assert_eq!(undo_list(&session), [EditStep::AutoFormat, typing("1. ")]);
    run(&mut session, EditorCommand::UndoSteps(1));
    assert_eq!(text(&session), "1. ");
}

#[test]
fn undo_of_several_steps_is_refused_in_viewing() {
    let mut session = session_of("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    type_text(&mut session, "x");
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    for cmd in [EditorCommand::UndoSteps(1), EditorCommand::ToggleOvertype] {
        assert_eq!(session.dispatch(cmd), Err(EditRefusal::NotAllowed));
    }
    assert_eq!(text(&session), "xab");
    assert!(!session.view_state().overtype);
}

#[test]
fn overtype_replaces_the_characters_after_the_caret_in_one_step() {
    let mut session = session_of(
        "<w:p><w:r><w:t>a</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bcd</w:t></w:r></w:p>\
         <w:p><w:r><w:t>next</w:t></w:r></w:p>",
    );
    run(&mut session, EditorCommand::ToggleOvertype);
    caret(&mut session, 1);
    for letter in ["X", "Y"] {
        type_text(&mut session, letter);
    }
    assert_eq!(text(&session), "aXYd\nnext");
    select(&mut session, 0, 1, 3);
    assert_eq!(
        session.selection_format().bold,
        TriState::On,
        "the text takes the look of what it replaces"
    );
    // The end of the paragraph stops it, and the paragraph after it stays.
    caret(&mut session, 3);
    for letter in ["1", "2", "3"] {
        type_text(&mut session, letter);
    }
    assert_eq!(text(&session), "aXY123\nnext");
    assert_eq!(undo_list(&session), [typing("123"), typing("XY")]);
    run(&mut session, EditorCommand::UndoSteps(2));
    assert_eq!(text(&session), "abcd\nnext");
}

#[test]
fn overtype_replaces_selected_text_alone_and_puts_a_tab_in() {
    let mut session = session_of("<w:p><w:r><w:t>abcd</w:t></w:r></w:p>");
    run(&mut session, EditorCommand::ToggleOvertype);
    select(&mut session, 0, 0, 1);
    type_text(&mut session, "Z");
    run(&mut session, EditorCommand::InsertTabCharacter);
    assert_eq!(text(&session), "Z\tbcd");
    run(&mut session, EditorCommand::ToggleOvertype);
    type_text(&mut session, "i");
    assert_eq!(text(&session), "Z\tibcd");
}

#[test]
fn overtype_in_suggesting_deletes_and_inserts_as_tracked_changes() {
    let mut session = session_of("<w:p><w:r><w:t>abcd</w:t></w:r></w:p>");
    session.set_revision_author(Some("Ada".to_owned()));
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    run(&mut session, EditorCommand::ToggleOvertype);
    caret(&mut session, 1);
    for letter in ["X", "Y"] {
        type_text(&mut session, letter);
    }
    let accepted = |session: &mut EditorSession| {
        run(
            session,
            EditorCommand::SetMarkupDisplay(MarkupDisplay::None),
        );
        let text = text(session);
        run(session, EditorCommand::SetMarkupDisplay(MarkupDisplay::All));
        text
    };
    assert_eq!(accepted(&mut session), "aXYd");
    let whole = |session: &EditorSession| {
        let changes = session.tracked_changes();
        let first = changes.first().unwrap().shown.start;
        let last = changes.last().unwrap().shown.end;
        EditRange::new(first, last)
    };
    let range = whole(&session);
    run(
        &mut session,
        EditorCommand::RejectChange(range, ChangeScope::Text),
    );
    assert_eq!(text(&session), "abcd", "a rejection gives the text back");
    assert_eq!(session.source().markup(), MarkupMode::InlineMarkup);
}

#[test]
fn overtype_takes_the_text_of_a_composition_and_what_it_replaces_in_one_step() {
    let mut session = session_of("<w:p><w:r><w:t>日本語文</w:t></w:r></w:p>");
    run(&mut session, EditorCommand::ToggleOvertype);
    run(
        &mut session,
        EditorCommand::ImePreedit {
            text: "か".to_owned(),
            cursor_utf8: None,
        },
    );
    assert_eq!(text(&session), "か日本語文", "nothing gives way yet");
    run(&mut session, EditorCommand::ImeCommit("漢字".to_owned()));
    assert_eq!(text(&session), "漢字語文");
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "日本語文");
}
