//! The editor's input: the pointer on the pages, the wheel's scroll and zoom gesture, the editing
//! keys, the editor page menu that a right click opens, the platform's text input with the
//! input method's composition (`EntityInputHandler`), and the pictures that Insert > Image, a
//! paste and a drop bring (`pictures`).
//!
//! The pointer's raw events go to the viewer core, which counts quick clicks, selects by
//! character, word or paragraph, extends with Shift and scrolls while a press drags near an edge.
//! The caret keys move the core's caret, and the editing keys run the edit session's commands at
//! its selection. Typed text goes to the session at its selection, in whichever story it lies.
//!
//! The platform's text input counts in UTF-16 offsets of one text, the platform text: the
//! session's body text ([`crate::doc::DocSession::flat_text`]). The input method's composition
//! stands in it as text of the document's current version, which the pages show and the caret
//! stands in at its cursor; its commit makes one undo step with it, and its cancel takes it back.
//! A press of the pointer commits it first, as Word does when the caret moves during a
//! composition. The boxes of the platform's ranges, such as the place of the input method's
//! candidate window, come from the viewer core.

use std::ops::Range;
use std::time::Duration;

use f_office_docs::{
    CaretMove, Down, Handled, PointerEvent, PointerKind, Rect, TextPlace, TextRange,
};
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent,
    TouchPhase, UTF16Selection, Window,
};

use crate::chrome::TableCommands;
use crate::chrome::browser_keys::KeyHost;
use crate::chrome::command::{BORDER_ITEMS, Command, border_command, border_item_message};
use crate::chrome::command_table::RunCommand;
use crate::clipboard::{self, PasteKind};
use crate::contract::{
    CellBorderSides, ChangeScope, EditRange, EditingMode, EditorCommand, Fragment, HitKind,
    HostAction, ObjectAction, ObjectKind, ObjectOrder, ObjectProperties, ObjectWrap, PictureStyle,
    StoryKey, TableEdit, TablePart, TrackedChange, TrackedChangeKind, UiDialog,
};
use crate::flat_text::{FlatText, utf8_of_utf16};
use crate::i18n::{MessageKey, t};
use crate::view::{CorePress, EditorView};
use crate::viewport::paint::{viewport_point, window_bounds};
use crate::viewport::{GESTURE_PAUSE_MS, SCROLL_SETTLE_MS};

mod pictures;
mod stories;

/// The pause between two moves that a held press sends to the viewer core, about one frame at
/// 60 Hz, so that a press held still near the viewport's edge scrolls on.
const PRESS_FRAME: Duration = Duration::from_millis(16);

/// The input ledger's name of the platform's replacement of a range of the text, which is no
/// editor command.
const REPLACE_TEXT: &str = "ReplaceText";

/// The inserts of the Insert menu of a table.
const TABLE_INSERTS: [TableEdit; 4] = [
    TableEdit::InsertRowAbove,
    TableEdit::InsertRowBelow,
    TableEdit::InsertColumnLeft,
    TableEdit::InsertColumnRight,
];

/// The choices of the AutoFit menu of a table.
const TABLE_FITS: [TableEdit; 3] = [
    TableEdit::AutoFitContents,
    TableEdit::AutoFitWindow,
    TableEdit::FixedColumnWidth,
];

/// The table edit that an item of the Insert menu or the AutoFit menu of a table runs; none for
/// another item.
const fn submenu_table_edit(item: &PageMenuItem) -> Option<TableEdit> {
    Some(match item {
        PageMenuItem::InsertRowAbove => TableEdit::InsertRowAbove,
        PageMenuItem::InsertRowBelow => TableEdit::InsertRowBelow,
        PageMenuItem::InsertColumnLeft => TableEdit::InsertColumnLeft,
        PageMenuItem::InsertColumnRight => TableEdit::InsertColumnRight,
        PageMenuItem::AutoFitContents => TableEdit::AutoFitContents,
        PageMenuItem::AutoFitWindow => TableEdit::AutoFitWindow,
        PageMenuItem::FixedColumnWidth => TableEdit::FixedColumnWidth,
        _ => return None,
    })
}

/// An item of the editor page menu, the context menu of the pages that a right click opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageMenuItem {
    /// Cuts the selection to the clipboard.
    Cut,
    /// Copies the selection to the clipboard.
    Copy,
    /// Pastes the clipboard with its formatting.
    Paste,
    /// Pastes the clipboard's plain text, with the formatting at the selection.
    PasteWithoutFormatting,
    /// Deletes the selection.
    Delete,
    /// Opens Word's Font dialog for the text that the selection formats.
    Font,
    /// Opens Word's Paragraph dialog for the selected paragraphs.
    Paragraph,
    /// Opens the link popover to link the selection or the word at the caret.
    InsertLink,
    /// Hands the host the address of the link at the caret to open.
    OpenLink(String),
    /// Copies the address of the link at the caret to the clipboard.
    CopyLink,
    /// Opens the link popover on the link at the caret.
    EditLink,
    /// Takes the link at the caret away and keeps its text.
    RemoveLink,
    /// The inserts of rows and columns of the table, in a menu of their own, as Word's Insert.
    InsertMenu,
    /// Inserts rows above the selection's rows of the table.
    InsertRowAbove,
    /// Inserts rows below the selection's rows of the table.
    InsertRowBelow,
    /// Inserts columns left of the selection's columns of the table.
    InsertColumnLeft,
    /// Inserts columns right of the selection's columns of the table.
    InsertColumnRight,
    /// Deletes the selection's rows of the table.
    DeleteRow,
    /// Deletes the selection's columns of the table.
    DeleteColumn,
    /// Deletes the table.
    DeleteTable,
    /// Opens the Delete cells dialog of the selected cells, as Word's Delete Cells.
    DeleteCells,
    /// Opens the Split cells dialog of the selected cells, as Word's Split Cells.
    SplitCells,
    /// Opens the Text direction dialog of the selected cells, as Word's Text Direction.
    TextDirection,
    /// Merges the selected cells of the table into one.
    MergeCells,
    /// Gives the selected rows of the table, or all its rows, one height between them.
    DistributeRows,
    /// Gives the selected columns of the table, or all its columns, one width between them.
    DistributeColumns,
    /// The AutoFit choices of the table, in a menu of their own.
    AutoFitMenu,
    /// Fits the table's columns to their contents.
    AutoFitContents,
    /// Makes the table as wide as the space between the margins.
    AutoFitWindow,
    /// Keeps the widths of the table's columns.
    FixedColumnWidth,
    /// The borders of the selected cells, in a menu of their own.
    BordersMenu,
    /// Sets the borders of the selected cells: the sides of the item of the Borders menu, or
    /// for none the Borders and Shading dialog.
    Border(Option<CellBorderSides>),
    /// Opens the Table properties dialog of the selection's cells.
    TableProperties,
    /// Clears the character formatting of the selection.
    ClearFormatting,
    /// Pastes the clipboard in the look of the text around the caret.
    MergeFormatting,
    /// Opens a card for a new comment on the selection.
    NewComment,
    /// Accepts the tracked change here.
    AcceptChange(TrackedChangeKind),
    /// Rejects the tracked change here.
    RejectChange(TrackedChangeKind),
    /// Picks a file whose picture takes the selected picture's place.
    ChangePicture,
    /// Moves the selected object in the order of the drawings that lie over each other.
    Order(ObjectOrder),
    /// Sets how the text flows around the selected object.
    Wrap(ObjectWrap),
    /// Lets the selected object move with its text, or for `false` fixes its place on the page.
    MoveWithText(bool),
    /// Opens the dialog of the text that describes the selected object.
    EditAltText,
    /// Starts or ends the crop mode of the selected picture.
    Crop,
    /// Saves the file of the selected picture.
    SavePicture,
    /// The items that group the selected objects, in a menu of their own.
    GroupMenu,
    /// Puts the selected objects into one group.
    Group,
    /// Takes the selected group apart.
    Ungroup,
    /// The styles of the selected picture, in a menu of their own.
    PictureStyleMenu,
    /// Gives the selected picture a style, or for none takes it away.
    PictureStyle(Option<PictureStyle>),
    /// Starts or ends the edit of the outline that the text follows around the selected object.
    EditWrapPoints,
    /// Opens the Layout dialog of the selected object.
    MoreLayoutOptions,
    /// Opens the dialog of a new caption of the selected object or table.
    InsertCaption,
    /// The items that bring the selected object forward, in a menu of their own.
    BringMenu,
    /// The items that send the selected object back, in a menu of their own.
    SendMenu,
    /// The wraps of the selected object, in a menu of their own.
    WrapMenu,
    /// Puts the caret back after the reference of the footnote that holds it, as Word's Go to
    /// Footnote does in a footnote.
    GoToFootnote,
    /// Puts the caret back after the reference of the endnote that holds it.
    GoToEndnote,
    /// The items that expand and collapse headings, in a menu of their own.
    HeadingMenu,
    /// Collapses the heading at the selection, or for `false` expands it.
    CollapseHeading(bool),
    /// Collapses every heading, or for `false` expands them.
    CollapseAllHeadings(bool),
}

