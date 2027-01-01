//! The whole app drawn on Mesa's software Vulkan driver (Lavapipe): the editor chrome around the
//! hosted view of a document that the edit session builds, with its pages laid out and drawn, in
//! the states that a person meets first: light and dark at 1600 pixels, 1280 pixels, the
//! toolbar's overflow at 768 pixels, the find bar with its count, a dialog, a menu, the link
//! popover, and the review: a comment beside a suggestion, after the last comment is resolved,
//! with the resolved comments open again, and with the panel closed over open items, the
//! controls on the pages, and the controls of a table. Each picture goes to `app/` in Cargo's
//! temporary folder of the tests, and the contact sheet of them all to `app-contact-sheet.png`
//! there (`editor/target/tmp/`).

#![cfg(not(target_family = "wasm"))]

mod comment_marks;
#[path = "../common/documents.rs"]
mod documents;
#[path = "../chrome/headless.rs"]
mod headless;
mod objects;
mod on_page;
mod page_view;
mod sheet;
mod steps;
mod tables;
mod word_gestures;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use documents::{built, typed};
use f_office::TextStory;
use f_office::transaction::{Edit, HistoryMode, SourceDocument};
use f_office_docs::editor::SourceHost;
use f_office_docs_collab::{Attribution, CollabDoc, CollabHost};
use f_office_docx::testing::text_box;
use f_office_editor::chrome::command::Command;
use f_office_editor::chrome::command_table::TopMenu;
use f_office_editor::chrome::{ChromeConfig, ChromeState, EditorShell};
use f_office_editor::comment_marks::MarkSupport;
use f_office_editor::contract::{
    Affinity, Alignment, BuiltInStyle, ChangeScope, DocHost, EditPosition, EditRange, EditingMode,
    EditorCommand, EditorSession, HeaderPages, HostAction, HostCapabilities, LineSpacing,
    MarkupDisplay, Rect, Selection, StoryKey, StoryOffset, SyncStatus, TextPlace, TextRange,
    ThemeMode, UiDialog,
};
use f_office_editor::doc::{DocSession, load_test_fonts};
use f_office_editor::host::{
    AppHost, HostedView, Replacement, font_families, hosted_view, open_document,
};
use f_office_editor::photos::{PHOTO_SIDE, photo_of};
use f_office_editor::presence::{ActorKind, Presence, Role};
use f_office_editor::roster::Collaborator;
use f_office_editor::view::EditorView;
use f_office_fonts::FontDb;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, HeadlessAppContext, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, RenderImage, SharedString,
    Task, Window, WindowHandle, point, px, size,
};
use headless::{app, capture, click};
use image::RgbaImage;
use sheet::{ContactSheet, Tile};

/// The height of every window, in logical pixels.
const HEIGHT: f32 = 900.0;

/// The document's paragraphs: a heading, a paragraph with 12 pt before it, 6 pt after it and
/// lines of 1.15, three bullets, and a paragraph that ends with a link.
const PARAGRAPHS: [&str; 6] = [
    "Quarterly plan",
    "This plan sets the goals of the next quarter. Each goal has an owner and a date, and the \
     team reads the plan every week.",
    "Ship the editor in the browser and on the desktop",
    "Measure every page against Word",
    "Write the plan of the next quarter",
    "Read the whole plan on ",
];

/// The text of the link at the end of the last paragraph.
const LINK_TEXT: &str = "the team's page";

/// The word that the find bar looks for.
const QUERY: &str = "plan";

/// The document, built through the edit session.
fn document() -> Vec<u8> {
    let [heading, body, first, second, third, last] = PARAGRAPHS;
    built(&[
        EditorCommand::ApplyStyle(BuiltInStyle::Heading(1)),
        typed(heading),
        EditorCommand::SplitParagraph,
        EditorCommand::ApplyStyle(BuiltInStyle::Normal),
        typed(body),
        EditorCommand::SetParagraphSpacing {
            line_spacing: Some(LineSpacing::Auto(276)),
            space_before_twips: Some(240),
            space_after_twips: Some(120),
        },
        EditorCommand::SplitParagraph,
        EditorCommand::ToggleBulletedList,
        typed(first),
        EditorCommand::SplitParagraph,
        typed(second),
        EditorCommand::SplitParagraph,
        typed(third),
        EditorCommand::SplitParagraph,
        EditorCommand::ToggleBulletedList,
        typed(last),
        EditorCommand::ApplyLink {
            url: "https://example.com/plan".to_owned(),
            text: Some(LINK_TEXT.to_owned()),
            tooltip: None,
        },
    ])
}

/// The offset in the body's text of `at` in paragraph `paragraph`, where each paragraph ends
/// with a line end.
fn offset(paragraph: usize, at: &str) -> usize {
    let before: usize = PARAGRAPHS[..paragraph]
        .iter()
        .map(|text| text.len() + 1)
        .sum();
    let within = PARAGRAPHS[paragraph]
        .find(at)
        .unwrap_or_else(|| panic!("paragraph {paragraph} holds {at:?}"));
    before + within
}

/// A host that offers every host action and has a person signed in, as the web app's host does,
/// with the chrome that its page chose.
struct SheetHost {
    chrome: ChromeConfig,
    /// The accounts that the editor asked to name.
    asked: Vec<String>,
    /// The hints of the imported authors that the editor asked to link to accounts.
    asked_authors: Vec<String>,
    /// The addresses of the photos that the editor asked for.
    photos: Vec<String>,
}

