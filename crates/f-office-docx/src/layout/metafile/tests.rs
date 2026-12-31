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
