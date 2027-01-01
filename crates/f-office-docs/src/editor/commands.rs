//! Unified typed editor commands, view state, and command outcomes.

use f_office::transaction::{
    BuiltInStyle, CaptionPlace, CellBorderSides, CellDeletion, CellTextDirection, ChangeScope,
    EditPosition, EditRange, FindQuery, Fragment, GroupMember, HeaderPages, NodeKey, ObjectOrder,
    ObjectPlace, ObjectPosition, ObjectWrap, PageSetup, PasteFormat, PictureBorder, PictureStyle,
    ShapeKind, StoryKey, TabStopKind, WrapPoint, WrapSides,
};
use f_office::{
    Alignment, BorderLine, BorderStyle, Edges, HighlightColor, Length, LineSpacing, LineStyle,
    MarkupMode, Underline, VerticalAlign,
};

use super::Selection;

/// Standard line spacing presets exposed in the editor UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineSpacingPreset {
    /// Single spacing (1.0x = 240/240).
    Single,
    /// 1.15x spacing (276/240).
    OnePointOneFive,
    /// 1.5x spacing (360/240).
    OnePointFive,
    /// Double spacing (2.0x = 480/240).
    Double,
    /// 2.5x spacing (600/240).
    TwoPointFive,
    /// 3.0x spacing (720/240).
    Triple,
}

impl LineSpacingPreset {
    /// The preset as a [`LineSpacing`] rule in 240ths of a line.
    #[must_use]
    pub const fn to_spacing(self) -> LineSpacing {
        let lines_240: i64 = match self {
            Self::Single => 240,
            Self::OnePointOneFive => 276,
            Self::OnePointFive => 360,
            Self::Double => 480,
            Self::TwoPointFive => 600,
            Self::Triple => 720,
        };
        LineSpacing::Auto(lines_240)
    }
}

/// Zoom setting for the document canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ZoomLevel {
    /// Fit page width to viewport.
    FitWidth,
    /// Fixed zoom percentage in Word's range (`10..=500`, default `100`).
    Percent(u16),
    /// Standard 100% view.
    #[default]
    Actual,
}

impl ZoomLevel {
    /// Clamps a typed percentage into Word's valid `10..=500` range.
    #[must_use]
    pub const fn clamped_percent(percent: u16) -> Self {
        let clamped = if percent < 10 {
            10
        } else if percent > 500 {
            500
        } else {
            percent
        };
        Self::Percent(clamped)
    }

    /// Numeric zoom percentage when fixed, or `None` for [`Self::FitWidth`].
    #[must_use]
    pub const fn percent(self) -> Option<u16> {
        match self {
            Self::FitWidth => None,
            Self::Actual => Some(100),
            Self::Percent(p) => Some(p),
        }
    }
}

/// Color theme mode for the editor chrome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Follow host operating system appearance.
    #[default]
    System,
    /// Light theme.
    Light,
    /// Dark theme.
    Dark,
}

/// The unit in which the editor shows the lengths of its rulers and dialogs and reads the lengths
/// typed there, as Word's "Show measurements in units of" does. The document keeps its lengths in
/// twips; the unit changes only what the person sees and types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MeasurementUnit {
    /// Inches: the unit of the regions that measure in inches, and of a locale that names no
    /// language.
    #[default]
    Inches,
    /// Centimeters: the unit of the regions that measure in the metric system.
    Centimeters,
    /// Millimeters.
    Millimeters,
}

/// The regions that measure in inches, by their two-letter and their three-digit codes: the
/// United States, Liberia and Myanmar.
const INCH_REGIONS: [&str; 6] = ["US", "LR", "MM", "840", "430", "104"];

/// The languages whose likely region measures in inches, for a locale that names no region:
/// English (the United States) and Burmese (Myanmar).
const INCH_LANGUAGES: [&str; 2] = ["en", "my"];

impl MeasurementUnit {
    /// The unit of a locale: a BCP 47 language tag, such as `en-US` or `de`, or a POSIX locale,
    /// such as `de_DE.UTF-8`. A locale whose region is the United States, Liberia or Myanmar
    /// measures in inches, and one with another region in centimeters. A locale without a region
    /// measures in inches for English and Burmese and in centimeters for every other language.
    /// A locale that names no language, such as an empty one, `C` or `POSIX`, measures in
    /// inches, the unit of Word's default setup.
    #[must_use]
    pub fn from_locale(locale: &str) -> Self {
        let tag = locale.split(['.', '@']).next().unwrap_or_default().trim();
        let mut subtags = tag.split(['-', '_']);
        let language = subtags.next().unwrap_or_default();
        let is_language = matches!(language.len(), 2 | 3 | 5..=8)
            && language.bytes().all(|byte| byte.is_ascii_alphabetic())
            && !language.eq_ignore_ascii_case("posix");
        if !is_language {
            return Self::Inches;
        }
        // An extended language subtag (three letters) and a script (four letters) may come
        // before the region; a variant, an extension or a private use part ends the search.
        let region = subtags
            .find(|subtag| {
                !(matches!(subtag.len(), 3 | 4) && subtag.bytes().all(|b| b.is_ascii_alphabetic()))
            })
            .filter(|subtag| {
                (subtag.len() == 2 && subtag.bytes().all(|b| b.is_ascii_alphabetic()))
                    || (subtag.len() == 3 && subtag.bytes().all(|b| b.is_ascii_digit()))
            });
        let inches = match region {
            Some(region) => INCH_REGIONS
                .iter()
                .any(|code| code.eq_ignore_ascii_case(region)),
            None => INCH_LANGUAGES
                .iter()
                .any(|code| code.eq_ignore_ascii_case(language)),
        };
        if inches {
            Self::Inches
        } else {
            Self::Centimeters
        }
    }
}

/// How the session takes a person's edits (**Editing mode**), as the mode menu at the right end
/// of the toolbar switches it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditingMode {
    /// The edits change the document, as tracked changes while the document tracks its
    /// changes.
    #[default]
    Editing,
    /// The edits become tracked changes of the person, as Word's Track Changes does for one
    /// writer (**Suggesting mode**).
    Suggesting,
    /// No command changes the document.
    Viewing,
}

/// When the review panel, the column with the cards of the comments and the tracked changes,
/// shows beside the pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReviewPanelMode {
    /// While the document has a comment thread that is not resolved or a tracked change.
    #[default]
    Automatic,
    /// The person opened it, also to read the resolved threads alone.
    Shown,
    /// The person closed it.
    Hidden,
}

/// How the pages show the document's tracked changes (**Markup display**), as Word's Display for
/// Review.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MarkupDisplay {
    /// Every change in the text, a deleted text too, in the color of its author.
    #[default]
    All,
    /// The text with every change accepted, and a bar beside each line that holds one.
    Simple,
    /// The text with every change accepted.
    None,
}

impl MarkupDisplay {
    /// Every display, in the order of Word's list.
    pub const ALL: [Self; 3] = [Self::Simple, Self::All, Self::None];

