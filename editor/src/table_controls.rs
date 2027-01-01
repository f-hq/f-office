//! The controls of the tables of the body on the editor's pages, as Word draws and takes them
//! (**Table handles**, **Table part**). While the pointer is over a table, the move handle shows
//! on the outside of its top left corner and the resize handle on the outside of its bottom right
//! corner, and beside its left side or above its top an inserter shows at the line near the
//! pointer.
//!
//! - A press on the move handle selects the whole table, and a drag of it moves the table, with
//!   an outline of the table at its new place, in one undo step (`TableEdit::MoveTable`).
//! - A drag of the resize handle makes the table wider or narrower, with an outline of its new
//!   width, in one undo step (`TableEdit::ResizeTable`); its rows keep their heights.
//! - A press on an inserter adds a row below or above its line, or a column right or left of it,
//!   and selects the new row or column.
//! - A press beside the table's left side selects the row there, a press above its top the
//!   column there, and a press inside a cell near its left side the cell; a drag from there
//!   selects the rows, the columns or the cells up to the pointer.
//!
//! Escape and the window's loss of its activation end a drag of a handle without a change. The
//! handles and the inserters show only while the session edits; the selections work in every
//! mode.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use f_office_docs::{HandleBox, Rect, TableHandles, TableInserter, TableLineKind, TextPlace};
use f_office_docx::TextStory;
use f_office_docx::transaction::VersionId;
use gpui::{Bounds, Context, CursorStyle, Pixels, Point, Window};

use crate::contract::{
    EditPosition, EditorCommand, MarkupDisplay, NodeKey, Selection, SourceDocument, TableEdit,
    TablePart,
};
use crate::cursors::select_shape;
use crate::objects::DRAG_START;
use crate::overlays::MarkKind;
use crate::table_drag::{LEAST_SIZE, twips};
use crate::view::EditorView;
use crate::viewport::paint::{viewport_point, window_bounds};

pub(crate) mod drawing;

use drawing::{InserterDrawing, TableControlsDrawing};

/// The side of a handle and of an inserter's circle, in CSS pixels at every zoom, as Word draws
/// them.
pub const HANDLE_SIDE: f64 = 15.0;

/// How far beside the table's left side and above its top the pointer selects a row or a
/// column, in CSS pixels: the band of the inserters' circles.
const ZONE: f64 = HANDLE_SIDE + 1.0;

/// How near the pointer must come to the line of an inserter, along its band, to take it, in
/// CSS pixels.
const INSERTER_REACH: f64 = 5.0;

/// How far inside a cell's left side the pointer selects the cell, in CSS pixels.
const CELL_ZONE: f64 = 8.0;

/// A control of a table that lies under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Control {
    /// The move handle.
    Move,
    /// The resize handle.
    Resize,
    /// An inserter.
    Insert(TableInserter),
    /// A place that selects a part of the table: its rows, its columns or its cells, from the
    /// cell that holds the place.
    Select(TablePart, TextPlace),
}

/// The handle that a drag takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    /// The move handle.
    Move,
    /// The resize handle.
    Resize,
}

/// A drag of the move handle or the resize handle of a table.
#[derive(Clone, Debug)]
struct HandleDrag {
    grip: Grip,
    /// The table's handles at the press.
    handles: TableHandles,
    /// Where the press was, in the viewport's CSS pixels.
    pressed: (f64, f64),
    /// Where the press was, in points of the table's page.
    from: (f64, f64),
    /// Where the pointer is now, in points of the table's page.
    now: (f64, f64),
    /// Whether the pointer moved far enough to drag.
    moves: bool,
}

/// A press on a control of a table, while it lasts.
#[derive(Clone, Debug)]
enum Press {
    /// A drag of a handle.
    Drag(HandleDrag),
    /// A selection of rows, columns or cells from the cell of the press to the one under the
    /// pointer.
    Select {
        part: TablePart,
        /// A place in the cell of the press.
        anchor: TextPlace,
        /// The table's handles at the press.
        handles: TableHandles,
    },
}

