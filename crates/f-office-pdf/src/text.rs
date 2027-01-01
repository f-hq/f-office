//! Grouping of display-list glyphs for PDF text positioning and direction-aware per-glyph
//! `/ToUnicode` text assignment for multi-glyph shaped clusters.

use std::borrow::Cow;

use f_office_fonts::is_combining_mark;
use f_office_paint::{Glyph, GlyphRun};
use f_office_units::Length;

/// The glyphs of a run, as ranges of its glyphs, that stay together as a single text cluster:
/// a glyph with the glyphs after it that show no text or a part of its text, such as the glyphs
/// of one character with its combining marks.
pub(crate) fn positioned_groups(run: &GlyphRun) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::new();
    let mut start = 0;
    let mut text: Option<(u32, u32)> = None;
    for (index, glyph) in run.glyphs.iter().enumerate() {
        let (from, to) = (glyph.text_start, glyph.text_end);
        let joins = match text {
            None => true,
            Some((low, high)) => from == to || (from < high && low < to),
        };
        if joins {
            text = Some(text.map_or((from, to), |(low, high)| (low.min(from), high.max(to))));
        } else {
            groups.push(start..index);
            start = index;
            text = Some((from, to));
        }
    }
    if start < run.glyphs.len() {
        groups.push(start..run.glyphs.len());
    }
    groups
}

/// Distributes `group_text` across the glyphs of one cluster (`shown_slice`, upright coordinates
/// inside `shown_all`) so PDF readers that read `/ToUnicode` directly (without `/ActualText`)
/// recover logical character order for both LTR and RTL multi-glyph clusters.
pub(crate) fn cluster_glyph_texts<'a>(
    group_text: &'a str,
    shown_slice: &[Glyph],
    shown_all: &[Glyph],
) -> Vec<Cow<'a, str>> {
    let count = shown_slice.len();
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![Cow::Borrowed(group_text)];
    }
    if group_text.is_empty() {
        return vec![Cow::Borrowed(""); count];
    }
    let rtl_visual =
        is_rtl_text(group_text) && !glyphs_ordered_right_to_left(shown_slice, shown_all);
    let chars: Vec<(usize, char)> = group_text.char_indices().collect();
    if rtl_visual {
        split_rtl_visual(group_text, &chars, count)
    } else {
        split_ltr(group_text, &chars, count)
    }
}

/// Byte slice of the `index`-th character in `text` given `text.char_indices()`.
fn char_slice<'a>(text: &'a str, chars: &[(usize, char)], index: usize) -> &'a str {
    let Some(&(start, _)) = chars.get(index) else {
        return "";
    };
    let end = chars.get(index + 1).map_or(text.len(), |&(b, _)| b);
    text.get(start..end).unwrap_or("")
}

/// Distributes `text` left-to-right across `count >= 2` glyphs. When `chars.len() >= count`,
/// each of the first `count - 1` glyphs takes one character and the last glyph takes the rest.
/// When `count > chars.len()` (decomposed/split vowels such as Bengali `কো` or Tamil `கொ`),
/// the extra middle glyphs take `" "` (matching Word for Windows) so `ToUnicode`-only extractors
/// never emit raw unmapped CID control codes.
fn split_ltr<'a>(text: &'a str, chars: &[(usize, char)], count: usize) -> Vec<Cow<'a, str>> {
    let mut out = Vec::with_capacity(count);
    if chars.len() >= count {
        for idx in 0..count - 1 {
            out.push(Cow::Borrowed(char_slice(text, chars, idx)));
        }
        let tail = chars
            .get(count - 1)
            .and_then(|&(start, _)| text.get(start..))
            .unwrap_or("");
        out.push(Cow::Borrowed(tail));
    } else {
        let extra = count - chars.len();
        out.push(Cow::Borrowed(char_slice(text, chars, 0)));
        out.extend(std::iter::repeat_n(Cow::Borrowed(" "), extra));
        for idx in 1..chars.len() {
            out.push(Cow::Borrowed(char_slice(text, chars, idx)));
        }
    }
    out
}

/// Distributes `text` right-to-left across `count >= 2` visual left-to-right RTL glyphs so that
/// logical-first characters sit on the rightmost glyph (`count - 1`) and trailing characters sit
/// on the leftmost glyph (`0`). When a leftmost glyph holds multiple trailing characters, they
/// are reversed so visual-to-logical `BiDi` reversal in `ToUnicode`-only readers restores the
/// exact logical sequence.
fn split_rtl_visual<'a>(text: &'a str, chars: &[(usize, char)], count: usize) -> Vec<Cow<'a, str>> {
    if chars.len() >= count {
        let mut out = Vec::with_capacity(count);
        out.push(rtl_tail(text, chars, count));
        for logical in (0..count - 1).rev() {
            out.push(Cow::Borrowed(char_slice(text, chars, logical)));
        }
        return out;
    }
    let extra = count - chars.len();
    let mut out = Vec::with_capacity(count);
    for logical in (1..chars.len()).rev() {
        out.push(Cow::Borrowed(char_slice(text, chars, logical)));
    }
    out.extend(std::iter::repeat_n(Cow::Borrowed(" "), extra));
    out.push(Cow::Borrowed(char_slice(text, chars, 0)));
    out
}

