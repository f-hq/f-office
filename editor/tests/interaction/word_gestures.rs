//! Word's gestures on the pages: whole lines from the selection bar, the sentence of a click
//! with Ctrl, a copy with a drag, several ranges and a column of text, the locked paint format,
//! the card of a tracked change, and the triangle of a heading.

use f_office_editor::contract::{
    EditingMode, EditorCommand, MarkupDisplay, PaintFormat, TextRange, TrackedChangeKind, TriState,
};
use f_office_editor::view::{EditorView, PageMenuItem};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};

use crate::support::{
    NamedHost, bold_runs, caret_point, character_point, dispatch, open, open_shell, open_shell_of,
    place_caret, plain, secondary_modifiers, select, selection, text, with_body,
};

/// Presses at `from` with `modifiers`, moves to `to` in three steps, and releases there.
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    for step in 1..=3 {
        let part = step as f32 / 3.0;
        let at = point(
            from.x + (to.x - from.x) * part,
            from.y + (to.y - from.y) * part,
        );
        cx.simulate_mouse_move(at, MouseButton::Left, modifiers);
    }
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

/// Clicks the part of the chrome or the pages with the name `name`.
fn click_on(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx.debug_bounds(name);
    let bounds = bounds.unwrap_or_else(|| panic!("no {name} to click"));
    click(cx, bounds.center(), Modifiers::none());
}

/// The point in the selection bar level with the offset `at` of the body text.
fn beside(view: &Entity<EditorView>, cx: &mut VisualTestContext, at: usize) -> Point<Pixels> {
    let on_line = caret_point(view, cx, at);
    let page = view.read_with(cx, |view, _| view.page_window_bounds(0));
    point(
        page.expect("the first page is placed").origin.x + px(30.0),
        on_line.y,
    )
}

/// The ranges that the pages show selected besides the selection.
fn others(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<TextRange> {
    view.read_with(cx, |view, _| view.viewport().other_ranges())
}

/// The texts of the session's selected ranges, the selection last.
fn selected(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        let session = view.session();
        let source = session.source();
        (session.other_ranges().iter().copied())
            .chain([session.selection().range(source)])
            .map(|range| source.plain_text(Some(range)))
            .collect()
    })
}

#[gpui::test]
fn the_selection_bar_takes_lines_paragraphs_and_the_document(cx: &mut TestAppContext) {
    let long = "word ".repeat(40);
    let (view, cx) = open(cx, &plain(&[long.trim_end(), "second paragraph", "third"]));
    let first = beside(&view, cx, 0);
    let end = long.trim_end().len();

    cx.simulate_mouse_move(first, None, Modifiers::none());
    cx.run_until_parked();
    let flipped = view.read_with(cx, |view, _| view.points_from_selection_bar());
    assert!(flipped, "the arrow points into the text");
    click(cx, first, Modifiers::none());
    let line = selection(&view, cx);
    assert_eq!(line.start, 0);
    assert!(line.end > 0 && line.end < end, "one line of the paragraph");
    click(cx, first, Modifiers::none());
    assert_eq!(selection(&view, cx), 0..end + 1, "the paragraph");
    click(cx, first, Modifiers::none());
    let whole = text(&view, cx).len();
    assert_eq!(selection(&view, cx), 0..whole, "the document");

    place_caret(&view, cx, 0);
    let second = end + 1;
    let from = beside(&view, cx, second);
    let to = beside(&view, cx, whole);
    drag(cx, from, to, Modifiers::none());
    assert_eq!(selection(&view, cx), second..whole, "line by line");
}

#[gpui::test]
fn ctrl_click_selects_the_sentence_and_ctrl_drag_copies(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["One is here. Two is there.", "end"]));
    let ctrl = secondary_modifiers(cx);
    let on_two = character_point(&view, cx, 15);
    click(cx, on_two, ctrl);
    assert_eq!(selected(&view, cx), ["Two is there.\n"]);

    select(&view, cx, 0, 4);
    let from = character_point(&view, cx, 1);
    let to = caret_point(&view, cx, 30);
    select(&view, cx, 0, 4);
    drag(cx, from, to, ctrl);
    assert_eq!(text(&view, cx), "One is here. Two is there.\nend One");
    dispatch(&view, cx, EditorCommand::Undo);
    assert_eq!(text(&view, cx), "One is here. Two is there.\nend");
}

