//! The dialogs: Page setup, Word count, Indentation options, Custom spacing, Word's Font and
//! Paragraph dialogs, Table properties, Split cells, Delete cells, Text direction, Keyboard
//! shortcuts, Search the menus, Alt text, Layout and Insert caption.
//!
//! The view's state says which dialog is open ([`UiDialog`]); the chrome draws it over the
//! window. Each dialog is modal: it takes the focus into its first field, closes with Escape,
//! Cancel or a press on the dimmed window around it, and applies with Enter or OK. A press in the
//! dialog keeps it open, and a press outside the open menu of one of its list buttons closes only
//! that menu. Each OK or Apply is one undo step. A value that the document cannot take shows a
//! message and keeps the dialog open.

mod alt_text;
mod caption;
mod delete_cells;
mod font;
mod indentation;
mod menu_search;
mod object_layout;
mod page_setup;
mod paragraph;
mod shortcuts;
mod spacing;
mod split_cells;
mod table_properties;
mod text_direction;
mod word_count;

pub use font::{Effect, FontStyle};
pub use menu_search::{menu_matches, menu_matches_for, menu_path_for};
pub use page_setup::{PAPER_SIZES, PaperSize, paper_size_of};
pub use paragraph::pagination_box_id;
pub use shortcuts::{ShortcutLine, matches_words, shortcut_sections, shortcut_sections_for};
pub use spacing::{SpacingChoice, spacing_choice};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement as _, KeyDownEvent, MouseButton, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use gpui_base::actions::{Cancel, Confirm};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    radio::{Radio, RadioGroup},
};

use super::icons::Icon;
use super::measure::{length_text, parse_length};
use super::{ChromeState, EditorShell, surface, tagged};
use crate::contract::{MeasurementUnit, UiDialog};
use crate::i18n::{MessageKey, t};
use crate::theme::{ChromeTheme, size};

/// The key context of the dialogs, the find bar and the link popover, where Escape cancels and
/// Enter applies.
pub const CONTEXT: &str = "EditorDialog";

/// Whether a dialog covers the window and takes every key: the dialogs, but not the find bar or
/// the link popover, which sit over the document view.
pub(super) fn is_modal(dialog: Option<UiDialog>) -> bool {
    matches!(
        dialog,
        Some(
            UiDialog::PageSetup
                | UiDialog::WordCount
                | UiDialog::Indentation
                | UiDialog::CustomSpacing
                | UiDialog::Font
                | UiDialog::Paragraph
                | UiDialog::TableProperties
                | UiDialog::KeyboardShortcuts
                | UiDialog::MenuSearch
                | UiDialog::AltText
                | UiDialog::SplitCells
                | UiDialog::DeleteCells
                | UiDialog::TextDirection
                | UiDialog::ObjectLayout
                | UiDialog::InsertCaption
        )
    )
}

/// The fields of the dialogs.
pub(super) struct DialogsState {
    /// The dialog's surface, which holds the focus when the dialog has no field.
    focus: FocusHandle,
    page_setup: page_setup::PageSetupForm,
    indentation: indentation::IndentationForm,
    spacing: spacing::SpacingForm,
    font: font::FontForm,
    paragraph: paragraph::ParagraphForm,
    table_properties: table_properties::TablePropertiesForm,
    shortcuts: shortcuts::ShortcutsForm,
    menu_search: menu_search::MenuSearchForm,
    alt_text: alt_text::AltTextForm,
    split_cells: split_cells::SplitCellsForm,
    delete_cells: delete_cells::DeleteCellsForm,
    text_direction: text_direction::TextDirectionForm,
    object_layout: object_layout::ObjectLayoutForm,
    caption: caption::CaptionForm,
    /// A message that keeps the dialog open, such as for margins that leave no room for text.
    message: Option<SharedString>,
    /// Whether the menu of one of the dialog's list buttons is open: a press outside the menu
    /// then closes the menu alone, and the dialog stays.
    list_open: bool,
}

