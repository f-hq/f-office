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

#[test]
fn metafile_symbol_text_remaps_pua_and_preserves_glyph_byte_spans() {
    use std::borrow::Cow;

    use f_office_emf::{FontHeight, Horizontal, Spacing, Text, TextAlign, Vertical};
    use f_office_paint::{Item, Rgb};
    use f_office_units::Length;

    use crate::body::{Section, Sections};
    use crate::layout::testing::{Fake, base_context};
    use crate::layout::{Layout, SectionLayout};
    use crate::numbering::Numbering;
    use crate::quirks::SymbolText;
    use crate::styles::{FontTable, Settings, Styles, Theme};
    use crate::text::{Shaper, ShaperSettings};

    let styles = Styles::default();
    let theme = Theme::default();
    let font_table = FontTable::default();
    let settings = Settings::default();
    let shaper_settings = ShaperSettings::base_with(|p| p.with_variant(SymbolText::TableOrSymbol));
    let mut context = base_context(&styles, &settings);
    context.quirks.symbol_text = SymbolText::TableOrSymbol;
    let sections = Sections::one(SectionLayout::plain(&Section::default(), 0));
    let mut layout = Layout::with_sections(
        (&context, &context),
        Cow::Owned(sections),
        Shaper::new(&Fake, &theme, &font_table, &shaper_settings),
        Numbering::default(),
    );

    let run_slices = |layout: &mut Layout<'_>, family: &str, raw: &str| -> (String, Vec<String>) {
        let text = Text {
            text: raw.to_owned(),
            glyph_indices: None,
            face: family.to_owned(),
            height: FontHeight::Em(Length::from_points(12).unwrap().units()),
            logical_height: None,
            logical_width: None,
            weight: 400,
            italic: false,
            underline: false,
            strikeout: false,
            charset: 2,
            pitch_and_family: 0,
            color: Rgb::BLACK,
            background: None,
            x: 0,
            y: 0,
            align: TextAlign {
                horizontal: Horizontal::Left,
                vertical: Vertical::Baseline,
            },
            spacing: Spacing::Own,
            turn: None,
        };
        let run = layout
            .metafile_text(&text)
            .into_iter()
            .find_map(|item| match item {
                Item::Glyphs(run) => Some(run),
                _ => None,
            })
            .expect("metafile glyph run");
        let slices = run
            .glyphs
            .iter()
            .map(|g| run.text[g.text_start as usize..g.text_end as usize].to_owned())
            .collect();
        (run.text, slices)
    };

    let (sym_text, sym_slices) = run_slices(
        &mut layout,
        "Symbol",
        "\u{F03D}\u{F02B}\u{F02D}\u{F070}\u{F028}\u{F029}",
    );
    assert_eq!(sym_text, "=+\u{2212}\u{F070}()");
    assert_eq!(sym_slices, ["=", "+", "\u{2212}", "\u{F070}", "(", ")"]);

    let (wingdings_text, wingdings_slices) =
        run_slices(&mut layout, "Wingdings", "\u{F0FC}\u{F0A7}\u{F0A8}");
    assert_eq!(wingdings_text, "\u{2713}\u{25AA}\u{F0A8}");
    assert_eq!(wingdings_slices, ["\u{2713}", "\u{25AA}", "\u{F0A8}"]);

    let (other_symbol_text, _) = run_slices(&mut layout, "Wingdings 2", "\u{F03D}\u{F0FC}");
    assert_eq!(other_symbol_text, "\u{F03D}\u{F0FC}");

    let (one_byte_text, one_byte_slices) = run_slices(&mut layout, "Symbol", "=+-p");
    assert_eq!(one_byte_text, "=+-p");
    assert_eq!(one_byte_slices, ["=", "+", "-", "p"]);
}

fn sample_color_items() -> Vec<f_office_paint::Item> {
    use f_office_fonts::FontId;
    use f_office_paint::{
        FillRule, GlyphRun, GradientItem, GradientStop, Group, GroupPlaces, Image, ImageItem, Item,
        Join, Opacity, Outline, PathItem, Point, Rect, Rgb,
    };
    use f_office_units::Length;

    let white = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };
    let red = Rgb { r: 255, g: 0, b: 0 };
    let blue = Rgb {
        r: 0,
        g: 100,
        b: 200,
    };
    vec![
        Item::Rect(Rect {
            x: Length::ZERO,
            y: Length::ZERO,
            width: Length::from_units(10),
            height: Length::from_units(10),
            color: white,
        }),
        Item::Path(PathItem {
            commands: Vec::new(),
            color: red,
            fill_rule: FillRule::NonZero,
        }),
        Item::Glyphs(GlyphRun {
            font: FontId::from_index(0),
            size: Length::from_units(10),
            color: red,
            text: String::new(),
            glyphs: Vec::new(),
            outline: Some(Outline {
                width: Length::from_units(1),
                color: blue,
                join: Join::Miter,
            }),
            filled: true,
            effect: false,
            turn: None,
        }),
        Item::Gradient(GradientItem::new(
            Vec::new(),
            FillRule::NonZero,
            (Point::default(), Point::default()),
            vec![
                GradientStop::new(GradientStop::START, white),
                GradientStop::new(GradientStop::END, blue),
            ],
        )),
        Item::Group(Group {
            items: vec![Item::Image(ImageItem {
                x: Length::ZERO,
                y: Length::ZERO,
                width: Length::from_units(10),
                height: Length::from_units(10),
                clip: None,
                turn: None,
                image: Image::new(Vec::new()),
            })],
            clip: None,
            places: GroupPlaces::Own,
            opacity: Opacity::FULL,
            mask: None,
        }),
    ]
}