impl PageMenuItem {
    /// The item's name in the menu, as the link chip, Google Docs and Word name them.
    const fn message(&self) -> MessageKey {
        match self {
            Self::Cut => MessageKey::CommonCut,
            Self::Copy => MessageKey::CommonCopy,
            Self::Paste => MessageKey::CommonPaste,
            Self::MergeFormatting => MessageKey::EditorPasteMerge,
            Self::PasteWithoutFormatting => MessageKey::EditorCmdPasteWithoutFormatting,
            Self::Delete => MessageKey::CommonDelete,
            Self::Font => MessageKey::EditorCmdFontDialog,
            Self::Paragraph => MessageKey::EditorCmdParagraphDialog,
            Self::InsertLink => MessageKey::EditorLinkInsert,
            Self::OpenLink(_) => MessageKey::CommonOpenLink,
            Self::CopyLink => MessageKey::CommonCopyLink,
            Self::EditLink => MessageKey::EditorLinkEdit,
            Self::RemoveLink => MessageKey::EditorLinkRemove,
            Self::InsertMenu => MessageKey::CommonInsert,
            Self::InsertRowAbove => MessageKey::EditorCmdInsertRowAbove,
            Self::InsertRowBelow => MessageKey::EditorCmdInsertRowBelow,
            Self::InsertColumnLeft => MessageKey::EditorCmdInsertColumnLeft,
            Self::InsertColumnRight => MessageKey::EditorCmdInsertColumnRight,
            Self::DeleteRow => MessageKey::EditorCmdDeleteRow,
            Self::DeleteColumn => MessageKey::EditorCmdDeleteColumn,
            Self::DeleteTable => MessageKey::EditorCmdDeleteTable,
            Self::DeleteCells => MessageKey::EditorCmdDeleteCellsDialog,
            Self::SplitCells => MessageKey::EditorCmdSplitCellsDialog,
            Self::TextDirection => MessageKey::EditorCmdTextDirectionDialog,
            Self::MergeCells => MessageKey::EditorCmdMergeCells,
            Self::DistributeRows => MessageKey::EditorCmdDistributeRows,
            Self::DistributeColumns => MessageKey::EditorCmdDistributeColumns,
            Self::AutoFitMenu => MessageKey::EditorCmdAutoFit,
            Self::AutoFitContents => MessageKey::EditorCmdAutoFitContents,
            Self::AutoFitWindow => MessageKey::EditorCmdAutoFitWindow,
            Self::FixedColumnWidth => MessageKey::EditorCmdFixedColumnWidth,
            Self::BordersMenu => MessageKey::EditorMenuBorders,
            Self::Border(item) => border_item_message(*item),
            Self::TableProperties => MessageKey::EditorCmdTablePropertiesDialog,
            Self::ClearFormatting => MessageKey::EditorCmdClearFormatting,
            Self::NewComment => MessageKey::EditorCmdNewComment,
            Self::AcceptChange(TrackedChangeKind::Insertion) => {
                MessageKey::EditorReviewAcceptInsertion
            }
            Self::AcceptChange(TrackedChangeKind::Deletion) => {
                MessageKey::EditorReviewAcceptDeletion
            }
            Self::AcceptChange(_) => MessageKey::EditorReviewAccept,
            Self::RejectChange(TrackedChangeKind::Insertion) => {
                MessageKey::EditorReviewRejectInsertion
            }
            Self::RejectChange(TrackedChangeKind::Deletion) => {
                MessageKey::EditorReviewRejectDeletion
            }
            Self::RejectChange(_) => MessageKey::EditorReviewReject,
            Self::ChangePicture => MessageKey::EditorObjectChangePicture,
            Self::Order(ObjectOrder::Forward) => MessageKey::EditorObjectBringForward,
            Self::Order(ObjectOrder::Backward) => MessageKey::EditorObjectSendBackward,
            Self::Order(ObjectOrder::Back) | Self::SendMenu => MessageKey::EditorObjectSendToBack,
            Self::Order(_) | Self::BringMenu => MessageKey::EditorObjectBringToFront,
            Self::Wrap(wrap) => crate::chrome::wrap_face(*wrap).0,
            Self::WrapMenu => MessageKey::EditorObjectWrapText,
            Self::MoveWithText(true) => MessageKey::EditorObjectMoveWithText,
            Self::MoveWithText(false) => MessageKey::EditorObjectFixPosition,
            Self::EditAltText => MessageKey::EditorObjectEditAltText,
            Self::Crop => MessageKey::EditorObjectCrop,
            Self::SavePicture => MessageKey::EditorObjectSavePicture,
            Self::GroupMenu | Self::Group => MessageKey::EditorObjectGroup,
            Self::Ungroup => MessageKey::EditorObjectUngroup,
            Self::PictureStyleMenu => MessageKey::EditorObjectPictureStyles,
            Self::PictureStyle(style) => crate::chrome::command::picture_style_face(*style).1,
            Self::EditWrapPoints => MessageKey::EditorObjectEditWrapPoints,
            Self::MoreLayoutOptions => MessageKey::EditorObjectMoreLayoutOptions,
            Self::InsertCaption => MessageKey::EditorCmdInsertCaption,
            Self::GoToFootnote => MessageKey::EditorStoryGoToFootnote,
            Self::GoToEndnote => MessageKey::EditorStoryGoToEndnote,
            Self::HeadingMenu => MessageKey::EditorHeadingExpandCollapse,
            Self::CollapseHeading(true) => MessageKey::EditorHeadingCollapse,
            Self::CollapseHeading(false) => MessageKey::EditorHeadingExpand,
            Self::CollapseAllHeadings(true) => MessageKey::EditorHeadingCollapseAll,
            Self::CollapseAllHeadings(false) => MessageKey::EditorHeadingExpandAll,
        }
    }

    /// The item's English name in the menu.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        self.message().english()
    }

    /// The item's localized name in the context menu.
    #[must_use]
    pub fn localized_label(&self, cx: &gpui::App) -> gpui::SharedString {
        t(cx, self.message())
    }

    /// The items of the menu that this item opens, in their groups; none for an item that runs
    /// a command.
    #[must_use]
    pub fn submenu(&self) -> Option<Vec<Vec<Self>>> {
        Some(match self {
            Self::BringMenu => vec![vec![
                Self::Order(ObjectOrder::Front),
                Self::Order(ObjectOrder::Forward),
            ]],
            Self::SendMenu => vec![vec![
                Self::Order(ObjectOrder::Back),
                Self::Order(ObjectOrder::Backward),
            ]],
            Self::WrapMenu => vec![
                vec![Self::Wrap(ObjectWrap::InLine)],
                vec![
                    Self::Wrap(ObjectWrap::Square),
                    Self::Wrap(ObjectWrap::Tight),
                    Self::Wrap(ObjectWrap::Through),
                    Self::Wrap(ObjectWrap::TopAndBottom),
                ],
                vec![
                    Self::Wrap(ObjectWrap::Behind),
                    Self::Wrap(ObjectWrap::InFront),
                ],
                vec![Self::EditWrapPoints],
                vec![Self::MoveWithText(true), Self::MoveWithText(false)],
                vec![Self::MoreLayoutOptions],
            ],
            Self::GroupMenu => vec![vec![Self::Group, Self::Ungroup]],
            Self::PictureStyleMenu => vec![
                vec![Self::PictureStyle(None)],
                PictureStyle::ALL
                    .map(|style| Self::PictureStyle(Some(style)))
                    .to_vec(),
            ],
            Self::HeadingMenu => vec![vec![
                Self::CollapseHeading(false),
                Self::CollapseHeading(true),
                Self::CollapseAllHeadings(false),
                Self::CollapseAllHeadings(true),
            ]],
            Self::InsertMenu => vec![vec![
                Self::InsertColumnLeft,
                Self::InsertColumnRight,
                Self::InsertRowAbove,
                Self::InsertRowBelow,
            ]],
            Self::AutoFitMenu => vec![vec![
                Self::AutoFitContents,
                Self::AutoFitWindow,
                Self::FixedColumnWidth,
            ]],
            Self::BordersMenu => BORDER_ITEMS
                .iter()
                .map(|group| group.iter().map(|item| Self::Border(*item)).collect())
                .collect(),
            _ => return None,
        })
    }

    /// The paste that the item makes, for the three items that the menu shows as the icons of
    /// its row Paste options; none for any other item.
    #[must_use]
    pub const fn paste_kind(&self) -> Option<PasteKind> {
        match self {
            Self::Paste => Some(PasteKind::Formatted),
            Self::MergeFormatting => Some(PasteKind::Merged),
            Self::PasteWithoutFormatting => Some(PasteKind::TextOnly),
            _ => None,
        }
    }

    /// The primary shortcut shown beside the item in the context menu, in GPUI notation.
    #[must_use]
    pub const fn shortcut(&self) -> Option<&'static str> {
        match self {
            Self::Cut => Some("secondary-x"),
            Self::Copy => Some("secondary-c"),
            Self::Paste => Some("secondary-v"),
            Self::PasteWithoutFormatting => Some("secondary-shift-v"),
            Self::InsertLink | Self::EditLink => Some("secondary-k"),
            Self::ClearFormatting => Some("secondary-\\"),
            _ => None,
        }
    }
}

/// One keyboard shortcut handled directly by [`EditorView`] (navigation, word deletion, context
/// menu) so the Keyboard shortcuts dialog and tests read the same metadata as [`editing_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputShortcut {
    /// Section heading in the Keyboard shortcuts dialog.
    pub section: &'static str,
    /// Human-readable description of the shortcut.
    pub label: &'static str,
    /// Keystrokes on Windows and Linux in GPUI notation.
    pub win_keys: &'static [&'static str],
    /// Keystrokes on macOS in GPUI notation.
    pub mac_keys: &'static [&'static str],
}

impl InputShortcut {
    /// The keystrokes active on `host`.
    #[must_use]
    pub const fn keys(&self, is_mac: bool) -> &'static [&'static str] {
        if is_mac { self.mac_keys } else { self.win_keys }
    }
}

