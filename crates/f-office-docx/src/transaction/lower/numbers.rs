//! The next numbers that a source gives to the elements that its edits add: the ID of a drawing
//! (`wp:docPr/@id`), the number of an annotation (`w:id`) and the ID of a paragraph
//! (`w14:paraId`). The source finds the numbers that its main part and every XML part beside it
//! hold when it reads them, so that an edit takes a number without a walk of a part. Each
//! drawing ID and annotation number that it gives after is one above the last, and each
//! paragraph ID the lowest that is free, so that no number that the version held is given
//! again. The source of the patch planner of `foffice` finds them at the first number that a
//! list takes, and the redline before it compares, in the parts of both of its packages.

use std::collections::BTreeSet;
use std::sync::Arc;

use f_office_opc::Package;
use f_office_xml::{Limits as XmlLimits, NodeKey, XmlPart};

use super::super::markup::elements;
use crate::ns::{self, W, W14, W15, WP};
use crate::params::{HEX_RADIX, MAX_PARA_ID};
use crate::part_names::is_xml_name;

/// The attributes that hold a paragraph ID: the ID of a paragraph, and the ID and the parent
/// of a comment's paragraph in the comments' extended part.
const PARAGRAPH_IDS: [(&str, &str); 3] = [(W14, "paraId"), (W15, "paraId"), (W15, "paraIdParent")];

/// The next numbers of a source: above those of the parts that it read, and above those that
/// it gave or reserved since.
#[derive(Clone, Debug)]
pub(crate) struct NextNumbers {
    /// The largest drawing ID of every part read and of those given since; none before one.
    drawing: Option<u64>,
    /// The drawing IDs that the parts hold, or that the numbers gave or an edit brought.
    drawings: Arc<BTreeSet<u64>>,
    /// The largest annotation number of every part read and of those given since; none before
    /// one.
    annotation: Option<u64>,
    /// The paragraph IDs that the parts hold, or that the numbers gave or reserved.
    paragraphs: Arc<BTreeSet<u32>>,
    /// The paragraph ID from which the next free one is looked for.
    paragraph: u32,
    /// Whether an edit made a field since the source was read.
    field: bool,
}

/// A paragraph ID that the text `name` gives, always the same one.
#[must_use]
pub fn named_number(name: &str) -> u32 {
    // One more than the count of the values of a byte, so that each byte of the name counts.
    const SPREAD: u32 = (1 << u8::BITS) + 1;
    let hash = name.bytes().fold(0, |hash: u32, byte| {
        hash.wrapping_mul(SPREAD).wrapping_add(u32::from(byte))
    });
    (hash & MAX_PARA_ID).max(1)
}

impl NextNumbers {
    /// The numbers above those of the main part `main`.
    pub(crate) fn of_main(main: &XmlPart) -> Self {
        Self::of_parts([main])
    }

