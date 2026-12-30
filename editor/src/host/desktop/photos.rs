//! The photos of the live room's people on the desktop, read from `https://` addresses without
//! the account's session token or any other credential.

use std::sync::Arc;

use f_office_paint::ImageFormat;
use gpui::RenderImage;
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

use super::http::get_bytes_following_redirects;
use crate::photos::{PHOTO_BYTES_MOST, PHOTO_SIDE, photo_of};

/// The most bytes of a photo's decoded pixels: 4,096 by 4,096 pixels.
const PIXEL_BYTES_MOST: u64 = 4 * 4096 * 4096;

/// Reads the photo at the address `url`, on a thread that may wait; none when the address is not
/// `https://`, the site does not give it, or its file does not decode.
pub(super) fn load(url: &str) -> Option<Arc<RenderImage>> {
    let https = |url: &str| {
        let safe = url.starts_with("https://");
        safe.then_some(())
            .ok_or_else(|| "a photo's address is not https".to_owned())
    };
    let file = get_bytes_following_redirects(url, PHOTO_BYTES_MOST, https).ok()?;
    photo(&file)
}

/// The middle square of the picture file `file`, over white, as an avatar shows it.
fn photo(file: &[u8]) -> Option<Arc<RenderImage>> {
    let format = ImageFormat::detect(file);
    let picture = match f_office_paint::decode_file(file, format, PIXEL_BYTES_MOST) {
        Ok(picture) => picture,
        Err(_) => return None,
    };
    let (width, height) = (picture.width(), picture.height());
    let side = width.min(height);
    if side == 0 {
        return None;
    }
    let square = picture.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    let small = square.resize_exact(PHOTO_SIDE, PHOTO_SIDE, FilterType::Triangle);
    let mut face = RgbaImage::from_pixel(PHOTO_SIDE, PHOTO_SIDE, Rgba([255; 4]));
    imageops::overlay(&mut face, &small.to_rgba8(), 0, 0);
    photo_of(PHOTO_SIDE, face.into_raw())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The PNG file of three upright bands, red, green and blue, each `side` pixels wide and high.
    fn bands(side: u32) -> Vec<u8> {
        let picture = RgbaImage::from_fn(3 * side, side, |x, _| {
            let mut color = [0, 0, 0, 255];
            color[(x / side) as usize] = 255;
            Rgba(color)
        });
        let mut file = Cursor::new(Vec::new());
        picture
            .write_to(&mut file, image::ImageFormat::Png)
            .expect("the picture writes");
        file.into_inner()
    }

    #[test]
    fn a_photo_is_the_middle_square_of_its_picture() {
        let photo = photo(&bands(40)).expect("the file decodes");
        let size = photo.size(0);
        assert_eq!((size.width.0, size.height.0), (84, 84));
        let pixels = photo.as_bytes(0).expect("the first frame");
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 255, 0, 255])
        );
    }

    #[test]
    fn a_file_that_is_no_picture_and_an_address_without_https_give_no_photo() {
        assert!(photo(b"<html>not found</html>").is_none());
        assert!(load("http://127.0.0.1:9/photo.png").is_none());
        assert!(load("file:///photo.png").is_none());
    }
}
