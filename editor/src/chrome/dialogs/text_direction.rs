//! The Text direction dialog of the table cells, as Word's Text Direction of a table cell:
//! upright text, text turned a quarter to the right or to the left, and the two directions of
//! East Asian text. It starts at the direction of the cell at the selection's focus. OK turns
//! the text of the selected cells in one undo step; OK on the cell's own direction changes
//! nothing.

use gpui::{Context, FocusHandle, IntoElement as _, Window};

use super::radio_list;
use crate::chrome::{ChromeState, EditorShell};
use crate::contract::{CellTextDirection, EditorCommand, TableEdit};
use crate::i18n::{MessageKey, t};

/// The Text direction dialog's state.
pub(super) struct TextDirectionForm {
    /// The list of choices, which has the focus while the dialog is open.
    focus: FocusHandle,
    /// The direction of the cell when the dialog opened; none for upright text.
    shown: Option<CellTextDirection>,
    /// The choice that is on.
    choice: Option<CellTextDirection>,
}

impl TextDirectionForm {
    pub(super) fn new(cx: &mut Context<EditorShell>) -> TextDirectionForm {
        TextDirectionForm {
            focus: cx.focus_handle(),
            shown: None,
            choice: None,
        }
    }
}

/// The name of the direction `direction` in the dialog, none for upright text.
const fn direction_message(direction: Option<CellTextDirection>) -> MessageKey {
    match direction {
        None => MessageKey::EditorDialogTextDirectionHorizontal,
        Some(CellTextDirection::TopToBottom) => MessageKey::EditorDialogTextDirectionTopToBottom,
        Some(CellTextDirection::BottomToTop) => MessageKey::EditorDialogTextDirectionBottomToTop,
        Some(CellTextDirection::EastAsianTopToBottom) => {
            MessageKey::EditorDialogTextDirectionEastAsianTopToBottom
        }
        Some(_) => MessageKey::EditorDialogTextDirectionEastAsianHorizontal,
    }
}

impl EditorShell {
    pub(super) fn open_text_direction(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = &mut self.dialogs.text_direction;
        form.shown = state.table.as_ref().and_then(|table| table.direction);
        form.choice = form.shown;
        form.focus.focus(window, cx);
    }

    pub(super) fn apply_text_direction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.text_direction;
        if form.choice == form.shown {
            self.close_dialog(window, cx);
            return;
        }
        let direction = form.choice;
        let edit = TableEdit::TextDirection { direction };
        self.apply_from_dialog(EditorCommand::EditTable(edit), window, cx);
    }

    pub(super) fn render_text_direction(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form = &self.dialogs.text_direction;
        let choices = std::iter::once(None)
            .chain(CellTextDirection::ALL.map(Some))
            .map(|direction| (direction, t(cx, direction_message(direction)), true))
            .collect();
        let focus = form.focus.clone();
        let current = form.choice;
        radio_list(
            "text-direction",
            &focus,
            choices,
            current,
            |shell, choice| shell.dialogs.text_direction.choice = choice,
            cx,
        )
        .into_any_element()
    }
}