/// The window's boxes of the controls of a table that a frame drew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableControlBounds {
    /// The move handle at the table's top left corner.
    pub move_handle: Bounds<Pixels>,
    /// The resize handle at the table's bottom right corner.
    pub resize_handle: Bounds<Pixels>,
    /// The circle of the inserter under the pointer, if any.
    pub inserter: Option<Bounds<Pixels>>,
}

/// What the view keeps of the controls of the tables.
#[derive(Default)]
pub(crate) struct TableControls {
    /// The page, the box of the table under the pointer and the control there, which the last
    /// frame showed, while no press lasts.
    hover: Option<(usize, HandleBox, Option<Control>)>,
    press: Option<Press>,
    /// What the last frame drew of the controls.
    pub(crate) shown: Option<TableControlsDrawing>,
    /// The cells of the tracked rows of the tables that the pages showed.
    tracked_rows: RefCell<TrackedRows>,
}

/// The marks of cells, by the cells' elements (`w:tc`).
type CellMarks = HashMap<NodeKey, MarkKind>;

/// The cells of the rows that a tracked change inserted or deleted (`w:trPr/w:ins`,
/// `w:trPr/w:del`) of each table that the pages showed, read once for each document and version
/// of the source.
#[derive(Default)]
struct TrackedRows {
    /// The document epoch and the version of the source that they are of.
    of: Option<(u64, VersionId)>,
    /// The marks of the cells of each table's tracked rows, by the table's element; none for a
    /// table without a tracked row.
    tables: HashMap<NodeKey, Option<Rc<CellMarks>>>,
}

impl TrackedRows {
    /// The marks of the cells of the tracked rows of `table` in `source`, of the document epoch
    /// `epoch`; none for a table without a tracked row.
    fn of_table(
        &mut self,
        (epoch, source): (u64, &SourceDocument),
        table: NodeKey,
    ) -> Option<Rc<CellMarks>> {
        let of = Some((epoch, source.version()));
        if self.of != of {
            self.of = of;
            self.tables.clear();
        }
        let marks = self.tables.entry(table).or_insert_with(|| {
            let cells = tracked_cells(source, table);
            (!cells.is_empty()).then(|| Rc::new(cells))
        });
        marks.clone()
    }
}

/// Whether the point `(x, y)` of a page, in points, lies on the table of `handles` or on the
/// places beside it that its controls take, at a zoom at which a point is `scale` CSS pixels.
fn reaches(handles: &TableHandles, (x, y): (f64, f64), scale: f64) -> bool {
    let (left, top, right, bottom) = handles.table;
    let (zone, side) = (ZONE / scale, HANDLE_SIDE / scale);
    (left - zone..=right + side).contains(&x) && (top - zone..=bottom + side).contains(&y)
}

/// The control of the table of `handles` at the point `(x, y)` of its page, in points, at a
/// zoom at which a point is `scale` CSS pixels: the move handle, the resize handle, the
/// inserter of a line near the pointer in the band beside the table's left side or above its
/// top, the row or the column there in the rest of the band, or a cell near its left side.
pub(crate) fn control_at(
    handles: &TableHandles,
    (x, y): (f64, f64),
    scale: f64,
) -> Option<Control> {
    let inside = |(left, top, right, bottom): HandleBox| {
        (left..=right).contains(&x) && (top..=bottom).contains(&y)
    };
    if inside(handles.move_handle) {
        return Some(Control::Move);
    }
    if inside(handles.resize_handle) {
        return Some(Control::Resize);
    }
    let reach = INSERTER_REACH / scale;
    let near_line = |inserter: &&TableInserter| {
        let (left, top, right, bottom) = inserter.circle;
        if inserter.kind == TableLineKind::Row {
            (left..=right).contains(&x) && (inserter.at - y).abs() <= reach
        } else {
            (top..=bottom).contains(&y) && (inserter.at - x).abs() <= reach
        }
    };
    if let Some(inserter) = handles.rows.iter().chain(&handles.columns).find(near_line) {
        return Some(Control::Insert(*inserter));
    }
    let (left, top, right, bottom) = handles.table;
    let zone = ZONE / scale;
    if (left - zone..left).contains(&x) && (top..bottom).contains(&y) {
        return cell_toward(handles, TablePart::Rows, (x, y))
            .map(|cell| Control::Select(TablePart::Rows, cell));
    }
    if (top - zone..top).contains(&y) && (left..right).contains(&x) {
        return cell_toward(handles, TablePart::Columns, (x, y))
            .map(|cell| Control::Select(TablePart::Columns, cell));
    }
    let cell_zone = CELL_ZONE / scale;
    handles
        .cells
        .iter()
        .find(|cell| {
            let (left, top, right, bottom) = cell.frame;
            (left..(left + cell_zone).min(right)).contains(&x) && (top..bottom).contains(&y)
        })
        .map(|cell| Control::Select(TablePart::Cells, cell.cell))
}

