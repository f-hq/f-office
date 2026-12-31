use f_office_paint::Turn;

use super::{thousandths_offsets, turned};

const UP: Turn = Turn {
    xx: 0,
    yx: -Turn::SCALE,
    xy: Turn::SCALE,
    yy: 0,
};

#[test]
fn keeps_a_level_line_in_place() {
    assert_eq!(turned(None, (100, 200), (130, 210)), (130, 210));
}

#[test]
fn turns_a_line_up_the_page_about_its_reference_point() {
    // Along the line goes up the page, and down the glyph goes right.
    assert_eq!(turned(Some(UP), (100, 200), (130, 210)), (110, 170));
}

#[test]
fn turns_a_line_upside_down_about_its_reference_point() {
    let half = Turn {
        xx: -Turn::SCALE,
        yx: 0,
        xy: 0,
        yy: -Turn::SCALE,
    };
    assert_eq!(turned(Some(half), (100, 200), (130, 210)), (70, 190));
}

#[test]
fn places_a_line_in_thousandths_of_the_em_as_a_pdf_text_array_does() {
    // Arial's S and t, 1366 and 569 units of 2048, toward a target of 481 thousandths: S is
    // wider than the target and advances 481, t is narrower and advances 480; at an em of
    // 3000 units a thousandth is 3 units.
    assert_eq!(
        thousandths_offsets(&[481, 481, 481], &[1366, 569, 1366], (3000, 2048)),
        [0, 1443, 2883, 4326]
    );
}

#[test]
fn char_byte_span_tracks_utf8_boundaries() {
    let chars: Vec<(usize, char)> = "a’b".char_indices().collect();
    assert_eq!(super::char_byte_span(&chars, &(0..1)), Some((0, 1)));
    assert_eq!(super::char_byte_span(&chars, &(1..2)), Some((1, 4)));
    assert_eq!(super::char_byte_span(&chars, &(0..3)), Some((0, 5)));
    assert_eq!(super::char_byte_span(&chars, &(0..0)), None);
}
