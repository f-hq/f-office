//! What the view shows over and between the pages: the formatting marks, and the pages without
//! the white space between them. Each leaves the document as it is, reads a page only once for
//! a layout, and keeps the keyboard in the document. The matrix of the modes and the roles checks
//! the style box, the commands that edit, and the page menu with the dialogs that it opens.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use f_office_docs::{FormattingMark, FormattingMarkKind};
use f_office_editor::contract::{
    DocHost, EditingAccess, EditingMode, EditorCommand, EditorViewState, HeaderPages, HostAction,
    HostCapabilities, NullHost, Rect, StoryKey, SyncStatus, UiDialog, ZoomLevel,
};
use f_office_editor::host::AppHost;
use f_office_editor::view::{EditorView, PageMenuItem};
use f_office_editor::work::view_work;
use gpui::{
    App, Entity, Focusable as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    Point, TestAppContext, VisualTestContext, point, px, size,
};

use crate::support::{
    ShellRig, built, can_undo, dispatch, open_shell, open_shell_of, place_caret, plain,
    secondary_key, select, text, typed,
};

/// A host whose room gives the person the role that the test sets.
#[derive(Default)]
struct RoleHost {
    host: NullHost,
    access: Rc<Cell<EditingAccess>>,
}

impl DocHost for RoleHost {
    fn capabilities(&self) -> HostCapabilities {
        self.host.capabilities()
    }

    fn document_title(&self) -> &str {
        self.host.document_title()
    }

    fn sync_status(&self) -> SyncStatus {
        self.host.sync_status()
    }

    fn connected_agent_count(&self) -> usize {
        self.host.connected_agent_count()
    }

    fn send_action(&mut self, action: HostAction) {
        self.host.send_action(action);
    }

    fn save_docx(&mut self, docx: &[u8]) -> Result<(), String> {
        self.host.save_docx(docx)
    }
}

impl AppHost for RoleHost {
    fn editing_access(&self) -> EditingAccess {
        self.access.get()
    }

    fn revision_author(&self, _: &App) -> Option<String> {
        Some("Ada".to_owned())
    }
}

/// A double click at `at`, a moment after the last press.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.executor().advance_clock(Duration::from_secs(1));
    for click_count in 1..=2 {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
        });
    }
    cx.run_until_parked();
}

/// Two pages of a few words each, with a header.
fn two_pages() -> Vec<u8> {
    built(&[
        typed("First page"),
        EditorCommand::InsertPageBreak,
        typed("Second page"),
        EditorCommand::SplitParagraph,
        typed("The end"),
        EditorCommand::InsertHeader(HeaderPages::Default),
        typed("The header"),
        EditorCommand::LeaveStory,
    ])
}

