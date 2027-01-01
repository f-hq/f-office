//! The review: the editing modes and the access that allows them, the person's typed text as a
//! suggestion in Suggesting, no change in Viewing, the acceptance and the rejection of the
//! listed changes, and the comment threads, each as the person's access allows.

use f_office::transaction::{
    BuiltInStyle, ChangeScope, CommentThread, EditRange, FormatChange, TrackedChange,
    TrackedChangeKind,
};
use f_office::{Alignment, HighlightColor};

use super::*;

/// The person of the tests.
const PERSON: &str = "Ana";

/// A session on a paragraph of the text `Hello world`, whose text shows the tracked changes
/// inline as the editor's pages do, with the person's name set.
fn named_session() -> EditorSession {
    named_session_of("<w:p><w:r><w:t>Hello world</w:t></w:r></w:p>")
}

/// A session on the body `body`, whose text shows the tracked changes inline, with the
/// person's name set.
fn named_session_of(body: &str) -> EditorSession {
    let bytes = package(body, &[]);
    let mut options = f_office::Options::default();
    options.markup_mode = f_office::MarkupMode::InlineMarkup;
    let source = f_office::PreparedDocument::open(&bytes, &options)
        .and_then(|prepared| prepared.source_document())
        .unwrap();
    let mut session = EditorSession::new(source, bytes).unwrap();
    session.set_revision_author(Some(PERSON.to_owned()));
    session
}

/// The kind, the author and the text of each tracked change of the session.
fn changes(session: &EditorSession) -> Vec<(TrackedChangeKind, String, String)> {
    session
        .tracked_changes()
        .into_iter()
        .map(|change| (change.kind, change.author, change.text))
        .collect()
}

#[test]
fn suggesting_turns_typed_text_into_a_suggestion_of_the_person() {
    let mut session = named_session();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    assert_eq!(session.editing_mode(), EditingMode::Suggesting);
    select(&mut session, 0, 5, 5);
    type_text(&mut session, ",");
    assert_eq!(
        changes(&session),
        [(
            TrackedChangeKind::Insertion,
            PERSON.to_owned(),
            ",".to_owned()
        )]
    );
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Editing),
    );
    select(&mut session, 0, 0, 0);
    type_text(&mut session, "Oh ");
    assert_eq!(changes(&session).len(), 1, "Editing types plain text");
    assert!(
        !main_xml(&session).contains("trackRevisions"),
        "{}",
        main_xml(&session)
    );
}

#[test]
fn the_access_limits_the_modes_and_a_new_access_starts_in_its_first_mode() {
    let mut session = named_session();
    session.set_editing_access(EditingAccess::Comment);
    assert_eq!(session.editing_mode(), EditingMode::Suggesting);
    assert_eq!(
        session.dispatch(EditorCommand::SetEditingMode(EditingMode::Editing)),
        Err(EditRefusal::NotAllowed)
    );
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    session.set_editing_access(EditingAccess::View);
    assert_eq!(session.editing_mode(), EditingMode::Viewing);
    assert_eq!(
        session.dispatch(EditorCommand::SetEditingMode(EditingMode::Suggesting)),
        Err(EditRefusal::NotAllowed)
    );
    session.set_editing_access(EditingAccess::Comment);
    assert_eq!(session.editing_mode(), EditingMode::Suggesting);
    session.set_editing_access(EditingAccess::Edit);
    assert_eq!(session.editing_mode(), EditingMode::Editing);
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    session.set_editing_access(EditingAccess::Edit);
    assert_eq!(
        session.editing_mode(),
        EditingMode::Viewing,
        "the same access keeps the chosen mode"
    );
}

#[test]
fn viewing_changes_nothing_and_keeps_the_selection_and_the_copy() {
    let mut session = named_session();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::Copy);
    assert_eq!(
        session.dispatch(EditorCommand::InsertText("x".to_owned())),
        Err(EditRefusal::NotAllowed)
    );
    assert_eq!(
        session.dispatch(EditorCommand::ToggleBold),
        Err(EditRefusal::NotAllowed)
    );
    assert_eq!(
        session.dispatch(EditorCommand::AddComment {
            text: "Note".to_owned(),
            date: None,
        }),
        Err(EditRefusal::NotAllowed)
    );
    assert_eq!(
        session.dispatch(EditorCommand::OpenCommentDraft),
        Err(EditRefusal::NotAllowed)
    );
    assert_eq!(session.view_state().active_dialog, None);
    assert_eq!(text(&session), "Hello world");
    assert!(!session.can_undo());
}

