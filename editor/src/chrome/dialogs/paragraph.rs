//! Word's Paragraph dialog: the alignment, the indents, the spacing and the pagination of the
//! selected paragraphs. Its indents and its spacing are the fields of Indentation options and of
//! Custom spacing, so that each of those values has one form. An apply sets only the formats that
//! the person changed, in one undo step, as Word's dialog leaves a format that the person did not
//! touch.

use gpui::{
    App, Context, FontWeight, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use gpui_component::checkbox::Checkbox;

use super::indentation::Indents;
use super::spacing::Spacing;
use super::{changed, choice_list, labeled};
use crate::chrome::command::{first_line_twips, has_pagination, pagination_label_for};
use crate::chrome::command_table::alignment_label_for;
use crate::chrome::{ChromeState, EditorShell, tagged};
use crate::contract::{
    Alignment, EditorCommand, PaginationFlag, ParagraphChanges, SelectionFormat,
};
use crate::i18n::{MessageKey, t};

/// The alignments of the dialog's list, in Word's order.
const ALIGNMENTS: [Alignment; 4] = [
    Alignment::Start,
    Alignment::Center,
    Alignment::End,
    Alignment::Both,
];

/// The boxes of the dialog's Pagination, in Word's order.
const PAGINATION: [PaginationFlag; 4] = [
    PaginationFlag::WidowOrphanControl,
    PaginationFlag::KeepWithNext,
    PaginationFlag::KeepLinesTogether,
    PaginationFlag::PageBreakBefore,
];

/// The test name of a pagination flag's box.
#[must_use]
pub const fn pagination_box_id(flag: PaginationFlag) -> &'static str {
    match flag {
        PaginationFlag::WidowOrphanControl => "paragraph-widow-control",
        PaginationFlag::KeepWithNext => "paragraph-keep-with-next",
        PaginationFlag::KeepLinesTogether => "paragraph-keep-lines-together",
        PaginationFlag::PageBreakBefore => "paragraph-page-break-before",
    }
}

/// What the dialog's list and boxes show: the alignment, `None` while the paragraphs differ, and
/// the pagination flags of the first paragraph, as Word's boxes show them, in the order of
/// `PAGINATION`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ParagraphFormats {
    alignment: Option<Alignment>,
    pagination: [bool; 4],
}

impl ParagraphFormats {
    fn of(format: &SelectionFormat) -> ParagraphFormats {
        ParagraphFormats {
            alignment: format.alignment,
            pagination: PAGINATION.map(|flag| has_pagination(format, flag)),
        }
    }
}

/// What the dialog opened with, which an apply keeps unless the person changed it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Opened {
    formats: ParagraphFormats,
    indents: Indents,
    spacing: Spacing,
}

/// The Paragraph dialog's own fields: its alignment and pagination; its indents and spacing are
/// the forms of Indentation options and Custom spacing.
#[derive(Default)]
pub(super) struct ParagraphForm {
    opened: Opened,
    shown: ParagraphFormats,
}

/// Sets the change of one pagination flag.
const fn set_pagination(changes: &mut ParagraphChanges, flag: PaginationFlag, on: bool) {
    let field = match flag {
        PaginationFlag::KeepWithNext => &mut changes.keep_with_next,
        PaginationFlag::KeepLinesTogether => &mut changes.keep_lines_together,
        PaginationFlag::WidowOrphanControl => &mut changes.widow_control,
        PaginationFlag::PageBreakBefore => &mut changes.page_break_before,
    };
    *field = Some(on);
}

impl ParagraphForm {
    /// The changes of the person in the dialog, from its own fields and the indents and spacing
    /// that the other two forms read.
    fn changes(&self, indents: Indents, spacing: Spacing) -> ParagraphChanges {
        let (opened, shown) = (self.opened, self.shown);
        let mut changes = ParagraphChanges::default();
        changes.alignment = changed(opened.formats.alignment, shown.alignment);
        changes.left_twips = changed(opened.indents.0, indents.0);
        changes.right_twips = changed(opened.indents.1, indents.1);
        changes.first_line_twips = changed(opened.indents.2, indents.2);
        changes.line_spacing = changed(opened.spacing.0, spacing.0);
        changes.space_before_twips = changed(opened.spacing.1, spacing.1);
        changes.space_after_twips = changed(opened.spacing.2, spacing.2);
        let boxes = opened.formats.pagination.iter().zip(shown.pagination);
        for (flag, (before, on)) in PAGINATION.into_iter().zip(boxes) {
            if *before != on {
                set_pagination(&mut changes, flag, on);
            }
        }
        changes
    }
}

