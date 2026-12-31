//! Tests of EMF and WMF Bézier, `PolyDraw`, rounded-rectangle, arc, narrow-text, extent-scale,
//! no-op raster, and WMF clipping records.

use f_office_paint::{Item, PathCommand};
use f_office_units::Length;

use crate::tests::{file, font, frame, le, record, wmf, wmf_font_in, wmf_record};
use crate::{Drawing, play, play_wmf};

fn path_commands(drawing: &Drawing) -> &[PathCommand] {
    match drawing {
        Drawing::Item(Item::Path(path)) => &path.commands,
        _ => panic!("expected path item"),
    }
}

fn path_bounds(drawing: &Drawing) -> (Length, Length, Length, Length) {
    let pts: Vec<_> = path_commands(drawing)
        .iter()
        .flat_map(PathCommand::points)
        .collect();
    let min_x = pts.iter().map(|p| p.x).min().unwrap();
    let max_x = pts.iter().map(|p| p.x).max().unwrap();
    let min_y = pts.iter().map(|p| p.y).min().unwrap();
    let max_y = pts.iter().map(|p| p.y).max().unwrap();
    (min_x, min_y, max_x, max_y)
}

#[test]
fn poly_bezier_draws_curves_without_moving_current_position() {
    let mut pts16 = le(&[0, 0, 50, 50, 4]);
    for coord in [10i16, 40, 20, 10, 30, 50, 40, 20] {
        pts16.extend_from_slice(&coord.to_le_bytes());
    }
    let records = [
        record(27, &le(&[10, 10])),
        record(2, &le(&[0, 0, 50, 50, 4, 10, 40, 20, 10, 30, 50, 40, 20])),
        record(85, &pts16),
        record(54, &le(&[40, 10])),
    ];
    let played = play(&file(&records), frame()).unwrap();
    assert!(played.warnings.is_empty());
    // Two bezier strokes and one horizontal line from (10,10) to (40,10).
    assert_eq!(played.value.len(), 3);
    assert_eq!(played.value[0], played.value[1]);
    let (_, min_y, _, max_y) = path_bounds(&played.value[2]);
    // Line sits near y = 20 + 2*10 = 40 pt, not y = 20 + 2*20 = 60 pt.
    assert!(min_y > Length::from_points(38).unwrap());
    assert!(max_y < Length::from_points(42).unwrap());
}

#[test]
fn poly_draw_handles_closed_and_open_subpaths_and_rejects_bad_types() {
    let mut data = le(&[0, 0, 50, 50, 5]);
    for coord in [10i16, 40, 20, 40, 25, 10, 35, 10, 40, 40] {
        data.extend_from_slice(&coord.to_le_bytes());
    }
    data.extend_from_slice(&[0x06, 0x02, 0x04, 0x04, 0x05, 0, 0, 0]);
    let played = play(&file(&[record(92, &data)]), frame()).unwrap();
    assert!(played.warnings.is_empty());
    // Closed figure -> fill + stroke.
    assert_eq!(played.value.len(), 2);

    // Invalid BezierTo count (only 2 bezier points instead of 3) warns as skipped.
    let mut bad = le(&[0, 0, 50, 50, 3]);
    for coord in [10i16, 40, 25, 10, 35, 10] {
        bad.extend_from_slice(&coord.to_le_bytes());
    }
    bad.extend_from_slice(&[0x06, 0x04, 0x04, 0]);
    let played_bad = play(&file(&[record(92, &bad)]), frame()).unwrap();
    assert_eq!(played_bad.warnings.len(), 1);
    assert_eq!(played_bad.value, []);
}

#[test]
fn round_rect_draws_curved_corners_for_emf_and_wmf() {
    let emf_played = play(
        &file(&[record(44, &le(&[10, 10, 60, 50, 20, 16]))]),
        frame(),
    )
    .unwrap();
    assert!(emf_played.warnings.is_empty());
    assert_eq!(emf_played.value.len(), 2);
    // Rounded fill has many curve points, unlike a 4-vertex square rectangle.
    assert!(path_commands(&emf_played.value[0]).len() > 20);

    let wmf_played = play_wmf(
        &wmf(&[wmf_record(0x061C, &[16, 20, 50, 60, 10, 10])]),
        frame(),
    )
    .unwrap();
    assert!(wmf_played.warnings.is_empty());
    assert_eq!(wmf_played.value.len(), 2);
    assert!(path_commands(&wmf_played.value[0]).len() > 20);
}