/// A place in the cell of the table of `handles` that a selection of `part` takes at the point
/// `(x, y)` of its page, held to the table's box: for rows the first cell of the row at its y,
/// for columns the first cell of the column at its x, and for cells the cell there.
fn cell_toward(handles: &TableHandles, part: TablePart, (x, y): (f64, f64)) -> Option<TextPlace> {
    let (left, top, right, bottom) = handles.table;
    let (x, y) = (x.clamp(left, right), y.clamp(top, bottom));
    let across = |(left, _, right, _): HandleBox| (left..=right).contains(&x);
    let down = |(_, top, _, bottom): HandleBox| (top..=bottom).contains(&y);
    handles
        .cells
        .iter()
        .find(|cell| match part {
            TablePart::Rows => down(cell.frame),
            TablePart::Columns => across(cell.frame),
            _ => across(cell.frame) && down(cell.frame),
        })
        .map(|cell| cell.cell)
}

/// The edit of a click on `inserter`: a row below or above its line, or a column right or left
/// of it.
const fn insertion(inserter: &TableInserter) -> (TableEdit, TablePart) {
    match (inserter.kind, inserter.after) {
        (TableLineKind::Row, true) => (TableEdit::InsertRowBelow, TablePart::Rows),
        (TableLineKind::Row, false) => (TableEdit::InsertRowAbove, TablePart::Rows),
        (_, true) => (TableEdit::InsertColumnRight, TablePart::Columns),
        (_, false) => (TableEdit::InsertColumnLeft, TablePart::Columns),
    }
}

impl HandleDrag {
    /// The move of the pointer since the press, in points of the page.
    fn shift(&self) -> (f64, f64) {
        (self.now.0 - self.from.0, self.now.1 - self.from.1)
    }

    /// The box of the table after the drag, in points of its page: moved by the pointer's move,
    /// or for the resize handle as wide as the pointer makes it and no narrower than a least
    /// width for each column.
    fn result(&self) -> HandleBox {
        let (left, top, right, bottom) = self.handles.table;
        let (dx, dy) = self.shift();
        match self.grip {
            Grip::Move => (left + dx, top + dy, right + dx, bottom + dy),
            Grip::Resize => {
                let columns = self.handles.columns.len().saturating_sub(1).max(1);
                let least = LEAST_SIZE * f64::from(u32::try_from(columns).unwrap_or(u32::MAX));
                (left, top, (right + dx).max(left + least), bottom)
            }
        }
    }

    /// The command that the release makes: the move of the table, or its new width; none while
    /// the drag changes nothing.
    fn command(&self) -> Option<EditorCommand> {
        let edit = match self.grip {
            Grip::Move => {
                let (dx, dy) = self.shift();
                let (x_twips, y_twips) = (twips(dx), twips(dy));
                if (x_twips, y_twips) == (0, 0) {
                    return None;
                }
                TableEdit::MoveTable { x_twips, y_twips }
            }
            Grip::Resize => {
                let (left, _, right, _) = self.result();
                let (old_left, _, old_right, _) = self.handles.table;
                let width_twips = u32::try_from(twips(right - left)).ok()?;
                if twips(right - left) == twips(old_right - old_left) {
                    return None;
                }
                TableEdit::ResizeTable { width_twips }
            }
        };
        Some(EditorCommand::EditTable(edit))
    }
}