impl DocHost for SheetHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::web()
    }

    fn document_title(&self) -> &str {
        "Quarterly plan"
    }

    fn sync_status(&self) -> SyncStatus {
        SyncStatus::Saved
    }

    fn connected_agent_count(&self) -> usize {
        1
    }

    fn send_action(&mut self, _: HostAction) {}

    fn save_docx(&mut self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

impl AppHost for SheetHost {
    fn chrome_config(&self) -> &ChromeConfig {
        &self.chrome
    }

    fn revision_author(&self, _: &App) -> Option<String> {
        Some(PERSON.to_owned())
    }

    fn author_signed_in(&self, _: &App) -> bool {
        true
    }

    fn account_id(&self, _: &App) -> Option<String> {
        Some(PERSON_ID.to_owned())
    }

    fn mark_support(&self) -> MarkSupport {
        MarkSupport {
            reactions: true,
            mentions: true,
        }
    }

    fn collaborators_needed(&mut self, user_ids: &[String], authors: &[String]) {
        self.asked.extend_from_slice(user_ids);
        self.asked_authors.extend_from_slice(authors);
    }

    /// The photo of the colleague; the address of the person's gives none.
    fn load_photo(
        &mut self,
        url: &str,
        _: &mut Context<HostedView<Self>>,
    ) -> Task<Option<Arc<RenderImage>>> {
        self.photos.push(url.to_owned());
        let photo = (url == COLLEAGUE_PHOTO)
            .then(portrait)
            .and_then(|pixels| photo_of(PHOTO_SIDE, pixels));
        Task::ready(photo)
    }
}

/// A state of the app for the sheet.
struct AppState {
    /// The state's name, which also names its picture.
    name: &'static str,
    /// What the picture shows, for the sheet.
    shows: &'static str,
    /// The window's width, in logical pixels.
    width: f32,
    /// The theme of the chrome and the pages.
    theme: ThemeMode,
    /// Whether the chrome draws no header, as below the header of f-office.org's `/docs`.
    embedded: bool,
    /// Puts the app in the state, and says what the test checked of it.
    act: fn(&mut HeadlessAppContext, &OpenApp) -> String,
}

/// The app's window, with its chrome and the editor's view in it.
struct OpenApp {
    handle: AnyWindowHandle,
    shell: Entity<EditorShell>,
    view: Entity<EditorView>,
    hosted: Entity<HostedView<SheetHost>>,
    fonts: FontDb,
    face_count: usize,
}

/// The fonts of the pages, which the system's open fonts give, loaded once.
struct PageFonts {
    fonts: FontDb,
    face_count: usize,
    families: Vec<SharedString>,
}

/// Every state, in the order of the sheet.
fn states() -> Vec<AppState> {
    vec![
        AppState {
            name: "light-1600",
            shows: "Light at 1600 pixels, words of the body selected",
            width: 1600.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: select_goals,
        },
        AppState {
            name: "dark-1600",
            shows: "Dark at 1600 pixels, words of the body selected",
            width: 1600.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: select_goals,
        },
        AppState {
            name: "light-1280",
            shows: "1280 pixels, the caret in the link and its chip",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let at = offset(5, "on ") + "on the ".len();
                select(cx, app, at, at);
                let state = state(cx, app);
                assert_eq!(
                    state.format.active_link_url.as_deref(),
                    Some("https://example.com/plan"),
                    "the caret is in the link"
                );
                "the chip shows the link's address".to_owned()
            },
        },
        AppState {
            name: "overflow-768",
            shows: "768 pixels, the toolbar's overflow open",
            width: 768.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                // The overflow button, in the toolbar's pill below the 64-pixel header.
                click(cx, app.handle, 653.0, 85.0);
                settle(cx, app.handle);
                let open = cx.read_entity(&app.shell, |shell, _| shell.overflow_open());
                assert!(open, "the click on the overflow button opens it");
                "the overflow is open".to_owned()
            },
        },
        AppState {
            name: "find-plan",
            shows: "The find bar, \"plan\" typed: the count, the first match selected",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                run(cx, app, EditorCommand::OpenFind);
                type_text(cx, app.handle, QUERY);
                let find = state(cx, app).find;
                let expected: usize = PARAGRAPHS
                    .iter()
                    .map(|text| text.to_lowercase().matches(QUERY).count())
                    .sum();
                assert_eq!(find.matches, expected, "every match of {QUERY:?}");
                assert_eq!(find.current, Some(0), "the first match is current");
                format!("1 of {} matches", find.matches)
            },
        },
        AppState {
            name: "custom-spacing",
            shows: "Custom spacing of the body: 1.15 lines, 12 pt before, 6 pt after",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let at = offset(1, "goals");
                select(cx, app, at, at);
                let format = state(cx, app).format;
                assert_eq!(format.space_before_twips, Some(240));
                assert_eq!(format.space_after_twips, Some(120));
                run(cx, app, EditorCommand::OpenSpacing);
                let dialog = state(cx, app).view.active_dialog;
                assert_eq!(dialog, Some(UiDialog::CustomSpacing));
                "the dialog starts from the paragraph's spacing".to_owned()
            },
        },
        AppState {
            name: "format-menu",
            shows: "The Format menu open",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let shell = &app.shell;
                cx.update_window(app.handle, |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.open_menu(TopMenu::Format, window, cx));
                })
                .expect("the window opens the menu");
                settle(cx, app.handle);
                let open = cx.read_entity(shell, |shell, _| shell.open_menu_title());
                assert_eq!(open, Some(TopMenu::Format));
                "the menu is open".to_owned()
            },
        },
        AppState {
            name: "link-popover",
            shows: "Ctrl+K with the caret in \"editor\": the word selected, the popover below",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let at = offset(2, "editor") + 2;
                select(cx, app, at, at);
                run(cx, app, EditorCommand::OpenLinkPopover);
                let state = state(cx, app);
                assert_eq!(state.view.active_dialog, Some(UiDialog::LinkPopover));
                assert!(state.has_selection, "the popover selects the word");
                assert_eq!(state.link_text, "editor");
                "the word is selected, and Text starts with it".to_owned()
            },
        },
        AppState {
            name: "embedded-1280",
            shows: "As f-office.org's /docs embeds it below its own header: the menu bar on top",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: true,
            act: |cx, app| {
                let rename = cx.read_entity(&app.shell, |shell, cx| {
                    shell.available(&Command::Editor(EditorCommand::FocusTitle), cx)
                });
                assert!(rename, "Rename goes to the page's title field");
                select_goals(cx, app)
            },
        },
        AppState {
            name: "comment-active",
            shows: "A comment and a suggested replacement: the cards beside a page of its own size",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let alone = page_place(cx, app);
                suggest(cx, app);
                comment(cx, app);
                let shown = state(cx, app);
                assert_eq!(shown.review.changes.len(), 2, "a deletion and an insertion");
                assert!(shown.review.shows_panel(shown.view.review_panel));
                let beside = page_place(cx, app);
                assert_eq!(beside.width, alone.width, "the page keeps its size");
                assert!(
                    beside.left < alone.left,
                    "the panel takes room at the right"
                );
                "the page has no markup area; the panel shows two cards".to_owned()
            },
        },
        AppState {
            name: "comment-resolved",
            shows: "After the last comment is resolved: the panel closes, the page is centered",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                let alone = page_place(cx, app);
                comment(cx, app);
                let caret = offset(5, "Read");
                select(cx, app, caret, caret);
                assert_highlighted(cx, app, PERSON, "goals of the next quarter");
                resolve(cx, app);
                assert_eq!(highlight(cx, app, PERSON), None, "no highlight");
                assert_eq!(page_place(cx, app), alone, "the page is where it was");
                "the page stands where it stood without a comment".to_owned()
            },
        },
        AppState {
            name: "comment-resolved-open",
            shows: "The resolved comment, opened again with the toolbar's button",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                resolve_the_comment(cx, app);
                run(cx, app, EditorCommand::ToggleReviewPanel);
                let shown = state(cx, app);
                assert!(!shown.review.has_open());
                assert!(shown.review.shows_panel(shown.view.review_panel));
                "the panel shows the resolved comment with Reopen".to_owned()
            },
        },
        AppState {
            name: "review-on-open",
            shows: "Another file opens with a comment and a suggestion in it: their cards at once",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                assert!(state(cx, app).review.is_empty(), "the open file has none");
                open_reviewed_file(cx, app);
                let shown = state(cx, app);
                assert!(!shown.can_undo, "nobody edited the file");
                assert_eq!(shown.review.threads.len(), 1);
                assert_eq!(shown.review.changes.len(), 2, "a deletion and an insertion");
                assert!(shown.review.shows_panel(shown.view.review_panel));
                assert_highlighted(cx, app, "Grace Hopper", "goals of the next quarter");
                "the file's two cards and its comment's highlight show before any edit".to_owned()
            },
        },
        AppState {
            name: "comment-typing",
            shows: "Text typed in and before a comment of an opened file: its highlight stays",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                open_reviewed_file(cx, app);
                let inside = offset(1, "goals of the next") + "goals ".len();
                select(cx, app, inside, inside);
                for letter in ["b", "i", "g", " "] {
                    run(cx, app, typed(letter));
                    let words = "goals of the next quarter";
                    assert_highlighted(cx, app, "Grace Hopper", words);
                }
                let before = offset(1, "This plan");
                select(cx, app, before, before);
                run(cx, app, typed("Read me. "));
                let marked = "goals big of the next quarter";
                assert_highlighted(cx, app, "Grace Hopper", marked);
                run(cx, app, EditorCommand::Undo);
                assert_highlighted(cx, app, "Grace Hopper", marked);
                "the highlight follows its words through each key and an undo".to_owned()
            },
        },
        AppState {
            name: "comment-panel-closed",
            shows: "Dark: the panel closed by the person over an open comment and a suggestion",
            width: 1280.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: |cx, app| {
                let alone = page_place(cx, app);
                suggest(cx, app);
                comment(cx, app);
                run(cx, app, EditorCommand::ToggleReviewPanel);
                let shown = state(cx, app);
                assert!(shown.review.has_open());
                assert!(!shown.review.shows_panel(shown.view.review_panel));
                assert_eq!(page_place(cx, app), alone, "the page is where it was");
                "the text keeps its marks, and the page is centered".to_owned()
            },
        },
        AppState {
            name: "review-authors",
            shows: "A file from Word, an agent of the room and the person: their colors and marks",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: review_of_three,
        },
        AppState {
            name: "review-authors-dark",
            shows: "Dark: a file from Word, an agent of the room and the person",
            width: 1280.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: review_of_three,
        },
        AppState {
            name: "review-linked-writer",
            shows: "A room whose page links the file's writer to an account: its name, still from Word",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: review_of_a_linked_writer,
        },
        AppState {
            name: "review-room",
            shows: "A room: a colleague by the name of the account, a guest with the person's name",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: review_of_a_guest,
        },
        AppState {
            name: "review-photos",
            shows: "Photos on the cards: the colleague's, and the initial of one that did not load",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                review_of_a_guest(cx, app);
                settle(cx, app.handle);
                let shown = state(cx, app);
                assert_eq!(shown.photos.keys().collect::<Vec<_>>(), [COLLEAGUE.0]);
                let asked = cx.read_entity(&app.hosted, |hosted, _| hosted.host().photos.clone());
                assert_eq!(asked.len(), 2, "each address once: {asked:?}");
                "the matched author of the file has the photo and stays Imported from Word"
                    .to_owned()
            },
        },
        AppState {
            name: "review-replying",
            shows: "Dark: a colleague writes a reply to the comment, and one to the suggestion",
            width: 1280.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: |cx, app| {
                review_of_a_guest(cx, app);
                let comment = state(cx, app).review.threads[0].comment.id.clone();
                colleague_replies(cx, app, &comment);
                let replying = state(cx, app).replying;
                assert_eq!(replying.len(), 1);
                assert_eq!(replying[0].comment, comment);
                "the comment's card names the colleague".to_owned()
            },
        },
        AppState {
            name: "review-undo-accept",
            shows: "After Accept: the undo toast at the bottom left, above the word count",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                review_of_three(cx, app);
                let change = state(cx, app).review.changes[0].shown;
                run(
                    cx,
                    app,
                    EditorCommand::AcceptChange(change, ChangeScope::Text),
                );
                assert_eq!(state(cx, app).review.changes.len(), 3);
                "the change is in the text, and Undo stands beside the words".to_owned()
            },
        },
        AppState {
            name: "review-undo-resolve",
            shows: "Dark: after the last comment is resolved, the undo toast in the corner",
            width: 1280.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: |cx, app| {
                resolve_the_comment(cx, app);
                "the panel closed, and Undo brings the comment back".to_owned()
            },
        },
        AppState {
            name: "review-undone",
            shows: "After a click on the toast's Undo: the comment is open again, no toast",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                resolve_the_comment(cx, app);
                run(cx, app, EditorCommand::Undo);
                let shown = state(cx, app);
                assert!(!shown.review.threads[0].resolved);
                assert!(shown.review.shows_panel(shown.view.review_panel));
                "the card is back beside its text".to_owned()
            },
        },
        AppState {
            name: "review-text-deleted",
            shows: "The text of a comment deleted: a closed group below the suggestion's card",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                delete_the_comments_text(cx, app);
                "one comment on deleted text waits at the end".to_owned()
            },
        },
        AppState {
            name: "review-text-deleted-open",
            shows: "Only a comment on deleted text: the panel opened on it, with its line",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                delete_the_comments_text(cx, app);
                run(cx, app, EditorCommand::AcceptAllChanges(None));
                let shown = state(cx, app);
                assert!(!shown.review.has_open());
                assert!(!shown.review.shows_panel(shown.view.review_panel));
                run(cx, app, EditorCommand::ToggleReviewPanel);
                "the card says that its text was deleted, with Resolve".to_owned()
            },
        },
        AppState {
            name: "review-text-undeleted",
            shows: "The deletion undone: the comment's card is beside its text again",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                delete_the_comments_text(cx, app);
                run(cx, app, EditorCommand::Undo);
                let review = state(cx, app).review;
                assert!(!review.text_deleted(&review.threads[0]));
                let caret = offset(5, "Read");
                select(cx, app, caret, caret);
                assert_highlighted(cx, app, PERSON, "goals of the next quarter");
                "the highlight and the card are back".to_owned()
            },
        },
        AppState {
            name: "review-simple-markup",
            shows: "Simple Markup: the final text with a bar beside each changed line",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| final_text(cx, app, MarkupDisplay::Simple),
        },
        AppState {
            name: "review-no-markup",
            shows: "No Markup: the final text alone, and the cards still wait",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| final_text(cx, app, MarkupDisplay::None),
        },
        AppState {
            name: "review-reply",
            shows: "A suggestion's card with a reply, open for another one",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                review_of_three(cx, app);
                let changes = &state(cx, app).review.changes;
                // The Replace card holds the file's deletion and its insertion.
                let (deleted, inserted) = (changes[2].shown, changes[3].shown);
                let change = EditRange::new(deleted.start, inserted.end);
                let reply = EditorCommand::ReplyToChange {
                    change,
                    text: "Weekly is fine for the small team.".to_owned(),
                    date: Some("2026-12-29T11:12:13Z".to_owned()),
                };
                run(cx, app, reply);
                click(cx, app.handle, 1130.0, 612.0);
                let selected = state(cx, app).find_seed;
                assert_eq!(selected.as_deref(), Some("weekmonth"), "the card opened");
                "the reply is on the card of the suggestion, with a field for more".to_owned()
            },
        },
        AppState {
            name: "review-formatting",
            shows: "Suggested formatting: each card names what it changes",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: suggest_formatting,
        },
        AppState {
            name: "review-one-author",
            shows: "The cards of one author alone, whom Accept all and Reject all take",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                review_of_three(cx, app);
                cx.update_window(app.handle, |_, window, cx| {
                    app.shell.update(cx, |shell, cx| {
                        shell.show_author(Some(WRITER.to_owned()), window, cx);
                    });
                })
                .expect("the window is open");
                "the head names the author, and the others' cards are away".to_owned()
            },
        },
        AppState {
            name: "review-all-accepted",
            shows: "After Accept all: no change and no card is left, the comment is resolved",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                review_of_three(cx, app);
                run(cx, app, EditorCommand::AcceptAllChanges(None));
                let comment = state(cx, app).review.threads[0].comment.id.clone();
                let resolve = EditorCommand::ResolveComment {
                    comment,
                    resolved: true,
                };
                run(cx, app, resolve);
                let shown = state(cx, app);
                assert!(shown.review.changes.is_empty());
                assert!(!shown.review.shows_panel(shown.view.review_panel));
                "the panel closed with the last open card".to_owned()
            },
        },
        AppState {
            name: "header-open",
            shows: "A double click in the top margin: the header open, with its dashed lines, \
                    tags and options, the body under a veil",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                open_the_header(cx, app);
                let off = state(cx, app).turned_off;
                assert!(off.contains(&EditorCommand::InsertFootnote));
                assert!(off.contains(&EditorCommand::InsertPageBreak));
                "the caret is in the header; notes and breaks are off".to_owned()
            },
        },
        AppState {
            name: "header-open-dark",
            shows: "The open header in the dark theme: its tag and options in the design \
                    system's dark colors, its dashed line on the page's white",
            width: 1280.0,
            theme: ThemeMode::Dark,
            embedded: false,
            act: |cx, app| {
                open_the_header(cx, app);
                assert!(matches!(active_story(cx, app), StoryKey::Header(_)));
                "the caret is in the header".to_owned()
            },
        },
        AppState {
            name: "header-closed",
            shows: "After Close: the caret in the body, the header and the footer under a veil",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                open_the_header(cx, app);
                run(cx, app, EditorCommand::LeaveStory);
                assert_eq!(active_story(cx, app), StoryKey::Body);
                assert!(state(cx, app).turned_off.is_empty());
                "the caret is back in the body, and every command is on".to_owned()
            },
        },
        AppState {
            name: "footnote-open",
            shows: "A double click on a reference: the caret in its footnote, typing there",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                open_the_note(cx, app);
                caret_to_story_end(cx, app);
                run(cx, app, typed(" Ask the team."));
                let off = state(cx, app).turned_off;
                assert!(off.contains(&EditorCommand::InsertFootnote));
                "the caret is in the note, and a note in it is off".to_owned()
            },
        },
        AppState {
            name: "text-box-open",
            shows: "A click in a text box: the caret in its words",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                open_storied_file(cx, app);
                let story = TextStory::TextBox { page: 0, number: 0 };
                let (x, y) = story_point(cx, app, story, (BOX_TEXT, 3));
                click(cx, app.handle, x, y);
                settle(cx, app.handle);
                assert!(
                    matches!(active_story(cx, app), StoryKey::TextBox(_)),
                    "the caret is in the box"
                );
                "the caret is in the text box".to_owned()
            },
        },
        AppState {
            name: "review-in-footnote",
            shows: "A suggestion in a footnote: its card in the review panel",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                suggest_in_the_note(cx, app);
                let shown = state(cx, app);
                assert_eq!(
                    shown.review.changes.len(),
                    1,
                    "the note's change has a card"
                );
                assert!(shown.review.shows_panel(shown.view.review_panel));
                "one card, of the change in the note".to_owned()
            },
        },
        AppState {
            name: "review-in-footnote-accepted",
            shows: "After Accept all: the note keeps the words, and no card is left",
            width: 1280.0,
            theme: ThemeMode::Light,
            embedded: false,
            act: |cx, app| {
                suggest_in_the_note(cx, app);
                run(cx, app, EditorCommand::AcceptAllChanges(None));
                let shown = state(cx, app);
                assert!(shown.review.changes.is_empty(), "no change is left");
                "the change in the note is accepted".to_owned()
            },
        },
    ]
}

