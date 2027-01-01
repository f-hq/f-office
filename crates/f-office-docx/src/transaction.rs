//! The one engine of the edits of a document's source (**Transaction**). Every edit, of the
//! editor, of `foffice` or of an MCP tool, changes the XML of the document's parts through it,
//! as one transaction that either makes a new version of the source or leaves the version as it
//! was. A transaction gives its **Commit**: the versions before and after it, what it changed
//! (**Change set**), where each place of the text before it lies after it (**Position map**) and
//! the selection after it. A layout reads again only what the change set names, in its place.
//!
//! The versions share every node that they did not change, so the history keeps each version
//! for undo and redo at the cost of what its transaction changed, and an undo makes the earlier
//! version current again as it was, with the identities of its nodes. Each publication of a
//! version, by a transaction, an undo or a redo, takes the next **Publication revision**, which
//! only rises: a worker's result for an older revision never replaces a newer one.

mod elements;
mod formatting;
mod history;
pub(crate) mod lower;
mod markup;
mod markup_text;
mod navigation;
mod object_files;
mod object_layout;
mod object_markup;
pub(crate) mod objects;
mod parts;
mod positions;
mod shown;
pub(crate) mod staged;
mod stories;
pub(crate) mod styles;
#[cfg(test)]
mod tests;
mod text_fields;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use f_office_units::{Edges, Length};

use crate::revisions::MarkupMode;
use crate::text_source::Changes;
use crate::{BorderLine, LinkTarget};

pub use crate::sources::StoryKey;

pub use crate::text_source::{Affinity, TextSourceMap};
pub use elements::{
    Block, CellElements, FloatingObject, GridSlot, ParagraphElements, PropertyElement,
    PropertyOwner, RevisionMark, RowElements, SpanLink, TableElements, TextSpan, VerticalMerge,
};
pub use f_office_xml::{NodeKey, XmlPart};
pub use formatting::{is_formatting, recorded_formatting};
pub use history::{HistoryLimits, HistoryPlace};
pub use lower::clipboard::{Fragment, PasteFormat};
pub use lower::definitions::BuiltInStyle;
pub use lower::format::{FirstLine, FontSlot, ParagraphProperty, RunProperty, TabStopKind};
pub use lower::lists::{LevelDefinition, ListDefinition, ListPlace};
pub use lower::numbers::named_number;
pub use lower::people::{PersonEntry, WordAccount};
pub use lower::picture::{ImageFile, Inline};
pub use lower::rich::{BreakKind, PageOrientation, SectionProperty, SectionStart};
pub use lower::shared_definitions::DefinitionKey;
pub use lower::table::{
    CellAlignment, CellBlock, CellBorderSides, CellDeletion, CellProperty, CellTextDirection,
    NewTable, TableFit, TablePart,
};
pub use markup_text::MarkupText;
pub use object_files::PictureFile;
pub use object_layout::{
    AcrossAlign, AcrossFrom, AxisPlace, CaptionPlace, DownAlign, DownFrom, GroupMember, NewCaption,
    NewShape, ObjectPosition, PictureBorder, PictureStyle, SavedPicture, ShapeKind, WrapPoint,
    WrapSides,
};
pub use object_markup::{ObjectMarkup, ObjectPart};
pub use objects::{
    ObjectFile, ObjectKind, ObjectOrder, ObjectPlace, ObjectProperties, ObjectWrap, PlacedObject,
};
pub use parts::ChangedPart;
pub use positions::PositionMap;

use history::{History, HistoryStep};
use lower::Work;
use lower::numbers::NextNumbers;
pub(crate) use parts::SourceParts;

mod query;
pub use lower::settings::DocumentProtection;
pub use lower::stories::HeaderPages;
pub(crate) use query::Formats;
pub use query::format::{ListKind, SelectionFormat, TabStop, TriState};
pub use query::formatted::FormatChange;
pub use query::review::{
    ChangeScope, CommentThread, ThreadComment, TrackedChange, TrackedChangeKind,
};
pub use query::{FindQuery, PageSetup, WordCount};
pub use stories::{SectionMargin, SectionPlace};
pub use text_fields::TextField;

/// A place in the text of a paragraph of a document's source (**Edit position**): the
/// paragraph's own `w:p` element, the byte of its text ([`TextSourceMap::text`]) and the side
/// that the place takes where two places of the source meet there, such as the end of a bold
/// run and the start of the run after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EditPosition {
    /// The paragraph's own `w:p` element.
    pub paragraph: NodeKey,
    /// The byte of the paragraph's text, on a boundary of its characters.
    pub offset: usize,
    /// The side that the place takes where two places of the source meet.
    pub affinity: Affinity,
}

impl EditPosition {
    /// The place at the byte `offset` of the text of the paragraph `paragraph`, on the side
    /// `affinity`.
    #[must_use]
    pub const fn new(paragraph: NodeKey, offset: usize, affinity: Affinity) -> Self {
        Self {
            paragraph,
            offset,
            affinity,
        }
    }

    /// The place at the byte `offset` of the text of `paragraph` on the side that text typed
    /// there joins: the text before it, or at the start of the paragraph the text after it.
    #[must_use]
    pub const fn typing(paragraph: NodeKey, offset: usize) -> Self {
        let affinity = if offset == 0 {
            Affinity::After
        } else {
            Affinity::Before
        };
        Self::new(paragraph, offset, affinity)
    }
}

/// The text between two places of a document's source, the first before the second in the
/// order of the document (**Edit range**).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EditRange {
    /// Where the range starts.
    pub start: EditPosition,
    /// Where the range ends.
    pub end: EditPosition,
}

impl EditRange {
    /// The range from `start` to `end`.
    #[must_use]
    pub const fn new(start: EditPosition, end: EditPosition) -> Self {
        Self { start, end }
    }

    /// The empty range at `at`, such as a caret.
    #[must_use]
    pub const fn caret(at: EditPosition) -> Self {
        Self { start: at, end: at }
    }

    /// Whether the range ends right at byte 0 of a later paragraph without entering its text, as
    /// triple-click, last-sentence selection and `Shift+Down` from column 0 produce: text-span
    /// edits cross the paragraph break into `end.paragraph`, whereas paragraph formatting and
    /// format readout stop before it.
    #[must_use]
    pub fn ends_at_paragraph_start(&self) -> bool {
        self.start.paragraph != self.end.paragraph && self.end.offset == 0
    }
}

