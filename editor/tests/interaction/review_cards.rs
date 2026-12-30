//! The review's cards on the real editor: the line that names a person of the live room who
//! writes a reply, the undo toast after a decision, and the group of the comments whose text was
//! deleted.

use std::time::Duration;

use f_office_docs_collab::CollabDoc;
use f_office_editor::chrome::command::Command;
use f_office_editor::contract::{
    DocHost, EditingMode, EditorCommand, HostAction, HostCapabilities, NullHost, Selection,
    SyncStatus,
};
use f_office_editor::doc::{DocSession, load_test_fonts};
use f_office_editor::host::{AppHost, Replacement};
use f_office_editor::presence::{ActorKind, Presence, Role};
use gpui::{App, Modifiers, TestAppContext, VisualTestContext};

use crate::support::{ShellRig, dispatch, open_shell_of, place_caret, plain, select, text};

/// The paragraphs of the document.
const PARAGRAPHS: [&str; 3] = ["one two three", "four five six", "seven eight nine"];

/// The shared document of a room of the test document.
fn room_state() -> Vec<u8> {
    CollabDoc::from_docx(&plain(&PARAGRAPHS))
        .and_then(|shared| shared.export_snapshot())
        .expect("the room writes its document")
}

/// A copy of the room's document `state`.
fn join(state: &[u8]) -> DocSession {
    let (fonts, face_count) = load_test_fonts();
    let mut doc =
        DocSession::open_room(fonts, face_count, state, None).expect("the copy joins the room");
    doc.set_revision_author(Some("Ada".to_owned()));
    doc
}

/// The host of the person Ada.
#[derive(Default)]
struct NamedHost(NullHost);

impl DocHost for NamedHost {
    fn capabilities(&self) -> HostCapabilities {
        self.0.capabilities()
    }

    fn document_title(&self) -> &str {
        self.0.document_title()
    }

    fn sync_status(&self) -> SyncStatus {
        self.0.sync_status()
    }

    fn connected_agent_count(&self) -> usize {
        self.0.connected_agent_count()
    }

    fn send_action(&mut self, action: HostAction) {
        self.0.send_action(action);
    }

    fn save_docx(&mut self, docx: &[u8]) -> Result<(), String> {
        self.0.save_docx(docx)
    }
}

impl AppHost for NamedHost {
    fn revision_author(&self, _: &App) -> Option<String> {
        Some("Ada".to_owned())
    }
}

/// The editor of Ada on the room's document `doc`.
fn open_room(
    cx: &mut TestAppContext,
    doc: DocSession,
) -> (ShellRig<NamedHost>, &mut VisualTestContext) {
    let (rig, cx) = open_shell_of(cx, &plain(&PARAGRAPHS), NamedHost::default());
    rig.hosted.update(cx, |hosted, cx| {
        hosted.replace_document(doc, Replacement::AnotherFile, 0.0, cx);
    });
    cx.run_until_parked();
    (rig, cx)
}

/// The place of `word` in the body's text.
fn place(word: &str) -> (usize, usize) {
    let start = PARAGRAPHS.join("\n").find(word).expect("the word is there");
    (start, start + word.len())
}

/// Comments on `word` in `doc`, and gives the update for the room.
fn comment_in(doc: &mut DocSession, word: &str, text: &str) -> Vec<u8> {
    let (start, end) = place(word);
    let at = |offset| {
        let position = doc.flat_offset_to_edit_position(offset);
        position.expect("a place of the body")
    };
    let words = Selection::new(at(start), at(end));
    for command in [
        EditorCommand::SetSelection(words),
        EditorCommand::AddComment {
            text: text.to_owned(),
            date: None,
        },
    ] {
        doc.dispatch(command).expect("the command runs");
    }
    let update = doc.take_room_update().expect("the copy follows");
    update.expect("the comment made operations")
}

/// The ID in `doc` of the comment with the text `text`.
fn id_of(doc: &DocSession, text: &str) -> String {
    let threads = doc.session().comment_threads();
    let thread = threads.iter().find(|thread| thread.comment.text == text);
    thread.expect("the comment is there").comment.id.clone()
}

