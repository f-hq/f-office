//! Tests of the joints of a table's lines, on lines in units: two lines of 2 units with a gap
//! of 2 between them on each side, whose box is 6 units square at 100 units from the corner.

use f_office_paint::{Point, Rgb};
use f_office_units::{Edges, Length};

use super::super::{DrawnLine, Junction};
use super::{joints, keeps, square_color, with_line_pieces};
use crate::props::{Border, BorderParts, Color};

/// A border whose likeness tells the joints apart: two sides of one `width` draw the same
/// lines, two of other widths differ.
fn border(width: i64) -> Border {
    let width = Length::from_eighth_points(width).expect("a whole number of units");
    Border::new(BorderParts::single(width), Length::ZERO, Color::Auto)
}

/// A rectangle from `left` to `right` across and from `top` to `bottom` down, in units.
fn edges(left: i64, top: i64, right: i64, bottom: i64) -> Edges<Length> {
    let u = Length::from_units;
    Edges {
        left: u(left),
        top: u(top),
        right: u(right),
        bottom: u(bottom),
    }
}

/// The lines of the side `number` of `border` across from `left` to `right`, at the bands
/// `bands` down.
fn across(
    number: usize,
    border: Border,
    (left, right): (i64, i64),
    bands: &[(i64, i64)],
) -> Vec<DrawnLine> {
    bands
        .iter()
        .map(|&(top, bottom)| DrawnLine {
            edges: edges(left, top, right, bottom),
            color: Rgb::default(),
            dash: None,
            side: Some((number, border)),
            closing: false,
        })
        .collect()
}

/// The lines of the side `number` of `border` down from `top` to `bottom`, at the bands
/// `bands` across.
fn down(
    number: usize,
    border: Border,
    (top, bottom): (i64, i64),
    bands: &[(i64, i64)],
) -> Vec<DrawnLine> {
    bands
        .iter()
        .map(|&(left, right)| DrawnLine {
            edges: edges(left, top, right, bottom),
            color: Rgb::default(),
            dash: None,
            side: Some((number, border)),
            closing: false,
        })
        .collect()
}

/// The two bands of a side of two lines at 100 units.
const DOUBLE: [(i64, i64); 2] = [(100, 102), (104, 106)];

/// The square of the joint's sides 1 and 2 where the line across from `top` meets the line
/// down from `left`.
fn square(left: i64, top: i64) -> Junction {
    Junction {
        edges: edges(left, top, left + 2, top + 2),
        color: Rgb::default(),
        count: 1,
        sides: (Some(1), Some(2)),
        piece: None,
        dash: None,
        head: false,
    }
}

/// Whether the joints of `horizontal` and `vertical` ink each square of the two lines of each
/// side, row by row, and keep the gap pieces of the lines across (row by row) and down (column
/// by column).
fn pattern(horizontal: &[DrawnLine], vertical: &[DrawnLine], above: &[Point]) -> [[bool; 2]; 4] {
    let found = joints(horizontal, vertical, above, false);
    let squares = [100, 104]
        .map(|top| [100, 104].map(|left| square_color(&found, &square(left, top)).is_some()));
    let gaps_across = [100, 104].map(|top| keeps(&found, Some(1), edges(102, top, 104, top + 2)));
    let gaps_down = [100, 104].map(|left| keeps(&found, Some(2), edges(left, 102, left + 2, 104)));
    let [first, second] = squares;
    [first, second, gaps_across, gaps_down]
}

#[test]
fn two_sides_that_draw_the_same_lines_cross_with_each_line_turning_away() {
    let horizontal = across(1, border(4), (0, 200), &DOUBLE);
    let vertical = down(2, border(4), (100, 200), &DOUBLE);
    let above = [
        Point {
            x: Length::from_units(100),
            y: Length::from_units(100),
        },
        Point {
            x: Length::from_units(104),
            y: Length::from_units(100),
        },
    ];
    // Every square is inked, and no line crosses the other side's gap.
    assert_eq!(
        pattern(&horizontal, &vertical, &above),
        [[true; 2], [true; 2], [false; 2], [false; 2]]
    );
}

#[test]
fn two_sides_that_draw_the_same_lines_nest_at_a_corner() {
    let horizontal = across(1, border(4), (100, 200), &DOUBLE);
    let vertical = down(2, border(4), (100, 200), &DOUBLE);
    // The outer lines run out to the corner; the inner lines meet at the inner square.
    assert_eq!(
        pattern(&horizontal, &vertical, &[]),
        [[true, true], [true, true], [true, false], [true, false]]
    );
    let found = joints(&horizontal, &vertical, &[], false);
    assert!(keeps(&found, Some(1), edges(104, 100, 106, 102)));
}