/// One edit of a transaction. The places that it names are places of the version before the
/// transaction: a later edit of the same transaction finds them where the earlier edits moved
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Edit {
    /// Puts `text` in place of the text of `range`, which may cross paragraphs of one
    /// container: the paragraph where the range starts stays, with the content after the range
    /// joined to it, and the paragraphs and tables between go. A tab (`\t`) is written as a tab
    /// element and a line feed (`\n`) as a break; a paragraph break is no text of an edit.
    ReplaceText {
        /// The text to replace.
        range: EditRange,
        /// The new text.
        text: String,
    },
    /// Puts the text `paragraphs` in place of the text of `range` as [`Edit::ReplaceText`]
    /// does, with a paragraph's end between each two of them. All of the new text looks like
    /// the text that one replacement of the range puts there, and each new paragraph keeps the
    /// properties of the paragraph where the range starts, its style among them.
    ReplaceParagraphs {
        /// The text to replace.
        range: EditRange,
        /// The new text, one item for each paragraph that it touches.
        paragraphs: Vec<String>,
    },
    /// Ends the paragraph at `at` and starts a new paragraph with the content after it, as the
    /// Enter key does.
    SplitParagraph {
        /// Where the paragraph ends.
        at: EditPosition,
    },
    /// Joins the paragraph `second` to the paragraph `first` that stands right before it, as
    /// the Backspace key at the start of `second` does.
    MergeParagraphs {
        /// The paragraph that stays.
        first: NodeKey,
        /// The paragraph whose content joins `first`.
        second: NodeKey,
    },
    /// Sets or removes direct properties of the runs of `range`, in the order of
    /// `properties`, and of the mark of each paragraph whose mark the range holds: the runs
    /// are split where the range starts and ends. In an empty paragraph, an empty range sets
    /// them on the paragraph's mark, which the text typed into it takes.
    SetRunProperties {
        /// The text whose runs change.
        range: EditRange,
        /// The properties to set or remove.
        properties: Vec<RunProperty>,
    },
    /// Sets or removes direct properties of the mark of `paragraph`, in the order of
    /// `properties`, as [`Self::SetRunProperties`] sets those of the marks of a range. It
    /// reaches the mark of the last paragraph, which no range holds.
    SetMarkProperties {
        /// The paragraph whose mark changes.
        paragraph: NodeKey,
        /// The properties to set or remove.
        properties: Vec<RunProperty>,
    },
    /// Removes the direct properties of the runs of `range` and of the marks that it holds,
    /// except their character style and their records of tracked changes.
    ClearRunProperties {
        /// The text whose runs change.
        range: EditRange,
    },
    /// Sets or removes direct properties of each paragraph that `range` touches, in the order
    /// of `properties`.
    SetParagraphProperties {
        /// The text whose paragraphs change.
        range: EditRange,
        /// The properties to set or remove.
        properties: Vec<ParagraphProperty>,
    },
    /// Removes the direct properties of each paragraph that `range` touches, its list among
    /// them, except its style, its mark's properties, its section end and its record of
    /// earlier properties: the paragraph takes its style's properties again.
    ClearParagraphProperties {
        /// The text whose paragraphs change.
        range: EditRange,
    },
    /// Adds the definition of the built-in style `style` to the styles part when no style there
    /// has its ID, with the style that it is based on when that is missing too: the definition
    /// that Word gives a document that lacks it, which a paragraph's `ParagraphProperty::Style`,
    /// a run's `RunProperty::Style`, a hyperlink's style or a new table's style then names.
    /// Makes the styles part when the source has none.
    AddStyle {
        /// The style.
        style: BuiltInStyle,
    },
    /// Puts the definition `xml` of the styles part or of the numbering part, a style, an
    /// abstract list or a list, in place of the definition of `key`, or after the last
    /// definition of its kind when the part has none of that key, an abstract list before the
    /// first list; removes the definition of `key` for `None`. Makes the part, with its
    /// relationship and its content type, when the source has none. The markup is read where
    /// the definitions of the part stand, with the prefixes that its root binds; markup that is
    /// not one element of the kind and the ID of `key` is refused. The edit is no tracked
    /// change, also while the document tracks its changes.
    SetDefinition {
        /// The definition that changes.
        key: DefinitionKey,
        /// The definition's element as XML text, or none to remove it.
        xml: Option<String>,
    },
    /// Gives the runs of `to` the direct run properties of the text at `from`, as the Format
    /// Painter does, and, when `paragraphs`, gives each paragraph that `to` touches the direct
    /// paragraph properties of the paragraph of `from`.
    CopyFormatting {
        /// The text whose properties are copied: the character after the place, or the
        /// paragraph's mark at its end.
        from: EditPosition,
        /// The text that takes them.
        to: EditRange,
        /// Whether the paragraph properties are copied too.
        paragraphs: bool,
    },
    /// Puts each paragraph that `range` touches in the list `list` at its level, keeping the
    /// other children of its list reference, or takes it out of its list for `None`.
    SetList {
        /// The text whose paragraphs change.
        range: EditRange,
        /// The list and the level, or none.
        list: Option<ListPlace>,
    },
    /// Moves each paragraph of a list that `range` touches by `levels` levels, down the list
    /// for more than zero and up for less, within the nine levels of a list.
    ChangeListLevel {
        /// The text whose paragraphs change.
        range: EditRange,
        /// The levels to move by.
        levels: i8,
    },
    /// Adds the list `list` to the numbering part, with the part when the source has none,
    /// and puts each paragraph that `range` touches at its first level.
    NewList {
        /// The text whose paragraphs change.
        range: EditRange,
        /// The definition of the new list.
        list: ListDefinition,
    },
    /// Inserts the new table `table` at `at`: before the paragraph at its start, else between
    /// the halves of the paragraph that the place splits.
    InsertTable {
        /// Where the table goes.
        at: EditPosition,
        /// The table.
        table: NewTable,
    },
    /// Inserts `count` rows above or below the row of the cell `cell`, each cell with the
    /// properties of the cell of that row in its column: a new row inside a vertically merged
    /// cell continues the merged cell.
    InsertRows {
        /// A cell of the row next to which the rows go, or an element within it.
        cell: NodeKey,
        /// Whether the rows go below the row, else above it.
        below: bool,
        /// The number of rows.
        count: usize,
    },
    /// Inserts `count` columns of the table of the cell `cell` on its left or its right side,
    /// each as wide as the cell's column next to it: a cell that spans the place spans the new
    /// columns too.
    InsertColumns {
        /// A cell of the column next to which the columns go, or an element within it.
        cell: NodeKey,
        /// Whether the columns go on the right side of the cell, else on its left side.
        right: bool,
        /// The number of columns.
        count: usize,
    },
    /// Removes the rows from the row of the cell `first` to the row of the cell `last`, and
    /// the table when they are all its rows. A vertically merged cell whose first row goes
    /// starts in the first row that stays. While the document tracks its changes, as Word with
    /// Track Changes on, the rows stay, marked deleted by the revision author (`w:trPr/w:del`)
    /// with the content of the paragraphs of their cells marked deleted, so that an acceptance
    /// takes them away; a row that the revision author inserted goes at once, and one that is
    /// marked deleted already stays as it is.
    DeleteRows {
        /// A cell of the first row, or an element within it.
        first: NodeKey,
        /// A cell of the last row, or an element within it.
        last: NodeKey,
    },
    /// Removes the columns of the grid from the columns of the cell `first` to those of the
    /// cell `last`, and the table when they are all its columns. A cell that also spans other
    /// columns stays, narrower.
    DeleteColumns {
        /// A cell of the first column, or an element within it.
        first: NodeKey,
        /// A cell of the last column, or an element within it.
        last: NodeKey,
    },
    /// Removes the table that holds `table`, with all that it holds. While the document tracks
    /// its changes, its rows are deleted as [`Edit::DeleteRows`] deletes them.
    DeleteTable {
        /// The table, or an element within it.
        table: NodeKey,
    },
    /// Sets or removes direct properties of each cell of `cells`, in the order of
    /// `properties`.
    SetCellProperties {
        /// The cells, or elements within them.
        cells: Vec<NodeKey>,
        /// The properties to set or remove.
        properties: Vec<CellProperty>,
    },
    /// Moves the line of the table's grid on which the right side of the cell `cell` lies by
    /// `change` twips, to the right for a positive change. The column of the grid on the left
    /// of the line grows by the change and the column on its right shrinks by as much, so that
    /// the table keeps its width; at the table's right edge the last column and the table's
    /// width in twips change. Each cell with a side on the line takes the width of its columns
    /// (`w:tcW` in twips). A move that leaves a column narrower than its least width or wider
    /// than its most width, or no move, is refused. The selection stays.
    ResizeTableColumn {
        /// A cell whose right side lies on the line, or an element within it.
        cell: NodeKey,
        /// The move of the line, in twips.
        change: i32,
    },
    /// Sets the height of the row of the cell `cell` (`w:trHeight`) to `height` twips: its exact
    /// height when the row has one, else its least height. `None` removes the height, so that
    /// the row is as high as its content. The selection stays.
    ResizeTableRow {
        /// A cell of the row, or an element within it.
        cell: NodeKey,
        /// The height in twips.
        height: Option<u32>,
    },
    /// Sets the size of the block of cells from the cell `first` to the cell `last`, as the
    /// boxes of Word's cell size do. Each row of the block takes the height `height` twips
    /// (`w:trHeight`): its exact height when the row has one, else its least height. Each cell
    /// of the block's first row takes the width `width` twips: its last column of the grid
    /// changes, the other columns keep their widths, and the table's width in twips changes by
    /// as much. Each cell over a changed column takes the width of its columns (`w:tcW` in
    /// twips). `None` keeps that size. No size, a height of zero or above the most length, and
    /// a column narrower than its least width or wider than its most width are refused. The
    /// selection stays.
    SetCellSize {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
        /// The height of each row of the block, in twips.
        height: Option<u32>,
        /// The width of each cell of the block's first row, in twips.
        width: Option<u32>,
    },
    /// Sets the borders `sides` of the block of cells from the cell `first` to the cell `last`
    /// to the line `line`, or to no line for `None` (`w:tcBorders`). Each cell beside the block
    /// takes the same line on its side that faces a side of the block that changes, so that the
    /// page shows the line whichever of the two cells' borders wins. The selection stays.
    SetCellBorders {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
        /// The sides of the block's cells that change.
        sides: CellBorderSides,
        /// The line of those sides.
        line: Option<BorderLine>,
    },
    /// Merges the block of cells from the cell `first` to the cell `last`, grown until every
    /// cell that it touches lies in it whole ([`TablePart::Cells`]), into one cell, as Word's
    /// Merge Cells does. The first cell of the block's first row spans the block's columns of
    /// the grid and takes, after its own content, the content of each other cell of the block
    /// that holds more than one empty paragraph, in the order of the text, so that their texts
    /// stand on lines of their own; its empty paragraph goes when another cell's content takes
    /// its place. With more rows, it starts a vertical merge (`w:vMerge`) that the block's first
    /// cell of each other row continues, with the same span and one empty paragraph. The
    /// block's other cells go, and each merged cell takes the width of the block's columns
    /// (`w:tcW` in twips). A block of one cell, a block with a cell within a content control,
    /// and one whose row leaves out a column of the block (`w:gridBefore` or `w:gridAfter`), are
    /// refused. The caret goes to the start of the merged cell.
    MergeCells {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
    },
    /// Splits the cells of the block of cells from the cell `first` to the cell `last`, grown
    /// until every cell that it touches lies in it whole, as Word's Split Cells does: each cell,
    /// or the one cell that the block's cells merge into first when `merge` and the block has
    /// more cells than one ([`Edit::MergeCells`]), becomes `columns` cells across and `rows`
    /// cells down. The new cells across share the cell's width equally, the twips that the share
    /// leaves going one each to the first of them, and the other rows' cells keep their widths,
    /// so that the table's grid (`w:tblGrid`) gains the lines of the new cells and the cells
    /// across them span more of its columns. A cell of one row becomes `rows` rows, the new rows
    /// below it, with the other cells of its row merged down over them (`w:vMerge`); a vertically
    /// merged cell keeps its rows, which its new cells share, and `rows` must divide their
    /// number. The content of the cell goes into the new cells in the order of the text, one
    /// block each, the last taking the rest, and each new cell has the properties of the cell it
    /// comes from and the width of its columns (`w:tcW` in twips). A count of none, more rows
    /// than one where the block's cells have rows of different numbers, a table that would have
    /// more columns or rows than an edit makes, and a block with a cell within a content control
    /// are refused. The caret goes to the start of the first new cell.
    SplitCells {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
        /// The cells across that each cell becomes.
        columns: usize,
        /// The cells down that each cell becomes.
        rows: usize,
        /// Whether the block's cells merge into one cell first.
        merge: bool,
    },
    /// Deletes the block of cells from the cell `first` to the cell `last`, grown until every
    /// cell that it touches lies in it whole, as Word's Delete Cells does with the choice
    /// `deletion` ([`CellDeletion`]): the cells go and the cells on their right move left, or
    /// the cells below them move up, or their whole rows ([`Edit::DeleteRows`]) or whole
    /// columns ([`Edit::DeleteColumns`]) go. A cell that moves keeps its width, and the table's
    /// grid takes the new places of the cells; a vertical merge that a move breaks ends where
    /// its cells stop meeting. The caret goes to the start of the cell that takes the block's
    /// first place, or of the nearest cell that stays.
    DeleteCells {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
        /// What goes and what moves.
        deletion: CellDeletion,
    },
    /// Splits the table that holds the cell `cell` above the cell's row, as Word's Split Table
    /// (Ctrl+Shift+Enter) does: the rows from the cell's row down move, with their elements, to
    /// a new table after an empty paragraph, with a copy of the table's properties (`w:tblPr`)
    /// and grid (`w:tblGrid`). A vertical merge across the split ends above it and starts again
    /// below it. In the table's first row, an empty paragraph goes before the table, which stays
    /// whole. A split between rows within one content control is refused. The caret goes to the
    /// new paragraph.
    SplitTable {
        /// The cell, or an element within it.
        cell: NodeKey,
    },
    /// Makes the rows from the row of the cell `first` to the row of the cell `last` repeat at
    /// the top of each page that the table goes on to (`w:tblHeader`) when `repeat`, as Word's
    /// Repeat Header Rows does, or stop repeating, with the header rows below them, since only
    /// the rows at a table's top repeat. Refused unless each row above them repeats, as Word
    /// offers the command only in the table's first row and below its header rows. The caret
    /// goes to the start of the first row.
    SetHeaderRows {
        /// A cell of the first row, or an element within it.
        first: NodeKey,
        /// A cell of the last row, or an element within it.
        last: NodeKey,
        /// Whether the rows repeat.
        repeat: bool,
    },
    /// Gives each column of the grid of the block of cells from the cell `first` to the cell
    /// `last`, grown until every cell that it touches lies in it whole, one width, as Word's
    /// Distribute Columns does: the block's columns share their width equally, the twips that
    /// the share leaves going one each to its first columns, so that the table keeps its width.
    /// Each cell over a changed column takes the width of its columns (`w:tcW` in twips). A
    /// share narrower than the least width of a column is refused. The selection stays.
    DistributeColumns {
        /// A cell of a corner of the block, or an element within it.
        first: NodeKey,
        /// The cell of the opposite corner, or an element within it.
        last: NodeKey,
    },
    /// Sets the widths of the table that holds `table` as Word's AutoFit choice `fit` sets them
    /// (**Table fit**). The selection stays.
    FitTable {
        /// The table, or an element within it.
        table: NodeKey,
        /// The choice.
        fit: TableFit,
    },
    /// Makes the table that holds `table` `width` twips wide, as a drag of Word's resize handle
    /// does across: each column of its grid keeps its share of the width, the twips that the
    /// rounding leaves going to the columns with the largest remainders, each cell takes the
    /// width of its columns (`w:tcW` in twips), and the table's width (`w:tblW`) becomes `width`
    /// twips when it is in twips or a percentage. A width that leaves a column narrower than its
    /// least width or wider than its most width, and a grid without widths, are refused. The
    /// heights of the rows change with [`Edit::ResizeTableRow`]. The selection stays.
    ResizeTable {
        /// The table, or an element within it.
        table: NodeKey,
        /// Its new width, in twips.
        width: u32,
    },
    /// Moves the table that holds `table` by `x` twips to the right and `y` twips down, as a
    /// drag of Word's move handle does (`w:tblpPr`, ECMA-376 Part 1, 17.4.57). A table on its
    /// line becomes a floating table: its place across is measured from its column and its
    /// place down from the paragraph after it (`w:horzAnchor` and `w:vertAnchor` of `text`),
    /// `x` twips right of where it stands and `y` twips below its top, and text keeps an eighth
    /// of an inch from its left and right sides and none from its top and bottom, as Word's
    /// Table Positioning dialog gives. A floating table's offsets (`w:tblpX` and `w:tblpY`)
    /// grow by the move. A floating table placed by an alignment (`w:tblpXSpec` or
    /// `w:tblpYSpec`) is refused, and so is an offset beyond the most length. The selection
    /// stays.
    MoveTable {
        /// The table, or an element within it.
        table: NodeKey,
        /// The move to the right, in twips; a negative move goes to the left.
        x: i32,
        /// The move down, in twips; a negative move goes up.
        y: i32,
    },
    /// Inserts a break of the kind `kind` at `at`: a line break in the run of the place, and
    /// a page or a column break in a run of its own with the properties of the run of the
    /// place.
    InsertBreak {
        /// Where the break goes.
        at: EditPosition,
        /// The kind of break.
        kind: BreakKind,
    },
    /// Makes the text of `range`, in one paragraph, a hyperlink to `target` with the tip
    /// `tooltip`: the hyperlink that holds the whole range takes the new target, else the
    /// hyperlinks that the range touches give way to one new hyperlink of the range, whose runs
    /// take the character style `style` when it names one.
    SetHyperlink {
        /// The text of the hyperlink.
        range: EditRange,
        /// Where it goes.
        target: LinkTarget,
        /// The character style of its runs.
        style: Option<String>,
        /// The tip that the hyperlink shows when the pointer rests on it (`w:tooltip`); none
        /// for a hyperlink without a tip.
        tooltip: Option<String>,
    },
    /// Removes each hyperlink that the text of `range` touches, keeping its content, with its
    /// relationship when no other element names it; the runs lose the character style `style`
    /// when they have it.
    RemoveHyperlink {
        /// The text whose hyperlinks go.
        range: EditRange,
        /// The character style of the hyperlinks' runs.
        style: Option<String>,
    },
    /// Inserts the picture `picture` at `at`, inline in a run of its own, with its file as a
    /// new part of the package. A picture with neither a width nor a height has the image's
    /// own size: the caller, which knows the width of the place's column from its layout,
    /// gives the size that fits it.
    InsertPicture {
        /// Where the picture goes.
        at: EditPosition,
        /// The picture.
        picture: Inline,
    },
    /// Gives a drawing a size: its frame and the picture or the shape in it.
    ResizeObject {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The width before the drawing's turn.
        width: Length,
        /// The height before the drawing's turn.
        height: Length,
    },
    /// Turns a drawing about its middle.
    RotateObject {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The clockwise turn in 60,000ths of a degree, which replaces the one it had.
        rotation: i64,
    },
    /// Moves a drawing along the text, or to a place on its page: a drawing that stood in line
    /// with the text then floats with the text around its box.
    MoveObject {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// Where it goes.
        to: ObjectPlace,
    },
    /// Sets how the text flows around a drawing (**Object wrap**).
    SetObjectWrap {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The wrap.
        wrap: ObjectWrap,
        /// The place on its page. A drawing that stood in line needs it to float; one that
        /// floats keeps its place without it.
        at: Option<ObjectPlace>,
    },
    /// Cuts the sides of the picture of a drawing, whose frame takes the size of what is left.
    CropPicture {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The part of the picture that each side cuts off, in 1,000ths of a percent of the
        /// picture's side; negative for a frame that reaches past the picture.
        crop: Edges<i64>,
        /// The width of the frame.
        width: Length,
        /// The height of the frame.
        height: Length,
    },
    /// Moves a floating drawing in the order of the drawings on its side of the text.
    ReorderObject {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// How far it goes.
        order: ObjectOrder,
    },
    /// Sets the text that describes a drawing; an empty one removes it.
    SetAltText {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The description.
        text: String,
    },
    /// Shows another picture in place of the picture of a drawing, whole and at the drawing's
    /// width.
    ReplacePicture {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The new picture.
        file: ImageFile,
    },
    /// Draws a basic shape, a line, an arrow or a text box with Word's look of a new one, in front
    /// of the text when it floats. The caret then stands in a new text box. The body, the headers
    /// and the footers take one.
    InsertShape {
        /// Where it goes.
        at: ObjectPlace,
        /// The shape.
        shape: NewShape,
    },
    /// Sets the outline along which the text wraps around a drawing whose wrap is tight or
    /// through.
    SetWrapPoints {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The corners of the outline, at least three, in order and the first not again at the
        /// end; none for the whole frame of the drawing.
        points: Option<Vec<WrapPoint>>,
    },
    /// Puts a floating drawing at a place of an area of the page, with the choices of the Position
    /// tab.
    SetObjectPosition {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The place and the choices.
        position: ObjectPosition,
    },
    /// Sets the sides of a floating drawing on which text runs, and its distances from the text.
    SetTextWrapping {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The sides; both for a wrap without text beside the drawing.
        sides: WrapSides,
        /// The distance of the text from each edge.
        distances: Edges<Length>,
    },
    /// Locks the ratio of the width and the height of a drawing, or frees it.
    KeepAspect {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// Whether the ratio stays.
        on: bool,
    },
    /// Gives a picture a style of Word's gallery.
    SetPictureStyle {
        /// The drawing (`w:drawing`) of the picture.
        object: NodeKey,
        /// The style; none for a plain picture.
        style: Option<PictureStyle>,
    },
    /// Gives a picture a border.
    SetPictureBorder {
        /// The drawing (`w:drawing`) of the picture.
        object: NodeKey,
        /// The border; none takes it away.
        border: Option<PictureBorder>,
    },
    /// Puts two or more floating drawings of one story into one group.
    GroupObjects {
        /// The drawings, each with the place of its frame on the page.
        members: Vec<GroupMember>,
        /// Where the top left corner of the group goes, which covers all of them.
        at: ObjectPlace,
    },
    /// Takes a floating group apart: each drawing in it floats where it stood.
    UngroupObject {
        /// The drawing (`w:drawing`) of the group.
        object: NodeKey,
        /// Where the top left corner of the group's frame stands before its turn.
        at: ObjectPlace,
    },
    /// Inserts the caption of a figure or a table, whose number comes from a field of its
    /// sequence, and gives the later captions of the sequence their new numbers.
    InsertCaption {
        /// The caption.
        caption: NewCaption,
    },
    /// Deletes a drawing.
    DeleteObject {
        /// The drawing (`w:drawing`).
        object: NodeKey,
    },
    /// Sets properties of each section that `range` touches, in the order of `properties`.
    SetSectionProperties {
        /// The text whose sections change.
        range: EditRange,
        /// The properties to set.
        properties: Vec<SectionProperty>,
    },
    /// Gives the section of `at` a header on the pages `pages`, as Word's Edit Header does, with
    /// the caret in it: the header that the section shows on those pages, its own or that of a
    /// section before it, stays as it is, and else the section takes a new header with one empty
    /// paragraph. Pages of [`HeaderPages::First`] and [`HeaderPages::Even`] take headers and
    /// footers of their own with it. The edit is no tracked change, as in Word.
    InsertHeader {
        /// A place of the body in the section.
        at: EditPosition,
        /// The pages.
        pages: HeaderPages,
    },
    /// Gives the section of `at` a footer on the pages `pages`, as [`Edit::InsertHeader`] gives
    /// it a header.
    InsertFooter {
        /// A place of the body in the section.
        at: EditPosition,
        /// The pages.
        pages: HeaderPages,
    },
    /// Takes the header on the pages `pages` from the section of `at` itself, as the undo of
    /// [`Edit::InsertHeader`] does: the section then shows that of a section before it, or none.
    /// The edit is no tracked change.
    RemoveHeader {
        /// A place of the body in the section.
        at: EditPosition,
        /// The pages.
        pages: HeaderPages,
    },
    /// Takes the footer on the pages `pages` from the section of `at` itself, as
    /// [`Edit::RemoveHeader`] takes its header.
    RemoveFooter {
        /// A place of the body in the section.
        at: EditPosition,
        /// The pages.
        pages: HeaderPages,
    },
    /// Gives the first page of the section of `at` a header and a footer of their own, or takes
    /// that from it, as Word's Different First Page does (`w:titlePg`). The headers and the
    /// footers that the section names for its first page stay, so that turning it on again
    /// shows them. The edit is no tracked change.
    SetOwnFirstPage {
        /// A place of the body in the section.
        at: EditPosition,
        /// Whether the first page has a header and a footer of its own.
        on: bool,
    },
    /// Gives the even pages of every section headers and footers of their own, or takes that
    /// from them, as Word's Different Odd & Even Pages does (`w:evenAndOddHeaders` of the
    /// settings part). The headers and the footers that the sections name for their even pages
    /// stay. Makes the settings part to turn it on when the source has none. The edit is no
    /// tracked change.
    SetEvenAndOddHeaders {
        /// Whether the even pages have headers and footers of their own.
        on: bool,
    },
    /// Inserts a footnote with its reference at `at`, as Word's Insert Footnote does, with the
    /// caret in it after its mark and a space. A place outside the body and its tables is
    /// refused. A note leaves the source with the last reference to it.
    InsertFootnote {
        /// Where the reference goes.
        at: EditPosition,
    },
    /// Inserts an endnote with its reference at `at`, as [`Edit::InsertFootnote`] inserts a
    /// footnote.
    InsertEndnote {
        /// Where the reference goes.
        at: EditPosition,
    },
    // Clipboard
    /// Puts the content of `fragment` in place of `range`: the fragment's paragraphs and runs
    /// with their properties, adding referenced styles, lists and pictures to the source parts
    /// when the document lacks them, in the formatting that `format` says. While the edits are
    /// tracked the replaced text is marked deleted and the new text inserted.
    Paste {
        /// The text to replace.
        range: EditRange,
        /// The copied fragment.
        fragment: Fragment,
        /// The formatting that the pasted text takes.
        format: PasteFormat,
    },
    /// Takes the text of `from` away, which the edits before copied to `to`, as the end of a
    /// move. While the edits are tracked the text stays marked as moved away and its copy as
    /// moved here, as Word tracks a move; text that holds tracked changes already is deleted.
    FinishMove {
        /// The text that moved.
        from: EditRange,
        /// Where the edits before copied it: a caret there before them, whose two sides hold
        /// what they inserted.
        to: EditRange,
    },
    /// Turns Word's Track Changes on or off for the document, as the switch of its settings
    /// part (`w:trackRevisions`): while it is on, an edit of the content is written as a
    /// tracked change of the source's revision author
    /// ([`SourceDocument::set_revision_author`]). Makes the settings part to turn it on when
    /// the source has none.
    SetTrackRevisions {
        /// Whether the document tracks its changes.
        on: bool,
    },
    /// Accepts the tracked changes that `range` meets, as Word's Accept command does on a
    /// selection, whether the source's markup mode shows them or not: the part of a change that the range holds, the mark of each paragraph whose
    /// end the range passes, the changes of the properties of its paragraphs, and of the cells,
    /// rows and tables that hold them. A caret accepts the changes that touch its place. The
    /// edit is no tracked change, also while the document tracks its changes.
    AcceptRevisions {
        /// The text whose tracked changes are accepted, in the text that shows every change
        /// ([`TrackedChange::shown`]).
        range: EditRange,
        /// Which of them, such as those of one listed change ([`TrackedChange::scope`]);
        /// none for every one.
        scope: Option<ChangeScope>,
    },
    /// Rejects the tracked changes that `range` meets, as Word's Reject command does on a
    /// selection, with the changes that [`Edit::AcceptRevisions`] takes.
    RejectRevisions {
        /// The text whose tracked changes are rejected, as [`Edit::AcceptRevisions`] takes it.
        range: EditRange,
        /// Which of them, as [`Edit::AcceptRevisions`] takes it.
        scope: Option<ChangeScope>,
    },
    /// Accepts or rejects every tracked change of the document, or every one of `author`, as
    /// Word's Accept All Changes and Reject All Changes do: those of the body, of its text
    /// boxes, its tables and its sections, and of the headers, the footers, the notes and the
    /// comments. The edit is no tracked change, also while the document tracks its changes.
    ReviewAll {
        /// The author whose changes the review takes, none for those of every author.
        author: Option<String>,
        /// Whether the review accepts the changes, or rejects them.
        accept: bool,
    },
    // Comments
    /// Adds a comment of the source's revision author with the text `text` on `range`, as
    /// Word's New Comment command does on a selection: the marks of its range and its reference
    /// in the text, its text in the comments part and its open entry in the extended comments
    /// part, which the edit makes when the source has none. The edit is no tracked change, also
    /// while the document tracks its changes.
    AddComment {
        /// The text that the comment is on; a caret puts the comment at one place.
        range: EditRange,
        /// The text of the comment.
        text: String,
        /// The date of the comment, as `w:date` holds it, when the caller gives one.
        date: Option<String>,
    },
    /// Adds a comment as [`Edit::AddComment`] does on a tracked change, as a reply to it:
    /// `range` holds deleted text too when the source's markup mode hides it.
    CommentOnRevision {
        /// The text of the change, in the text that shows every change
        /// ([`TrackedChange::shown`]).
        range: EditRange,
        /// The text of the comment.
        text: String,
        /// The date of the comment, as `w:date` holds it, when the caller gives one.
        date: Option<String>,
    },
    /// Adds a reply of the source's revision author with the text `text` to the thread of the
    /// comment `comment`, as Word's Reply command does: its marks right after those of the
    /// comment, and its entry naming the comment as its parent.
    ReplyToComment {
        /// The ID (`w:id`) of the comment that the reply answers.
        comment: String,
        /// The text of the reply.
        text: String,
        /// The date of the reply, as `w:date` holds it, when the caller gives one.
        date: Option<String>,
    },
    /// Gives the comment or the reply `comment`, which an earlier edit added, the paragraph ID
    /// `paragraph_id` of the same comment in another copy of the document
    /// ([`ThreadComment::key`]), and its replies that of their parent. An ID that another
    /// paragraph has is refused.
    SetCommentParagraphId {
        /// The ID (`w:id`) of the comment.
        comment: String,
        /// The paragraph ID (`w14:paraId`), eight hexadecimal digits.
        paragraph_id: String,
    },
    /// Marks the thread of the comment `comment` resolved, or open again, as Word's Resolve
    /// and Reopen commands do (`w15:done`).
    ResolveComment {
        /// The ID (`w:id`) of the comment whose thread changes.
        comment: String,
        /// Whether the thread is resolved.
        resolved: bool,
    },
    /// Removes the comment `comment` with every reply of its thread, as Word's Delete Comment
    /// command does: their text, their marks and their entries.
    DeleteComment {
        /// The ID (`w:id`) of the comment to remove.
        comment: String,
    },
    /// Sets the child `name` of the properties that `owner` names to the element `xml`, or
    /// removes it for `None`: the element takes the place of the child of that name, or its
    /// place in the order of the schema, or the end where the schema gives none. The properties
    /// are made when missing, and removed when the edit leaves them empty. Markup that is not
    /// one element of the qualified name `name` is refused, and so are the properties of a
    /// mark as a child of a paragraph's properties, which [`PropertyOwner::Mark`] names.
    SetPropertyElement {
        /// The properties that change.
        owner: PropertyOwner,
        /// The qualified name of the child, such as `w:b`.
        name: String,
        /// The child as XML text, or none to remove it.
        xml: Option<String>,
    },
    /// Sets the child `name` of the properties that `owner` names to the tracked change `xml`,
    /// such as `w:rPrChange` or a mark's `w:ins`, as [`Edit::SetPropertyElement`] does, by the
    /// author and on the date of `mark` and with the next annotation number, whatever the
    /// markup says of them.
    SetPropertyRevision {
        /// The properties that change.
        owner: PropertyOwner,
        /// The qualified name of the child, such as `w:rPrChange`.
        name: String,
        /// The child as XML text.
        xml: String,
        /// Its author and its date.
        mark: RevisionMark,
    },
    /// Makes the text of `range`, a stretch of one paragraph, the result of a field, or takes the
    /// fields away that edits made and whose results it meets, whose text stays. The edit is no
    /// tracked change.
    SetField {
        /// The text.
        range: EditRange,
        /// The instruction of the field; none for plain text.
        instruction: Option<String>,
    },
    /// Makes the content of `range`, which lies in one paragraph, content that `inserted`
    /// inserted and `deleted` deleted, or that no tracked change holds where they are none: the
    /// tracked insertions, deletions and moves that hold it split at the ends of the range and
    /// give way to the new ones. The text of the paragraph stays as it is, and so do the
    /// changes of properties. The edit is no tracked change of its own.
    SetRevisions {
        /// The content.
        range: EditRange,
        /// Who inserted it.
        inserted: Option<RevisionMark>,
        /// Who deleted it.
        deleted: Option<RevisionMark>,
    },
    /// Puts the marks of the comment `comment` and of the replies of its thread on `range`, and
    /// takes them from where they stood. The edit is no tracked change.
    MoveComment {
        /// The ID (`w:id`) of the comment.
        comment: String,
        /// The text that the comment is on; a caret puts the comment at one place.
        range: EditRange,
    },
    /// Sets the grid of the table `table` (`w:tblGrid`) to one column for each width of
    /// `widths`, in twips: the columns of the grid take the widths in their order, new columns
    /// go at the end and the columns past the list go. The rows keep their cells, so that an
    /// edit of the grid's count of columns comes with [`Edit::SetRowGrid`] for each row in the
    /// same transaction. An empty list is refused.
    SetGridColumns {
        /// The table, or an element within it.
        table: NodeKey,
        /// The width of each column in twips.
        widths: Vec<u32>,
    },
    /// Sets the cells of the table row `row` (`w:tr`): the columns of the grid that it leaves
    /// out before its cells (`w:gridBefore`) and after them (`w:gridAfter`), and its cells in
    /// their order, each a cell of the row, which keeps its content, or a new cell that holds
    /// one empty paragraph, with the columns that it spans (`w:gridSpan`) and its vertical
    /// merge (`w:vMerge`). The cells of the row that `cells` leaves out go. The columns must
    /// add up to the columns of the table's grid, and a cell may be named once; a row whose
    /// cells stand in content controls or custom XML is refused.
    SetRowGrid {
        /// The row, or an element within it.
        row: NodeKey,
        /// The columns that it leaves out before its cells.
        before: usize,
        /// Its cells.
        cells: Vec<GridSlot>,
        /// The columns that it leaves out after its cells.
        after: usize,
    },
    /// Inserts a run of its own at `at` that holds the element `xml` and the properties of
    /// the run of the place, such as a picture in its text line or a page break: an element
    /// that stands in the text as one character. A text element, an element of properties and
    /// markup that is not one element are refused. A text box without a paragraph gets an empty
    /// one, and a reference to a note without an ID gets a new note ([`TextSpan::shell`]).
    InsertObject {
        /// Where the run goes.
        at: EditPosition,
        /// The element as XML text.
        xml: String,
        /// The files of the pictures that the markup names.
        files: Vec<ObjectFile>,
    },
    /// Inserts a run of its own at the start of `paragraph` that holds the floating drawing
    /// `xml`, which takes no place in the text ([`FloatingObject`]), as content that `inserted`
    /// inserted and `deleted` deleted. The edit is no tracked change of its own.
    InsertFloating {
        /// The paragraph that holds the drawing.
        paragraph: NodeKey,
        /// The drawing as XML text.
        xml: String,
        /// The files of the pictures that the markup names.
        files: Vec<ObjectFile>,
        /// Who inserted it.
        inserted: Option<RevisionMark>,
        /// Who deleted it.
        deleted: Option<RevisionMark>,
    },
    /// Takes the floating drawing `object` out with the run that it leaves empty, also one that
    /// a tracked change deleted. The edit is no tracked change.
    RemoveFloating {
        /// The drawing (`w:drawing`).
        object: NodeKey,
    },
    /// Shows other files in place of those of the pictures of the drawing `object`, such as the
    /// file of a picture that came after its drawing. The edit is no tracked change.
    SetPictureFiles {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The files, each by the ID with which the drawing names the file that gives way.
        files: Vec<ObjectFile>,
    },
    /// Gives the drawing `object` the value `value` of the part `part`
    /// ([`ObjectMarkup::value`]), as another copy of the document with the same drawing has it.
    /// The edit is no tracked change.
    SetObjectPart {
        /// The drawing (`w:drawing`).
        object: NodeKey,
        /// The part.
        part: ObjectPart,
        /// Its value.
        value: String,
        /// The files of the pictures that the value names.
        files: Vec<ObjectFile>,
    },
}

