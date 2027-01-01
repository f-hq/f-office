//! Legacy `EQ \o` overstrike fields: once each overstruck item is measured, all items are
//! superimposed over the widest item's width (centered, left, right, or distributed), and the
//! line breaks before or after the overstrike box but never inside it. The items spread over the
//! box as the narrower text of a phonetic guide spreads over the wider one, on whole device dots,
//! and the device steps across the box as across a phonetic guide.

use f_office_units::Length;

use super::rubies;
use crate::body::{OverstrikeAlign, OverstrikeMark, RubyAlign};
use crate::grid::Dot;
use crate::lines::{OverstrikeItem, Piece, ScriptPart, advance, is_trailing_space_char};
use crate::text::{PhoneticGuide, SpaceKind};

/// An overstrike box whose end is still to come: its alignment and the piece-index start of
/// each item recorded so far.
pub(in crate::layout) struct OpenOverstrike {
    align: OverstrikeAlign,
    /// Piece index of the leading zero-shift boundary before the first item.
    start: usize,
    /// `(item_start, item_end)` piece ranges for completed items, plus the current item's start.
    items: Vec<(usize, usize)>,
    current: usize,
}

/// A measured overstrike box whose items still stand one after the other in `pieces`.
pub(in crate::layout) struct Overstrike {
    align: OverstrikeAlign,
    /// Range in `pieces` from the leading separator through the trailing separator.
    pub(super) start: usize,
    pub(super) end: usize,
    /// Piece ranges `(start, end)` of each item inside `pieces`.
    items: Vec<(usize, usize)>,
}

impl Overstrike {
    /// Piece-index range `(start, end)` of this overstrike box before placement.
    pub(super) const fn range(&self) -> (usize, usize) {
        (self.start, self.end)
    }
}

/// Records a mark of an overstrike box in `pieces`. Zero-width shifts isolate the box from
/// surrounding text (blocking East Asian automatic spacing across the boundary) and separate
/// consecutive items.
pub(in crate::layout) fn mark(
    open: &mut Option<OpenOverstrike>,
    (pieces, done): (&mut Vec<Piece>, &mut Vec<Overstrike>),
    mark: OverstrikeMark,
) {
    match mark {
        OverstrikeMark::Start(align) => {
            let start = pieces.len();
            pieces.push(Piece::Shift(Length::ZERO));
            let current = pieces.len();
            *open = Some(OpenOverstrike {
                align,
                start,
                items: Vec::new(),
                current,
            });
        }
        OverstrikeMark::Item => {
            if let Some(ov) = open {
                ov.items.push((ov.current, pieces.len()));
                pieces.push(Piece::Shift(Length::ZERO));
                ov.current = pieces.len();
            }
        }
        OverstrikeMark::End => {
            if let Some(mut ov) = open.take() {
                ov.items.push((ov.current, pieces.len()));
                for piece in pieces.get_mut(ov.start..).unwrap_or_default() {
                    if let Piece::Glyph(glyph) = piece
                        && is_trailing_space_char(glyph.ch)
                    {
                        glyph.space = SpaceKind::Fixed;
                    }
                }
                pieces.push(Piece::Shift(Length::ZERO));
                done.push(Overstrike {
                    align: ov.align,
                    start: ov.start,
                    end: pieces.len(),
                    items: ov.items,
                });
            }
        }
    }
}

/// Superimposes each measured overstrike box in `overstrikes` (whose indices count from
/// `offset` in `pieces`), last first so earlier indices remain valid, on the device's dots of the
/// size `dot`. When `snap_cell` is set (`w:docGrid w:type="snapToChars"`), each box that snaps to
/// the grid expands its trailing advance to whole grid cells.
pub(in crate::layout) fn place_all(
    pieces: &mut Vec<Piece>,
    (offset, dot): (usize, Dot),
    overstrikes: &[Overstrike],
    snap_cell: Option<Length>,
    off_grid: &[u32],
) {
    for overstrike in overstrikes.iter().rev() {
        place(pieces, (offset, dot), overstrike, (snap_cell, off_grid));
    }
}

