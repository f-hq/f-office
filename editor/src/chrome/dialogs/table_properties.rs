//! The Table properties dialog: the height of the selection's rows and the width of the cells of
//! its first row, in the view's unit, as the boxes of Word's cell size set them, and Word's
//! Repeat as header row at the top of each page of its Row tab. The fields start at the size of
//! the cell at the selection's focus; a field that the person leaves as it was, or empties,
//! keeps the cells' own size. A field reads a length in another unit when the person types the
//! unit's sign. The box starts at whether the selection's rows are header rows, and is off where
//! they cannot become header rows, below a row that is none. OK sets what changed in one undo
//! step.

use gpui::{
    Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _, Window,
    div, px,
};
use gpui_component::{Disableable as _, Sizable as _, checkbox::Checkbox, input::Input};

use super::{LengthField, focus_field, labeled};
use crate::chrome::{CellSize, ChromeState, EditorShell, tagged};
use crate::contract::{EditorCommand, MeasurementUnit};
use crate::i18n::{MessageKey, t};

/// The Table properties dialog's fields.
pub(super) struct TablePropertiesForm {
    /// The unit of the fields.
    unit: MeasurementUnit,
    height: LengthField,
    width: LengthField,
    /// The size that the fields showed when the dialog opened.
    shown: Option<CellSize>,
    /// Whether the selection's rows were header rows when the dialog opened; none where they
    /// cannot become header rows.
    header_rows: Option<bool>,
    /// Whether the box of the header rows is on.
    repeat: bool,
}

impl TablePropertiesForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> TablePropertiesForm {
        TablePropertiesForm {
            unit: MeasurementUnit::Inches,
            height: LengthField::new(window, cx),
            width: LengthField::new(window, cx),
            shown: None,
            header_rows: None,
            repeat: false,
        }
    }
}

/// A field's length when it differs from the length `before` that it showed, as a size of the
/// document; an error for a length below zero.
fn changed(length: Option<i32>, before: Option<i32>) -> Result<Option<u32>, ()> {
    match length.filter(|length| Some(*length) != before) {
        Some(length) => u32::try_from(length).map(Some).map_err(|_| ()),
        None => Ok(None),
    }
}

/// Whether the rows become header rows or stop being ones: the box's state `repeat` where it
/// differs from the rows' state `before`, and none where the box was off or did not change.
fn header_change(before: Option<bool>, repeat: bool) -> Option<bool> {
    before.filter(|before| *before != repeat).map(|_| repeat)
}

impl EditorShell {
    pub(super) fn open_table_properties(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = &mut self.dialogs.table_properties;
        form.unit = state.view.unit;
        form.shown = state.cell_size;
        form.header_rows = state
            .table
            .as_ref()
            .filter(|table| table.turns_header_rows())
            .and_then(|table| table.header_rows);
        form.repeat = form.header_rows.unwrap_or(false);
        let size = state.cell_size;
        let unit = form.unit;
        let height = size.and_then(|size| size.height_twips);
        form.height.show(height, unit, window, cx);
        form.width
            .show(size.map(|size| size.width_twips), unit, window, cx);
        focus_field(&form.height.input, window, cx);
    }

    pub(super) fn apply_table_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.table_properties;
        let shown = form.shown;
        let height = (form.height.length(form.unit, cx))
            .and_then(|height| changed(height, shown.and_then(|size| size.height_twips)));
        let width = (form.width.length(form.unit, cx))
            .and_then(|width| changed(width, shown.map(|size| size.width_twips)));
        let (Ok(height_twips), Ok(width_twips)) = (height, width) else {
            self.dialog_message(t(cx, MessageKey::EditorDialogInvalidMeasurement), cx);
            return;
        };
        let header_rows = header_change(form.header_rows, form.repeat);
        if height_twips.is_none() && width_twips.is_none() && header_rows.is_none() {
            self.close_dialog(window, cx);
            return;
        }
        let command = EditorCommand::SetCellSize {
            height_twips,
            width_twips,
            header_rows,
        };
        self.apply_from_dialog(command, window, cx);
    }

    pub(super) fn render_table_properties(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form = &self.dialogs.table_properties;
        let length = |id: &'static str, field: &LengthField| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .w(px(96.0))
                .child(Input::new(&field.input).small())
        };
        let repeat = Checkbox::new("table-header-rows")
            .label(t(
                cx,
                MessageKey::EditorDialogTablePropertiesRepeatHeaderRow,
            ))
            .checked(form.repeat)
            .disabled(form.header_rows.is_none())
            .on_click(cx.listener(|shell, checked: &bool, _, cx| {
                shell.dialogs.table_properties.repeat = *checked;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labeled(
                t(cx, MessageKey::EditorDialogTablePropertiesRowHeight),
                length("table-row-height", &form.height),
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogTablePropertiesColumnWidth),
                length("table-column-width", &form.width),
                cx,
            ))
            .child(tagged("table-header-rows", repeat))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{changed, header_change};

    #[test]
    fn only_a_length_that_the_person_changed_goes_to_the_document() {
        assert_eq!(changed(Some(720), Some(720)), Ok(None));
        assert_eq!(changed(None, Some(720)), Ok(None), "an empty field");
        assert_eq!(changed(Some(1440), Some(720)), Ok(Some(1440)));
        assert_eq!(changed(Some(1440), None), Ok(Some(1440)));
        assert_eq!(changed(Some(-1), None), Err(()));
    }

    #[test]
    fn only_a_change_of_the_header_rows_goes_to_the_document() {
        assert_eq!(header_change(Some(false), true), Some(true));
        assert_eq!(header_change(Some(true), false), Some(false));
        assert_eq!(header_change(Some(true), true), None);
        assert_eq!(header_change(None, true), None, "the box was off");
    }
}