#[gpui::test]
fn ctrl_drag_adds_a_range_and_alt_drag_takes_a_column(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three", "one two three", "x"]));
    let ctrl = secondary_modifiers(cx);
    let points = [4, 7, 18, 21].map(|at| caret_point(&view, cx, at));
    drag(cx, points[0], points[1], Modifiers::none());
    drag(cx, points[2], points[3], ctrl);
    assert_eq!(selected(&view, cx), ["two", "two"]);
    assert_eq!(others(&view, cx).len(), 1);
    dispatch(&view, cx, EditorCommand::ToggleBold);
    assert_eq!(bold_runs(&view, cx), ["two", "two"]);
    dispatch(&view, cx, EditorCommand::Undo);

    drag(cx, points[0], points[3], Modifiers::alt());
    assert_eq!(selected(&view, cx), ["two", "two"], "the column");
    cx.simulate_keystrokes("delete");
    assert_eq!(text(&view, cx), "one  three\none  three\nx");
    assert!(others(&view, cx).is_empty());
}

#[gpui::test]
fn a_locked_paint_format_paints_until_escape_or_a_click(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &plain(&["one two three four"]));
    let view = rig.view.clone();
    let points = [5, 9, 15].map(|at| character_point(&view, cx, at));
    let paint = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.session().view_state().paint_format)
    };
    for by_escape in [true, false] {
        select(&view, cx, 0, 3);
        if by_escape {
            dispatch(&view, cx, EditorCommand::ToggleBold);
        }
        let button = cx.debug_bounds("paint-format").expect("the button shows");
        for count in 1..=2 {
            cx.simulate_event(gpui::MouseDownEvent {
                position: button.center(),
                button: MouseButton::Left,
                click_count: count,
                ..Default::default()
            });
            cx.simulate_event(gpui::MouseUpEvent {
                position: button.center(),
                button: MouseButton::Left,
                click_count: count,
                ..Default::default()
            });
        }
        cx.run_until_parked();
        assert_eq!(paint(cx), PaintFormat::Locked);
        if by_escape {
            click(cx, points[0], Modifiers::none());
            assert_eq!(paint(cx), PaintFormat::Locked, "it stays after a word");
            click(cx, points[2], Modifiers::none());
            assert_eq!(bold_runs(&view, cx), ["one", "two", "four"]);
            cx.simulate_keystrokes("escape");
        } else {
            click_on(cx, "paint-format");
        }
        assert_eq!(paint(cx), PaintFormat::Off);
    }
    click(cx, points[1], Modifiers::none());
    assert_eq!(bold_runs(&view, cx), ["one", "two", "four"]);
}

#[gpui::test]
fn a_click_on_a_change_shows_its_card(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell_of(cx, &plain(&["one two three", "end"]), NamedHost::default());
    let view = rig.view.clone();
    let mode = EditorCommand::SetEditingMode(EditingMode::Suggesting);
    dispatch(&view, cx, mode);
    place_caret(&view, cx, 4);
    dispatch(&view, cx, EditorCommand::InsertText("new ".to_owned()));
    let on_new = caret_point(&view, cx, 6);
    let outside = caret_point(&view, cx, 14);
    assert!(cx.debug_bounds("change-card").is_none());

    click(cx, on_new, Modifiers::none());
    assert!(cx.debug_bounds("change-card").is_some());
    cx.simulate_keystrokes("right");
    assert!(cx.debug_bounds("change-card").is_none(), "a key hides it");
    click(cx, outside, Modifiers::none());
    assert!(cx.debug_bounds("change-card").is_none());

    let none = EditorCommand::SetMarkupDisplay(MarkupDisplay::None);
    dispatch(&view, cx, none);
    click(cx, on_new, Modifiers::none());
    assert!(
        cx.debug_bounds("change-card").is_none(),
        "no marks, no card"
    );
    let all = EditorCommand::SetMarkupDisplay(MarkupDisplay::All);
    dispatch(&view, cx, all);

    click(cx, outside, Modifiers::none());
    click(cx, on_new, Modifiers::none());
    click_on(cx, "change-card-reject");
    assert_eq!(text(&view, cx), "one two three\nend");
    assert!(cx.debug_bounds("change-card").is_none());
    dispatch(&view, cx, EditorCommand::Undo);
    click(cx, outside, Modifiers::none());
    click(cx, on_new, Modifiers::none());
    click_on(cx, "change-card-accept");
    assert_eq!(text(&view, cx), "one new two three\nend");
    let left = view.read_with(cx, |view, _| view.session().source().tracked_changes());
    assert!(left.is_empty());
}

