//! Tests of the warnings of the players.

use crate::RecordType::{self, Emf};
use crate::codes;
use crate::tests::{
    file, font, frame, header, le, record, wmf, wmf_font_in, wmf_record, wmf_text_out, wmf_type,
};
use crate::{Warning, play, play_wmf};

/// The warnings of a played file, each with its count, in the order of first coming.
fn warnings(played: &crate::Warned<Vec<crate::Drawing>>) -> Vec<(Warning, u32)> {
    played
        .warnings
        .iter()
        .map(|(warning, count)| (warning.clone(), count))
        .collect()
}

fn skipped(record: RecordType) -> Warning {
    Warning::RecordSkipped { record }
}

fn not_honoured(record: RecordType) -> Warning {
    Warning::StateNotHonoured { record }
}

/// A restore count that the format does not allow leaves the record out with a warning: an EMF
/// count of 0 or above (MS-EMF allows only a negative one), a WMF count of 0, and a WMF count
/// of a save that was not made. A negative count gives none.
#[test]
fn warns_of_a_restore_that_names_no_save() {
    let emf = [
        record(33, &[]),
        record(34, &le(&[0])),
        record(34, &le(&[1])),
        record(34, &le(&[-1])),
    ];
    let played = play(&file(&emf), frame()).unwrap();
    assert_eq!(warnings(&played), [(skipped(Emf(codes::EMR_RESTOREDC)), 2)]);
    let restore = |count: i16| wmf_record(0x0127, &[count]);
    let records = [
        wmf_record(0x001E, &[]),
        restore(0),
        restore(2),
        restore(1),
        restore(-1),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [(skipped(wmf_type(codes::META_RESTOREDC)), 2)]
    );
}