    /// The markup mode in which the pages show the document.
    #[must_use]
    pub const fn mode(self) -> MarkupMode {
        match self {
            Self::All => MarkupMode::InlineMarkup,
            Self::Simple => MarkupMode::SimpleMarkup,
            Self::None => MarkupMode::NoMarkup,
        }
    }
}

impl ReviewPanelMode {
    /// Whether the panel shows for a document that `has_open` items: a comment thread that is
    /// not resolved, or a tracked change.
    #[must_use]
    pub const fn shows(self, has_open: bool) -> bool {
        match self {
            Self::Automatic => has_open,
            Self::Shown => true,
            Self::Hidden => false,
        }
    }

    /// The mode after the person opens or closes the panel. Closing the resolved threads alone
    /// goes back to `Automatic`, so that the next open item shows its card.
    #[must_use]
    pub const fn toggled(self, has_open: bool) -> Self {
        match (self.shows(has_open), has_open) {
            (false, _) => Self::Shown,
            (true, true) => Self::Hidden,
            (true, false) => Self::Automatic,
        }
    }
}

/// What a person may do with a document (**Editing access**), from their role in the room
/// that shares it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditingAccess {
    /// Every editing mode, and the review of every change and comment.
    #[default]
    Edit,
    /// Suggesting and Viewing: suggestions and comments, the rejection of the person's own
    /// suggestions and the removal of their own comments, except a comment that another person
    /// replied to.
    Comment,
    /// Viewing alone.
    View,
}

impl EditingAccess {
    /// Whether the access allows the editing mode `mode`.
    #[must_use]
    pub const fn allows(self, mode: EditingMode) -> bool {
        match self {
            Self::Edit => true,
            Self::Comment => !matches!(mode, EditingMode::Editing),
            Self::View => matches!(mode, EditingMode::Viewing),
        }
    }

    /// The editing mode that a person with the access starts in: the first that it allows of
    /// Editing, Suggesting and Viewing.
    #[must_use]
    pub const fn first_mode(self) -> EditingMode {
        match self {
            Self::Edit => EditingMode::Editing,
            Self::Comment => EditingMode::Suggesting,
            Self::View => EditingMode::Viewing,
        }
    }
}

/// Whether Format Painter paints the text that the person selects next (**Paint format**).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PaintFormat {
    /// It paints nothing.
    #[default]
    Off,
    /// It paints the next selection, and then stops.
    Once,
    /// It paints every selection until the person ends it.
    Locked,
}

impl PaintFormat {
    /// Whether it paints the next selection.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Once | Self::Locked)
    }
}

/// Modal dialog or popover requested by a UI command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiDialog {
    /// Focus the document title field in the header bar.
    FocusTitle,
    /// Page setup dialog (orientation, paper size, margins).
    PageSetup,
    /// Find bar (search row only).
    Find,
    /// Find and replace bar (search + replace rows).
    FindAndReplace,
    /// Insert / edit hyperlink popover.
    LinkPopover,
    /// Insert table row×column grid picker dialog.
    InsertTable,
    /// Table properties dialog (the row height and the column width of the cells).
    TableProperties,
    /// Paragraph indentation options dialog.
    Indentation,
    /// Custom line & paragraph spacing dialog.
    CustomSpacing,
    /// Word's Font dialog: the font, its style and size, the underline and the effects.
    Font,
    /// Word's Paragraph dialog: the alignment, the indents, the spacing and the breaks.
    Paragraph,
    /// Word count dialog.
    WordCount,
    /// Search-the-menus command palette.
    MenuSearch,
    /// Keyboard shortcuts dialog.
    KeyboardShortcuts,
    /// The card of a new comment.
    CommentDraft,
    /// The dialog of the text that describes a picture or a shape.
    AltText,
    /// Word's Split Cells dialog: how many columns and rows each selected table cell becomes,
    /// and Merge cells before split.
    SplitCells,
    /// Word's Delete Cells dialog: whether the cells after the selected ones shift left or up,
    /// or their whole rows or columns go.
    DeleteCells,
    /// Word's Text Direction dialog of table cells: the turned direction of their text.
    TextDirection,
    /// The Layout dialog of a picture or a shape: its position, its text wrapping and its size.
    ObjectLayout,
    /// The dialog of a new caption.
    InsertCaption,
}

/// The text that an input method composes (**IME composition**): it stands in the document as
/// text of the current version, which the editor underlines, and its transactions make one step
/// of the history with the text that commits it; cancelling it undoes that step.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImeComposition {
    /// The text composed so far.
    pub text: String,
    /// The caret's byte offset in `text`, if the input method gives one.
    pub cursor_utf8: Option<usize>,
    /// Where the composed text stands in the current version.
    pub range: EditRange,
}

/// Non-document editor view flags kept on [`super::EditorSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "EditorViewState holds independent UI toggle flags"
)]
pub struct EditorViewState {
    /// Whether horizontal and vertical rulers are visible (off by default).
    pub show_ruler: bool,
    /// Whether non-printing formatting marks (`¶`, spaces, tabs) are visible.
    pub show_formatting_marks: bool,
    /// Whether the white space between the pages is hidden: each page shows its content alone,
    /// with a line between two pages.
    pub hide_white_space: bool,
    /// Whether menu bar and header are collapsed (`Ctrl+F1`).
    pub compact_chrome: bool,
    /// Whether the word count status pill is shown while typing.
    pub show_word_count_pill: bool,
    /// Whether typed text takes the place of the characters after the caret (**Overtype**).
    pub overtype: bool,
    /// Whether Format Painter paints the text that the person selects next.
    pub paint_format: PaintFormat,
    /// Active canvas zoom setting.
    pub zoom: ZoomLevel,
    /// Active UI theme mode.
    pub theme: ThemeMode,
    /// The unit of the rulers' marks and of the dialogs' lengths.
    pub unit: MeasurementUnit,
    /// Currently open dialog or popover, if any.
    pub active_dialog: Option<UiDialog>,
    /// The line that the table border commands draw.
    pub border_pen: BorderPen,
    /// How the session takes the person's edits.
    pub editing_mode: EditingMode,
    /// When the review panel shows.
    pub review_panel: ReviewPanelMode,
    /// How the pages show the tracked changes.
    pub markup_display: MarkupDisplay,
}

impl Default for EditorViewState {
    fn default() -> Self {
        Self {
            show_ruler: true,
            show_formatting_marks: false,
            hide_white_space: false,
            compact_chrome: false,
            show_word_count_pill: true,
            overtype: false,
            paint_format: PaintFormat::Off,
            zoom: ZoomLevel::Actual,
            theme: ThemeMode::System,
            unit: MeasurementUnit::Inches,
            active_dialog: None,
            border_pen: BorderPen::default(),
            editing_mode: EditingMode::default(),
            review_panel: ReviewPanelMode::default(),
            markup_display: MarkupDisplay::default(),
        }
    }
}