#[test]
fn the_draft_of_a_comment_selects_the_word_that_it_will_mark() {
    let mut session = named_session();
    select(&mut session, 0, 8, 8);
    assert_eq!(
        session.dispatch(EditorCommand::OpenCommentDraft),
        Ok(CommandOutcome::SelectionChanged)
    );
    assert_eq!(
        session.view_state().active_dialog,
        Some(UiDialog::CommentDraft)
    );
    let range = session.selection_range();
    assert_eq!((range.start.offset, range.end.offset), (6, 11));
    assert!(!session.can_undo());
}

/// A session of [`named_session`] with a comment of "Which world?" on its second word, which
/// the command marks from a caret inside it, and the comment's ID.
fn commented_session() -> (EditorSession, String) {
    let mut session = named_session();
    select(&mut session, 0, 8, 8);
    run(
        &mut session,
        EditorCommand::AddComment {
            text: "Which world?".to_owned(),
            date: Some("2026-12-25T10:00:00Z".to_owned()),
        },
    );
    let id = session.comment_threads()[0].comment.id.clone();
    (session, id)
}

#[test]
fn a_comment_on_a_caret_marks_the_word_at_the_caret() {
    let (session, _) = commented_session();
    let threads = session.comment_threads();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].comment.author, PERSON);
    assert_eq!(threads[0].comment.text, "Which world?");
    let range = threads[0].range.unwrap();
    assert_eq!((range.start.offset, range.end.offset), (6, 11));
}

#[test]
fn a_comment_takes_a_reply_a_resolve_and_a_delete_that_undo_takes_back() {
    let (mut session, id) = commented_session();
    run(
        &mut session,
        EditorCommand::ReplyToComment {
            comment: id.clone(),
            text: "This one".to_owned(),
            date: None,
        },
    );
    run(
        &mut session,
        EditorCommand::ResolveComment {
            comment: id.clone(),
            resolved: true,
        },
    );
    let threads = session.comment_threads();
    assert_eq!(threads[0].replies.len(), 1);
    assert!(threads[0].resolved);
    run(&mut session, EditorCommand::DeleteComment(id));
    assert_eq!(session.comment_threads(), Vec::<CommentThread>::new());
    run(&mut session, EditorCommand::Undo);
    assert_eq!(session.comment_threads().len(), 1);
}

#[test]
fn a_listed_change_is_accepted_or_rejected_by_its_range() {
    let mut session = named_session();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    select(&mut session, 0, 11, 11);
    type_text(&mut session, "!");
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::DeleteSelection);
    let listed = session.tracked_changes();
    assert_eq!(listed.len(), 2, "{listed:?}");
    run(
        &mut session,
        EditorCommand::RejectChange(listed[0].shown, ChangeScope::Text),
    );
    let left = session.tracked_changes()[0].shown;
    run(
        &mut session,
        EditorCommand::AcceptChange(left, ChangeScope::Text),
    );
    assert_eq!(session.tracked_changes(), Vec::<TrackedChange>::new());
    assert_eq!(text(&session), "Hello world!");
}