    /// The numbers above those of the XML parts `parts`.
    pub(crate) fn of_parts<'p>(parts: impl IntoIterator<Item = &'p XmlPart>) -> Self {
        let numbers = Self {
            drawing: None,
            drawings: Arc::default(),
            annotation: None,
            paragraphs: Arc::default(),
            paragraph: 1,
            field: false,
        };
        parts.into_iter().fold(numbers, Self::with_part)
    }

    /// The numbers above those of the XML part `part` too.
    pub(crate) fn with_part(mut self, part: &XmlPart) -> Self {
        let paragraphs = Arc::make_mut(&mut self.paragraphs);
        let drawings = Arc::make_mut(&mut self.drawings);
        for node in elements(part) {
            if let Some(id) = drawing_id(part, node) {
                self.drawing = self.drawing.max(Some(id));
                drawings.insert(id);
            }
            if let Some(number) = annotation_number(part, node) {
                self.annotation = self.annotation.max(Some(number));
            }
            paragraphs.extend(paragraph_ids(part, node));
        }
        self
    }

    /// The numbers above those of each XML part that the relationships of the part `source` of
    /// `package` name too, read within `limits`; a part that does not read holds none.
    pub(crate) fn with_related(
        mut self,
        package: &Package,
        source: &str,
        limits: &XmlLimits,
    ) -> Self {
        let names = package.relationships(source).map_or_default(|part| {
            (part.relationships.iter())
                .filter(|rel| !rel.external && is_xml_name(&rel.target))
                .map(|rel| rel.target.clone())
                .collect::<Vec<_>>()
        });
        for name in names {
            let parsed = (package.part(&name)).and_then(|bytes| {
                XmlPart::parse(Arc::from(bytes), limits, ns::STRICT_ALIASES).ok()
            });
            if let Some(part) = parsed {
                self = self.with_part(&part);
            }
        }
        self
    }

    /// The next drawing ID: one above the largest, or 1; the numbers then give it no more.
    /// None when the largest is the largest number.
    pub(crate) fn take_drawing(&mut self) -> Option<u64> {
        let next = self
            .drawing
            .map_or(Some(1), |largest| largest.checked_add(1))?;
        self.drawing = Some(next);
        Arc::make_mut(&mut self.drawings).insert(next);
        Some(next)
    }

    /// Takes the drawing ID `id` of a drawing that an edit brings, and gives it back when no
    /// drawing had it, or else the next one.
    pub(crate) fn bring_drawing(&mut self, id: Option<u64>) -> Option<u64> {
        let Some(id) = id.filter(|id| !self.drawings.contains(id)) else {
            return self.take_drawing();
        };
        Arc::make_mut(&mut self.drawings).insert(id);
        self.drawing = self.drawing.max(Some(id));
        Some(id)
    }

    /// Whether the document holds a drawing, or an edit put one into it.
    pub(crate) const fn has_drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// Notes that an edit put a drawing with its own number into the document.
    pub(crate) fn note_drawing(&mut self) {
        self.drawing.get_or_insert(0);
    }

    /// Whether an edit may have made a field since the source was read: without one, no edit has a
    /// field to take away with its result.
    pub(crate) const fn has_new_field(&self) -> bool {
        self.field
    }

    /// Notes that an edit made a field.
    pub(crate) const fn note_field(&mut self) {
        self.field = true;
    }

    /// The next annotation number: one above the largest, or 0; the numbers then give it no
    /// more. None when the largest is the largest number.
    pub(crate) fn take_annotation(&mut self) -> Option<u64> {
        let next = (self.annotation).map_or(Some(0), |largest| largest.checked_add(1))?;
        self.annotation = Some(next);
        Some(next)
    }

    /// The lowest paragraph ID from 1 that no part holds and the numbers did not give or
    /// reserve, above the last that they gave, as eight hexadecimal digits in upper case; the
    /// numbers then give it no more. None when every ID up to the largest is taken.
    pub(crate) fn take_paragraph_id(&mut self) -> Option<String> {
        let from = self.paragraph.max(1);
        let free = (from..=MAX_PARA_ID)
            .chain(1..from)
            .find(|id| !self.paragraphs.contains(id))?;
        Arc::make_mut(&mut self.paragraphs).insert(free);
        self.paragraph = free.saturating_add(1);
        Some(format!("{free:08X}"))
    }

    /// A free paragraph ID for the comment `comment`, which its file gives none: the same one in
    /// every copy of the document.
    pub(super) fn take_paragraph_id_of(&mut self, comment: &str) -> Option<String> {
        let first = named_number(comment);
        let next = std::mem::replace(&mut self.paragraph, first);
        let taken = self.take_paragraph_id();
        self.paragraph = next;
        taken
    }

    /// Makes the numbers look for the next free paragraph ID from `first` on, or from the first one
    /// for none.
    pub(crate) fn start_paragraph_ids(&mut self, first: Option<u32>) {
        self.paragraph = first.unwrap_or(1);
    }

    /// Reserves the paragraph ID `id`, in hexadecimal digits, such as the ID of a comment that
    /// an edit brings into the source: the numbers give it no more. Says whether the ID was
    /// free: no part held it, and the numbers had not given or reserved it.
    pub(super) fn reserve_paragraph_id(&mut self, id: &str) -> bool {
        let Ok(id) = u32::from_str_radix(id.trim(), HEX_RADIX) else {
            return false;
        };
        Arc::make_mut(&mut self.paragraphs).insert(id)
    }
}

/// The ID of the drawing whose properties are `node` (`wp:docPr/@id`); none for another node.
fn drawing_id(part: &XmlPart, node: NodeKey) -> Option<u64> {
    if !part.is(node, WP, "docPr") {
        return None;
    }
    part.attribute(node, None, "id")
        .and_then(|id| id.trim().parse().ok())
}

/// The annotation number of the element `node` (`w:id`), if it has one.
fn annotation_number(part: &XmlPart, node: NodeKey) -> Option<u64> {
    part.attribute(node, Some(W), "id")
        .and_then(|id| id.trim().parse().ok())
}

