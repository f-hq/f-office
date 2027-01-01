//! The review panel: a column at the right of the pages with a card for each comment thread and
//! each tracked change of the document, in reading order, as Google Docs shows its cards beside
//! its pages, and the card of a new comment that `Ctrl+Alt+M` opens.
//!
//! A click on a card selects the text that it marks. A comment card holds the thread's comments
//! and, while it is the open card, a field for a reply; `Ctrl+Enter` posts the text of a field and
//! Escape leaves it. A suggestion card names its change and offers Accept and Reject; a deletion
//! of one author next to their insertion makes one card, Replace. A comment on a change is a reply
//! to it and shows on its card, whose field for a reply shows while it is the open card. A line
//! names each person of the live room who writes a reply to the thread now. The threads whose text
//! was deleted, and the resolved ones, wait in two groups at the end, which a click opens; a
//! thread comes back to its place when its text does.
//!
//! The tabs of the head choose the cards: all of them, those that mention the reader, the open ones
//! and the resolved ones. Under each comment stand the emoji of its readers, and an `@` in a field
//! opens the list of the people to mention ([`marks`]).
//!
//! The head also holds the display of the changes on the pages (All Markup, Simple Markup and No
//! Markup, as in Word), the author whose cards show, and Accept all and Reject all, which take the
//! changes of that author, or those of everyone.
//!
//! The panel shows while the document has an open thread or a tracked change, and closes with the
//! last one. The toolbar's button, View and Ctrl+Alt+Shift+A open and close it at any time
//! ([`ReviewPanelMode`](crate::contract::ReviewPanelMode)); opened with nothing open, it shows the resolved threads. Each card offers what the person's access and the editing mode
//! allow: Viewing changes nothing, a commenter suggests, comments and rejects their own changes,
//! and an editor reviews every change. Each author's avatar takes the color of their changes on
//! the pages, which is Word's, also when the room shows the person in another color. A card says
//! **Verified** for an account that the live room checked and the editor can name, **via** the person
//! for an agent, and **Imported from Word** for a name that only the opened file gives
//! ([`Origin`]). The name in the document alone never verifies a person.

pub mod marks;

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Arc;

use f_office_docs_collab::Attribution;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, Focusable as _,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseDownEvent, ObjectFit,
    ParentElement as _, RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Subscription, Window, div, img, prelude::FluentBuilder as _, px, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, InputEvent, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};

use self::marks::{Field, MarksUi, comment_text, comments_of, unread_mark};
use super::avatar_stack::{AGENT_CORNER, avatar_colors, initial};
use super::command_table::{MARKUP_DISPLAYS, RunCommand, markup_label_for};
use super::format_words::format_words;
use super::icons::Icon;
use super::{ChromeState, Command, EditorShell, PresenceAction, ReviewItems};
use crate::contract::{
    ChangeScope, CommentThread, EditPosition, EditRange, EditingAccess, EditingMode, EditorCommand,
    Selection, ThreadComment, TrackedChange, TrackedChangeKind, UiDialog,
};
use crate::dates::utc_now_text;
use crate::i18n::{Arg, MessageKey, t, t_fmt};
use crate::presence::{ActorKind, Avatar};
use crate::roster::{Collaborator, account_of};
use crate::theme::{self, ChromeTheme, size};
use crate::view::same_place;

/// The width of a card, as Google Docs draws its comment cards.
pub const CARD_WIDTH: f32 = 282.0;

/// The space around the cards and between two of them.
const GAP: f32 = 8.0;

/// The key of the row of the card on the page.
const ON_PAGE: &str = "on-page";

/// The round corners of a card.
const CARD_RADIUS: f32 = size::RADIUS;

/// The side of an author's avatar on a card.
const AVATAR: f32 = 28.0;

/// The narrowest window that shows the panel: a narrower window leaves the pages its width.
pub const NARROWEST_WINDOW: f32 = 720.0;

/// The most characters of a change's text that its card shows.
const SHOWN_CHARACTERS: usize = 60;

/// The most people whom a thread names as writing a reply.
const REPLYING_MOST: usize = 3;

/// The color of a name that neither the room nor the pages give a color, as `0xRRGGBB`.
const NEUTRAL: u32 = 0x005f_6368;

/// One card of the review panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewEntry {
    /// The thread at this index of [`ReviewItems::threads`].
    Thread(usize),
    /// The change at this index of [`ReviewItems::changes`].
    Change {
        /// The change's index.
        change: usize,
        /// The index of the insertion that replaces the text of this deletion, for a deletion
        /// of one author right before an insertion of theirs.
        with: Option<usize>,
        /// The indices of the open threads on the text of the change, its replies.
        replies: Vec<usize>,
    },
}

/// The cards of `threads` and `changes` in reading order by `order`, the order of two places
/// of the source: a deletion of one author right before their insertion makes one card, an open
/// thread on the text of a change shows on the change's card, and a thread whose text was deleted
/// comes last. `made_by` names who made each change, as [`Signatures::changes`] does.
pub fn review_entries(
    threads: &[CommentThread],
    (changes, made_by): (&[TrackedChange], &[Option<Attribution>]),
    order: impl Fn(EditPosition, EditPosition) -> Ordering,
) -> Vec<ReviewEntry> {
    let mut placed: Vec<(Option<EditPosition>, ReviewEntry)> = Vec::new();
    // The threads that show on a change's card.
    let mut answered = BTreeSet::new();
    for (index, with) in change_cards(changes, made_by) {
        let Some(change) = changes.get(index) else {
            continue;
        };
        let text = whole_change(change, with.and_then(|with| changes.get(with)));
        let mut replies = Vec::new();
        for (at, thread) in threads.iter().enumerate() {
            let replies_here = !thread.resolved
                && thread.shown.is_some_and(|on| match change.scope() {
                    // A comment within a paragraph is none on the paragraph's formatting.
                    ChangeScope::Paragraphs => on == text,
                    _ => answers(on, text),
                });
            if replies_here && answered.insert(at) {
                replies.push(at);
            }
        }
        placed.push((
            Some(change.range.start),
            ReviewEntry::Change {
                change: index,
                with,
                replies,
            },
        ));
    }
    for (index, thread) in threads.iter().enumerate() {
        if answered.contains(&index) {
            continue;
        }
        placed.push((
            thread.range.map(|range| range.start),
            ReviewEntry::Thread(index),
        ));
    }
    placed.sort_by(|one, other| match (one.0, other.0) {
        (Some(one), Some(other)) => order(one, other),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    placed.into_iter().map(|(_, entry)| entry).collect()
}

/// The cards of `changes`, each the index of its change and of the insertion that replaces the
/// text of a deletion: first those of the changes of text and of characters, then those of
/// paragraphs, which a comment on both answers last.
fn change_cards(
    changes: &[TrackedChange],
    made_by: &[Option<Attribution>],
) -> Vec<(usize, Option<usize>)> {
    let (paragraphs, others): (Vec<usize>, Vec<usize>) = (0..changes.len()).partition(|index| {
        changes
            .get(*index)
            .is_some_and(|change| change.scope() == ChangeScope::Paragraphs)
    });
    let mut cards = Vec::new();
    let mut left = others.as_slice();
    while let [index, rest @ ..] = left {
        let with = rest.first().copied().filter(|next| {
            let pair = (changes.get(*index), changes.get(*next));
            matches!(pair, (Some(change), Some(next)) if replaces(change, next))
                && made_by.get(*index) == made_by.get(*next)
        });
        cards.push((*index, with));
        left = if with.is_some() {
            rest.get(1..).unwrap_or_default()
        } else {
            rest
        };
    }
    cards.extend(paragraphs.into_iter().map(|index| (index, None)));
    cards
}

/// The text of a change and of the insertion `with` that replaces it, in the text that shows
/// every change.
pub(super) fn whole_change(change: &TrackedChange, with: Option<&TrackedChange>) -> EditRange {
    with.map_or(change.shown, |with| {
        EditRange::new(change.shown.start, with.shown.end)
    })
}

/// Whether a comment on the text `on` answers the change of the text `change`: it starts where
/// the change does and ends within it.
fn answers(on: EditRange, change: EditRange) -> bool {
    let starts = same_place(on.start, change.start) && !same_place(on.end, on.start);
    let ends = if on.end.paragraph == change.end.paragraph {
        on.end.offset <= change.end.offset
    } else {
        // The change goes on past the paragraph in which the comment ends.
        on.end.paragraph == change.start.paragraph
    };
    starts && ends
}

/// Whether `insertion` replaces the text of `deletion`: one author's insertion that starts where
/// their deletion ends. A floating picture beside it is a change of its own.
fn replaces(deletion: &TrackedChange, insertion: &TrackedChange) -> bool {
    let (end, start) = (deletion.shown.end, insertion.shown.start);
    deletion.kind == TrackedChangeKind::Deletion
        && insertion.kind == TrackedChangeKind::Insertion
        && deletion.scope() == insertion.scope()
        && deletion.author == insertion.author
        && end.paragraph == start.paragraph
        && end.offset == start.offset
}

/// The text of a change as its card shows it: a paragraph mark as `¶`, and at most
/// [`SHOWN_CHARACTERS`] characters, with an ellipsis after a longer text. `picture` is the name of
/// a drawing, which has no text of its own.
fn shown_text(text: &str, picture: &str) -> String {
    let mut shown = String::new();
    for ch in text.chars().take(SHOWN_CHARACTERS) {
        match ch {
            '\n' | '\r' => shown.push('¶'),
            '\t' => shown.push(' '),
            '\u{fffc}' => {
                shown.push('[');
                shown.push_str(picture);
                shown.push(']');
            }
            ch => shown.push(ch),
        }
    }
    if text.chars().nth(SHOWN_CHARACTERS).is_some() {
        shown.push('…');
    }
    shown
}

/// The words of a card for the change `change`, replaced by `with` when one is given.
fn change_words(change: &TrackedChange, with: Option<&TrackedChange>, cx: &App) -> SharedString {
    let picture = t(cx, MessageKey::EditorCmdImage);
    let text = shown_text(&change.text, &picture);
    let one = |key: MessageKey| t_fmt(cx, key, &[("text", Arg::Str(&text))]);
    match (change.kind, with) {
        (TrackedChangeKind::Deletion, Some(with)) => {
            let new = shown_text(&with.text, &picture);
            t_fmt(
                cx,
                MessageKey::EditorReviewReplace,
                &[("old", Arg::Str(&text)), ("new", Arg::Str(&new))],
            )
        }
        (TrackedChangeKind::Insertion, _) => one(MessageKey::EditorReviewAdd),
        (TrackedChangeKind::Deletion, None) => one(MessageKey::EditorReviewRemove),
        (TrackedChangeKind::MoveFrom | TrackedChangeKind::MoveTo, _) => {
            one(MessageKey::EditorReviewMove)
        }
        _ => format_words(&change.formats, cx),
    }
}

/// The date of a comment as its card shows it: the day and the time of `w:date`, in UTC.
fn shown_date(date: Option<&str>) -> Option<SharedString> {
    let date = date?;
    let day = date.get(..10)?;
    Some(match date.get(11..16) {
        Some(time) => format!("{day} {time}").into(),
        None => SharedString::from(day.to_owned()),
    })
}

/// What the person may do on the cards, from their access, the editing mode and their name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Allowed<'a> {
    /// Whether the mode changes the document: every mode but Viewing.
    changes: bool,
    /// Whether the person edits, and so reviews every change and comment.
    edits: bool,
    /// The person's name.
    me: Option<&'a str>,
    /// Who the person is in a live room.
    own: Option<&'a Attribution>,
}

impl<'a> Allowed<'a> {
    fn of(state: &'a ChromeState) -> Self {
        Allowed {
            changes: state.view.editing_mode != EditingMode::Viewing,
            edits: state.access == EditingAccess::Edit,
            me: state.review.author.as_deref(),
            own: state.review.signed.own.as_ref(),
        }
    }

    /// Whether the person is `writer`: in a live room by the account, which another person of
    /// the same name does not have.
    fn own(self, writer: Writer<'_>) -> bool {
        self.me == Some(writer.name) && (self.own.is_none() || self.own == writer.signed)
    }

    fn comments(self) -> bool {
        self.changes
    }

    fn accepts(self) -> bool {
        self.changes && self.edits
    }

    /// Whether the person may reject a change or delete a comment of `writer`.
    fn withdraws(self, writer: Writer<'_>) -> bool {
        self.changes && (self.edits || self.own(writer))
    }
}

/// Who wrote a change or a comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Writer<'a> {
    /// The name in the document, which anybody can write.
    name: &'a str,
    /// The attribution in the live room's shared document.
    signed: Option<&'a Attribution>,
}