/// Trailing logical characters placed on the leftmost glyph of a visual-LTR RTL cluster (`count <= chars.len()`).
fn rtl_tail<'a>(text: &'a str, chars: &[(usize, char)], count: usize) -> Cow<'a, str> {
    if chars.len() == count {
        Cow::Borrowed(char_slice(text, chars, count - 1))
    } else {
        Cow::Owned(
            chars
                .get(count - 1..)
                .unwrap_or_default()
                .iter()
                .rev()
                .map(|&(_, ch)| ch)
                .collect(),
        )
    }
}

/// Whether `text` is right-to-left (its first strong directional character belongs to an RTL
/// script block, falling back to any RTL-script combining mark when no base character appears).
fn is_rtl_text(text: &str) -> bool {
    let mut any_rtl_mark = false;
    for ch in text.chars() {
        if is_combining_mark(ch) {
            any_rtl_mark |= is_rtl_script_char(ch);
            continue;
        }
        if is_rtl_script_char(ch) {
            return true;
        }
        if ch.is_alphabetic() {
            return false;
        }
    }
    any_rtl_mark
}

/// Whether `ch` lies in a Unicode right-to-left script block (Hebrew, Arabic, Syriac, Thaana,
/// `NKo`, Samaritan, Mandaic, and SMP RTL scripts).
const fn is_rtl_script_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0590}'..='\u{085F}'
            | '\u{0870}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}'
    )
}

/// Whether glyph origins in `shown_slice` (or, when they share one x coordinate such as a base
/// with zero-width marks, across `shown_all`) run strictly right-to-left in array order.
fn glyphs_ordered_right_to_left(shown_slice: &[Glyph], shown_all: &[Glyph]) -> bool {
    let span = |glyphs: &[Glyph]| -> Length {
        match (glyphs.first(), glyphs.last()) {
            (Some(first), Some(last)) => last.x - first.x,
            _ => Length::ZERO,
        }
    };
    let cluster_dx = span(shown_slice);
    if cluster_dx != Length::ZERO {
        return cluster_dx < Length::ZERO;
    }
    span(shown_all) < Length::ZERO
}

#[cfg(test)]
mod tests {
    use super::cluster_glyph_texts;
    use f_office_paint::Glyph;
    use f_office_units::Length;

    fn at_xs(xs: &[i64]) -> Vec<Glyph> {
        xs.iter()
            .map(|&x| Glyph {
                id: 1,
                x: Length::from_units(x),
                y: Length::ZERO,
                text_start: 0,
                text_end: 0,
            })
            .collect()
    }

    #[test]
    fn splits_ltr_indic_and_latin_clusters_in_logical_order() {
        let g2 = at_xs(&[100, 200]);
        let g3 = at_xs(&[100, 200, 300]);
        let cases: [(&str, &[Glyph], &[&str]); 8] = [
            ("ਕਿ", &g2, &["ਕ", "ਿ"]),
            ("कि", &g2, &["क", "ि"]),
            ("स्त्रि", &g2, &["स", "्त्रि"]),
            ("ਪ੍ਰਿ", &g3, &["ਪ", "੍", "ਰਿ"]),
            ("কো", &g3, &["ক", " ", "ো"]),
            ("கொ", &g3, &["க", " ", "ொ"]),
            ("e\u{0301}", &g2, &["e", "\u{0301}"]),
            ("", &g2, &["", ""]),
        ];
        for (text, glyphs, want) in cases {
            assert_eq!(cluster_glyph_texts(text, glyphs, glyphs), want, "{text}");
        }
    }

    #[test]
    fn splits_rtl_clusters_direction_aware_for_visual_and_logical_runs() {
        type RtlCase<'a> = (&'a str, &'a [Glyph], &'a [Glyph], &'a [&'a str]);
        let vis2 = at_xs(&[100, 100]);
        let vis3 = at_xs(&[100, 100, 100]);
        let vis_run = at_xs(&[100, 200, 300]);
        let log2 = at_xs(&[200, 100]);
        let cases: [RtlCase<'_>; 7] = [
            (
                "\u{0628}\u{064e}",
                &vis2,
                &vis_run,
                &["\u{064e}", "\u{0628}"],
            ),
            (
                "\u{0628}\u{0651}\u{064e}",
                &vis3,
                &vis_run,
                &["\u{064e}", "\u{0651}", "\u{0628}"],
            ),
            (
                "\u{0628}\u{0651}\u{064e}",
                &vis2,
                &vis_run,
                &["\u{064e}\u{0651}", "\u{0628}"],
            ),
            (
                "\u{0644}\u{064e}\u{0627}",
                &vis2,
                &vis_run,
                &["\u{0627}\u{064e}", "\u{0644}"],
            ),
            (
                "\u{05e9}\u{05b8}\u{05c1}",
                &vis2,
                &vis_run,
                &["\u{05c1}\u{05b8}", "\u{05e9}"],
            ),
            (
                "\u{0628}\u{064e}",
                &vis3,
                &vis_run,
                &["\u{064e}", " ", "\u{0628}"],
            ),
            ("\u{0628}\u{064e}", &log2, &log2, &["\u{0628}", "\u{064e}"]),
        ];
        for (text, slice, all, want) in cases {
            assert_eq!(cluster_glyph_texts(text, slice, all), want, "{text}");
        }
    }
}