/// Editing and navigation shortcuts handled directly by [`EditorView::on_key_down`].
pub const INPUT_SHORTCUTS: &[InputShortcut] = &[
    InputShortcut {
        section: "Navigation",
        label: "Move by word",
        win_keys: &["ctrl-left", "ctrl-right"],
        mac_keys: &["alt-left", "alt-right"],
    },
    InputShortcut {
        section: "Navigation",
        label: "Move to line start or end",
        win_keys: &["home", "end"],
        mac_keys: &["cmd-left", "cmd-right"],
    },
    InputShortcut {
        section: "Navigation",
        label: "Move by paragraph",
        win_keys: &["ctrl-up", "ctrl-down"],
        mac_keys: &["alt-up", "alt-down"],
    },
    InputShortcut {
        section: "Navigation",
        label: "Move to document start or end",
        win_keys: &["ctrl-home", "ctrl-end"],
        mac_keys: &["cmd-up", "cmd-down"],
    },
    InputShortcut {
        section: "Navigation",
        label: "Page up or down",
        win_keys: &["pageup", "pagedown"],
        mac_keys: &["pageup", "pagedown"],
    },
    InputShortcut {
        section: "Editing",
        label: "Delete previous word",
        win_keys: &["ctrl-backspace"],
        mac_keys: &["alt-backspace"],
    },
    InputShortcut {
        section: "Editing",
        label: "Delete next word",
        win_keys: &["ctrl-delete"],
        mac_keys: &["alt-delete"],
    },
    InputShortcut {
        section: "Editing",
        label: "Delete to line start",
        win_keys: &[],
        mac_keys: &["cmd-backspace"],
    },
    InputShortcut {
        section: "Editing",
        label: "Open context menu",
        win_keys: &["shift-f10"],
        mac_keys: &[],
    },
];

/// What an editing key does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Moves the caret by a unit of the text, or with `extend` the focus of the selection.
    Move {
        /// The unit and the direction.
        motion: CaretMove,
        /// Whether Shift extends the selection.
        extend: bool,
    },
    /// Runs a command of the edit session at its selection.
    Edit(EditorCommand),
    /// Deletes from the caret to the start of the visual line (macOS Cmd+Backspace).
    DeleteToLineStart,
    /// Pastes the clipboard's formats at the session's selection.
    Paste(PasteKind),
    /// Opens the page context menu at the caret (Shift+F10).
    OpenContextMenu,
}

/// The action of `keystroke` among the editing keys, following Google Docs and platform conventions
/// for Windows/Linux (`is_mac = false`) and macOS (`is_mac = true`).
#[must_use]
pub fn editing_key(keystroke: &Keystroke, is_mac: bool) -> Option<KeyAction> {
    let modifiers = &keystroke.modifiers;
    if modifiers.function {
        return None;
    }
    if is_mac {
        editing_key_mac(keystroke)
    } else {
        editing_key_win(keystroke)
    }
}

const fn edit_action(command: EditorCommand) -> Option<KeyAction> {
    Some(KeyAction::Edit(command))
}

fn editing_key_win(keystroke: &Keystroke) -> Option<KeyAction> {
    let modifiers = &keystroke.modifiers;
    if modifiers.alt || modifiers.platform {
        return None;
    }
    let (ctrl, shift) = (modifiers.control, modifiers.shift);
    let caret = |plain, with_ctrl| {
        Some(KeyAction::Move {
            motion: if ctrl { with_ctrl } else { plain },
            extend: shift,
        })
    };
    match keystroke.key.as_str() {
        "left" => caret(CaretMove::GraphemeLeft, CaretMove::WordLeft),
        "right" => caret(CaretMove::GraphemeRight, CaretMove::WordRight),
        "up" => caret(CaretMove::LineUp, CaretMove::ParagraphUp),
        "down" => caret(CaretMove::LineDown, CaretMove::ParagraphDown),
        "home" => caret(CaretMove::LineStart, CaretMove::StoryStart),
        "end" => caret(CaretMove::LineEnd, CaretMove::StoryEnd),
        "pageup" if !ctrl => Some(KeyAction::Move {
            motion: CaretMove::PageUp,
            extend: shift,
        }),
        "pagedown" if !ctrl => Some(KeyAction::Move {
            motion: CaretMove::PageDown,
            extend: shift,
        }),
        "f10" if shift && !ctrl => Some(KeyAction::OpenContextMenu),
        "backspace" if !shift => edit_action(if ctrl {
            EditorCommand::DeleteWordBackward
        } else {
            EditorCommand::DeleteBackward
        }),
        "delete" if !shift => edit_action(if ctrl {
            EditorCommand::DeleteWordForward
        } else {
            EditorCommand::DeleteForward
        }),
        "enter" => match (ctrl, shift) {
            (false, false) => edit_action(EditorCommand::SplitParagraph),
            (false, true) => edit_action(EditorCommand::InsertLineBreak),
            (true, false) => edit_action(EditorCommand::InsertPageBreak),
            (true, true) => edit_action(EditorCommand::InsertColumnBreak),
        },
        "tab" => match (ctrl, shift) {
            (false, false) => edit_action(EditorCommand::InsertTab),
            (false, true) => edit_action(EditorCommand::OutdentTab),
            (true, false) => edit_action(EditorCommand::InsertTabCharacter),
            (true, true) => None,
        },
        "v" if ctrl => Some(KeyAction::Paste(if shift {
            PasteKind::TextOnly
        } else {
            PasteKind::Formatted
        })),
        "insert" if shift && !ctrl => Some(KeyAction::Paste(PasteKind::Formatted)),
        _ => None,
    }
}

fn editing_key_mac(keystroke: &Keystroke) -> Option<KeyAction> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || (modifiers.alt && modifiers.platform) {
        return None;
    }
    let (alt, cmd, shift) = (modifiers.alt, modifiers.platform, modifiers.shift);
    let move_caret = |motion| {
        Some(KeyAction::Move {
            motion,
            extend: shift,
        })
    };
    match keystroke.key.as_str() {
        "left" if cmd => move_caret(CaretMove::LineStart),
        "right" if cmd => move_caret(CaretMove::LineEnd),
        "left" if alt => move_caret(CaretMove::WordLeft),
        "right" if alt => move_caret(CaretMove::WordRight),
        "left" => move_caret(CaretMove::GraphemeLeft),
        "right" => move_caret(CaretMove::GraphemeRight),
        "up" if cmd => move_caret(CaretMove::StoryStart),
        "down" if cmd => move_caret(CaretMove::StoryEnd),
        "up" if alt => move_caret(CaretMove::ParagraphUp),
        "down" if alt => move_caret(CaretMove::ParagraphDown),
        "up" => move_caret(CaretMove::LineUp),
        "down" => move_caret(CaretMove::LineDown),
        "home" if !alt => move_caret(if cmd {
            CaretMove::StoryStart
        } else {
            CaretMove::LineStart
        }),
        "end" if !alt => move_caret(if cmd {
            CaretMove::StoryEnd
        } else {
            CaretMove::LineEnd
        }),
        "pageup" if !alt && !cmd => move_caret(CaretMove::PageUp),
        "pagedown" if !alt && !cmd => move_caret(CaretMove::PageDown),
        "backspace" if !shift && cmd => Some(KeyAction::DeleteToLineStart),
        "backspace" if !shift && alt => edit_action(EditorCommand::DeleteWordBackward),
        "backspace" if !shift => edit_action(EditorCommand::DeleteBackward),
        "delete" if !shift && !cmd && alt => edit_action(EditorCommand::DeleteWordForward),
        "delete" if !shift && !cmd => edit_action(EditorCommand::DeleteForward),
        "enter" if !alt => match (cmd, shift) {
            (false, false) => edit_action(EditorCommand::SplitParagraph),
            (false, true) => edit_action(EditorCommand::InsertLineBreak),
            (true, false) => edit_action(EditorCommand::InsertPageBreak),
            (true, true) => edit_action(EditorCommand::InsertColumnBreak),
        },
        "tab" if !cmd => match (alt, shift) {
            (false, false) => edit_action(EditorCommand::InsertTab),
            (false, true) => edit_action(EditorCommand::OutdentTab),
            (true, false) => edit_action(EditorCommand::InsertTabCharacter),
            (true, true) => None,
        },
        "v" if cmd => Some(KeyAction::Paste(if shift {
            PasteKind::TextOnly
        } else {
            PasteKind::Formatted
        })),
        _ => None,
    }
}

/// The text that the platform's text input reads and edits: the session's body text, which
/// holds the input method's composition while one is active. Its offsets are UTF-8 bytes; the
/// platform counts UTF-16 code units of the same text.
pub(crate) struct PlatformText<'a> {
    text: &'a FlatText,
    composition: Option<Composed>,
}

/// Where the input method's composition lies in the platform text.
struct Composed {
    /// The byte range of the composed text.
    marked: Range<usize>,
    /// The input method's cursor, a byte offset inside `marked`.
    cursor: usize,
}

impl PlatformText<'_> {
    /// The byte range of the composed text, while the input method composes in the body.
    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|composed| composed.marked.clone())
    }

    /// The byte offset of the UTF-16 offset `utf16`, or the text's end.
    fn utf8(&self, utf16: usize) -> usize {
        self.text.utf8(utf16)
    }

    /// The UTF-16 offset of the byte offset `utf8`, at the start of the character that holds it.
    fn utf16(&self, utf8: usize) -> usize {
        self.text.utf16(utf8)
    }

    /// The ordered byte range of the UTF-16 range `range`.
    fn utf8_range(&self, range: Range<usize>) -> Range<usize> {
        let (start, end) = (self.utf8(range.start), self.utf8(range.end));
        start.min(end)..start.max(end)
    }

    /// The UTF-16 range of the byte range `range`.
    fn utf16_range(&self, range: Range<usize>) -> Range<usize> {
        self.utf16(range.start)..self.utf16(range.end)
    }
}