impl<'a> Writer<'a> {
    /// The writer of the change `index` of `review`.
    fn of_change(review: &'a ReviewItems, index: usize) -> Option<Self> {
        let change = review.changes.get(index)?;
        Some(Writer {
            name: &change.author,
            signed: review.signed.changes.get(index).and_then(Option::as_ref),
        })
    }

    /// The writer of `comment` of `review`.
    fn of_comment(review: &'a ReviewItems, comment: &'a ThreadComment) -> Self {
        Writer {
            name: &comment.author,
            signed: review.signed.comments.get(&comment.id),
        }
    }

    /// The person of `state`, who writes a new comment.
    fn me(state: &'a ChromeState) -> Self {
        Writer {
            name: state.review.author.as_deref().unwrap_or_default(),
            signed: state.review.signed.own.as_ref(),
        }
    }

    /// The writer's account, which only a verified attribution names.
    fn account(self) -> Option<&'a str> {
        account_of(self.signed?)
    }

    /// Whether an agent wrote it.
    fn is_agent(self) -> bool {
        self.account().is_some()
            && self
                .signed
                .is_some_and(|signed| signed.connector_id.is_some())
    }
}

/// Where the name on a card comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// The account of a person whom the live room checked, or the signed-in person of a document
    /// in no room, who wrote it in this session.
    Verified,
    /// An agent whom the live room checked.
    Agent,
    /// Only the opened file gives the name.
    Imported,
    /// None of these, such as a guest of a link, or an account that the editor cannot name yet.
    Unknown,
}

/// A card that is open, which shows the field for a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
enum OpenCard {
    /// The thread of the comment with this ID.
    Thread(String),
    /// The change of this text, in the text that shows every change, and its scope.
    Change(EditRange, ChangeScope),
}

/// A group of threads at the end of the panel, which have no place beside the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// The open threads whose text was deleted.
    Deleted,
    /// The resolved threads.
    Resolved,
}

/// The fields of the panel, the card that is open and the author whose cards show.
pub(super) struct ReviewPanelState {
    /// The field of a new comment.
    draft: Entity<TextareaState>,
    /// The field of a reply to the open thread or change.
    reply: Entity<TextareaState>,
    /// The card that is open, which shows the reply field.
    open: Option<OpenCard>,
    /// The author whose cards show, none for everyone's.
    author: Option<String>,
    /// The comment to which the live room knows that the person writes a reply.
    replying: Option<String>,
    /// Whether the group of threads whose text was deleted is open.
    deleted_open: bool,
    /// Whether the group of resolved threads is open.
    resolved_open: bool,
    /// The tab, the reaction picker and the list of people.
    marks: MarksUi,
    _events: [Subscription; 4],
}

impl ReviewPanelState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> ReviewPanelState {
        let draft_hint = t(cx, MessageKey::EditorReviewCommentPlaceholder);
        let reply_hint = t(cx, MessageKey::EditorReviewReplyPlaceholder);
        let field = |hint: SharedString, window: &mut Window, cx: &mut Context<EditorShell>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .soft_wrap(true)
                    .auto_grow(1, 6)
                    .placeholder(hint)
            })
        };
        let draft = field(draft_hint, window, cx);
        let reply = field(reply_hint, window, cx);
        let draft_events = cx.subscribe_in(
            &draft,
            window,
            |shell: &mut EditorShell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => shell.post_comment(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        let reply_events = cx.subscribe_in(
            &reply,
            window,
            |shell: &mut EditorShell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => shell.post_reply(window, cx),
                InputEvent::Change => {
                    shell.share_reply(&shell.state(cx), window, cx);
                    cx.notify();
                }
                _ => {}
            },
        );
        let draft_caret =
            cx.observe_in(&draft, window, |shell: &mut EditorShell, _, window, cx| {
                shell.follow_mention(Field::Draft, window, cx);
            });
        let reply_caret =
            cx.observe_in(&reply, window, |shell: &mut EditorShell, _, window, cx| {
                shell.follow_mention(Field::Reply, window, cx);
            });
        ReviewPanelState {
            draft,
            reply,
            open: None,
            author: None,
            replying: None,
            deleted_open: false,
            resolved_open: false,
            marks: MarksUi::new(cx),
            _events: [draft_events, reply_events, draft_caret, reply_caret],
        }
    }

    /// Refreshes the fields' hints from the active UI locale catalog.
    pub(super) fn refresh_locale(&self, window: &mut Window, cx: &mut App) {
        let draft_hint = t(cx, MessageKey::EditorReviewCommentPlaceholder);
        let reply_hint = t(cx, MessageKey::EditorReviewReplyPlaceholder);
        self.draft.update(cx, |field, cx| {
            field.set_placeholder(draft_hint, window, cx)
        });
        self.reply.update(cx, |field, cx| {
            field.set_placeholder(reply_hint, window, cx)
        });
    }

    /// Empties the fields and closes the cards, whose comments are those of a file that another
    /// file replaced: the comments of two files can have the same IDs.
    pub(super) fn forget_file(&mut self, window: &mut Window, cx: &mut App) {
        for field in [&self.draft, &self.reply] {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.open = None;
        self.author = None;
        self.deleted_open = false;
        self.resolved_open = false;
        self.marks.forget_file();
    }

    /// The author whose cards show among `review`'s: none once no card is theirs.
    fn shown_author(&self, review: &ReviewItems) -> Option<&str> {
        self.author
            .as_deref()
            .filter(|author| review.authors.iter().any(|known| known == author))
    }

    /// Whether one of the panel's fields or the reaction picker has the focus.
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.draft.focus_handle(cx).contains_focused(window, cx)
            || self.reply.focus_handle(cx).contains_focused(window, cx)
            || self.marks.has_focus(window, cx)
    }
}