/// The widths that a border pen takes, in eighths of a point (`w:sz`): from a quarter of a point
/// to 12 points, as Word's borders.
pub const BORDER_PEN_WIDTHS: std::ops::RangeInclusive<u8> = 2..=96;

/// The width of Word's pen when a session starts, in eighths of a point: half a point.
const DEFAULT_PEN_WIDTH: u8 = 4;

/// The line that the table border commands draw (**border pen**), as the pen of Word's table
/// borders: its style, or none to take borders away, its width and its color. A session starts
/// with Word's pen, a single line half a point wide of the automatic color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BorderPen {
    /// The style of the line, or `None` for no line.
    pub style: Option<BorderStyle>,
    /// The width of the line in eighths of a point (`w:sz`), within [`BORDER_PEN_WIDTHS`].
    pub width_eighth_points: u8,
    /// The color of the line, or `None` for automatic.
    pub color: Option<[u8; 3]>,
}

impl BorderPen {
    /// The line that the pen draws, or none when it takes borders away.
    #[must_use]
    pub fn line(self) -> Option<BorderLine> {
        let style = self.style?;
        let width = Length::from_eighth_points(i64::from(self.width_eighth_points))?;
        Some(BorderLine::new(style, width, Length::ZERO, self.color))
    }
}

impl Default for BorderPen {
    fn default() -> Self {
        Self {
            style: Some(BorderStyle::Lines(LineStyle::Single)),
            width_eighth_points: DEFAULT_PEN_WIDTH,
            color: None,
        }
    }
}

/// Outcome returned when an [`EditorCommand`] succeeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    /// Command was a valid no-op (e.g., Backspace at story start, cancelling an empty IME).
    NoOp,
    /// Document AST changed and revision incremented.
    DocumentChanged {
        /// New document revision number.
        revision: u64,
    },
    /// Only selection or find-match highlight moved (document bytes unchanged).
    SelectionChanged,
    /// The fragment that `Copy` or `Cut` copied (with the document changed for `Cut`).
    Clipboard {
        /// The fragment to write to the platform clipboard in its formats.
        payload: Fragment,
        /// Whether the document was also mutated (`true` for `Cut`, `false` for `Copy`).
        mutated: bool,
    },
    /// Result of `ReplaceAll`, giving the number of replaced occurrences.
    Replaced {
        /// Number of matches replaced in a single undo step.
        count: usize,
    },
    /// View state or dialog visibility updated.
    ViewUpdated,
    /// Host should immediately flush a save of the current document bytes.
    SaveRequested,
}

