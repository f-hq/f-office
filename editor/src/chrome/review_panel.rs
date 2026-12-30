//! The review panel: a column at the right of the pages with a card for each comment thread and
//! each tracked change of the document, in reading order, as Google Docs shows its cards beside
//! its pages, and the card of a new comment that `Ctrl+Alt+M` opens.
//!
//! A click on a card selects the text that it marks. A comment card holds the thread's comments
//! and, while it is the open card, a field for a reply; `Ctrl+Enter` posts the text of a field and
//! Escape leaves it. A suggestion card names its change and offers Accept and Reject; a deletion
//! of one author next to their insertion makes one card, Replace. A comment on a change is a reply
//! to it and shows on its card, whose field for a reply shows while it is the open card. Resolved
//! threads wait in a group at the end, which a click opens.
//!
//! The head holds the display of the changes on the pages (All Markup, Simple Markup and No
//! Markup, as in Word), the author whose cards show, and Accept all and Reject all, which take the
//! changes of that author, or those of everyone.
//!
//! The panel shows while the document has an open thread or a tracked change, and closes with the
//! last one. The toolbar's button, View and Ctrl+Alt+Shift+A open and close it at any time
//! ([`ReviewPanelMode`](crate::contract::ReviewPanelMode)); opened with nothing open, it shows the resolved threads. Each card offers what the person's access and the editing mode
//! allow: Viewing changes nothing, a commenter suggests, comments and rejects their own changes,
//! and an editor reviews every change. Each author's avatar takes the color of their changes on
//! the pages, which is Word's, also when the room shows the person in another color. A card says **Verified** for the signed-in person and the people of the room, and
//! **Imported from Word** for a name that only the opened file gives ([`Origin`]).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, Focusable as _,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseDownEvent, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, InputEvent, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
};

use super::avatar_stack::{AGENT_CORNER, avatar_colors, initial};
use super::command_table::{MARKUP_DISPLAYS, RunCommand, markup_label_for};
use super::icons::Icon;
use super::{ChromeState, Command, EditorShell, ReviewItems};
use crate::contract::{
    CommentThread, EditPosition, EditRange, EditingAccess, EditingMode, EditorCommand, Selection,
    ThreadComment, TrackedChange, TrackedChangeKind, UiDialog,
};
use crate::dates::utc_now_text;
use crate::i18n::{Arg, MessageKey, t, t_fmt};
use crate::presence::{ActorKind, Avatar, Role};
use crate::theme::{self, ChromeTheme};

/// The width of a card, as Google Docs draws its comment cards.
pub const CARD_WIDTH: f32 = 282.0;

/// The space around the cards and between two of them.
const GAP: f32 = 8.0;

/// The round corners of a card.
const CARD_RADIUS: f32 = 12.0;

/// The side of an author's avatar on a card.
const AVATAR: f32 = 28.0;

/// The narrowest window that shows the panel: a narrower window leaves the pages its width.
pub const NARROWEST_WINDOW: f32 = 720.0;

