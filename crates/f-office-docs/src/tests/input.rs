//! Tests of the input state: sequences of raw pointer events, each with its time.

use f_office::{LineTextEnd, TextStory};

use super::{over, viewer, with_text};
use crate::text::tests::{chars, line, paragraph};
use crate::{
    Down, Handled, HitKind, LONG_PRESS, PIXELS_PER_POINT, PointerEvent, PointerKind, Viewer,
};

/// A press of the main mouse button on a page at `at` at `time`.
fn down(at: (f64, f64), time: f64) -> PointerEvent {
    PointerEvent::Down(Down {
        at,
        primary: true,
        pointer: PointerKind::Mouse,
        shift: false,
        command: false,
        alt: false,
        time,
        hit: HitKind::Page,
    })
}

const fn moved(at: (f64, f64), time: f64) -> PointerEvent {
    PointerEvent::Move { at, time }
}

const fn up(at: (f64, f64), time: f64) -> PointerEvent {
    PointerEvent::Up { at, time }
}

/// A viewer of "Hello big World" from 72 points, its line box from 100 points down, with the
/// viewport's point at `x` points of its line, at 100% and scrolled to the top.
fn hello() -> (Viewer, impl Fn(f64) -> (f64, f64)) {
    let mut viewer = with_text(2, "Hello big World");
    let origin = over(&mut viewer, 0, (0.0, 105.0));
    (viewer, move |x| (origin.0 + x * PIXELS_PER_POINT, origin.1))
}

/// `at` moved right by `pixels` CSS pixels.
const fn right(at: (f64, f64), pixels: f64) -> (f64, f64) {
    (at.0 + pixels, at.1)
}

#[test]
fn selects_nothing_for_a_click_without_a_move_and_clears_the_selection() {
    let (mut viewer, line) = hello();
    let at = line(75.0);
    viewer.pointer(down(at, 0.0));
    viewer.pointer(moved(right(at, 3.0), 16.0));
    assert_eq!(viewer.selected_text(), "");
    let handled = viewer.pointer(up(right(at, 3.0), 32.0));
    assert_eq!(
        handled,
        Handled {
            changed: false,
            ended: true
        }
    );
    assert_eq!(viewer.selected_text(), "");
    viewer.select_all();
    let handled = viewer.pointer(down(at, 1000.0));
    assert!(!handled.changed);
    assert_eq!(viewer.selected_text(), "Hello big World\nHello big World");
    let handled = viewer.pointer(up(at, 1050.0));
    assert_eq!(
        handled,
        Handled {
            changed: true,
            ended: true
        }
    );
    assert_eq!(viewer.selection(), None);
}

#[test]
fn selects_from_the_press_once_it_moves_more_than_four_pixels() {
    let (mut viewer, line) = hello();
    let at = line(72.5);
    viewer.pointer(down(at, 0.0));
    // 5 pixels are 3.75 points: past the middle of "H".
    let handled = viewer.pointer(moved(right(at, 5.0), 16.0));
    assert!(handled.changed && !handled.ended);
    assert_eq!(viewer.selected_text(), "H");
    // A release that comes before any move of an animation frame still selects.
    viewer.pointer(up(line(99.0), 32.0));
    assert_eq!(viewer.selected_text(), "Hello");
    let at = line(72.5);
    viewer.pointer(down(at, 5000.0));
    viewer.pointer(up(line(99.0), 5010.0));
    assert_eq!(viewer.selected_text(), "Hello");
}