/// Whether `window` is wide enough for the panel.
pub(super) fn fits(window: &Window) -> bool {
    f32::from(window.viewport_size().width) >= NARROWEST_WINDOW
}

/// Whether the panel shows for `state` where the window has room for it: a new comment's card is
/// open, or the document's items show there.
pub(super) fn shows(state: &ChromeState) -> bool {
    state.view.active_dialog == Some(UiDialog::CommentDraft)
        || state.review.shows_panel(state.view.review_panel)
}

impl EditorShell {
    /// Opens the card of a new comment, which the view opened, with the focus in its field.
    pub(super) fn open_comment_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review_panel.open = None;
        self.review_panel.draft.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Posts the new comment's text, if it has any, on the text that the draft selected, and
    /// closes the card; a refused comment keeps it.
    fn post_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.review_panel.draft.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let date = utc_now_text();
        let before = Self::comment_ids(&self.state(cx));
        let add = EditorCommand::AddComment {
            text: text.clone(),
            date,
        };
        if self.run_editor(add, window, cx).is_some() {
            self.tell_mentions(&text, &before, window, cx);
            self.review_panel
                .draft
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.close_dialog(window, cx);
        }
    }

    /// Closes the new comment's card without a comment.
    fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review_panel
            .draft
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.close_dialog(window, cx);
    }

    /// Posts the reply field's text, if it has any, to the open thread or change; a reply to a
    /// change that has one goes to that reply's thread.
    fn post_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.review_panel.reply.read(cx).value().trim().to_owned();
        let Some(open) = self.review_panel.open.clone() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let date = utc_now_text();
        let (written, before) = (text.clone(), Self::comment_ids(&self.state(cx)));
        let comment = match &open {
            OpenCard::Thread(comment) => Some(comment.clone()),
            OpenCard::Change(change, _) => self.state(cx).review.reply_on(*change),
        };
        let reply = match (comment, open) {
            (Some(comment), _) | (None, OpenCard::Thread(comment)) => {
                EditorCommand::ReplyToComment {
                    comment,
                    text,
                    date,
                }
            }
            (None, OpenCard::Change(change, _)) => {
                EditorCommand::ReplyToChange { change, text, date }
            }
        };
        if self.run_editor(reply, window, cx).is_some() {
            self.tell_mentions(&written, &before, window, cx);
            self.review_panel
                .reply
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.share_reply(&self.state(cx), window, cx);
        }
    }

    /// Tells the live room to which comment the person writes a reply, when that changed: the
    /// thread of the open card while its field holds text. A change without a reply has no thread
    /// yet, so nobody hears of its first one before it is there.
    pub(super) fn share_reply(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let writes = Allowed::of(state).comments()
            && !self.review_panel.reply.read(cx).value().trim().is_empty();
        let thread = match self.review_panel.open.as_ref().filter(|_| writes) {
            Some(OpenCard::Thread(comment)) => (state.review.threads.iter())
                .find(|thread| thread.comment.id == *comment && !thread.resolved)
                .map(|thread| thread.comment.id.clone()),
            Some(OpenCard::Change(change, _)) => state.review.reply_on(*change),
            None => None,
        };
        if thread != self.review_panel.replying {
            self.review_panel.replying.clone_from(&thread);
            let action = PresenceAction::Reply(thread.map(SharedString::from));
            (self.target.presence_action)(action, window, cx);
        }
    }

    /// Leaves the reply field: the open card closes and the focus goes back to the document.
    fn leave_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review_panel
            .reply
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.review_panel.open = None;
        self.share_reply(&self.state(cx), window, cx);
        self.focus_document(window, cx);
        cx.notify();
    }

    /// Opens the card of the thread of `comment` and selects the text that it marks.
    fn open_thread(
        &mut self,
        comment: String,
        range: Option<EditRange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = range {
            self.run_editor(
                EditorCommand::SetSelection(Selection::of(range)),
                window,
                cx,
            );
        }
        let state = self.state(cx);
        let answers = Allowed::of(&state).comments()
            && (state.review.threads.iter())
                .any(|thread| thread.comment.id == comment && !thread.resolved);
        self.open_card(OpenCard::Thread(comment), window, cx);
        if answers {
            self.review_panel.reply.focus_handle(cx).focus(window, cx);
        } else {
            self.focus_document(window, cx);
        }
        cx.notify();
    }

    /// Makes `card` the open card, with an empty reply field when another one was open.
    fn open_card(&mut self, card: OpenCard, window: &mut Window, cx: &mut Context<Self>) {
        if self.review_panel.open.as_ref() != Some(&card) {
            self.review_panel
                .reply
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.review_panel.open = Some(card);
            self.review_panel.marks.card_opened();
            let state = self.state(cx);
            self.share_reply(&state, window, cx);
            self.see_mentions(&state, window, cx);
        }
    }

    /// Opens the card of the change of the text `shown` and selects its text `range`, as a click
    /// on the card does; the focus goes to the document. A click on the open card changes
    /// nothing, so that its field keeps the focus.
    fn open_change(
        &mut self,
        ((shown, scope), range): ((EditRange, ChangeScope), EditRange),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let card = OpenCard::Change(shown, scope);
        if self.review_panel.open.as_ref() == Some(&card) {
            return;
        }
        self.open_card(card, window, cx);
        self.run_editor(
            EditorCommand::SetSelection(Selection::of(range)),
            window,
            cx,
        );
        self.focus_document(window, cx);
    }

    /// The review panel of `state`, none when it does not show.
    pub(super) fn render_review_panel(
        &self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.panel_fits || !shows(state) {
            return None;
        }
        let review = &state.review;
        let allowed = Allowed::of(state);
        let colors = Colors::of(state, window);
        let mut panel = div()
            .id("review-panel")
            .debug_selector(|| "review-panel".to_owned())
            .flex_none()
            .w(px(CARD_WIDTH + 2.0 * GAP))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(GAP));
        if state.view.active_dialog == Some(UiDialog::CommentDraft) {
            panel = panel.child(self.render_draft(allowed, &colors, window, cx));
        } else {
            panel = panel.child(self.render_panel_head(state, allowed, cx));
        }
        let entries = &review.entries;
        let author = self.review_panel.shown_author(review);
        let filter = self.review_panel.shown_filter(&state.marks);
        let marks = &state.marks.marks;
        let mut empty = true;
        let (mut deleted, mut resolved) = (Vec::new(), Vec::new());
        for (index, entry) in entries.iter().enumerate() {
            if author.is_some_and(|author| !review.is_by(entry, author)) {
                continue;
            }
            match entry {
                ReviewEntry::Thread(thread) => {
                    let Some(found) = review.threads.get(*thread) else {
                        continue;
                    };
                    if !filter.shows_thread(found, marks) {
                        continue;
                    }
                    empty = false;
                    if found.resolved {
                        resolved.push(*thread);
                    } else if review.text_deleted(found) {
                        deleted.push((index, *thread));
                    } else {
                        panel = panel
                            .child(self.render_thread(index, found, allowed, &colors, window, cx));
                    }
                }
                ReviewEntry::Change {
                    change,
                    with,
                    replies,
                } => {
                    let (Some(found), Some(writer)) = (
                        review.changes.get(*change),
                        Writer::of_change(review, *change),
                    ) else {
                        continue;
                    };
                    let with = with.and_then(|with| review.changes.get(with));
                    let replies: Vec<&CommentThread> = replies
                        .iter()
                        .filter_map(|reply| review.threads.get(*reply))
                        .collect();
                    if !filter.shows_change(&replies, marks) {
                        continue;
                    }
                    empty = false;
                    panel = panel.child(self.render_change(
                        index,
                        (found, writer),
                        (with, &replies),
                        allowed,
                        &colors,
                        window,
                        cx,
                    ));
                }
            }
        }
        if empty && state.view.active_dialog != Some(UiDialog::CommentDraft) {
            panel = panel.child(empty_note(entries.is_empty(), cx));
        }
        let alone = !review.has_open() || filter.opens_groups();
        if !deleted.is_empty() {
            panel =
                panel.child(self.render_deleted((&deleted, alone), allowed, &colors, window, cx));
        }
        if !resolved.is_empty() {
            panel = panel.child(self.render_resolved((&resolved, alone), allowed, &colors, cx));
        }
        Some(panel.into_any_element())
    }

    /// The head of the panel: its name and the button that closes it, the tabs of the cards, the
    /// lists of the markup displays and of the authors, and Accept all and Reject all as the person may.
    fn render_panel_head(
        &self,
        state: &ChromeState,
        allowed: Allowed<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let close = icon_action(
            "review-close",
            Icon::Close,
            t(cx, MessageKey::CommonClose),
            cx,
        )
        .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
            shell.run_editor(EditorCommand::ToggleReviewPanel, window, cx);
        }));
        let title = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pl(px(12.0))
            .text_size(px(size::TEXT))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.muted.hsla())
            .child(t(cx, MessageKey::EditorCmdReviewPanel))
            .child(named("review-close".to_owned(), close));
        let lists = div()
            .flex()
            .flex_row()
            .items_center()
            .child(self.render_markup_list(state, cx))
            .children(self.render_author_list(state, cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.0))
            .w(px(CARD_WIDTH))
            .child(title)
            .child(self.render_filters(state, cx))
            .child(lists)
            .children(self.render_review_all(state, allowed, cx))
            .into_any_element()
    }

    /// The list of the markup displays, whose label is the one that the pages show.
    fn render_markup_list(&self, state: &ChromeState, cx: &mut Context<Self>) -> AnyElement {
        let current = state.view.markup_display;
        let document = self.target.focus.clone();
        let button = list_label("review-markup", markup_label_for(current, cx), cx)
            .tooltip(t(cx, MessageKey::ViewerMarkupLabel))
            .dropdown_menu(move |mut menu, _, cx| {
                menu = menu.action_context(document.clone());
                for markup in MARKUP_DISPLAYS {
                    menu = menu.menu_with_check(
                        markup_label_for(markup, cx),
                        markup == current,
                        Box::new(RunCommand(Command::Editor(
                            EditorCommand::SetMarkupDisplay(markup),
                        ))),
                    );
                }
                menu
            });
        named("review-markup".to_owned(), button).into_any_element()
    }

    /// The list of the authors whose cards can show alone, none while there is one author.
    fn render_author_list(
        &self,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self.review_panel.shown_author(&state.review);
        if state.review.authors.len() < 2 && current.is_none() {
            return None;
        }
        let current = current.map(str::to_owned);
        let label = current.clone().map_or_else(
            || t(cx, MessageKey::ViewerReviewAllAuthors),
            SharedString::from,
        );
        let authors = state.review.authors.clone();
        let shell = cx.entity().downgrade();
        let button = list_label("review-author", label, cx)
            .max_w(px(CARD_WIDTH / 2.0))
            .tooltip(t(cx, MessageKey::ViewerReviewFilterAuthor))
            .dropdown_menu(move |mut menu, _, cx| {
                let choices = std::iter::once(None).chain(authors.iter().cloned().map(Some));
                for author in choices {
                    let label = author.clone().map_or_else(
                        || t(cx, MessageKey::ViewerReviewAllAuthors),
                        SharedString::from,
                    );
                    let shell = shell.clone();
                    let checked = author == current;
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, window, cx| {
                            // The shell is gone only with its window.
                            let _ = shell.update(cx, |shell, cx| {
                                shell.show_author(author.clone(), window, cx);
                            });
                        },
                    ));
                }
                menu
            });
        Some(named("review-author".to_owned(), button).into_any_element())
    }

    /// Shows the cards of `author` alone, or with none those of everyone.
    pub fn show_author(
        &mut self,
        author: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_panel.author = author;
        self.close_hidden_card(window, cx);
        cx.notify();
    }

    /// Accept all and Reject all for the changes of the author whose cards show, or of everyone,
    /// as the person may; none without such a change.
    fn render_review_all(
        &self,
        state: &ChromeState,
        allowed: Allowed<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // They would take changes that the tab hides.
        if !(self.review_panel.shown_filter(&state.marks)).shows_every_change() {
            return None;
        }
        let author = self.review_panel.shown_author(&state.review);
        let has_changes = (state.review.changes.iter())
            .any(|change| author.is_none_or(|author| change.author == author));
        let mut theirs = (0..state.review.changes.len())
            .filter_map(|index| Writer::of_change(&state.review, index))
            .filter(|writer| author.is_none_or(|author| writer.name == author));
        let rejects = allowed.accepts()
            || (author.is_some() && theirs.all(|writer| allowed.withdraws(writer)));
        if !has_changes || !rejects {
            return None;
        }
        let author = author.map(str::to_owned);
        let button = |name: &'static str, label: MessageKey, command: EditorCommand| {
            let button = Button::new(name)
                .ghost()
                .small()
                .label(t(cx, label))
                .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                    shell.run_editor(command.clone(), window, cx);
                }));
            named(name.to_owned(), button)
        };
        let accept = allowed.accepts().then(|| {
            button(
                "review-accept-all",
                MessageKey::ViewerReviewAcceptAll,
                EditorCommand::AcceptAllChanges(author.clone()),
            )
        });
        let reject = button(
            "review-reject-all",
            MessageKey::ViewerReviewRejectAll,
            EditorCommand::RejectAllChanges(author.clone()),
        );
        let row = div().flex().flex_row().items_center();
        Some(row.children(accept).child(reject).into_any_element())
    }

    /// The card of a new comment: the person's avatar, the field, and Cancel and Comment, which
    /// stays off while the field holds no text.
    fn render_draft(
        &self,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let has_text = !self.review_panel.draft.read(cx).value().trim().is_empty();
        let buttons = div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(GAP))
            .child(named(
                "review-draft-cancel".to_owned(),
                Button::new("review-draft-cancel")
                    .ghost()
                    .small()
                    .label(t(cx, MessageKey::CommonCancel))
                    .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                        shell.cancel_comment(window, cx);
                    })),
            ))
            .child(named(
                "review-draft-post".to_owned(),
                Button::new("review-draft-post")
                    .primary()
                    .small()
                    .disabled(!has_text || !allowed.comments())
                    .label(t(cx, MessageKey::EditorReviewPost))
                    .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                        shell.post_comment(window, cx);
                    })),
            ));
        let people = self.render_people(Field::Draft, colors, window, cx);
        Self::with_people_keys(card(cx), Field::Draft, cx)
            .id("review-draft")
            .debug_selector(|| "review-draft".to_owned())
            .border_color(palette.accent.hsla())
            .on_action(cx.listener(|shell, _: &Escape, window, cx| {
                shell.cancel_comment(window, cx);
            }))
            // A press outside the card closes it while its field is empty, and keeps a text that
            // the person has written.
            .on_mouse_down_out(cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                if shell.review_panel.draft.read(cx).value().trim().is_empty() {
                    shell.close_dialog(window, cx);
                }
            }))
            .child(author_row(
                Writer::me(colors.state),
                "draft",
                None,
                colors,
                cx,
            ))
            .child(
                div()
                    .relative()
                    .child(field(&self.review_panel.draft, cx))
                    .children(people),
            )
            .child(buttons)
            .into_any_element()
    }

    /// The card of an open thread: its comments, Resolve and the delete of each comment as the
    /// person may, and the reply field while it is the open card.
    fn render_thread(
        &self,
        index: usize,
        thread: &CommentThread,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let id = thread.comment.id.clone();
        let open = matches!(&self.review_panel.open, Some(OpenCard::Thread(open)) if *open == id);
        let resolve = allowed.comments().then(|| {
            let id = id.clone();
            let button = icon_action(
                ("review-resolve", index),
                Icon::Check,
                t(cx, MessageKey::EditorReviewResolve),
                cx,
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                let command = EditorCommand::ResolveComment {
                    comment: id.clone(),
                    resolved: true,
                };
                shell.run_editor(command, window, cx);
            }));
            named(format!("review-resolve-{index}"), button)
        });
        let mut body = card(cx)
            .id(("review-thread", index))
            .debug_selector(move || format!("review-thread-{index}"))
            .border_color(if open {
                palette.accent.hsla()
            } else {
                palette.line.hsla()
            });
        body = body.child(self.render_comments((thread, open), resolve, allowed, colors, cx));
        if colors.state.review.text_deleted(thread) {
            body = body.child(
                div()
                    .text_size(px(size::LABEL_TEXT))
                    .text_color(palette.muted.hsla())
                    .child(t(cx, MessageKey::EditorReviewAnchorDeleted)),
            );
        }
        if open && allowed.comments() {
            body = body.child(self.render_reply(index, colors, window, cx));
        }
        let range = thread.range;
        body.on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.open_thread(id.clone(), range, window, cx);
        }))
        .into_any_element()
    }

    /// The reply field of the open card, the card `index`, and the button that posts its text.
    fn render_reply(
        &self,
        index: usize,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_text = !self.review_panel.reply.read(cx).value().trim().is_empty();
        let post = Button::new(("review-reply", index))
            .primary()
            .small()
            .disabled(!has_text)
            .label(t(cx, MessageKey::EditorReviewReply))
            .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.post_reply(window, cx);
            }));
        let people = self.render_people(Field::Reply, colors, window, cx);
        Self::with_people_keys(div(), Field::Reply, cx)
            .flex()
            .flex_col()
            .gap(px(GAP))
            .on_action(cx.listener(|shell, _: &Escape, window, cx| {
                shell.leave_reply(window, cx);
            }))
            .child(
                div()
                    .debug_selector(|| "review-reply-field".to_owned())
                    .relative()
                    .child(field(&self.review_panel.reply, cx))
                    .children(people),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(named(format!("review-reply-{index}"), post)),
            )
            .into_any_element()
    }

    /// The comments of `thread`, the first with `action` beside its author, each with its date,
    /// its text, its emoji and its delete as the person may, and the people who write a reply to it
    /// now. `open` says that it is on the open card.
    fn render_comments(
        &self,
        (thread, open): (&CommentThread, bool),
        action: Option<gpui::Div>,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let mut list = div().flex().flex_col().gap(px(GAP));
        let mut action = action;
        let marks = &colors.state.marks.marks;
        for comment in comments_of(thread) {
            let writer = Writer::of_comment(&colors.state.review, comment);
            let mut row = author_row(
                writer,
                &format!("comment-{}", comment.id),
                shown_date(comment.date.as_deref()),
                colors,
                cx,
            );
            row = row.children(unread_mark(comment, marks, cx));
            if let Some(action) = action.take() {
                row = row.child(action);
            }
            // The removal of the first comment takes its replies along.
            let withdraws = allowed.withdraws(writer)
                && (comment.id != thread.comment.id
                    || thread.replies.iter().all(|reply| {
                        allowed.withdraws(Writer::of_comment(&colors.state.review, reply))
                    }));
            if withdraws {
                let id = comment.id.clone();
                let name = format!("review-delete-{id}");
                let button = icon_action(
                    SharedString::from(name.clone()),
                    Icon::Close,
                    t(cx, MessageKey::CommonDelete),
                    cx,
                )
                .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                    shell.run_editor(EditorCommand::DeleteComment(id.clone()), window, cx);
                }));
                row = row.child(named(name, button));
            }
            list = list.child(row).child(
                div()
                    .text_size(px(size::TEXT))
                    .text_color(palette.ink.hsla())
                    .child(comment_text(&comment.text, &colors.state.roster, cx)),
            );
            list = list.children(self.render_reactions(comment, open, allowed, colors, cx));
        }
        let people = (colors.state.replying.iter())
            .filter(|person| person.comment == thread.comment.id)
            .take(REPLYING_MOST);
        for (at, person) in people.enumerate() {
            let name = format!("review-replying-{}-{at}", thread.comment.id);
            let said = t_fmt(
                cx,
                MessageKey::EditorReviewReplying,
                &[("name", Arg::Str(&person.name))],
            );
            list = list.child(
                div()
                    .debug_selector(move || name)
                    .text_size(px(size::LABEL_TEXT))
                    .text_color(palette.muted.hsla())
                    .child(said),
            );
        }
        list.into_any_element()
    }

    /// The card of a change, or of a deletion and the insertion `with` that replaces it, with
    /// Accept and Reject as the person may, the replies to it, and the reply field while it is
    /// the open card. `index` is the place of the card in the panel.
    fn render_change(
        &self,
        index: usize,
        (change, writer): (&TrackedChange, Writer<'_>),
        (with, replies): (Option<&TrackedChange>, &[&CommentThread]),
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let range = with.map_or(change.range, |with| {
            EditRange::new(change.range.start, with.range.end)
        });
        let shown = whole_change(change, with);
        let scope = change.scope();
        let open = self.review_panel.open == Some(OpenCard::Change(shown, scope));
        let row = Self::change_row(
            (&format!("change-{index}"), index),
            (change, shown, writer),
            allowed,
            colors,
            cx,
        );
        let mut body = card(cx)
            .id(("review-change", index))
            .debug_selector(move || format!("review-change-{index}"))
            .border_color(if open {
                palette.accent.hsla()
            } else {
                palette.line.hsla()
            })
            .child(row)
            .child(
                div()
                    .text_size(px(size::TEXT))
                    .text_color(palette.ink.hsla())
                    .child(change_words(change, with, cx)),
            );
        for reply in replies {
            body = body.child(self.render_comments((reply, open), None, allowed, colors, cx));
        }
        if open && allowed.comments() {
            body = body.child(self.render_reply(index, colors, window, cx));
        }
        body.on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.open_change(((shown, scope), range), window, cx);
        }))
        .into_any_element()
    }

    /// The row of a card of the change `change` of the text `shown`: its author and date, and
    /// Accept and Reject as the person may. `key` names the row and `index` its buttons.
    fn change_row(
        (key, index): (&str, usize),
        (change, shown, writer): (&TrackedChange, EditRange, Writer<'_>),
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let scope = change.scope();
        let on_page = key == ON_PAGE;
        let date = shown_date(change.date.as_deref());
        let mut row = author_row(writer, key, date, colors, cx);
        let name = |of: &str| {
            if on_page {
                format!("change-card-{of}")
            } else {
                format!("review-{of}-{index}")
            }
        };
        if allowed.accepts() {
            let name = name("accept");
            let button = icon_action(
                SharedString::from(name.clone()),
                Icon::Check,
                t(cx, MessageKey::EditorReviewAccept),
                cx,
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.run_editor(EditorCommand::AcceptChange(shown, scope), window, cx);
            }));
            row = row.child(named(name, button));
        }
        if allowed.withdraws(writer) {
            let name = name("reject");
            let button = icon_action(
                SharedString::from(name.clone()),
                Icon::Close,
                t(cx, MessageKey::EditorReviewReject),
                cx,
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.run_editor(EditorCommand::RejectChange(shown, scope), window, cx);
            }));
            row = row.child(named(name, button));
        }
        row
    }

    /// The card on the page of the change that a click chose, the change `change` of the review
    /// items (**Change card**).
    pub(super) fn render_change_card(
        &self,
        change: usize,
        state: &ChromeState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let review = &state.review;
        // The card of the panel that shows the change, which an insertion shares with the
        // deletion whose text it replaces.
        let (first, with) = review.entries.iter().find_map(|entry| match entry {
            ReviewEntry::Change {
                change: first,
                with,
                ..
            } if *first == change || *with == Some(change) => Some((*first, *with)),
            _ => None,
        })?;
        let found = review.changes.get(first)?;
        let writer = Writer::of_change(review, first)?;
        let with = with.and_then(|with| review.changes.get(with));
        let palette = ChromeTheme::palette(cx);
        let colors = Colors::of(state, window);
        let row = Self::change_row(
            (ON_PAGE, first),
            (found, whole_change(found, with), writer),
            Allowed::of(state),
            &colors,
            cx,
        );
        let words = div()
            .text_size(px(size::TEXT))
            .text_color(palette.ink.hsla())
            .child(change_words(found, with, cx));
        let body = card(cx)
            .id("change-card")
            .debug_selector(|| "change-card".to_owned())
            .border_color(palette.line.hsla())
            .child(row)
            .child(words);
        Some(body.into_any_element())
    }

    /// The start of the group `group` of `count` threads: a line with their number, which opens
    /// and closes the group. Returns whether the group shows its cards: `alone`, with no open item
    /// beside it or under a tab that asks for its threads, it is what the person opened the panel
    /// for, and it is always open.
    fn render_thread_group(
        &self,
        group: Group,
        count: usize,
        alone: bool,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, bool) {
        let palette = ChromeTheme::palette(cx);
        let (name, message, opened) = match group {
            Group::Deleted => (
                "review-deleted",
                MessageKey::EditorReviewDeletedText,
                self.review_panel.deleted_open,
            ),
            Group::Resolved => (
                "review-resolved",
                MessageKey::EditorReviewResolved,
                self.review_panel.resolved_open,
            ),
        };
        let words = t_fmt(cx, message, &[("count", Arg::Uint(count))]);
        let line = if alone {
            div()
                .pl(px(12.0))
                .text_size(px(size::LABEL_TEXT))
                .text_color(palette.muted.hsla())
                .child(words)
                .into_any_element()
        } else {
            Button::new(name)
                .ghost()
                .small()
                .label(words)
                .on_click(cx.listener(move |shell, _: &ClickEvent, _, cx| {
                    let panel = &mut shell.review_panel;
                    let open = match group {
                        Group::Deleted => &mut panel.deleted_open,
                        Group::Resolved => &mut panel.resolved_open,
                    };
                    *open = !*open;
                    cx.notify();
                }))
                .into_any_element()
        };
        let start = div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(named(name.to_owned(), line));
        (start, alone || opened)
    }

    /// The group of the open threads whose text was deleted, each with its place among the panel's
    /// cards and its index. The thread of the open card keeps its card, so that a reply that the
    /// person writes stays before them.
    fn render_deleted(
        &self,
        (deleted, alone): (&[(usize, usize)], bool),
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let review = &colors.state.review;
        let (mut group, open) = self.render_thread_group(Group::Deleted, deleted.len(), alone, cx);
        for (index, thread) in deleted {
            let Some(found) = review.threads.get(*thread) else {
                continue;
            };
            let kept = matches!(&self.review_panel.open,
                Some(OpenCard::Thread(id)) if *id == found.comment.id);
            if open || kept {
                group = group.child(self.render_thread(*index, found, allowed, colors, window, cx));
            }
        }
        group.into_any_element()
    }

    /// The group of resolved threads, whose cards have Reopen. A click on one selects its text.
    fn render_resolved(
        &self,
        (resolved, alone): (&[usize], bool),
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let review = &colors.state.review;
        let (mut group, open) =
            self.render_thread_group(Group::Resolved, resolved.len(), alone, cx);
        if !open {
            return group.into_any_element();
        }
        for thread in resolved {
            let Some(found) = review.threads.get(*thread) else {
                continue;
            };
            let index = *thread;
            let reopen = allowed.comments().then(|| {
                let id = found.comment.id.clone();
                let button = Button::new(("review-reopen", index))
                    .ghost()
                    .small()
                    .label(t(cx, MessageKey::EditorReviewReopen))
                    .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                        let command = EditorCommand::ResolveComment {
                            comment: id.clone(),
                            resolved: false,
                        };
                        shell.run_editor(command, window, cx);
                    }));
                named(format!("review-reopen-{index}"), button)
            });
            let id = found.comment.id.clone();
            let range = found.range;
            let chosen =
                matches!(&self.review_panel.open, Some(OpenCard::Thread(open)) if *open == id);
            group = group.child(
                card(cx)
                    .id(("review-resolved-thread", index))
                    .debug_selector(move || format!("review-resolved-{index}"))
                    .border_color(if chosen {
                        palette.accent.hsla()
                    } else {
                        palette.line.hsla()
                    })
                    .opacity(0.8)
                    .child(self.render_comments((found, chosen), reopen, allowed, colors, cx))
                    .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                        shell.open_thread(id.clone(), range, window, cx);
                    })),
            );
        }
        group.into_any_element()
    }
}

