//! Deterministic, seed-reproducible randomized stateful click-and-key fuzzer on the real mounted
//! `EditorShell -> HostedView -> EditorView` stack.
//!
//! Drives realistic mixed user workflows (typing, editing/navigation keys, Shift-selections,
//! single/double/triple clicks and drag selections, moves of the pointer over text and tables,
//! clicks on pictures and their wrap, toolbar clicks, menu commands, right-click `PageMenuItem`
//! actions, the page menu's search, `Shift+F10`, dialogs/popovers + `Escape`, Word's Font and
//! Paragraph dialogs with OK or `Escape` and the keyboard's return to the document after them,
//! zoom, table-cell `Tab`, markup display, editing mode, Accept All and Reject All, comments with
//! the tabs of their panel, their emoji and the people whom they name, undo/redo, the lists of
//! Undo and Redo, typing in Overtype, copy/cut/paste, shapes and text boxes, several selected
//! objects and their groups, the outline of a wrap, the Layout and the caption dialog, picture
//! styles and borders) from 6 varied initial document archetypes.
//!
//! Asserts strict invariants on EVERY tick:
//! - zero panics or GPUI re-entrancy errors
//! - same-tick chrome sync (`EditorShell::state` agrees with `EditorView` & `EditorSession`)
//! - valid UTF-8 & paragraph-boundary caret/selection invariants
//! - the table handles that the view keeps for each shown page equal those built again from the
//!   page's lines, the tracked table rows that the pages mark equal those of the source, and a
//!   chosen picture lies on a page
//! - an emoji, a tab and a person taken from a list give the keyboard back to what had it, and
//!   the host hears of a mark only for a comment that the document holds
//! - `PackageCheck` (0 findings) + DOCX save -> reopen text parity at checkpoints and end
//! - full undo -> redo roundtrip stability
//!
//! Default test (`real_shell_stateful_fuzzer_default_sweep`) runs 12 deterministic seeds, 2 of
//! each archetype, x 50 steps. Deep sweep (`real_shell_stateful_fuzzer_deep_sweep`, `#[ignore]`)
//! is configurable via `SHELL_FUZZ_SEEDS` (default 100), `SHELL_FUZZ_STEPS` (default 150) and
//! `SHELL_FUZZ_FIRST`, its first seed (default 0).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use f_office_docs::{TableHandles, TextPlace};
use f_office_docx::Target;
use f_office_docx::TextStory;
use f_office_docx::package_check::PackageCheck;
use f_office_editor::chrome::command::{Command, SHAPES, picture_style_command};
use f_office_editor::chrome::command_table::{ClearRecentFiles, OpenRecentFile, TopMenu};
use f_office_editor::chrome::dialogs::{Effect, pagination_box_id};
use f_office_editor::chrome::review_panel::marks::ReviewFilter;
use f_office_editor::chrome::step_list::{STEPS_MOST, StepsOf};
use f_office_editor::chrome::toolbar::ToolbarGroup;
use f_office_editor::chrome::{
    ChromeTarget as _, EditorShell, TableCommands, bind_keys, command_enabled,
};
use f_office_editor::clipboard::PasteKind;
use f_office_editor::comment_marks::MarkAction;
use f_office_editor::contract::{
    Affinity, Alignment, BorderStyle, BuiltInStyle, CellBorderSides, CellDeletion,
    CellTextDirection, DashStyle, DocHost as _, EditPosition, EditStep, EditingMode, EditorCommand,
    EditorSession, FindQuery, FontChanges, HeaderPages, HighlightColor, HostAction, HostActionKind,
    LineSpacingPreset, LineStyle, MarkupDisplay, MeasurementUnit, NodeKey, ObjectAction,
    ObjectChange, ObjectWrap, PaginationFlag, ParagraphChanges, PictureBorder, PictureStyle, Rect,
    Selection, StoryKey, TableEdit, TablePart, ThemeMode, UiDialog, ZoomLevel,
};
use f_office_editor::doc::load_test_fonts;
use f_office_editor::host::desktop::redline::COMPARE_DOCUMENTS_ITEM_ID;
use f_office_editor::host::desktop::updater::CHECK_FOR_UPDATES_ITEM_ID;
use f_office_editor::host::{HostedView, font_families, hosted_view, open_document};
use f_office_editor::roster::Collaborator;
use f_office_editor::view::{EditorView, HANDLE_SIDE, PageMenuItem};
use f_office_fonts::FontDb;
use f_office_units::Length;
use gpui::{
    Bounds, ClipboardItem, Entity, Focusable as _, Modifiers, MouseButton, OperatingSystem, Pixels,
    Point, ScrollDelta, ScrollEvent, SharedString, TestAppContext, TouchPhase, VisualTestContext,
    point, px, size,
};

use crate::desktop_rig::{DesktopRig, open_desktop_rig};
use crate::gesture_container_matrix::{
    assert_contained_in_cell, assert_contained_in_story, click_n, dismiss_overlays, drag_points,
    settle,
};
use crate::support::{
    NamedHost, built, linked, plain, reset_hosted_document, secondary_key, secondary_modifiers,
    selection, text, typed, verify_docx_package, with_body, word_key,
};
use crate::table_controls::TRACKED_ROWS;

/// Tiny deterministic SplitMix64 PRNG (zero external dependencies, 100% reproducible by seed).
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.usize(items.len())]
    }
}

#[derive(Clone, Copy, Debug)]
enum InitialDoc {
    Empty,
    Prose,
    NestedLists,
    Table,
    MixedFormat,
    /// A picture in the text of the first page, and on the second page a table whose rows a
    /// tracked change inserted and deleted, with a picture after it.
    Review,
}

/// A paragraph and a page break, then on the second page the table of [`TRACKED_ROWS`]: three
/// rows of two cells, the first as written, the second inserted and the third deleted by a
/// tracked change of its row (`w:trPr`). An edit of the first page that adds or removes a
/// paragraph moves the paragraphs of the second page's cells, whose lines stay.
fn review_body() -> String {
    format!(
        "{}{}{TRACKED_ROWS}",
        "<w:p><w:r><w:t>Review alpha beta</w:t></w:r></w:p>",
        "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>"
    )
}

/// A picture of 64 by 48 pixels in one color, as a PNG file.
fn picture_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(64, 48, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("the test encodes its picture");
    bytes
}

impl InitialDoc {
    const ALL: [Self; 6] = [
        Self::Empty,
        Self::Prose,
        Self::NestedLists,
        Self::Table,
        Self::MixedFormat,
        Self::Review,
    ];

    fn build(self) -> Vec<u8> {
        match self {
            Self::Empty => plain(&[""]),
            Self::Prose => plain(&[
                "First alpha, beta gamma.",
                "Second delta epsilon.",
                "Third zeta eta theta.",
                "Fourth iota kappa.",
            ]),
            Self::NestedLists => built(&[
                typed("Item one"),
                EditorCommand::ToggleBulletedList,
                EditorCommand::SplitParagraph,
                EditorCommand::IncreaseIndent,
                typed("Nested child"),
                EditorCommand::SplitParagraph,
                EditorCommand::DecreaseIndent,
                typed("Item two"),
                EditorCommand::SplitParagraph,
                EditorCommand::ToggleNumberedList,
                typed("Numbered one"),
            ]),
            Self::Table => built(&[
                typed("Before table. Second sentence."),
                EditorCommand::InsertFootnote,
                typed("Note one. Note two."),
                EditorCommand::LeaveStory,
                EditorCommand::SplitParagraph,
                EditorCommand::InsertTable { rows: 2, cols: 2 },
                typed("R1C1 first. End."),
                EditorCommand::InsertTab,
                typed("R1C2"),
                EditorCommand::InsertTab,
                typed("R2C1"),
                EditorCommand::InsertTab,
                typed("R2C2"),
                EditorCommand::InsertHeader(HeaderPages::Default),
                typed("Header one. Header two."),
                EditorCommand::LeaveStory,
                EditorCommand::InsertFooter(HeaderPages::Default),
                typed("Footer one. Footer two."),
                EditorCommand::LeaveStory,
            ]),
            Self::MixedFormat => {
                let mut base = linked("Visit example site now", 6..13, "https://example.com");
                // Add a styled heading + formatted prose paragraph in a session.
                let mut session = f_office_editor::contract::EditorSession::from_docx_bytes(&base)
                    .expect("open linked");
                let _ = session.dispatch(EditorCommand::SelectAll);
                let _ = session.dispatch(EditorCommand::ToggleBold);
                let _ = session.dispatch(EditorCommand::SplitParagraph);
                let _ = session.dispatch(EditorCommand::ApplyStyle(BuiltInStyle::Heading(1)));
                let _ = session.dispatch(EditorCommand::InsertText("Heading Alpha".to_owned()));
                let _ = session.dispatch(EditorCommand::SplitParagraph);
                let _ = session.dispatch(EditorCommand::ToggleItalic);
                let _ = session.dispatch(EditorCommand::InsertText("Italic beta".to_owned()));
                base = session.to_docx_bytes().expect("save mixed");
                base
            }
            Self::Review => {
                let mut session = EditorSession::from_docx_bytes(&with_body(&review_body()))
                    .expect("open review");
                // A picture at the start of the first page, and one after the table on the
                // second page, so that a picture shows wherever the viewport is.
                let picture = || EditorCommand::InsertImage {
                    bytes: picture_png(),
                    filename: None,
                };
                let _ = session.dispatch(picture());
                let last = *(session.source().paragraphs().last()).expect("a last paragraph");
                let end = EditPosition::new(last, 0, Affinity::After);
                let _ = session.dispatch(EditorCommand::SetSelection(Selection::caret(end)));
                let _ = session.dispatch(picture());
                session.to_docx_bytes().expect("save review")
            }
        }
    }
}

