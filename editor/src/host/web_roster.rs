//! The live room's accounts in a web page. The editor asks the page for the accounts that its
//! document names ([`needed_object`]) through `onCollaboratorsNeeded`, and the page names them as
//! a list of plain objects ([`collaborators_of`]).
//!
//! Each account is an object with `userId`, `displayName` and `isAgent`, and it may hold
//! `avatarUrl` and `email`.

use js_sys::{Array, Object};
use wasm_bindgen::{JsCast as _, JsValue};

use super::web::{field, set};
use super::web_presence::text;
use crate::roster::Collaborator;

/// The accounts of the page's list `value`.
///
/// # Errors
///
/// `value` is not a list, or one of its accounts lacks a field or has one of the wrong type.
pub fn collaborators_of(value: &JsValue) -> Result<Vec<Collaborator>, String> {
    let list = value
        .dyn_ref::<Array>()
        .ok_or("the collaborators are not a list")?;
    list.iter()
        .enumerate()
        .map(|(index, item)| {
            collaborator_of(&item).map_err(|error| format!("collaborator {index}: {error}"))
        })
        .collect()
}

/// One account of the page's list.
fn collaborator_of(item: &JsValue) -> Result<Collaborator, String> {
    if !item.is_object() {
        return Err("it is not an object".to_owned());
    }
    Ok(Collaborator {
        user_id: text(item, "userId")?,
        display_name: text(item, "displayName")?,
        avatar_url: field(item, "avatarUrl").as_string(),
        email: field(item, "email").as_string(),
        is_agent: field(item, "isAgent")
            .as_bool()
            .ok_or("isAgent is not true or false")?,
    })
}

/// The object of `onCollaboratorsNeeded`: `{ userIds }`.
#[must_use]
pub fn needed_object(user_ids: &[String]) -> Object {
    let object = Object::new();
    let ids: Array = user_ids.iter().map(|id| JsValue::from_str(id)).collect();
    set(&object, "userIds", &ids);
    object
}