impl Edit {
    /// Whether the edit can change a version that tracks its changes: it is one that Word
    /// records no change of, or it takes a tracked form there; the others are refused
    /// ([`Refusal::UntrackedEdit`]).
    #[must_use]
    pub const fn runs_while_tracking(&self) -> bool {
        lower::runs_while_tracking(self)
    }
}

/// A version of a document's source (**Source version**): each transaction makes a new one,
/// and an undo or a redo makes an earlier one current again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct VersionId(u64);

/// The number of a publication of a version of a document's source (**Publication
/// revision**): it rises with every transaction, undo and redo, also when an undo makes an
/// earlier version current again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct PublicationRevision(u64);

impl PublicationRevision {
    /// The number of the publication: 0 for the source as it was read, and one more for each
    /// transaction, undo and redo after it.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// What a transaction, an undo or a redo did, or a change of the composition that the source
/// shows (**Commit**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Commit {
    /// The version before it.
    pub before: VersionId,
    /// The version after it: the version before it after a change of the composition, which
    /// makes no version.
    pub after: VersionId,
    /// Its publication revision.
    pub revision: PublicationRevision,
    /// What it changed.
    pub changes: Arc<ChangeSet>,
    /// Where each place of the text of the version before lies in the version after.
    pub positions: PositionMap,
    /// The selection after it.
    pub selection: Option<EditRange>,
}

