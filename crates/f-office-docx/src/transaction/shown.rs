//! The places of the text in one markup mode and in another: the text that shows every tracked
//! change (**Shown text**) holds the deleted text and the paragraphs of deleted marks that a
//! mode without markup leaves out. The map between the texts of two modes goes through the shown
//! text: the text that a mode hides gives way to nothing, and the paragraphs that it joins are
//! read as one.

use f_office_xml::{NodeKey, XmlPart};

use std::collections::BTreeSet;
use std::ops::Range;

use super::lower::segments;
use super::markup::is_paragraph;
use super::{BlockChange, ChangeSet, EditPosition, PositionMap, SourceDocument, SourceParts};
use crate::ns::W;
use crate::revisions::MarkupMode;
use crate::text_source::{Changes, TextSourceMap};

/// The elements whose content or mark a markup mode shows or hides.
const HIDING: [&str; 4] = ["ins", "del", "moveFrom", "moveTo"];

/// The markup mode in which a text that `mode` shows holds every tracked change: `mode` itself
/// when it shows them all.
pub(super) fn showing_all(mode: MarkupMode) -> MarkupMode {
    if Changes::of(mode) == Changes::Shown {
        mode
    } else {
        MarkupMode::InlineMarkup
    }
}

/// The map from the places of the text of `part` in the markup mode `from` to those in `to`.
pub(super) fn markup_map(part: &XmlPart, from: MarkupMode, to: MarkupMode) -> PositionMap {
    if Changes::of(from) == Changes::of(to) {
        return PositionMap::default();
    }
    let mut map = from_shown(part, from).inverse();
    map.then(&from_shown(part, to));
    map
}

/// The parts of a version that hold its stories: the main part and those of the other stories.
fn story_parts<'v>(main: &'v XmlPart, parts: &'v SourceParts) -> impl Iterator<Item = &'v XmlPart> {
    std::iter::once(main).chain(
        parts
            .text_parts()
            .into_iter()
            .filter_map(|name| parts.xml(&name)),
    )
}

/// The map from the places of the text of every story of the version of `main` and `parts` in
/// the markup mode `from` to those in `to`, as [`markup_map`] gives that of one part.
pub(super) fn stories_map(
    (main, parts): (&XmlPart, &SourceParts),
    from: MarkupMode,
    to: MarkupMode,
) -> PositionMap {
    let mut map = PositionMap::default();
    if Changes::of(from) != Changes::of(to) {
        for part in story_parts(main, parts) {
            map.then(&markup_map(part, from, to));
        }
    }
    map
}

/// The map from the places of the shown text of `part` to those of its text in `mode`.
fn from_shown(part: &XmlPart, mode: MarkupMode) -> PositionMap {
    let mut map = PositionMap::default();
    if Changes::of(mode) == Changes::Shown {
        return map;
    }
    let Ok(root) = part.root_element() else {
        return map;
    };
    let shown = showing_all(mode);
    let paragraphs = changed_paragraphs(part, root);
    for paragraph in &paragraphs {
        let all = TextSourceMap::of(part, *paragraph, shown);
        let left = TextSourceMap::of(part, *paragraph, mode);
        for span in hidden(&all, &left).into_iter().rev() {
            map.replaced(*paragraph, span, 0);
        }
    }
    let mut read = BTreeSet::new();
    for paragraph in paragraphs {
        let Some(last) = reader_of(part, paragraph, mode).filter(|last| read.insert(*last)) else {
            continue;
        };
        let group: Vec<(NodeKey, usize)> = segments(part, last, mode)
            .into_iter()
            .map(|segment| {
                let text = TextSourceMap::of(part, segment, mode);
                (segment, text.text().len())
            })
            .collect();
        if group.len() > 1 {
            let total = group.iter().map(|(_, length)| length).sum();
            map.regrouped(group, vec![(last, total)], (total, 0));
        }
    }
    map
}

/// The paragraph of the text in `mode` that reads the content of `paragraph`: itself, or the
/// one that the deleted marks from it on join it to.
pub(super) fn reader_of(part: &XmlPart, paragraph: NodeKey, mode: MarkupMode) -> Option<NodeKey> {
    let mut at = paragraph;
    while super::lower::joins_next_in(part, at, mode) {
        at = super::markup::next_block(part, at)?;
    }
    Some(at)
}

/// How a source that hides tracked changes shows its text before a transaction whose places are
/// those of the shown text.
pub(super) struct Display {
    before: (XmlPart, SourceParts),
    mode: MarkupMode,
}

impl Display {
    /// How the version of `main` and `parts` shows its text in `mode`; none when that is the
    /// shown text.
    pub(super) fn of((main, parts): (&XmlPart, &SourceParts), mode: MarkupMode) -> Option<Self> {
        (showing_all(mode) != mode).then(|| Self {
            before: (main.clone(), parts.clone()),
            mode,
        })
    }