/// The most characters of a change's text that its card shows.
const SHOWN_CHARACTERS: usize = 60;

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
/// comes last.
pub fn review_entries(
    threads: &[CommentThread],
    changes: &[TrackedChange],
    order: impl Fn(EditPosition, EditPosition) -> Ordering,
) -> Vec<ReviewEntry> {
    let mut placed: Vec<(Option<EditPosition>, ReviewEntry)> = Vec::new();
    let mut index = 0;
    // The threads that show on a change's card.
    let mut answered = BTreeSet::new();
    while let Some(change) = changes.get(index) {
        let with = changes
            .get(index + 1)
            .filter(|next| replaces(change, next))
            .map(|_| index + 1);
        let text = whole_change(change, with.and_then(|with| changes.get(with)));
        let mut replies = Vec::new();
        for (at, thread) in threads.iter().enumerate() {
            let replies_here = !thread.resolved && thread.shown.is_some_and(|on| answers(on, text));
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
        index += if with.is_some() { 2 } else { 1 };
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
    let place = |at: EditPosition| (at.paragraph, at.offset);
    let starts = place(on.start) == place(change.start) && place(on.end) != place(on.start);
    let ends = if on.end.paragraph == change.end.paragraph {
        on.end.offset <= change.end.offset
    } else {
        // The change goes on past the paragraph in which the comment ends.
        on.end.paragraph == change.start.paragraph
    };
    starts && ends
}

/// Whether `insertion` replaces the text of `deletion`: one author's insertion that starts where
/// their deletion ends.
fn replaces(deletion: &TrackedChange, insertion: &TrackedChange) -> bool {
    let (end, start) = (deletion.shown.end, insertion.shown.start);
    deletion.kind == TrackedChangeKind::Deletion
        && insertion.kind == TrackedChangeKind::Insertion
        && deletion.author == insertion.author
        && end.paragraph == start.paragraph
        && end.offset == start.offset
}

/// The text of a change as its card shows it: a paragraph mark as `¶`, and at most
/// [`SHOWN_CHARACTERS`] characters, with an ellipsis after a longer text.
fn shown_text(text: &str) -> String {
    let mut shown: String = text
        .chars()
        .take(SHOWN_CHARACTERS)
        .map(|ch| match ch {
            '\n' | '\r' => '¶',
            '\t' => ' ',
            ch => ch,
        })
        .collect();
    if text.chars().nth(SHOWN_CHARACTERS).is_some() {
        shown.push('…');
    }
    shown
}

/// The words of a card for the change `change`, replaced by `with` when one is given.
fn change_words(change: &TrackedChange, with: Option<&TrackedChange>, cx: &App) -> SharedString {
    let text = shown_text(&change.text);
    let one = |key: MessageKey| t_fmt(cx, key, &[("text", Arg::Str(&text))]);
    match (change.kind, with) {
        (TrackedChangeKind::Deletion, Some(with)) => {
            let new = shown_text(&with.text);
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
        _ => t(cx, MessageKey::EditorReviewFormat),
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
}

impl<'a> Allowed<'a> {
    fn of(state: &'a ChromeState) -> Self {
        Allowed {
            changes: state.view.editing_mode != EditingMode::Viewing,
            edits: state.access == EditingAccess::Edit,
            me: state.review.author.as_deref(),
        }
    }

    /// Whether the person wrote what `author` wrote.
    fn own(self, author: &str) -> bool {
        self.me == Some(author)
    }

    fn comments(self) -> bool {
        self.changes
    }

    fn accepts(self) -> bool {
        self.changes && self.edits
    }

    fn rejects(self, author: &str) -> bool {
        self.changes && (self.edits || self.own(author))
    }

    fn deletes(self, comment: &ThreadComment) -> bool {
        self.changes && (self.edits || self.own(&comment.author))
    }
}

/// Where the name on a card comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// The signed-in person or a person of the room wrote it in this session.
    Verified,
    /// Only the opened file gives the name.
    Imported,
    /// Neither is certain, such as a file that already held the name of a person of the room.
    Unknown,
}

/// A card that is open, which shows the field for a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
enum OpenCard {
    /// The thread of the comment with this ID.
    Thread(String),
    /// The change of this text, in the text that shows every change.
    Change(EditRange),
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
    /// Whether the group of resolved threads is open.
    resolved_open: bool,
    _events: [Subscription; 2],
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
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        ReviewPanelState {
            draft,
            reply,
            open: None,
            author: None,
            resolved_open: false,
            _events: [draft_events, reply_events],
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
        self.resolved_open = false;
    }

    /// The author whose cards show among `review`'s: none once no card is theirs.
    fn shown_author(&self, review: &ReviewItems) -> Option<&str> {
        self.author
            .as_deref()
            .filter(|author| review.authors.iter().any(|known| known == author))
    }

    /// Whether one of the panel's fields has the focus.
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.draft.focus_handle(cx).contains_focused(window, cx)
            || self.reply.focus_handle(cx).contains_focused(window, cx)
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
        let posted = self.run_editor(EditorCommand::AddComment { text, date }, window, cx);
        if posted.is_some() {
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
        let comment = match &open {
            OpenCard::Thread(comment) => Some(comment.clone()),
            OpenCard::Change(change) => self.state(cx).review.reply_on(*change),
        };
        let reply = match (comment, open) {
            (Some(comment), _) | (None, OpenCard::Thread(comment)) => {
                EditorCommand::ReplyToComment {
                    comment,
                    text,
                    date,
                }
            }
            (None, OpenCard::Change(change)) => EditorCommand::ReplyToChange { change, text, date },
        };
        if self.run_editor(reply, window, cx).is_some() {
            self.review_panel
                .reply
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
    }

    /// Leaves the reply field: the open card closes and the focus goes back to the document.
    fn leave_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review_panel
            .reply
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.review_panel.open = None;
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
        self.open_card(OpenCard::Thread(comment), window, cx);
        self.review_panel.reply.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Makes `card` the open card, with an empty reply field when another one was open.
    fn open_card(&mut self, card: OpenCard, window: &mut Window, cx: &mut Context<Self>) {
        if self.review_panel.open.as_ref() != Some(&card) {
            self.review_panel
                .reply
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.review_panel.open = Some(card);
        }
    }

    /// Opens the card of the change of the text `shown` and selects its text `range`, as a click
    /// on the card does; the focus goes to the document. A click on the open card changes
    /// nothing, so that its field keeps the focus.
    fn open_change(
        &mut self,
        (shown, range): (EditRange, EditRange),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let card = OpenCard::Change(shown);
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
            panel = panel.child(self.render_draft(allowed, &colors, cx));
        } else {
            panel = panel.child(self.render_panel_head(state, allowed, cx));
        }
        let entries = &review.entries;
        let author = self.review_panel.shown_author(review);
        let mut resolved = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if author.is_some_and(|author| !review.is_by(entry, author)) {
                continue;
            }
            match entry {
                ReviewEntry::Thread(thread) => {
                    let Some(found) = review.threads.get(*thread) else {
                        continue;
                    };
                    if found.resolved {
                        resolved.push(*thread);
                    } else {
                        panel = panel.child(self.render_thread(index, found, allowed, &colors, cx));
                    }
                }
                ReviewEntry::Change {
                    change,
                    with,
                    replies,
                } => {
                    let Some(found) = review.changes.get(*change) else {
                        continue;
                    };
                    let with = with.and_then(|with| review.changes.get(with));
                    let replies: Vec<&CommentThread> = replies
                        .iter()
                        .filter_map(|reply| review.threads.get(*reply))
                        .collect();
                    panel = panel.child(self.render_change(
                        index,
                        (found, with, &replies),
                        allowed,
                        &colors,
                        cx,
                    ));
                }
            }
        }
        if !resolved.is_empty() {
            panel = panel.child(self.render_resolved(&resolved, review, allowed, &colors, cx));
        }
        Some(panel.into_any_element())
    }

    /// The head of the panel: its name and the button that closes it, the lists of the markup
    /// displays and of the authors, and Accept all and Reject all as the person may.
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
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.muted_foreground.hsla())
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
                        move |_, _, cx| {
                            // The shell is gone only with its window.
                            let _ = shell.update(cx, |shell, cx| {
                                shell.show_author(author.clone(), cx);
                            });
                        },
                    ));
                }
                menu
            });
        Some(named("review-author".to_owned(), button).into_any_element())
    }

    /// Shows the cards of `author` alone, or with none those of everyone.
    pub fn show_author(&mut self, author: Option<String>, cx: &mut Context<Self>) {
        self.review_panel.author = author;
        self.review_panel.open = None;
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
        let author = self.review_panel.shown_author(&state.review);
        let has_changes = (state.review.changes.iter())
            .any(|change| author.is_none_or(|author| change.author == author));
        let rejects = author.map_or(allowed.accepts(), |author| allowed.rejects(author));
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let me = allowed.me.unwrap_or_default();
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
        card(cx)
            .id("review-draft")
            .debug_selector(|| "review-draft".to_owned())
            .border_color(palette.ring.hsla())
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
            .child(author_row(me, None, colors, cx))
            .child(field(&self.review_panel.draft, cx))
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
                palette.ring.hsla()
            } else {
                palette.border.hsla()
            });
        body = body.child(self.render_comments(thread, resolve, allowed, colors, cx));
        if thread.range.is_none() {
            body = body.child(
                div()
                    .text_size(px(12.0))
                    .text_color(palette.muted_foreground.hsla())
                    .child(t(cx, MessageKey::EditorReviewAnchorDeleted)),
            );
        }
        if open && allowed.comments() {
            body = body.child(self.render_reply(index, cx));
        }
        let range = thread.range;
        body.on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.open_thread(id.clone(), range, window, cx);
        }))
        .into_any_element()
    }

    /// The reply field of the open card, the card `index`, and the button that posts its text.
    fn render_reply(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let has_text = !self.review_panel.reply.read(cx).value().trim().is_empty();
        let post = Button::new(("review-reply", index))
            .primary()
            .small()
            .disabled(!has_text)
            .label(t(cx, MessageKey::EditorReviewReply))
            .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.post_reply(window, cx);
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .on_action(cx.listener(|shell, _: &Escape, window, cx| {
                shell.leave_reply(window, cx);
            }))
            .child(
                div()
                    .debug_selector(|| "review-reply-field".to_owned())
                    .child(field(&self.review_panel.reply, cx)),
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
    /// its text and its delete as the person may.
    fn render_comments(
        &self,
        thread: &CommentThread,
        action: Option<gpui::Div>,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let mut list = div().flex().flex_col().gap(px(GAP));
        let mut action = action;
        for comment in std::iter::once(&thread.comment).chain(&thread.replies) {
            let mut row = author_row(
                &comment.author,
                shown_date(comment.date.as_deref()),
                colors,
                cx,
            );
            if let Some(action) = action.take() {
                row = row.child(action);
            }
            if allowed.deletes(comment) {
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
                    .text_size(px(13.0))
                    .text_color(palette.foreground.hsla())
                    .child(SharedString::from(comment.text.clone())),
            );
        }
        list.into_any_element()
    }

    /// The card of a change, or of a deletion and the insertion `with` that replaces it, with
    /// Accept and Reject as the person may, the replies to it, and the reply field while it is
    /// the open card.
    fn render_change(
        &self,
        index: usize,
        (change, with, replies): (&TrackedChange, Option<&TrackedChange>, &[&CommentThread]),
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let range = with.map_or(change.range, |with| {
            EditRange::new(change.range.start, with.range.end)
        });
        let shown = whole_change(change, with);
        let open = self.review_panel.open == Some(OpenCard::Change(shown));
        let mut row = author_row(
            &change.author,
            shown_date(change.date.as_deref()),
            colors,
            cx,
        );
        if allowed.accepts() {
            let button = icon_action(
                ("review-accept", index),
                Icon::Check,
                t(cx, MessageKey::EditorReviewAccept),
                cx,
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.run_editor(EditorCommand::AcceptChange(shown), window, cx);
            }));
            row = row.child(named(format!("review-accept-{index}"), button));
        }
        if allowed.rejects(&change.author) {
            let button = icon_action(
                ("review-reject", index),
                Icon::Close,
                t(cx, MessageKey::EditorReviewReject),
                cx,
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.run_editor(EditorCommand::RejectChange(shown), window, cx);
            }));
            row = row.child(named(format!("review-reject-{index}"), button));
        }
        let mut body = card(cx)
            .id(("review-change", index))
            .debug_selector(move || format!("review-change-{index}"))
            .border_color(if open {
                palette.ring.hsla()
            } else {
                palette.border.hsla()
            })
            .child(row)
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(palette.foreground.hsla())
                    .child(change_words(change, with, cx)),
            );
        for reply in replies {
            body = body.child(self.render_comments(reply, None, allowed, colors, cx));
        }
        if open && allowed.comments() {
            body = body.child(self.render_reply(index, cx));
        }
        body.on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.open_change((shown, range), window, cx);
        }))
        .into_any_element()
    }

    /// The group of resolved threads: a line with their number, which opens the group, and
    /// their cards with Reopen while it is open. With no open item beside it, the group is what
    /// the person opened the panel for, and it is always open.
    fn render_resolved(
        &self,
        resolved: &[usize],
        review: &ReviewItems,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let count = resolved.len();
        let alone = !review.has_open();
        let open = alone || self.review_panel.resolved_open;
        let words = t_fmt(
            cx,
            MessageKey::EditorReviewResolved,
            &[("count", Arg::Uint(count))],
        );
        let line = if alone {
            div()
                .pl(px(12.0))
                .text_size(px(12.0))
                .text_color(palette.muted_foreground.hsla())
                .child(words)
                .into_any_element()
        } else {
            Button::new("review-resolved")
                .ghost()
                .small()
                .label(words)
                .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
                    shell.review_panel.resolved_open = !shell.review_panel.resolved_open;
                    cx.notify();
                }))
                .into_any_element()
        };
        let mut group = div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(named("review-resolved".to_owned(), line));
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
            group = group.child(
                card(cx)
                    .id(("review-resolved-thread", index))
                    .debug_selector(move || format!("review-resolved-{index}"))
                    .border_color(palette.border.hsla())
                    .opacity(0.8)
                    .child(self.render_comments(found, reopen, allowed, colors, cx)),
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

    /// The person or the agent of the room with the name `author`.
    fn in_room(&self, author: &str) -> Option<&'a Avatar> {
        self.state
            .collaborators
            .iter()
            .find(|avatar| avatar.display_name == author)
    }

    /// The fill of `author`'s avatar and the color of its initial.
    fn avatar(&self, author: &str) -> (u32, u32) {
        let color = self
            .state
            .review
            .color(author)
            .or_else(|| self.in_room(author).map(|avatar| avatar.color_rgb))
            .unwrap_or(NEUTRAL);
        avatar_colors(color, self.dark)
    }

    /// Where the name `author` comes from. A visitor who may only view writes nothing, so a card
    /// with their name is not theirs.
    fn origin(&self, author: &str) -> Origin {
        let review = &self.state.review;
        let me = review.author.as_deref() == Some(author);
        let known = (me && self.state.author_signed_in)
            || self
                .in_room(author)
                .is_some_and(|avatar| avatar.role != Role::Viewer);
        match (known, review.file_authors.contains(author)) {
            (true, false) => Origin::Verified,
            (false, true) if !me => Origin::Imported,
            _ => Origin::Unknown,
        }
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
        .bg(palette.popover.hsla())
        .shadow_md()
}

