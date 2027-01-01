use f_office_paint::{Item, PathCommand, Rgb};
use f_office_units::{Edges, Length};
use f_office_warnings::Warnings;

use super::{definition, definitions::DEFINITIONS, geometry, read, text_rect};
use crate::custom::{CustomGeometry, Place, items};
use crate::shape::SHAPE_TYPES;

/// The box at the origin of `width` by `height` units, unturned.
fn place(width: i64, height: i64) -> Place {
    let units = Length::from_units;
    Place {
        frame: Edges::placed(Length::ZERO, Length::ZERO, units(width), units(height)).unwrap(),
        flip: [false, false],
        quarters: 0,
    }
}

/// The ends of the moves and lines of the fill of `geometry` in `place`, in units.
fn corners(geometry: &CustomGeometry, place: &Place) -> Vec<(i64, i64)> {
    let red = Rgb { r: 255, g: 0, b: 0 };
    let items = items(geometry, place, Some(red), None).unwrap();
    let Some(Item::Path(fill)) = items.first() else {
        panic!("{items:?}");
    };
    fill.commands
        .iter()
        .filter_map(|command| match command {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some((p.x.units(), p.y.units())),
            _ => None,
        })
        .collect()
}

#[test]
fn reads_every_definition_and_draws_it_in_boxes_of_any_shape() {
    assert_eq!(DEFINITIONS.len(), 186);
    assert!(DEFINITIONS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let black = Rgb::BLACK;
    for (name, _) in DEFINITIONS {
        let mut warnings = Warnings::new();
        let found = geometry(name, &[], &mut warnings).unwrap_or_else(|| panic!("{name}"));
        // Only a fill mode that F-Office draws as another warns.
        assert!(
            warnings
                .iter()
                .all(|(warning, _)| warning.kind() == "drawingml-value-not-supported"),
            "{name}"
        );
        for [width, height] in [[1_200, 800], [800, 1_200], [0, 800], [800, 0], [0, 0]] {
            let line = Some((black, Length::from_units(10)));
            assert!(
                items(&found, &place(width, height), Some(black), line).is_ok(),
                "{name} {width} {height}"
            );
        }
    }
}

/// The ECMA table holds every `ST_ShapeType` name except `upArrow`, and [`definition`] covers
/// all 187 names of `ST_ShapeType` and no other name.
#[test]
fn defines_each_shape_type_and_no_other_name() {
    let defined: Vec<&str> = DEFINITIONS.iter().map(|&(name, _)| name).collect();
    let missing_from_file: Vec<&str> = SHAPE_TYPES
        .into_iter()
        .filter(|name| !defined.contains(name))
        .collect();
    assert_eq!(missing_from_file, ["upArrow"]);
    let missing_overall: Vec<&str> = SHAPE_TYPES
        .into_iter()
        .filter(|name| definition(name).is_none())
        .collect();
    assert_eq!(missing_overall, [] as [&str; 0]);
    let outside: Vec<&str> = defined
        .into_iter()
        .filter(|name| !SHAPE_TYPES.contains(name))
        .collect();
    assert_eq!(outside, [] as [&str; 0]);
}

#[test]
fn has_no_definition_of_a_name_outside_shape_types() {
    let mut warnings = Warnings::new();
    assert!(geometry("upArrow", &[], &mut warnings).is_some());
    assert!(warnings.is_empty());
    assert!(geometry("nothing", &[], &mut warnings).is_none());
    assert!(definition("upDownArrow").is_some());
}

#[test]
fn draws_up_arrow_as_vertical_mirror_of_down_arrow_with_text_rect_and_clamps() {
    let mut warnings = Warnings::new();
    let up = geometry("upArrow", &[], &mut warnings).unwrap();
    let down = geometry("downArrow", &[], &mut warnings).unwrap();
    assert!(warnings.is_empty());
    // Portrait 800 x 1800 units: ss = 800, default head height = 400, shaft x = [200, 600].
    let up_pts = corners(&up, &place(800, 1_800));
    assert_eq!(
        up_pts,
        [
            (0, 400),
            (400, 0),
            (800, 400),
            (600, 400),
            (600, 1_800),
            (200, 1_800),
            (200, 400),
        ]
    );
    // Every vertex is the vertical mirror (y -> h - y) of `downArrow`.
    let down_mirrored: Vec<(i64, i64)> = corners(&down, &place(800, 1_800))
        .into_iter()
        .map(|(x, y)| (x, 1_800 - y))
        .collect();
    assert!(up_pts.iter().all(|pt| down_mirrored.contains(pt)));
    // Text rectangle: x1 = 200, y1 = 400 - (200 * 400 / 400) = 200, x2 = 600, b = 1800.
    let rect = text_rect("upArrow", &[]).unwrap();
    let insets = rect
        .insets_in(Length::from_units(800), Length::from_units(1_800))
        .unwrap();
    assert_eq!(
        (
            insets.left.units(),
            insets.top.units(),
            insets.right.units(),
            insets.bottom.units()
        ),
        (200, 200, 200, 0),
    );
    // Clamping: adj1 > 100000 pins to 100000, adj2 > maxAdj2 pins head base to bottom edge.
    let clamped = geometry(
        "upArrow",
        &[("adj1", "val 120000"), ("adj2", "val 300000")],
        &mut warnings,
    )
    .unwrap();
    assert_eq!(
        corners(&clamped, &place(800, 1_600)),
        [
            (0, 1_600),
            (400, 0),
            (800, 1_600),
            (800, 1_600),
            (800, 1_600),
            (0, 1_600),
            (0, 1_600),
        ]
    );
}

#[test]
fn draws_a_chevron_with_the_adjust_value_of_its_shape() {
    // A box 2,000 by 1,000 units is 1,000 by 500 EMUs. The point of the chevron lies `adj`
    // 100,000ths of the shorter side, 50,000 by default, from the right edge: 250 EMUs.
    let mut warnings = Warnings::new();
    let chevron = geometry("chevron", &[], &mut warnings).unwrap();
    assert_eq!(
        corners(&chevron, &place(2_000, 1_000)),
        [
            (0, 0),
            (1_500, 0),
            (2_000, 500),
            (1_500, 1_000),
            (0, 1_000),
            (500, 500)
        ]
    );
    let narrow = geometry("chevron", &[("adj", "val 25000")], &mut warnings).unwrap();
    assert_eq!(corners(&narrow, &place(2_000, 1_000))[1], (1_750, 0));
    assert!(warnings.is_empty());
    // An adjust value whose formula does not read keeps the default, with a warning.
    let unread = geometry("chevron", &[("adj", "val wide")], &mut warnings).unwrap();
    assert_eq!(corners(&unread, &place(2_000, 1_000))[1], (1_500, 0));
    let kinds: Vec<_> = warnings.iter().map(|(warning, _)| warning.kind()).collect();
    assert_eq!(kinds, ["drawingml-invalid-value"]);
}

#[test]
fn ends_the_arc_of_the_preset_arc_where_its_own_guides_put_the_end() {
    // The definition of `arc` computes the end of its arc, (x2, y2), from the end angle with
    // `cat2` and `sat2`; a path added to the definition marks that point. The arc, drawn from
    // its start with `arcTo`, must end there on an ellipse three times as wide as high.
    let text = format!(
        "{}p 0 0 norm true\nM x2 y2\nL x2 y2\n",
        definition("arc").unwrap()
    );
    let adjust = [("adj1", "val 1000000"), ("adj2", "val 7000000")];
    let mut warnings = Warnings::new();
    let arc = read(&text, &adjust, &mut warnings).unwrap();
    let red = Rgb { r: 255, g: 0, b: 0 };
    let items = items(&arc, &place(3_000, 1_000), Some(red), None).unwrap();
    let Some(Item::Path(fill)) = items.first() else {
        panic!("{items:?}");
    };
    // The fill holds the filled path of the arc, then the mark.
    let end = fill
        .commands
        .iter()
        .rev()
        .find_map(|command| match command {
            PathCommand::CubicTo(_, _, end) => Some((end.x.units(), end.y.units())),
            _ => None,
        });
    let mark = fill
        .commands
        .iter()
        .rev()
        .find_map(|command| match command {
            PathCommand::MoveTo(mark) => Some((mark.x.units(), mark.y.units())),
            _ => None,
        });
    let ((x, y), (mark_x, mark_y)) = (end.unwrap(), mark.unwrap());
    assert!(
        (x - mark_x).abs() <= 1 && (y - mark_y).abs() <= 1,
        "{x} {y} {mark_x} {mark_y}"
    );
}

#[test]
fn draws_left_and_right_braces_with_zero_adj1_inside_their_box() {
    // With `adj1 = 0`, `y1` is 0 so the four brace arcs have `hR = 0` and must stay strictly
    // inside `[0, width]` rather than flipping across `hc` at `stAng = cd2`.
    let red = Rgb { r: 255, g: 0, b: 0 };
    for prst in ["leftBrace", "rightBrace"] {
        let mut warnings = Warnings::new();
        let geom = geometry(
            prst,
            &[("adj1", "val 0"), ("adj2", "val 50000")],
            &mut warnings,
        )
        .unwrap();
        assert!(warnings.is_empty());
        let drawn = items(&geom, &place(400, 1_000), Some(red), None).unwrap();
        let Item::Path(fill) = &drawn[0] else {
            panic!("{drawn:?}");
        };
        let endpoints: Vec<(i64, i64)> = fill
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PathCommand::MoveTo(p)
                | PathCommand::LineTo(p)
                | PathCommand::QuadTo(_, p)
                | PathCommand::CubicTo(_, _, p) => Some((p.x.units(), p.y.units())),
                PathCommand::Close => None,
            })
            .collect();
        assert!(
            endpoints
                .iter()
                .all(|&(x, y)| (0..=400).contains(&x) && (0..=1_000).contains(&y)),
            "{prst} endpoints out of box: {endpoints:?}"
        );
        // Both braces must reach their tip edge (`x = 0` for `leftBrace`, `x = 400` for
        // `rightBrace`) at the midpoint `y = 500`.
        let tip_x = if prst == "leftBrace" { 0 } else { 400 };
        assert!(
            endpoints.contains(&(tip_x, 500)),
            "{prst} missing tip ({tip_x}, 500) in {endpoints:?}"
        );
    }
}