#[test]
fn of_two_sides_that_differ_the_wider_or_the_running_one_is_over() {
    let horizontal = across(1, border(4), (0, 200), &DOUBLE);
    let vertical = down(2, border(6), (100, 200), &DOUBLE);
    let above = [100, 104].map(|x| Point {
        x: Length::from_units(x),
        y: Length::from_units(100),
    });
    // At a cross of sides as wide as each other, the lines across run through and the lines
    // down stop at their edges.
    assert_eq!(
        pattern(&horizontal, &vertical, &above),
        [[true; 2], [true; 2], [true; 2], [false; 2]]
    );
    // At a cross with the wider side down, the lines down run through and the lines across
    // stop at their edges.
    let wide = down(2, border(6), (100, 200), &[(98, 100), (104, 110)]);
    let above = [98, 104].map(|x| Point {
        x: Length::from_units(x),
        y: Length::from_units(100),
    });
    let found = joints(&horizontal, &wide, &above, false);
    assert!(!keeps(&found, Some(1), edges(100, 100, 104, 102)));
    assert!(keeps(&found, Some(2), edges(98, 102, 100, 104)));
    // At a T whose vertical side runs on, the vertical side is over.
    let stem = across(1, border(4), (100, 200), &DOUBLE);
    let above = [100, 104].map(|x| Point {
        x: Length::from_units(x),
        y: Length::from_units(100),
    });
    assert_eq!(
        pattern(&stem, &vertical, &above),
        [[true; 2], [true; 2], [false; 2], [true; 2]]
    );
}

#[test]
fn single_lines_dashed_sides_and_lines_without_a_side_make_no_joint() {
    let one = [(100, 102)];
    let lines = across(1, border(4), (0, 200), &one);
    assert_eq!(
        joints(&lines, &down(2, border(4), (100, 200), &one), &[], true),
        []
    );
    let mut dashed = across(1, border(4), (0, 200), &DOUBLE);
    for line in &mut dashed {
        line.dash = Some(crate::props::DashStyle::Dashed);
    }
    assert_eq!(
        joints(
            &dashed,
            &down(2, border(4), (100, 200), &DOUBLE),
            &[],
            false
        ),
        []
    );
    let unmarked: Vec<DrawnLine> = across(1, border(4), (0, 200), &DOUBLE)
        .into_iter()
        .map(|line| DrawnLine { side: None, ..line })
        .collect();
    assert_eq!(
        joints(
            &unmarked,
            &down(2, border(4), (100, 200), &DOUBLE),
            &[],
            true
        ),
        []
    );
    assert!(keeps(&[], None, edges(0, 0, 1, 1)));
}

/// The lines of `lines` drawn as dashes, in red.
fn dashed(lines: Vec<DrawnLine>) -> Vec<DrawnLine> {
    lines
        .into_iter()
        .map(|line| DrawnLine {
            dash: Some(crate::props::DashStyle::Dashed),
            color: Rgb { r: 255, g: 0, b: 0 },
            ..line
        })
        .collect()
}

#[test]
fn a_side_of_two_lines_is_over_a_dashed_side_at_a_cross_however_wide() {
    let horizontal = across(1, border(4), (0, 200), &DOUBLE);
    // A line down 14 units wide spans more across the cross than the box of the two lines
    // across, 6 units high.
    let wide = [(96, 110)];
    let gap = edges(96, 102, 110, 104);
    // A solid side down is over, and its line crosses the gap between the lines across.
    let solid = joints(
        &horizontal,
        &down(2, border(14), (0, 200), &wide),
        &[],
        true,
    );
    assert!(keeps(&solid, Some(2), gap));
    // A dashed side down stops at the lines across, which run through.
    let line = dashed(down(2, border(14), (0, 200), &wide));
    assert!(!keeps(&joints(&horizontal, &line, &[], true), Some(2), gap));
    // Without the joints of dashed sides, the dashed line crosses the gap.
    assert_eq!(joints(&horizontal, &line, &[], false), []);
}

#[test]
fn a_dashed_side_that_runs_on_through_a_t_is_over() {
    // The two lines across start at a dashed line down at the table's edge.
    let horizontal = across(1, border(4), (96, 200), &DOUBLE);
    let line = dashed(down(2, border(2), (0, 200), &[(96, 98)]));
    let found = joints(&horizontal, &line, &[], true);
    // The dashed line runs through: its piece between the lines across stays, and the
    // squares where the lines across meet it take its color.
    assert!(keeps(&found, Some(2), edges(96, 102, 98, 104)));
    let red = Rgb { r: 255, g: 0, b: 0 };
    assert_eq!(square_color(&found, &square(96, 100)), Some(red));
    assert_eq!(square_color(&found, &square(96, 104)), Some(red));
    // Without the joints of dashed sides, the squares keep the color of the lines across.
    let apart = joints(&horizontal, &line, &[], false);
    assert_eq!(square_color(&apart, &square(96, 100)), Some(Rgb::default()));
}

const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const BLUE: Rgb = Rgb { r: 0, g: 0, b: 255 };

