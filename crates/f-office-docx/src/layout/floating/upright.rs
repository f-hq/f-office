//! Floating drawings anchored in the body of a section on a turned page, which stand upright on
//! the page while the body's text turns.

use f_office_paint::Turn;
use f_office_units::{Edges, Length};

use crate::body::Section;
use crate::floating::{DrawingMarkup, Floating, PageArea, Position, Relative, Wrap};
use crate::item_sources::{ItemSource, ShownParagraph};
use crate::layout::table::turned::{TurnedCellAnchor, TurnedCellDrawing, UP};
use crate::layout::{Column, Layout, Within};
use crate::params::WRAP_POLYGON_WHOLE;

use super::{Areas, Size, areas, kind_of, place, sized};

impl Layout<'_> {
    /// The page of the section on a turned page whose body the layout fills, outside a table
    /// cell, a header, a footer and every other story: a floating drawing anchored there stands
    /// upright on that page. `None` elsewhere.
    pub(super) fn upright_page(&self) -> Option<Section> {
        let body = self.page.is_none() && self.story.is_none() && self.column.cell.is_none();
        (body && self.section.turned_page).then(|| self.section_of(self.section_index))
    }

    /// Places the floating drawing `drawing`, anchored in a paragraph whose top, with its space
    /// before, lies `paragraph` down the turned frame of the section on the turned page `page`,
    /// upright on the page, and draws it there. The page and its margins place it as on an
    /// upright page. Across, the column places it from the side of the page where the frame's
    /// paragraph top lies, its right side on the page, to the right margin; down, the paragraph
    /// and the line place it from the side of the page where the frame's column starts, its top
    /// margin. The records of its text's lines wait until the page's body has turned. The
    /// frame's text keeps out of its wrap where it lies on the page
    /// ([`Self::keep_upright_wrap`]). The paragraph `anchor` is the anchor of its items.
    pub(super) fn place_upright(
        &mut self,
        drawing: &Floating,
        (paragraph, para_order): (Length, usize),
        page: &Section,
        anchor: ShownParagraph,
    ) {
        let frame = std::mem::replace(&mut self.section, *page);
        let corner = (page.width - paragraph, self.column.left);
        let (size, x, y) = self.upright_geometry(drawing, corner);
        let height = self.drawn_height(drawing, size, (x, y));
        let lines = self.output.placed.len();
        let whole = (page.width, page.height);
        self.show_floating((drawing, size), (x, y), whole, Some(anchor));
        let own = self.output.placed.split_off(lines);
        self.upright_lines.extend(own);
        self.section = frame;
        self.keep_upright_wrap(
            drawing,
            (x, y, size, height),
            (paragraph, para_order),
            page.width,
        );
    }

    /// Places the floating drawing `drawing`, anchored in a paragraph of a turned table cell
    /// (`tbRlV`, `tbRl`, `btLr`), upright on the page and records its items and line records on
    /// [`Layout::turned_cell`] so that turning the cell's text leaves the drawing upright.
    ///
    /// Drawings laid out outside the cell (`layoutInCell="0"` / `o:allowincell="f"` before
    /// compatibility mode 15, except `relativeFrom="line"` vertical anchors) use the outer column
    /// and the row's outer top (or merged region's top for `vMerge` cells). Drawings laid out
    /// inside the cell anchor at the paragraph's mapped upright edge (`cell_right - para_offset`
    /// and `row_top` for `tbRl`/`tbRlV`; `cell_left + para_offset` and `row_bottom` for `btLr`),
    /// shifting across the cell with the cell's vertical alignment once the cell's width is known,
    /// and register any wrap box back into the cell's turned frame.
    pub(super) fn place_in_turned_cell(
        &mut self,
        drawing: &Floating,
        (paragraph, para_order): (Length, usize),
        column_shift: Length,
        anchor: ShownParagraph,
    ) {
        let Some(mut tc) = self.turned_cell.take() else {
            return;
        };
        let in_cell_layout = self.lays_out_in_cell(drawing);
        let uses_cell_origin = in_cell_layout || drawing.v.from == Relative::Line;
        let (size, x, y, page_height) = self.turned_cell_geometry(
            &tc,
            drawing,
            paragraph - tc.unturned_top,
            column_shift,
            (in_cell_layout, uses_cell_origin),
        );
        let height = self.drawn_height(drawing, size, (x, y));
        let follows_cell_h = drawing.h.from == Relative::Column
            || (in_cell_layout && drawing.h.from == Relative::Area(PageArea::Margin));
        if in_cell_layout && follows_cell_h {
            tc.align_floor = tc.align_floor.max(turned_cell_align_reach(
                &tc,
                drawing,
                (x, y, size.width, height),
            ));
        }
        let page = (self.section.width, page_height);
        match Edges::placed(x, y, size.width, size.height) {
            None => self.skip_out_of_range(kind_of(drawing), drawing),
            Some(bounds) if self.device.draws_object(bounds, page) => {
                let lines_before = self.output.placed.len();
                let items = self.draw_sized((drawing, size), x, y);
                let placed = self.output.placed.split_off(lines_before);
                let source = if items.is_empty() {
                    ItemSource::Other
                } else {
                    self.floating_source(drawing, anchor)
                };
                let shifts_with_align = uses_cell_origin
                    && follows_cell_h
                    && !(in_cell_layout && drawing.wrap.is_some());
                tc.drawings.push(TurnedCellDrawing {
                    items,
                    placed,
                    front: !(drawing.behind && drawing.wrap.is_none()),
                    source,
                    shifts_with_align,
                });
            }
            Some(_) => {}
        }
        if in_cell_layout && drawing.wrap.is_some() {
            self.keep_turned_cell_wrap(&tc, drawing, (x, y, size, height), (paragraph, para_order));
        }
        self.turned_cell = Some(tc);
    }

    /// Computes upright page geometry `(size, x, y, page_height)` for a floating drawing anchored
    /// in turned table cell `tc`, temporarily switching column and cell bounds to upright page
    /// coordinates and restoring them before returning.
    fn turned_cell_geometry(
        &mut self,
        tc: &TurnedCellAnchor,
        drawing: &Floating,
        para_offset: Length,
        column_shift: Length,
        (in_cell_layout, uses_cell_origin): (bool, bool),
    ) -> (Size, Length, Length, Length) {
        let saved_column = self.column.clone();
        let saved_cell_top = self.cell_top;
        let saved_cell_sides = self.cell_sides;
        let saved_row_flow_top = self.row_flow.as_ref().and_then(|f| f.top);

        let origin_y = if uses_cell_origin {
            let (anchor_x, anchor_y, col_width) = if tc.turn == UP {
                let ax = tc.cell_left + para_offset;
                (
                    ax,
                    tc.row_bottom,
                    (tc.cell_left + tc.cell_across - ax).max(Length::ZERO),
                )
            } else {
                let ax = tc.cell_left + tc.cell_across - para_offset;
                (ax, tc.row_top, (ax - tc.cell_left).max(Length::ZERO))
            };
            self.column = Column {
                left: anchor_x,
                width: col_width,
                within: Within::Page,
                cell: in_cell_layout.then(|| saved_column.cell.clone()).flatten(),
                ..saved_column.clone()
            };
            self.cell_top = Some(tc.row_top);
            self.cell_sides = Some((tc.cell_left, tc.cell_left + tc.cell_across));
            anchor_y
        } else {
            self.column = Column {
                left: tc.outer_column.left,
                width: tc.outer_column.width,
                within: Within::Page,
                ..saved_column.clone()
            };
            self.cell_top = None;
            self.cell_sides = None;
            if let Some(flow) = self.row_flow.as_mut() {
                flow.top = Some(tc.outer_top);
            }
            tc.outer_top
        };

        let (size, x, y, page_height, _, _) =
            self.floating_geometry(drawing, origin_y, column_shift);
        self.column = saved_column;
        self.cell_top = saved_cell_top;
        self.cell_sides = saved_cell_sides;
        if let Some(flow) = self.row_flow.as_mut() {
            flow.top = saved_row_flow_top;
        }
        (size, x, y, page_height)
    }

    /// Maps the upright wrap box of `drawing` at `(x, y)` back into the unrotated frame of the
    /// turned table cell `tc` so that the cell's turned lines wrap around the upright drawing.
    fn keep_turned_cell_wrap(
        &mut self,
        tc: &TurnedCellAnchor,
        drawing: &Floating,
        (x, y, size, height): (Length, Length, Size, Length),
        (paragraph, para_order): (Length, usize),
    ) {
        let Some(wrap) = drawing.wrap.map(|w| turned_wrap_for(w, tc.turn)) else {
            return;
        };
        let follows = if drawing.h.from == Relative::Column {
            Relative::Paragraph
        } else {
            Relative::Area(PageArea::Page)
        };
        let turned = Floating {
            wrap: Some(wrap),
            outline: drawing
                .outline
                .iter()
                .map(|&point| turned_point_for(point, tc.turn))
                .collect(),
            polygon_bounds: drawing
                .polygon_bounds
                .map(|bounds| turned_bounds_for(bounds, tc.turn)),
            h: Position::default(),
            v: Position {
                from: follows,
                ..Position::default()
            },
            ..drawing.clone()
        };
        let (frame_x, frame_y) = if tc.turn == UP {
            (
                tc.unturned_left + (tc.row_bottom - (y + height)),
                tc.unturned_top + (x - tc.cell_left),
            )
        } else {
            (
                tc.unturned_left + (y - tc.row_top),
                tc.unturned_top + (tc.cell_left + tc.cell_across - (x + size.width)),
            )
        };
        let frame_size = Size::new(height, size.width);
        self.record_floating_wrap(
            &turned,
            (frame_x, frame_y, frame_size, size.width, paragraph),
            (None, None),
            (para_order, false, None),
        );
    }

    /// The size and the top left corner on the page of `drawing`, which stands upright on the
    /// page of the layout's section: across from `across_start`, the right side on the page of the
    /// anchoring paragraph's top, and down from `down_start`, the top of its column
    /// ([`Self::place_upright`]).
    fn upright_geometry(
        &mut self,
        drawing: &Floating,
        (across_start, down_start): (Length, Length),
    ) -> (Size, Length, Length) {
        let s = self.section;
        let horizontal = areas(s.width, s.left, s.right);
        let vertical = areas(s.height, s.top, s.bottom);
        let quirks = &self.context.quirks;
        let (size, inset) = sized(quirks, drawing, &horizontal, &vertical);
        let size = self.fitted(drawing, size);
        let effect = self.aligned_effect(drawing, size);
        let across = Position {
            align: drawing
                .h
                .align
                .map(|align| align.on_page(self.current_page_is_even())),
            ..drawing.h
        };
        let (across, horizontal) =
            upright_across(across, horizontal, (across_start, s.width - s.right));
        let vml = drawing.written_in == DrawingMarkup::Vml;
        let quirks = &self.context.quirks;
        let x = place(
            quirks,
            across,
            (size.width, effect.left, effect.right),
            inset.0,
            &horizontal,
            across_start,
            vml,
        );
        let place_height = if drawing.v.align.is_some() {
            self.drawn_height(drawing, size, (x, Length::ZERO))
        } else {
            size.height
        };
        let y = place(
            &self.context.quirks,
            drawing.v,
            (place_height, effect.top, effect.bottom),
            inset.1,
            &vertical,
            down_start,
            vml,
        );
        (size, x, y)
    }

    /// Keeps the text of the turned frame out of the wrap of `drawing`, which stands upright on
    /// a page `width` wide with its box of `size` at `x` and `y` on it and `height` high once
    /// drawn: the box turns back into the frame with its wrap, the page's left side of it to the
    /// frame's bottom, its top to the frame's left, its right to the frame's top and its bottom
    /// to the frame's right, so that the lines of the frame keep out of it where it lies on the
    /// page.
    fn keep_upright_wrap(
        &mut self,
        drawing: &Floating,
        (x, y, size, height): (Length, Length, Size, Length),
        (paragraph, para_order): (Length, usize),
        width: Length,
    ) {
        let Some(wrap) = drawing.wrap.map(turned_wrap) else {
            return;
        };
        // Down the frame, the drawing follows the text where the column places it across the
        // page.
        let follows = if drawing.h.from == Relative::Column {
            Relative::Paragraph
        } else {
            Relative::Area(PageArea::Page)
        };
        let turned = Floating {
            wrap: Some(wrap),
            outline: drawing
                .outline
                .iter()
                .map(|&point| turned_point(point))
                .collect(),
            polygon_bounds: drawing.polygon_bounds.map(turned_bounds),
            h: Position::default(),
            v: Position {
                from: follows,
                ..Position::default()
            },
            ..drawing.clone()
        };
        let frame_size = Size::new(height, size.width);
        self.record_floating_wrap(
            &turned,
            (y, width - x - size.width, frame_size, size.width, paragraph),
            (None, None),
            (para_order, false, None),
        );
    }
}