impl EditorView {
    /// The table of the body under the viewport point `at` or beside it, with its handles, and
    /// the control there: a selection in every mode, a handle or an inserter only while the
    /// session edits.
    fn table_at(&self, at: (f64, f64)) -> Option<(TableHandles, Option<Control>)> {
        let point = self.viewport.page_point_at(at)?;
        let scale = self.viewport.pixels_per_point()?;
        let edits = self.edits();
        let on_page = (point.x, point.y);
        let handles = self
            .viewport
            .table_handles(point.page, HANDLE_SIDE)
            .into_iter()
            .find(|handles| reaches(handles, on_page, scale))?;
        let control = control_at(&handles, on_page, scale)
            .filter(|control| edits || matches!(control, Control::Select(..)));
        Some((handles, control))
    }

    /// The shape of the pointer over a control of a table at the viewport point `at`: the
    /// move shape over the move handle, the diagonal resize shape over the resize handle, the
    /// arrow of its part over a **Table select zone**, and the plain arrow over an inserter.
    pub(crate) fn table_control_shape(&self, at: (f64, f64)) -> Option<CursorStyle> {
        let (_, control) = self.table_at(at)?;
        Some(match control? {
            Control::Move => CursorStyle::Move,
            Control::Resize => CursorStyle::ResizeUpLeftDownRight,
            Control::Insert(_) => CursorStyle::Arrow,
            Control::Select(part, _) => select_shape(part),
        })
    }

    /// The shape of the pointer over the whole window while a press on a control of a table
    /// lasts: the shape that the control had under the press.
    pub(crate) fn table_press_shape(&self) -> Option<CursorStyle> {
        Some(match self.table_controls.press.as_ref()? {
            Press::Drag(drag) => match drag.grip {
                Grip::Move => CursorStyle::Move,
                Grip::Resize => CursorStyle::ResizeUpLeftDownRight,
            },
            Press::Select { part, .. } => select_shape(*part),
        })
    }

    /// Follows the pointer at the viewport point `at` over the tables while no press lasts, and
    /// paints again when the table or the control under it changes.
    pub(crate) fn hover_tables(&mut self, at: (f64, f64), cx: &mut Context<Self>) {
        let hover = self
            .table_at(at)
            .map(|(handles, control)| (handles.page, handles.table, control));
        if hover != self.table_controls.hover {
            self.table_controls.hover = hover;
            cx.notify();
        }
    }

    /// Takes a press of the main button at the viewport point `at` on a control of a table;
    /// whether it took it.
    pub(crate) fn take_table_control(
        &mut self,
        at: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((handles, Some(control))) = self.table_at(at) else {
            return false;
        };
        match control {
            Control::Move | Control::Resize => {
                let Some(from) = self.viewport.point_on_page(handles.page, at) else {
                    return false;
                };
                let grip = if control == Control::Move {
                    self.select_table_part(handles.cell, None, TablePart::Table, window);
                    Grip::Move
                } else {
                    Grip::Resize
                };
                self.table_controls.press = Some(Press::Drag(HandleDrag {
                    grip,
                    handles,
                    pressed: at,
                    from,
                    now: from,
                    moves: false,
                }));
            }
            Control::Insert(inserter) => self.insert_at(&inserter, window, cx),
            Control::Select(part, anchor) => {
                self.select_table_part(anchor, None, part, window);
                self.table_controls.press = Some(Press::Select {
                    part,
                    anchor,
                    handles,
                });
            }
        }
        self.table_controls.hover = None;
        cx.notify();
        true
    }

