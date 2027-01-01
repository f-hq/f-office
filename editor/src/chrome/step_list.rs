//! The list of the toolbar's Undo and Redo buttons, as Word's Undo button has it: what the
//! person did in each step, the nearest first. The pointer or the arrow keys mark the steps
//! from the nearest to the one under them, the line below says how many they are, and a click
//! or Enter undoes or redoes them all at once. Escape and a press elsewhere close it, and the
//! keyboard goes back to the document.

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, actions, div, px,
};
use gpui_base::actions::{Cancel, Confirm};

use super::EditorShell;
use super::command::Command;
use super::menus::enabled;
use crate::contract::{
    EditStep, EditorCommand, EditorCommandKind, ObjectStep, ShapeKind, TableEdit,
};
use crate::i18n::{Arg, MessageKey, t, t_fmt};
use crate::theme::{ChromeTheme, size};

/// The key context of the list while it has the focus.
pub const CONTEXT: &str = "EditorStepList";

/// The most steps that the list shows.
pub const STEPS_MOST: usize = 100;

/// The height of the part of the list that shows at once: ten steps.
const SHOWN_HEIGHT: f32 = 10.0 * size::MENU_ITEM;

/// The width of the list.
const WIDTH: f32 = 224.0;

actions!(editor_step_list, [NearerStep, FartherStep]);

/// Which steps a list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepsOf {
    /// The steps that an undo takes back.
    Undo,
    /// The undone steps that a redo makes again.
    Redo,
}

impl StepsOf {
    /// The command that takes the nearest `count` steps.
    pub(super) const fn command(self, count: usize) -> EditorCommand {
        match self {
            Self::Undo => EditorCommand::UndoSteps(count),
            Self::Redo => EditorCommand::RedoSteps(count),
        }
    }
}

/// The open list of steps.
pub(super) struct StepList {
    shell: WeakEntity<EditorShell>,
    pub(super) focus: FocusHandle,
    of: StepsOf,
    steps: Vec<EditStep>,
    /// How many steps are marked, from the nearest.
    marked: usize,
    scroll: ScrollHandle,
}

impl StepList {
    pub(super) fn new(shell: WeakEntity<EditorShell>, cx: &mut Context<Self>) -> Self {
        Self {
            shell,
            focus: cx.focus_handle(),
            of: StepsOf::Undo,
            steps: Vec::new(),
            marked: 1,
            scroll: ScrollHandle::new(),
        }
    }

    /// Shows `steps`, with the nearest one marked.
    pub(super) fn show(&mut self, of: StepsOf, steps: Vec<EditStep>, cx: &mut Context<Self>) {
        self.of = of;
        self.steps = steps;
        self.marked = 1;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn mark(&mut self, count: usize, cx: &mut Context<Self>) {
        let count = count.clamp(1, self.steps.len().max(1));
        if self.marked != count {
            self.marked = count;
            cx.notify();
        }
    }

    /// Marks one step more or less, and keeps the last marked one in view.
    fn step(&mut self, farther: bool, cx: &mut Context<Self>) {
        let count = if farther {
            self.marked + 1
        } else {
            self.marked.saturating_sub(1)
        };
        self.mark(count, cx);
        self.scroll.scroll_to_item(self.marked - 1);
    }

    fn take(&self, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.of.command(count);
        let _ = self.shell.update(cx, |shell, cx| {
            shell.close_toolbar_popups(cx);
            shell.run_editor(command, window, cx);
            shell.focus_document(window, cx);
        });
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.shell.update(cx, |shell, cx| {
            shell.close_toolbar_popups(cx);
            shell.focus_document(window, cx);
        });
    }

    fn row(&self, index: usize, step: &EditStep, cx: &mut Context<Self>) -> AnyElement {
        let palette = ChromeTheme::palette(cx);
        let marked = index < self.marked;
        let mut row = div()
            .id(("step", index))
            .debug_selector(move || format!("step-{index}"))
            .flex_none()
            .flex()
            .items_center()
            .h(px(size::MENU_ITEM))
            .px_2()
            .cursor_pointer()
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(step_label(step, cx)),
            )
            .on_hover(cx.listener(move |list, hovered: &bool, _, cx| {
                if *hovered {
                    list.mark(index + 1, cx);
                }
            }))
            .on_click(cx.listener(move |list, _, window, cx| {
                list.take(index + 1, window, cx);
            }));
        if marked {
            row = row.bg(palette.active.hsla());
        }
        if index == 0 {
            row = row.rounded_t(px(size::RADIUS_CONTROL));
        }
        if index + 1 == self.marked {
            row = row.rounded_b(px(size::RADIUS_CONTROL));
        }
        row.into_any_element()
    }
}