/// The place across of a drawing that stands upright on a turned page, and the areas that it
/// counts from: the column counts from the anchoring paragraph's side of the page, `column`'s
/// start, to its end, and takes the place of the margins; every other place counts as on an
/// upright page.
fn upright_across(
    across: Position,
    horizontal: Areas,
    column: (Length, Length),
) -> (Position, Areas) {
    if across.from != Relative::Column {
        return (across, horizontal);
    }
    (
        Position {
            from: Relative::Area(PageArea::Margin),
            ..across
        },
        Areas {
            text: column,
            ..horizontal
        },
    )
}

/// The wrap of an upright drawing as a turned frame (`DOWN` for `tbRl`/`tbRlV`, `UP` for `btLr`)
/// sees it.
fn turned_wrap_for(wrap: Wrap, turn: Turn) -> Wrap {
    if turn == UP {
        match wrap {
            Wrap::TopAndBottom {
                above,
                below,
                beside: (left, right),
            } => Wrap::TopAndBottom {
                above: left,
                below: right,
                beside: (below, above),
            },
            Wrap::Beside {
                distances,
                sides,
                polygon,
            } => Wrap::Beside {
                distances: turned_edges_up(distances),
                sides,
                polygon: polygon.map(turned_edges_up),
            },
        }
    } else {
        turned_wrap(wrap)
    }
}