#[test]
fn a_commenter_rejects_and_removes_only_what_they_wrote() {
    let mut session = named_session();
    select(&mut session, 0, 0, 5);
    run(
        &mut session,
        EditorCommand::AddComment {
            text: "Mine".to_owned(),
            date: None,
        },
    );
    session.set_revision_author(Some("Bo".to_owned()));
    select(&mut session, 0, 6, 11);
    run(
        &mut session,
        EditorCommand::AddComment {
            text: "Theirs".to_owned(),
            date: None,
        },
    );
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    select(&mut session, 0, 11, 11);
    type_text(&mut session, "?");
    session.set_revision_author(Some(PERSON.to_owned()));
    session.set_editing_access(EditingAccess::Comment);
    let theirs = session.tracked_changes()[0].shown;
    assert_eq!(
        session.dispatch(EditorCommand::AcceptChange(theirs, ChangeScope::Text)),
        Err(EditRefusal::NotAllowed)
    );
    assert_eq!(
        session.dispatch(EditorCommand::RejectChange(theirs, ChangeScope::Text)),
        Err(EditRefusal::NotAllowed)
    );
    let ids: Vec<(String, String)> = session
        .comment_threads()
        .into_iter()
        .map(|thread| (thread.comment.author, thread.comment.id))
        .collect();
    let id_of = |author: &str| {
        ids.iter()
            .find(|(found, _)| found == author)
            .map(|(_, id)| id.clone())
            .unwrap()
    };
    assert_eq!(
        session.dispatch(EditorCommand::DeleteComment(id_of("Bo"))),
        Err(EditRefusal::NotAllowed)
    );
    run(&mut session, EditorCommand::DeleteComment(id_of(PERSON)));
    select(&mut session, 0, 0, 0);
    type_text(&mut session, "A ");
    let own = session.tracked_changes()[0].shown;
    run(
        &mut session,
        EditorCommand::RejectChange(own, ChangeScope::Text),
    );
    assert_eq!(session.comment_threads().len(), 1);
}

#[test]
fn a_commenter_keeps_a_comment_that_another_person_replied_to() {
    let (mut session, comment) = commented_session();
    let reply = |session: &mut EditorSession, text: &str| {
        run(
            session,
            EditorCommand::ReplyToComment {
                comment: comment.clone(),
                text: text.to_owned(),
                date: None,
            },
        );
    };
    reply(&mut session, "Mine");
    session.set_revision_author(Some("Bo".to_owned()));
    reply(&mut session, "Theirs");
    session.set_revision_author(Some(PERSON.to_owned()));
    session.set_editing_access(EditingAccess::Comment);
    let delete = |id: &str| EditorCommand::DeleteComment(id.to_owned());
    assert_eq!(
        session.dispatch(delete(&comment)),
        Err(EditRefusal::NotAllowed)
    );
    let replies = session.comment_threads()[0].replies.clone();
    assert_eq!(
        session.dispatch(delete(&replies[1].id)),
        Err(EditRefusal::NotAllowed)
    );
    run(&mut session, delete(&replies[0].id));
    assert_eq!(session.comment_threads()[0].replies.len(), 1);
}

#[test]
fn a_commenter_cannot_reject_a_change_of_the_properties_of_another_person() {
    let stamp = r#"w:author="Bo" w:date="2026-12-01T00:00:00Z""#;
    let mut session = named_session_of(&format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblPrChange w:id="1" {stamp}><w:tblPr/></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="2" {stamp}><w:pPr/></w:pPrChange></w:pPr><w:r><w:t>Hello world</w:t></w:r></w:p>"#
    ));
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    select(&mut session, 0, 4, 4);
    type_text(&mut session, "!");
    session.set_editing_access(EditingAccess::Comment);
    let own = session.tracked_changes()[0].shown;
    assert_eq!(
        session.dispatch(EditorCommand::RejectChange(own, ChangeScope::Text)),
        Err(EditRefusal::NotAllowed)
    );
    let theirs = EditRange::new(place(&session, 1, 0), place(&session, 1, 5));
    assert_eq!(
        session.dispatch(EditorCommand::RejectChange(theirs, ChangeScope::Paragraphs)),
        Err(EditRefusal::NotAllowed)
    );
    assert!(main_xml(&session).contains("w:pPrChange"));
    session.set_editing_access(EditingAccess::Edit);
    run(
        &mut session,
        EditorCommand::RejectChange(own, ChangeScope::Text),
    );
    assert!(!main_xml(&session).contains("w:tblPrChange"));
    assert_eq!(text(&session), "Cell\nHello world");
}

/// Whether the review panel shows for the session's document.
fn panel_shows(session: &EditorSession) -> bool {
    let open = session.has_open_review_items();
    session.view_state().review_panel.shows(open)
}

/// Opens or closes the panel, as the chrome does.
fn toggle_panel(session: &mut EditorSession) {
    let mode = session.view_state().review_panel;
    let mode = mode.toggled(session.has_open_review_items());
    run(session, EditorCommand::SetReviewPanel(mode));
}

