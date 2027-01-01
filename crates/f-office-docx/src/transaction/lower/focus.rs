//! The part that an edit works on (**Part at work**): the places of an edit name the paragraphs
//! or the elements of one story, and the edit works on the part that holds the story, with the
//! main part and the other parts beside it. What Word turns off in a story is refused here, before
//! an edit changes anything.

use f_office_xml::{NodeKey, XmlPart};

use super::super::{CaptionPlace, ObjectPlace};
use super::Work;
use crate::sources::StoryKey;
use crate::transaction::elements::PropertyOwner;
use crate::transaction::stories::story_of;
use crate::transaction::{BreakKind, Edit, EditPosition, EditRange, Refusal, SourceDocument};

/// Where an edit works: at a place of the text, which the edits before it may have moved, or at
/// an element.
#[derive(Clone, Copy)]
enum At {
    Text(EditPosition),
    Element(NodeKey),
}

/// Where an edit works, from its first place to its last when it names two.
type Places = (At, Option<At>);

/// The places of `range`.
const fn ends(range: &EditRange) -> Places {
    (At::Text(range.start), Some(At::Text(range.end)))
}

/// The one element `node`.
const fn one(node: NodeKey) -> Places {
    (At::Element(node), None)
}

/// The two elements `first` and `last`.
const fn two(first: NodeKey, last: NodeKey) -> Places {
    (At::Element(first), Some(At::Element(last)))
}

/// The places that the owner `owner` of properties names; none for the body.
fn owner(owner: &PropertyOwner) -> Option<Places> {
    Some(match owner {
        PropertyOwner::Runs(range) => ends(range),
        PropertyOwner::Mark(node)
        | PropertyOwner::Paragraph(node)
        | PropertyOwner::Cell(node)
        | PropertyOwner::Row(node)
        | PropertyOwner::RowExceptions(node)
        | PropertyOwner::Table(node) => one(*node),
        PropertyOwner::Body => return None,
    })
}

/// The place of the text that holds a new drawing at `place`.
const fn drawn_at(place: &ObjectPlace) -> At {
    match place {
        ObjectPlace::InText(at) => At::Text(*at),
        ObjectPlace::WithText { paragraph, .. } | ObjectPlace::OnPage { paragraph, .. } => {
            At::Element(*paragraph)
        }
    }
}

/// The element that a caption at `place` goes with.
const fn captioned(place: CaptionPlace) -> NodeKey {
    match place {
        CaptionPlace::Above(block) | CaptionPlace::Below(block) => block,
        CaptionPlace::Beside { object, .. } => object,
    }
}

