//! The live room's accounts in a web page. The editor asks the page for the accounts that its
//! document names and for those of its imported authors ([`needed_object`]) through
//! `onCollaboratorsNeeded`, and the page names them as a list of plain objects
//! ([`collaborators_of`]).
//!
//! Each account is an object with `userId`, `displayName` and `isAgent`, and it may hold
//! `avatarUrl`, `email` and `importedAuthors`, the hints of the file's authors who are the
//! person: their names, or the IDs of the Word accounts that the file records for them.

use js_sys::Object;
use wasm_bindgen::JsValue;

use super::web::{field, set};
use super::web_presence::{items_of, text, text_list, texts, truth};
use crate::roster::Collaborator;

/// The accounts of the page's list `value`.
///
/// # Errors
///
/// `value` is not a list, or one of its accounts lacks a field or has one of the wrong type.
pub fn collaborators_of(value: &JsValue) -> Result<Vec<Collaborator>, String> {
    items_of(value, "collaborator", collaborator_of)
}

/// One account of the page's list.
fn collaborator_of(item: &JsValue) -> Result<Collaborator, String> {
    Ok(Collaborator {
        user_id: text(item, "userId")?,
        display_name: text(item, "displayName")?,
        avatar_url: field(item, "avatarUrl").as_string(),
        email: field(item, "email").as_string(),
        is_agent: truth(item, "isAgent")?,
        imported_authors: names_of(&field(item, "importedAuthors"))?,
    })
}

/// The names of the page's list `value`, none for a missing list.
fn names_of(value: &JsValue) -> Result<Vec<String>, String> {
    if value.is_null() || value.is_undefined() {
        return Ok(Vec::new());
    }
    texts(value).ok_or_else(|| "importedAuthors is not a list of texts".to_owned())
}

/// The object of `onCollaboratorsNeeded`: `{ userIds }`, with `authors`, the hints of the
/// imported authors, when the editor asks for any.
#[must_use]
pub fn needed_object(user_ids: &[String], authors: &[String]) -> Object {
    let object = Object::new();
    set(&object, "userIds", &text_list(user_ids));
    if !authors.is_empty() {
        set(&object, "authors", &text_list(authors));
    }
    object
}