/// The writer of the file that the scenes of the review open.
const WRITER: &str = "Grace Hopper";

/// The name of the account that the page links to [`WRITER`].
const LINKED_WRITER: &str = "Grace B. Hopper";

/// The agent of the room in the scenes of the review.
const AGENT: &str = "Claude";

/// The account of the person in the scenes of a room.
const PERSON_ID: &str = "user-ada";

/// The account of another person of the room, and their name in the app.
const COLLEAGUE: (&str, &str) = ("user-kat", "Katherine Johnson");

/// The address of the colleague's photo.
const COLLEAGUE_PHOTO: &str = "https://example.com/kat.jpg";

/// The RGBA pixels of the colleague's photo: a drawn head and shoulders before a blue wall.
fn portrait() -> Vec<u8> {
    let side = f64::from(PHOTO_SIDE);
    let within = |x: f64, y: f64, (cx, cy, rx, ry): (f64, f64, f64, f64)| {
        ((x / side - cx) / rx).powi(2) + ((y / side - cy) / ry).powi(2) < 1.0
    };
    let picture = RgbaImage::from_fn(PHOTO_SIDE, PHOTO_SIDE, |x, y| {
        let (x, y) = (f64::from(x), f64::from(y));
        let color = if within(x, y, (0.5, 0.42, 0.17, 0.22)) {
            [0xc6, 0x8a, 0x62]
        } else if within(x, y, (0.5, 0.36, 0.24, 0.28)) {
            [0x3b, 0x26, 0x1c]
        } else if within(x, y, (0.5, 1.0, 0.42, 0.34)) {
            [0xd8, 0x4b, 0x3c]
        } else {
            [0x8f, 0xc1, 0xe3]
        };
        let [red, green, blue] = color;
        image::Rgba([red, green, blue, 255])
    });
    picture.into_raw()
}