/// Every action the fuzzer can execute, recorded verbatim for failure reproduction.
#[derive(Clone, Debug)]
enum Step {
    TypeText(&'static str),
    /// Opens the list of Undo or Redo with its arrow, marks up to `marks` steps, and ends it.
    UndoOrRedoList {
        of: StepsOf,
        marks: usize,
        end: ListEnd,
    },
    /// Switches to Overtype with the status bar's pill, types, and switches back.
    Overtype(&'static str),
    Key(&'static str),
    ClickOffset {
        offset: usize,
        clicks: u8,
    },
    DragOffsets {
        from: usize,
        to: usize,
    },
    /// A move of the pointer, with no button down, to the character at `offset`: over a table
    /// it shows the table's handles and inserters.
    HoverOffset {
        offset: usize,
    },
    /// A click on the middle of the `index`th picture or shape of the pages near the viewport.
    ClickObject {
        index: usize,
    },
    /// A single/double/triple click, Ctrl+click, or intra-cell drag strictly inside a visible
    /// table cell's frame, verified by the container-containment UX invariant oracle.
    InCellGesture {
        cell_index: usize,
        kind: ContainerGestureKind,
    },
    /// A single/double/triple click, Ctrl+click, or intra-story drag inside a header, footer, or
    /// footnote, verified by the container-containment UX invariant oracle.
    InStoryGesture {
        story_index: usize,
        kind: ContainerGestureKind,
    },
    /// A click with Ctrl on the `index`th of them, which selects it with the others.
    CtrlClickObject {
        index: usize,
    },
    /// Draws two shapes, moves one off the other, selects both, and groups them; then it takes
    /// the group apart again for `apart`.
    GroupShapes {
        apart: bool,
    },
    /// One gesture on the outline of the selected object, which takes a tight wrap first when its
    /// wrap has no outline.
    Outline(OutlineGesture),
    /// The Layout dialog of the selected object: a click on each of these controls that its tab
    /// shows, a width in its field, and its end.
    LayoutDialog {
        clicks: Vec<&'static str>,
        width: Option<&'static str>,
        end: DialogEnd,
    },
    /// The dialog of a new caption with this text, and its end.
    CaptionDialog {
        text: &'static str,
        end: DialogEnd,
    },
    ShellCommand(Command),
    ToolbarClick(ToolbarGroup, f32),
    PageMenuItem(PageMenuItem),
    RightClickAndEscape {
        offset: usize,
    },
    /// A right click at `offset`, the words typed into the page menu's field Search the menus,
    /// Down, then Enter, which runs the chosen item, or Escape.
    PageMenuSearch {
        offset: usize,
        words: &'static str,
        run: bool,
    },
    /// Word's Font dialog: a click on the box of the `effect`th effect, then OK or Escape.
    FontDialogCycle {
        effect: usize,
        apply: bool,
    },
    /// Word's Paragraph dialog: the `alignment`th alignment from its list and a click on the
    /// `flag`th pagination box, then OK or Escape.
    ParagraphDialogCycle {
        alignment: usize,
        flag: usize,
        apply: bool,
    },
    ShiftF10AndEscape,
    OpenMenuAndEscape(TopMenu),
    RulerMarginDrag {
        delta_px: f32,
    },
    CtrlWheelZoom {
        delta_y: f32,
    },
    InsertTableFlyout,
    FindAndReplaceCycle {
        needle: &'static str,
        replacement: &'static str,
        replace_all: bool,
    },
    LinkPopoverCycle {
        apply: bool,
    },
    ImeCycle {
        text: &'static str,
        commit: bool,
    },
    /// Selects the caret's cell as a whole cell and presses `key`: Backspace opens Delete cells
    /// and changes nothing, and Delete opens no dialog, as in Word.
    CellKey(&'static str),
    /// Selects the caret's cell as a whole cell, presses in it and drags it to the character at
    /// `to`, with Ctrl held when `copy`: at most one undo step.
    CellDrag {
        to: usize,
        copy: bool,
    },
    /// Opens a table dialog with `open` and ends it with `end`: it closes, and the keyboard is
    /// the document's again.
    TableDialog {
        open: EditorCommand,
        end: DialogEnd,
    },
    Marks(MarksStep),
    Escape,
}

/// A gesture on an outline, on the `corner`th of its corners or the line after it.
#[derive(Clone, Copy, Debug)]
enum OutlineGesture {
    MoveCorner { corner: usize, by: (f32, f32) },
    PullLine { corner: usize, by: (f32, f32) },
    DropCorner { corner: usize },
    EscapeDrag { corner: usize },
    Leave,
}

/// How a dialog ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogEnd {
    Ok,
    Cancel,
    Enter,
    Escape,
}

/// The commands that open the table dialogs.
const TABLE_DIALOGS: [EditorCommand; 3] = [
    EditorCommand::OpenSplitCells,
    EditorCommand::OpenDeleteCells,
    EditorCommand::OpenTextDirection,
];

/// Pointer gesture issued strictly inside a table cell or non-body story.
#[derive(Clone, Copy, Debug)]
enum ContainerGestureKind {
    Click { clicks: u8, ctrl: bool },
    Drag { from_pct: u8, to_pct: u8 },
}
/// How a [`Step::UndoOrRedoList`] ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListEnd {
    Click,
    Enter,
    Escape,
    /// A press on the desk beside the pages.
    Outside,
}

/// A step on the comments of the document and their marks, as the person does it with the review
/// panel.
#[derive(Clone, Copy, Debug)]
enum MarksStep {
    /// A click on a tab of the panel.
    Tab(ReviewFilter),
    /// A new comment whose text names a person from the list that `take` takes, or that Escape
    /// leaves; then the post of it, or Escape.
    Comment { take: &'static str, post: bool },
    /// A click on the `card`th card of a thread, then its picker and the keys `keys` in it.
    React { card: usize, keys: &'static str },
    /// A click on the `card`th card, a reply that names a person, and its post.
    Reply { card: usize },
    /// A click on the first emoji that shows.
    Chip,
}

#[derive(Default, Debug)]
struct SweepStats {
    undone_at_once: usize,
    redone_at_once: usize,
    lists_dismissed: usize,
    overtyped: usize,
    clicks_hit: usize,
    drags_hit: usize,
    hovers_hit: usize,
    object_clicks: usize,
    shapes: usize,
    several_objects: usize,
    outline_gestures: usize,
    groups: usize,
    layouts: usize,
    captions: usize,
    picture_looks: usize,
    review_commands: usize,
    toolbar_clicks: usize,
    page_menu_runs: usize,
    right_clicks: usize,
    shift_f10_runs: usize,
    ruler_drags: usize,
    ctrl_wheel_zooms: usize,
    table_flyouts: usize,
    ime_runs: usize,
    mark_steps: HashSet<&'static str>,
    table_edits: usize,
    menu_searches: usize,
    dialog_cycles: usize,
    cell_keys: usize,
    cell_drags: usize,
    table_dialogs: usize,
    in_cell_gestures: usize,
    in_story_gestures: usize,
}

/// The boxes of the Font dialog's effects.
const FONT_EFFECTS: [Effect; 7] = [
    Effect::Strikethrough,
    Effect::DoubleStrikethrough,
    Effect::Superscript,
    Effect::Subscript,
    Effect::SmallCaps,
    Effect::AllCaps,
    Effect::Hidden,
];

/// The boxes of the Paragraph dialog's pagination.
const PAGINATION_BOXES: [PaginationFlag; 4] = [
    PaginationFlag::WidowOrphanControl,
    PaginationFlag::KeepWithNext,
    PaginationFlag::KeepLinesTogether,
    PaginationFlag::PageBreakBefore,
];

struct FuzzRig {
    shell: Entity<EditorShell>,
    hosted: Entity<HostedView<NamedHost>>,
    view: Entity<EditorView>,
    shell_notifies: Rc<Cell<usize>>,
    /// What the host heard of the marks on comments since the last look.
    told: Rc<RefCell<Vec<MarkAction>>>,
    fonts: FontDb,
    face_count: usize,
    checker: PackageCheck,
}

fn open_fuzz_rig<'a>(
    cx: &'a mut TestAppContext,
    docx: &[u8],
) -> (FuzzRig, &'a mut VisualTestContext) {
    cx.update(gpui_component::init);
    let (fonts, face_count) = load_test_fonts();
    let families = font_families(&fonts);
    let (doc, viewport) = open_document(docx, fonts.clone(), face_count).expect("document opens");
    let hosted_slot: Rc<RefCell<Option<Entity<HostedView<NamedHost>>>>> = Rc::default();
    let kept = hosted_slot.clone();
    let host = NamedHost::with_marks();
    let told = host.told.clone();
    let (shell, cx) = cx.add_window_view(move |window, cx| {
        let hosted = hosted_view(doc, viewport, host, families, window, cx);
        let _ = bind_keys(&hosted, cx);
        let focus = hosted.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        *kept.borrow_mut() = Some(hosted.clone());
        EditorShell::new(hosted, window, cx)
    });
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    cx.run_until_parked();
    let hosted = hosted_slot.borrow().clone().expect("HostedView created");
    let view = hosted.read_with(cx, |h, _| h.view().clone());
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let shell_notifies = Rc::new(Cell::new(0));
    let counter = shell_notifies.clone();
    cx.update(|_, cx| {
        cx.observe(&shell, move |_, _| {
            counter.set(counter.get() + 1);
        })
        .detach();
    });
    cx.run_until_parked();
    shell_notifies.set(0);
    let checker = PackageCheck::of(Target::default()).expect("default target package check");
    (
        FuzzRig {
            shell,
            hosted,
            view,
            shell_notifies,
            told,
            fonts,
            face_count,
            checker,
        },
        cx,
    )
}

/// Opens `docx` in place of the document before, with the people of the room and no marks on its
/// comments yet.
fn load_fresh_doc(rig: &FuzzRig, cx: &mut VisualTestContext, docx: &[u8]) {
    reset_hosted_document(&rig.hosted, &rig.view, &rig.fonts, rig.face_count, docx, cx);
    let people = [("user-grace", "Grace Hopper"), ("user-alan", "Alan Turing")];
    let people = people.map(|(id, name)| Collaborator {
        user_id: id.to_owned(),
        display_name: name.to_owned(),
        avatar_url: None,
        email: None,
        is_agent: false,
        imported_authors: Vec::new(),
    });
    rig.hosted.update(cx, |hosted, cx| {
        hosted.set_collaborators(people.to_vec(), cx);
        hosted.set_reactions(Vec::new(), cx);
        hosted.set_mentions(Vec::new(), cx);
    });
    cx.run_until_parked();
    rig.told.take();
}

/// A name of the chrome's parts that the test makes.
fn named(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

/// Clicks the part `name` when it shows within the window and the mini toolbar, which floats over
/// the panel too, does not cover it. Returns whether it did.
fn click_part(cx: &mut VisualTestContext, name: &'static str) -> bool {
    let window = cx.update(|window, _| window.viewport_size());
    let middle = cx.debug_bounds(name).map(|bounds| bounds.center());
    let Some(middle) = middle.filter(|at| at.y > px(0.0) && at.y < window.height) else {
        return false;
    };
    let toolbar = cx.debug_bounds("mini-toolbar");
    if toolbar.is_some_and(|toolbar| toolbar.contains(&middle)) {
        return false;
    }
    cx.simulate_click(middle, Modifiers::none());
    cx.run_until_parked();
    true
}

/// Clicks the `card`th of the cards of open threads that show. Returns whether its reply field
/// shows then.
fn open_card(cx: &mut VisualTestContext, card: usize) -> bool {
    let cards: Vec<&'static str> = (0..24)
        .map(|index| named(format!("review-thread-{index}")))
        .filter(|name| cx.debug_bounds(name).is_some())
        .collect();
    let card = cards.get(card % cards.len().max(1));
    card.is_some_and(|name| click_part(cx, name)) && cx.debug_bounds("review-reply-field").is_some()
}

/// Runs the step `step` on the marks of comments, where the panel shows what it needs, and checks
/// where the keyboard goes.
fn execute_marks_step(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    step: MarksStep,
    stats: &mut SweepStats,
) {
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    let ids = |cx: &mut VisualTestContext| -> Vec<String> {
        rig.view.read_with(cx, |view, _| {
            let threads = view.session().comment_threads();
            let comments = (threads.iter())
                .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies));
            comments.map(|comment| comment.id.clone()).collect()
        })
    };
    match step {
        MarksStep::Tab(tab) => {
            let name = match tab {
                ReviewFilter::All => "review-filter-all",
                ReviewFilter::Mentions => "review-filter-mentions",
                ReviewFilter::Active => "review-filter-active",
                ReviewFilter::Resolved => "review-filter-resolved",
            };
            if click_part(cx, name) {
                let shown = (rig.shell).read_with(cx, |shell, cx| shell.review_filter(cx));
                assert_eq!(shown, tab, "a click on a tab shows its cards");
                stats.mark_steps.insert("tab");
            }
        }
        MarksStep::Comment { take, post } => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    let draft = Command::Editor(EditorCommand::OpenCommentDraft);
                    if shell.available(&draft, cx) {
                        shell.run(draft, window, cx);
                    }
                });
            });
            cx.run_until_parked();
            if cx.debug_bounds("review-draft").is_none() {
                return;
            }
            let field = focused(cx);
            cx.simulate_input("Ask @g");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("mention-list").is_some(),
                "an @ lists people"
            );
            cx.simulate_keystrokes(take);
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("mention-list").is_none(),
                "{take} closes it"
            );
            assert!(
                focused(cx) == field,
                "{take} leaves the keyboard in the field"
            );
            let (before, _) = (ids(cx).len(), rig.told.take());
            let end = if post { "secondary-enter" } else { "escape" };
            cx.simulate_keystrokes(&secondary_key(end));
            cx.run_until_parked();
            if ids(cx).len() > before {
                let named = take != "escape";
                let told = matches!(rig.told.borrow().as_slice(), [MarkAction::Mention { .. }]);
                assert_eq!(told, named, "the host hears whom the comment names");
                stats.mark_steps.insert("comment");
            }
            // A comment that the document refuses keeps its draft.
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("review-draft").is_none());
            let on_page =
                cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window));
            assert!(on_page, "the keyboard goes back to the document");
        }
        MarksStep::React { card, keys } => {
            if !open_card(cx, card) {
                return;
            }
            let field = focused(cx);
            let button = (ids(cx).into_iter())
                .map(|id| named(format!("review-react-{id}")))
                .find(|name| cx.debug_bounds(name).is_some());
            if button.is_some_and(|name| click_part(cx, name))
                && cx.debug_bounds("reaction-picker").is_some()
            {
                cx.simulate_keystrokes(keys);
                cx.run_until_parked();
                assert!(cx.debug_bounds("reaction-picker").is_none(), "{keys}");
                assert!(focused(cx) == field, "{keys} gives the keyboard back");
                stats.mark_steps.insert("react");
            }
        }
        MarksStep::Reply { card } => {
            if !open_card(cx, card) {
                return;
            }
            let before = ids(cx).len();
            cx.simulate_input("Yes @al");
            cx.run_until_parked();
            cx.simulate_keystrokes(&format!("tab {}", secondary_key("secondary-enter")));
            cx.run_until_parked();
            if ids(cx).len() > before {
                stats.mark_steps.insert("reply");
            }
        }
        MarksStep::Chip => {
            let chip = (ids(cx).into_iter())
                .map(|id| named(format!("reaction-{id}-0")))
                .find(|name| cx.debug_bounds(name).is_some());
            if chip.is_some_and(|name| click_part(cx, name)) {
                stats.mark_steps.insert("chip");
            }
        }
    }
    // The next comments mention the reader, whose cards the next steps open.
    let keys = comment_keys(rig, cx);
    let mentions = (keys.iter().step_by(2))
        .map(|key| f_office_editor::comment_marks::Mention {
            comment_key: key.clone(),
            unread: true,
        })
        .collect();
    (rig.hosted).update(cx, |hosted, cx| hosted.set_mentions(mentions, cx));
    cx.run_until_parked();
}

/// The keys of the document's comments.
fn comment_keys(rig: &FuzzRig, cx: &mut VisualTestContext) -> HashSet<String> {
    rig.view.read_with(cx, |view, _| {
        let threads = view.session().comment_threads();
        let comments = (threads.iter())
            .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies));
        comments.map(|comment| comment.key()).collect()
    })
}

/// Maps a flat UTF-8 byte offset in the body to a visible window point inside the canvas without
/// mutating selection or triggering extra frames, using a non-empty 1-character `TextRange` box.
fn point_for_offset(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Option<Point<Pixels>> {
    view.read_with(cx, |v, _| {
        let flat = v.snapshot().text.to_string();
        if flat.is_empty() {
            return None;
        }
        let (a, b) = if let Some(ch) = flat.get(offset..).and_then(|s| s.chars().next()) {
            if ch != '\n' {
                (offset, offset + ch.len_utf8())
            } else if let Some((prev, prev_ch)) = flat
                .get(..offset)
                .and_then(|s| s.char_indices().next_back())
            {
                if prev_ch != '\n' {
                    (prev, offset)
                } else {
                    return None;
                }
            } else {
                return None;
            }
        } else if let Some((prev, prev_ch)) = flat
            .get(..offset)
            .and_then(|s| s.char_indices().next_back())
        {
            if prev_ch != '\n' {
                (prev, offset)
            } else {
                return None;
            }
        } else {
            return None;
        };
        let p_a = v
            .doc()
            .text_place_of(v.doc().flat_offset_to_edit_position(a)?)?;
        let p_b = v
            .doc()
            .text_place_of(v.doc().flat_offset_to_edit_position(b)?)?;
        let range = f_office_docs::TextRange::between(p_a, p_b)?;
        let rect = v.viewport().range_boxes(range).into_iter().next()?;
        let bounds = v.canvas_bounds();
        let x = bounds.origin.x + px((rect.left + rect.width / 2.0) as f32);
        let y = bounds.origin.y + px((rect.top + rect.height / 2.0) as f32);
        bounds.contains(&point(x, y)).then_some(point(x, y))
    })
}

/// Picks a valid UTF-8 character boundary offset inside `flat`.
fn random_char_offset(rng: &mut Rng, flat: &str) -> usize {
    if flat.is_empty() {
        return 0;
    }
    let boundaries: Vec<usize> = flat
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(flat.len()))
        .collect();
    *rng.pick(&boundaries)
}

/// The indexes of the pages near the viewport, which the last frame laid out.
fn shown_pages(view: &EditorView) -> Vec<usize> {
    (view.viewport().frame())
        .map(|frame| frame.pages.iter().map(|shown| shown.index).collect())
        .unwrap_or_default()
}

