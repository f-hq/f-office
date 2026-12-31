//! Where the text that the layout shows of a paragraph meets the text of the paragraph's source
//! (**Shown map**), for an editor that takes a place of the pages' text to a position of the
//! document's source and back without a model of its own. The layout names the run whose glyphs
//! each part of the shown text draws (its run spans), the reader the element that each run was
//! read from (its source spans), and the text source map the bytes of each run element in the
//! source's text; the map joins them character by character.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use f_office_xml::{NodeKey, XmlPart};

use crate::body::NoteMark;
use crate::source_span::ParagraphSpans;
use crate::text::capitals::Casing;
use crate::text::{OBJECT_REPLACEMENT, invisible_kind};
use crate::text_blocks::AddressStep;
use crate::text_map::ParagraphHead;
use crate::text_source::{Affinity, NOTE_MARKS};
use crate::transaction::{EditPosition, SourceDocument};

#[cfg(test)]
mod tests;

/// The map between the text that the layout shows of a paragraph, its list label first and then
/// the text of the paragraphs before it that run on into it over their hidden marks, and
/// the text of the paragraph in the source (**Shown map**), which holds the text of the
/// paragraphs whose deleted marks joined them to it before its own.
///
/// A character that the layout shows as the source holds it, or as its capital where the run
/// shows capitals, meets that character, as an object in its text line meets its own object
/// replacement character and the number of a note's mark, all of it, that of the mark. A character of the source that the layout's text leaves out, such as
/// a soft hyphen, a break that the text does not show, an object for which the layout places no
/// object, an invisible formatting character or the text of a hidden run, meets no shown
/// character. A shown character that no character of the source gives, such as a list label, a
/// symbol or the value of a field that the layout computes, takes no source text
/// and lies where it stands in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShownMap {
    /// The paragraph's own element (`w:p`).
    paragraph: NodeKey,
    /// The bytes at the start of the shown text that its list label and the text of its run-on
    /// leads show, which are no text of the paragraph.
    label: u32,
    /// The stretches of the shown text past the label with the stretch of the paragraph's text
    /// that each shows, in the order of both texts.
    stretches: Vec<Stretch>,
}

/// A stretch of the shown text and the stretch of the source's text that it shows, each as a
/// start and an end in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    shown: (u32, u32),
    source: (usize, usize),
    /// Whether the shown bytes are the source's bytes, one for one.
    same: bool,
}

impl ShownMap {
    /// The paragraph's own element (`w:p`).
    #[must_use]
    pub const fn paragraph(&self) -> NodeKey {
        self.paragraph
    }

    /// The position of the source at the byte `shown` of the shown text, on the side
    /// `affinity`: in the list label and in the text of a run-on lead, the start of the source's
    /// text; inside a shown character
    /// that its source character gives as more than one, such as a capital of two letters, the
    /// place after that source character; where two stretches of the source meet, such as
    /// before and after the text of a hidden run, the end of the earlier for
    /// [`Affinity::Before`] and the start of the later for [`Affinity::After`].
    #[must_use]
    pub fn edit_position(&self, shown: u32, affinity: Affinity) -> EditPosition {
        EditPosition::new(self.paragraph, self.source_at(shown, affinity), affinity)
    }

    /// The byte of the shown text at the position `at` of the source: past the list label and the
    /// text of the run-on leads;
    /// inside a stretch of the source that the layout shows otherwise, such as a letter shown as
    /// two capitals, the place before it, and at its end on the side before, the place after
    /// it; in text that the layout leaves out, the place where
    /// the shown text goes on; where a shown character without source text stands, before it
    /// for [`Affinity::Before`] and after it for [`Affinity::After`], or before it on the side
    /// after too when text that the layout leaves out follows that place, as the guide text of
    /// a phonetic guide follows its base while the next guide's text waits in the source: the
    /// place after the shown character then lies past that text, and the place before it is the
    /// one that the side after of its start gives ([`Self::edit_position`]). None for a position
    /// of another paragraph.
    #[must_use]
    pub fn shown_offset(&self, at: EditPosition) -> Option<u32> {
        if at.paragraph != self.paragraph {
            return None;
        }
        let shown = match at.affinity {
            Affinity::After => self.shown_after(at.offset),
            Affinity::Before => self.shown_before(at.offset),
        };
        Some(shown.max(self.label))
    }