fn view_state(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> EditorViewState {
    view.read_with(cx, |view, _| view.session().view_state().clone())
}

/// The part of page `page` that shows, in the viewport.
fn part(view: &Entity<EditorView>, cx: &mut VisualTestContext, page: usize) -> Rect {
    view.read_with(cx, |view, _| view.viewport().page_part_box(page))
        .expect("the page shows")
}

/// The point of the window in the middle of the gap between the first two pages.
fn gap(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    let (above, below) = (part(view, cx, 0), part(view, cx, 1));
    let origin = view.read_with(cx, |view, _| view.canvas_bounds().origin);
    point(
        origin.x + px((above.left + above.width / 2.0) as f32),
        origin.y + px(((above.bottom() + below.top) / 2.0) as f32),
    )
}

/// Puts the caret at the end of the text and makes both pages small enough for the window.
fn show_both_pages(view: &Entity<EditorView>, cx: &mut VisualTestContext) {
    let end = text(view, cx).len();
    place_caret(view, cx, end);
    dispatch(view, cx, EditorCommand::SetZoom(ZoomLevel::Percent(50)));
}

fn writes_in_document(rig: &ShellRig<impl AppHost>, cx: &mut VisualTestContext) -> bool {
    let focus = cx.update(|_, cx| gpui::Focusable::focus_handle(rig.view.read(cx), cx));
    cx.update(|window, _| focus.is_focused(window))
}

fn marks(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<FormattingMark> {
    view.read_with(cx, |view, _| view.shown_formatting_marks())
}

#[gpui::test]
fn the_keys_show_a_mark_for_each_character_that_prints_nothing(cx: &mut TestAppContext) {
    use FormattingMarkKind::{Cell, LineBreak, Paragraph, Space, Tab};
    let docx = built(&[
        typed("One two\tthree"),
        EditorCommand::InsertLineBreak,
        typed("four"),
        EditorCommand::SplitParagraph,
        EditorCommand::InsertTable { rows: 1, cols: 2 },
    ]);
    let (rig, cx) = open_shell(cx, &docx);
    let view = &rig.view;
    let before = text(view, cx);
    assert!(marks(view, cx).is_empty());
    let keys = secondary_key("secondary-shift-p");
    cx.simulate_keystrokes(&keys);
    cx.run_until_parked();
    assert!(view_state(view, cx).show_formatting_marks);
    let shown = marks(view, cx);
    let kinds: Vec<FormattingMarkKind> = shown.iter().map(|mark| mark.kind).collect();
    assert!(
        kinds.starts_with(&[Space, Tab, LineBreak, Paragraph]),
        "{kinds:?}"
    );
    assert_eq!(kinds.iter().filter(|kind| **kind == Cell).count(), 2);
    assert!(shown.iter().all(|mark| mark.size > 4.0 && mark.size < 24.0));
    assert!(shown[0].right > shown[0].left && shown[1].left > shown[0].right);
    // The marks are the view's alone: no edit, no lost keyboard.
    assert_eq!(text(view, cx), before);
    assert!(!can_undo(view, cx));
    assert!(writes_in_document(&rig, cx));
    cx.simulate_keystrokes(&keys);
    cx.run_until_parked();
    assert!(marks(view, cx).is_empty());
}

#[gpui::test]
fn a_frame_without_a_new_layout_reads_no_marks_again(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &built(&[typed("One two three")]));
    let view = &rig.view;
    let before = view_work().formatting_mark_pages;
    place_caret(view, cx, 0);
    assert_eq!(view_work().formatting_mark_pages, before, "none while off");
    dispatch(view, cx, EditorCommand::ToggleFormattingMarks);
    assert_eq!(view_work().formatting_mark_pages, before + 1);
    for at in [1, 4, 8] {
        place_caret(view, cx, at);
    }
    assert_eq!(view_work().formatting_mark_pages, before + 1);
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(view_work().formatting_mark_pages, before + 2);
}

#[gpui::test]
fn a_double_click_on_the_gap_hides_the_white_space_and_one_on_the_line_shows_it(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = open_shell(cx, &two_pages());
    let view = &rig.view;
    let before = text(view, cx);
    show_both_pages(view, cx);
    let whole = part(view, cx, 0);
    let read = view_work().page_parts_read;
    let at = gap(view, cx);
    double_click(cx, at);
    assert!(view_state(view, cx).hide_white_space);
    assert_eq!(view_work().page_parts_read, read + 2, "each page once");
    let (above, below) = (part(view, cx, 0), part(view, cx, 1));
    assert!(above.height < whole.height / 4.0, "{above:?} of {whole:?}");
    assert!((below.top - above.bottom() - 1.0).abs() < 0.01, "a line");
    assert_eq!(text(view, cx), before);
    assert!(writes_in_document(&rig, cx));

    // Typing on the second page measures that page alone.
    let read = view_work().page_parts_read;
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(view_work().page_parts_read, read + 1);

    let at = gap(view, cx);
    double_click(cx, at);
    assert!(!view_state(view, cx).hide_white_space);
    assert!((part(view, cx, 0).height - whole.height).abs() < 0.01);
}

#[gpui::test]
fn hiding_the_white_space_closes_an_open_header(cx: &mut TestAppContext) {
    let (rig, cx) = open_shell(cx, &two_pages());
    let view = &rig.view;
    let header = EditorCommand::InsertHeader(HeaderPages::Default);
    dispatch(view, cx, header);
    let story =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.session().active_story());
    assert!(matches!(story(cx), StoryKey::Header(_)));
    dispatch(view, cx, EditorCommand::ToggleWhiteSpace);
    assert_eq!(story(cx), StoryKey::Body);
    assert!(view_state(view, cx).hide_white_space);
    // A command that goes into the header shows it again.
    dispatch(view, cx, EditorCommand::InsertHeader(HeaderPages::Default));
    assert!(matches!(story(cx), StoryKey::Header(_)));
    assert!(!view_state(view, cx).hide_white_space);
}