impl Render for StepList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ChromeTheme::palette(cx);
        let count = [("count", Arg::Uint(self.marked))];
        let says = match self.of {
            StepsOf::Undo => t_fmt(cx, MessageKey::EditorStepsUndo, &count),
            StepsOf::Redo => t_fmt(cx, MessageKey::EditorStepsRedo, &count),
        };
        let rows: Vec<AnyElement> = self
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| self.row(index, step, cx))
            .collect();
        div()
            .id("step-list")
            .debug_selector(|| "step-list".to_owned())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|list, _: &NearerStep, _, cx| list.step(false, cx)))
            .on_action(cx.listener(|list, _: &FartherStep, _, cx| list.step(true, cx)))
            .on_action(cx.listener(|list, _: &Confirm, window, cx| {
                list.take(list.marked, window, cx);
            }))
            .on_action(cx.listener(|list, _: &Cancel, window, cx| list.close(window, cx)))
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .text_size(px(size::TEXT))
            .text_color(palette.ink.hsla())
            .child(
                div()
                    .id("step-rows")
                    .flex()
                    .flex_col()
                    .max_h(px(SHOWN_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .child(div().my_1().h(px(1.0)).bg(palette.line.hsla()))
            .child(
                div()
                    .debug_selector(|| "step-count".to_owned())
                    .px_2()
                    .pb_1()
                    .text_center()
                    .text_size(px(size::LABEL_TEXT))
                    .text_color(palette.muted.hsla())
                    .child(says),
            )
    }
}

/// The name of `step` in the language of the chrome: the name of the command that made it
/// where the menus have one, and Word's name for the rest.
#[must_use]
pub fn step_label(step: &EditStep, cx: &App) -> SharedString {
    match step {
        EditStep::Typing(text) if !text.trim().is_empty() => t_fmt(
            cx,
            MessageKey::EditorStepsTypingText,
            &[("text", Arg::Str(&text.trim().replace(['\n', '\t'], " ")))],
        ),
        step => t(cx, step_key(step)),
    }
}

const fn step_key(step: &EditStep) -> MessageKey {
    use MessageKey as M;
    match step {
        EditStep::Typing(_) => M::EditorStepsTyping,
        EditStep::Table(edit) => table_key(*edit),
        EditStep::Object(step) => object_key(*step),
        EditStep::Shape(ShapeKind::TextBox) => M::EditorStepsInsertTextBox,
        EditStep::Shape(_) => M::EditorStepsInsertShape,
        EditStep::Command(kind) => command_key(*kind),
        EditStep::AutoFormat => M::EditorStepsAutoFormat,
        _ => M::EditorStepsOther,
    }
}

const fn table_key(edit: TableEdit) -> MessageKey {
    use MessageKey as M;
    match edit {
        TableEdit::InsertRowAbove => M::EditorCmdInsertRowAbove,
        TableEdit::InsertRowBelow => M::EditorCmdInsertRowBelow,
        TableEdit::InsertColumnLeft => M::EditorCmdInsertColumnLeft,
        TableEdit::InsertColumnRight => M::EditorCmdInsertColumnRight,
        TableEdit::DeleteRow => M::EditorCmdDeleteRow,
        TableEdit::DeleteColumn => M::EditorCmdDeleteColumn,
        TableEdit::DeleteTable => M::EditorCmdDeleteTable,
        TableEdit::MergeCells => M::EditorCmdMergeCells,
        TableEdit::SplitCells { .. } => M::EditorCmdSplitCells,
        TableEdit::DeleteCells { .. } => M::EditorCmdDeleteCells,
        TableEdit::SplitTable => M::EditorCmdSplitTable,
        TableEdit::RepeatHeaderRows { .. } => M::EditorStepsHeadings,
        TableEdit::TextDirection { .. } => M::EditorStepsChangeTextDirection,
        TableEdit::DistributeColumns => M::EditorCmdDistributeColumns,
        TableEdit::DistributeRows { .. } => M::EditorCmdDistributeRows,
        TableEdit::AutoFitContents => M::EditorCmdAutoFitContents,
        TableEdit::AutoFitWindow => M::EditorCmdAutoFitWindow,
        TableEdit::FixedColumnWidth => M::EditorCmdFixedColumnWidth,
        TableEdit::ResizeTable { .. } => M::EditorStepsResizeTable,
        TableEdit::MoveTable { .. } => M::EditorStepsMoveTable,
        _ => M::EditorCmdTable,
    }
}

const fn object_key(step: ObjectStep) -> MessageKey {
    use MessageKey as M;
    match step {
        ObjectStep::Resize => M::EditorStepsResizeObject,
        ObjectStep::Rotate => M::EditorStepsRotateObject,
        ObjectStep::Move => M::EditorStepsMoveObject,
        ObjectStep::Wrap => M::EditorObjectWrapText,
        ObjectStep::Crop => M::EditorStepsCropPicture,
        ObjectStep::AltText => M::EditorObjectAltText,
        ObjectStep::ChangePicture => M::EditorObjectChangePicture,
        ObjectStep::WrapPoints => M::EditorStepsEditWrapPolygon,
        ObjectStep::Layout => M::EditorDialogLayoutTitle,
        ObjectStep::PictureStyle => M::EditorObjectPictureStyles,
        ObjectStep::PictureBorder => M::EditorObjectPictureBorder,
        ObjectStep::Ungroup => M::EditorObjectUngroup,
        ObjectStep::Delete => M::CommonDelete,
        _ => M::EditorStepsMoveObject,
    }
}

/// The name of a step of the command `kind`. The commands that change no document make no step.
#[expect(
    clippy::too_many_lines,
    reason = "the table names every kind of command, so that a new one stops the build here"
)]
const fn command_key(kind: EditorCommandKind) -> MessageKey {
    use EditorCommandKind as K;
    use MessageKey as M;
    match kind {
        K::InsertText
        | K::ReplaceRange
        | K::SplitParagraph
        | K::InsertTabCharacter
        | K::ImePreedit
        | K::ImeCommit => M::EditorStepsTyping,
        K::DeleteBackward
        | K::DeleteForward
        | K::DeleteWordBackward
        | K::DeleteWordForward
        | K::DeleteSelection => M::CommonDelete,
        K::InsertLineBreak => M::EditorCmdLineBreak,
        K::InsertPageBreak => M::EditorCmdPageBreak,
        K::InsertColumnBreak => M::EditorCmdColumnBreak,
        K::InsertHorizontalLine => M::EditorCmdHorizontalLine,
        K::InsertTable => M::EditorStepsInsertTable,
        K::InsertImage => M::EditorStepsInsertPicture,
        K::EditTable => M::EditorCmdTable,
        K::ToggleHeaderRows => M::EditorStepsHeadings,
        K::ResizeTableColumn => M::EditorDialogTablePropertiesColumnWidth,
        K::ResizeTableRow => M::EditorDialogTablePropertiesRowHeight,
        K::SetCellSize => M::EditorCmdTableProperties,
        K::SetCellBorders | K::ApplyBorderPen => M::EditorMenuBorders,
        K::InsertTab | K::IncreaseIndent => M::EditorCmdIncreaseIndent,
        K::OutdentTab | K::DecreaseIndent => M::EditorCmdDecreaseIndent,
        K::InsertHeader => M::EditorCmdHeader,
        K::InsertFooter => M::EditorCmdFooter,
        K::RemoveHeader => M::EditorStoryRemoveHeader,
        K::RemoveFooter => M::EditorStoryRemoveFooter,
        K::SetOwnFirstPage => M::EditorStoryDifferentFirstPage,
        K::SetEvenAndOddHeaders => M::EditorStoryDifferentOddEven,
        K::InsertFootnote => M::EditorCmdFootnote,
        K::InsertEndnote => M::EditorCmdEndnote,
        K::Cut | K::CopyObject => M::CommonCut,
        K::Paste => M::CommonPaste,
        K::PasteTextOnly => M::EditorCmdPasteWithoutFormatting,
        K::PasteMerged => M::EditorPasteMerge,
        K::SetPasteFormat => M::EditorPasteOptions,
        K::MoveSelection => M::EditorStepsMoveText,
        K::EditObject | K::EditObjects => M::EditorStepsMoveObject,
        K::GroupObjects => M::EditorObjectGroup,
        K::InsertShape => M::EditorStepsInsertShape,
        K::InsertCaption => M::EditorDialogCaptionTitle,
        K::ToggleBold => M::EditorCmdBold,
        K::ToggleItalic => M::EditorCmdItalic,
        K::ToggleUnderline => M::EditorCmdUnderline,
        K::ToggleStrikethrough => M::EditorCmdStrikethrough,
        K::ToggleSuperscript => M::EditorCmdSuperscript,
        K::ToggleSubscript => M::EditorCmdSubscript,
        K::SetFontFamily => M::EditorToolbarFont,
        K::SetFontSize => M::EditorToolbarFontSize,
        K::GrowFont | K::GrowFontOnePoint => M::EditorCmdIncreaseFontSize,
        K::ShrinkFont | K::ShrinkFontOnePoint => M::EditorCmdDecreaseFontSize,
        K::SetTextColor => M::EditorToolbarTextColor,
        K::SetHighlight => M::EditorToolbarHighlightColor,
        K::ChangeFont => M::EditorDialogFontTitle,
        K::ChangeParagraph => M::EditorDialogParagraphTitle,
        K::ResetCharacterFormatting | K::ResetParagraphFormatting | K::ClearFormatting => {
            M::EditorCmdClearFormatting
        }
        K::PasteFormatting => M::EditorCmdPasteFormatting,
        K::ApplyStyle => M::EditorToolbarStyles,
        K::Align => M::EditorToolbarAlign,
        K::SetIndents => M::EditorReviewFormatIndentation,
        K::SetLineSpacing
        | K::SetCustomSpacing
        | K::SetParagraphSpacing
        | K::ToggleSpaceBefore
        | K::ToggleSpaceAfter
        | K::TogglePagination => M::EditorMenuLineSpacing,
        K::ToggleBulletedList | K::ApplyBullets => M::EditorCmdBulletedList,
        K::ToggleNumberedList | K::ApplyNumbering => M::EditorCmdNumberedList,
        K::AddTabStop | K::MoveTabStop | K::RemoveTabStop => M::EditorRulerTabStop,
        K::InsertOrEditLink | K::ApplyLink => M::EditorLinkInsert,
        K::RemoveLink => M::EditorLinkRemove,
        K::SetPageSetup | K::SetMargins => M::EditorCmdPageSetup,
        K::SetColumns => M::EditorMenuColumns,
        K::ReplaceCurrent => M::CommonReplace,
        K::ReplaceAll => M::EditorFindReplaceAll,
        K::AcceptChange => M::EditorStepsAcceptChange,
        K::RejectChange => M::EditorStepsRejectChange,
        K::AcceptAllChanges => M::ViewerReviewAcceptAll,
        K::RejectAllChanges => M::ViewerReviewRejectAll,
        K::ReplyToChange | K::ReplyToComment => M::EditorReviewReply,
        K::AddComment => M::EditorCmdNewComment,
        K::ResolveComment => M::EditorReviewResolve,
        K::DeleteComment => M::EditorStepsDeleteComment,
        K::Undo
        | K::Redo
        | K::UndoSteps
        | K::RedoSteps
        | K::SaveNow
        | K::SelectAll
        | K::SetSelection
        | K::SetSelections
        | K::EnterStory
        | K::LeaveStory
        | K::ImeCancel
        | K::Copy
        | K::TogglePasteOptions
        | K::ChangeSelectedObject
        | K::OpenAltText
        | K::OpenObjectLayout
        | K::OpenInsertCaption
        | K::CopyFormatting
        | K::TogglePaintFormat
        | K::LockPaintFormat
        | K::CancelPaintFormat
        | K::CopyLink
        | K::SetFindQuery
        | K::FindNext
        | K::FindPrevious
        | K::CloseFind
        | K::SetEditingMode
        | K::SetMarkupDisplay
        | K::SetHeadingCollapsed
        | K::SetAllHeadingsCollapsed
        | K::OpenCommentDraft
        | K::ToggleRuler
        | K::ToggleFormattingMarks
        | K::ToggleWhiteSpace
        | K::ToggleCompactChrome
        | K::ToggleWordCountPill
        | K::ToggleOvertype
        | K::ToggleReviewPanel
        | K::SetReviewPanel
        | K::SetZoom
        | K::ZoomIn
        | K::ZoomOut
        | K::GoToPage
        | K::SetTheme
        | K::SetMeasurementUnit
        | K::SetBorderPenStyle
        | K::SetBorderPenWidth
        | K::SetBorderPenColor
        | K::FocusTitle
        | K::OpenPageSetup
        | K::OpenFind
        | K::OpenReplace
        | K::OpenLinkPopover
        | K::OpenInsertTable
        | K::OpenTableProperties
        | K::OpenSplitCells
        | K::OpenDeleteCells
        | K::OpenTextDirection
        | K::OpenInsertImage
        | K::OpenIndentation
        | K::OpenSpacing
        | K::OpenFont
        | K::OpenParagraph
        | K::OpenWordCount
        | K::OpenMenuSearch
        | K::OpenShortcuts
        | K::CloseDialog => M::EditorStepsOther,
    }
}

impl EditorShell {
    /// Fills the list with the steps of `of`, before it opens.
    pub(super) fn fill_step_list(&self, of: StepsOf, cx: &mut Context<Self>) {
        let steps = (self.target.steps)(of, cx);
        self.step_list
            .update(cx, |list, cx| list.show(of, steps, cx));
    }

    /// Opens the list of the steps of `of`, as a click on its arrow does; not while there is no
    /// step, nor in Viewing.
    pub fn open_step_list(&mut self, of: StepsOf, cx: &mut Context<Self>) {
        let on = enabled(&Command::Editor(of.command(1)), &self.state(cx));
        if on {
            self.fill_step_list(of, cx);
            self.show_step_list(of, cx);
        }
    }

    /// How many steps the open list of Undo or Redo marks, and of how many; none while no list
    /// is open.
    #[must_use]
    pub fn marked_steps(&self, cx: &App) -> Option<(usize, usize)> {
        self.step_list_open().then(|| {
            let list = self.step_list.read(cx);
            (list.marked, list.steps.len())
        })
    }

    pub(super) const fn step_list(&self) -> &Entity<StepList> {
        &self.step_list
    }
}
