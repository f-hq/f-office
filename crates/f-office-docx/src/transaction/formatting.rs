//! The elements of a change of formatting read apart from a document, for a reader that trusts
//! no copy of it, such as the room of a shared document: what a formatting record holds, and
//! whether elements are formatting that the schemas allow.

use std::collections::BTreeSet;
use std::sync::Arc;

use f_office_xml::{Document, Limits, NodeKey, XmlPart};

use super::elements::{PropertyElement, property_elements, revisions_within};
use super::lower::order::{PARAGRAPH, RUN, rank_of};
use super::query::review::ChangeScope;
use crate::ns::{MC, R, W, W14, W15};

/// The children of a paragraph's properties that are none of its formatting: the properties of
/// its mark and its section.
const NO_FORMATTING: [&str; 2] = ["rPr", "sectPr"];

/// The part whose root element holds the one element `markup` and nothing else, in the namespaces
/// that Word's prefixes name, with that element.
fn part_of(markup: &str) -> Option<(XmlPart, NodeKey)> {
    let xml = format!(
        r#"<w:p xmlns:w="{W}" xmlns:r="{R}" xmlns:mc="{MC}" xmlns:w14="{W14}" xmlns:w15="{W15}">{markup}</w:p>"#
    );
    let part = XmlPart::parse(Arc::from(xml.as_bytes()), &Limits::default(), &[]).ok()?;
    let element = only_child(&part, part.root_element().ok()?)?;
    // Markup that ends the root element itself would read as less than it is.
    (*part.node_bytes(element) == *markup.as_bytes()).then_some((part, element))
}

/// The only node among the children of `node`, when it is an element.
fn only_child(part: &XmlPart, node: NodeKey) -> Option<NodeKey> {
    let mut children = part.children(node);
    let child = children
        .next()
        .filter(|child| part.name(*child).is_some())?;
    children.next().is_none().then_some(child)
}

/// Whether `markup` declares names of its own, or holds a comment, a processing instruction or
/// another part that is no element.
fn is_more_than_elements(markup: &str) -> bool {
    ["xmlns", "<!", "<?"]
        .iter()
        .any(|text| markup.contains(text))
}

/// The elements that the formatting record `record` of `scope` holds, the properties before the
/// change, in their order: a `w:rPrChange` for [`ChangeScope::Characters`] and a `w:pPrChange`
/// for [`ChangeScope::Paragraphs`]. `record` is the markup of a [`PropertyElement`], without an
/// author, a date and a number. `None` for markup of another form: a record of another scope,
/// one that holds more than elements, an element twice, elements out of the order of the
/// schemas, or a tracked change, a section or the properties of a mark.
#[must_use]
pub fn recorded_formatting(scope: ChangeScope, record: &str) -> Option<Vec<PropertyElement>> {
    let (local, holder, order) = match scope {
        ChangeScope::Characters => ("rPrChange", "rPr", RUN),
        ChangeScope::Paragraphs => ("pPrChange", "pPr", PARAGRAPH),
        ChangeScope::Text | ChangeScope::Drawing(_) => return None,
    };
    if is_more_than_elements(record) {
        return None;
    }
    let (part, change) = part_of(record)?;
    let properties = only_child(&part, change)?;
    let is_record = part.is(change, W, local)
        && part.is(properties, W, holder)
        && [change, properties]
            .iter()
            .all(|node| part.attributes(*node).is_empty());
    let held: Vec<NodeKey> = part.children(properties).collect();
    let are_formatting = held.iter().all(|child| {
        part.name(*child).is_some()
            && revisions_within(&part, *child).is_empty()
            && !NO_FORMATTING.iter().any(|local| part.is(*child, W, local))
    });
    let is_ordered = held.is_sorted_by_key(|child| rank_of(&part, *child, order));
    if !(is_record && are_formatting && is_ordered) {
        return None;
    }
    let elements = property_elements(&part, Some(properties));
    let names: BTreeSet<&str> = elements
        .iter()
        .map(|element| element.name.as_str())
        .collect();
    (names.len() == held.len()).then_some(elements)
}

