//! The stories besides the body on the real editor, as Word goes into them: a double click in a
//! page's top or bottom margin opens its header or its footer, made where the page shows none,
//! and a double click in the body or Escape closes it; a double click on a note's reference goes
//! into the note and Go to footnote comes back; a click goes into a text box and Escape out of
//! it; the commands that Word turns off outside the body show off; the review panel lists and
//! decides the tracked changes of every story; and another person's caret in a note of a live
//! room shows on the note.

use std::time::Duration;

use f_office::TextStory;
use f_office_docs_collab::CollabDoc;
use f_office_docx::testing::text_box;
use f_office_editor::contract::{
    Affinity, EditPosition, EditingMode, EditorCommand, HeaderPages, Rect, StoryKey, StoryOffset,
    TextPlace, TextRange, TrackedChange, ZoomLevel,
};
use f_office_editor::doc::{DocSession, load_test_fonts};
use f_office_editor::presence::{ActorKind, Presence, Role, SharedPosition, SharedSelection};
use f_office_editor::view::EditorView;
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};

use crate::support::{
    NamedHost, built, dispatch, open, open_shell, open_shell_of, shown_point, typed, with_body,
};
use crate::window::open_session;

/// The body's text of the test documents.
const BODY: &str = "The body of the page.";

/// A document of [`BODY`] with a header of its own.
fn with_header() -> Vec<u8> {
    built(&[
        typed(BODY),
        EditorCommand::InsertHeader(HeaderPages::Default),
        typed("The header."),
        EditorCommand::LeaveStory,
    ])
}

/// A document of [`BODY`] with a footnote at its end.
fn with_footnote() -> Vec<u8> {
    built(&[
        typed(BODY),
        EditorCommand::InsertFootnote,
        typed("The note."),
        EditorCommand::LeaveStory,
    ])
}

/// The story of the caret.
fn active(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> StoryKey {
    view.read_with(cx, |view, _| view.session().active_story())
}

/// The box of the first page in the window, and the viewport's pixels for one point.
fn first_page(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> (Rect, f64) {
    view.read_with(cx, |view, _| {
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
        let page = Rect {
            left: page.left + f64::from(f32::from(origin.x)),
            top: page.top + f64::from(f32::from(origin.y)),
            ..page
        };
        (page, scale)
    })
}

/// A double click at `(x, y)` points from the first page's top left corner, or for a negative
/// `y` `-y` points above its bottom left corner.
fn double_click_on_first_page(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    (x, y): (f64, f64),
) {
    let (page, scale) = first_page(view, cx);
    let top = if y < 0.0 { page.bottom() } else { page.top };
    let at = point(
        px((page.left + x * scale) as f32),
        px((top + y * scale) as f32),
    );
    double_click(cx, at);
}

/// A double click of the main button at `at`, as the platform counts its two presses, a moment
/// after the last press, so that the viewer core counts no earlier press with it.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.executor().advance_clock(Duration::from_secs(1));
    for click_count in 1..=2 {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
        });
    }
    cx.run_until_parked();
}

/// The tracked changes of every story of the session.
fn changes(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<TrackedChange> {
    view.read_with(cx, |view, _| view.session().tracked_changes_of_stories())
}

/// A double click in the top margin opens the page's header with its dashed line and its tag,
/// a second one in the margin keeps it, and Escape closes it into the body.
#[gpui::test]
fn a_double_click_in_the_top_margin_opens_the_header_and_escape_closes_it(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &with_header());
    let view = &rig.view;
    assert_eq!(active(view, cx), StoryKey::Body);
    assert!(
        cx.debug_bounds("margin-row-0").is_none(),
        "no tag in the body"
    );

    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    assert!(
        cx.debug_bounds("margin-row-0").is_some(),
        "the header's tag"
    );
    assert!(
        cx.debug_bounds("margin-row-1").is_some(),
        "the footer's tag"
    );
    assert!(cx.debug_bounds("margin-options").is_some());

    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));

    // The second double click selected a word of the header, with the mini toolbar over it:
    // Escape takes the mini toolbar away first, and then closes the header.
    let selected = view.read_with(cx, |view, _| !view.session().selection().is_collapsed());
    assert!(selected, "the double click selects a word of the header");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(active(view, cx), StoryKey::Body);
    assert!(cx.debug_bounds("margin-row-0").is_none(), "the tags go");
}