    /// Follows the pointer at `position` in the window during a press on a control of a table:
    /// the drag of a handle, or the selection up to the part under the pointer. Whether such a
    /// press lasts.
    pub(crate) fn drag_table_control(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let at = viewport_point(self.canvas_bounds().origin, position);
        match &mut self.table_controls.press {
            None => false,
            Some(Press::Drag(drag)) => {
                if let Some(point) = self.viewport.point_on_page(drag.handles.page, at) {
                    drag.now = point;
                    let (x, y) = drag.pressed;
                    drag.moves |= (at.0 - x).hypot(at.1 - y) >= DRAG_START;
                    cx.notify();
                }
                true
            }
            Some(Press::Select {
                part,
                anchor,
                handles,
            }) => {
                let (part, anchor) = (*part, *anchor);
                let focus = self
                    .viewport
                    .point_on_page(handles.page, at)
                    .and_then(|point| cell_toward(handles, part, point));
                if let Some(focus) = focus {
                    self.select_table_part(anchor, Some(focus), part, window);
                    cx.notify();
                }
                true
            }
        }
    }

    /// Ends the press on a control of a table at the release of the pointer: the drag of a
    /// handle makes its change in one undo step, and a selected part of the table shows the
    /// mini toolbar. Whether such a press lasted.
    pub(crate) fn release_table_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(press) = self.table_controls.press.take() else {
            return false;
        };
        self.begin_input();
        if let Press::Drag(drag) = &press
            && drag.moves
            && let Some(command) = drag.command()
        {
            self.keep_selection_in_table(drag.handles.cell, window);
            if self.run_command(command, cx).is_ok() {
                window.notify_text_input_changed(&self.focus_handle);
            }
        }
        if !matches!(&press, Press::Drag(drag) if drag.grip == Grip::Resize) {
            self.show_mini_toolbar(None);
        }
        cx.notify();
        true
    }

    /// Ends a drag of a handle of a table without a change, as Escape and the window's loss of
    /// its activation do; whether a press on a control of a table lasted.
    pub(crate) fn cancel_table_control(&mut self, cx: &mut Context<Self>) -> bool {
        let lasted = self.table_controls.press.take().is_some();
        if lasted {
            cx.notify();
        }
        lasted
    }

    /// Selects the part `part` of the table from the cell that holds `anchor` to the cell that
    /// holds `focus`, or of the cell of `anchor` alone: its cells, its rows, its columns or the
    /// whole table.
    fn select_table_part(
        &mut self,
        anchor: TextPlace,
        focus: Option<TextPlace>,
        part: TablePart,
        window: &mut Window,
    ) {
        let Some(anchor) = self.doc.edit_position_of(anchor) else {
            return;
        };
        let focus = focus
            .and_then(|focus| self.doc.edit_position_of(focus))
            .unwrap_or(anchor);
        self.set_session_selection(Selection::new(anchor, focus));
        if let Some(selection) = self.doc.session().table_part_selection(part) {
            self.set_session_selection(selection);
        }
        self.selection_to_core();
        self.caret_visible = true;
        window.notify_text_selection_changed(&self.focus_handle);
    }

    /// The table (`w:tbl`) and the cell (`w:tc`) of the source that hold the viewer core's place
    /// `place`.
    fn table_and_cell(&self, place: TextPlace) -> Option<(NodeKey, NodeKey)> {
        let position = self.doc.edit_position_of(place)?;
        let source = self.doc.source();
        let cell = source.cell_of(position.paragraph)?;
        Some((source.table_of(cell)?, cell))
    }

    /// Puts the caret in the cell of `place` unless the selection lies in its table already, so
    /// that a command of the table acts on that table.
    fn keep_selection_in_table(&mut self, place: TextPlace, window: &mut Window) {
        let Some((table, _)) = self.table_and_cell(place) else {
            return;
        };
        let source = self.doc.source();
        let focus = self.doc.session().selection().focus;
        let here = (source.cell_of(focus.paragraph)).and_then(|cell| source.table_of(cell));
        if here == Some(table) {
            return;
        }
        if let Some(at) = self.doc.edit_position_of(place) {
            self.set_session_selection(Selection::caret(at));
            self.selection_to_core();
            window.notify_text_selection_changed(&self.focus_handle);
        }
    }

    /// Adds the row or the column of a click on `inserter`, and selects it.
    fn insert_at(&mut self, inserter: &TableInserter, window: &mut Window, cx: &mut Context<Self>) {
        let (edit, part) = insertion(inserter);
        let Some((table, cell)) = self.table_and_cell(inserter.cell) else {
            return;
        };
        let Some((row, column)) = self.doc.source().cell_index(cell) else {
            return;
        };
        let Some(at) = self.doc.edit_position_of(inserter.cell) else {
            return;
        };
        self.begin_input();
        self.set_session_selection(Selection::caret(at));
        if self
            .run_command(EditorCommand::EditTable(edit), cx)
            .is_err()
        {
            return;
        }
        window.notify_text_input_changed(&self.focus_handle);
        let (row, column) = match edit {
            TableEdit::InsertRowBelow => (row + 1, 0),
            TableEdit::InsertRowAbove => (row, 0),
            TableEdit::InsertColumnRight => (row, column + 1),
            _ => (row, column),
        };
        let source = self.doc.source();
        let new = source.table_elements(table).ok().and_then(|elements| {
            let cell = elements.rows.get(row)?.cells.get(column)?.cell;
            Some(source.cell_contents(cell)?.start)
        });
        if let Some(start) = new {
            self.set_session_selection(Selection::caret(start));
            if let Some(selection) = self.doc.session().table_part_selection(part) {
                self.set_session_selection(selection);
            }
            self.selection_to_core();
            window.notify_text_selection_changed(&self.focus_handle);
        }
    }

    /// The controls of the tables that the pages show over the table under the pointer's point
    /// `at` of the viewport, or over the table of a drag of its handle, in the viewport's CSS
    /// pixels: its handles, the inserter under the pointer, and during a drag the outline of
    /// the table's new box. None while the session does not edit and away from the tables.
    pub(crate) fn table_controls_drawing(&self, at: (f64, f64)) -> Option<TableControlsDrawing> {
        if !self.edits() {
            return None;
        }
        let (handles, control, outline) = match &self.table_controls.press {
            Some(Press::Drag(drag)) => (
                drag.handles.clone(),
                None,
                drag.moves.then(|| drag.result()),
            ),
            Some(Press::Select { .. }) => return None,
            None => {
                let (handles, control) = self.table_at(at)?;
                (handles, control, None)
            }
        };
        let page = handles.page;
        let in_view = |(left, top, right, bottom): HandleBox| {
            self.viewport.page_rect_in_viewport(
                page,
                Rect {
                    left,
                    top,
                    width: right - left,
                    height: bottom - top,
                },
            )
        };
        let inserter = match control {
            Some(Control::Insert(inserter)) => {
                let (left, top, right, bottom) = handles.table;
                let line = if inserter.kind == TableLineKind::Row {
                    (left, inserter.at, right, inserter.at)
                } else {
                    (inserter.at, top, inserter.at, bottom)
                };
                Some(InserterDrawing {
                    circle: in_view(inserter.circle)?,
                    line: in_view(line)?,
                    across: inserter.kind == TableLineKind::Row,
                })
            }
            _ => None,
        };
        Some(TableControlsDrawing {
            move_handle: in_view(handles.move_handle)?,
            resize_handle: in_view(handles.resize_handle)?,
            hot: control,
            inserter,
            outline: outline.and_then(in_view),
        })
    }

    /// The element of the table cell (`w:tc`) that holds `place` of the body's text, from the
    /// head of its paragraph.
    fn cell_element_at(&self, place: TextPlace) -> Option<NodeKey> {
        if place.story != TextStory::Body {
            return None;
        }
        let paragraph = self.doc.body_source_paragraph(place.at.paragraph)?;
        self.doc.source().cell_of(paragraph)
    }

    /// Whether an active plain drag from `start_x` to viewport point `at` with core selection
    /// `range` stays strictly inside a single table cell's frame while moving past the end of its
    /// text into the cell's right padding, promoting to a single-cell selection before crossing
    /// into an adjacent cell.
    pub(crate) fn in_cell_right_padding(
        &self,
        range: Selection,
        at: (f64, f64),
        start_x: f64,
    ) -> bool {
        let source = self.doc.source();
        let Some(cell) = source.cell_of(range.anchor.paragraph) else {
            return false;
        };
        if source.cell_of(range.focus.paragraph) != Some(cell) {
            return false;
        }
        let Some(contents) = source.cell_contents(cell) else {
            return false;
        };
        if (range.focus.paragraph, range.focus.offset)
            != (contents.end.paragraph, contents.end.offset)
        {
            return false;
        }
        let Some((frame_vp, end_x)) = self.cell_right_padding_bounds(cell, contents.end, at) else {
            return false;
        };
        point_in_right_padding(
            frame_vp,
            end_x,
            at,
            start_x,
            range.is_collapsed(),
            contents.start == contents.end,
        )
    }

    /// The viewport frame of `cell` on the page under `at`, together with the viewport X edge of
    /// its text end `end_pos`.
    fn cell_right_padding_bounds(
        &self,
        cell: NodeKey,
        end_pos: EditPosition,
        at: (f64, f64),
    ) -> Option<(Rect, f64)> {
        let page = self.viewport.page_point_at(at)?.page;
        let cell_box = self
            .viewport
            .table_handles(page, HANDLE_SIDE)
            .into_iter()
            .flat_map(|handles| handles.cells)
            .find(|entry| self.cell_element_at(entry.cell) == Some(cell))?;
        let (left, top, right, bottom) = cell_box.frame;
        let frame_vp = self.viewport.page_rect_in_viewport(
            page,
            Rect {
                left,
                top,
                width: right - left,
                height: bottom - top,
            },
        )?;
        let end_place = self.doc.text_place_of(end_pos)?;
        let end_caret = self.viewport.caret_box_at(end_place)?;
        Some((frame_vp, end_caret.left))
    }

    /// The boxes in the viewport of the cells of the body's tables on the pages near the
    /// viewport that have a mark, each with that mark: `marks` gives the marks of the cells of a
    /// table by the table's element, none for a table without a marked cell, whose cells are
    /// then left alone.
    fn cell_boxes(
        &self,
        mut marks: impl FnMut(NodeKey) -> Option<Rc<CellMarks>>,
    ) -> Vec<(Rect, MarkKind)> {
        let source = self.doc.source();
        let pages: Vec<usize> = self
            .viewport
            .frame()
            .map(|frame| frame.pages.iter().map(|shown| shown.index).collect())
            .unwrap_or_default();
        let mut boxes = Vec::new();
        for page in pages {
            for handles in self.viewport.table_handles(page, HANDLE_SIDE) {
                let first_cell = self.cell_element_at(handles.cell);
                let table = first_cell.and_then(|cell| source.table_of(cell));
                let Some(marked) = table.and_then(&mut marks) else {
                    continue;
                };
                for cell in &handles.cells {
                    let kind = self
                        .cell_element_at(cell.cell)
                        .and_then(|found| marked.get(&found).copied());
                    let (left, top, right, bottom) = cell.frame;
                    let place = Rect {
                        left,
                        top,
                        width: right - left,
                        height: bottom - top,
                    };
                    if let Some(kind) = kind
                        && let Some(place) = self.viewport.page_rect_in_viewport(page, place)
                    {
                        boxes.push((place, kind));
                    }
                }
            }
        }
        boxes
    }

    /// The boxes in the viewport of the selected table cells on the pages near the viewport,
    /// which the pages mark in place of the selected text; none for a selection of text.
    pub(crate) fn selected_cell_boxes(&self) -> Option<Vec<Rect>> {
        let session = self.doc.session();
        session.selection().cells?;
        let block = session.selected_cell_block()?;
        let selected: Rc<CellMarks> = Rc::new(
            (block.cells.iter())
                .map(|cell| (*cell, MarkKind::Selection))
                .collect(),
        );
        let boxes = self.cell_boxes(|table| (table == block.table).then(|| Rc::clone(&selected)));
        Some(boxes.into_iter().map(|(place, _)| place).collect())
    }

    /// The window's boxes of the controls of a table that the last frame drew; none away from
    /// the tables.
    #[must_use]
    pub fn table_control_bounds(&self) -> Option<TableControlBounds> {
        let shown = self.table_controls.shown?;
        let origin = self.canvas_bounds().origin;
        Some(TableControlBounds {
            move_handle: window_bounds(origin, shown.move_handle),
            resize_handle: window_bounds(origin, shown.resize_handle),
            inserter: shown
                .inserter
                .map(|inserter| window_bounds(origin, inserter.circle)),
        })
    }

    /// The window's boxes of the cells of tracked table rows that the pages mark, each with
    /// whether a tracked change inserted its row (else deleted it).
    #[must_use]
    pub fn tracked_row_bounds(&self) -> Vec<(Bounds<Pixels>, bool)> {
        let origin = self.canvas_bounds().origin;
        self.tracked_row_fills()
            .into_iter()
            .map(|(place, kind)| (window_bounds(origin, place), kind == MarkKind::InsertedCell))
            .collect()
    }

    /// The boxes in the viewport that the selection shows: the selected table cells, or else
    /// the lines of the selected text.
    pub(crate) fn shown_selection_boxes(&self) -> Vec<Rect> {
        self.selected_cell_boxes()
            .unwrap_or_else(|| self.viewport.selection_boxes())
    }

    /// The boxes in the viewport of the cells of the table rows that a tracked change inserted
    /// or deleted (`w:trPr/w:ins`, `w:trPr/w:del`) on the pages near the viewport, each with
    /// its mark, so that the pages show the rows of a review in All Markup; none in Simple
    /// Markup and No Markup, which show the document with every change accepted. The cells of a
    /// table without a tracked row are left alone.
    pub(crate) fn tracked_row_fills(&self) -> Vec<(Rect, MarkKind)> {
        if self.doc.session().view_state().markup_display != MarkupDisplay::All {
            return Vec::new();
        }
        let of = (self.viewport.document_epoch(), self.doc.source());
        let mut tracked = self.table_controls.tracked_rows.borrow_mut();
        self.cell_boxes(|table| tracked.of_table(of, table))
    }
}

