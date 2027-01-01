//! The marks on comments on the real editor: the tabs of the review panel, the emoji on a comment
//! with the picker that adds one, and the list of people that an `@` opens in a field of a
//! comment. Each test reads what the host heard, and each control that closes gives the keyboard
//! back to what had it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use f_office_editor::chrome::review_panel::marks::ReviewFilter;
use f_office_editor::comment_marks::{MarkAction, MarkSupport, Mention, REACTION_EMOJI, Reaction};
use f_office_editor::contract::{EditingAccess, EditingMode, EditorCommand, UiDialog};
use f_office_editor::roster::Collaborator;
use gpui::{Focusable as _, Modifiers, TestAppContext, VisualTestContext, point, px, size};

use crate::support::{
    ADA, NamedHost, ShellRig, dispatch, open_shell_of, place_caret, plain, secondary_key, select,
    text,
};

/// The paragraph of the document.
const TEXT: &str = "one two three four five";

/// The editor of Ada with a store of marks, and what its host heard.
struct Marked {
    rig: ShellRig<NamedHost>,
    access: Rc<Cell<EditingAccess>>,
    told: Rc<RefCell<Vec<MarkAction>>>,
}

/// An editor of [`TEXT`] on `host`, with the accounts of the room and no marks yet.
fn open(cx: &mut TestAppContext, host: NamedHost) -> (Marked, &mut VisualTestContext) {
    let (access, told) = (host.access.clone(), host.told.clone());
    let (rig, cx) = open_shell_of(cx, &plain(&[TEXT]), host);
    let people = [
        ("user-grace", "Grace Hopper"),
        ("user-alan", "Alan Turing"),
        ("user-gottlob", "Gottlob Frege"),
        (ADA, "Ada Lovelace"),
    ];
    let people = people.map(|(id, name)| Collaborator {
        user_id: id.to_owned(),
        display_name: name.to_owned(),
        avatar_url: None,
        email: None,
        is_agent: false,
        imported_authors: Vec::new(),
    });
    rig.hosted.update(cx, |hosted, cx| {
        hosted.set_collaborators(people.to_vec(), cx);
    });
    (Marked { rig, access, told }, cx)
}

/// [`open`] with a host that stores marks and gave its empty lists, and a comment on each of
/// `words`.
fn open_marked<'a>(
    cx: &'a mut TestAppContext,
    words: &[&str],
) -> (Marked, &'a mut VisualTestContext) {
    let (marked, cx) = open(cx, NamedHost::with_marks());
    marked.reactions(cx, Vec::new());
    marked.mentions(cx, &[]);
    for word in words {
        marked.comment(cx, word);
    }
    (marked, cx)
}

impl Marked {
    fn reactions(&self, cx: &mut VisualTestContext, reactions: Vec<Reaction>) {
        self.rig
            .hosted
            .update(cx, |hosted, cx| hosted.set_reactions(reactions, cx));
        cx.run_until_parked();
    }

    /// Gives the comments that mention Ada, each with whether she has not seen it.
    fn mentions(&self, cx: &mut VisualTestContext, mentions: &[(&str, bool)]) {
        let mentions = mentions.iter().map(|(key, unread)| Mention {
            comment_key: (*key).to_owned(),
            unread: *unread,
        });
        let mentions = mentions.collect();
        self.rig
            .hosted
            .update(cx, |hosted, cx| hosted.set_mentions(mentions, cx));
        cx.run_until_parked();
    }

    /// Comments on `word`, and puts the caret at the start of the text.
    fn comment(&self, cx: &mut VisualTestContext, word: &str) {
        let start = TEXT.find(word).expect("the word is there");
        select(&self.rig.view, cx, start, start + word.len());
        let add = EditorCommand::AddComment {
            text: word.to_owned(),
            date: None,
        };
        dispatch(&self.rig.view, cx, add);
        place_caret(&self.rig.view, cx, 0);
    }

    /// The ID and the key of the first comment of the thread `thread`.
    fn comment_of(&self, cx: &mut VisualTestContext, thread: usize) -> (String, String) {
        self.rig.view.read_with(cx, |view, _| {
            let threads = view.session().comment_threads();
            let comment = &threads[thread].comment;
            (comment.id.clone(), comment.key())
        })
    }

    /// What the host heard since the last call.
    fn heard(&self) -> Vec<MarkAction> {
        self.told.take()
    }

    fn filter(&self, cx: &mut VisualTestContext) -> ReviewFilter {
        self.rig
            .shell
            .read_with(cx, |shell, cx| shell.review_filter(cx))
    }