    /// The byte of the shown text at the byte `source` of the paragraph's text on the side after
    /// it, as [`Self::shown_offset`] gives it, before the list label is counted.
    fn shown_after(&self, source: usize) -> u32 {
        let index = self
            .stretches
            .partition_point(|stretch| stretch.source.0 <= source);
        match index
            .checked_sub(1)
            .and_then(|index| self.stretches.get(index))
        {
            None => self.stretches.first().map_or(self.label, |s| s.shown.0),
            Some(stretch) if source < stretch.source.1 => stretch.shown_at(source),
            Some(stretch) if stretch.source == (source, source) && index < self.stretches.len() => {
                stretch.shown.0
            }
            Some(stretch) => stretch.shown.1,
        }
    }

    /// The byte of the shown text at the byte `source` of the paragraph's text on the side before
    /// it, as [`Self::shown_offset`] gives it, before the list label is counted.
    fn shown_before(&self, source: usize) -> u32 {
        let index = self
            .stretches
            .partition_point(|stretch| stretch.source.1 < source);
        match self.stretches.get(index) {
            None => self.stretches.last().map_or(self.label, |s| s.shown.1),
            Some(stretch) if source > stretch.source.0 && source == stretch.source.1 => {
                stretch.shown.1
            }
            Some(stretch) if source > stretch.source.0 => stretch.shown_at(source),
            Some(stretch) => stretch.shown.0,
        }
    }

    /// The byte of the paragraph's text at the byte `shown` of the shown text, on the side
    /// `affinity` (see [`Self::edit_position`]).
    fn source_at(&self, shown: u32, affinity: Affinity) -> usize {
        if shown < self.label || (shown == self.label && affinity == Affinity::Before) {
            return 0;
        }
        let index = self
            .stretches
            .partition_point(|stretch| stretch.shown.0 <= shown);
        let Some(stretch) = index
            .checked_sub(1)
            .and_then(|index| self.stretches.get(index))
        else {
            return 0;
        };
        let before = index
            .checked_sub(2)
            .and_then(|index| self.stretches.get(index));
        match before {
            Some(before) if shown == stretch.shown.0 && affinity == Affinity::Before => {
                before.source.1
            }
            _ if shown >= stretch.shown.1 => stretch.source.1,
            _ if stretch.same => stretch.source.0 + (shown - stretch.shown.0) as usize,
            _ if shown == stretch.shown.0 => stretch.source.0,
            _ => stretch.source.1,
        }
    }
}

impl Stretch {
    /// The byte of the shown text at the byte `source` of the source's text, which the stretch
    /// holds: the same place in a stretch of the same bytes, and else the stretch's start.
    fn shown_at(self, source: usize) -> u32 {
        if self.same {
            let inside = u32::try_from(source.saturating_sub(self.source.0)).unwrap_or(u32::MAX);
            self.shown.0.saturating_add(inside).min(self.shown.1)
        } else {
            self.shown.0
        }
    }
}

impl SourceDocument {
    /// The element (`w:p`) of the current version that the paragraph of the layout's text of
    /// a story with the head `head` lays out: the paragraph whose step its address is. None for
    /// one that F-Office made itself, and for one of a header, a footer or a note of a layout
    /// that the source's own engine did not make.
    #[must_use]
    pub fn source_paragraph(&self, head: &ParagraphHead) -> Option<NodeKey> {
        self.spans_of(head).map(|(_, paragraph, _)| paragraph)
    }

