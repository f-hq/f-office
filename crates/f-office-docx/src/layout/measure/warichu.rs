//! Two-in-one combined text (`w:eastAsianLayout w:combine="1"`, warichu): splits consecutive
//! runs sharing the same `w:id` into two stacked half-size
//! left-aligned rows centered around the full-size face's box, with optional full-size brackets
//! on the main baseline.

use f_office_units::Length;

use crate::body::{Content, Run};
use crate::character_class::CharacterClass;
use crate::grid::{Dot, Rounding};
use crate::lines::Piece;
use crate::params;
use crate::props::{Combine, RunProps};
use crate::text::{Glyph, Shaper};

type RowSlice = (RunProps, String, u32);

/// One run's text paired with its resolved properties inside a combined warichu group.
pub(super) struct WarichuSegment {
    pub(super) props: RunProps,
    pub(super) text: String,
    pub(super) index: u32,
}

/// Returns whether a run contains only plain text content that belongs inside a combined group.
pub(super) fn run_text(run: &Run) -> Option<String> {
    let mut text = String::new();
    for item in &run.content {
        match item {
            Content::Text(s) => text.push_str(s),
            _ => return None,
        }
    }
    Some(text)
}

/// Returns whether `ch` is an East Asian / fullwidth character that allows line breaks on either
/// side inside a combined warichu block.
fn is_cjk_wide(ch: char) -> bool {
    CharacterClass::EastAsianSpacing.contains(ch) || matches!(ch, '\u{3000}'..='\u{303F}')
}

/// Returns whether a combined block may split between `prev` and `next` (matching Word's
/// two-in-one split opportunities: between CJK/wide characters, after whitespace, and at
/// CJK-to-Latin/digit transitions).
fn can_split_between(prev: char, next: char) -> bool {
    if prev.is_whitespace() {
        return true;
    }
    if next.is_whitespace() {
        return false;
    }
    is_cjk_wide(prev) || is_cjk_wide(next)
}

/// Splits the concatenated UTF-8 characters of a combined group into `(top_chars, bot_chars)`
/// using the half-size glyph advances `char_advances` to choose the break opportunity minimizing
/// `|left_width - right_width|` (breaking ties toward the longer top row, matching `ceil(N/2)`
/// for equal-width CJK runs). Returns `None` when there is no internal break opportunity (single
/// character or unbroken Latin/digit word).
pub(super) fn choose_split(chars: &[char], advances: &[Length]) -> Option<usize> {
    if chars.len() < 2 || chars.len() != advances.len() {
        return None;
    }
    let total: Length = advances.iter().copied().fold(Length::ZERO, |s, a| s + a);
    let mut best: Option<(usize, Length)> = None;
    let mut left = Length::ZERO;
    for (i, (pair, &adv)) in chars.windows(2).zip(advances).enumerate() {
        let [prev, next] = *pair else {
            continue;
        };
        left += adv;
        if !can_split_between(prev, next) {
            continue;
        }
        let right = total - left;
        let diff = if left >= right {
            left - right
        } else {
            right - left
        };
        let replace = match best {
            None => true,
            Some((_, best_diff)) => diff < best_diff || (diff == best_diff && left >= right),
        };
        if replace {
            best = Some((i + 1, diff));
        }
    }
    best.map(|(idx, _)| idx)
}

/// Slices `segments` into two segment lists splitting at global character offset `split_at`.
fn split_segments(segments: &[WarichuSegment], split_at: usize) -> (Vec<RowSlice>, Vec<RowSlice>) {
    let mut top = Vec::new();
    let mut bot = Vec::new();
    let mut seen = 0usize;
    for seg in segments {
        let len = seg.text.chars().count();
        let end = seen + len;
        if end <= split_at {
            top.push((seg.props.clone(), seg.text.clone(), seg.index));
        } else if seen >= split_at {
            bot.push((seg.props.clone(), seg.text.clone(), seg.index));
        } else {
            let local = split_at - seen;
            let byte = seg
                .text
                .char_indices()
                .nth(local)
                .map_or(seg.text.len(), |(b, _)| b);
            let (l, r) = seg.text.split_at(byte);
            if !l.is_empty() {
                top.push((seg.props.clone(), l.to_owned(), seg.index));
            }
            if !r.is_empty() {
                bot.push((seg.props.clone(), r.to_owned(), seg.index));
            }
        }
        seen = end;
    }
    (top, bot)
}