/// Single typed operation enum routed through [`super::EditorSession::dispatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorCommand {
    // --- History & Save ---
    /// Undo the last editing step (`Ctrl+Z`).
    Undo,
    /// Redo the last undone step (`Ctrl+Y`).
    Redo,
    /// Undo this many of the last editing steps, as the list of Word's Undo button does.
    UndoSteps(usize),
    /// Redo this many of the last undone steps.
    RedoSteps(usize),
    /// Request an immediate save through the host (`Ctrl+S`).
    SaveNow,

    // --- Text Editing & Selection ---
    /// Insert plain text at the current selection (replacing any non-collapsed selection).
    InsertText(String),
    /// Replace a specific explicit range with `text`.
    ReplaceRange {
        /// Target range to replace.
        range: EditRange,
        /// Replacement UTF-8 text.
        text: String,
    },
    /// Delete backward (`Backspace`).
    DeleteBackward,
    /// Delete forward (`Delete`).
    DeleteForward,
    /// Delete to the start of the previous word (`Ctrl+Backspace`).
    DeleteWordBackward,
    /// Delete to the start of the next word (`Ctrl+Delete`).
    DeleteWordForward,
    /// Delete the active selection (`Edit > Delete`).
    DeleteSelection,
    /// Split the current paragraph (`Enter`).
    SplitParagraph,
    /// Insert a soft line break (`Shift+Enter`).
    InsertLineBreak,
    /// Insert an explicit page break (`Ctrl+Enter`).
    InsertPageBreak,
    /// Insert an explicit column break (`Ctrl+Shift+Enter`).
    InsertColumnBreak,
    /// Insert a standard horizontal rule paragraph (`Insert > Horizontal line`).
    InsertHorizontalLine,
    /// Insert an editable `rows` x `cols` table at the current selection.
    InsertTable {
        /// Number of rows (`1..=20`).
        rows: usize,
        /// Number of columns (`1..=20`).
        cols: usize,
    },
    /// Insert an inline PNG, JPEG, GIF, WebP or SVG image at the current selection.
    InsertImage {
        /// Raw encoded image bytes (PNG, JPEG, GIF, WebP or SVG).
        bytes: Vec<u8>,
        /// Optional source filename for alt/display metadata.
        filename: Option<String>,
    },
    /// Insert or delete rows or columns of the table at the selection, or delete the table.
    EditTable(TableEdit),
    /// Move the right border of the table cell that holds `at`, a line of its table's grid, by
    /// `change_twips`, to the right for a positive move, as one undo step: the column on the
    /// left of the line grows and the column on its right shrinks by as much, or at the table's
    /// right edge the table grows or shrinks. The selection stays.
    ResizeTableColumn {
        /// A place in the cell.
        at: EditPosition,
        /// The move of the border, in twips.
        change_twips: i32,
    },
    /// Set the height of the row of the table cell that holds `at` to `height_twips`, as one
    /// undo step: its exact height when the row has one, else its least height. The selection
    /// stays.
    ResizeTableRow {
        /// A place in a cell of the row.
        at: EditPosition,
        /// The height of the row, in twips.
        height_twips: u32,
    },
    /// Set the size of the table cells of the selection, from the cell of its start to the cell
    /// of its end, and whether their rows repeat as header rows, as one undo step, as the boxes
    /// of Word's cell size and the OK of Table Properties do: each row of the selection takes
    /// the height `height_twips`, its exact height when the row has one, else its least height;
    /// each cell of the selection's first row takes the width `width_twips`, and the table grows
    /// or shrinks by the change, the other columns keeping their widths; the rows repeat at the
    /// top of each page for `header_rows` of `Some(true)`, as Repeat as header row at the top of
    /// each page sets them. `None` keeps that size or that choice. The selection stays.
    SetCellSize {
        /// The height of each row, in twips.
        height_twips: Option<u32>,
        /// The width of each cell of the first row, in twips.
        width_twips: Option<u32>,
        /// Whether the rows repeat at the top of each page.
        header_rows: Option<bool>,
    },
    /// Set the borders `sides` of the table cells of the selection, from the cell of its start
    /// to the cell of its end, to `line`, or to no line for `None`, as one undo step. The cells
    /// beside the selection take the line on their sides that face it. The selection stays.
    SetCellBorders {
        /// The sides of the cells that change.
        sides: CellBorderSides,
        /// The line of those sides.
        line: Option<BorderLine>,
    },
    /// Set the borders `sides` of the table cells of the selection to the line of the session's
    /// border pen ([`EditorViewState::border_pen`]), or to no line when the pen has none, as
    /// [`EditorCommand::SetCellBorders`] does.
    ApplyBorderPen(CellBorderSides),
    /// Handle `Tab`: in a table cell, select the next cell's contents, or add a row after the
    /// table's last cell and move into its first cell; elsewhere list demote, first-line indent
    /// at paragraph start, or literal tab.
    InsertTab,
    /// Handle `Shift+Tab`: in a table cell, select the previous cell's contents; elsewhere list
    /// promote or outdent.
    OutdentTab,
    /// Insert a tab character (`Ctrl+Tab`), which also types a tab in a table cell, where `Tab`
    /// moves to the next cell.
    InsertTabCharacter,
    /// Select the entire active story (`Ctrl+A`).
    SelectAll,
    /// Update the active caret or selection.
    SetSelection(Selection),
    /// Selects the text of several places of one story (**Selected ranges**), as a column of
    /// text or a drag with the command key does.
    SetSelections {
        /// The selection that the caret keys move.
        main: Selection,
        /// What is selected besides it. No two ranges share text.
        others: Vec<EditRange>,
    },
    /// Puts the caret into a story, such as the header of a double click: at its start, in a note
    /// after its mark.
    EnterStory(StoryKey),
    /// Puts the caret back into the body, as Word's Close Header and Footer does: from a note
    /// after its reference, and else where it last stood there.
    LeaveStory,
    /// Opens the header that the section of the caret shows on the pages, or gives it a new one,
    /// as Word's Edit Header does.
    InsertHeader(HeaderPages),
    /// Opens the footer that the section of the caret shows on the pages, or gives it a new one.
    InsertFooter(HeaderPages),
    /// Takes the header that the section of the caret shows on the pages from the section that
    /// names it, as Word's Remove Header does, and puts the caret back into the body when it
    /// stood in that header.
    RemoveHeader(HeaderPages),
    /// Takes the footer that the section of the caret shows on the pages from the section that
    /// names it, as [`EditorCommand::RemoveHeader`] takes the header.
    RemoveFooter(HeaderPages),
    /// Gives the first page of the section of the caret a header and a footer of its own, or
    /// takes that from it, as Word's Different First Page does.
    SetOwnFirstPage(bool),
    /// Gives the even pages of every section headers and footers of their own, or takes that
    /// from them, as Word's Different Odd & Even Pages does.
    SetEvenAndOddHeaders(bool),
    /// Inserts a footnote at the end of the selection, with the caret in it.
    InsertFootnote,
    /// Inserts an endnote at the end of the selection, with the caret in it.
    InsertEndnote,
    /// Update live IME pre-edit text without mutating the document or undo stack.
    ImePreedit {
        /// Marked pre-edit text.
        text: String,
        /// Caret UTF-8 byte offset within `text`.
        cursor_utf8: Option<usize>,
    },
    /// Commit an IME composition as a single atomic undo step.
    ImeCommit(String),
    /// Cancel an active IME composition with zero change to document or undo history.
    ImeCancel,

    // --- Clipboard ---
    /// Copy the active selection to a [`Fragment`] in the clipboard's formats (`Ctrl+C`).
    Copy,
    /// Cut the active selection (copy + delete in a single undo step, `Ctrl+X`).
    Cut,
    /// Paste a fragment from the clipboard (`Ctrl+V`).
    Paste(Fragment),
    /// Paste the fragment's plain text only, with the formatting at the caret (`Ctrl+Shift+V`).
    PasteTextOnly(Fragment),
    /// Paste the fragment in the look of the text around the caret, with its emphasis, such as
    /// bold and italic words.
    PasteMerged(Fragment),
    /// Paste the text that was just pasted again in this format, in place of the paste
    /// (`EditorSession::paste_offer`).
    SetPasteFormat(PasteFormat),
    /// Open the choices of the paste options, or close the open ones. The view that shows them
    /// keeps which it is.
    TogglePasteOptions,
    /// Move the selected text to a place outside it, as a drag of it does, as one undo step.
    /// Selected whole cells, other than whole rows, columns or the table, move their contents
    /// into the cells of a block of the same shape whose first cell holds the place, in place of
    /// what those cells held, and leave their own cells empty.
    MoveSelection {
        /// The place that the text goes to.
        to: EditPosition,
        /// Whether the text stays where it was too, as a drag with `Ctrl` held says.
        copy: bool,
    },

    // --- Pictures and shapes ---
    /// Change a picture or a shape, as one undo step. The selection stays.
    EditObject {
        /// The drawing (`PlacedObject::node`).
        object: NodeKey,
        /// The changes, in their order.
        changes: Vec<ObjectChange>,
    },
    /// Copy a picture or a shape to the clipboard, and delete it for `cut`, as one undo step.
    CopyObject {
        /// The drawing (`PlacedObject::node`).
        object: NodeKey,
        /// Whether the drawing goes.
        cut: bool,
    },
    /// Do this with the picture or the shape that is selected on the page. The selected object
    /// and its place are the editor view's, so the session leaves the command to the view.
    ChangeSelectedObject(ObjectAction),
    /// Open the dialog of the text that describes the selected picture or shape.
    OpenAltText,
    /// Draw a shape or a text box of Word's size for a click, in front of the text at the
    /// paragraph of the caret. The caret then stands in a new text box.
    InsertShape(ShapeKind),
    /// Change several pictures and shapes, each by its own changes, as one undo step. The
    /// selection stays.
    EditObjects(Vec<(NodeKey, Vec<ObjectChange>)>),
    /// Put two or more floating drawings into one group, as one undo step.
    GroupObjects {
        /// The drawings, each with the place of its frame on the page.
        members: Vec<GroupMember>,
        /// Where the top left corner of the group goes.
        at: ObjectPlace,
    },
    /// Insert the caption of a figure or a table, whose number comes from a field.
    InsertCaption {
        /// The label, such as `Figure`, which also names the sequence of the numbers.
        label: String,
        /// The text after the number; it may be empty.
        text: String,
        /// Whether it goes above its figure or table, and not below.
        above: bool,
        /// Where it goes; none for the table of the selection, or else its paragraph. The view
        /// that shows the selected object gives the object's place.
        place: Option<CaptionPlace>,
    },
    /// Open the Layout dialog of the selected picture or shape.
    OpenObjectLayout,
    /// Open the dialog of a new caption.
    OpenInsertCaption,

    // --- Character Formatting ---
    /// Toggle bold (`Ctrl+B`).
    ToggleBold,
    /// Toggle italic (`Ctrl+I`).
    ToggleItalic,
    /// Toggle single underline (`Ctrl+U`).
    ToggleUnderline,
    /// Toggle strikethrough.
    ToggleStrikethrough,
    /// Toggle superscript (`Ctrl+Shift+=`).
    ToggleSuperscript,
    /// Toggle subscript (`Ctrl+=`).
    ToggleSubscript,
    /// Set font family name.
    SetFontFamily(String),
    /// Set font size in half-points (`2..=3276`, e.g. `22` = 11 pt).
    SetFontSize(u32),
    /// Step font size up along Word's standard ladder (`Ctrl+Shift+.`).
    GrowFont,
    /// Step font size down along Word's standard ladder (`Ctrl+Shift+,`).
    ShrinkFont,
    /// Increase font size by 1 point (`Ctrl+]`).
    GrowFontOnePoint,
    /// Decrease font size by 1 point (`Ctrl+[`).
    ShrinkFontOnePoint,
    /// Set text RGB hex color (6 hex digits) or `None` for Automatic.
    SetTextColor(Option<String>),
    /// Set text highlight color or `None` for No Color.
    SetHighlight(Option<HighlightColor>),
    /// Set in one undo step the character formats that an apply of Word's Font dialog
    /// changes, and no other ([`FontChanges`]).
    ChangeFont(FontChanges),
    /// Reset direct character formatting (`Ctrl+Space`).
    ResetCharacterFormatting,
    /// Reset paragraph formatting (`Ctrl+Q`).
    ResetParagraphFormatting,
    /// Clear both character and paragraph direct formatting.
    ClearFormatting,
    /// Copy run and paragraph formatting at the caret/selection (`Alt+Ctrl+C`).
    CopyFormatting,
    /// Apply previously copied formatting to the active selection or word/paragraph (`Alt+Ctrl+V`).
    PasteFormatting,
    /// Toggle one-shot Format Painter toolbar mode (copies format when turning on, cancels when off).
    TogglePaintFormat,
    /// Copy the formatting at the selection and paint every next selection with it until
    /// [`Self::CancelPaintFormat`], as a double click on Word's Format Painter does.
    LockPaintFormat,
    /// Cancel armed Format Painter mode (`Escape`) without modifying the document.
    CancelPaintFormat,

    // --- Paragraph, Lists & Tabs ---
    /// Apply a built-in paragraph style (`Normal`, `Title`, `Subtitle`, `Heading 1` to `Heading 6`,
    /// `List Bullet`).
    ApplyStyle(BuiltInStyle),
    /// Set paragraph horizontal alignment (`Ctrl+L/E/R/J`).
    Align(Alignment),
    /// Increase indent or list nesting level (`Ctrl+M`).
    IncreaseIndent,
    /// Decrease indent or list nesting level (`Ctrl+Shift+M`).
    DecreaseIndent,
    /// Set explicit paragraph indents in twips.
    SetIndents {
        /// Left indent in twips.
        left_twips: Option<i32>,
        /// Right indent in twips.
        right_twips: Option<i32>,
        /// First-line (positive) or hanging (negative) indent in twips.
        first_line_twips: Option<i32>,
    },
    /// Set line spacing to a standard preset.
    SetLineSpacing(LineSpacingPreset),
    /// Set custom line spacing and space before/after in twips.
    SetCustomSpacing {
        /// Line spacing rule.
        line_spacing: Option<LineSpacing>,
        /// Space before paragraph in twips.
        space_before_twips: Option<u32>,
        /// Space after paragraph in twips.
        space_after_twips: Option<u32>,
    },
    /// Set paragraph line spacing and space before/after in twips (dialog apply alias).
    SetParagraphSpacing {
        /// Line spacing rule.
        line_spacing: Option<LineSpacing>,
        /// Space before paragraph in twips.
        space_before_twips: Option<u32>,
        /// Space after paragraph in twips.
        space_after_twips: Option<u32>,
    },
    /// Toggle 12 pt space before paragraph (`Ctrl+0`).
    ToggleSpaceBefore,
    /// Toggle 8 pt space after paragraph.
    ToggleSpaceAfter,
    /// Toggle a paragraph pagination flag.
    TogglePagination(PaginationFlag),
    /// Set in one undo step the paragraph formats that an apply of Word's Paragraph dialog
    /// changes, and no other ([`ParagraphChanges`]).
    ChangeParagraph(ParagraphChanges),
    /// Toggle bulleted list membership on the active paragraphs (`Ctrl+Shift+8`).
    ToggleBulletedList,
    /// Toggle numbered list membership on the active paragraphs (`Ctrl+Shift+7`).
    ToggleNumberedList,
    /// Apply or remove a bulleted list.
    ApplyBullets(BulletChoice),
    /// Apply or remove a numbered list.
    ApplyNumbering(NumberingChoice),
    /// Add a tab stop of a kind at a place in twips.
    AddTabStop(TabStopKind, i32),
    /// Move a tab stop from `from_twips` to `to_twips`.
    MoveTabStop {
        /// Existing stop position in twips.
        from_twips: i32,
        /// New stop position in twips.
        to_twips: i32,
    },
    /// Remove the tab stop at `position_twips`.
    RemoveTabStop(i32),

    // --- Links ---
    /// Insert a new external/internal hyperlink or edit the link at the selection.
    InsertOrEditLink {
        /// Destination URL or `#bookmark`.
        url: String,
        /// Optional display text override (used when inserting or renaming link text).
        text: Option<String>,
        /// Optional hover tooltip.
        tooltip: Option<String>,
    },
    /// Apply a hyperlink URL, display text, and tooltip from the link popover.
    ApplyLink {
        /// Destination URL or `#bookmark`.
        url: String,
        /// Optional display text override.
        text: Option<String>,
        /// Optional hover tooltip.
        tooltip: Option<String>,
    },
    /// Remove hyperlink markup at the selection while keeping its text.
    RemoveLink,
    /// Copy the active hyperlink's URL to the clipboard without mutating the document.
    CopyLink,

    // --- Page Setup ---
    /// Apply a complete [`PageSetup`] (validated before committing).
    SetPageSetup(PageSetup),
    /// Update one or more page margins in twips (from ruler drag).
    SetMargins {
        /// Top margin in twips.
        top_twips: Option<i32>,
        /// Bottom margin in twips.
        bottom_twips: Option<i32>,
        /// Left margin in twips.
        left_twips: Option<i32>,
        /// Right margin in twips.
        right_twips: Option<i32>,
    },
    /// Set equal-width section column count (`1`, `2`, or `3` columns with 0.5 in / 720 twip spacing).
    SetColumns(u8),

    // --- Find & Replace ---
    /// Set active search query and jump to the first match after the caret.
    SetFindQuery(FindQuery),
    /// Advance to the next match (wrapping around).
    FindNext,
    /// Move to the previous match (wrapping around).
    FindPrevious,
    /// Replace the active match with `replacement` and advance to the next match.
    ReplaceCurrent(String),
    /// Replace every match in the document in a single undo step.
    ReplaceAll(String),
    /// Close the find bar while preserving the current selection.
    CloseFind,

    // --- Review ---
    /// Switch the editing mode, as the person's [`EditingAccess`] allows: Suggesting turns on
    /// the tracking of the person's own edits, under their name.
    SetEditingMode(EditingMode),
    /// Show the document's tracked changes as the display says, for this person alone; the
    /// document keeps them.
    SetMarkupDisplay(MarkupDisplay),
    /// Hide or show the blocks below a heading, up to the next heading of its level or of a
    /// higher one, for this person alone; the document keeps them.
    SetHeadingCollapsed {
        /// The heading's paragraph.
        heading: NodeKey,
        /// Whether the blocks below it take no room on the pages.
        collapsed: bool,
    },
    /// Hide or show the blocks below every heading.
    SetAllHeadingsCollapsed(bool),
    /// Accept the tracked changes of the scope that the range of the text with every change shown
    /// meets, those of one listed change (`TrackedChange::shown`, `TrackedChange::scope`).
    AcceptChange(EditRange, ChangeScope),
    /// Reject the tracked changes that [`Self::AcceptChange`] takes.
    RejectChange(EditRange, ChangeScope),
    /// Accept every tracked change of the document, or every one of the author with this name.
    AcceptAllChanges(Option<String>),
    /// Reject every tracked change of the document, or every one of the author with this name.
    RejectAllChanges(Option<String>),
    /// Add a comment of the person on a tracked change, as a reply to it.
    ReplyToChange {
        /// The change's text, in the text with every change shown (`TrackedChange::shown`).
        change: EditRange,
        /// The reply's text.
        text: String,
        /// The reply's date, as `w:date` holds it, from the host's clock.
        date: Option<String>,
    },
    /// Add a comment of the person on the selection, or on the word at the caret.
    AddComment {
        /// The comment's text.
        text: String,
        /// The comment's date, as `w:date` holds it, from the host's clock.
        date: Option<String>,
    },
    /// Add a reply of the person to the thread of a comment.
    ReplyToComment {
        /// The ID of the comment that the reply answers.
        comment: String,
        /// The reply's text.
        text: String,
        /// The reply's date, as `w:date` holds it, from the host's clock.
        date: Option<String>,
    },
    /// Resolve the thread of a comment, or open it again.
    ResolveComment {
        /// The ID of the thread's comment.
        comment: String,
        /// Whether the thread is resolved.
        resolved: bool,
    },
    /// Remove a comment with every reply of its thread.
    DeleteComment(String),
    /// Open the card of a new comment on the selection, or on the word at the caret, which it
    /// selects (`Ctrl+Alt+M`); Viewing refuses it.
    OpenCommentDraft,

    // --- View & Dialog Chrome Commands ---
    /// Toggle horizontal and vertical rulers.
    ToggleRuler,
    /// Toggle non-printing formatting marks (`Ctrl+Shift+P`).
    ToggleFormattingMarks,
    /// Hide the white space between the pages, or show it again, as a double click on the gap
    /// between two pages does.
    ToggleWhiteSpace,
    /// Toggle compact chrome / hidden menus (`Ctrl+F1`).
    ToggleCompactChrome,
    /// Toggle the live word count status pill.
    ToggleWordCountPill,
    /// Switch between Insert and Overtype, where typed text takes the place of the characters
    /// after the caret, as a click on the status bar's Insert or Overtype does in Word. Viewing
    /// refuses it.
    ToggleOvertype,
    /// Open the review panel, or close it (`Ctrl+Alt+Shift+A`). The chrome, which lists the
    /// panel's items, carries it out; the session keeps the mode that results.
    ToggleReviewPanel,
    /// Set when the review panel shows.
    SetReviewPanel(ReviewPanelMode),
    /// Set canvas zoom level.
    SetZoom(ZoomLevel),
    /// Zoom in to the viewer's next zoom step. The view of the pages carries it out, as the
    /// steps follow the zoom that the pages have; the session keeps the level that results.
    ZoomIn,
    /// Zoom out to the viewer's next zoom step, as [`EditorCommand::ZoomIn`] does.
    ZoomOut,
    /// Scroll to the page with this index, 0 for the first page. The view of the pages carries
    /// it out; it changes nothing in the session.
    GoToPage(usize),
    /// Set editor theme mode.
    SetTheme(ThemeMode),
    /// Set the unit of the rulers and the dialogs' lengths.
    SetMeasurementUnit(MeasurementUnit),
    /// Set the style of the border pen, or `None` for a pen that takes borders away.
    SetBorderPenStyle(Option<BorderStyle>),
    /// Set the width of the border pen in eighths of a point; a width outside
    /// [`BORDER_PEN_WIDTHS`] changes nothing.
    SetBorderPenWidth(u8),
    /// Set the color of the border pen, or `None` for automatic.
    SetBorderPenColor(Option<[u8; 3]>),
    /// Focus the document title field.
    FocusTitle,
    /// Open the Page Setup dialog.
    OpenPageSetup,
    /// Open the Find bar (`Ctrl+F`).
    OpenFind,
    /// Open the Find and Replace bar (`Ctrl+H`).
    OpenReplace,
    /// Open the Insert/Edit Link popover (`Ctrl+K`).
    OpenLinkPopover,
    /// Open the Insert > Table grid picker.
    OpenInsertTable,
    /// Open the Table Properties dialog of the table cell at the selection.
    OpenTableProperties,
    /// Turn Word's Repeat Header Rows on for the rows of the selection, or off where they
    /// repeat already ([`super::EditorSession::header_rows`]), as one undo step.
    ToggleHeaderRows,
    /// Open the Split Cells dialog of the table cells at the selection, where Split Cells can
    /// run ([`super::EditorSession::can_edit_table`]).
    OpenSplitCells,
    /// Open the Delete Cells dialog of the table cells at the selection, where one of its
    /// choices can run. Backspace on selected cells opens it, as in Word.
    OpenDeleteCells,
    /// Open the Text Direction dialog of the table cells at the selection, where a change of
    /// their text direction can run.
    OpenTextDirection,
    /// Open the platform file picker to insert an image (`Insert > Image`). The host carries it
    /// out and inserts the chosen file with [`EditorCommand::InsertImage`]; the edit session
    /// itself has no picker, and changes nothing for it.
    OpenInsertImage,
    /// Open the Indentation Options dialog.
    OpenIndentation,
    /// Open the Custom Spacing dialog.
    OpenSpacing,
    /// Open Word's Font dialog.
    OpenFont,
    /// Open Word's Paragraph dialog.
    OpenParagraph,
    /// Open the Word Count dialog (`Ctrl+Shift+G`).
    OpenWordCount,
    /// Open Search the Menus (`Alt+Q`).
    OpenMenuSearch,
    /// Open the Keyboard Shortcuts dialog (`Ctrl+/`).
    OpenShortcuts,
    /// Close any open modal dialog or popover.
    CloseDialog,
}