    /// The spans of the paragraph with the head `head`, its element and the part that holds it.
    fn spans_of<'h>(
        &self,
        head: &'h ParagraphHead,
    ) -> Option<(&'h ParagraphSpans, NodeKey, &XmlPart)> {
        let spans = head.source_spans.as_deref()?;
        if let Some(key) = spans.paragraph.bound() {
            return Some((spans, key, self.part_of(key)));
        }
        let main = main_spans(head)?;
        Some((main, main.paragraph.key(self.main())?, self.main()))
    }

    /// The map between `shown`, the text that the layout shows of the paragraph of a story
    /// with the head `head` ([`crate::StoryParagraph::text`]), and the text of that paragraph in
    /// the current version ([`Self::text`]). None for a paragraph that
    /// [`Self::source_paragraph`] names no element of, for an element that is no paragraph of
    /// the text, and for a text that the head's run spans do not fit.
    #[must_use]
    pub fn shown_map(&self, head: &ParagraphHead, shown: &str) -> Option<ShownMap> {
        let (spans, paragraph, part) = self.spans_of(head)?;
        let source = SourceText::of(self, paragraph)?;
        let runs: Vec<Option<NodeKey>> = spans.runs.iter().map(|run| run.key(part)).collect();
        let len = u32::try_from(shown.len()).ok()?;
        // The text of the run-on leads has no run of the paragraph, as its label has none.
        let spans = head.run_spans.iter();
        let label = spans
            .take_while(|span| span.run.is_none())
            .map(|span| span.end)
            .fold(head.label_len, u32::max)
            .min(len);
        let fits = |at: u32| shown.is_char_boundary(at as usize);
        if !fits(label)
            || head
                .run_spans
                .iter()
                .any(|span| span.end > len || !fits(span.start) || !fits(span.end))
        {
            return None;
        }
        let mut join = Join {
            shown,
            source: &source,
            at: 0,
            cursors: HashMap::new(),
            shown_runs: head
                .run_spans
                .iter()
                .filter_map(|span| runs.get(span.run? as usize).copied().flatten())
                .collect(),
            stretches: Vec::new(),
        };
        let mut from = label;
        for span in &head.run_spans {
            let Some(run) = span.run else {
                continue;
            };
            let (start, end) = (span.start.max(from), span.end);
            if end <= start {
                continue;
            }
            join.gap(from, start);
            join.span((start, end), runs.get(run as usize).copied().flatten());
            from = end;
        }
        join.gap(from, len);
        Some(ShownMap {
            paragraph,
            label,
            stretches: join.stretches,
        })
    }
}

/// The source spans of the paragraph with the head `head` when the main part holds it: when
/// its address starts in the body.
fn main_spans(head: &ParagraphHead) -> Option<&ParagraphSpans> {
    let first = head.address.as_ref()?.steps().first()?;
    if !matches!(first, AddressStep::Paragraph(_) | AddressStep::Table(_)) {
        return None;
    }
    head.source_spans.as_deref()
}

/// The text of a paragraph of the source, with the bytes of the text of each run element.
struct SourceText {
    text: String,
    /// The bytes of `text` that each run element (`w:r`) holds, in order.
    runs: HashMap<NodeKey, Vec<Range<usize>>>,
    /// The run element of each stretch of `text` that one holds, in order.
    owners: Vec<(Range<usize>, NodeKey)>,
    /// The bytes of `text` at which the mark of a note stands whose number the layout shows.
    note_marks: BTreeSet<usize>,
}

impl SourceText {
    /// The text of the paragraph `paragraph` of the current version of `source`; none for an
    /// element that is no paragraph of the text.
    fn of(source: &SourceDocument, paragraph: NodeKey) -> Option<Self> {
        let part = source.part_of(paragraph);
        let map = source.text(paragraph).ok()?;
        let walk = map.walk();
        let texts: HashSet<NodeKey> = walk.pieces.iter().map(|piece| piece.node).collect();
        let mut owners: Vec<(Range<usize>, NodeKey)> = walk
            .pieces
            .iter()
            .filter_map(|piece| Some((piece.start..piece.end(), piece.run?)))
            .collect();
        // A tab or a break of its own stands in its run; a tab in the text of a `w:t` is in that
        // text's piece already.
        owners.extend(
            walk.stops
                .iter()
                .filter(|stop| stop.width > 0 && !texts.contains(&stop.node))
                .filter_map(|stop| {
                    let run = part
                        .parent(stop.node)
                        .filter(|&run| part.is(run, crate::ns::W, "r"))?;
                    Some((stop.at..stop.at + stop.width, run))
                }),
        );
        owners.sort_by_key(|(range, _)| range.start);
        let note_marks = walk
            .stops
            .iter()
            .filter(|stop| shows_note_number(part, stop.node))
            .map(|stop| stop.at)
            .collect();
        let mut runs: HashMap<NodeKey, Vec<Range<usize>>> = HashMap::new();
        for (range, run) in &owners {
            runs.entry(*run).or_default().push(range.clone());
        }
        Some(Self {
            text: map.text().to_owned(),
            runs,
            owners,
            note_marks,
        })
    }