/// Resolves the thread of `comment`, or opens it again.
fn resolve(session: &mut EditorSession, comment: &str, resolved: bool) {
    let comment = comment.to_owned();
    run(session, EditorCommand::ResolveComment { comment, resolved });
}

/// The panel closes with the last open thread, and shows the resolved threads alone when the
/// person opens it.
#[test]
fn the_review_panel_closes_with_the_last_open_thread() {
    let (mut session, comment) = commented_session();
    assert!(panel_shows(&session));
    resolve(&mut session, &comment, true);
    assert!(!panel_shows(&session), "a resolved thread keeps it closed");
    toggle_panel(&mut session);
    assert!(
        panel_shows(&session),
        "the person reads the resolved thread"
    );
    resolve(&mut session, &comment, false);
    assert!(panel_shows(&session));
    resolve(&mut session, &comment, true);
    assert!(!panel_shows(&session), "the last open thread closes it");
}

/// Closing the resolved threads does not hide a thread that opens later.
#[test]
fn a_panel_closed_over_resolved_threads_shows_the_next_open_one() {
    let (mut session, comment) = commented_session();
    resolve(&mut session, &comment, true);
    toggle_panel(&mut session);
    toggle_panel(&mut session);
    assert!(!panel_shows(&session));
    resolve(&mut session, &comment, false);
    assert!(panel_shows(&session));
}

/// The panel that the person closed over an open thread stays closed through a reply, and their
/// new comment opens it.
#[test]
fn a_closed_review_panel_opens_for_the_persons_new_comment() {
    let (mut session, comment) = commented_session();
    toggle_panel(&mut session);
    assert!(!panel_shows(&session));
    let (text, date) = ("Later".to_owned(), None);
    let reply = EditorCommand::ReplyToComment {
        comment,
        text,
        date,
    };
    run(&mut session, reply);
    assert!(!panel_shows(&session));
    let (text, date) = ("Mine".to_owned(), None);
    run(&mut session, EditorCommand::AddComment { text, date });
    assert!(panel_shows(&session));
}

/// A session with a suggested deletion of "Hello" by the person and an insertion by Bo.
fn two_authors() -> EditorSession {
    let mut session = named_session();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::DeleteSelection);
    session.set_revision_author(Some("Bo".to_owned()));
    select(&mut session, 0, 11, 11);
    type_text(&mut session, "!");
    session.set_revision_author(Some(PERSON.to_owned()));
    assert_eq!(session.tracked_changes().len(), 2);
    session
}

#[test]
fn a_display_without_markup_shows_the_final_text_and_changes_no_document() {
    let mut session = two_authors();
    let xml = main_xml(&session);
    select(&mut session, 0, 5, 8);
    run(
        &mut session,
        EditorCommand::SetMarkupDisplay(MarkupDisplay::None),
    );
    assert_eq!(session.view_state().markup_display, MarkupDisplay::None);
    assert_eq!(text(&session), " world!");
    assert_eq!(session.selection_range().start.offset, 0);
    assert_eq!(session.selection_range().end.offset, 3);
    assert_eq!(main_xml(&session), xml);
    assert_eq!(session.tracked_changes().len(), 2, "the cards stay");
}

#[test]
fn a_viewer_changes_the_markup_display_and_everyone_gets_the_marks_back() {
    let mut session = two_authors();
    for (display, shown) in [
        (MarkupDisplay::None, " world!"),
        (MarkupDisplay::All, "Hello world!"),
    ] {
        run(&mut session, EditorCommand::SetMarkupDisplay(display));
        assert_eq!(text(&session), shown);
    }
    // Viewing changes nothing, and the display is no change.
    session.set_editing_access(EditingAccess::View);
    run(
        &mut session,
        EditorCommand::SetMarkupDisplay(MarkupDisplay::Simple),
    );
    assert_eq!(text(&session), " world!");
}

#[test]
fn accept_all_and_reject_all_take_the_changes_of_one_author_or_of_everyone() {
    let mut session = two_authors();
    run(
        &mut session,
        EditorCommand::AcceptAllChanges(Some("Bo".to_owned())),
    );
    assert_eq!(
        changes(&session),
        [(
            TrackedChangeKind::Deletion,
            PERSON.to_owned(),
            "Hello".to_owned()
        )]
    );
    run(&mut session, EditorCommand::Undo);
    assert_eq!(session.tracked_changes().len(), 2, "one undo takes it back");
    run(&mut session, EditorCommand::RejectAllChanges(None));
    assert_eq!(session.tracked_changes(), Vec::<TrackedChange>::new());
    assert_eq!(text(&session), "Hello world");
}