impl EditorView {
    /// Whether the input method composes now.
    pub(crate) fn composing(&self) -> bool {
        self.doc.session().ime_composition().is_some()
    }

    /// The platform text now.
    pub(crate) fn platform_text(&self) -> PlatformText<'_> {
        let composition = self.doc.session().ime_composition().map(|composition| {
            let range = composition.range;
            let start = self.doc.input_offset(range.start);
            let end = self.doc.input_offset(range.end).max(start);
            let length = end - start;
            let cursor = composition.cursor_utf8.unwrap_or(length).min(length);
            Composed {
                marked: start..end,
                cursor: start + cursor,
            }
        });
        PlatformText {
            text: self.doc.input_text(),
            composition,
        }
    }

    /// The viewer core's place in the pages' text of the byte offset `offset` of the platform
    /// text.
    fn place_of_offset(&self, offset: usize) -> Option<TextPlace> {
        let position = self.doc.input_position(offset)?;
        self.doc.text_place_of(position)
    }

    /// The byte offset in the platform text of `place`, a place of the viewer core in the
    /// pages' text.
    fn offset_of_place(&self, place: TextPlace) -> Option<usize> {
        let position = self.doc.edit_position_of(place)?;
        Some(self.doc.input_offset(position))
    }

    /// The place in the platform text, a UTF-8 byte offset, under the window point `at`, by the
    /// viewer core's hit test.
    #[must_use]
    pub fn hit_test_window_point(&self, at: Point<Pixels>) -> Option<usize> {
        let origin = self.canvas_bounds().origin;
        let place = self.viewport.text_place_at(viewport_point(origin, at))?;
        self.offset_of_place(place)
    }

    /// The boxes in the viewport, from the viewer core, of the byte range `range` of the platform
    /// text on the pages near the viewport; for an empty range, the caret's box.
    fn text_boxes(&self, range: Range<usize>) -> Vec<Rect> {
        if range.start >= range.end {
            return self.viewport.focus_box().into_iter().collect();
        }
        let range = self
            .place_of_offset(range.start)
            .zip(self.place_of_offset(range.end))
            .and_then(|(start, end)| TextRange::between(start, end));
        range.map_or_else(Vec::new, |range| self.viewport.range_boxes(range))
    }

    /// Commits the input method's composition as it stands, as a press of the pointer or a
    /// selection that the platform sets does, and tells the platform that the text changed.
    fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self
            .doc
            .session()
            .ime_composition()
            .map(|composition| composition.text.clone())
        else {
            return;
        };
        if self.run_command(EditorCommand::ImeCommit(text), cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    /// Sends a press of the main button to the viewer core, which selects at once for a double
    /// or a triple click or with Shift, and else once the press drags. Ctrl+click (Cmd+click on
    /// a Mac) on a hyperlink to an address outside the document follows it instead: the view
    /// hands its host [`HostAction::OpenUrl`], and the selection stays. A press on a table line
    /// takes the line for a drag, and the selection stays; a press on a picture or a shape
    /// selects it, and a press in the selected text can drag it.
    pub(crate) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_input();
        window.focus(&self.focus_handle, cx);
        self.commit_composition(window, cx);
        self.stop_following(cx);
        self.hide_page_controls();
        let at = viewport_point(self.canvas_bounds().origin, event.position);
        if self.edits_outline() && self.press_outline(at, event.modifiers, cx) {
            return;
        }
        if self.take_object_handle(at, cx) {
            return;
        }
        if event.modifiers.secondary(cx)
            && !event.modifiers.shift
            && let Some(url) = self.viewport.external_link_at(at)
        {
            cx.emit(HostAction::OpenUrl { url });
            return;
        }
        if self.take_table_line(at, cx) {
            return;
        }
        if !event.modifiers.shift && self.take_table_control(at, window, cx) {
            self.drop_object_choice();
            return;
        }
        if event.modifiers.secondary(cx)
            && !event.modifiers.shift
            && self.selected_object().is_some()
            && self.toggle_object(at, window, cx)
        {
            return;
        }
        if self.take_object(at, window, cx) {
            self.show_change_card();
            return;
        }
        self.drop_object_choice();
        cx.notify();
        if self.take_text_drag(event, at, cx) {
            return;
        }
        let down = Down {
            at,
            primary: true,
            pointer: PointerKind::Mouse,
            shift: event.modifiers.shift,
            command: event.modifiers.secondary(cx),
            alt: event.modifiers.alt,
            time: self.now_ms(cx),
            hit: self.viewport.hit_kind(at),
        };
        let handled = self.viewport.pointer(PointerEvent::Down(down));
        self.presses += 1;
        self.press = Some(CorePress {
            id: self.presses,
            start: at,
            last: at,
            dragged: false,
            plain: !event.modifiers.alt && !event.modifiers.secondary(cx),
        });
        self.send_moves_while_pressed(self.presses, cx);
        if event.click_count == 2 && self.viewport.in_page_gap(at) {
            self.press = None;
            let _ = self.dispatch(EditorCommand::ToggleWhiteSpace, cx);
            return;
        }
        if event.click_count == 2 && !event.modifiers.shift && self.open_story_at(at, cx) {
            window.notify_text_selection_changed(&self.focus_handle);
            return;
        }
        self.after_pointer(handled, window, cx);
    }

    /// Takes a press of the secondary button, which opens the editor page menu after it: a
    /// press inside the selection keeps it, and a press elsewhere places the caret at its
    /// point, as Word and Google Docs do, so that the menu's items act there. A press of the
    /// main button that still lasts keeps its selection.
    pub(crate) fn on_secondary_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_input();
        window.focus(&self.focus_handle, cx);
        self.commit_composition(window, cx);
        if self.press.is_some() {
            return;
        }
        self.hide_page_controls();
        let at = viewport_point(self.canvas_bounds().origin, event.position);
        if self.choose_object(at, window, cx) {
            self.show_object_toolbar(event.position);
            cx.notify();
            return;
        }
        self.drop_object_choice();
        let in_selection = self.shown_selection_boxes().iter().any(|found| {
            (found.left..=found.right()).contains(&at.0)
                && (found.top..=found.bottom()).contains(&at.1)
        });
        if !in_selection {
            self.place_caret_at(at, window);
        }
        self.show_mini_toolbar(Some(event.position));
        self.caret_visible = true;
        cx.notify();
    }

    /// Puts the caret at the place of the text nearest to the point `at` of the viewport, when
    /// the pages hold one.
    pub(crate) fn place_caret_at(&mut self, at: (f64, f64), window: &mut Window) {
        if let Some(place) = self.viewport.text_place_at(at) {
            self.viewport.set_selection(Some((place, place)));
            self.selection_from_core();
            window.notify_text_selection_changed(&self.focus_handle);
        }
    }

    /// The tracked change of the text that holds the selection; none in Viewing.
    fn tracked_change_here(&self) -> Option<TrackedChange> {
        let index = self.tracked_change_at(self.doc.session().selection_range())?;
        self.review_items().changes.get(index).cloned()
    }

    /// The index among the review items of the tracked change of the selected floating picture or
    /// shape, or else of the text that holds `selection`.
    pub(crate) fn tracked_change_at(&self, selection: EditRange) -> Option<usize> {
        let source = self.doc.source();
        let floating = self
            .selected_object()
            .map(|(_, object)| object)
            .filter(|object| object.properties.wrap.floats());
        let holds = |change: &TrackedChange| match &floating {
            Some(object) => change.drawings.contains(&object.node),
            None => {
                !matches!(change.scope(), ChangeScope::Drawing(_))
                    && source.order(change.range.start, selection.start).is_le()
                    && source.order(selection.end, change.range.end).is_le()
            }
        };
        self.review_items().changes.iter().position(holds)
    }

    /// The items of the editor page menu for the selected picture or shape: the clipboard's,
    /// Change picture for a picture, the order, which a drawing in line with the text has none
    /// of, the wraps, and the alternative text and the crop.
    fn object_menu(&self, own: &ObjectProperties, edits: bool) -> Vec<Vec<(PageMenuItem, bool)>> {
        let one = self.selected_objects().len() == 1;
        let lays_out = edits && one && self.can_lay_out(ObjectAction::Change(Vec::new()));
        let (group, ungroup) = self.can_group();
        let floats = own.wrap.floats();
        let picture = own.kind == ObjectKind::Picture;
        let mut last = vec![(PageMenuItem::EditAltText, edits && one)];
        if picture {
            last.push((PageMenuItem::Crop, edits && one));
        }
        last.push((PageMenuItem::MoreLayoutOptions, lays_out));
        let mut groups = vec![vec![
            (PageMenuItem::Cut, edits && one),
            (PageMenuItem::Copy, one),
            (PageMenuItem::Paste, edits),
            (PageMenuItem::Delete, edits),
        ]];
        if picture {
            groups.push(vec![
                (PageMenuItem::ChangePicture, edits && one),
                (PageMenuItem::SavePicture, one),
                (PageMenuItem::PictureStyleMenu, lays_out),
            ]);
        }
        groups.push(vec![
            (PageMenuItem::GroupMenu, group || ungroup),
            (PageMenuItem::BringMenu, edits && floats),
            (PageMenuItem::SendMenu, edits && floats),
            (PageMenuItem::WrapMenu, edits),
        ]);
        groups.push(vec![(PageMenuItem::InsertCaption, lays_out)]);
        groups.push(last);
        groups
    }

    /// Whether `item` of a menu of its own can run now, and whether it shows a check mark.
    pub(crate) fn page_submenu_item(&self, item: &PageMenuItem) -> (bool, bool) {
        match item {
            PageMenuItem::CollapseHeading(collapse) => {
                let section = self.heading_here();
                return (
                    section.is_some_and(|section| section.collapsed != *collapse),
                    false,
                );
            }
            PageMenuItem::CollapseAllHeadings(_) => return (true, false),
            _ => {}
        }
        if let Some(edit) = submenu_table_edit(item) {
            return (self.doc.session().can_edit_table(edit), false);
        }
        if matches!(item, PageMenuItem::Border(_)) {
            return (self.edits(), false);
        }
        let Some((_, object)) = self.selected_object() else {
            return (false, false);
        };
        let own = &object.properties;
        match item {
            PageMenuItem::Wrap(wrap) => (true, own.wrap == *wrap),
            PageMenuItem::EditWrapPoints => (self.can_edit_outline(&object), self.edits_outline()),
            PageMenuItem::Group => (self.can_group().0, false),
            PageMenuItem::Ungroup => (self.can_group().1, false),
            PageMenuItem::PictureStyle(_) | PageMenuItem::MoreLayoutOptions => {
                let one = self.selected_objects().len() == 1;
                (
                    one && self.can_lay_out(ObjectAction::Change(Vec::new())),
                    false,
                )
            }
            PageMenuItem::MoveWithText(with_text) => {
                let floats = own.wrap.floats();
                (floats, floats && own.moves_with_text == *with_text)
            }
            _ => (own.wrap.floats(), false),
        }
    }

    /// The items of the editor page menu now, in their groups: for a selected picture or shape
    /// its own ([`Self::object_menu`]), and else the clipboard's, in a tracked change its
    /// review's, the link's and a new comment, in a table cell the table's inserts, its deletes
    /// and Table properties, in a note Go to footnote or Go to endnote, and the format's, each
    /// with whether it is enabled. Over a link, the link's items are Open link, Copy link, Edit
    /// link and Remove link, as on the link chip; elsewhere Insert link. Cut and Copy need a
    /// selection.
    #[must_use]
    pub fn page_menu(&self) -> Vec<Vec<(PageMenuItem, bool)>> {
        let session = self.doc.session();
        let edits = session.view_state().editing_mode != EditingMode::Viewing;
        if let Some((_, object)) = self.selected_object() {
            let own = &object.properties;
            let mut groups = self.object_menu(own, edits && !own.deleted);
            groups.extend(self.review_menu(edits));
            return groups;
        }
        let selected = !session.selection().is_collapsed();
        let in_table = session
            .source()
            .cell_of(session.selection().focus.paragraph)
            .is_some();
        let link = match self.selection_format().active_link_url {
            Some(url) => vec![
                (PageMenuItem::OpenLink(url), true),
                (PageMenuItem::CopyLink, true),
                (PageMenuItem::EditLink, edits),
                (PageMenuItem::RemoveLink, edits),
            ],
            None => vec![(PageMenuItem::InsertLink, edits)],
        };
        let mut clipboard_group = vec![
            (PageMenuItem::Cut, selected && edits),
            (PageMenuItem::Copy, selected),
            (PageMenuItem::Paste, edits),
            (PageMenuItem::MergeFormatting, edits),
            (PageMenuItem::PasteWithoutFormatting, edits),
        ];
        // Word's menus of selected cells, rows, columns or a table have their own deletes, and
        // no Delete of the selected text.
        if selected && session.selection().cells.is_none() {
            clipboard_group.push((PageMenuItem::Delete, edits));
        }
        let mut groups = vec![
            clipboard_group,
            vec![
                (PageMenuItem::Font, edits),
                (PageMenuItem::Paragraph, edits),
            ],
        ];
        groups.extend(self.review_menu(edits));
        let mut link = link;
        link.push((PageMenuItem::NewComment, edits));
        groups.push(link);
        if self.heading_here().is_some() {
            groups.push(vec![(PageMenuItem::HeadingMenu, true)]);
        }
        if in_table {
            groups.extend(self.table_menu(edits));
        }
        match session.active_story() {
            StoryKey::Footnote(_) => groups.push(vec![(PageMenuItem::GoToFootnote, true)]),
            StoryKey::Endnote(_) => groups.push(vec![(PageMenuItem::GoToEndnote, true)]),
            _ => {}
        }
        groups.push(vec![(PageMenuItem::ClearFormatting, edits)]);
        groups
    }

    /// The group of the editor page menu that reviews the tracked change at the selection; none
    /// where there is no change.
    fn review_menu(&self, edits: bool) -> Option<Vec<(PageMenuItem, bool)>> {
        let change = self.tracked_change_here()?;
        Some(vec![
            (PageMenuItem::AcceptChange(change.kind), edits),
            (PageMenuItem::RejectChange(change.kind), edits),
        ])
    }

    /// The table's groups of the editor page menu at the selection in a table, by the part of
    /// the table that it selects, as Word's menus of a cell, of rows, of columns and of the
    /// whole table give them: the Insert menu of rows and columns; Delete cells and Split cells
    /// at the caret's cell, Delete cells for more selected cells, or the delete of the selected
    /// rows, columns or table; Merge cells for more than one selected cell; the Distribute
    /// items for selected cells, rows, columns or the table; the Borders menu, and for the
    /// whole table the AutoFit menu; and Text direction and Table properties. Each item that
    /// changes the document is enabled where the session can run it ([`TableCommands`]);
    /// `edits` enables the Borders menu.
    fn table_menu(&self, edits: bool) -> Vec<Vec<(PageMenuItem, bool)>> {
        let session = self.doc.session();
        let table = TableCommands::of(session).unwrap_or_default();
        let part = session.selection().cells;
        let many = table.many_cells;
        let any = |items: &[TableEdit]| items.iter().any(|edit| table.can(*edit));
        let mut groups = vec![vec![(PageMenuItem::InsertMenu, any(&TABLE_INSERTS))]];
        let can = |item: PageMenuItem, edit: TableEdit| (item, table.can(edit));
        let opens = |item: PageMenuItem, dialog: UiDialog| (item, table.opens(dialog));
        groups.push(match part {
            Some(TablePart::Rows) => vec![can(PageMenuItem::DeleteRow, TableEdit::DeleteRow)],
            Some(TablePart::Columns) => {
                vec![can(PageMenuItem::DeleteColumn, TableEdit::DeleteColumn)]
            }
            Some(TablePart::Table) => {
                vec![can(PageMenuItem::DeleteTable, TableEdit::DeleteTable)]
            }
            _ if many => vec![opens(PageMenuItem::DeleteCells, UiDialog::DeleteCells)],
            _ => vec![
                opens(PageMenuItem::DeleteCells, UiDialog::DeleteCells),
                opens(PageMenuItem::SplitCells, UiDialog::SplitCells),
            ],
        });
        if many && part != Some(TablePart::Table) {
            groups.push(vec![can(PageMenuItem::MergeCells, TableEdit::MergeCells)]);
        }
        if part.is_some() && (many || part == Some(TablePart::Table)) {
            let rows = self
                .distribute_rows_edit()
                .is_some_and(|edit| session.can_edit_table(edit));
            groups.push(vec![
                (PageMenuItem::DistributeRows, rows),
                can(
                    PageMenuItem::DistributeColumns,
                    TableEdit::DistributeColumns,
                ),
            ]);
        }
        let mut borders = vec![(PageMenuItem::BordersMenu, edits)];
        if part == Some(TablePart::Table) {
            borders.push((PageMenuItem::AutoFitMenu, any(&TABLE_FITS)));
        }
        groups.push(borders);
        if part == Some(TablePart::Table) {
            let on = edits && !session.is_turned_off(&EditorCommand::OpenInsertCaption);
            groups.push(vec![(PageMenuItem::InsertCaption, on)]);
        }
        groups.push(vec![
            opens(PageMenuItem::TextDirection, UiDialog::TextDirection),
            (PageMenuItem::TableProperties, true),
        ]);
        groups
    }

    /// Word's Distribute Rows at the selection: for the selected rows of a table, or for all
    /// the rows of the caret's table; none when one of them has no height on the pages that the
    /// view holds.
    fn distribute_rows_edit(&self) -> Option<TableEdit> {
        let session = self.doc.session();
        let place = self.doc.text_place_of(session.selection().focus)?;
        let rows = session
            .selection()
            .cells
            .filter(|part| *part != TablePart::Table)
            .and_then(|_| session.selected_cell_block())
            .map(|block| block.rows);
        self.viewport.distribute_rows(place, rows)
    }

    /// Runs `item` of the editor page menu at the session's selection.
    pub fn run_page_menu_item(
        &mut self,
        item: PageMenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = match item {
            PageMenuItem::Cut => EditorCommand::Cut,
            PageMenuItem::Copy => EditorCommand::Copy,
            PageMenuItem::Paste => return self.paste(PasteKind::Formatted, window, cx),
            PageMenuItem::PasteWithoutFormatting => {
                return self.paste(PasteKind::TextOnly, window, cx);
            }
            PageMenuItem::MergeFormatting => return self.paste(PasteKind::Merged, window, cx),
            PageMenuItem::Delete => EditorCommand::DeleteSelection,
            PageMenuItem::NewComment => EditorCommand::OpenCommentDraft,
            PageMenuItem::AcceptChange(_) | PageMenuItem::RejectChange(_) => {
                let Some(change) = self.tracked_change_here() else {
                    return;
                };
                let scope = change.scope();
                if matches!(item, PageMenuItem::AcceptChange(_)) {
                    EditorCommand::AcceptChange(change.shown, scope)
                } else {
                    EditorCommand::RejectChange(change.shown, scope)
                }
            }
            PageMenuItem::ChangePicture => {
                // The host around the view picks the file.
                let action = ObjectAction::ChangePicture;
                let command = Command::Editor(EditorCommand::ChangeSelectedObject(action));
                window.dispatch_action(Box::new(RunCommand(command)), cx);
                return;
            }
            PageMenuItem::Order(order) => {
                EditorCommand::ChangeSelectedObject(ObjectAction::Order(order))
            }
            PageMenuItem::Wrap(wrap) => {
                EditorCommand::ChangeSelectedObject(ObjectAction::Wrap(wrap))
            }
            PageMenuItem::MoveWithText(with_text) => {
                EditorCommand::ChangeSelectedObject(ObjectAction::MoveWithText(with_text))
            }
            PageMenuItem::Crop => EditorCommand::ChangeSelectedObject(ObjectAction::Crop),
            PageMenuItem::Group => EditorCommand::ChangeSelectedObject(ObjectAction::Group),
            PageMenuItem::Ungroup => EditorCommand::ChangeSelectedObject(ObjectAction::Ungroup),
            PageMenuItem::EditWrapPoints => {
                EditorCommand::ChangeSelectedObject(ObjectAction::EditWrapPoints)
            }
            PageMenuItem::PictureStyle(style) => {
                crate::chrome::command::picture_style_command(style)
            }
            PageMenuItem::SavePicture => {
                cx.emit(HostAction::SavePicture);
                return;
            }
            PageMenuItem::MoreLayoutOptions => EditorCommand::OpenObjectLayout,
            PageMenuItem::InsertCaption => EditorCommand::OpenInsertCaption,
            PageMenuItem::EditAltText => EditorCommand::OpenAltText,
            // These open menus of their own.
            PageMenuItem::BringMenu
            | PageMenuItem::SendMenu
            | PageMenuItem::GroupMenu
            | PageMenuItem::PictureStyleMenu
            | PageMenuItem::WrapMenu
            | PageMenuItem::HeadingMenu
            | PageMenuItem::InsertMenu
            | PageMenuItem::AutoFitMenu
            | PageMenuItem::BordersMenu => return,
            PageMenuItem::CollapseHeading(collapsed) => {
                let Some(section) = self.heading_here() else {
                    return;
                };
                EditorCommand::SetHeadingCollapsed {
                    heading: section.paragraph,
                    collapsed,
                }
            }
            PageMenuItem::CollapseAllHeadings(collapsed) => {
                EditorCommand::SetAllHeadingsCollapsed(collapsed)
            }
            PageMenuItem::InsertLink | PageMenuItem::EditLink => EditorCommand::OpenLinkPopover,
            PageMenuItem::OpenLink(url) => {
                cx.emit(HostAction::OpenUrl { url });
                return;
            }
            PageMenuItem::CopyLink => EditorCommand::CopyLink,
            PageMenuItem::RemoveLink => EditorCommand::RemoveLink,
            PageMenuItem::ClearFormatting => EditorCommand::ClearFormatting,
            PageMenuItem::InsertRowAbove => EditorCommand::EditTable(TableEdit::InsertRowAbove),
            PageMenuItem::InsertRowBelow => EditorCommand::EditTable(TableEdit::InsertRowBelow),
            PageMenuItem::InsertColumnLeft => EditorCommand::EditTable(TableEdit::InsertColumnLeft),
            PageMenuItem::InsertColumnRight => {
                EditorCommand::EditTable(TableEdit::InsertColumnRight)
            }
            PageMenuItem::DeleteRow => EditorCommand::EditTable(TableEdit::DeleteRow),
            PageMenuItem::DeleteColumn => EditorCommand::EditTable(TableEdit::DeleteColumn),
            PageMenuItem::DeleteTable => EditorCommand::EditTable(TableEdit::DeleteTable),
            PageMenuItem::DeleteCells => EditorCommand::OpenDeleteCells,
            PageMenuItem::SplitCells => EditorCommand::OpenSplitCells,
            PageMenuItem::TextDirection => EditorCommand::OpenTextDirection,
            PageMenuItem::MergeCells => EditorCommand::EditTable(TableEdit::MergeCells),
            PageMenuItem::DistributeRows => {
                let Some(edit) = self.distribute_rows_edit() else {
                    return;
                };
                EditorCommand::EditTable(edit)
            }
            PageMenuItem::DistributeColumns => {
                EditorCommand::EditTable(TableEdit::DistributeColumns)
            }
            PageMenuItem::AutoFitContents => EditorCommand::EditTable(TableEdit::AutoFitContents),
            PageMenuItem::AutoFitWindow => EditorCommand::EditTable(TableEdit::AutoFitWindow),
            PageMenuItem::FixedColumnWidth => EditorCommand::EditTable(TableEdit::FixedColumnWidth),
            PageMenuItem::Border(item) => border_command(item),
            PageMenuItem::TableProperties => EditorCommand::OpenTableProperties,
            PageMenuItem::Font => EditorCommand::OpenFont,
            PageMenuItem::Paragraph => EditorCommand::OpenParagraph,
            PageMenuItem::GoToFootnote | PageMenuItem::GoToEndnote => EditorCommand::LeaveStory,
        };
        if self.dispatch(command, cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    /// Sends the pointer's point during a press to the viewer core, or during a table line drag
    /// to its guide.
    pub(crate) fn on_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.table_drag.is_some() {
            self.drag_table_line(event.position, cx);
            return;
        }
        if self.drag_table_control(event.position, window, cx) {
            return;
        }
        if self.drags_object() {
            self.drag_object(event.position, event.modifiers, cx);
            return;
        }
        if self.drag_text(event.position, event.modifiers, cx) {
            return;
        }
        let Some(mut press) = self.press else {
            let at = viewport_point(self.canvas_bounds().origin, event.position);
            self.hover_headings(at, cx);
            self.hover_tables(at, cx);
            self.hover_remote_carets(at, cx);
            return;
        };
        self.begin_input();
        let at = viewport_point(self.canvas_bounds().origin, event.position);
        press.last = at;
        press.dragged |=
            (at.0 - press.start.0).hypot(at.1 - press.start.1) > f_office_docs::DRAG_START;
        self.press = Some(press);
        let time = self.now_ms(cx);
        let handled = self.viewport.pointer(PointerEvent::Move { at, time });
        if !self.after_pointer_at(handled, press.drag(), window, cx) {
            self.input_unchanged(window);
        }
    }

    /// Sends the end of a press of the main button to the viewer core, or ends a table line drag
    /// with the move of its line.
    pub(crate) fn on_pointer_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left
            && let Some(drag) = self.table_drag.take()
        {
            self.release_table_line(drag, window, cx);
            return;
        }
        if event.button == MouseButton::Left
            && (self.release_table_control(window, cx)
                || self.release_object(window, cx)
                || self.release_text(event.position, window, cx))
        {
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        let Some(mut press) = self.press.take() else {
            return;
        };
        self.begin_input();
        let at = viewport_point(self.canvas_bounds().origin, event.position);
        press.last = at;
        press.dragged |=
            (at.0 - press.start.0).hypot(at.1 - press.start.1) > f_office_docs::DRAG_START;
        let time = self.now_ms(cx);
        let handled = self.viewport.pointer(PointerEvent::Up { at, time });
        self.after_pointer_at(handled, press.drag(), window, cx);
        if self.doc.session().view_state().paint_format.is_active()
            && self.viewport.text_place_at(at).is_some()
            && self.run_command(EditorCommand::PasteFormatting, cx).is_ok()
        {
            window.notify_text_input_changed(&self.focus_handle);
        } else if self.viewport.hit_kind(at) != HitKind::Gap || self.viewport.selecting() {
            self.show_mini_toolbar(None);
            self.show_change_card();
        }
        cx.notify();
    }

    /// Sends the last point of press `press` to the viewer core each frame while it lasts, so
    /// that a press held still near the viewport's edge scrolls on.
    fn send_moves_while_pressed(&self, press: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PRESS_FRAME).await;
                let pressed = this.update(cx, |view, cx| {
                    let Some(active) = view.press.filter(|now| now.id == press) else {
                        return false;
                    };
                    let at = active.last;
                    let time = view.now_ms(cx);
                    let handled = view.viewport.pointer(PointerEvent::Move { at, time });
                    if handled.changed {
                        let _ = view.selection_from_core_at(active.drag());
                        view.caret_visible = true;
                        cx.notify();
                    }
                    true
                });
                if !matches!(pressed, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Moves the core's caret, or with `extend` the focus of its selection, by `motion`, and on
    /// by the same motion past the places that the session cannot edit, such as the cells of a
    /// table, to the first place that it can, which the session then takes; when no such place
    /// follows, the core takes the session's selection back. Whether the caret moved. The loop
    /// ends: each step moves the caret on through the finite text of the pages, and a step that
    /// cannot move ends it. Before each step the core takes the text of the pages that the step
    /// may reach, and after it the text of the pages near the viewport.
    fn move_caret_to_editable(&mut self, motion: CaretMove, extend: bool) -> bool {
        let mut moved = false;
        loop {
            self.viewport.ensure_caret_text(&self.doc, motion);
            if !self.viewport.move_caret(motion, extend) {
                break;
            }
            moved = true;
            self.viewport.ensure_near_text(&self.doc);
            if self.core_selection_range().is_some() {
                break;
            }
        }
        if moved {
            self.selection_from_core();
        }
        moved
    }

    /// Gives the session the core's selection when an event of the pointer changed it.
    fn after_pointer(&mut self, handled: Handled, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.after_pointer_at(handled, None, window, cx);
    }

    /// Gives the session the core's selection when the pointer changed it or when an active drag
    /// may enter or leave a table cell's right padding. Returns whether anything changed.
    fn after_pointer_at(
        &mut self,
        handled: Handled,
        drag: Option<(f64, (f64, f64))>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !handled.changed && drag.is_none() {
            return false;
        }
        let selection_changed = self.selection_from_core_at(drag);
        if handled.changed || selection_changed {
            self.caret_visible = true;
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Scrolls by the wheel, as GPUI's scrolling elements count a wheel's line, or with Ctrl
    /// zooms as one event of a zoom gesture, which ends after its pause; the session then keeps
    /// the zoom that the pages have.
    pub(crate) fn on_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewport.paper_only() {
            return;
        }
        self.begin_input();
        self.stop_following(cx);
        self.hide_page_controls();
        let delta = event.delta.pixel_delta(window.line_height());
        let (dx, dy) = (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)));
        if event.modifiers.control {
            let at = viewport_point(self.canvas_bounds().origin, event.position);
            // GPUI's delta moves the content; the zoom counts the wheel's own delta.
            let gesture_event = self.viewport.wheel_zoom(-dy, at);
            self.viewport.ensure_near_text(&self.doc);
            Self::end_gesture_after_pause(gesture_event, cx);
        } else {
            let scroll_event = self.viewport.wheel_scroll(-dx, -dy);
            self.viewport.ensure_near_text(&self.doc);
            Self::end_scroll_after_pause(scroll_event, cx);
        }
        cx.notify();
    }

    /// Zooms by a step of a touchpad's pinch, as one event of a zoom gesture, which ends with
    /// the pinch or after its pause.
    pub(crate) fn on_pinch(
        &mut self,
        event: &PinchEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewport.paper_only() {
            return;
        }
        self.begin_input();
        let at = viewport_point(self.canvas_bounds().origin, event.position);
        let gesture_event = self
            .viewport
            .gesture_zoom_by(1.0 + f64::from(event.delta), at);
        if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            if self.viewport.end_gesture_after(gesture_event) {
                self.record_gesture_zoom();
            }
        } else {
            Self::end_gesture_after_pause(gesture_event, cx);
        }
        cx.notify();
    }

    /// Ends the zoom gesture after its pause, when `gesture_event` is still its last event.
    fn end_gesture_after_pause(gesture_event: u64, cx: &mut Context<Self>) {
        Self::after_pause(GESTURE_PAUSE_MS, cx, move |view, cx| {
            if view.viewport.end_gesture_after(gesture_event) {
                view.record_gesture_zoom();
                cx.notify();
            }
        });
    }

    /// Ends the scroll of the wheel or the touchpad after its pause, when `scroll_event` was its
    /// last event, and paints again to start the drawings that waited for the scroll.
    fn end_scroll_after_pause(scroll_event: u64, cx: &mut Context<Self>) {
        Self::after_pause(SCROLL_SETTLE_MS, cx, move |view, cx| {
            if view.viewport.end_scroll_after(scroll_event) {
                cx.notify();
            }
        });
    }

    /// Runs `then` on the view after a pause of `pause_ms` milliseconds.
    fn after_pause(
        pause_ms: u64,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(pause_ms))
                .await;
            this.update(cx, then).ok();
        })
        .detach();
    }

    /// Ends what Escape ends: a table line drag, which leaves its line where it was, or a drag
    /// of a table's handle, which leaves the table where it was, or else the paint format, or
    /// else the header, the footer or the text box of the caret, which puts the caret back into
    /// the body. Whether it ended one.
    fn cancel_on_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cancel_table_drag(cx)
            || self.cancel_table_control(cx)
            || self.stop_following(cx)
            || self.cancel_text_or_object(cx)
        {
            return true;
        }
        if !self.doc.session().view_state().paint_format.is_active() {
            return self.leave_story_on_escape(cx);
        }
        let _ = self.dispatch(EditorCommand::CancelPaintFormat, cx);
        true
    }

    /// Ends what Escape ends on the pages: the controls beside the text and the drag of the text,
    /// and else the selected object's drag, its crop mode or its choice.
    fn cancel_text_or_object(&mut self, cx: &mut Context<Self>) -> bool {
        self.cancel_page_controls(cx) || self.cancel_object(cx)
    }

    /// Runs an editing key: a caret key moves the viewer core's caret and gives the session the
    /// new selection, a paste key pastes the clipboard, and another runs its command at the
    /// session's selection.
    pub(crate) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An active composition of the input method takes its keys through the input handler.
        if self.composing() {
            return;
        }
        #[cfg(target_family = "wasm")]
        {
            self.armed_paste = None;
        }
        if event.keystroke.key == "escape"
            && !event.keystroke.modifiers.modified()
            && self.cancel_on_escape(cx)
        {
            return;
        }
        if self.hide_page_controls() {
            cx.notify();
        }
        if event.keystroke.key == "enter" && self.crops() {
            cx.stop_propagation();
            self.begin_input();
            self.keep_crop(cx);
            return;
        }
        let Some(action) = editing_key(&event.keystroke, KeyHost::current(cx).is_mac()) else {
            return;
        };
        match action {
            KeyAction::Move { motion, extend } => {
                cx.stop_propagation();
                self.begin_input();
                self.drop_object_choice();
                if self.move_caret_to_editable(motion, extend) {
                    window.notify_text_selection_changed(&self.focus_handle);
                }
                self.caret_visible = true;
                cx.notify();
            }
            KeyAction::Edit(command) => {
                cx.stop_propagation();
                if self.dispatch(command, cx).is_ok() {
                    window.notify_text_input_changed(&self.focus_handle);
                }
            }
            KeyAction::DeleteToLineStart => {
                cx.stop_propagation();
                self.begin_input();
                if self.doc.session().selection().is_collapsed() {
                    let _ = self.move_caret_to_editable(CaretMove::LineStart, true);
                }
                if !self.doc.session().selection().is_collapsed()
                    && self.dispatch(EditorCommand::DeleteSelection, cx).is_ok()
                {
                    window.notify_text_input_changed(&self.focus_handle);
                }
            }
            KeyAction::Paste(kind) => self.paste_key(kind, window, cx),
            KeyAction::OpenContextMenu => {
                cx.stop_propagation();
                self.open_keyboard_page_menu(window, cx);
            }
        }
    }

    /// Runs a paste key. In the browser the key goes on to the browser, whose paste event then
    /// brings the clipboard's formats with no permission prompt, and the key only says which
    /// paste the event makes; elsewhere the view reads GPUI's clipboard at once.
    #[cfg(target_family = "wasm")]
    fn paste_key(&mut self, kind: PasteKind, _window: &mut Window, _cx: &mut Context<Self>) {
        self.armed_paste = Some(kind);
    }

    /// Runs a paste key. In the browser the key goes on to the browser, whose paste event then
    /// brings the clipboard's formats with no permission prompt, and the key only says which
    /// paste the event makes; elsewhere the view reads GPUI's clipboard at once.
    #[cfg(not(target_family = "wasm"))]
    fn paste_key(&mut self, kind: PasteKind, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.paste(kind, window, cx);
    }

    /// Pastes the platform clipboard's formats or its picture at the session's selection, as the
    /// Paste items of the Edit menu do: from GPUI's clipboard on the desktop, and in the browser
    /// from its asynchronous clipboard, which can ask the user first and gives the HTML, the
    /// plain text and the picture.
    pub fn paste(&mut self, kind: PasteKind, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(item) = cx.read_from_clipboard() {
            let picture = clipboard::picture_of_item(&item);
            self.paste_clipboard(clipboard::payload_of_item(&item), picture, kind, window, cx);
        }
        #[cfg(target_family = "wasm")]
        if let Some(read) = clipboard::web::read() {
            cx.spawn_in(window, async move |this, cx| {
                if let Some((payload, picture)) = read.await {
                    this.update_in(cx, |view, window, cx| {
                        view.paste_clipboard(payload, picture, kind, window, cx);
                    })
                    .ok();
                }
            })
            .detach();
        }
    }

    /// Pastes `payload`, the formats that the clipboard held, at the session's selection: the
    /// session takes the internal fragment, else the sanitized HTML, else the plain text, or the
    /// plain text only for a paste without formatting. A refusal of the session shows as the
    /// view's refusal.
    pub fn paste_payload(
        &mut self,
        payload: Fragment,
        kind: PasteKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dispatch(kind.command(payload), cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    /// The paste that the platform's next paste of its own makes: in the browser the one of the
    /// paste key just pressed, and else a paste with formatting, as from the browser's own menu.
    fn take_paste_kind(&mut self) -> PasteKind {
        #[cfg(target_family = "wasm")]
        if let Some(kind) = self.armed_paste.take() {
            return kind;
        }
        PasteKind::Formatted
    }

    /// Listens to the browser's paste events, which bring every format of the clipboard, while
    /// the view lives, and pastes those that come while the view has the focus; a paste into
    /// another field goes on to it.
    #[cfg(target_family = "wasm")]
    pub(crate) fn listen_for_pastes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_listener.is_some() {
            return;
        }
        let mut async_window = window.to_async(cx);
        let view = cx.entity().downgrade();
        self.paste_listener = clipboard::web::PasteListener::new(move |payload, picture| {
            async_window
                .update(|window, cx| {
                    view.update(cx, |view, cx| {
                        view.paste_from_browser(payload, picture, window, cx)
                    })
                    .unwrap_or(false)
                })
                .unwrap_or(false)
        });
    }

    /// Replaces the byte range `range` of the session's body text with `text`, puts the caret
    /// after it and lays the pages out again.
    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_named_command(REPLACE_TEXT);
        let before = self.doc.source().version();
        if self.doc.replace_byte_range(range, text).is_ok() {
            self.caret_visible = true;
            let laid_at = self.take_layouts(cx);
            self.note_edit(before, laid_at);
            self.selection_to_core();
            self.viewport.show_focus_in(&self.doc);
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
        }
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let platform = self.platform_text();
        let range = platform.utf8_range(range_utf16);
        adjusted_range.replace(platform.utf16_range(range.clone()));
        platform.text.get(range)
    }

    /// The selection, or while the input method composes in the body its cursor.
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let platform = self.platform_text();
        let (range, reversed) = match &platform.composition {
            Some(composed) => (composed.cursor..composed.cursor, false),
            None => {
                let (anchor, focus) = self.input_selection();
                (anchor.min(focus)..anchor.max(focus), focus < anchor)
            }
        };
        Some(UTF16Selection {
            range: platform.utf16_range(range),
            reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let platform = self.platform_text();
        platform.marked().map(|range| platform.utf16_range(range))
    }

    /// The platform takes the composed text as it stands: it is committed.
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_input();
        self.commit_composition(window, cx);
    }

    /// Pastes the item of the platform's own paste, such as GPUI's paste event in the browser:
    /// its formats go through the clipboard router as a paste key's do.
    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.take_paste_kind();
        let picture = clipboard::picture_of_item(&item);
        self.paste_clipboard(clipboard::payload_of_item(&item), picture, kind, window, cx);
    }

    /// Types `new_text`: while the input method composes, its commit, which puts the text in
    /// place of the composed text as one undo step; else in place of the platform's range when
    /// it gives one, or at the session's selection as a typed command, which joins the typing
    /// into one undo step.
    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_events_seen += 1;
        self.begin_input();
        if self.object_takes_text() {
            return;
        }
        let command = if self.composing() {
            EditorCommand::ImeCommit(new_text.to_owned())
        } else if let Some(range) = range_utf16 {
            let range = self.platform_text().utf8_range(range);
            self.replace(range, new_text, window, cx);
            return;
        } else {
            EditorCommand::InsertText(new_text.to_owned())
        };
        if self.run_command(command, cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    /// Shows `new_text` as the input method's composition, in place of the selection, or of the
    /// platform's range when a composition starts over one, as a reconversion does; it shows
    /// in the display document, as no edit, until its commit or its cancel. Empty text cancels
    /// the composition and takes its text back, as the input method's Escape does.
    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_events_seen += 1;
        self.begin_input();
        if !self.composing()
            && let Some(range) = range_utf16
        {
            let range = self.platform_text().utf8_range(range);
            self.set_input_selection(range.start, range.end);
        }
        let command = if new_text.is_empty() {
            EditorCommand::ImeCancel
        } else {
            EditorCommand::ImePreedit {
                text: new_text.to_owned(),
                cursor_utf8: new_selected_range_utf16
                    .map(|selected| utf8_of_utf16(new_text, selected.start)),
            }
        };
        if self.run_command(command, cx).is_ok() {
            window.invalidate_character_coordinates();
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.platform_text().utf8_range(range_utf16);
        let first = self
            .text_boxes(range)
            .into_iter()
            .next()
            .or_else(|| self.viewport.focus_box())?;
        let bounds = window_bounds(element_bounds.origin, first);
        self.last_ime_bounds.set(Some([
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        ]));
        Some(bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.platform_text().utf8_range(range_utf16);
        if range.start >= range.end {
            return Vec::new();
        }
        self.text_boxes(range)
            .into_iter()
            .map(|rect| window_bounds(element_bounds.origin, rect))
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.hit_test_window_point(point)?;
        Some(self.platform_text().utf16(offset))
    }

    /// Selects the platform's range, after a commit of the composition when one is active.
    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_input();
        self.commit_composition(window, cx);
        let range = self.platform_text().utf8_range(range_utf16);
        self.set_input_selection(range.start, range.end);
        self.caret_visible = true;
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.doc.input_text().len_utf16())
    }
}