/// The window points of the middles of the pictures and shapes of the pages near the viewport
/// that lie inside the canvas.
fn object_points(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<Point<Pixels>> {
    view.read_with(cx, |v, _| {
        let canvas = v.canvas_bounds();
        let mut points = Vec::new();
        for page in shown_pages(v) {
            for object in v.doc().placed_objects(page) {
                let edges = object.bounds.map(Length::points_f64);
                let frame = Rect {
                    left: edges.left,
                    top: edges.top,
                    width: edges.right - edges.left,
                    height: edges.bottom - edges.top,
                };
                let Some(frame) = v.viewport().page_rect_in_viewport(page, frame) else {
                    continue;
                };
                let at = point(
                    canvas.origin.x + px((frame.left + frame.width / 2.0) as f32),
                    canvas.origin.y + px((frame.top + frame.height / 2.0) as f32),
                );
                if canvas.contains(&at) {
                    points.push(at);
                }
            }
        }
        points
    })
}

/// The window boxes of the pictures and shapes of the pages near the viewport, each with the
/// room of its handles around it.
fn object_frames(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    /// A handle, and the turn handle over a selected object.
    const AROUND: f32 = 16.0;
    const ABOVE: f32 = 60.0;
    view.read_with(cx, |v, _| {
        let origin = v.canvas_bounds().origin;
        let mut frames = Vec::new();
        for page in shown_pages(v) {
            for object in v.doc().placed_objects(page) {
                let edges = object.bounds.map(Length::points_f64);
                let frame = Rect {
                    left: edges.left,
                    top: edges.top,
                    width: edges.right - edges.left,
                    height: edges.bottom - edges.top,
                };
                let Some(frame) = v.viewport().page_rect_in_viewport(page, frame) else {
                    continue;
                };
                let corner = point(
                    origin.x + px(frame.left as f32 - AROUND),
                    origin.y + px(frame.top as f32 - ABOVE),
                );
                let side = size(
                    px(frame.width as f32 + 2.0 * AROUND),
                    px(frame.height as f32 + ABOVE + AROUND),
                );
                frames.push(Bounds::new(corner, side));
            }
        }
        frames
    })
}

/// Checks every required invariant on the exact current tick (no extra keystrokes).
fn assert_shell_invariants(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    seed: u64,
    doc_kind: InitialDoc,
    step_idx: usize,
    trace: &[Step],
) {
    let ctx = || format!("seed={seed} doc={doc_kind:?} step={step_idx}\ntrace={trace:#?}");

    // 1. Same-tick chrome sync: EditorShell state must match EditorView & EditorSession exactly.
    let shell_state = rig.shell.read_with(cx, |s, cx| s.state(cx));
    let (
        view_format,
        view_has_sel,
        view_table,
        view_can_undo,
        view_can_redo,
        view_state,
        view_pages,
        flat,
        sel_range,
        sel_raw,
    ) = rig.view.read_with(cx, |v, _| {
        let s = v.session();
        let sel = s.selection();
        let table = TableCommands::of(s);
        (
            v.selection_format(),
            // A chosen picture counts as selected: Cut and Copy take it.
            !sel.is_collapsed() || v.page_controls().object.is_some(),
            table,
            s.can_undo(),
            s.can_redo(),
            s.view_state().clone(),
            v.viewport().page_count(),
            v.snapshot().text.to_string(),
            v.selection_range(),
            sel,
        )
    });

    assert_eq!(shell_state.format, view_format, "format desync\n{}", ctx());
    assert_eq!(
        shell_state.has_selection,
        view_has_sel,
        "has_selection desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.table,
        view_table,
        "table commands desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.can_undo,
        view_can_undo,
        "can_undo desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.can_redo,
        view_can_redo,
        "can_redo desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.view,
        view_state,
        "EditorViewState desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.pages.count,
        view_pages,
        "page count desync\n{}",
        ctx()
    );

    // Table toolbar group presence must stay synced with the table commands on the same tick.
    let has_table_group = rig.shell.read_with(cx, |s, cx| {
        s.toolbar_groups(cx)
            .iter()
            .any(|(group, _)| *group == ToolbarGroup::Table)
    });
    assert_eq!(
        has_table_group,
        view_table.is_some(),
        "ToolbarGroup::Table visibility desync with the table commands\n{}",
        ctx()
    );

    // 2. Valid UTF-8 & paragraph-boundary selection invariants.
    assert!(
        sel_range.start <= sel_range.end && sel_range.end <= flat.len(),
        "selection_range {sel_range:?} out of bounds for len={}\n{}",
        flat.len(),
        ctx()
    );
    assert!(
        flat.is_char_boundary(sel_range.start) && flat.is_char_boundary(sel_range.end),
        "selection_range {sel_range:?} not on UTF-8 char boundary\n{}",
        ctx()
    );

    rig.view.read_with(cx, |v, _| {
        let source = v.session().source();
        for pos in [sel_raw.anchor, sel_raw.focus] {
            let para_text = source.text(pos.paragraph).unwrap_or_else(|e| {
                panic!(
                    "selection references dead paragraph {:?}: {e:?}\n{}",
                    pos.paragraph,
                    ctx()
                )
            });
            assert!(
                pos.offset <= para_text.text().len()
                    && para_text.text().is_char_boundary(pos.offset),
                "selection offset {} invalid for para len {}\n{}",
                pos.offset,
                para_text.text().len(),
                ctx()
            );
        }
        // Half-open trailing (next_para, 0) paragraph boundary invariant:
        let range = sel_raw.range(source);
        if range.start.paragraph != range.end.paragraph && range.end.offset == 0 {
            let formatted = source
                .formatted_paragraphs_of(range)
                .expect("formatted_paragraphs_of succeeds");
            assert!(
                !formatted.contains(&range.end.paragraph),
                "trailing (next_para, 0) leaked into formatted_paragraphs_of: {formatted:?}\n{}",
                ctx()
            );
        }
    });

    // 3. What the host heard of the marks names a comment of the document, or one that this step
    // took away.
    let heard = rig.told.take();
    if !heard.is_empty()
        && trace
            .last()
            .is_some_and(|step| matches!(step, Step::Marks(_)))
    {
        let keys = comment_keys(rig, cx);
        for action in &heard {
            let known = match action {
                MarkAction::React { comment_key, .. } | MarkAction::Mention { comment_key, .. } => {
                    keys.contains(comment_key)
                }
                MarkAction::Read(read) => read.iter().all(|key| keys.contains(key)),
            };
            assert!(known, "{action:?} names no comment\n{}", ctx());
        }
    }

    // 4. What the view keeps of its pages agrees with the pages and the source of this tick.
    assert_view_caches(rig, cx, &ctx);
}

/// What the view keeps of its pages agrees with the pages and the source of this tick: the
/// handles of the tables that it keeps for each page near the viewport are those that the page's
/// lines give now, the cells that the pages mark as rows of a review are those of the source,
/// and a chosen picture or shape lies on a page.
fn assert_view_caches(rig: &FuzzRig, cx: &mut VisualTestContext, ctx: &dyn Fn() -> String) {
    rig.view.read_with(cx, |v, _| {
        // The marks from the handles and the tracked rows that the view keeps, as a frame reads
        // them.
        let marks: Vec<bool> = (v.tracked_row_bounds().into_iter())
            .map(|(_, inserted)| inserted)
            .collect();
        let viewport = v.viewport();
        let mut shown = Vec::new();
        for page in shown_pages(v) {
            let kept = viewport.table_handles(page, HANDLE_SIDE);
            // Another side makes the core build the handles again from the page's lines.
            let built = viewport.table_handles(page, 2.0 * HANDLE_SIDE);
            assert_eq!(
                table_places(&kept),
                table_places(&built),
                "the kept handles of the tables of page {page} are not those of its lines\n{}",
                ctx()
            );
            // The view's side again, so that the core keeps what a frame leaves.
            let _ = viewport.table_handles(page, HANDLE_SIDE);
            shown.extend(built.into_iter().map(|handles| (page, handles)));
        }
        assert_eq!(
            marks,
            tracked_marks(v, &shown),
            "the cells marked as rows of a review are not those of the source\n{}",
            ctx()
        );
        if let Some(corners) = v.outline_on_page() {
            let object = v.object_on_page().expect("an outline is an object's");
            assert!(
                corners.len() > 2 && object.can_outline && object.count == 1,
                "the edit of an outline is on for {object:?}\n{}",
                ctx()
            );
        }
        if v.object_on_page().is_some() {
            let pages = v.doc().layout_pages_count();
            assert!(
                (0..pages).any(|page| !v.doc().placed_objects(page).is_empty()),
                "the chosen object lies on no page\n{}",
                ctx()
            );
        }
    });
}

/// The parts of the handles of the tables of a page that the side of the handles leaves alone:
/// the box of each table, the place of its first cell and the frames and places of its cells.
fn table_places(handles: &[TableHandles]) -> Vec<String> {
    (handles.iter())
        .map(|table| format!("{:?} {:?} {:?}", table.table, table.cell, table.cells))
        .collect()
}

/// Whether a tracked change inserted, else deleted, the row of each cell that the pages mark as
/// a row of a review, read from the source and not from what the view keeps: the cells of the
/// tables of `shown`, each with its page, whose row a tracked change inserted or deleted
/// (`w:trPr/w:ins`, `w:trPr/w:del`), in All Markup only.
fn tracked_marks(v: &EditorView, shown: &[(usize, TableHandles)]) -> Vec<bool> {
    let session = v.session();
    if session.view_state().markup_display != MarkupDisplay::All {
        return Vec::new();
    }
    let source = session.source();
    let cell_at = |place: TextPlace| {
        if place.story != TextStory::Body {
            return None;
        }
        let paragraph = v.doc().body_source_paragraph(place.at.paragraph)?;
        source.cell_of(paragraph)
    };
    let mut marks = Vec::new();
    for (page, handles) in shown {
        let table = cell_at(handles.cell).and_then(|cell| source.table_of(cell));
        let Some(elements) = table.and_then(|table| source.table_elements(table).ok()) else {
            continue;
        };
        for cell in &handles.cells {
            let row = cell_at(cell.cell).and_then(|found| {
                (elements.rows.iter()).find(|row| row.cells.iter().any(|one| one.cell == found))
            });
            let inserted = row.and_then(|row| {
                (row.properties.iter()).find_map(|property| match property.name.as_str() {
                    "w:ins" => Some(true),
                    "w:del" => Some(false),
                    _ => None,
                })
            });
            let (left, top, right, bottom) = cell.frame;
            let frame = Rect {
                left,
                top,
                width: right - left,
                height: bottom - top,
            };
            if let Some(inserted) = inserted
                && v.viewport().page_rect_in_viewport(*page, frame).is_some()
            {
                marks.push(inserted);
            }
        }
    }
    marks
}

/// Checks DOCX save -> PackageCheck (0 findings) -> reopen roundtrip text parity.
fn assert_docx_roundtrip(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    seed: u64,
    doc_kind: InitialDoc,
    label: &str,
    trace: &[Step],
) {
    let (bytes, live_text, markup) = rig.view.read_with(cx, |v, _| {
        let bytes = v
            .session()
            .to_docx_bytes()
            .unwrap_or_else(|e| panic!("to_docx_bytes failed ({label}) seed={seed} doc={doc_kind:?}: {e:?}\ntrace={trace:#?}"));
        let text = v.snapshot().text.to_string();
        (bytes, text, v.session().view_state().markup_display)
    });
    let mut reopened = verify_docx_package(
        &bytes,
        &rig.checker,
        &rig.fonts,
        rig.face_count,
        &format!("{label} seed={seed} doc={doc_kind:?}\ntrace={trace:#?}"),
    );
    // The file holds the tracked text whatever the view shows of it.
    reopened
        .dispatch(EditorCommand::SetMarkupDisplay(markup))
        .expect("the reopened file takes the markup display");
    let reopened_flat = reopened.flat_text();
    let reopened_text = reopened_flat
        .get(0..reopened_flat.len())
        .unwrap_or_default();
    assert_eq!(
        reopened_text, live_text,
        "reopened DOCX text drifted ({label}) seed={seed} doc={doc_kind:?}\ntrace={trace:#?}"
    );
}

fn list_end(rng: &mut Rng) -> ListEnd {
    *rng.pick(&[
        ListEnd::Click,
        ListEnd::Enter,
        ListEnd::Escape,
        ListEnd::Outside,
    ])
}

fn dialog_end(rng: &mut Rng) -> DialogEnd {
    *rng.pick(&[
        DialogEnd::Ok,
        DialogEnd::Ok,
        DialogEnd::Enter,
        DialogEnd::Cancel,
        DialogEnd::Escape,
    ])
}

/// A step on the selected picture or shape.
fn object_step(rng: &mut Rng) -> Step {
    use EditorCommand as E;
    let by = (rng.usize(60) as f32 - 30.0, rng.usize(60) as f32 - 30.0);
    let corner = rng.usize(6);
    match rng.usize(12) {
        0..=3 => Step::Outline(match rng.usize(8) {
            0..=2 => OutlineGesture::MoveCorner { corner, by },
            3..=4 => OutlineGesture::PullLine { corner, by },
            5 => OutlineGesture::DropCorner { corner },
            6 => OutlineGesture::EscapeDrag { corner },
            _ => OutlineGesture::Leave,
        }),
        4..=6 => {
            const CONTROLS: &[&str] = &[
                "layout-tab-position",
                "layout-lock-anchor",
                "layout-overlap",
                "layout-in-cell",
                "layout-with-text",
                "layout-across-side-kind",
                "layout-down-side-kind",
                "layout-tab-wrapping",
                "layout-wrap-Square",
                "layout-wrap-Tight",
                "layout-wrap-Through",
                "layout-wrap-TopAndBottom",
                "layout-wrap-InLine",
                "layout-tab-size",
                "layout-lock-aspect",
                "layout-reset",
            ];
            let count = rng.usize(5);
            Step::LayoutDialog {
                clicks: (0..count).map(|_| *rng.pick(CONTROLS)).collect(),
                width: (rng.usize(2) == 0).then(|| *rng.pick(&["1\"", "2 cm", "90 pt"])),
                end: dialog_end(rng),
            }
        }
        7..=8 => {
            let style = (rng.usize(4) > 0).then(|| *rng.pick(&PictureStyle::ALL));
            Step::ShellCommand(Command::Editor(picture_style_command(style)))
        }
        9 => {
            let width = Length::from_points(1 + rng.usize(5) as i64).expect("a few points");
            let border = PictureBorder::new("C00000".to_owned(), width);
            let border = (rng.usize(4) > 0).then_some(border);
            let change = ObjectChange::PictureBorder(border);
            let action = ObjectAction::Change(vec![change]);
            Step::ShellCommand(Command::Editor(E::ChangeSelectedObject(action)))
        }
        _ => {
            let actions = [ObjectAction::Group, ObjectAction::Ungroup];
            let action = rng.pick(&actions).clone();
            Step::ShellCommand(Command::Editor(E::ChangeSelectedObject(action)))
        }
    }
}

/// The steps early in some seeds that every sweep takes: a caption in every fourth seed, a table
/// from the grid of sizes in another fourth one, and in a third a comment and its marks in turn,
/// so that the random steps after them find some.
fn planned_step(seed: u64, step: usize) -> Option<Step> {
    let at = step.checked_sub(3)?;
    let once = match seed % 4 {
        0 => None,
        1 => Some(Step::CaptionDialog {
            text: "A map",
            end: DialogEnd::Ok,
        }),
        2 => Some(Step::InsertTableFlyout),
        _ => return None,
    };
    if let Some(step) = once {
        return (at == 0).then_some(step);
    }
    let tour = [
        MarksStep::Comment {
            take: "enter",
            post: true,
        },
        MarksStep::React {
            card: 0,
            keys: "right enter",
        },
        MarksStep::Chip,
        MarksStep::Reply { card: 0 },
        MarksStep::Tab(ReviewFilter::Active),
    ];
    tour.get(at).copied().map(Step::Marks)
}

/// A step on the comments and their marks.
fn generate_marks_step(rng: &mut Rng) -> MarksStep {
    let card = rng.usize(4);
    match rng.usize(8) {
        0..=2 => MarksStep::Comment {
            take: rng.pick(&["enter", "tab", "down enter", "escape"]),
            post: rng.usize(5) > 0,
        },
        3 => MarksStep::Tab(*rng.pick(&[
            ReviewFilter::All,
            ReviewFilter::All,
            ReviewFilter::Mentions,
            ReviewFilter::Active,
            ReviewFilter::Resolved,
        ])),
        4..=5 => MarksStep::React {
            card,
            keys: rng.pick(&["enter", "right down enter", "left up space", "escape"]),
        },
        6 => MarksStep::Reply { card },
        _ => MarksStep::Chip,
    }
}

fn generate_step(rng: &mut Rng, rig: &FuzzRig, cx: &mut VisualTestContext) -> Step {
    // If a dialog, popover, or context menu is open, dismiss it 70% of the time so we keep
    // exercising document edits cleanly.
    let (active_dialog, popover_open, menu_open, in_table, flat, table_count, object_chosen) =
        rig.view.read_with(cx, |v, _| {
            let s = v.session();
            let in_table = s.source().cell_of(s.selection().focus.paragraph).is_some();
            let table_count = s
                .source()
                .paragraphs()
                .iter()
                .filter(|p| s.source().cell_of(**p).is_some())
                .count();
            (
                s.view_state().active_dialog,
                false,
                v.page_menu_open(),
                in_table,
                v.snapshot().text.to_string(),
                table_count,
                v.object_on_page().is_some(),
            )
        });
    let (can_redo, drawings) = rig.view.read_with(cx, |v, _| {
        let session = v.session();
        (session.can_redo(), session.source().drawings().len())
    });
    let popover_open = popover_open || rig.shell.read_with(cx, |s, _| s.toolbar_popover_open());
    if (active_dialog.is_some() || popover_open || menu_open) && rng.usize(10) < 8 {
        return Step::Escape;
    }

    // The next edit ends the undone steps, so their list comes soon or not at all.
    if can_redo && rng.usize(4) == 0 {
        return Step::UndoOrRedoList {
            of: StepsOf::Redo,
            marks: 1 + rng.usize(5),
            end: list_end(rng),
        };
    }

    if object_chosen && rng.usize(3) == 0 {
        let objects = object_points(&rig.view, cx).len();
        if objects > 1 && rng.usize(3) == 0 {
            return Step::CtrlClickObject {
                index: rng.usize(objects),
            };
        }
        return object_step(rng);
    }

    match rng.usize(100) {
        // The list of Undo (3%) and Overtype (2%)
        0..=2 => Step::UndoOrRedoList {
            of: StepsOf::Undo,
            marks: 1 + rng.usize(5),
            end: list_end(rng),
        },
        3..=4 => Step::Overtype(rng.pick(&["x", "é", "over ", "日本"])),
        // Typing (15%)
        5..=19 => {
            const WORDS: &[&str] = &[
                "hello ",
                "world",
                "foo, bar.",
                "café ",
                "naïve ",
                "123 ",
                "—",
                "€42",
                // What AutoFormat As You Type changes.
                "one--two ",
                "\"quoted\" ",
                "1. ",
                "- ",
                "www.example.com ",
                "a",
            ];
            Step::TypeText(rng.pick(WORDS))
        }
        // Editing & navigation keys including Shift-selections & PageUp/PageDown (20%)
        20..=39 => {
            const KEYS: &[&str] = &[
                "enter",
                "shift-enter",
                "backspace",
                "delete",
                "word-backspace",
                "word-delete",
                "tab",
                "shift-tab",
                "left",
                "right",
                "up",
                "down",
                "word-left",
                "word-right",
                "word-up",
                "word-down",
                "home",
                "end",
                "secondary-home",
                "secondary-end",
                "pageup",
                "pagedown",
                "shift-left",
                "shift-right",
                "shift-up",
                "shift-down",
                "word-shift-left",
                "word-shift-right",
                "shift-home",
                "shift-end",
                "shift-pageup",
                "shift-pagedown",
                "secondary-b",
                "secondary-i",
                "secondary-u",
                "secondary-]",
                "secondary-[",
                "secondary-shift-.",
                "secondary-shift-,",
                "secondary-z",
                "secondary-y",
            ];
            Step::Key(rng.pick(KEYS))
        }
        // In-cell and non-body story container-containment gestures (6%)
        40..=43 | 56..=57 => {
            let kind = random_container_gesture(rng);
            let has_stories = !non_body_stories(&rig.view, cx).is_empty();
            let has_cells = !visible_table_cells(&rig.view, cx).is_empty();
            if has_stories && (!has_cells || rng.usize(2) == 0) {
                Step::InStoryGesture {
                    story_index: rng.usize(8),
                    kind,
                }
            } else if has_cells {
                Step::InCellGesture {
                    cell_index: rng.usize(16),
                    kind,
                }
            } else {
                Step::HoverOffset {
                    offset: random_char_offset(rng, &flat),
                }
            }
        }
        // Pointer single/double/triple click, a click on a picture, drag selections and moves of
        // the pointer (14%)
        44..=53 => {
            let objects = object_points(&rig.view, cx).len();
            if objects > 0 && rng.usize(2) == 0 {
                return Step::ClickObject {
                    index: rng.usize(objects),
                };
            }
            let offset = random_char_offset(rng, &flat);
            let clicks = match rng.usize(6) {
                0..=2 => 1,
                3..=4 => 2,
                _ => 3,
            };
            Step::ClickOffset { offset, clicks }
        }
        54 => {
            let from = random_char_offset(rng, &flat);
            let to = random_char_offset(rng, &flat);
            Step::DragOffsets { from, to }
        }
        55 => Step::HoverOffset {
            offset: random_char_offset(rng, &flat),
        },
        // Ruler drag, Ctrl+wheel zoom, and Insert Table flyout keyboard selection (6%)
        58..=59 => Step::RulerMarginDrag {
            delta_px: *rng.pick(&[-18.0, 18.0, 36.0]),
        },
        60..=61 => Step::CtrlWheelZoom {
            delta_y: *rng.pick(&[-120.0, 120.0]),
        },
        62 if !in_table && table_count < 8 => Step::InsertTableFlyout,
        // Formatting, lists, styles, colors, zoom, clipboard, layout, dialogs, table edits (22%)
        62..=84 => {
            use EditorCommand as E;
            if in_table && rng.usize(2) == 0 {
                if active_dialog.is_none() && !menu_open && !popover_open {
                    match rng.usize(8) {
                        0 => return Step::CellKey(rng.pick(&["backspace", "delete"])),
                        1 => {
                            return Step::CellDrag {
                                to: random_char_offset(rng, &flat),
                                copy: rng.usize(3) == 0,
                            };
                        }
                        2 => {
                            return Step::TableDialog {
                                open: rng.pick(&TABLE_DIALOGS).clone(),
                                end: *rng.pick(&[
                                    DialogEnd::Ok,
                                    DialogEnd::Cancel,
                                    DialogEnd::Enter,
                                    DialogEnd::Escape,
                                ]),
                            };
                        }
                        _ => {}
                    }
                }
                let table_cmds = [
                    Command::Editor(E::SetBorderPenColor(Some([0xC0, 0x00, 0x00]))),
                    Command::Editor(E::SetBorderPenWidth(12)),
                    Command::Editor(E::SetBorderPenStyle(Some(BorderStyle::Dashes(
                        DashStyle::Dashed,
                    )))),
                    Command::Editor(E::SetBorderPenStyle(Some(BorderStyle::Lines(
                        LineStyle::Single,
                    )))),
                    Command::Editor(E::ApplyBorderPen(CellBorderSides::All)),
                    Command::Editor(E::EditTable(TableEdit::InsertRowAbove)),
                    Command::Editor(E::EditTable(TableEdit::InsertRowBelow)),
                    Command::Editor(E::EditTable(TableEdit::InsertColumnLeft)),
                    Command::Editor(E::EditTable(TableEdit::InsertColumnRight)),
                    Command::Editor(E::EditTable(TableEdit::DeleteRow)),
                    Command::Editor(E::EditTable(TableEdit::DeleteColumn)),
                    Command::Editor(E::EditTable(TableEdit::DeleteTable)),
                    Command::Editor(E::OpenTableProperties),
                    Command::Editor(E::OpenSplitCells),
                    Command::Editor(E::OpenDeleteCells),
                    Command::Editor(E::OpenTextDirection),
                    Command::Editor(E::ToggleHeaderRows),
                    Command::Editor(E::EditTable(TableEdit::MergeCells)),
                    Command::Editor(E::EditTable(TableEdit::SplitTable)),
                    Command::Editor(E::EditTable(TableEdit::SplitCells {
                        columns: 2,
                        rows: 2,
                        merge: false,
                    })),
                    Command::Editor(E::EditTable(TableEdit::DeleteCells {
                        deletion: CellDeletion::ShiftLeft,
                    })),
                    Command::Editor(E::EditTable(TableEdit::DeleteCells {
                        deletion: CellDeletion::ShiftUp,
                    })),
                    Command::Editor(E::EditTable(TableEdit::TextDirection {
                        direction: Some(CellTextDirection::BottomToTop),
                    })),
                    Command::Editor(E::EditTable(TableEdit::TextDirection { direction: None })),
                    Command::Editor(E::EditTable(TableEdit::RepeatHeaderRows { repeat: true })),
                ];
                return Step::ShellCommand(rng.pick(&table_cmds).clone());
            }
            if object_chosen && rng.usize(2) == 0 {
                let object_cmds = [
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::Square)),
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::Tight)),
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::Through)),
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::InLine)),
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::Behind)),
                    E::ChangeSelectedObject(ObjectAction::Wrap(ObjectWrap::TopAndBottom)),
                ];
                return Step::ShellCommand(Command::Editor(rng.pick(&object_cmds).clone()));
            }
            if rng.usize(3) == 0 {
                return Step::Marks(generate_marks_step(rng));
            }
            if rng.usize(4) == 0 {
                let review_cmds = [
                    E::SetMarkupDisplay(MarkupDisplay::All),
                    E::SetMarkupDisplay(MarkupDisplay::Simple),
                    E::SetMarkupDisplay(MarkupDisplay::None),
                    E::SetEditingMode(EditingMode::Editing),
                    E::SetEditingMode(EditingMode::Suggesting),
                    E::AcceptAllChanges(None),
                    E::RejectAllChanges(None),
                ];
                return Step::ShellCommand(Command::Editor(rng.pick(&review_cmds).clone()));
            }
            let mut cmds: Vec<Command> = vec![
                Command::Editor(E::ToggleBold),
                Command::Editor(E::ToggleItalic),
                Command::Editor(E::ToggleUnderline),
                Command::Editor(E::ToggleStrikethrough),
                Command::Editor(E::GrowFontOnePoint),
                Command::Editor(E::ShrinkFontOnePoint),
                Command::Editor(E::SetTextColor(Some("156082".to_owned()))),
                Command::Editor(E::SetTextColor(None)),
                Command::Editor(E::SetHighlight(Some(HighlightColor::Yellow))),
                Command::Editor(E::SetHighlight(None)),
                Command::Editor(E::Align(Alignment::Start)),
                Command::Editor(E::Align(Alignment::Center)),
                Command::Editor(E::Align(Alignment::End)),
                Command::Editor(E::Align(Alignment::Both)),
                Command::Editor(E::ApplyStyle(BuiltInStyle::Normal)),
                Command::Editor(E::ApplyStyle(BuiltInStyle::Heading(1))),
                Command::Editor(E::ApplyStyle(BuiltInStyle::Heading(2))),
                Command::Editor(E::SetLineSpacing(LineSpacingPreset::Single)),
                Command::Editor(E::SetLineSpacing(LineSpacingPreset::OnePointFive)),
                Command::Editor(E::ToggleSpaceBefore),
                Command::Editor(E::ToggleSpaceAfter),
                Command::Editor(E::ToggleBulletedList),
                Command::Editor(E::ToggleNumberedList),
                Command::Editor(E::IncreaseIndent),
                Command::Editor(E::DecreaseIndent),
                Command::Editor(E::InsertHorizontalLine),
                Command::Editor(E::InsertPageBreak),
                Command::Editor(E::InsertColumnBreak),
                Command::Editor(E::SetColumns(1)),
                Command::Editor(E::SetColumns(2)),
                Command::Editor(E::ClearFormatting),
                Command::Editor(E::TogglePaintFormat),
                Command::Editor(E::CopyFormatting),
                Command::Editor(E::PasteFormatting),
                Command::Editor(E::ToggleRuler),
                Command::Editor(E::ToggleFormattingMarks),
                Command::Editor(E::ToggleWhiteSpace),
                Command::Editor(E::ToggleCompactChrome),
                Command::Editor(E::ToggleReviewPanel),
                Command::Editor(E::SetTheme(ThemeMode::Light)),
                Command::Editor(E::SetTheme(ThemeMode::Dark)),
                Command::Editor(E::SetMeasurementUnit(MeasurementUnit::Inches)),
                Command::Editor(E::SetMeasurementUnit(MeasurementUnit::Centimeters)),
                Command::Editor(E::SetZoom(ZoomLevel::Percent(75))),
                Command::Editor(E::SetZoom(ZoomLevel::Percent(100))),
                Command::Editor(E::SetZoom(ZoomLevel::Percent(125))),
                Command::Editor(E::ZoomIn),
                Command::Editor(E::ZoomOut),
                Command::Editor(E::OpenPageSetup),
                Command::Editor(E::OpenIndentation),
                Command::Editor(E::OpenSpacing),
                Command::Editor(E::OpenFont),
                Command::Editor(E::OpenParagraph),
                Command::Editor(E::ChangeFont(font_changes())),
                Command::Editor(E::ChangeParagraph(paragraph_changes())),
                Command::Editor(E::OpenWordCount),
                Command::Editor(E::OpenMenuSearch),
                Command::Editor(E::OpenShortcuts),
                Command::Editor(E::SelectAll),
                Command::Editor(E::Copy),
                Command::Editor(E::Cut),
                Command::Paste(PasteKind::Formatted),
                Command::Paste(PasteKind::TextOnly),
                Command::Editor(E::Undo),
                Command::Editor(E::Redo),
            ];
            if !in_table && table_count < 8 {
                cmds.push(Command::Editor(E::InsertTable { rows: 2, cols: 2 }));
            }
            // A few shapes, so that the pages keep room for other steps.
            if drawings < 8 && rng.usize(6) == 0 {
                return Step::ShellCommand(Command::Editor(E::InsertShape(*rng.pick(&SHAPES))));
            }
            if drawings < 8 && rng.usize(12) == 0 {
                return Step::GroupShapes {
                    apart: rng.usize(2) == 0,
                };
            }
            if rng.usize(30) == 0 {
                return Step::CaptionDialog {
                    text: rng.pick(&["", "A map", ": the plan", "日本"]),
                    end: dialog_end(rng),
                };
            }
            Step::ShellCommand(rng.pick(&cmds).clone())
        }
        // Direct toolbar button clicks (3%)
        85..=87 => {
            let choices = [
                (ToolbarGroup::Emphasis, 14.0), // Bold
                (ToolbarGroup::Emphasis, 44.0), // Italic
                (ToolbarGroup::Size, 14.0),     // -1 pt
                (ToolbarGroup::Color, 14.0),    // Text color palette
                (ToolbarGroup::Color, 44.0),    // Highlight palette
            ];
            let &(group, dx) = rng.pick(&choices);
            Step::ToolbarClick(group, dx)
        }
        // Right-click PageMenuItem, real right-click mouse event, the page menu's search,
        // Shift+F10, TopMenu, or the Font and Paragraph dialogs (7%)
        88..=94 => match rng.usize(8) {
            0 => Step::ShiftF10AndEscape,
            1 => Step::RightClickAndEscape {
                offset: random_char_offset(rng, &flat),
            },
            2 => Step::OpenMenuAndEscape(*rng.pick(&TopMenu::ALL)),
            3 | 7 => Step::PageMenuSearch {
                offset: random_char_offset(rng, &flat),
                words: rng.pick(&["copy", "font", "para", "link", "clear", "insert row", "zzz"]),
                run: rng.usize(2) == 0,
            },
            4 => Step::FontDialogCycle {
                effect: rng.usize(FONT_EFFECTS.len()),
                apply: rng.usize(2) == 0,
            },
            5 => Step::ParagraphDialogCycle {
                alignment: rng.usize(4),
                flag: rng.usize(PAGINATION_BOXES.len()),
                apply: rng.usize(2) == 0,
            },
            _ => {
                let enabled: Vec<PageMenuItem> = rig.view.read_with(cx, |v, _| {
                    v.page_menu()
                        .into_iter()
                        .flatten()
                        .filter(|(item, on)| *on && !matches!(item, PageMenuItem::OpenLink(_)))
                        .map(|(item, _)| item)
                        .collect()
                });
                if enabled.is_empty() {
                    Step::Escape
                } else {
                    Step::PageMenuItem(rng.pick(&enabled).clone())
                }
            }
        },
        // Find & Replace cycle (2%)
        95..=96 => {
            const NEEDLES: &[&str] = &["a", "alpha", "beta", "R1"];
            const REPLACES: &[&str] = &["z", "omega", "cell"];
            Step::FindAndReplaceCycle {
                needle: rng.pick(NEEDLES),
                replacement: rng.pick(REPLACES),
                replace_all: rng.usize(2) == 0,
            }
        }
        // IME composition commit / cancel (2%)
        97..=98 => Step::ImeCycle {
            text: rng.pick(&["café", "naïve", "über"]),
            commit: rng.usize(2) == 0,
        },
        // Link popover cycle (1%)
        _ => Step::LinkPopoverCycle {
            apply: rng.usize(2) == 0,
        },
    }
}

