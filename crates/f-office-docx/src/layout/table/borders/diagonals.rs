//! Table cell diagonal borders (`w:tl2br` and `w:tr2bl`).
//!
//! Each cell diagonal connects the inner corners of the cell's border box: from top-left to
//! bottom-right for `w:tl2br` and from top-right to bottom-left for `w:tr2bl`, painted after the
//! cell's shading, text, and surrounding borders (`tl2br` before `tr2bl`). Visually merged
//! regions (`w:vMerge`) draw the starting cell's diagonals across the full merged region and
//! ignore diagonals set on continuation cells. Under `w:bidiVisual`, `tl2br` and `tr2bl` keep
//! their visual directions rather than mirroring.
//!
//! Word draws dashed diagonals with a fixed cosmetic stroke width
//! (`params::DIAGONAL_DASH_WIDTH_EMU`) regardless of `w:sz`, `double` diagonals as a solid stroke
//! three times the snapped line width (`params::DOUBLE_BORDER_PARTS`), and all other solid or
//! compound styles as a single stroke at the snapped line width.

use f_office_paint::stroke::{self, StrokeCap};
use f_office_paint::{FillRule, Group, GroupPlaces, Item, Opacity, PathCommand, PathItem, Point};
use f_office_units::{Edges, Length};

use super::super::merges::Open;
use super::super::{Diagonals, MergeAbove, Shape, Slot};
use super::{CellSide, LinePart, RowTop, ShadedBox, has_shadow_or_space};
use crate::grid::LineRounding;
use crate::layout::paragraph::box_corners::Band;
use crate::layout::{Layout, decisions};
use crate::params;
use crate::props::{Border, BorderStyle, DashStyle, LineStyle};

/// What a cell's diagonal border ends against below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::layout::table) enum DiagonalFoot {
    /// The cell's own bottom line, which its row draws below it: in the table's last row, above
    /// cell spacing, or where no cell below closes the cell.
    OwnLine,
    /// The line between the row and the next one, which the next row draws at its top.
    NextRow,
    /// The row's end, below a vertically merged region or a part of a row that goes on to the
    /// next page.
    RowEnd,
}

