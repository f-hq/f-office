//! The files of the pictures of a document's source, which its drawings name by the IDs of
//! relationships: a copy of the document that shares its edits names a picture by its bytes.

use std::sync::Arc;

use f_office_xml::NodeKey;

use super::SourceDocument;
use super::markup::{elements, elements_within};
use super::objects::{ObjectProperties, paragraph_of, properties};
use crate::ns::{A, ASVG, R, W};

/// The file of a picture as the markup of a drawing of the source names it (**Picture file**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureFile {
    /// The ID of the relationship that names it (`r:embed`).
    pub id: String,
    /// The name of its part.
    pub part: String,
    /// Whether an edit added the part.
    pub added: bool,
}

impl SourceDocument {
    /// The files of the pictures that the element `node`, such as a drawing, names, in the order
    /// of its markup; without those that no part of the package holds.
    #[must_use]
    pub fn picture_files(&self, node: NodeKey) -> Vec<PictureFile> {
        let part = self.part_of(node);
        let owner = self.part_name(node);
        let mut found: Vec<PictureFile> = Vec::new();
        for element in elements_within(part, node) {
            if !part.is(element, A, "blip") && !part.is(element, ASVG, "svgBlip") {
                continue;
            }
            let Some(id) = part.attribute(element, Some(R), "embed") else {
                continue;
            };
            if found.iter().any(|known| known.id == id) {
                continue;
            }
            if let Some(name) = self.parts.target_of(owner, id) {
                found.push(PictureFile {
                    id: id.to_owned(),
                    added: self.parts.is_added(&name),
                    part: name,
                });
            }
        }
        found
    }

    /// The bytes of the file `part` of a picture ([`PictureFile::part`]), if the package holds
    /// it.
    #[must_use]
    pub fn picture_bytes(&self, part: &str) -> Option<Arc<[u8]>> {
        self.parts.file(part)
    }

    /// The name of the part that holds the element `node`.
    #[must_use]
    pub fn part_name(&self, node: NodeKey) -> &str {
        self.parts
            .name_numbered(node.part())
            .unwrap_or_else(|| self.parts.main())
    }

    /// What the markup of the drawing `drawing` (`w:drawing`) says of it; none for an element that
    /// is no drawing in a line of text or beside it.
    #[must_use]
    pub fn object_properties(&self, drawing: NodeKey) -> Option<ObjectProperties> {
        properties(self.part_of(drawing), drawing)
    }

    /// The paragraph that holds the drawing `drawing` most closely.
    #[must_use]
    pub fn paragraph_around(&self, drawing: NodeKey) -> Option<NodeKey> {
        paragraph_of(self.part_of(drawing), drawing)
    }

    /// The drawings (`w:drawing`) of every story of the source.
    #[must_use]
    pub fn drawings(&self) -> Vec<NodeKey> {
        let names = self.parts.text_parts();
        let parts = names.iter().filter_map(|name| self.parts.xml(name));
        std::iter::once(self.main())
            .chain(parts)
            .flat_map(|part| elements(part).filter(|node| part.is(*node, W, "drawing")))
            .collect()
    }
}
