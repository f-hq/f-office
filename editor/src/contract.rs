//! Shared pure-Rust editor contracts re-exported for UI lanes and host shells.
//!
//! All editing commands, selections, formatting snapshots, host actions, and typed refusals come
//! directly from `f-office-docs::editor` and from the document model of the transactions of
//! `f-office`, with zero UI mocks or duplicate definitions.

pub use f_office::transaction::{
    AcrossAlign, AcrossFrom, Affinity, AxisPlace, BreakKind, BuiltInStyle, CaptionPlace,
    CellBorderSides, CellDeletion, CellTextDirection, ChangeScope, CommentThread, DownAlign,
    DownFrom, EditPosition, EditRange, FindQuery, FirstLine, FormatChange, Fragment, GroupMember,
    HeaderPages, ListKind, NodeKey, ObjectKind, ObjectOrder, ObjectPlace, ObjectPosition,
    ObjectProperties, ObjectWrap, PageOrientation, PageSetup, PasteFormat, PictureBorder,
    PictureStyle, PlacedObject, Refusal, SavedPicture, SelectionFormat, ShapeKind, SourceDocument,
    StoryKey, TabStop, TabStopKind, TablePart, ThreadComment, TrackedChange, TrackedChangeKind,
    TriState, WordCount, WrapPoint, WrapSides,
};
pub use f_office::{
    Alignment, BorderStyle, DashStyle, HighlightColor, LineSpacing, LineStyle, Strike, Underline,
    VerticalAlign,
};
pub use f_office_docs::editor::{
    BORDER_PEN_WIDTHS, BorderPen, BulletChoice, CommandOutcome, DocHost, EditRefusal, EditStep,
    EditingAccess, EditingMode, EditorCommand, EditorCommandKind, EditorSession, EditorViewState,
    FontChanges, HostAction, HostActionKind, HostCapabilities, ImeComposition, LayoutHost,
    LineSpacingPreset, MarkupDisplay, MeasurementUnit, NullHost, NumberingChoice, ObjectAction,
    ObjectChange, ObjectStep, PaginationFlag, PaintFormat, ParagraphChanges, ReviewPanelMode,
    Selection, SourceHost, SyncStatus, TableEdit, ThemeMode, UiDialog, ZoomLevel,
};
pub use f_office_docs::{
    CaretMove, Down, DrawRequest, Frame, Handled, Highlight, HitKind, PageBox, PageLink, PagePoint,
    PointerEvent, PointerKind, Rect, ScrollBlock, ShownHighlight, ShownPage, StoryOffset,
    TextPlace, TextRange, Unit, Viewer, Words, Zoom,
};
