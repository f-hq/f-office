//! The pointers that the editor draws itself: the three arrows over the **Table select zones**,
//! which no platform has. Each is black with a white outline of one pixel, so that it reads on a
//! light and on a dark page, and its edges lie on whole pixels at a scale of one.

use gpui::{CursorStyle, CustomCursor, point, size};

use crate::contract::TablePart;

/// The arrow to the right over the band beside a table's left side, which selects rows.
pub static SELECT_ROW: CustomCursor = CustomCursor {
    name: "select-row",
    svg: "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='13'>\
          <path stroke='#fff' stroke-width='2' paint-order='stroke' \
          d='M2 5h9V1l7 5.5-7 5.5V8H2z'/></svg>",
    size: size(20, 13),
    hotspot: point(17, 6),
};

/// The arrow down over the band above a table's top, which selects columns.
pub static SELECT_COLUMN: CustomCursor = CustomCursor {
    name: "select-column",
    svg: "<svg xmlns='http://www.w3.org/2000/svg' width='13' height='20'>\
          <path stroke='#fff' stroke-width='2' paint-order='stroke' \
          d='M5 2v9H1l5.5 7 5.5-7H8V2z'/></svg>",
    size: size(13, 20),
    hotspot: point(6, 17),
};

/// The arrow up and to the right over the band inside a cell's left side, which selects cells.
pub static SELECT_CELL: CustomCursor = CustomCursor {
    name: "select-cell",
    svg: "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'>\
          <path stroke='#fff' stroke-width='2' paint-order='stroke' \
          d='M14 2v8l-3-3-7 7-2-2 7-7-3-3z'/></svg>",
    size: size(16, 16),
    hotspot: point(13, 2),
};

/// The pointer over a place that selects `part` of a table, and while a press there lasts. The
/// whole table has no such place: its move handle selects it.
pub(crate) const fn select_shape(part: TablePart) -> CursorStyle {
    match part {
        TablePart::Rows => CursorStyle::Custom(&SELECT_ROW),
        TablePart::Columns => CursorStyle::Custom(&SELECT_COLUMN),
        TablePart::Cells => CursorStyle::Custom(&SELECT_CELL),
        _ => CursorStyle::Arrow,
    }
}

#[cfg(test)]
mod tests;
