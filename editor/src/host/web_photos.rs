//! The photos of the live room's people in a web page: the browser fetches and decodes each, so
//! that the module holds no more picture decoders. The page's own origin gets its cookies, as for
//! any request of the page; another site gets no cookie and no address of the page.

use std::sync::Arc;

use gpui::RenderImage;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, CanvasRenderingContext2d, HtmlCanvasElement, ImageBitmap, ReferrerPolicy, Request,
    RequestInit, RequestMode, Response, Url,
};

use crate::photos::{PHOTO_BYTES_MOST, PHOTO_SIDE, photo_of};

/// Loads the photo at the address `url`, which is on the page's origin or starts with
/// `https://`: none for another address, for a site that does not give it and for a file that is
/// too large.
///
/// # Errors
///
/// The browser refuses the address, the request or the file.
pub(super) async fn load(url: &str) -> Result<Option<Arc<RenderImage>>, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let origin = window.location().origin()?;
    let address = Url::new_with_base(url, &origin)?;
    if address.protocol() != "https:" && address.origin() != origin {
        return Ok(None);
    }
    let options = RequestInit::new();
    options.set_mode(RequestMode::Cors);
    options.set_referrer_policy(ReferrerPolicy::NoReferrer);
    let request = Request::new_with_str_and_init(&address.href(), &options)?;
    let response: Response = JsFuture::from(window.fetch_with_request(&request))
        .await?
        .dyn_into()?;
    if !response.ok() {
        return Ok(None);
    }
    let file: Blob = JsFuture::from(response.blob()?).await?.dyn_into()?;
    if file.size() > PHOTO_BYTES_MOST as f64 {
        return Ok(None);
    }
    let picture: ImageBitmap = JsFuture::from(window.create_image_bitmap_with_blob(&file)?)
        .await?
        .dyn_into()?;
    let document = window.document().ok_or("no document")?;
    let pixels = middle_square(&document, &picture);
    picture.close();
    Ok(photo_of(PHOTO_SIDE, pixels?))
}

/// The RGBA pixels of the middle square of `picture`, over white, [`PHOTO_SIDE`] pixels wide.
fn middle_square(document: &web_sys::Document, picture: &ImageBitmap) -> Result<Vec<u8>, JsValue> {
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_width(PHOTO_SIDE);
    canvas.set_height(PHOTO_SIDE);
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or("no canvas context")?
        .dyn_into()?;
    let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
    let (side, to) = (width.min(height), f64::from(PHOTO_SIDE));
    context.set_fill_style_str("white");
    context.fill_rect(0.0, 0.0, to, to);
    context.draw_image_with_image_bitmap_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        picture,
        (width - side) / 2.0,
        (height - side) / 2.0,
        side,
        side,
        0.0,
        0.0,
        to,
        to,
    )?;
    Ok(context.get_image_data(0.0, 0.0, to, to)?.data().0)
}
