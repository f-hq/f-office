//! `PAGE` fields of a body paragraph whose lines go to the next page: each shows the number of the
//! page on which its own line stands, and the lines break at the width of that number.
//!
//! A paragraph is measured before the pages of its lines are known, with the number of the page on
//! which it starts. Where a later line starts a page, the paragraph is measured again there, and its
//! lines break again from that line on. The lines before it keep the number of their page.

use super::{Narrowed, break_again};
use crate::body::{Content, Paragraph};
use crate::layout::Layout;
use crate::layout::Resolved;
use crate::lines::{Frame, Line, Piece};
use crate::props::ParaProps;

/// The number that the `PAGE` fields of a paragraph show from its current line on.
pub(super) struct PageFields {
    /// The page that they were measured on.
    page: usize,
    /// The number as they show it.
    text: String,
    /// The numbers that the fields of the lines on earlier pages show.
    earlier: Vec<String>,
}

impl Layout<'_> {
    /// The number that the `PAGE` fields of `paragraph` were measured with, or `None` when it holds
    /// none or stands in another story than the body, whose fields know their page.
    pub(super) fn page_fields(&self, paragraph: &Paragraph) -> Option<PageFields> {
        let shown = |content: &Content| matches!(content, Content::PageNumber);
        let holds = self.story.is_none()
            && paragraph
                .runs
                .iter()
                .any(|run| run.content.iter().any(shown));
        holds.then(|| PageFields {
            page: self.text_page(),
            text: self.page_text(&Content::PageNumber),
            earlier: Vec::new(),
        })
    }

    /// Moves the rest of a cell whose row splits to the next page before its line `line` is measured
    /// again, where the line has no room on this one.
    pub(super) fn carry_before_page_field(
        &mut self,
        fields: Option<&PageFields>,
        line: Option<&Line>,
        (props, mark, last): (&ParaProps, Option<crate::text::FaceIndex>, bool),
    ) {
        let Some(line) = line.filter(|_| fields.is_some() && self.filled_part().is_some()) else {
            return;
        };
        let size = self.line_box_of(line, (mark, last), props);
        let after = self.kept_after(props, last);
        self.carry_line_without_room(line, &size, after);
    }

    /// Measures `paragraph` again when the line at `index` stands on another page than the one that
    /// its `PAGE` fields were measured on, and breaks its lines again from that line on. Gives
    /// whether it did.
    pub(super) fn renew_page_fields(
        &mut self,
        fields: &mut Option<PageFields>,
        (paragraph, resolved): (&Paragraph, &Resolved),
        (lines, pieces, narrow): (&mut Vec<Line>, &mut Vec<Piece>, &mut Narrowed),
        (index, first_line): (usize, usize),
        frame: &Frame,
    ) -> bool {
        let page = self.text_page();
        let Some(fields) = fields.as_mut().filter(|fields| fields.page != page) else {
            return false;
        };
        let text = self.page_text(&Content::PageNumber);
        let shown = std::mem::replace(&mut fields.text, text);
        fields.earlier.push(shown);
        fields.page = page;
        let Some(start) = lines.get(index).map(|line| line.source.start) else {
            return false;
        };
        let renewed = self.pieces_again(paragraph, resolved);
        let head = pieces.get(..start).unwrap_or_default();
        let Some(at) = same_place(head, &renewed, (&fields.earlier, &fields.text)) else {
            return false;
        };
        pieces.truncate(start);
        pieces.extend(renewed.into_iter().skip(at));
        // The slice to break ends with the pieces, whose count can differ from before.
        if let Some(last) = lines.last_mut() {
            last.source.end = pieces.len();
        }
        break_again(lines, pieces, narrow, index, first_line, frame);
        if let Some(rest) = lines.get_mut(index..) {
            self.reset_line_start_sticky_fallback_from(rest, usize::from(index == 0));
        }
        true
    }
}

/// How many pieces of `renewed` hold what the pieces `head` at the start of the paragraph hold, when
/// its `PAGE` fields show `to` there and one of `earlier` in `head`; `None` when the two do not
/// agree.
fn same_place(
    head: &[Piece],
    renewed: &[Piece],
    (earlier, to): (&[String], &str),
) -> Option<usize> {
    let shows = |pieces: &[Piece], at: usize, text: &str| {
        text.chars().enumerate().all(
            |(n, ch)| matches!(pieces.get(at + n), Some(Piece::Glyph(glyph)) if glyph.ch == ch),
        )
    };
    let same = |one: &Piece, other: &Piece| match (one, other) {
        (Piece::Glyph(one), Piece::Glyph(other)) => one.ch == other.ch,
        _ => std::mem::discriminant(one) == std::mem::discriminant(other),
    };
    let (mut old, mut new) = (0, 0);
    while old < head.len() {
        let field = Some(new)
            .filter(|&new| shows(renewed, new, to) && !shows(head, old, to))
            .and_then(|_| earlier.iter().find(|from| shows(head, old, from)));
        if let Some(from) = field {
            old += from.chars().count();
            new += to.chars().count();
        } else if same(head.get(old)?, renewed.get(new)?) {
            old += 1;
            new += 1;
        } else {
            return None;
        }
    }
    Some(new)
}