    /// Whether the keyboard goes to the document.
    fn in_document(&self, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| {
            let focus = self.rig.view.read(cx).focus_handle(cx);
            focus.is_focused(window)
        })
    }

    /// Gives Ada the role `access` and the mode `mode`.
    fn take_role(&self, cx: &mut VisualTestContext, access: EditingAccess, mode: EditingMode) {
        self.access.set(access);
        self.rig.hosted.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        dispatch(&self.rig.view, cx, EditorCommand::SetEditingMode(mode));
    }
}

fn named(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn shows(cx: &mut VisualTestContext, name: &str) -> bool {
    cx.debug_bounds(named(name.to_owned())).is_some()
}

fn click(cx: &mut VisualTestContext, name: &str) {
    let bounds = cx.debug_bounds(named(name.to_owned()));
    let bounds = bounds.unwrap_or_else(|| panic!("no {name} to click"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(&secondary_key(keys));
    cx.run_until_parked();
}

fn reaction(key: &str, emoji: &str, people: &[&str]) -> Reaction {
    Reaction {
        comment_key: key.to_owned(),
        emoji: emoji.to_owned(),
        user_ids: people.iter().map(|&id| id.to_owned()).collect(),
        count: people.len(),
        reacted: people.contains(&ADA),
    }
}

fn react(key: &str, emoji: &str, on: bool) -> MarkAction {
    MarkAction::React {
        comment_key: key.to_owned(),
        emoji: emoji.to_owned(),
        on,
    }
}

/// Each tab shows its own cards, and the count of the unread mentions goes with the last one that
/// the reader opens. The host hears of a seen comment once.
#[gpui::test]
fn the_tabs_choose_the_cards_and_an_opened_mention_is_read(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["one", "three", "five"]);
    let view = &marked.rig.view;
    let (resolved, _) = marked.comment_of(cx, 2);
    let resolve = EditorCommand::ResolveComment {
        comment: resolved,
        resolved: true,
    };
    dispatch(view, cx, resolve);
    let cards = |cx: &mut VisualTestContext| {
        [
            "review-thread-0",
            "review-thread-1",
            "review-resolved-2",
            "review-empty",
        ]
        .map(|name| shows(cx, name))
    };
    assert_eq!(marked.filter(cx), ReviewFilter::All);
    assert_eq!(cards(cx)[..2], [true, true]);
    assert!(!shows(cx, "review-filter-unread"), "nothing to read");

    click(cx, "review-filter-mentions");
    assert_eq!(cards(cx), [false, false, false, true], "no mention yet");
    let keys: Vec<String> = (0..3).map(|at| marked.comment_of(cx, at).1).collect();
    let first = marked.comment_of(cx, 0).0;
    marked.mentions(
        cx,
        &[(&keys[0], true), (&keys[2], false), ("FFFFFFFF", true)],
    );
    assert_eq!(cards(cx), [true, false, true, false]);
    assert!(shows(cx, "review-filter-unread"));
    assert!(shows(cx, &format!("review-unread-{first}")));
    assert!(marked.heard().is_empty(), "a closed card is not seen");

    click(cx, "review-thread-0");
    assert_eq!(marked.heard(), [MarkAction::Read(vec![keys[0].clone()])]);
    assert!(
        !shows(cx, "review-filter-unread"),
        "another document's mention does not count"
    );
    assert!(
        shows(cx, "review-thread-0"),
        "a read mention stays a mention"
    );
    // The same list again, as from a host that has not stored the sight yet: no second message.
    marked.mentions(cx, &[(&keys[0], true)]);
    assert!(marked.heard().is_empty());

    click(cx, "review-filter-active");
    assert_eq!(cards(cx), [true, true, false, false]);
    assert!(
        shows(cx, "review-reply-field"),
        "the open card still shows and stays open"
    );
    click(cx, "review-filter-resolved");
    assert_eq!(cards(cx), [false, false, true, false]);
    assert!(
        !shows(cx, "review-reply-field"),
        "the open card closed with its tab"
    );
    assert!(
        marked.in_document(cx),
        "and its field gave the keyboard back"
    );
    click(cx, "review-filter-all");
    assert_eq!(cards(cx)[..2], [true, true]);
}

/// A mention that arrives on the card that the reader has open is seen at once.
#[gpui::test]
fn a_mention_on_the_open_card_is_read_at_once(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["one", "three"]);
    click(cx, "review-thread-1");
    assert!(marked.heard().is_empty());
    let keys = [0, 1].map(|at| marked.comment_of(cx, at).1);
    marked.mentions(cx, &[(&keys[0], true), (&keys[1], true)]);
    assert_eq!(marked.heard(), [MarkAction::Read(vec![keys[1].clone()])]);
}

/// A click on an emoji of a comment puts the reader's there and takes it back, and the card shows
/// it before the host answers.
#[gpui::test]
fn a_click_on_an_emoji_toggles_the_readers(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["three"]);
    let (id, key) = marked.comment_of(cx, 0);
    let thumb = REACTION_EMOJI[0][0];
    marked.reactions(
        cx,
        vec![
            reaction(&key, thumb, &["user-grace"]),
            reaction(&key, "\u{1f680}", &[ADA]),
        ],
    );
    let (chip, rocket) = (format!("reaction-{id}-0"), format!("reaction-{id}-1"));
    assert!(shows(cx, &chip) && shows(cx, &rocket));
    let counts = |cx: &mut VisualTestContext| {
        marked.rig.shell.read_with(cx, |shell, cx| {
            let marks = shell.state(cx).marks.marks;
            (marks.reactions().iter())
                .map(|reaction| (reaction.count, reaction.reacted))
                .collect::<Vec<_>>()
        })
    };
    click(cx, &chip);
    assert_eq!(marked.heard(), [react(&key, thumb, true)]);
    assert_eq!(counts(cx), [(2, true), (1, true)]);
    click(cx, &chip);
    click(cx, &rocket);
    assert_eq!(
        marked.heard(),
        [react(&key, thumb, false), react(&key, "\u{1f680}", false)]
    );
    assert_eq!(counts(cx), [(1, false)], "an emoji of nobody goes");
    assert!(shows(cx, &chip) && !shows(cx, &rocket));
    assert!(marked.in_document(cx), "no click took the keyboard");
    assert!(
        !shows(cx, "review-reply-field"),
        "a click on an emoji opens no card"
    );
}