impl Commit {
    /// This commit and then `later`, which starts from the version that this one made, as one:
    /// from this one's version before to `later`'s version after, with the changes and the
    /// moves of places of both, and the selection after `later`, else after this one.
    #[must_use]
    pub fn then(self, later: Self) -> Self {
        let Self {
            after,
            revision,
            changes: later_changes,
            positions: later_positions,
            selection,
            ..
        } = later;
        let mut changes = Arc::unwrap_or_clone(self.changes);
        changes.then(&later_changes);
        let mut positions = self.positions;
        positions.then(&later_positions);
        Self {
            before: self.before,
            after,
            revision,
            changes: Arc::new(changes),
            positions,
            selection: selection.or(self.selection),
        }
    }
}

/// What a transaction changed in the stories of the source (**Change set**): the text that it
/// replaced in each paragraph, the elements of the stories that it changed, added and removed,
/// each by its identity, and the other parts of the source that it changed or added. The key of
/// each element names its story ([`SourceDocument::story_of`]) and its part
/// ([`NodeKey::part`](f_office_xml::NodeKey::part)), 0 for the main part.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangeSet {
    /// The text that it replaced, in order.
    pub text: Vec<TextChange>,
    /// The elements of the stories that it changed, added and removed. A change of a section's
    /// properties names the section's own `w:sectPr` element.
    pub blocks: Vec<BlockChange>,
    /// The names of the parts beside the main part that it changed or added, such as the
    /// numbering part, the main part's relationships or the part of a header whose text it
    /// changed, in the order of their names.
    pub parts: Vec<String>,
}