#[test]
fn counts_quick_clicks_within_the_click_time_and_four_pixels() {
    let (mut viewer, line) = hello();
    let at = line(110.0);
    let click = |viewer: &mut Viewer, at, time| {
        viewer.pointer(down(at, time));
        viewer.pointer(up(at, time + 50.0))
    };
    click(&mut viewer, at, 0.0);
    click(&mut viewer, right(at, 2.0), 300.0);
    assert_eq!(viewer.selected_text(), "big ");
    click(&mut viewer, at, 600.0);
    assert_eq!(viewer.selected_text(), "Hello big World\n");
    // 600 ms apart are two single clicks, unless the system's click time is longer.
    click(&mut viewer, at, 2000.0);
    click(&mut viewer, at, 2600.0);
    assert_eq!(viewer.selected_text(), "");
    viewer.set_click_time(700.0);
    click(&mut viewer, at, 3200.0);
    assert_eq!(viewer.selected_text(), "big ");
    // Two clicks 5 pixels apart are two single clicks.
    click(&mut viewer, at, 9000.0);
    click(&mut viewer, right(at, 5.0), 9100.0);
    assert_eq!(viewer.selected_text(), "");
}

#[test]
fn leaves_a_press_on_the_gap_a_scroll_bar_another_button_or_a_moving_touch_to_the_browser() {
    let (mut viewer, line) = hello();
    viewer.select_all();
    let at = line(75.0);
    let presses = [
        Down {
            hit: HitKind::Gap,
            ..press(at)
        },
        Down {
            hit: HitKind::ScrollBar,
            ..press(at)
        },
        Down {
            primary: false,
            ..press(at)
        },
        Down {
            pointer: PointerKind::Touch,
            ..press(at)
        },
    ];
    for (time, pressed) in [0.0, 1000.0, 2000.0, 3000.0].into_iter().zip(presses) {
        viewer.pointer(PointerEvent::Down(pressed));
        viewer.pointer(moved(right(at, 40.0), time + 16.0));
        let handled = viewer.pointer(up(right(at, 40.0), time + 32.0));
        assert_eq!(handled, Handled::default(), "{pressed:?}");
        assert!(viewer.selected_text().starts_with("Hello"), "{pressed:?}");
    }
}

fn press(at: (f64, f64)) -> Down {
    match down(at, 0.0) {
        PointerEvent::Down(pressed) => pressed,
        _ => unreachable!(),
    }
}

/// A viewer of a page whose body has the paragraph "One two. Three four." in two lines, each
/// 12 points tall and with characters 5 points wide from 72 points, and the paragraph "Five
/// six." in a third, with the viewport's point at a point of the page.
fn three_lines() -> (Viewer, impl Fn(f64, f64) -> (f64, f64)) {
    let mut viewer = viewer(1);
    let first = "One two. Three four.";
    let body = |paragraph| (TextStory::Body, paragraph);
    let lines = [
        line(body(0), &chars(first, 0, 9), (72, 100), LineTextEnd::Wrap),
        line(
            body(0),
            &chars(first, 9, 20),
            (72, 120),
            LineTextEnd::Paragraph,
        ),
        line(
            body(1),
            &chars("Five six.", 0, 9),
            (72, 140),
            LineTextEnd::Paragraph,
        ),
    ];
    viewer.set_page_text(0, &lines);
    let text = vec![paragraph(first), paragraph("Five six.")];
    viewer.set_story_text(TextStory::Body, text);
    let origin = over(&mut viewer, 0, (0.0, 0.0));
    let at = move |x: f64, y: f64| {
        (
            origin.0 + x * PIXELS_PER_POINT,
            origin.1 + y * PIXELS_PER_POINT,
        )
    };
    (viewer, at)
}

/// Presses with `change` made to the press at `from`, drags to `to` and releases, at `time`.
fn drag(
    viewer: &mut Viewer,
    (from, to): ((f64, f64), (f64, f64)),
    time: f64,
    change: impl Fn(Down) -> Down,
) {
    let pressed = change(Down {
        time,
        ..press(from)
    });
    viewer.pointer(PointerEvent::Down(pressed));
    viewer.pointer(moved(to, time + 16.0));
    viewer.pointer(up(to, time + 32.0));
}

const fn command(down: Down) -> Down {
    Down {
        command: true,
        ..down
    }
}

const fn bar(down: Down) -> Down {
    Down {
        hit: HitKind::SelectionBar,
        ..down
    }
}

