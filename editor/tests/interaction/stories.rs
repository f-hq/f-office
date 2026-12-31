//! The stories besides the body on the real editor, as Word goes into them: a double click in a
//! page's top or bottom margin opens its header or its footer, made where the page shows none,
//! and a double click in the body or Escape closes it; a double click on a note's reference goes
//! into the note and Go to footnote comes back; a click goes into a text box and Escape out of
//! it; the commands that Word turns off outside the body show off; and the review panel lists
//! and decides the tracked changes of every story.

use f_office::TextStory;
use f_office_editor::contract::{
    EditingMode, EditorCommand, HeaderPages, Rect, StoryKey, StoryOffset, TextPlace, TextRange,
    TrackedChange,
};
use f_office_editor::view::EditorView;
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};

use crate::documents::text_box;
use crate::support::{built, dispatch, open, open_shell, shown_point, typed, with_body};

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

/// A double click of the main button at `at`, as the platform counts its two presses.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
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
fn a_double_click_in_the_top_margin_opens_the_header_and_escape_closes_it(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = open_shell(cx, &with_header());
    let view = &rig.view;
    assert_eq!(active(view, cx), StoryKey::Body);
    assert!(cx.debug_bounds("margin-row-0").is_none(), "no tag in the body");

    double_click_on_first_page(view, cx, (200.0, 40.0));
    assert!(matches!(active(view, cx), StoryKey::Header(_)));
    assert!(cx.debug_bounds("margin-row-0").is_some(), "the header's tag");
    assert!(cx.debug_bounds("margin-row-1").is_some(), "the footer's tag");
    assert!(cx.debug_bounds("margin-options").is_some());

    double_click_on_first_page(view, cx, (200.0, 40.0));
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
            let session = view.session();
            let source = session.source();
            source
                .section_at(session.selection().focus)
                .is_some_and(|section| section.own_first_page)
        })
    };
    assert!(!own_first_page(cx));

    let switch = cx.debug_bounds("margin-first-page").expect("the switch");
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(own_first_page(cx), "the first page has its own header");
    let switch = cx.debug_bounds("margin-first-page").expect("the switch");
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!own_first_page(cx), "and again not");

    let headers = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let source = view.session().source();
            source
                .section_margins()
                .iter()
                .filter(|margin| matches!(margin.story, StoryKey::Header(_)))
                .count()
        })
    };
    assert_eq!(headers(cx), 1);
    let remove = cx.debug_bounds("margin-remove").expect("Remove header");
    cx.simulate_click(remove.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(headers(cx), 0, "the header is gone");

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
    assert!(matches!(active(&view, cx), StoryKey::Footnote(_)));

    let items: Vec<_> = view
        .read_with(cx, |view, _| view.page_menu())
        .into_iter()
        .flatten()
        .map(|(item, _)| item.label())
        .collect();
    assert!(items.contains(&"Go to footnote"), "the menu: {items:?}");
    dispatch(&view, cx, EditorCommand::LeaveStory);
    assert_eq!(active(&view, cx), StoryKey::Body);
    let focus = view.read_with(cx, |view, _| view.session().selection().focus);
    assert_eq!(focus.offset, BODY.len() + 1, "after the reference");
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

/// A click inside a text box goes into its story, and Escape out of it into the body.
#[gpui::test]
fn a_click_in_a_text_box_goes_into_it_and_escape_out(cx: &mut TestAppContext) {
    let paragraph = format!("<w:p><w:r>{}</w:r></w:p>", text_box("Boxed words"));
    let (view, cx) = open(cx, &with_body(&paragraph));
    let inside = shown_text_box_point(&view, cx);
    cx.simulate_click(inside, Modifiers::none());
    cx.run_until_parked();
    assert!(matches!(active(&view, cx), StoryKey::TextBox(_)));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(active(&view, cx), StoryKey::Body);
}

/// A suggestion in a footnote has its card in the review panel; a click on the card takes the
/// caret into the note, and Accept keeps the text as an edit.
#[gpui::test]
fn the_review_panel_decides_a_change_in_a_footnote(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &with_footnote());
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
    dispatch(view, cx, EditorCommand::SetEditingMode(EditingMode::Editing));
    dispatch(view, cx, EditorCommand::LeaveStory);
    assert_eq!(active(view, cx), StoryKey::Body);
    assert_eq!(changes(view, cx).len(), 1);
    assert!(
        view.read_with(cx, |view, _| view.session().tracked_changes().is_empty()),
        "the body holds no change"
    );

    let card = cx.debug_bounds("review-change-0").expect("the change's card");
    cx.simulate_click(card.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(matches!(active(view, cx), StoryKey::Footnote(_)));

    let accept = cx.debug_bounds("review-accept-0").expect("Accept");
    cx.simulate_click(accept.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(changes(view, cx).is_empty(), "the change is decided");
}

/// The window point in the middle of the first character of the text box on the first page.
fn shown_text_box_point(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.read_with(cx, |view, _| {
        let story = TextStory::TextBox { page: 0, number: 0 };
        let place = |offset: u32| TextPlace {
            story,
            at: StoryOffset {
                paragraph: 0,
                offset,
            },
            line_end: false,
        };
        let range = TextRange::between(place(0), place(1)).expect("one story");
        let found = *view
            .viewport()
            .range_boxes(range)
            .first()
            .expect("the text box shows on the first page");
        let origin = view.canvas_bounds().origin;
        point(
            origin.x + px((found.left + found.width / 2.0) as f32),
            origin.y + px((found.top + found.height / 2.0) as f32),
        )
    })
}
