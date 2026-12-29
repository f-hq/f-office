use f_office_drawingml::warp::TextWarp;
use f_office_paint::{
    FillRule, Glyph, GlyphRun, Group, GroupPlaces, Item, Opacity, PathCommand, PathItem, Point,
    Rect, Rgb,
};
use f_office_units::{Edges, Length};
use f_office_xml::{Document, Limits};

use super::{WarpedRun, frame, hidden_text, items};
use crate::grid::Device;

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
        color,
        baseline: Length::from_units(y + side),
    }
}

/// The frame of a warp puts each edge of the text area on its nearest dot, a half up.
#[test]
fn the_frame_lies_on_the_nearest_dots_of_the_text_area() {
    let device = Device::per_inch(600).unwrap();
    let dot = device.dots(1).units();
    let area = edges(10 * dot + 1, 20 * dot + dot / 2, 30 * dot - dot / 2, 40 * dot - 1);
    assert_eq!(
        frame(area, &device),
        edges(10 * dot, 21 * dot, 30 * dot, 40 * dot)
    );
}

/// Under the plain warp, the box of the ink of all the runs, control points with it, fills the
/// frame: each run keeps its color and its share of the box, and fills by the even-odd rule.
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
    let drawn = items(&warp("textPlain", Some(40_000)), &runs, edges(0, 0, 10_000, 1_000));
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
        color: Rgb::BLACK,
        baseline: Length::ZERO,
    };
    let drawn = items(&warp("textPlain", None), &[empty], edges(0, 0, 100, 100));
    assert_eq!(drawn, Some(Vec::new()));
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
