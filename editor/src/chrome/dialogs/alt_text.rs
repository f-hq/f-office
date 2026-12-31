//! The Alt text dialog: the text that describes the selected picture or shape for a person who
//! cannot see it. Empty text takes the description away.

use gpui::{
    AnyElement, Context, Entity, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
use gpui_component::input::{Input, InputState};

use super::{field, focus_field, set_text, text_of};
use crate::chrome::{ChromeState, EditorShell};
use crate::contract::{EditorCommand, ObjectAction};
use crate::i18n::{MessageKey, t};
use crate::theme::ChromeTheme;

/// The Alt text dialog's field.
pub(super) struct AltTextForm {
    text: Entity<InputState>,
}

impl AltTextForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> AltTextForm {
        AltTextForm {
            text: field(window, cx),
        }
    }
}

impl EditorShell {
    pub(super) fn open_alt_text(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let object = state.controls.object.as_ref();
        let text = object.map_or_else(String::new, |(_, object)| object.properties.alt.clone());
        let form = &self.dialogs.alt_text;
        set_text(&form.text, text, window, cx);
        focus_field(&form.text, window, cx);
    }

    pub(super) fn apply_alt_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = text_of(&self.dialogs.alt_text.text, cx).trim().to_owned();
        let command = EditorCommand::ChangeSelectedObject(ObjectAction::AltText(text));
        self.apply_from_dialog(command, window, cx);
    }

    pub(super) fn render_alt_text(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_color(palette.muted_foreground.hsla())
                    .child(t(cx, MessageKey::EditorObjectAltTextNote)),
            )
            .child(Input::new(&self.dialogs.alt_text.text))
            .into_any_element()
    }
}