/// What the cards show of their authors: the color of their changes on the pages, else the room's
/// color of the person by name, where the name comes from, and the theme, for the avatars' tints.
struct Colors<'a> {
    state: &'a ChromeState,
    dark: bool,
}

impl<'a> Colors<'a> {
    fn of(state: &'a ChromeState, window: &Window) -> Self {
        Colors {
            state,
            dark: theme::is_dark(state.view.theme, window.appearance()),
        }
    }

    /// The session of the room of the account of `writer`; none for an agent, which shares the
    /// account of its person.
    fn in_room(&self, writer: Writer<'_>) -> Option<&'a Avatar> {
        let account = writer.account().filter(|_| !writer.is_agent())?;
        self.state
            .collaborators
            .iter()
            .find(|avatar| avatar.actor_id == account && avatar.kind == ActorKind::Person)
    }

    /// The name of the account `account`: that of the person, or as the app or the room names
    /// it; none while neither does.
    fn account_name(&self, account: &str) -> Option<&'a str> {
        let review = &self.state.review;
        let roster = self.state.roster.person(account);
        if let Some(person) = roster.filter(|person| !person.display_name.is_empty()) {
            return Some(&person.display_name);
        }
        if review.signed.own.as_ref().and_then(account_of) == Some(account) {
            return review.author.as_deref();
        }
        self.state
            .collaborators
            .iter()
            .find(|avatar| avatar.actor_id == account && avatar.kind == ActorKind::Person)
            .map(|avatar| avatar.display_name.as_str())
    }

