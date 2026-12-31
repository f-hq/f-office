//! Collapsed headings: a heading of the body whose section, the blocks after it up to the next
//! heading of its level or of a higher one, takes no room on the pages. The engine keeps the
//! headings that the caller collapsed, which no version of the source holds, and gives the
//! blocks of their sections to the layout hidden: each keeps its place, its text and its list
//! number, and shows nothing.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use f_office_fonts::FontDb;
use f_office_xml::{NodeKey, XmlPart};

use super::super::{EditFailure, EditableLayoutEngine, IncrementalEditUpdate, tail};
use crate::ArtPictures;
use crate::body::{Block, Paragraph, paragraphs_mut};

/// A heading of the body (**Heading section**): a paragraph of the body itself with an outline
/// level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HeadingSection {
    /// The paragraph.
    pub paragraph: NodeKey,
    /// Its outline level, from 0 for the top level to 8.
    pub level: u8,
    /// Whether blocks follow it before the next heading of its level or of a higher one.
    pub has_content: bool,
    /// Whether those blocks take no room on the pages.
    pub collapsed: bool,
}

/// The headings that the caller collapsed, and the blocks of their sections.
#[derive(Clone, Debug, Default)]
pub(super) struct Collapsed {
    headings: BTreeSet<NodeKey>,
    /// The elements of the paragraphs and tables that the headings hide.
    hidden: HashSet<NodeKey>,
}

impl Collapsed {
    /// Hides those of `blocks`, read from `part`, that lie in the section of a collapsed
    /// heading.
    pub(super) fn hide(&self, part: &XmlPart, blocks: &mut [Block]) {
        if self.hidden.is_empty() {
            return;
        }
        for block in blocks {
            if key_of(part, block).is_some_and(|key| self.hidden.contains(&key)) {
                hide(block);
            }
        }
    }

    /// Whether a collapsed heading hides the block of the element `node`.
    pub(super) fn hides(&self, node: NodeKey) -> bool {
        self.hidden.contains(&node)
    }
}

/// The element of `block` in `part`.
fn key_of(part: &XmlPart, block: &Block) -> Option<NodeKey> {
    match block {
        Block::Paragraph(paragraph) => paragraph.source.key(part),
        Block::Table(table) => table.source.key(part),
    }
}

/// Hides `block`: the marks and the runs of its paragraphs and the rows of its table. A cell
/// loses the tables within it, which show their lines whatever their text is.
fn hide(block: &mut Block) {
    if let Block::Table(table) = block {
        for row in &mut table.rows {
            row.hidden = true;
            for cell in &mut row.cells {
                cell.blocks
                    .retain(|block| matches!(block, Block::Paragraph(_)));
            }
        }
    }
    for paragraph in paragraphs_mut(std::slice::from_mut(block)) {
        Rc::make_mut(&mut paragraph.props).mark.hidden = Some(true);
        for run in &mut paragraph.runs {
            run.props.hidden = Some(true);
        }
    }
}