/// A double click in the bottom margin of a page with no footer gives its section one, and a
/// double click in the body closes it.
#[gpui::test]
fn a_double_click_in_an_empty_bottom_margin_makes_a_footer(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &built(&[typed(BODY)]));
    let view = &rig.view;
    // The whole page shows at half its size, its bottom margin with it.
    dispatch(view, cx, EditorCommand::SetZoom(ZoomLevel::Percent(50)));
    let footers = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let source = view.session().source();
            source
                .section_margins()
                .iter()
                .filter(|margin| matches!(margin.story, StoryKey::Footer(_)))
                .count()
        })
    };
    assert_eq!(footers(cx), 0);

    double_click_on_first_page(view, cx, (200.0, -30.0));
    assert!(matches!(active(view, cx), StoryKey::Footer(_)));
    assert_eq!(footers(cx), 1, "the section has a footer");

    double_click_on_first_page(view, cx, (200.0, 200.0));
    assert_eq!(active(view, cx), StoryKey::Body);
}

/// The options beside the open header's tag switch its section's first page and remove the
/// header; Close puts the caret back in the body.
#[gpui::test]
fn the_options_of_an_open_header_switch_and_remove_it(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &with_header());
    let view = &rig.view;
    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    let own_first_page = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let source = view.session().source();
            source
                .start()
                .and_then(|start| source.section_at(start))
                .is_some_and(|section| section.own_first_page)
        })
    };
    assert!(!own_first_page(cx));

    // The section's headers of the pages `pages`.
    let headers = |cx: &mut VisualTestContext, pages: HeaderPages| {
        view.read_with(cx, |view, _| {
            let source = view.session().source();
            source
                .section_margins()
                .iter()
                .filter(|margin| matches!(margin.story, StoryKey::Header(_)))
                .filter(|margin| margin.pages == pages)
                .map(|margin| margin.story)
                .collect::<Vec<_>>()
        })
    };
    let [default] = headers(cx, HeaderPages::Default)[..] else {
        panic!("the section has its header");
    };
    assert_eq!(active(view, cx), default);

    let switch = cx.debug_bounds("margin-first-page").expect("the switch");
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(own_first_page(cx), "the first page has its own header");
    let [first] = headers(cx, HeaderPages::First)[..] else {
        panic!("the first page has a new header");
    };
    assert_eq!(active(view, cx), first, "the caret goes into it");

    let switch = cx.debug_bounds("margin-first-page").expect("the switch");
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!own_first_page(cx), "and again not");
    assert_eq!(active(view, cx), default, "the caret is back in the header");

    let remove = cx.debug_bounds("margin-remove").expect("Remove header");
    cx.simulate_click(remove.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(
        headers(cx, HeaderPages::Default).is_empty(),
        "the header is gone"
    );

    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    let close = cx.debug_bounds("margin-close").expect("Close");
    cx.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(active(view, cx), StoryKey::Body);
}

/// A double click on a footnote's reference goes into the note; its editor page menu then holds
/// Go to footnote, which puts the caret back after the reference.
#[gpui::test]
fn a_double_click_on_a_reference_goes_into_its_note_and_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &with_footnote());
    let reference = shown_point(&view, cx, 0, "1", 0);
    double_click(cx, reference);
    let note = active(&view, cx);
    assert!(matches!(note, StoryKey::Footnote(_)), "{note:?}");
    let after_reference = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let session = view.session();
            let focus = session.selection().focus;
            let before = EditPosition::new(focus.paragraph, focus.offset, Affinity::Before);
            session.source().note_at(before)
        })
    };

    // The note's own number, the first character of the footnotes' text, leads back.
    let number = story_char_point(&view, cx, TextStory::Footnotes, 0);
    double_click(cx, number);
    assert_eq!(active(&view, cx), StoryKey::Body);
    assert_eq!(after_reference(cx), Some(note), "after the reference");

    double_click(cx, reference);
    assert_eq!(active(&view, cx), note);

    let items: Vec<_> = view
        .read_with(cx, |view, _| view.page_menu())
        .into_iter()
        .flatten()
        .map(|(item, _)| item.label())
        .collect();
    assert!(items.contains(&"Go to footnote"), "the menu: {items:?}");
    dispatch(&view, cx, EditorCommand::LeaveStory);
    assert_eq!(active(&view, cx), StoryKey::Body);
    assert_eq!(after_reference(cx), Some(note), "after the reference");
}