/// The picker works with the keys and with the pointer, and each way to close it gives the
/// keyboard back to the field of the reply that had it.
#[gpui::test]
fn the_picker_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["three"]);
    let (id, key) = marked.comment_of(cx, 0);
    let button = format!("review-react-{id}");
    assert!(
        !shows(cx, &button),
        "a closed card without an emoji is calm"
    );
    click(cx, "review-thread-0");
    cx.simulate_input("Yes");
    // The keyboard is in the reply's field: what is typed does not reach the document.
    let writes = |cx: &mut VisualTestContext| {
        cx.simulate_input("x");
        text(&marked.rig.view, cx) == TEXT
            && !marked.in_document(cx)
            && shows(cx, "review-reply-field")
    };
    for (close, emoji) in [
        ("escape", None),
        ("enter", Some(REACTION_EMOJI[0][0])),
        ("right right down left enter", Some(REACTION_EMOJI[1][1])),
        ("up left space", Some(REACTION_EMOJI[0][0])),
    ] {
        click(cx, &button);
        assert!(shows(cx, "reaction-picker"), "{close}");
        press(cx, close);
        assert!(!shows(cx, "reaction-picker"), "{close}");
        let heard = marked.heard();
        assert_eq!(heard.len(), usize::from(emoji.is_some()), "{close}");
        if let Some(emoji) = emoji {
            let MarkAction::React {
                comment_key,
                emoji: put,
                ..
            } = &heard[0]
            else {
                panic!("{heard:?}");
            };
            assert_eq!((comment_key, put.as_str()), (&key, emoji), "{close}");
        }
        assert!(writes(cx), "the reply goes on after {close}");
    }
    // The button that opened the picker closes it, and so does a press beside it.
    click(cx, &button);
    click(cx, &button);
    assert!(!shows(cx, "reaction-picker"));
    assert!(writes(cx));
    click(cx, &button);
    assert!(shows(cx, "reaction-picker"), "and a later press opens it");
    click(cx, "reaction-pick-2-5");
    assert_eq!(marked.heard(), [react(&key, REACTION_EMOJI[2][5], true)]);
    assert!(writes(cx));
    click(cx, &button);
    let card = cx.debug_bounds("review-thread-0").expect("the card shows");
    let beside = point(card.center().x, card.bottom() + px(200.0));
    cx.simulate_click(beside, Modifiers::none());
    cx.run_until_parked();
    assert!(!shows(cx, "reaction-picker"));
    assert!(marked.heard().is_empty());

    // The picker of a comment that goes away closes and leaves the keyboard in the document.
    click(cx, &button);
    dispatch(&marked.rig.view, cx, EditorCommand::DeleteComment(id));
    assert!(!shows(cx, "reaction-picker"));
}