impl ChangeSet {
    fn new() -> Self {
        Self {
            text: Vec::new(),
            blocks: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// The change set that undoes this one: what it added is removed and what it removed is
    /// added, each with its identity.
    fn inverse(&self) -> Self {
        Self {
            text: self.text.iter().rev().map(TextChange::inverse).collect(),
            blocks: self.blocks.iter().map(BlockChange::inverse).collect(),
            parts: self.parts.clone(),
        }
    }

    /// The changes without those of the elements of other parts than the main part, whose names
    /// stay among the parts.
    #[must_use]
    pub fn of_main_part(&self) -> std::borrow::Cow<'_, Self> {
        let main = |node: NodeKey| node.part() == 0;
        if self.text.iter().all(|change| main(change.paragraph))
            && self.blocks.iter().all(|change| main(change.node()))
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut own = self.clone();
        own.text.retain(|change| main(change.paragraph));
        own.blocks.retain(|change| main(change.node()));
        std::borrow::Cow::Owned(own)
    }

    /// Adds the changes of `later`, made after this one's.
    fn then(&mut self, later: &Self) {
        self.text.extend(later.text.iter().cloned());
        for change in &later.blocks {
            self.record(*change);
        }
        for name in &later.parts {
            if !self.parts.contains(name) {
                self.parts.push(name.clone());
            }
        }
        self.parts.sort();
    }

    /// Records `change`: an element that the set adds and then removes leaves the set, and an
    /// element that it adds or removes is no changed element of it.
    fn record(&mut self, change: BlockChange) {
        let node = change.node();
        let had = self.blocks.iter().position(|known| known.node() == node);
        match (had.and_then(|at| self.blocks.get(at).copied()), change) {
            (None, _) => self.blocks.push(change),
            (Some(BlockChange::Inserted { .. }), BlockChange::Removed { .. }) => {
                self.blocks.retain(|known| known.node() != node);
            }
            (Some(BlockChange::Changed { .. }), BlockChange::Removed { .. }) => {
                self.blocks.retain(|known| known.node() != node);
                self.blocks.push(change);
            }
            (Some(_), _) => {}
        }
    }
}

/// Text that a transaction replaced in a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextChange {
    /// The paragraph.
    pub paragraph: NodeKey,
    /// The bytes of the paragraph's text that it replaced, in its text at that step.
    pub range: Range<usize>,
    /// The bytes of the text that took their place.
    pub inserted: usize,
}

impl TextChange {
    fn inverse(&self) -> Self {
        Self {
            paragraph: self.paragraph,
            range: self.range.start..self.range.start + self.inserted,
            inserted: self.range.len(),
        }
    }
}

/// An element of a story that a transaction changed, added or removed: a paragraph, a table
/// or another element that holds paragraphs, such as a content control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BlockChange {
    /// The element's content or properties changed, and it keeps its identity.
    Changed {
        /// The element.
        node: NodeKey,
    },
    /// The element is new in the story.
    Inserted {
        /// The element.
        node: NodeKey,
    },
    /// The element left the story.
    Removed {
        /// The element.
        node: NodeKey,
    },
}

impl BlockChange {
    /// The element.
    #[must_use]
    pub const fn node(self) -> NodeKey {
        match self {
            Self::Changed { node } | Self::Inserted { node } | Self::Removed { node } => node,
        }
    }

    const fn inverse(&self) -> Self {
        match *self {
            Self::Changed { node } => Self::Changed { node },
            Self::Inserted { node } => Self::Removed { node },
            Self::Removed { node } => Self::Inserted { node },
        }
    }
}

/// Whether a transaction's history entry joins the one before it, such as the next letter of
/// typed text, so that one undo undoes both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HistoryMode {
    /// The transaction is an entry of its own.
    New,
    /// The transaction joins the last entry, when that entry made the current version.
    Join,
    /// The transaction makes no entry and empties the history, since an undo of an entry
    /// before it would bring back a version without its change: a change that comes from
    /// outside the editing, such as another person's edit in a live room. Its edits are never
    /// tracked: the change says itself what of it is a tracked change.
    Outside,
}

/// Why a transaction changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// A place names no paragraph of the current version's text, such as a removed paragraph
    /// or a paragraph whose deleted mark joins it to the next.
    NoSuchParagraph,
    /// A place names a byte past the end of its paragraph's text or inside a character.
    OffText,
    /// A range ends before it starts.
    Backward,
    /// A range or a merge crosses the edge of the container of its paragraphs, such as a table
    /// cell or a content control.
    AcrossContainers,
    /// A structural edit names a paragraph that deleted paragraph marks join to others.
    JoinedParagraph,
    /// The edit would change content that a content control locks.
    Locked,
    /// The edit would split or change an element that holds runs and cannot be split, such as
    /// a content control or a simple field, or text that no edit writes, such as deleted text.
    NotEditable,
    /// The text holds a paragraph break, which is no text of an edit.
    ParagraphBreak,
    /// An element that the edit names is not of the kind that it needs, such as a table cell,
    /// or a list that it names is not in the numbering part.
    NoSuchElement,
    /// The source lacks a part that the edit needs to change, such as the content types part.
    NoSuchPart,
    /// A value of the edit lies outside what its property takes, such as a color that is no
    /// color, a table without rows or a picture of no format that Word reads.
    InvalidValue,
    /// The source holds the largest number of a kind that the edit gives, such as a drawing ID
    /// or the number of an annotation.
    NoFreeNumber,
    /// Word turns the edit off in the story of its place, such as a comment, a page break or a
    /// note in a footnote, a header or a text box.
    NotInStory,
    /// The document tracks its changes and the source has no revision author, whose name a
    /// tracked change records ([`SourceDocument::set_revision_author`]).
    MissingRevisionAuthor,
    /// The document tracks its changes and the edit has no tracked form: it would change the
    /// content without a record of the change.
    UntrackedEdit,
    /// The XML part refused the change.
    Xml(f_office_xml::Error),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchParagraph => f.write_str("the place names no paragraph of the text"),
            Self::OffText => f.write_str("the place is outside its paragraph's text"),
            Self::Backward => f.write_str("the range ends before it starts"),
            Self::AcrossContainers => f.write_str("the edit crosses the edge of a container"),
            Self::JoinedParagraph => {
                f.write_str("the paragraph is joined to others by deleted paragraph marks")
            }
            Self::Locked => f.write_str("a content control locks the content"),
            Self::NotEditable => f.write_str("the edit changes content that it cannot change"),
            Self::ParagraphBreak => f.write_str("the text holds a paragraph break"),
            Self::NoSuchElement => f.write_str("the edit names an element of another kind"),
            Self::NoSuchPart => f.write_str("the source lacks a part that the edit changes"),
            Self::InvalidValue => f.write_str("a value of the edit is outside its property"),
            Self::NoFreeNumber => {
                f.write_str("the source holds the largest number of a kind that the edit gives")
            }
            Self::NotInStory => {
                f.write_str("the edit does not apply in a header, a footer, a note or a text box")
            }
            Self::MissingRevisionAuthor => {
                f.write_str("the document tracks its changes and no revision author is set")
            }
            Self::UntrackedEdit => {
                f.write_str("the document tracks its changes and the edit has no tracked form")
            }
            Self::Xml(error) => write!(f, "the XML part refused the change: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<f_office_xml::Error> for Refusal {
    fn from(error: f_office_xml::Error) -> Self {
        Self::Xml(error)
    }
}