/// The edges `edges` of an upright box as an upward-reading (`btLr`) turned frame sees them.
const fn turned_edges_up<T: Copy>(edges: Edges<T>) -> Edges<T> {
    Edges {
        left: edges.bottom,
        top: edges.left,
        right: edges.top,
        bottom: edges.right,
    }
}

/// A point of a wrap polygon in 21,600ths as a turned frame (`DOWN` or `UP`) sees it.
const fn turned_point_for((x, y): (i64, i64), turn: Turn) -> (i64, i64) {
    if turn.xy == Turn::SCALE {
        (WRAP_POLYGON_WHOLE - y, x)
    } else {
        turned_point((x, y))
    }
}

/// The bounds of a wrap polygon in 21,600ths as a turned frame (`DOWN` or `UP`) sees them.
const fn turned_bounds_for(bounds: Edges<i64>, turn: Turn) -> Edges<i64> {
    if turn.xy == Turn::SCALE {
        Edges {
            left: WRAP_POLYGON_WHOLE - bounds.bottom,
            top: bounds.left,
            right: WRAP_POLYGON_WHOLE - bounds.top,
            bottom: bounds.right,
        }
    } else {
        turned_bounds(bounds)
    }
}

/// The wrap of a drawing on a turned page as the turned frame keeps it: each side of the page
/// turns to the side of the frame that [`Layout::keep_upright_wrap`] names, so that the space
/// left and right of the box on the page keeps the frame's lines above and below it.
fn turned_wrap(wrap: Wrap) -> Wrap {
    match wrap {
        Wrap::TopAndBottom {
            above,
            below,
            beside: (left, right),
        } => Wrap::TopAndBottom {
            above: right,
            below: left,
            beside: (above, below),
        },
        Wrap::Beside {
            distances,
            sides,
            polygon,
        } => Wrap::Beside {
            distances: turned_edges(distances),
            sides,
            polygon: polygon.map(turned_edges),
        },
    }
}

