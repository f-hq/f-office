//! The editor page menu as it shows: the context menu of the pages that a right click or
//! Shift+F10 opens, with Word's field Search the menus at its top and under it the groups of
//! [`EditorView::page_menu`], with the menus that their items open and their keys.
//!
//! The field takes the keys while the menu is open, so that typed words go into it, while Up and
//! Down move between the items, Enter runs the chosen one and Escape closes the menu, as the
//! field's hint in Word says; Left and Right open and close the menus of the items while the
//! field is empty. While the field holds words, the menu shows only the enabled items whose
//! names, after the names of the menus that hold them, have every word, in the chosen language or
//! in English, in the menu's order, with the first one chosen.

use gpui::{
    Action, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, WeakEntity, Window, div, px,
};
use gpui_base::actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_component::{
    Sizable as _,
    input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp},
    kbd::Kbd,
    menu::{PopupMenu, PopupMenuItem},
};

use crate::chrome::browser_keys::KeyHost;
use crate::chrome::dialogs::matches_words;
use crate::chrome::icons::Icon;
use crate::clipboard::PasteKind;
use crate::i18n::{MessageKey, t};
use crate::input::PageMenuItem;
use crate::theme::{ChromeTheme, size};
use crate::view::EditorView;

/// The least space between the editor page menu and the window's sides, in logical pixels.
pub(crate) const PAGE_MENU_MARGIN: f32 = 8.0;

/// The field Search the menus of the open page menu, and the menu that its words filter.
pub(crate) struct PageMenuSearch {
    field: Entity<InputState>,
    menu: WeakEntity<PopupMenu>,
    _changes: Subscription,
}

/// What the page menu shows under its field.
#[derive(Clone, Debug)]
enum PageMenuContent {
    /// The groups of the whole menu, while the field is empty.
    Groups(Vec<Vec<PageMenuRow>>),
    /// The enabled items whose names have the field's words.
    Found(Vec<FoundRow>),
}

/// An item of the editor page menu as the menu shows it, with whether it can run now and, for
/// an item that opens a menu of its own, the rows of that menu. The menu library builds the
/// menus of the items while it builds the page menu, also while the view is in an update, as
/// for the menu of the keyboard; so the view gives every state when the menu opens.
#[derive(Clone, Debug)]
pub(crate) struct PageMenuRow {
    item: PageMenuItem,
    enabled: bool,
    submenu: Option<Vec<Vec<SubmenuRow>>>,
}

/// An item of a menu that an item of the editor page menu opens, as that menu shows it.
#[derive(Clone, Debug)]
struct SubmenuRow {
    item: PageMenuItem,
    /// Whether it can run now.
    enabled: bool,
    /// Whether it shows a check mark.
    checked: bool,
}

/// An enabled item of the editor page menu whose name has the words of the field, with the name
/// that the menu shows for it: for an item of a menu of its own, the name of that menu, an
/// arrow and its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundRow {
    /// The item.
    pub item: PageMenuItem,
    /// Its name in the menu in the chosen language.
    pub label: SharedString,
}

