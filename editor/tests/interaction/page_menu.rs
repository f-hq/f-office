//! The editor page menu: a right click inside the selection keeps it and elsewhere places the
//! caret, and the menu that opens at the pointer runs its items at the selection, chosen here
//! with the menu's own keys.

use std::cell::RefCell;
use std::rc::Rc;

use f_office_editor::contract::{
    CellDeletion, EditingMode, EditorCommand, HostAction, TableEdit, TablePart, UiDialog,
};
use f_office_editor::view::{EditorView, PageMenuItem};
use gpui::{Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

use crate::support::{
    bold_runs, caret_point, character_point, dispatch, linked, open, page_menu_downs,
    page_menu_reached, place_caret, plain, select, selection, text,
};

/// A right click at `at`, a press and a release of the secondary button, which opens the menu.
fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// Chooses the item named `label` of the open menu with its keys: Down to each enabled item up
/// to it, which skips the disabled ones, and Enter.
fn choose(view: &Entity<EditorView>, cx: &mut VisualTestContext, label: &str) {
    let downs = page_menu_downs(view, cx, label);
    cx.simulate_keystrokes(&vec!["down"; downs].join(" "));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// Chooses the item named `label` of the menu named `menu` of the open menu with its keys: Down
/// to the menu as [`choose`] does, Right into it, which takes its first item, Down to the item
/// and Enter.
fn choose_in(view: &Entity<EditorView>, cx: &mut VisualTestContext, menu: &str, label: &str) {
    let downs = page_menu_downs(view, cx, menu);
    let items: Vec<&'static str> = page_menu_reached(view, cx)[downs - 1]
        .submenu()
        .expect("the item opens a menu")
        .into_iter()
        .flatten()
        .map(|item| item.label())
        .collect();
    let within = items
        .iter()
        .position(|&item| item == label)
        .unwrap_or_else(|| panic!("{label} is in {items:?}"));
    cx.simulate_keystrokes(&vec!["down"; downs].join(" "));
    cx.simulate_keystrokes("right");
    if within > 0 {
        cx.simulate_keystrokes(&vec!["down"; within].join(" "));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// The labels of the menu's items, a group to a line, with the disabled ones in brackets.
fn labels(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        view.page_menu()
            .into_iter()
            .map(|group| {
                group
                    .iter()
                    .map(|(item, enabled)| {
                        if *enabled {
                            item.label().to_owned()
                        } else {
                            format!("[{}]", item.label())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect()
    })
}

/// The clipboard's plain text.
fn clipboard_text(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// A click on the element that the test name `selector` marks, such as an icon of the menu's
/// row Paste options.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} shows"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// The menu's row Paste options shows Word's three icons: each pastes the clipboard its way,
/// closes the menu and gives the page the keys again, and Enter on the row pastes with the
/// source formatting.
#[gpui::test]
fn the_icons_of_the_page_menu_s_paste_options_paste_each_their_way(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two", "end"]));
    select(&view, cx, 4, 7);
    dispatch(&view, cx, EditorCommand::ToggleBold);
    dispatch(&view, cx, EditorCommand::Copy);
    let after_end = caret_point(&view, cx, 11);
    right_click(cx, after_end);
    for icon in [
        "page-menu-paste-source",
        "page-menu-paste-merge",
        "page-menu-paste-text",
    ] {
        assert!(cx.debug_bounds(icon).is_some(), "{icon} shows");
    }
    click(cx, "page-menu-paste-source");
    assert_eq!(text(&view, cx), "one two\nend two");
    assert_eq!(bold_runs(&view, cx), ["two", "two"], "with its bold");
    assert!(!view.read_with(cx, |view, _| view.page_menu_open()));
    cx.simulate_input("!");
    assert_eq!(
        text(&view, cx),
        "one two\nend two!",
        "the caret has the keys"
    );

    let after_all = caret_point(&view, cx, 16);
    right_click(cx, after_all);
    choose(&view, cx, "Paste");
    assert_eq!(
        text(&view, cx).matches("two").count(),
        3,
        "Enter on the row pastes as Paste does"
    );
    // The "!" typed after the second copy takes its bold, so the last two copies are one run.
    let bold = bold_runs(&view, cx).concat();
    assert_eq!(bold.matches("two").count(), 3, "with its bold: {bold:?}");
}

/// While the document is only shown, the items that change it are disabled: the icons of the
/// row Paste options paste nothing, and the menu keeps Copy.
#[gpui::test]
fn the_page_menu_of_a_shown_document_disables_the_items_that_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    dispatch(&view, cx, EditorCommand::Copy);
    dispatch(
        &view,
        cx,
        EditorCommand::SetEditingMode(EditingMode::Viewing),
    );
    let on_two = character_point(&view, cx, 5);
    select(&view, cx, 4, 7);
    right_click(cx, on_two);
    assert_eq!(
        labels(&view, cx),
        [
            "[Cut], Copy, [Paste], [Merge formatting], [Paste without formatting], [Delete]",
            "[Font…], [Paragraph…]",
            "[Insert link], [New comment]",
            "[Clear formatting]"
        ]
    );
    click(cx, "page-menu-paste-text");
    assert_eq!(text(&view, cx), "one two three", "nothing pasted");
    choose(&view, cx, "Copy");
    assert_eq!(clipboard_text(cx).as_deref(), Some("two"));
}

#[gpui::test]
fn a_right_click_inside_the_selection_keeps_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    let on_two = character_point(&view, cx, 5);
    select(&view, cx, 4, 7);
    right_click(cx, on_two);
    assert_eq!(selection(&view, cx), 4..7, "the selection stays");
    assert_eq!(
        labels(&view, cx),
        [
            "Cut, Copy, Paste, Merge formatting, Paste without formatting, Delete",
            "Font…, Paragraph…",
            "Insert link, New comment",
            "Clear formatting"
        ]
    );
    cx.simulate_keystrokes("escape");
    cx.simulate_input("x");
    assert_eq!(
        text(&view, cx),
        "one x three",
        "Escape closes the menu and gives the page the keys again"
    );
}

#[gpui::test]
fn a_right_click_outside_the_selection_places_the_caret(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    let before_three = caret_point(&view, cx, 8);
    select(&view, cx, 0, 3);
    right_click(cx, before_three);
    assert_eq!(selection(&view, cx), 8..8, "the caret at the click");
    assert_eq!(
        labels(&view, cx),
        [
            "[Cut], [Copy], Paste, Merge formatting, Paste without formatting",
            "Font…, Paragraph…",
            "Insert link, New comment",
            "Clear formatting"
        ],
        "no selection to cut or copy"
    );
}

#[gpui::test]
fn cut_copy_and_paste_from_the_page_menu(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two", "end"]));
    let on_two = character_point(&view, cx, 5);
    let after_end = caret_point(&view, cx, 11);
    let on_one = character_point(&view, cx, 1);

    select(&view, cx, 4, 7);
    right_click(cx, on_two);
    choose(&view, cx, "Cut");
    assert_eq!(text(&view, cx), "one \nend");
    assert_eq!(clipboard_text(cx).as_deref(), Some("two"));

    right_click(cx, after_end);
    choose(&view, cx, "Paste");
    assert_eq!(text(&view, cx), "one \nend two");

    select(&view, cx, 0, 3);
    right_click(cx, on_one);
    choose(&view, cx, "Copy");
    assert_eq!(clipboard_text(cx).as_deref(), Some("one"));
    assert_eq!(text(&view, cx), "one \nend two", "a copy changes nothing");
}

#[gpui::test]
fn paste_without_formatting_and_clear_formatting_from_the_page_menu(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two", "end"]));
    let on_two = character_point(&view, cx, 5);
    let after_end = caret_point(&view, cx, 11);
    select(&view, cx, 4, 7);
    dispatch(&view, cx, EditorCommand::ToggleBold);
    dispatch(&view, cx, EditorCommand::Copy);
    assert_eq!(bold_runs(&view, cx), ["two"]);

    right_click(cx, after_end);
    click(cx, "page-menu-paste-text");
    assert_eq!(text(&view, cx), "one two\nend two");
    assert_eq!(bold_runs(&view, cx), ["two"], "the pasted text is plain");

    select(&view, cx, 4, 7);
    right_click(cx, on_two);
    choose(&view, cx, "Clear formatting");
    assert!(bold_runs(&view, cx).is_empty(), "the bold went");
    assert_eq!(selection(&view, cx), 4..7);
}

#[gpui::test]
fn the_page_menu_over_a_link_opens_copies_and_removes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(
        cx,
        &linked("see example here", 4..11, "https://example.com/"),
    );
    let opened = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&opened);
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, action: &HostAction, _| {
            sink.borrow_mut().push(action.clone());
        })
        .detach();
    });
    let on_link = caret_point(&view, cx, 6);

    right_click(cx, on_link);
    assert_eq!(selection(&view, cx), 6..6, "the caret in the link");
    assert_eq!(
        labels(&view, cx),
        [
            "[Cut], [Copy], Paste, Merge formatting, Paste without formatting",
            "Font…, Paragraph…",
            "Open link, Copy link, Edit link, Remove link, New comment",
            "Clear formatting"
        ]
    );
    choose(&view, cx, "Open link");
    assert_eq!(
        *opened.borrow(),
        [HostAction::OpenUrl {
            url: "https://example.com/".to_owned()
        }]
    );

    right_click(cx, on_link);
    choose(&view, cx, "Copy link");
    assert_eq!(clipboard_text(cx).as_deref(), Some("https://example.com/"));

    right_click(cx, on_link);
    choose(&view, cx, "Remove link");
    let items = view.read_with(cx, |view, _| view.page_menu());
    assert!(
        items
            .iter()
            .flatten()
            .any(|(item, _)| *item == PageMenuItem::InsertLink),
        "the caret is in no link now"
    );
    assert_eq!(text(&view, cx), "see example here", "the text stays");
}

/// In a table cell the menu adds the table's items of Word's menu of a cell: the inserts, which
/// change the rows and the columns at the caret's cell, each in one undo step, Delete cells and
/// Split cells, which open their dialogs, the borders, Text direction and Table properties. The
/// menu of the selected table deletes the table.
#[gpui::test]
fn the_page_menu_in_a_table_cell_inserts_and_deletes_rows_columns_and_the_table(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, &plain(&["After"]));
    place_caret(&view, cx, 0);
    dispatch(&view, cx, EditorCommand::InsertTable { rows: 2, cols: 2 });
    cx.simulate_input("A1");
    let on_a1 = character_point(&view, cx, 0);
    right_click(cx, on_a1);
    assert_eq!(
        labels(&view, cx),
        [
            "[Cut], [Copy], Paste, Merge formatting, Paste without formatting",
            "Font…, Paragraph…",
            "Insert link, New comment",
            "Insert",
            "Delete cells…, Split cells…",
            "Borders",
            "Text direction…, Table properties…",
            "Clear formatting"
        ]
    );
    choose_in(&view, cx, "Insert", "Insert row below");
    assert_eq!(
        (text(&view, cx), selection(&view, cx)),
        ("A1\n\n\n\n\n\nAfter".to_owned(), 4..4),
        "a row below, with the caret in its cell below A1"
    );
    let on_a1 = character_point(&view, cx, 0);
    right_click(cx, on_a1);
    choose_in(&view, cx, "Insert", "Insert column right");
    assert_eq!(
        (text(&view, cx), selection(&view, cx)),
        ("A1\n\n\n\n\n\n\n\n\nAfter".to_owned(), 3..3),
        "a column right of A1, with the caret in its first cell"
    );
    let on_a1 = character_point(&view, cx, 0);
    right_click(cx, on_a1);
    choose(&view, cx, "Delete cells…");
    assert_eq!(
        view.read_with(cx, |view, _| view.session().view_state().active_dialog),
        Some(UiDialog::DeleteCells),
        "Delete cells opens its dialog, as in Word"
    );
    // The dialog's Delete entire column, which the shell's dialog sends on OK.
    let column = CellDeletion::EntireColumns;
    dispatch(
        &view,
        cx,
        EditorCommand::EditTable(TableEdit::DeleteCells { deletion: column }),
    );
    assert_eq!(
        (text(&view, cx), selection(&view, cx)),
        ("\n\n\n\n\n\nAfter".to_owned(), 0..0),
        "A1's column goes"
    );
    let whole = view.read_with(cx, |view, _| {
        view.session().table_part_selection(TablePart::Table)
    });
    dispatch(
        &view,
        cx,
        EditorCommand::SetSelection(whole.expect("the caret is in the table")),
    );
    // Shift+F10 opens the menu of the selected table and keeps the selection.
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    choose(&view, cx, "Delete table");
    assert_eq!(
        (text(&view, cx), selection(&view, cx)),
        ("After".to_owned(), 0..0)
    );

    let on_after = character_point(&view, cx, 0);
    right_click(cx, on_after);
    assert_eq!(
        labels(&view, cx),
        [
            "[Cut], [Copy], Paste, Merge formatting, Paste without formatting",
            "Font…, Paragraph…",
            "Insert link, New comment",
            "Clear formatting"
        ],
        "no table items outside a table"
    );
    cx.simulate_keystrokes("escape");
    let mut undone = Vec::new();
    for _ in 0..4 {
        dispatch(&view, cx, EditorCommand::Undo);
        undone.push(text(&view, cx));
    }
    assert_eq!(
        undone,
        [
            "\n\n\n\n\n\nAfter",
            "A1\n\n\n\n\n\n\n\n\nAfter",
            "A1\n\n\n\n\n\nAfter",
            "A1\n\n\n\nAfter"
        ]
    );
}