    /// The map from the places of the displayed text before the transaction to those after it,
    /// where `positions` maps the shown text of the one to that of the version `after`. Each paragraph that
    /// displays the content of one that changed counts among `changes` too.
    pub(super) fn show(
        &self,
        after: (&XmlPart, &SourceParts),
        changes: &mut ChangeSet,
        positions: &PositionMap,
    ) -> PositionMap {
        let named: BTreeSet<NodeKey> = changes
            .text
            .iter()
            .map(|change| change.paragraph)
            .chain(changes.blocks.iter().map(|change| change.node()))
            .collect();
        let before = (&self.before.0, &self.before.1);
        let holding =
            |(main, parts): (&'_ XmlPart, &'_ SourceParts), node: NodeKey| match node.part() {
                0 => Some(main.clone()),
                number => parts.xml_numbered(number).cloned(),
            };
        for node in named {
            let now = holding(after, node);
            for part in [holding(before, node), now.clone()].into_iter().flatten() {
                if is_paragraph(&part, node)
                    && let Some(reader) = reader_of(&part, node, self.mode)
                    && now.as_ref().is_some_and(|now| now.parent(reader).is_some())
                {
                    changes.record(BlockChange::Changed { node: reader });
                }
            }
        }
        let shown = showing_all(self.mode);
        let mut map = stories_map(before, self.mode, shown);
        map.then(positions);
        map.then(&stories_map(after, shown, self.mode));
        map
    }
}

/// The paragraphs within `root` that hold a tracked change that a mode may hide, in order.
fn changed_paragraphs(part: &XmlPart, root: NodeKey) -> Vec<NodeKey> {
    let mut found: Vec<NodeKey> = Vec::new();
    let mut stack = vec![(root, None)];
    while let Some((node, mut paragraph)) = stack.pop() {
        if is_paragraph(part, node) {
            paragraph = Some(node);
        } else if let Some(paragraph) = paragraph
            && found.last() != Some(&paragraph)
            && HIDING.iter().any(|local| part.is(node, W, local))
        {
            found.push(paragraph);
        }
        let children = stack.len();
        stack.extend(part.children(node).map(|child| (child, paragraph)));
        if let Some(added) = stack.get_mut(children..) {
            added.reverse();
        }
    }
    found
}

/// The bytes of the text of `all`, of a paragraph with every change shown, that its text `left`
/// in another mode leaves out, in order.
fn hidden(all: &TextSourceMap, left: &TextSourceMap) -> Vec<Range<usize>> {
    let kept: BTreeSet<NodeKey> = nodes(left).map(|(node, _)| node).collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut spans: Vec<Range<usize>> = nodes(all)
        .filter(|(node, span)| !kept.contains(node) && !span.is_empty())
        .map(|(_, span)| span)
        .collect();
    spans.sort_by_key(|span| (span.start, span.end));
    for span in spans {
        match found.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => found.push(span),
        }
    }
    found
}

/// The nodes that give the text of `map`, each with the bytes that it gives.
fn nodes(map: &TextSourceMap) -> impl Iterator<Item = (NodeKey, Range<usize>)> + '_ {
    let walk = map.walk();
    let pieces = walk
        .pieces
        .iter()
        .map(|piece| (piece.node, piece.start..piece.end()));
    let stops = walk
        .stops
        .iter()
        .map(|stop| (stop.node, stop.at..stop.at + stop.width));
    pieces.chain(stops)
}

impl SourceDocument {
    /// The source whose text is the shown text of the current version, to read, without its
    /// history; none when the source shows that text itself.
    #[must_use]
    pub fn shown(&self) -> Option<Self> {
        let mode = showing_all(self.markup_mode);
        (mode != self.markup_mode).then(|| {
            let source = Self::new(self.main.clone(), mode, self.definitions.clone());
            Self {
                author: self.author.clone(),
                date: self.date.clone(),
                ..source.with_parts(self.parts.clone())
            }
        })
    }

    /// The place in the shown text of the place `position` of the current version's text.
    #[must_use]
    pub fn place_in_shown(&self, position: EditPosition) -> EditPosition {
        let part = self.part_of(position.paragraph);
        markup_map(part, self.markup_mode, showing_all(self.markup_mode)).map(position)
    }

    /// The place in the current version's text of the place `position` of its shown text.
    #[must_use]
    pub fn place_of_shown(&self, position: EditPosition) -> EditPosition {
        let part = self.part_of(position.paragraph);
        markup_map(part, showing_all(self.markup_mode), self.markup_mode).map(position)
    }

    /// The map from the shown text of the current version to its text in the source's markup
    /// mode.
    pub(super) fn shown_places(&self) -> PositionMap {
        let version = (&self.main, &self.parts);
        stories_map(version, showing_all(self.markup_mode), self.markup_mode)
    }
}
