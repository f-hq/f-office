//! EMF+ text: a line of a plain string format laid out at a point (`DrawString`, MS-EMFPLUS
//! 2.3.4.14), and glyphs at their own positions (`DrawDriverString`, MS-EMFPLUS 2.3.4.6).

use crate::codes::DEFAULT_CHARSET;
use crate::geometry::Point;
use crate::map::{Affine, units};
use crate::player::line_stretch;
use crate::{FontHeight, Horizontal, Spacing, Text, TextAlign, Turn, Vertical};

use super::draw::{UNIT_DISPLAY, UNIT_WORLD, unit_to_device};
use super::objects::EpFont;
use super::read::{Argb, Cursor};

/// The weight of a regular and of a bold EMF+ font, as GDI's `FW_NORMAL` and `FW_BOLD`.
const REGULAR: i32 = 400;
const BOLD: i32 = 700;

/// The ratio of the em at which the glyphs of a line step to the em at which they are drawn:
/// the glyphs are drawn smaller than the font's em by this ratio, and step by their kerned
/// advances at the font's em.
const DRAWN_EM_RATIO: f64 = 1.03;

/// The line of `text` in `font` and `color` whose layout rectangle's top left corner lies at
/// `at` in world units, which `world_to_page` carries onto the page: the line starts at that
/// corner, level in the world and turned with it. It is shaped with the face's standard
/// ligatures and kerning pairs, and its glyphs step by their kerned advances at the em of
/// [`world_em`]; they are drawn at that em over [`DRAWN_EM_RATIO`], and the line hangs from
/// the corner by the face's win top at the size they are drawn at. `None` for a font whose unit
/// gives no em and for an underlined or struck through font.
pub(super) fn string_line(
    font: &EpFont,
    text: String,
    color: Argb,
    at: Point,
    (world_to_page, page_unit, dpi): (Affine, u32, (f64, f64)),
) -> Option<Text> {
    if font.lined {
        return None;
    }
    let em = world_em(font, page_unit, dpi)?;
    let (scale, turn) = line_stretch((1.0, 0.0), world_to_page)?;
    let spacing = Spacing::Shaped {
        step_em: units(em * scale)?,
    };
    text_line(
        (font, text, color),
        world_to_page.apply(at),
        (em * scale / DRAWN_EM_RATIO, Vertical::WinTop),
        (spacing, turn),
    )
}

/// The lines of the glyphs of a `DrawDriverString` record in `font` and `color`: `glyphs` holds
/// each character with the position of its glyph's origin on the baseline in world units, which
/// `world_to_page` carries onto the page. Each glyph is drawn at the em of [`world_em`], whatever
/// the advances of the face, with no ligature and no kerning, and the record's `matrix` turns,
/// stretches or slants it. The first glyph lies at its position, moved by the matrix's move.
/// Each later glyph lies off the first by its position's step from the first one's, taken in the
/// matrix's own axes: the step across over the matrix's first entry along its baseline, and the
/// step down as it is across it; the matrix and the world then carry that step onto the page.
/// The glyphs whose steps down are equal make one line. A matrix whose first entry is zero
/// leaves no step across, and its glyphs step from the first by their own advances.
/// `None` for a font whose unit gives no em and for an underlined or struck through font.
pub(super) fn driver_lines(
    font: &EpFont,
    glyphs: &[(char, Point)],
    (color, matrix): (Argb, Option<Affine>),
    (world_to_page, page_unit, dpi): (Affine, u32, (f64, f64)),
) -> Option<Vec<Text>> {
    if font.lined {
        return None;
    }
    let em = world_em(font, page_unit, dpi)?;
    let Affine([m11, m12, m21, m22, moved_x, moved_y]) = matrix.unwrap_or(Affine::IDENTITY);
    let shape = Affine([m11, m12, m21, m22, 0.0, 0.0]);
    let (scale, turn) = line_stretch((1.0, 0.0), shape.then(world_to_page))?;
    let Some(&(_, first)) = glyphs.first() else {
        return Some(Vec::new());
    };
    let start = Point::new(first.x + moved_x, first.y + moved_y);
    let line = |run: &[(char, Point)], at: (f64, f64), spacing: Spacing| {
        let (x, y) = shape.vector(at);
        text_line(
            (font, run.iter().map(|(ch, _)| *ch).collect(), color),
            world_to_page.apply(Point::new(start.x + x, start.y + y)),
            (em * scale, Vertical::Baseline),
            (spacing, turn),
        )
    };
    if m11.abs() == 0.0 {
        return Some(vec![line(glyphs, (0.0, 0.0), Spacing::Own)?]);
    }
    let mut out = Vec::new();
    let mut rest = glyphs;
    while let Some(&(_, head)) = rest.first() {
        let length = rest
            .iter()
            .take_while(|(_, at)| at.y.total_cmp(&head.y).is_eq())
            .count()
            .max(1);
        let (run, after) = rest.split_at(length);
        rest = after;
        let across = |at: Point| (at.x - first.x) / m11;
        let offsets: Vec<i64> = run
            .iter()
            .map(|(_, at)| units((across(*at) - across(head)) * scale))
            .collect::<Option<_>>()?;
        let advances = offsets.windows(2).map(|pair| match pair {
            [before, next] => next - before,
            _ => 0,
        });
        let at = (across(head), head.y - first.y);
        out.push(line(run, at, Spacing::Given(advances.collect()))?);
    }
    Some(out)
}