/// Makes [`EditorCommandKind`], with one kind for each variant of [`EditorCommand`] named in its
/// list, and [`EditorCommand::kind`], whose match names each variant: a variant of the command
/// that the list leaves out stops the build at that match.
macro_rules! command_kinds {
    ($($kind:ident),+ $(,)?) => {
        /// The kind of an [`EditorCommand`] (**Command kind**): its variant without its data.
        ///
        /// It is not `#[non_exhaustive]`: a match on it in another crate names every kind, so
        /// that a new command stops the build of each table of commands until the table has it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum EditorCommandKind {
            $(
                #[doc = concat!("[`EditorCommand::", stringify!($kind), "`].")]
                $kind,
            )+
        }

        impl EditorCommandKind {
            /// Every kind, in the order of the variants of [`EditorCommand`].
            pub const ALL: &'static [Self] = &[$(Self::$kind),+];
        }

        impl EditorCommand {
            /// The command's kind.
            #[must_use]
            pub const fn kind(&self) -> EditorCommandKind {
                match self {
                    $(Self::$kind { .. } => EditorCommandKind::$kind,)+
                }
            }
        }
    };
}

command_kinds! {
    Undo, Redo, UndoSteps, RedoSteps, SaveNow, InsertText, ReplaceRange, DeleteBackward, DeleteForward,
    DeleteWordBackward, DeleteWordForward, DeleteSelection, SplitParagraph, InsertLineBreak,
    InsertPageBreak, InsertColumnBreak, InsertHorizontalLine, InsertTable, InsertImage, EditTable,
    ResizeTableColumn, ResizeTableRow, SetCellSize, SetCellBorders, ApplyBorderPen, InsertTab,
    OutdentTab, InsertTabCharacter,
    SelectAll, SetSelection, SetSelections, EnterStory, LeaveStory, InsertHeader, InsertFooter, RemoveHeader,
    RemoveFooter, SetOwnFirstPage, SetEvenAndOddHeaders, InsertFootnote, InsertEndnote,
    ImePreedit, ImeCommit, ImeCancel, Copy, Cut, Paste, PasteTextOnly,
    PasteMerged, SetPasteFormat, TogglePasteOptions, MoveSelection, EditObject, CopyObject, ChangeSelectedObject,
    OpenAltText, InsertShape, EditObjects, GroupObjects, InsertCaption, OpenObjectLayout, OpenInsertCaption,
    ToggleBold, ToggleItalic, ToggleUnderline, ToggleStrikethrough, ToggleSuperscript,
    ToggleSubscript, SetFontFamily, SetFontSize, GrowFont, ShrinkFont, GrowFontOnePoint,
    ShrinkFontOnePoint, SetTextColor, SetHighlight, ChangeFont, ResetCharacterFormatting,
    ResetParagraphFormatting, ClearFormatting, CopyFormatting, PasteFormatting, TogglePaintFormat,
    LockPaintFormat,
    CancelPaintFormat, ApplyStyle, Align, IncreaseIndent, DecreaseIndent, SetIndents,
    SetLineSpacing, SetCustomSpacing, SetParagraphSpacing, ToggleSpaceBefore, ToggleSpaceAfter,
    TogglePagination, ChangeParagraph, ToggleBulletedList, ToggleNumberedList, ApplyBullets,
    ApplyNumbering,
    AddTabStop, MoveTabStop, RemoveTabStop, InsertOrEditLink, ApplyLink, RemoveLink, CopyLink,
    SetPageSetup, SetMargins, SetColumns, SetFindQuery, FindNext, FindPrevious, ReplaceCurrent,
    ReplaceAll, CloseFind, SetEditingMode, SetMarkupDisplay,
    SetHeadingCollapsed, SetAllHeadingsCollapsed, AcceptChange, RejectChange,
    AcceptAllChanges, RejectAllChanges, ReplyToChange, AddComment,
    ReplyToComment, ResolveComment, DeleteComment, OpenCommentDraft, ToggleRuler, ToggleFormattingMarks, ToggleWhiteSpace, ToggleCompactChrome,
    ToggleWordCountPill, ToggleOvertype, ToggleReviewPanel, SetReviewPanel, SetZoom, ZoomIn, ZoomOut, GoToPage, SetTheme, SetMeasurementUnit,
    SetBorderPenStyle, SetBorderPenWidth, SetBorderPenColor,
    FocusTitle, OpenPageSetup, OpenFind, OpenReplace, OpenLinkPopover, OpenInsertTable,
    OpenTableProperties, ToggleHeaderRows, OpenSplitCells, OpenDeleteCells, OpenTextDirection,
    OpenInsertImage, OpenIndentation, OpenSpacing, OpenFont, OpenParagraph, OpenWordCount,
    OpenMenuSearch, OpenShortcuts,
    CloseDialog,
}