impl EditableLayoutEngine {
    /// The headings of the body, in order.
    #[must_use]
    pub fn heading_sections(&self) -> Vec<HeadingSection> {
        let part = self.projection.source.main();
        let blocks = &self.parsed.body.blocks;
        let levels: Vec<Option<u8>> = blocks.iter().map(|block| self.level_of(block)).collect();
        let mut found = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            let (Block::Paragraph(paragraph), Some(Some(level))) = (block, levels.get(index))
            else {
                continue;
            };
            let Some(key) = paragraph.source.key(part) else {
                continue;
            };
            let next = levels.get(index + 1);
            let has_content = next.is_some_and(|next| next.is_none_or(|next| next > *level));
            found.push(HeadingSection {
                paragraph: key,
                level: *level,
                has_content,
                collapsed: has_content && self.projection.collapsed.headings.contains(&key),
            });
        }
        found
    }

    /// The collapsed headings whose sections hold the source's node `node`, the outermost
    /// first; none for a node that the pages can show.
    #[must_use]
    pub fn headings_over(&self, node: NodeKey) -> Vec<NodeKey> {
        let projection = &self.projection;
        if projection.collapsed.hidden.is_empty() {
            return Vec::new();
        }
        let part = projection.source.main();
        let mut open: Vec<(u8, NodeKey)> = Vec::new();
        for block in &self.parsed.body.blocks {
            let level = self.level_of(block);
            if let Some(level) = level {
                while open.last().is_some_and(|(above, _)| *above >= level) {
                    open.pop();
                }
            }
            let holds = match block {
                Block::Paragraph(paragraph) => paragraph.source.key(part) == Some(node),
                Block::Table(table) => {
                    let table = table.source.key(part);
                    std::iter::successors(Some(node), |at| part.parent(*at))
                        .any(|at| Some(at) == table)
                }
            };
            if holds {
                return open.into_iter().map(|(_, key)| key).collect();
            }
            if let (Some(level), Some(key)) = (level, key_of(part, block))
                && projection.collapsed.headings.contains(&key)
            {
                open.push((level, key));
            }
        }
        Vec::new()
    }

    /// Collapses the headings `headings` and no other one from now on: the blocks of their
    /// sections take no room on the pages, and the document and its history stay. A paragraph
    /// that is no heading hides nothing while it is none.
    ///
    /// # Errors
    ///
    /// Returns [`EditFailure::Unread`] when the engine cannot read the body again, whose pages
    /// then stay, and [`EditFailure::SourceLeft`] once the blocks left the source.
    pub fn set_collapsed_headings(
        &mut self,
        headings: BTreeSet<NodeKey>,
        fonts: (&FontDb, &ArtPictures),
    ) -> Result<IncrementalEditUpdate, EditFailure> {
        self.in_source()?;
        let before = std::mem::replace(&mut self.projection.collapsed.headings, headings);
        match self.hide_sections(fonts) {
            Ok(update) => Ok(update.unwrap_or_else(|| self.unchanged_update())),
            Err(error) => {
                self.projection.collapsed.headings = before;
                Err(EditFailure::Unread(error))
            }
        }
    }

    /// The update `update` of a step of the source, with the layout of the blocks that the
    /// step brought into the section of a collapsed heading or took out of one.
    pub(super) fn with_hidden_sections(
        &mut self,
        update: IncrementalEditUpdate,
        fonts: (&FontDb, &ArtPictures),
    ) -> IncrementalEditUpdate {
        if self.projection.collapsed.headings.is_empty() {
            return update;
        }
        // The engine read this version a moment ago; a reading that fails leaves its pages.
        match self.hide_sections(fonts) {
            Ok(Some(more)) => tail::merge_updates(Some(update), more),
            Ok(None) | Err(_) => update,
        }
    }

    /// Reads the body again and lays out the blocks that the collapsed headings hide now and
    /// did not before, and those that they no longer hide; `None` when they hide the same ones.
    fn hide_sections(
        &mut self,
        fonts: (&FontDb, &ArtPictures),
    ) -> Result<Option<IncrementalEditUpdate>, crate::Error> {
        let hidden = self.section_blocks();
        if hidden == self.projection.collapsed.hidden {
            return Ok(None);
        }
        let before = std::mem::replace(&mut self.projection.collapsed.hidden, hidden);
        match self.read_whole() {
            Ok(whole) => Ok(Some(self.put_whole(whole, fonts))),
            Err(error) => {
                self.projection.collapsed.hidden = before;
                Err(error)
            }
        }
    }

    /// The elements of the blocks in the sections of the collapsed headings.
    fn section_blocks(&self) -> HashSet<NodeKey> {
        let part = self.projection.source.main();
        let headings = &self.projection.collapsed.headings;
        let mut hidden = HashSet::new();
        // The level of the outermost collapsed heading whose section goes on.
        let mut over: Option<u8> = None;
        for block in &self.parsed.body.blocks {
            let level = self.level_of(block);
            if level.is_some_and(|level| over.is_some_and(|over| level <= over)) {
                over = None;
            }
            let Some(key) = key_of(part, block) else {
                continue;
            };
            if over.is_some() {
                hidden.insert(key);
            } else if headings.contains(&key) {
                over = level;
            }
        }
        hidden
    }

    /// The outline level of `block`; none for a table and for a paragraph of body text.
    fn level_of(&self, block: &Block) -> Option<u8> {
        match block {
            Block::Paragraph(paragraph) => self.level_of_paragraph(paragraph),
            Block::Table(_) => None,
        }
    }

    fn level_of_paragraph(&self, paragraph: &Paragraph) -> Option<u8> {
        crate::text_blocks::outline_level(paragraph, &self.parsed.styles)
    }
}