/// Shows the presence of the colleague of the room, who writes a reply to the comment `comment`.
fn colleague_replies(cx: &mut HeadlessAppContext, app: &OpenApp, comment: &str) {
    cx.update_window(app.handle, |_, _, cx| {
        app.view.update(cx, |view, cx| {
            let presence = Presence {
                session_id: "session-kat".to_owned(),
                actor_id: COLLEAGUE.0.to_owned(),
                display_name: COLLEAGUE.1.to_owned(),
                email: None,
                avatar_url: Some(COLLEAGUE_PHOTO.to_owned()),
                on_behalf_of: None,
                color_rgb: 0x0000_7a5a,
                role: Role::Commenter,
                kind: ActorKind::Person,
                selection: None,
                view_top: None,
                view_top_cursor: None,
                replying_comment_id: view.doc().shared_comment_id(comment),
                inactive_ms: 0.0,
            };
            view.set_remote_presences(vec![presence], true, cx);
        });
    })
    .expect("the window is open");
    settle(cx, app.handle);
}

/// Deletes the text of the comment of [`comment`], with a suggestion beside it.
fn delete_the_comments_text(cx: &mut HeadlessAppContext, app: &OpenApp) {
    suggest(cx, app);
    comment(cx, app);
    select_goals(cx, app);
    run(cx, app, EditorCommand::DeleteBackward);
    let shown = state(cx, app);
    assert!(shown.review.text_deleted(&shown.review.threads[0]));
    assert!(shown.review.shows_panel(shown.view.review_panel));
    assert_eq!(highlight(cx, app, PERSON), None, "no highlight");
}

/// Another copy of the live room of `state`, that of `name` with the attribution `who`.
fn room_copy(state: &[u8], (name, who): (&str, Attribution)) -> CollabHost<SourceDocument> {
    let shared = CollabDoc::load(state).expect("the room's document reads");
    let mut options = f_office::Options::default();
    options.markup_mode = f_office::MarkupMode::InlineMarkup;
    let base = shared.base_docx().expect("the room holds its file");
    let source = f_office::PreparedDocument::open(&base, &options)
        .and_then(|prepared| prepared.source_document())
        .expect("the file reads");
    let (mut copy, _) = CollabHost::join(source, shared).expect("the copy joins");
    copy.set_revision_author(Some(name.to_owned()));
    copy.set_attribution(who);
    copy.set_clock(|| Some("2026-12-30T09:00:00Z".to_owned()));
    copy.set_own_tracking(true);
    copy
}

/// The update of the copy `copy` that suggests `word` before `before` in the body.
fn suggested(copy: &mut CollabHost<SourceDocument>, before: &str, word: &str) -> Vec<u8> {
    let paragraph = copy.source().paragraphs()[1];
    let text = PARAGRAPHS[1].find(before).expect("the text is there");
    let at = EditPosition::new(paragraph, text, Affinity::After);
    let edit = Edit::ReplaceText {
        range: EditRange::caret(at),
        text: word.to_owned(),
    };
    SourceHost::apply(copy, &[edit], None, HistoryMode::New).expect("the copy takes the word");
    let update = copy.take_update().expect("the copy follows");
    update.expect("the copy made operations")
}