fn item_summary(item: &f_office_paint::Item) -> Option<f_office_paint::Rgb> {
    use f_office_paint::Item;
    match item {
        Item::Rect(rect) => Some(rect.color),
        Item::Path(path) => Some(path.color),
        Item::Glyphs(glyphs) => glyphs.outline.as_ref().map(|outline| outline.color),
        Item::Gradient(gradient) => Some(gradient.stops[1].color),
        _ => None,
    }
}

fn nested_image_color(item: &f_office_paint::Item) -> Option<&f_office_paint::ImageColor> {
    use f_office_paint::Item;
    match item {
        Item::Group(group) => match group.items.first()? {
            Item::Image(image) => Some(&image.image.color),
            _ => None,
        },
        _ => None,
    }
}

fn colored_items(color: &f_office_paint::ImageColor) -> Vec<f_office_paint::Item> {
    let mut items = sample_color_items();
    for item in &mut items {
        super::apply_image_color(item, color);
    }
    items
}

#[test]
fn applies_drawingml_luminance_to_every_metafile_item() {
    use f_office_paint::{ColorEffect, ImageColor, Rgb};

    let color = ImageColor::from_effects(vec![ColorEffect::Luminance {
        bright: 0,
        contrast: -20_000,
    }]);
    let items = colored_items(&color);
    let w = Rgb {
        r: 229,
        g: 229,
        b: 229,
    };
    let r = Rgb {
        r: 229,
        g: 25,
        b: 25,
    };
    let b = Rgb {
        r: 25,
        g: 105,
        b: 185,
    };
    let got: Vec<_> = items.iter().take(4).map(item_summary).collect();
    assert_eq!(got, vec![Some(w), Some(r), Some(b), Some(b)]);
    assert_eq!(nested_image_color(&items[4]), Some(&color));
}

#[test]
fn applies_drawingml_luminance_to_glyph_fill_and_gradient_start() {
    use f_office_paint::{ColorEffect, ImageColor, Item, Rgb};

    let color = ImageColor::from_effects(vec![ColorEffect::Luminance {
        bright: 0,
        contrast: -20_000,
    }]);
    let items = colored_items(&color);
    let fill = match &items[2] {
        Item::Glyphs(g) => Some(g.color),
        _ => None,
    };
    let start = match &items[3] {
        Item::Gradient(g) => Some(g.stops[0].color),
        _ => None,
    };
    assert_eq!(
        (fill, start),
        (
            Some(Rgb {
                r: 229,
                g: 25,
                b: 25
            }),
            Some(Rgb {
                r: 229,
                g: 229,
                b: 229
            }),
        )
    );
}

#[test]
fn applies_vml_fused_grayscale_luminance_to_metafile_items() {
    use f_office_paint::{ColorEffect, ImageColor, Item, Rect, Rgb};
    use f_office_units::Length;

    let color = ImageColor::from_vml_effects(vec![
        ColorEffect::Gray709,
        ColorEffect::Luminance {
            bright: 20_000,
            contrast: -40_000,
        },
    ]);
    let mut item = Item::Rect(Rect {
        x: Length::ZERO,
        y: Length::ZERO,
        width: Length::from_units(10),
        height: Length::from_units(10),
        color: Rgb {
            r: 37,
            g: 113,
            b: 211,
        },
    });
    super::apply_image_color(&mut item, &color);
    assert!(matches!(
        item,
        Item::Rect(r) if r.color == Rgb { r: 154, g: 154, b: 154 }
    ));
}

