//! Plain last rows: a table's last row on its page whose cells draw a single solid line of the
//! color `auto` on each of their sides and name no diagonal line, below a row of the same cell
//! edges and vertical lines or below none on its page. On a target that rounds their width to
//! the nearest dot (`PlainRowClosing::NearestWidth`), the line that closes the table below such
//! a row starts that rounded width above its end, which for a width half a dot or more past its
//! whole dots is one dot above the line's place below every other row.

use super::super::{MergeAbove, Slot};
use super::has_shadow_or_space;
use crate::layout::{Layout, decisions};
use crate::props::{Border, BorderStyle, Color, LineStyle};

impl Layout<'_> {
    /// Whether the table's last row of `slots` is a plain last row, below the row `above` that
    /// meets it on its page, or below none there, on a target that places the line that closes
    /// the table below such a row by its width rounded to the nearest dot.
    pub(in crate::layout::table) fn plain_last_row(
        &self,
        slots: &[Slot],
        above: Option<&[Slot]>,
    ) -> bool {
        decisions::plain_row_closing_rounds(&self.context.quirks)
            && !slots.is_empty()
            && slots.iter().all(plain_cell)
            && above.is_none_or(|above| repeats(above, slots))
    }
}

/// Whether the cell of `slot` draws a single solid line of the color `auto` on each of its
/// sides, the top of a cell that continues a merged region from the row above on its page
/// aside, and names no diagonal line, not even one that draws none.
fn plain_cell(slot: &Slot) -> bool {
    let sides = &slot.borders;
    let top = slot.merge_above == MergeAbove::Joined || sides.top.is_some_and(plain_line);
    slot.gaps.is_none()
        && !slot.diagonals.named
        && top
        && [sides.left, sides.bottom, sides.right]
            .into_iter()
            .all(|side| side.is_some_and(plain_line))
}

/// Whether `border` is one solid line of the color `auto`, without shadow or space.
fn plain_line(border: Border) -> bool {
    border.color == Color::Auto
        && border.style() == BorderStyle::Lines(LineStyle::Single)
        && border.piece.is_none()
        && !has_shadow_or_space(border)
}

/// Whether the row of `below` repeats the row of `above`: its cells have the same edges across,
/// and the same lines on their left and right sides.
fn repeats(above: &[Slot], below: &[Slot]) -> bool {
    above.len() == below.len()
        && above.iter().zip(below).all(|(upper, lower)| {
            (upper.left, upper.right) == (lower.left, lower.right)
                && upper.borders.left == lower.borders.left
                && upper.borders.right == lower.borders.right
        })
}
