//! The definitions of a document's styles part and numbering part one by one (**Shared
//! definitions**): each style, abstract list and list by its kind and its ID, with its element as
//! markup, and the edit that puts one in place of another. A copy of a document that another
//! copy edits takes the definitions that the other copy's edits added or changed this way, whole
//! and with their IDs, so that the paragraphs, runs and tables that name them find them.

use f_office_xml::{NodeKey, XmlPart};

use super::super::{Refusal, SourceDocument};
use super::Work;
use crate::kinds;
use crate::ns::{REL_NUMBERING, REL_STYLES, W};

/// A definition of a document's styles part or numbering part, by its kind and its ID
/// (**Definition key**): what a paragraph, a run or a table names by that ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum DefinitionKey {
    /// A style (`w:style`), by its `w:styleId`.
    Style(String),
    /// An abstract list (`w:abstractNum`), by its `w:abstractNumId`.
    AbstractList(String),
    /// A list (`w:num`), by its `w:numId`.
    List(String),
}

impl DefinitionKey {
    /// The local name of the definition's element and of the attribute that holds its ID.
    const fn names(&self) -> (&'static str, &'static str) {
        match self {
            Self::Style(_) => ("style", "styleId"),
            Self::AbstractList(_) => ("abstractNum", "abstractNumId"),
            Self::List(_) => ("num", "numId"),
        }
    }

    /// The ID of the definition.
    fn id(&self) -> &str {
        match self {
            Self::Style(id) | Self::AbstractList(id) | Self::List(id) => id,
        }
    }

    /// The type of the main part's relationship to the part that holds the definition.
    const fn relationship(&self) -> &'static str {
        match self {
            Self::Style(_) => REL_STYLES,
            Self::AbstractList(_) | Self::List(_) => REL_NUMBERING,
        }
    }

    /// The key of the element `node` of `part`, when it is a definition with an ID.
    fn of(part: &XmlPart, node: NodeKey) -> Option<Self> {
        let make: [(&str, &str, fn(String) -> Self); 3] = [
            ("style", "styleId", Self::Style),
            ("abstractNum", "abstractNumId", Self::AbstractList),
            ("num", "numId", Self::List),
        ];
        make.iter().find_map(|(local, attribute, make)| {
            part.is(node, W, local)
                .then(|| part.attribute(node, Some(W), attribute))
                .flatten()
                .map(|id| make(id.to_owned()))
        })
    }

    /// Whether the element `node` of `part` is the definition of this key.
    fn is(&self, part: &XmlPart, node: NodeKey) -> bool {
        let (local, attribute) = self.names();
        part.is(node, W, local) && part.attribute(node, Some(W), attribute) == Some(self.id())
    }
}

/// The definitions among the children of the root `root` of `part`, each with its element as
/// markup, the first of each key only.
fn definitions_of(part: &XmlPart, root: NodeKey, found: &mut Vec<(DefinitionKey, String)>) {
    for child in part.children(root) {
        let Some(key) = DefinitionKey::of(part, child) else {
            continue;
        };
        if found.iter().any(|(known, _)| *known == key) {
            continue;
        }
        let markup = String::from_utf8_lossy(&part.node_bytes(child)).into_owned();
        found.push((key, markup));
    }
}

impl SourceDocument {
    /// The definitions of the styles part and of the numbering part of the current version,
    /// each by its key with its element as markup, in the order of the parts: the styles, then
    /// the abstract lists and the lists. Of definitions of one key, the first counts; one
    /// without an ID is none. The markup holds no declaration of the prefixes that the part's
    /// root binds.
    #[must_use]
    pub fn definition_markup(&self) -> Vec<(DefinitionKey, String)> {
        let mut found = Vec::new();
        for relationship in [REL_STYLES, REL_NUMBERING] {
            let Some(part) = self
                .parts
                .part_by_type(relationship)
                .and_then(|name| self.parts.xml(&name))
            else {
                continue;
            };
            if let Ok(root) = part.root_element() {
                definitions_of(part, root, &mut found);
            }
        }
        found
    }
}

impl Work<'_> {
    /// Puts the definition `xml` in place of the definition of `key` in the styles part or the
    /// numbering part, or after the last definition of its kind when the part has none of that
    /// key, an abstract list before the first list; removes the definition of `key` for `None`.
    /// Makes the part, with its relationship and its content type, when the source has none.
    /// Markup that is not one element of the kind and the ID of `key` is refused.
    pub(super) fn set_definition(
        &mut self,
        key: &DefinitionKey,
        xml: Option<&str>,
    ) -> Result<(), Refusal> {
        let name = match (self.parts.part_by_type(key.relationship()), xml) {
            (Some(name), _) => name,
            (None, None) => return Ok(()),
            (None, Some(_)) => match key {
                DefinitionKey::Style(_) => self.add_word_part(kinds::STYLES)?,
                DefinitionKey::AbstractList(_) | DefinitionKey::List(_) => self.add_numbering()?,
            },
        };
        let part = self.parts.xml(&name).ok_or(Refusal::NoSuchPart)?;
        let root = part.root_element()?;
        let own = part.children(root).position(|child| key.is(part, child));
        let range = match (own, xml) {
            (Some(index), _) => index..index + 1,
            (None, None) => return Ok(()),
            (None, Some(_)) => {
                let index = place_of(part, root, key);
                index..index
            }
        };
        let part = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        let keys = part.replace_children(root, range, xml.unwrap_or_default())?;
        match (keys.as_slice(), xml) {
            ([], None) => Ok(()),
            ([element], Some(_)) if key.is(part, *element) => Ok(()),
            _ => Err(Refusal::InvalidValue),
        }
    }
}

/// The index among the children of the root `root` of `part` at which a new definition of
/// `key` goes: after the last definition of its kind, else before the first element that the
/// schema puts after the definitions of its kind, else at the end.
fn place_of(part: &XmlPart, root: NodeKey, key: &DefinitionKey) -> usize {
    let (local, _) = key.names();
    let children: Vec<NodeKey> = part.children(root).collect();
    if let Some(last) = children.iter().rposition(|child| part.is(*child, W, local)) {
        return last + 1;
    }
    let after: &[&str] = match key {
        DefinitionKey::Style(_) => &[],
        DefinitionKey::AbstractList(_) => &["num", "numIdMacAtCleanup"],
        DefinitionKey::List(_) => &["numIdMacAtCleanup"],
    };
    children
        .iter()
        .position(|child| after.iter().any(|local| part.is(*child, W, local)))
        .unwrap_or(children.len())
}