/// Shift+F10, Word's key of the menu on Windows, opens the same menu at the caret in a table
/// cell, whose menus of their own, such as Insert, open with their items.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_keyboards_page_menu_in_a_table_cell_opens_its_insert_menu(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["After"]));
    place_caret(&view, cx, 0);
    dispatch(&view, cx, EditorCommand::InsertTable { rows: 2, cols: 2 });
    cx.simulate_input("A1");
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.page_menu_open()));
    choose_in(&view, cx, "Insert", "Insert row below");
    assert_eq!(
        text(&view, cx),
        "A1\n\n\n\n\n\nAfter",
        "a row below A1's row"
    );
}

/// In a table cell the menu's Table properties opens the dialog of the cell size.
#[gpui::test]
fn the_page_menu_in_a_table_cell_opens_table_properties(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["After"]));
    place_caret(&view, cx, 0);
    dispatch(&view, cx, EditorCommand::InsertTable { rows: 2, cols: 2 });
    let in_first_cell = caret_point(&view, cx, 0);
    right_click(cx, in_first_cell);
    choose(&view, cx, "Table properties…");
    let dialog = view.read_with(cx, |view, _| view.session().view_state().active_dialog);
    assert_eq!(dialog, Some(UiDialog::TableProperties));
}

/// The names of the items that the words of the open menu's field Search the menus find.
fn found(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let view = view.read(cx);
        let words = view.page_menu_search_words(cx).expect("the menu is open");
        view.page_menu_found(&words, cx)
            .into_iter()
            .map(|row| row.label.to_string())
            .collect()
    })
}