/// AutoFormat As You Type at the keyboard: one Undo gives back the typed characters.
#[gpui::test]
fn one_undo_gives_back_what_autoformat_changed(cx: &mut TestAppContext) {
    for (typed_keys, shown) in [("one--two ", "one\u{2014}two "), ("say \"", "say \u{201C}")] {
        let (rig, cx) = open_shell(cx, &built(&[]));
        let view = &rig.view;
        cx.simulate_input(typed_keys);
        cx.run_until_parked();
        assert_eq!(text(view, cx), shown);
        cx.simulate_keystrokes(&secondary_key("secondary-z"));
        cx.run_until_parked();
        assert_eq!(text(view, cx), typed_keys);
        assert!(writes_in_document(&rig, cx));
    }
}

/// In each story, for a caret and for selected text, and in each mode, the style box names the
/// style, and the commands that edit are off exactly where the mode allows none.
#[gpui::test]
fn the_style_box_names_the_style_in_every_story_and_mode(cx: &mut TestAppContext) {
    use f_office_editor::chrome::command::Command;
    let docx = built(&[
        typed("The body."),
        EditorCommand::InsertFootnote,
        typed("The note."),
        EditorCommand::LeaveStory,
        EditorCommand::InsertHeader(HeaderPages::Default),
        typed("The header."),
        EditorCommand::LeaveStory,
        EditorCommand::InsertFooter(HeaderPages::Default),
        typed("The footer."),
        EditorCommand::LeaveStory,
    ]);
    let host = RoleHost::default();
    let role = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &docx, host);
    let view = &rig.view;
    let stories: Vec<StoryKey> = view.read_with(cx, |view, _| {
        let others = view.session().source().stories().into_iter();
        let others = others.filter(|story| *story != StoryKey::Body);
        std::iter::once(StoryKey::Body).chain(others).collect()
    });
    assert!(stories.len() >= 4, "{stories:?}");
    for story in stories {
        for select_all in [false, true] {
            for (access, mode) in [
                (EditingAccess::Edit, EditingMode::Editing),
                (EditingAccess::Edit, EditingMode::Suggesting),
                (EditingAccess::Edit, EditingMode::Viewing),
                (EditingAccess::Comment, EditingMode::Suggesting),
                (EditingAccess::View, EditingMode::Viewing),
            ] {
                let take_role = |access, cx: &mut VisualTestContext| {
                    role.set(access);
                    rig.hosted.update(cx, |_, cx| cx.notify());
                    cx.run_until_parked();
                    let taken = view.read_with(cx, |view, _| view.session().editing_access());
                    assert_eq!(taken, access);
                };
                take_role(EditingAccess::Edit, cx);
                dispatch(
                    view,
                    cx,
                    EditorCommand::SetEditingMode(EditingMode::Editing),
                );
                dispatch(view, cx, EditorCommand::EnterStory(story));
                if select_all {
                    dispatch(view, cx, EditorCommand::SelectAll);
                }
                take_role(access, cx);
                dispatch(view, cx, EditorCommand::SetEditingMode(mode));
                let cell = format!("{story:?}, {access:?}, {mode:?}, all selected: {select_all}");
                let state = rig.shell.read_with(cx, |shell, cx| shell.state(cx));
                let named = state.format.style.is_some() || state.format.style_name.is_some();
                assert!(named, "a blank style box: {cell}");
                assert!(
                    !state
                        .format
                        .font_family
                        .as_deref()
                        .unwrap_or_default()
                        .is_empty(),
                    "{cell}"
                );
                let on = |command: EditorCommand, cx: &mut VisualTestContext| {
                    rig.shell.read_with(cx, |shell, cx| {
                        shell.available(&Command::Editor(command), cx)
                    })
                };
                for view_command in [
                    EditorCommand::ToggleFormattingMarks,
                    EditorCommand::ToggleWhiteSpace,
                ] {
                    assert!(on(view_command, cx), "{cell}");
                }
                let bold = view.update(cx, |view, cx| {
                    view.dispatch(EditorCommand::ToggleBold, cx).is_ok()
                });
                assert_eq!(bold, mode != EditingMode::Viewing, "{cell}");
                if bold {
                    dispatch(view, cx, EditorCommand::ToggleBold);
                }
            }
        }
    }
}

