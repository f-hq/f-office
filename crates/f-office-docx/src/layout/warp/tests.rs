use f_office_drawingml::effect::{ShadowColor, ShadowOffset};
use f_office_drawingml::warp::TextWarp;
use f_office_effects::Picture;
use f_office_paint::{
    FillRule, Glyph, GlyphRun, Group, GroupPlaces, Item, Join, Opacity, Outline, PathCommand,
    PathItem, Point, Rect, Rgb, fill_commands,
};
use f_office_units::{Edges, Length};
use f_office_xml::{Document, Limits};

use super::{WarpedRun, frame, hidden_text, items};
use crate::grid::Device;
use crate::layout::shadow::{stroked_picture, trim_effect_image};
use crate::text::{DrawnShadow, ShadowForm};

fn point(x: i64, y: i64) -> Point {
    Point {
        x: Length::from_units(x),
        y: Length::from_units(y),
    }
}

fn edges(left: i64, top: i64, right: i64, bottom: i64) -> Edges<Length> {
    Edges {
        left: Length::from_units(left),
        top: Length::from_units(top),
        right: Length::from_units(right),
        bottom: Length::from_units(bottom),
    }
}

/// The warp `prst` with the adjust value `adj`, if any, read from its markup.
fn warp(prst: &str, adj: Option<i64>) -> TextWarp {
    let list = adj.map_or_else(String::new, |adj| {
        format!(r#"<a:gd name="adj" fmla="val {adj}"/>"#)
    });
    let xml = format!(
        r#"<a:prstTxWarp xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" prst="{prst}"><a:avLst>{list}</a:avLst></a:prstTxWarp>"#
    );
    let doc = Document::parse(xml.as_bytes(), &Limits::default()).unwrap();
    TextWarp::read(&doc, doc.root().unwrap()).unwrap()
}

/// A run of one closed square from `(x, y)` with the side `side`.
fn square(x: i64, y: i64, side: i64, color: Rgb) -> WarpedRun {
    WarpedRun {
        commands: vec![
            PathCommand::MoveTo(point(x, y)),
            PathCommand::LineTo(point(x + side, y)),
            PathCommand::LineTo(point(x + side, y + side)),
            PathCommand::LineTo(point(x, y + side)),
            PathCommand::Close,
        ],
        fill: Some(color),
        outline: None,
        shadow: None,
        baseline: Length::from_units(y + side),
    }
}

/// The frame of a warp takes each edge of the box on its nearest whole twip, moves it inside by
/// its pad on the nearest whole twip, an exact half twip down, and puts it on its nearest dot, a
/// half up: with no pad an edge 0.4 twip past a whole twip keeps that twip, a pad of 7.5 twips
/// moves an edge 7 twips, one of 7.6 twips 8, and the edges between dots round to the nearest.
#[test]
fn the_frame_lies_on_the_nearest_dots_inside_pads_of_whole_twips() {
    let device = Device::per_inch(600).unwrap();
    let twip = Length::UNITS_PER_TWIP;
    // 4,320 twips are 1,800 dots; 7 twips are 2 11/12 dots and 8 twips 3 1/3 dots.
    let box_edges = edges(twip * 2 / 5, 0, 4_320 * twip, 1_440 * twip);
    let pads = edges(0, twip * 15 / 2, twip * 15 / 2, twip * 38 / 5);
    let dot = device.dots(1).units();
    assert_eq!(
        frame(box_edges, pads, &device),
        edges(0, 3 * dot, 1_797 * dot, 597 * dot)
    );
}

/// Under the plain warp, the box of the ink of all the runs fills the frame: each run keeps its color and its share of the box, and fills by the even-odd rule.
#[test]
fn a_plain_warp_stretches_the_ink_of_all_runs_over_the_frame() {
    let black = Rgb::BLACK;
    let red = Rgb::from_hex("FF0000").unwrap();
    let runs = [square(0, 0, 100, black), square(300, 100, 100, red)];
    let drawn = items(&warp("textPlain", None), &runs, edges(0, 0, 8_000, 2_000)).unwrap();
    let path = |commands: Vec<PathCommand>, color| {
        Item::Path(PathItem {
            commands,
            color,
            fill_rule: FillRule::EvenOdd,
        })
    };
    assert_eq!(
        drawn,
        vec![
            path(
                vec![
                    PathCommand::MoveTo(point(0, 0)),
                    PathCommand::LineTo(point(2_000, 0)),
                    PathCommand::LineTo(point(2_000, 1_000)),
                    PathCommand::LineTo(point(0, 1_000)),
                    PathCommand::Close,
                ],
                black
            ),
            path(
                vec![
                    PathCommand::MoveTo(point(6_000, 1_000)),
                    PathCommand::LineTo(point(8_000, 1_000)),
                    PathCommand::LineTo(point(8_000, 2_000)),
                    PathCommand::LineTo(point(6_000, 2_000)),
                    PathCommand::Close,
                ],
                red
            ),
        ]
    );
}

/// Below a half, the adjust value of the plain warp moves its top rail right and its bottom
/// rail left, so the ink leans: its top left corner goes to the start of the top rail.
#[test]
fn an_adjust_value_below_a_half_leans_the_ink() {
    let runs = [square(0, 0, 100, Rgb::BLACK)];
    let drawn = items(
        &warp("textPlain", Some(40_000)),
        &runs,
        edges(0, 0, 10_000, 1_000),
    );
    let Some([Item::Path(path)]) = drawn.as_deref() else {
        panic!("one path: {drawn:?}");
    };
    assert_eq!(
        path.commands[..4],
        [
            PathCommand::MoveTo(point(2_000, 0)),
            PathCommand::LineTo(point(10_000, 0)),
            PathCommand::LineTo(point(8_000, 1_000)),
            PathCommand::LineTo(point(0, 1_000)),
        ]
    );
}

/// Runs without ink give no item.
#[test]
fn runs_without_ink_give_no_item() {
    let empty = WarpedRun {
        commands: Vec::new(),
        fill: Some(Rgb::BLACK),
        outline: None,
        shadow: None,
        baseline: Length::ZERO,
    };
    let drawn = items(&warp("textPlain", None), &[empty], edges(0, 0, 100, 100));
    assert_eq!(drawn, Some(Vec::new()));
}

/// The ink box is the box of the curves themselves: the arch of a quadratic curve through the
/// control point 300 units below its ends turns 150 units below them, and that turn fills the
/// frame's 2,000 units down, so the control points of the cubic curve that output draws, 200
/// units below the ends, land 2,667 units down, outside the frame.
#[test]
fn the_ink_box_takes_the_turning_point_of_a_quadratic_curve() {
    let arch = WarpedRun {
        commands: vec![
            PathCommand::MoveTo(point(0, 0)),
            PathCommand::QuadTo(point(300, 300), point(600, 0)),
            PathCommand::Close,
        ],
        fill: Some(Rgb::BLACK),
        outline: None,
        shadow: None,
        baseline: Length::ZERO,
    };
    let drawn = items(&warp("textPlain", None), &[arch], edges(0, 0, 6_000, 2_000));
    let Some([Item::Path(path)]) = drawn.as_deref() else {
        panic!("one path: {drawn:?}");
    };
    assert_eq!(
        path.commands,
        [
            PathCommand::MoveTo(point(0, 0)),
            PathCommand::CubicTo(point(2_000, 2_667), point(4_000, 2_667), point(6_000, 0)),
            PathCommand::Close,
        ]
    );
}

/// A run with an outline draws the outline of the stroke of its line along its warped glyphs
/// over their fill, filled in the line's color by the nonzero rule, half the line's width as
/// written on each side; a run without a fill draws its stroke alone.
#[test]
fn a_run_with_an_outline_strokes_its_warped_glyphs_over_their_fill() {
    let red = Rgb::from_hex("FF0000").unwrap();
    let line = Outline {
        width: Length::from_units(20),
        color: red,
        join: Join::Round,
    };
    let outlined = WarpedRun {
        outline: Some(line),
        ..square(0, 0, 100, Rgb::BLACK)
    };
    let frame = edges(0, 0, 1_000, 1_000);
    let drawn = items(
        &warp("textPlain", None),
        std::slice::from_ref(&outlined),
        frame,
    )
    .unwrap();
    let [Item::Path(fill), Item::Path(stroke)] = drawn.as_slice() else {
        panic!("a fill and a stroke: {drawn:?}");
    };
    assert_eq!(
        (fill.color, fill.fill_rule),
        (Rgb::BLACK, FillRule::EvenOdd)
    );
    assert_eq!((stroke.color, stroke.fill_rule), (red, FillRule::NonZero));
    // The stroke reaches 10 units past the corner on each side of the filled square.
    let xs: Vec<i64> = (stroke.commands.iter())
        .flat_map(PathCommand::points)
        .map(|p| p.x.units())
        .collect();
    assert_eq!(
        (xs.iter().min(), xs.iter().max()),
        (Some(&-10), Some(&1_010))
    );
    let unfilled = WarpedRun {
        fill: None,
        ..outlined
    };
    let drawn = items(&warp("textPlain", None), &[unfilled], frame).unwrap();
    assert_eq!(drawn, vec![Item::Path(stroke.clone())]);
}

/// A run with a sharp opaque shadow, which unwarped text casts as paths, draws it as a picture
/// of its warped glyphs before their fill, at the shadow's offset as written: the same picture
/// as a shadow of a picture without a blur at full opacity. The picture keeps its pixels and its
/// corner, and its box ends half of one of its own pixels in on the right and at the bottom.
#[test]
fn a_sharp_shadow_of_warped_glyphs_is_a_picture_at_its_offset_before_them() {
    let gray = Rgb::from_hex("7F7F7F").unwrap();
    let cast = |form| WarpedRun {
        shadow: Some(DrawnShadow {
            across: Length::from_units(30_000),
            down: Length::from_units(40_000),
            color: gray,
            form,
        }),
        ..square(0, 0, 100, Rgb::BLACK)
    };
    let frame = edges(0, 0, 100_000, 100_000);
    let drawn = items(&warp("textPlain", None), &[cast(ShadowForm::Paths)], frame).unwrap();
    let [Item::Image(picture), Item::Path(fill)] = drawn.as_slice() else {
        panic!("a picture and a fill: {drawn:?}");
    };
    assert_eq!(fill.color, Rgb::BLACK);
    let offset = ShadowOffset {
        across: Length::from_units(30_000),
        down: Length::from_units(40_000),
    };
    let color = ShadowColor {
        rgb: gray,
        opacity: Opacity::FULL,
    };
    let whole = stroked_picture(
        &fill.commands,
        FillRule::EvenOdd,
        Length::ZERO,
        offset,
        Length::ZERO,
        color,
    );
    let Some(Item::Image(whole)) = whole else {
        panic!("an untrimmed picture: {whole:?}");
    };
    let (across, down, _) = Picture::encoded_header(&whole.image.load_bytes().unwrap()).unwrap();
    assert_eq!(
        (picture.x, picture.y, picture.image.clone()),
        (whole.x, whole.y, whole.image.clone())
    );
    assert_eq!(
        (picture.width, picture.height),
        (
            whole.width - whole.width.div_round(2 * i64::from(across)),
            whole.height - whole.height.div_round(2 * i64::from(down)),
        )
    );
    let picture = ShadowForm::Picture {
        blur: Length::ZERO,
        opacity: Opacity::FULL,
        outline_width: Length::ZERO,
    };
    assert_eq!(
        items(&warp("textPlain", None), &[cast(picture)], frame),
        Some(drawn)
    );
}

/// A run without a fill casts the shadow of its line alone: the picture of the outline of the
/// line's stroke, filled by the nonzero rule and not stroked again, not of its filled glyphs.
#[test]
fn an_unfilled_run_casts_the_shadow_of_its_line_alone() {
    let red = Rgb::from_hex("FF0000").unwrap();
    let gray = Rgb::from_hex("7F7F7F").unwrap();
    let width = Length::from_units(2_000);
    let unfilled = WarpedRun {
        fill: None,
        outline: Some(Outline {
            width,
            color: red,
            join: Join::Round,
        }),
        shadow: Some(DrawnShadow {
            across: Length::from_units(30_000),
            down: Length::from_units(40_000),
            color: gray,
            form: ShadowForm::Picture {
                blur: Length::ZERO,
                opacity: Opacity::FULL,
                outline_width: width,
            },
        }),
        ..square(0, 0, 100, Rgb::BLACK)
    };
    let frame = edges(0, 0, 100_000, 100_000);
    let drawn = items(&warp("textPlain", None), &[unfilled], frame).unwrap();
    let [Item::Image(picture), Item::Path(stroke)] = drawn.as_slice() else {
        panic!("a picture and a stroke: {drawn:?}");
    };
    let offset = ShadowOffset {
        across: Length::from_units(30_000),
        down: Length::from_units(40_000),
    };
    let color = ShadowColor {
        rgb: gray,
        opacity: Opacity::FULL,
    };
    let cast = |commands: &[PathCommand], rule, width| {
        let Some(Item::Image(mut image)) =
            stroked_picture(commands, rule, width, offset, Length::ZERO, color)
        else {
            panic!("a picture of {commands:?}");
        };
        trim_effect_image(&mut image);
        image
    };
    assert_eq!(
        *picture,
        cast(&stroke.commands, FillRule::NonZero, Length::ZERO)
    );
    let glyphs = fill_commands(&square(0, 0, 100_000, Rgb::BLACK).commands);
    assert_ne!(*picture, cast(&glyphs, FillRule::EvenOdd, width));
}

/// A run moved down the page moves its points and its baseline.
#[test]
fn a_run_moves_down_with_its_baseline() {
    let mut run = square(0, 0, 10, Rgb::BLACK);
    run.move_down(Length::from_units(5));
    assert_eq!(run, square(0, 5, 10, Rgb::BLACK));
}

/// The unwarped text keeps its glyph runs unfilled and without an outline, inside the groups
/// that hold them, and leaves out its other items and the groups that keep nothing.
#[test]
fn the_unwarped_text_keeps_only_unfilled_glyph_runs() {
    let run = GlyphRun {
        font: f_office_fonts::FontId::from_index(0),
        size: Length::from_units(254_000),
        color: Rgb::BLACK,
        text: "H".to_owned(),
        glyphs: vec![Glyph {
            id: 43,
            x: Length::ZERO,
            y: Length::ZERO,
            text_start: 0,
            text_end: 1,
        }],
        outline: None,
        filled: true,
        effect: false,
        turn: None,
    };
    let rect = Item::Rect(Rect {
        x: Length::ZERO,
        y: Length::ZERO,
        width: Length::from_units(10),
        height: Length::from_units(10),
        color: Rgb::BLACK,
    });
    let group = |items| {
        Item::Group(Group {
            items,
            clip: None,
            places: GroupPlaces::Page,
            opacity: Opacity::FULL,
            mask: None,
        })
    };
    let hidden = hidden_text(vec![
        rect.clone(),
        group(vec![Item::Glyphs(run.clone()), rect.clone()]),
        group(vec![rect]),
    ]);
    assert_eq!(
        hidden,
        vec![group(vec![Item::Glyphs(GlyphRun {
            filled: false,
            ..run
        })])]
    );
}
