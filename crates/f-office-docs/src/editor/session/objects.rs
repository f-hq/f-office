//! The commands of the pointer on the page: the edits of a picture or a shape, the move of the
//! selected text to where the pointer drops it, and another format for the text that was just
//! pasted. Each is one step of the history.

use f_office::Length;
use f_office::edit::{EditLimits, image_file};
use f_office::transaction::{
    Affinity, CaptionPlace, Edit, EditPosition, EditRange, Fragment, HistoryMode, NewCaption,
    NewShape, NodeKey, ObjectPlace, PasteFormat, ShapeKind, TablePart, VersionId,
};

use super::{EditorSession, inserted, is_empty};
use crate::editor::commands::{CommandOutcome, EditorCommand, ObjectChange};
use crate::editor::{EditRefusal, Selection, SourceHost};

/// The points of an inch.
const POINTS_PER_INCH: i64 = 72;

/// The width and the height in inches that Word gives a shape drawn by a click.
const SHAPE_INCHES: (i64, i64) = (1, 1);

/// The width and the height of a new text box in inches, which hold a few words.
const TEXT_BOX_INCHES: (i64, i64) = (2, 1);

/// The text that was just pasted, for as long as no other edit follows the paste (**Paste
/// offer**).
#[derive(Clone, Debug)]
pub(super) struct Pasted {
    fragment: Fragment,
    format: PasteFormat,
    /// The version that the paste made, or that another person's edit made of it.
    version: VersionId,
    /// Where the pasted text ends.
    end: EditPosition,
}

impl Pasted {
    pub(super) const fn new(
        fragment: Fragment,
        format: PasteFormat,
        (version, end): (VersionId, EditPosition),
    ) -> Self {
        Self {
            fragment,
            format,
            version,
            end,
        }
    }

    /// Follows another person's edit, which made the version `after` of the version `before`.
    pub(super) fn follow(
        &mut self,
        (before, after): (VersionId, VersionId),
        map: impl Fn(EditPosition) -> EditPosition,
    ) {
        if self.version == before {
            self.version = after;
            self.end = map(self.end);
        }
    }
}

/// Whether the commands of the pointer run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::EditObject { .. }
            | EditorCommand::EditObjects(_)
            | EditorCommand::GroupObjects { .. }
            | EditorCommand::InsertShape(_)
            | EditorCommand::InsertCaption { .. }
            | EditorCommand::CopyObject { .. }
            | EditorCommand::MoveSelection { .. }
            | EditorCommand::SetPasteFormat(_)
    )
}

/// The edit that makes `change` of the drawing `object`.
fn edit_of(object: NodeKey, change: ObjectChange) -> Result<Edit, EditRefusal> {
    Ok(match change {
        ObjectChange::Size { width, height } => Edit::ResizeObject {
            object,
            width,
            height,
        },
        ObjectChange::Rotation(rotation) => Edit::RotateObject { object, rotation },
        ObjectChange::Place(to) => Edit::MoveObject { object, to },
        ObjectChange::Wrap { wrap, at } => Edit::SetObjectWrap { object, wrap, at },
        ObjectChange::Crop {
            crop,
            width,
            height,
        } => Edit::CropPicture {
            object,
            crop,
            width,
            height,
        },
        ObjectChange::Order(order) => Edit::ReorderObject { object, order },
        ObjectChange::AltText(text) => Edit::SetAltText { object, text },
        ObjectChange::Picture(bytes) => Edit::ReplacePicture {
            object,
            file: image_file(bytes, &EditLimits::default())
                .map_err(|error| EditRefusal::InvalidArgument(error.to_string()))?,
        },
        ObjectChange::WrapPoints(points) => Edit::SetWrapPoints { object, points },
        ObjectChange::Position(position) => Edit::SetObjectPosition { object, position },
        ObjectChange::TextWrapping { sides, distances } => Edit::SetTextWrapping {
            object,
            sides,
            distances,
        },
        ObjectChange::KeepAspect(on) => Edit::KeepAspect { object, on },
        ObjectChange::PictureStyle(style) => Edit::SetPictureStyle { object, style },
        ObjectChange::PictureBorder(border) => Edit::SetPictureBorder { object, border },
        ObjectChange::Ungroup(at) => Edit::UngroupObject { object, at },
        ObjectChange::Delete => Edit::DeleteObject { object },
    })
}