#[test]
fn a_click_with_the_command_key_selects_a_sentence_over_its_lines() {
    let (mut viewer, at) = three_lines();
    let click = |viewer: &mut Viewer, point, time| drag(viewer, (point, point), time, command);
    click(&mut viewer, at(76.0, 105.0), 0.0);
    assert_eq!(viewer.selected_text(), "One two. ");
    // The last sentence of a paragraph takes the paragraph's end.
    click(&mut viewer, at(76.0, 125.0), 2000.0);
    assert_eq!(viewer.selected_text(), "Three four.\n");
}

#[test]
fn a_drag_with_the_command_key_adds_to_the_selection() {
    let (mut viewer, at) = three_lines();
    let word = (at(72.0, 105.0), at(87.0, 105.0));
    drag(&mut viewer, word, 0.0, command);
    assert_eq!(viewer.selected_text(), "One");
    let other = (at(72.0, 145.0), at(92.0, 145.0));
    drag(&mut viewer, other, 2000.0, command);
    assert_eq!(viewer.selected_text(), "One\nFive");
    assert_eq!(viewer.other_ranges().len(), 1);
    assert_eq!(viewer.frame().selection.len(), 2);
    // A drag over a part that is selected already selects it once.
    drag(
        &mut viewer,
        (at(77.0, 105.0), at(107.0, 105.0)),
        4000.0,
        command,
    );
    assert_eq!(viewer.selected_text(), "O\nne two\nFive");
}

#[test]
fn a_double_click_with_the_command_key_adds_its_word() {
    let (mut viewer, at) = three_lines();
    let word = (at(72.0, 105.0), at(87.0, 105.0));
    drag(&mut viewer, word, 0.0, command);
    for time in [6000.0, 6200.0] {
        drag(
            &mut viewer,
            (at(100.0, 125.0), at(100.0, 125.0)),
            time,
            command,
        );
    }
    assert_eq!(viewer.selected_text(), "One\nfour");
    // A plain press selects anew.
    drag(&mut viewer, word, 9000.0, |down| down);
    assert_eq!(viewer.selected_text(), "One");
}

#[test]
fn a_drag_with_alt_selects_a_column_of_text() {
    let (mut viewer, at) = three_lines();
    let alt = |down| Down { alt: true, ..down };
    drag(&mut viewer, (at(72.0, 105.0), at(87.0, 145.0)), 0.0, alt);
    assert_eq!(viewer.selected_text(), "One\nThr\nFiv");
    // A line that ends before the column gives nothing.
    drag(
        &mut viewer,
        (at(117.0, 145.0), at(127.0, 105.0)),
        2000.0,
        alt,
    );
    assert_eq!(viewer.selected_text(), "r.");
}

#[test]
fn the_selection_bar_selects_lines_paragraphs_and_the_story() {
    let (mut viewer, at) = three_lines();
    assert!(viewer.over_selection_bar(at(40.0, 125.0)));
    assert!(!viewer.over_selection_bar(at(80.0, 125.0)));
    assert!(!viewer.over_selection_bar(at(40.0, 300.0)));
    let click = |viewer: &mut Viewer, time| {
        drag(viewer, (at(40.0, 125.0), at(40.0, 125.0)), time, bar);
        viewer.selected_text()
    };
    assert_eq!(click(&mut viewer, 0.0), "Three four.\n");
    assert_eq!(click(&mut viewer, 200.0), "One two. Three four.\n");
    assert_eq!(click(&mut viewer, 400.0), "One two. Three four.\nFive six.");
}

#[test]
fn a_drag_in_the_selection_bar_and_shift_extend_by_whole_lines() {
    let (mut viewer, at) = three_lines();
    drag(&mut viewer, (at(40.0, 105.0), at(40.0, 125.0)), 3000.0, bar);
    assert_eq!(viewer.selected_text(), "One two. Three four.\n");
    drag(&mut viewer, (at(40.0, 105.0), at(40.0, 105.0)), 6000.0, bar);
    assert_eq!(viewer.selected_text(), "One two. ");
    // Shift extends by whole lines.
    drag(
        &mut viewer,
        (at(40.0, 125.0), at(40.0, 125.0)),
        9000.0,
        |down| Down {
            shift: true,
            ..bar(down)
        },
    );
    assert_eq!(viewer.selected_text(), "One two. Three four.\n");
}

