//! What the review panel does with the marks on the comments ([`crate::comment_marks`]): the tabs
//! that choose which cards show, the emoji on a comment with the picker that adds one, and the
//! list of people that an `@` opens in a field of a comment.
//!
//! The picker takes the focus and gives it back to what had it. The list of people leaves the
//! focus in the field: while it is open, the arrows, Enter, Tab and Escape are its keys. A host
//! that stores no reactions or no mentions gets no control for them.

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Entity, EntityInputHandler as _, FocusHandle, Focusable as _,
    FontWeight, HighlightStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement as _, Pixels, Point, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, StyledText, Window, anchored,
    deferred, div, img, prelude::FluentBuilder as _, px,
};
use gpui_base::actions::{Cancel, Confirm};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Enter, Escape, IndentInline, MoveDown, MoveUp, TextareaState},
    tooltip::Tooltip,
};

use super::{
    Allowed, CARD_WIDTH, Colors, GAP, NEUTRAL, OpenCard, ReviewPanelState, face, icon_action,
    named, shows,
};
use crate::chrome::avatar_stack::avatar_colors;
use crate::chrome::icons::Icon;
use crate::chrome::table_picker::{GridDown, GridLeft, GridRight, GridUp};
use crate::chrome::{ChromeState, EditorShell, ReviewItems, ShownMarks};
use crate::comment_marks::{
    CommentMarks, EmojiPictures, MarkAction, MentionQuery, REACTION_EMOJI, Reaction, mentioned,
    names_in,
};
use crate::contract::{CommentThread, ThreadComment};
use crate::i18n::{MessageKey, t};
use crate::roster::{Collaborator, Roster};
use crate::theme::{ChromeTheme, size, surface_shadow};

/// The key context of the open reaction picker.
pub const PICKER_CONTEXT: &str = "EditorReactionPicker";

/// The side of an emoji on a card and in the picker.
const EMOJI: f32 = 16.0;
const PICKER_EMOJI: f32 = 20.0;

/// The side of a cell of the picker.
const CELL: f32 = 32.0;

/// The height of an emoji with its count, and of a tab.
const CHIP: f32 = 24.0;

/// The side of the avatars of the list of people.
const PERSON: f32 = 24.0;

/// Which cards the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewFilter {
    /// Every card, the resolved threads in their group at the end.
    #[default]
    All,
    /// The threads with a comment that mentions the reader, resolved ones too.
    Mentions,
    /// The open threads and the changes.
    Active,
    /// The resolved threads.
    Resolved,
}

impl ReviewFilter {
    const TABS: [Self; 4] = [Self::All, Self::Mentions, Self::Active, Self::Resolved];

    /// Whether the card of `thread` shows.
    pub(super) fn shows_thread(self, thread: &CommentThread, marks: &CommentMarks) -> bool {
        match self {
            Self::All => true,
            Self::Mentions => comments_of(thread).any(|comment| marks.mentions(&comment.key())),
            Self::Active => !thread.resolved,
            Self::Resolved => thread.resolved,
        }
    }

    /// Whether the card of a change with the replies `replies` shows.
    pub(super) fn shows_change(self, replies: &[&CommentThread], marks: &CommentMarks) -> bool {
        match self {
            Self::All | Self::Active => true,
            Self::Mentions => replies
                .iter()
                .any(|thread| self.shows_thread(thread, marks)),
            Self::Resolved => false,
        }
    }

    /// Whether the changes show whatever their replies are.
    pub(super) const fn shows_every_change(self) -> bool {
        matches!(self, Self::All | Self::Active)
    }

    /// Whether the groups of the threads without a place in the text are open of themselves.
    pub(super) const fn opens_groups(self) -> bool {
        matches!(self, Self::Mentions | Self::Resolved)
    }

    /// The tab's name among the panel's parts.
    const fn name(self) -> &'static str {
        match self {
            Self::All => "review-filter-all",
            Self::Mentions => "review-filter-mentions",
            Self::Active => "review-filter-active",
            Self::Resolved => "review-filter-resolved",
        }
    }

    const fn label(self) -> MessageKey {
        match self {
            Self::All => MessageKey::CommonAll,
            Self::Mentions => MessageKey::EditorReviewFilterMentions,
            Self::Active => MessageKey::EditorReviewFilterActive,
            Self::Resolved => MessageKey::ViewerReviewResolved,
        }
    }
}