/// Whether `ch` is a character of a word, which a space parts from the next word.
fn in_word(ch: Option<char>) -> bool {
    ch.is_some_and(char::is_alphanumeric)
}

impl<H: SourceHost> EditorSession<H> {
    pub(super) fn dispatch_object(
        &mut self,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            EditorCommand::EditObject { object, changes } => {
                self.edit_objects(vec![(object, changes)])
            }
            EditorCommand::EditObjects(objects) => self.edit_objects(objects),
            EditorCommand::GroupObjects { members, at } => {
                self.commit_here(&[Edit::GroupObjects { members, at }])
            }
            EditorCommand::InsertShape(kind) => self.insert_shape(kind),
            EditorCommand::InsertCaption {
                label,
                text,
                above,
                place,
            } => self.insert_caption(label, text, (above, place)),
            EditorCommand::CopyObject { object, cut } => self.copy_object(object, cut),
            EditorCommand::MoveSelection { to, copy } => self.move_selection(to, copy),
            EditorCommand::SetPasteFormat(format) => self.set_paste_format(format),
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Copies the drawing `object`, and deletes it for `cut` in one step.
    fn copy_object(&mut self, object: NodeKey, cut: bool) -> Result<CommandOutcome, EditRefusal> {
        let payload = self.source().copy_object(object)?;
        if cut {
            self.commit_here(&[Edit::DeleteObject { object }])?;
        }
        Ok(CommandOutcome::Clipboard {
            payload,
            mutated: cut,
        })
    }

    /// Makes the changes of each drawing of `objects` in one step.
    fn edit_objects(
        &mut self,
        objects: Vec<(NodeKey, Vec<ObjectChange>)>,
    ) -> Result<CommandOutcome, EditRefusal> {
        let edits = objects
            .into_iter()
            .flat_map(|(object, changes)| {
                let edit = move |change| edit_of(object, change);
                changes.into_iter().map(edit)
            })
            .collect::<Result<Vec<Edit>, EditRefusal>>()?;
        if edits.is_empty() {
            return Ok(CommandOutcome::NoOp);
        }
        self.commit_here(&edits)
    }

    /// Draws a shape of the kind `kind` in front of the text, at the top left of the paragraph
    /// of the caret. The caret goes into a new text box.
    fn insert_shape(&mut self, kind: ShapeKind) -> Result<CommandOutcome, EditRefusal> {
        let (width, height) = match kind {
            ShapeKind::TextBox => TEXT_BOX_INCHES,
            _ => SHAPE_INCHES,
        };
        let inches = |count: i64| {
            Length::from_points(count * POINTS_PER_INCH).ok_or(EditRefusal::InvalidPosition)
        };
        let shape = NewShape::new(kind, inches(width)?, inches(height)?);
        let at = ObjectPlace::WithText {
            paragraph: self.selection_range().end.paragraph,
            left: Length::ZERO,
            top: Length::ZERO,
        };
        self.commit_to_caret(&[Edit::InsertShape { at, shape }])
    }

    /// Inserts the caption of the label `label` at `place`, or else above or below the table of
    /// the selection, or its paragraph outside the tables.
    fn insert_caption(
        &mut self,
        label: String,
        text: String,
        (above, place): (bool, Option<CaptionPlace>),
    ) -> Result<CommandOutcome, EditRefusal> {
        let place = place.unwrap_or_else(|| {
            let source = self.source();
            let paragraph = self.selection_range().end.paragraph;
            let cell = source.cell_of(paragraph);
            let block = cell
                .and_then(|cell| source.table_of(cell))
                .unwrap_or(paragraph);
            if above {
                CaptionPlace::Above(block)
            } else {
                CaptionPlace::Below(block)
            }
        });
        // A word keeps its distance from the number; a colon stands at it.
        let text = if in_word(text.chars().next()) {
            format!(" {text}")
        } else {
            text
        };
        let caption = NewCaption::new(label, text, place);
        self.commit_to_caret(&[Edit::InsertCaption { caption }])
    }

    /// The width and the height of the picture of the drawing `object` at the resolution of its
    /// own file, less what its crop cuts off, which Reset of the Layout dialog gives it. None for
    /// a drawing without a picture.
    #[must_use]
    pub fn picture_size(&self, object: NodeKey) -> Option<(Length, Length)> {
        /// The whole of a picture's side in the units of its crop.
        const WHOLE: i64 = 100_000;
        let source = self.source();
        let picture = source.saved_picture(object)?;
        let file = image_file(picture.data.to_vec(), &EditLimits::default()).ok()?;
        let crop = source.object_properties(object)?.crop;
        let kept = |side: Length, cut: i64| {
            Some(Length::from_units(
                side.units().checked_mul(WHOLE - cut)? / WHOLE,
            ))
        };
        let (width, height) = file.size();
        Some((
            kept(width, crop.left + crop.right)?,
            kept(height, crop.top + crop.bottom)?,
        ))
    }

    /// Where the text that was just pasted ends, and the format that it has; none once another
    /// edit of the person followed the paste, and for a paste that holds no formatting to
    /// choose.
    #[must_use]
    pub fn paste_offer(&self) -> Option<(EditPosition, PasteFormat)> {
        self.pasted
            .as_ref()
            .filter(|pasted| pasted.version == self.source().version())
            .map(|pasted| (pasted.end, pasted.format))
    }

    /// Withdraws the paste offer, as the Escape key does.
    pub fn end_paste_offer(&mut self) {
        self.pasted = None;
    }

    /// Pastes the text that was just pasted again in the format `format`, in place of the paste
    /// before: one undo takes the whole paste back.
    fn set_paste_format(&mut self, format: PasteFormat) -> Result<CommandOutcome, EditRefusal> {
        let version = self.source().version();
        let Some(pasted) = self
            .pasted
            .take_if(|pasted| pasted.version == version && pasted.format != format)
        else {
            return Ok(CommandOutcome::NoOp);
        };
        self.undo()?;
        self.paste(pasted.fragment, format).or_else(|refusal| {
            self.redo()?;
            Err(refusal)
        })
    }

    /// Moves the selected text to `to`, or copies it there for `copy`, in one step, and selects
    /// it there. Text of whole words takes its space along, as Word's smart cut and paste does:
    /// no two spaces stay where it was, and one space parts it from the words beside it.
    fn move_selection(
        &mut self,
        to: EditPosition,
        copy: bool,
    ) -> Result<CommandOutcome, EditRefusal> {
        if self.selection().cells == Some(TablePart::Cells) {
            return self.move_cells(to, copy);
        }
        let range = self.selection_range();
        if is_empty(range) || self.selection_holds(to) {
            return Ok(CommandOutcome::NoOp);
        }
        let to = EditPosition::new(to.paragraph, to.offset, Affinity::After);
        let spaces = self.moved_spaces(range, to);
        let fragment = self.source().copy(spaces.taken)?;
        let space = |wanted: bool| {
            wanted.then(|| Edit::ReplaceText {
                range: EditRange::caret(to),
                text: " ".to_owned(),
            })
        };
        let mut edits = Vec::with_capacity(4);
        edits.extend(space(spaces.before));
        edits.push(Edit::Paste {
            range: EditRange::caret(to),
            fragment,
            format: PasteFormat::KeepSource,
        });
        edits.extend(space(spaces.after));
        if !copy {
            edits.push(Edit::FinishMove {
                from: spaces.removed,
                to: inserted(EditRange::caret(to)),
            });
        }
        let commit = self.commit(&edits, HistoryMode::New)?;
        let start =
            commit
                .positions
                .map(EditPosition::new(to.paragraph, to.offset, Affinity::Before));
        let end = commit.positions.map(to);
        self.document.selection = Selection::new(
            EditPosition::new(
                start.paragraph,
                start.offset + usize::from(spaces.before),
                Affinity::After,
            ),
            EditPosition::new(
                end.paragraph,
                end.offset - usize::from(spaces.after),
                Affinity::Before,
            ),
        );
        Ok(self.changed())
    }

    /// Whether the selection holds the place `at`, its two ends among them.
    #[must_use]
    pub fn selection_holds(&self, at: EditPosition) -> bool {
        let range = self.selection_range();
        if is_empty(range) {
            return false;
        }
        let (start, end) = (range.start, range.end);
        if start.paragraph == end.paragraph {
            return at.paragraph == start.paragraph
                && (start.offset..=end.offset).contains(&at.offset);
        }
        if at.paragraph == start.paragraph {
            return at.offset >= start.offset;
        }
        if at.paragraph == end.paragraph {
            return at.offset <= end.offset;
        }
        let order = self.source().story_paragraphs(self.active_story());
        let place = |node| order.iter().position(|paragraph| *paragraph == node);
        match (
            place(start.paragraph),
            place(at.paragraph),
            place(end.paragraph),
        ) {
            (Some(start), Some(at), Some(end)) => start < at && at < end,
            _ => false,
        }
    }

    /// The character before and the character after the place `at` in its paragraph.
    fn beside(&self, at: EditPosition) -> (Option<char>, Option<char>) {
        let Ok(map) = self.source().text(at.paragraph) else {
            return (None, None);
        };
        let split = map.text().split_at_checked(at.offset);
        split.map_or((None, None), |(before, after)| {
            (before.chars().next_back(), after.chars().next())
        })
    }

    /// Whether a space parts the pasted `fragment` from the word before the caret `range` and from
    /// the word after it, as Word's smart cut and paste does: only for words of one line that
    /// carry their formatting, pasted at the edge of a word and not inside one.
    pub(super) fn pasted_spaces(&self, range: EditRange, fragment: &Fragment) -> (bool, bool) {
        let text = &fragment.plain_text;
        let unformatted = fragment.ooxml.is_empty() && fragment.html.is_empty();
        if !is_empty(range) || unformatted || text.contains('\n') {
            return (false, false);
        }
        let (left, right) = self.beside(range.start);
        if in_word(left) == in_word(right) {
            return (false, false);
        }
        (
            in_word(left) && in_word(text.chars().next()),
            in_word(right) && in_word(text.chars().next_back()),
        )
    }

    /// What a move of the text of `range` to `to` does with the spaces around both places.
    fn moved_spaces(&self, range: EditRange, to: EditPosition) -> MovedSpaces {
        let whole = MovedSpaces {
            taken: range,
            removed: range,
            before: false,
            after: false,
        };
        let (outer_left, first) = self.beside(range.start);
        let (last, outer_right) = self.beside(range.end);
        let one = range.start.paragraph == range.end.paragraph;
        let words = in_word(first) || in_word(last) || last == Some(' ');
        if !one || !words || in_word(outer_left) && in_word(first) {
            return whole;
        }
        if in_word(outer_right) && in_word(last) {
            return whole;
        }
        let (left, right) = self.beside(to);
        let mut spaces = whole;
        if last == Some(' ') {
            // A word taken with the space after it leaves the space behind at the end of a
            // text and before a mark.
            if !in_word(right) && range.end.offset > range.start.offset + 1 {
                spaces.taken.end.offset -= 1;
            }
        } else {
            let joins_right = outer_right == Some(' ');
            if outer_left == Some(' ') && (joins_right || !in_word(outer_right)) {
                spaces.removed.start.offset -= 1;
            } else if outer_left.is_none() && joins_right {
                spaces.removed.end.offset += 1;
            }
            spaces.after = in_word(right);
        }
        spaces.before = first != Some(' ') && in_word(left);
        spaces
    }
}

/// The spaces of a move of text (**Smart cut and paste**).
#[derive(Clone, Copy, Debug)]
struct MovedSpaces {
    /// The text that goes to the new place.
    taken: EditRange,
    /// The text that leaves the old place.
    removed: EditRange,
    /// Whether a space goes before the text at its new place.
    before: bool,
    /// Whether a space goes after the text at its new place.
    after: bool,
}