/// What the edits of a document's source take from its other parts: the style of the paragraph
/// that follows a paragraph of each style, the default paragraph style, and the paragraph styles
/// that put their paragraphs in a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditDefinitions {
    /// The style of the paragraph that follows a paragraph of each style (`w:next`), by
    /// style ID.
    pub following: HashMap<String, String>,
    /// The default paragraph style's ID.
    pub default_paragraph: Option<String>,
    /// The level of the list of each paragraph style whose properties, its own or those of
    /// the styles that it is based on, put its paragraphs in a list (`w:numPr`), by style ID.
    pub listed: HashMap<String, u8>,
}

/// What one transaction, undo or redo of a source, or a change of its composition, changed
/// (**Source step**), which [`SourceDocument::take_back`] takes back exactly, so that the source
/// is as it was before it.
#[derive(Debug)]
#[must_use]
pub(crate) struct SourceStep {
    replaced: Replaced,
    history: HistoryStep,
}

/// What a publication of a source replaced: its part version, its other parts and the
/// definitions of its edits, its version and revision, the next numbers that it gives, and the
/// composition that it showed.
#[derive(Debug)]
struct Replaced {
    root: f_office_xml::XmlRoot,
    parts: SourceParts,
    /// The definitions of the edits that the step read again, if it read them.
    definitions: Option<EditDefinitions>,
    /// The format context before the step, which reads it again when it changes the styles or
    /// the numbering.
    formats: Formats,
    version: VersionId,
    next_version: u64,
    revision: PublicationRevision,
    numbers: NextNumbers,
    composed: Option<Composed>,
}

/// The composition of an input method that a source shows over its committed version (the
/// **display document**): the main part's root and the other parts of the committed version,
/// and what the composition changed from it.
#[derive(Clone, Debug)]
struct Composed {
    root: f_office_xml::XmlRoot,
    parts: SourceParts,
    /// What the composition's edits changed in the committed version.
    changes: Arc<ChangeSet>,
    /// Where each place of the committed version's text lies in the version that shows the
    /// composition.
    positions: PositionMap,
}

/// `commit`, a step from the committed version, as a step from the version that shows `shown`,
/// the composition that the source showed before it, if any: its changes and its places take
/// the composition back first.
fn shown_before(shown: Option<&Composed>, commit: Commit) -> Commit {
    let Some(composed) = shown else {
        return commit;
    };
    let mut changes = composed.changes.inverse();
    changes.then(&commit.changes);
    let mut positions = composed.positions.inverse();
    positions.then(&commit.positions);
    Commit {
        changes: Arc::new(changes),
        positions,
        ..commit
    }
}

/// A step of the history to a version that it keeps: the version, what the step changes, how it
/// moves the places of the text, and the selection after it.
type KeptStep = (
    history::Kept,
    Arc<ChangeSet>,
    PositionMap,
    Option<EditRange>,
);

/// The name of the main part of a source whose parts are not known.
const MAIN_PART: &str = "word/document.xml";

/// The editable source of a document (**Source document**): its main part as XML with every
/// version of its edits, the other parts that its edits change, the history of its
/// transactions, and its publication revision.
#[derive(Debug)]
#[non_exhaustive]
pub struct SourceDocument {
    main: XmlPart,
    parts: SourceParts,
    markup_mode: MarkupMode,
    definitions: EditDefinitions,
    version: VersionId,
    next_version: u64,
    revision: PublicationRevision,
    history: History,
    /// The next drawing ID and annotation number that its edits give.
    numbers: NextNumbers,
    /// The styles, the theme, the numbering and the settings that its text's formatting is read
    /// with.
    formats: Formats,
    /// The composition of an input method that the current version shows over the committed
    /// version, while one is open.
    composed: Option<Composed>,
    /// The name that the tracked changes of its edits record, while the document tracks its
    /// changes (**Revision author**).
    author: Option<String>,
    /// The date that the tracked changes of its edits record (**Revision date**).
    date: Option<String>,
    /// Whether a version tracks its changes, as the source read the switch with its parts or a
    /// transaction last read it or set it, so that the next transaction from that version need
    /// not read the settings part again.
    tracking: Option<(VersionId, bool)>,
    /// Whether the source tracks the edits of its writer as changes of the revision author
    /// whatever the switch of its settings part says (**Own tracking**).
    own_tracking: bool,
    /// The first ID of the lists and the abstract lists that the source's edits add, when they
    /// take IDs of the source's own ([`Self::set_first_new_id`]).
    first_list_id: Option<u32>,
    /// Cached body section layout for O(1) `page_setup` queries across repeated single-paragraph
    /// edits in large documents; cleared whenever any edit can change section breaks or setup.
    sections: std::cell::RefCell<Option<query::SectionCache>>,
    /// The names of the moves of the tracked changes of the parts last asked for them, each with
    /// the version of its part.
    moves: std::cell::RefCell<Vec<(XmlPart, BTreeMap<NodeKey, String>)>>,
}

impl SourceDocument {
    /// The source of the document whose main part is `main`, whose text is read in the markup
    /// mode `markup`, whose edits take `definitions` from its other parts, with the default
    /// limits of its history. Its other parts are not known: an edit that changes one, such as
    /// a new list or a hyperlink, is refused.
    #[must_use]
    pub fn new(main: XmlPart, markup: MarkupMode, definitions: EditDefinitions) -> Self {
        let numbers = NextNumbers::of_main(&main);
        Self {
            main,
            parts: SourceParts::new(MAIN_PART, f_office_xml::Limits::default()),
            markup_mode: markup,
            definitions,
            version: VersionId(0),
            next_version: 1,
            revision: PublicationRevision(0),
            history: History::new(HistoryLimits::default()),
            numbers,
            formats: Formats::default(),
            composed: None,
            author: None,
            date: None,
            tracking: None,
            own_tracking: false,
            first_list_id: None,
            sections: std::cell::RefCell::new(None),
            moves: std::cell::RefCell::default(),
        }
    }

    /// The source with the parts `parts` beside its main part, before any transaction: the
    /// numbers that its edits give are above those of the XML parts among them too, and whether
    /// its version tracks its changes is read from their settings part here, so that the first
    /// transaction need not read it.
    #[must_use]
    pub(crate) fn with_parts(self, parts: SourceParts) -> Self {
        let numbers = parts.xml_parts().fold(self.numbers, NextNumbers::with_part);
        let tracking = Some((self.version, lower::settings::parts_track_revisions(&parts)));
        Self {
            parts,
            numbers,
            tracking,
            ..self
        }
    }

    /// The parts beside the main part that the transactions of the current version changed or
    /// added, with their bytes, in the order of their names. The relationships part keeps the
    /// relationship of an address that an edit stopped naming, such as that of a removed
    /// hyperlink, which [`Self::write_package`] leaves out when no attribute of the main part
    /// names it.
    #[must_use]
    pub fn changed_parts(&self) -> Vec<ChangedPart> {
        self.parts.changed()
    }

    /// The name of the styles part of the current version, which the main part's first styles
    /// relationship names.
    #[must_use]
    pub fn styles_part(&self) -> Option<String> {
        self.parts.part_by_type(crate::ns::REL_STYLES)
    }

    /// The name of the numbering part of the current version, which the main part's first
    /// numbering relationship names.
    #[must_use]
    pub fn numbering_part(&self) -> Option<String> {
        self.parts.numbering_name()
    }

    /// The name of the settings part of the current version, which the main part's first
    /// settings relationship names.
    #[must_use]
    pub fn settings_part(&self) -> Option<String> {
        self.parts.part_by_type(crate::ns::REL_SETTINGS)
    }

    /// The name of the people part of the current version, which the main part's first people
    /// relationship names.
    pub(crate) fn people_part(&self) -> Option<String> {
        self.parts.part_by_type(crate::ns::REL_PEOPLE)
    }

    /// The people part of the current version, when it has one that reads.
    pub(crate) fn people(&self) -> Option<&XmlPart> {
        self.parts.xml(&self.people_part()?)
    }

    /// The authors of the current version in the order that gives them their colors.
    pub(crate) fn author_order(&self) -> crate::authors::AuthorOrder {
        crate::authors::AuthorOrder::of(&mut lower::people::VersionParts {
            main: &self.main,
            parts: &self.parts,
        })
    }

    /// The package `original`, from which the source was read, written with the main part and
    /// the changed parts of the committed version, the relationships part without each
    /// relationship that an edit stopped naming and no attribute of the main part names; every
    /// other part keeps its bytes. The committed version is the current version, without the
    /// composition that the source shows while one is open ([`Self::compose`]). A main part
    /// that differs from the main part as read in no node keeps its entry, so that a source
    /// that no transaction changed, or whose transactions are all undone, writes `original`
    /// byte for byte.
    ///
    /// # Errors
    ///
    /// Returns the writer's error for an original that it does not read, for parts that do
    /// not fit it, and for a package beyond the most bytes of `limits`.
    pub fn write_package(
        &self,
        original: &[u8],
        limits: &f_office_opc::Limits,
    ) -> Result<Vec<u8>, f_office_opc::WriteError> {
        let (main, parts) = self.committed();
        let main_bytes = main.is_edited().then(|| main.to_bytes());
        let written =
            parts.written(|source| named_relationships(parts.xml(source).unwrap_or(&main)));
        let mut changes: Vec<f_office_opc::PartChange<'_>> = main_bytes
            .iter()
            .map(|data| f_office_opc::PartChange::Replace {
                name: parts.main(),
                data,
            })
            .collect();
        changes.extend(written.iter().map(staged::StagedPartChange::part_change));
        f_office_opc::write_package(original, &changes, limits)
    }

