//! The files of the pictures of a document's source, which its drawings name by the IDs of
//! relationships: a copy of the document that shares its edits names a picture by its bytes.

use std::sync::Arc;

use f_office_xml::{NodeKey, XmlPart};

use super::SourceDocument;
use super::markup::{elements, elements_within};
use super::objects::{ObjectProperties, paragraph_of, properties};
use crate::ns::{A, A14, ASVG, R, V, W};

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

/// The attribute of the namespace of relationships by which the element `node` of `part` names the
/// file of a picture: a picture of DrawingML, its vector form, the file of its effects, or the
/// picture of a VML shape. None for another element.
pub(super) fn file_attribute(part: &XmlPart, node: NodeKey) -> Option<&'static str> {
    let embeds = [(A, "blip"), (ASVG, "svgBlip"), (A14, "imgLayer")];
    if embeds.iter().any(|(ns, local)| part.is(node, ns, local)) {
        return Some("embed");
    }
    part.is(node, V, "imagedata").then_some("id")
}

/// The ID of the relationship by which the element `node` of `part` names the file of a picture,
/// if it names one.
pub(super) fn file_id(part: &XmlPart, node: NodeKey) -> Option<&str> {
    part.attribute(node, Some(R), file_attribute(part, node)?)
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
            let Some(id) = file_id(part, element) else {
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
        self.elements_named(&["drawing"])
    }

    /// The elements of every story of the source that hold drawings or pictures: the drawings,
    /// and the older pictures and the embedded objects (`w:pict`, `w:object`), whose markup is VML.
    #[must_use]
    pub fn picture_holders(&self) -> Vec<NodeKey> {
        self.elements_named(&["drawing", "pict", "object"])
    }

    /// The elements of `WordprocessingML` of every story whose local names `locals` holds.
    fn elements_named(&self, locals: &[&str]) -> Vec<NodeKey> {
        let names = self.parts.text_parts();
        let parts = names.iter().filter_map(|name| self.parts.xml(name));
        let is_one = |part: &XmlPart, node| locals.iter().any(|local| part.is(node, W, local));
        std::iter::once(self.main())
            .chain(parts)
            .flat_map(|part| elements(part).filter(move |node| is_one(part, *node)))
            .collect()
    }
}
