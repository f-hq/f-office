//! The characters of a binary Word file's text at which Word starts a text object when it lays
//! the file out: the first character of each character run (`ChpxFkp`) whose sprms are not those
//! of the touching run before it in strictly rising order of their numbers, the first character
//! of each piece of a story after its first, and the first character of each page part that
//! starts a text buffer.
//!
//! A page part is the text of one piece that lies in one page of the `WordDocument` stream. Word
//! gathers the page parts of a story in text buffers in their order, and a part that does not fit
//! in the rest of a buffer starts a new buffer; the caller of [`TextObjects::find`] says which
//! parts start one.

use crate::fib::StoryCounts;
use crate::fkp::ChpxTable;
use crate::piece::{PieceChar, PieceTable};

/// The size of a page of the `WordDocument` stream, in which the stream's page numbers count
/// (`PnFkpChpx`).
const STREAM_PAGE: u32 = 512;

/// The characters after a story's first at which Word starts a text object besides the starts
/// of character runs, in order.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextObjects {
    starts: Vec<u32>,
}

/// One page part: its first character, its length in characters, and whether it starts a piece
/// after the first of its story.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PagePart {
    first: u32,
    characters: u32,
    starts_piece: bool,
}

impl TextObjects {
    /// The starts of the stories of `stories` whose text `pieces` place: `buffer_starts` takes
    /// the lengths in characters of the page parts of one story, in order, and says for each
    /// whether it starts a text buffer.
    pub(crate) fn find(
        pieces: &PieceTable,
        stories: StoryCounts,
        buffer_starts: &dyn Fn(&[usize]) -> Vec<bool>,
    ) -> Self {
        let mut starts = Vec::new();
        for (first, length) in story_ranges(stories) {
            let parts = page_parts(pieces, first, first.saturating_add(length));
            let lengths: Vec<usize> = parts
                .iter()
                .map(|part| usize::try_from(part.characters).unwrap_or(usize::MAX))
                .collect();
            let buffers = buffer_starts(&lengths);
            for (index, part) in parts.iter().enumerate() {
                if part.starts_piece || buffers.get(index).copied().unwrap_or(false) {
                    starts.push(part.first);
                }
            }
        }
        starts.sort_unstable();
        starts.dedup();
        Self { starts }
    }

    /// Whether Word starts a text object at the character `at`, whose character runs `chpx`
    /// gives.
    pub(crate) fn starts_at(&self, chpx: &ChpxTable, at: PieceChar) -> bool {
        chpx.starts_text_object(at.fc) || self.starts.binary_search(&at.cp).is_ok()
    }
}

/// The first character and the length of each story of the text, in the order of the text:
/// the main document, the footnotes, the headers and footers, the comments, the endnotes, and
/// the text boxes of the main document and of the headers and footers.
fn story_ranges(stories: StoryCounts) -> [(u32, u32); 7] {
    [
        (0, stories.text),
        (stories.ftn_base(), stories.ftn),
        (stories.hdd_base(), stories.hdd),
        (stories.atn_base(), stories.atn),
        (stories.edn_base(), stories.edn),
        (stories.txbx_base(), stories.txbx),
        (stories.hdr_txbx_base(), stories.hdr_txbx),
    ]
}

/// The page parts of the characters `first..end` in their order.
fn page_parts(pieces: &PieceTable, first: u32, end: u32) -> Vec<PagePart> {
    let mut parts = Vec::new();
    for piece in &pieces.pieces {
        let from = piece.cp_start.max(first);
        let to = piece.cp_end.min(end);
        if from >= to {
            continue;
        }
        let width = if piece.compressed { 1 } else { 2 };
        let mut at = from;
        while at < to {
            let fc = piece
                .fc_start
                .saturating_add((at - piece.cp_start).saturating_mul(width));
            let page_end = (fc / STREAM_PAGE + 1).saturating_mul(STREAM_PAGE);
            let in_page = (page_end - fc).div_ceil(width).max(1);
            let next = at.saturating_add(in_page).min(to);
            parts.push(PagePart {
                first: at,
                characters: next - at,
                starts_piece: at == piece.cp_start && at > first,
            });
            at = next;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{PagePart, TextObjects, page_parts};
    use crate::fib::StoryCounts;
    use crate::piece::{Piece, PieceTable};

    fn table(pieces: &[(u32, u32, u32, bool)]) -> PieceTable {
        PieceTable {
            prcs: Vec::new(),
            pieces: pieces
                .iter()
                .map(|&(cp_start, cp_end, fc_start, compressed)| Piece {
                    cp_start,
                    cp_end,
                    fc_start,
                    compressed,
                    prm: 0,
                })
                .collect(),
        }
    }

    fn part(first: u32, characters: u32, starts_piece: bool) -> PagePart {
        PagePart {
            first,
            characters,
            starts_piece,
        }
    }

    #[test]
    fn cuts_each_piece_at_the_pages_of_the_stream() {
        // 8-bit text from 0x680 fills the rest of its page, 384 characters, then whole pages.
        assert_eq!(
            page_parts(&table(&[(0, 1000, 0x680, true)]), 0, 1000),
            [
                part(0, 384, false),
                part(384, 512, false),
                part(896, 104, false)
            ]
        );
        // UTF-16 text holds 256 characters in a page; a second piece starts a part of its own.
        assert_eq!(
            page_parts(
                &table(&[(0, 300, 0x800, true), (300, 600, 0x1100, false)]),
                0,
                600
            ),
            [
                part(0, 300, false),
                part(300, 128, true),
                part(428, 172, false)
            ]
        );
    }

    #[test]
    fn starts_objects_at_the_pieces_and_the_parts_that_start_buffers() {
        let pieces = table(&[(0, 700, 0x800, true), (700, 1500, 0x1000, false)]);
        let stories = StoryCounts {
            text: 1500,
            ..StoryCounts::default()
        };
        // A buffer of 512 characters: the parts are 512, 188, 256, 256, 256 and 32 long.
        let buffers = |lengths: &[usize]| {
            let mut held = 0;
            lengths
                .iter()
                .enumerate()
                .map(|(index, &length)| {
                    let full = index > 0 && held + length > 512;
                    held = if full { length } else { held + length };
                    full
                })
                .collect()
        };
        let objects = TextObjects::find(&pieces, stories, &buffers);
        assert_eq!(objects.starts, [512, 700, 956, 1468]);
    }
}
