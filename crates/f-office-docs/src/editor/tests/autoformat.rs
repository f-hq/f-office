//! `AutoFormat As You Type` in the session: what Word makes of the typed text, and that one Undo
//! gives back what the person typed.

use f_office::transaction::ListKind;

use super::*;

/// Types `typed` one character after the other, as the keyboard does, with Enter for a line feed.
fn press(session: &mut EditorSession, typed: &str) {
    for character in typed.chars() {
        let command = match character {
            '\n' => EditorCommand::SplitParagraph,
            character => EditorCommand::InsertText(character.to_string()),
        };
        run(session, command);
    }
}

fn typed(text: &str) -> EditorSession {
    let mut session = EditorSession::blank().unwrap();
    press(&mut session, text);
    session
}

#[test]
fn quotes_and_hyphens_take_word_s_characters_and_one_undo_gives_back_the_typed_ones() {
    for (keys, shown, undone) in [
        ("say \"", "say \u{201C}", "say \""),
        ("don'", "don\u{2019}", "don'"),
        ("one--two ", "one\u{2014}two ", "one--two "),
        ("one -- two ", "one \u{2013} two ", "one -- two "),
        ("one--two\n", "one\u{2014}two\n", "one--two\n"),
    ] {
        let mut session = typed(keys);
        assert_eq!(text(&session), shown, "{keys}");
        run(&mut session, EditorCommand::Undo);
        assert_eq!(text(&session), undone, "{keys}");
        run(&mut session, EditorCommand::Redo);
        assert_eq!(text(&session), shown, "{keys}");
    }
}

#[test]
fn the_text_typed_after_a_format_is_a_step_of_its_own() {
    let mut session = typed("one--two three");
    assert_eq!(text(&session), "one\u{2014}two three");
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "one\u{2014}two ");
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "one--two ");
}

#[test]
fn a_marker_and_a_space_start_a_list_and_one_undo_gives_back_the_marker() {
    for (keys, kind) in [
        ("1. ", ListKind::Numbered),
        ("1) ", ListKind::Numbered),
        ("- ", ListKind::Bulleted),
        ("* ", ListKind::Bulleted),
    ] {
        let mut session = typed(keys);
        assert_eq!(text(&session), "", "{keys}");
        assert_eq!(session.selection_format().list_kind, Some(kind), "{keys}");
        press(&mut session, "a");
        run(&mut session, EditorCommand::Undo);
        run(&mut session, EditorCommand::Undo);
        assert_eq!(text(&session), keys);
        assert_eq!(session.selection_format().list_kind, None, "{keys}");
        assert_eq!(session.selection().focus.offset, keys.len(), "{keys}");
    }
    assert_eq!(text(&typed("a 1. ")), "a 1. ", "a marker within the text");
}

#[test]
fn a_marker_in_a_list_is_text() {
    assert_eq!(text(&typed("1. 1. ")), "1. ");
}

#[test]
fn an_address_becomes_a_hyperlink_at_a_space_and_at_enter() {
    for end in [" ", "\n"] {
        let mut session = typed(&format!("see www.example.com{end}"));
        let linked = |session: &mut EditorSession| {
            let caret = session.selection();
            select(session, 0, 6, 6);
            let url = session.selection_format().active_link_url;
            run(session, EditorCommand::SetSelection(caret));
            url
        };
        let caret = session.selection();
        assert_eq!(
            linked(&mut session).as_deref(),
            Some("https://www.example.com")
        );
        assert_eq!(
            session.selection(),
            caret,
            "the caret stays after the address"
        );
        assert_eq!(session.selection_format().active_link_url, None);
        run(&mut session, EditorCommand::Undo);
        assert_eq!(linked(&mut session), None);
        assert_eq!(text(&session), format!("see www.example.com{end}"));
    }
}

#[test]
fn a_text_of_several_characters_keeps_its_characters() {
    let mut session = EditorSession::blank().unwrap();
    type_text(&mut session, "1. \"one--two\" ");
    assert_eq!(text(&session), "1. \"one--two\" ");
}
