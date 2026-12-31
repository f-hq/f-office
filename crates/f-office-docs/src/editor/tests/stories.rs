//! Tests of the active story: the commands that open a header, a footer or a note and go back
//! to the body, the selection that stays in one story, and what Word turns off in a story.

use f_office::transaction::{Affinity, EditPosition, FindQuery, HeaderPages, StoryKey};

use crate::editor::{CommandOutcome, EditRefusal, EditorCommand, EditorSession, Selection};

/// A session on a document with the text `text`.
fn session(text: &str) -> EditorSession {
    let mut session = EditorSession::blank().unwrap();
    session
        .dispatch(EditorCommand::InsertText(text.to_owned()))
        .unwrap();
    session
}

/// The text of `story`.
fn text_of(session: &EditorSession, story: StoryKey) -> String {
    let source = session.source();
    source.plain_text(source.story_range(story))
}

fn run(session: &mut EditorSession, commands: impl IntoIterator<Item = EditorCommand>) {
    for command in commands {
        session.dispatch(command).unwrap();
    }
}

fn typed(text: &str) -> EditorCommand {
    EditorCommand::InsertText(text.to_owned())
}

#[test]
fn a_header_opens_takes_text_and_closes_where_the_caret_was() {
    let mut session = session("Body text");
    let caret = session.selection();
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            typed("Head"),
        ],
    );
    let header = session.active_story();
    assert!(matches!(header, StoryKey::Header(_)));
    assert_eq!(text_of(&session, header), "Head");
    assert_eq!(text_of(&session, StoryKey::Body), "Body text");
    run(&mut session, [EditorCommand::LeaveStory]);
    assert_eq!(session.active_story(), StoryKey::Body);
    assert_eq!(session.selection().focus.offset, caret.focus.offset);
}

/// The command that made a header opens it again, and makes no step of the history.
#[test]
fn a_header_opens_again_without_a_step() {
    let mut session = session("Body text");
    let open = EditorCommand::InsertHeader(HeaderPages::Default);
    run(&mut session, [open.clone(), typed("Head")]);
    let header = session.active_story();
    run(&mut session, [EditorCommand::LeaveStory]);
    let revision = session.revision();
    let opened = session.dispatch(open);
    assert_eq!(opened, Ok(CommandOutcome::SelectionChanged));
    assert_eq!(
        (session.revision(), session.active_story()),
        (revision, header)
    );
}

/// From a header, the footer of the same section opens, and the undo of both leaves the caret in
/// the text.
#[test]
fn a_footer_opens_from_the_header_and_undo_goes_back_to_the_body() {
    let mut session = session("Body text");
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            typed("Head"),
        ],
    );
    let header = session.active_story();
    run(
        &mut session,
        [EditorCommand::InsertFooter(HeaderPages::Default)],
    );
    assert!(matches!(session.active_story(), StoryKey::Footer(_)));
    run(&mut session, [EditorCommand::Undo, EditorCommand::Undo]);
    assert_eq!(text_of(&session, header), "");
    run(&mut session, [EditorCommand::Undo]);
    assert_eq!(session.active_story(), StoryKey::Body);
    assert!(!session.source().has_story(header));
}

#[test]
fn a_footnote_opens_with_the_caret_after_its_mark_and_closes_at_its_reference() {
    let mut session = session("Body text");
    run(
        &mut session,
        [EditorCommand::InsertFootnote, typed("Seen.")],
    );
    let note = session.active_story();
    assert!(note.is_note());
    assert_eq!(text_of(&session, note), "\u{fffc} Seen.");
    run(&mut session, [EditorCommand::LeaveStory]);
    assert_eq!(session.selection().focus.offset, "Body text\u{fffc}".len());
    run(&mut session, [EditorCommand::EnterStory(note)]);
    assert_eq!(session.selection().focus.offset, "\u{fffc} ".len());
    // Backspace at its reference takes the note away.
    run(
        &mut session,
        [EditorCommand::LeaveStory, EditorCommand::DeleteBackward],
    );
    assert_eq!(text_of(&session, StoryKey::Body), "Body text");
    assert!(!session.source().has_story(note));
}

