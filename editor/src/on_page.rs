//! The view's side of what shows on the pages beside the text (**Mini toolbar**, **Paste
//! options**) and the drag of the selected text, as in Word.
//!
//! The mini toolbar comes with a selection that the pointer made and with the page menu. It
//! stays while the selection is the one that it came with, so that its own commands keep it, and
//! goes with a key, a scroll, a press and Escape. The paste options come from the session
//! ([`EditorSession::paste_offer`]); a press and release of Ctrl alone opens and closes them.
//!
//! A press in the selected text waits for what the pointer does: a move drags the text, with a
//! caret where the release puts it, and a release without a move is the press's own click. A
//! press in a selected block of whole cells drags their contents in the same way, to the cells
//! of the same shape from the cell of the release.
//!
//! [`EditorSession::paste_offer`]: crate::contract::EditorSession::paste_offer

use f_office_docs::{Rect, TextPlace};
use gpui::{Bounds, Context, Modifiers, MouseDownEvent, Pixels, Point, Window, size};

use crate::contract::{
    CommandOutcome, Down, EditingMode, EditorCommand, MarkupDisplay, PasteFormat, PointerEvent,
    PointerKind, Selection, TablePart,
};
use crate::objects::{DRAG_START, ObjectOnPage};
use crate::view::EditorView;
use crate::viewport::paint::{viewport_point, window_bounds};

/// How near a side of the pages' view a drag scrolls them, in CSS pixels.
const SCROLL_EDGE: f64 = 24.0;

/// How far a drag near a side scrolls the pages for each move of the pointer, in CSS pixels.
const SCROLL_STEP: f64 = 16.0;

/// A press in the selected text that can drag it.
#[derive(Clone, Copy, Debug)]
struct TextDrag {
    /// The press.
    down: Down,
    /// Whether the pointer moved far enough to drag.
    moves: bool,
    /// Whether the release copies the text.
    copies: bool,
    /// Where the release puts the text.
    drop: Option<TextPlace>,
}

/// The mini toolbar's selection and its place.
#[derive(Clone, Copy, Debug)]
struct MiniToolbar {
    /// The selection that it came with.
    selection: Selection,
    /// The pointer's place in the window when it came with the page menu, none above the
    /// selection.
    menu: Option<Point<Pixels>>,
}

/// What the view keeps of the controls on the pages.
#[derive(Default)]
pub(crate) struct OnPage {
    drag: Option<TextDrag>,
    mini: Option<MiniToolbar>,
    /// The selection of the click that chose a tracked change, whose card shows while it stays.
    change: Option<Selection>,
    /// Whether the paste options are open.
    paste_open: bool,
    /// Whether Ctrl is held and nothing else happened since it went down.
    control_alone: bool,
}

/// The mini toolbar as the chrome shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiniToolbarPlace {
    /// The box in the window that it lies above: of the selection, or of the pointer's place
    /// when the page menu came with it.
    pub anchor: Bounds<Pixels>,
    /// Whether the page menu came with it, below the anchor.
    pub over_menu: bool,
}

/// The card of a tracked change (**Change card**) as the chrome shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChangeCardPlace {
    /// The box in the window of the caret in the change.
    pub anchor: Bounds<Pixels>,
    /// The index of the change among those of the view's review items.
    pub change: usize,
}

/// The paste options as the chrome shows them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PasteOptionsPlace {
    /// The box in the window of the end of the pasted text.
    pub anchor: Bounds<Pixels>,
    /// The format that the pasted text has.
    pub format: PasteFormat,
    /// Whether the list of the formats is open.
    pub open: bool,
}

/// The controls that the chrome shows on the pages now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageControls {
    /// The box of the pages' view in the window.
    pub view: Bounds<Pixels>,
    /// The mini toolbar.
    pub mini: Option<MiniToolbarPlace>,
    /// The selected picture or shape, with its box in the window.
    pub object: Option<(Bounds<Pixels>, ObjectOnPage)>,
    /// The paste options.
    pub paste: Option<PasteOptionsPlace>,
    /// The card of the tracked change that a click chose.
    pub change: Option<ChangeCardPlace>,
}