    /// Sets the limits of the history, and drops its oldest entries beyond them.
    pub fn set_history_limits(&mut self, limits: HistoryLimits) {
        self.history.set_limits(limits);
    }

    /// The main part in its current version.
    #[must_use]
    pub const fn main(&self) -> &XmlPart {
        &self.main
    }

    /// The markup mode in which the text of the paragraphs is read.
    #[must_use]
    pub const fn markup(&self) -> MarkupMode {
        self.markup_mode
    }

    /// Reads the text of the paragraphs in the markup mode `mode` from now on, as Word's
    /// display for review shows a document with its tracked changes or without them. The
    /// version stays, and the history: an undo moves the places of the text of `mode`. The
    /// commit keeps the version, names no change, and gives the place of each place of the text
    /// before in the text of `mode`: a place in text that `mode` hides goes to where that text
    /// lies. A composition that the source shows ends first, as [`Self::end_composition`] says.
    pub fn set_markup_mode(&mut self, mode: MarkupMode) -> Commit {
        let ended = self.end_composition();
        let shown = shown::stories_map((&self.main, &self.parts), self.markup_mode, mode);
        self.markup_mode = mode;
        self.sections.borrow_mut().take();
        let mut commit = ended.unwrap_or_else(|| Commit {
            before: self.version,
            after: self.version,
            revision: self.revision,
            changes: Arc::new(ChangeSet::new()),
            positions: PositionMap::default(),
            selection: None,
        });
        commit.positions.then(&shown);
        commit
    }

    /// Sets the revision author: the name that the tracked changes of the edits record while
    /// the document tracks its changes, as Word records its user's name. Without one, or with
    /// a name of white space only, an edit of the content of such a document is refused with
    /// [`Refusal::MissingRevisionAuthor`]. The author is no part of the document: an undo or a
    /// redo keeps it.
    pub fn set_revision_author(&mut self, author: Option<String>) {
        self.author = author;
    }

    /// The revision author, if one is set ([`Self::set_revision_author`]).
    #[must_use]
    pub fn revision_author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    /// Sets the revision date: the date and time that the tracked changes of the edits record,
    /// as `w:date` holds it, such as `2026-12-25T10:11:12Z`. Without one they record none. The
    /// date is no part of the document, as the revision author is none.
    pub fn set_revision_date(&mut self, date: Option<String>) {
        self.date = date;
    }

    /// Tracks the edits of the source's writer as changes of the revision author while `on`,
    /// whatever the switch of the settings part says, as Word's Track Changes does for one
    /// writer alone (**Own tracking**): the edits then follow the tracking policy of a document
    /// that tracks its changes, and the settings part keeps its switch. The switch is no part
    /// of the document: an undo or a redo keeps it.
    pub fn set_own_tracking(&mut self, on: bool) {
        self.own_tracking = on;
    }

    /// Makes each list and each abstract list that an edit adds, by a new list or a paste, and the
    /// last paragraph of each new comment (`w14:paraId`), take the lowest ID from `first` on that
    /// none of its kind holds, so that copies of one document that add lists or comments at the
    /// same time each take IDs of their own. With none, the default, each list takes the ID above
    /// the largest of its kind, as Word gives them, and a comment the lowest. No new ID is above
    /// the largest 32-bit signed integer: past it, each takes the lowest ID left.
    pub fn set_first_new_id(&mut self, first: Option<u32>) {
        self.first_list_id = first;
        self.numbers.start_paragraph_ids(first);
    }

    /// Whether the source tracks the edits of its writer whatever the switch of its settings
    /// part says ([`Self::set_own_tracking`]).
    #[must_use]
    pub const fn own_tracking(&self) -> bool {
        self.own_tracking
    }

    /// Whether the next edit of the content becomes a tracked change: the current version
    /// tracks its changes, or the source tracks its writer's own edits.
    #[must_use]
    pub fn tracks_edits(&self) -> bool {
        self.own_tracking || self.tracks_revisions()
    }

    /// Whether the current version tracks its changes: its settings part turns Word's Track
    /// Changes on (`w:trackRevisions`).
    #[must_use]
    pub fn tracks_revisions(&self) -> bool {
        match self.tracking {
            Some((version, on)) if version == self.version && self.composed.is_none() => on,
            _ => lower::settings::parts_track_revisions(&self.parts),
        }
    }

    /// Whether the committed version, whose other parts are `parts`, tracks its changes: as
    /// the source last knew it of that version, else as its settings part says, which the
    /// source then keeps.
    fn committed_tracking(&mut self, parts: &SourceParts) -> bool {
        if let Some((version, on)) = self.tracking
            && version == self.version
        {
            return on;
        }
        let on = lower::settings::parts_track_revisions(parts);
        self.tracking = Some((self.version, on));
        on
    }

    /// The edits that the document leaves to a reader while its settings part enforces its
    /// protection (`w:documentProtection`), none for a document that is not protected. The
    /// edits of the source do not ask for it: their caller does.
    #[must_use]
    pub fn protection(&self) -> Option<DocumentProtection> {
        lower::settings::parts_protection(&self.parts)
    }

    /// The current version.
    #[must_use]
    pub const fn version(&self) -> VersionId {
        self.version
    }

    /// The publication revision of the current version.
    #[must_use]
    pub const fn revision(&self) -> PublicationRevision {
        self.revision
    }

    /// The text of the paragraph `paragraph` of the current version, with the map between its
    /// bytes and the places of its source.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchParagraph`] for an element that is no paragraph of the text.
    pub fn text(&self, paragraph: NodeKey) -> Result<TextSourceMap, Refusal> {
        lower::text_map(self.part_of(paragraph), paragraph, self.markup_mode)
    }

    /// The entries that the undo history keeps, done and undone, each with the versions before
    /// and after its transaction.
    #[must_use]
    pub fn history_entry_count(&self) -> usize {
        self.history.entries()
    }

    /// The bytes that the entries of the undo history keep, by the estimate that
    /// [`HistoryLimits::bytes`] limits.
    #[must_use]
    pub const fn retained_history_bytes(&self) -> usize {
        self.history.bytes()
    }

    /// Where the current version stands among the steps of the undo history.
    #[must_use]
    pub fn history_place(&self) -> HistoryPlace {
        self.history.place()
    }

    /// Whether an undo can make an earlier version current.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether a redo can make a later version current again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Runs `edits` as one transaction on the committed version, with `selection` the selection
    /// before it, and publishes the new version. A composition that the source shows goes: the
    /// commit runs from the version that shows it, and its changes and places take it back
    /// first. A refused edit leaves the version, the history, the revision and the composition
    /// as they were.
    ///
    /// # Errors
    ///
    /// Returns the [`Refusal`] of the first edit that cannot be made.
    pub fn apply(
        &mut self,
        edits: &[Edit],
        selection: Option<EditRange>,
        mode: HistoryMode,
    ) -> Result<Commit, Refusal> {
        self.apply_step(edits, selection, mode)
            .map(|(commit, _)| commit)
    }

    /// [`Self::apply`], with what the transaction changed, for [`Self::take_back`].
    pub(crate) fn apply_step(
        &mut self,
        edits: &[Edit],
        selection: Option<EditRange>,
        mode: HistoryMode,
    ) -> Result<(Commit, SourceStep), Refusal> {
        let (main, committed) = self.committed();
        let tracking = self.committed_tracking(&committed);
        let mut work = Work::new(
            (main, committed),
            (self.markup_mode, &self.definitions),
            self.numbers.clone(),
            tracking,
        )
        .with_author(self.author.as_deref(), self.date.as_deref())
        .with_formats(&self.formats)
        .with_own_tracking(self.own_tracking)
        .with_first_list_id(self.first_list_id)
        .with_outside(mode == HistoryMode::Outside);
        for edit in edits {
            work.edit(edit)?;
        }
        let (part, parts, done) = work.finish()?;
        let mut replaced = self.replaced();
        let before = self.version;
        let (shown, before_root, before_parts) = self.leave_composition(parts);
        self.main = part;
        if !edits_keep_sections(edits) {
            self.sections.borrow_mut().take();
        }
        self.numbers = done.numbers;
        self.version = VersionId(self.next_version);
        self.next_version += 1;
        self.tracking = Some((self.version, done.tracking));
        self.revision = PublicationRevision(self.revision.0 + 1);
        let changes = Arc::new(done.changes);
        replaced.definitions = self.read_definitions_again(&before_parts, &changes);
        let history = self.history.push(
            history::Entry {
                before: (before, before_root, before_parts),
                after: (self.version, self.main.root().clone(), self.parts.clone()),
                before_selection: selection,
                after_selection: done.selection,
                changes: Arc::clone(&changes),
                positions: done.positions.clone(),
                markup_mode: self.markup_mode,
            },
            mode,
        );
        let commit = Commit {
            before,
            after: self.version,
            revision: self.revision,
            changes,
            positions: done.positions,
            selection: done.selection,
        };
        Ok((
            shown_before(shown.as_ref(), commit),
            SourceStep { replaced, history },
        ))
    }

    /// Shows `edits`, run on the committed version, as the composition of an input method, in
    /// place of the composition that the source showed, if any: the current version is then
    /// the **display document**, which shows the composition, while the source keeps the
    /// version, the revision and the history of the committed version, and
    /// [`Self::write_package`] writes the committed version. The commit runs from the version that showed the composition
    /// before, or from the committed version, to the version that shows this one, and keeps
    /// the version and the revision. [`Self::apply`], [`Self::undo`] and [`Self::redo`] take
    /// the composition back first, and [`Self::end_composition`] takes it back alone. A refused
    /// edit leaves the composition before.
    ///
    /// # Errors
    ///
    /// Returns the [`Refusal`] of the first edit that cannot be made.
    pub fn compose(&mut self, edits: &[Edit]) -> Result<Commit, Refusal> {
        self.compose_step(edits).map(|(commit, _)| commit)
    }