#[cfg(test)]
mod tests {
    use f_office_docs::CaretMove;
    use gpui::Keystroke;

    use super::{INPUT_SHORTCUTS, KeyAction, editing_key, utf8_of_utf16};
    use crate::clipboard::PasteKind;
    use crate::contract::EditorCommand;

    fn key(source: &'static str) -> Option<KeyAction> {
        editing_key(&Keystroke::parse(source).expect("a keystroke"), false)
    }

    fn mac_key(source: &'static str) -> Option<KeyAction> {
        editing_key(&Keystroke::parse(source).expect("a keystroke"), true)
    }

    fn caret(motion: CaretMove, extend: bool) -> Option<KeyAction> {
        Some(KeyAction::Move { motion, extend })
    }

    fn edit(command: EditorCommand) -> Option<KeyAction> {
        Some(KeyAction::Edit(command))
    }

    #[test]
    fn caret_keys_move_by_their_units_and_shift_extends() {
        assert_eq!(key("left"), caret(CaretMove::GraphemeLeft, false));
        assert_eq!(key("shift-right"), caret(CaretMove::GraphemeRight, true));
        assert_eq!(key("ctrl-left"), caret(CaretMove::WordLeft, false));
        assert_eq!(key("ctrl-shift-right"), caret(CaretMove::WordRight, true));
        assert_eq!(key("up"), caret(CaretMove::LineUp, false));
        assert_eq!(key("ctrl-down"), caret(CaretMove::ParagraphDown, false));
        assert_eq!(key("home"), caret(CaretMove::LineStart, false));
        assert_eq!(key("shift-end"), caret(CaretMove::LineEnd, true));
        assert_eq!(key("ctrl-home"), caret(CaretMove::StoryStart, false));
        assert_eq!(key("ctrl-shift-end"), caret(CaretMove::StoryEnd, true));
        assert_eq!(key("pageup"), caret(CaretMove::PageUp, false));
        assert_eq!(key("shift-pagedown"), caret(CaretMove::PageDown, true));
        assert_eq!(key("shift-f10"), Some(KeyAction::OpenContextMenu));
    }