impl Layout<'_> {
    /// The device-snapped `(left, right)` inner horizontal edges of `slot`'s cell border box,
    /// handling spaced tables, borderless cells, and right-to-left (`w:bidiVisual`) tables.
    pub(in crate::layout::table) fn cell_horizontal_inner(&self, slot: &Slot) -> (Length, Length) {
        if let Some(gaps) = slot.gaps {
            let room = self.cell_box_place(slot, gaps, (Length::ZERO, Length::ZERO));
            let own_differs = slot.box_lines != slot.borders;
            let place = if own_differs {
                self.drawn_box(slot, gaps, Length::ZERO, &room)
            } else {
                room
            };
            let b = Self::shaded_box(&slot.box_lines, ShadedBox::Cell);
            let snapped = place.snapped(&self.device);
            let bands = self.cell_box_bands(&snapped, &b);
            let left = bands[1].as_ref().map_or(snapped.left, Band::inner_edge);
            let right = bands[3].as_ref().map_or(snapped.right, Band::inner_edge);
            return (left.min(right), left.max(right));
        }
        let (left_side, left_center, right_side, right_center) = if slot.left <= slot.right {
            (
                CellSide::Left,
                slot.sides.centers().0,
                CellSide::Right,
                slot.sides.centers().1,
            )
        } else {
            (
                CellSide::Right,
                slot.sides.centers().1,
                CellSide::Left,
                slot.sides.centers().0,
            )
        };
        let left = slot
            .sides
            .parts(left_side)
            .iter()
            .copied()
            .map(LinePart::end)
            .max()
            .unwrap_or(left_center);
        let right = slot
            .sides
            .parts(right_side)
            .iter()
            .map(|part| part.start)
            .min()
            .unwrap_or(right_center);
        (left.min(right), left.max(right))
    }

    /// The inner corner box of `slot`'s cell in a row with top `top`, inner top `inner` (below
    /// the row's top border band), and bottom `bottom`, whose diagonal ends against `foot` below
    /// it: the rectangle whose opposite corners `w:tl2br` and `w:tr2bl` connect. In a collapsed
    /// table, where the target ends a diagonal at the edges of the lines
    /// ([`decisions::diagonal_line_edges`]), a top or bottom line that is one plain line puts the
    /// box's edge at the line's outer edge, moved toward the cell by its width rounded to the
    /// nearest dot. Else the box's top is the dot of the row's top with the room of its top
    /// border, and its bottom the top of the cell's own bottom line, where that line has no
    /// shadow or space, so the diagonal meets the cell's vertical borders on the device grid, or
    /// the dot nearest the row's end.
    pub(in crate::layout::table) fn cell_diagonal_box(
        &self,
        slot: &Slot,
        top: RowTop,
        inner: Length,
        bottom: Length,
        foot: DiagonalFoot,
    ) -> Edges<Length> {
        let (left, right) = self.cell_horizontal_inner(slot);
        let line_edges = decisions::diagonal_line_edges(&self.context.quirks);
        let (top_y, bottom_y) = if let Some(gaps) = slot.gaps {
            let room = self.cell_box_place(slot, gaps, (top.at, bottom));
            let own_differs = slot.box_lines != slot.borders;
            let place = if own_differs {
                self.drawn_box(slot, gaps, top.at, &room)
            } else {
                room
            };
            let b = Self::shaded_box(&slot.box_lines, ShadedBox::Cell);
            let snapped = place.snapped(&self.device);
            let bands = self.cell_box_bands(&snapped, &b);
            (
                bands[0].as_ref().map_or(snapped.top, Band::inner_edge),
                bands[2].as_ref().map_or(snapped.bottom, Band::inner_edge),
            )
        } else if line_edges {
            (
                self.diagonal_top(slot, top)
                    .unwrap_or_else(|| self.top_line_dot(top, inner - top.at)),
                self.diagonal_bottom(slot, bottom, foot)
                    .unwrap_or_else(|| self.row_diagonal_bottom(slot, bottom, foot)),
            )
        } else {
            (
                self.top_line_dot(top, inner - top.at),
                self.row_diagonal_bottom(slot, bottom, foot),
            )
        };
        Edges {
            left,
            right,
            top: top_y.min(bottom_y),
            bottom: top_y.max(bottom_y),
        }
    }

    /// The width of `border` where it is one plain line on the device: one line without a
    /// shadow or space, which the device does not place as one line of several parts
    /// ([`Device::whole_table_border`](crate::grid::Device::whole_table_border)).
    fn plain_line(&self, border: Border) -> Option<Length> {
        let lines = border.lines();
        match lines.as_slice() {
            [(_, thickness)]
                if !has_shadow_or_space(border)
                    && self.device.whole_table_border(&border).is_none() =>
            {
                Some(*thickness)
            }
            _ => None,
        }
    }

    /// Where a cell's diagonal ends below the cell's top line from the row's top `top`, where
    /// that line is one plain line: at the line's top on the device, moved down by its width
    /// rounded to the nearest dot, a half up.
    fn diagonal_top(&self, slot: &Slot, top: RowTop) -> Option<Length> {
        let border = slot.borders.top?;
        let thickness = self.plain_line(border)?;
        let start = self.top_parts(border, top).first()?.start;
        Some(start + self.device.line_thickness(thickness, LineRounding::Nearest))
    }

    /// Where a cell's diagonal ends above the line below the row's end `bottom` that `foot` names,
    /// where that line is one plain line: at the line's bottom on the device, moved up by its
    /// width rounded to the nearest dot, a half up. The next row's top line starts at the dot
    /// where the row's lines down end ([`Self::line_down_end`]).
    fn diagonal_bottom(&self, slot: &Slot, bottom: Length, foot: DiagonalFoot) -> Option<Length> {
        let border = slot.borders.bottom?;
        let thickness = self.plain_line(border)?;
        let outer = match foot {
            DiagonalFoot::OwnLine => self
                .bottom_parts(border, bottom)
                .into_iter()
                .map(LinePart::end)
                .max()?,
            DiagonalFoot::NextRow => {
                self.line_down_end(bottom) + self.device.table_line_thickness(thickness)
            }
            DiagonalFoot::RowEnd => return None,
        };
        Some(outer - self.device.line_thickness(thickness, LineRounding::Nearest))
    }

    /// Where a cell's diagonal ends at the row's end `bottom` against what `foot` names, as rows
    /// place it: at the top of the cell's own bottom line, unless it has a shadow or space or the
    /// device places it as one line of several parts; else at the dot nearest the row's end.
    fn row_diagonal_bottom(&self, slot: &Slot, bottom: Length, foot: DiagonalFoot) -> Length {
        (foot == DiagonalFoot::OwnLine)
            .then_some(slot.borders.bottom)
            .flatten()
            .filter(|&border| {
                !has_shadow_or_space(border) && self.device.whole_table_border(&border).is_none()
            })
            .and_then(|border| {
                self.bottom_parts(border, bottom)
                    .into_iter()
                    .map(|part| part.start)
                    .min()
            })
            .unwrap_or_else(|| self.device.snap(bottom))
    }

    /// Draws the diagonal borders of all unmerged cells in `slots` and of all vertically merged
    /// regions in `closed` that end in row `index` of `shape`.
    pub(in crate::layout::table) fn row_diagonals(
        &mut self,
        (shape, index): (&Shape, usize),
        slots: &[Slot],
        (top, inner, bottom): (RowTop, Length, Length),
        closed: &[Open],
    ) {
        let last = index + 1 == shape.grid.table.rows.len();
        let spaced_below = shape.grid.spaced_below(index);
        for slot in slots {
            if slot.diagonals.is_empty()
                || slot.merged_below
                || slot.merge_above != MergeAbove::Unmerged
            {
                continue;
            }
            let foot = if last || spaced_below || shape.grid.open_below(index, slot) {
                DiagonalFoot::OwnLine
            } else {
                DiagonalFoot::NextRow
            };
            let edges = self.cell_diagonal_box(slot, top, inner, bottom, foot);
            self.draw_diagonals(slot.diagonals, edges);
        }
        for open in closed {
            let Some(diag) = open.diagonal else {
                continue;
            };
            // Word paints a vertically merged cell's diagonal inside the cell's clip rect,
            // ending at the snapped row bottom rather than the bottom border's drawn top.
            let bottom_y = slots
                .iter()
                .find(|slot| slot.first == open.first)
                .map_or_else(
                    || self.device.snap(bottom),
                    |slot| {
                        self.cell_diagonal_box(slot, top, inner, bottom, DiagonalFoot::RowEnd)
                            .bottom
                    },
                );
            let edges = Edges {
                left: diag.left,
                right: diag.right,
                top: diag.top.min(bottom_y),
                bottom: diag.top.max(bottom_y),
            };
            self.draw_diagonals(diag.diagonals, edges);
        }
    }

    /// Draws the diagonal borders of all unmerged cells in `slots` of a split-row part or nested
    /// row part spanning `(top, bottom)`, which ends against the cells' own bottom lines where
    /// `draws_bottom`, else at the part's end.
    pub(in crate::layout::table) fn part_diagonals(
        &mut self,
        slots: &[Slot],
        (top, bottom): (RowTop, Length),
        draws_bottom: bool,
    ) {
        let inner = top.at + Shape::top_part(slots);
        let foot = if draws_bottom {
            DiagonalFoot::OwnLine
        } else {
            DiagonalFoot::RowEnd
        };
        for slot in slots {
            if slot.diagonals.is_empty()
                || slot.merged_below
                || slot.merge_above != MergeAbove::Unmerged
            {
                continue;
            }
            let edges = self.cell_diagonal_box(slot, top, inner, bottom, foot);
            self.draw_diagonals(slot.diagonals, edges);
        }
    }

    /// Draws `diagonals` across the opposite corners of `edges` (`tl2br` before `tr2bl`).
    fn draw_diagonals(&mut self, diagonals: Diagonals, edges: Edges<Length>) {
        if edges.width() <= Length::ZERO || edges.height() <= Length::ZERO {
            return;
        }
        if let Some(border) = diagonals.tl2br {
            self.stroke_diagonal(
                border,
                Point {
                    x: edges.left,
                    y: edges.top,
                },
                Point {
                    x: edges.right,
                    y: edges.bottom,
                },
            );
        }
        if let Some(border) = diagonals.tr2bl {
            self.stroke_diagonal(
                border,
                Point {
                    x: edges.right,
                    y: edges.top,
                },
                Point {
                    x: edges.left,
                    y: edges.bottom,
                },
            );
        }
    }

    /// Emits one diagonal border stroke from `from` to `to`, placed by the page writer with
    /// the page's offsets and rounding: when the target strokes middle lines
    /// ([`decisions::check_box_strokes`]), solid and `double` diagonals emit a middle line in
    /// [`GroupPlaces::MiddleLines`] (stroked after endpoint placement); otherwise solid,
    /// `double`, and dashed diagonals emit filled outlines in [`GroupPlaces::Points`].
    fn stroke_diagonal(&mut self, border: Border, from: Point, to: Point) {
        let color = border.color.drawn();
        let (commands, places) = if let Some(dash) = border.dash {
            let points = [from, to];
            let unit = Length::from_emus(params::DIAGONAL_DASH_WIDTH_EMU).unwrap_or(Length::ZERO);
            let half = unit.div_toward_zero(2);
            let units = match dash {
                DashStyle::SmallGap => DashStyle::Dashed.pattern(),
                other => other.pattern(),
            };
            let pattern: Vec<Length> = units.iter().map(|&n| unit * n).collect();
            let commands = stroke::dashes(
                &points,
                half,
                &pattern,
                StrokeCap::Flat,
                params::MAX_DASHED_PAGE_ITEMS,
            )
            .unwrap_or_else(|| stroke::flat_line(&points, half));
            (commands, GroupPlaces::Points)
        } else {
            let line = self.device.table_line_thickness(border.line_width());
            let thick = if matches!(border.style(), BorderStyle::Lines(LineStyle::Double)) {
                line * params::DOUBLE_BORDER_PARTS
            } else {
                line
            };
            if thick <= Length::ZERO {
                return;
            }
            match decisions::check_box_strokes(&self.context.quirks, thick) {
                Some(places) => (
                    vec![PathCommand::MoveTo(from), PathCommand::LineTo(to)],
                    places,
                ),
                None => (
                    stroke::flat_line(&[from, to], thick.div_toward_zero(2)),
                    GroupPlaces::Points,
                ),
            }
        };
        if !commands.is_empty() {
            self.items.push(Item::Group(Group {
                items: vec![Item::Path(PathItem {
                    commands,
                    color,
                    fill_rule: FillRule::NonZero,
                })],
                clip: None,
                places,
                opacity: Opacity::FULL,
                mask: None,
            }));
        }
    }
}