impl EditorView {
    /// The rows of the editor page menu now, in the groups of [`Self::page_menu`].
    pub(crate) fn page_menu_rows(&self) -> Vec<Vec<PageMenuRow>> {
        self.page_menu()
            .into_iter()
            .map(|group| {
                group
                    .into_iter()
                    .map(|(item, enabled)| {
                        let submenu = item.submenu().map(|groups| {
                            groups
                                .into_iter()
                                .map(|group| {
                                    group
                                        .into_iter()
                                        .map(|item| self.submenu_row(item))
                                        .collect()
                                })
                                .collect()
                        });
                        PageMenuRow {
                            item,
                            enabled,
                            submenu,
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// The row of `item` of a menu of its own.
    fn submenu_row(&self, item: PageMenuItem) -> SubmenuRow {
        let (enabled, checked) = self.page_submenu_item(&item);
        SubmenuRow {
            item,
            enabled,
            checked,
        }
    }

    /// The enabled items of the editor page menu now whose names have every word of `words`,
    /// in the chosen language or in English, in the menu's order; an item that opens a menu of
    /// its own gives the enabled items of that menu, under its name.
    #[must_use]
    pub fn page_menu_found(&self, words: &str, cx: &App) -> Vec<FoundRow> {
        let mut found = Vec::new();
        for (item, enabled) in self.page_menu().into_iter().flatten() {
            if !enabled {
                continue;
            }
            let Some(groups) = item.submenu() else {
                push_found(&mut found, None, item, words, cx);
                continue;
            };
            for child in groups.into_iter().flatten() {
                if self.page_submenu_item(&child).0 {
                    push_found(&mut found, Some(&item), child, words, cx);
                }
            }
        }
        found
    }

    /// The words in the field Search the menus of the open page menu; none while no page menu
    /// is open.
    #[must_use]
    pub fn page_menu_search_words(&self, cx: &App) -> Option<SharedString> {
        let search = self.page_menu_search.as_ref()?;
        Some(search.field.read(cx).value())
    }

    /// A new empty field Search the menus for a page menu that opens, with the watch of its
    /// words; it takes the keys once the menu has taken the focus.
    fn page_menu_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let placeholder = t(cx, MessageKey::EditorCmdSearchMenus);
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let changes = cx.subscribe_in(
            &field,
            window,
            |view: &mut Self, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    view.filter_page_menu(window, cx);
                }
            },
        );
        let focus = field.clone();
        window.defer(cx, move |window, cx| {
            focus.update(cx, |field, cx| field.focus(window, cx));
        });
        (field, changes)
    }

    /// Shows in the open page menu what the words of its field find, or its groups when the
    /// field is empty, with the first item found chosen.
    fn filter_page_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.page_menu_search else {
            return;
        };
        let Some(menu) = search.menu.upgrade() else {
            return;
        };
        let field = search.field.clone();
        let words = field.read(cx).value();
        let content = if words.trim().is_empty() {
            PageMenuContent::Groups(self.page_menu_rows())
        } else {
            PageMenuContent::Found(self.page_menu_found(&words, cx))
        };
        let found = matches!(&content, PageMenuContent::Found(rows) if !rows.is_empty());
        let view = cx.entity().downgrade();
        menu.update(cx, |menu, cx| {
            menu.rebuild(window, cx, move |menu, window, cx| {
                fill_page_menu(menu, &view, &field, content, window, cx)
            });
        });
        if found {
            let focus = menu.read(cx).focus_handle(cx);
            pass_to_menu(&focus, Box::new(SelectDown), window, cx);
        }
    }

    /// Builds the editor page menu that Shift+F10 opens, with its field.
    pub(crate) fn build_keyboard_page_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let (field, changes) = self.page_menu_field(window, cx);
        let content = PageMenuContent::Groups(self.page_menu_rows());
        let view = cx.entity().downgrade();
        let shown = field.clone();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            fill_page_menu(menu, &view, &shown, content, window, cx)
        });
        self.page_menu_search = Some(PageMenuSearch {
            field,
            menu: menu.downgrade(),
            _changes: changes,
        });
        menu
    }
}

/// Adds `item` to `found` when its name, after the name of the menu `parent` that holds it, has
/// every word of `words` in the chosen language or in English.
fn push_found(
    found: &mut Vec<FoundRow>,
    parent: Option<&PageMenuItem>,
    item: PageMenuItem,
    words: &str,
    cx: &App,
) {
    let (label, english) = match parent {
        Some(parent) => (
            format!(
                "{} > {}",
                parent.localized_label(cx),
                item.localized_label(cx)
            ),
            format!("{} > {}", parent.label(), item.label()),
        ),
        None => (
            item.localized_label(cx).to_string(),
            item.label().to_owned(),
        ),
    };
    if matches_words(&label, words) || matches_words(&english, words) {
        found.push(FoundRow {
            item,
            label: label.into(),
        });
    }
}

/// Fills the context menu of the pages that a right click opens, and starts the watch of it
/// and of its field.
pub(crate) fn populate_page_menu(
    menu: PopupMenu,
    view: WeakEntity<EditorView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let opened = cx.entity();
    let (field, content) = entity.update(cx, |view, cx| {
        view.watch_page_menu(&opened, cx);
        let (field, changes) = view.page_menu_field(window, cx);
        view.page_menu_search = Some(PageMenuSearch {
            field: field.clone(),
            menu: opened.downgrade(),
            _changes: changes,
        });
        (field, PageMenuContent::Groups(view.page_menu_rows()))
    });
    fill_page_menu(menu, &view, &field, content, window, cx)
}

