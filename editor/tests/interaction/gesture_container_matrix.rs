//! Shared Gesture x Container x Mode matrix test suite.
//!
//! Exercises click, double-click, triple-click, Ctrl+click (sentence), Shift+End, Ctrl+A,
//! intra-cell drags (start->mid, start->end-of-text, start->right-padding, right-padding->back),
//! left-inside `CELL_ZONE` single-click, cross-cell border drags, and Copy/Delete isolation
//! across:
//! - Containers: body paragraph (including right before a table), single-paragraph table cell,
//!   multi-paragraph table cell, horizontally merged cell, header, footer, and footnote.
//! - Modes: Editing, Suggesting, Viewing, and Commenter.
//!
//! Enforces strict container-containment invariants:
//! - Any single-point gesture or drag staying strictly inside cell `C`'s visual frame keeps both
//!   anchor and focus inside `C` and `selected_cell_block().cells.len() <= 1`.
//! - Dragging past `C`'s text end into `C`'s right padding promotes cleanly to `TablePart::Cells`
//!   of `[C]` alone before crossing the cell border.
//! - Crossing into adjacent cell `C2`'s frame expands to `[C, C2]`.
//! - Copy and Delete on a single-cell selection never copy or alter adjacent cells.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use f_office::TextStory;
use f_office_editor::clipboard;
use f_office_editor::contract::{
    Affinity, DocHost, EditPosition, EditingAccess, EditingMode, EditorCommand, HeaderPages,
    HostAction, HostCapabilities, NodeKey, NullHost, StoryKey, SyncStatus, TablePart, ZoomLevel,
};
use f_office_editor::host::AppHost;
use f_office_editor::view::{EditorView, HANDLE_SIDE};
use gpui::{
    App, ClipboardItem, Entity, Focusable as _, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};

use crate::support::{
    ShellRig, built, dispatch, open_shell_of, secondary_key, secondary_modifiers, typed, with_body,
};
use crate::table_lines::{scale, window_point};

/// The four editing/access modes covered by the matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatrixMode {
    Editing,
    Suggesting,
    Viewing,
    Commenter,
}

impl MatrixMode {
    const ALL: [Self; 4] = [
        Self::Editing,
        Self::Suggesting,
        Self::Viewing,
        Self::Commenter,
    ];

    const fn role(self) -> (EditingAccess, EditingMode) {
        match self {
            Self::Editing => (EditingAccess::Edit, EditingMode::Editing),
            Self::Suggesting => (EditingAccess::Edit, EditingMode::Suggesting),
            Self::Viewing => (EditingAccess::View, EditingMode::Viewing),
            Self::Commenter => (EditingAccess::Comment, EditingMode::Suggesting),
        }
    }
}

/// Host whose room role can be switched between matrix modes.
#[derive(Default)]
struct MatrixHost {
    host: NullHost,
    access: Rc<Cell<EditingAccess>>,
}

impl DocHost for MatrixHost {
    fn capabilities(&self) -> HostCapabilities {
        self.host.capabilities()
    }

    fn document_title(&self) -> &str {
        self.host.document_title()
    }

    fn sync_status(&self) -> SyncStatus {
        self.host.sync_status()
    }

    fn connected_agent_count(&self) -> usize {
        self.host.connected_agent_count()
    }

    fn send_action(&mut self, action: HostAction) {
        self.host.send_action(action);
    }

    fn save_docx(&mut self, docx: &[u8]) -> Result<(), String> {
        self.host.save_docx(docx)
    }
}

impl AppHost for MatrixHost {
    fn editing_access(&self) -> EditingAccess {
        self.access.get()
    }

    fn revision_author(&self, _: &App) -> Option<String> {
        Some("Ada".to_owned())
    }
}