/// The places of `edit`; none for an edit of the whole document, of its
/// definitions or its settings, or of a comment, whose marks the main part holds.
fn places(edit: &Edit) -> Option<Places> {
    Some(match edit {
        Edit::ReplaceText { range, .. }
        | Edit::ReplaceParagraphs { range, .. }
        | Edit::SetRunProperties { range, .. }
        | Edit::ClearRunProperties { range }
        | Edit::SetParagraphProperties { range, .. }
        | Edit::ClearParagraphProperties { range }
        | Edit::SetList { range, .. }
        | Edit::ChangeListLevel { range, .. }
        | Edit::NewList { range, .. }
        | Edit::SetHyperlink { range, .. }
        | Edit::RemoveHyperlink { range, .. }
        | Edit::SetSectionProperties { range, .. }
        | Edit::Paste { range, .. }
        | Edit::AcceptRevisions { range, .. }
        | Edit::RejectRevisions { range, .. }
        | Edit::AddComment { range, .. }
        | Edit::CommentOnRevision { range, .. }
        | Edit::MoveComment { range, .. }
        | Edit::SetRevisions { range, .. }
        | Edit::SetField { range, .. } => ends(range),
        Edit::FinishMove { from, .. } => ends(from),
        Edit::SplitParagraph { at }
        | Edit::InsertTable { at, .. }
        | Edit::InsertBreak { at, .. }
        | Edit::InsertPicture { at, .. }
        | Edit::InsertObject { at, .. }
        | Edit::InsertHeader { at, .. }
        | Edit::InsertFooter { at, .. }
        | Edit::RemoveHeader { at, .. }
        | Edit::RemoveFooter { at, .. }
        | Edit::SetOwnFirstPage { at, .. }
        | Edit::InsertFootnote { at }
        | Edit::InsertEndnote { at } => (At::Text(*at), None),
        Edit::MergeParagraphs { first, second } => two(*first, *second),
        Edit::SetMarkProperties { paragraph, .. } | Edit::InsertFloating { paragraph, .. } => {
            one(*paragraph)
        }
        Edit::CopyFormatting { to, .. } => ends(to),
        Edit::InsertRows { cell, .. }
        | Edit::InsertColumns { cell, .. }
        | Edit::SplitTable { cell }
        | Edit::ResizeTableColumn { cell, .. }
        | Edit::ResizeTableRow { cell, .. } => one(*cell),
        Edit::DeleteRows { first, last }
        | Edit::DeleteColumns { first, last }
        | Edit::MergeCells { first, last }
        | Edit::SplitCells { first, last, .. }
        | Edit::DeleteCells { first, last, .. }
        | Edit::SetHeaderRows { first, last, .. }
        | Edit::DistributeColumns { first, last }
        | Edit::SetCellSize { first, last, .. }
        | Edit::SetCellBorders { first, last, .. } => two(*first, *last),
        Edit::DeleteTable { table }
        | Edit::SetGridColumns { table, .. }
        | Edit::FitTable { table, .. }
        | Edit::ResizeTable { table, .. }
        | Edit::MoveTable { table, .. } => one(*table),
        Edit::SetRowGrid { row, .. } => one(*row),
        // A drawing moves within its part, which its place belongs to.
        Edit::ResizeObject { object, .. }
        | Edit::RotateObject { object, .. }
        | Edit::MoveObject { object, .. }
        | Edit::SetObjectWrap { object, .. }
        | Edit::CropPicture { object, .. }
        | Edit::ReorderObject { object, .. }
        | Edit::SetAltText { object, .. }
        | Edit::ReplacePicture { object, .. }
        | Edit::SetWrapPoints { object, .. }
        | Edit::SetObjectPosition { object, .. }
        | Edit::SetTextWrapping { object, .. }
        | Edit::KeepAspect { object, .. }
        | Edit::SetPictureStyle { object, .. }
        | Edit::SetPictureBorder { object, .. }
        | Edit::UngroupObject { object, .. }
        | Edit::DeleteObject { object }
        | Edit::RemoveFloating { object }
        | Edit::SetPictureFiles { object, .. }
        | Edit::SetObjectPart { object, .. } => one(*object),

        Edit::GroupObjects { members, .. } => one(members.first()?.object),
        Edit::InsertShape { at, .. } => (drawn_at(at), None),
        Edit::InsertCaption { caption } => one(captioned(caption.place)),
        Edit::SetCellProperties { cells, .. } => two(*cells.first()?, *cells.last()?),
        Edit::SetPropertyElement { owner: of, .. }
        | Edit::SetPropertyRevision { owner: of, .. } => return owner(of),
        Edit::AddStyle { .. }
        | Edit::SetDefinition { .. }
        | Edit::SetTrackRevisions { .. }
        | Edit::SetEvenAndOddHeaders { .. }
        | Edit::ReviewAll { .. }
        | Edit::ReplyToComment { .. }
        | Edit::SetCommentParagraphId { .. }
        | Edit::ResolveComment { .. }
        | Edit::DeleteComment { .. } => return None,
    })
}

