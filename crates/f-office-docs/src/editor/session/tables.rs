//! Which table edits can run at the selection, the dialogs of Word's Split Cells, Delete Cells
//! and Text Direction, and Word's keys that mean a table edit in a table: the editor's menus,
//! dialogs and keys all ask this one rule, so that no control offers an edit that the session
//! would refuse.

use f_office::transaction::{
    CellDeletion, CellTextDirection, Edit, EditRange, HistoryMode, NodeKey, PasteFormat, TablePart,
};

use super::EditorSession;
use crate::editor::commands::{CommandOutcome, EditingAccess, EditorCommand, TableEdit, UiDialog};
use crate::editor::{EditRefusal, Selection, SourceHost};

/// The split that stands for Split Cells when the session asks whether it can run: Word's
/// dialog starts at two columns and one row.
const SPLIT_IN_TWO: TableEdit = TableEdit::SplitCells {
    columns: 2,
    rows: 1,
    merge: false,
};

/// The change of the text direction that stands for Text Direction when the session asks
/// whether it can run.
const TURN: TableEdit = TableEdit::TextDirection {
    direction: Some(CellTextDirection::TopToBottom),
};

impl<H: SourceHost> EditorSession<H> {
    /// Whether the table edit `edit` can run at the selection now, as the editor's menus and
    /// dialogs enable it: the selection is in a table, the person may edit and does not only
    /// view or comment (a room takes no change of a table from a commenter), and while the
    /// document tracks its changes the edit has a tracked form. A refusal that only the edit
    /// itself finds, as of Merge Cells on one cell, is not known here.
    #[must_use]
    pub fn can_edit_table(&self, edit: TableEdit) -> bool {
        self.why_no_table_edit(edit).is_none()
    }

    /// Why the table edit `edit` cannot run at the selection now, or none where it can
    /// ([`Self::can_edit_table`]).
    fn why_no_table_edit(&self, edit: TableEdit) -> Option<EditRefusal> {
        let command = EditorCommand::EditTable(edit);
        if let Err(refusal) = self.check_allowed(&command) {
            return Some(refusal);
        }
        if let Err(refusal) = self.check_table_access() {
            return Some(refusal);
        }
        let change = match self.table_change(edit) {
            Ok(change) => change,
            Err(refusal) => return Some(refusal),
        };
        let tracked =
            !self.source().tracks_edits() || change.edits.iter().all(Edit::runs_while_tracking);
        (!tracked).then_some(EditRefusal::Refused(
            f_office::transaction::Refusal::UntrackedEdit,
        ))
    }

    /// Refuses a table edit of a person who only comments: a shared room takes no change of a
    /// table from a commenter, and neither does a session alone.
    pub(super) fn check_table_access(&self) -> Result<(), EditRefusal> {
        if self.editing_access == EditingAccess::Edit {
            Ok(())
        } else {
            Err(EditRefusal::NotAllowed)
        }
    }

    /// Whether one of the choices of Word's Delete Cells dialog can run at the selection now.
    #[must_use]
    pub fn can_delete_cells(&self) -> bool {
        CellDeletion::ALL.iter().any(|deletion| {
            self.can_edit_table(TableEdit::DeleteCells {
                deletion: *deletion,
            })
        })
    }

    /// The turned direction of the text of the table cell at the selection's focus, for the
    /// choice that the Text Direction dialog starts at: none for upright text. None of the
    /// outer option away from the tables.
    #[must_use]
    pub fn cell_text_direction(&self) -> Option<Option<CellTextDirection>> {
        let source = self.source();
        let cell = source.cell_of(self.selection().focus.paragraph)?;
        source.cell_text_direction(cell)
    }

    /// Whether the table dialog `dialog` (Split Cells, Delete Cells or Text Direction) can open
    /// at the selection now, as the editor's menus enable the items that open it: its edit can
    /// run, and for Delete Cells one of its choices can.
    #[must_use]
    pub fn can_open_table_dialog(&self, dialog: UiDialog) -> bool {
        self.why_no_table_dialog(dialog).is_none()
    }

    /// Why the table dialog `dialog` cannot open at the selection now, or none where it can
    /// ([`Self::can_open_table_dialog`]).
    fn why_no_table_dialog(&self, dialog: UiDialog) -> Option<EditRefusal> {
        match dialog {
            UiDialog::SplitCells => self.why_no_table_edit(SPLIT_IN_TWO),
            UiDialog::DeleteCells => {
                let first = TableEdit::DeleteCells {
                    deletion: CellDeletion::ShiftLeft,
                };
                self.why_no_table_edit(first)
                    .filter(|_| !self.can_delete_cells())
            }
            UiDialog::TextDirection => self.why_no_table_edit(TURN),
            _ => Some(EditRefusal::InvalidPosition),
        }
    }

