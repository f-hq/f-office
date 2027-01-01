//! The scenes of the marks on comments: the tabs of the review panel with the number of the
//! unread mentions, the emoji on a comment with the picker that adds one, and the list of people
//! that an `@` opens in the field of a new comment and of a reply.

use f_office_editor::chrome::review_panel::marks::ReviewFilter;
use f_office_editor::comment_marks::{Mention, Reaction};
use f_office_editor::contract::EditorCommand;
use gpui::HeadlessAppContext;

use super::on_page::scene;
use super::{
    AppState, COLLEAGUE, OpenApp, PERSON_ID, ThemeMode, click, offset, review_of_three, run,
    select, settle, state, type_text,
};

/// The text of the file's comment on its card, and the button that adds an emoji to it.
const CARD: (f32, f32) = (1130.0, 446.0);
const ADD: (f32, f32) = (1155.0, 477.0);

/// The scenes, in the order of the sheet, each in the light and in the dark theme.
pub(super) fn states() -> Vec<AppState> {
    let scenes = [
        (
            "marks-tabs",
            "marks-tabs-dark",
            "The tabs of the panel, one mention not read yet, and the emoji on the comment",
            marked_comment as fn(&mut HeadlessAppContext, &OpenApp) -> String,
        ),
        (
            "marks-mentions",
            "marks-mentions-dark",
            "The tab of the mentions: the comment that names the reader alone",
            mentions_tab,
        ),
        (
            "marks-none-resolved",
            "marks-none-resolved-dark",
            "The tab of the resolved comments without one",
            resolved_tab,
        ),
        (
            "marks-picker",
            "marks-picker-dark",
            "The open card: its button opened the picker, whose first emoji has the mark",
            picker,
        ),
        (
            "marks-people-reply",
            "marks-people-reply-dark",
            "An @ in a reply: the people of the room",
            people_of_a_reply,
        ),
        (
            "marks-people-draft",
            "marks-people-draft-dark",
            "An @ and a letter in a new comment: the people whom it can mean",
            people_of_a_draft,
        ),
    ];
    let mut states = Vec::new();
    for (light, dark, shows, act) in scenes {
        states.push(scene(light, shows, act));
        states.push(AppState {
            theme: ThemeMode::Dark,
            ..scene(dark, shows, act)
        });
    }
    states
}

/// The room of [`review_of_three`], whose comment mentions the person and has the emoji of the
/// person and of others.
fn marked_comment(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    review_of_three(cx, app);
    let key = state(cx, app).review.threads[0].comment.key();
    let reaction = |emoji: &str, people: &[&str], count| Reaction {
        comment_key: key.clone(),
        emoji: emoji.to_owned(),
        user_ids: people.iter().map(|&id| id.to_owned()).collect(),
        count,
        reacted: people.contains(&PERSON_ID),
    };
    let reactions = vec![
        reaction("\u{1f44d}", &[PERSON_ID, COLLEAGUE.0], 2),
        reaction("\u{1f389}", &[COLLEAGUE.0], 1),
        reaction("\u{2764}\u{fe0f}", &[], 12),
    ];
    let mention = Mention {
        comment_key: key.clone(),
        unread: true,
    };
    cx.update_window(app.handle, |_, _, cx| {
        app.hosted.update(cx, |hosted, cx| {
            hosted.set_reactions(reactions, cx);
            hosted.set_mentions(vec![mention], cx);
        });
    })
    .expect("the window is open");
    settle(cx, app.handle);
    "the comment carries its marks".to_owned()
}

/// Shows the cards of the tab `tab`.
fn show(cx: &mut HeadlessAppContext, app: &OpenApp, tab: ReviewFilter) {
    cx.update_window(app.handle, |_, window, cx| {
        app.shell.update(cx, |shell, cx| {
            shell.show_review_filter(tab, window, cx);
        });
    })
    .expect("the window is open");
    settle(cx, app.handle);
}

fn mentions_tab(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    marked_comment(cx, app);
    show(cx, app, ReviewFilter::Mentions);
    "one card of four".to_owned()
}

fn resolved_tab(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    marked_comment(cx, app);
    show(cx, app, ReviewFilter::Resolved);
    "a line says that no card fits".to_owned()
}

/// Opens the card of the comment.
fn open_the_card(cx: &mut HeadlessAppContext, app: &OpenApp) {
    marked_comment(cx, app);
    click(cx, app.handle, CARD.0, CARD.1);
    settle(cx, app.handle);
    let key = state(cx, app).review.threads[0].comment.key();
    let unread = state(cx, app).marks.marks.unread(&key);
    assert!(!unread, "the open card's mention is read");
}

fn picker(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    open_the_card(cx, app);
    click(cx, app.handle, ADD.0, ADD.1);
    settle(cx, app.handle);
    "the picker stands over the cards".to_owned()
}

fn people_of_a_reply(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    open_the_card(cx, app);
    type_text(cx, app.handle, "Ask @");
    "everyone but the person".to_owned()
}

fn people_of_a_draft(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    marked_comment(cx, app);
    // The person's suggestion before it moved the text.
    let start = offset(1, "goals") + "clearly ".len();
    select(cx, app, start, start + "goals".len());
    run(cx, app, EditorCommand::OpenCommentDraft);
    type_text(cx, app.handle, "Ask @k");
    "Katherine alone".to_owned()
}
