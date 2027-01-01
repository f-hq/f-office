//! Markup of the source as text, read with the document's own XML reader (**Markup text**): what a
//! copy that shares its edits with other copies asks of the markup of an element that it holds
//! apart from its part, whose root element may declare its prefixes. Each change keeps every
//! other byte as it was.

use std::fmt::Write as _;
use std::ops::Range;

use f_office_xml::{Document, Fragment, Limits, NodeId};

/// An attribute of a start tag as the markup writes it: its qualified name, its value with its
/// references, and where it stands with the white space before it.
pub(super) struct WrittenAttribute<'m> {
    pub(super) name: &'m str,
    pub(super) value: &'m str,
    place: Range<usize>,
}

/// The markup of elements that stand next to each other, read by their local names
/// (**Markup text**).
#[derive(Clone, Debug)]
pub struct MarkupText<'m> {
    source: &'m str,
    fragment: Fragment,
}

impl<'m> MarkupText<'m> {
    /// The markup `source`; none for text that is no well-formed XML. A prefix needs no
    /// declaration.
    #[must_use]
    pub fn of(source: &'m str) -> Option<Self> {
        let limits = Limits::default();
        let fragment =
            Document::parse_fragment_with_aliases_at(source.as_bytes(), &[], &[], 0, &limits);
        Some(Self {
            source,
            fragment: fragment.ok()?,
        })
    }

    const fn document(&self) -> &Document {
        self.fragment.document()
    }