/// The list of people narrows with the letters, each key that takes a name leaves the keyboard in
/// the field, and the host hears whom the posted comment names.
#[gpui::test]
fn an_at_sign_offers_the_people_and_the_post_names_them(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["one"]);
    let view = &marked.rig.view;
    let start = TEXT.find("three").expect("the word is there");
    select(view, cx, start, start + "three".len());
    dispatch(view, cx, EditorCommand::OpenCommentDraft);
    assert!(shows(cx, "review-draft"));
    cx.simulate_input("See @");
    assert!(shows(cx, "mention-person-2"), "everyone but the reader");
    assert!(!shows(cx, "mention-person-3"));
    cx.simulate_input("g");
    cx.run_until_parked();
    assert!(shows(cx, "mention-person-1") && !shows(cx, "mention-person-2"));
    // Gottlob, then Grace, and round to Gottlob.
    press(cx, "down down enter");
    assert!(!shows(cx, "mention-list"));
    cx.simulate_input("and @gr");
    press(cx, "tab");
    cx.simulate_input("and @al");
    click(cx, "mention-person-0");
    cx.simulate_input("today");
    press(cx, "secondary-enter");
    assert!(!shows(cx, "review-draft"), "the comment is posted");
    assert!(marked.in_document(cx), "the keyboard is in the document");
    let posted = view.read_with(cx, |view, _| {
        let threads = view.session().comment_threads();
        let thread = threads.iter().find(|thread| thread.comment.text != "one");
        thread.expect("the comment is there").comment.clone()
    });
    assert_eq!(
        posted.text,
        "See @Gottlob Frege and @Grace Hopper and @Alan Turing today"
    );
    let named = MarkAction::Mention {
        comment_key: posted.key(),
        user_ids: ["user-gottlob", "user-grace", "user-alan"]
            .map(str::to_owned)
            .to_vec(),
    };
    assert_eq!(marked.heard(), [named]);
}

/// Escape closes the list of people alone and leaves what the person wrote, in a reply too, whose
/// post names the people whom it names without the list.
#[gpui::test]
fn escape_closes_the_list_of_people_and_keeps_the_reply(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["three"]);
    click(cx, "review-thread-0");
    cx.simulate_input("@gr");
    assert!(shows(cx, "mention-list"));
    press(cx, "escape");
    assert!(!shows(cx, "mention-list"));
    assert!(shows(cx, "review-reply-field"), "the reply stays");
    cx.simulate_input("ace");
    cx.run_until_parked();
    assert!(!shows(cx, "mention-list"), "closed for this name");
    cx.simulate_input(" @Grace Hopper,");
    cx.run_until_parked();
    assert!(!shows(cx, "mention-list"), "the name is written out");
    click(cx, "review-reply-0");
    let reply = marked.rig.view.read_with(cx, |view, _| {
        view.session().comment_threads()[0].replies[0].clone()
    });
    assert_eq!(reply.text, "@grace @Grace Hopper,");
    let named = MarkAction::Mention {
        comment_key: reply.key(),
        user_ids: vec!["user-grace".to_owned()],
    };
    assert_eq!(marked.heard(), [named], "once");

    cx.simulate_input("plain words");
    click(cx, "review-reply-0");
    assert!(marked.heard().is_empty(), "a comment that names nobody");
    press(cx, "escape");
    assert!(marked.in_document(cx), "the next Escape leaves the reply");
}