/// Word turns a comment, a note, a page break and a column break off in every story but the
/// body, and leaves the others on.
#[test]
fn a_story_turns_off_what_word_does() {
    let mut session = session("Body text");
    let off = [
        EditorCommand::AddComment {
            text: "why".to_owned(),
            date: None,
        },
        EditorCommand::OpenCommentDraft,
        EditorCommand::InsertFootnote,
        EditorCommand::InsertEndnote,
        EditorCommand::InsertPageBreak,
        EditorCommand::InsertColumnBreak,
    ];
    assert!(off.iter().all(|command| !session.is_turned_off(command)));
    for open in [
        EditorCommand::InsertFootnote,
        EditorCommand::InsertHeader(HeaderPages::Default),
        EditorCommand::InsertFooter(HeaderPages::Default),
    ] {
        run(&mut session, [EditorCommand::LeaveStory, open]);
        let revision = session.revision();
        for command in &off {
            assert!(session.is_turned_off(command));
            assert_eq!(
                session.dispatch(command.clone()),
                Err(EditRefusal::NotInStory),
                "{command:?}"
            );
        }
        assert_eq!(session.revision(), revision);
        let on = [
            EditorCommand::ToggleBold,
            typed("a"),
            EditorCommand::InsertTable { rows: 1, cols: 2 },
            EditorCommand::ToggleBulletedList,
        ];
        assert!(on.iter().all(|command| !session.is_turned_off(command)));
        run(&mut session, on);
    }
}

#[test]
fn a_selection_stays_in_one_story() {
    let mut session = session("Body text");
    let body = session.selection().focus;
    run(
        &mut session,
        [EditorCommand::InsertFootnote, typed("Seen.")],
    );
    let note = session.selection().focus;
    for selection in [Selection::new(body, note), Selection::new(note, body)] {
        let refused = session.dispatch(EditorCommand::SetSelection(selection));
        assert_eq!(refused, Err(EditRefusal::AcrossStories));
        assert_eq!(session.selection().focus, note);
    }
    // Select All takes the active story alone.
    run(&mut session, [EditorCommand::SelectAll, typed("New")]);
    assert_eq!(text_of(&session, StoryKey::Body), "Body text\u{fffc}");
    assert_eq!(text_of(&session, session.active_story()), "New");
}

/// Find and Replace All keep to the active story, and follow it into another.
#[test]
fn find_and_replace_keep_to_the_active_story() {
    let mut session = session("the word, a word");
    run(
        &mut session,
        [
            EditorCommand::InsertFootnote,
            typed("a word"),
            EditorCommand::LeaveStory,
            EditorCommand::SetFindQuery(FindQuery::new("word".to_owned())),
        ],
    );
    assert_eq!(session.find_matches().len(), 2);
    let note = session.source().stories()[1];
    run(&mut session, [EditorCommand::EnterStory(note)]);
    assert_eq!(session.find_matches().len(), 1);
    let replaced = session.dispatch(EditorCommand::ReplaceAll("text".to_owned()));
    assert_eq!(replaced, Ok(CommandOutcome::Replaced { count: 1 }));
    assert_eq!(text_of(&session, note), "\u{fffc} a text");
    assert_eq!(
        text_of(&session, StoryKey::Body),
        "the word, a word\u{fffc}"
    );
}

/// The page setup from a header changes the section of the body that shows it.
#[test]
fn the_margins_change_from_within_a_header() {
    let mut session = session("Body text");
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            EditorCommand::SetMargins {
                top_twips: Some(2000),
                bottom_twips: None,
                left_twips: None,
                right_twips: None,
            },
        ],
    );
    let start = session.source().start().unwrap();
    assert_eq!(session.source().page_setup(start).margin_top_twips, 2000);
    assert!(matches!(session.active_story(), StoryKey::Header(_)));
}

