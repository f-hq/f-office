//! The formatting marks of a page (**Formatting mark**): the signs that Word shows for the
//! characters that print nothing, which are spaces, tabs, breaks and the ends of paragraphs and
//! of table cells. They come from the clusters and the ends of the lines of the page's text map,
//! so that each stands where the layout put its character, and the page itself stays as it is.

use f_office::LineTextEnd;

use super::{Cluster, Line, Texts};

/// What a formatting mark stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FormattingMarkKind {
    /// A space, shown as a middle dot.
    Space,
    /// A space that no line breaks at, shown as a degree sign.
    NoBreakSpace,
    /// A tab, shown as an arrow to the right.
    Tab,
    /// A line break, shown as an arrow back to the line's start.
    LineBreak,
    /// A page break.
    PageBreak,
    /// A column break.
    ColumnBreak,
    /// The end of a paragraph, shown as a pilcrow.
    Paragraph,
    /// The end of a table cell, shown as a currency sign.
    Cell,
}

/// A formatting mark on a page, in points of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FormattingMark {
    /// What it stands for.
    pub kind: FormattingMarkKind,
    /// The left edge of the room of its character, or where the text before it ends.
    pub left: f64,
    /// The right edge of that room, equal to `left` for a character that takes none.
    pub right: f64,
    /// The baseline of its line.
    pub baseline: f64,
    /// The size of its sign, about the font size of its line.
    pub size: f64,
}

/// The size of a font for a depth of 1 below the baseline, as in the common text fonts.
const SIZE_OF_DEPTH: f64 = 4.0;

/// The size of a font for a height of 1 from the baseline to the line's top, without the space
/// that the line spacing adds.
const SIZE_OF_ASCENT: f64 = 1.1;

impl FormattingMarkKind {
    /// The mark of the character `ch`; none for one that prints.
    const fn of(ch: char) -> Option<Self> {
        match ch {
            ' ' => Some(Self::Space),
            '\u{a0}' | '\u{202f}' => Some(Self::NoBreakSpace),
            '\t' => Some(Self::Tab),
            _ => None,
        }
    }

    /// The mark of the end `end` of a line; none for a line that the next one goes on.
    const fn of_end(end: LineTextEnd) -> Option<Self> {
        match end {
            LineTextEnd::Wrap => None,
            LineTextEnd::LineBreak => Some(Self::LineBreak),
            LineTextEnd::PageBreak => Some(Self::PageBreak),
            LineTextEnd::ColumnBreak => Some(Self::ColumnBreak),
            LineTextEnd::Paragraph => Some(Self::Paragraph),
            LineTextEnd::Cell => Some(Self::Cell),
        }
    }
}

impl Line {
    /// The mark `kind` over the stretch from `left` to `right` of the line.
    fn mark(&self, kind: FormattingMarkKind, (left, right): (f64, f64)) -> FormattingMark {
        let (ascent, depth) = (self.baseline - self.top, self.bottom - self.baseline);
        let on_page = |x| {
            self.turn.map_or((x, self.baseline), |turn| {
                turn.page_point((x, self.baseline))
            })
        };
        let ((left, baseline), (right, _)) = (on_page(left), on_page(right));
        FormattingMark {
            kind,
            left: left.min(right),
            right: left.max(right),
            baseline,
            size: (depth * SIZE_OF_DEPTH).min(ascent * SIZE_OF_ASCENT),
        }
    }

    /// Where the text of the line ends: at its right edge, or its left edge for a paragraph
    /// that runs from right to left.
    fn end_edge(&self) -> f64 {
        let (left, right) = self.span();
        let last = self.clusters.iter().max_by_key(|cluster| cluster.end);
        if last.is_some_and(|cluster| cluster.right_to_left) {
            left
        } else {
            right
        }
    }
}

impl Texts {
    /// The formatting marks of `page` in the order of its lines: none for a page whose text map
    /// the viewer lacks.
    pub(crate) fn formatting_marks(&self, page: usize) -> Vec<FormattingMark> {
        let mut marks = Vec::new();
        for line in self.lines(page) {
            let text = self.paragraph_text(line.story, line.paragraph);
            let sign = |cluster: &Cluster| {
                let shown = text.get(cluster.start as usize..cluster.end as usize)?;
                let kind = FormattingMarkKind::of(shown.chars().next()?)?;
                Some(line.mark(kind, (cluster.left, cluster.right)))
            };
            marks.extend(line.clusters.iter().filter_map(sign));
            let edge = line.end_edge();
            marks.extend(
                FormattingMarkKind::of_end(line.ends).map(|end| line.mark(end, (edge, edge))),
            );
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use f_office::{LineTextEnd, TextStory};

    use super::FormattingMarkKind::{Cell, LineBreak, NoBreakSpace, Paragraph, Space, Tab};
    use crate::text::Texts;
    use crate::text::tests::{chars, line, paragraph};

    /// The marks of a page whose only line shows `text` from 72 points, 5 points a character,
    /// and ends as `ends` says: each kind with its left and right edges.
    fn marks(text: &str, ends: LineTextEnd) -> Vec<(super::FormattingMarkKind, f64, f64)> {
        let mut texts = Texts::new(1);
        texts.set_story(TextStory::Body, vec![paragraph(text)]);
        let shown = line(
            (TextStory::Body, 0),
            &chars(text, 0, text.len()),
            (72, 100),
            ends,
        );
        texts.set_page(0, &[shown]);
        texts
            .formatting_marks(0)
            .into_iter()
            .map(|mark| {
                // The line's baseline lies 8 points below its top, and 2 above its bottom.
                assert!((mark.baseline - 108.0).abs() < 1e-9);
                assert!((mark.size - 8.0).abs() < 1e-9);
                (mark.kind, mark.left, mark.right)
            })
            .collect()
    }

    #[test]
    fn marks_each_character_that_prints_nothing_and_the_end_of_the_line() {
        assert_eq!(
            marks("a b\t\u{a0}", LineTextEnd::Paragraph),
            [
                (Space, 77.0, 82.0),
                (Tab, 87.0, 92.0),
                (NoBreakSpace, 92.0, 97.0),
                (Paragraph, 97.0, 97.0),
            ]
        );
        assert_eq!(marks("ab", LineTextEnd::Wrap), []);
        assert_eq!(marks("", LineTextEnd::Cell), [(Cell, 72.0, 72.0)]);
        assert_eq!(
            marks("ab", LineTextEnd::LineBreak),
            [(LineBreak, 82.0, 82.0)]
        );
    }

    #[test]
    fn a_page_without_its_text_has_no_marks() {
        assert!(Texts::new(1).formatting_marks(0).is_empty());
    }
}