/// Dismisses any floating on-page overlay (mini toolbar, paste chip, tracked change card) so a
/// subsequent click lands on the document canvas rather than an overlay button.
pub(crate) fn dismiss_overlays(view: &Entity<EditorView>, cx: &mut VisualTestContext) {
    let has_overlay = view.read_with(cx, |v, _| {
        let controls = v.page_controls();
        controls.mini.is_some() || controls.paste.is_some() || controls.change.is_some()
    });
    if has_overlay {
        // Escape goes to the element with the keyboard, which a click on the toolbar moved there.
        cx.update(|window, cx| {
            let focus = view.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

/// Switches the mounted editor shell to `mode`.
fn set_mode(
    rig: &ShellRig<MatrixHost>,
    access_slot: &Rc<Cell<EditingAccess>>,
    mode: MatrixMode,
    cx: &mut VisualTestContext,
) {
    let (access, edit_mode) = mode.role();
    access_slot.set(EditingAccess::Edit);
    rig.hosted.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    dispatch(
        &rig.view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Editing),
    );
    access_slot.set(access);
    rig.hosted.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let _ = rig.view.update(cx, |view, cx| {
        view.dispatch(EditorCommand::SetEditingMode(edit_mode), cx)
    });
    cx.run_until_parked();
}

/// A body paragraph before a 3x3 table (row 0: single-paragraph cell + neighbors; row 1:
/// multi-paragraph cell + neighbors; row 2: 2-column horizontally merged cell + neighbor),
/// followed by a trailing body paragraph.
fn table_matrix_docx() -> Vec<u8> {
    let body = concat!(
        "<w:p><w:r><w:t>Body lead sentence. Body tail.</w:t></w:r></w:p>",
        "<w:tbl>",
        "<w:tblPr><w:tblW w:w=\"9000\" w:type=\"dxa\"/></w:tblPr>",
        "<w:tblGrid>",
        "<w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/>",
        "</w:tblGrid>",
        // Row 0: single-paragraph cell + right neighbor
        "<w:tr>",
        "<w:tc><w:p><w:r><w:t>Alpha beta. Gamma.</w:t></w:r></w:p></w:tc>",
        "<w:tc><w:p><w:r><w:t>RightOne</w:t></w:r></w:p></w:tc>",
        "<w:tc><w:p><w:r><w:t>FarOne</w:t></w:r></w:p></w:tc>",
        "</w:tr>",
        // Row 1: multi-paragraph cell + right neighbor
        "<w:tr>",
        "<w:tc>",
        "<w:p><w:r><w:t>Multi one. More.</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>Multi two. Last.</w:t></w:r></w:p>",
        "</w:tc>",
        "<w:tc><w:p><w:r><w:t>RightTwo</w:t></w:r></w:p></w:tc>",
        "<w:tc><w:p><w:r><w:t>FarTwo</w:t></w:r></w:p></w:tc>",
        "</w:tr>",
        // Row 2: horizontally merged cell (2 cols) + right neighbor
        "<w:tr>",
        "<w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr>",
        "<w:p><w:r><w:t>Merged cell. Tail.</w:t></w:r></w:p></w:tc>",
        "<w:tc><w:p><w:r><w:t>RightThree</w:t></w:r></w:p></w:tc>",
        "</w:tr>",
        "</w:tbl>",
        "<w:p><w:r><w:t>After table.</w:t></w:r></w:p>",
    );
    with_body(body)
}

/// Document containing body, header, footer, and footnote stories.
fn stories_matrix_docx() -> Vec<u8> {
    built(&[
        typed("Body first. Body second."),
        EditorCommand::InsertFootnote,
        typed("Note first. Note second."),
        EditorCommand::LeaveStory,
        EditorCommand::InsertHeader(HeaderPages::Default),
        typed("Header first. Header second."),
        EditorCommand::LeaveStory,
        EditorCommand::InsertFooter(HeaderPages::Default),
        typed("Footer first. Footer second."),
        EditorCommand::LeaveStory,
    ])
}

/// Window coordinates for a single table cell on page 0.
struct CellPoints {
    cell: NodeKey,
    start: Point<Pixels>,
    mid: Point<Pixels>,
    end_text: Point<Pixels>,
    right_pad: Point<Pixels>,
    left_zone: Point<Pixels>,
    center: Point<Pixels>,
    /// Start point of the first paragraph when the cell has multiple paragraphs.
    first_para_mid: Point<Pixels>,
}

/// Finds the table cell (`w:tc`) containing `needle` in its text.
fn find_cell_with(view: &Entity<EditorView>, cx: &mut VisualTestContext, needle: &str) -> NodeKey {
    view.read_with(cx, |view, _| {
        let source = view.session().source();
        source
            .paragraphs()
            .into_iter()
            .find_map(|para| {
                let text = source.text(para).ok()?.text().to_owned();
                text.contains(needle).then(|| source.cell_of(para))?
            })
            .unwrap_or_else(|| panic!("no table cell containing {needle:?}"))
    })
}

/// Plain text of all paragraphs inside `cell`.
fn cell_text(view: &Entity<EditorView>, cx: &mut VisualTestContext, cell: NodeKey) -> String {
    view.read_with(cx, |view, _| {
        let source = view.session().source();
        let range = source.cell_contents(cell).expect("cell has contents");
        source.plain_text(Some(range))
    })
}

/// Window point of the caret at `EditPosition`.
fn edit_pos_point(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    pos: EditPosition,
) -> Point<Pixels> {
    view.read_with(cx, |view, _| {
        let place = view
            .doc()
            .text_place_of(pos)
            .expect("edit position maps to text place");
        let rect = view
            .viewport()
            .caret_box_at(place)
            .expect("caret box exists on page");
        let origin = view.canvas_bounds().origin;
        point(
            origin.x + px(rect.left as f32),
            origin.y + px((rect.top + rect.height / 2.0) as f32),
        )
    })
}

/// Computes exact window coordinates inside `cell` (start, mid, end-of-text, right-padding,
/// left `CELL_ZONE`, and center).
fn cell_points(view: &Entity<EditorView>, cx: &mut VisualTestContext, cell: NodeKey) -> CellPoints {
    let (frame_pt, start_pos, mid_pos, end_pos, first_mid_pos) = view.read_with(cx, |view, _| {
        let source = view.session().source();
        let contents = source.cell_contents(cell).expect("cell contents");
        let first_len = source.text(contents.start.paragraph).unwrap().text().len();
        let last_len = source.text(contents.end.paragraph).unwrap().text().len();
        let first_mid = EditPosition::new(
            contents.start.paragraph,
            (first_len / 2).max(1).min(first_len),
            Affinity::After,
        );
        let last_mid = EditPosition::new(
            contents.end.paragraph,
            (last_len / 2).max(1).min(last_len),
            Affinity::After,
        );
        let frame = view
            .viewport()
            .table_handles(0, HANDLE_SIDE)
            .into_iter()
            .flat_map(|h| h.cells)
            .find(|entry| {
                entry.cell.story == TextStory::Body
                    && view
                        .doc()
                        .body_source_paragraph(entry.cell.at.paragraph)
                        .and_then(|p| source.cell_of(p))
                        == Some(cell)
            })
            .expect("cell frame on page 0")
            .frame;
        (frame, contents.start, last_mid, contents.end, first_mid)
    });
    let page_scale = scale(view, cx);
    let left_edge = window_point(view, cx, (frame_pt.0, frame_pt.1));
    let right_edge = window_point(view, cx, (frame_pt.2, frame_pt.3));
    let start_raw = edit_pos_point(view, cx, start_pos);
    // Keep start strictly right of the 8 px CELL_ZONE while still on the first character.
    let start = point(start_raw.x.max(left_edge.x + px(9.5)), start_raw.y);
    let mid = edit_pos_point(view, cx, mid_pos);
    let first_para_mid = edit_pos_point(view, cx, first_mid_pos);
    let end_text = edit_pos_point(view, cx, end_pos);
    let pad_x = (f32::from(end_text.x) + f32::from(right_edge.x)) / 2.0;
    let right_pad = point(
        px(pad_x
            .max(f32::from(end_text.x) + 8.0)
            .min(f32::from(right_edge.x) - 3.0)),
        end_text.y,
    );
    let gap = 4.0 / page_scale;
    let left_zone = window_point(
        view,
        cx,
        (frame_pt.0 + gap, f64::midpoint(frame_pt.1, frame_pt.3)),
    );
    let center = window_point(
        view,
        cx,
        (
            f64::midpoint(frame_pt.0, frame_pt.2),
            f64::midpoint(frame_pt.1, frame_pt.3),
        ),
    );
    CellPoints {
        cell,
        start,
        mid,
        end_text,
        right_pad,
        left_zone,
        center,
        first_para_mid,
    }
}

/// Draws the frames that wait: a canvas of another width centers its page one frame later, and
/// the frame comes when the clock moves on.
pub(crate) fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

/// Clicks `clicks` times (`1..=3`) at `at` with `modifiers`, after advancing the clock so
/// previous clicks never coalesce.
pub(crate) fn click_n(
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    clicks: usize,
    modifiers: Modifiers,
) {
    cx.executor().advance_clock(Duration::from_secs(1));
    for click_count in 1..=clicks {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count,
        });
    }
    cx.run_until_parked();
}

/// Drags smoothly from `from` to `to` in 4 steps and releases.
pub(crate) fn drag_points(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for step in 1..=4 {
        let t = step as f32 / 4.0;
        let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

/// Asserts that the selection's anchor and focus stay strictly inside `cell`, and that its block
/// of cells is `cell` alone, or with the cells that a vertical merge joins to it.
pub(crate) fn assert_contained_in_cell(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    cell: NodeKey,
    label: &str,
) {
    view.read_with(cx, |view, _| {
        let session = view.session();
        let source = session.source();
        let sel = session.selection();
        assert_eq!(session.active_story(), StoryKey::Body, "{label}: story");
        assert_eq!(
            source.cell_of(sel.anchor.paragraph),
            Some(cell),
            "{label}: anchor leaked out of cell"
        );
        assert_eq!(
            source.cell_of(sel.focus.paragraph),
            Some(cell),
            "{label}: focus leaked out of cell"
        );
        let block = session
            .selected_cell_block()
            .expect("selection in cell has a cell block");
        let own = source
            .cell_block(cell, cell, TablePart::Cells)
            .expect("the cell has a block");
        assert_eq!(
            block.cells, own.cells,
            "{label}: selected_cell_block leaked to extra cells"
        );
    });
}

/// Asserts whole-cell `TablePart::Cells` selection of `[cell]` alone.
fn assert_single_cell_selected(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    cell: NodeKey,
    label: &str,
) {
    assert_contained_in_cell(view, cx, cell, label);
    let sel = view.read_with(cx, |view, _| view.session().selection());
    assert_eq!(
        sel.cells,
        Some(TablePart::Cells),
        "{label}: expected TablePart::Cells single-cell promotion, got sel={sel:?}"
    );
}

/// Asserts whole-cell `TablePart::Cells` selection of exactly `[c1, c2]`.
fn assert_two_cells_selected(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    c1: NodeKey,
    c2: NodeKey,
    label: &str,
) {
    view.read_with(cx, |view, _| {
        let session = view.session();
        assert_eq!(
            session.selection().cells,
            Some(TablePart::Cells),
            "{label}: expected TablePart::Cells"
        );
        let block = session.selected_cell_block().expect("two-cell block");
        assert_eq!(block.cells, vec![c1, c2], "{label}: expected [c1, c2]");
    });
}

/// Verifies every single-point gesture (click, double-click, triple-click, Ctrl+click, Shift+End,
/// Ctrl+A, and left-inside `CELL_ZONE`) inside `pts`.
fn check_cell_point_gestures(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    pts: &CellPoints,
    tag: &str,
) {
    let ctrl = secondary_modifiers(cx);
    // 1. Single click
    click_n(cx, pts.mid, 1, Modifiers::none());
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} click"));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None
    );

    // 2. Double click (word)
    dismiss_overlays(view, cx);
    click_n(cx, pts.mid, 2, Modifiers::none());
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} double-click"));
    assert!(view.read_with(cx, |v, _| !v.session().selection().is_collapsed()));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None
    );

    // 3. Triple click (paragraph) on both first and last paragraph — must NEVER bleed to cell 2!
    for (p_name, pt) in [("first-para", pts.first_para_mid), ("last-para", pts.mid)] {
        dismiss_overlays(view, cx);
        click_n(cx, pt, 3, Modifiers::none());
        assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} triple-click {p_name}"));
        assert!(view.read_with(cx, |v, _| !v.session().selection().is_collapsed()));
        assert_eq!(
            view.read_with(cx, |v, _| v.session().selection().cells),
            None
        );
    }

    // 4. Ctrl+click (sentence) on last paragraph
    dismiss_overlays(view, cx);
    click_n(cx, pts.mid, 1, ctrl);
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} ctrl-click"));
    assert!(view.read_with(cx, |v, _| !v.session().selection().is_collapsed()));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None
    );

    // 5. Shift+End from start of cell
    dismiss_overlays(view, cx);
    click_n(cx, pts.start, 1, Modifiers::none());
    cx.simulate_keystrokes("shift-end");
    cx.run_until_parked();
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} shift-end"));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None
    );

    // 6. Left-inside CELL_ZONE single-click -> single-cell TablePart::Cells
    dismiss_overlays(view, cx);
    click_n(cx, pts.left_zone, 1, Modifiers::none());
    assert_single_cell_selected(view, cx, pts.cell, &format!("{tag} CELL_ZONE click"));

    // 7. Ctrl+A selects whole body story cleanly, then click to collapse before drag checks.
    cx.simulate_keystrokes(&secondary_key("secondary-a"));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.session().active_story()),
        StoryKey::Body,
        "{tag} ctrl-a story"
    );
    click_n(cx, pts.mid, 1, Modifiers::none());
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} collapse after ctrl-a"));
}