    /// The fill of `writer`'s avatar and the color of its initial.
    fn avatar(&self, writer: Writer<'_>) -> (u32, u32) {
        let color = self
            .state
            .review
            .color(writer.name)
            .or_else(|| self.in_room(writer).map(|avatar| avatar.color_rgb))
            .unwrap_or(NEUTRAL);
        avatar_colors(color, self.dark)
    }

    /// Where the name of `writer` comes from. In a live room only the account that the room
    /// checked verifies it, whatever name the document holds.
    fn origin(&self, writer: Writer<'_>) -> Origin {
        let review = &self.state.review;
        let in_file = review.file_authors.contains(writer.name);
        if review.signed.own.is_some() {
            return match writer.account() {
                Some(_) if writer.is_agent() => Origin::Agent,
                Some(account) if self.account_name(account).is_some() => Origin::Verified,
                Some(_) => Origin::Unknown,
                // A guest may have the name of an author of the file.
                None if in_file && !Allowed::of(self.state).own(writer) => Origin::Imported,
                None => Origin::Unknown,
            };
        }
        let me = review.author.as_deref() == Some(writer.name);
        match (me && self.state.author_signed_in, in_file) {
            (true, false) => Origin::Verified,
            (false, true) if !me => Origin::Imported,
            _ => Origin::Unknown,
        }
    }

