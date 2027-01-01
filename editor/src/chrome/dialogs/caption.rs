//! The Insert caption dialog: the label of the sequence that numbers the caption, the text after
//! the number, and whether the caption goes above or below its figure or table. The labels are
//! text of the document and the names of its sequences, so they show as the document gets them.

use gpui::{
    AnyElement, Context, Entity, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_component::{
    Sizable as _,
    input::{Input, InputState},
};

use super::{choice_list, field, focus_field, labeled, set_text, text_of};
use crate::chrome::{ChromeState, EditorShell, tagged};
use crate::contract::EditorCommand;
use crate::i18n::{MessageKey, t};

/// The labels of a figure and of a table.
const FIGURE: &str = "Figure";
const TABLE: &str = "Table";

/// The labels, as Word's dialog has them.
const LABELS: [&str; 3] = [FIGURE, TABLE, "Equation"];

/// The Insert caption dialog's fields.
pub(super) struct CaptionForm {
    label: &'static str,
    text: Entity<InputState>,
    above: bool,
}

impl CaptionForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> CaptionForm {
        CaptionForm {
            label: FIGURE,
            text: field(window, cx),
            above: false,
        }
    }
}

impl EditorShell {
    /// A table gets its caption above it and a figure below it, as in Word.
    pub(super) fn open_caption(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = state.table.is_some() && state.controls.object.is_none();
        let form = &mut self.dialogs.caption;
        (form.label, form.above) = (if table { TABLE } else { FIGURE }, table);
        set_text(&form.text, "", window, cx);
        focus_field(&form.text, window, cx);
    }

    pub(super) fn apply_caption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.caption;
        let command = EditorCommand::InsertCaption {
            label: form.label.to_owned(),
            text: text_of(&form.text, cx).trim().to_owned(),
            above: form.above,
            place: None,
        };
        self.apply_from_dialog(command, window, cx);
    }

    pub(super) fn render_caption(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.dialogs.caption;
        let (label, above) = (form.label, form.above);
        let text = tagged(
            "caption-text",
            div().w(px(240.0)).child(Input::new(&form.text).small()),
        );
        let labels = choice_list(
            "caption-label",
            LABELS
                .map(|label| (label, SharedString::new_static(label)))
                .to_vec(),
            Some(label),
            SharedString::new_static(label),
            |shell, label, _, _| shell.dialogs.caption.label = label,
            cx,
        );
        let side = |above: bool| {
            let key = if above {
                MessageKey::EditorDialogCaptionAbove
            } else {
                MessageKey::EditorDialogCaptionBelow
            };
            (above, t(cx, key))
        };
        let sides = vec![side(true), side(false)];
        let shown = side(above).1;
        let places = choice_list(
            "caption-position",
            sides,
            Some(above),
            shown,
            |shell, above, _, _| shell.dialogs.caption.above = above,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labeled(
                t(cx, MessageKey::EditorDialogCaptionLabel),
                labels,
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogCaptionText),
                text,
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogLayoutPosition),
                places,
                cx,
            ))
            .into_any_element()
    }
}