    /// The character at the byte `at`.
    fn char_at(&self, at: usize) -> Option<char> {
        self.text.get(at..)?.chars().next()
    }

    /// The run element that holds the byte `at`, if one does.
    fn owner(&self, at: usize) -> Option<NodeKey> {
        let index = self.owners.partition_point(|(range, _)| range.start <= at);
        let (range, run) = self.owners.get(index.checked_sub(1)?)?;
        range.contains(&at).then_some(*run)
    }

    /// The first character of the text of the run element whose bytes are `ranges` at or after
    /// the byte `from`, with its byte.
    fn run_char(&self, ranges: &[Range<usize>], from: usize) -> Option<(usize, char)> {
        let range = ranges.iter().find(|range| range.end > from)?;
        let at = from.max(range.start);
        Some((at, self.char_at(at)?))
    }
}

/// The join of a shown text with its source's text, from the start of both.
struct Join<'j> {
    shown: &'j str,
    source: &'j SourceText,
    /// The byte of the source's text after the last that a stretch took.
    at: usize,
    /// For each run element, the byte of its text after the last that a stretch took.
    cursors: HashMap<NodeKey, usize>,
    /// The run elements whose glyphs some run span of the shown text holds.
    shown_runs: HashSet<NodeKey>,
    stretches: Vec<Stretch>,
}