fn execute_step(rig: &FuzzRig, cx: &mut VisualTestContext, step: &Step, stats: &mut SweepStats) {
    match step {
        Step::TypeText(s) => {
            let doc_focused =
                cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window));
            if !doc_focused {
                cx.update(|window, cx| {
                    let focus = rig.view.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                });
            }
            cx.simulate_input(s);
            cx.run_until_parked();
        }
        Step::UndoOrRedoList { of, marks, end } => {
            run_step_list(rig, cx, (*of, *marks, *end), stats);
        }
        Step::Overtype(typed) => run_overtype(rig, cx, typed, stats),
        Step::Key(k) => {
            let resolved = word_key(&secondary_key(k));
            cx.simulate_keystrokes(&resolved);
            cx.run_until_parked();
        }
        Step::ClickOffset { offset, clicks } => {
            if let Some(pt) = point_for_offset(&rig.view, cx, *offset) {
                for _ in 0..*clicks {
                    cx.simulate_click(pt, Modifiers::none());
                }
                cx.run_until_parked();
                stats.clicks_hit += 1;
            }
        }
        Step::DragOffsets { from, to } => {
            let p1 = point_for_offset(&rig.view, cx, *from);
            let p2 = point_for_offset(&rig.view, cx, *to);
            if let (Some(p1), Some(p2)) = (p1, p2) {
                cx.simulate_mouse_down(p1, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_move(p2, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_up(p2, MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
                stats.drags_hit += 1;
            }
        }
        Step::HoverOffset { offset } => {
            if let Some(at) = point_for_offset(&rig.view, cx, *offset) {
                cx.simulate_mouse_move(at, None, Modifiers::none());
                cx.run_until_parked();
                stats.hovers_hit += 1;
            }
        }
        Step::ClickObject { index } => {
            if let Some(at) = object_points(&rig.view, cx).get(*index).copied() {
                cx.simulate_click(at, Modifiers::none());
                cx.run_until_parked();
                stats.object_clicks += 1;
            }
        }
        Step::InCellGesture { cell_index, kind } => {
            execute_in_cell_gesture(rig, cx, *cell_index, *kind, stats);
        }
        Step::InStoryGesture { story_index, kind } => {
            execute_in_story_gesture(rig, cx, *story_index, *kind, stats);
        }
        Step::CtrlClickObject { index } => {
            if let Some(at) = object_points(&rig.view, cx).get(*index).copied() {
                let control = crate::support::secondary_modifiers(cx);
                cx.simulate_click(at, control);
                cx.run_until_parked();
                let several = rig
                    .view
                    .read_with(cx, |v, _| v.object_on_page())
                    .is_some_and(|object| object.count > 1);
                stats.several_objects += usize::from(several);
            }
        }
        // An open dialog or list lies over the pages and takes their presses and their keys.
        Step::GroupShapes { .. } | Step::Outline(_) | Step::Marks(_)
            if pages_are_covered(rig, cx) => {}
        Step::GroupShapes { apart } => run_group(rig, cx, *apart, stats),
        Step::Outline(gesture) => run_outline(rig, cx, *gesture, stats),
        Step::LayoutDialog { clicks, width, end } => {
            if !open_dialog(
                rig,
                cx,
                (EditorCommand::OpenObjectLayout, UiDialog::ObjectLayout),
            ) {
                return;
            }
            for control in clicks {
                if let Some(bounds) = cx.debug_bounds(control) {
                    cx.simulate_click(bounds.center(), Modifiers::none());
                    cx.run_until_parked();
                }
            }
            if let Some(width) = width
                && let Some(tab) = cx.debug_bounds("layout-tab-size")
            {
                cx.simulate_click(tab.center(), Modifiers::none());
                cx.run_until_parked();
                let field = cx
                    .debug_bounds("layout-width")
                    .expect("the field of the width");
                cx.simulate_click(field.center(), Modifiers::none());
                cx.simulate_keystrokes(&secondary_key("secondary-a"));
                cx.simulate_input(width);
                cx.run_until_parked();
            }
            end_dialog(rig, cx, *end);
            stats.layouts += 1;
        }
        Step::CaptionDialog { text, end } => {
            if !open_dialog(
                rig,
                cx,
                (EditorCommand::OpenInsertCaption, UiDialog::InsertCaption),
            ) {
                return;
            }
            cx.simulate_input(text);
            cx.run_until_parked();
            end_dialog(rig, cx, *end);
            stats.captions += 1;
        }
        Step::ShellCommand(cmd) => {
            let drawings = |cx: &mut VisualTestContext| {
                rig.view
                    .read_with(cx, |v, _| v.session().source().drawings().len())
            };
            let drawn = drawings(cx);
            let looks = |action: &ObjectAction| matches!(action, ObjectAction::Change(_));
            if let Command::Editor(EditorCommand::ChangeSelectedObject(action)) = cmd {
                stats.picture_looks += usize::from(looks(action));
            }
            if matches!(
                cmd,
                Command::Editor(
                    EditorCommand::SetMarkupDisplay(_)
                        | EditorCommand::SetEditingMode(_)
                        | EditorCommand::AcceptAllChanges(_)
                        | EditorCommand::RejectAllChanges(_)
                )
            ) {
                stats.review_commands += 1;
            }
            if matches!(cmd, Command::Paste(_)) && cx.read_from_clipboard().is_none() {
                cx.write_to_clipboard(ClipboardItem::new_string("clip".to_owned()));
            }
            if matches!(cmd, Command::Editor(EditorCommand::EditTable(_))) {
                stats.table_edits += 1;
            }
            cx.update(|window, cx| {
                rig.shell
                    .update(cx, |shell, cx| shell.run(cmd.clone(), window, cx));
            });
            cx.run_until_parked();
            let changed = drawings(cx) != drawn;
            match cmd {
                Command::Editor(EditorCommand::InsertShape(_)) => {
                    stats.shapes += usize::from(changed);
                }
                Command::Editor(EditorCommand::ChangeSelectedObject(
                    ObjectAction::Group | ObjectAction::Ungroup,
                )) => stats.groups += usize::from(changed),
                _ => {}
            }
        }
        Step::ToolbarClick(group, dx) => {
            if let Some(bounds) = cx.debug_bounds(group.selector()) {
                let x = (bounds.left() + px(*dx)).min(bounds.right() - px(2.0));
                cx.simulate_click(point(x, bounds.center().y), Modifiers::none());
                cx.run_until_parked();
                stats.toolbar_clicks += 1;
            }
        }
        Step::PageMenuItem(item) => {
            if matches!(
                item,
                PageMenuItem::Paste
                    | PageMenuItem::MergeFormatting
                    | PageMenuItem::PasteWithoutFormatting
            ) && cx.read_from_clipboard().is_none()
            {
                cx.write_to_clipboard(ClipboardItem::new_string("clip".to_owned()));
            }
            cx.update(|window, cx| {
                rig.view.update(cx, |view, cx| {
                    view.run_page_menu_item(item.clone(), window, cx);
                });
            });
            cx.run_until_parked();
            stats.page_menu_runs += 1;
        }
        Step::RightClickAndEscape { offset } => {
            if let Some(pt) = point_for_offset(&rig.view, cx, *offset) {
                cx.simulate_mouse_down(pt, MouseButton::Right, Modifiers::none());
                cx.simulate_mouse_up(pt, MouseButton::Right, Modifiers::none());
                cx.run_until_parked();
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                stats.right_clicks += 1;
            }
        }
        Step::PageMenuSearch { offset, words, run } => {
            if let Some(pt) = point_for_offset(&rig.view, cx, *offset) {
                cx.simulate_mouse_down(pt, MouseButton::Right, Modifiers::none());
                cx.simulate_mouse_up(pt, MouseButton::Right, Modifiers::none());
                cx.run_until_parked();
                if rig.view.read_with(cx, |v, _| v.page_menu_open()) {
                    cx.simulate_input(words);
                    cx.run_until_parked();
                    let found = cx.update(|_, cx| {
                        let view = rig.view.read(cx);
                        view.page_menu_search_words(cx)
                            .is_some_and(|typed| !view.page_menu_found(&typed, cx).is_empty())
                    });
                    if *run {
                        // Enter runs the chosen item; with no item found, it runs nothing and
                        // the menu stays open with its line that says so.
                        cx.simulate_keystrokes("down enter");
                        cx.run_until_parked();
                        assert_eq!(
                            rig.view.read_with(cx, |v, _| v.page_menu_open()),
                            !found,
                            "{step:?}: Enter closes the page menu only when an item was found"
                        );
                    }
                    if rig.view.read_with(cx, |v, _| v.page_menu_open()) {
                        cx.simulate_keystrokes("escape");
                        cx.run_until_parked();
                    }
                    assert!(
                        !rig.view.read_with(cx, |v, _| v.page_menu_open()),
                        "{step:?} closes the page menu"
                    );
                    assert_keys_back(rig, cx, step);
                    stats.menu_searches += 1;
                    // Its right click opened the menu.
                    stats.right_clicks += 1;
                }
            }
        }
        Step::FontDialogCycle { effect, apply } => {
            run_shell(rig, cx, EditorCommand::OpenFont);
            if let Some(effect) = FONT_EFFECTS.get(*effect) {
                click_part(cx, effect.id());
            }
            close_dialog(rig, cx, *apply, step);
            stats.dialog_cycles += 1;
        }
        Step::ParagraphDialogCycle {
            alignment,
            flag,
            apply,
        } => {
            run_shell(rig, cx, EditorCommand::OpenParagraph);
            if click_part(cx, "paragraph-alignment") {
                for _ in 0..=*alignment {
                    cx.simulate_keystrokes("down");
                }
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            }
            if let Some(flag) = PAGINATION_BOXES.get(*flag) {
                click_part(cx, pagination_box_id(*flag));
            }
            close_dialog(rig, cx, *apply, step);
            stats.dialog_cycles += 1;
        }
        Step::ShiftF10AndEscape => {
            cx.update(|window, cx| {
                let focus = rig.view.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            });
            cx.simulate_keystrokes("shift-f10");
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            stats.shift_f10_runs += 1;
        }
        Step::OpenMenuAndEscape(menu) => {
            cx.update(|window, cx| {
                rig.shell
                    .update(cx, |shell, cx| shell.open_menu(*menu, window, cx));
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        Step::RulerMarginDrag { delta_px } => {
            if let Some(h_ruler) = cx.debug_bounds("ruler-horizontal") {
                let start_x = rig.shell.read_with(cx, |shell, cx| {
                    let g = shell.state(cx).ruler;
                    h_ruler.left() + px(g.x_of(g.margins.left))
                });
                let y = h_ruler.top() + px(14.0);
                let start = point(start_x, y);
                let end = point(start_x + px(*delta_px), y);
                cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
                stats.ruler_drags += 1;
            }
        }
        Step::CtrlWheelZoom { delta_y } => {
            let (center, dialog) = rig.view.read_with(cx, |v, _| {
                let dialog = v.session().view_state().active_dialog;
                (v.canvas_bounds().center(), dialog)
            });
            // The card of a link takes the wheel over it, so the pointer goes right above it.
            let card = cx.debug_bounds("link-chip");
            let card = card.filter(|card| card.contains(&center));
            let center = card.map_or(center, |card| point(center.x, card.top() - px(4.0)));
            rig.shell_notifies.set(0);
            let wheel = |cx: &mut VisualTestContext| {
                cx.simulate_event(ScrollEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(point(px(0.0), px(*delta_y))),
                    modifiers: Modifiers::control(),
                    touch_phase: TouchPhase::Moved,
                    ..ScrollEvent::default()
                });
                cx.run_until_parked();
            };
            wheel(cx);
            let on_page =
                cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window));
            if dialog.is_none() && !on_page && rig.shell_notifies.get() == 0 {
                // A list that the mini toolbar opened has the focus and lies over the middle of
                // the window: it takes the wheel there until Escape closes it.
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                rig.shell_notifies.set(0);
                wheel(cx);
            }
            // An open dialog lies over the middle of the window and takes the wheel there.
            assert!(
                dialog.is_some() || rig.shell_notifies.get() > 0,
                "Ctrl+wheel zoom must notify EditorShell on the same tick"
            );
            stats.ctrl_wheel_zooms += 1;
        }
        Step::InsertTableFlyout => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(Command::Editor(EditorCommand::OpenInsertTable), window, cx);
                });
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("down right enter");
            cx.run_until_parked();
            stats.table_flyouts += 1;
        }
        Step::FindAndReplaceCycle {
            needle,
            replacement,
            replace_all,
        } => {
            let replace_cmd = if *replace_all {
                Command::Editor(EditorCommand::ReplaceAll((*replacement).to_owned()))
            } else {
                Command::Editor(EditorCommand::ReplaceCurrent((*replacement).to_owned()))
            };
            for cmd in [
                Command::Editor(EditorCommand::OpenReplace),
                Command::Editor(EditorCommand::SetFindQuery(FindQuery::new(
                    (*needle).to_owned(),
                ))),
                Command::Editor(EditorCommand::FindNext),
                replace_cmd,
                Command::Editor(EditorCommand::CloseFind),
            ] {
                cx.update(|window, cx| {
                    rig.shell.update(cx, |shell, cx| shell.run(cmd, window, cx));
                });
                cx.run_until_parked();
            }
        }
        Step::ImeCycle { text, commit } => {
            let preedit = Command::Editor(EditorCommand::ImePreedit {
                text: (*text).to_owned(),
                cursor_utf8: Some(text.len()),
            });
            let finish = if *commit {
                Command::Editor(EditorCommand::ImeCommit((*text).to_owned()))
            } else {
                Command::Editor(EditorCommand::ImeCancel)
            };
            for cmd in [preedit, finish] {
                cx.update(|window, cx| {
                    rig.shell.update(cx, |shell, cx| shell.run(cmd, window, cx));
                });
                cx.run_until_parked();
            }
            stats.ime_runs += 1;
        }
        Step::LinkPopoverCycle { apply } => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(Command::Editor(EditorCommand::OpenLinkPopover), window, cx);
                });
            });
            cx.run_until_parked();
            if *apply {
                cx.update(|window, cx| {
                    rig.shell.update(cx, |shell, cx| {
                        shell.run(
                            Command::Editor(EditorCommand::ApplyLink {
                                url: "example.com".to_owned(),
                                text: None,
                                tooltip: None,
                            }),
                            window,
                            cx,
                        );
                    });
                });
                cx.run_until_parked();
            }
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        Step::CellKey(key) => {
            if select_caret_cell(rig, cx) {
                let (before, opens) = rig.view.read_with(cx, |v, _| {
                    let session = v.session();
                    (v.snapshot().text.to_string(), session.can_delete_cells())
                });
                cx.simulate_keystrokes(key);
                cx.run_until_parked();
                let (after, dialog) = rig.view.read_with(cx, |v, _| {
                    let dialog = v.session().view_state().active_dialog;
                    (v.snapshot().text.to_string(), dialog)
                });
                if *key == "backspace" && opens {
                    assert_eq!(
                        (dialog, after == before),
                        (Some(UiDialog::DeleteCells), true),
                        "Backspace on a selected cell opens Delete cells and changes nothing"
                    );
                } else if *key == "delete" {
                    assert_eq!(dialog, None, "Delete on a selected cell opens no dialog");
                }
                stats.cell_keys += 1;
            }
        }
        Step::CellDrag { to, copy } => {
            let from = rig.view.read_with(cx, |v, _| v.selection_range().start);
            if select_caret_cell(rig, cx) {
                let start = point_for_offset(&rig.view, cx, from);
                let end = point_for_offset(&rig.view, cx, *to);
                if let (Some(start), Some(end)) = (start, end) {
                    let steps = |cx: &mut VisualTestContext| {
                        rig.view
                            .read_with(cx, |v, _| v.session().undo_list(usize::MAX).len())
                    };
                    let before = steps(cx);
                    let held = if *copy {
                        cx.update(|_, cx| Modifiers::secondary_key(cx))
                    } else {
                        Modifiers::none()
                    };
                    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
                    cx.simulate_mouse_move(end, MouseButton::Left, held);
                    cx.simulate_mouse_up(end, MouseButton::Left, held);
                    cx.run_until_parked();
                    assert!(
                        steps(cx) <= before + 1,
                        "a drag of selected cells is one undo step at most"
                    );
                    stats.cell_drags += 1;
                }
            }
        }
        Step::TableDialog { open, end } => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(Command::Editor(open.clone()), window, cx);
                });
            });
            cx.run_until_parked();
            let dialog = |cx: &mut VisualTestContext| {
                rig.shell
                    .read_with(cx, |s, cx| s.state(cx).view.active_dialog)
            };
            if let Some(shown) = dialog(cx) {
                match end {
                    DialogEnd::Ok | DialogEnd::Cancel => {
                        let button = if *end == DialogEnd::Ok {
                            "dialog-ok"
                        } else {
                            "dialog-cancel"
                        };
                        let bounds = cx.debug_bounds(button).expect("the dialog's buttons");
                        cx.simulate_click(bounds.center(), Modifiers::none());
                    }
                    DialogEnd::Enter => cx.simulate_keystrokes("enter"),
                    DialogEnd::Escape => cx.simulate_keystrokes("escape"),
                }
                cx.run_until_parked();
                if dialog(cx).is_some() {
                    // A refusal keeps the dialog open with its message.
                    cx.simulate_keystrokes("escape");
                    cx.run_until_parked();
                }
                assert_eq!(dialog(cx), None, "{end:?} closes {shown:?}");
                assert!(
                    document_has_focus(rig, cx),
                    "the keyboard is the document's after {end:?} on {shown:?}"
                );
                stats.table_dialogs += 1;
            }
        }
        Step::Marks(step) => execute_marks_step(rig, cx, *step, stats),
        Step::Escape => {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            if rig
                .shell
                .read_with(cx, |s, cx| s.state(cx).view.active_dialog.is_none())
            {
                cx.update(|window, cx| {
                    let focus = rig.view.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                });
                cx.run_until_parked();
            }
        }
    }
}