/// The presence of the session of `actor`, who writes a reply to the comment `comment`.
fn replies_to(actor: &str, comment: Option<String>) -> Presence {
    Presence {
        session_id: format!("session-{actor}"),
        actor_id: actor.to_owned(),
        display_name: format!("Person {actor}"),
        email: None,
        avatar_url: None,
        on_behalf_of: None,
        color_rgb: 0x1a73e8,
        role: Role::Commenter,
        kind: ActorKind::Person,
        selection: None,
        view_top: None,
        view_top_cursor: None,
        replying_comment_id: comment,
        inactive_ms: 0.0,
    }
}

/// A selector of a name that the test makes.
fn named(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn shows(cx: &mut VisualTestContext, name: &'static str) -> bool {
    cx.debug_bounds(name).is_some()
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("no {name} to click"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Two copies that comment at one time number their comments alike, so a presence names a comment
/// by its ID in the shared document: the line shows on the card of the comment that the other
/// person answers, and what the reader shares names the comment that they answer, only while the
/// open card's field holds text.
#[gpui::test]
fn a_reply_that_a_person_writes_shows_on_its_comment_in_every_copy(cx: &mut TestAppContext) {
    let state = room_state();
    let mut other = join(&state);
    let mut own = join(&state);
    let theirs = comment_in(&mut other, "eight", "theirs");
    let ours = comment_in(&mut own, "two", "ours");
    assert_eq!(id_of(&other, "theirs"), id_of(&own, "ours"), "one number");
    assert!(own.apply_room_update(&theirs).expect("the update fits"));
    assert!(other.apply_room_update(&ours).expect("the update fits"));
    let (rig, cx) = open_room(cx, own);

    let show = |cx: &mut VisualTestContext, presences: Vec<Presence>| {
        rig.view.update(cx, |view, cx| {
            view.set_remote_presences(presences, true, cx);
        });
        cx.run_until_parked();
    };
    let answered = other.shared_comment_id(&id_of(&other, "theirs"));
    assert!(answered.is_some());
    show(
        cx,
        vec![
            replies_to("bo", answered),
            replies_to("cy", Some("gone".to_owned())),
        ],
    );
    let (on_theirs, on_ours) = rig.view.read_with(cx, |view, _| {
        let line = |text| named(format!("review-replying-{}-0", id_of(view.doc(), text)));
        (line("theirs"), line("ours"))
    });
    assert!(shows(cx, on_theirs));
    assert!(!shows(cx, on_ours), "nobody answers the reader's comment");
    show(cx, vec![replies_to("bo", None)]);
    assert!(!shows(cx, on_theirs), "the line goes with the draft");

    let shared = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |view, _| view.local_presence().replying_comment_id)
    };
    click(cx, "review-thread-1");
    assert_eq!(shared(cx), None, "an empty field is no reply");
    cx.simulate_input("Yes");
    let comment = shared(cx).expect("the reader writes a reply");
    let there = other.shared_comment_id(&id_of(&other, "theirs"));
    assert_eq!(Some(comment), there);
    click(cx, "review-thread-0");
    assert_eq!(shared(cx), None, "another card has an empty field");
    cx.simulate_input("No");
    let there = other.shared_comment_id(&id_of(&other, "ours"));
    assert_eq!(shared(cx), there);
    cx.simulate_keystrokes("escape");
    assert_eq!(shared(cx), None, "Escape leaves the reply");
}

/// The undo toast says what a decision did and takes it back. It goes with the person's next edit
/// and after its time, and stays through an edit of another person.
#[gpui::test]
fn the_undo_toast_takes_the_decision_back_and_only_that(cx: &mut TestAppContext) {
    let state = room_state();
    let (rig, cx) = open_room(cx, join(&state));
    let view = &rig.view;
    for word in ["two", "five", "eight"] {
        let (start, end) = place(word);
        select(view, cx, start, end);
        dispatch(
            view,
            cx,
            EditorCommand::AddComment {
                text: word.to_owned(),
                date: None,
            },
        );
    }
    place_caret(view, cx, 0);
    dispatch(
        view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    cx.simulate_input("zero ");
    dispatch(
        view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Editing),
    );
    let changes = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.session().tracked_changes().len())
    };
    assert_eq!(changes(cx), 1);
    assert!(!shows(cx, "undo-toast"));

    click(cx, "review-accept-0");
    assert_eq!(changes(cx), 0);
    let toast = cx.debug_bounds("undo-toast").unwrap();
    let undo = cx.debug_bounds("undo-toast-undo").unwrap();
    let after = f32::from(toast.right() - undo.right());
    assert!((0.0..8.0).contains(&after), "Undo ends the toast: {after}");
    click(cx, "undo-toast-undo");
    assert_eq!(changes(cx), 1, "the suggestion is back");
    assert!(!shows(cx, "undo-toast"), "the toast goes with its undo");

    click(cx, "review-reject-0");
    assert!(shows(cx, "undo-toast"));
    let mut other = join(&state);
    let theirs = comment_in(&mut other, "nine", "theirs");
    view.update(cx, |view, cx| {
        view.apply_room_update(&theirs, cx)
            .expect("the update fits");
    });
    cx.run_until_parked();
    assert!(shows(cx, "undo-toast"), "another person's edit keeps it");
    place_caret(view, cx, 0);
    assert!(shows(cx, "undo-toast"), "a move of the caret is no edit");
    dispatch(view, cx, EditorCommand::InsertText("x".to_owned()));
    assert!(!shows(cx, "undo-toast"), "Undo would take the typing back");

    click(cx, "review-resolve-0");
    assert!(shows(cx, "undo-toast"));
    cx.executor().advance_clock(Duration::from_secs(8));
    cx.run_until_parked();
    assert!(!shows(cx, "undo-toast"), "the toast ends");
    let resolved = view.read_with(cx, |view, _| view.session().comment_threads()[0].resolved);
    assert!(resolved, "and the decision stays");
}