    /// The photo of `writer`: that of their account, or of the account that the page matched with
    /// an author of the file. An agent shares the account of its person, whose photo would hide
    /// that an agent wrote it.
    fn photo(&self, writer: Writer<'_>) -> Option<&'a Arc<RenderImage>> {
        let account = match self.origin(writer) {
            Origin::Agent => None,
            Origin::Imported => Some(self.linked(writer)?.user_id.as_str()),
            Origin::Verified | Origin::Unknown => writer.account(),
        };
        self.state.photos.get(account?)
    }

    /// The account that the page matched with `writer`, an imported author, by the author's name
    /// or the ID of the account that Word recorded for the author. The match is the page's best
    /// guess, so that the writer stays imported.
    fn linked(&self, writer: Writer<'_>) -> Option<&'a Collaborator> {
        if self.origin(writer) != Origin::Imported {
            return None;
        }
        let hints = self.state.review.author_hints(writer.name);
        self.state.roster.imported(&hints)
    }

    /// The name that a card shows for `writer`: the account's name now, the name of the account
    /// that the page matched with an imported author, and for an agent, a guest and an account
    /// that the editor cannot name the name in the document.
    fn shown_name<'b>(&self, writer: Writer<'b>) -> &'b str
    where
        'a: 'b,
    {
        writer
            .account()
            .filter(|_| !writer.is_agent())
            .and_then(|account| self.account_name(account))
            .or_else(|| {
                let linked = self.linked(writer)?;
                Some(linked.display_name.as_str()).filter(|name| !name.is_empty())
            })
            .unwrap_or(writer.name)
    }

    /// The email address that the name of `writer` shows on hover: that of the writer's account
    /// or of the account that the app linked to an imported author, when the app gave one.
    fn email(&self, writer: Writer<'_>) -> Option<&'a str> {
        let person = match writer.account() {
            Some(_) if writer.is_agent() => None,
            Some(account) => self.state.roster.person(account),
            None => self.linked(writer),
        };
        person?.email.as_deref()
    }
}

/// An empty card: a raised surface with round corners, a line around it and a shadow.
fn card(cx: &App) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .w(px(CARD_WIDTH))
        .p(px(12.0))
        .rounded(px(CARD_RADIUS))
        .border_1()
        .bg(palette.panel.hsla())
        .shadow(crate::theme::surface_shadow())
}

/// The row of an author: their avatar, which is the photo of their account once it is loaded and
/// else the initial of their name on their color, their name and the date of what they wrote, and room on
/// the right for the card's buttons. The name of an account with an email address that the reader
/// may see shows it on hover; `key` names the row among the panel's.
fn author_row(
    writer: Writer<'_>,
    key: &str,
    date: Option<SharedString>,
    colors: &Colors<'_>,
    cx: &App,
) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    let author = colors.shown_name(writer);
    let origin = colors.origin(writer);
    let corner = if origin == Origin::Agent {
        AGENT_CORNER
    } else {
        AVATAR / 2.0
    };
    let email = colors.email(writer).map(SharedString::from);
    let via = (writer.account().filter(|_| writer.is_agent()))
        .and_then(|account| colors.account_name(account))
        .map(|person| {
            t_fmt(
                cx,
                MessageKey::EditorReviewVia,
                &[("name", Arg::Str(person))],
            )
        });
    let imported =
        (origin == Origin::Imported).then(|| t(cx, MessageKey::EditorReviewImportedFromWord));
    let details = [via, imported, date].into_iter().flatten();
    let photo = colors.photo(writer);
    let face = face(photo, author, colors.avatar(writer), (AVATAR, corner)).when(
        photo.is_some(),
        |face| {
            let name = format!("review-photo-{key}");
            face.debug_selector(move || name)
        },
    );
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            // The mark goes below a name that leaves it no room, so that it never cuts the name.
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(4.0))
                .child(
                    div()
                        .id(SharedString::from(format!("review-author-{key}")))
                        .min_w_0()
                        .text_size(px(size::TEXT))
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(author.to_owned()))
                        .when_some(email, |name, email| {
                            name.tooltip(move |window, cx| {
                                Tooltip::new(email.clone()).build(window, cx)
                            })
                        }),
                )
                .children((origin == Origin::Verified).then(|| verified_mark(key, cx))),
        )
        .children(details.map(|detail| {
            div()
                .text_size(px(size::CAPTION_TEXT))
                .text_color(palette.muted.hsla())
                .child(detail)
        }));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(GAP))
        .child(face)
        .child(words)
}

