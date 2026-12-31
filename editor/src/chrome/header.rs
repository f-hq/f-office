//! The header, in the design system's two rows: the title row with the mark, the first commands,
//! the document's title, the command search and the document's state, and under it the menu bar
//! with the comments and the editing mode. In the desktop app the title row is the window's title
//! bar.
//!
//! A page that draws its own header, such as f-office.org's `/docs`, turns the header off
//! ([`super::ChromeConfig::header`]) and draws it over the editor: the editor then keeps the
//! header's area free and draws only the menu bar in it, in the same place, under the page's
//! title and to the right of the page's mark.

use std::sync::{Arc, LazyLock};

use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight, Hsla,
    Image, ImageFormat, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, img,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Selectable as _, Side, Sizable as _, TitleBar,
    button::{Button, ButtonRounded, ButtonVariants as _},
    input::{Escape, Input, InputEvent, InputState},
    kbd::Kbd,
    menu::{DropdownMenu as _, PopupMenuItem},
    switch::Switch,
    tooltip::Tooltip,
};

use super::browser_keys::KeyHost;
use super::command::Command;
use super::command_table::{
    CONTEXT, RunCommand, label_for, mode_label_for, row_with_id, theme_label_for,
};
use super::connect_agent_popover::agent_live_dot_color;
use super::icons::Icon;
use super::menus::enabled;
use super::toolbar::mode_icon;
use super::{
    AboutDialogView, ChromeState, EditorShell, SAVE_TO_DRIVE_ITEM_ID, UpdatePillKind,
    show_save_to_drive, tagged,
};
use crate::contract::{EditorCommand, HostAction, SyncStatus, ThemeMode};
use crate::i18n::{Arg, Catalog, MessageKey, is_rtl, t, t_fmt};
use crate::theme::{ChromeTheme, size};

/// The F-Office mark of f-office.org's header, the one file that its pages and this header draw.
const MARK_SVG: &str = include_str!("../../../packages/docs-react/src/assets/mark.svg");

/// The size that the mark's file names: 512 units of its square.
const MARK_FILE_SIZE: &str = r#"width="512" height="512""#;

/// Where the menu bar starts from the left in the area under a page's own header: right of the
/// page's 40-pixel mark, so that its texts line up with the page's title.
const EMBEDDED_MENU_LEFT: f32 = 62.0;

/// The space at each side of the title's text, inside its box.
const TEXT_INSET: f32 = 6.0;

/// The space between two controls of the title row.
const GAP: f32 = 2.0;

/// The space between the bordered buttons of the menu row.
const PILL_GAP: f32 = 6.0;

/// The side of the dot of an unsaved local file or of the agents' button.
const DOT: f32 = 8.0;

/// The narrowest window whose command search shows its key.
const SEARCH_KEY_FROM: f32 = 1100.0;

/// The narrowest window whose command search is a field; below it, it is an icon.
const SEARCH_FIELD_FROM: f32 = 900.0;

/// The narrowest window whose menu row names its buttons; below it, they are icons.
const PILL_LABELS_FROM: f32 = 760.0;

/// The width of the command search in a window: an icon's in a narrow one, then a field that
/// grows with the window.
fn search_width(window: f32) -> f32 {
    if window < SEARCH_FIELD_FROM {
        size::BUTTON
    } else if window < SEARCH_KEY_FROM {
        180.0
    } else {
        (window * 0.26).min(365.0)
    }
}

/// The mark at the header's size. GPUI draws an SVG image at the size that its file names, so
/// the file names the size of the mark in the header; its gradients and shading are the file's.
pub(super) fn mark_image() -> Arc<Image> {
    static MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
        let side = size::MARK;
        let svg = MARK_SVG.replacen(
            MARK_FILE_SIZE,
            &format!(r#"width="{side}" height="{side}""#),
            1,
        );
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
    });
    MARK.clone()
}

/// The mark in a box as high as the title row's controls.
fn mark() -> Div {
    div()
        .debug_selector(|| "mark".to_owned())
        .size(px(size::TITLE_BUTTON))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .child(img(mark_image()).size(px(size::MARK)))
}

/// A row of the header whose children run from the right in a right-to-left interface.
fn row(rtl: bool) -> Div {
    let row = div().flex().items_center();
    if rtl {
        row.flex_row_reverse()
    } else {
        row.flex_row()
    }
}

/// Keeps a press on the title row's controls from its listeners that drag or zoom the window.
fn stop_titlebar_drag(container: Div) -> Div {
    container.on_mouse_down(MouseButton::Left, |_, window, cx| {
        window.prevent_default();
        cx.stop_propagation();
    })
}

/// The width of the title's field, near that of its text: a short name sits right beside the
/// commands, and a long one has room.
fn title_width(title: &str, focused: bool) -> f32 {
    let min_width = if focused { 160.0 } else { 84.0 };
    let estimated = (title.chars().count() as f32) * 7.0 + 18.0;
    estimated.clamp(min_width, 260.0)
}

/// A round dot of the given color.
fn dot(color: gpui::Hsla) -> Div {
    div().size(px(DOT)).flex_none().rounded_full().bg(color)
}