/// Reject all leaves the caret alone and records none, so its redo finds the caret of the undo
/// before, past the end of the text that it shortens.
#[test]
fn the_redo_of_reject_all_keeps_the_caret_in_the_text() {
    let mut session = suggesting();
    let end = text(&session).len();
    select(&mut session, 0, end, end);
    type_text(&mut session, " and all");
    select(&mut session, 0, 0, 0);
    run(&mut session, EditorCommand::RejectAllChanges(None));
    for command in [
        EditorCommand::Undo,
        EditorCommand::Undo,
        EditorCommand::Redo,
        EditorCommand::Redo,
    ] {
        run(&mut session, command);
        let caret = session.selection().focus;
        assert!(caret.offset <= text(&session).len(), "{caret:?}");
    }
    assert_eq!(session.selection().focus.offset, end);
}

/// Reject all of a suggested table moves a selection that reaches into it to the text after it.
#[test]
fn the_rejection_of_a_suggested_table_takes_the_selection_out_of_it() {
    let mut session = named_session_of(
        "<w:p><w:r><w:t>Before</w:t></w:r></w:p><w:p><w:r><w:t>After</w:t></w:r></w:p>",
    );
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    select(&mut session, 1, 0, 0);
    run(
        &mut session,
        EditorCommand::InsertTable { rows: 2, cols: 2 },
    );
    let paragraphs = session.source().paragraphs();
    let at = |index: usize| EditPosition::new(paragraphs[index], 0, Affinity::After);
    let (before, cell) = (at(0), at(3));
    run(
        &mut session,
        EditorCommand::SetSelection(Selection::new(before, cell)),
    );
    run(&mut session, EditorCommand::RejectAllChanges(None));
    let range = session.selection_range();
    let last = session.source().paragraphs().last().copied();
    assert_eq!(Some(range.end.paragraph), last);
    assert!(session.source().formatted_paragraphs_of(range).is_ok());
}

#[test]
fn a_commenter_rejects_all_of_their_own_changes_alone() {
    let mut session = two_authors();
    session.set_editing_access(EditingAccess::Comment);
    for refused in [
        EditorCommand::AcceptAllChanges(None),
        EditorCommand::AcceptAllChanges(Some(PERSON.to_owned())),
        EditorCommand::RejectAllChanges(None),
        EditorCommand::RejectAllChanges(Some("Bo".to_owned())),
    ] {
        assert_eq!(session.dispatch(refused), Err(EditRefusal::NotAllowed));
    }
    run(
        &mut session,
        EditorCommand::RejectAllChanges(Some(PERSON.to_owned())),
    );
    assert_eq!(text(&session), "Hello world!");
    assert_eq!(session.tracked_changes().len(), 1);
}

#[test]
fn a_reply_to_a_change_is_a_comment_on_its_text() {
    let mut session = two_authors();
    let change = session.tracked_changes()[0].shown;
    let reply = |text: &str| EditorCommand::ReplyToChange {
        change,
        text: text.to_owned(),
        date: None,
    };
    run(
        &mut session,
        EditorCommand::SetMarkupDisplay(MarkupDisplay::None),
    );
    run(&mut session, reply("Keep the greeting?"));
    let threads = session.comment_threads();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].comment.author, PERSON);
    let shown = threads[0].shown.unwrap();
    assert_eq!((shown.start.offset, shown.end.offset), (0, 5));
    assert_eq!(session.tracked_changes().len(), 2, "the change waits");
    session.set_editing_access(EditingAccess::View);
    assert!(session.dispatch(reply("No")).is_err());
}

/// A session in Suggesting mode on the text `Hello world`.
fn suggesting() -> EditorSession {
    let mut session = named_session();
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    session
}