/// A visible framed table cell on screen, with its window-space bounds.
struct VisibleCell {
    cell: NodeKey,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    text_y: f32,
}

/// Lists all visible framed body table cells whose box lies strictly inside the canvas and away
/// from placed objects.
fn visible_table_cells(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<VisibleCell> {
    view.read_with(cx, |v, _| {
        let canvas = v.canvas_bounds();
        let source = v.session().source();
        let mut out = Vec::new();
        for page in shown_pages(v) {
            let objects: Vec<Rect> = v
                .doc()
                .placed_objects(page)
                .into_iter()
                .filter_map(|obj| {
                    let e = obj.bounds.map(Length::points_f64);
                    v.viewport().page_rect_in_viewport(
                        page,
                        Rect {
                            left: e.left,
                            top: e.top,
                            width: e.right - e.left,
                            height: e.bottom - e.top,
                        },
                    )
                })
                .collect();
            for handles in v.viewport().table_handles(page, HANDLE_SIDE) {
                for entry in handles.cells {
                    let Some(para) = v.doc().body_source_paragraph(entry.cell.at.paragraph) else {
                        continue;
                    };
                    let Some(cell) = source.cell_of(para) else {
                        continue;
                    };
                    let (l, t, r, b) = entry.frame;
                    let Some(vp) = v.viewport().page_rect_in_viewport(
                        page,
                        Rect {
                            left: l,
                            top: t,
                            width: r - l,
                            height: b - t,
                        },
                    ) else {
                        continue;
                    };
                    if vp.width < 24.0 || vp.height < 10.0 {
                        continue;
                    }
                    let overlaps_obj = objects.iter().any(|o| {
                        o.left < vp.right()
                            && o.right() > vp.left
                            && o.top < vp.bottom()
                            && o.bottom() > vp.top
                    });
                    if overlaps_obj {
                        continue;
                    }
                    let left = f32::from(canvas.origin.x) + vp.left as f32;
                    let top = f32::from(canvas.origin.y) + vp.top as f32;
                    let right = f32::from(canvas.origin.x) + vp.right() as f32;
                    let bottom = f32::from(canvas.origin.y) + vp.bottom() as f32;
                    if !canvas.contains(&point(px(left + 1.0), px(top + 1.0)))
                        || !canvas.contains(&point(px(right - 1.0), px(bottom - 1.0)))
                    {
                        continue;
                    }
                    let text_y = source
                        .cell_contents(cell)
                        .and_then(|c| v.doc().text_place_of(c.end))
                        .and_then(|p| v.viewport().caret_box_at(p))
                        .map_or((top + bottom) / 2.0, |c| {
                            (f32::from(canvas.origin.y) + (c.top + c.height / 2.0) as f32)
                                .clamp(top + 4.0, bottom - 4.0)
                        });
                    out.push(VisibleCell {
                        cell,
                        left,
                        top,
                        right,
                        bottom,
                        text_y,
                    });
                }
            }
        }
        out
    })
}

/// Lists non-body stories (headers, footers, footnotes) present in the open document.
fn non_body_stories(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<StoryKey> {
    view.read_with(cx, |v, _| {
        let hide_ws = v.session().view_state().hide_white_space;
        v.session()
            .source()
            .stories()
            .into_iter()
            .filter(|story| {
                matches!(
                    story,
                    StoryKey::Header(_) | StoryKey::Footer(_) | StoryKey::Footnote(_)
                ) && (!hide_ws || matches!(story, StoryKey::Footnote(_)))
            })
            .collect()
    })
}

/// Picks a random in-cell / in-story pointer gesture (`click 1..=3`, `Ctrl+click`, or drag).
fn random_container_gesture(rng: &mut Rng) -> ContainerGestureKind {
    match rng.usize(5) {
        0 => ContainerGestureKind::Click {
            clicks: 1,
            ctrl: false,
        },
        1 => ContainerGestureKind::Click {
            clicks: 2,
            ctrl: false,
        },
        2 => ContainerGestureKind::Click {
            clicks: 3,
            ctrl: false,
        },
        3 => ContainerGestureKind::Click {
            clicks: 1,
            ctrl: true,
        },
        _ => ContainerGestureKind::Drag {
            from_pct: rng.usize(35) as u8,
            to_pct: (40 + rng.usize(58)) as u8,
        },
    }
}

/// Runs an in-cell pointer gesture strictly inside a visible table cell's frame and verifies the
/// container-containment UX invariant oracle immediately afterward.
fn execute_in_cell_gesture(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    cell_index: usize,
    kind: ContainerGestureKind,
    stats: &mut SweepStats,
) {
    let blocked = rig.view.read_with(cx, |v, _| {
        v.session().view_state().active_dialog.is_some()
            || v.page_menu_open()
            || v.session().active_story() != StoryKey::Body
    }) || rig.shell.read_with(cx, |s, _| s.toolbar_popover_open());
    if blocked {
        return;
    }
    dismiss_overlays(&rig.view, cx);
    settle(cx);
    let link_chip = cx.debug_bounds("link-chip");
    let cells = visible_table_cells(&rig.view, cx);
    let Some(target) = cells.get(cell_index % cells.len().max(1)) else {
        return;
    };
    let min_x = target.left + 10.0;
    let max_x = target.right - 4.0;
    if max_x <= min_x + 4.0 {
        return;
    }
    let x_at = |pct: u8| min_x + (max_x - min_x) * (f32::from(pct) / 100.0);
    let y = target.text_y.clamp(target.top + 4.0, target.bottom - 4.0);
    // The link chip and a picture or a shape over the cell take the presses there.
    let objects = object_frames(&rig.view, cx);
    let occluded = |pt: Point<Pixels>| {
        link_chip.is_some_and(|chip| chip.contains(&pt))
            || objects.iter().any(|frame| frame.contains(&pt))
    };
    match kind {
        ContainerGestureKind::Click { clicks, ctrl } => {
            let at = point(px(x_at(30)), px(y));
            if occluded(at) {
                return;
            }
            if ctrl {
                let on_link = rig.view.read_with(cx, |v, _| {
                    let o = v.canvas_bounds().origin;
                    let vp = (
                        f64::from(f32::from(at.x - o.x)),
                        f64::from(f32::from(at.y - o.y)),
                    );
                    v.viewport().external_link_at(vp).is_some()
                });
                if on_link {
                    return;
                }
            }
            let mods = if ctrl {
                secondary_modifiers(cx)
            } else {
                Modifiers::none()
            };
            click_n(cx, at, usize::from(clicks), mods);
        }
        ContainerGestureKind::Drag { from_pct, to_pct } => {
            let from = point(px(x_at(from_pct)), px(y));
            let to = point(px(x_at(to_pct)), px(y));
            if occluded(from) || occluded(to) {
                return;
            }
            // Collapse any prior selection covering `from` so the drag selects instead of moving.
            click_n(cx, from, 1, Modifiers::none());
            assert_contained_in_cell(&rig.view, cx, target.cell, "pre-drag click");
            drag_points(cx, from, to);
        }
    }
    assert_contained_in_cell(&rig.view, cx, target.cell, &format!("fuzz {kind:?}"));
    stats.in_cell_gestures += 1;
}

/// Enters a header, footer, or footnote, issues an intra-story click/drag gesture, asserts the
/// story-containment UX invariant oracle, and returns cleanly to the body.
fn execute_in_story_gesture(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    story_index: usize,
    kind: ContainerGestureKind,
    stats: &mut SweepStats,
) {
    let blocked = rig.view.read_with(cx, |v, _| {
        v.session().view_state().active_dialog.is_some()
            || v.page_menu_open()
            || v.session().active_story() != StoryKey::Body
    }) || rig.shell.read_with(cx, |s, _| s.toolbar_popover_open());
    if blocked {
        return;
    }
    let stories = non_body_stories(&rig.view, cx);
    let Some(&story) = stories.get(story_index % stories.len().max(1)) else {
        return;
    };
    let entered = rig
        .view
        .update(cx, |v, cx| v.dispatch(EditorCommand::EnterStory(story), cx))
        .is_ok();
    cx.run_until_parked();
    if !entered {
        return;
    }
    dismiss_overlays(&rig.view, cx);
    settle(cx);
    let points = rig.view.read_with(cx, |v, _| {
        let source = v.session().source();
        let range = source.story_range(story)?;
        let para = range.start.paragraph;
        let len = source.text(para).ok()?.text().len();
        if len < 3 {
            return None;
        }
        let canvas = v.canvas_bounds();
        let pt_at = |off: usize| {
            let off = source
                .text(para)
                .ok()?
                .text()
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(len))
                .find(|&i| i >= off)
                .unwrap_or(len);
            let place = v
                .doc()
                .text_place_of(EditPosition::new(para, off, Affinity::After))?;
            let rect = v.viewport().caret_box_at(place)?;
            let pt = point(
                canvas.origin.x + px(rect.left as f32),
                canvas.origin.y + px((rect.top + rect.height / 2.0) as f32),
            );
            canvas.contains(&pt).then_some(pt)
        };
        Some((pt_at(1)?, pt_at(len / 2)?, pt_at(len)?))
    });
    if let Some((start, mid, end)) = points {
        match kind {
            ContainerGestureKind::Click { clicks, ctrl } => {
                let mods = if ctrl {
                    secondary_modifiers(cx)
                } else {
                    Modifiers::none()
                };
                click_n(cx, mid, usize::from(clicks), mods);
            }
            ContainerGestureKind::Drag { from_pct, to_pct } => {
                let lerp = |pct: u8| {
                    let t = f32::from(pct) / 100.0;
                    point(
                        start.x + (end.x - start.x) * t,
                        start.y + (end.y - start.y) * t,
                    )
                };
                let (from, to) = (lerp(from_pct), lerp(to_pct));
                click_n(cx, from, 1, Modifiers::none());
                drag_points(cx, from, to);
            }
        }
        assert_contained_in_story(&rig.view, cx, story, &format!("fuzz {kind:?}"));
        stats.in_story_gestures += 1;
    }
    let _ = rig
        .view
        .update(cx, |v, cx| v.dispatch(EditorCommand::LeaveStory, cx));
    cx.run_until_parked();
}

/// Whether the keyboard is the document's.
/// Opens the dialog `id` with `command`, as a menu does where its item is on; whether it is open.
fn open_dialog(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    (command, id): (EditorCommand, UiDialog),
) -> bool {
    let command = Command::Editor(command);
    let on = rig
        .shell
        .read_with(cx, |shell, cx| command_enabled(&command, &shell.state(cx)));
    if !on {
        return false;
    }
    cx.update(|window, cx| {
        rig.shell
            .update(cx, |shell, cx| shell.run(command, window, cx));
    });
    cx.run_until_parked();
    let open = rig
        .view
        .read_with(cx, |v, _| v.session().view_state().active_dialog);
    assert_eq!(open, Some(id), "the command opens its dialog");
    true
}

/// Ends the open dialog, which gives the keyboard back to the document. One that the document
/// refuses, or whose values do not read, stays open with its message until Escape.
fn end_dialog(rig: &FuzzRig, cx: &mut VisualTestContext, end: DialogEnd) {
    let press = |cx: &mut VisualTestContext, selector: &'static str| {
        let bounds = cx.debug_bounds(selector).expect("the dialog's button");
        cx.simulate_click(bounds.center(), Modifiers::none());
    };
    match end {
        DialogEnd::Ok => press(cx, "dialog-ok"),
        DialogEnd::Enter => cx.simulate_keystrokes("enter"),
        DialogEnd::Cancel => press(cx, "dialog-cancel"),
        DialogEnd::Escape => cx.simulate_keystrokes("escape"),
    }
    cx.run_until_parked();
    let open = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |v, _| v.session().view_state().active_dialog)
            .is_some()
    };
    if open(cx) {
        assert!(
            cx.debug_bounds("dialog-message").is_some(),
            "a dialog that stays open says why after {end:?}"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    assert!(!open(cx), "the dialog ends with {end:?}");
    assert!(
        document_has_focus(rig, cx),
        "the document has the keyboard after {end:?}"
    );
}

/// Whether a dialog, a list of the toolbar or the page menu is open over the pages.
fn pages_are_covered(rig: &FuzzRig, cx: &mut VisualTestContext) -> bool {
    let over_view = rig.view.read_with(cx, |v, _| {
        v.session().view_state().active_dialog.is_some() || v.page_menu_open()
    });
    over_view
        || rig
            .shell
            .read_with(cx, |shell, _| shell.toolbar_popover_open())
}

/// Runs `command` as a menu does where its item is on, with the keyboard back in the document;
/// whether it was on.
fn run_if_on(rig: &FuzzRig, cx: &mut VisualTestContext, command: EditorCommand) -> bool {
    let command = Command::Editor(command);
    let on = rig
        .shell
        .read_with(cx, |shell, cx| command_enabled(&command, &shell.state(cx)));
    if on {
        cx.update(|window, cx| {
            let focus = rig.view.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            rig.shell
                .update(cx, |shell, cx| shell.run(command, window, cx));
        });
        cx.run_until_parked();
    }
    on
}

/// The window point of the middle of the selected object, when the canvas shows it.
fn chosen_middle(rig: &FuzzRig, cx: &mut VisualTestContext) -> Option<Point<Pixels>> {
    rig.view.read_with(cx, |v, _| {
        let place = v.object_on_page()?.place;
        let canvas = v.canvas_bounds();
        let at = point(
            canvas.origin.x + px((place.left + place.width / 2.0) as f32),
            canvas.origin.y + px((place.top + place.height / 2.0) as f32),
        );
        canvas.contains(&at).then_some(at)
    })
}

/// Draws two shapes, selects both and groups them, and for `apart` takes the group apart.
fn run_group(rig: &FuzzRig, cx: &mut VisualTestContext, apart: bool, stats: &mut SweepStats) {
    if !run_if_on(rig, cx, EditorCommand::InsertShape(SHAPES[0])) {
        return;
    }
    let Some(from) = chosen_middle(rig, cx) else {
        return;
    };
    let to = point(from.x + px(130.0), from.y + px(20.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    run_if_on(rig, cx, EditorCommand::InsertShape(SHAPES[2]));
    let control = crate::support::secondary_modifiers(cx);
    cx.simulate_click(to, control);
    cx.run_until_parked();
    let chosen = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |v, _| v.object_on_page())
            .map(|object| (object.count, object.can_group, object.can_ungroup))
    };
    let Some((count, true, _)) = chosen(cx) else {
        return;
    };
    assert!(count > 1, "one object forms no group");
    stats.several_objects += 1;
    let group = EditorCommand::ChangeSelectedObject(ObjectAction::Group);
    assert!(run_if_on(rig, cx, group));
    assert_eq!(
        chosen(cx).map(|(count, _, ungroup)| (count, ungroup)),
        Some((1, true)),
        "the group is selected"
    );
    stats.groups += 1;
    if apart {
        let ungroup = EditorCommand::ChangeSelectedObject(ObjectAction::Ungroup);
        assert!(run_if_on(rig, cx, ungroup));
        let parts = chosen(cx).map(|(count, ..)| count);
        assert_eq!(parts, Some(count), "the parts of the group are selected");
    }
}

/// Makes `gesture` on the outline of the selected object, which takes a tight wrap first when
/// its wrap has none.
fn run_outline(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    gesture: OutlineGesture,
    stats: &mut SweepStats,
) {
    let chosen = |cx: &mut VisualTestContext| rig.view.read_with(cx, |v, _| v.object_on_page());
    if chosen(cx).is_some_and(|object| object.count == 1 && !object.can_outline) {
        let wrap = ObjectChange::Wrap {
            wrap: ObjectWrap::Tight,
            at: None,
        };
        let action = ObjectAction::Change(vec![wrap]);
        run_if_on(rig, cx, EditorCommand::ChangeSelectedObject(action));
    }
    let Some(object) = chosen(cx).filter(|object| object.can_outline) else {
        return;
    };
    if !object.outlining {
        let action = ObjectAction::EditWrapPoints;
        run_if_on(rig, cx, EditorCommand::ChangeSelectedObject(action));
    }
    let (corners, canvas) = rig.view.read_with(cx, |v, _| {
        (
            v.outline_on_page().expect("the outline shows"),
            v.canvas_bounds(),
        )
    });
    let at = |(left, top): (f64, f64)| {
        point(
            canvas.origin.x + px(left as f32),
            canvas.origin.y + px(top as f32),
        )
    };
    let corner = |index: usize| corners[index % corners.len()];
    let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, by: (f32, f32), keep: bool| {
        if !canvas.contains(&from) {
            return;
        }
        let to = point(from.x + px(by.0), from.y + px(by.1));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        if !keep {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    };
    match gesture {
        OutlineGesture::MoveCorner { corner: index, by } => drag(cx, at(corner(index)), by, true),
        OutlineGesture::PullLine { corner: index, by } => {
            let (one, other) = (corner(index), corner(index + 1));
            let middle = (f64::midpoint(one.0, other.0), f64::midpoint(one.1, other.1));
            drag(cx, at(middle), by, true);
        }
        OutlineGesture::DropCorner { corner: index } => {
            let from = at(corner(index));
            if canvas.contains(&from) {
                let control = crate::support::secondary_modifiers(cx);
                cx.simulate_click(from, control);
            }
        }
        OutlineGesture::EscapeDrag { corner: index } => {
            drag(cx, at(corner(index)), (20.0, 12.0), false);
        }
        OutlineGesture::Leave => {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            let left = rig.view.read_with(cx, |v, _| v.outline_on_page());
            assert_eq!(left, None, "Escape ends the edit of the outline");
            assert!(document_has_focus(rig, cx));
        }
    }
    cx.run_until_parked();
    stats.outline_gestures += 1;
}

fn document_has_focus(rig: &FuzzRig, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| rig.view.read(cx).focus_handle(cx).is_focused(window))
}

/// Gives the document the keyboard and selects the cell of the caret as a whole cell; whether
/// the caret lies in a cell.
fn select_caret_cell(rig: &FuzzRig, cx: &mut VisualTestContext) -> bool {
    let whole = rig.view.read_with(cx, |v, _| {
        v.session().table_part_selection(TablePart::Cells)
    });
    let Some(whole) = whole else {
        return false;
    };
    cx.update(|window, cx| {
        let focus = rig.view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        rig.shell.update(cx, |shell, cx| {
            let select = Command::Editor(EditorCommand::SetSelection(whole));
            shell.run(select, window, cx);
        });
    });
    cx.run_until_parked();
    true
}

/// The names of the steps that an undo takes back and that a redo makes again, nearest first.
fn step_names(rig: &FuzzRig, cx: &mut VisualTestContext) -> (Vec<EditStep>, Vec<EditStep>) {
    rig.view.read_with(cx, |v, _| {
        let session = v.session();
        (session.undo_list(usize::MAX), session.redo_list(usize::MAX))
    })
}

/// Opens the list of Undo or Redo, marks steps with the arrow keys, and ends the list: a click or
/// Enter takes exactly the marked steps, which go to the other list in their order, and any other
/// end changes nothing. The keyboard is the document's after each.
fn run_step_list(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    (of, marks, end): (StepsOf, usize, ListEnd),
    stats: &mut SweepStats,
) {
    let arrow = match of {
        StepsOf::Undo => "undo-list",
        StepsOf::Redo => "redo-list",
    };
    // A dialog over the window takes the click.
    let dialog = rig
        .view
        .read_with(cx, |v, _| v.session().view_state().active_dialog.is_some());
    let Some(at) = cx.debug_bounds(arrow).filter(|_| !dialog) else {
        return;
    };
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
    // A press on the page with Format Painter on paints there, which is a step.
    let paints = rig
        .view
        .read_with(cx, |v, _| v.session().is_paint_format_active());
    let end = if paints && end == ListEnd::Outside {
        ListEnd::Escape
    } else {
        end
    };
    let before = step_names(rig, cx);
    let (near, far) = match of {
        StepsOf::Undo => (&before.0, &before.1),
        StepsOf::Redo => (&before.1, &before.0),
    };
    let marked =
        |cx: &mut VisualTestContext| rig.shell.read_with(cx, |shell, cx| shell.marked_steps(cx));
    if near.is_empty() {
        assert_eq!(marked(cx), None, "a list without a step opened");
        return;
    }
    assert_eq!(marked(cx), Some((1, near.len().min(STEPS_MOST))));
    for _ in 1..marks {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let count = marks.min(near.len());
    assert_eq!(marked(cx).map(|(count, _)| count), Some(count));
    match end {
        ListEnd::Click => {
            let row = (cx.debug_bounds(ROWS[count - 1])).expect("the last marked step shows");
            cx.simulate_click(row.center(), Modifiers::none());
        }
        ListEnd::Enter => cx.simulate_keystrokes("enter"),
        ListEnd::Escape => cx.simulate_keystrokes("escape"),
        ListEnd::Outside => {
            let canvas = rig.view.read_with(cx, |v, _| v.canvas_bounds());
            let desk = point(canvas.right() - px(30.0), canvas.bottom() - px(80.0));
            cx.simulate_click(desk, Modifiers::none());
        }
    }
    cx.run_until_parked();
    assert_eq!(marked(cx), None, "the list stayed open after {end:?}");
    assert!(
        document_has_focus(rig, cx),
        "the keyboard did not go back to the document after {end:?}"
    );
    let after = step_names(rig, cx);
    if matches!(end, ListEnd::Escape | ListEnd::Outside) {
        assert_eq!(after, before, "{end:?} took a step");
        stats.lists_dismissed += 1;
        return;
    }
    let (taken, left) = near.split_at(count);
    let left = left.to_vec();
    let other: Vec<EditStep> = taken.iter().rev().chain(far).cloned().collect();
    match of {
        StepsOf::Undo => {
            assert_eq!(after, (left, other), "an undo of {count} steps");
            stats.undone_at_once += count;
        }
        StepsOf::Redo => {
            assert_eq!(after, (other, left), "a redo of {count} steps");
            stats.redone_at_once += count;
        }
    }
}

/// The names of the elements of the steps that a [`Step::UndoOrRedoList`] clicks.
const ROWS: [&str; 5] = ["step-0", "step-1", "step-2", "step-3", "step-4"];

/// Clicks the pill to Overtype, types `typed`, and clicks it back: both clicks leave the keyboard
/// to the document, and at a caret the text grows by no more than the typing in Insert.
fn run_overtype(rig: &FuzzRig, cx: &mut VisualTestContext, typed: &str, stats: &mut SweepStats) {
    let dialog = rig
        .view
        .read_with(cx, |v, _| v.session().view_state().active_dialog.is_some());
    if dialog {
        return;
    }
    let overtype = |cx: &mut VisualTestContext| {
        rig.view
            .read_with(cx, |v, _| v.session().view_state().overtype)
    };
    if overtype(cx) {
        // The search of the commands can have run Overtype.
        run_shell(rig, cx, EditorCommand::ToggleOvertype);
    }
    for on in [true, false] {
        let pill = cx.debug_bounds("overtype-pill").expect("the pill shows");
        cx.simulate_click(pill.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(overtype(cx), on, "the pill switches the mode");
        assert!(document_has_focus(rig, cx), "the pill took the keyboard");
        if on {
            let before = text(&rig.view, cx).chars().count();
            cx.simulate_input(typed);
            cx.run_until_parked();
            let after = text(&rig.view, cx).chars().count();
            // A tracked change keeps the text that gave way.
            let tracked = rig.view.read_with(cx, |v, _| {
                let session = v.session();
                session.editing_mode() == EditingMode::Suggesting
                    || session.source().tracks_revisions()
            });
            assert!(
                tracked || after <= before + typed.chars().count(),
                "typing over grew the text from {before} to {after}"
            );
            stats.overtyped += 1;
        }
    }
}

/// Runs a command of the editor through the shell, as a menu item does.
fn run_shell(rig: &FuzzRig, cx: &mut VisualTestContext, command: EditorCommand) {
    cx.update(|window, cx| {
        rig.shell.update(cx, |shell, cx| {
            shell.run(Command::Editor(command), window, cx)
        });
    });
    cx.run_until_parked();
}

fn dialog_open(rig: &FuzzRig, cx: &mut VisualTestContext) -> bool {
    rig.shell
        .read_with(cx, |s, cx| s.state(cx).view.active_dialog.is_some())
}

/// The document has the keyboard again after a dialog or the page menu closed, unless a dialog
/// is open, such as one that an item of the menu opened.
fn assert_keys_back(rig: &FuzzRig, cx: &mut VisualTestContext, step: &Step) {
    if dialog_open(rig, cx) {
        return;
    }
    assert!(
        document_has_focus(rig, cx),
        "the document has the keyboard after {step:?}"
    );
}

/// Closes the open dialog with OK or with Escape. An OK that the document refuses, as in
/// Viewing, keeps the dialog open with the refusal's words, and Escape then closes it.
fn close_dialog(rig: &FuzzRig, cx: &mut VisualTestContext, apply: bool, step: &Step) {
    if !apply || (click_part(cx, "dialog-ok") && dialog_open(rig, cx)) {
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    assert!(!dialog_open(rig, cx), "{step:?} closes the dialog");
    assert_keys_back(rig, cx, step);
}

/// The changes of one apply of the Font dialog: bold and small caps.
fn font_changes() -> FontChanges {
    let mut changes = FontChanges::default();
    changes.bold = Some(true);
    changes.small_caps = Some(true);
    changes
}

/// The changes of one apply of the Paragraph dialog: centered, and kept with the next.
fn paragraph_changes() -> ParagraphChanges {
    let mut changes = ParagraphChanges::default();
    changes.alignment = Some(Alignment::Center);
    changes.keep_with_next = Some(true);
    changes
}

/// Runs undo until `can_undo == false`, then redoes the exact same number of steps back to
/// `end_text` (preserving any pre-existing redo entries from earlier `Ctrl+Z` steps), asserting
/// invariants at every step and exact text parity on return.
fn assert_undo_redo_roundtrip(
    rig: &FuzzRig,
    cx: &mut VisualTestContext,
    seed: u64,
    doc_kind: InitialDoc,
    trace: &[Step],
) {
    // Close any open dialog/popover before testing undo/redo.
    let mut discard = SweepStats::default();
    execute_step(rig, cx, &Step::Escape, &mut discard);
    let end_text = text(&rig.view, cx);
    let mut undone = 0usize;
    while rig.view.read_with(cx, |v, _| v.session().can_undo()) {
        cx.update(|window, cx| {
            rig.shell.update(cx, |shell, cx| {
                shell.run(Command::Editor(EditorCommand::Undo), window, cx);
            });
        });
        cx.run_until_parked();
        undone += 1;
        assert!(
            undone <= trace.len() * 4 + 32,
            "undo loop did not converge seed={seed} doc={doc_kind:?}\ntrace={trace:#?}"
        );
        assert_shell_invariants(rig, cx, seed, doc_kind, trace.len() + undone, trace);
    }
    for step_back in 0..undone {
        assert!(
            rig.view.read_with(cx, |v, _| v.session().can_redo()),
            "can_redo became false at redo {step_back}/{undone} seed={seed} doc={doc_kind:?}\ntrace={trace:#?}"
        );
        cx.update(|window, cx| {
            rig.shell.update(cx, |shell, cx| {
                shell.run(Command::Editor(EditorCommand::Redo), window, cx);
            });
        });
        cx.run_until_parked();
        assert_shell_invariants(
            rig,
            cx,
            seed,
            doc_kind,
            trace.len() + undone + step_back + 1,
            trace,
        );
    }
    assert_eq!(
        text(&rig.view, cx),
        end_text,
        "undo->redo roundtrip drifted text seed={seed} doc={doc_kind:?}\ntrace={trace:#?}"
    );
    let _ = selection(&rig.view, cx);
}

/// Runs the seeds `seeds` of `steps_per_seed` steps each, checks the invariants after every step and
/// the file every `checkpoint_every` steps, and gives the counts of each kind of step.
fn run_sweep(
    cx: &mut TestAppContext,
    seeds: std::ops::Range<u64>,
    steps_per_seed: usize,
    checkpoint_every: usize,
) -> SweepStats {
    let docs: Vec<(InitialDoc, Vec<u8>)> = InitialDoc::ALL
        .into_iter()
        .map(|kind| (kind, kind.build()))
        .collect();
    let (rig, cx) = open_fuzz_rig(cx, &docs[0].1);
    let mut stats = SweepStats::default();

    for seed in seeds {
        let (doc_kind, docx) = &docs[(seed as usize) % docs.len()];
        load_fresh_doc(&rig, cx, docx);
        let mut rng = Rng::new(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x2026_1216);
        let mut trace = Vec::with_capacity(steps_per_seed);

        assert_shell_invariants(&rig, cx, seed, *doc_kind, 0, &trace);

        for step_idx in 0..steps_per_seed {
            let step =
                planned_step(seed, step_idx).unwrap_or_else(|| generate_step(&mut rng, &rig, cx));
            // The output of a failed run names the seed and the steps before the failure.
            eprintln!("seed {seed} {doc_kind:?} step {step_idx}: {step:?}");
            trace.push(step.clone());
            execute_step(&rig, cx, &step, &mut stats);
            assert_shell_invariants(&rig, cx, seed, *doc_kind, step_idx + 1, &trace);

            if checkpoint_every > 0 && (step_idx + 1) % checkpoint_every == 0 {
                assert_docx_roundtrip(&rig, cx, seed, *doc_kind, "checkpoint", &trace);
            }
        }

        assert_docx_roundtrip(&rig, cx, seed, *doc_kind, "final", &trace);
        assert_undo_redo_roundtrip(&rig, cx, seed, *doc_kind, &trace);
    }

    assert!(
        stats.clicks_hit > 0,
        "expected real pointer clicks: {stats:?}"
    );
    assert!(
        stats.drags_hit > 0,
        "expected real pointer drags: {stats:?}"
    );
    assert!(
        stats.hovers_hit > 0,
        "expected moves of the pointer: {stats:?}"
    );
    assert!(
        stats.object_clicks > 0,
        "expected clicks on pictures: {stats:?}"
    );
    assert!(
        stats.review_commands > 0,
        "expected review commands: {stats:?}"
    );
    assert!(
        stats.toolbar_clicks > 0,
        "expected toolbar clicks: {stats:?}"
    );
    assert!(
        stats.page_menu_runs > 0,
        "expected page menu runs: {stats:?}"
    );
    assert!(stats.right_clicks > 0, "expected right clicks: {stats:?}");
    assert!(
        stats.shift_f10_runs > 0,
        "expected Shift+F10 runs: {stats:?}"
    );
    assert!(stats.ruler_drags > 0, "expected ruler drags: {stats:?}");
    assert!(
        stats.ctrl_wheel_zooms > 0,
        "expected Ctrl+wheel zooms: {stats:?}"
    );
    assert!(stats.table_flyouts > 0, "expected table flyouts: {stats:?}");
    assert!(stats.ime_runs > 0, "expected IME runs: {stats:?}");
    for step in ["tab", "comment", "react", "reply", "chip"] {
        assert!(
            stats.mark_steps.contains(step),
            "expected a {step} step: {stats:?}"
        );
    }
    assert!(stats.table_edits > 0, "expected table edits: {stats:?}");
    assert!(
        stats.undone_at_once > 1 && stats.redone_at_once > 0 && stats.lists_dismissed > 0,
        "expected undos and redos from the lists: {stats:?}"
    );
    assert!(stats.overtyped > 0, "expected typing over: {stats:?}");
    assert!(
        stats.menu_searches > 0,
        "expected searches of the page menu: {stats:?}"
    );
    assert!(
        stats.dialog_cycles > 0,
        "expected Font and Paragraph dialogs: {stats:?}"
    );
    assert!(
        stats.in_cell_gestures > 0,
        "expected in-cell containment gestures: {stats:?}"
    );
    assert!(
        stats.in_story_gestures > 0,
        "expected non-body story containment gestures: {stats:?}"
    );
    assert!(
        stats.shapes > 0 && stats.layouts > 0 && stats.captions > 0 && stats.picture_looks > 0,
        "expected shapes, layouts, captions and picture styles: {stats:?}"
    );
    assert!(
        stats.outline_gestures > 0,
        "expected gestures on wrap points: {stats:?}"
    );
    // The counts of each kind of step, for a person who runs a sweep.
    eprintln!("sweep counts: {stats:?}");
    stats
}

/// Fast deterministic sweep (12 seeds, 2 of each of the 6 document archetypes, x 50 steps + full
/// checkpoint/final DOCX `PackageCheck` + reopen + undo/redo roundtrip) run in normal CI.
#[gpui::test]
fn real_shell_stateful_fuzzer_default_sweep(cx: &mut TestAppContext) {
    run_sweep(cx, 0..12, 50, 25);
}

/// Deep configurable sweep for nightly / local bug hunting:
/// `SHELL_FUZZ_SEEDS=100 SHELL_FUZZ_STEPS=150 cargo test --test interaction real_shell_stateful_fuzzer_deep_sweep -- --ignored --nocapture`
#[gpui::test]
#[ignore = "deep stateful fuzz sweep; configure with SHELL_FUZZ_SEEDS and SHELL_FUZZ_STEPS"]
fn real_shell_stateful_fuzzer_deep_sweep(cx: &mut TestAppContext) {
    let seeds = std::env::var("SHELL_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(100);
    let steps = std::env::var("SHELL_FUZZ_STEPS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(150);
    // Several runs side by side can each take a part of the seeds.
    let first = std::env::var("SHELL_FUZZ_FIRST")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let stats = run_sweep(cx, first..first + seeds, steps, 30);
    assert!(
        stats.cell_keys > 0,
        "expected keys on selected cells: {stats:?}"
    );
    assert!(
        stats.cell_drags > 0,
        "expected drags of selected cells: {stats:?}"
    );
    assert!(stats.table_dialogs > 0, "expected table dialogs: {stats:?}");
    assert!(
        stats.several_objects > 0 && stats.groups > 0,
        "expected groups: {stats:?}"
    );
}

/// Deep container-containment UX invariant sweep (100 seeds x 150 steps = 15,000 steps):
/// intensively drives click_count=1..3, Ctrl+click, intra-cell coordinate drags, non-body story
/// gestures, editing/suggesting/viewing mode switches, typing, Copy/Delete, and undo/redo across
/// tables, headers, footers, and footnotes while asserting strict container containment after
/// every in-cell and in-story gesture.
///
/// `SHELL_FUZZ_SEEDS=100 SHELL_FUZZ_STEPS=150 cargo test --test interaction container_containment_fuzzer_deep_sweep -- --ignored --nocapture`
#[gpui::test]
#[ignore = "deep container-containment sweep; configure with SHELL_FUZZ_SEEDS and SHELL_FUZZ_STEPS"]
fn container_containment_fuzzer_deep_sweep(cx: &mut TestAppContext) {
    let seeds = std::env::var("SHELL_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(100);
    let steps = std::env::var("SHELL_FUZZ_STEPS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(150);
    run_containment_sweep(cx, seeds, steps);
}

fn generate_containment_step(rng: &mut Rng) -> Step {
    let kind = random_container_gesture(rng);
    match rng.usize(100) {
        0..=54 => Step::InCellGesture {
            cell_index: rng.usize(16),
            kind,
        },
        55..=74 => Step::InStoryGesture {
            story_index: rng.usize(8),
            kind,
        },
        75..=82 => Step::Key(rng.pick(&[
            "shift-end",
            "shift-home",
            "home",
            "end",
            "tab",
            "shift-tab",
            "delete",
        ])),
        83..=90 => Step::TypeText(rng.pick(&["alpha ", "beta. ", "gamma"])),
        _ => Step::ShellCommand(
            rng.pick(&[
                Command::Editor(EditorCommand::SetEditingMode(EditingMode::Editing)),
                Command::Editor(EditorCommand::SetEditingMode(EditingMode::Suggesting)),
                Command::Editor(EditorCommand::SetEditingMode(EditingMode::Viewing)),
                Command::Editor(EditorCommand::Copy),
                Command::Editor(EditorCommand::Undo),
                Command::Editor(EditorCommand::Redo),
                Command::Editor(EditorCommand::SelectAll),
            ])
            .clone(),
        ),
    }
}

fn run_containment_sweep(cx: &mut TestAppContext, seeds: u64, steps_per_seed: usize) {
    let doc = InitialDoc::Table.build();
    let (rig, cx) = open_fuzz_rig(cx, &doc);
    let mut stats = SweepStats::default();
    for seed in 0..seeds {
        load_fresh_doc(&rig, cx, &doc);
        let mut rng = Rng::new(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x2027_0102);
        let mut trace = Vec::with_capacity(steps_per_seed);
        assert_shell_invariants(&rig, cx, seed, InitialDoc::Table, 0, &trace);
        for step_idx in 0..steps_per_seed {
            let step = generate_containment_step(&mut rng);
            trace.push(step.clone());
            execute_step(&rig, cx, &step, &mut stats);
            assert_shell_invariants(&rig, cx, seed, InitialDoc::Table, step_idx + 1, &trace);
        }
    }
    assert!(
        stats.in_cell_gestures >= (seeds as usize) * 20,
        "expected dense in-cell containment coverage: {stats:?}"
    );
    assert!(
        stats.in_story_gestures >= (seeds as usize) * 5,
        "expected dense non-body story containment coverage: {stats:?}"
    );
}

/// Actions exercised by the desktop stateful fuzzer on the real
/// `EditorShell -> HostedView<DesktopHost> -> EditorView` stack.
#[derive(Clone, Debug)]
enum DesktopStep {
    TypeText(&'static str),
    ShellCommand(Command),
    TitleRenameCommit(&'static str),
    TitleRenameCancel(&'static str),
    TitlebarOpen,
    TitlebarSave,
    TitlebarPrint,
    ToggleAutoSave,
    DocumentsPanel(DocumentsPanelAction),
    HeaderThemeToggle,
    OpenRecentAction {
        clear: bool,
    },
    CompareDocuments,
    CheckForUpdates,
    /// Inserts a picture from a file, selects one with a click and saves its file again.
    PickImage,
    OpenUrl,
    CloseDocumentGuard,
    Escape,
}

#[derive(Clone, Copy, Debug)]
enum DocumentsPanelAction {
    SwitchTabsAndEscape,
    OpenRecentRow,
    RemoveRecentRow,
    ClearRecent,
}

#[derive(Default, Debug)]
struct DesktopSweepStats {
    reached_host_actions: HashSet<HostActionKind>,
    title_renames: usize,
    title_cancels: usize,
    titlebar_opens: usize,
    titlebar_saves: usize,
    titlebar_prints: usize,
    autosave_flushes: usize,
    documents_panel_runs: usize,
    open_recent_runs: usize,
    compare_runs: usize,
    update_checks: usize,
    insert_images: usize,
}

fn assert_desktop_invariants(
    rig: &DesktopRig,
    cx: &mut VisualTestContext,
    seed: u64,
    step_idx: usize,
    trace: &[DesktopStep],
) {
    let ctx = || format!("desktop seed={seed} step={step_idx}\ntrace={trace:#?}");
    let shell_state = rig.shell.read_with(cx, |s, cx| s.state(cx));
    let (view_format, view_has_sel, view_table, view_can_undo, view_can_redo, flat, sel_range) =
        rig.view.read_with(cx, |v, _| {
            let s = v.session();
            let sel = s.selection();
            (
                v.selection_format(),
                // A selected picture counts as a selection, as in the shell's check.
                !sel.is_collapsed() || v.page_controls().object.is_some(),
                TableCommands::of(s),
                s.can_undo(),
                s.can_redo(),
                v.snapshot().text.to_string(),
                v.selection_range(),
            )
        });
    let host_title = rig.current_title(cx);
    let host_autosave = rig.hosted.read_with(cx, |h, _| h.auto_save_enabled());

    assert_eq!(shell_state.format, view_format, "format desync\n{}", ctx());
    assert_eq!(
        shell_state.has_selection,
        view_has_sel,
        "has_selection desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.table,
        view_table,
        "table commands desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.can_undo,
        view_can_undo,
        "can_undo desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.can_redo,
        view_can_redo,
        "can_redo desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.title.as_ref(),
        host_title.as_str(),
        "title desync\n{}",
        ctx()
    );
    assert_eq!(
        shell_state.auto_save,
        host_autosave,
        "auto_save desync\n{}",
        ctx()
    );
    assert!(
        sel_range.start <= sel_range.end && sel_range.end <= flat.len(),
        "selection_range out of bounds\n{}",
        ctx()
    );
    assert!(
        flat.is_char_boundary(sel_range.start) && flat.is_char_boundary(sel_range.end),
        "selection_range not on UTF-8 boundary\n{}",
        ctx()
    );
}

fn generate_desktop_step(
    rng: &mut Rng,
    rig: &DesktopRig,
    cx: &mut VisualTestContext,
) -> DesktopStep {
    if rig.shell.read_with(cx, |s, _| {
        s.documents_panel_open() || s.connect_agent_popover_open()
    }) {
        return DesktopStep::Escape;
    }
    let has_dialog = rig
        .view
        .read_with(cx, |v, _| v.session().view_state().active_dialog.is_some());
    if has_dialog && rng.usize(10) < 8 {
        return DesktopStep::Escape;
    }

    match rng.usize(100) {
        // Typing + document edits (20%)
        0..=19 => {
            const WORDS: &[&str] = &["alpha ", "beta ", "gamma.", "café ", "123 ", "note "];
            DesktopStep::TypeText(rng.pick(WORDS))
        }
        // Core editor commands + undo/redo/formatting (18%)
        20..=37 => {
            use EditorCommand as E;
            let cmds = [
                Command::Editor(E::ToggleBold),
                Command::Editor(E::ToggleItalic),
                Command::Editor(E::ToggleUnderline),
                Command::Editor(E::SplitParagraph),
                Command::Editor(E::Align(Alignment::Center)),
                Command::Editor(E::Align(Alignment::Start)),
                Command::Editor(E::ToggleBulletedList),
                Command::Editor(E::ToggleNumberedList),
                Command::Editor(E::SetZoom(ZoomLevel::Percent(125))),
                Command::Editor(E::SetZoom(ZoomLevel::Percent(100))),
                Command::Editor(E::SetTheme(ThemeMode::Dark)),
                Command::Editor(E::SetTheme(ThemeMode::Light)),
                Command::Editor(E::Undo),
                Command::Editor(E::Redo),
                Command::Editor(E::SaveNow),
            ];
            DesktopStep::ShellCommand(rng.pick(&cmds).clone())
        }
        // Header title rename commit & cancel (10%)
        38..=43 => {
            const NAMES: &[&str] = &[
                "draft-one",
                "quarterly-brief",
                "meeting-notes",
                "contract-v2",
                "spec-final",
            ];
            DesktopStep::TitleRenameCommit(rng.pick(NAMES))
        }
        44..=47 => DesktopStep::TitleRenameCancel("discarded-edit"),
        // Titlebar buttons: Open, Save, Print, AutoSave, Theme (15%)
        48..=50 => DesktopStep::TitlebarOpen,
        51..=53 => DesktopStep::TitlebarSave,
        54..=56 => DesktopStep::TitlebarPrint,
        57..=60 => DesktopStep::ToggleAutoSave,
        61..=62 => DesktopStep::HeaderThemeToggle,
        // Documents panel flows (9%)
        63..=71 => {
            let flow = *rng.pick(&[
                DocumentsPanelAction::SwitchTabsAndEscape,
                DocumentsPanelAction::OpenRecentRow,
                DocumentsPanelAction::RemoveRecentRow,
                DocumentsPanelAction::ClearRecent,
            ]);
            DesktopStep::DocumentsPanel(flow)
        }
        // Desktop HostActions: New, Open, DownloadDocx, ExportPdf/Docx/Text/Md, About,
        // CloseDocument guard, Connect agent (closed by the next step's Escape), OpenUrl (20%)
        72..=91 => match rng.usize(11) {
            0 => DesktopStep::ShellCommand(Command::Host(HostAction::NewDocument)),
            1 => DesktopStep::ShellCommand(Command::Host(HostAction::OpenFile)),
            2 => DesktopStep::ShellCommand(Command::Host(HostAction::DownloadDocx)),
            3 => DesktopStep::ShellCommand(Command::Host(HostAction::ExportPdf)),
            4 => DesktopStep::ShellCommand(Command::Host(HostAction::ExportDocx)),
            5 => DesktopStep::ShellCommand(Command::Host(HostAction::ExportText)),
            6 => DesktopStep::ShellCommand(Command::Host(HostAction::ExportMarkdown)),
            7 => DesktopStep::ShellCommand(Command::Host(HostAction::About)),
            8 => DesktopStep::CloseDocumentGuard,
            9 => DesktopStep::ShellCommand(Command::Host(HostAction::ConnectAgent)),
            _ => DesktopStep::OpenUrl,
        },
        // Open Recent actions, Compare Documents, Check for Updates, Insert Image (8%)
        92..=93 => DesktopStep::OpenRecentAction {
            clear: rng.usize(3) == 0,
        },
        94..=95 => DesktopStep::CompareDocuments,
        96..=97 => DesktopStep::CheckForUpdates,
        _ => DesktopStep::PickImage,
    }
}

/// Selects a picture that the pages show with a click, and saves it: the file on the disk holds
/// the bytes that the document holds.
fn save_selected_picture(
    rig: &DesktopRig,
    cx: &mut VisualTestContext,
    stats: &mut DesktopSweepStats,
) {
    let Some(at) = object_points(&rig.view, cx).first().copied() else {
        return;
    };
    cx.simulate_click(at, Modifiers::none());
    rig.drain(cx);
    let Some(picture) = rig.view.read_with(cx, |v, _| v.selected_picture()) else {
        return;
    };
    let save = Command::Host(HostAction::SavePicture);
    cx.update(|window, cx| {
        rig.shell
            .update(cx, |shell, cx| shell.run(save, window, cx));
    });
    rig.drain(cx);
    let paths = rig.platform.snapshot().save_paths;
    let path = paths.last().cloned().flatten().expect("a path to save to");
    assert_eq!(path.extension().and_then(|own| own.to_str()), Some("png"));
    let saved = std::fs::read(&path).expect("the picture's file is on the disk");
    assert_eq!(saved, *picture.data, "the file is the document's own");
    stats
        .reached_host_actions
        .insert(HostActionKind::SavePicture);
}

fn execute_desktop_step(
    rig: &DesktopRig,
    cx: &mut VisualTestContext,
    step: &DesktopStep,
    stats: &mut DesktopSweepStats,
) {
    match step {
        DesktopStep::TypeText(s) => {
            cx.update(|window, cx| {
                let focus = rig.view.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            });
            cx.simulate_input(s);
            rig.drain(cx);
        }
        DesktopStep::ShellCommand(cmd) => {
            if let Command::Host(action) = cmd {
                stats.reached_host_actions.insert(action.kind());
            }
            cx.update(|window, cx| {
                rig.shell
                    .update(cx, |shell, cx| shell.run(cmd.clone(), window, cx));
            });
            rig.drain(cx);
            let _ = rig.dismiss_prompts(cx, "OK");
            let _ = rig.close_extra_windows(cx);
        }
        DesktopStep::TitleRenameCommit(name) => {
            if let Some(bounds) = cx.debug_bounds("title") {
                cx.simulate_click(bounds.center(), Modifiers::none());
                cx.run_until_parked();
                cx.simulate_keystrokes(&secondary_key("secondary-a"));
                cx.simulate_input(name);
                cx.simulate_keystrokes("enter");
                rig.drain(cx);
                stats.title_renames += 1;
                stats
                    .reached_host_actions
                    .insert(HostActionKind::RenameDocument);
            }
        }
        DesktopStep::TitleRenameCancel(name) => {
            if let Some(bounds) = cx.debug_bounds("title") {
                cx.simulate_click(bounds.center(), Modifiers::none());
                cx.run_until_parked();
                cx.simulate_input(name);
                cx.simulate_keystrokes("escape");
                rig.drain(cx);
                stats.title_cancels += 1;
            }
        }
        DesktopStep::TitlebarOpen => {
            if let Some(bounds) = cx.debug_bounds("titlebar-open") {
                cx.simulate_click(bounds.center(), Modifiers::none());
                rig.drain(cx);
                let _ = rig.close_extra_windows(cx);
                stats.titlebar_opens += 1;
                stats.reached_host_actions.insert(HostActionKind::OpenFile);
            }
        }
        DesktopStep::TitlebarSave => {
            if let Some(bounds) = cx.debug_bounds("titlebar-save") {
                cx.simulate_click(bounds.center(), Modifiers::none());
                rig.drain(cx);
                stats.titlebar_saves += 1;
            }
        }
        DesktopStep::TitlebarPrint => {
            if let Some(bounds) = cx.debug_bounds("titlebar-print") {
                cx.simulate_click(bounds.center(), Modifiers::none());
                rig.drain(cx);
                let _ = rig.dismiss_prompts(cx, "OK");
                stats.titlebar_prints += 1;
                stats.reached_host_actions.insert(HostActionKind::Print);
            }
        }
        DesktopStep::ToggleAutoSave => {
            if let Some(bounds) = cx.debug_bounds("header-autosave") {
                let switch_pt = point(bounds.right() - px(14.0), bounds.center().y);
                cx.simulate_click(switch_pt, Modifiers::none());
                rig.drain(cx);
                if rig.hosted.read_with(cx, |h, _| h.auto_save_enabled()) == Some(true) {
                    rig.view.update(cx, |v, cx| {
                        let _ = v.dispatch(EditorCommand::InsertText(" a".to_owned()), cx);
                    });
                    cx.run_until_parked();
                    cx.background_executor
                        .advance_clock(Duration::from_millis(1600));
                    rig.drain(cx);
                    stats.autosave_flushes += 1;
                }
            }
        }
        DesktopStep::DocumentsPanel(action) => {
            rig.seed_recent_other();
            if let Some(files_btn) = cx.debug_bounds("header-files") {
                cx.simulate_click(files_btn.center(), Modifiers::none());
                rig.drain(cx);
                stats
                    .reached_host_actions
                    .insert(HostActionKind::OpenDocumentList);
                stats.documents_panel_runs += 1;
                match action {
                    DocumentsPanelAction::SwitchTabsAndEscape => {
                        if let Some(files) = cx.debug_bounds("documents-tab-files") {
                            cx.simulate_click(files.center(), Modifiers::none());
                            cx.run_until_parked();
                        }
                        if let Some(folder) = cx.debug_bounds("documents-folder-row-0") {
                            cx.simulate_click(folder.center(), Modifiers::none());
                            cx.run_until_parked();
                        }
                        if let Some(up) = cx.debug_bounds("documents-folder-up") {
                            cx.simulate_click(up.center(), Modifiers::none());
                            cx.run_until_parked();
                        }
                        if let Some(recent) = cx.debug_bounds("documents-tab-recent") {
                            cx.simulate_click(recent.center(), Modifiers::none());
                            cx.run_until_parked();
                        }
                        cx.simulate_keystrokes("escape");
                        rig.drain(cx);
                    }
                    DocumentsPanelAction::OpenRecentRow => {
                        if let Some(row) = cx.debug_bounds("documents-recent-row-0") {
                            cx.simulate_click(row.center(), Modifiers::none());
                            rig.drain(cx);
                            let _ = rig.close_extra_windows(cx);
                        } else {
                            cx.simulate_keystrokes("escape");
                            rig.drain(cx);
                        }
                    }
                    DocumentsPanelAction::RemoveRecentRow => {
                        if let Some(remove) = cx.debug_bounds("documents-recent-remove-0") {
                            cx.simulate_click(remove.center(), Modifiers::none());
                            rig.drain(cx);
                        }
                        cx.simulate_keystrokes("escape");
                        rig.drain(cx);
                    }
                    DocumentsPanelAction::ClearRecent => {
                        if let Some(clear) = cx.debug_bounds("documents-clear-recent") {
                            cx.simulate_click(clear.center(), Modifiers::none());
                            rig.drain(cx);
                        }
                        cx.simulate_keystrokes("escape");
                        rig.drain(cx);
                    }
                }
            }
        }
        DesktopStep::HeaderThemeToggle => {
            if let Some(btn) = cx.debug_bounds("header-theme") {
                cx.simulate_click(btn.center(), Modifiers::none());
                cx.run_until_parked();
                cx.simulate_keystrokes("escape");
                rig.drain(cx);
            }
        }
        DesktopStep::OpenRecentAction { clear } => {
            rig.seed_recent_other();
            if *clear {
                cx.update(|window, cx| {
                    window.dispatch_action(Box::new(ClearRecentFiles), cx);
                });
            } else {
                let path = SharedString::from(rig.other_path.to_string_lossy().into_owned());
                cx.update(|window, cx| {
                    window.dispatch_action(Box::new(OpenRecentFile(path)), cx);
                });
            }
            rig.drain(cx);
            let _ = rig.close_extra_windows(cx);
            stats.open_recent_runs += 1;
        }
        DesktopStep::CompareDocuments => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(
                        Command::Custom(SharedString::from(COMPARE_DOCUMENTS_ITEM_ID)),
                        window,
                        cx,
                    );
                });
            });
            rig.drain(cx);
            let _ = rig.dismiss_prompts(cx, "OK");
            let _ = rig.close_extra_windows(cx);
            stats.compare_runs += 1;
        }
        DesktopStep::CheckForUpdates => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(
                        Command::Custom(SharedString::from(CHECK_FOR_UPDATES_ITEM_ID)),
                        window,
                        cx,
                    );
                });
            });
            rig.drain(cx);
            let _ = rig.dismiss_prompts(cx, "OK");
            stats.update_checks += 1;
        }
        DesktopStep::PickImage => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(Command::Editor(EditorCommand::OpenInsertImage), window, cx);
                });
            });
            rig.drain(cx);
            stats.insert_images += 1;
            save_selected_picture(rig, cx, stats);
        }
        DesktopStep::OpenUrl => {
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(
                        Command::Host(HostAction::OpenUrl {
                            url: "https://example.com/fuzz".to_owned(),
                        }),
                        window,
                        cx,
                    );
                });
            });
            rig.drain(cx);
            stats.reached_host_actions.insert(HostActionKind::OpenUrl);
        }
        DesktopStep::CloseDocumentGuard => {
            // Make dirty first so CloseDocument exercises the real close-guard prompt and Cancel
            // keeps the fuzz window open cleanly.
            rig.view.update(cx, |v, cx| {
                let _ = v.dispatch(EditorCommand::InsertText("!".to_owned()), cx);
            });
            rig.drain(cx);
            cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    shell.run(Command::Host(HostAction::CloseDocument), window, cx);
                });
            });
            rig.drain(cx);
            assert!(
                cx.has_pending_prompt(),
                "dirty CloseDocument must trigger close-guard prompt"
            );
            let _ = rig.dismiss_prompts(cx, "Cancel");
            stats
                .reached_host_actions
                .insert(HostActionKind::CloseDocument);
        }
        DesktopStep::Escape => {
            cx.simulate_keystrokes("escape");
            rig.drain(cx);
        }
    }
}