fn place(
    pieces: &mut Vec<Piece>,
    (offset, dot): (usize, Dot),
    overstrike: &Overstrike,
    (snap_cell, off_grid): (Option<Length>, &[u32]),
) {
    let ranges: Vec<(usize, usize)> = overstrike
        .items
        .iter()
        .map(|&(s, e)| (offset + s, offset + e))
        .collect();
    let Some(slices) = ranges
        .iter()
        .map(|&(s, e)| pieces.get(s..e))
        .collect::<Option<Vec<&[Piece]>>>()
    else {
        return;
    };
    let placed = build_placed(&slices, (overstrike.align, dot), snap_cell, off_grid);
    let full_start = offset + overstrike.start;
    let full_end = offset + overstrike.end;
    if full_end <= pieces.len() {
        pieces.splice(full_start..full_end, placed);
    }
}

/// The pieces of an overstrike box whose items are `slices`: the first item, then for each later
/// item a shift back to the box's start plus its own lead, and the item. Each item spreads over
/// the widest item's width as the narrower text of a phonetic guide with the alignment
/// [`guide_align`] spreads over the wider one ([`rubies::spread`]). The box's first glyph starts
/// the piece that the device's steps go across, and each later item starts on its dots. In a box
/// of more than one item, a marker right after the box's first glyph tells the device the first
/// item, and a marker before each shift back the next item ([`OverstrikeItem`]).
fn build_placed(
    slices: &[&[Piece]],
    (align, dot): (OverstrikeAlign, Dot),
    snap_cell: Option<Length>,
    off_grid: &[u32],
) -> Vec<Piece> {
    let widths: Vec<Length> = slices
        .iter()
        .map(|slice| slice.iter().map(advance).sum::<Length>())
        .collect();
    let total_width = widths.iter().copied().max().unwrap_or(Length::ZERO);
    let counted_widest = slices
        .iter()
        .map(|slice| slice.iter().map(counted_advance).sum::<Length>())
        .max()
        .unwrap_or(Length::ZERO);
    let mut placed =
        Vec::with_capacity(slices.iter().map(|s| s.len() * 2).sum::<usize>() + slices.len() + 2);
    let mut item_starts = Vec::with_capacity(slices.len());
    let mut pen = Length::ZERO;
    let marked = slices.iter().filter(|slice| !slice.is_empty()).count() > 1;
    for (slice, &item_width) in slices.iter().zip(&widths) {
        if slice.is_empty() {
            continue;
        }
        let letters = rubies::letters(slice);
        let (lead, gap) = rubies::spread(
            dot,
            (total_width, item_width),
            letters,
            guide_align(align, letters),
        );
        let item = rubies::spaced(slice, gap);
        let told = told_item(
            &item,
            (align, letters),
            (item_width, total_width, counted_widest),
            lead,
        );
        if placed.is_empty() {
            rubies::lay(&item, (lead, Length::ZERO), (&mut placed, &mut pen));
            if marked {
                mark_first_item(&mut placed, told);
            }
        } else {
            placed.push(Piece::ScriptPart(ScriptPart::NextItem(told)));
            placed.push(Piece::Shift(lead - pen));
            pen = lead;
            item_starts.push(placed.len());
            rubies::lay(&item, (Length::ZERO, Length::ZERO), (&mut placed, &mut pen));
        }
    }
    let snapped_width = snap_box_width(total_width, &placed, snap_cell, off_grid);
    if !placed.is_empty() && snapped_width != pen {
        match placed.last_mut() {
            Some(Piece::Glyph(last)) => last.advance += snapped_width - pen,
            _ => placed.push(Piece::Shift(snapped_width - pen)),
        }
    }
    mark_parts(&mut placed, &item_starts);
    placed
}