/// A paragraph's property of pagination that a command turns on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaginationFlag {
    /// Keep the paragraph on the page of the next one (`w:keepNext`).
    KeepWithNext,
    /// Keep the paragraph's lines on one page (`w:keepLines`).
    KeepLinesTogether,
    /// Keep a paragraph's first and last lines from standing alone on a page
    /// (`w:widowControl`).
    WidowOrphanControl,
    /// Start the paragraph on a new page (`w:pageBreakBefore`).
    PageBreakBefore,
}

/// The character formats that one apply of Word's Font dialog sets (**Font changes**): each
/// format that is `Some` becomes that value on the text that the selection formats, and each
/// that is `None` stays as the text has it, as the dialog leaves a format that the person did not
/// change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FontChanges {
    /// The font family of the Latin slots, and of the East Asian slot for an East Asian font, as
    /// [`EditorCommand::SetFontFamily`] gives it.
    pub family: Option<String>,
    /// The size in half points (`2..=3276`).
    pub size_half_pt: Option<u32>,
    /// Bold.
    pub bold: Option<bool>,
    /// Italic.
    pub italic: Option<bool>,
    /// The kind of the underline, [`Underline::None`] for none.
    pub underline: Option<Underline>,
    /// One line through the text (`w:strike`).
    pub strike: Option<bool>,
    /// Two lines through the text (`w:dstrike`).
    pub double_strike: Option<bool>,
    /// Superscript, subscript or the baseline.
    pub vertical_align: Option<VerticalAlign>,
    /// Small capitals (`w:smallCaps`).
    pub small_caps: Option<bool>,
    /// All capitals (`w:caps`).
    pub caps: Option<bool>,
    /// Hidden text (`w:vanish`).
    pub hidden: Option<bool>,
}