#[gpui::test]
fn a_drag_while_suggesting_marks_a_move_that_the_card_takes_back(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell_of(cx, &plain(&["one two three", "end"]), NamedHost::default());
    let view = rig.view.clone();
    let mode = EditorCommand::SetEditingMode(EditingMode::Suggesting);
    dispatch(&view, cx, mode);
    select(&view, cx, 4, 8);
    let from = character_point(&view, cx, 5);
    let to = caret_point(&view, cx, 17);
    select(&view, cx, 4, 8);
    drag(cx, from, to, Modifiers::none());
    let kinds = |cx: &mut VisualTestContext| -> Vec<TrackedChangeKind> {
        view.read_with(cx, |view, _| {
            let changes = view.session().source().tracked_changes();
            changes.iter().map(|change| change.kind).collect()
        })
    };
    assert_eq!(
        kinds(cx),
        [TrackedChangeKind::MoveFrom, TrackedChangeKind::MoveTo]
    );
    let dated = view.read_with(cx, |view, _| {
        let changes = view.review_items();
        changes.changes.iter().all(|change| change.date.is_some())
    });
    assert!(dated, "each change records the time");
    let on_source = caret_point(&view, cx, 6);
    click(cx, on_source, Modifiers::none());
    click_on(cx, "change-card-reject");
    assert!(kinds(cx).is_empty(), "both halves go");
    assert_eq!(text(&view, cx), "one two three\nend");
}

/// A chapter of two paragraphs and a second chapter.
fn chapters() -> Vec<u8> {
    let heading = |text: &str| {
        format!("<w:p><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let body = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    with_body(
        &[
            heading("Chapter one"),
            body("Alpha"),
            body("Beta"),
            heading("Chapter two"),
            body("Gamma"),
        ]
        .concat(),
    )
}

#[gpui::test]
fn the_triangle_of_a_heading_collapses_and_expands_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &chapters());
    let on_heading = caret_point(&view, cx, 3);
    let second = |cx: &mut VisualTestContext| caret_point(&view, cx, 23).y;
    let before = second(cx);
    assert!(cx.debug_bounds("heading-toggle-0").is_none());
    cx.simulate_mouse_move(on_heading, None, Modifiers::none());
    cx.run_until_parked();
    let toggle = cx.debug_bounds("heading-toggle-0").expect("on hover");
    assert!(toggle.right() <= caret_point(&view, cx, 0).x);

    place_caret(&view, cx, 14);
    click_on(cx, "heading-toggle-0");
    assert_eq!(selection(&view, cx), 11..11, "the caret leaves the text");
    assert!(second(cx) < before, "the text below moves up");
    assert_eq!(
        text(&view, cx),
        "Chapter one\nAlpha\nBeta\nChapter two\nGamma"
    );
    let away = caret_point(&view, cx, 36);
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("heading-toggle-0").is_some(), "it stays");

    // The caret steps over the hidden text.
    place_caret(&view, cx, 11);
    cx.simulate_keystrokes("down");
    assert!(selection(&view, cx).start >= 23);
    cx.simulate_keystrokes("up");
    assert!(selection(&view, cx).start <= 11);

    click_on(cx, "heading-toggle-0");
    assert_eq!(second(cx), before);
}

#[gpui::test]
fn the_page_menu_of_a_heading_collapses_every_heading(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &chapters());
    place_caret(&view, cx, 14);
    let offers = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            (view.page_menu().iter().flatten())
                .any(|(item, enabled)| *item == PageMenuItem::HeadingMenu && *enabled)
        })
    };
    assert!(!offers(cx), "body text");
    place_caret(&view, cx, 3);
    assert!(offers(cx));
    view.update_in(cx, |view, window, cx| {
        view.run_page_menu_item(PageMenuItem::CollapseAllHeadings(true), window, cx);
    });
    cx.run_until_parked();
    let refusal = view.read_with(cx, |view, _| view.refusal().map(ToString::to_string));
    assert_eq!(refusal, None);
    let collapsed = view.read_with(cx, |view, _| {
        let sections = view.session().heading_sections();
        sections.iter().filter(|section| section.collapsed).count()
    });
    assert_eq!(collapsed, 2);
    let bold = view.read_with(cx, |view, _| view.selection_format().bold);
    assert_eq!(bold, TriState::Off);
}