/// Whether `elements`, each the markup of a [`PropertyElement`] under its name, are formatting of
/// `scope` that the schemas allow: of a run and a paragraph's mark
/// ([`ChangeScope::Characters`]) or of a paragraph ([`ChangeScope::Paragraphs`]). A tracked
/// change, a section and an element of another namespace are none.
#[must_use]
pub fn is_formatting(scope: ChangeScope, elements: &[(&str, &str)]) -> bool {
    let (holder, order) = match scope {
        ChangeScope::Characters => ("r", RUN),
        ChangeScope::Paragraphs => ("p", PARAGRAPH),
        ChangeScope::Text | ChangeScope::Drawing(_) => return false,
    };
    if elements.iter().any(|(_, xml)| is_more_than_elements(xml)) {
        return false;
    }
    let rank = |name: &str| {
        let local = name.strip_prefix("w:")?;
        order.iter().position(|known| *known == local)
    };
    let mut sorted = Vec::with_capacity(elements.len());
    for (name, xml) in elements {
        let Some(rank) = rank(name).filter(|_| is_plain_element(name, xml)) else {
            return false;
        };
        sorted.push((rank, *xml));
    }
    sorted.sort_by_key(|(rank, _)| *rank);
    let markup: String = sorted.into_iter().map(|(_, xml)| xml).collect();
    let properties = format!("<w:{holder}><w:{holder}Pr>{markup}</w:{holder}Pr></w:{holder}>");
    let paragraph = if holder == "r" {
        format!("<w:p>{properties}</w:p>")
    } else {
        properties
    };
    let xml = format!(r#"<w:document xmlns:w="{W}"><w:body>{paragraph}</w:body></w:document>"#);
    Document::parse(xml.as_bytes(), &Limits::default())
        .is_ok_and(|document| f_office_schema::check(&document).is_empty())
}

/// Whether `xml` is the one element `name`, which is and holds no tracked change, no section
/// and no properties of a mark.
fn is_plain_element(name: &str, xml: &str) -> bool {
    let read = || {
        let (part, element) = part_of(xml)?;
        let is_formatting = revisions_within(&part, element).is_empty()
            && !NO_FORMATTING.iter().any(|local| part.is(element, W, local));
        let [read] = &*property_elements(&part, part.root_element().ok()) else {
            return None;
        };
        Some(is_formatting && read.name == name)
    };
    read().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::{ChangeScope, is_formatting, recorded_formatting};

    #[test]
    fn a_record_gives_the_properties_that_it_holds() {
        let named = |scope, record: &str| {
            recorded_formatting(scope, record).map(|elements| {
                elements
                    .into_iter()
                    .map(|element| (element.name, element.xml))
                    .collect::<Vec<_>>()
            })
        };
        let bold = r#"<w:rPrChange><w:rPr><w:b/><w:sz w:val="24"/></w:rPr></w:rPrChange>"#;
        assert_eq!(
            named(ChangeScope::Characters, bold),
            Some(vec![
                ("w:b".to_owned(), "<w:b/>".to_owned()),
                ("w:sz".to_owned(), r#"<w:sz w:val="24"/>"#.to_owned()),
            ])
        );
        assert_eq!(
            named(
                ChangeScope::Paragraphs,
                "<w:pPrChange><w:pPr/></w:pPrChange>"
            ),
            Some(Vec::new())
        );
    }

    #[test]
    fn a_record_of_another_scope_is_refused() {
        let characters = "<w:rPrChange><w:rPr><w:b/></w:rPr></w:rPrChange>";
        let paragraphs = "<w:pPrChange><w:pPr><w:keepNext/></w:pPr></w:pPrChange>";
        assert!(recorded_formatting(ChangeScope::Characters, characters).is_some());
        assert!(recorded_formatting(ChangeScope::Paragraphs, paragraphs).is_some());
        assert_eq!(
            recorded_formatting(ChangeScope::Paragraphs, characters),
            None
        );
        assert_eq!(
            recorded_formatting(ChangeScope::Characters, paragraphs),
            None
        );
        assert_eq!(recorded_formatting(ChangeScope::Text, characters), None);
    }

    #[test]
    fn a_record_that_holds_more_than_its_elements_once_in_their_order_is_refused() {
        for saved in [
            "<!-- junk --><w:b/>",
            "<?junk?><w:b/>",
            "<![CDATA[junk]]><w:b/>",
            "junk<w:b/>",
            " <w:b/>",
            "<w:b/><w:b/>",
            r#"<w:b/><w:b w:val="0"/>"#,
            "<w:i/><w:b/>",
            r#"<w:b xmlns:x="x"/>"#,
            r#"<w:ins w:author="Ada"/>"#,
            "<w:rPrChange><w:rPr/></w:rPrChange>",
        ] {
            let record = format!("<w:rPrChange><w:rPr>{saved}</w:rPr></w:rPrChange>");
            let read = recorded_formatting(ChangeScope::Characters, &record);
            assert_eq!(read, None, "{saved}");
        }
        for saved in [
            "<w:sectPr/>",
            "<w:rPr/>",
            "<w:jc w:val=\"left\"/><w:keepNext/>",
        ] {
            let record = format!("<w:pPrChange><w:pPr>{saved}</w:pPr></w:pPrChange>");
            let read = recorded_formatting(ChangeScope::Paragraphs, &record);
            assert_eq!(read, None, "{saved}");
        }
    }

    #[test]
    fn markup_that_is_no_record_is_refused() {
        for other in [
            "",
            "<w:b/>",
            "<w:rPrChange/>",
            "<w:rPrChange><w:pPr/></w:rPrChange>",
            r#"<w:rPrChange w:author="Ada"><w:rPr/></w:rPrChange>"#,
            "<w:rPrChange><w:rPr/></w:rPrChange><w:b/>",
            "<w:rPrChange><w:rPr/></w:rPrChange></w:p><w:p>",
        ] {
            for scope in [ChangeScope::Characters, ChangeScope::Paragraphs] {
                assert_eq!(recorded_formatting(scope, other), None, "{other}");
            }
        }
    }

    fn characters(name: &str, xml: &str) -> bool {
        is_formatting(ChangeScope::Characters, &[(name, xml)])
    }

    fn paragraphs(name: &str, xml: &str) -> bool {
        is_formatting(ChangeScope::Paragraphs, &[(name, xml)])
    }

    #[test]
    fn formatting_is_what_the_schemas_allow() {
        assert!(characters("w:b", "<w:b/>"));
        assert!(paragraphs("w:jc", r#"<w:jc w:val="center"/>"#));
        let list = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
        assert!(paragraphs("w:numPr", list));
        // In any order, since a shared document keeps none.
        let both = [("w:sz", r#"<w:sz w:val="24"/>"#), ("w:b", "<w:b/>")];
        assert!(is_formatting(ChangeScope::Characters, &both));
        assert!(!is_formatting(ChangeScope::Text, &both));
    }

    #[test]
    fn markup_that_is_no_formatting_of_characters_is_refused() {
        for (name, xml) in [
            ("w:jc", r#"<w:jc w:val="center"/>"#),
            ("w:b", r#"<w:b w:val="maybe"/>"#),
            ("w:b", "<w:i/>"),
            ("w:b", "<w:b/><w:i/>"),
            ("w:b", "<w:b>text</w:b>"),
            ("w:b", "<w:b/><!-- -->"),
            ("w:b", r#"<w:b xmlns:x="x" x:y="1"/>"#),
            ("w:b", "<w:b/></w:rPr></w:r><w:r><w:rPr>"),
            ("w:b", "<w:b/></w:p><w:p>"),
            ("w:sz", r#"<w:sz w:val="large"/>"#),
            ("w:ins", r#"<w:ins w:id="1" w:author="Ada"/>"#),
            ("w:rPrChange", "<w:rPrChange><w:rPr/></w:rPrChange>"),
            ("x:b", "<x:b/>"),
        ] {
            assert!(!characters(name, xml), "{xml}");
        }
    }

    #[test]
    fn markup_that_is_no_formatting_of_a_paragraph_is_refused() {
        for (name, xml) in [
            ("w:jc", r#"<w:jc w:val="middle"/>"#),
            ("w:sectPr", "<w:sectPr/>"),
            ("w:rPr", "<w:rPr><w:b/></w:rPr>"),
            ("w:b", "<w:b/>"),
        ] {
            assert!(!paragraphs(name, xml), "{xml}");
        }
    }
}