/// WMF text gives no warning in any code page: a byte that Microsoft's table of a single-byte
/// page for others leaves out and a pair that a page of one or two bytes for each character
/// does not list read as Windows reads them, as other text does.
#[test]
fn draws_wmf_text_of_each_code_page_without_a_warning() {
    let records = [
        wmf_font_in(b"Arial", -10, 0xA1),
        wmf_record(0x012D, &[0]),
        wmf_text_out(&[0xC1, 0xAA]),
        wmf_text_out(&[0xC1]),
        wmf_font_in(b"Arial", -10, 0x80),
        wmf_record(0x012D, &[1]),
        wmf_text_out(b"Ab"),
        wmf_text_out(&[0x82, 0xA0]),
        wmf_text_out(&[0x85, 0x40]),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(warnings(&played), []);
    // Every line of text is drawn.
    assert_eq!(played.value.len(), 5);
}

#[test]
fn warns_of_emf_records_that_would_change_the_drawing_and_not_of_the_others() {
    let blit_without_bitmap = {
        let mut fields = le(&[0, 0, 0, 0, 0, 0, 10, 10]);
        fields.extend_from_slice(&0x00CC_0020_u32.to_le_bytes());
        fields.extend(le(&[0; 15]));
        record(76, &fields)
    };
    // A line of text whose rectangle is filled with the background color (`ETO_OPAQUE`).
    let opaque_text = {
        let text: Vec<u16> = "Hi".encode_utf16().collect();
        let mut fields = le(&[0, 0, 0, 0, 1, 0, 0]);
        fields.extend(le(&[20, 30, 2, 76, 2, 0, 0, 10, 10, 80]));
        fields.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
        fields.extend(le(&[6, 7]));
        record(84, &fields)
    };
    let records = [
        // Records that change nothing that the player draws: a comment, the ICM mode, a
        // transparent background, a copy of the pen, a scale by one and a solid pen.
        record(70, &le(&[4, 0])),
        record(98, &le(&[1])),
        record(18, &le(&[1])),
        record(20, &le(&[13])),
        record(32, &le(&[3, 3, 1, 1])),
        record(38, &le(&[4, 0, 0, 0, 0])),
        // A record of a type that the player does not play, twice (`EMR_EXTFLOODFILL`).
        record(53, &le(&[0, 0, 0, 0])),
        record(53, &le(&[0, 0, 0, 0])),
        // Modes that the player does not keep: an unknown background mode, an exclusive-or mix,
        // RTL layout, and an alternate pen style.
        record(18, &le(&[99])),
        record(20, &le(&[7])),
        record(115, &le(&[1])),
        record(38, &le(&[5, 8, 0, 0, 0])),
        // A record that the player plays and that does not read, and a copy without a bitmap.
        record(22, &[]),
        blit_without_bitmap,
        record(82, &font("Arial", -12, 400)),
        record(37, &le(&[2])),
        opaque_text,
    ];
    let played = play(&file(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (skipped(Emf(codes::EMR_EXTFLOODFILL)), 2),
            (not_honoured(Emf(codes::EMR_SETBKMODE)), 1),
            (not_honoured(Emf(codes::EMR_SETROP2)), 1),
            (not_honoured(Emf(codes::EMR_SETLAYOUT)), 1),
            (not_honoured(Emf(codes::EMR_CREATEPEN)), 1),
            (skipped(Emf(codes::EMR_SETTEXTALIGN)), 1),
            (skipped(Emf(codes::EMR_BITBLT)), 1),
        ]
    );
    // The fill of the text's rectangle with the background color, and the text.
    assert_eq!(played.value.len(), 2);
}

#[test]
fn warns_when_the_emf_records_stop_before_the_end_record() {
    let mut cut = header();
    cut.extend(record(43, &le(&[0, 0, 50, 50])));
    cut.extend_from_slice(&[43, 0, 0, 0, 7, 0, 0, 0]);
    let played = play(&cut, frame()).unwrap();
    assert_eq!(warnings(&played), [(Warning::RecordsCut, 1)]);
    let whole = play(&file(&[record(43, &le(&[0, 0, 50, 50]))]), frame()).unwrap();
    assert_eq!(warnings(&whole), []);
}

#[test]
fn warns_of_wmf_records_that_would_change_the_drawing_and_not_of_the_others() {
    let records = [
        // A comment, a transparent background and a solid pen change nothing.
        wmf_record(0x0626, &[0x000F, 0]),
        wmf_record(0x0102, &[1]),
        wmf_record(0x02FA, &[0, 1, 0, 0, 0]),
        // A flood fill, which the player does not play, an escape to the printer and a pattern
        // brush.
        wmf_record(0x0419, &[0, 0, 10, 10]),
        wmf_record(0x0626, &[0x0014, 0]),
        wmf_record(0x0142, &[5, 0]),
        // An unknown background mode, an alternate pen style and extra space after each character.
        wmf_record(0x0102, &[99]),
        wmf_record(0x02FA, &[8, 1, 0, 0, 0]),
        wmf_record(0x0108, &[3]),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (skipped(wmf_type(codes::META_FLOODFILL)), 1),
            (skipped(wmf_type(codes::META_ESCAPE)), 1),
            (skipped(wmf_type(codes::META_DIBCREATEPATTERNBRUSH)), 1),
            (not_honoured(wmf_type(codes::META_SETBKMODE)), 1),
            (not_honoured(wmf_type(codes::META_CREATEPENINDIRECT)), 1),
            (not_honoured(wmf_type(codes::META_SETTEXTCHAREXTRA)), 1),
        ]
    );
    // Without its end record, the file is cut.
    let whole = wmf(&[]);
    let cut = whole.get(..whole.len() - 6).unwrap();
    let played = play_wmf(cut, frame()).unwrap();
    assert_eq!(warnings(&played), [(Warning::RecordsCut, 1)]);
}

fn drawn_otherwise(record: RecordType) -> Warning {
    Warning::RecordNotHonoured { record }
}

/// The bytes of the little-endian floats `values`, as an `XFORM` holds them.
fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// An `EMR_STRETCHDIBITS` of a bitmap of 1 by 1 pixel from (10, 10) of the destination size
/// `width` by 20.
fn stretched_bitmap(width: i32) -> Vec<u8> {
    let info = [le(&[40, 1, 1]), vec![1, 0, 24, 0], le(&[0, 4, 0, 0, 0, 0])].concat();
    let mut fields = le(&[0, 0, 0, 0, 10, 10, 0, 0, 1, 1, 80, 40, 120, 4, 0]);
    fields.extend_from_slice(&0x00CC_0020_u32.to_le_bytes());
    fields.extend(le(&[width, 20]));
    fields.extend(&info);
    fields.extend_from_slice(&[0, 0, 255, 0]);
    record(81, &fields)
}