    #[test]
    fn mac_navigation_deletion_and_paste_match_macos_and_google_docs() {
        assert_eq!(mac_key("alt-left"), caret(CaretMove::WordLeft, false));
        assert_eq!(
            mac_key("alt-shift-right"),
            caret(CaretMove::WordRight, true)
        );
        assert_eq!(mac_key("cmd-left"), caret(CaretMove::LineStart, false));
        assert_eq!(mac_key("cmd-shift-right"), caret(CaretMove::LineEnd, true));
        assert_eq!(mac_key("alt-up"), caret(CaretMove::ParagraphUp, false));
        assert_eq!(
            mac_key("alt-shift-down"),
            caret(CaretMove::ParagraphDown, true)
        );
        assert_eq!(mac_key("cmd-up"), caret(CaretMove::StoryStart, false));
        assert_eq!(mac_key("cmd-shift-down"), caret(CaretMove::StoryEnd, true));
        assert_eq!(mac_key("pageup"), caret(CaretMove::PageUp, false));
        assert_eq!(mac_key("shift-pagedown"), caret(CaretMove::PageDown, true));
        assert_eq!(
            mac_key("alt-backspace"),
            edit(EditorCommand::DeleteWordBackward)
        );
        assert_eq!(
            mac_key("alt-delete"),
            edit(EditorCommand::DeleteWordForward)
        );
        assert_eq!(mac_key("cmd-backspace"), Some(KeyAction::DeleteToLineStart));
        assert_eq!(
            mac_key("cmd-v"),
            Some(KeyAction::Paste(PasteKind::Formatted))
        );
        assert_eq!(
            mac_key("cmd-shift-v"),
            Some(KeyAction::Paste(PasteKind::TextOnly))
        );
        assert_eq!(mac_key("cmd-enter"), edit(EditorCommand::InsertPageBreak));
        assert_eq!(
            mac_key("cmd-shift-enter"),
            edit(EditorCommand::InsertColumnBreak)
        );
        assert_eq!(mac_key("ctrl-left"), None);
        for shortcut in INPUT_SHORTCUTS {
            for k in shortcut.win_keys {
                assert!(
                    editing_key(&Keystroke::parse(k).expect("win key"), false).is_some(),
                    "win shortcut {k} must map in editing_key"
                );
            }
            for k in shortcut.mac_keys {
                assert!(
                    editing_key(&Keystroke::parse(k).expect("mac key"), true).is_some(),
                    "mac shortcut {k} must map in editing_key"
                );
            }
        }
    }