/// Whether `bounds` lie whole inside a window of `width` by `height` pixels.
fn inside(bounds: gpui::Bounds<Pixels>, (width, height): (f32, f32)) -> bool {
    bounds.left() >= px(0.0)
        && bounds.top() >= px(0.0)
        && bounds.right() <= px(width)
        && bounds.bottom() <= px(height)
}

/// Whether the document has the keyboard.
fn in_document(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).focus_handle(cx).is_focused(window))
}

/// The state and role matrix of the page menu and of the dialogs that it opens: in each mode and
/// role, in a small window and a common one, Shift+F10's menu opens whole inside the window with
/// its search field at its top, its items that change the document are on exactly where the mode
/// allows edits while Copy stays on, the Font and Paragraph dialogs that its searched items open
/// fit the window, and Escape gives the document the keyboard after each of them.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_page_menu_and_its_dialogs_fit_in_every_mode_and_role(cx: &mut TestAppContext) {
    let host = RoleHost::default();
    let role = host.access.clone();
    let (rig, cx) = open_shell_of(cx, &plain(&["one two three"]), host);
    let view = &rig.view;
    for window in [(768.0, 600.0), (1280.0, 720.0)] {
        cx.simulate_resize(size(px(window.0), px(window.1)));
        cx.run_until_parked();
        for (access, mode) in [
            (EditingAccess::Edit, EditingMode::Editing),
            (EditingAccess::Edit, EditingMode::Suggesting),
            (EditingAccess::Edit, EditingMode::Viewing),
            (EditingAccess::Comment, EditingMode::Suggesting),
            (EditingAccess::View, EditingMode::Viewing),
        ] {
            let take_role = |access, cx: &mut VisualTestContext| {
                role.set(access);
                rig.hosted.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            };
            take_role(EditingAccess::Edit, cx);
            dispatch(
                view,
                cx,
                EditorCommand::SetEditingMode(EditingMode::Editing),
            );
            take_role(access, cx);
            dispatch(view, cx, EditorCommand::SetEditingMode(mode));
            let cell = format!("{access:?}, {mode:?}, {window:?}");
            select(view, cx, 4, 7);
            cx.simulate_keystrokes("shift-f10");
            cx.run_until_parked();
            let menu = cx.debug_bounds("keyboard-page-menu");
            let menu = menu.unwrap_or_else(|| panic!("{cell}: the menu opens"));
            assert!(inside(menu, window), "{cell}: the menu at {menu:?}");
            let field = cx.debug_bounds("page-menu-search");
            let field = field.unwrap_or_else(|| panic!("{cell}: the menu has its field"));
            assert!(
                field.top() >= menu.top() && field.bottom() <= menu.bottom(),
                "{cell}: the field at {field:?} in the menu at {menu:?}"
            );
            let edits = mode != EditingMode::Viewing;
            let items: Vec<(PageMenuItem, bool)> = view.read_with(cx, |view, _| {
                view.page_menu().into_iter().flatten().collect()
            });
            assert!(
                items.iter().any(|(item, _)| *item == PageMenuItem::Font),
                "{cell}: {items:?}"
            );
            for (item, on) in &items {
                let expected = *item == PageMenuItem::Copy || edits;
                assert_eq!(*on, expected, "{cell}: {item:?}");
            }
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(
                !view.read_with(cx, |view, _| view.page_menu_open()),
                "{cell}"
            );
            assert!(in_document(view, cx), "{cell}: Escape in the menu");
            if !edits {
                continue;
            }
            for (words, dialog) in [("font", UiDialog::Font), ("para", UiDialog::Paragraph)] {
                cx.simulate_keystrokes("shift-f10");
                cx.run_until_parked();
                cx.simulate_input(words);
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                let open = rig
                    .shell
                    .read_with(cx, |shell, cx| shell.state(cx).view.active_dialog);
                assert_eq!(open, Some(dialog), "{cell}: {words:?} and Enter");
                let surface = cx.debug_bounds("dialog");
                let surface = surface.unwrap_or_else(|| panic!("{cell}: {dialog:?} is drawn"));
                assert!(inside(surface, window), "{cell}: {dialog:?} at {surface:?}");
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                let open = rig
                    .shell
                    .read_with(cx, |shell, cx| shell.state(cx).view.active_dialog);
                assert_eq!(open, None, "{cell}: Escape in {dialog:?}");
                assert!(in_document(view, cx), "{cell}: Escape in {dialog:?}");
            }
        }
    }
}
