//! The Delete cells dialog, as Word's Delete Cells: whether the cells on the right of the
//! selected cells move left, the cells below them move up, or their whole rows or whole columns
//! go. It starts at Shift cells left, as Word's does, or at the first choice that can run, and a
//! choice that cannot run, such as a shift of cells while the document tracks its changes, is
//! off. OK deletes the cells in one undo step.

use gpui::{Context, FocusHandle, IntoElement as _, Window};

use super::radio_list;
use crate::chrome::{ChromeState, EditorShell};
use crate::contract::{CellDeletion, EditorCommand, TableEdit};
use crate::i18n::{MessageKey, t};

/// The Delete cells dialog's state.
pub(super) struct DeleteCellsForm {
    /// The list of choices, which has the focus while the dialog is open.
    focus: FocusHandle,
    /// The choices that can run at the selection.
    allowed: Vec<CellDeletion>,
    /// The choice that is on.
    choice: CellDeletion,
}

impl DeleteCellsForm {
    pub(super) fn new(cx: &mut Context<EditorShell>) -> DeleteCellsForm {
        DeleteCellsForm {
            focus: cx.focus_handle(),
            allowed: Vec::new(),
            choice: CellDeletion::ShiftLeft,
        }
    }
}

/// The name of the choice `deletion` in the dialog.
const fn deletion_message(deletion: CellDeletion) -> MessageKey {
    match deletion {
        CellDeletion::ShiftUp => MessageKey::EditorDialogDeleteCellsShiftUp,
        CellDeletion::EntireRows => MessageKey::EditorDialogDeleteCellsEntireRow,
        CellDeletion::EntireColumns => MessageKey::EditorDialogDeleteCellsEntireColumn,
        _ => MessageKey::EditorDialogDeleteCellsShiftLeft,
    }
}

impl EditorShell {
    pub(super) fn open_delete_cells(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = &mut self.dialogs.delete_cells;
        form.allowed = state
            .table
            .as_ref()
            .map(|table| table.deletions.clone())
            .unwrap_or_default();
        form.choice = form
            .allowed
            .first()
            .copied()
            .unwrap_or(CellDeletion::ShiftLeft);
        form.focus.focus(window, cx);
    }

    pub(super) fn apply_delete_cells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.delete_cells;
        if !form.allowed.contains(&form.choice) {
            return;
        }
        let deletion = form.choice;
        let edit = TableEdit::DeleteCells { deletion };
        self.apply_from_dialog(EditorCommand::EditTable(edit), window, cx);
    }

    pub(super) fn render_delete_cells(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form = &self.dialogs.delete_cells;
        let choices = CellDeletion::ALL
            .into_iter()
            .map(|deletion| {
                let label = t(cx, deletion_message(deletion));
                (deletion, label, form.allowed.contains(&deletion))
            })
            .collect();
        let focus = form.focus.clone();
        let current = form.choice;
        radio_list(
            "delete-cells",
            &focus,
            choices,
            current,
            |shell, choice| shell.dialogs.delete_cells.choice = choice,
            cx,
        )
        .into_any_element()
    }
}