/// The avatar of the person `name` of the side and the corner `(side, corner)`: their photo, or
/// else the initial of their name in `ink` on `fill`.
fn face(
    photo: Option<&Arc<RenderImage>>,
    name: &str,
    (fill, ink): (u32, u32),
    (side, corner): (f32, f32),
) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(px(corner))
        .bg(rgb(fill))
        .text_color(Hsla::from(rgb(ink)))
        .text_size(px(side * 0.45))
        .font_weight(FontWeight::MEDIUM)
        .map(|face| match photo {
            Some(photo) => face.child(
                img(photo.clone())
                    .size(px(side))
                    .rounded(px(corner))
                    .object_fit(ObjectFit::Cover),
            ),
            None => face.child(initial(name)),
        })
}

/// What the panel says without a card: that the document has none, or that the tab and the author
/// chose none.
fn empty_note(bare: bool, cx: &App) -> AnyElement {
    let message = if bare {
        MessageKey::ViewerReviewEmpty
    } else {
        MessageKey::ViewerReviewEmptyFiltered
    };
    div()
        .debug_selector(|| "review-empty".to_owned())
        .p(px(12.0))
        .text_size(px(size::TEXT))
        .text_color(ChromeTheme::palette(cx).muted.hsla())
        .child(t(cx, message))
        .into_any_element()
}

/// The mark beside a verified name: a small check and the word.
fn verified_mark(key: &str, cx: &App) -> gpui::Div {
    let color = ChromeTheme::palette(cx).muted.hsla();
    let name = format!("review-verified-{key}");
    div()
        .debug_selector(move || name)
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(2.0))
        .text_size(px(size::CAPTION_TEXT))
        .text_color(color)
        .child(Icon::Check.element(size::ARROW_ICON, color))
        .child(t(cx, MessageKey::EditorReviewVerified))
}

/// The button of a list of the panel's head: the chosen item and a chevron.
fn list_label(id: &'static str, label: SharedString, cx: &App) -> Button {
    let palette = ChromeTheme::palette(cx);
    Button::new(id).ghost().small().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .gap(px(4.0))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .child(Icon::ChevronDown.element(size::ARROW_ICON, palette.muted.hsla())),
    )
}

/// A field of the panel, with round ends as Google Docs draws its comment field.
fn field(state: &Entity<TextareaState>, cx: &App) -> AnyElement {
    let palette = ChromeTheme::palette(cx);
    div()
        .rounded(px(size::RADIUS_CONTROL))
        .border_1()
        .border_color(palette.muted.hsla())
        .px(px(12.0))
        .py(px(6.0))
        .child(
            Textarea::new(state)
                .appearance(false)
                .bordered(false)
                .small()
                .w_full(),
        )
        .into_any_element()
}

/// `control` in a box that the tests find by `name`.
fn named(name: String, control: impl IntoElement) -> gpui::Div {
    div()
        .flex_none()
        .debug_selector(move || name)
        .child(control)
}