impl EditorView {
    /// The controls that the chrome shows on the pages now; none over a view that shows paper
    /// only.
    #[must_use]
    pub fn page_controls(&self) -> PageControls {
        if self.viewport.paper_only() {
            return PageControls::default();
        }
        let origin = self.canvas_bounds().origin;
        PageControls {
            view: self.canvas_bounds(),
            mini: self.mini_toolbar_place(),
            object: self
                .object_on_page()
                .map(|object| (window_bounds(origin, object.place), object)),
            paste: self.paste_options_place(),
            change: self.change_card_place(),
        }
    }

    fn mini_toolbar_place(&self) -> Option<MiniToolbarPlace> {
        let mini = self.on_page.mini?;
        if self.doc.session().selection() != mini.selection || self.dragging_on_page() {
            return None;
        }
        if let Some(at) = mini.menu {
            return Some(MiniToolbarPlace {
                anchor: Bounds {
                    origin: at,
                    size: size(gpui::px(0.0), gpui::px(0.0)),
                },
                over_menu: true,
            });
        }
        // Above the first line of the selection that the pages show.
        let shown = f64::from(f32::from(self.canvas_bounds().size.height));
        let boxes = self.shown_selection_boxes();
        let first = boxes
            .into_iter()
            .filter(|line| line.bottom() > 0.0 && line.top < shown)
            .min_by(|one, other| one.top.total_cmp(&other.top))?;
        Some(MiniToolbarPlace {
            anchor: window_bounds(self.canvas_bounds().origin, first),
            over_menu: false,
        })
    }

    fn change_card_place(&self) -> Option<ChangeCardPlace> {
        let chosen = self.on_page.change?;
        if self.doc.session().selection() != chosen || self.dragging_on_page() {
            return None;
        }
        let change = self.tracked_change_at(chosen.range(self.doc.source()))?;
        let object = self.object_on_page();
        if object.as_ref().is_some_and(|object| object.dragged) {
            return None;
        }
        let caret = object
            .map(|object| object.place)
            .or_else(|| self.viewport.focus_box())?;
        let shown = f64::from(f32::from(self.canvas_bounds().size.height));
        (caret.bottom() > 0.0 && caret.top < shown).then(|| ChangeCardPlace {
            anchor: window_bounds(self.canvas_bounds().origin, caret),
            change,
        })
    }

    /// Shows the card of the tracked change at the caret that a click put into the text, or of the
    /// picture or shape that it selected, while the pages show the changes; none elsewhere.
    pub(crate) fn show_change_card(&mut self) {
        let session = self.doc.session();
        let selection = session.selection();
        let shown = session.view_state().markup_display != MarkupDisplay::None;
        self.on_page.change = (shown
            && (selection.is_collapsed() || self.selected_object().is_some()))
        .then_some(selection);
    }

    fn paste_options_place(&self) -> Option<PasteOptionsPlace> {
        let (end, format) = self.doc.session().paste_offer()?;
        let place = self.doc.text_place_of(end)?;
        let caret = self.viewport.caret_box_at(place)?;
        Some(PasteOptionsPlace {
            anchor: window_bounds(self.canvas_bounds().origin, caret),
            format,
            open: self.on_page.paste_open,
        })
    }

    /// Shows the mini toolbar for the text that the session selects, above it or, with the page
    /// menu at `menu`, over the menu, where Word shows it with nothing selected too; none in
    /// Viewing.
    pub(crate) fn show_mini_toolbar(&mut self, menu: Option<Point<Pixels>>) {
        let session = self.doc.session();
        let edits = session.view_state().editing_mode != EditingMode::Viewing;
        let selection = session.selection();
        self.on_page.mini = (edits && (menu.is_some() || !selection.is_collapsed()))
            .then_some(MiniToolbar { selection, menu });
    }