/// Half-size copy of `props` with warichu and positioning flags cleared. The half size is
/// rounded to whole device dots (half-to-even, matching Word's `3.96, 5.04, 5.52, 6.00, 8.04,
/// 9.96 pt` for `8, 10, 11, 12, 16, 20 pt` at `600 dpi`).
fn half_size_props(props: &RunProps, dot: Dot, position: Option<Length>) -> RunProps {
    let full = props.exact_size.unwrap_or_else(|| {
        Length::from_units(
            props.size.unwrap_or(params::DEFAULT_FONT_SIZE) * (Length::UNITS_PER_POINT / 2),
        )
    });
    let full_dots = dot.count(full, Rounding::HalfUp);
    let half_dots = match (full_dots / 2, full_dots % 2) {
        (q, 0) => q,
        (q, _) if q % 2 != 0 => q + 1,
        (q, _) => q,
    };
    let mut p = props.clone();
    p.exact_size = Some(dot.dots(half_dots));
    p.position = position;
    p.ruby_raise = None;
    p.combine = None;
    p
}

/// Returns the maximum `(ascent, descent)` in whole device dots across the faces used by
/// `pieces`, rounding `win_top`, `win_descent`, and `east_asian_side` separately (half up)
/// before summing — matching how Word quantizes a half-size row's box and East Asian padding.
fn row_extents(shaper: &Shaper, dot: Dot, pieces: &[Piece]) -> (i64, i64) {
    let mut asc = 0i64;
    let mut desc = 0i64;
    for piece in pieces {
        if let Piece::Glyph(g) = piece
            && let Some(f) = shaper.faces().get(g.face)
        {
            let pad = f
                .east_asian_side()
                .map_or(0, |s| dot.count(s, Rounding::HalfUp));
            asc = asc.max(dot.count(f.win_top(), Rounding::HalfUp) + pad);
            desc = desc.max(dot.count(f.win_descent(), Rounding::HalfUp) + pad);
        }
    }
    (asc, desc)
}

/// Shapes a bracket character at full size with the run's font and baseline. When the combined
/// group contains East Asian text, the bracket uses the East Asian font so ASCII brackets render
/// with the matching CJK font's half-width glyphs.
fn bracket_glyphs(
    shaper: &mut Shaper,
    props: &RunProps,
    ch: char,
    index: u32,
    use_east_asia: bool,
) -> Vec<Piece> {
    let mut bp = props.clone();
    bp.combine = None;
    bp.position = None;
    bp.ruby_raise = None;
    bp.bold = None;
    if use_east_asia && let Some(ea) = props.font_east_asia.as_deref() {
        bp.font_ascii = Some(ea.clone());
        bp.font_hansi = Some(ea.clone());
        bp.east_asian_hint = Some(true);
    }
    let mut buf = [0u8; 4];
    let s = ch.encode_utf8(&mut buf);
    let mut glyphs = Vec::new();
    shaper.measure(&bp, s, &mut glyphs);
    glyphs
        .into_iter()
        .enumerate()
        .map(|(i, mut g)| {
            g.place.run = Some(index);
            g.starts_run = i == 0;
            Piece::Glyph(g)
        })
        .collect()
}

/// Measures a row of `(props, text, index)` slices at half size, placed at vertical offset
/// `position`, returning its pieces and total advance width.
fn shape_row(
    shaper: &mut Shaper,
    dot: Dot,
    slices: &[RowSlice],
    position: Option<Length>,
) -> (Vec<Piece>, Length) {
    let mut out = Vec::new();
    let mut width = Length::ZERO;
    for (props, text, index) in slices {
        let hp = half_size_props(props, dot, position);
        let mut glyphs = Vec::new();
        shaper.measure_warichu_row(&hp, text, &mut glyphs);
        for (i, mut g) in glyphs.into_iter().enumerate() {
            g.place.run = Some(*index);
            g.starts_run = i == 0;
            width += g.advance;
            out.push(Piece::Glyph(g));
        }
    }
    (out, width)
}