/// Whether `edit` may run only on the body and its tables: a comment, a note, a page or a column
/// break, and the properties, the header or the footer of a section, which Word turns off in every other story.
const fn needs_body(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::AddComment { .. }
            | Edit::CommentOnRevision { .. }
            | Edit::MoveComment { .. }
            | Edit::SetSectionProperties { .. }
            | Edit::InsertHeader { .. }
            | Edit::InsertFooter { .. }
            | Edit::RemoveHeader { .. }
            | Edit::RemoveFooter { .. }
            | Edit::SetOwnFirstPage { .. }
            | Edit::InsertFootnote { .. }
            | Edit::InsertEndnote { .. }
            | Edit::InsertBreak {
                kind: BreakKind::Page | BreakKind::Column,
                ..
            }
    )
}

impl Work<'_> {
    /// Makes the part at work the one that the places of `edit` name, the main part for an edit
    /// without a place, and refuses an edit whose places lie in two stories and one that Word
    /// turns off in its story.
    pub(super) fn enter_story_of(&mut self, edit: &Edit) -> Result<(), Refusal> {
        let Some((first, second)) = places(edit) else {
            return self.leave_focus();
        };
        let first = self.node_at(first);
        self.focus(first)?;
        let second = second.map(|second| self.node_at(second));
        let second = second.filter(|second| *second != first);
        // The walk up to the story is spared for an edit at one place that every story takes.
        if second.is_none() && !needs_body(edit) {
            return Ok(());
        }
        let Some(story) = story_of(&self.part, first) else {
            // An element that left the text, which the edit itself refuses.
            return Ok(());
        };
        if let Some(second) = second
            && (second.part() != first.part()
                || story_of(&self.part, second).is_some_and(|other| other != story))
        {
            return Err(Refusal::AcrossContainers);
        }
        if story != StoryKey::Body && needs_body(edit) {
            return Err(Refusal::NotInStory);
        }
        Ok(())
    }

    /// The element of the place `at` as the edits before left it.
    fn node_at(&self, at: At) -> NodeKey {
        match at {
            At::Text(place) => self.positions.map(place).paragraph,
            At::Element(node) => node,
        }
    }

    /// Makes the part of the node `node` the part at work. A key of no part leaves the main part
    /// at work, which knows no node of it.
    pub(super) fn focus(&mut self, node: NodeKey) -> Result<(), Refusal> {
        if self.part.number() == node.part() {
            return Ok(());
        }
        self.leave_focus()?;
        let Some((name, part)) = self
            .parts
            .name_numbered(node.part())
            .map(str::to_owned)
            .zip(self.parts.xml_numbered(node.part()).cloned())
        else {
            return Ok(());
        };
        self.main = Some(std::mem::replace(&mut self.part, part));
        self.parts.set_story_part(Some(name));
        Ok(())
    }

    /// Makes the main part the part at work again, and keeps the part that was at work among the
    /// parts beside it when an edit changed it.
    pub(super) fn leave_focus(&mut self) -> Result<(), Refusal> {
        self.drop_emptied_fields()?;
        self.settle_moves()?;
        self.follow_text_boxes()?;
        let Some(main) = self.main.take() else {
            return Ok(());
        };
        let part = std::mem::replace(&mut self.part, main);
        let name = self.parts.story_part().to_owned();
        self.parts.set_story_part(None);
        let changed = self
            .parts
            .xml(&name)
            .is_some_and(|before| !before.is_version(&part));
        if changed && let Some(kept) = self.parts.xml_mut(&name) {
            *kept = part;
        }
        Ok(())
    }

    /// The main part, whichever part is at work.
    pub(super) fn main_part(&self) -> &XmlPart {
        self.main.as_ref().unwrap_or(&self.part)
    }
}

impl SourceDocument {
    /// A transaction on a copy of the current version, which only reads, with the part of `node`
    /// at work.
    pub(in crate::transaction) fn reading_work(&self, node: NodeKey) -> Work<'_> {
        let mut work = Work::new(
            (self.main.clone(), self.parts.clone()),
            (self.markup_mode, &self.definitions),
            self.numbers.clone(),
            false,
        );
        // A part that no edit changed yet is left as it is, which nothing refuses.
        let focused = work.focus(node);
        debug_assert!(focused.is_ok());
        work
    }
}