    #[test]
    fn editing_keys_run_the_session_commands() {
        assert_eq!(key("backspace"), edit(EditorCommand::DeleteBackward));
        assert_eq!(
            key("ctrl-backspace"),
            edit(EditorCommand::DeleteWordBackward)
        );
        assert_eq!(key("delete"), edit(EditorCommand::DeleteForward));
        assert_eq!(key("ctrl-delete"), edit(EditorCommand::DeleteWordForward));
        assert_eq!(key("enter"), edit(EditorCommand::SplitParagraph));
        assert_eq!(key("shift-enter"), edit(EditorCommand::InsertLineBreak));
        assert_eq!(key("ctrl-enter"), edit(EditorCommand::InsertPageBreak));
        assert_eq!(
            key("ctrl-shift-enter"),
            edit(EditorCommand::InsertColumnBreak)
        );
        assert_eq!(key("tab"), edit(EditorCommand::InsertTab));
        assert_eq!(key("shift-tab"), edit(EditorCommand::OutdentTab));
        assert_eq!(key("ctrl-tab"), edit(EditorCommand::InsertTabCharacter));
    }

    #[test]
    fn other_keys_and_alt_are_not_editing_keys() {
        assert_eq!(key("a"), None);
        assert_eq!(key("alt-left"), None);
        assert_eq!(key("ctrl-shift-tab"), None);
        assert_eq!(key("shift-delete"), None);
    }

    #[test]
    fn utf16_offsets_count_whole_characters() {
        assert_eq!(utf8_of_utf16("日本語", 2), 6);
        assert_eq!(utf8_of_utf16("a😀b", 3), 5);
    }
}