#[test]
fn extends_the_selection_at_once_for_a_press_with_shift() {
    let (mut viewer, line) = hello();
    let at = line(72.5);
    viewer.pointer(down(at, 0.0));
    viewer.pointer(up(line(99.0), 20.0));
    let shifted = Down {
        shift: true,
        time: 2000.0,
        ..press(line(119.0))
    };
    viewer.pointer(PointerEvent::Down(shifted));
    assert_eq!(viewer.selected_text(), "Hello big");
}

#[test]
fn ends_a_drag_on_a_cancel_a_blur_or_a_press_without_a_release_and_keeps_the_selection() {
    let elsewhere = PointerEvent::Down(Down {
        hit: HitKind::Gap,
        time: 50.0,
        ..press((0.0, 0.0))
    });
    for end in [PointerEvent::Cancel, PointerEvent::Blur, elsewhere] {
        let (mut viewer, line) = hello();
        let at = line(72.5);
        viewer.pointer(down(at, 0.0));
        viewer.pointer(moved(line(99.0), 16.0));
        let handled = viewer.pointer(end);
        assert!(handled.ended, "{end:?}");
        // Later moves at the bottom edge neither select on nor scroll.
        let handled = viewer.pointer(moved((400.0, 590.0), 100.0));
        assert!(!handled.changed, "{end:?}");
        assert_eq!(viewer.frame().scroll.1, 0.0);
    }
    let (mut viewer, line) = hello();
    viewer.pointer(down(line(72.5), 0.0));
    viewer.pointer(moved(line(99.0), 16.0));
    viewer.pointer(PointerEvent::Blur);
    assert_eq!(viewer.selected_text(), "Hello");
    let handled = viewer.pointer(PointerEvent::Cancel);
    assert_eq!(handled, Handled::default());
}

#[test]
fn scrolls_a_drag_held_at_the_bottom_edge_by_the_time_between_its_events() {
    let (mut viewer, line) = hello();
    viewer.pointer(down(line(72.5), 0.0));
    viewer.pointer(moved((400.0, 590.0), 16.0));
    let first = viewer.frame().scroll.1;
    viewer.pointer(moved((400.0, 590.0), 116.0));
    let second = viewer.frame().scroll.1;
    // 30 pixels deep into the edge of 40: 0.375 pixels a millisecond.
    assert!((second - first - 37.5).abs() < 1e-9, "{first} {second}");
    viewer.pointer(up((400.0, 590.0), 132.0));
    viewer.pointer(moved((400.0, 590.0), 232.0));
    assert_eq!(viewer.frame().scroll.1, second + 6.0);
}

#[test]
fn keeps_the_caret_of_a_still_press_at_the_bottom_edge_in_caret_mode() {
    let mut viewer = with_text(2, "Hello big World");
    viewer.set_caret_mode(true);
    // Page 1's line 10 pixels above the viewport's bottom edge, which is 600 pixels down.
    let line = over(&mut viewer, 1, (80.0, 105.0));
    let top = viewer.frame().scroll.1 + line.1 - 590.0;
    viewer.scroll_to(0.0, top);
    let at = over(&mut viewer, 1, (80.0, 105.0));
    let scroll = viewer.frame().scroll.1;
    // A press puts the caret after "He" at once.
    viewer.pointer(down(at, 0.0));
    let caret = viewer.selection().unwrap();
    assert_eq!((caret.0.at.offset, caret.1.at.offset), (2, 2));
    // While it stays still, as the editor's moves of each frame say, it neither scrolls nor
    // selects, and its release keeps the caret.
    viewer.pointer(moved(at, 16.0));
    viewer.pointer(moved(right(at, 3.0), 116.0));
    viewer.pointer(up(right(at, 3.0), 216.0));
    assert_eq!(viewer.frame().scroll.1, scroll);
    assert_eq!(viewer.selection(), Some(caret));
    // A press that moves more than four pixels there selects and scrolls.
    viewer.pointer(down(at, 1000.0));
    viewer.pointer(moved(right(at, 10.0), 1016.0));
    viewer.pointer(moved(right(at, 10.0), 1116.0));
    assert!(viewer.frame().scroll.1 > scroll);
    assert_eq!(viewer.selected_text(), "l");
}