    /// The bytes `range` of the markup.
    pub(super) fn text(&self, range: Range<usize>) -> &'m str {
        self.source.get(range).unwrap_or("")
    }

    /// The first element at the top of the markup.
    fn root(&self) -> Option<NodeId> {
        let mut nodes = self.fragment.nodes().iter().copied();
        nodes.find(|node| self.document().element(*node).is_some())
    }

    /// Every element of the markup, in its order.
    fn elements(&self) -> Vec<NodeId> {
        let mut found = Vec::new();
        let mut stack: Vec<NodeId> = self.fragment.nodes().iter().rev().copied().collect();
        while let Some(node) = stack.pop() {
            if self.document().element(node).is_some() {
                found.push(node);
                stack.extend(self.document().children(node).iter().rev());
            }
        }
        found
    }

    /// The first element of the local name `local`, in the order of the markup.
    pub(super) fn first(&self, local: &str) -> Option<NodeId> {
        let mut elements = self.elements().into_iter();
        elements.find(|node| self.local(*node) == local)
    }

    /// The elements that the element `node` holds, without those within them.
    pub(super) fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.document().child_elements(node).collect()
    }

    /// The local name of the element `node`.
    pub(super) fn local(&self, node: NodeId) -> &str {
        let element = self.document().element(node);
        element.map_or("", |element| element.name.local)
    }

    /// The qualified name of the element `node`, as its start tag writes it.
    pub(super) fn qualified(&self, node: NodeId) -> &'m str {
        let tag = self.text(self.tag(node)).strip_prefix('<').unwrap_or("");
        let length = self.document().element(node).map_or(0, |element| {
            let prefix = element.name.prefix.map_or(0, |prefix| prefix.len() + 1);
            prefix + element.name.local.len()
        });
        tag.get(..length).unwrap_or("")
    }

    /// Where the element `node` stands.
    pub(super) fn whole(&self, node: NodeId) -> Range<usize> {
        self.document().span(node).unwrap_or_default()
    }

    /// Where the start tag of the element `node` stands.
    pub(super) fn tag(&self, node: NodeId) -> Range<usize> {
        self.document().start_tag_span(node).unwrap_or_default()
    }

    /// Whether the element `node` is an empty-element tag.
    pub(super) fn is_empty(&self, node: NodeId) -> bool {
        self.tag(node) == self.whole(node)
    }

    /// Where the content of the element `node` stands: between its tags, or after its one tag.
    pub(super) fn content(&self, node: NodeId) -> Range<usize> {
        let (whole, tag) = (self.whole(node), self.tag(node));
        if whole == tag {
            return tag.end..tag.end;
        }
        let end = self.text(tag.end..whole.end).rfind("</");
        tag.end..end.map_or(tag.end, |end| tag.end + end)
    }

    /// The attributes of the element `node`, its declarations of namespaces among them.
    pub(super) fn attributes(&self, node: NodeId) -> Vec<WrittenAttribute<'m>> {
        let count = self.document().element(node);
        let count = count.map_or(0, |element| element.attributes.len());
        (0..count)
            .filter_map(|index| {
                let span = self.document().attribute_span(node, index).ok()?;
                let name = self.text(span.whole.start..span.value.start);
                Some(WrittenAttribute {
                    name: name.split('=').next().unwrap_or("").trim(),
                    value: self.text(span.value),
                    place: span.whole,
                })
            })
            .collect()
    }

    /// The markup with each of the stretches `cuts` replaced by the text beside it.
    pub(super) fn with_cuts(&self, mut cuts: Vec<(Range<usize>, String)>) -> String {
        cuts.sort_by_key(|(range, _)| range.start);
        let mut out = String::with_capacity(self.source.len());
        let mut at = 0;
        for (range, new) in &cuts {
            out.push_str(self.text(at..range.start));
            out.push_str(new);
            at = range.end;
        }
        out.push_str(self.text(at..self.source.len()));
        out
    }

    /// The local name of the first element, such as `drawing`; empty for markup without one.
    #[must_use]
    pub fn name(&self) -> &str {
        self.root().map_or("", |root| self.local(root))
    }

    /// The qualified name of the first element, such as `w:drawing`; empty for markup without
    /// one.
    #[must_use]
    pub fn qualified_name(&self) -> &'m str {
        self.root().map_or("", |root| self.qualified(root))
    }

    /// The markup without the children of its first element that `takes` takes by the local name
    /// and by the ID of the relationship (`r:id`) of each, and those children.
    #[must_use]
    pub fn split_children(&self, takes: impl Fn(&str, Option<&str>) -> bool) -> (String, String) {
        let (mut cuts, mut taken) = (Vec::new(), String::new());
        for child in self
            .root()
            .map_or_else(Vec::new, |root| self.children(root))
        {
            let attributes = self.attributes(child);
            let id = attributes.iter().find(|own| own.name.ends_with(":id"));
            if takes(self.local(child), id.map(|own| own.value)) {
                let whole = self.whole(child);
                taken.push_str(self.text(whole.clone()));
                cuts.push((whole, String::new()));
            }
        }
        (self.with_cuts(cuts), taken)
    }

    /// The markup with the markup `new` before the content of its first element.
    #[must_use]
    pub fn with_first_children(&self, new: &str) -> String {
        let Some(root) = self.root().filter(|_| !new.is_empty()) else {
            return self.source.to_owned();
        };
        let tag = self.tag(root);
        let cut = if self.is_empty(root) {
            let name = self.qualified(root);
            (tag.end - "/>".len()..tag.end, format!(">{new}</{name}>"))
        } else {
            (tag.end..tag.end, new.to_owned())
        };
        self.with_cuts(vec![cut])
    }

    /// Where the declarations of namespaces stand, each with the white space before it.
    pub(super) fn declarations(&self) -> Vec<Range<usize>> {
        let own = self.elements().into_iter();
        own.flat_map(|node| self.attributes(node))
            .filter(|own| declares(own.name))
            .map(|own| own.place)
            .collect()
    }

    /// The markup, which stands where the prefixes `scope` have their namespaces, with a
    /// declaration at its first element of each that it uses and that the element does not
    /// declare, so that it reads anywhere else.
    #[must_use]
    pub fn declared(&self, scope: &[(String, String)]) -> String {
        let Some(root) = self.root() else {
            return self.source.to_owned();
        };
        let own = self.attributes(root);
        let mut declarations = String::new();
        for (prefix, uri) in scope {
            let is_own = |own: &WrittenAttribute<'_>| {
                own.name.strip_prefix("xmlns:") == Some(prefix.as_str())
            };
            if !own.iter().any(is_own) && self.uses(prefix) {
                let _ = write!(declarations, " xmlns:{prefix}=\"{uri}\"");
            }
        }
        let at = self.tag(root).start + '<'.len_utf8() + self.qualified(root).len();
        self.with_cuts(vec![(at..at, declarations)])
    }

    /// Whether an element or an attribute of the markup has the prefix `prefix`.
    fn uses(&self, prefix: &str) -> bool {
        self.elements().into_iter().any(|node| {
            self.document().element(node).is_some_and(|element| {
                let mut names = element.attributes.iter().map(|own| own.name);
                element.name.prefix == Some(prefix) || names.any(|name| name.prefix == Some(prefix))
            })
        })
    }

    /// The attributes that name a picture: `r:embed`, and `r:id` of the picture of a VML shape.
    fn pictures(&self) -> impl Iterator<Item = WrittenAttribute<'m>> {
        self.elements().into_iter().flat_map(|node| {
            let end = if self.local(node) == "imagedata" {
                ":id"
            } else {
                ":embed"
            };
            let own = self.attributes(node).into_iter();
            own.filter(move |own| own.name.ends_with(end))
        })
    }

    /// The IDs by which the markup names pictures, in its order.
    #[must_use]
    pub fn picture_ids(&self) -> Vec<&'m str> {
        self.pictures().map(|own| own.value).collect()
    }

    /// The markup with each of [`Self::picture_ids`] replaced by what `new` gives for it, if it
    /// gives something.
    #[must_use]
    pub fn with_picture_ids(&self, new: impl Fn(&str) -> Option<String>) -> String {
        let cut = |own: WrittenAttribute<'_>| {
            let end = own.place.end - 1;
            Some((end - own.value.len()..end, new(own.value)?))
        };
        self.with_cuts(self.pictures().filter_map(cut).collect())
    }
}