impl DialogsState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> DialogsState {
        DialogsState {
            focus: cx.focus_handle(),
            page_setup: page_setup::PageSetupForm::new(window, cx),
            indentation: indentation::IndentationForm::new(window, cx),
            spacing: spacing::SpacingForm::new(window, cx),
            font: font::FontForm::new(window, cx),
            paragraph: paragraph::ParagraphForm::default(),
            table_properties: table_properties::TablePropertiesForm::new(window, cx),
            shortcuts: shortcuts::ShortcutsForm::new(window, cx),
            menu_search: menu_search::MenuSearchForm::new(window, cx),
            alt_text: alt_text::AltTextForm::new(window, cx),
            split_cells: split_cells::SplitCellsForm::new(window, cx),
            delete_cells: delete_cells::DeleteCellsForm::new(cx),
            text_direction: text_direction::TextDirectionForm::new(cx),
            object_layout: object_layout::ObjectLayoutForm::new(window, cx),
            caption: caption::CaptionForm::new(window, cx),
            message: None,
            list_open: false,
        }
    }

    /// Refreshes dialog input placeholders from the active UI locale catalog.
    pub(super) fn refresh_locale(&self, window: &mut Window, cx: &mut App) {
        self.menu_search.refresh_locale(window, cx);
        self.shortcuts.refresh_locale(window, cx);
    }

    /// Whether the focus is in a dialog.
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }
}

/// A text field of a dialog. Enter in it applies the dialog: the field passes the key on to the
/// dialog's binding of Enter.
fn field(window: &mut Window, cx: &mut Context<EditorShell>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx))
}

/// Sets a field's text.
fn set_text(
    input: &Entity<InputState>,
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    let text = text.into();
    input.update(cx, |input, cx| input.set_value(text, window, cx));
}

/// A length field of a dialog, in the unit that the view shows: its text field and the length
/// in twips that it last showed, which it gives back exactly while the person leaves its text as
/// it was, so that the unit's rounding never moves a length that the person did not change.
struct LengthField {
    input: Entity<InputState>,
    shown: Option<(SharedString, i32)>,
}

impl LengthField {
    fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> LengthField {
        LengthField {
            input: field(window, cx),
            shown: None,
        }
    }

    /// Shows `twips` in `unit`, or nothing, as for paragraphs whose lengths differ.
    fn show(
        &mut self,
        twips: Option<i32>,
        unit: MeasurementUnit,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text = SharedString::from(
            twips
                .map(|twips| length_text(twips, unit))
                .unwrap_or_default(),
        );
        self.shown = twips.map(|twips| (text.clone(), twips));
        set_text(&self.input, text, window, cx);
    }

    /// The field's length: the length that it showed while its text is unchanged, the length
    /// that the person typed, read in `unit` unless it names its own unit ([`parse_length`]), or
    /// none for an empty field. An error for text that is no length.
    fn length(&self, unit: MeasurementUnit, cx: &App) -> Result<Option<i32>, ()> {
        let text = text_of(&self.input, cx);
        if let Some((shown, twips)) = &self.shown
            && *shown == text
        {
            return Ok(Some(*twips));
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        parse_length(&text, unit).map(Some).ok_or(())
    }

    /// Shows the field's length, read in `from`, in the unit `to`. An empty field stays empty,
    /// and text that is no length stays for the person to correct.
    fn convert(
        &mut self,
        from: MeasurementUnit,
        to: MeasurementUnit,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Ok(Some(twips)) = self.length(from, cx) {
            self.show(Some(twips), to, window, cx);
        }
    }

    /// Whether the field is empty.
    fn is_empty(&self, cx: &App) -> bool {
        text_of(&self.input, cx).trim().is_empty()
    }
}

/// Puts the focus in a field with its text selected.
fn focus_field(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
}

/// The value of a format that the person changed in a dialog, which an apply sets: `shown` when
/// it differs from `opened`, the value that the dialog opened with; none when it is equal, or
/// when the field is empty and so keeps the text's own.
fn changed<T: PartialEq>(opened: Option<T>, shown: Option<T>) -> Option<T> {
    if opened == shown { None } else { shown }
}

/// A field's text.
fn text_of(input: &Entity<InputState>, cx: &App) -> SharedString {
    input.read(cx).value()
}

/// The width of the labels of a dialog's rows, which puts the controls of its rows in line.
const LABEL_WIDTH: f32 = 108.0;

/// A row of a dialog: a label and a control.
fn labeled(label: impl Into<SharedString>, control: impl gpui::IntoElement, cx: &App) -> gpui::Div {
    labeled_in(LABEL_WIDTH, label, control, cx)
}

/// A row of a dialog whose labels take `width` pixels, for a dialog with longer labels.
fn labeled_in(
    width: f32,
    label: impl Into<SharedString>,
    control: impl gpui::IntoElement,
    cx: &App,
) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(width))
                .flex_none()
                .text_color(palette.muted.hsla())
                .child(label.into()),
        )
        .child(control)
}