/// The paragraph formats that one apply of Word's Paragraph dialog sets (**Paragraph
/// changes**): each format that is `Some` becomes that value on the selected paragraphs, and
/// each that is `None` stays as the paragraphs have it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphChanges {
    /// The alignment.
    pub alignment: Option<Alignment>,
    /// The left indent in twips.
    pub left_twips: Option<i32>,
    /// The right indent in twips.
    pub right_twips: Option<i32>,
    /// The first-line (more than zero) or hanging (less than zero) indent in twips.
    pub first_line_twips: Option<i32>,
    /// The spacing of the lines.
    pub line_spacing: Option<LineSpacing>,
    /// The space before the paragraphs in twips.
    pub space_before_twips: Option<u32>,
    /// The space after the paragraphs in twips.
    pub space_after_twips: Option<u32>,
    /// Keep with next (`w:keepNext`).
    pub keep_with_next: Option<bool>,
    /// Keep lines together (`w:keepLines`).
    pub keep_lines_together: Option<bool>,
    /// Widow and orphan control (`w:widowControl`).
    pub widow_control: Option<bool>,
    /// Page break before (`w:pageBreakBefore`).
    pub page_break_before: Option<bool>,
}

/// The bullets of Word's bullet library that a command applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BulletChoice {
    /// The filled round bullet of the library's bullet list.
    #[default]
    Disc,
    /// No bullets: the paragraphs leave their list.
    None,
}