/// Whether the attribute of the qualified name `name` declares a namespace.
pub(super) fn declares(name: &str) -> bool {
    name == "xmlns" || name.starts_with("xmlns:")
}

#[cfg(test)]
mod tests {
    use super::MarkupText;

    /// The markup `source`.
    fn read(source: &str) -> MarkupText<'_> {
        MarkupText::of(source).unwrap()
    }

    #[test]
    fn a_first_element_has_its_names_with_and_without_its_prefix() {
        let markup = read(r#"<!-- a > b --><w:br w:type="page"/>"#);
        assert_eq!((markup.name(), markup.qualified_name()), ("br", "w:br"));
        assert_eq!(read("<tab/>").qualified_name(), "tab");
        assert_eq!(read("text").name(), "");
        assert!(MarkupText::of("<w:p>").is_none());
    }

    #[test]
    fn children_go_and_come_back_whole() {
        let source = r#"<w:s a="x > y"><w:h r:id="1"></w:h><w:h r:id='2'/><w:z/></w:s>"#;
        let (left, taken) = read(source).split_children(|name, id| name == "h" && id != Some("2"));
        assert_eq!(left, r#"<w:s a="x > y"><w:h r:id='2'/><w:z/></w:s>"#);
        assert_eq!(taken, r#"<w:h r:id="1"></w:h>"#);
        assert_eq!(read(&left).with_first_children(&taken), source);
        assert_eq!(
            read("<w:s a='1' />").with_first_children("<b/>"),
            "<w:s a='1' ><b/></w:s>"
        );
        assert_eq!(read("<w:s/>").with_first_children(""), "<w:s/>");
    }

    #[test]
    fn a_declaration_is_an_attribute_and_no_text_of_a_value() {
        let source =
            r#"<w:d xmlns:w="u:w" n="About xmlns" m="1"><a:b  xmlns:a='u:a' k="2"/></w:d>"#;
        let bare = r#"<w:d n="About xmlns" m="1"><a:b k="2"/></w:d>"#;
        let declarations = read(source).declarations().into_iter();
        let cuts = declarations.map(|own| (own, String::new())).collect();
        assert_eq!(read(source).with_cuts(cuts), bare);
        let scope = [("w", "u:w"), ("a", "u:a"), ("x", "u:x")]
            .map(|(prefix, uri)| (prefix.to_owned(), uri.to_owned()));
        let whole = read(bare).declared(&scope);
        assert!(
            whole.starts_with(r#"<w:d xmlns:w="u:w" xmlns:a="u:a" n="#),
            "{whole}"
        );
        assert_eq!(read(&whole).declared(&scope), whole);
    }

    #[test]
    fn the_ids_of_pictures_give_way_in_either_quotes() {
        let markup =
            r#"<a:blip r:embed="rId5" r:link="rId6"/><v:imagedata r:id='rId7'/> :embed=rId5"#;
        let new = |id: &str| (id != "rId6").then(|| format!("{id}!"));
        assert_eq!(
            read(markup).with_picture_ids(new),
            r#"<a:blip r:embed="rId5!" r:link="rId6"/><v:imagedata r:id='rId7!'/> :embed=rId5"#
        );
    }
}