/// A field of the panel in which the person writes a comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    /// That of a new comment.
    Draft,
    /// That of a reply.
    Reply,
}

/// The open reaction picker.
struct Picker {
    /// The key of the comment that gets the emoji.
    comment: String,
    /// The row and the column of the cell that Enter takes.
    cell: (usize, usize),
    /// What had the focus before.
    before: Option<FocusHandle>,
}

/// The open list of people.
struct PeopleList {
    field: Field,
    query: MentionQuery,
    /// The place of the person that Enter takes.
    at: usize,
}

/// What the panel keeps for the marks of the comments.
pub(super) struct MarksUi {
    filter: ReviewFilter,
    picker: Option<Picker>,
    picker_focus: FocusHandle,
    /// The press outside the picker that closed it: the press of its own button opens no new one.
    closed_by: Option<(String, Point<Pixels>)>,
    people: Option<PeopleList>,
    /// The `@` whose list Escape closed, which stays closed for that name.
    dismissed: Option<(Field, usize)>,
    /// The accounts that the person took from the list, which say who a name means when several
    /// people have it.
    chosen: BTreeSet<String>,
    /// The mentions of the open card that the host heard of as seen.
    seen: BTreeSet<String>,
}

impl MarksUi {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            filter: ReviewFilter::All,
            picker: None,
            picker_focus: cx.focus_handle(),
            closed_by: None,
            people: None,
            dismissed: None,
            chosen: BTreeSet::new(),
            seen: BTreeSet::new(),
        }
    }

    /// Forgets what belongs to the comments of the document before.
    pub(super) fn forget_file(&mut self) {
        self.filter = ReviewFilter::All;
        self.picker = None;
        self.people = None;
        self.dismissed = None;
        self.chosen.clear();
        self.seen.clear();
    }

    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.picker_focus.contains_focused(window, cx)
    }

    /// Hears that another card opened, whose mentions the host has not heard of.
    pub(super) fn card_opened(&mut self) {
        self.seen.clear();
    }
}

impl ReviewPanelState {
    /// Which cards show: the tab of the mentions goes with the host's support for them.
    pub(super) fn shown_filter(&self, marks: &ShownMarks) -> ReviewFilter {
        match self.marks.filter {
            ReviewFilter::Mentions if !marks.support.mentions => ReviewFilter::All,
            filter => filter,
        }
    }

    const fn field(&self, field: Field) -> &Entity<TextareaState> {
        match field {
            Field::Draft => &self.draft,
            Field::Reply => &self.reply,
        }
    }

    /// Whether the card `open` is one of those that show.
    fn shows_card(&self, open: &OpenCard, state: &ChromeState) -> bool {
        let (review, marks) = (&state.review, &state.marks.marks);
        let filter = self.shown_filter(&state.marks);
        let author = self.shown_author(review);
        review.entries.iter().any(|entry| {
            let shows = match (entry, open) {
                (super::ReviewEntry::Thread(thread), OpenCard::Thread(id)) => {
                    (review.threads.get(*thread)).is_some_and(|thread| {
                        thread.comment.id == *id && filter.shows_thread(thread, marks)
                    })
                }
                (super::ReviewEntry::Change { .. }, OpenCard::Change(shown, _)) => {
                    review.shown_change(entry) == Some(*shown)
                        && (review.replies_on(*shown))
                            .is_some_and(|replies| filter.shows_change(&replies, marks))
                }
                _ => false,
            };
            shows && author.is_none_or(|author| review.is_by(entry, author))
        })
    }
}

/// The comments of a thread, the first before its replies.
pub(super) fn comments_of(thread: &CommentThread) -> impl Iterator<Item = &ThreadComment> {
    std::iter::once(&thread.comment).chain(&thread.replies)
}