/// The tooltip of a local file: its place on this computer, and whether it has changes that are
/// not saved.
fn local_tooltip(path: Option<&str>, modified: bool, catalog: &Catalog) -> SharedString {
    match (path, modified) {
        (Some(path), false) => path.to_owned().into(),
        (Some(path), true) => catalog.format(
            MessageKey::EditorHeaderUnsavedChanges,
            &[("path", Arg::Str(path))],
        ),
        (None, _) => catalog.translate(MessageKey::EditorHeaderNotSavedYet),
    }
}

/// The label of the agents' button: Connect agent with no agent, else their count.
fn agents_label(count: usize, catalog: &Catalog) -> SharedString {
    catalog.format(
        MessageKey::EditorHeaderAgentCount,
        &[("count", Arg::Uint(count))],
    )
}

/// The header's state: the title field and the title that the host last confirmed.
pub(super) struct HeaderState {
    title: Entity<InputState>,
    committed: SharedString,
    _events: Subscription,
}

impl HeaderState {
    pub(super) fn new(
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<EditorShell>,
    ) -> HeaderState {
        let initial = state.title.clone();
        let title = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let events = cx.subscribe_in(
            &title,
            window,
            |shell: &mut EditorShell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    shell.commit_title(window, cx);
                    shell.focus_document(window, cx);
                }
                InputEvent::Blur => shell.commit_title(window, cx),
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        HeaderState {
            title,
            committed: state.title.clone(),
            _events: events,
        }
    }

    /// Shows a title that the host changed, unless the user is editing the title.
    pub(super) fn sync(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<EditorShell>,
    ) {
        if state.title == self.committed || self.has_focus(window, cx) {
            return;
        }
        self.committed = state.title.clone();
        self.reset_title_display(state.title.clone(), window, cx);
    }

    /// Updates the title input text and resets its caret and horizontal scroll back to the start
    /// so a long filename shows its beginning instead of staying scrolled to the tail.
    fn reset_title_display(
        &self,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<EditorShell>,
    ) {
        self.title.update(cx, |input, cx| {
            input.set_value(title, window, cx);
            input.set_selected_range(0..0, cx);
        });
    }

    /// Whether the title field has the focus.
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.title.focus_handle(cx).contains_focused(window, cx)
    }

    /// The text in the title field.
    pub(super) fn text(&self, cx: &App) -> SharedString {
        self.title.read(cx).value()
    }
}