    /// Opens the dialog `dialog` of the table cells at the selection, where its edit can run.
    pub(super) fn open_table_dialog(
        &mut self,
        dialog: UiDialog,
    ) -> Result<CommandOutcome, EditRefusal> {
        if let Some(refusal) = self.why_no_table_dialog(dialog) {
            return Err(refusal);
        }
        self.view_state.active_dialog = Some(dialog);
        Ok(CommandOutcome::ViewUpdated)
    }

    /// The command that Word's key `cmd` gives at the selection: in a table the key of a
    /// column break (Ctrl+Shift+Enter) splits the table, and Backspace on selected whole cells,
    /// other than whole rows, columns or the table, opens Delete Cells where one of its choices
    /// can run. Any other command stays as it is.
    pub(super) fn key_in_table(&self, cmd: EditorCommand) -> EditorCommand {
        match cmd {
            EditorCommand::InsertColumnBreak
                if self
                    .source()
                    .cell_of(self.selection().focus.paragraph)
                    .is_some() =>
            {
                EditorCommand::EditTable(TableEdit::SplitTable)
            }
            EditorCommand::DeleteBackward
                if self.selection().cells == Some(TablePart::Cells) && self.can_delete_cells() =>
            {
                EditorCommand::OpenDeleteCells
            }
            cmd => cmd,
        }
    }

    /// The cells that the selected block of whole cells goes to when it is dropped at `to`: for
    /// each cell of the block, in its order, the cell of the same place in a block of the same
    /// shape whose first cell holds `to`. None where `to` lies in no cell, where that block
    /// leaves its table, where its cells lie otherwise than the block's, and where `to` lies in
    /// the block itself.
    #[must_use]
    pub fn cell_drop(&self, to: f_office::transaction::EditPosition) -> Option<Vec<NodeKey>> {
        let block = self.selected_block(None).ok()?;
        let source = self.source();
        let target = source.cell_of(to.paragraph)?;
        if block.cells.contains(&target) {
            return None;
        }
        let rows = source.table_elements(block.table).ok()?.rows;
        let place = |table: &[f_office::transaction::RowElements], cell: NodeKey| {
            table.iter().enumerate().find_map(|(row, elements)| {
                (elements.cells.iter())
                    .find(|placed| placed.cell == cell)
                    .map(|placed| (row, placed.start))
            })
        };
        let target_rows = source.table_elements(source.table_of(target)?).ok()?.rows;
        let (row, column) = place(&target_rows, target)?;
        let mut drops = Vec::with_capacity(block.cells.len());
        for cell in &block.cells {
            let (from_row, from_column) = place(&rows, *cell)?;
            let at_row = row + from_row.checked_sub(block.rows.0)?;
            let at_column = column + from_column.checked_sub(block.columns.0)?;
            let dropped = (target_rows.get(at_row)?.cells.iter())
                .find(|placed| placed.start == at_column)?
                .cell;
            drops.push(dropped);
        }
        Some(drops)
    }

    /// Moves the contents of the selected block of whole cells into the cells that a drop at
    /// `to` gives ([`Self::cell_drop`]), in place of what they held, and empties the block's own
    /// cells unless `copy`, as one undo step; the cells that took the contents become the
    /// selection.
    pub(super) fn move_cells(
        &mut self,
        to: f_office::transaction::EditPosition,
        copy: bool,
    ) -> Result<CommandOutcome, EditRefusal> {
        let Some(drops) = self.cell_drop(to) else {
            return Ok(CommandOutcome::NoOp);
        };
        let block = self.selected_block(None)?;
        let source = self.source();
        let contents = |cell: NodeKey| {
            source
                .cell_contents(cell)
                .ok_or(EditRefusal::InvalidPosition)
        };
        let mut edits = Vec::with_capacity(block.cells.len() * 2);
        for (from, into) in block.cells.iter().zip(&drops) {
            edits.push(Edit::Paste {
                range: contents(*into)?,
                fragment: source.copy(contents(*from)?)?,
                format: PasteFormat::KeepSource,
            });
        }
        if !copy {
            for from in block.cells.iter().filter(|cell| !drops.contains(cell)) {
                edits.push(Edit::ReplaceText {
                    range: contents(*from)?,
                    text: String::new(),
                });
            }
        }
        self.commit(&edits, HistoryMode::New)?;
        let source = self.source();
        let first = drops.first().and_then(|cell| source.cell_contents(*cell));
        let last = drops.last().and_then(|cell| source.cell_contents(*cell));
        if let (Some(EditRange { start, .. }), Some(EditRange { end, .. })) = (first, last) {
            self.document.selection = Selection::of_cells(start, end, TablePart::Cells);
        }
        Ok(self.changed())
    }
}