    /// Shows the mini toolbar of the selected picture or shape over the page menu at `menu`.
    pub(crate) fn show_object_toolbar(&mut self, menu: Point<Pixels>) {
        let session = self.doc.session();
        let edits = session.view_state().editing_mode != EditingMode::Viewing;
        self.on_page.mini = edits.then(|| MiniToolbar {
            selection: session.selection(),
            menu: Some(menu),
        });
    }

    /// Takes the mini toolbar, the card of a change and the open paste options away, as a key, a scroll and a press
    /// do. Whether one showed.
    pub(crate) fn hide_page_controls(&mut self) -> bool {
        let shown = self.mini_toolbar_place().is_some() || self.change_card_place().is_some();
        self.on_page.mini = None;
        self.on_page.change = None;
        self.on_page.control_alone = false;
        std::mem::take(&mut self.on_page.paste_open) || shown
    }

    /// Ends what Escape ends of the controls on the pages: the drag of the text, else the paste
    /// options and the mini toolbar. Whether it ended one.
    pub(crate) fn cancel_page_controls(&mut self, cx: &mut Context<Self>) -> bool {
        let ended = if self.on_page.drag.take().is_some() {
            true
        } else {
            let shown = self.hide_page_controls();
            let offered = self.doc.session().paste_offer().is_some();
            self.doc.end_paste_offer();
            shown || offered
        };
        if ended {
            cx.notify();
        }
        ended
    }

    /// Opens the paste options, or closes the open ones.
    pub(crate) fn toggle_paste_options(&mut self) -> CommandOutcome {
        if self.doc.session().paste_offer().is_none() {
            return CommandOutcome::NoOp;
        }
        self.on_page.paste_open = !self.on_page.paste_open;
        CommandOutcome::ViewUpdated
    }

    /// Follows the modifier keys: Ctrl pressed and released alone opens and closes the paste
    /// options.
    pub(crate) fn on_modifiers(&mut self, modifiers: Modifiers, cx: &mut Context<Self>) {
        let alone = modifiers
            == Modifiers {
                control: true,
                ..Modifiers::default()
            };
        if alone {
            self.on_page.control_alone = true;
            return;
        }
        let tapped = std::mem::take(&mut self.on_page.control_alone) && !modifiers.modified();
        if tapped && self.doc.session().paste_offer().is_some() {
            // The command changes the view alone, and no offer is no refusal.
            let _ = self.dispatch(EditorCommand::TogglePasteOptions, cx);
        }
    }

    /// Takes a press in the selected text that can drag it; whether it took it.
    pub(crate) fn take_text_drag(
        &mut self,
        event: &MouseDownEvent,
        at: (f64, f64),
        cx: &mut Context<Self>,
    ) -> bool {
        let session = self.doc.session();
        let free = !event.modifiers.shift
            && event.click_count <= 1
            && session.view_state().editing_mode != EditingMode::Viewing
            && !session.view_state().paint_format.is_active()
            && !session.selection().is_collapsed();
        if !free || !self.over_selected_text(at) {
            return false;
        }
        self.on_page.drag = Some(TextDrag {
            down: Down {
                at,
                primary: true,
                pointer: PointerKind::Mouse,
                shift: false,
                command: event.modifiers.secondary(cx),
                alt: event.modifiers.alt,
                time: self.now_ms(cx),
                hit: self.viewport.hit_kind(at),
            },
            moves: false,
            copies: false,
            drop: None,
        });
        true
    }

    /// Whether the pointer drags the selected text or an object now.
    pub(crate) fn dragging_on_page(&self) -> bool {
        self.on_page.drag.is_some_and(|drag| drag.moves) || self.drags_object()
    }