/// The row of an author: their avatar, their name and the date of what they wrote, and room on
/// the right for the card's buttons.
fn author_row(
    author: &str,
    date: Option<SharedString>,
    colors: &Colors<'_>,
    cx: &App,
) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    let (fill, ink) = colors.avatar(author);
    let agent = colors
        .in_room(author)
        .filter(|avatar| avatar.kind == ActorKind::Agent);
    let corner = if agent.is_some() {
        AGENT_CORNER
    } else {
        AVATAR / 2.0
    };
    let origin = colors.origin(author);
    let via = agent
        .and_then(|agent| agent.on_behalf_of.as_deref())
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
    let face = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(AVATAR))
        .rounded(px(corner))
        .bg(rgb(fill))
        .text_color(Hsla::from(rgb(ink)))
        .text_size(px(AVATAR * 0.45))
        .font_weight(FontWeight::MEDIUM)
        .child(initial(author));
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
                        .min_w_0()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(author.to_owned())),
                )
                .children((origin == Origin::Verified).then(|| verified_mark(cx))),
        )
        .children(details.map(|detail| {
            div()
                .text_size(px(11.0))
                .text_color(palette.muted_foreground.hsla())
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

/// The mark beside a verified name: a small check and the word.
fn verified_mark(cx: &App) -> gpui::Div {
    let color = ChromeTheme::palette(cx).muted_foreground.hsla();
    div()
        .debug_selector(|| "review-verified".to_owned())
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(2.0))
        .text_size(px(11.0))
        .text_color(color)
        .child(Icon::Check.element(12.0, color))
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
            .child(Icon::ChevronDown.element(12.0, palette.muted_foreground.hsla())),
    )
}

/// A field of the panel, with round ends as Google Docs draws its comment field.
fn field(state: &Entity<TextareaState>, cx: &App) -> AnyElement {
    let palette = ChromeTheme::palette(cx);
    div()
        .rounded(px(18.0))
        .border_1()
        .border_color(palette.input.hsla())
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
        .child(icon.element(16.0, palette.foreground.hsla()))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::{Colors, NEUTRAL, Origin, ReviewEntry, avatar_colors, shown_date, shown_text};
    use crate::chrome::{ReviewItems, test_chrome_state};
    use crate::contract::{
        Affinity, EditPosition, EditingMode, EditorCommand, EditorSession, Selection,
        TrackedChangeKind,
    };
    use crate::presence::{ActorKind, Avatar, Role};

    /// A person of the room with the name `name`, whom the room shows in the color `color_rgb`.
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

    #[test]
    fn a_card_takes_the_color_of_the_pages_before_the_color_of_the_room() {
        let mut state = test_chrome_state("Plan", None);
        state.collaborators = vec![in_room("Ada", 0x0088_1798), in_room("Bo", 0x0000_5e50)];
        Rc::make_mut(&mut state.review).colors = vec![("Ada".to_owned(), 0x0000_78d4)];
        let colors = Colors {
            state: &state,
            dark: false,
        };
        let of = |color| avatar_colors(color, false);
        assert_eq!(colors.avatar("Ada"), of(0x0000_78d4));
        assert_eq!(colors.avatar("Bo"), of(0x0000_5e50));
        assert_eq!(colors.avatar("Cy"), of(NEUTRAL));
    }

    #[test]
    fn a_name_of_the_room_that_the_opened_file_held_is_not_verified() {
        let mut state = test_chrome_state("Plan", None);
        state.collaborators = vec![in_room("Ada", 1), in_room("Bo", 2)];
        Rc::make_mut(&mut state.review).file_authors = ["Ada", "Cy"].map(str::to_owned).into();
        let colors = Colors {
            state: &state,
            dark: false,
        };
        assert_eq!(colors.origin("Ada"), Origin::Unknown);
        assert_eq!(colors.origin("Bo"), Origin::Verified);
        assert_eq!(colors.origin("Cy"), Origin::Imported);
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
        assert_eq!(shown_text("one\ntwo\tthree"), "one\u{b6}two three");
        let long = "a".repeat(61);
        assert_eq!(shown_text(&long), format!("{}\u{2026}", "a".repeat(60)));
        assert_eq!(shown_text(&"a".repeat(60)), "a".repeat(60));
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
