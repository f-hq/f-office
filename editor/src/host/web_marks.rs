//! The marks on the comments of the document in a web page ([`crate::comment_marks`]). The page
//! gives the whole list of reactions ([`reactions_of`]) and of the comments that mention the
//! reader ([`mentions_of`]), and hears what the reader does through `onReaction`, `onMention` and
//! `onMentionsRead` ([`mark_message`]). The module holds no font with emoji, so the browser draws
//! each with the person's own ([`emoji_picture`]).

use std::sync::Arc;

use gpui::RenderImage;
use js_sys::{Array, Object};
use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use super::web::{field, set};
use super::web_presence::text;
use crate::comment_marks::{MarkAction, Mention, Reaction};
use crate::photos::photo_of;

/// The side of an emoji's picture in pixels: three for each pixel of the largest that shows.
const EMOJI_SIDE: u32 = 60;

/// The part of the picture's side that the emoji's font size takes, which leaves the glyph of each
/// system's emoji font within the picture.
const EMOJI_SIZE: f64 = 0.8;

/// The reactions of the page's list `value`.
///
/// # Errors
///
/// `value` is not a list, or one of its reactions lacks a field or has one of the wrong type.
pub fn reactions_of(value: &JsValue) -> Result<Vec<Reaction>, String> {
    items_of(value, "reaction", |item| {
        let count = field(item, "count")
            .as_f64()
            .filter(|count| *count >= 0.0 && count.fract() == 0.0)
            .ok_or("count is not a whole number")?;
        Ok(Reaction {
            comment_key: text(item, "commentKey")?,
            emoji: text(item, "emoji")?,
            user_ids: texts(&field(item, "userIds")).ok_or("userIds is not a list of texts")?,
            count: count as usize,
            reacted: truth(item, "reacted")?,
        })
    })
}

/// The comments that mention the reader of the page's list `value`.
///
/// # Errors
///
/// `value` is not a list, or one of its mentions lacks a field or has one of the wrong type.
pub fn mentions_of(value: &JsValue) -> Result<Vec<Mention>, String> {
    items_of(value, "mention", |item| {
        Ok(Mention {
            comment_key: text(item, "commentKey")?,
            unread: truth(item, "unread")?,
        })
    })
}

/// Each object of the page's list `value` as `read` reads it; `what` names one in an error.
fn items_of<T>(
    value: &JsValue,
    what: &str,
    read: impl Fn(&JsValue) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let list = value
        .dyn_ref::<Array>()
        .ok_or_else(|| format!("the {what}s are not a list"))?;
    list.iter()
        .enumerate()
        .map(|(index, item)| {
            if item.is_object() {
                read(&item)
            } else {
                Err("it is not an object".to_owned())
            }
            .map_err(|error| format!("{what} {index}: {error}"))
        })
        .collect()
}

fn truth(item: &JsValue, name: &str) -> Result<bool, String> {
    field(item, name)
        .as_bool()
        .ok_or_else(|| format!("{name} is not true or false"))
}

fn texts(value: &JsValue) -> Option<Vec<String>> {
    let list = value.dyn_ref::<Array>()?;
    list.iter().map(|item| item.as_string()).collect()
}

/// The name of the page's callback that hears `action`, and its object: `{ commentKey, emoji, on }`,
/// `{ commentKey, userIds }` or `{ commentKeys }`.
#[must_use]
pub fn mark_message(action: &MarkAction) -> (&'static str, Object) {
    let object = Object::new();
    let list =
        |texts: &[String]| -> Array { texts.iter().map(|text| JsValue::from_str(text)).collect() };
    let name = match action {
        MarkAction::React {
            comment_key,
            emoji,
            on,
        } => {
            set(&object, "commentKey", &JsValue::from_str(comment_key));
            set(&object, "emoji", &JsValue::from_str(emoji));
            set(&object, "on", &JsValue::from_bool(*on));
            "onReaction"
        }
        MarkAction::Mention {
            comment_key,
            user_ids,
        } => {
            set(&object, "commentKey", &JsValue::from_str(comment_key));
            set(&object, "userIds", &list(user_ids));
            "onMention"
        }
        MarkAction::Read(keys) => {
            set(&object, "commentKeys", &list(keys));
            "onMentionsRead"
        }
    };
    (name, object)
}

/// The picture of `emoji` in the person's own emoji font; none when the browser draws none.
pub(super) fn emoji_picture(emoji: &str) -> Option<Arc<RenderImage>> {
    let document = web_sys::window()?.document()?;
    photo_of(EMOJI_SIDE, pixels_of(&document, emoji).ok()?)
}

fn pixels_of(document: &web_sys::Document, emoji: &str) -> Result<Vec<u8>, JsValue> {
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_width(EMOJI_SIDE);
    canvas.set_height(EMOJI_SIDE);
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or("no canvas context")?
        .dyn_into()?;
    let side = f64::from(EMOJI_SIDE);
    context.set_font(&format!(
        "{}px \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Noto Color Emoji\", sans-serif",
        side * EMOJI_SIZE
    ));
    context.set_text_align("center");
    context.set_text_baseline("alphabetic");
    // The glyph's own box goes to the middle, which the fonts place apart from the line's.
    let size = context.measure_text(emoji)?;
    let (up, down) = (
        size.actual_bounding_box_ascent(),
        size.actual_bounding_box_descent(),
    );
    context.fill_text(emoji, side / 2.0, (side + up - down) / 2.0)?;
    Ok(context.get_image_data(0.0, 0.0, side, side)?.data().0)
}
