//! The Split cells dialog, as Word's Split Cells: the number of columns and of rows that each
//! selected cell becomes, and Merge cells before split, which first makes one cell of the
//! selected cells. It starts at two columns and one row with the merge on, as Word's does. The
//! merge box takes a click only when the selection takes more than one cell; for one cell it
//! shows on, has nothing to merge, and the split merges nothing. OK splits the cells in one undo
//! step; a number that is not a whole number of one or more shows a message and keeps the dialog
//! open.

use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    checkbox::Checkbox,
    input::{InputState, NumberInput},
};

use super::{focus_field, labeled_in, set_text, text_of};
use crate::chrome::{ChromeState, EditorShell, tagged};
use crate::contract::{EditorCommand, TableEdit};
use crate::i18n::{MessageKey, t};

/// The columns and the rows that Word's Split Cells starts at.
const START: (usize, usize) = (2, 1);

/// The width of the dialog's labels, which holds "Number of columns" on one line, and its
/// longer translations, such as the French and the Spanish ones.
const LABEL_WIDTH: f32 = 150.0;

/// The Split cells dialog's fields.
pub(super) struct SplitCellsForm {
    columns: Entity<InputState>,
    rows: Entity<InputState>,
    /// Whether the selection takes more than one cell, which Merge cells before split needs.
    many_cells: bool,
    /// Whether Merge cells before split is on.
    merge: bool,
}

impl SplitCellsForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> SplitCellsForm {
        SplitCellsForm {
            columns: number(window, cx),
            rows: number(window, cx),
            many_cells: false,
            merge: false,
        }
    }
}

/// A number field of the dialog, whose buttons and arrow keys step it by one, from one up.
fn number(window: &mut Window, cx: &mut Context<EditorShell>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).step(1.0).min(1.0))
}

/// The whole number of one or more that `text` holds; none for other text.
fn count(text: &str) -> Option<usize> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|count| *count >= 1)
}

impl EditorShell {
    pub(super) fn open_split_cells(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let many_cells = state.table.as_ref().is_some_and(|table| table.many_cells);
        let form = &mut self.dialogs.split_cells;
        form.many_cells = many_cells;
        form.merge = true;
        set_text(&form.columns, START.0.to_string(), window, cx);
        set_text(&form.rows, START.1.to_string(), window, cx);
        focus_field(&form.columns, window, cx);
    }

    pub(super) fn apply_split_cells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.split_cells;
        let columns = count(&text_of(&form.columns, cx));
        let rows = count(&text_of(&form.rows, cx));
        let (Some(columns), Some(rows)) = (columns, rows) else {
            self.dialog_message(t(cx, MessageKey::EditorDialogInvalidNumber), cx);
            return;
        };
        let merge = form.many_cells && form.merge;
        let split = TableEdit::SplitCells {
            columns,
            rows,
            merge,
        };
        self.apply_from_dialog(EditorCommand::EditTable(split), window, cx);
    }

    pub(super) fn render_split_cells(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form = &self.dialogs.split_cells;
        let number = |id: &'static str, input: &Entity<InputState>| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .w(px(112.0))
                .child(NumberInput::new(input).small())
        };
        let merge = Checkbox::new("split-cells-merge")
            .label(t(cx, MessageKey::EditorDialogSplitCellsMerge))
            .checked(form.merge)
            .disabled(!form.many_cells)
            .on_click(cx.listener(|shell, checked: &bool, _, cx| {
                shell.dialogs.split_cells.merge = *checked;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labeled_in(
                LABEL_WIDTH,
                t(cx, MessageKey::EditorDialogSplitCellsColumns),
                number("split-cells-columns", &form.columns),
                cx,
            ))
            .child(labeled_in(
                LABEL_WIDTH,
                t(cx, MessageKey::EditorDialogSplitCellsRows),
                number("split-cells-rows", &form.rows),
                cx,
            ))
            .child(tagged("split-cells-merge", merge))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::count;

    #[test]
    fn a_count_is_a_whole_number_of_one_or_more() {
        assert_eq!(count(" 3 "), Some(3));
        assert_eq!(count("1"), Some(1));
        assert_eq!(count("0"), None);
        assert_eq!(count("-2"), None);
        assert_eq!(count("2.5"), None);
        assert_eq!(count("two"), None);
        assert_eq!(count(""), None);
    }
}