impl EditorShell {
    pub(super) fn open_paragraph(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let format = &state.format;
        let formats = ParagraphFormats::of(format);
        self.dialogs.paragraph = ParagraphForm {
            opened: Opened {
                formats,
                indents: (
                    format.indent_start_twips,
                    format.indent_end_twips,
                    first_line_twips(format),
                ),
                spacing: (
                    format.line_spacing,
                    format.space_before_twips,
                    format.space_after_twips,
                ),
            },
            shown: formats,
        };
        self.fill_spacing(state, window, cx);
        self.open_indentation(state, window, cx);
    }

    pub(super) fn apply_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(indents), Ok(spacing)) = (
            self.dialogs.indentation.indents(cx),
            self.dialogs.spacing.spacing(cx),
        ) else {
            self.dialog_message(t(cx, MessageKey::EditorDialogInvalidMeasurement), cx);
            return;
        };
        let changes = self.dialogs.paragraph.changes(indents, spacing);
        if changes == ParagraphChanges::default() {
            self.close_dialog(window, cx);
            return;
        }
        self.apply_from_dialog(EditorCommand::ChangeParagraph(changes), window, cx);
    }

    pub(super) fn render_paragraph(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let shown = self.dialogs.paragraph.shown;
        let alignment = choice_list(
            "paragraph-alignment",
            ALIGNMENTS
                .iter()
                .map(|alignment| (*alignment, alignment_label_for(*alignment, cx)))
                .collect(),
            shown.alignment,
            shown
                .alignment
                .map_or_else(SharedString::default, |alignment| {
                    alignment_label_for(alignment, cx)
                }),
            |shell, alignment, _, _| shell.dialogs.paragraph.shown.alignment = Some(alignment),
            cx,
        );
        let mut pagination = div().flex().flex_col().gap_2();
        for (index, (flag, on)) in PAGINATION.into_iter().zip(shown.pagination).enumerate() {
            let id = pagination_box_id(flag);
            pagination = pagination.child(tagged(
                id,
                Checkbox::new(id)
                    .label(pagination_label_for(flag, cx))
                    .checked(on)
                    .on_click(cx.listener(move |shell, on: &bool, _, cx| {
                        let boxes = &mut shell.dialogs.paragraph.shown.pagination;
                        if let Some(shown) = boxes.get_mut(index) {
                            *shown = *on;
                        }
                        cx.notify();
                    })),
            ));
        }
        let heading =
            |key: MessageKey, cx: &App| div().font_weight(FontWeight::SEMIBOLD).child(t(cx, key));
        // Two columns keep the dialog within a small window: the alignment and the indents,
        // then the spacing and the pagination.
        let column = || div().flex().flex_col().gap_3();
        let first = column()
            .child(heading(MessageKey::EditorDialogParagraphGeneral, cx))
            .child(labeled(
                t(cx, MessageKey::EditorDialogParagraphAlignment),
                alignment,
                cx,
            ))
            .child(heading(MessageKey::EditorDialogParagraphIndentation, cx))
            .child(self.render_indentation(cx));
        let second = column()
            .child(heading(MessageKey::EditorDialogParagraphSpacing, cx))
            .child(self.render_spacing(cx))
            .child(heading(MessageKey::EditorDialogParagraphPagination, cx))
            .child(pagination);
        div()
            .flex()
            .flex_row()
            .gap_6()
            .child(first)
            .child(second)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Opened, ParagraphForm, ParagraphFormats, changed};
    use crate::contract::{Alignment, ParagraphChanges};

    #[test]
    fn only_a_changed_value_is_applied() {
        assert_eq!(changed(Some(720), Some(720)), None);
        assert_eq!(changed(Some(720), Some(1440)), Some(1440));
        assert_eq!(changed(Some(720), None), None, "an empty field keeps");
    }

    #[test]
    fn the_changes_name_only_what_the_person_changed() {
        let formats = ParagraphFormats {
            alignment: Some(Alignment::Start),
            pagination: [true, false, false, false],
        };
        let mut form = ParagraphForm {
            opened: Opened {
                formats,
                indents: (Some(0), Some(0), Some(0)),
                spacing: (None, Some(0), Some(160)),
            },
            shown: formats,
        };
        assert_eq!(
            form.changes((Some(0), Some(0), Some(0)), (None, Some(0), Some(160))),
            ParagraphChanges::default()
        );
        form.shown.alignment = Some(Alignment::Center);
        form.shown.pagination = [false, true, false, false];
        let changes = form.changes((Some(720), Some(0), Some(0)), (None, Some(0), Some(160)));
        assert_eq!(changes.alignment, Some(Alignment::Center));
        assert_eq!(changes.left_twips, Some(720));
        assert_eq!(changes.right_twips, None);
        assert_eq!(changes.space_after_twips, None);
        assert_eq!(changes.widow_control, Some(false));
        assert_eq!(changes.keep_with_next, Some(true));
        assert_eq!(changes.page_break_before, None);
    }
}