/// Opens the file of [`reviewed_docx`] in a live room, where each of `others` suggests a word at
/// its place, and the person suggests one too.
fn open_room(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    others: Vec<((&str, Attribution), &str, &str)>,
) {
    let shared = CollabDoc::from_docx(&reviewed_docx()).expect("the file is shared");
    let state = shared
        .export_snapshot()
        .expect("the room's document writes");
    let updates: Vec<Vec<u8>> = others
        .into_iter()
        .map(|(who, before, word)| suggested(&mut room_copy(&state, who), before, word))
        .collect();
    let doc = DocSession::open_room(app.fonts.clone(), app.face_count, &state, Some(0))
        .expect("the room opens");
    replace_file(cx, app, doc);
    cx.update_window(app.handle, |_, _, cx| {
        app.view.update(cx, |view, cx| {
            for update in &updates {
                view.apply_room_update(update, cx)
                    .expect("the room's update fits");
            }
        });
    })
    .expect("the window is open");
    // The word stands before the file's own suggestion.
    run(
        cx,
        app,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    let start = PARAGRAPHS[1].find("sets").expect("the text is there");
    cx.update_window(app.handle, |_, _, cx| {
        app.view.update(cx, |view, cx| {
            let paragraph = view.session().source().paragraphs()[1];
            let at = EditPosition::new(paragraph, start, Affinity::After);
            for command in [
                EditorCommand::SetSelection(Selection::new(at, at)),
                typed("clearly "),
            ] {
                view.dispatch(command, cx).expect("the command runs");
            }
        });
    })
    .expect("the window is open");
    run(cx, app, EditorCommand::SetEditingMode(EditingMode::Editing));
}

/// Names the accounts of the room, as the page answers the editor.
fn name_accounts(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let missing = "https://example.com/missing.jpg";
    let people = [
        ((PERSON_ID, PERSON), missing, Vec::new()),
        (COLLEAGUE, COLLEAGUE_PHOTO, vec![WRITER.to_owned()]),
    ];
    let people = people.map(|((id, name), photo, imported_authors)| Collaborator {
        user_id: id.to_owned(),
        display_name: name.to_owned(),
        avatar_url: Some(photo.to_owned()),
        email: None,
        is_agent: false,
        imported_authors,
    });
    set_collaborators(cx, app, people.to_vec());
}

/// Gives the editor the accounts `people`, as the page answers it.
fn set_collaborators(cx: &mut HeadlessAppContext, app: &OpenApp, people: Vec<Collaborator>) {
    cx.update_window(app.handle, |_, _, cx| {
        app.hosted.update(cx, |hosted, cx| {
            hosted.set_collaborators(people, cx);
        });
    })
    .expect("the window is open");
}

/// The accounts that the editor asked its host to name so far.
fn asked(cx: &mut HeadlessAppContext, app: &OpenApp) -> Vec<String> {
    cx.read_entity(&app.hosted, |hosted, _| hosted.host().asked.clone())
}

/// The hints of the imported authors that the editor asked its host to link so far.
fn asked_authors(cx: &mut HeadlessAppContext, app: &OpenApp) -> Vec<String> {
    cx.read_entity(&app.hosted, |hosted, _| hosted.host().asked_authors.clone())
}

/// Opens the room of [`review_of_three`], whose page then links the file's writer to an account
/// of its own by the writer's name: the writer's cards show the account's name and stay imported.
fn review_of_a_linked_writer(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    review_of_three(cx, app);
    assert_eq!(
        asked_authors(cx, app),
        [WRITER],
        "the page links the file's writer"
    );
    let mut grace = Collaborator {
        user_id: "user-grace".to_owned(),
        display_name: LINKED_WRITER.to_owned(),
        avatar_url: None,
        email: Some("grace@example.com".to_owned()),
        is_agent: false,
        imported_authors: vec![WRITER.to_owned()],
    };
    let mut people = vec![grace.clone()];
    people.extend([(PERSON_ID, PERSON), COLLEAGUE].map(|(id, name)| {
        grace.user_id = id.to_owned();
        grace.display_name = name.to_owned();
        grace.email = None;
        grace.imported_authors = Vec::new();
        grace.clone()
    }));
    set_collaborators(cx, app, people);
    let review = state(cx, app).review;
    assert!(
        review.imported_authors().contains(&WRITER),
        "the writer stays imported"
    );
    assert_eq!(asked_authors(cx, app), [WRITER], "each once");
    "the file's writer shows the name of the linked account and stays imported from Word".to_owned()
}

/// Opens the file of [`reviewed_docx`] in a live room with an agent of the person, and lets the
/// agent and the person suggest a word each.
fn review_of_three(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let agent = (AGENT, Attribution::agent(PERSON_ID, "connector-1"));
    open_room(cx, app, vec![(agent, "owner", "accountable ")]);
    assert_eq!(asked(cx, app), [PERSON_ID]);
    name_accounts(cx, app);
    let review = state(cx, app).review;
    assert_eq!(review.changes.len(), 4, "{:?}", review.changes);
    assert_eq!(review.authors.len(), 3, "{:?}", review.authors);
    let colors: Vec<u32> = [WRITER, AGENT, PERSON]
        .map(|author| review.color(author).expect("the pages color the author"))
        .to_vec();
    assert!(colors[0] != colors[1] && colors[1] != colors[2]);
    assert!(review.file_authors.contains(WRITER));
    assert!(!review.file_authors.contains(PERSON));
    "three authors in three colors, each with the mark of its origin".to_owned()
}

/// Opens the file of [`reviewed_docx`] in a live room where a colleague suggests a word, under an
/// old name, and a guest suggests one under the person's name: only the colleague is verified, by
/// the name of their account.
fn review_of_a_guest(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let colleague = ("K. Coleman", Attribution::user(COLLEAGUE.0));
    let guest = (PERSON, Attribution::unverified());
    open_room(
        cx,
        app,
        vec![
            (colleague, "owner", "accountable "),
            (guest, "date", "fixed "),
        ],
    );
    assert_eq!(asked(cx, app), [COLLEAGUE.0, PERSON_ID], "each once");
    name_accounts(cx, app);
    let review = state(cx, app).review;
    let of = |text: &str| {
        let index = review.changes.iter().position(|change| change.text == text);
        review.signed.changes[index.expect("the change is there")].clone()
    };
    assert_eq!(of("clearly "), Some(Attribution::user(PERSON_ID)));
    assert_eq!(of("accountable "), Some(Attribution::user(COLLEAGUE.0)));
    assert_eq!(of("fixed "), Some(Attribution::unverified()));
    assert_eq!(of("month"), Some(Attribution::unverified()));
    "the guest with the person's name has no mark".to_owned()
}

/// Shows the final text of the file of [`review_of_three`] in `display`.
fn final_text(cx: &mut HeadlessAppContext, app: &OpenApp, display: MarkupDisplay) -> String {
    review_of_three(cx, app);
    run(cx, app, EditorCommand::SetMarkupDisplay(display));
    let shown = state(cx, app);
    assert_eq!(shown.view.markup_display, display);
    assert_eq!(shown.review.changes.len(), 4, "the cards stay");
    let text = cx.read_entity(&app.view, |view, _| {
        view.session().source().plain_text(None)
    });
    assert!(text.contains("reads the plan every month."), "{text}");
    assert!(!text.contains("week"), "{text}");
    "the text reads as if every change were accepted".to_owned()
}

/// The person who comments and suggests in the scenes of the review.
const PERSON: &str = "Ada Lovelace";

/// Replaces "every week" in the body by "every month" as a suggestion of the person.
fn suggest(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let mode = EditorCommand::SetEditingMode;
    run(cx, app, mode(EditingMode::Suggesting));
    let start = offset(1, "week");
    select(cx, app, start, start + "week".len());
    run(cx, app, typed("month"));
    run(cx, app, mode(EditingMode::Editing));
}

/// Makes words of the body bold and larger and centers it, turns a bullet into a heading, and
/// suggests a word, each as a suggestion of the person.
fn suggest_formatting(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    suggest(cx, app);
    run(
        cx,
        app,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    let start = offset(1, "goals");
    select(cx, app, start, start + "goals".len());
    run(cx, app, EditorCommand::ToggleBold);
    run(cx, app, EditorCommand::SetFontSize(32));
    run(cx, app, EditorCommand::Align(Alignment::Center));
    let start = offset(1, "owner");
    select(cx, app, start, start + "owner".len());
    run(cx, app, EditorCommand::ToggleItalic);
    let words: Vec<usize> = state(cx, app)
        .review
        .changes
        .iter()
        .map(|change| change.formats.len())
        .collect();
    assert_eq!(
        words,
        [1, 2, 1, 0, 0],
        "center, bold and size, italic, text"
    );
    "each card names its change".to_owned()
}

/// Comments on "goals of the next quarter" in the body as the person.
fn comment(cx: &mut HeadlessAppContext, app: &OpenApp) {
    select_goals(cx, app);
    let add = EditorCommand::AddComment {
        text: "Which goals come first?".to_owned(),
        date: Some("2026-12-29T10:11:12Z".to_owned()),
    };
    run(cx, app, add);
    let refusal = cx.read_entity(&app.view, |view, _| {
        view.session()
            .last_refusal()
            .map(|refusal| format!("{refusal:?}"))
    });
    assert_eq!(refusal, None, "the document takes the comment");
    // The caret stands in the text where it is placed, also in the paragraph with the marks.
    let caret = |cx: &mut HeadlessAppContext, at: usize| {
        select(cx, app, at, at);
        cx.read_entity(&app.view, |view, _| view.viewport().caret_box())
            .expect("the caret shows")
    };
    let (sets, start) = (offset(1, "sets"), offset(1, "This plan"));
    let (inside, before) = (caret(cx, sets), caret(cx, start));
    assert_eq!(inside.top, before.top, "both places are on one line");
    assert!(before.left < inside.left, "{before:?} {inside:?}");
    let review = state(cx, app).review;
    assert_eq!(review.threads.len(), 1, "the comment is in the document");
    assert!(review.has_open());
}

/// The document with another person's comment and suggested replacement, as a file.
fn reviewed_docx() -> Vec<u8> {
    let mut writer = EditorSession::from_docx_bytes(&document()).expect("the file opens");
    writer.set_revision_author(Some(WRITER.to_owned()));
    let paragraph = writer.source().paragraphs()[1];
    let select = |writer: &mut EditorSession, text: &str| {
        let start = PARAGRAPHS[1].find(text).expect("the text is there");
        let at = |offset| EditPosition::new(paragraph, offset, Affinity::After);
        let words = Selection::new(at(start), at(start + text.len()));
        let select = EditorCommand::SetSelection(words);
        writer.dispatch(select).expect("the selection moves");
    };
    select(&mut writer, "goals of the next quarter");
    let comment = EditorCommand::AddComment {
        text: "Which goals come first?".to_owned(),
        date: Some("2026-12-29T10:11:12Z".to_owned()),
    };
    writer.dispatch(comment).expect("the comment goes in");
    let suggest = EditorCommand::SetEditingMode(EditingMode::Suggesting);
    writer.dispatch(suggest).expect("the mode changes");
    select(&mut writer, "week");
    writer.dispatch(typed("month")).expect("the text goes in");
    writer.to_docx_bytes().expect("the file writes")
}

/// The header's text of the scenes of the stories.
const HEADER_TEXT: &str = "Quarterly plan, draft";

/// The footer's text of the scenes of the stories.
const FOOTER_TEXT: &str = "Team plan, December";

/// The footnote's text of the scenes of the stories.
const NOTE_TEXT: &str = "The goals come from the last review.";

/// The text box's text of the scenes of the stories.
const BOX_TEXT: &str = "Words in a box";

/// The file of the sheet with a footnote after "quarter", a text box at the end of the first
/// item, a header and a footer, each with a text of its own.
fn storied_docx() -> Vec<u8> {
    let mut writer = EditorSession::from_docx_bytes(&document()).expect("the file opens");
    let run = |writer: &mut EditorSession, command: EditorCommand| {
        writer
            .dispatch(command)
            .unwrap_or_else(|refusal| panic!("the session runs the command: {refusal}"));
    };
    let [_, body, first, ..] = writer.source().paragraphs()[..] else {
        panic!("the file has its paragraphs");
    };
    let quarter = PARAGRAPHS[1].find("quarter").expect("the text is there") + "quarter".len();
    let at = EditPosition::new(body, quarter, Affinity::After);
    run(
        &mut writer,
        EditorCommand::SetSelection(Selection::caret(at)),
    );
    run(&mut writer, EditorCommand::InsertFootnote);
    run(&mut writer, typed(NOTE_TEXT));
    run(&mut writer, EditorCommand::LeaveStory);
    let at = EditPosition::new(first, PARAGRAPHS[2].len(), Affinity::After);
    let edit = Edit::InsertObject {
        at,
        xml: text_box(BOX_TEXT),
        files: Vec::new(),
    };
    SourceHost::apply(writer.host_mut(), &[edit], None, HistoryMode::New).expect("the box goes in");
    for (insert, text) in [
        (
            EditorCommand::InsertHeader(HeaderPages::Default),
            HEADER_TEXT,
        ),
        (
            EditorCommand::InsertFooter(HeaderPages::Default),
            FOOTER_TEXT,
        ),
    ] {
        run(&mut writer, insert);
        run(&mut writer, typed(text));
        run(&mut writer, EditorCommand::LeaveStory);
    }
    writer.to_docx_bytes().expect("the file writes")
}

/// Opens the file of [`storied_docx`] in place of the open one, as the hosts do.
fn open_storied_file(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let docx = storied_docx();
    let doc = DocSession::open_docx_bytes(app.fonts.clone(), app.face_count, &docx, Some(0))
        .expect("the file opens");
    replace_file(cx, app, doc);
    settle(cx, app.handle);
}

/// The window point `(x, y)` points from the first page's top left corner, or from its bottom
/// left corner `-y` points up for a negative `y`.
fn on_first_page(cx: &mut HeadlessAppContext, app: &OpenApp, (x, y): (f64, f64)) -> (f32, f32) {
    settle(cx, app.handle);
    cx.read_entity(&app.view, |view, _| {
        let viewport = view.viewport();
        let page = viewport.page_box(0).expect("the first page shows");
        let unit = Rect {
            left: 0.0,
            top: 0.0,
            width: 1.0,
            height: 1.0,
        };
        let scale = viewport
            .page_rect_in_viewport(0, unit)
            .expect("the first page shows")
            .height;
        let origin = view.canvas_bounds().origin;
        let top = if y < 0.0 { page.bottom() } else { page.top };
        (
            f32::from(origin.x) + (page.left + x * scale) as f32,
            f32::from(origin.y) + (top + y * scale) as f32,
        )
    })
}

/// A double click of the main button at (`x`, `y`) in the window, as the platform counts its
/// two presses.
fn double_click(cx: &mut HeadlessAppContext, handle: AnyWindowHandle, (x, y): (f32, f32)) {
    let position = point(px(x), px(y));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        for click_count in 1..=2 {
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count,
                first_mouse: false,
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count,
            };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        }
    })
    .expect("the window takes the clicks");
    settle(cx, handle);
}