/// An `EMR_EXTTEXTOUTW` of "Hi" at (20, 30) with the options `options`, and with the
/// advances `advances` (pairs with `ETO_PDY`) when there are any.
fn text_with(options: i32, advances: &[i32]) -> Vec<u8> {
    let text: Vec<u16> = "Hi".encode_utf16().collect();
    let offset = if advances.is_empty() { 0 } else { 80 };
    let mut fields = le(&[0, 0, 0, 0, 1, 0, 0]);
    fields.extend(le(&[20, 30, 2, 76, options, 0, 0, 0, 0, offset]));
    fields.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
    fields.extend(le(advances));
    record(84, &fields)
}

/// Records that the EMF player draws in another way than they ask warn
/// `metafile-record-not-honoured`: a rounded rectangle, a restore further back than its saves,
/// text that `TA_UPDATECP` starts without advances, and a bitmap and a line of text under a
/// turned transform or a mirrored box. The same records drawn as asked give no warning.
#[test]
fn warns_of_emf_records_that_it_draws_in_another_way_than_they_ask() {
    let world = |values: [f32; 6]| record(35, &floats(&values));
    let records = [
        record(44, &le(&[0, 0, 10, 10, 4, 4])),
        record(44, &le(&[0, 0, 10, 10, 0, 0])),
        record(33, &[]),
        record(33, &[]),
        record(34, &le(&[-3])),
        record(82, &font("Arial", -12, 400)),
        record(37, &le(&[2])),
        record(22, &le(&[1])),
        text_with(0, &[]),
        record(22, &le(&[0])),
        text_with(0, &[6, 7]),
        stretched_bitmap(20),
        world([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]),
        text_with(0, &[6, 7]),
        stretched_bitmap(20),
        world([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        stretched_bitmap(-20),
    ];
    let played = play(&file(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (drawn_otherwise(Emf(codes::EMR_RESTOREDC)), 1),
            (drawn_otherwise(Emf(codes::EMR_EXTTEXTOUTW)), 2),
            (drawn_otherwise(Emf(codes::EMR_STRETCHDIBITS)), 2),
        ]
    );
}

/// A save past the most saved states keeps no state and warns, once for each such save.
#[test]
fn warns_of_a_save_past_the_most_saved_states() {
    use crate::player::MAX_SAVED_STATES;
    let records = vec![record(33, &[]); MAX_SAVED_STATES + 2];
    let played = play(&file(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [(drawn_otherwise(Emf(codes::EMR_SAVEDC)), 2)]
    );
}

/// An object past the most objects of a file, or of a full WMF object table, is left out with
/// a warning.
#[test]
fn warns_of_an_object_past_the_most_objects() {
    use crate::player::MAX_OBJECTS;
    let pen = |place: usize| record(38, &le(&[i32::try_from(place).unwrap(), 0, 1, 0, 0]));
    let records: Vec<Vec<u8>> = (1..=MAX_OBJECTS + 1).map(pen).collect();
    let played = play(&file(&records), frame()).unwrap();
    assert_eq!(warnings(&played), [(skipped(Emf(codes::EMR_CREATEPEN)), 1)]);
    let wmf_pen = wmf_record(0x02FA, &[0, 1, 0, 0, 0]);
    let played = play_wmf(&wmf(&vec![wmf_pen; MAX_OBJECTS + 1]), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [(skipped(wmf_type(codes::META_CREATEPENINDIRECT)), 1)]
    );
}

/// Values that the EMF player reads as a default warn: a device without millimeters, a map
/// mode outside `MapMode`, a window extent of 0, a fill mode outside the two, `TA_RTLREADING`,
/// a brush too short for its color, a font with a width, a strike-out or a character set that
/// MS-WMF does not name, and `ETO_PDY` advances that move down. A selection of an object that
/// does not exist and of a stock object other than the named pens and brushes changes nothing
/// and is left out. The values that the player keeps give no warning.
#[test]
fn warns_of_emf_values_that_it_reads_as_a_default() {
    let font_with = |at: usize, value: u8| {
        let mut fields = font("Arial", -12, 400);
        fields[at] = value;
        record(82, &fields)
    };
    let records = [
        record(17, &le(&[8])),
        record(17, &le(&[99])),
        record(9, &le(&[0, 10])),
        record(9, &le(&[10, 10])),
        record(19, &le(&[1])),
        record(19, &le(&[3])),
        record(22, &le(&[0x100])),
        record(39, &le(&[3, 0])),
        // The character set at 35 of the record warns; width at 16 and strike-out at 34 do not.
        font_with(8, 5),
        font_with(26, 1),
        font_with(27, 3),
        font_with(27, 1),
        record(37, &le(&[9])),
        record(37, &(0x8000_0000_u32 | 0x99).to_le_bytes()),
        record(82, &font("Arial", -12, 400)),
        record(37, &le(&[2])),
        text_with(0x2000, &[6, 0, 7, 0]),
        text_with(0x2000, &[6, 0, 7, 3]),
    ];
    let played = play(&file(&records), frame()).unwrap();
    let pdy = Warning::OptionNotHonoured {
        record: Emf(codes::EMR_EXTTEXTOUTW),
        option: 0x2000,
    };
    assert_eq!(
        warnings(&played),
        [
            (not_honoured(Emf(codes::EMR_SETMAPMODE)), 1),
            (not_honoured(Emf(codes::EMR_SETWINDOWEXTEX)), 1),
            (not_honoured(Emf(codes::EMR_SETPOLYFILLMODE)), 1),
            (not_honoured(Emf(codes::EMR_SETTEXTALIGN)), 1),
            (not_honoured(Emf(codes::EMR_CREATEBRUSHINDIRECT)), 1),
            (not_honoured(Emf(codes::EMR_EXTCREATEFONTINDIRECTW)), 1),
            (skipped(Emf(codes::EMR_SELECTOBJECT)), 2),
            (pdy, 1),
        ]
    );
    let mut without_millimeters = header();
    without_millimeters[80..88].fill(0);
    without_millimeters.extend(record(14, &le(&[0, 0, 0])));
    let played = play(&without_millimeters, frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [(not_honoured(Emf(codes::EMR_HEADER)), 1)]
    );
}

/// The WMF player warns as the EMF player does of a rounded rectangle, a fill mode outside the
/// two, `TA_RTLREADING`, a brush too short for its color, a font with a strike-out or a character
/// set that MS-WMF does not name and a selection of an object that does not exist, and of the
/// rectangle of `ETO_CLIPPED` text, which it does not clip. A non-zero font width is kept and
/// does not warn.
#[test]
fn warns_of_wmf_records_that_it_draws_in_another_way_or_reads_as_a_default() {
    let font_with = |at: usize, value: u8| {
        let mut record = wmf_font_in(b"Arial", -12, 0);
        record[at] = value;
        record
    };
    let clipped_text = {
        // The point, the count, ETO_CLIPPED, the rectangle and the text.
        wmf_record(
            0x0A32,
            &[10, 10, 2, 4, 0, 0, 20, 20, i16::from_le_bytes(*b"Hi")],
        )
    };
    let records = [
        wmf_record(0x061C, &[4, 4, 10, 10, 0, 0]),
        wmf_record(0x061C, &[0, 0, 10, 10, 0, 0]),
        wmf_record(0x0106, &[2]),
        wmf_record(0x0106, &[3]),
        wmf_record(0x012E, &[0x100]),
        // The strike-out at 18 and the character set at 19 of the record warn; width at 8 does not.
        font_with(8, 5),
        wmf_record(0x012D, &[9]),
        font_with(18, 1),
        font_with(19, 3),
        wmf_record(0x02FC, &[0]),
        wmf_record(0x012D, &[0]),
        clipped_text,
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (not_honoured(wmf_type(codes::META_SETPOLYFILLMODE)), 1),
            (not_honoured(wmf_type(codes::META_SETTEXTALIGN)), 1),
            (skipped(wmf_type(codes::META_SELECTOBJECT)), 1),
            (not_honoured(wmf_type(codes::META_CREATEFONTINDIRECT)), 1),
            (not_honoured(wmf_type(codes::META_CREATEBRUSHINDIRECT)), 1),
        ]
    );
}

/// The WMF player warns as the EMF player does of a window extent of 0, which it keeps as a
/// scale of 1, and of a map mode outside `MapMode`, which draws as `MM_TEXT`. An extent and a
/// map mode that it keeps give none.
#[test]
fn warns_of_a_wmf_window_extent_of_0_and_a_map_mode_outside_map_mode() {
    let records = [
        // A window extent 0 high and 10 wide, then 10 by 10, each given height first.
        wmf_record(0x020C, &[0, 10]),
        wmf_record(0x020C, &[10, 10]),
        // A map mode outside `MapMode`, then `MM_ANISOTROPIC`.
        wmf_record(0x0103, &[99]),
        wmf_record(0x0103, &[8]),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (not_honoured(wmf_type(codes::META_SETWINDOWEXT)), 1),
            (not_honoured(wmf_type(codes::META_SETMAPMODE)), 1),
        ]
    );
}

/// A place beyond the range of a length, here under a world transform that scales by 1e30,
/// leaves out its record with a warning and draws none of it: a rectangle, and a line whose
/// move to its start is kept. The same records under the identity draw.
#[test]
fn leaves_out_a_record_with_a_place_beyond_the_range_of_a_length() {
    let world = |scale: f32| -> Vec<u8> {
        [scale, 0.0, 0.0, scale, 0.0, 0.0]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    };
    let shapes = [
        record(43, &le(&[10, 10, 20, 20])),
        record(27, &le(&[10, 10])),
        record(54, &le(&[20, 20])),
    ];
    let mut records = vec![record(35, &world(1e30))];
    records.extend(shapes.iter().cloned());
    let played = play(&file(&records), frame()).unwrap();
    assert_eq!(played.value.len(), 0);
    assert_eq!(
        warnings(&played),
        [
            (skipped(Emf(codes::EMR_RECTANGLE)), 1),
            (skipped(Emf(codes::EMR_LINETO)), 1)
        ]
    );
    records[0] = record(35, &world(1.0));
    let played = play(&file(&records), frame()).unwrap();
    // The fill and the stroke of the rectangle, and the stroke of the line.
    assert_eq!(played.value.len(), 3);
    assert_eq!(warnings(&played), []);
}

/// The player keeps every WMF record of the mapping without a warning: the map mode, the
/// origins and extents of the window and the viewport, their moves and their scales. A scale by
/// a fraction whose denominator is 0 and every clip record are left out with
/// `metafile-record-skipped`, and the drawing stays as without them.
#[test]
fn keeps_each_wmf_record_of_the_mapping_and_leaves_out_the_clips_and_a_scale_by_zero() {
    let mapping = [
        // The text mode and the anisotropic one, a viewport origin 5 down and its extent, a
        // move of the window's origin 3 across and of the viewport's 2 across and down, a scale
        // of the viewport by 86/781 down and 93/763 across, and of the window by 2 down.
        wmf_record(0x0103, &[1]),
        wmf_record(0x0103, &[8]),
        wmf_record(0x020D, &[5, 0]),
        wmf_record(0x020E, &[100, 100]),
        wmf_record(0x020F, &[0, 3]),
        wmf_record(0x0211, &[2, 2]),
        wmf_record(0x0412, &[781, 86, 763, 93]),
        wmf_record(0x0410, &[1, 2, 1, 1]),
    ];
    let played = play_wmf(&wmf(&mapping), frame()).unwrap();
    assert_eq!(warnings(&played), []);
    // A rectangle, given as bottom, right, top and left.
    let rectangle = wmf_record(0x041B, &[60, 80, 10, 20]);
    let left_out = [
        // A scale of the viewport by 2/0 down, and of the window by 3/0 across.
        wmf_record(0x0412, &[0, 2, 1, 1]),
        wmf_record(0x0410, &[1, 1, 0, 3]),
        // A box cut out of the clip, a move of the clip and a non-zero clip region handle.
        wmf_record(0x0415, &[30, 30, 20, 20]),
        wmf_record(0x0220, &[1, 1]),
        wmf_record(0x012C, &[1]),
    ];
    let plain = play_wmf(&wmf(std::slice::from_ref(&rectangle)), frame()).unwrap();
    let records: Vec<Vec<u8>> = left_out.iter().cloned().chain([rectangle]).collect();
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(
        warnings(&played),
        [
            (skipped(wmf_type(codes::META_SCALEVIEWPORTEXT)), 1),
            (skipped(wmf_type(codes::META_SCALEWINDOWEXT)), 1),
            (skipped(wmf_type(codes::META_EXCLUDECLIPRECT)), 1),
            (skipped(wmf_type(codes::META_OFFSETCLIPRGN)), 1),
            (skipped(wmf_type(codes::META_SELECTCLIPREGION)), 1),
        ]
    );
    assert_eq!(played.value, plain.value);
}

#[test]
fn wmf_select_clip_region_zero_resets_clip_and_respects_save_dc() {
    let rect_a = wmf_record(0x041B, &[60, 80, 10, 20]);
    let rect_b = wmf_record(0x041B, &[90, 90, 50, 50]);
    // Create a region at slot 0, set a clip, reset with handle 0 inside SaveDC, then restore.
    let records = [
        wmf_record(0x06FF, &[0, 6, 0, 0, 12, 0, 0, 0, 0, 0, 0]),
        wmf_record(0x0416, &[50, 50, 0, 0]), // IntersectClipRect
        wmf_record(0x001E, &[]),             // SaveDC
        wmf_record(0x012C, &[0]), // SelectClipRegion(0): clears clip even with slot 0 occupied
        rect_a.clone(),
        wmf_record(0x0127, &[-1]), // RestoreDC(-1): restores IntersectClipRect
        rect_b.clone(),
    ];
    let played = play_wmf(&wmf(&records), frame()).unwrap();
    assert_eq!(warnings(&played), []);
    let clipped: Vec<bool> = played
        .value
        .iter()
        .map(|d| matches!(d, crate::Drawing::Clipped(_)))
        .collect();
    assert_eq!(clipped, [false, false, true], "{:?}", played.value);
}

#[test]
fn names_each_warning_by_its_kind_and_by_numbers_of_the_format_only() {
    let texts: Vec<(&str, String)> = [
        skipped(Emf(codes::EMR_POLYBEZIER16)),
        not_honoured(wmf_type(codes::META_SETBKMODE)),
        Warning::OptionNotHonoured {
            record: Emf(codes::EMR_EXTTEXTOUTW),
            option: 2,
        },
        drawn_otherwise(Emf(codes::EMR_ROUNDRECT)),
        Warning::RecordsCut,
    ]
    .iter()
    .map(|warning| (warning.kind(), warning.to_string()))
    .collect();
    assert_eq!(
        texts,
        [
            (
                "metafile-record-skipped",
                "EMF record 0x0055 is left out".to_owned()
            ),
            (
                "metafile-state-not-honoured",
                "WMF record 0x0102 sets a value that the drawing does not keep".to_owned()
            ),
            (
                "metafile-option-not-honoured",
                "EMF record 0x0054 asks for option 0x0002, which is not drawn".to_owned()
            ),
            (
                "metafile-record-not-honoured",
                "EMF record 0x002c is drawn in another way than it asks".to_owned()
            ),
            (
                "metafile-records-cut",
                "the records after a broken or missing one are left out".to_owned()
            ),
        ]
    );
}

/// A record type keeps its format: EMF type 30 (`EMR_INTERSECTCLIPRECT`) and WMF function 0x001E
/// (`META_SAVEDC`) have the same number and are two records.
#[test]
fn names_the_format_of_each_record_type() {
    let (emf, wmf) = (
        Emf(codes::EMR_INTERSECTCLIPRECT),
        wmf_type(codes::META_SAVEDC),
    );
    assert_ne!(emf, wmf);
    assert_eq!(emf.to_string(), "EMF record 0x001e");
    assert_eq!(wmf.to_string(), "WMF record 0x001e");
    assert_eq!(
        Warning::RecordSkipped { record: wmf }.to_string(),
        "WMF record 0x001e is left out"
    );
}