    /// Moves the drag of the text to the pointer's `position` in the window; whether a press in
    /// the selected text lasts.
    pub(crate) fn drag_text(
        &mut self,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut drag) = self.on_page.drag else {
            return false;
        };
        let at = viewport_point(self.canvas_bounds().origin, position);
        let from = drag.down.at;
        drag.moves |= (at.0 - from.0).hypot(at.1 - from.1) >= DRAG_START;
        if drag.moves {
            self.scroll_for_drag(at);
            drag.drop = self.viewport.text_place_at(at);
            drag.copies = modifiers.secondary(cx);
            cx.notify();
        }
        self.on_page.drag = Some(drag);
        true
    }

    /// Scrolls the pages when a drag comes near their view's top or bottom.
    pub(crate) fn scroll_for_drag(&mut self, at: (f64, f64)) {
        let height = f64::from(f32::from(self.canvas_bounds().size.height));
        let step = if at.1 < SCROLL_EDGE {
            -SCROLL_STEP
        } else if at.1 > height - SCROLL_EDGE {
            SCROLL_STEP
        } else {
            return;
        };
        self.viewport.scroll_by(0.0, step);
        self.viewport.ensure_near_text(&self.doc);
    }

    /// Ends the press in the selected text at the pointer's release at `position` in the window:
    /// a drag moves the text in one undo step, or copies it with Ctrl held, and a press without
    /// a move is a click. Whether such a press lasted.
    pub(crate) fn release_text(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.on_page.drag.take() else {
            return false;
        };
        self.begin_input();
        if drag.moves {
            let to = drag.drop.and_then(|place| self.doc.edit_position_of(place));
            if let Some(to) = to {
                let copy = drag.copies;
                if self
                    .run_command(EditorCommand::MoveSelection { to, copy }, cx)
                    .is_ok()
                {
                    window.notify_text_input_changed(&self.focus_handle);
                    self.show_mini_toolbar(None);
                }
            }
        } else {
            let at = viewport_point(self.canvas_bounds().origin, position);
            self.viewport.pointer(PointerEvent::Down(drag.down));
            let time = self.now_ms(cx);
            self.viewport.pointer(PointerEvent::Up { at, time });
            self.selection_from_core();
            self.show_change_card();
            self.caret_visible = true;
            window.notify_text_selection_changed(&self.focus_handle);
        }
        cx.notify();
        true
    }

    /// Ends the drag of the text without a move, as the window's loss of its activation does.
    pub(crate) fn cancel_text_drag(&mut self) {
        self.on_page.drag = None;
    }

    /// The caret where the release puts the dragged text, in the viewport's CSS pixels. A drag
    /// of selected cells shows it only in a cell that the cells can go to
    /// ([`EditorSession::cell_drop`]).
    ///
    /// [`EditorSession::cell_drop`]: crate::contract::EditorSession::cell_drop
    pub(crate) fn text_drop(&self) -> Option<Rect> {
        let drag = self.on_page.drag.filter(|drag| drag.moves)?;
        let place = drag.drop?;
        let session = self.doc.session();
        if session.selection().cells.is_some() {
            let to = self.doc.edit_position_of(place)?;
            session.cell_drop(to)?;
        }
        self.viewport.caret_box_at(place)
    }

    /// Whether the viewport point `at` lies in what a press there drags: the selected text, or
    /// a selected cell of a block of whole cells, whose contents a drag moves to other cells,
    /// as in Word. A selection of whole rows, columns or a table is none.
    pub(crate) fn over_selected_text(&self, at: (f64, f64)) -> bool {
        let session = self.doc.session();
        let boxes = match session.selection().cells {
            None => self.viewport.selection_boxes(),
            Some(TablePart::Cells) => self.selected_cell_boxes().unwrap_or_default(),
            Some(_) => Vec::new(),
        };
        session.view_state().editing_mode != EditingMode::Viewing
            && !session.view_state().paint_format.is_active()
            && boxes.iter().any(|line| {
                (line.left..=line.right()).contains(&at.0)
                    && (line.top..=line.bottom()).contains(&at.1)
            })
    }
}
