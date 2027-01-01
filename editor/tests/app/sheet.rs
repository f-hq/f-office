//! The contact sheet of the app's pictures: each saved picture at half its size with its name,
//! what it shows and what the test checked, two to a row, or more when the sheet of two to a row
//! would be taller than the driver draws, so that a person reads the whole app at a glance.

use std::path::PathBuf;

use gpui::{
    Context, IntoElement, ParentElement as _, Pixels, Render, Size, Styled as _, Window, div, img,
    px, rgb, size,
};
use image::RgbaImage;

/// The fewest pictures on one row of the sheet.
const COLUMNS: usize = 2;
/// The longest side of a picture that the software Vulkan driver draws, in device pixels: its
/// largest texture. The sheet draws one device pixel to a logical pixel.
const LARGEST_SIDE: f32 = 16_384.0;
/// The space between tiles and around them, in logical pixels.
const GAP: f32 = 16.0;
/// The height of a tile's lines of words, in logical pixels.
const WORDS_HEIGHT: f32 = 44.0;
/// How much smaller than its window a picture is on the sheet.
const SHRINK: f32 = 2.0;

/// The face of the sheet's words, bundled with the native editor build.
pub const WORDS_FONT: &str = f_office_editor::doc::BUNDLED_UI_FONT_FAMILY;

/// One picture on the sheet.
pub struct Tile {
    name: &'static str,
    shows: &'static str,
    checked: String,
    size: Size<Pixels>,
    path: PathBuf,
}

impl Tile {
    /// The tile of the picture `picture` of the state `name`, saved at `path`, which shows
    /// `shows`, where the test checked `checked`.
    pub fn new(
        name: &'static str,
        shows: &'static str,
        checked: String,
        picture: &RgbaImage,
        path: PathBuf,
    ) -> Self {
        Self {
            name,
            shows,
            checked,
            size: size(
                px(picture.width() as f32 / SHRINK),
                px(picture.height() as f32 / SHRINK),
            ),
            path,
        }
    }
}

/// The contact sheet of `tiles`, in their order.
pub struct ContactSheet {
    tiles: Vec<Tile>,
    cell: Size<Pixels>,
}

impl ContactSheet {
    /// The sheet of `tiles`; each cell is as large as the largest picture.
    pub fn new(tiles: Vec<Tile>) -> Self {
        let width = tiles
            .iter()
            .map(|tile| tile.size.width)
            .fold(px(0.0), Pixels::max);
        let height = tiles
            .iter()
            .map(|tile| tile.size.height)
            .fold(px(0.0), Pixels::max);
        Self {
            tiles,
            cell: size(width, height + px(WORDS_HEIGHT)),
        }
    }

    /// The size of the sheet's window: two pictures to a row, or more when the rows of two would
    /// make the sheet taller than the driver draws.
    pub fn size(&self) -> Size<Pixels> {
        let mut columns = COLUMNS;
        while columns < self.tiles.len() && self.height(columns) > LARGEST_SIDE {
            columns += 1;
        }
        let width = GAP + columns as f32 * (f32::from(self.cell.width) + GAP);
        size(px(width), px(self.height(columns)))
    }

    /// The height of the sheet with `columns` pictures to a row, in logical pixels.
    fn height(&self, columns: usize) -> f32 {
        let rows = self.tiles.len().div_ceil(columns).max(1);
        GAP + rows as f32 * (f32::from(self.cell.height) + GAP)
    }
}

impl Render for ContactSheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let cell = self.cell;
        div()
            .size_full()
            .bg(rgb(0x00e8_e8e8))
            .p(px(GAP))
            .flex()
            .flex_wrap()
            .gap(px(GAP))
            .font_family(WORDS_FONT)
            .text_size(px(13.0))
            .text_color(rgb(0x0020_2020))
            .children(self.tiles.iter().map(|tile| {
                div()
                    .w(cell.width)
                    .h(cell.height)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        img(tile.path.clone())
                            .w(tile.size.width)
                            .h(tile.size.height)
                            .border_1()
                            .border_color(rgb(0x00a0_a0a0)),
                    )
                    .child(format!("{}: {}", tile.name, tile.shows))
                    .child(
                        div()
                            .text_color(rgb(0x0060_6060))
                            .child(tile.checked.clone()),
                    )
            }))
    }
}