#[test]
fn emf_arcs_respect_arc_direction_and_fill_chord_and_pie() {
    let ccw = play(
        &file(&[record(45, &le(&[10, 10, 50, 50, 50, 30, 30, 10]))]),
        frame(),
    )
    .unwrap();
    assert!(ccw.warnings.is_empty());
    assert_eq!(ccw.value.len(), 1);

    let cw = play(
        &file(&[
            record(57, &le(&[2])),
            record(45, &le(&[10, 10, 50, 50, 50, 30, 30, 10])),
        ]),
        frame(),
    )
    .unwrap();
    assert!(cw.warnings.is_empty());
    assert!(path_commands(&cw.value[0]).len() > path_commands(&ccw.value[0]).len());

    let chord = play(
        &file(&[record(46, &le(&[10, 10, 50, 50, 50, 30, 30, 10]))]),
        frame(),
    )
    .unwrap();
    let pie = play(
        &file(&[record(47, &le(&[10, 10, 50, 50, 50, 30, 30, 10]))]),
        frame(),
    )
    .unwrap();
    assert_eq!((chord.value.len(), pie.value.len()), (2, 2));
}

#[test]
fn arc_to_angle_arc_and_wmf_arcs_draw_cleanly() {
    let mut angle_fields = le(&[50, 50, 20]);
    angle_fields.extend_from_slice(&0.0f32.to_le_bytes());
    angle_fields.extend_from_slice(&90.0f32.to_le_bytes());
    let connected = play(
        &file(&[
            record(27, &le(&[10, 50])),
            record(55, &le(&[20, 20, 60, 60, 60, 40, 40, 20])),
            record(41, &angle_fields),
        ]),
        frame(),
    )
    .unwrap();
    assert!(connected.warnings.is_empty());
    assert_eq!(connected.value.len(), 2);

    let wmf_arcs = play_wmf(
        &wmf(&[
            wmf_record(0x0817, &[10, 30, 30, 50, 50, 50, 10, 10]),
            wmf_record(0x0830, &[10, 30, 30, 50, 50, 50, 10, 10]),
            wmf_record(0x081A, &[10, 30, 30, 50, 50, 50, 10, 10]),
        ]),
        frame(),
    )
    .unwrap();
    assert!(wmf_arcs.warnings.is_empty());
    assert_eq!(wmf_arcs.value.len(), 5);
}

#[test]
fn ext_text_out_a_extent_scaling_and_rop_nop_work_without_warnings() {
    let mut eto_a = le(&[0, 0, 50, 50, 1, 0, 0, 10, 20, 2, 76, 0, 0, 0, 0, 0, 0]);
    eto_a.extend_from_slice(b"Hi\0\0");
    let mut nop_blit = le(&[0, 0, 10, 10, 0, 0, 10, 10]);
    nop_blit.extend_from_slice(&0x00AA_0029u32.to_le_bytes());
    nop_blit.extend(le(&[0; 14]));
    let records = [
        record(17, &le(&[8])),
        record(9, &le(&[100, 100])),
        record(11, &le(&[100, 100])),
        record(32, &le(&[2, 1, 2, 1])),
        record(43, &le(&[0, 0, 40, 40])),
        record(76, &nop_blit),
        record(82, &font("Arial", -12, 400)),
        record(37, &le(&[2])),
        record(83, &eto_a),
    ];
    let played = play(&file(&records), frame()).unwrap();
    assert!(played.warnings.is_empty());
    // Fill + stroke of scaled rectangle + 1 text line; NOP blit draws nothing.
    assert_eq!(played.value.len(), 3);
    assert!(matches!(&played.value[2], Drawing::Text(t) if t.text == "Hi"));
}