/// The bytes of each glyph of a `DrawDriverString` record: its character and its position.
const DRIVER_GLYPH_BYTES: usize = 10;

/// The glyphs of a `DrawDriverString` record: each character with the position of its glyph,
/// and the record's matrix or none.
pub(super) type DriverGlyphs = (Vec<(char, Point)>, Option<Affine>);

/// The glyphs of a `DrawDriverString` record from its matrix flag on. `None` for a record too
/// short for its count and for half of a character of two code units.
pub(super) fn driver_glyphs(cursor: &mut Cursor<'_>) -> Option<DriverGlyphs> {
    let has_matrix = cursor.u32()? != 0;
    let count = usize::try_from(cursor.u32()?).ok()?;
    if count > cursor.rest().len() / DRIVER_GLYPH_BYTES {
        return None;
    }
    let chars: Vec<char> = (0..count)
        .map(|_| char::from_u32(u32::from(cursor.u16()?)))
        .collect::<Option<_>>()?;
    let positions: Vec<Point> = (0..count)
        .map(|_| cursor.point_f())
        .collect::<Option<_>>()?;
    let matrix = if has_matrix {
        Some(cursor.matrix()?)
    } else {
        None
    };
    Some((chars.into_iter().zip(positions).collect(), matrix))
}

/// The line of `text` in `font` and `color` whose reference point lies at `at` on the page,
/// starting there and lying across it at `vertical`, with glyphs of the em `em` at the scale of
/// the line before its turn, stepping by `spacing` and turned by `turn`.
fn text_line(
    (font, text, color): (&EpFont, String, Argb),
    at: Point,
    (em, vertical): (f64, Vertical),
    (spacing, turn): (Spacing, Option<Turn>),
) -> Option<Text> {
    Some(Text {
        text,
        glyph_indices: None,
        face: font.family.clone(),
        height: FontHeight::Em(units(em)?),
        logical_height: None,
        logical_width: None,
        weight: if font.bold { BOLD } else { REGULAR },
        italic: font.italic,
        underline: false,
        strikeout: false,
        charset: DEFAULT_CHARSET,
        pitch_and_family: 0,
        color: color.rgb(),
        background: None,
        x: units(at.x)?,
        y: units(at.y)?,
        align: TextAlign {
            horizontal: Horizontal::Left,
            vertical,
        },
        spacing,
        turn,
    })
}

/// The height of a font's em in world units: an em in world units as it is, and an em of
/// another unit in the units of the page, which the page's scale then sizes with the world.
/// `None` for an em in the display's unit, which a font cannot take.
fn world_em(font: &EpFont, page_unit: u32, dpi: (f64, f64)) -> Option<f64> {
    match font.unit {
        UNIT_WORLD => Some(font.em),
        UNIT_DISPLAY => None,
        unit => {
            let (_, font_unit) = unit_to_device(unit, dpi)?;
            let (_, page) = unit_to_device(page_unit, dpi)?;
            Some(font.em * font_unit / page)
        }
    }
}