/// A selection over the paragraphs of a header holds the places between its ends, and none of
/// the body.
#[test]
fn a_selection_in_a_header_holds_the_paragraphs_between_its_ends() {
    let mut session = session("Body text");
    let body = session.selection().focus;
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            typed("one"),
            EditorCommand::SplitParagraph,
            typed("two"),
            EditorCommand::SplitParagraph,
            typed("three"),
        ],
    );
    let header = session.active_story();
    let middle = session.source().story_paragraphs(header)[1];
    let range = session.source().story_range(header).unwrap();
    session
        .dispatch(EditorCommand::SetSelection(Selection::new(
            range.start,
            range.end,
        )))
        .unwrap();
    let within = EditPosition::new(middle, 1, Affinity::Before);
    assert!(session.selection_holds(within));
    assert!(!session.selection_holds(body));
}

/// Different First Page and Different Odd & Even turn on and off from within a header, each as
/// one step that the undo takes back, and the caret stays where it is.
#[test]
fn the_switches_of_the_first_and_the_even_pages_turn_on_and_off_from_a_header() {
    let mut session = session("Body text");
    run(
        &mut session,
        [EditorCommand::InsertHeader(HeaderPages::Default)],
    );
    let header = session.active_story();
    let first = |session: &EditorSession| {
        let start = session.source().start().unwrap();
        session.source().section_at(start).unwrap().own_first_page
    };
    run(&mut session, [EditorCommand::SetOwnFirstPage(true)]);
    assert!(first(&session));
    assert_eq!(session.active_story(), header);
    run(&mut session, [EditorCommand::SetEvenAndOddHeaders(true)]);
    assert!(session.source().tells_even_pages());
    run(
        &mut session,
        [
            EditorCommand::SetOwnFirstPage(false),
            EditorCommand::SetEvenAndOddHeaders(false),
        ],
    );
    assert!(!first(&session) && !session.source().tells_even_pages());
    run(&mut session, [EditorCommand::Undo]);
    assert!(session.source().tells_even_pages());
}

/// A switch of the first or the even pages that is so already changes nothing, makes no step
/// and keeps the caret in its header.
#[test]
fn a_switch_that_is_so_already_makes_no_step() {
    let mut session = session("Body text");
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            EditorCommand::SetEvenAndOddHeaders(true),
        ],
    );
    let header = session.active_story();
    let revision = session.revision();
    for command in [
        EditorCommand::SetOwnFirstPage(false),
        EditorCommand::SetEvenAndOddHeaders(true),
    ] {
        assert_eq!(session.dispatch(command), Ok(CommandOutcome::NoOp));
    }
    assert_eq!(
        (session.revision(), session.active_story()),
        (revision, header)
    );
}

/// Remove Header takes the header from its section and puts the caret back into the body, where
/// it stood before the header opened; with no header shown, it changes nothing.
#[test]
fn remove_header_takes_the_shown_header_and_goes_back_to_the_body() {
    let mut session = session("Body text");
    let caret = session.selection();
    run(
        &mut session,
        [
            EditorCommand::InsertHeader(HeaderPages::Default),
            typed("Head"),
            EditorCommand::RemoveHeader(HeaderPages::Default),
        ],
    );
    assert_eq!(session.active_story(), StoryKey::Body);
    assert_eq!(session.selection().focus.offset, caret.focus.offset);
    let start = session.source().start().unwrap();
    let shown = session
        .source()
        .shown_margin(start, HeaderPages::Default, true);
    assert_eq!(shown, None);
    assert_eq!(
        session.dispatch(EditorCommand::RemoveHeader(HeaderPages::Default)),
        Ok(CommandOutcome::NoOp)
    );
    assert_eq!(
        session.dispatch(EditorCommand::RemoveFooter(HeaderPages::First)),
        Ok(CommandOutcome::NoOp)
    );
}