/// The edges `edges` of a box on a turned page as the turned frame sees them.
const fn turned_edges<T: Copy>(edges: Edges<T>) -> Edges<T> {
    Edges {
        left: edges.top,
        top: edges.right,
        right: edges.bottom,
        bottom: edges.left,
    }
}

/// A point of a wrap polygon, in 21,600ths of its box from the top left corner on the page, as
/// the turned frame sees it.
const fn turned_point((x, y): (i64, i64)) -> (i64, i64) {
    (y, WRAP_POLYGON_WHOLE - x)
}

/// The bounds of a wrap polygon, in 21,600ths of its box, as the turned frame sees them.
const fn turned_bounds(bounds: Edges<i64>) -> Edges<i64> {
    Edges {
        left: bounds.top,
        top: WRAP_POLYGON_WHOLE - bounds.right,
        right: bounds.bottom,
        bottom: WRAP_POLYGON_WHOLE - bounds.left,
    }
}

/// How far across a turned table cell `tc` (along the cell's vertical-alignment axis) an in-cell
/// floating drawing at `(x, y)` of `(width, height)` extends the cell's alignment floor. Drawings
/// that lie completely outside the cell's vertical span `[row_top, row_bottom]` contribute zero.
fn turned_cell_align_reach(
    tc: &TurnedCellAnchor,
    drawing: &Floating,
    (x, y, width, height): (Length, Length, Length, Length),
) -> Length {
    if y >= tc.row_bottom || y + height <= tc.row_top {
        return Length::ZERO;
    }
    let (left_pad, right_pad) = if drawing.written_in == DrawingMarkup::Vml {
        drawing.vml_side_reach
    } else {
        match drawing.wrap {
            Some(Wrap::Beside { distances, .. }) => (distances.left, distances.right),
            Some(Wrap::TopAndBottom { beside, .. }) => beside,
            None => (drawing.effect.left, drawing.effect.right),
        }
    };
    let reach = if tc.turn == UP {
        (x + width) - tc.cell_left + right_pad
    } else {
        (tc.cell_left + tc.cell_across) - x + left_pad
    };
    reach.max(Length::ZERO)
}
