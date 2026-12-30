//! The definitions of the styles part and the numbering part, and Word's switch of Track
//! Changes for the whole document, in the shared document (**Shared definitions**). The root
//! map `definitions` holds, by the key of each style, abstract list and list, the bytes of its
//! element as a copy wrote it, or nothing for one that a copy removed; a definition without an
//! entry is that of the first version. The root map `settings` holds the switch once a copy
//! changed it. Each copy writes there the definitions that its commit made differ, and makes its
//! source hold each definition that another copy wrote, before the body that names it.

use std::collections::BTreeMap;

use f_office::transaction::{DefinitionKey, Edit, SourceDocument};
use loro::{LoroDoc, LoroValue, ValueOrContainer};

use crate::CollabError;
use crate::store::{DEFINITIONS, SETTINGS};

/// The key of the switch of Track Changes in the map of the settings.
const TRACK_REVISIONS: &str = "track_revisions";

/// The definitions of a document by their keys, each with its element's markup.
pub(crate) type Definitions = BTreeMap<DefinitionKey, String>;

/// What the first version of a document defines: its definitions and its switch of Track
/// Changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BaseDefinitions {
    definitions: Definitions,
    tracks_revisions: bool,
}

impl BaseDefinitions {
    /// What the source of the first version `source` defines.
    pub(crate) fn of(source: &SourceDocument) -> Self {
        Self {
            definitions: own_definitions(source),
            tracks_revisions: source.tracks_revisions(),
        }
    }
}

/// The definitions of `source` that the shared document can hold.
fn own_definitions(source: &SourceDocument) -> Definitions {
    source
        .definition_markup()
        .into_iter()
        .filter(|(key, _)| key_text(key).is_some())
        .collect()
}

/// The key of the entry of the definition `key` in the map of the definitions: its kind and its
/// ID; none for a kind that the shared document does not hold.
fn key_text(key: &DefinitionKey) -> Option<String> {
    match key {
        DefinitionKey::Style(id) => Some(format!("style:{id}")),
        DefinitionKey::AbstractList(id) => Some(format!("abstractNum:{id}")),
        DefinitionKey::List(id) => Some(format!("num:{id}")),
        _ => None,
    }
}

/// The definition key of the entry `text` of the map of the definitions.
pub(crate) fn key_of(text: &str) -> Option<DefinitionKey> {
    let (kind, id) = text.split_once(':')?;
    let id = id.to_owned();
    match kind {
        "style" => Some(DefinitionKey::Style(id)),
        "abstractNum" => Some(DefinitionKey::AbstractList(id)),
        "num" => Some(DefinitionKey::List(id)),
        _ => None,
    }
}

/// The definitions that `doc` holds: those of the first version `base`, with the entries of its
/// map in their place.
///
/// # Errors
///
/// Returns [`CollabError::Malformed`] for an entry of another form than the bytes of markup or
/// nothing.
fn shared(doc: &LoroDoc, base: &BaseDefinitions) -> Result<Definitions, CollabError> {
    let mut entries = Vec::new();
    doc.get_map(DEFINITIONS).for_each(|text, value| {
        entries.push((key_of(text), value));
    });
    let mut definitions = base.definitions.clone();
    for (key, value) in entries {
        let key = key.ok_or(CollabError::Malformed)?;
        match value {
            ValueOrContainer::Value(LoroValue::Binary(bytes)) => {
                let markup =
                    String::from_utf8(bytes.to_vec()).map_err(|_| CollabError::Malformed)?;
                definitions.insert(key, markup);
            }
            ValueOrContainer::Value(LoroValue::Null) => {
                definitions.remove(&key);
            }
            _ => return Err(CollabError::Malformed),
        }
    }
    Ok(definitions)
}

/// Whether `doc` tracks the changes of the whole document: as its map of the settings says, or
/// as the first version `base` did.
pub(crate) fn shared_tracking(doc: &LoroDoc, base: &BaseDefinitions) -> bool {
    match doc.get_map(SETTINGS).get(TRACK_REVISIONS) {
        Some(ValueOrContainer::Value(LoroValue::Bool(on))) => on,
        _ => base.tracks_revisions,
    }
}

/// Whether `doc` holds a definition or a setting that a copy wrote.
pub(crate) fn defines(doc: &LoroDoc) -> bool {
    !doc.get_map(DEFINITIONS).is_empty() || !doc.get_map(SETTINGS).is_empty()
}

/// What of the definitions to write into the shared document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writing {
    /// Every definition that differs, and those that the source lacks removed: a copy's own
    /// commit.
    All,
    /// The definitions that the source adds or changes, and none removed: the file of an agent,
    /// which another program may have written without the definitions that it did not use.
    Added,
}

/// Writes into `doc`, whose first version is `base`, the definitions of `source` that differ
/// from those that it holds, as `writing` says, and the switch of Track Changes of `source`
/// when it differs.
///
/// # Errors
///
/// Returns [`CollabError::Malformed`] when `doc` holds a definition of another form, and the
/// CRDT's errors.
pub(crate) fn write(
    doc: &LoroDoc,
    source: &SourceDocument,
    base: &BaseDefinitions,
    writing: Writing,
) -> Result<(), CollabError> {
    let held = shared(doc, base)?;
    let own = own_definitions(source);
    let map = doc.get_map(DEFINITIONS);
    for (key, markup) in &own {
        if held.get(key) != Some(markup) {
            let text = key_text(key).ok_or(CollabError::NotShared)?;
            map.insert(&text, LoroValue::Binary(markup.as_bytes().to_vec().into()))?;
        }
    }
    if writing == Writing::All {
        for key in held.keys().filter(|key| !own.contains_key(*key)) {
            let text = key_text(key).ok_or(CollabError::NotShared)?;
            if base.definitions.contains_key(key) {
                map.insert(&text, LoroValue::Null)?;
            } else {
                map.delete(&text)?;
            }
        }
    }
    let on = source.tracks_revisions();
    if on != shared_tracking(doc, base) {
        doc.get_map(SETTINGS).insert(TRACK_REVISIONS, on)?;
    }
    Ok(())
}

/// The edits that make `source` hold the definitions and the switch of Track Changes that
/// `doc`, whose first version is `base`, holds: each definition that differs put in place in the
/// order of the keys, so that every copy and every export writes them in one order, then each
/// definition that `doc` no longer holds removed, then the switch.
///
/// # Errors
///
/// Returns [`CollabError::Malformed`] when `doc` holds a definition of another form.
pub(crate) fn edits(
    doc: &LoroDoc,
    source: &SourceDocument,
    base: &BaseDefinitions,
) -> Result<Vec<Edit>, CollabError> {
    let held = shared(doc, base)?;
    let own = own_definitions(source);
    let mut edits: Vec<Edit> = held
        .iter()
        .filter(|(key, markup)| own.get(*key) != Some(*markup))
        .map(|(key, markup)| Edit::SetDefinition {
            key: key.clone(),
            xml: Some(markup.clone()),
        })
        .collect();
    edits.extend(
        own.keys()
            .filter(|key| !held.contains_key(*key))
            .map(|key| Edit::SetDefinition {
                key: key.clone(),
                xml: None,
            }),
    );
    let on = shared_tracking(doc, base);
    if source.tracks_revisions() != on {
        edits.push(Edit::SetTrackRevisions { on });
    }
    Ok(edits)
}