/// Fills a page menu with its field `field` and, under it, `content`.
fn fill_page_menu(
    menu: PopupMenu,
    view: &WeakEntity<EditorView>,
    field: &Entity<InputState>,
    content: PageMenuContent,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let host = KeyHost::current(cx);
    let focus = menu.focus_handle(cx);
    let mut menu = menu.item(search_row(field, &focus, cx)).separator();
    match content {
        PageMenuContent::Groups(groups) => {
            menu = fill_groups(menu, view, groups, &focus, host, window, cx);
        }
        PageMenuContent::Found(rows) if rows.is_empty() => {
            menu = menu.label(t(cx, MessageKey::EditorDialogMenuSearchNoMatch));
        }
        PageMenuContent::Found(rows) => {
            for FoundRow { item, label } in rows {
                menu = menu.item(run_entry(view, item, label, true, host));
            }
        }
    }
    // Word shows the whole menu of a selected row or table, which is longer than the menu
    // library's height for a long menu: a long page menu may take the window's height, and its
    // place moves up until it fits.
    menu.max_h(window.viewport_size().height - px(2.0 * PAGE_MENU_MARGIN))
}

/// The row of the field Search the menus of the menu whose focus is `menu`: it passes Up, Down,
/// Enter and Escape, and Left and Right while it is empty, to the menu.
fn search_row(field: &Entity<InputState>, menu: &FocusHandle, cx: &App) -> PopupMenuItem {
    let (field, menu) = (field.clone(), menu.clone());
    PopupMenuItem::element(move |_, _| {
        let (left, right) = (field.clone(), field.clone());
        let [up, down, to_left, to_right, enter, escape] = [(); 6].map(|()| menu.clone());
        div()
            .id("page-menu-search")
            .debug_selector(|| "page-menu-search".to_owned())
            .w_full()
            .capture_action(move |_: &MoveUp, window, cx| {
                stop_and_pass(&up, Box::new(SelectUp), window, cx);
            })
            .capture_action(move |_: &MoveDown, window, cx| {
                stop_and_pass(&down, Box::new(SelectDown), window, cx);
            })
            .capture_action(move |_: &MoveLeft, window, cx| {
                if left.read(cx).value().is_empty() {
                    stop_and_pass(&to_left, Box::new(SelectLeft), window, cx);
                }
            })
            .capture_action(move |_: &MoveRight, window, cx| {
                if right.read(cx).value().is_empty() {
                    stop_and_pass(&to_right, Box::new(SelectRight), window, cx);
                }
            })
            .capture_action(move |_: &Enter, window, cx| {
                stop_and_pass(&enter, Box::new(Confirm { secondary: false }), window, cx);
            })
            .capture_action(move |_: &Escape, window, cx| {
                stop_and_pass(&escape, Box::new(Cancel), window, cx);
            })
            .child(Input::new(&field).small())
    })
    .accessibility_label(t(cx, MessageKey::EditorCmdSearchMenus))
    // The field is no item to choose: Up and Down pass over it.
    .disabled(true)
}

/// Ends the field's own key and gives `action` to the menu whose focus is `menu`.
fn stop_and_pass(menu: &FocusHandle, action: Box<dyn Action>, window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
    pass_to_menu(menu, action, window, cx);
}

/// Gives `action` to the menu whose focus is `menu`, past the field, whose own text selection
/// takes the same actions, once the key or the change at hand has ended.
fn pass_to_menu(menu: &FocusHandle, action: Box<dyn Action>, window: &mut Window, cx: &mut App) {
    let menu = menu.clone();
    window.defer(cx, move |window, cx| {
        menu.dispatch_action(action.as_ref(), window, cx);
    });
}

/// Adds the groups `groups` of the editor page menu whose focus is `focus` to `menu`, with
/// separators between them; the items that paste show as the icons of one row.
fn fill_groups(
    mut menu: PopupMenu,
    view: &WeakEntity<EditorView>,
    groups: Vec<Vec<PageMenuRow>>,
    focus: &FocusHandle,
    host: KeyHost,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for (group, rows) in groups.into_iter().enumerate() {
        if group > 0 {
            menu = menu.separator();
        }
        let mut pastes: Vec<PageMenuRow> = rows
            .iter()
            .filter(|row| row.item.paste_kind().is_some())
            .cloned()
            .collect();
        for PageMenuRow {
            item,
            enabled,
            submenu,
        } in rows
        {
            if item.paste_kind().is_some() {
                if !pastes.is_empty() {
                    menu = menu
                        .label(t(cx, MessageKey::EditorPasteOptions))
                        .item(paste_row(view, &pastes, focus, cx));
                    pastes.clear();
                }
                continue;
            }
            let label = item.localized_label(cx);
            let Some(rows) = submenu else {
                menu = menu.item(run_entry(view, item, label, enabled, host));
                continue;
            };
            menu = if enabled {
                let view = view.clone();
                menu.submenu(label, window, cx, move |menu, _, cx| {
                    fill_submenu(menu, &view, &rows, cx)
                })
            } else {
                menu.item(PopupMenuItem::new(label).disabled(true))
            };
        }
    }
    menu
}