/// A touch on `hit` at `at` at `time`.
fn touch(at: (f64, f64), time: f64, hit: HitKind) -> PointerEvent {
    PointerEvent::Down(Down {
        pointer: PointerKind::Touch,
        time,
        hit,
        ..press(at)
    })
}

#[test]
fn selects_the_word_under_a_touch_held_still() {
    let (mut viewer, line) = hello();
    let at = line(110.0);
    viewer.pointer(touch(at, 0.0, HitKind::Page));
    // The shell sends the touch's point each animation frame; a finger may rest 10 pixels off.
    let handled = viewer.pointer(moved(right(at, 8.0), LONG_PRESS - 10.0));
    assert!(!handled.changed);
    let handled = viewer.pointer(moved(right(at, 8.0), LONG_PRESS + 6.0));
    assert!(handled.changed && !handled.ended);
    assert_eq!(viewer.selected_text(), "big ");
    let handled = viewer.pointer(up(right(at, 8.0), LONG_PRESS + 100.0));
    assert!(handled.ended);
    assert_eq!(viewer.selected_text(), "big ");
}

#[test]
fn clears_the_selection_on_a_tap_and_leaves_a_moving_touch_to_the_browser() {
    let (mut viewer, line) = hello();
    let at = line(110.0);
    viewer.select_all();
    viewer.pointer(touch(at, 2000.0, HitKind::Page));
    let handled = viewer.pointer(up(at, 2100.0));
    assert!(handled.changed && handled.ended);
    assert_eq!(viewer.selection(), None);
    // A touch held after it moved is the browser's scroll.
    viewer.pointer(touch(at, 3000.0, HitKind::Page));
    viewer.pointer(moved(right(at, 11.0), 3016.0));
    let handled = viewer.pointer(moved(right(at, 11.0), 3000.0 + LONG_PRESS + 16.0));
    assert_eq!(handled, Handled::default());
}

#[test]
fn moves_each_end_by_its_handle_from_the_middle_of_its_caret() {
    let (mut viewer, line) = hello();
    let at = line(110.0);
    // A handle of no selection is the browser's.
    let handled = viewer.pointer(touch(at, 0.0, HitKind::StartHandle));
    assert_eq!(handled, Handled::default());
    viewer.pointer(touch(at, 1000.0, HitKind::Page));
    viewer.pointer(moved(at, 1000.0 + LONG_PRESS));
    viewer.pointer(up(at, 1000.0 + LONG_PRESS));
    assert_eq!(viewer.selected_text(), "big ");
    // The finger holds the start's knob 30 pixels below the caret: the caret's middle moves.
    let below = |x: f64| (line(x).0, line(x).1 + 30.0);
    viewer.pointer(touch(below(102.0), 3000.0, HitKind::StartHandle));
    assert_eq!(viewer.selected_text(), "big ");
    viewer.pointer(moved(below(72.5), 3016.0));
    viewer.pointer(up(below(72.5), 3032.0));
    assert_eq!(viewer.selected_text(), "Hello big ");
    // The end's handle, with a mouse, moves the end; the start stays.
    let pressed = Down {
        hit: HitKind::EndHandle,
        time: 4000.0,
        ..press(below(122.0))
    };
    viewer.pointer(PointerEvent::Down(pressed));
    viewer.pointer(moved(below(160.0), 4016.0));
    viewer.pointer(up(below(160.0), 4032.0));
    assert_eq!(viewer.selected_text(), "Hello big World");
}