impl EditorShell {
    /// Puts the focus in the title field with its text selected.
    pub(super) fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.header.title.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Sends a changed title to the host; an empty title goes back to the last one.
    fn commit_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.header.text(cx);
        let title = SharedString::from(text.trim().to_owned());
        if title.is_empty() {
            self.cancel_title(window, cx);
            return;
        }
        self.header.reset_title_display(title.clone(), window, cx);
        if title == self.header.committed {
            return;
        }
        self.header.committed = title.clone();
        self.run(
            Command::Host(HostAction::RenameDocument {
                title: title.to_string(),
            }),
            window,
            cx,
        );
    }

    /// Puts the last title back and returns the focus to the document.
    fn cancel_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.header.committed.clone();
        self.header.reset_title_display(title, window, cx);
        self.focus_document(window, cx);
    }

    /// A button of the title row that shows a text, or an icon beside one.
    fn text_button(
        &self,
        id: &'static str,
        command: Command,
        label: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .h(px(size::TITLE_BUTTON))
            .px_2()
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(command.clone(), window, cx);
            }))
            .child(
                row(is_rtl(cx))
                    .gap(px(6.0))
                    .text_size(px(size::LABEL_TEXT))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
    }

    /// An icon button of the title row.
    fn title_icon(&self, id: &'static str, icon: Icon, on: bool, cx: &App) -> Button {
        let ink = ChromeTheme::palette(cx).ink.hsla();
        let color = if on { ink } else { ink.opacity(size::OFF) };
        Button::new(id)
            .ghost()
            .p_0()
            .h(px(size::TITLE_BUTTON))
            .w(px(size::BUTTON))
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .disabled(!on)
            .child(icon.element(size::SMALL_ICON, color))
    }

    /// An icon button of the title row that runs a command, with the command's key in its
    /// tooltip; none where the chrome does not offer the command.
    fn title_command(
        &self,
        (id, icon): (&'static str, Icon),
        command: Command,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.available(&command, cx) {
            return None;
        }
        let action = RunCommand(command.clone());
        let button = self
            .title_icon(id, icon, enabled(&command, state), cx)
            .tooltip_with_action(label_for(&command, cx), &action, Some(CONTEXT))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(command.clone(), window, cx);
            }));
        Some(tagged(id, button))
    }

    /// The header's area: the title row and the menu row, or the menu bar alone where a page
    /// draws its own header over the editor.
    pub(super) fn render_header(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let area = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .bg(palette.bar.hsla());
        if !self.config().header {
            let bar = self
                .config()
                .menu_bar
                .then(|| self.render_menu_bar(state, window, cx).into_any_element());
            let menus = row(is_rtl(cx)).h(px(size::MENU_ROW)).children(bar);
            let menus = if is_rtl(cx) {
                menus.pr(px(EMBEDDED_MENU_LEFT))
            } else {
                menus.pl(px(EMBEDDED_MENU_LEFT))
            };
            return area
                .id("header")
                .debug_selector(|| "header-area".to_owned())
                .h(px(size::HEADER))
                .justify_end()
                .child(menus)
                .into_any_element();
        }
        let title_row = self.render_title_row(state, window, cx);
        let menu_row = self
            .top_rows(state)
            .menus
            .then(|| self.render_menu_row(state, window, cx));
        area.id("header")
            .debug_selector(|| "header".to_owned())
            .child(title_row)
            .children(menu_row)
            .into_any_element()
    }

    /// The title row: the first commands and the title, the command search in the middle, and
    /// the document's state at the end. Its empty parts drag the desktop app's window.
    fn render_title_row(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let rtl = is_rtl(cx);
        let side = || row(rtl).flex_1().min_w_0().h_full();
        let start = self.render_title_start(state, window, cx);
        let end = self.render_title_end(state, window, cx);
        let content = row(rtl)
            .debug_selector(|| "title-row".to_owned())
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .child(side().child(stop_titlebar_drag(start)))
            .children(self.render_search(window, cx))
            .child(side().justify_end().child(stop_titlebar_drag(end)));
        if !self.config().unified_titlebar {
            return content
                .flex_none()
                .w_full()
                .h(px(size::TITLE_ROW))
                .px(px(size::EDGE))
                .into_any_element();
        }
        let request_close = self.target.request_close.clone();
        let content = if rtl {
            content.pl(px(size::EDGE))
        } else {
            content.pr(px(size::EDGE))
        };
        TitleBar::new()
            .h(px(size::TITLE_ROW))
            .bg(palette.bar.hsla())
            .border_color(gpui::transparent_black())
            .on_close_window(move |_, window, cx| {
                if (request_close)(window, cx) {
                    window.remove_window();
                }
            })
            .child(content)
            .into_any_element()
    }

    /// The start of the title row: the mark, Open and Print on the desktop, Save, Undo and Redo, and the
    /// title after a line.
    fn render_title_start(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = ChromeTheme::palette(cx).line.hsla();
        let editor = Command::Editor;
        let open = self
            .config()
            .unified_titlebar
            .then(|| {
                let open = Command::Host(HostAction::OpenFile);
                self.title_command(("titlebar-open", Icon::FolderOpen), open, state, cx)
            })
            .flatten();
        let save = editor(EditorCommand::SaveNow);
        let save = self.title_command(("titlebar-save", Icon::Save), save, state, cx);
        let to_drive = show_save_to_drive(self.config(), &state.sync).then(|| {
            let command = Command::Custom(SharedString::new_static(SAVE_TO_DRIVE_ITEM_ID));
            let button = self
                .title_icon("titlebar-save-to-drive", Icon::CloudUpload, true, cx)
                .tooltip(t(cx, MessageKey::EditorMenuSaveToDrive))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(command.clone(), window, cx);
                }));
            tagged("titlebar-save-to-drive", button)
        });
        let print = self
            .config()
            .unified_titlebar
            .then(|| {
                let print = Command::Host(HostAction::Print);
                self.title_command(("titlebar-print", Icon::Print), print, state, cx)
            })
            .flatten();
        let undo = editor(EditorCommand::Undo);
        let undo = self.title_command(("titlebar-undo", Icon::Undo), undo, state, cx);
        let redo = editor(EditorCommand::Redo);
        let redo = self.title_command(("titlebar-redo", Icon::Redo), redo, state, cx);
        row(is_rtl(cx))
            .debug_selector(|| "titlebar-start".to_owned())
            .min_w_0()
            .gap(px(GAP))
            .child(self.render_mark(cx))
            .children(open)
            .children(save)
            .children(to_drive)
            .children(print)
            .children(undo)
            .children(redo)
            .child(div().flex_none().w(px(1.0)).h(px(18.0)).mx_1().bg(line))
            .child(self.render_title(state, window, cx))
    }

    /// The command search: a field that opens the search of the menus, with its key.
    fn render_search(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let command = Command::Editor(EditorCommand::OpenMenuSearch);
        if !self.available(&command, cx) {
            return None;
        }
        let palette = ChromeTheme::palette(cx);
        let width = f32::from(window.viewport_size().width);
        let label = t(cx, MessageKey::EditorHeaderSearchCommands);
        let run = command.clone();
        let button = Button::new("command-search")
            .ghost()
            .h(px(size::TITLE_BUTTON))
            .w(px(search_width(width)))
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(run.clone(), window, cx);
            }));
        let muted = palette.muted.hsla();
        let icon = Icon::Search.element(size::SMALL_ICON, muted);
        let button = if width < SEARCH_FIELD_FROM {
            button
                .p_0()
                .tooltip_with_action(label, &RunCommand(command), Some(CONTEXT))
                .child(icon)
        } else {
            let key = (width >= SEARCH_KEY_FROM)
                .then(|| row_with_id("searchMenus"))
                .flatten()
                .and_then(|row| KeyHost::current(cx).keystrokes(row.keys.first()?))
                .and_then(|strokes| strokes.into_iter().next())
                .map(|stroke| Kbd::new(stroke).appearance(false));
            button
                .px(px(10.0))
                .bg(palette.panel.hsla())
                .border_1()
                .border_color(palette.line.hsla())
                .child(
                    row(is_rtl(cx))
                        .w_full()
                        .gap(px(10.0))
                        .text_size(px(size::LABEL_TEXT))
                        .text_color(muted)
                        .child(icon)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(is_rtl(cx), |text| text.text_right())
                                .child(label),
                        )
                        .children(key),
                )
        };
        Some(tagged("command-search", stop_titlebar_drag(div()).child(button)).into_any_element())
    }

    /// The end of the title row: the sync indicator, Files, the other people's avatars, Share,
    /// the theme button, and Connect agent or the agents, then the account.
    fn render_title_end(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut end = row(is_rtl(cx))
            .debug_selector(|| "cloud-bar".to_owned())
            .flex_none()
            .gap(px(GAP));
        if let Some(enabled) = state.auto_save
            && matches!(state.sync, SyncStatus::Local { .. })
        {
            end = end.child(self.render_autosave_toggle(enabled, cx));
        }
        end = end.child(self.render_sync(&state.sync, cx));
        if self.config().in_app_about_and_updates
            && let Some(pill) = state.update_pill
        {
            end = end.child(self.render_update_pill(pill, cx));
        }
        let files = Command::Host(HostAction::OpenDocumentList);
        if self.available(&files, cx) {
            end = end.child(tagged(
                "header-files",
                self.title_icon("files", Icon::Folder, true, cx)
                    .tooltip(t(cx, MessageKey::EditorHeaderFiles))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.run(files.clone(), window, cx);
                    })),
            ));
        }
        if let Some(stack) = self.render_avatar_stack(state, window, cx) {
            end = end.child(stack);
        }
        let share = Command::Host(HostAction::Share);
        if self.available(&share, cx) {
            let label = t(cx, MessageKey::CommonShare);
            end = end.child(tagged(
                "header-share",
                self.text_button("share", share, label, cx),
            ));
        }
        end = end.child(tagged(
            "header-theme",
            self.render_theme_button(state.view.theme, cx),
        ));
        if let Some(agents) = self.render_agents_button(state, cx) {
            end = end.child(agents);
        }
        if self.config().in_app_account
            && let Some(account) = &state.account
        {
            end = end.child(self.render_account_control(account, cx));
        }
        end
    }

    /// The menu row: the menus, and at its end the comments and the editing mode.
    fn render_menu_row(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let labels = f32::from(window.viewport_size().width) >= PILL_LABELS_FROM;
        let menu_bar = self.render_menu_bar(state, window, cx).into_any_element();
        let comments = self.render_comments_pill(state, labels, cx);
        let mode = self.render_mode_pill(state, labels, cx);
        row(is_rtl(cx))
            .debug_selector(|| "menu-row".to_owned())
            .flex_none()
            .h(px(size::MENU_ROW))
            .px(px(size::EDGE))
            .child(menu_bar)
            .child(div().flex_1())
            .child(
                row(is_rtl(cx))
                    .flex_none()
                    .gap(px(PILL_GAP))
                    .children(comments)
                    .children(mode),
            )
    }

    /// A bordered button of the menu row: an icon, with its label where the row has the room.
    fn pill(
        &self,
        id: &'static str,
        (icon, label): (Icon, Option<SharedString>),
        ink: Hsla,
        cx: &App,
    ) -> Button {
        let palette = ChromeTheme::palette(cx);
        Button::new(id)
            .ghost()
            .h(px(size::PILL))
            .px(px(7.0))
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .bg(palette.panel.hsla())
            .border_1()
            .border_color(palette.line.hsla())
            .child(
                row(is_rtl(cx))
                    .gap_1()
                    .text_size(px(size::LABEL_TEXT))
                    .text_color(ink)
                    .child(icon.element(size::SMALL_ICON, ink))
                    .children(label),
            )
    }

    /// The Comments button, which opens and closes the review panel; it is off while the document
    /// has no comment and no tracked change.
    fn render_comments_pill(
        &self,
        state: &ChromeState,
        labels: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let command = Command::Editor(EditorCommand::ToggleReviewPanel);
        if !self.available(&command, cx) {
            return None;
        }
        let shown = state.review.shows_panel(state.view.review_panel);
        let on = enabled(&command, state);
        let label = labels.then(|| t(cx, MessageKey::ViewerReviewComments));
        let action = RunCommand(command.clone());
        let palette = ChromeTheme::palette(cx);
        let active = palette.active.hsla();
        let ink = match (on, shown) {
            (false, _) => palette.ink.hsla().opacity(size::OFF),
            (true, true) => palette.accent.hsla(),
            (true, false) => palette.ink.hsla(),
        };
        let button = self
            .pill("review-toggle", (Icon::Comments, label), ink, cx)
            .selected(shown)
            .when(shown, |button| button.bg(active))
            .disabled(!on)
            .tooltip_with_action(label_for(&command, cx), &action, Some(CONTEXT))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(command.clone(), window, cx);
            }));
        Some(tagged("review-toggle", button))
    }

    /// The editing mode's button, which opens the menu of the modes; none where the chrome
    /// offers no mode. Suggesting fills it.
    fn render_mode_pill(
        &self,
        state: &ChromeState,
        labels: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let modes = self.editing_modes(cx);
        if modes.is_empty() {
            return None;
        }
        let palette = ChromeTheme::palette(cx);
        let mode = state.view.editing_mode;
        let label = mode_label_for(mode, cx);
        let button = self
            .pill(
                "editing-mode",
                (mode_icon(mode), labels.then(|| label.clone())),
                palette.ink.hsla(),
                cx,
            )
            .when(mode == crate::contract::EditingMode::Suggesting, |button| {
                button.bg(palette.active.hsla())
            })
            .tooltip(label)
            .child(Icon::ChevronDown.element(size::ARROW_ICON, palette.ink.hsla()));
        Some(tagged("editing-mode", self.mode_menu(button, modes, state)))
    }

    /// The mark: a button where the host has a list of documents, else the mark alone.
    fn render_mark(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = Command::Host(HostAction::OpenDocumentList);
        // The desktop app's mark is the window's, and Files opens the list.
        if self.config().unified_titlebar || !self.available(&list, cx) {
            return mark().into_any_element();
        }
        Button::new("document-list")
            .ghost()
            .p_0()
            .size(px(size::TITLE_BUTTON))
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .tooltip(t(cx, MessageKey::EditorHeaderDocuments))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(list.clone(), window, cx);
            }))
            .child(mark())
            .into_any_element()
    }

    /// The title: a field that renames the document where the host can rename it, else the
    /// title's text.
    fn render_title(
        &self,
        state: &ChromeState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let rtl = is_rtl(cx);
        let rename = Command::Host(HostAction::RenameDocument {
            title: String::new(),
        });
        let focused = self.header.has_focus(window, cx);
        let title = div()
            .id("title")
            .debug_selector(|| "title".to_owned())
            .h(px(size::TITLE_BUTTON))
            .w(px(title_width(state.title.as_ref(), focused)))
            .min_w_0()
            .flex()
            .items_center()
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(size::LABEL_TEXT))
            .when(rtl, |title| title.justify_end());
        if !self.available(&rename, cx) {
            return title
                .px(px(TEXT_INSET))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(state.title.clone())
                .into_any_element();
        }
        let line = palette.line.hsla();
        let title = title
            .rounded(px(size::RADIUS_CONTROL))
            .border_1()
            .border_color(if focused {
                palette.accent.hsla()
            } else {
                gpui::transparent_black()
            })
            .when(!focused, |title| {
                title.hover(move |style| style.border_color(line))
            });
        if rtl && !focused {
            return title
                .px(px(TEXT_INSET - 1.0))
                .cursor_text()
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.focus_title(window, cx);
                }))
                .child(state.title.clone())
                .into_any_element();
        }
        title
            .on_action(cx.listener(|shell, _: &Escape, window, cx| {
                shell.cancel_title(window, cx);
            }))
            .child(
                Input::new(&self.header.title)
                    .appearance(false)
                    .h(px(size::TITLE_BUTTON - 2.0))
                    .px(px(TEXT_INSET - 1.0))
                    .py_0()
                    .text_size(px(size::LABEL_TEXT)),
            )
            .into_any_element()
    }

    /// Local AutoSave label and compact switch, shown immediately beside the `Local` status pill.
    fn render_autosave_toggle(&self, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ChromeTheme::palette(cx);
        let rtl = Catalog::global(cx).is_rtl();
        let label = t(cx, MessageKey::EditorHeaderAutoSave);
        let tooltip = t(cx, MessageKey::EditorHeaderAutoSaveTooltip);
        let label_color = if enabled {
            palette.ink.hsla()
        } else {
            palette.muted.hsla()
        };
        let row = div()
            .id("header-autosave")
            .debug_selector(|| "header-autosave".to_owned())
            .flex()
            .flex_none()
            .items_center()
            .h(px(size::TITLE_BUTTON))
            .px(px(4.0))
            .gap(px(6.0));
        let row = if rtl {
            row.flex_row_reverse()
        } else {
            row.flex_row()
        };
        row.child(
            div()
                .text_size(px(size::LABEL_TEXT))
                .text_color(label_color)
                .child(label.clone()),
        )
        .child(
            Switch::new("autosave-switch")
                .small()
                .checked(enabled)
                .accessibility_label(label)
                .tooltip(tooltip)
                .on_change(cx.listener(|shell, checked, window, cx| {
                    shell.set_auto_save(*checked, window, cx);
                })),
        )
    }

    /// Connect agent, the primary button while no agent is connected, or the count of the agents
    /// with a live dot.
    fn render_agents_button(&self, state: &ChromeState, cx: &mut Context<Self>) -> Option<Div> {
        let agents = Command::Host(HostAction::ConnectAgent);
        if !self.available(&agents, cx) {
            return None;
        }
        let label = agents_label(state.agents, Catalog::global(cx));
        let button = if state.agents == 0 {
            self.text_button("connect-agent", agents, label, cx)
                .primary()
                .tooltip(t(cx, MessageKey::EditorHeaderConnectAgentTooltip))
        } else {
            let live = row(is_rtl(cx))
                .gap(px(6.0))
                .child(dot(agent_live_dot_color(cx)))
                .child(label);
            self.text_button("connect-agent", agents, live, cx)
                .tooltip(t(cx, MessageKey::EditorHeaderAgents))
        };
        let gap = px(GAP * 2.0);
        let place = tagged("header-agents", button);
        Some(if is_rtl(cx) {
            place.mr(gap)
        } else {
            place.ml(gap)
        })
    }

    /// Quiet desktop-only update button in the title row, shown ONLY when an update is `ReadyToRestart`
    /// (`"Restart to update"`) or `Available` (`"Update available"`). Clicking opens the About &
    /// Updates dialog. Never rendered on web / embedded builds.
    fn render_update_pill(&self, pill: UpdatePillKind, cx: &mut Context<Self>) -> gpui::Div {
        let palette = ChromeTheme::palette(cx);
        let accent = match pill {
            UpdatePillKind::ReadyToRestart => agent_live_dot_color(cx),
            UpdatePillKind::Available => palette.accent.hsla(),
        };
        let label = pill.label();
        let btn = Button::new("header-update-pill")
            .ghost()
            .h(px(size::PILL))
            .px(px(10.0))
            .rounded(ButtonRounded::Size(px(size::RADIUS_CONTROL)))
            .bg(palette.panel.hsla())
            .border_1()
            .border_color(palette.line.hsla())
            .tooltip(label)
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.open_about_dialog(AboutDialogView::About, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(size::LABEL_TEXT))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.ink.hsla())
                    .child(dot(accent).size(px(7.0)))
                    .child(label),
            );
        tagged("header-update-pill", btn)
    }

    /// The sync indicator: where the document lives and how its saving stands. A file on this
    /// computer shows a page and Local, with a dot while it has unsaved changes and its place in
    /// the tooltip, and never a cloud; a document that a cloud store keeps shows the cloud and
    /// Drive, the arrows and Saving…, Not saved with Retry, or the agent that changed it.
    fn render_sync(&self, sync: &SyncStatus, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let muted = palette.muted.hsla();
        let icon_size = size::SMALL_ICON;
        let save = Command::Editor(EditorCommand::SaveNow);
        if let SyncStatus::NotSaved { reason } = sync
            && self.available(&save, cx)
        {
            let tooltip: SharedString = reason
                .clone()
                .map(SharedString::from)
                .unwrap_or_else(|| t(cx, MessageKey::EditorHeaderNotSaved));
            return self
                .text_button(
                    "retry-save",
                    save,
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(Icon::CloudError.element(icon_size, palette.negative.hsla()))
                        .child(t(cx, MessageKey::EditorHeaderNotSavedRetry)),
                    cx,
                )
                .tooltip(tooltip)
                .into_any_element();
        }
        let clickable_local = show_save_to_drive(self.config(), sync);
        let (icon, text, tooltip, unsaved): (Icon, SharedString, SharedString, bool) = match sync {
            SyncStatus::Local { path, modified } => {
                let local_tip = local_tooltip(path.as_deref(), *modified, Catalog::global(cx));
                let tooltip = if clickable_local {
                    let save_label = t(cx, MessageKey::EditorMenuSaveToDrive);
                    format!("{local_tip} · {save_label}").into()
                } else {
                    local_tip
                };
                (
                    Icon::File,
                    t(cx, MessageKey::EditorHeaderLocal),
                    tooltip,
                    *modified,
                )
            }
            SyncStatus::Saved => (
                Icon::CloudSaved,
                t(cx, MessageKey::EditorHeaderDrive),
                t(cx, MessageKey::EditorHeaderDriveSaved),
                false,
            ),
            SyncStatus::Saving => (
                Icon::CloudSaving,
                t(cx, MessageKey::EditorHeaderSaving),
                t(cx, MessageKey::EditorHeaderDriveSaving),
                false,
            ),
            SyncStatus::NotSaved { reason } => (
                Icon::CloudError,
                t(cx, MessageKey::EditorHeaderNotSaved),
                reason
                    .clone()
                    .map(SharedString::from)
                    .unwrap_or_else(|| t(cx, MessageKey::EditorHeaderNotSaved)),
                false,
            ),
            SyncStatus::AgentUpdated { agent_name } => {
                let text = t_fmt(
                    cx,
                    MessageKey::EditorHeaderUpdatedBy,
                    &[("agent", Arg::Str(agent_name))],
                );
                (Icon::CloudSaved, text.clone(), text, false)
            }
        };
        let mut badge = div()
            .id("sync")
            .debug_selector(|| "sync".to_owned())
            .flex()
            .flex_row()
            .items_center()
            .h(px(size::TITLE_BUTTON))
            .pl(px(6.0))
            .pr(px(6.0))
            .gap(px(6.0))
            .text_color(muted)
            .text_size(px(size::LABEL_TEXT))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .child(icon.element(icon_size, muted))
            .child(text);
        if clickable_local {
            let hover_bg = palette.hover.hsla();
            let cmd = Command::Custom(SharedString::new_static(SAVE_TO_DRIVE_ITEM_ID));
            badge = badge
                .rounded(px(size::RADIUS_CONTROL))
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(hover_bg))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(cmd.clone(), window, cx);
                }));
        }
        if unsaved {
            badge = badge.child(
                div()
                    .debug_selector(|| "sync-unsaved".to_owned())
                    .child(dot(muted).size(px(6.0))),
            );
        }
        badge.into_any_element()
    }

    /// The theme button: the sun while the window is light and the moon while it is dark, whose
    /// menu offers System, Light and Dark, each with its icon, and marks the choice.
    fn render_theme_button(&self, current: ThemeMode, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.target.focus.clone();
        let icon = if ChromeTheme::global(cx).dark {
            Icon::Moon
        } else {
            Icon::Sun
        };
        let theme_name = theme_label_for(current, cx);
        let tooltip = t_fmt(
            cx,
            MessageKey::CommonThemeLabel,
            &[("theme", Arg::Str(theme_name.as_ref()))],
        );
        let trigger = self.title_icon("theme", icon, true, cx);
        trigger.tooltip(tooltip).dropdown_menu(move |menu, _, cx| {
            let mut menu = menu
                .action_context(document.clone())
                .check_side(Side::Right)
                .min_w(px(144.0));
            for (mode, icon) in [
                (ThemeMode::System, Icon::Monitor),
                (ThemeMode::Light, Icon::Sun),
                (ThemeMode::Dark, Icon::Moon),
            ] {
                menu = menu.item(
                    PopupMenuItem::new(theme_label_for(mode, cx))
                        .icon(icon.kit_icon())
                        .checked(mode == current)
                        .action(Box::new(RunCommand(Command::Editor(
                            EditorCommand::SetTheme(mode),
                        )))),
                );
            }
            menu
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
        IntoElement, Render, SharedString, TestAppContext, VisualTestContext, Window, div, px,
    };

    use super::{Catalog, EditorShell, agents_label, local_tooltip};
    use crate::chrome::{ChromeConfig, ChromeState, ChromeTarget, test_chrome_state};
    use crate::contract::{
        CommandOutcome, EditRefusal, EditorCommand, HostAction, HostCapabilities,
    };

    struct TitleTestDoc {
        focus: FocusHandle,
        state: ChromeState,
        config: ChromeConfig,
        renamed: Vec<String>,
    }

    impl TitleTestDoc {
        fn new(title: &str, cx: &mut Context<Self>) -> Self {
            let mut config = ChromeConfig::full();
            config.unified_titlebar = true;
            let state = test_chrome_state(title, Some("/tmp/test.docx"));
            Self {
                focus: cx.focus_handle(),
                state,
                config,
                renamed: Vec::new(),
            }
        }
    }

    impl Focusable for TitleTestDoc {
        fn focus_handle(&self, _cx: &App) -> FocusHandle {
            self.focus.clone()
        }
    }

    impl Render for TitleTestDoc {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus)
        }
    }

    impl ChromeTarget for TitleTestDoc {
        fn chrome_state(&self, _cx: &App) -> ChromeState {
            self.state.clone()
        }

        fn supports(&self, _command: &EditorCommand) -> bool {
            true
        }

        fn host_capabilities(&self) -> HostCapabilities {
            HostCapabilities::default()
        }

        fn dispatch(
            &mut self,
            _command: EditorCommand,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Result<CommandOutcome, EditRefusal> {
            Ok(CommandOutcome::NoOp)
        }

        fn host_action(
            &mut self,
            action: HostAction,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if let HostAction::RenameDocument { title } = action {
                self.state.title = title.clone().into();
                self.renamed.push(title);
                cx.notify();
            }
        }

        fn clear_refusal(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

        fn chrome_config(&self) -> &ChromeConfig {
            &self.config
        }
    }

    /// Focuses the title input and moves the caret to the end of its text so the single-line
    /// viewport scrolls horizontally past the left edge, returning the scrolled x offset.
    fn focus_and_scroll_title_to_tail(
        shell: &Entity<EditorShell>,
        vcx: &mut VisualTestContext,
    ) -> f32 {
        shell.update_in(vcx, |shell, window, cx| {
            shell.header.title.update(cx, |input, cx| {
                input.focus(window, cx);
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        });
        vcx.run_until_parked();
        vcx.refresh().expect("refresh test window");
        vcx.run_until_parked();
        let x: f32 = shell.read_with(vcx, |shell, cx| {
            f32::from(shell.header.title.read(cx).scroll_offset().x)
        });
        assert!(
            x < 0.0,
            "precondition: long title should scroll past the start while editing its tail, got x={x}"
        );
        x
    }

    fn assert_title_at_start(
        shell: &Entity<EditorShell>,
        vcx: &mut VisualTestContext,
        expected: &str,
        context: &str,
    ) {
        // Render two frames so any one-frame deferred scroll override is consumed and the real
        // steady-state horizontal scroll offset is verified.
        vcx.run_until_parked();
        vcx.refresh().expect("refresh test window");
        vcx.run_until_parked();
        vcx.refresh().expect("refresh test window");
        vcx.run_until_parked();
        let (value, scroll_x, selection, focused) = vcx.update(|window, cx| {
            let shell = shell.read(cx);
            let input = shell.header.title.read(cx);
            (
                input.value(),
                input.scroll_offset().x,
                input.selected_range(),
                shell.header.has_focus(window, cx),
            )
        });
        assert!(!focused, "{context}: title input should not retain focus");
        assert_eq!(value.as_ref(), expected, "{context}: title value mismatch");
        assert_eq!(
            scroll_x,
            px(0.0),
            "{context}: horizontal scroll offset should reset to 0 (selection={selection:?}, focused={focused})"
        );
        assert_eq!(
            selection,
            0..0,
            "{context}: caret/selection should reset to 0..0"
        );
    }

    #[gpui::test]
    fn long_title_resets_horizontal_scroll_on_commit_blur_cancel_and_sync(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let initial_long =
            "Quarterly-Financial-Review-And-Operating-Plan-2026-Final-Revision-Desktop";
        let renamed_long =
            "Annual-Strategic-Board-Presentation-With-Appendix-Tables-And-Charts-2026";
        let synced_long = "Synced-Long-Document-Filename-Loaded-From-Host-Filesystem-Archive-2026";

        let doc_slot: Rc<RefCell<Option<Entity<TitleTestDoc>>>> = Rc::default();
        let doc_slot_init = doc_slot.clone();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let doc = cx.new(|cx| TitleTestDoc::new(initial_long, cx));
            *doc_slot_init.borrow_mut() = Some(doc.clone());
            EditorShell::new(doc, window, cx)
        });
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let doc = doc_slot.borrow().clone().expect("doc");

        // 1. Edit and commit a new long filename via Enter -> scroll resets to 0.
        shell.update_in(vcx, |shell, window, cx| {
            shell.header.title.update(cx, |input, cx| {
                input.focus(window, cx);
                input.set_value(SharedString::from(renamed_long), window, cx);
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        });
        vcx.run_until_parked();
        vcx.refresh().expect("refresh test window");
        vcx.run_until_parked();
        let edited_x: f32 = shell.read_with(vcx, |shell, cx| {
            f32::from(shell.header.title.read(cx).scroll_offset().x)
        });
        assert!(
            edited_x < 0.0,
            "precondition: typing a long title should scroll to its tail, got x={edited_x}"
        );
        vcx.simulate_keystrokes("enter");
        assert_title_at_start(&shell, vcx, renamed_long, "after Enter commit");
        assert_eq!(
            doc.read_with(vcx, |doc, _| doc.renamed.clone()),
            vec![renamed_long.to_owned()]
        );

        // 2. Focus, scroll to the tail without changing the title, then blur -> scroll resets to 0.
        focus_and_scroll_title_to_tail(&shell, vcx);
        shell.update_in(vcx, |shell, window, cx| {
            shell.focus_document(window, cx);
        });
        assert_title_at_start(&shell, vcx, renamed_long, "after unchanged blur");

        // 3. Focus, edit, scroll to the tail, then cancel via Escape -> scroll resets to 0.
        shell.update_in(vcx, |shell, window, cx| {
            shell.header.title.update(cx, |input, cx| {
                input.focus(window, cx);
                input.set_value(
                    SharedString::from(format!("{renamed_long}-unsaved-draft-suffix")),
                    window,
                    cx,
                );
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        });
        vcx.run_until_parked();
        vcx.refresh().expect("refresh test window");
        vcx.run_until_parked();
        shell.update_in(vcx, |shell, window, cx| {
            shell.cancel_title(window, cx);
        });
        assert_title_at_start(&shell, vcx, renamed_long, "after Escape cancel");

        // 4. Host syncs a new long title while unfocused -> scroll and caret start at 0.
        doc.update(vcx, |doc, cx| {
            doc.state.title = synced_long.into();
            cx.notify();
        });
        assert_title_at_start(&shell, vcx, synced_long, "after host sync");
    }

    #[test]
    fn a_local_file_names_its_place_and_its_unsaved_changes() {
        let en = Catalog::english();
        assert_eq!(
            local_tooltip(Some("/files/a.docx"), false, &en),
            "/files/a.docx"
        );
        assert_eq!(
            local_tooltip(Some("/files/a.docx"), true, &en),
            "/files/a.docx (unsaved changes)"
        );
        assert_eq!(local_tooltip(None, true, &en), "Not saved to a file yet");
    }

    #[test]
    fn the_agents_button_says_connect_agent_until_an_agent_connects() {
        let en = Catalog::english();
        assert_eq!(agents_label(0, &en), "Connect agent");
        assert_eq!(agents_label(1, &en), "1 agent");
        assert_eq!(agents_label(3, &en), "3 agents");
    }
}