/// Runs `command` on a word in Suggesting mode, which makes one suggestion of the kind `kind`
/// that names its change, and rejects it, which puts the formatting back.
fn check_suggested(kind: TrackedChangeKind, command: EditorCommand) {
    let name = format!("{command:?}");
    let mut session = suggesting();
    select(&mut session, 0, 0, 5);
    let before = session.selection_format();
    run(&mut session, command);
    let changes = session.tracked_changes();
    let made: Vec<_> = changes
        .iter()
        .map(|change| (change.kind, change.author.as_str()))
        .collect();
    assert_eq!(made, [(kind, PERSON)], "{name}");
    assert_ne!(changes[0].formats, [FormatChange::Other], "{name}");
    assert_ne!(session.selection_format(), before, "{name}");
    run(
        &mut session,
        EditorCommand::RejectChange(changes[0].shown, changes[0].scope()),
    );
    assert_eq!(session.tracked_changes(), [], "{name}");
    assert_eq!(session.selection_format(), before, "{name}");
}

#[test]
fn each_command_of_characters_makes_a_suggestion_that_its_rejection_takes_back() {
    for command in [
        EditorCommand::ToggleBold,
        EditorCommand::ToggleItalic,
        EditorCommand::ToggleUnderline,
        EditorCommand::ToggleStrikethrough,
        EditorCommand::ToggleSuperscript,
        EditorCommand::SetFontFamily("Georgia".to_owned()),
        EditorCommand::SetFontSize(40),
        EditorCommand::GrowFont,
        EditorCommand::SetTextColor(Some("FF0000".to_owned())),
        EditorCommand::SetHighlight(Some(HighlightColor::Yellow)),
    ] {
        check_suggested(TrackedChangeKind::Formatting, command);
    }
}

#[test]
fn each_command_of_paragraphs_makes_a_suggestion_that_its_rejection_takes_back() {
    for command in [
        EditorCommand::Align(Alignment::Center),
        EditorCommand::SetLineSpacing(LineSpacingPreset::Double),
        EditorCommand::ToggleSpaceBefore,
        EditorCommand::ToggleSpaceAfter,
        EditorCommand::IncreaseIndent,
        EditorCommand::ApplyStyle(BuiltInStyle::Heading(1)),
        EditorCommand::ToggleBulletedList,
        EditorCommand::ToggleNumberedList,
    ] {
        check_suggested(TrackedChangeKind::ParagraphFormatting, command);
    }
}

#[test]
fn bold_pressed_twice_leaves_no_suggestion() {
    let mut session = suggesting();
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::ToggleBold);
    assert_eq!(
        session.tracked_changes()[0].formats,
        [FormatChange::Bold(true)]
    );
    run(&mut session, EditorCommand::ToggleBold);
    assert_eq!(session.tracked_changes(), []);
}

#[test]
fn text_typed_in_bold_is_one_suggestion_of_text() {
    let mut session = suggesting();
    select(&mut session, 0, 11, 11);
    run(&mut session, EditorCommand::ToggleBold);
    type_text(&mut session, "!");
    assert_eq!(changes(&session).len(), 1);
    let xml = main_xml(&session);
    assert!(
        xml.contains("<w:b/>") && !xml.contains("rPrChange"),
        "{xml}"
    );
}

#[test]
fn a_commenter_suggests_formatting_and_rejects_only_their_own() {
    let mut session = named_session();
    session.set_editing_access(EditingAccess::Comment);
    session.set_revision_author(Some("Bo".to_owned()));
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::ToggleBold);
    session.set_revision_author(Some(PERSON.to_owned()));
    select(&mut session, 0, 0, 5);
    run(&mut session, EditorCommand::Align(Alignment::Center));
    let listed = session.tracked_changes();
    let theirs = listed.iter().find(|change| change.author == "Bo").unwrap();
    let own = listed
        .iter()
        .find(|change| change.author == PERSON)
        .unwrap();
    assert_eq!(
        session.dispatch(EditorCommand::RejectChange(theirs.shown, theirs.scope())),
        Err(EditRefusal::NotAllowed)
    );
    // The paragraph's change is theirs alone, though Bo's stands on the same text.
    run(
        &mut session,
        EditorCommand::RejectChange(own.shown, own.scope()),
    );
    assert_eq!(session.tracked_changes().len(), 1);
    assert_eq!(session.tracked_changes()[0].author, "Bo");
}