/// A list button of a dialog: it shows the current choice and opens a menu of the choices. A pick
/// runs `pick` on the shell.
fn choice_list<T: Copy + PartialEq + 'static>(
    id: &'static str,
    choices: Vec<(T, SharedString)>,
    current: Option<T>,
    shown: SharedString,
    pick: fn(&mut EditorShell, T, &mut Window, &mut Context<EditorShell>),
    cx: &mut Context<EditorShell>,
) -> gpui::Div {
    let palette = ChromeTheme::palette(cx);
    let shell = cx.entity().downgrade();
    let opened = shell.clone();
    let button = Button::new(id)
        .outline()
        .small()
        .w(px(160.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(div().overflow_hidden().whitespace_nowrap().child(shown))
                .child(Icon::ChevronDown.element(size::ARROW_ICON, palette.ink.hsla())),
        )
        .dropdown_menu(move |mut menu, _, _| {
            for (choice, label) in &choices {
                let choice = *choice;
                let shell = shell.clone();
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(current == Some(choice))
                        .on_click(move |_, window, cx| {
                            shell
                                .update(cx, |shell, cx| {
                                    pick(shell, choice, window, cx);
                                    cx.notify();
                                })
                                .ok();
                        }),
                );
            }
            menu
        })
        .on_open_change(move |open, _, cx| {
            opened
                .update(cx, |shell, _| shell.dialogs.list_open = *open)
                .ok();
        });
    tagged(id, button)
}

/// A list of choices of a dialog of which one is on, as Word's option buttons, one under the
/// other: a press on an enabled choice takes it, and while the list has the focus, which it
/// takes when its dialog opens, Up and Left take the enabled choice before the current one and
/// Down and Right the one after. Each choice comes with its label and whether it is enabled. A
/// pick runs `pick` on the shell.
fn radio_list<T: Copy + PartialEq + 'static>(
    id: &'static str,
    focus: &FocusHandle,
    choices: Vec<(T, SharedString, bool)>,
    current: T,
    pick: fn(&mut EditorShell, T),
    cx: &mut Context<EditorShell>,
) -> gpui::Stateful<gpui::Div> {
    let enabled: Vec<T> = choices
        .iter()
        .filter(|(_, _, on)| *on)
        .map(|(choice, _, _)| *choice)
        .collect();
    let all: Vec<(T, bool)> = choices
        .iter()
        .map(|(choice, _, on)| (*choice, *on))
        .collect();
    let group = RadioGroup::vertical(id)
        .selected_index(choices.iter().position(|(choice, ..)| *choice == current))
        .children(
            choices
                .into_iter()
                .enumerate()
                .map(|(index, (_, label, on))| {
                    Radio::new(SharedString::from(format!("{id}-{index}")))
                        .label(label)
                        .disabled(!on)
                }),
        )
        .on_click(cx.listener(move |shell, index: &usize, _, cx| {
            if let Some((choice, true)) = all.get(*index).copied() {
                pick(shell, choice);
                cx.notify();
            }
        }));
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .track_focus(focus)
        .on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
            let at = enabled.iter().position(|choice| *choice == current);
            let next = match (event.keystroke.key.as_str(), at) {
                ("up" | "left", Some(at)) => at.checked_sub(1),
                ("down" | "right", Some(at)) => Some(at + 1),
                ("up" | "left" | "down" | "right", None) => Some(0),
                _ => return,
            };
            if let Some(choice) = next.and_then(|next| enabled.get(next)) {
                pick(shell, *choice);
                cx.notify();
            }
            cx.stop_propagation();
        }))
        .child(group)
}