/// Whether `at` lies strictly inside `frame_vp` and past `end_x` into the cell's right padding
/// for a drag that began at `start_x`.
fn point_in_right_padding(
    frame_vp: Rect,
    end_x: f64,
    at: (f64, f64),
    start_x: f64,
    collapsed: bool,
    empty_cell: bool,
) -> bool {
    let gap = (frame_vp.right() - end_x).max(0.0);
    if gap <= 1.0 {
        return false;
    }
    let threshold = (gap * 0.25).min(4.0);
    let inside = at.0 > frame_vp.left
        && at.0 < frame_vp.right()
        && at.1 >= frame_vp.top
        && at.1 <= frame_vp.bottom();
    let past_text = at.0 >= end_x + threshold;
    let entered = !collapsed || (empty_cell && at.0 > start_x) || start_x <= end_x + threshold;
    inside && past_text && entered
}

/// The cells of the rows of `table` that a tracked change inserted or deleted, each with its
/// mark.
fn tracked_cells(source: &SourceDocument, table: NodeKey) -> CellMarks {
    let Ok(elements) = source.table_elements(table) else {
        return CellMarks::new();
    };
    let mut cells = CellMarks::new();
    for row in &elements.rows {
        let mark = row
            .properties
            .iter()
            .find_map(|property| match property.name.as_str() {
                "w:ins" => Some(MarkKind::InsertedCell),
                "w:del" => Some(MarkKind::DeletedCell),
                _ => None,
            });
        if let Some(mark) = mark {
            cells.extend(row.cells.iter().map(|cell| (cell.cell, mark)));
        }
    }
    cells
}
