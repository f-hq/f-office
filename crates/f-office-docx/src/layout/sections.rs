//! Sections: page size, margins, headers, footers and page numbers that change within a
//! body.

use f_office_units::Length;

use crate::body::{Block, LineNumberRestart, ParagraphId, Section, SectionStart};
use crate::props::PageHand;

use super::cursor::SectionEntry;
use super::{BodyTop, Layout, PageInfo, SectionLayout};

/// Outcome of stepping one section through [`Layout::flow_section`].
pub(super) enum SectionFlow {
    /// The section had no entry in `self.sections`.
    Missing,
    /// The section's columns balanced and finished in one shot.
    Balanced { end: usize, block_count: usize },
    /// An unbalanced section paused mid-body when `step_blocks` returned `false`.
    Paused,
    /// An unbalanced section finished its body and tail.
    Finished { end: usize, trailing_empty: bool },
}

/// The place of one section among the sections of a layout, from 0. Only [`Layout::adopt`]
/// makes one, after it found its section there, besides [`SectionIndex::FIRST`], and the
/// sections of a layout do not change, so that every index names one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SectionIndex(usize);

impl SectionIndex {
    /// The first section, which every layout has.
    pub(super) const FIRST: Self = Self(0);

    /// Reconstructs a section index from a recorded checkpoint index.
    pub(super) const fn from_raw(index: usize) -> Self {
        Self(index)
    }

    /// Raw section index from 0.
    pub(super) const fn raw(self) -> usize {
        self.0
    }
}

/// The frame of a continuous section that started on the page being filled, which the pages
/// after it take: the section, its page settings on the next page, where the body starts and
/// ends on its pages of each header and footer kind, measured when the section started, and the
/// number of the next page. The layout reads it for every page after the page being filled,
/// and the next page takes it over when it adopts the section ([`Layout::adopt_pending`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PendingFrame {
    index: SectionIndex,
    /// The section's page settings on the next page, with the side margins of its side.
    pub(super) section: Section,
    /// Where the body starts, by the slot of the kind (`[First, Even, Default]`).
    tops: [BodyTop; 3],
    /// Where the body ends, by the slot of the kind.
    bottoms: [Length; 3],
    /// The number of the page after the page being filled.
    numbers: PendingNumbers,
}

/// The number of the page after the one on which a continuous section starts, and what tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingNumbers {
    /// The number where the section puts something on the page on which it starts, which is
    /// then its first page.
    shared: i64,
    /// The number where nothing of the section fits there, so that the next page is its first.
    moved: i64,
    /// What is on the page where the section starts ([`Layout::section_cursor`]).
    from: (Length, usize),
}

impl PendingFrame {
    /// The index of the section among the sections of the flow.
    pub(super) const fn index(&self) -> usize {
        self.index.0
    }

    /// Where the body starts on the section's pages of the kind of `slot`.
    pub(super) fn top(&self, slot: usize) -> BodyTop {
        self.tops
            .get(slot)
            .copied()
            .unwrap_or(BodyTop::Margin(self.section.top))
    }

    /// Where the body ends on the section's pages of the kind of `slot`.
    pub(super) fn bottom(&self, slot: usize) -> Length {
        self.bottoms
            .get(slot)
            .copied()
            .unwrap_or(self.section.height - self.section.bottom)
    }
}