    /// [`Self::compose`], with what the composition changed, for [`Self::take_back`].
    pub(crate) fn compose_step(&mut self, edits: &[Edit]) -> Result<(Commit, SourceStep), Refusal> {
        let (main, committed) = self.committed();
        let tracking = self.committed_tracking(&committed);
        let mut work = Work::new(
            (main, committed),
            (self.markup_mode, &self.definitions),
            self.numbers.clone(),
            tracking,
        )
        .with_author(self.author.as_deref(), self.date.as_deref())
        .with_formats(&self.formats)
        .with_own_tracking(self.own_tracking)
        .with_first_list_id(self.first_list_id);
        for edit in edits {
            work.edit(edit)?;
        }
        let (part, parts, done) = work.finish()?;
        let replaced = self.replaced();
        let (shown, root, committed_parts) = self.leave_composition(parts);
        self.main = part;
        if !edits_keep_sections(edits) {
            self.sections.borrow_mut().take();
        }
        let composed = Composed {
            root,
            parts: committed_parts,
            changes: Arc::new(done.changes),
            positions: done.positions,
        };
        let commit = Commit {
            before: self.version,
            after: self.version,
            revision: self.revision,
            changes: Arc::clone(&composed.changes),
            positions: composed.positions.clone(),
            selection: done.selection,
        };
        self.composed = Some(composed);
        let step = SourceStep {
            replaced,
            history: HistoryStep::Kept,
        };
        Ok((shown_before(shown.as_ref(), commit), step))
    }

    /// Takes back the composition that the source shows, so that the current version is the
    /// committed version again; `None` when it shows none. The commit runs from the version
    /// that showed the composition, and keeps the version and the revision.
    pub fn end_composition(&mut self) -> Option<Commit> {
        self.end_composition_step().map(|(commit, _)| commit)
    }

    /// [`Self::end_composition`], with what ending it changed, for [`Self::take_back`].
    pub(crate) fn end_composition_step(&mut self) -> Option<(Commit, SourceStep)> {
        let replaced = self.replaced();
        let composed = self.composed.take()?;
        // The committed version's root is a version of this part, which restore takes.
        let restored = self.main.restore(composed.root.clone());
        debug_assert!(restored.is_ok());
        self.sections.borrow_mut().take();
        self.parts = composed.parts.clone();
        let commit = Commit {
            before: self.version,
            after: self.version,
            revision: self.revision,
            changes: Arc::new(ChangeSet::new()),
            positions: PositionMap::default(),
            selection: None,
        };
        let step = SourceStep {
            replaced,
            history: HistoryStep::Kept,
        };
        Some((shown_before(Some(&composed), commit), step))
    }

    /// Makes the version before the last transaction current again, as it was, and publishes it
    /// with the next revision; `None` when no transaction is left to undo. A composition that
    /// the source shows goes first, as [`Self::apply`] says.
    pub fn undo(&mut self) -> Option<Commit> {
        self.undo_step().map(|(commit, _)| commit)
    }

    /// [`Self::undo`], with what the undo changed, for [`Self::take_back`].
    pub(crate) fn undo_step(&mut self) -> Option<(Commit, SourceStep)> {
        let replaced = self.replaced();
        let entry = self.history.undo()?;
        let kept = (
            entry.before.clone(),
            Arc::new(entry.changes.inverse()),
            entry.positions.inverse(),
            entry.before_selection,
        );
        let markup = entry.markup_mode;
        let kept = self.in_markup(kept, markup);
        Some(self.publish(kept, (replaced, HistoryStep::Undone)))
    }

    /// Makes the version after the last undone transaction current again, and publishes it with
    /// the next revision; `None` when no undone transaction is left. A composition that the
    /// source shows goes first, as [`Self::apply`] says.
    pub fn redo(&mut self) -> Option<Commit> {
        self.redo_step().map(|(commit, _)| commit)
    }

    /// [`Self::redo`], with what the redo changed, for [`Self::take_back`].
    pub(crate) fn redo_step(&mut self) -> Option<(Commit, SourceStep)> {
        let replaced = self.replaced();
        let entry = self.history.redo()?;
        let kept = (
            entry.after.clone(),
            Arc::clone(&entry.changes),
            entry.positions.clone(),
            entry.after_selection,
        );
        let markup = entry.markup_mode;
        let kept = self.in_markup(kept, markup);
        Some(self.publish(kept, (replaced, HistoryStep::Redone)))
    }

    /// The step `kept` of the history, whose places are those of the text in the markup mode
    /// `markup`, as a step of the text in the source's mode: its places go to the text of
    /// `markup` in the current version, through the step, and back in the version that it makes
    /// current, and its changes name the paragraphs, whose text differs in the two modes.
    fn in_markup(&self, kept: KeptStep, markup: MarkupMode) -> KeptStep {
        if Changes::of(markup) == Changes::of(self.markup_mode) {
            return kept;
        }
        let (version, changes, positions, selection) = kept;
        let (now, now_parts) = self.committed();
        let mut then = now.clone();
        // A kept version is a version of this part, which restore takes.
        let restored = then.restore(version.1.clone());
        debug_assert!(restored.is_ok());
        let back = shown::stories_map((&then, &version.2), markup, self.markup_mode);
        let mut through = shown::stories_map((&now, &now_parts), self.markup_mode, markup);
        through.then(&positions);
        through.then(&back);
        let mut named = ChangeSet::new();
        named.parts.clone_from(&changes.parts);
        for block in &changes.blocks {
            named.record(*block);
            let BlockChange::Changed { node } = *block else {
                continue;
            };
            let part = version.2.xml_numbered(node.part()).unwrap_or(&then);
            // The text that the paragraph shows in `markup` is that of each paragraph that
            // joins it there.
            for segment in lower::segments(part, node, markup) {
                if let Some(reader) = shown::reader_of(part, segment, self.markup_mode) {
                    named.record(BlockChange::Changed { node: reader });
                }
            }
        }
        (
            version,
            Arc::new(named),
            through,
            selection.map(|selection| back.map_range(selection)),
        )
    }

    /// Takes back `step`, the last step of the source, so that its version, its other parts,
    /// the definitions of its edits, its revision, the next numbers that it gives, its
    /// composition and its history are as they were before it.
    pub(crate) fn take_back(&mut self, step: SourceStep) {
        let SourceStep { replaced, history } = step;
        // The part version that a step replaced is a version of this part, which restore takes.
        let restored = self.main.restore(replaced.root);
        debug_assert!(restored.is_ok());
        self.sections.borrow_mut().take();
        self.parts = replaced.parts;
        if let Some(definitions) = replaced.definitions {
            self.definitions = definitions;
        }
        self.formats = replaced.formats;
        self.version = replaced.version;
        self.next_version = replaced.next_version;
        self.revision = replaced.revision;
        self.numbers = replaced.numbers;
        self.composed = replaced.composed;
        self.history.take_back(history);
    }

    /// What a publication would replace now.
    fn replaced(&self) -> Replaced {
        Replaced {
            root: self.main.root().clone(),
            parts: self.parts.clone(),
            definitions: None,
            formats: self.formats.clone(),
            version: self.version,
            next_version: self.next_version,
            revision: self.revision,
            numbers: self.numbers.clone(),
            composed: self.composed.clone(),
        }
    }

    /// The main part and the other parts of the committed version: the current version, or
    /// the version under the composition that the source shows.
    fn committed(&self) -> (XmlPart, SourceParts) {
        let Some(composed) = &self.composed else {
            return (self.main.clone(), self.parts.clone());
        };
        let mut main = self.main.clone();
        // The committed version's root is a version of this part, which restore takes.
        let restored = main.restore(composed.root.clone());
        debug_assert!(restored.is_ok());
        (main, composed.parts.clone())
    }

    /// Takes the composition that the source shows, if any, and puts `parts` in place of the
    /// current other parts. Gives the composition, and the main part's root and the other parts
    /// of the committed version before the step.
    fn leave_composition(
        &mut self,
        parts: SourceParts,
    ) -> (Option<Composed>, f_office_xml::XmlRoot, SourceParts) {
        let current = std::mem::replace(&mut self.parts, parts);
        match self.composed.take() {
            Some(composed) => {
                let (root, parts) = (composed.root.clone(), composed.parts.clone());
                (Some(composed), root, parts)
            }
            None => (None, self.main.root().clone(), current),
        }
    }

    /// Makes the kept version `(id, root, parts)` current and publishes it, with what the step
    /// to it changed, how it moved the places of the text, and the selection after it, as the
    /// step `history` of the history that replaced `replaced`. A composition that the source
    /// shows goes first, as [`Self::apply`] says.
    fn publish(
        &mut self,
        ((id, root, parts), changes, positions, selection): KeptStep,
        (mut replaced, history): (Replaced, HistoryStep),
    ) -> (Commit, SourceStep) {
        let before = self.version;
        let (shown, _, before_parts) = self.leave_composition(parts);
        // A kept version is a version of this part, which restore takes.
        let restored = self.main.restore(root);
        debug_assert!(restored.is_ok());
        self.sections.borrow_mut().take();
        self.version = id;
        self.revision = PublicationRevision(self.revision.0 + 1);
        replaced.definitions = self.read_definitions_again(&before_parts, &changes);
        let commit = Commit {
            before,
            after: id,
            revision: self.revision,
            changes,
            positions,
            selection,
        };
        (
            shown_before(shown.as_ref(), commit),
            SourceStep { replaced, history },
        )
    }

    /// Reads the definitions that the edits take from the styles part again when `changes`,
    /// the step from the parts `before` to the current parts, changed, added or removed the
    /// styles part: none when the current version has no styles part that reads. Returns the
    /// definitions that it replaced.
    fn read_definitions_again(
        &mut self,
        before: &SourceParts,
        changes: &ChangeSet,
    ) -> Option<EditDefinitions> {
        if changes.parts.is_empty() {
            return None;
        }
        self.formats = self.formats.again((before, &self.parts), changes);
        let styles_changed = [before, &self.parts]
            .into_iter()
            .filter_map(|parts| parts.part_by_type(crate::ns::REL_STYLES))
            .any(|name| {
                let name = name.trim_start_matches('/');
                changes
                    .parts
                    .iter()
                    .any(|part| part.eq_ignore_ascii_case(name))
            });
        styles_changed.then(|| {
            let definitions = self.parts.definitions();
            std::mem::replace(&mut self.definitions, definitions)
        })
    }
}

/// Whether every edit in `edits` stays inside a single paragraph's text or run properties and
/// therefore cannot add, remove, or modify any `w:sectPr` element.
fn edits_keep_sections(edits: &[Edit]) -> bool {
    edits.iter().all(|edit| {
        matches!(
            edit,
            Edit::ReplaceText { range, .. }
                | Edit::SetRunProperties { range, .. }
                | Edit::ClearRunProperties { range }
                if range.start.paragraph == range.end.paragraph
        )
    })
}

/// The IDs that the attributes of `part` in the namespace of relationships name.
fn named_relationships(part: &XmlPart) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    for node in markup::elements(part) {
        named.extend(
            part.attributes(node)
                .into_iter()
                .filter(|attribute| attribute.name.namespace == Some(crate::ns::R))
                .map(|attribute| attribute.value.to_string()),
        );
    }
    named
}
