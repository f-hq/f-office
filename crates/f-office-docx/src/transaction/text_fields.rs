//! The fields whose result is a stretch of the text of one paragraph (**Text field**), such as the
//! number of a caption: a complex field (`w:fldChar`) that holds no other one, and begins, shows
//! its result and ends in the paragraph.

use f_office_xml::{NodeKey, XmlPart};

use super::SourceDocument;
use super::markup::elements_within;
use crate::ns::W;
use crate::source_tree::SourceTree;
use crate::text_source::is_other_story;

/// A field of the text of a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextField {
    /// The element that begins it.
    pub node: NodeKey,
    /// Its instruction, such as ` SEQ Figure \* ARABIC `.
    pub instruction: String,
    /// Whether an edit made it since the document was read.
    pub added: bool,
}

/// A field with its elements.
#[derive(Clone, Debug)]
pub(super) struct HeldField {
    pub(super) field: TextField,
    /// The elements that make its result a field: its marks and its instruction.
    pub(super) marks: Vec<NodeKey>,
    /// The runs that hold its result.
    pub(super) runs: Vec<NodeKey>,
}

/// A field whose end the walk has not met.
struct Open {
    node: NodeKey,
    instruction: String,
    marks: Vec<NodeKey>,
    runs: Vec<NodeKey>,
    separated: bool,
    nested: bool,
}

/// The fields of the text of the paragraph `paragraph` of `part`, in their order.
pub(super) fn fields_of(part: &XmlPart, paragraph: NodeKey) -> Vec<HeldField> {
    let mut found = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut stack: Vec<NodeKey> = part.children(paragraph).collect();
    stack.reverse();
    while let Some(node) = stack.pop() {
        if part.name(node).is_none() || is_other_story(part, node) {
            continue;
        }
        if !part.is(node, W, "r") {
            let from = stack.len();
            stack.extend(part.children(node));
            if let Some(added) = stack.get_mut(from..) {
                added.reverse();
            }
            continue;
        }
        for child in part.element_children(node) {
            step(part, (node, child), &mut open, &mut found);
        }
    }
    found
}

/// The marks of fields within `node` of `part` that edits made and that form no whole field there,
/// since an edit took the others away or another part of the text holds them.
pub(super) fn broken_marks(part: &XmlPart, node: NodeKey) -> Vec<NodeKey> {
    const MARKS: [&str; 3] = ["fldChar", "instrText", "delInstrText"];
    let mut broken = Vec::new();
    let mut open: Vec<Vec<NodeKey>> = Vec::new();
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if MARKS.iter().any(|local| part.is(at, W, local)) {
            let kind = part.attribute(at, Some(W), "fldCharType");
            match (kind, open.last_mut()) {
                (Some("begin"), _) => open.push(vec![at]),
                (_, None) => broken.push(at),
                (Some("end"), Some(_)) => drop(open.pop()),
                (_, Some(own)) => own.push(at),
            }
            continue;
        }
        let from = stack.len();
        stack.extend(
            part.children(at)
                .filter(|child| part.name(*child).is_some()),
        );
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    broken.extend(open.into_iter().flatten());
    broken.retain(|mark| part.original_node(*mark).is_none());
    broken
}

/// Steps the open fields `open` over the element `child` of the run `run`.
fn step(
    part: &XmlPart,
    (run, child): (NodeKey, NodeKey),
    open: &mut Vec<Open>,
    found: &mut Vec<HeldField>,
) {
    if part.is(child, W, "fldChar") {
        match part.attribute(child, Some(W), "fldCharType") {
            Some("begin") => {
                if let Some(outer) = open.last_mut() {
                    outer.nested = true;
                }
                open.push(Open {
                    node: child,
                    instruction: String::new(),
                    marks: vec![child],
                    runs: Vec::new(),
                    separated: false,
                    nested: false,
                });
            }
            Some("separate") => {
                if let Some(own) = open.last_mut() {
                    own.separated = true;
                    own.marks.push(child);
                }
            }
            Some("end") => {
                let ended = open.pop().filter(|own| own.separated && !own.nested);
                found.extend(ended.map(|mut own| {
                    own.marks.push(child);
                    HeldField {
                        field: TextField {
                            node: own.node,
                            instruction: own.instruction,
                            added: part.original_node(own.node).is_none(),
                        },
                        marks: own.marks,
                        runs: own.runs,
                    }
                }));
            }
            _ => {}
        }
        return;
    }
    let Some(own) = open.last_mut() else { return };
    if ["instrText", "delInstrText"]
        .iter()
        .any(|local| part.is(child, W, local))
    {
        let texts = part.children(child).filter_map(|text| part.text(text));
        own.instruction.extend(texts);
        own.marks.push(child);
        return;
    }
    // An edit may leave a text element without text.
    let is_blank = part.is(child, W, "rPr")
        || (["t", "delText"]
            .iter()
            .any(|local| part.is(child, W, local))
            && part
                .children(child)
                .all(|text| part.text(text).is_none_or(|text| text.is_empty())));
    if own.separated && !is_blank && own.runs.last() != Some(&run) {
        own.runs.push(run);
    }
}

impl SourceDocument {
    /// The fields of the texts of every story, each with the paragraph that holds it.
    #[must_use]
    pub fn text_fields(&self) -> Vec<(NodeKey, TextField)> {
        let names = self.parts.text_parts();
        let parts = names.iter().filter_map(|name| self.parts.xml(name));
        let mut found = Vec::new();
        for part in std::iter::once(self.main()).chain(parts) {
            let Ok(root) = part.root_element() else {
                continue;
            };
            let paragraphs = elements_within(part, root).filter(|node| part.is(*node, W, "p"));
            for paragraph in paragraphs {
                let fields = fields_of(part, paragraph).into_iter();
                found.extend(fields.map(|held| (paragraph, held.field)));
            }
        }
        found
    }
}