/// The story of the caret.
fn active_story(cx: &mut HeadlessAppContext, app: &OpenApp) -> StoryKey {
    cx.read_entity(&app.view, |view, _| view.session().active_story())
}

/// Opens the header of the file of [`storied_docx`] with a double click in the first page's top
/// margin, as in Word.
fn open_the_header(cx: &mut HeadlessAppContext, app: &OpenApp) {
    open_storied_file(cx, app);
    let at = on_first_page(cx, app, (300.0, 40.0));
    double_click(cx, app.handle, at);
    assert!(
        matches!(active_story(cx, app), StoryKey::Header(_)),
        "the caret is in the header"
    );
}

/// The window point in the middle of the character of the pages' text `story` that starts
/// `at` bytes into its first paragraph that holds `text`.
fn story_point(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    story: TextStory,
    (text, at): (&str, usize),
) -> (f32, f32) {
    settle(cx, app.handle);
    cx.read_entity(&app.view, |view, _| {
        let paragraphs = view.doc().story_text(story);
        let (paragraph, start) = paragraphs
            .iter()
            .enumerate()
            .find_map(|(index, shown)| Some((index, shown.text.find(text)?)))
            .unwrap_or_else(|| panic!("the pages show {text:?}"));
        let start = start + at;
        let shown = &paragraphs[paragraph].text;
        let end = start + shown[start..].chars().next().map_or(0, char::len_utf8);
        let place = |offset: usize| TextPlace {
            story,
            at: StoryOffset {
                paragraph,
                offset: u32::try_from(offset).expect("a short paragraph"),
            },
            line_end: false,
        };
        let range = TextRange::between(place(start), place(end)).expect("one story");
        let found = *view
            .viewport()
            .range_boxes(range)
            .first()
            .expect("the character lies on a page near the viewport");
        let origin = view.canvas_bounds().origin;
        (
            f32::from(origin.x) + (found.left + found.width / 2.0) as f32,
            f32::from(origin.y) + (found.top + found.height / 2.0) as f32,
        )
    })
}