/// The lines of `lines` in `color`.
fn colored(lines: Vec<DrawnLine>, color: Rgb) -> Vec<DrawnLine> {
    lines
        .into_iter()
        .map(|line| DrawnLine { color, ..line })
        .collect()
}

/// The squares of the joints of `horizontal` and `vertical` where each line draws what a joint
/// inks of it as one piece, with the heads of the lines down that start the row down to 108
/// units: each square's edges in units, its color and the times it is drawn.
fn line_pieces(
    horizontal: &[DrawnLine],
    vertical: &[DrawnLine],
    above: &[Point],
) -> Vec<([i64; 4], Rgb, usize)> {
    let found = joints(horizontal, vertical, above, false);
    let crossings = horizontal
        .iter()
        .flat_map(|h| {
            vertical.iter().map(move |v| Junction {
                edges: Edges {
                    left: v.edges.left,
                    top: h.edges.top,
                    right: v.edges.right,
                    bottom: h.edges.bottom,
                },
                ..square(0, 0)
            })
        })
        .collect();
    with_line_pieces(crossings, &found, Some(Length::from_units(108)))
        .into_iter()
        .map(|square| {
            let e = square.edges;
            (
                [e.left, e.top, e.right, e.bottom].map(Length::units),
                square.color,
                square.count,
            )
        })
        .collect()
}

#[test]
fn each_line_of_a_corner_of_sides_that_nest_draws_its_piece_and_a_line_down_runs_on_to_its_head() {
    let horizontal = colored(across(1, border(4), (100, 200), &DOUBLE), RED);
    let vertical = colored(down(2, border(4), (100, 200), &DOUBLE), BLUE);
    // The squares of the crossings give way to one piece of each line: the lines across from
    // their lines down to the box's edge, and the lines down from their lines across on to
    // their heads.
    assert_eq!(
        line_pieces(&horizontal, &vertical, &[]),
        [
            ([100, 100, 106, 102], RED, 1),
            ([104, 104, 106, 106], RED, 1),
            ([100, 100, 102, 108], BLUE, 1),
            ([104, 104, 106, 108], BLUE, 1),
        ]
    );
}

#[test]
fn at_a_t_of_sides_that_nest_the_running_side_draws_the_pieces_in_the_color_across() {
    // A T across: the side across runs on, and the lines down start below it.
    let horizontal = colored(across(1, border(4), (0, 200), &DOUBLE), RED);
    let vertical = colored(down(2, border(4), (100, 200), &DOUBLE), BLUE);
    // The outer line across runs through once, the inner one draws a piece at each line down,
    // and each line down starts with a head from the box's foot.
    assert_eq!(
        line_pieces(&horizontal, &vertical, &[]),
        [
            ([100, 100, 106, 102], RED, 1),
            ([100, 104, 102, 106], RED, 1),
            ([104, 104, 106, 106], RED, 1),
            ([100, 106, 102, 108], BLUE, 1),
            ([104, 106, 106, 108], BLUE, 1),
        ]
    );
    // A T down: the side down runs on from the row above, and the lines across start at it.
    let stem = colored(across(1, border(4), (100, 200), &DOUBLE), RED);
    let above = [100, 104].map(|x| Point {
        x: Length::from_units(x),
        y: Length::from_units(100),
    });
    // The outer line down runs through once and the inner one draws a piece at each line
    // across, all in the color of the side across; the heads keep the color down.
    assert_eq!(
        line_pieces(&stem, &vertical, &above),
        [
            ([100, 100, 102, 106], RED, 1),
            ([104, 100, 106, 102], RED, 1),
            ([104, 104, 106, 106], RED, 1),
            ([100, 106, 102, 108], BLUE, 1),
            ([104, 106, 106, 108], BLUE, 1),
        ]
    );
}

#[test]
fn a_single_line_across_over_a_side_of_two_lines_draws_its_piece_as_wide_as_it_is_thick() {
    // At a T across, the single line across draws a piece as wide as it is thick, and the rest
    // of the box only cuts the lines down, which start with heads from its foot.
    let horizontal = across(1, border(2), (0, 200), &[(100, 102)]);
    let vertical = down(2, border(4), (100, 200), &DOUBLE);
    assert_eq!(
        line_pieces(&horizontal, &vertical, &[]),
        [
            ([100, 100, 102, 102], Rgb::default(), 1),
            ([100, 100, 106, 102], Rgb::default(), 0),
            ([100, 102, 102, 108], Rgb::default(), 1),
            ([104, 102, 106, 108], Rgb::default(), 1),
        ]
    );
    // At the bottom-left corner, where the side down ends, the line across draws the box with
    // its first piece: the box's square is not drawn and does not cut it.
    let corner = across(1, border(2), (100, 300), &[(104, 106)]);
    let ending = down(2, border(4), (0, 106), &DOUBLE);
    assert_eq!(
        line_pieces(&corner, &ending, &[]),
        [([100, 104, 106, 106], Rgb::default(), 0)]
    );
}
