use f_office_paint::{PathCommand, Point};
use f_office_units::{Edges, Length};
use f_office_warnings::Warnings;

use super::rails;

fn point(x: i64, y: i64) -> Point {
    Point {
        x: Length::from_units(x),
        y: Length::from_units(y),
    }
}

fn frame() -> Edges<Length> {
    Edges {
        left: Length::from_units(1_000),
        top: Length::from_units(2_000),
        right: Length::from_units(11_000),
        bottom: Length::from_units(4_000),
    }
}

/// At its default adjust value, the warp `textPlain` runs its two rails along the top and the
/// bottom of the box, from its left to its right.
#[test]
fn plain_rails_run_along_the_top_and_the_bottom() {
    let mut warnings = Warnings::default();
    let rails = rails("textPlain", &[], frame(), &mut warnings).unwrap();
    assert_eq!(
        rails,
        vec![
            vec![
                PathCommand::MoveTo(point(1_000, 2_000)),
                PathCommand::LineTo(point(11_000, 2_000)),
            ],
            vec![
                PathCommand::MoveTo(point(1_000, 4_000)),
                PathCommand::LineTo(point(11_000, 4_000)),
            ],
        ]
    );
    assert!(warnings.is_empty());
}

/// An adjust value below a half moves the top rail to the right and the bottom rail to the left,
/// each as long as twice the distance from the left to the adjust value's place.
#[test]
fn an_adjust_value_below_a_half_shifts_the_rails_apart() {
    let mut warnings = Warnings::default();
    let rails = rails("textPlain", &[("adj", "val 40000")], frame(), &mut warnings).unwrap();
    assert_eq!(
        rails,
        vec![
            vec![
                PathCommand::MoveTo(point(3_000, 2_000)),
                PathCommand::LineTo(point(11_000, 2_000)),
            ],
            vec![
                PathCommand::MoveTo(point(1_000, 4_000)),
                PathCommand::LineTo(point(9_000, 4_000)),
            ],
        ]
    );
}

/// The standard defines no `textNoShape`, which warps nothing.
#[test]
fn no_shape_has_no_rails() {
    let mut warnings = Warnings::default();
    assert_eq!(rails("textNoShape", &[], frame(), &mut warnings), None);
}
