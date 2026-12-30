//! What a tracked change of formatting changed (**Format change**): the properties of a run, a
//! mark or a paragraph that differ from those that its record holds, as a review card names
//! them.

use std::collections::BTreeMap;

use f_office_xml::{NodeKey, XmlPart};

use super::super::markup::w_child;
use crate::ns::W;
use crate::on_off::on_unless_off;
use crate::{Alignment, Underline, VerticalAlign};

/// One property that a tracked change of formatting sets or takes away (**Format change**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FormatChange {
    /// Bold, on or off.
    Bold(bool),
    /// Italic, on or off.
    Italic(bool),
    /// An underline of any kind, on or off.
    Underline(bool),
    /// One or two lines through the text, on or off.
    Strikethrough(bool),
    /// Superscript, subscript or the baseline.
    VerticalAlign(VerticalAlign),
    /// The font, by name where the text names one.
    Font(Option<String>),
    /// The size in half points, where the text sets one.
    FontSize(Option<u32>),
    /// The text's color.
    TextColor,
    /// The highlight.
    Highlight,
    /// The paragraph style, by its ID, or none for the default one.
    Style(Option<String>),
    /// The alignment, where the paragraph sets one.
    Alignment(Option<Alignment>),
    /// The spacing of the lines and the space around the paragraph.
    Spacing,
    /// The indents.
    Indents,
    /// The list, on or off.
    List(bool),
    /// The borders.
    Borders,
    /// The tab stops.
    TabStops,
    /// Another property.
    Other,
}

/// The children of the properties `properties` that a record of them holds, each by its name.
fn children(part: &XmlPart, properties: Option<NodeKey>) -> BTreeMap<String, NodeKey> {
    properties
        .into_iter()
        .flat_map(|properties| part.children(properties))
        .filter_map(|child| {
            let name = part.name(child)?;
            let own = name.namespace == Some(W);
            let left_out = own && NOT_RECORDED.contains(&name.local);
            (!left_out).then(|| {
                let key = if own {
                    name.local.to_owned()
                } else {
                    format!("{}:{}", name.namespace.unwrap_or_default(), name.local)
                };
                (key, child)
            })
        })
        .collect()
}

/// The children of properties that are no formatting of what they format.
const NOT_RECORDED: [&str; 8] = [
    "ins",
    "del",
    "moveFrom",
    "moveTo",
    "rPr",
    "sectPr",
    "rPrChange",
    "pPrChange",
];

/// The children of a run's and of a paragraph's properties whose effect `SelectionFormat`
/// shows in full.
pub(super) const SHOWN: [&str; 17] = [
    "b",
    "bCs",
    "i",
    "iCs",
    "u",
    "strike",
    "vertAlign",
    "rFonts",
    "sz",
    "szCs",
    "color",
    "highlight",
    "jc",
    "spacing",
    "ind",
    "tabs",
    "keepNext",
];

/// The names of the children in which the properties `first` and `second` differ.
pub(crate) fn differing(
    part: &XmlPart,
    first: Option<NodeKey>,
    second: Option<NodeKey>,
) -> Vec<String> {
    let (first, second) = (children(part, first), children(part, second));
    let mut names: Vec<String> = first.keys().chain(second.keys()).cloned().collect();
    names.sort();
    names.dedup();
    names.retain(|name| {
        let bytes =
            |nodes: &BTreeMap<String, NodeKey>| nodes.get(name).map(|n| part.node_bytes(*n));
        bytes(&first) != bytes(&second)
    });
    names
}

/// The children of properties that a review card names, in the order in which it names them, those
/// of one kind of change together.
const NAMED: [&[&str]; 16] = [
    &["pStyle"],
    &["b", "bCs"],
    &["i", "iCs"],
    &["u"],
    &["strike", "dstrike"],
    &["vertAlign"],
    &["rFonts"],
    &["sz", "szCs"],
    &["color"],
    &["highlight"],
    &["jc"],
    &["spacing"],
    &["ind"],
    &["numPr"],
    &["pBdr", "bdr"],
    &["tabs"],
];

/// What the tracked change `record` of the properties that hold it changed, in the order of
/// [`NAMED`], each kind once, or [`FormatChange::Other`] where it changed nothing of these.
pub(super) fn format_changes(part: &XmlPart, record: NodeKey) -> Vec<FormatChange> {
    let properties = part.parent(record);
    let saved = ["rPr", "pPr"]
        .iter()
        .find_map(|local| w_child(part, record, local));
    let named = |holder: Option<NodeKey>, name: &str| w_child(part, holder?, name);
    let differing = differing(part, properties, saved);
    let found: Vec<FormatChange> = NAMED
        .iter()
        .filter_map(|kind| {
            let name = kind
                .iter()
                .find(|name| differing.iter().any(|other| other == **name))?;
            let now = named(properties, name);
            // `w:spacing` spaces the letters of a run, and the lines of a paragraph.
            let of_letters = *name == "spacing"
                && now
                    .or_else(|| named(saved, name))
                    .is_some_and(|node| part.attribute(node, Some(W), "val").is_some());
            (!of_letters).then(|| change_of(part, name, now))
        })
        .collect();
    if found.is_empty() {
        vec![FormatChange::Other]
    } else {
        found
    }
}

/// The change of the property `name`, whose element is now `now`.
fn change_of(part: &XmlPart, name: &str, now: Option<NodeKey>) -> FormatChange {
    let value = |local: &str| now.and_then(|now| part.attribute(now, Some(W), local));
    let on = now.is_some() && on_unless_off(value("val"));
    match name {
        "pStyle" => FormatChange::Style(value("val").map(str::to_owned)),
        "b" | "bCs" => FormatChange::Bold(on),
        "i" | "iCs" => FormatChange::Italic(on),
        "u" => {
            FormatChange::Underline(value("val").is_some_and(|line| line != Underline::None.name()))
        }
        "strike" | "dstrike" => FormatChange::Strikethrough(on),
        "vertAlign" => {
            let place = [VerticalAlign::Superscript, VerticalAlign::Subscript]
                .into_iter()
                .find(|place| value("val") == Some(place.name()));
            FormatChange::VerticalAlign(place.unwrap_or(VerticalAlign::Baseline))
        }
        "rFonts" => {
            let font = ["ascii", "hAnsi", "eastAsia", "cs"]
                .iter()
                .find_map(|slot| value(slot));
            FormatChange::Font(font.map(str::to_owned))
        }
        "sz" | "szCs" => FormatChange::FontSize(value("val").and_then(|size| size.parse().ok())),
        "color" => FormatChange::TextColor,
        "highlight" => FormatChange::Highlight,
        "jc" => FormatChange::Alignment(value("val").and_then(alignment_of)),
        "spacing" => FormatChange::Spacing,
        "ind" => FormatChange::Indents,
        "numPr" => {
            let list = now
                .and_then(|now| w_child(part, now, "numId"))
                .and_then(|id| part.attribute(id, Some(W), "val"));
            FormatChange::List(list.is_some_and(|id| id != "0"))
        }
        "pBdr" | "bdr" => FormatChange::Borders,
        "tabs" => FormatChange::TabStops,
        _ => FormatChange::Other,
    }
}

/// The alignment of the value `value` of `w:jc`.
fn alignment_of(value: &str) -> Option<Alignment> {
    match value {
        "left" | "start" => Some(Alignment::Start),
        "center" => Some(Alignment::Center),
        "right" | "end" => Some(Alignment::End),
        "both" => Some(Alignment::Both),
        "thaiDistribute" => Some(Alignment::ThaiDistribute),
        _ => None,
    }
}