/// The paragraph IDs of the element `node` of `part`.
fn paragraph_ids(part: &XmlPart, node: NodeKey) -> impl Iterator<Item = u32> + '_ {
    PARAGRAPH_IDS.iter().filter_map(move |(namespace, local)| {
        part.attribute(node, Some(namespace), local)
            .and_then(|id| u32::from_str_radix(id.trim(), HEX_RADIX).ok())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use f_office_opc::{Limits, Package};
    use f_office_xml::XmlPart;

    use super::NextNumbers;
    use crate::transaction::SourceParts;

    /// The namespaces of the tests' parts.
    const NAMESPACES: &str = concat!(
        r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" "#,
        r#"xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" "#,
        r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing""#,
    );

    /// A part whose root element `w:{root}` holds `content`.
    fn part(root: &str, content: &str) -> String {
        format!("<w:{root} {NAMESPACES}>{content}</w:{root}>")
    }

    /// The main part that holds `content` in its body, and the parts of a package whose main
    /// part names a header that holds `header` and a comments' extended part that holds
    /// `extended`.
    fn source(content: &str, header: &str, extended: &str) -> (XmlPart, SourceParts) {
        let document = part("document", &format!("<w:body>{content}</w:body>"));
        let bytes = crate::testing::package(document.clone())
            .part(
                crate::testing::CONTENT_TYPES_PART,
                crate::testing::CONTENT_TYPES,
            )
            .part("word/header1.xml", part("hdr", header))
            .part("word/commentsExtended.xml", part("commentsEx", extended))
            .relationship(crate::testing::DOCUMENT, "rId1", "header", "header1.xml")
            .zip()
            .unwrap();
        let package = Package::open(&bytes, &Limits::default()).unwrap();
        let mut parts = SourceParts::new(crate::testing::DOCUMENT, f_office_xml::Limits::default())
            .with_names(package.part_names());
        parts.read_from(&package, "word/header1.xml");
        parts.read_from(&package, "word/commentsExtended.xml");
        let main = XmlPart::parse(
            Arc::from(document.into_bytes()),
            &f_office_xml::Limits::default(),
            &[],
        )
        .unwrap();
        (main, parts)
    }

    /// The numbers of the main part `main` and of the XML parts of `parts`, as a source finds
    /// them when it reads its parts.
    fn numbers_of((main, parts): &(XmlPart, SourceParts)) -> NextNumbers {
        parts
            .xml_parts()
            .fold(NextNumbers::of_main(main), NextNumbers::with_part)
    }

    #[test]
    fn gives_annotation_numbers_above_those_of_every_part_read_without_spaces() {
        let mut numbers = numbers_of(&source(
            r#"<w:p><w:bookmarkStart w:id=" 2 " w:name="a"/></w:p>"#,
            r#"<w:p><w:bookmarkStart w:id="9 " w:name="b"/></w:p>"#,
            "",
        ));
        assert_eq!(numbers.take_annotation(), Some(10));
        assert_eq!(numbers.take_annotation(), Some(11));
    }

    #[test]
    fn gives_the_first_annotation_number_0_and_the_first_drawing_id_1() {
        let mut numbers = numbers_of(&source("<w:p/>", "<w:p/>", ""));
        assert_eq!(numbers.take_annotation(), Some(0));
        assert_eq!(numbers.take_drawing(), Some(1));
    }

    #[test]
    fn gives_drawing_ids_above_those_of_every_part() {
        let mut numbers = numbers_of(&source(
            r#"<w:p><wp:docPr id="3" name="a"/></w:p>"#,
            r#"<w:p><wp:docPr id=" 12" name="b"/></w:p>"#,
            "",
        ));
        assert_eq!(numbers.take_drawing(), Some(13));
        assert_eq!(numbers.take_drawing(), Some(14));
    }

    #[test]
    fn gives_no_annotation_number_or_drawing_id_after_the_largest_number() {
        let mut numbers = numbers_of(&source(
            r#"<w:p><w:bookmarkStart w:id="18446744073709551614" w:name="a"/></w:p>"#,
            r#"<w:p><wp:docPr id="18446744073709551615" name="b"/></w:p>"#,
            "",
        ));
        assert_eq!(numbers.take_annotation(), Some(u64::MAX));
        assert_eq!(numbers.take_annotation(), None);
        assert_eq!(numbers.take_annotation(), None);
        assert_eq!(numbers.take_drawing(), None);
    }

    #[test]
    fn gives_numbers_above_those_of_the_parts_that_it_was_given_only() {
        let (main, parts) = source(
            r#"<w:p><w:bookmarkStart w:id="4" w:name="a"/></w:p>"#,
            r#"<w:p><w:bookmarkStart w:id="40" w:name="b"/></w:p>"#,
            "",
        );
        assert_eq!(NextNumbers::of_main(&main).take_annotation(), Some(5));
        assert_eq!(numbers_of(&(main, parts)).take_annotation(), Some(41));
    }

    #[test]
    fn gives_the_lowest_free_paragraph_id_after_parents_and_reserved_ids() {
        let mut numbers = numbers_of(&source(
            r#"<w:p w14:paraId="00000001"/><w:p w14:paraId="00000003"/>"#,
            "",
            r#"<w15:commentEx w15:paraId="00000002" w15:paraIdParent="00000004" w15:done="0"/>"#,
        ));
        assert_eq!(numbers.take_paragraph_id().as_deref(), Some("00000005"));
        assert!(numbers.reserve_paragraph_id("00000006"));
        assert!(!numbers.reserve_paragraph_id("00000001"));
        assert!(!numbers.reserve_paragraph_id("not hexadecimal"));
        assert_eq!(numbers.take_paragraph_id().as_deref(), Some("00000007"));
    }
}