/// Typed words go into the field Search the menus at the top of the menu, which shows the
/// items that have every word, the items of the menus of their own under those menus' names,
/// with the first one chosen: Down chooses the next one, and Enter runs it, closes the menu and
/// gives the page the keys again.
#[gpui::test]
fn the_page_menu_s_search_finds_items_and_enter_runs_the_chosen_one(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["After"]));
    place_caret(&view, cx, 0);
    dispatch(&view, cx, EditorCommand::InsertTable { rows: 2, cols: 2 });
    cx.simulate_input("A1");
    let on_a1 = character_point(&view, cx, 0);
    right_click(cx, on_a1);
    cx.simulate_input("insert row");
    cx.run_until_parked();
    assert_eq!(
        found(&view, cx),
        ["Insert > Insert row above", "Insert > Insert row below"]
    );
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(
        text(&view, cx),
        "A1\n\n\n\n\n\nAfter",
        "Down chose the second item found, a row below A1's row"
    );
    assert!(!view.read_with(cx, |view, _| view.page_menu_open()));
    cx.simulate_input("x");
    assert_eq!(
        text(&view, cx),
        "A1\n\nx\n\n\n\nAfter",
        "the caret has the keys"
    );

    let on_a1 = character_point(&view, cx, 0);
    right_click(cx, on_a1);
    cx.simulate_input("column left");
    cx.run_until_parked();
    assert_eq!(found(&view, cx), ["Insert > Insert column left"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        text(&view, cx),
        "\nA1\n\n\nx\n\n\n\n\nAfter",
        "Enter ran the first item found"
    );
}