/// A small round button of a card with an icon and a tooltip.
fn icon_action(id: impl Into<ElementId>, icon: Icon, tooltip: SharedString, cx: &App) -> Button {
    let palette = ChromeTheme::palette(cx);
    Button::new(id)
        .ghost()
        .p_0()
        .h(px(28.0))
        .w(px(28.0))
        .tooltip(tooltip)
        .child(icon.element(size::SMALL_ICON, palette.ink.hsla()))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use f_office_docs_collab::Attribution;

    use super::{
        Allowed, Colors, NEUTRAL, Origin, ReviewEntry, Writer, avatar_colors, shown_date,
        shown_text,
    };
    use crate::chrome::{ChromeState, ReviewItems, test_chrome_state};
    use crate::contract::{
        Affinity, Alignment, EditPosition, EditRange, EditingMode, EditorCommand, EditorSession,
        Selection, TrackedChangeKind,
    };
    use crate::presence::{ActorKind, Avatar, Role};
    use crate::roster::{Collaborator, Roster};

    /// A person of the room with the account `name`, whom the room shows in the color
    /// `color_rgb`.
    fn in_room(name: &str, color_rgb: u32) -> Avatar {
        Avatar {
            actor_id: name.to_owned(),
            display_name: name.to_owned(),
            email: None,
            color_rgb,
            role: Role::Editor,
            kind: ActorKind::Person,
            on_behalf_of: None,
            idle: false,
            editing: true,
            opacity: 1.0,
        }
    }

    /// The account `user_id` of the name `name`.
    fn account(user_id: &str, name: &str) -> Collaborator {
        Collaborator {
            user_id: user_id.to_owned(),
            display_name: name.to_owned(),
            avatar_url: None,
            email: None,
            is_agent: false,
            imported_authors: Vec::new(),
        }
    }

    fn colors(state: &ChromeState) -> Colors<'_> {
        Colors { state, dark: false }
    }

    #[test]
    fn a_card_takes_the_color_of_the_pages_before_the_color_of_the_room() {
        let mut state = test_chrome_state("Plan", None);
        state.collaborators = vec![in_room("ada", 0x0088_1798), in_room("bo", 0x0000_5e50)];
        Rc::make_mut(&mut state.review).colors = vec![("Ada".to_owned(), 0x0000_78d4)];
        let colors = colors(&state);
        let of = |color| avatar_colors(color, false);
        let (ada, bo) = (Attribution::user("ada"), Attribution::user("bo"));
        let shown = |name, signed| colors.avatar(Writer { name, signed });
        assert_eq!(shown("Ada", Some(&ada)), of(0x0000_78d4));
        assert_eq!(shown("Bo", Some(&bo)), of(0x0000_5e50));
        assert_eq!(shown("Bo", None), of(NEUTRAL));
    }

    #[test]
    fn only_the_account_of_the_room_verifies_a_name() {
        let mut state = test_chrome_state("Plan", None);
        state.collaborators = vec![in_room("bo", 2)];
        state.roster = Rc::new(Roster::of(vec![account("ada", "Ada L.")]));
        let review = Rc::make_mut(&mut state.review);
        review.file_authors = ["Ada".to_owned()].into();
        review.author = Some("Me".to_owned());
        review.signed.own = Some(Attribution::user("me"));
        let colors = colors(&state);
        let of = |name, signed: &Attribution| {
            let writer = Writer {
                name,
                signed: Some(signed),
            };
            (colors.origin(writer), colors.shown_name(writer).to_owned())
        };
        let guest = Attribution::unverified();
        let mut claimed = Attribution::user("ada");
        claimed.verified = false;
        assert_eq!(
            of("Ada", &Attribution::user("ada")),
            (Origin::Verified, "Ada L.".to_owned())
        );
        assert_eq!(
            of("x", &Attribution::user("bo")),
            (Origin::Verified, "bo".to_owned())
        );
        assert_eq!(
            of("Me", &Attribution::user("me")),
            (Origin::Verified, "Me".to_owned())
        );
        assert_eq!(
            of("Cy", &Attribution::user("cy")),
            (Origin::Unknown, "Cy".to_owned())
        );
        assert_eq!(
            of("Claude", &Attribution::agent("ada", "c")),
            (Origin::Agent, "Claude".to_owned())
        );
        assert_eq!(of("Ada", &guest), (Origin::Imported, "Ada".to_owned()));
        assert_eq!(of("Ada", &claimed), (Origin::Imported, "Ada".to_owned()));
        assert_eq!(of("Me", &guest), (Origin::Unknown, "Me".to_owned()));
        assert_eq!(of("Bo", &guest), (Origin::Unknown, "Bo".to_owned()));
    }

    #[test]
    fn an_imported_author_that_the_app_links_shows_the_accounts_name_and_stays_imported() {
        let mut state = test_chrome_state("Plan", None);
        let mut grace = account("grace", "Grace B. Hopper");
        grace.email = Some("grace@example.com".to_owned());
        grace.imported_authors = vec!["S::grace@example.com::7c".to_owned()];
        let mut ada = account("ada", "Ada L.");
        ada.imported_authors = vec!["Ada".to_owned()];
        state.roster = Rc::new(Roster::of(vec![grace, ada]));
        let review = Rc::make_mut(&mut state.review);
        review.file_authors = ["Grace", "Ada", "Cy"].map(str::to_owned).into();
        review.word_accounts = [("Grace".to_owned(), "S::grace@example.com::7c".to_owned())].into();
        review.author = Some("Me".to_owned());
        review.signed.own = Some(Attribution::user("me"));
        let colors = colors(&state);
        let guest = Attribution::unverified();
        let of = |name| {
            let writer = Writer {
                name,
                signed: Some(&guest),
            };
            let shown = colors.shown_name(writer).to_owned();
            (colors.origin(writer), shown, colors.email(writer))
        };
        let email = Some("grace@example.com");
        assert_eq!(
            of("Grace"),
            (Origin::Imported, "Grace B. Hopper".to_owned(), email)
        );
        assert_eq!(of("Ada"), (Origin::Imported, "Ada L.".to_owned(), None));
        assert_eq!(of("Cy"), (Origin::Imported, "Cy".to_owned(), None));
        // A guest whose name no author of the file had links to no account.
        assert_eq!(of("Bo"), (Origin::Unknown, "Bo".to_owned(), None));
    }

    #[test]
    fn a_person_withdraws_what_their_account_wrote_and_not_what_carries_their_name() {
        let (me, other) = (Attribution::user("me"), Attribution::user("other"));
        let allowed = Allowed {
            changes: true,
            edits: false,
            me: Some("Ada"),
            own: Some(&me),
        };
        let writer = |name, signed| Writer { name, signed };
        assert!(allowed.withdraws(writer("Ada", Some(&me))));
        assert!(!allowed.withdraws(writer("Ada", Some(&other))));
        assert!(!allowed.withdraws(writer("Ada", None)));
        let nobody = Attribution::unverified();
        let guest = Allowed {
            own: Some(&nobody),
            ..allowed
        };
        assert!(guest.withdraws(writer("Ada", Some(&nobody))));
        assert!(!guest.withdraws(writer("Ada", Some(&me))));
        let alone = Allowed {
            own: None,
            ..allowed
        };
        assert!(alone.withdraws(writer("Ada", None)));
        assert!(!alone.withdraws(writer("Bo", None)));
    }

    /// A session of one paragraph with `text`, whose writer is named, and whose text shows the
    /// tracked changes as the editor's pages do ([`crate::doc::editing_options`]).
    fn session(text: &str) -> EditorSession {
        let bytes = f_office::blank_document(&f_office::BlankDocument::default())
            .expect("a blank document");
        let mut options = f_office::Options::default();
        options.markup_mode = crate::doc::editing_options().markup_mode;
        let source = f_office::PreparedDocument::open(&bytes, &options)
            .and_then(|prepared| prepared.source_document())
            .expect("the document reads");
        let mut session = EditorSession::new(source, bytes).expect("the document edits");
        session
            .dispatch(EditorCommand::InsertText(text.to_owned()))
            .expect("the text goes in");
        session.set_revision_author(Some("Ada".to_owned()));
        session
    }

    /// Selects the bytes from `start` to `end` of the one paragraph.
    fn select(session: &mut EditorSession, start: usize, end: usize) {
        let first = session.source().paragraphs()[0];
        let selection = Selection::new(
            EditPosition::new(first, start, Affinity::After),
            EditPosition::new(first, end, Affinity::After),
        );
        session
            .dispatch(EditorCommand::SetSelection(selection))
            .expect("the selection moves");
    }

    fn run(session: &mut EditorSession, command: EditorCommand) {
        session.dispatch(command).expect("the command runs");
    }

    #[test]
    fn the_cards_follow_the_text_and_a_deletion_before_its_insertion_makes_one_card() {
        let mut session = session("one two three");
        run(
            &mut session,
            EditorCommand::SetEditingMode(EditingMode::Suggesting),
        );
        select(&mut session, 13, 13);
        run(&mut session, EditorCommand::InsertText(" four".to_owned()));
        select(&mut session, 4, 7);
        run(&mut session, EditorCommand::InsertText("2".to_owned()));
        select(&mut session, 0, 3);
        run(
            &mut session,
            EditorCommand::AddComment {
                text: "first".to_owned(),
                date: None,
            },
        );
        let items = ReviewItems::of(&session);
        let kinds: Vec<(TrackedChangeKind, &str)> = items
            .changes
            .iter()
            .map(|change| (change.kind, change.text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (TrackedChangeKind::Deletion, "two"),
                (TrackedChangeKind::Insertion, "2"),
                (TrackedChangeKind::Insertion, " four"),
            ]
        );
        assert_eq!(items.author.as_deref(), Some("Ada"));
        assert_eq!(
            items.entries,
            [
                ReviewEntry::Thread(0),
                ReviewEntry::Change {
                    change: 0,
                    with: Some(1),
                    replies: Vec::new(),
                },
                ReviewEntry::Change {
                    change: 2,
                    with: None,
                    replies: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn a_change_of_the_paragraph_parts_no_replacement_and_takes_no_reply_to_its_text() {
        let mut session = session("one two");
        run(
            &mut session,
            EditorCommand::SetEditingMode(EditingMode::Suggesting),
        );
        select(&mut session, 0, 3);
        run(&mut session, EditorCommand::InsertText("1".to_owned()));
        run(&mut session, EditorCommand::Align(Alignment::Center));
        let items = ReviewItems::of(&session);
        let replacing = EditRange::new(items.changes[1].shown.start, items.changes[2].shown.end);
        run(
            &mut session,
            EditorCommand::ReplyToChange {
                change: replacing,
                text: "Why?".to_owned(),
                date: None,
            },
        );
        let items = ReviewItems::of(&session);
        let mut entries = items.entries.clone();
        entries.sort_by_key(|entry| match entry {
            ReviewEntry::Change { change, .. } => *change,
            ReviewEntry::Thread(_) => usize::MAX,
        });
        assert_eq!(
            entries,
            [
                ReviewEntry::Change {
                    change: 0,
                    with: None,
                    replies: Vec::new(),
                },
                ReviewEntry::Change {
                    change: 1,
                    with: Some(2),
                    replies: vec![0],
                },
            ]
        );
        assert_eq!(
            items.changes[0].kind,
            TrackedChangeKind::ParagraphFormatting
        );
    }

    #[test]
    fn a_deletion_and_an_insertion_of_two_authors_make_two_cards() {
        let mut session = session("one two");
        run(
            &mut session,
            EditorCommand::SetEditingMode(EditingMode::Suggesting),
        );
        select(&mut session, 4, 7);
        run(&mut session, EditorCommand::DeleteBackward);
        session.set_revision_author(Some("Grace".to_owned()));
        run(&mut session, EditorCommand::InsertText("2".to_owned()));
        let items = ReviewItems::of(&session);
        assert_eq!(items.changes.len(), 2, "{:?}", items.changes);
        assert_eq!(
            items.entries,
            [
                ReviewEntry::Change {
                    change: 0,
                    with: None,
                    replies: Vec::new(),
                },
                ReviewEntry::Change {
                    change: 1,
                    with: None,
                    replies: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn a_card_shows_a_paragraph_mark_and_ends_a_long_text_in_an_ellipsis() {
        assert_eq!(shown_text("one\ntwo\tthree", "Image"), "one\u{b6}two three");
        let long = "a".repeat(61);
        assert_eq!(
            shown_text(&long, "Image"),
            format!("{}\u{2026}", "a".repeat(60))
        );
        assert_eq!(shown_text(&"a".repeat(60), "Image"), "a".repeat(60));
        assert_eq!(shown_text("\u{fffc}", "Image"), "[Image]");
    }

    #[test]
    fn a_date_shows_its_day_and_its_minute() {
        assert_eq!(
            shown_date(Some("2026-12-25T10:11:12Z")).as_deref(),
            Some("2026-12-25 10:11")
        );
        assert_eq!(
            shown_date(Some("2026-12-25")).as_deref(),
            Some("2026-12-25")
        );
        assert_eq!(shown_date(Some("late")), None);
        assert_eq!(shown_date(None), None);
    }
}
