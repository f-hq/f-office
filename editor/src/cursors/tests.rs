//! Tests of the drawings of the editor's own pointers.

use gpui::{CustomCursor, CustomCursorBitmap};

use super::{SELECT_CELL, SELECT_COLUMN, SELECT_ROW};

/// The scale factors of the displays that the tests draw for.
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

const BLACK: [u8; 4] = [0, 0, 0, 255];

/// The color of the pixel `(x, y)` of `bitmap`, and no color outside it.
fn pixel(bitmap: &CustomCursorBitmap, (x, y): (i32, i32)) -> [u8; 4] {
    let (width, height) = (bitmap.size.width.0, bitmap.size.height.0);
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        return [0; 4];
    }
    let start = usize::try_from((y * width + x) * 4).expect("the pixel lies in the bitmap");
    bitmap.rgba[start..start + 4]
        .try_into()
        .expect("four bytes to a pixel")
}

/// The pixel `steps` steps of `toward` from the hotspot of `bitmap`.
fn from_hotspot(bitmap: &CustomCursorBitmap, toward: (i32, i32), steps: i32) -> [u8; 4] {
    let (x, y) = (bitmap.hotspot.x.0, bitmap.hotspot.y.0);
    pixel(bitmap, (x + toward.0 * steps, y + toward.1 * steps))
}

/// Each pointer with the direction in which it points.
fn pointers() -> [(&'static CustomCursor, (i32, i32)); 3] {
    [
        (&SELECT_ROW, (1, 0)),
        (&SELECT_COLUMN, (0, 1)),
        (&SELECT_CELL, (1, -1)),
    ]
}

#[test]
fn each_hotspot_lies_on_the_tip_of_its_arrow() {
    for (cursor, toward) in pointers() {
        for scale in SCALES {
            let bitmap = cursor.rasterize(scale).expect("the SVG draws at its size");
            let name = format!("{} at {scale}", cursor.name);
            let behind = from_hotspot(&bitmap, toward, -3);
            assert_eq!(behind, BLACK, "the arrow lies behind the tip of {name}");
            let [.., alpha] = from_hotspot(&bitmap, toward, 0);
            assert!(alpha > 128, "the hotspot of {name} lies on the arrow");
            let beyond = (1..=3).any(|step| from_hotspot(&bitmap, toward, step) == BLACK);
            assert!(!beyond, "nothing black lies beyond the hotspot of {name}");
        }
    }
}

#[test]
fn a_white_outline_goes_around_each_arrow() {
    for (cursor, _) in pointers() {
        for scale in SCALES {
            let bitmap = cursor.rasterize(scale).expect("the SVG draws at its size");
            let (width, height) = (bitmap.size.width.0, bitmap.size.height.0);
            let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
            let black: Vec<_> = places.filter(|at| pixel(&bitmap, *at) == BLACK).collect();
            assert!(!black.is_empty(), "{} has a black body", cursor.name);
            for (x, y) in black {
                for next in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    let [.., alpha] = pixel(&bitmap, next);
                    assert!(
                        alpha > 128,
                        "{} at {scale}: the page shows at {next:?}, next to black",
                        cursor.name
                    );
                }
            }
        }
    }
}