/// How many comments of the document mention the reader, who has not seen them.
fn unread_count(review: &ReviewItems, marks: &CommentMarks) -> usize {
    (review.threads.iter().flat_map(comments_of))
        .filter(|comment| marks.unread(&comment.key()))
        .count()
}

/// The row and the column of the picker's cell after `cell`, `rows` down and `columns` to the
/// right, which stay within the picker.
fn stepped(cell: (usize, usize), rows: isize, columns: isize) -> (usize, usize) {
    let step = |at: usize, by: isize, count: usize| at.saturating_add_signed(by).min(count - 1);
    (
        step(cell.0, rows, REACTION_EMOJI.len()),
        step(cell.1, columns, REACTION_EMOJI[0].len()),
    )
}

/// The emoji of the picker's cell `cell`.
fn emoji_at(cell: (usize, usize)) -> Option<&'static str> {
    REACTION_EMOJI.get(cell.0)?.get(cell.1).copied()
}

/// The tabs, the emoji and the sight of a mention.
impl EditorShell {
    /// Shows the cards of `filter`. The open card stays open when it still shows.
    pub fn show_review_filter(
        &mut self,
        filter: ReviewFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_panel.marks.filter = filter;
        self.close_hidden_card(window, cx);
        cx.notify();
    }

    /// Which cards the review panel shows.
    pub fn review_filter(&self, cx: &App) -> ReviewFilter {
        self.review_panel.shown_filter(&self.state(cx).marks)
    }