/// The icon, the name and the test name of the icon of the row Paste options that pastes
/// `kind`: the names of the Paste Options button's list.
const fn paste_face(kind: PasteKind) -> (Icon, MessageKey, &'static str) {
    match kind {
        PasteKind::Formatted => (
            Icon::PasteSource,
            MessageKey::EditorPasteKeepSource,
            "page-menu-paste-source",
        ),
        PasteKind::Merged => (
            Icon::PasteMerge,
            MessageKey::EditorPasteMerge,
            "page-menu-paste-merge",
        ),
        PasteKind::TextOnly => (
            Icon::PasteText,
            MessageKey::EditorPasteTextOnly,
            "page-menu-paste-text",
        ),
    }
}

/// The row Paste options of the page menu whose focus is `menu`, as Word's menu shows it: an
/// icon for each of the items `pastes`, which pastes the clipboard that way and closes the menu.
/// Enter on the row pastes with the source formatting, as Paste does.
fn paste_row(
    view: &WeakEntity<EditorView>,
    pastes: &[PageMenuRow],
    menu: &FocusHandle,
    cx: &App,
) -> PopupMenuItem {
    let icons: Vec<(PageMenuItem, Icon, SharedString, &'static str, bool)> = pastes
        .iter()
        .filter_map(|row| {
            let (icon, name, id) = paste_face(row.item.paste_kind()?);
            Some((row.item.clone(), icon, t(cx, name), id, row.enabled))
        })
        .collect();
    let enabled = pastes.iter().any(|row| row.enabled);
    let (icon_view, icon_menu) = (view.clone(), menu.clone());
    let row = PopupMenuItem::element(move |_, cx| {
        let palette = ChromeTheme::palette(cx);
        let mut row = div().flex().flex_row().items_center().gap_1();
        for (item, icon, name, id, enabled) in icons.iter().cloned() {
            let (view, menu, tip) = (icon_view.clone(), icon_menu.clone(), name.clone());
            let ink = if enabled {
                palette.ink.hsla()
            } else {
                palette.muted.hsla()
            };
            let button = div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .p_1()
                .rounded(px(size::RADIUS_CONTROL))
                .child(icon.element(size::ICON, ink))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                });
            row = row.child(if enabled {
                button
                    .cursor_pointer()
                    .hover(|button| button.bg(palette.hover.hsla()))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        view.update(cx, |view, cx| {
                            view.run_page_menu_item(item.clone(), window, cx);
                        })
                        .ok();
                        pass_to_menu(&menu, Box::new(Cancel), window, cx);
                    })
            } else {
                button
            });
        }
        row
    })
    .accessibility_label(t(cx, MessageKey::EditorPasteOptions))
    .disabled(!enabled);
    let view = view.clone();
    row.on_click(move |_, window, cx| {
        view.update(cx, |view, cx| {
            view.run_page_menu_item(PageMenuItem::Paste, window, cx);
        })
        .ok();
    })
}

/// The entry named `label` that runs `item`, with the item's key beside it.
fn run_entry(
    view: &WeakEntity<EditorView>,
    item: PageMenuItem,
    label: SharedString,
    enabled: bool,
    host: KeyHost,
) -> PopupMenuItem {
    let key = item
        .shortcut()
        .and_then(|key| host.keystrokes(key))
        .and_then(|strokes| strokes.into_iter().next());
    let entry = match key {
        Some(stroke) => {
            let shown = label.clone();
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_6()
                    .w_full()
                    .child(shown.clone())
                    .child(Kbd::new(stroke.clone()))
            })
            .accessibility_label(label)
        }
        None => PopupMenuItem::new(label),
    };
    let view = view.clone();
    entry.disabled(!enabled).on_click(move |_, window, cx| {
        view.update(cx, |view, cx| {
            view.run_page_menu_item(item.clone(), window, cx);
        })
        .ok();
    })
}

/// Fills a menu of the editor page menu with the rows `groups`, each with its check mark.
fn fill_submenu(
    mut menu: PopupMenu,
    view: &WeakEntity<EditorView>,
    groups: &[Vec<SubmenuRow>],
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for (group, rows) in groups.iter().enumerate() {
        if group > 0 {
            menu = menu.separator();
        }
        for row in rows {
            let (view, chosen) = (view.clone(), row.item.clone());
            let entry = PopupMenuItem::new(row.item.localized_label(cx))
                .checked(row.checked)
                .disabled(!row.enabled);
            menu = menu.item(entry.on_click(move |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.run_page_menu_item(chosen.clone(), window, cx);
                })
                .ok();
            }));
        }
    }
    menu
}
