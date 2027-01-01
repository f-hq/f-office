//! What the table commands can do at the selection in a table (**Table commands**), which the
//! menus, the editor page menu and the table dialogs show: each item asks the session, so that
//! no control offers a table edit or a dialog that the session would refuse.

use crate::contract::{
    CellDeletion, CellTextDirection, EditorSession, SourceHost, TableEdit, UiDialog,
};

/// The table edits of the menus and the editor page menu whose state the chrome keeps: the
/// inserts and deletes of rows, columns and the table, Merge cells, Split table, Distribute
/// columns and the AutoFit choices.
const MENU_EDITS: [TableEdit; 13] = [
    TableEdit::InsertRowAbove,
    TableEdit::InsertRowBelow,
    TableEdit::InsertColumnLeft,
    TableEdit::InsertColumnRight,
    TableEdit::DeleteRow,
    TableEdit::DeleteColumn,
    TableEdit::DeleteTable,
    TableEdit::MergeCells,
    TableEdit::SplitTable,
    TableEdit::DistributeColumns,
    TableEdit::AutoFitContents,
    TableEdit::AutoFitWindow,
    TableEdit::FixedColumnWidth,
];

/// The dialogs of the table cells, in the order of Word's menus.
pub const TABLE_DIALOGS: [UiDialog; 3] = [
    UiDialog::SplitCells,
    UiDialog::DeleteCells,
    UiDialog::TextDirection,
];

/// What the table commands can do at the selection's focus in a table (**Table commands**).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableCommands {
    /// The table edits of the menus that can run now, and the Repeat header rows that turns the
    /// selection's header rows over where it can run.
    pub edits: Vec<TableEdit>,
    /// The dialogs of the table cells that can open now.
    pub dialogs: Vec<UiDialog>,
    /// The choices of the Delete cells dialog that can run now, in its order.
    pub deletions: Vec<CellDeletion>,
    /// Whether the selection takes more than one cell, which Split cells can merge first.
    pub many_cells: bool,
    /// Whether the selection's rows repeat as header rows at the top of each page; none where
    /// Repeat header rows cannot turn them, below a row that does not repeat.
    pub header_rows: Option<bool>,
    /// The turned direction of the text of the focus cell; none for upright text.
    pub direction: Option<CellTextDirection>,
}

impl TableCommands {
    /// The table commands at the selection of `session`; none where its focus lies in no table
    /// cell.
    #[must_use]
    pub fn of<H: SourceHost>(session: &EditorSession<H>) -> Option<Self> {
        session.cell_text_direction().map(|direction| {
            let header_rows = session.header_rows();
            let toggle = header_rows.map(|on| TableEdit::RepeatHeaderRows { repeat: !on });
            Self {
                edits: MENU_EDITS
                    .into_iter()
                    .chain(toggle)
                    .filter(|edit| session.can_edit_table(*edit))
                    .collect(),
                dialogs: TABLE_DIALOGS
                    .into_iter()
                    .filter(|dialog| session.can_open_table_dialog(*dialog))
                    .collect(),
                deletions: CellDeletion::ALL
                    .into_iter()
                    .filter(|deletion| {
                        session.can_edit_table(TableEdit::DeleteCells {
                            deletion: *deletion,
                        })
                    })
                    .collect(),
                many_cells: session
                    .selected_cell_block()
                    .is_some_and(|block| block.cells.len() > 1),
                header_rows,
                direction,
            }
        })
    }

    /// Whether the table edit `edit` of the menus can run now.
    #[must_use]
    pub fn can(&self, edit: TableEdit) -> bool {
        self.edits.contains(&edit)
    }

    /// Whether the dialog `dialog` of the table cells can open now.
    #[must_use]
    pub fn opens(&self, dialog: UiDialog) -> bool {
        self.dialogs.contains(&dialog)
    }

    /// Whether Repeat header rows can turn the selection's header rows over now.
    #[must_use]
    pub fn turns_header_rows(&self) -> bool {
        self.header_rows
            .is_some_and(|on| self.can(TableEdit::RepeatHeaderRows { repeat: !on }))
    }
}