/// A note, a comment and a page break need the body: in a header, the session refuses them, and
/// the chrome shows them off.
#[gpui::test]
fn the_commands_that_need_the_body_are_off_in_a_header(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &with_header());
    let view = &rig.view;
    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    let off = |cx: &mut VisualTestContext, command: &EditorCommand| {
        view.read_with(cx, |view, _| view.session().is_turned_off(command))
    };
    assert!(off(cx, &EditorCommand::InsertFootnote));
    assert!(off(cx, &EditorCommand::InsertPageBreak));
    assert!(!off(cx, &typed("x")));
    let stories = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.session().source().stories().len())
    };
    let before = stories(cx);
    let refused = view.update(cx, |view, cx| {
        view.dispatch(EditorCommand::InsertFootnote, cx)
    });
    assert!(refused.is_err(), "the session refuses a note in a header");
    assert_eq!(stories(cx), before);
}

/// A click inside a text box goes into its story and selects no shape, and Escape out of it
/// into the body; a click on the box's frame selects the box as a shape.
#[gpui::test]
fn a_click_in_a_text_box_goes_into_it_and_escape_out(cx: &mut TestAppContext) {
    let paragraph = format!("<w:p><w:r>{}</w:r></w:p>", text_box("Boxed words"));
    let (view, cx) = open(cx, &with_body(&paragraph));
    let inside = story_char_point(&view, cx, TextStory::TextBox { page: 0, number: 0 }, 0);
    cx.simulate_click(inside, Modifiers::none());
    cx.run_until_parked();
    assert!(matches!(active(&view, cx), StoryKey::TextBox(_)));
    assert!(
        view.read_with(cx, |view, _| view.object_on_page())
            .is_none()
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(active(&view, cx), StoryKey::Body);
    // The box stands in its line as the body's first character, whose box is its frame.
    let (origin, frame) = story_char_box(&view, cx, TextStory::Body, 0);
    let on_frame = point(
        origin.x + px((frame.left + 1.0) as f32),
        origin.y + px((frame.top + frame.height / 2.0) as f32),
    );
    cx.simulate_click(on_frame, Modifiers::none());
    cx.run_until_parked();
    let chosen = view.read_with(cx, |view, _| view.object_on_page());
    assert!(chosen.is_some_and(|chosen| chosen.properties.holds_text));
}

/// A suggestion in a footnote has its card in the review panel; a click on the card takes the
/// caret into the note, and Accept keeps the text as an edit.
#[gpui::test]
fn the_review_panel_decides_a_change_in_a_footnote(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell_of(cx, &with_footnote(), NamedHost::default());
    let view = &rig.view;
    let reference = shown_point(view, cx, 0, "1", 0);
    double_click(cx, reference);
    assert!(matches!(active(view, cx), StoryKey::Footnote(_)));
    dispatch(
        view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    cx.simulate_input(" More");
    dispatch(
        view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Editing),
    );
    dispatch(view, cx, EditorCommand::LeaveStory);
    assert_eq!(active(view, cx), StoryKey::Body);
    assert_eq!(changes(view, cx).len(), 1);
    assert!(
        view.read_with(cx, |view, _| view.session().tracked_changes().is_empty()),
        "the body holds no change"
    );

    let card = cx
        .debug_bounds("review-change-0")
        .expect("the change's card");
    cx.simulate_click(card.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(matches!(active(view, cx), StoryKey::Footnote(_)));

    let accept = cx.debug_bounds("review-accept-0").expect("Accept");
    cx.simulate_click(accept.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(changes(view, cx).is_empty(), "the change is decided");
}

/// Another person of a live room puts the caret at the end of a footnote: the reader's view shows
/// that person's flag over the note's line at the page's foot, below the body's line.
#[gpui::test]
fn another_persons_caret_in_a_note_shows_on_the_note(cx: &mut TestAppContext) {
    let state = CollabDoc::from_docx(&with_footnote())
        .and_then(|shared| shared.export_snapshot())
        .expect("the room writes its document");
    let join = || {
        let (fonts, face_count) = load_test_fonts();
        DocSession::open_room(fonts, face_count, &state, None).expect("a copy joins the room")
    };

    // The other person goes into the note, whose end the caret takes.
    let mut other = join();
    let note = other
        .source()
        .stories()
        .into_iter()
        .find(|story| story.is_note())
        .expect("the document has its note");
    other
        .dispatch(EditorCommand::EnterStory(note))
        .expect("the other person goes into the note");
    let focus = other.session().selection().focus;
    let shared = SharedPosition::new(other.encode_position(focus).expect("a place of the room"));
    let presence = Presence {
        session_id: "s1".to_owned(),
        actor_id: "b".to_owned(),
        display_name: "Person b".to_owned(),
        email: None,
        avatar_url: None,
        on_behalf_of: None,
        color_rgb: 0x1a73e8,
        role: Role::Editor,
        kind: ActorKind::Person,
        selection: Some(SharedSelection {
            anchor_cursor: Some(shared.clone()),
            focus_cursor: Some(shared),
            ..SharedSelection::caret(0)
        }),
        view_top: None,
        view_top_cursor: None,
        replying_comment_id: None,
        inactive_ms: 0.0,
    };

    let (view, cx) = open_session(cx, join());
    // The whole page shows at half its size, its foot with it.
    dispatch(&view, cx, EditorCommand::SetZoom(ZoomLevel::Percent(50)));
    view.update(cx, |view, cx| {
        view.set_remote_presences(vec![presence], true, cx);
    });
    std::thread::sleep(std::time::Duration::from_millis(5));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();

    let flag = cx
        .debug_bounds("remote-flag-s1")
        .expect("the other person's flag shows");
    let foot = story_char_point(&view, cx, TextStory::Footnotes, 0);
    let body = shown_point(&view, cx, 0, "body", 0);
    let flag_foot = flag.bottom();
    assert!(
        flag_foot > body.y,
        "the flag stands below the body's line: {flag_foot:?} against {:?}",
        body.y
    );
    assert!(
        (flag_foot - foot.y).abs() < px(20.0),
        "the flag stands over the note's line: {flag_foot:?} against {:?}",
        foot.y
    );
}

/// The window point in the middle of the one-byte character `offset` bytes into the first
/// paragraph of the pages' text `story`.
fn story_char_point(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    story: TextStory,
    offset: u32,
) -> Point<Pixels> {
    let (origin, found) = story_char_box(view, cx, story, offset);
    point(
        origin.x + px((found.left + found.width / 2.0) as f32),
        origin.y + px((found.top + found.height / 2.0) as f32),
    )
}

/// The window point of the viewport's top left corner, and the box in the viewport of the
/// one-byte character `offset` bytes into the first paragraph of the pages' text `story`.
fn story_char_box(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    story: TextStory,
    offset: u32,
) -> (Point<Pixels>, Rect) {
    view.read_with(cx, |view, _| {
        let place = |offset: u32| TextPlace {
            story,
            at: StoryOffset {
                paragraph: 0,
                offset,
            },
            line_end: false,
        };
        let range = TextRange::between(place(offset), place(offset + 1)).expect("one story");
        let found = *view
            .viewport()
            .range_boxes(range)
            .first()
            .expect("the character shows near the viewport");
        (view.canvas_bounds().origin, found)
    })
}