impl Join<'_> {
    /// Joins the shown bytes `start` to `end`, a run span of the run read from the element
    /// `run`, with that element's text.
    fn span(&mut self, (start, end): (u32, u32), run: Option<NodeKey>) {
        let Some((run, ranges)) = run.and_then(|run| Some((run, self.source.runs.get(&run)?)))
        else {
            self.push((start, end), (self.at, self.at), false);
            return;
        };
        let mut from = self.cursors.get(&run).copied().unwrap_or(0).max(self.at);
        let mut shown = start;
        while shown < end {
            let Some(ch) = self.shown_char(shown) else {
                break;
            };
            let len = char_len(ch);
            let Some((at, source)) = self.source.run_char(ranges, from) else {
                self.push((shown, end), (from, from), false);
                break;
            };
            from = at;
            let source_len = source.len_utf8();
            if source == ch {
                self.push((shown, shown + len), (at, at + source_len), true);
                (shown, from) = (shown + len, at + source_len);
            } else if let Some(capital) = self.capital(source, shown) {
                self.push((shown, shown + capital), (at, at + source_len), false);
                (shown, from) = (shown + capital, at + source_len);
            } else if crate::text::shows_as_transcoded(source, ch) {
                self.push((shown, shown + len), (at, at + source_len), false);
                (shown, from) = (shown + len, at + source_len);
            } else if self.source.note_marks.contains(&at) {
                let rest = at + source_len;
                let number_end = self.note_number_end((shown, end), (ranges, rest));
                self.push((shown, number_end), (at, rest), false);
                (shown, from) = (number_end, rest);
            } else if vanishes(source) {
                from = at + source_len;
            } else {
                self.push((shown, shown + len), (at, at), false);
                shown += len;
            }
        }
        self.cursors.insert(run, from);
        self.at = self.at.max(from);
    }

    /// The end of the number of a note's mark that starts the shown bytes `start` to `end` of a run
    /// span: where the text of the run after the mark, from the byte `from` of the source in the
    /// run's bytes `ranges`, goes on in them, or their end when it does not.
    fn note_number_end(
        &self,
        (start, end): (u32, u32),
        (ranges, from): (&[Range<usize>], usize),
    ) -> u32 {
        self.shown
            .get(start as usize..end as usize)
            .into_iter()
            .flat_map(str::char_indices)
            .skip(1)
            .filter_map(|(at, _)| Some(start + u32::try_from(at).ok()?))
            .find(|&at| self.goes_on((at, end), (ranges, from)))
            .unwrap_or(end)
    }

    /// Whether the shown bytes `shown` to `end` show the text of a run from the byte `from` of
    /// the source on, in the run's bytes `ranges`, up to their end.
    fn goes_on(
        &self,
        (mut shown, end): (u32, u32),
        (ranges, mut from): (&[Range<usize>], usize),
    ) -> bool {
        while shown < end {
            let (Some(ch), Some((at, source))) =
                (self.shown_char(shown), self.source.run_char(ranges, from))
            else {
                return false;
            };
            if source == ch
                || self.capital(source, shown).is_some()
                || crate::text::shows_as_transcoded(source, ch)
            {
                shown += char_len(ch);
            } else if !vanishes(source) {
                return false;
            }
            from = at + source.len_utf8();
        }
        true
    }

    /// Joins the shown bytes `start` to `end`, which no run span holds, with the source's text
    /// where the join stands: a character that the source holds there, past text that the
    /// layout leaves out, meets it; another takes no source text. A character of the source
    /// that the rest of the bytes shows is not left out, such as the line end of a break after
    /// a picture, which takes no source text.
    fn gap(&mut self, start: u32, end: u32) {
        let mut shown = start;
        while shown < end {
            let Some(ch) = self.shown_char(shown) else {
                break;
            };
            let len = char_len(ch);
            match self.source.char_at(self.at) {
                Some(source) if source == ch => {
                    self.push(
                        (shown, shown + len),
                        (self.at, self.at + ch.len_utf8()),
                        true,
                    );
                    self.at += ch.len_utf8();
                    shown += len;
                }
                Some(source)
                    if self.left_out(source) && !self.shows(source, (shown + len, end)) =>
                {
                    self.at += source.len_utf8();
                }
                _ => {
                    self.push((shown, shown + len), (self.at, self.at), false);
                    shown += len;
                }
            }
        }
    }

    /// Whether the shown bytes `start` to `end` hold the character `source`.
    fn shows(&self, source: char, (start, end): (u32, u32)) -> bool {
        self.shown
            .get(start as usize..end as usize)
            .is_some_and(|rest| rest.contains(source))
    }

    /// Whether the layout's text leaves out the character `source` at the join's place: a
    /// character that vanishes, or one of a run whose glyphs no run span holds.
    fn left_out(&self, source: char) -> bool {
        vanishes(source)
            || self
                .source
                .owner(self.at)
                .is_some_and(|run| !self.shown_runs.contains(&run))
    }

    /// The shown character at the byte `at`.
    fn shown_char(&self, at: u32) -> Option<char> {
        self.shown.get(at as usize..)?.chars().next()
    }

    /// The bytes of the shown character at `at`, when it is the capital of `source` in some
    /// language and differs from `source`.
    fn capital(&self, source: char, at: u32) -> Option<u32> {
        let shown = self.shown_char(at)?;
        let capital = Casing::ALL
            .iter()
            .any(|casing| casing.capital(source) == shown);
        (capital && shown != source).then(|| char_len(shown))
    }

    /// Adds the shown bytes `shown` with the source's bytes `source`, which are the same bytes
    /// when `same`; onto the last stretch when both are the same bytes and follow it.
    fn push(&mut self, shown: (u32, u32), source: (usize, usize), same: bool) {
        if shown.1 <= shown.0 {
            return;
        }
        if let Some(last) = self.stretches.last_mut()
            && same
            && last.same
            && last.shown.1 == shown.0
            && last.source.1 == source.0
        {
            last.shown.1 = shown.1;
            last.source.1 = source.1;
            return;
        }
        self.stretches.push(Stretch {
            shown,
            source,
            same,
        });
    }
}

/// Whether `node` of `part` is the mark of a note that shows the note's number: the note's own
/// mark, or a reference to it without a mark of its own (`w:customMarkFollows`).
fn shows_note_number(part: &XmlPart, node: NodeKey) -> bool {
    NOTE_MARKS
        .iter()
        .any(|name| part.is(node, crate::ns::W, name))
        && NoteMark::read(part, node) == NoteMark::Number
}

/// Whether the layout's text may leave out the source's character `ch`: a soft hyphen, which
/// shows only as the hyphen of a line that breaks at it; a line end, for a break that the text
/// does not show; an object, which the text shows only where the layout places an object for
/// it; and an invisible formatting character.
fn vanishes(ch: char) -> bool {
    matches!(ch, '\u{00AD}' | '\n' | OBJECT_REPLACEMENT) || invisible_kind(ch).is_some()
}

/// The bytes of `ch` in UTF-8. A character takes at most four bytes, so the conversion cannot
/// fail.
fn char_len(ch: char) -> u32 {
    u32::try_from(ch.len_utf8()).unwrap_or(u32::MAX)
}