/// A host that stores no marks, and one that has not given its first lists, gets no control for
/// them, and an `@` is a letter.
#[gpui::test]
fn a_host_without_marks_has_no_control_for_them(cx: &mut TestAppContext) {
    let (marked, cx) = open(cx, NamedHost::with_marks());
    marked.comment(cx, "three");
    let controls = |cx: &mut VisualTestContext| {
        let id = marked.comment_of(cx, 0).0;
        click(cx, "review-thread-0");
        cx.simulate_input("@");
        cx.run_until_parked();
        let shown = [
            "review-filter-mentions".to_owned(),
            format!("review-react-{id}"),
            "mention-list".to_owned(),
        ];
        let shown = shown.map(|name| shows(cx, &name));
        press(cx, "backspace escape");
        shown
    };
    assert_eq!(controls(cx), [false; 3], "the lists are not there yet");
    marked.reactions(cx, Vec::new());
    assert_eq!(controls(cx), [false, true, false]);
    marked.mentions(cx, &[]);
    assert_eq!(controls(cx), [true; 3]);
    marked.rig.hosted.update(cx, |hosted, cx| {
        hosted.host_mut().marks = MarkSupport::default();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(controls(cx), [false; 3], "a host that stores none");
}

/// In each role and mode, at the window's small and large size, the tabs and the emoji read the
/// same, the controls that change something go with the right to comment, and the draft of a
/// comment and its list of people open only with it.
#[gpui::test]
fn the_controls_of_the_marks_follow_the_role(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["three"]);
    let (id, key) = marked.comment_of(cx, 0);
    let rocket = "\u{1f680}";
    marked.reactions(cx, vec![reaction(&key, rocket, &["user-grace"])]);
    marked.mentions(cx, &[(&key, true)]);
    let view = &marked.rig.view;
    for (width, height) in [(768.0, 600.0), (1280.0, 720.0)] {
        cx.simulate_resize(size(px(width), px(height)));
        for (access, mode) in [
            (EditingAccess::Edit, EditingMode::Editing),
            (EditingAccess::Edit, EditingMode::Suggesting),
            (EditingAccess::Edit, EditingMode::Viewing),
            (EditingAccess::Comment, EditingMode::Suggesting),
            (EditingAccess::View, EditingMode::Viewing),
        ] {
            marked.take_role(cx, EditingAccess::Edit, EditingMode::Editing);
            marked.take_role(cx, access, mode);
            let cell = format!("{width}x{height}, {access:?}, {mode:?}");
            let comments = mode != EditingMode::Viewing;
            for tab in ["all", "mentions", "active", "resolved"] {
                let tab = cx.debug_bounds(named(format!("review-filter-{tab}")));
                let tab = tab.unwrap_or_else(|| panic!("a tab is missing: {cell}"));
                assert!(tab.right() <= px(width), "a tab is cut: {cell}");
            }
            let chip = format!("reaction-{id}-0");
            assert!(shows(cx, &chip), "the emoji reads in {cell}");
            assert_eq!(
                shows(cx, &format!("review-react-{id}")),
                comments,
                "the button: {cell}"
            );
            click(cx, &chip);
            click(cx, &chip);
            let heard = marked.heard();
            let toggled = [react(&key, rocket, true), react(&key, rocket, false)];
            if comments {
                assert_eq!(heard, toggled, "{cell}");
                click(cx, &format!("review-react-{id}"));
                let picker = cx.debug_bounds("reaction-picker").expect("the picker");
                assert!(
                    picker.right() <= px(width) && picker.bottom() <= px(height),
                    "the picker is cut: {cell}"
                );
                marked.take_role(cx, access, EditingMode::Viewing);
                assert!(!shows(cx, "reaction-picker"), "Viewing closes it: {cell}");
                marked.take_role(cx, access, mode);
            } else {
                // A click on an emoji that the reader may not put is one on the card, which opens.
                let read = heard.iter().all(|act| matches!(act, MarkAction::Read(_)));
                assert!(read, "{heard:?}, {cell}");
            }
            marked.mentions(cx, &[(&key, true)]);
            marked.heard();
            select(view, cx, 0, 3);
            let opens = view.update(cx, |view, cx| {
                view.dispatch(EditorCommand::OpenCommentDraft, cx).is_ok()
            });
            cx.run_until_parked();
            let draft = view.read_with(cx, |view, _| view.session().view_state().active_dialog);
            let draft = draft == Some(UiDialog::CommentDraft);
            assert_eq!(draft, comments, "the draft ({opens}): {cell}");
            if draft {
                cx.simulate_input("@gra");
                let list = cx.debug_bounds("mention-list").expect("the list of people");
                assert!(list.right() <= px(width), "the list is cut: {cell}");
                press(cx, "escape");
                assert!(!shows(cx, "mention-list") && shows(cx, "review-draft"));
                press(cx, "escape");
                assert!(!shows(cx, "review-draft"), "{cell}");
                assert!(marked.in_document(cx), "the caret is back: {cell}");
            }
        }
    }
}

/// The open list of people draws the shell no more often than the caret that blinks in the
/// document does.
#[gpui::test]
fn an_open_list_of_people_draws_no_frames_of_its_own(cx: &mut TestAppContext) {
    let (marked, cx) = open_marked(cx, &["three"]);
    let draws = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        marked.rig.take_shell_notifies();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(10));
        cx.run_until_parked();
        marked.rig.take_shell_notifies()
    };
    let still = draws(cx);
    click(cx, "review-thread-0");
    cx.simulate_input("Hello @gr");
    assert!(shows(cx, "mention-list"));
    assert!(draws(cx) <= still, "{still} draws without the list");
}