impl EditorShell {
    /// Fills a dialog that the view opened from the document's state and puts the focus in its
    /// first field.
    pub(super) fn open_dialog(
        &mut self,
        dialog: UiDialog,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.message = None;
        self.dialogs.list_open = false;
        match dialog {
            UiDialog::PageSetup => self.open_page_setup(state, window, cx),
            UiDialog::Indentation => self.open_indentation(state, window, cx),
            UiDialog::CustomSpacing => self.open_spacing(state, window, cx),
            UiDialog::Font => self.open_font(state, window, cx),
            UiDialog::Paragraph => self.open_paragraph(state, window, cx),
            UiDialog::TableProperties => self.open_table_properties(state, window, cx),
            UiDialog::KeyboardShortcuts => self.open_shortcuts(window, cx),
            UiDialog::MenuSearch => self.open_menu_search(window, cx),
            UiDialog::AltText => self.open_alt_text(state, window, cx),
            UiDialog::SplitCells => self.open_split_cells(state, window, cx),
            UiDialog::DeleteCells => self.open_delete_cells(state, window, cx),
            UiDialog::TextDirection => self.open_text_direction(state, window, cx),
            UiDialog::ObjectLayout => self.open_object_layout(state, window, cx),
            UiDialog::InsertCaption => self.open_caption(state, window, cx),
            UiDialog::WordCount
            | UiDialog::FocusTitle
            | UiDialog::Find
            | UiDialog::FindAndReplace
            | UiDialog::LinkPopover
            | UiDialog::InsertTable
            | UiDialog::CommentDraft => self.dialogs.focus.focus(window, cx),
        }
    }