/// The numbers of Word's numbering library that a command applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberingChoice {
    /// Arabic numbers followed by a period: 1. 2. 3.
    #[default]
    Decimal,
    /// No numbers: the paragraphs leave their list.
    None,
}

/// A change of the rows or columns of the table at the selection, or of the whole table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TableEdit {
    /// Insert a row above the rows of the selection.
    InsertRowAbove,
    /// Insert a row below the rows of the selection.
    InsertRowBelow,
    /// Insert a column left of the columns of the selection.
    InsertColumnLeft,
    /// Insert a column right of the columns of the selection.
    InsertColumnRight,
    /// Delete the rows of the selection.
    DeleteRow,
    /// Delete the columns of the selection.
    DeleteColumn,
    /// Delete the table.
    DeleteTable,
    /// Merge the cells of the selection's block into one cell, as Word's Merge Cells does: the
    /// first cell holds the texts of the others on lines of their own. Refused for a block of
    /// one cell.
    MergeCells,
    /// Split each cell of the selection's block, or the one cell that its cells merge into
    /// first when `merge`, into `columns` cells across and `rows` down, as Word's Split Cells
    /// does (**Cell split**).
    SplitCells {
        /// The cells across that each cell becomes.
        columns: usize,
        /// The cells down that each cell becomes.
        rows: usize,
        /// Whether the block's cells merge into one cell first, as the dialog's Merge cells
        /// before split.
        merge: bool,
    },
    /// Delete the cells of the selection's block as Word's Delete Cells does with the choice
    /// `deletion` (**Cell deletion**).
    DeleteCells {
        /// What goes and what moves.
        deletion: CellDeletion,
    },
    /// Split the table above the row of the selection's first cell, as Word's Split Table
    /// (Ctrl+Shift+Enter) does (**Table split**).
    SplitTable,
    /// Make the rows of the selection repeat at the top of each page when `repeat`, or stop
    /// them, as Word's Repeat Header Rows does: [`super::EditorSession::header_rows`] says
    /// whether the command is on and whether it can run.
    RepeatHeaderRows {
        /// Whether the rows repeat.
        repeat: bool,
    },
    /// Turn the text of the cells of the selection's block, or make it upright for none, as
    /// Word's Text Direction does (**Cell text direction**).
    TextDirection {
        /// The direction, or none for upright text.
        direction: Option<CellTextDirection>,
    },
    /// Give the columns of the selection's block, or of the whole table at a caret, equal
    /// shares of their width, as Word's Distribute Columns does.
    DistributeColumns,
    /// Give each row of the selection's block, or of the whole table at a caret, the height
    /// `height_twips` by its height rule, as Word's Distribute Rows does with the mean of the
    /// rows' heights: [`crate::Viewer::distribute_rows`] gives the command with that height.
    DistributeRows {
        /// The height of each row, in twips.
        height_twips: u32,
    },
    /// Fit the table's columns to their contents, as Word's AutoFit Contents does.
    AutoFitContents,
    /// Fit the table to the width of the text, as Word's AutoFit Window does.
    AutoFitWindow,
    /// Fix the widths of the table's columns, as Word's Fixed Column Width does.
    FixedColumnWidth,
    /// Make the table `width_twips` wide, each column keeping its share of the width, as the
    /// resize handle of a table does across.
    ResizeTable {
        /// The width of the table, in twips.
        width_twips: u32,
    },
    /// Move the table by `x_twips` to the right and `y_twips` down, as the move handle of a
    /// table does: a table on its line becomes a floating table on the text.
    MoveTable {
        /// The move to the right, in twips.
        x_twips: i32,
        /// The move down, in twips.
        y_twips: i32,
    },
}

/// What to do with the picture or the shape that is selected on the page
/// ([`EditorCommand::ChangeSelectedObject`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectAction {
    /// Set how the text flows around it. One that stood in line with the text floats where it
    /// stood.
    Wrap(ObjectWrap),
    /// Let it move with the text of its paragraph, or for `false` keep its place on the page.
    MoveWithText(bool),
    /// Move it in the order of the drawings that lie over each other.
    Order(ObjectOrder),
    /// Start or end the crop mode of a picture.
    Crop,
    /// Pick a file whose picture takes its place.
    ChangePicture,
    /// Describe it by this text.
    AltText(String),
    /// Start or end the edit of the outline that the text follows around it (**Wrap point**).
    EditWrapPoints,
    /// Put the selected objects into one group.
    Group,
    /// Take the selected group apart.
    Ungroup,
    /// Make these changes of it in one step, such as a picture style or those of the Layout
    /// dialog. A wrap without a place floats it where it stands.
    Change(Vec<ObjectChange>),
}

/// One change of a picture or a shape ([`EditorCommand::EditObject`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectChange {
    /// Give it a size.
    Size {
        /// The width before its turn.
        width: Length,
        /// The height before its turn.
        height: Length,
    },
    /// Turn it to this many 60,000ths of a degree, clockwise.
    Rotation(i64),
    /// Move it along the text or to a place on its page.
    Place(ObjectPlace),
    /// Set how the text flows around it.
    Wrap {
        /// The wrap.
        wrap: ObjectWrap,
        /// Its place on the page, which one that stood in line with the text needs to float.
        at: Option<ObjectPlace>,
    },
    /// Cut the sides of its picture.
    Crop {
        /// The part that each side cuts off, in 1,000ths of a percent of the picture's side.
        crop: Edges<i64>,
        /// The width of what is left.
        width: Length,
        /// The height of what is left.
        height: Length,
    },
    /// Move it in the order of the drawings that lie over each other.
    Order(ObjectOrder),
    /// Describe it by this text.
    AltText(String),
    /// Show the picture of this image file in its place.
    Picture(Vec<u8>),
    /// Set the corners of the outline that the text follows around it; none for its whole frame.
    WrapPoints(Option<Vec<WrapPoint>>),
    /// Put it at a place of an area of the page, with the choices of the Position tab.
    Position(ObjectPosition),
    /// Set the sides on which text runs, and its distances from the text.
    TextWrapping {
        /// The sides.
        sides: WrapSides,
        /// The distance of the text from each edge.
        distances: Edges<Length>,
    },
    /// Lock the ratio of its width and its height, or free it.
    KeepAspect(bool),
    /// Give its picture a style of Word's gallery; none for a plain picture.
    PictureStyle(Option<PictureStyle>),
    /// Give its picture a border; none takes it away.
    PictureBorder(Option<PictureBorder>),
    /// Take the group apart, whose frame's top left corner stands here before its turn.
    Ungroup(ObjectPlace),
    /// Delete it.
    Delete,
}
