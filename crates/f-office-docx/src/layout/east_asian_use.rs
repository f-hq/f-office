//! Whether a document uses the East Asian font that its default run properties name, which
//! decides on some targets whether its justified lines justify as lines of East Asian text.

use crate::body::{Block, Content, Paragraph};
use crate::floating::Floating;
use crate::styles::TableStyle;
use crate::text::EastAsianDefault;

use super::{Layout, decisions};

impl Layout<'_> {
    /// Records in the shaper, for the layout of the body and of its stories, whether the
    /// document uses the East Asian font of its defaults, which declare `default` in their East
    /// Asian font slot, where the target's justification depends on it. `blocks` are the body's.
    pub(super) fn record_east_asian_default_use(
        &mut self,
        default: EastAsianDefault,
        blocks: &[Block],
    ) {
        let quirks = &self.context.quirks;
        let depends = decisions::justifies_east_asian(quirks, default, false)
            != decisions::justifies_east_asian(quirks, default, true);
        let in_use = !depends || self.uses_east_asian_default(blocks);
        self.shaper.set_east_asian_default_in_use(in_use);
    }

    /// Whether the document uses the East Asian font that its default run properties name: the
    /// font table has an entry for it with no character set or one other than the Western `00`,
    /// or a run of the body `blocks`, of a header or a footer, of a footnote, an endnote or the
    /// separators of their part, of a comment, or of a text box in them takes it as its East
    /// Asian font, whatever its text. A paragraph's mark does not count, and neither does the
    /// separator that the layout draws for a document without a notes part.
    fn uses_east_asian_default(&self, blocks: &[Block]) -> bool {
        self.shaper
            .table_names_east_asian_default(self.styles.default_run())
            || std::iter::once(blocks)
                .chain(self.story_blocks())
                .any(|blocks| self.blocks_use_east_asian_default(blocks, None))
    }

    /// The blocks of the headers and footers of the sections, of the footnotes and endnotes and,
    /// where the document has their part, their separators, and of the comments.
    fn story_blocks(&self) -> impl Iterator<Item = &[Block]> {
        let parts = (self.sections.iter())
            .flat_map(|section| [&section.headers, &section.footers])
            .flat_map(|stories| [&stories.default, &stories.first, &stories.even])
            .flatten()
            .map(|story| &*story.blocks);
        let notes = [&*self.context.notes, &*self.context.endnotes]
            .into_iter()
            .flat_map(|notes| {
                let written = !notes.part.as_str().is_empty();
                [
                    notes.separator.as_slice(),
                    notes.continuation.as_slice(),
                    notes.continuation_notice.as_slice(),
                ]
                .into_iter()
                .filter(move |_| written)
                .chain(notes.by_id.values().map(Vec::as_slice))
            });
        let comments =
            (self.context.comments.by_id.values()).map(|comment| comment.blocks.as_slice());
        parts.chain(notes).chain(comments)
    }

    /// Whether a run of `blocks`, in a cell whose table style gives `cell`, takes the East Asian
    /// font of the defaults.
    fn blocks_use_east_asian_default(&self, blocks: &[Block], cell: Option<&TableStyle>) -> bool {
        blocks.iter().any(|block| match block {
            Block::Paragraph(paragraph) => self.paragraph_uses_east_asian_default(paragraph, cell),
            Block::Table(table) => {
                let style = self.styles.table(table.props.style.as_deref());
                (style.cell_styles(table).iter()).any(|(_, _, cell, cell_style)| {
                    self.blocks_use_east_asian_default(&cell.blocks, Some(cell_style))
                })
            }
        })
    }

    /// Whether a run of `paragraph`, in a cell whose table style gives `cell`, or of a text box
    /// in it takes the East Asian font of the defaults.
    fn paragraph_uses_east_asian_default(
        &self,
        paragraph: &Paragraph,
        cell: Option<&TableStyle>,
    ) -> bool {
        let defaults = self.styles.default_run();
        let (_, base) = self
            .styles
            .paragraph(paragraph.props.style.as_deref(), cell);
        paragraph.runs.iter().any(|run| {
            let props = crate::cascade::run(self.styles, &self.context.quirks, run, &base);
            self.shaper.takes_east_asian_default(&props, defaults)
                || (run.content.iter()).any(|content| match content {
                    Content::Drawing(drawing) => {
                        self.drawing_uses_east_asian_default(&drawing.shape)
                    }
                    Content::Floating(floating) => self.drawing_uses_east_asian_default(floating),
                    _ => false,
                })
        })
    }

    /// Whether a run of the text of `drawing` or of the parts of its group, at every depth,
    /// takes the East Asian font of the defaults.
    fn drawing_uses_east_asian_default(&self, drawing: &Floating) -> bool {
        self.blocks_use_east_asian_default(&drawing.blocks, None)
            || (drawing.parts.iter()).any(|(_, _, part)| self.drawing_uses_east_asian_default(part))
    }

    /// Records in the shaper which realized symbol font faces `(font, size, bold, italic, scale)`
    /// appear in a rendered story's paragraph mark or non-empty run with matching `w:hAnsi` and an
    /// East Asian `w:eastAsia` slot. Under `w:balanceSingleByteDoubleByteWidth`, Word switches
    /// `<w:sym>` East Asian auto-space in those exact realized faces from `AverageWidthHalf` to
    /// `QuarterEm`.
    pub(super) fn record_balanced_symbol_fonts(&mut self, blocks: &[Block]) {
        let keys = if self.settings.full_width_spacing == crate::styles::FullWidthSpacing::Twice {
            let mut keys = Vec::new();
            for story in std::iter::once(blocks).chain(self.story_blocks()) {
                self.collect_balanced_symbol_fonts(story, None, &mut keys);
            }
            (!keys.is_empty()).then(|| std::rc::Rc::from(keys))
        } else {
            None
        };
        self.shaper.set_balanced_symbols(keys);
    }

    fn collect_balanced_symbol_fonts(
        &self,
        blocks: &[Block],
        cell: Option<&TableStyle>,
        keys: &mut Vec<crate::text::BalancedSymbolKey>,
    ) {
        for block in blocks {
            match block {
                Block::Paragraph(paragraph) => {
                    self.collect_paragraph_balanced_symbols(paragraph, cell, keys);
                }
                Block::Table(table) => {
                    let style = self.styles.table(table.props.style.as_deref());
                    for (_, _, cell, cell_style) in style.cell_styles(table) {
                        self.collect_balanced_symbol_fonts(&cell.blocks, Some(&cell_style), keys);
                    }
                }
            }
        }
    }

    fn collect_paragraph_balanced_symbols(
        &self,
        paragraph: &Paragraph,
        cell: Option<&TableStyle>,
        keys: &mut Vec<crate::text::BalancedSymbolKey>,
    ) {
        let (_, base) = self
            .styles
            .paragraph(paragraph.props.style.as_deref(), cell);
        let mark_props = super::measure::mark_run_props(self.styles, &base, &paragraph.props);
        if let Some(key) = self.shaper.balanced_symbol_for_mark(&mark_props)
            && !keys.contains(&key)
        {
            keys.push(key);
        }
        for run in &paragraph.runs {
            let props = crate::cascade::run(self.styles, &self.context.quirks, run, &base);
            if !run.content.is_empty()
                && let Some(key) = self.shaper.balanced_symbol_for_run(&props, &run.content)
                && !keys.contains(&key)
            {
                keys.push(key);
            }
            for content in &run.content {
                match content {
                    Content::Drawing(drawing) => {
                        self.collect_drawing_balanced_symbols(&drawing.shape, keys);
                    }
                    Content::Floating(floating) => {
                        self.collect_drawing_balanced_symbols(floating, keys);
                    }
                    _ => {}
                }
            }
        }
    }

    fn collect_drawing_balanced_symbols(
        &self,
        drawing: &Floating,
        keys: &mut Vec<crate::text::BalancedSymbolKey>,
    ) {
        self.collect_balanced_symbol_fonts(&drawing.blocks, None, keys);
        for (_, _, part) in &drawing.parts {
            self.collect_drawing_balanced_symbols(part, keys);
        }
    }
}