#[test]
fn clip_one_item_preserves_existing_shape_clip_in_page_group() {
    use f_office_paint::{
        FillRule, Group, GroupClip, GroupPlaces, Item, PathCommand, Point, Rect, Rgb,
    };
    use f_office_units::{Edges, Length};

    let pt = |v| Length::from_points(v).unwrap();
    let p = |x, y| Point { x: pt(x), y: pt(y) };
    let bounds = Edges::placed(pt(10), pt(20), pt(100), pt(80)).unwrap();
    let shape_clip = GroupClip {
        commands: vec![
            PathCommand::MoveTo(p(60, 20)),
            PathCommand::LineTo(p(110, 100)),
            PathCommand::LineTo(p(10, 100)),
            PathCommand::Close,
        ],
        fill_rule: FillRule::NonZero,
    };
    let inner = Item::Group(Group {
        items: vec![Item::Rect(Rect {
            x: pt(10),
            y: pt(20),
            width: pt(100),
            height: pt(80),
            color: Rgb { r: 0, g: 0, b: 0 },
        })],
        clip: Some(shape_clip.clone()),
        places: GroupPlaces::Page,
        opacity: f_office_paint::Opacity::FULL,
        mask: None,
    });
    let out = super::clip_one_item(
        inner,
        bounds,
        super::PictureCut::Line {
            top: pt(25),
            bottom: pt(90),
            left: None,
            right: None,
        },
    );
    let Item::Group(outer) = out else {
        panic!("expected outer cut group");
    };
    assert_eq!(outer.places, GroupPlaces::Page);
    let Item::Group(preserved) = &outer.items[0] else {
        panic!("expected inner shape-clip group");
    };
    assert_eq!(preserved.places, GroupPlaces::Page);
    assert_eq!(preserved.clip.as_ref(), Some(&shape_clip));
}

#[test]
fn font_width_scale_matches_average_char_width_rounding() {
    use f_office_emf::{FontHeight, Horizontal, Spacing, Text, TextAlign, Vertical};
    use f_office_paint::Rgb;

    let make_text = |lh: u32, lw: Option<i32>, cell: bool| Text {
        text: "A".to_owned(),
        glyph_indices: None,
        face: "Arial".to_owned(),
        height: if cell {
            FontHeight::Cell(100)
        } else {
            FontHeight::Em(100)
        },
        logical_height: Some(lh),
        logical_width: lw,
        weight: 400,
        italic: false,
        underline: false,
        strikeout: false,
        charset: 0,
        pitch_and_family: 0,
        color: Rgb::BLACK,
        background: None,
        x: 0,
        y: 0,
        align: TextAlign {
            horizontal: Horizontal::Left,
            vertical: Vertical::Baseline,
        },
        spacing: Spacing::Own,
        turn: None,
    };
    let metrics = |average_width: i16| crate::FaceMetrics {
        units_per_em: 2048,
        hhea_ascender: 1854,
        hhea_descender: -434,
        hhea_line_gap: 67,
        typo_line_gap: 67,
        descent: 434,
        underline_position: -217,
        underline_thickness: 150,
        strikeout_position: 530,
        strikeout_thickness: 102,
        superscript_offset: 0,
        subscript_offset: 0,
        superscript_size: 0,
        subscript_size: 0,
        line_top: 1854,
        script_top: 1854,
        east_asian: false,
        average_width,
        target_units_per_em: None,
        emoji_advance: None,
    };
    // Symbol: xAvgCharWidth=1229, em=615 -> round(1229 * 615 / 2048) = 369.
    assert_eq!(
        super::font_width_scale(&make_text(615, Some(227), false), &metrics(1229), (0, 0)),
        Some((227, 369))
    );
    // Arial: xAvgCharWidth=904, em=100 -> round(904 * 100 / 2048) = 44.
    assert_eq!(
        super::font_width_scale(&make_text(100, Some(20), false), &metrics(904), (0, 0)),
        Some((20, 44))
    );
    assert_eq!(
        super::font_width_scale(&make_text(100, Some(-50), false), &metrics(904), (0, 0)),
        Some((-50, 44))
    );
    // Zero/absent/identity width and non-positive average width yield None.
    assert_eq!(
        super::font_width_scale(&make_text(100, None, false), &metrics(904), (0, 0)),
        None
    );
    assert_eq!(
        super::font_width_scale(&make_text(100, Some(0), false), &metrics(904), (0, 0)),
        None
    );
    assert_eq!(
        super::font_width_scale(&make_text(100, Some(44), false), &metrics(904), (0, 0)),
        None
    );
    assert_eq!(
        super::font_width_scale(&make_text(100, Some(20), false), &metrics(0), (0, 0)),
        None
    );
}

#[test]
fn scale_turn_x_scales_only_local_x_basis_vector() {
    assert_eq!(super::scale_turn_x(None, None), None);
    assert_eq!(
        super::scale_turn_x(None, Some((1, 2))),
        Some(Turn {
            xx: Turn::SCALE / 2,
            yx: 0,
            xy: 0,
            yy: Turn::SCALE,
        })
    );
    assert_eq!(
        super::scale_turn_x(Some(UP), Some((-50, 44))),
        Some(Turn {
            xx: 0,
            yx: 1_136_364,
            xy: Turn::SCALE,
            yy: 0,
        })
    );
}