/// Opens the footnote of the file of [`storied_docx`] with a double click on its reference.
fn open_the_note(cx: &mut HeadlessAppContext, app: &OpenApp) {
    open_storied_file(cx, app);
    let reference = story_point(cx, app, TextStory::Body, ("quarter1", "quarter".len()));
    double_click(cx, app.handle, reference);
    assert!(
        matches!(active_story(cx, app), StoryKey::Footnote(_)),
        "the caret is in the note"
    );
}

/// Puts the caret at the end of its story.
fn caret_to_story_end(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let end = cx.read_entity(&app.view, |view, _| {
        let session = view.session();
        let range = session.source().story_range(session.active_story());
        range.expect("the caret's story has its text").end
    });
    run(cx, app, EditorCommand::SetSelection(Selection::caret(end)));
}

/// Opens the footnote as [`open_the_note`] does and suggests words at its end.
fn suggest_in_the_note(cx: &mut HeadlessAppContext, app: &OpenApp) {
    open_the_note(cx, app);
    caret_to_story_end(cx, app);
    run(
        cx,
        app,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    run(cx, app, typed(" Ask the team."));
    run(cx, app, EditorCommand::SetEditingMode(EditingMode::Editing));
}

/// Opens the file of [`reviewed_docx`] in place of the open one, as the hosts do.
fn open_reviewed_file(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let docx = reviewed_docx();
    let doc = DocSession::open_docx_bytes(app.fonts.clone(), app.face_count, &docx, Some(0))
        .expect("the file opens");
    replace_file(cx, app, doc);
}

/// Puts `doc` in place of the open file, as the hosts do.
fn replace_file(cx: &mut HeadlessAppContext, app: &OpenApp, doc: DocSession) {
    cx.update_window(app.handle, |_, _, cx| {
        app.hosted.update(cx, |hosted, cx| {
            hosted.replace_document(doc, Replacement::AnotherFile, 0.0, cx);
        });
    })
    .expect("the window is open");
}

/// Comments as [`comment`] does and resolves the thread.
fn resolve_the_comment(cx: &mut HeadlessAppContext, app: &OpenApp) {
    comment(cx, app);
    resolve(cx, app);
}

/// Resolves the document's only comment.
fn resolve(cx: &mut HeadlessAppContext, app: &OpenApp) {
    let comment = state(cx, app).review.threads[0].comment.id.clone();
    let resolve = EditorCommand::ResolveComment {
        comment,
        resolved: true,
    };
    run(cx, app, resolve);
    let shown = state(cx, app);
    assert!(shown.review.threads[0].resolved);
    assert!(!shown.review.shows_panel(shown.view.review_panel));
}

/// The box in the picture of the pixels that have the fill of a comment of `author`, as its left,
/// top, right and bottom; none when no pixel has it.
fn highlight(
    cx: &mut HeadlessAppContext,
    app: &OpenApp,
    author: &str,
) -> Option<(u32, u32, u32, u32)> {
    let fill = cx.read_entity(&app.view, |view, _| view.doc().comment_fill(author));
    let [_, fill @ ..] = fill.to_be_bytes();
    settle(cx, app.handle);
    let picture = cx.capture_screenshot(app.handle).expect("a picture");
    picture
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[..3] == fill)
        .map(|(x, y, _)| (x, y, x, y))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// Checks that the picture has the highlight of a comment of `author` on one line, about as wide
/// as `words` are at the size of the body's text.
fn assert_highlighted(cx: &mut HeadlessAppContext, app: &OpenApp, author: &str, words: &str) {
    let found = highlight(cx, app, author);
    let (left, top, right, bottom) = found.expect("the comment's text has its highlight");
    let (width, height) = (right - left, bottom - top);
    let least = u32::try_from(words.len()).expect("a few words") * 4;
    assert!(
        (least..least * 3).contains(&width) && (8..40).contains(&height),
        "{words:?} takes {width} by {height} pixels"
    );
}

/// Where the first page stands in the viewport.
fn page_place(cx: &mut HeadlessAppContext, app: &OpenApp) -> Rect {
    settle(cx, app.handle);
    cx.read_entity(&app.view, |view, _| {
        view.viewport().page_box(0).expect("the first page shows")
    })
}

/// Checks that the ruler that the chrome drew last starts at the page's left edge.
fn assert_ruler_over_page(cx: &mut HeadlessAppContext, app: &OpenApp, name: &str) {
    let page = cx.read_entity(&app.view, |view, _| view.viewport().page_box(0));
    let page = page.expect("the first page shows").left;
    let ruler = cx.read_entity(&app.shell, |shell, _| {
        shell.drawn_ruler().expect("a frame").page_left
    });
    let apart = (page - f64::from(ruler)).abs();
    assert!(
        apart < 1.0,
        "{name}: the page at {page}, the ruler at {ruler}"
    );
}

/// Selects "goals of the next quarter" in the body.
fn select_goals(cx: &mut HeadlessAppContext, app: &OpenApp) -> String {
    let start = offset(1, "goals");
    let end = start + "goals of the next quarter".len();
    select(cx, app, start, end);
    let words = state(cx, app).words;
    let selected = words.selection.map(|count| count.words);
    assert_eq!(selected, Some(5), "five words are selected");
    format!(
        "{} of {} words selected",
        selected.unwrap_or_default(),
        words.document.words
    )
}

/// The system's open fonts, for the pages.
fn page_fonts() -> PageFonts {
    let (fonts, face_count) = load_test_fonts();
    assert!(face_count > 0, "the pages need the system's open fonts");
    let families = font_families(&fonts);
    PageFonts {
        fonts,
        face_count,
        families,
    }
}

/// Opens the app's window of the state's width on `docx`, as the app does, in the state's theme,
/// and without the chrome's header for an embedded state.
fn open_app(
    cx: &mut HeadlessAppContext,
    fonts: &PageFonts,
    docx: &[u8],
    app_state: &AppState,
) -> OpenApp {
    let (width, theme) = (app_state.width, app_state.theme);
    let mut chrome = ChromeConfig::full();
    chrome.header = !app_state.embedded;
    let (doc, viewport) = open_document(docx, fonts.fonts.clone(), fonts.face_count)
        .expect("the app opens the document");
    let families = fonts.families.clone();
    let slot: Rc<RefCell<Option<Entity<HostedView<SheetHost>>>>> = Rc::default();
    let kept = slot.clone();
    let window: WindowHandle<EditorShell> = cx
        .open_window(size(px(width), px(HEIGHT)), move |window, cx| {
            let host = SheetHost {
                chrome,
                asked: Vec::new(),
                asked_authors: Vec::new(),
                photos: Vec::new(),
            };
            let hosted = hosted_view(doc, viewport, host, families, window, cx);
            *kept.borrow_mut() = Some(hosted.clone());
            cx.new(|cx| EditorShell::new(hosted, window, cx))
        })
        .expect("a headless window opens");
    let handle: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(handle, 1.0);
    let shell = window.entity(cx).expect("the window's view");
    let hosted = slot
        .borrow()
        .clone()
        .expect("the window made the hosted view");
    let view = cx.read_entity(&hosted, |hosted, _| hosted.view().clone());
    let app = OpenApp {
        handle,
        shell,
        view,
        hosted,
        fonts: fonts.fonts.clone(),
        face_count: fonts.face_count,
    };
    settle(cx, handle);
    run(cx, &app, EditorCommand::SetTheme(theme));
    app
}

/// Runs the window's tasks, then draws a frame after them: the first frame gives the viewport
/// its size, and the frame after it places and draws the pages.
fn settle(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(handle, |_, window, _| window.refresh())
        .expect("the window is open");
    cx.run_until_parked();
}

/// What the chrome shows.
fn state(cx: &mut HeadlessAppContext, app: &OpenApp) -> ChromeState {
    cx.read_entity(&app.shell, |shell, cx| shell.state(cx))
}

/// Runs an editor command as a menu item or a key does.
fn run(cx: &mut HeadlessAppContext, app: &OpenApp, command: EditorCommand) {
    let shell = &app.shell;
    cx.update_window(app.handle, |_, window: &mut Window, cx| {
        shell.update(cx, |shell, cx| {
            shell.run(Command::Editor(command), window, cx);
        });
    })
    .expect("the window runs the command");
    settle(cx, app.handle);
}

/// Selects from `anchor` to `focus`, offsets in the body's text, as a press and a drag do.
fn select(cx: &mut HeadlessAppContext, app: &OpenApp, anchor: usize, focus: usize) {
    let view = &app.view;
    cx.update_window(app.handle, |_, _, cx| {
        view.update(cx, |view, cx| view.set_selection(anchor, focus, cx));
    })
    .expect("the window is open");
    settle(cx, app.handle);
}

/// Types `text` into the focused field, one key at a time.
fn type_text(cx: &mut HeadlessAppContext, handle: AnyWindowHandle, text: &'static str) {
    for (start, character) in text.char_indices() {
        let key = text
            .get(start..start + character.len_utf8())
            .expect("a character of the text");
        let keystroke = Keystroke::parse(key).expect("a key of one character");
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        })
        .expect("the window takes the key");
        cx.run_until_parked();
    }
    settle(cx, handle);
}