/// Measures a complete warichu group (`segments` sharing one `combine`) and appends its bracket
/// and half-size row pieces to `pieces`.
pub(super) fn measure_group(
    shaper: &mut Shaper,
    dot: Dot,
    combine: Combine,
    segments: &[WarichuSegment],
    pieces: &mut Vec<Piece>,
) {
    let Some(first) = segments.first() else {
        return;
    };
    let all_text: String = segments.iter().map(|s| s.text.as_str()).collect();
    let chars: Vec<char> = all_text.chars().collect();
    if chars.is_empty() {
        return;
    }
    // Measure per-char half-size advances to locate the balanced split opportunity.
    let mut flat_glyphs: Vec<Glyph> = Vec::new();
    let mut flat_advances: Vec<Length> = Vec::with_capacity(chars.len());
    for seg in segments {
        let hp = half_size_props(&seg.props, dot, None);
        for ch in seg.text.chars() {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            flat_glyphs.clear();
            shaper.measure(&hp, s, &mut flat_glyphs);
            let adv = flat_glyphs
                .iter()
                .fold(Length::ZERO, |sum, g| sum + g.advance);
            flat_advances.push(adv);
        }
    }
    // Use the first CJK character (if any) for bracket/row font metrics so ASCII-leading mixed
    // runs still match the East Asian font's bracket glyphs and line box.
    let cjk_char = chars.iter().copied().find(|&c| is_cjk_wide(c));
    let use_east_asia = cjk_char.is_some();
    let bracket_pair = combine.brackets.chars();
    if let Some((open, _)) = bracket_pair {
        pieces.extend(bracket_glyphs(
            shaper,
            &first.props,
            open,
            first.index,
            use_east_asia,
        ));
    }
    if let Some(split_at) = choose_split(&chars, &flat_advances) {
        let (top_slices, bot_slices) = split_segments(segments, split_at);
        let (probe_top, _) = shape_row(shaper, dot, &top_slices, None);
        let (probe_bot, _) = shape_row(shaper, dot, &bot_slices, None);
        let (_, top_desc) = row_extents(shaper, dot, &probe_top);
        let (bot_asc, bot_desc) = row_extents(shaper, dot, &probe_bot);
        // Bottom row clears the deeper row's descent; top row stacks above it by the top row's
        // descent plus the bottom row's ascent (each half-size face's win metrics + EA padding,
        // quantized separately to device dots — zero fitted magic constants).
        let lower_bot = -top_desc.max(bot_desc);
        let raise_top = lower_bot + top_desc + bot_asc;
        let (top_pieces, top_w) = shape_row(shaper, dot, &top_slices, Some(dot.dots(raise_top)));
        let (bot_pieces, bot_w) = shape_row(shaper, dot, &bot_slices, Some(dot.dots(lower_bot)));
        let block_w = top_w.max(bot_w);
        pieces.extend(top_pieces);
        pieces.push(Piece::Shift(-top_w));
        pieces.extend(bot_pieces);
        pieces.push(Piece::Shift(block_w - bot_w));
    } else {
        let single_slices: Vec<RowSlice> = segments
            .iter()
            .map(|s| (s.props.clone(), s.text.clone(), s.index))
            .collect();
        let (row_pieces, _) = shape_row(shaper, dot, &single_slices, None);
        pieces.extend(row_pieces);
    }
    if let Some((_, close)) = bracket_pair {
        let last = segments.last().unwrap_or(first);
        pieces.extend(bracket_glyphs(
            shaper,
            &last.props,
            close,
            last.index,
            use_east_asia,
        ));
    }
}

#[cfg(test)]
mod tests {
    use f_office_units::Length;

    use super::choose_split;

    fn w(units: i64) -> Length {
        Length::from_units(units * Length::UNITS_PER_POINT)
    }

    #[test]
    fn splits_cjk_odd_and_even_lengths_with_ceil_on_top() {
        for (n, want) in [
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, Some(2)),
            (5, Some(3)),
            (6, Some(3)),
            (7, Some(4)),
            (8, Some(4)),
            (9, Some(5)),
        ] {
            let chars: Vec<char> = "甲乙丙丁戊己庚辛壬".chars().take(n).collect();
            let advs = vec![w(5); n];
            assert_eq!(choose_split(&chars, &advs), want, "n={n}");
        }
    }

    #[test]
    fn keeps_unbroken_latin_and_digits_on_one_row() {
        for s in ["12345", "abcdef", "ABCDEFG", "abcd"] {
            let chars: Vec<char> = s.chars().collect();
            let advs = vec![w(3); chars.len()];
            assert_eq!(choose_split(&chars, &advs), None, "{s}");
        }
    }

    #[test]
    fn splits_mixed_cjk_and_ascii_by_balanced_width() {
        let c1: Vec<char> = "中文123".chars().collect();
        assert_eq!(choose_split(&c1, &[w(5), w(5), w(3), w(3), w(3)]), Some(2));
        let c2: Vec<char> = "甲乙丙12345".chars().collect();
        assert_eq!(
            choose_split(&c2, &[w(5), w(5), w(5), w(3), w(3), w(3), w(3), w(3)]),
            Some(3)
        );
    }
}