/// What the device learns of the item `item` of `letters` letters of an overstrike box `widest`
/// wide under `align`, whose letters alone are `width` wide and which stands after `lead`. The
/// device counts each width with what it counts beside the advances of its glyphs, such as a font
/// unit of each glyph of a bold that the target makes itself, so that the box's widest item is
/// `counted_widest` wide to it. A narrower item under `\ad` spreads over the whole box: an item of
/// more letters with the room between them, which then counts as wide as the box, and a lone
/// letter with the room after it, which counts as wide as the letter.
fn told_item(
    item: &[Piece],
    (align, letters): (OverstrikeAlign, i64),
    (width, widest, counted_widest): (Length, Length, Length),
    lead: Length,
) -> OverstrikeItem {
    let spread = matches!(align, OverstrikeAlign::Distribute) && width < widest;
    OverstrikeItem {
        width: if spread && letters > 1 {
            counted_widest
        } else {
            item.iter().map(counted_advance).sum()
        },
        widest: counted_widest,
        lead,
        align,
        spread,
    }
}

/// The advance of `piece` with what the device counts beside the advance of a glyph, such as a
/// font unit of a bold that the target makes itself.
fn counted_advance(piece: &Piece) -> Length {
    match piece {
        Piece::Glyph(glyph) => advance(piece) + glyph.counted,
        _ => advance(piece),
    }
}

/// Puts the marker of the first item `item` of an overstrike box of more than one item right
/// after the box's first glyph in `placed`, inside the box, where a line never breaks.
fn mark_first_item(placed: &mut Vec<Piece>, item: OverstrikeItem) {
    let at = placed
        .iter()
        .position(|piece| matches!(piece, Piece::Glyph(_)))
        .map_or(placed.len(), |first| first + 1);
    placed.insert(at, Piece::ScriptPart(ScriptPart::FirstItem(item)));
}

/// Marks the glyphs of a placed overstrike box for the device's steps: its first glyph as the
/// start of the box, the first glyph of each later item, which starts at one of `item_starts`, as
/// the first letter of a guide text, which starts on the box's dots, and the others as later
/// letters.
fn mark_parts(placed: &mut [Piece], item_starts: &[usize]) {
    let mut part = PhoneticGuide::OverstrikeStart;
    let mut starts = item_starts.iter().peekable();
    for (at, piece) in placed.iter_mut().enumerate() {
        while starts.next_if(|&&start| start <= at).is_some() {
            if part == PhoneticGuide::Letter {
                part = PhoneticGuide::Guide;
            }
        }
        if let Piece::Glyph(glyph) = piece {
            glyph.phonetic_guide = std::mem::replace(&mut part, PhoneticGuide::Letter);
        }
    }
}

/// The alignment of the narrower text of a phonetic guide that spreads as an overstrike item of
/// `letters` letters under `align` does. Unlike a guide's `distributeLetter`, a single letter
/// under `\ad` stays at the left.
const fn guide_align(align: OverstrikeAlign, letters: i64) -> RubyAlign {
    match align {
        OverstrikeAlign::Center => RubyAlign::Center,
        OverstrikeAlign::Right => RubyAlign::Right,
        OverstrikeAlign::Distribute if letters > 1 => RubyAlign::DistributeLetter,
        OverstrikeAlign::Left | OverstrikeAlign::Distribute => RubyAlign::Left,
    }
}

/// Under `snapToChars`, an overstrike box occupies the fewest whole cells holding `width`,
/// flush-left with trailing cell room after its items.
fn snap_box_width(
    width: Length,
    placed: &[Piece],
    snap_cell: Option<Length>,
    off_grid: &[u32],
) -> Length {
    let Some(cell) = snap_cell else {
        return width;
    };
    if width <= Length::ZERO || cell <= Length::ZERO {
        return width;
    }
    let snaps = placed.iter().any(|piece| {
        matches!(
            piece,
            Piece::Glyph(g) if g.place.run.is_none_or(|run| off_grid.binary_search(&run).is_err())
        )
    });
    if !snaps {
        return width;
    }
    let cells = (width.units() + cell.units() - 1) / cell.units();
    cell * cells
}
