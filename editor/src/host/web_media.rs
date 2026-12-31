//! The pictures of a live room in a web page: the page's `uploadMedia` stores a picture that the
//! person inserted, and its `fetchMedia` gives the bytes of one by its hash. Both answer with a
//! promise.

use f_office_docs_collab::MediaFile;
use js_sys::{Function, Object, Promise, Uint8Array};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::web::set;

/// The object that `uploadMedia` gets for the picture `file`: its `sha256`, its `contentType` and
/// its `bytes`.
pub(super) fn media_object(file: &MediaFile) -> Object {
    let object = Object::new();
    set(&object, "sha256", &JsValue::from_str(&file.name.sha256));
    let content_type = file.name.content_type();
    set(&object, "contentType", &JsValue::from_str(content_type));
    set(&object, "bytes", &Uint8Array::from(&*file.data));
    object
}

/// What the page's function `function`, named `name`, answers to `argument` once its promise
/// ends.
///
/// # Errors
///
/// The function throws, or its promise fails.
pub(super) async fn answer_of(
    function: &Function,
    name: &str,
    argument: &JsValue,
) -> Result<JsValue, String> {
    let failed = |error: JsValue| format!("the host's {name} failed: {error:?}");
    let answer = function.call1(&JsValue::NULL, argument).map_err(failed)?;
    JsFuture::from(Promise::resolve(&answer))
        .await
        .map_err(failed)
}

/// The bytes that `fetchMedia` gave, a `Uint8Array` or an `ArrayBuffer`.
pub(super) fn bytes_of(answer: &JsValue) -> Option<Vec<u8>> {
    if let Some(bytes) = answer.dyn_ref::<Uint8Array>() {
        return Some(bytes.to_vec());
    }
    answer
        .is_instance_of::<js_sys::ArrayBuffer>()
        .then(|| Uint8Array::new(answer).to_vec())
}