/// Escape closes the menu also while its field holds words, which run nothing, and gives the
/// page the keys again; words that no item has leave the menu open with nothing to run.
#[gpui::test]
fn escape_closes_the_page_menu_s_search_and_words_without_items_run_nothing(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    let on_two = character_point(&view, cx, 5);
    select(&view, cx, 4, 7);
    right_click(cx, on_two);
    cx.simulate_input("no such item");
    cx.run_until_parked();
    assert!(found(&view, cx).is_empty());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |view, _| view.page_menu_open()),
        "it stays"
    );
    assert_eq!(text(&view, cx), "one two three");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.page_menu_open()));
    assert!(
        cx.update(|_, cx| view.read(cx).page_menu_search_words(cx))
            .is_none()
    );
    cx.simulate_input("x");
    assert_eq!(
        text(&view, cx),
        "one x three",
        "the selection took the keys"
    );
}

/// Shift+F10's menu has the same field: its words find the items, in English also when the
/// window shows another language.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_keyboards_page_menu_searches_its_items(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &plain(&["one two three"]));
    select(&view, cx, 4, 7);
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    cx.simulate_input("cut");
    cx.run_until_parked();
    assert_eq!(found(&view, cx), ["Cut"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one  three");
    assert_eq!(clipboard_text(cx).as_deref(), Some("two"));
}