/// The mean of the red, green and blue values of the band of rows from `top` to `bottom`.
fn brightness(image: &RgbaImage, top: u32, bottom: u32) -> f64 {
    let mut sum = 0u64;
    let mut count = 0u64;
    for y in top..bottom.min(image.height()) {
        for x in 0..image.width() {
            let [r, g, b, _] = image.get_pixel(x, y).0;
            sum += u64::from(r) + u64::from(g) + u64::from(b);
            count += 3;
        }
    }
    sum as f64 / count.max(1) as f64
}

/// The least number of rows of a picture that Word's markup area takes: it is as high as the page,
/// where a shadow or an edge of the chrome has its gray on a few rows only.
const MARKUP_AREA_ROWS: usize = 100;

/// The number of rows that hold a run of 40 pixels of the gray of Word's markup area.
fn markup_area_rows(image: &RgbaImage) -> usize {
    const GRAY: [u8; 3] = [242, 242, 242];
    let row = |y: u32| (0..image.width()).map(move |x| image.get_pixel(x, y).0[..3] == GRAY);
    (0..image.height())
        .filter(|&y| {
            let mut run = 0;
            row(y).any(|gray| {
                run = if gray { run + 1 } else { 0 };
                run == 40
            })
        })
        .count()
}

/// The folder of the pictures and the sheet: Cargo's temporary folder of the tests.
fn folder() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).to_path_buf();
    std::fs::create_dir_all(folder.join("app")).expect("the folder of the pictures");
    folder
}

#[test]
fn the_whole_app_draws_its_states_and_their_contact_sheet() {
    let folder = folder();
    let docx = document();
    let fonts = page_fonts();
    let mut cx = app();
    let mut tiles = Vec::new();
    let mut header_brightness = Vec::new();
    for app_state in states()
        .into_iter()
        .chain(comment_marks::states())
        .chain(on_page::states())
        .chain(on_page::menu_and_dialog_states())
        .chain(objects::states())
        .chain(page_view::states())
        .chain(word_gestures::states())
        .chain(steps::states())
        .chain(tables::states())
    {
        let open = open_app(&mut cx, &fonts, &docx, &app_state);
        let checked = (app_state.act)(&mut cx, &open);
        settle(&mut cx, open.handle);
        assert_ruler_over_page(&mut cx, &open, app_state.name);
        let picture = capture(&mut cx, open.handle);
        let gray = markup_area_rows(&picture);
        assert!(
            gray < MARKUP_AREA_ROWS,
            "{}: the page draws no markup area: {gray} rows",
            app_state.name
        );
        let path = folder.join("app").join(format!("{}.png", app_state.name));
        picture.save(&path).expect("the picture saves");
        if app_state.width == 1600.0 {
            header_brightness.push((app_state.theme, brightness(&picture, 0, 120)));
        }
        tiles.push(Tile::new(
            app_state.name,
            app_state.shows,
            checked,
            &picture,
            path,
        ));
    }
    match header_brightness.as_slice() {
        [(ThemeMode::Light, light), (ThemeMode::Dark, dark)] => {
            assert!(
                dark < light,
                "the dark chrome is darker: {dark} against {light}"
            );
        }
        other => panic!("one light and one dark picture at 1600 pixels: {other:?}"),
    }

    let sheet = ContactSheet::new(tiles);
    let sheet_size = sheet.size();
    let window = cx
        .open_window(sheet_size, move |_, cx| cx.new(|_| sheet))
        .expect("a window for the sheet");
    let handle: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(handle, 1.0);
    // The sheet loads the saved pictures as it draws, and draws again when they are in.
    settle(&mut cx, handle);
    let picture = capture(&mut cx, handle);
    let path = folder.join("app-contact-sheet.png");
    picture.save(&path).expect("the sheet saves");
}