#[test]
fn wmf_intersect_clip_rect_and_clipped_text_wrap_drawings_in_clips() {
    let records = [
        wmf_record(0x0416, &[40, 60, 10, 20]),
        wmf_record(0x041B, &[80, 80, 0, 0]),
        wmf_font_in(b"Arial", -12, 0),
        wmf_record(0x012D, &[0]),
        wmf_record(
            0x0A32,
            &[15, 25, 2, 4, 20, 10, 50, 30, i16::from_le_bytes(*b"Hi")],
        ),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert!(played.warnings.is_empty());
    assert!(matches!(played.value.first(), Some(Drawing::Clipped(_))));
    assert!(matches!(played.value.last(), Some(Drawing::Clipped(_))));
}

#[test]
fn dashed_and_user_style_pens_draw_multiple_dashes_without_warnings() {
    let mut ext_user = le(&[2, 0, 0, 0, 0, 0x10007, 4, 0, 0x00FF_0000, 0, 2, 12, 6]);
    ext_user.extend(le(&[]));
    let records = [
        record(38, &le(&[1, 1, 4, 0, 0])),
        record(37, &le(&[1])),
        record(27, &le(&[0, 10])),
        record(54, &le(&[100, 10])),
        record(95, &ext_user),
        record(37, &le(&[2])),
        record(27, &le(&[0, 20])),
        record(54, &le(&[100, 20])),
    ];
    let played = play(&file(&records), frame()).unwrap();
    assert!(played.warnings.is_empty());
    assert_eq!(played.value.len(), 2);
    // Dashed stroke produces many path commands (one subpath per dash).
    assert!(path_commands(&played.value[0]).len() > 20);
    assert!(path_commands(&played.value[1]).len() > 20);
}

fn gradient_rect_record(mode: i32) -> Vec<u8> {
    let mut gf = le(&[0, 0, 40, 20, 2, 1, mode, 0, 0]);
    for c in [0x0000u16, 0x3300, 0xCC00, 0] {
        gf.extend_from_slice(&c.to_le_bytes());
    }
    gf.extend(le(&[40, 20]));
    for c in [0xF500u16, 0xC800, 0x5000, 0] {
        gf.extend_from_slice(&c.to_le_bytes());
    }
    gf.extend(le(&[0, 1]));
    record(118, &gf)
}

#[test]
fn gradient_fill_and_setpixel_play_cleanly() {
    let records = [
        gradient_rect_record(0),
        gradient_rect_record(1),
        record(15, &le(&[5, 5, 0x0000_00FF])),
    ];
    let played = play(&file(&records), frame()).unwrap();
    let kinds: Vec<&str> = played
        .value
        .iter()
        .map(|d| match d {
            Drawing::Item(Item::Image(_)) => "image",
            Drawing::Item(Item::Path(_)) => "path",
            _ => "other",
        })
        .collect();
    assert!(played.warnings.is_empty());
    assert_eq!(kinds, ["image", "image", "path"]);
}

#[test]
fn gradient_fill_triangle_is_skipped_without_stopping_later_records() {
    let mut tri = le(&[0, 0, 40, 20, 3, 1, 2]);
    for (x, y, r, g, b) in [
        (0, 20, 0xFF00u16, 0, 0),
        (40, 20, 0, 0xFF00, 0),
        (20, 0, 0, 0, 0xFF00),
    ] {
        tri.extend(le(&[x, y]));
        for c in [r, g, b, 0u16] {
            tri.extend_from_slice(&c.to_le_bytes());
        }
    }
    tri.extend(le(&[0, 1, 2]));
    let records = [record(118, &tri), record(15, &le(&[5, 5, 0x0000_00FF]))];
    let played = play(&file(&records), frame()).unwrap();
    assert!(played.warnings.is_empty());
    assert_eq!(played.value.len(), 1);
    assert!(matches!(&played.value[0], Drawing::Item(Item::Path(_))));
}

#[test]
fn stock_fonts_opaque_bkmode_and_strikeout_play_cleanly() {
    let mut font_strike = font("Arial", -12, 400);
    font_strike[26] = 1; // lfStrikeOut = 1
    let mut eto = le(&[0, 0, 50, 50, 1, 0, 0, 10, 20, 2, 76, 0, 0, 0, 0, 0, 0]);
    for u in "Hi".encode_utf16() {
        eto.extend_from_slice(&u.to_le_bytes());
    }
    let records = [
        record(37, &(0x8000_000D_u32).to_le_bytes()), // SYSTEM_FONT
        record(37, &(0x8000_000F_u32).to_le_bytes()), // DEFAULT_PALETTE
        record(18, &le(&[2])),                        // OPAQUE
        record(25, &le(&[0x0000_FFFF])),              // yellow bkcolor
        record(84, &eto),
        record(82, &font_strike),
        record(37, &le(&[2])),
        record(84, &eto),
    ];
    let played = play(&file(&records), frame()).unwrap();
    let flags: Vec<(bool, bool)> = played
        .value
        .iter()
        .filter_map(|d| match d {
            Drawing::Text(t) => Some((t.background.is_some(), t.strikeout)),
            _ => None,
        })
        .collect();
    assert!(played.warnings.is_empty());
    assert_eq!(flags, [(true, false), (true, true)]);
}