    /// Applies the open dialog: Enter, OK or Apply.
    fn confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.dialog {
            Some(UiDialog::PageSetup) => self.apply_page_setup(window, cx),
            Some(UiDialog::Indentation) => self.apply_indentation(window, cx),
            Some(UiDialog::CustomSpacing) => self.apply_spacing(window, cx),
            Some(UiDialog::Font) => self.apply_font(window, cx),
            Some(UiDialog::Paragraph) => self.apply_paragraph(window, cx),
            Some(UiDialog::TableProperties) => self.apply_table_properties(window, cx),
            Some(UiDialog::MenuSearch) => self.run_menu_search_row(None, window, cx),
            Some(UiDialog::AltText) => self.apply_alt_text(window, cx),
            Some(UiDialog::SplitCells) => self.apply_split_cells(window, cx),
            Some(UiDialog::DeleteCells) => self.apply_delete_cells(window, cx),
            Some(UiDialog::TextDirection) => self.apply_text_direction(window, cx),
            Some(UiDialog::ObjectLayout) => self.apply_object_layout(window, cx),
            Some(UiDialog::InsertCaption) => self.apply_caption(window, cx),
            Some(UiDialog::WordCount | UiDialog::KeyboardShortcuts) => {
                self.close_dialog(window, cx);
            }
            _ => {}
        }
    }

    /// Shows a message in the open dialog and keeps it open.
    fn dialog_message(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.dialogs.message = Some(message.into());
        cx.notify();
    }

    /// Applies a change of the document from a dialog and closes it; a refused change keeps the
    /// dialog open with the refusal's words.
    fn apply_from_dialog(
        &mut self,
        command: crate::contract::EditorCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.run_editor(command, window, cx).is_some() {
            self.close_dialog(window, cx);
        } else if let Some(refusal) = self.state(cx).refusal {
            self.dialog_message(refusal.user_message(), cx);
        }
    }

    pub(super) fn render_dialog(
        &mut self,
        dialog: UiDialog,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, width, body, footer) = match dialog {
            UiDialog::PageSetup => (
                t(cx, MessageKey::EditorDialogPageSetupTitle),
                420.0,
                self.render_page_setup(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::WordCount => (
                t(cx, MessageKey::EditorDialogWordCountTitle),
                360.0,
                self.render_word_count(state, cx),
                self.close_only(cx),
            ),
            UiDialog::Indentation => (
                t(cx, MessageKey::EditorDialogIndentationTitle),
                400.0,
                self.render_indentation(cx),
                self.ok_cancel(t(cx, MessageKey::CommonApply), cx),
            ),
            UiDialog::CustomSpacing => (
                t(cx, MessageKey::EditorDialogSpacingTitle),
                400.0,
                self.render_spacing(cx),
                self.ok_cancel(t(cx, MessageKey::CommonApply), cx),
            ),
            UiDialog::Font => (
                t(cx, MessageKey::EditorDialogFontTitle),
                460.0,
                self.render_font(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::Paragraph => (
                t(cx, MessageKey::EditorDialogParagraphTitle),
                680.0,
                self.render_paragraph(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::TableProperties => (
                t(cx, MessageKey::EditorDialogTablePropertiesTitle),
                360.0,
                self.render_table_properties(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::SplitCells => (
                t(cx, MessageKey::EditorDialogSplitCellsTitle),
                360.0,
                self.render_split_cells(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::DeleteCells => (
                t(cx, MessageKey::EditorDialogDeleteCellsTitle),
                320.0,
                self.render_delete_cells(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::TextDirection => (
                t(cx, MessageKey::EditorDialogTextDirectionTitle),
                380.0,
                self.render_text_direction(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::KeyboardShortcuts => (
                t(cx, MessageKey::EditorDialogShortcutsTitle),
                560.0,
                self.render_shortcuts(state, window, cx),
                self.close_only(cx),
            ),
            UiDialog::AltText => (
                t(cx, MessageKey::EditorObjectAltText),
                420.0,
                self.render_alt_text(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::ObjectLayout => (
                t(cx, MessageKey::EditorDialogLayoutTitle),
                480.0,
                self.render_object_layout(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::InsertCaption => (
                t(cx, MessageKey::EditorDialogCaptionTitle),
                420.0,
                self.render_caption(cx),
                self.ok_cancel(t(cx, MessageKey::CommonOk), cx),
            ),
            UiDialog::MenuSearch => (
                t(cx, MessageKey::EditorCmdSearchMenus),
                520.0,
                self.render_menu_search(state, cx),
                None,
            ),
            UiDialog::FocusTitle
            | UiDialog::Find
            | UiDialog::FindAndReplace
            | UiDialog::LinkPopover
            | UiDialog::InsertTable
            | UiDialog::CommentDraft => return div().into_any_element(),
        };
        let palette = ChromeTheme::palette(cx);
        let message = self.dialogs.message.clone().map(|message| {
            div()
                .id("dialog-message")
                .debug_selector(|| "dialog-message".to_owned())
                .text_color(palette.negative.hsla())
                .child(message)
        });
        div()
            .id("dialog-backdrop")
            .debug_selector(|| "dialog-backdrop".to_owned())
            .absolute()
            .inset_0()
            .occlude()
            .bg(crate::theme::backdrop())
            // The dialog over the backdrop takes the presses on it, so this hears only the
            // presses around it.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    if !shell.dialogs.list_open {
                        shell.close_dialog(window, cx);
                    }
                }),
            )
            .flex()
            .items_center()
            .justify_center()
            .child(
                surface(cx)
                    .id("dialog")
                    .debug_selector(|| "dialog".to_owned())
                    .occlude()
                    .key_context(CONTEXT)
                    .track_focus(&self.dialogs.focus)
                    .on_action(cx.listener(|shell, _: &Escape, window, cx| {
                        shell.close_dialog(window, cx);
                    }))
                    .on_action(cx.listener(|shell, _: &Cancel, window, cx| {
                        shell.close_dialog(window, cx);
                    }))
                    .on_action(cx.listener(|shell, _: &Confirm, window, cx| {
                        shell.confirm_dialog(window, cx);
                    }))
                    .w(px(width))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .text_color(palette.ink.hsla())
                    .text_size(px(size::TEXT))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(body)
                    .children(message)
                    .children(footer),
            )
            .into_any_element()
    }

    /// The footer of a dialog that applies: Cancel and OK or Apply.
    fn ok_cancel(&self, ok: SharedString, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(tagged(
                    "dialog-cancel",
                    Button::new("dialog-cancel")
                        .outline()
                        .label(t(cx, MessageKey::CommonCancel))
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.close_dialog(window, cx);
                        })),
                ))
                .child(tagged(
                    "dialog-ok",
                    Button::new("dialog-ok")
                        .primary()
                        .label(ok)
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.confirm_dialog(window, cx);
                        })),
                ))
                .into_any_element(),
        )
    }

    /// The footer of a dialog that only shows: Close.
    fn close_only(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .child(tagged(
                    "dialog-close",
                    Button::new("dialog-close")
                        .primary()
                        .label(t(cx, MessageKey::CommonClose))
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.close_dialog(window, cx);
                        })),
                ))
                .into_any_element(),
        )
    }
}