impl Layout<'_> {
    /// Runs the steps of section `index` starting at block `begin`, for the walk of
    /// [`super::cursor`].
    ///
    /// A new section (`entry`) starts via [`Self::start_section`]. Unless the section's blocks
    /// started already, the layout takes whether the next section continues on the same page,
    /// whether endnotes flush at this section's end, how a trailing empty section-end paragraph
    /// splits off, and, for a new section, whether its columns balance. For an unbalanced
    /// section, delegates laying out `body_part` to `step_blocks(layout, body_part)`, which
    /// returns `true` once all blocks of `body_part` are placed or `false` to pause
    /// mid-section.
    pub(super) fn flow_section(
        &mut self,
        blocks: &[Block],
        (index, begin): (usize, usize),
        entry: SectionEntry,
        step_blocks: impl FnOnce(&mut Self, &[Block]) -> bool,
    ) -> SectionFlow {
        let Some((raw_end, start)) = self.sections.get(index).map(|s| (s.end, s.start)) else {
            return SectionFlow::Missing;
        };
        if entry == SectionEntry::New && index > 0 {
            self.start_section(index, start);
        }
        let end = raw_end.clamp(begin, blocks.len());
        let part = blocks.get(begin..end).unwrap_or_default();
        // Columns before a continuous section break on the same page share their text evenly;
        // in compatibility mode 15+, a multi-column section flushing endnotes also balances
        // before its endnotes.
        let continuous = self.continues_on_same_page(index + 1);
        let final_section = index + 1 == self.sections.count();
        let flushes_endnotes = self.flushes_section_endnotes(index, final_section);
        let (body_part, trailing_empty_end, suppress_break) =
            Self::section_end_split(part, flushes_endnotes, final_section, continuous);
        if entry != SectionEntry::Entered {
            // The blocks from a restored page on end as the whole section's blocks do.
            self.section_end_paragraph =
                Self::section_end_paragraph_id(part, final_section, continuous);
            self.suppress_trailing_page_break = suppress_break;
        }
        if entry == SectionEntry::New
            && let Some(kind) = self.section_balance_kind(flushes_endnotes, continuous)
        {
            self.balanced_blocks(body_part, blocks.get(end), kind);
            self.finish_section_tail(
                part,
                body_part.len(),
                trailing_empty_end,
                (flushes_endnotes, final_section, continuous, false),
            );
            return SectionFlow::Balanced {
                end,
                block_count: part.len(),
            };
        }
        if !step_blocks(self, body_part) {
            return SectionFlow::Paused;
        }
        self.section_top = super::columns::SectionTop::Placed;
        let next_is_para = matches!(blocks.get(end), Some(Block::Paragraph(_)));
        self.finish_section_tail(
            part,
            body_part.len(),
            trailing_empty_end,
            (flushes_endnotes, final_section, continuous, next_is_para),
        );
        SectionFlow::Finished {
            end,
            trailing_empty: trailing_empty_end.is_some(),
        }
    }

    fn section_end_paragraph_id(
        part: &[Block],
        final_section: bool,
        continuous: bool,
    ) -> Option<(ParagraphId, bool)> {
        match part.last() {
            Some(Block::Paragraph(paragraph)) if !final_section => Some((paragraph.id, continuous)),
            _ => None,
        }
    }

    /// The empty paragraph that ends a section of one column before a continuous section, when
    /// it shows nothing, stands between the paragraph before it and the next section's first
    /// paragraph without a line, as below balanced columns: the space after of the paragraph
    /// before it stays in the section, and the next paragraph has only the part of its space
    /// before beyond the empty paragraph's space after. The empty paragraph's space before has
    /// no effect.
    ///
    /// Where the target keeps those spaces ([`super::decisions::spaced_section_end`]).
    pub(super) fn hidden_section_end(&mut self, blocks: &[Block]) {
        let Some(blocks) = super::decisions::spaced_section_end(&self.context.quirks, blocks)
        else {
            return;
        };
        if let Some((after, props)) = self.hidden_end(blocks) {
            self.y += after;
            self.section_previous = Some(super::Previous::of(&props));
        }
    }

    /// Whether section `index` starts continuously on the current page (continuous break with the
    /// same page size and orientation as the current section).
    pub(super) fn continues_on_same_page(&self, index: usize) -> bool {
        self.sections.get(index).is_some_and(|next| {
            next.start == SectionStart::Continuous
                && self.section.same_page_size(&next.section.body_frame())
        })
    }

    /// The active logical section being laid out: a continuous section pending adoption on the
    /// current page, or the current page's adopted section.
    pub(super) fn active_section_index(&self) -> SectionIndex {
        self.pending
            .as_ref()
            .map_or(self.section_index, |pending| pending.index)
    }

    /// The frame of the continuous section that started on the page being filled, for the page
    /// of `index` when it comes after that page.
    pub(super) fn pending_after(&self, index: usize) -> Option<&PendingFrame> {
        self.pending
            .as_ref()
            .filter(|_| index > self.output.pages.len())
    }

    /// The frame of continuous section `index`, which starts on the page being filled, on the
    /// pages after it: their page settings with the side margins of the next page's side, as
    /// [`Self::adopt`] takes them there, and where their body starts and ends, measured as
    /// [`Self::measure_body`] measures it when that page starts.
    fn pending_frame(&mut self, index: usize) -> Option<PendingFrame> {
        let section = self.sections.get(index)?.section;
        let numbers = self.pending_numbers(index)?;
        let hand = self.page_hand(self.output.pages.len() + 1);
        let mut frame = section.body_frame();
        (frame.left, frame.right) = frame.side_margins(self.settings.side_margins, hand);
        // With the styled text of an earlier pass, the header and footer show the `STYLEREF`
        // text of the next page.
        if self.context.earlier.header_styles.0.is_some() {
            self.story_page = Some(self.first_page + self.output.pages.len() + 1);
        }
        let index = SectionIndex(index);
        let (tops, bottoms) = self.measure_frame(index, &frame);
        self.story_page = None;
        Some(PendingFrame {
            index,
            section: frame,
            tops,
            bottoms,
            numbers,
        })
    }

    /// The numbers of the page after the page being filled, on which continuous section `index`
    /// starts. A section that starts its numbers again counts the page that it shares as its
    /// first, though that page shows the number of the section before. On facing pages
    /// ([`crate::styles::Settings::facing_pages`]), it does so only where the start has the
    /// parity of that page's hand; else its numbers start on the next page, of the other hand. A section
    /// that does not start them again goes on from the section before it.
    fn pending_numbers(&self, index: usize) -> Option<PendingNumbers> {
        let layout = self.sections.get(index)?;
        let here = self.output.pages.len();
        let page = self.page_number(here);
        let (shared, moved) = if layout.restarts_numbers {
            let start = layout.section.first_page_number;
            let other_hand =
                self.settings.facing_pages() && PageHand::of_number(start) != self.page_hand(here);
            (start.saturating_add(i64::from(!other_hand)), start)
        } else {
            let next = self.pending.as_ref().map_or_else(
                || page.saturating_add(1),
                |pending| self.pending_number(pending),
            );
            (next, next)
        };
        Some(PendingNumbers {
            shared,
            moved,
            from: self.section_cursor(),
        })
    }

    /// What the page being filled holds: where the text of its last line ends and the count of the
    /// items. The space before a paragraph that then moves to the next page changes neither, though
    /// it moves the cursor, and so do the columns in which nothing fits.
    fn section_cursor(&self) -> (Length, usize) {
        (self.last_line_text_end, self.items.count())
    }

    /// Counts the page being filled as the first of a continuous section that started on it, for a
    /// column break without a line, which stands there and leaves nothing in
    /// [`Self::section_cursor`].
    pub(super) const fn share_page_with_pending(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.numbers.moved = pending.numbers.shared;
        }
    }

    /// The number of the page after the page being filled, on which the section of `pending`
    /// started, as far as that page is laid out.
    fn pending_number(&self, pending: &PendingFrame) -> i64 {
        let numbers = pending.numbers;
        if self.section_cursor() == numbers.from {
            numbers.moved
        } else {
            numbers.shared
        }
    }

    /// Reconciles active footnotes before starting continuous section `index` on the current page.
    /// Returns `true` if section `index` may remain on the current page, or `false` if it must
    /// start on a new page (flushing the page holding a pending split footnote first).
    fn prepare_continuous_section_footnotes(&mut self, from_break: &mut bool) -> bool {
        if self.page_notes.part.is_some() {
            // A split footnote whose rest still belongs to the ending section finishes on a
            // dedicated continuation page before the continuous section starts on the page after.
            self.new_page();
            *from_break = false;
            return false;
        }
        if self.uses_modern_floating_layout() || !self.page_notes.has_page_notes() {
            return true;
        }
        let prev_beneath = self
            .section_layout(self.active_section_index())
            .footnotes_beneath_text;
        let ww8 = self.settings.footnote_layout_like_ww8 == crate::styles::CompatFlag::On;
        if prev_beneath {
            self.flush_beneath_text_notes();
            if ww8 {
                self.page_notes.prior_section = true;
            }
            return true;
        }
        if ww8 && self.columns.len() <= 1 {
            self.page_notes.prior_section = true;
            return true;
        }
        false
    }

    /// Attempts to start continuous section `index` on the current page. Returns `true` when the
    /// section stays on this page, or `false` to fall through to the new-page path.
    fn continue_section_on_same_page(&mut self, index: usize, from_break: &mut bool) -> bool {
        if !self.prepare_continuous_section_footnotes(from_break) {
            return false;
        }
        // The section before ends on this page with its columns.
        self.paint_column_separators();
        self.clip_column_pictures();
        if *from_break && self.page_has_no_line() {
            // Nothing of the previous section has taken a line on the page that its page
            // break began, so the continuous section adopts this page directly.
            self.after_break = false;
            self.alone_break = super::paragraph::BreakPrevious::None;
            self.section_previous = self
                .previous
                .take()
                .or_else(|| self.section_previous.take());
            self.adopt(index);
            self.move_to_body_top(self.output.pages.len());
            self.column_top = self.y;
            self.section_top = super::columns::SectionTop::Placed;
            return true;
        }
        // The margins, columns, right-to-left column direction, document grid, and line
        // numbering change at once; the page size and the headers change on the next page.
        if let Some(next) = self.sections.get(index).map(|s| s.section) {
            self.take_side_margins(&next);
            self.section.columns = next.columns;
            self.section.right_to_left = next.right_to_left;
            self.section.line_pitch = next.line_pitch;
            self.section.spacing_line_pitch = next.spacing_line_pitch;
            self.section.char_pitch = next.char_pitch;
            self.section.indent_char_space = next.indent_char_space;
            self.section.char_cells = next.char_cells;
            self.page_align = super::pages::join_page_align(self.page_align, next.vertical);
            self.adopt_continuous_line_numbers(&next);
            self.set_columns();
            self.section_top = if self.columns.len() > 1 {
                super::columns::SectionTop::Pending
            } else {
                super::columns::SectionTop::Placed
            };
        }
        self.pending = self.pending_frame(index);
        true
    }

    /// Starts a section on a new page, or on this page for a continuous section with the same page
    /// size and orientation.
    pub(super) fn start_section(&mut self, index: usize, start: SectionStart) {
        let mut from_break = self.page_from_break == Some(self.output.pages.len());
        if start == SectionStart::Continuous
            && self.continues_on_same_page(index)
            && self.continue_section_on_same_page(index, &mut from_break)
        {
            return;
        }
        // A section after a page break starts on the page that the break began, when nothing
        // but empty paragraphs has come onto it. Their line numbers and fills go with them,
        // and the count of numbered lines goes on from the break.
        if from_break && self.items.count() == self.break_numbers.0 {
            self.items.cut(0);
            self.output.line_count = self.break_numbers.1;
            self.break_numbers.0 = 0;
        }
        if !(from_break && self.page_is_empty()) {
            self.new_page();
        }
        // The space after the last paragraph of the section stays on its page.
        self.after_break = false;
        self.alone_break = super::paragraph::BreakPrevious::None;
        self.section_previous = self
            .previous
            .take()
            .or_else(|| self.section_previous.take());
        self.adopt(index);
        if self.blank_before(index, start) {
            // Word leaves a blank page, without a header or a footer, before the section, which
            // starts on the page after it.
            self.output.blank_pages.push(self.output.pages.len());
            self.new_page();
            self.adopt(index);
        }
        // A section that starts on an odd or an even page takes a first number of that parity:
        // a restart moves up to it, and after a blank page the number that follows has it.
        self.number_start = start.first_number(self.number_start);
        self.move_to_body_top(self.output.pages.len());
        self.column_top = self.y;
        self.section_top = super::columns::SectionTop::Placed;
    }

    /// Whether section `index`, which the page being filled adopts with the start `start`, gets
    /// a blank page before it. A section on an odd or an even page that goes on with the numbers
    /// gets one when the number that it goes on with has the other parity, and the blank page
    /// takes that number. A section that starts its numbers again gets one only on facing pages
    /// ([`Self::restart_on_other_hand`]). The page's hand plays no part in the first case, so
    /// without facing pages a page's number and its hand stay as they were.
    fn blank_before(&self, index: usize, start: SectionStart) -> bool {
        let restarts = self.sections.get(index).is_some_and(|s| s.restarts_numbers);
        match start.hand() {
            Some(wanted) if !restarts => PageHand::of_number(self.number_start) != wanted,
            _ => self.restart_on_other_hand(index),
        }
    }

    /// Whether section `index`, which the page being filled adopts and which starts its numbers
    /// again there, gives that page a number whose parity is of the other hand than the page's
    /// own on facing pages ([`crate::styles::Settings::facing_pages`]), so that Word leaves a
    /// blank page first. A section on an odd or an even page counts its first number as moved
    /// up to the parity of its start ([`SectionStart::first_number`]).
    pub(super) fn restart_on_other_hand(&self, index: usize) -> bool {
        let Some(layout) = self.sections.get(index) else {
            return false;
        };
        let here = self.output.pages.len();
        let number = layout.start.first_number(self.page_number(here));
        layout.restarts_numbers
            && self.settings.facing_pages()
            && PageHand::of_number(number) != self.page_hand(here)
    }

    /// Updates line numbering when a continuous section begins mid-page: enables or disables line
    /// numbers immediately, restarts the counter for `newSection` (or when turning numbering on),
    /// and preserves the running page counter and start offset for `newPage` until the next page.
    fn adopt_continuous_line_numbers(&mut self, next: &Section) {
        match (self.section.line_numbers, next.line_numbers) {
            (_, None) => {
                self.section.line_numbers = None;
                self.output.line_count.0 = 0;
            }
            (None, Some(next)) => {
                if next.restart != LineNumberRestart::Continuous {
                    self.output.line_count.0 = 0;
                }
                self.section.line_numbers = Some(next);
            }
            (Some(_), Some(next)) if next.restart == LineNumberRestart::NewSection => {
                self.output.line_count.0 = 0;
                self.section.line_numbers = Some(next);
            }
            (Some(prev), Some(mut next)) if next.restart == LineNumberRestart::NewPage => {
                next.start = prev.start;
                self.section.line_numbers = Some(next);
            }
            (Some(_), Some(next)) => {
                self.section.line_numbers = Some(next);
            }
        }
    }

    /// Makes a section the current one from the page being filled on.
    pub(super) fn adopt(&mut self, index: usize) {
        if self.take_section(index, None) {
            self.measure_body();
            self.start_wraps();
        }
    }

    /// Makes the continuous section of `pending`, which started on the page before, the
    /// current one from the page being filled on, which has the number `number`, with the frame
    /// that was measured for its pages when it started.
    pub(super) fn adopt_pending(&mut self, pending: &PendingFrame, number: i64) {
        if self.take_section(pending.index(), Some(number)) {
            self.tops = pending.tops;
            self.bottoms = pending.bottoms;
            self.start_wraps();
        }
    }

    /// Takes the numbers, the page settings, the device, the side margins and the columns of
    /// section `index` from the page being filled on, as [`Self::adopt`] does before it
    /// measures the frame; `false` when the flow has no such section. The page has the number
    /// `number`, or without one the section's start or the number after the page before.
    fn take_section(&mut self, index: usize, number: Option<i64>) -> bool {
        let Some((section, restarts)) = self
            .sections
            .get(index)
            .map(|s| (s.section, s.restarts_numbers))
        else {
            return false;
        };
        let next = self.output.page_infos.last().map_or_else(
            || {
                if self.first_page > 0 {
                    self.number_start
                } else {
                    section.first_page_number
                }
            },
            |p| p.number.saturating_add(1),
        );
        self.number_start = number.unwrap_or(if restarts {
            section.first_page_number
        } else {
            next
        });
        let restart = section.line_numbers.map(|n| n.restart);
        if restart != Some(LineNumberRestart::Continuous) {
            self.output.line_count.0 = 0;
        }
        self.section = section.body_frame();
        self.page_align = self.section.vertical;
        self.section_index = SectionIndex(index);
        self.take_section_device();
        self.section_first_page = self.output.pages.len();
        self.section_title_page = Some(self.output.pages.len());
        self.section_origin = None;
        self.take_side_margins(&section);
        self.set_columns();
        true
    }

    /// The section and the number of a page, finished or being filled.
    pub(super) fn page_info(&self, index: usize) -> PageInfo {
        if let Some(info) = self.output.page_infos.get(index) {
            return *info;
        }
        // The pages after the page on which a continuous section started belong to it and go
        // on from the number of the next page. Its first page is the page on which it started.
        if let Some(pending) = self.pending_after(index) {
            let offset = index.saturating_sub(self.output.pages.len() + 1);
            return PageInfo {
                section: pending.index,
                number: self
                    .pending_number(pending)
                    .saturating_add(f_office_units::count_factor(offset)),
                first: false,
            };
        }
        let offset = index.saturating_sub(self.section_first_page);
        PageInfo {
            section: self.section_index,
            number: self
                .number_start
                .saturating_add(f_office_units::count_factor(offset)),
            first: self.section_title_page == Some(index),
        }
    }

    /// The section `index` of the flow.
    pub(super) fn section_layout(&self, index: SectionIndex) -> &SectionLayout {
        // `get` finds every index that `adopt` made. A lookup by a number gives an `Option`,
        // and the workspace lints refuse `expect` and indexing, so a release build gives the
        // first section for the case that no index can reach; a debug build, as the tests
        // run, stops there.
        debug_assert!(
            index.0 < self.sections.count(),
            "a section index names a section of its layout"
        );
        self.sections
            .get(index.0)
            .unwrap_or_else(|| self.sections.first())
    }

    /// The page settings of a section, with its own side margins.
    pub(super) fn section_of(&self, index: SectionIndex) -> Section {
        self.section_layout(index).section
    }

    /// The hand of the page `index` of this layout, right-hand or left-hand: in a story, the
    /// hand of the page that the story fills, and in the body the hand of the page at its place
    /// in the document ([`Self::place_hand`]).
    pub(super) fn page_hand(&self, index: usize) -> PageHand {
        self.story.as_ref().map_or_else(
            || self.place_hand(self.first_page + index),
            |story| story.numbers.hand,
        )
    }

    /// The hand of the page of the document at `place`, from 0. The first page takes the hand
    /// of its number, which the first section's start gives its parity, and each page after it,
    /// a blank page too, takes the other hand than the page before it.
    pub(super) fn place_hand(&self, place: usize) -> PageHand {
        let first = self.sections.first();
        PageHand::of_number(first.start.first_number(first.section.first_page_number)).after(place)
    }

    /// The hand of the page being filled, or of the page of the story being filled, which
    /// resolves the inside and outside edges.
    pub(super) fn current_page_hand(&self) -> PageHand {
        self.page_hand(self.output.pages.len())
    }

    /// The section of the page `index`, with the side margins of its hand.
    pub(super) fn page_section(&self, index: usize) -> Section {
        let info = self.page_info(index);
        let section = self.section_of(info.section);
        let hand = self.page_hand(index);
        let (left, right) = section.side_margins(self.settings.side_margins, hand);
        Section {
            right,
            left,
            ..section
        }
    }

    /// Lays out on the printer's dots of the page size and orientation of the section of the
    /// page being filled, and outside a table cell in the frame that holds the section's body
    /// ([`super::Within::of_body`]).
    pub(super) fn take_section_device(&mut self) {
        let page = self.section_of(self.section_index);
        self.device = self
            .device
            .with_page(page.width, page.height, page.orientation);
        if self.column.cell.is_none() {
            self.column.within = super::Within::of_body(&page);
        }
    }

    /// Gives the page being filled the side margins of `section` for its hand, as its body
    /// lays out ([`Section::body_frame`]).
    pub(super) fn take_side_margins(&mut self, section: &Section) {
        let hand = self.page_hand(self.output.pages.len());
        (self.section.left, self.section.right) = section
            .body_frame()
            .side_margins(self.settings.side_margins, hand);
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use crate::body::Body;
    use crate::layout::testing::{Fake, base_context, find, p, parse, sections_of};
    use crate::layout::{Context, Layout, Stories};
    use crate::ns::W;
    use crate::props::PageHand;
    use crate::quirks::BodyFieldResults;
    use crate::reader::PartReader;
    use crate::styles::{FontTable, Settings, SideMargins, Styles, Theme};
    use crate::text::{Shaper, ShaperSettings};

    /// The page, from 0, of the second section's first glyph in a body of two sections under
    /// different headers of odd and even pages: the first starts its page numbers at `first`
    /// and holds `pages` pages, and the second starts on the next page and restarts its
    /// numbers at `restart`.
    fn second_section_page(first: u32, pages: usize, restart: u32) -> usize {
        let page = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let mut body = String::new();
        for _ in 1..pages {
            body.push_str(&p("A"));
            body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
        }
        write!(
            body,
            r#"<w:p><w:pPr><w:sectPr>{page}<w:pgNumType w:start="{first}"/></w:sectPr></w:pPr><w:r><w:t>A</w:t></w:r></w:p>"#
        )
        .unwrap();
        body.push_str(&p("B"));
        write!(
            body,
            r#"<w:sectPr>{page}<w:pgNumType w:start="{restart}"/></w:sectPr>"#
        )
        .unwrap();
        let doc = parse(&format!(r#"<w:body xmlns:w="{W}">{body}</w:body>"#));
        let quirks = crate::profile::Profile::base().quirks();
        let settings = Settings {
            even_and_odd_headers: true,
            ..Settings::default()
        };
        let body = Body::read(
            &mut PartReader::new(&doc),
            doc.root().unwrap(),
            (
                crate::reader::settings::ReaderSettings::of(&quirks)
                    .with_body_results(BodyFieldResults::ComputesFields),
                settings.mode_rules,
            ),
        );
        let styles = Styles::default();
        let sections = sections_of(&body, &Stories::default());
        let context = Context {
            quirks,
            ..base_context(&styles, &settings)
        };
        let stories = context.for_stories();
        let (theme, fonts) = (Theme::default(), FontTable::default());
        let list = Layout::new(
            (&context, &stories),
            &sections,
            Shaper::new(&Fake, &theme, &fonts, &ShaperSettings::base()),
        )
        .run_with_wraps(&body)
        .list;
        find(&list, 'B').0
    }

    #[test]
    fn a_restarted_section_takes_the_hand_of_its_place() {
        // The first number, the pages and the restart of each case. After a first page
        // numbered 1, the second page is a left-hand page: a restart at 1 leaves a blank page, one
        // at 2 none. A first page numbered 2 is a left-hand page, so the second page is a
        // right-hand page. After pages 42 and 43, the third page is a left-hand page.
        let cases = [(1, 1, 1), (1, 1, 2), (2, 1, 1), (2, 1, 2), (42, 2, 1)];
        let pages = cases.map(|(first, count, restart)| second_section_page(first, count, restart));
        assert_eq!(pages, [2, 1, 1, 2, 3]);
    }

    #[test]
    fn tells_odd_and_even_page_numbers_apart_also_below_one() {
        let hands = [-3, -2, 0, 1, 2, 7].map(PageHand::of_number);
        let (right, left) = (PageHand::Right, PageHand::Left);
        assert_eq!(hands, [right, left, left, right, left, right]);
    }

    /// The numbers, the hands and the blank pages of the pages of a body of sections, each
    /// with its `w:type`, its restart and its count of pages, under `settings`.
    fn section_pages(
        settings: &Settings,
        sections: &[(&str, Option<u32>, usize)],
    ) -> (Vec<(i64, PageHand)>, Vec<usize>) {
        let page = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let properties = |start: &str, restart: Option<u32>| {
            let numbers = restart.map_or_else(String::new, |number| {
                format!(r#"<w:pgNumType w:start="{number}"/>"#)
            });
            format!(r#"<w:sectPr><w:type w:val="{start}"/>{page}{numbers}</w:sectPr>"#)
        };
        let mut body = String::new();
        let mut last = String::new();
        for (index, &(start, restart, count)) in sections.iter().enumerate() {
            if index > 0 {
                write!(body, "<w:p><w:pPr>{last}</w:pPr></w:p>").unwrap();
            }
            for one in 0..count {
                if one > 0 {
                    body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
                }
                body.push_str(&p("a"));
            }
            last = properties(start, restart);
        }
        let xml = format!(r#"<w:body xmlns:w="{W}">{body}{last}</w:body>"#);
        flow_body_with(&xml, settings, |layout| {
            let pages = (0..=layout.output.pages.len())
                .map(|index| (layout.page_number(index), layout.page_hand(index)))
                .collect();
            (pages, layout.output.blank_pages.clone())
        })
    }

    #[test]
    fn a_booklet_under_even_and_odd_headers_starts_on_a_left_hand_page() {
        // A cover on an even page, a body of two pages on an odd page from 1 and a back page on
        // an odd page from 6: the cover is numbered 2 and the back page 7, and no page is blank.
        let settings = Settings {
            even_and_odd_headers: true,
            ..Settings::default()
        };
        let booklet = [
            ("evenPage", Some(1), 1),
            ("oddPage", Some(1), 2),
            ("oddPage", Some(6), 1),
        ];
        let (right, left) = (PageHand::Right, PageHand::Left);
        assert_eq!(
            section_pages(&settings, &booklet),
            (vec![(2, left), (1, right), (2, left), (7, right)], vec![])
        );
    }

    #[test]
    fn a_section_on_an_odd_or_even_page_takes_a_number_of_its_parity() {
        let (right, left) = (PageHand::Right, PageHand::Left);
        // Without facing pages, a restart at 1 on the next page stands on the left-hand page of
        // its place; an odd page restart at 2 then takes 3 on the right-hand page after it, and
        // an even page restart at 1 takes 2.
        let plain = [
            ("nextPage", None, 1),
            ("nextPage", Some(1), 1),
            ("oddPage", Some(2), 1),
            ("evenPage", Some(1), 1),
        ];
        assert_eq!(
            section_pages(&Settings::default(), &plain),
            (vec![(1, right), (1, left), (3, right), (2, left)], vec![])
        );
        // An odd page start that goes on with the number 2 gets a blank page, which takes 2,
        // also where the restart before it leaves that number on a right-hand place. The first
        // page then has 3 on a left-hand page, and an even page start goes on with 4.
        let continued = [
            ("nextPage", None, 1),
            ("nextPage", Some(1), 1),
            ("oddPage", None, 1),
            ("evenPage", None, 1),
        ];
        assert_eq!(
            section_pages(&Settings::default(), &continued),
            (
                vec![(1, right), (1, left), (2, right), (3, left), (4, right)],
                vec![2]
            )
        );
        // An odd page start that restarts at 5 gets no blank page without facing pages, also on
        // a left-hand page.
        let restarted = [("nextPage", None, 1), ("oddPage", Some(5), 1)];
        assert_eq!(
            section_pages(&Settings::default(), &restarted),
            (vec![(1, right), (5, left)], vec![])
        );
    }

    #[test]
    fn a_restart_of_the_other_hand_leaves_a_blank_page_on_facing_pages_only() {
        let (right, left) = (PageHand::Right, PageHand::Left);
        let restart = [("nextPage", None, 1), ("nextPage", Some(1), 1)];
        let mirrored = Settings {
            side_margins: SideMargins::Mirrored,
            ..Settings::default()
        };
        assert_eq!(
            section_pages(&mirrored, &restart),
            (vec![(1, right), (1, left), (1, right)], vec![1])
        );
        let odd = [("nextPage", None, 1), ("oddPage", Some(4), 1)];
        assert_eq!(
            section_pages(&mirrored, &odd),
            (vec![(1, right), (4, left), (5, right)], vec![1])
        );
        assert_eq!(
            section_pages(&Settings::default(), &restart),
            (vec![(1, right), (1, left)], vec![])
        );
    }

    fn flow_body_with_quirks<R>(
        xml: &str,
        quirks: &crate::quirks::Quirks,
        read: impl FnOnce(&Layout<'_>) -> R,
    ) -> R {
        flow_body_in(xml, (quirks, &Settings::default()), read)
    }

    fn flow_body_with<R>(xml: &str, settings: &Settings, read: impl FnOnce(&Layout<'_>) -> R) -> R {
        flow_body_in(
            xml,
            (&crate::profile::Profile::base().quirks(), settings),
            read,
        )
    }

    fn flow_body_in<R>(
        xml: &str,
        (quirks, settings): (&crate::quirks::Quirks, &Settings),
        read: impl FnOnce(&Layout<'_>) -> R,
    ) -> R {
        let doc = parse(xml);
        let body = Body::read(
            &mut PartReader::new(&doc),
            doc.root().unwrap(),
            (
                crate::reader::settings::ReaderSettings::of(quirks),
                settings.mode_rules,
            ),
        );
        let styles = Styles::default();
        let sections = sections_of(&body, &Stories::default());
        let context = Context {
            quirks: *quirks,
            ..base_context(&styles, settings)
        };
        let stories = context.for_stories();
        let (theme, fonts) = (Theme::default(), FontTable::default());
        let mut layout = Layout::new(
            (&context, &stories),
            &sections,
            Shaper::new(&Fake, &theme, &fonts, &ShaperSettings::base()),
        );
        layout.sections_flow(&body.blocks);
        read(&layout)
    }

    fn flow_body<R>(xml: &str, read: impl FnOnce(&Layout<'_>) -> R) -> R {
        flow_body_with_quirks(xml, &crate::profile::Profile::base().quirks(), read)
    }

    #[test]
    fn continuous_section_adopts_empty_page_started_by_page_break() {
        let page = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let run = |extra_empty: bool| {
            let empty = if extra_empty { "<w:p/>" } else { "" };
            let xml = format!(
                r#"<w:body xmlns:w="{W}">{p1}<w:p><w:r><w:br w:type="page"/></w:r></w:p>{empty}<w:p><w:pPr><w:sectPr>{page}</w:sectPr></w:pPr></w:p>{p2}<w:sectPr><w:type w:val="continuous"/>{page}</w:sectPr></w:body>"#,
                p1 = p("A"),
                p2 = p("B"),
            );
            flow_body(&xml, |layout| layout.page_info(1))
        };
        // No line of section 1 on page 2 -> continuous section 2 adopts page 2 immediately.
        let adopted = run(false);
        assert_eq!(adopted.section.0, 1);
        assert!(adopted.first);
        // An extra empty paragraph on page 2 keeps section 1 on page 2.
        let kept = run(true);
        assert_eq!(kept.section.0, 0);
    }

    #[test]
    fn a_continuous_section_counts_the_page_that_it_shares_as_its_first() {
        const PAGE: &str = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        const LINE: &str = r#"<w:p><w:pPr><w:spacing w:line="480" w:lineRule="exact"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
        const NEXT: &str = r#"<w:p><w:r><w:br w:type="page"/></w:r><w:r><w:t>b</w:t></w:r></w:p>"#;
        let section = |start: &str| {
            format!(r#"<w:sectPr><w:type w:val="continuous"/>{PAGE}{start}</w:sectPr>"#)
        };
        let starts = |number: u32| section(&format!(r#"<w:pgNumType w:start="{number}"/>"#));
        // The number of the page after the one with `lines` lines of the first section.
        let next = |lines: usize, rest: &str| {
            let first = format!(r#"<w:sectPr>{PAGE}<w:pgNumType w:start="20"/></w:sectPr>"#);
            let end = LINE.replace("</w:pPr>", &format!("{first}</w:pPr>"));
            let lines = LINE.repeat(lines - 1);
            let xml = format!(r#"<w:body xmlns:w="{W}">{lines}{end}{rest}</w:body>"#);
            flow_body(&xml, |layout| layout.page_info(1).number)
        };
        let text = LINE.to_owned() + NEXT;
        let spaced = text.replacen("<w:spacing ", r#"<w:spacing w:before="960" "#, 1);
        let columns = starts(5).replace("</w:sectPr>", r#"<w:cols w:num="2"/></w:sectPr>"#);
        let column_break = NEXT.replace(r#""page""#, r#""column""#);
        let middle = LINE.replace("</w:pPr>", &format!("{}</w:pPr>", starts(5)));
        let cases = [
            (3, text.clone() + &starts(5), 6),
            (3, NEXT.to_owned() + &starts(0), 1),
            (3, text.clone() + &section(""), 21),
            // Nothing of the section fits on the page of the first one.
            (27, text.clone() + &starts(5), 5),
            (25, spaced + &starts(5), 5),
            // Nor in a second column.
            (3, text.clone() + &columns, 6),
            (27, text.clone() + &columns, 5),
            // A column break stands there, also before mode 15, where its line has no height.
            (27, column_break + &columns, 6),
            // Two sections start on the page: the last start counts, or else the one before it.
            (3, middle.clone() + &text + &starts(8), 9),
            (3, middle + &text + &section(""), 6),
        ];
        let numbers = cases.each_ref().map(|(lines, rest, _)| next(*lines, rest));
        assert_eq!(numbers, cases.map(|(_, _, number)| number));
    }

    #[test]
    fn continuous_section_with_different_page_size_starts_new_page() {
        let letter = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let a4 = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let tall_margin = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="2880" w:right="1440" w:bottom="2880" w:left="1440"/>"#;
        let run = |s2_props: &str, s2_body: &str| {
            let xml = format!(
                r#"<w:body xmlns:w="{W}">{p1}<w:p><w:pPr><w:sectPr>{letter}</w:sectPr></w:pPr></w:p>{s2_body}<w:sectPr><w:type w:val="continuous"/>{s2_props}</w:sectPr></w:body>"#,
                p1 = p("A"),
            );
            flow_body(&xml, |layout| {
                (layout.output.pages.len() + 1, layout.section.width)
            })
        };
        // Letter -> A4 continuous section forces page 2 even with only empty paragraphs.
        let (pages_a4, width_a4) = run(a4, "<w:p/>");
        assert_eq!(pages_a4, 2);
        assert_eq!(width_a4, f_office_units::Length::from_twips(11906).unwrap());
        // Same page size with changed top/bottom margins stays on page 1.
        let (pages_mar, _) = run(tall_margin, &p("B"));
        assert_eq!(pages_mar, 1);
    }

    #[test]
    fn continuous_section_restart_inserts_blank_parity_page_on_overflow() {
        let page = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let run = |s1_lines: usize, s2_start: u32, even_odd: bool| {
            let mut s1 = String::new();
            for _ in 1..s1_lines {
                s1.push_str(
                    r#"<w:p><w:pPr><w:spacing w:line="480" w:lineRule="exact"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
                );
            }
            let xml = format!(
                r#"<w:body xmlns:w="{W}">{s1}<w:p><w:pPr><w:spacing w:line="480" w:lineRule="exact"/><w:sectPr>{page}</w:sectPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:line="480" w:lineRule="exact"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p><w:sectPr><w:type w:val="continuous"/>{page}<w:pgNumType w:start="{s2_start}"/></w:sectPr></w:body>"#
            );
            let doc = parse(&xml);
            let quirks = crate::profile::Profile::base().quirks();
            let settings = Settings {
                even_and_odd_headers: even_odd,
                ..Settings::default()
            };
            let body = Body::read(
                &mut PartReader::new(&doc),
                doc.root().unwrap(),
                (
                    crate::reader::settings::ReaderSettings::of(&quirks),
                    settings.mode_rules,
                ),
            );
            let styles = Styles::default();
            let sections = sections_of(&body, &Stories::default());
            let context = Context {
                quirks,
                ..base_context(&styles, &settings)
            };
            let stories = context.for_stories();
            let (theme, fonts) = (Theme::default(), FontTable::default());
            let layout = Layout::new(
                (&context, &stories),
                &sections,
                Shaper::new(&Fake, &theme, &fonts, &ShaperSettings::base()),
            );
            layout.run_with_wraps(&body).list.pages().len()
        };
        // Fits on page 1 -> stays on 1 page even after flushing the final page.
        assert_eq!(run(2, 1, true), 1);
        // Overflows odd page 1 onto even page 2 with start=1 (odd) and evenAndOddHeaders ->
        // inserts blank page 2 and puts section 2 on odd page 3.
        assert_eq!(run(27, 1, true), 3);
        // Without evenAndOddHeaders, no blank page is inserted.
        assert_eq!(run(27, 1, false), 2);
        // Matching parity (start=2 on even page 2) inserts no blank page.
        assert_eq!(run(27, 2, true), 2);
    }

    fn grid_section_block(tag: &str, break_sect: Option<&str>) -> String {
        let run_para = |text: &str, ppr: &str| {
            format!(
                r#"<w:p><w:pPr>{ppr}</w:pPr><w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#
            )
        };
        let p1 = run_para(&format!("{tag}_A"), "");
        let p2 = run_para(
            &format!("{tag}_BL"),
            r#"<w:spacing w:beforeLines="100" w:after="0" w:line="240" w:lineRule="auto"/>"#,
        );
        let p3_ppr = match break_sect {
            Some(sect) => format!(r#"<w:ind w:firstLineChars="200"/>{sect}"#),
            None => r#"<w:ind w:firstLineChars="200"/>"#.to_string(),
        };
        let p3 = run_para(&format!("{tag}_FC"), &p3_ppr);
        format!("{p1}{p2}{p3}")
    }

    fn glyph_positions(
        layout: &Layout<'_>,
    ) -> std::collections::BTreeMap<String, (f_office_units::Length, f_office_units::Length)> {
        let mut positions = std::collections::BTreeMap::new();
        for idx in 0..layout.items.count() {
            if let Some(f_office_paint::Item::Glyphs(run)) = layout.items.item(idx)
                && let Some(first) = run.glyphs.first()
            {
                positions.insert(run.text.clone(), (first.x, first.y));
            }
        }
        positions
    }

    #[test]
    fn continuous_section_adopts_document_grid_mid_page() {
        let page = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="720" w:right="1440" w:bottom="720" w:left="1440"/>"#;
        let s1 = format!("<w:sectPr>{page}</w:sectPr>");
        let s2 = format!(
            r#"<w:sectPr><w:type w:val="continuous"/>{page}<w:docGrid w:type="lines" w:linePitch="480" w:charSpace="4096"/></w:sectPr>"#
        );
        let s3 = format!(
            r#"<w:sectPr><w:type w:val="continuous"/>{page}<w:docGrid w:type="linesAndChars" w:linePitch="360" w:charSpace="8192"/></w:sectPr>"#
        );
        let s4 = format!(r#"<w:sectPr><w:type w:val="continuous"/>{page}</w:sectPr>"#);
        let xml = format!(
            r#"<w:body xmlns:w="{W}">{b1}{b2}{b3}{b4}{s4}</w:body>"#,
            b1 = grid_section_block("S1", Some(&s1)),
            b2 = grid_section_block("S2", Some(&s2)),
            b3 = grid_section_block("S3", Some(&s3)),
            b4 = grid_section_block("S4", None),
        );
        let (pages, final_section, pos_map) = flow_body(&xml, |layout| {
            (
                layout.output.pages.len() + 1,
                layout.section,
                glyph_positions(layout),
            )
        });
        assert_eq!(pages, 1);
        assert_eq!(
            (
                final_section.line_pitch,
                final_section.spacing_line_pitch,
                final_section.char_pitch,
                final_section.indent_char_space,
            ),
            (None, None, None, None),
        );

        let pt = |n: i64| f_office_units::Length::from_points(n).unwrap();
        let dy = |a: &str, b: &str| pos_map[b].1 - pos_map[a].1;
        let dx = |a: &str, b: &str| pos_map[b].0 - pos_map[a].0;
        assert_eq!(
            (
                dy("S2_A", "S2_BL"),
                dy("S2_BL", "S2_FC"),
                dx("S2_A", "S2_FC")
            ),
            (pt(48), pt(24), pt(24)),
        );
        assert_eq!(
            (
                dy("S3_A", "S3_BL"),
                dy("S3_BL", "S3_FC"),
                dx("S3_A", "S3_FC")
            ),
            (pt(36), pt(18), pt(28)),
        );
        assert_eq!(
            (
                dy("S4_A", "S4_BL"),
                dy("S4_BL", "S4_FC"),
                dx("S4_A", "S4_FC")
            ),
            (dy("S1_A", "S1_BL"), dy("S1_BL", "S1_FC"), pt(24)),
        );
    }

    #[test]
    fn continuous_section_lines_and_chars_sets_all_grid_fields() {
        let page = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="720" w:right="1440" w:bottom="720" w:left="1440"/>"#;
        let s1 = format!("<w:sectPr>{page}</w:sectPr>");
        let s3 = format!(
            r#"<w:sectPr><w:type w:val="continuous"/>{page}<w:docGrid w:type="linesAndChars" w:linePitch="360" w:charSpace="8192"/></w:sectPr>"#
        );
        let xml = format!(
            r#"<w:body xmlns:w="{W}">{b1}{b3}{s3}</w:body>"#,
            b1 = grid_section_block("S1", Some(&s1)),
            b3 = grid_section_block("S3", None),
        );
        let section = flow_body(&xml, |layout| layout.section);
        let pt = |n: i64| f_office_units::Length::from_points(n).unwrap();
        assert_eq!(
            (
                section.line_pitch,
                section.spacing_line_pitch,
                section.char_pitch,
                section.indent_char_space,
            ),
            (Some(pt(18)), Some(pt(18)), Some(pt(2)), Some(pt(2))),
        );
    }

    #[test]
    fn continuous_section_adopts_and_reverts_bidi_columns() {
        let page = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>"#;
        let s1 = format!(r#"<w:sectPr>{page}<w:cols w:space="720"/></w:sectPr>"#);
        let s2 = format!(
            r#"<w:sectPr><w:type w:val="continuous"/>{page}<w:cols w:num="2" w:space="720"/><w:bidi/></w:sectPr>"#
        );
        let s3 = format!(
            r#"<w:sectPr><w:type w:val="continuous"/>{page}<w:cols w:num="2" w:space="720"/></w:sectPr>"#
        );
        let br = r#"<w:r><w:br w:type="column"/></w:r>"#;
        let xml = format!(
            r#"<w:body xmlns:w="{W}">
                <w:p><w:pPr>{s1}</w:pPr><w:r><w:t>HEAD</w:t></w:r></w:p>
                <w:p><w:r><w:t>RTL_C1</w:t></w:r></w:p>
                <w:p><w:pPr>{s2}</w:pPr>{br}<w:r><w:t>RTL_C2</w:t></w:r></w:p>
                <w:p><w:r><w:t>LTR_C1</w:t></w:r></w:p>
                <w:p>{br}<w:r><w:t>LTR_C2</w:t></w:r></w:p>
                {s3}
            </w:body>"#
        );
        let run = |mode: crate::quirks::RightToLeftSectionColumns| {
            let mut quirks = crate::profile::Profile::base().quirks();
            quirks.right_to_left_section_columns = mode;
            flow_body_with_quirks(&xml, &quirks, |layout| {
                (layout.section.right_to_left, glyph_positions(layout))
            })
        };
        let pt = |n: i64| f_office_units::Length::from_points(n).unwrap();
        let (rtl_flag, mirrored) = run(crate::quirks::RightToLeftSectionColumns::FromRight);
        assert!(!rtl_flag);
        assert_eq!(mirrored["RTL_C1"].0, pt(324));
        assert_eq!(mirrored["RTL_C2"].0, pt(72));
        assert_eq!(mirrored["LTR_C1"].0, pt(72));
        assert_eq!(mirrored["LTR_C2"].0, pt(324));
    }
}