/// A thread whose text was deleted leaves its place for a closed group at the end, still open for
/// an answer, does not hold the panel open alone, and comes back with an undo.
#[gpui::test]
fn a_thread_whose_text_was_deleted_waits_in_a_group_until_an_undo(cx: &mut TestAppContext) {
    let (rig, cx) = open_room(cx, join(&room_state()));
    let view = &rig.view;
    for word in ["two", "eight"] {
        let (start, end) = place(word);
        select(view, cx, start, end);
        dispatch(
            view,
            cx,
            EditorCommand::AddComment {
                text: word.to_owned(),
                date: None,
            },
        );
    }
    let (start, end) = place("two");
    select(view, cx, start, end);
    dispatch(view, cx, EditorCommand::DeleteBackward);
    assert!(text(view, cx).starts_with("one  three"));
    assert!(!shows(cx, "review-thread-0") && shows(cx, "review-thread-1"));
    assert!(shows(cx, "review-deleted"));
    click(cx, "review-deleted");
    assert!(shows(cx, "review-thread-0"), "the group opens");
    click(cx, "review-thread-0");
    cx.simulate_input("Moved");
    click(cx, "review-reply-0");
    let replies = view.read_with(cx, |view, _| {
        view.session().comment_threads()[0].replies.len()
    });
    assert_eq!(replies, 1, "the thread takes a reply");
    dispatch(view, cx, EditorCommand::Undo);
    dispatch(view, cx, EditorCommand::Undo);
    assert_eq!(text(view, cx), PARAGRAPHS.join("\n"));
    assert!(!shows(cx, "review-deleted"), "the thread is back beside it");
    assert!(shows(cx, "review-thread-0") && shows(cx, "review-thread-1"));

    for word in ["eight", "two"] {
        let (start, end) = place(word);
        select(view, cx, start, end);
        dispatch(view, cx, EditorCommand::DeleteBackward);
    }
    assert!(!shows(cx, "review-panel"), "no card stands beside the text");
    rig.shell.update_in(cx, |shell, window, cx| {
        shell.run(
            Command::Editor(EditorCommand::ToggleReviewPanel),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(shows(cx, "review-thread-0") && shows(cx, "review-thread-1"));
}

/// A comment that a person puts where no text is has lost none: its card stands at its place and
/// says nothing of a deletion.
#[gpui::test]
fn a_comment_on_no_text_keeps_its_place(cx: &mut TestAppContext) {
    let (rig, cx) = open_room(cx, join(&room_state()));
    let view = &rig.view;
    place_caret(view, cx, 0);
    dispatch(view, cx, EditorCommand::SplitParagraph);
    place_caret(view, cx, 0);
    dispatch(
        view,
        cx,
        EditorCommand::AddComment {
            text: "A title?".to_owned(),
            date: None,
        },
    );
    assert!(shows(cx, "review-thread-0") && !shows(cx, "review-deleted"));
}
