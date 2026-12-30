//! The photos on the avatars of the review's cards: which account has which address, what was
//! asked of the host, and the pictures that came. The host loads each address once for one
//! document ([`crate::host::AppHost::load_photo`]). While a photo is on its way, and when it does
//! not come, the avatar shows the person's initial on their color.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use smallvec::smallvec;

/// The side of a loaded photo in pixels: three for each pixel of the largest avatar of a card.
pub const PHOTO_SIDE: u32 = 84;

/// The most bytes of a photo's file.
pub const PHOTO_BYTES_MOST: usize = 2 * 1024 * 1024;

/// The most addresses that one document loads.
const PHOTOS_MOST: usize = 256;

/// The loaded photos by the ID of their account.
pub type Photos = BTreeMap<String, Arc<RenderImage>>;

/// The photos of one document's people.
#[derive(Default)]
pub struct PhotoBook {
    /// The address of each account's photo, as the page or the room gives it now.
    wanted: BTreeMap<String, String>,
    /// The addresses that the host was asked for.
    asked: BTreeSet<String>,
    /// The photos that came, by their address.
    loaded: BTreeMap<String, Arc<RenderImage>>,
    shown: Rc<Photos>,
}

impl PhotoBook {
    /// Takes the addresses `wanted` of the accounts' photos in place of those before, and gives
    /// the ones to ask the host for: each once, and at most [`PHOTOS_MOST`] in all.
    pub fn want(&mut self, wanted: BTreeMap<String, String>) -> Vec<String> {
        if wanted == self.wanted {
            return Vec::new();
        }
        self.wanted = wanted;
        let mut new = Vec::new();
        for url in self.wanted.values() {
            if self.asked.len() < PHOTOS_MOST && self.asked.insert(url.clone()) {
                new.push(url.clone());
            }
        }
        self.show();
        new
    }

    /// Takes the photo `photo` of the address `url`.
    pub fn take(&mut self, url: &str, photo: Arc<RenderImage>) {
        self.loaded.insert(url.to_owned(), photo);
        self.show();
    }

    /// The photos to show, by the ID of their account.
    #[must_use]
    pub const fn shown(&self) -> &Rc<Photos> {
        &self.shown
    }

    fn show(&mut self) {
        self.shown = Rc::new(
            self.wanted
                .iter()
                .filter_map(|(account, url)| Some((account.clone(), self.loaded.get(url)?.clone())))
                .collect(),
        );
    }
}

/// The photo of the opaque RGBA pixels `rgba`, a square of `side` pixels; none when they do not
/// fill it.
#[must_use]
pub fn photo_of(side: u32, mut rgba: Vec<u8>) -> Option<Arc<RenderImage>> {
    // GPUI's images are BGRA.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = RgbaImage::from_raw(side, side, rgba)?;
    Some(Arc::new(RenderImage::new(smallvec![Frame::new(image)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(people: &[(&str, &str)]) -> BTreeMap<String, String> {
        people
            .iter()
            .map(|&(account, url)| (account.to_owned(), url.to_owned()))
            .collect()
    }

    #[test]
    fn each_address_is_asked_once_and_an_account_shows_the_photo_that_came() {
        let mut book = PhotoBook::default();
        let people = wanted(&[
            ("ada", "https://a"),
            ("bo", "https://b"),
            ("cy", "https://a"),
        ]);
        assert_eq!(book.want(people.clone()), ["https://a", "https://b"]);
        assert!(book.want(people).is_empty());
        assert!(book.shown().is_empty(), "the initials show first");
        let photo = photo_of(1, vec![1, 2, 3, 255]).expect("a pixel");
        book.take("https://a", photo);
        assert_eq!(book.shown().keys().collect::<Vec<_>>(), ["ada", "cy"]);
        // Another address of a person shows their initial until its photo comes.
        assert_eq!(book.want(wanted(&[("ada", "https://c")])), ["https://c"]);
        assert!(book.shown().is_empty());
        assert!(book.want(wanted(&[("ada", "https://a")])).is_empty());
        assert_eq!(book.shown().len(), 1, "the photo that came stays");
    }

    #[test]
    fn a_document_loads_a_bounded_number_of_photos() {
        let mut book = PhotoBook::default();
        let many = (0..PHOTOS_MOST + 9)
            .map(|at| (format!("{at}"), format!("https://{at}")))
            .collect();
        assert_eq!(book.want(many).len(), PHOTOS_MOST);
    }

    #[test]
    fn pixels_that_do_not_fill_the_square_are_no_photo() {
        assert!(photo_of(2, vec![0; 4]).is_none());
    }
}