/// Verifies intra-cell drags (`start->mid`, `start->end-of-text`, `start->right-padding`,
/// right-padding->back demotion) and cross-cell border drag (`cell -> neighbor`).
fn check_cell_drag_gestures(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    pts: &CellPoints,
    neighbor: &CellPoints,
    tag: &str,
) {
    // 1. start -> mid: partial text selection inside cell, NOT whole-cell
    click_n(cx, pts.start, 1, Modifiers::none());
    drag_points(cx, pts.start, pts.mid);
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} drag start->mid"));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None,
        "{tag} start->mid must stay text selection"
    );

    // 2. start -> end-of-text: full text selection inside cell, NOT whole-cell yet
    click_n(cx, pts.start, 1, Modifiers::none());
    drag_points(cx, pts.start, pts.end_text);
    assert_contained_in_cell(
        view,
        cx,
        pts.cell,
        &format!("{tag} drag start->end-of-text"),
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None,
        "{tag} start->end-of-text must stay text selection"
    );

    // 3. start -> right-padding (strictly inside cell's frame): promotes cleanly to [cell]!
    click_n(cx, pts.start, 1, Modifiers::none());
    drag_points(cx, pts.start, pts.right_pad);
    assert_single_cell_selected(view, cx, pts.cell, &format!("{tag} drag start->right-pad"));

    // 4. Drag into right-padding, then drag back onto end-of-text before releasing: demotes back!
    click_n(cx, pts.start, 1, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.simulate_mouse_down(pts.start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(pts.end_text, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(pts.right_pad, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_single_cell_selected(
        view,
        cx,
        pts.cell,
        &format!("{tag} live drag in right-padding"),
    );
    cx.simulate_mouse_move(pts.end_text, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(pts.end_text, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} drag back to text"));
    assert_eq!(
        view.read_with(cx, |v, _| v.session().selection().cells),
        None,
        "{tag} dragging back from right-padding must demote to text selection"
    );

    // 5. Cross-cell border drag from cell into neighbor: selects [cell, neighbor]!
    click_n(cx, pts.start, 1, Modifiers::none());
    drag_points(cx, pts.start, neighbor.center);
    assert_two_cells_selected(
        view,
        cx,
        pts.cell,
        neighbor.cell,
        &format!("{tag} cross-cell drag"),
    );
}

/// The three target cells paired with their immediate right-hand neighbors.
fn table_cell_pairs(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
) -> [(&'static str, NodeKey, NodeKey); 3] {
    [
        (
            "single-para",
            find_cell_with(view, cx, "Alpha beta"),
            find_cell_with(view, cx, "RightOne"),
        ),
        (
            "multi-para",
            find_cell_with(view, cx, "Multi one"),
            find_cell_with(view, cx, "RightTwo"),
        ),
        (
            "merged",
            find_cell_with(view, cx, "Merged cell"),
            find_cell_with(view, cx, "RightThree"),
        ),
    ]
}

#[gpui::test]
fn table_cell_gestures_and_containment_across_all_modes(cx: &mut TestAppContext) {
    let host = MatrixHost::default();
    let access = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &table_matrix_docx(), host);
    let view = &rig.view;
    let pairs = table_cell_pairs(view, cx);

    for mode in MatrixMode::ALL {
        set_mode(&rig, &access, mode, cx);
        for &(kind, cell, neighbor) in &pairs {
            dismiss_overlays(view, cx);
            let pts = cell_points(view, cx, cell);
            let nbr = cell_points(view, cx, neighbor);
            let tag = format!("{mode:?}/{kind}");
            check_cell_point_gestures(view, cx, &pts, &tag);
            dismiss_overlays(view, cx);
            check_cell_drag_gestures(view, cx, &pts, &nbr, &tag);
        }
    }
}

/// Verifies Copy and Delete on a single-cell selection (both right-padding drag and triple-click)
/// never copy or alter the adjacent cell.
fn check_copy_and_delete_isolation(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    pts: &CellPoints,
    neighbor: NodeKey,
    mode: MatrixMode,
    tag: &str,
) {
    let neighbor_before = cell_text(view, cx, neighbor);
    let cell_before = cell_text(view, cx, pts.cell);

    // Select single cell via right-padding drag.
    drag_points(cx, pts.start, pts.right_pad);
    assert_single_cell_selected(view, cx, pts.cell, &format!("{tag} select before copy"));

    // Copy must capture ONLY cell's text and never adjacent cell's text.
    cx.write_to_clipboard(ClipboardItem::new_string("SENTINEL".to_owned()));
    dispatch(view, cx, EditorCommand::Copy);
    let item = cx
        .read_from_clipboard()
        .expect("clipboard holds copied cell");
    let copied = clipboard::payload_of_item(&item)
        .plain_text
        .replace("\r\n", "\n");
    assert!(
        !copied.contains(&neighbor_before),
        "{tag} copy leaked neighbor text: {copied:?}"
    );
    assert_eq!(
        copied, cell_before,
        "{tag} copy should match single cell text"
    );

    // Delete on single-cell selection must NEVER alter adjacent cell.
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert_eq!(
        cell_text(view, cx, neighbor),
        neighbor_before,
        "{tag} Delete altered adjacent cell"
    );
    match mode {
        MatrixMode::Editing => {
            assert_eq!(
                cell_text(view, cx, pts.cell),
                "",
                "{tag} Delete clears selected cell in Editing"
            );
            dispatch(view, cx, EditorCommand::Undo);
            assert_eq!(cell_text(view, cx, pts.cell), cell_before);
        }
        MatrixMode::Suggesting | MatrixMode::Commenter => {
            assert!(
                view.read_with(cx, |v, _| !v
                    .session()
                    .source()
                    .tracked_changes()
                    .is_empty()),
                "{tag} Delete records tracked deletion in {mode:?}"
            );
            dispatch(view, cx, EditorCommand::Undo);
        }
        MatrixMode::Viewing => {
            assert_eq!(
                cell_text(view, cx, pts.cell),
                cell_before,
                "{tag} Delete must be a no-op in Viewing"
            );
        }
    }

    // Triple-click + Copy + Delete must also never touch adjacent cell.
    click_n(cx, pts.mid, 3, Modifiers::none());
    assert_contained_in_cell(view, cx, pts.cell, &format!("{tag} triple-click"));
    dispatch(view, cx, EditorCommand::Copy);
    let item = cx
        .read_from_clipboard()
        .expect("clipboard holds triple-click copy");
    let copied = clipboard::payload_of_item(&item).plain_text;
    assert!(
        !copied.contains(&neighbor_before),
        "{tag} triple-click copy leaked neighbor: {copied:?}"
    );
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert_eq!(
        cell_text(view, cx, neighbor),
        neighbor_before,
        "{tag} triple-click Delete altered neighbor"
    );
    if mode != MatrixMode::Viewing {
        dispatch(view, cx, EditorCommand::Undo);
    }
}

#[gpui::test]
fn single_cell_copy_and_delete_never_touch_adjacent_cells_across_all_modes(
    cx: &mut TestAppContext,
) {
    let host = MatrixHost::default();
    let access = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &table_matrix_docx(), host);
    let view = &rig.view;
    let pairs = table_cell_pairs(view, cx);

    for mode in MatrixMode::ALL {
        set_mode(&rig, &access, mode, cx);
        for &(kind, cell, neighbor) in &pairs {
            dismiss_overlays(view, cx);
            let pts = cell_points(view, cx, cell);
            let tag = format!("{mode:?}/{kind}");
            check_copy_and_delete_isolation(view, cx, &pts, neighbor, mode, &tag);
        }
    }
}

/// Points inside the first paragraph of `story`: start, middle, and end.
fn story_points(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    story: StoryKey,
) -> (Point<Pixels>, Point<Pixels>, Point<Pixels>) {
    let (start_pos, mid_pos, end_pos) = view.read_with(cx, |view, _| {
        let source = view.session().source();
        let range = source.story_range(story).expect("story has range");
        let para = range.start.paragraph;
        let len = source.text(para).unwrap().text().len();
        (
            EditPosition::new(para, 1.min(len), Affinity::After),
            EditPosition::new(para, (len / 2).max(1).min(len), Affinity::After),
            EditPosition::new(para, len, Affinity::After),
        )
    });
    (
        edit_pos_point(view, cx, start_pos),
        edit_pos_point(view, cx, mid_pos),
        edit_pos_point(view, cx, end_pos),
    )
}

/// Asserts both ends of the selection stay strictly inside `story`.
pub(crate) fn assert_contained_in_story(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    story: StoryKey,
    label: &str,
) {
    view.read_with(cx, |view, _| {
        let session = view.session();
        let source = session.source();
        let sel = session.selection();
        assert_eq!(session.active_story(), story, "{label}: active story");
        assert_eq!(
            source.story_of(sel.anchor.paragraph),
            Some(story),
            "{label}: anchor story"
        );
        assert_eq!(
            source.story_of(sel.focus.paragraph),
            Some(story),
            "{label}: focus story"
        );
    });
}

/// Exercises click, double-click, triple-click, Ctrl+click, Shift+End, Ctrl+A, and drags inside
/// `story` (body, header, footer, or footnote).
fn check_story_gestures(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    story: StoryKey,
    tag: &str,
) {
    let ctrl = secondary_modifiers(cx);
    let (start, mid, end) = story_points(view, cx, story);

    for (name, clicks, mods) in [
        ("click", 1, Modifiers::none()),
        ("double-click", 2, Modifiers::none()),
        ("triple-click", 3, Modifiers::none()),
        ("ctrl-click", 1, ctrl),
    ] {
        click_n(cx, mid, clicks, mods);
        assert_contained_in_story(view, cx, story, &format!("{tag} {name}"));
    }

    click_n(cx, start, 1, Modifiers::none());
    cx.simulate_keystrokes("shift-end");
    cx.run_until_parked();
    assert_contained_in_story(view, cx, story, &format!("{tag} shift-end"));

    drag_points(cx, start, mid);
    assert_contained_in_story(view, cx, story, &format!("{tag} drag start->mid"));

    drag_points(cx, start, end);
    assert_contained_in_story(view, cx, story, &format!("{tag} drag start->end"));

    cx.simulate_keystrokes(&secondary_key("secondary-a"));
    cx.run_until_parked();
    assert_contained_in_story(view, cx, story, &format!("{tag} ctrl-a"));
}

#[gpui::test]
fn body_and_non_body_story_gestures_across_all_modes(cx: &mut TestAppContext) {
    let host = MatrixHost::default();
    let access = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &stories_matrix_docx(), host);
    let view = &rig.view;
    // Show the entire page so header, body, footnote, and footer are all on-screen.
    dispatch(view, cx, EditorCommand::SetZoom(ZoomLevel::Percent(50)));

    let stories: Vec<StoryKey> = view.read_with(cx, |view, _| {
        let mut all = vec![StoryKey::Body];
        all.extend(
            view.session()
                .source()
                .stories()
                .into_iter()
                .filter(|story| *story != StoryKey::Body),
        );
        all
    });
    assert!(
        stories.iter().any(|s| matches!(s, StoryKey::Header(_)))
            && stories.iter().any(|s| matches!(s, StoryKey::Footer(_)))
            && stories.iter().any(|s| matches!(s, StoryKey::Footnote(_))),
        "expected body, header, footer, and footnote: {stories:?}"
    );

    for mode in MatrixMode::ALL {
        for &story in &stories {
            // Enter story in Editing mode first (Viewing blocks EnterStory only if refused;
            // Entering before switching mode matches real reading/editing in that story).
            set_mode(&rig, &access, MatrixMode::Editing, cx);
            dispatch(view, cx, EditorCommand::EnterStory(story));
            set_mode(&rig, &access, mode, cx);
            let tag = format!("{mode:?}/{story:?}");
            check_story_gestures(view, cx, story, &tag);
        }
    }
}

#[gpui::test]
fn body_paragraph_before_table_never_bleeds_into_first_cell(cx: &mut TestAppContext) {
    let host = MatrixHost::default();
    let access = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &table_matrix_docx(), host);
    let view = &rig.view;
    let body_para = view.read_with(cx, |v, _| v.session().source().paragraphs()[0]);
    let mid = edit_pos_point(view, cx, EditPosition::new(body_para, 22, Affinity::After));
    let ctrl = secondary_modifiers(cx);

    for mode in MatrixMode::ALL {
        set_mode(&rig, &access, mode, cx);
        for (name, clicks, mods) in [
            ("triple-click", 3, Modifiers::none()),
            ("ctrl-click", 1, ctrl),
        ] {
            click_n(cx, mid, clicks, mods);
            view.read_with(cx, |v, _| {
                let source = v.session().source();
                let sel = v.session().selection();
                assert_eq!(
                    source.cell_of(sel.anchor.paragraph),
                    None,
                    "{mode:?} {name}: anchor bled into table"
                );
                assert_eq!(
                    source.cell_of(sel.focus.paragraph),
                    None,
                    "{mode:?} {name}: focus bled into table"
                );
            });
        }
    }
}