fn run_desktop_sweep(cx: &mut TestAppContext, seeds: u64, steps_per_seed: usize) {
    let docs: Vec<(InitialDoc, Vec<u8>)> = InitialDoc::ALL
        .into_iter()
        .map(|kind| (kind, kind.build()))
        .collect();
    let checker = PackageCheck::of(Target::default()).expect("default target package check");
    let (rig, cx) = open_desktop_rig(cx, "desktop-fuzz-mac", OperatingSystem::Mac, &docs[1].1);
    let desktop_caps = rig.hosted.read_with(cx, |h, _| h.host().capabilities());
    let mut stats = DesktopSweepStats::default();

    for seed in 0..seeds {
        let (_, docx) = &docs[(seed as usize) % docs.len()];
        rig.reset_document(cx, docx);
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x2026_1221);
        let mut trace = Vec::with_capacity(steps_per_seed);

        assert_desktop_invariants(&rig, cx, seed, 0, &trace);

        for step_idx in 0..steps_per_seed {
            let step = generate_desktop_step(&mut rng, &rig, cx);
            trace.push(step.clone());
            execute_desktop_step(&rig, cx, &step, &mut stats);
            assert_desktop_invariants(&rig, cx, seed, step_idx + 1, &trace);
        }

        // Save cleanly and validate both live bytes and persisted on-disk DOCX via PackageCheck.
        cx.update(|window, cx| {
            rig.shell.update(cx, |shell, cx| {
                shell.run(Command::Editor(EditorCommand::SaveNow), window, cx);
            });
        });
        rig.drain(cx);
        if let Some(path) = rig.current_path(cx) {
            rig.assert_valid_docx_file(&path, &checker, &format!("desktop-fuzz-seed-{seed}"));
        }
    }

    // Mandatory runtime coverage gate across the desktop stateful fuzz sweep.
    let missing_host_actions: Vec<HostActionKind> = HostActionKind::ALL
        .into_iter()
        .filter(|kind| desktop_caps.supports(*kind) && !stats.reached_host_actions.contains(kind))
        .collect();
    assert!(
        missing_host_actions.is_empty(),
        "Desktop stateful fuzzer did not reach all desktop HostActionKind::ALL variants: {missing_host_actions:?}\nstats={stats:?}"
    );
    assert!(stats.title_renames > 0, "expected title renames: {stats:?}");
    assert!(stats.title_cancels > 0, "expected title cancels: {stats:?}");
    assert!(
        stats.titlebar_opens > 0,
        "expected titlebar opens: {stats:?}"
    );
    assert!(
        stats.titlebar_saves > 0,
        "expected titlebar saves: {stats:?}"
    );
    assert!(
        stats.titlebar_prints > 0,
        "expected titlebar prints: {stats:?}"
    );
    assert!(
        stats.autosave_flushes > 0,
        "expected autosave flushes: {stats:?}"
    );
    assert!(
        stats.documents_panel_runs > 0,
        "expected Documents panel runs: {stats:?}"
    );
    assert!(
        stats.open_recent_runs > 0,
        "expected Open Recent runs: {stats:?}"
    );
    assert!(
        stats.compare_runs > 0,
        "expected Compare documents runs: {stats:?}"
    );
    assert!(
        stats.update_checks > 0,
        "expected Check for updates runs: {stats:?}"
    );
    assert!(
        stats.insert_images > 0,
        "expected Insert image runs: {stats:?}"
    );
}

/// Fast deterministic desktop stateful fuzz sweep on the real macOS-mode `DesktopHost` stack
/// (10 seeds x 40 steps, draining deferred GPUI tasks + export lanes after every step and
/// asserting 100% coverage of desktop `HostActionKind::ALL` + desktop UI workflows).
#[gpui::test]
fn desktop_macos_stateful_fuzzer_default_sweep(cx: &mut TestAppContext) {
    run_desktop_sweep(cx, 10, 40);
}

/// Deep configurable desktop stateful fuzz sweep:
/// `DESKTOP_FUZZ_SEEDS=60 DESKTOP_FUZZ_STEPS=120 cargo test --test interaction desktop_macos_stateful_fuzzer_deep_sweep -- --ignored --nocapture`
#[gpui::test]
#[ignore = "deep desktop stateful fuzz sweep; configure with DESKTOP_FUZZ_SEEDS and DESKTOP_FUZZ_STEPS"]
fn desktop_macos_stateful_fuzzer_deep_sweep(cx: &mut TestAppContext) {
    let seeds = std::env::var("DESKTOP_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    let steps = std::env::var("DESKTOP_FUZZ_STEPS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(120);
    run_desktop_sweep(cx, seeds, steps);
}