    /// Closes the open card that a filter hides, and gives the focus that its field had back to the
    /// document.
    pub(super) fn close_hidden_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state(cx);
        let hidden = (self.review_panel.open.as_ref())
            .is_some_and(|open| !self.review_panel.shows_card(open, &state));
        if hidden {
            self.review_panel.open = None;
            self.share_reply(&state, window, cx);
            if self.review_panel.has_focus(window, cx) {
                self.focus_document(window, cx);
            }
        }
    }

    /// The tabs of the panel's head, that of the mentions with the number of those that the reader
    /// has not seen.
    pub(super) fn render_filters(&self, state: &ChromeState, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let current = self.review_panel.shown_filter(&state.marks);
        let unread = unread_count(&state.review, &state.marks.marks);
        let tabs = ReviewFilter::TABS
            .into_iter()
            .filter(|tab| *tab != ReviewFilter::Mentions || state.marks.support.mentions)
            .map(|tab| {
                let chosen = tab == current;
                let count = (tab == ReviewFilter::Mentions && unread > 0).then(|| {
                    div()
                        .debug_selector(|| "review-filter-unread".to_owned())
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(16.0))
                        .min_w(px(16.0))
                        .px(px(4.0))
                        .rounded(px(8.0))
                        .bg(palette.accent.hsla())
                        .text_color(palette.panel.hsla())
                        .text_size(px(size::TEXT_SMALL))
                        .child(SharedString::from(unread.to_string()))
                });
                let ink = if chosen {
                    palette.accent
                } else {
                    palette.muted
                };
                let button = Button::new(tab.name())
                    .ghost()
                    .small()
                    .h(px(CHIP))
                    .px(px(6.0))
                    .when(chosen, |button| button.bg(palette.active.hsla()))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(size::LABEL_TEXT))
                            .text_color(ink.hsla())
                            .font_weight(FontWeight::MEDIUM)
                            .child(t(cx, tab.label()))
                            .children(count),
                    )
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.show_review_filter(tab, window, cx);
                    }));
                named(tab.name().to_owned(), button)
            });
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(2.0))
            .children(tabs)
            .into_any_element()
    }

    /// Tells the host that the reader saw the mentions of them in the open card, each once while
    /// the card is open.
    pub(in crate::chrome) fn see_mentions(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !state.marks.support.mentions || !super::fits(window) || !shows(state) {
            return;
        }
        let review = &state.review;
        let threads = match &self.review_panel.open {
            Some(OpenCard::Thread(id)) => (review.threads.iter())
                .filter(|thread| thread.comment.id == *id)
                .collect(),
            Some(OpenCard::Change(shown, _)) => review.replies_on(*shown).unwrap_or_default(),
            None => return,
        };
        let seen = &mut self.review_panel.marks.seen;
        let keys: Vec<String> = threads
            .into_iter()
            .flat_map(comments_of)
            .map(ThreadComment::key)
            .filter(|key| state.marks.marks.unread(key) && seen.insert(key.clone()))
            .collect();
        if !keys.is_empty() {
            (self.target.mark_action)(MarkAction::Read(keys), window, cx);
        }
    }

    /// The emoji on `comment`, each with its count, and the button that adds one while `open`, the
    /// comment's card is the open one, as the person may; none for neither.
    pub(super) fn render_reactions(
        &self,
        comment: &ThreadComment,
        open: bool,
        allowed: Allowed<'_>,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let marks = &colors.state.marks;
        let key = comment.key();
        let reacts = allowed.comments() && marks.support.reactions;
        let chips: Vec<AnyElement> = (marks.marks.reactions_on(&key).enumerate())
            .map(|(at, reaction)| {
                let name = format!("reaction-{}-{at}", comment.id);
                render_chip(name, reaction, reacts, colors, cx)
            })
            .collect();
        let picks = self.picks_for(&key);
        let add = (reacts && (open || picks || !chips.is_empty()))
            .then(|| self.render_add(comment, key, colors, cx));
        if chips.is_empty() && add.is_none() {
            return None;
        }
        let row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .children(chips)
            .children(add);
        Some(row.into_any_element())
    }

    /// Whether the picker is open for the comment `key`.
    fn picks_for(&self, key: &str) -> bool {
        (self.review_panel.marks.picker.as_ref()).is_some_and(|picker| picker.comment == key)
    }

    /// The button that opens the picker for `comment` of the key `key`, and the open picker.
    fn render_add(
        &self,
        comment: &ThreadComment,
        key: String,
        colors: &Colors<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = format!("review-react-{}", comment.id);
        let popover = (self.review_panel.marks.picker.as_ref())
            .filter(|picker| picker.comment == key)
            .map(|picker| self.render_picker(picker, &colors.state.marks, cx));
        let pressed = key.clone();
        let button = icon_action(
            SharedString::from(name.clone()),
            Icon::AddReaction,
            t(cx, MessageKey::EditorReviewReact),
            cx,
        )
        .h(px(CHIP))
        .w(px(CHIP))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, press: &MouseDownEvent, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                shell.press_picker_button(&pressed, press.position, window, cx);
            }),
        )
        .on_click(
            cx.listener(move |shell, event: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                if !matches!(event, gpui::ClickEvent::Mouse(_)) {
                    shell.open_picker(key.clone(), window, cx);
                }
            }),
        );
        div()
            .relative()
            .child(named(name, button))
            .children(popover)
            .into_any_element()
    }

    /// Opens the picker for the comment `key`, or leaves it closed when the same press closed it.
    fn press_picker_button(
        &mut self,
        key: &str,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = self.review_panel.marks.closed_by.take();
        if closed.is_none_or(|(comment, press)| comment != key || press != at) {
            self.open_picker(key.to_owned(), window, cx);
        }
    }

    /// Opens the picker for the comment `comment`, with the focus.
    fn open_picker(&mut self, comment: String, window: &mut Window, cx: &mut Context<Self>) {
        let marks = &mut self.review_panel.marks;
        let before = match marks.picker.take() {
            Some(picker) => picker.before,
            None => window.focused(cx),
        };
        marks.picker = Some(Picker {
            comment,
            cell: (0, 0),
            before,
        });
        marks.picker_focus.focus(window, cx);
        cx.notify();
    }

    /// Closes the picker and gives the focus back to what had it.
    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.review_panel.marks.picker.take() else {
            return;
        };
        match picker.before {
            Some(before) => before.focus(window, cx),
            None => self.focus_document(window, cx),
        }
        cx.notify();
    }

    /// Closes the picker when its comment is gone or the person may no longer react to it.
    pub(in crate::chrome) fn close_stale_picker(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.review_panel.marks.picker else {
            return;
        };
        let may = Allowed::of(state).comments() && state.marks.support.reactions;
        let there = (state.review.threads.iter().flat_map(comments_of))
            .any(|comment| comment.key() == picker.comment);
        if !may || !there || !shows(state) {
            self.close_picker(window, cx);
        }
    }

    /// Moves the picker's cell.
    fn step_picker(&mut self, rows: isize, columns: isize, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.review_panel.marks.picker {
            picker.cell = stepped(picker.cell, rows, columns);
            cx.notify();
        }
    }

    /// Puts `emoji` on the picker's comment, or takes it back when the reader put it there, and
    /// closes the picker.
    fn pick_emoji(&mut self, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.review_panel.marks.picker else {
            return;
        };
        let comment = picker.comment.clone();
        self.close_picker(window, cx);
        self.react(comment, emoji, window, cx);
    }

    /// Puts the reader's `emoji` on the comment `comment_key`, or takes it back.
    fn react(
        &mut self,
        comment_key: String,
        emoji: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state(cx);
        if !Allowed::of(&state).comments() || !state.marks.support.reactions {
            return;
        }
        let reacted = (state.marks.marks.reactions_on(&comment_key))
            .any(|reaction| reaction.emoji == emoji && reaction.reacted);
        let action = MarkAction::React {
            comment_key,
            emoji: emoji.to_owned(),
            on: !reacted,
        };
        (self.target.mark_action)(action, window, cx);
        cx.notify();
    }

    /// The open picker below its button: a grid of emoji, those of the reader marked.
    fn render_picker(
        &self,
        picker: &Picker,
        marks: &ShownMarks,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let mine: BTreeSet<&str> = (marks.marks.reactions_on(&picker.comment))
            .filter(|reaction| reaction.reacted)
            .map(|reaction| reaction.emoji.as_str())
            .collect();
        let rows = REACTION_EMOJI.iter().enumerate().map(|(row, line)| {
            let cells = line.iter().copied().enumerate().map(|(column, emoji)| {
                div()
                    .id(("reaction-pick", row * line.len() + column))
                    .debug_selector(move || format!("reaction-pick-{row}-{column}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(CELL))
                    .rounded(px(size::RADIUS_CONTROL))
                    .border_1()
                    .border_color(if picker.cell == (row, column) {
                        palette.accent.hsla()
                    } else {
                        palette.panel.hsla()
                    })
                    .when(mine.contains(emoji), |cell| cell.bg(palette.active.hsla()))
                    .hover(|style| style.bg(palette.hover.hsla()))
                    .cursor_pointer()
                    .child(emoji_face(emoji, PICKER_EMOJI, &marks.emoji))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        cx.stop_propagation();
                        shell.pick_emoji(emoji, window, cx);
                    }))
            });
            div().flex().flex_row().children(cells)
        });
        let cell = picker.cell;
        let grid = div()
            .id("reaction-picker")
            .debug_selector(|| "reaction-picker".to_owned())
            .key_context(PICKER_CONTEXT)
            .track_focus(&self.review_panel.marks.picker_focus)
            .occlude()
            .flex()
            .flex_col()
            .p(px(4.0))
            .rounded(px(size::RADIUS))
            .border_1()
            .border_color(palette.line.hsla())
            .bg(palette.panel.hsla())
            .shadow(surface_shadow())
            .children(rows)
            .on_action(cx.listener(|shell, _: &GridUp, _, cx| shell.step_picker(-1, 0, cx)))
            .on_action(cx.listener(|shell, _: &GridDown, _, cx| shell.step_picker(1, 0, cx)))
            .on_action(cx.listener(|shell, _: &GridLeft, _, cx| shell.step_picker(0, -1, cx)))
            .on_action(cx.listener(|shell, _: &GridRight, _, cx| shell.step_picker(0, 1, cx)))
            .on_action(cx.listener(move |shell, _: &Confirm, window, cx| {
                if let Some(emoji) = emoji_at(cell) {
                    shell.pick_emoji(emoji, window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &Cancel, window, cx| shell.close_picker(window, cx)))
            .on_mouse_down_out(cx.listener(|shell, press: &MouseDownEvent, window, cx| {
                let marks = &mut shell.review_panel.marks;
                marks.closed_by =
                    (marks.picker.as_ref()).map(|picker| (picker.comment.clone(), press.position));
                shell.close_picker(window, cx);
            }));
        below(grid)
    }
}

/// The list of people that an `@` opens.
impl EditorShell {
    /// Opens, narrows or closes the list of people for the name that the person writes at the caret
    /// of `field`, after each change of its text or its caret.
    pub(super) fn follow_mention(
        &mut self,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.review_panel.field(field);
        let query = {
            let input = input.read(cx);
            MentionQuery::at_caret(&input.value(), input.cursor())
        };
        let focused = input.focus_handle(cx).is_focused(window);
        let marks = &mut self.review_panel.marks;
        if (marks.people.as_ref()).is_some_and(|list| list.field != field) && !focused {
            return;
        }
        let at = query.as_ref().map(|query| (field, query.at));
        if marks.dismissed != at {
            marks.dismissed = None;
        }
        let query = query.filter(|_| marks.dismissed.is_none());
        let now = (marks.people.as_ref()).map(|list| (list.field, &list.query));
        if now == query.as_ref().map(|query| (field, query)) {
            return;
        }
        marks.people = query.map(|query| PeopleList {
            field,
            query,
            at: 0,
        });
        cx.notify();
    }

    /// The people that the open list of `field` offers in `state`: none without a list.
    fn offered<'a>(&self, field: Field, state: &'a ChromeState) -> Vec<&'a Collaborator> {
        let list = self.review_panel.marks.people.as_ref();
        match list.filter(|list| list.field == field && state.marks.support.mentions) {
            Some(list) => (list.query).people(&state.roster, state.marks.reader.as_deref()),
            None => Vec::new(),
        }
    }

    /// Moves the list's mark one person `down` or up, from the last to the first too. Returns
    /// whether `field` has an open list.
    fn step_people(&mut self, field: Field, down: bool, cx: &mut Context<Self>) -> bool {
        let count = self.offered(field, &self.state(cx)).len();
        let Some(list) = (self.review_panel.marks.people.as_mut()).filter(|_| count > 0) else {
            return false;
        };
        let step = if down { 1 } else { count - 1 };
        list.at = (list.at.min(count - 1) + step) % count;
        cx.notify();
        true
    }

    /// Writes the name of the list's person at `at`, or of the marked one with none, into `field`.
    /// Returns whether it has an open list.
    fn take_person(
        &mut self,
        field: Field,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = self.state(cx);
        let people = self.offered(field, &state);
        let Some(list) = self.review_panel.marks.people.as_ref() else {
            return false;
        };
        let at = at.unwrap_or(list.at).min(people.len().saturating_sub(1));
        let Some(person) = people.get(at) else {
            return false;
        };
        let start = list.query.at;
        let input = self.review_panel.field(field).clone();
        input.update(cx, |input, cx| {
            let text = input.value();
            let caret = input.cursor();
            let units = |to: usize| text.get(..to).unwrap_or_default().encode_utf16().count();
            let spaced = text
                .get(caret..)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace));
            let name = format!("@{}{}", person.display_name, if spaced { "" } else { " " });
            let range = units(start)..units(caret);
            input.replace_text_in_range(Some(range), &name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        let marks = &mut self.review_panel.marks;
        marks.chosen.insert(person.user_id.clone());
        marks.people = None;
        cx.notify();
        true
    }

    /// Closes the list of `field` for the name that the person writes now. Returns whether it was
    /// open.
    fn dismiss_people(&mut self, field: Field, cx: &mut Context<Self>) -> bool {
        if self.offered(field, &self.state(cx)).is_empty() {
            return false;
        }
        let marks = &mut self.review_panel.marks;
        marks.dismissed = (marks.people.take()).map(|list| (field, list.query.at));
        cx.notify();
        true
    }

    /// `element` around `field`, whose keys go to the list of people while it is open.
    pub(super) fn with_people_keys<E: InteractiveElement>(
        element: E,
        field: Field,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .capture_action(cx.listener(move |shell, _: &MoveUp, _, cx| {
                if shell.step_people(field, false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |shell, _: &MoveDown, _, cx| {
                if shell.step_people(field, true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |shell, enter: &Enter, window, cx| {
                // Ctrl+Enter posts the text as it is.
                if !enter.secondary && shell.take_person(field, None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |shell, _: &IndentInline, window, cx| {
                if shell.take_person(field, None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |shell, _: &Escape, _, cx| {
                if shell.dismiss_people(field, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    /// The open list of people below `field`, while the field has the focus.
    pub(super) fn render_people(
        &self,
        field: Field,
        colors: &Colors<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.review_panel.field(field);
        let people = self.offered(field, colors.state);
        if people.is_empty() || !input.focus_handle(cx).is_focused(window) {
            return None;
        }
        let palette = ChromeTheme::palette(cx);
        let chosen = self.review_panel.marks.people.as_ref()?.at;
        let chosen = chosen.min(people.len() - 1);
        let rows = people.into_iter().enumerate().map(|(at, person)| {
            let email = person.email.clone().map(|email| {
                div()
                    .text_size(px(size::CAPTION_TEXT))
                    .text_color(palette.muted.hsla())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(email))
            });
            let words = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(size::TEXT))
                        .text_color(palette.ink.hsla())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(person.display_name.clone())),
                )
                .children(email);
            let photo = colors.state.photos.get(&person.user_id);
            div()
                .id(("mention-person", at))
                .debug_selector(move || format!("mention-person-{at}"))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(GAP))
                .px(px(GAP))
                .py(px(4.0))
                .rounded(px(size::RADIUS_CONTROL))
                .cursor_pointer()
                .when(at == chosen, |row| row.bg(palette.active.hsla()))
                .hover(|style| style.bg(palette.hover.hsla()))
                .child(person_face(person, photo, colors))
                .child(words)
                // The press leaves the focus in the field.
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    shell.take_person(field, Some(at), window, cx);
                }))
        });
        let list = div()
            .id("mention-list")
            .debug_selector(|| "mention-list".to_owned())
            .occlude()
            .w(px(CARD_WIDTH - 24.0))
            .p(px(4.0))
            .rounded(px(size::RADIUS))
            .border_1()
            .border_color(palette.line.hsla())
            .bg(palette.panel.hsla())
            .shadow(surface_shadow())
            .children(rows);
        Some(below(list))
    }

    /// The IDs of the comments of `state`, to find the one that the person posts next.
    pub(super) fn comment_ids(state: &ChromeState) -> BTreeSet<String> {
        (state.review.threads.iter().flat_map(comments_of))
            .map(|comment| comment.id.clone())
            .collect()
    }

    /// Tells the host whom the comment that the person posted names: the one of `text` that is not
    /// among the comments `before`.
    pub(super) fn tell_mentions(
        &mut self,
        text: &str,
        before: &BTreeSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = std::mem::take(&mut self.review_panel.marks.chosen);
        let state = self.state(cx);
        if !state.marks.support.mentions {
            return;
        }
        let mut user_ids = mentioned(text, &state.roster, &chosen);
        user_ids.retain(|id| Some(id) != state.marks.reader.as_ref());
        let posted = (state.review.threads.iter().flat_map(comments_of))
            .find(|comment| !before.contains(&comment.id));
        if let Some(comment) = posted.filter(|_| !user_ids.is_empty()) {
            let action = MarkAction::Mention {
                comment_key: comment.key(),
                user_ids,
            };
            (self.target.mark_action)(action, window, cx);
        }
    }
}

/// `part` below the element that holds it, above the cards after it, and within the window.
fn below(part: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .top_full()
        .left_0()
        .child(deferred(
            anchored()
                .snap_to_window_with_margin(px(GAP))
                .child(div().pt(px(4.0)).child(part)),
        ))
        .into_any_element()
}

/// One emoji on a comment with its count, in the accent color when the reader put it there, and
/// with the names of the people on hover. A click puts the reader's there or takes it back, when
/// the person `reacts`.
fn render_chip(
    name: String,
    reaction: &Reaction,
    reacts: bool,
    colors: &Colors<'_>,
    cx: &mut Context<EditorShell>,
) -> AnyElement {
    let palette = ChromeTheme::palette(cx);
    let (fill, line, ink) = if reaction.reacted {
        (palette.active, palette.accent, palette.accent)
    } else {
        (palette.bar, palette.line, palette.ink)
    };
    let people: Vec<&str> = (reaction.user_ids.iter())
        .filter_map(|account| colors.account_name(account))
        .collect();
    let people = SharedString::from(people.join(", "));
    let (key, emoji) = (reaction.comment_key.clone(), reaction.emoji.clone());
    div()
        .id(SharedString::from(name.clone()))
        .debug_selector(move || name)
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(4.0))
        .h(px(CHIP))
        .px(px(6.0))
        .rounded(px(CHIP / 2.0))
        .border_1()
        .border_color(line.hsla())
        .bg(fill.hsla())
        .text_size(px(size::LABEL_TEXT))
        .text_color(ink.hsla())
        .child(emoji_face(
            &reaction.emoji,
            EMOJI,
            &colors.state.marks.emoji,
        ))
        .child(SharedString::from(reaction.count.to_string()))
        .when(!people.is_empty(), |chip| {
            chip.tooltip(move |window, cx| Tooltip::new(people.clone()).build(window, cx))
        })
        .when(reacts, |chip| {
            chip.cursor_pointer()
                .hover(|style| style.bg(palette.hover.hsla()))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    shell.react(key.clone(), &emoji, window, cx);
                }))
        })
        .into_any_element()
}

/// `emoji` at the side `side`: the host's picture of it, or its text.
fn emoji_face(emoji: &str, side: f32, pictures: &EmojiPictures) -> AnyElement {
    match pictures.get(emoji) {
        Some(picture) => img(picture.clone())
            .size(px(side))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => div()
            .text_size(px(side * 0.85))
            .line_height(px(side))
            .child(SharedString::from(emoji.to_owned()))
            .into_any_element(),
    }
}

/// The avatar of a person of the list: their photo once a card loaded it, or the initial of their
/// name on the room's color of them.
fn person_face(
    person: &Collaborator,
    photo: Option<&Arc<RenderImage>>,
    colors: &Colors<'_>,
) -> gpui::Div {
    let color = (colors.state.collaborators.iter())
        .find(|avatar| avatar.actor_id == person.user_id)
        .map_or(NEUTRAL, |avatar| avatar.color_rgb);
    face(
        photo,
        &person.display_name,
        avatar_colors(color, colors.dark),
        (PERSON, PERSON / 2.0),
    )
}

/// The text of a comment, the names of the people whom it mentions in the accent color.
pub(super) fn comment_text(text: &str, roster: &Roster, cx: &App) -> AnyElement {
    let shown = SharedString::from(text.to_owned());
    if !text.contains('@') {
        return shown.into_any_element();
    }
    let style = HighlightStyle {
        color: Some(ChromeTheme::palette(cx).accent.hsla()),
        font_weight: Some(FontWeight::MEDIUM),
        ..HighlightStyle::default()
    };
    let names = names_in(text, roster).into_iter();
    StyledText::new(shown)
        .with_highlights(names.map(|named| (named.range, style)))
        .into_any_element()
}

/// The mark beside the author of a comment that mentions the reader, who has not seen it.
pub(super) fn unread_mark(
    comment: &ThreadComment,
    marks: &CommentMarks,
    cx: &App,
) -> Option<gpui::Div> {
    let name = format!("review-unread-{}", comment.id);
    marks.unread(&comment.key()).then(|| {
        div()
            .debug_selector(move || name)
            .flex_none()
            .size(px(8.0))
            .rounded(px(4.0))
            .bg(ChromeTheme::palette(cx).accent.hsla())
    })
}

#[cfg(test)]
mod tests {
    use super::{emoji_at, stepped};

    #[test]
    fn the_keys_stay_within_the_picker() {
        assert_eq!(stepped((0, 0), -1, -1), (0, 0));
        assert_eq!(stepped((0, 0), 1, 1), (1, 1));
        assert_eq!(stepped((2, 5), 1, 1), (2, 5));
        assert!(emoji_at((2, 5)).is_some() && emoji_at((3, 0)).is_none());
    }
}