#[test]
fn lays_the_text_rectangle_of_a_preset_on_its_box() {
    let points = |p: i64| Length::from_points(p).unwrap();
    let (width, height) = (points(180), points(90));
    // The triangle's rectangle runs from a quarter of the width to three quarters of it, and
    // from the middle of the height to the bottom.
    let triangle = text_rect("triangle", &[]).unwrap();
    assert_eq!(
        triangle.insets_in(width, height),
        Some(Edges {
            left: points(45),
            top: points(45),
            right: points(45),
            bottom: Length::ZERO,
        })
    );
    // An adjust value moves the apex, and the rectangle with it.
    let leaning = text_rect("triangle", &[("adj", "val 20000")]).unwrap();
    assert_eq!(
        leaning.insets_in(width, height).map(|edges| edges.left),
        Some(points(18))
    );
    let whole = text_rect("rect", &[]).unwrap();
    assert_eq!(whole.insets_in(width, height), Some(Edges::default()));
    assert_eq!(text_rect("no such preset", &[]), None);
}

#[test]
fn draws_circular_arrows_and_every_preset_at_page_sizes() {
    let black = Rgb::BLACK;
    let line = Some((black, Length::from_units(10)));
    // Sizes in box units (2 units per EMU): 1 pt, ~0.5 in x 0.45 in, 1 in, and 10 in.
    let sizes = [
        [25_400, 25_400],
        [956_918, 832_104],
        [1_828_800, 1_828_800],
        [18_288_000, 18_288_000],
    ];
    for (name, _) in DEFINITIONS {
        let mut warnings = Warnings::new();
        let found = geometry(name, &[], &mut warnings).unwrap();
        for [width, height] in sizes {
            assert!(
                items(&found, &place(width, height), Some(black), line).is_ok(),
                "{name} {width} {height}"
            );
        }
    }
    // Even beyond 50 in, the circular arrows' degree-4 intermediates stay exact in `Wide`.
    for name in [
        "circularArrow",
        "leftCircularArrow",
        "leftRightCircularArrow",
    ] {
        let mut warnings = Warnings::new();
        let found = geometry(name, &[], &mut warnings).unwrap();
        let drawn = items(&found, &place(91_440_000, 73_152_000), Some(black), line).unwrap();
        assert!(!drawn.is_empty(), "{name}");
        assert!(
            text_rect(name, &[])
                .unwrap()
                .insets_in(Length::from_units(956_918), Length::from_units(832_104),)
                .is_some(),
            "{name} text_rect"
        );
    }
}
