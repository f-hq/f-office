//! The story that the person edits (**Active story**): the body, a header, a footer, a note or a
//! text box. The selection stays in one story, and names the active one by itself. A command
//! opens another story or goes back to the body, as a double click on a header and Word's Close
//! Header and Footer do, and what Word turns off in a story is refused.

use f_office::transaction::{
    Affinity, Edit, EditPosition, EditRange, HeaderPages, HistoryMode, StoryKey,
};

use super::EditorSession;
use crate::editor::commands::{
    CommandOutcome, EditingAccess, EditorCommand, ObjectAction, ObjectChange,
};
use crate::editor::{EditRefusal, Selection, SourceHost};

/// The text at the start of a new note, its mark and a space, after which Word puts the caret.
const NOTE_START: &str = "\u{fffc} ";

/// Whether the commands of the stories run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::EnterStory(_)
            | EditorCommand::LeaveStory
            | EditorCommand::InsertHeader(_)
            | EditorCommand::InsertFooter(_)
            | EditorCommand::RemoveHeader(_)
            | EditorCommand::RemoveFooter(_)
            | EditorCommand::SetOwnFirstPage(_)
            | EditorCommand::SetEvenAndOddHeaders(_)
            | EditorCommand::InsertFootnote
            | EditorCommand::InsertEndnote
    )
}

/// Whether Word turns `cmd` off in every story but the body: a comment, a note, and a page or a
/// column break.
const fn needs_body(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::AddComment { .. }
            | EditorCommand::OpenCommentDraft
            | EditorCommand::ReplyToChange { .. }
            | EditorCommand::InsertFootnote
            | EditorCommand::InsertEndnote
            | EditorCommand::InsertPageBreak
            | EditorCommand::InsertColumnBreak
    )
}

/// Whether `cmd` draws a shape, lays a drawing out, groups drawings, gives a picture its look or
/// inserts a caption, which a person who may only comment cannot do, not as a suggestion either.
pub(super) fn draws(cmd: &EditorCommand) -> bool {
    let lays_out = |change: &ObjectChange| {
        matches!(
            change,
            ObjectChange::WrapPoints(_)
                | ObjectChange::Position(_)
                | ObjectChange::TextWrapping { .. }
                | ObjectChange::KeepAspect(_)
                | ObjectChange::PictureStyle(_)
                | ObjectChange::PictureBorder(_)
                | ObjectChange::Ungroup(_)
        )
    };
    match cmd {
        EditorCommand::InsertShape(_)
        | EditorCommand::GroupObjects { .. }
        | EditorCommand::InsertCaption { .. }
        | EditorCommand::OpenObjectLayout
        | EditorCommand::OpenInsertCaption
        | EditorCommand::ChangeSelectedObject(
            ObjectAction::EditWrapPoints
            | ObjectAction::Group
            | ObjectAction::Ungroup
            | ObjectAction::Change(_),
        ) => true,
        EditorCommand::EditObject { changes, .. } => changes.iter().any(lays_out),
        EditorCommand::EditObjects(objects) => {
            (objects.iter()).any(|(_, changes)| changes.iter().any(lays_out))
        }
        _ => false,
    }
}

/// Whether Word turns `cmd` off in the story that `story` gives: a note and a text box take no
/// new shape, and a note no caption. Only a command that asks for the story costs its search.
fn has_no_place_in(cmd: &EditorCommand, story: impl FnOnce() -> StoryKey) -> bool {
    match cmd {
        cmd if needs_body(cmd) => story() != StoryKey::Body,
        EditorCommand::InsertShape(_) => !matches!(
            story(),
            StoryKey::Body | StoryKey::Header(_) | StoryKey::Footer(_)
        ),
        EditorCommand::InsertCaption { .. } | EditorCommand::OpenInsertCaption => {
            matches!(story(), StoryKey::Footnote(_) | StoryKey::Endnote(_))
        }
        _ => false,
    }
}

impl<H: SourceHost> EditorSession<H> {
    /// The story that the selection stands in, which the person edits (**Active story**).
    #[must_use]
    pub fn active_story(&self) -> StoryKey {
        self.source()
            .story_of(self.document.selection.focus.paragraph)
            .unwrap_or(StoryKey::Body)
    }

    /// Whether the control of `cmd` is off now: where Word turns it off in the active story, as
    /// outside the body a comment, a footnote or an endnote, and a page or a column break; and
    /// for a person who may only comment one that draws or lays out a drawing.
    #[must_use]
    pub fn is_turned_off(&self, cmd: &EditorCommand) -> bool {
        if self.editing_access() == EditingAccess::Comment && draws(cmd) {
            return true;
        }
        has_no_place_in(cmd, || self.active_story())
    }

    pub(super) fn dispatch_story(
        &mut self,
        cmd: &EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match *cmd {
            EditorCommand::EnterStory(story) => {
                let at = self.start_of(story).ok_or(EditRefusal::InvalidPosition)?;
                Ok(self.go_to(at))
            }
            EditorCommand::LeaveStory => {
                if self.active_story() == StoryKey::Body {
                    return Ok(CommandOutcome::NoOp);
                }
                Ok(self.go_to(self.place_in_body()))
            }
            EditorCommand::InsertHeader(pages) => self.open_margin(pages, true),
            EditorCommand::InsertFooter(pages) => self.open_margin(pages, false),
            EditorCommand::RemoveHeader(pages) => self.remove_margin(pages, true),
            EditorCommand::RemoveFooter(pages) => self.remove_margin(pages, false),
            EditorCommand::SetOwnFirstPage(on) => {
                let at = self.place_in_body();
                let section = self.source().section_at(at);
                if section.is_some_and(|section| section.own_first_page == on) {
                    return Ok(CommandOutcome::NoOp);
                }
                self.commit_here(&[Edit::SetOwnFirstPage { at, on }])
            }
            EditorCommand::SetEvenAndOddHeaders(on) => {
                if self.source().tells_even_pages() == on {
                    return Ok(CommandOutcome::NoOp);
                }
                self.commit_here(&[Edit::SetEvenAndOddHeaders { on }])
            }
            EditorCommand::InsertFootnote => {
                let at = self.selection_range().end;
                self.make_story(Edit::InsertFootnote { at })
            }
            EditorCommand::InsertEndnote => {
                let at = self.selection_range().end;
                self.make_story(Edit::InsertEndnote { at })
            }
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Opens the header, or the footer, that the section of the caret shows on the pages `pages`,
    /// and makes a new one where it shows none.
    fn open_margin(
        &mut self,
        pages: HeaderPages,
        header: bool,
    ) -> Result<CommandOutcome, EditRefusal> {
        let at = self.place_in_body();
        let edit = if header {
            Edit::InsertHeader { at, pages }
        } else {
            Edit::InsertFooter { at, pages }
        };
        if let Some(open) = self.source().shown_margin(at, pages, header) {
            return Ok(self.go_to(open));
        }
        self.make_story(edit)
    }

    /// Takes the header, or the footer, that the section of the caret shows on the pages `pages`
    /// from each section that names it there, so that no page shows it any more. The caret goes
    /// back into the body first when it stands in that one. A section that shows none changes
    /// nothing.
    fn remove_margin(
        &mut self,
        pages: HeaderPages,
        header: bool,
    ) -> Result<CommandOutcome, EditRefusal> {
        let source = self.source();
        let Some(shown) = source
            .shown_margin(self.place_in_body(), pages, header)
            .and_then(|start| source.story_of(start.paragraph))
        else {
            return Ok(CommandOutcome::NoOp);
        };
        let edits: Vec<Edit> = source
            .section_margins()
            .into_iter()
            .filter(|margin| margin.story == shown && margin.pages == pages)
            .filter_map(|margin| {
                let at = match margin.end {
                    Some(end) => EditPosition::new(end, 0, Affinity::After),
                    None => source.whole()?.end,
                };
                Some(if header {
                    Edit::RemoveHeader { at, pages }
                } else {
                    Edit::RemoveFooter { at, pages }
                })
            })
            .collect();
        if edits.is_empty() {
            return Ok(CommandOutcome::NoOp);
        }
        if self.active_story() == shown {
            let back = self.place_in_body();
            self.go_to(back);
        }
        self.commit_here(&edits)
    }

    /// Makes a story with `edit` and puts the caret in it.
    fn make_story(&mut self, edit: Edit) -> Result<CommandOutcome, EditRefusal> {
        self.remember_body();
        let commit = self.commit(&[edit], HistoryMode::New)?;
        self.caret_after(&commit);
        self.pending.clear();
        self.find_here();
        Ok(self.changed())
    }

    /// Finds the matches of an open Find in the active story, once it is another one.
    fn find_here(&mut self) {
        if self.find.query.is_some() {
            self.refresh_matches();
            self.find.current = None;
        }
    }

    /// Puts the caret at `at`, in the active story or in another.
    fn go_to(&mut self, at: EditPosition) -> CommandOutcome {
        self.remember_body();
        self.document.selection = Selection::caret(at);
        self.pending.clear();
        self.find_here();
        CommandOutcome::SelectionChanged
    }

    /// Where the caret goes when the person opens `story`: the start of its text, in a note after
    /// its mark.
    fn start_of(&self, story: StoryKey) -> Option<EditPosition> {
        let source = self.source();
        let start = source.story_start(story)?;
        if !story.is_note() {
            return Some(start);
        }
        let text = source.text(start.paragraph).ok()?;
        Some(if text.text().starts_with(NOTE_START) {
            EditPosition::new(start.paragraph, NOTE_START.len(), Affinity::Before)
        } else {
            start
        })
    }

    /// Keeps the caret as the place in the body to go back to, while it stands in the body.
    pub(super) fn remember_body(&mut self) {
        if self.active_story() == StoryKey::Body {
            self.body_place = Some(self.document.selection.focus);
        }
    }

    /// The place of the body that the active story belongs to: the caret in the body, the place
    /// right after the reference to the active note, and else the caret's last place in the
    /// body.
    pub(super) fn place_in_body(&self) -> EditPosition {
        let focus = self.document.selection.focus;
        let story = self.active_story();
        if story == StoryKey::Body {
            return focus;
        }
        let source = self.source();
        source
            .note_place(story)
            .or_else(|| {
                self.body_place
                    .filter(|place| source.story_of(place.paragraph) == Some(StoryKey::Body))
            })
            .or_else(|| source.start())
            .unwrap_or(focus)
    }

    /// The text whose sections the commands of the page setup change: the selection in the body,
    /// and else the place that the active story belongs to.
    pub(super) fn section_range(&self) -> EditRange {
        if self.active_story() == StoryKey::Body {
            self.selection_range()
        } else {
            EditRange::caret(self.place_in_body())
        }
    }

    /// Puts the caret back into the text when a change took the story or the paragraph that held
    /// it, such as the undo of a new header.
    pub(super) fn keep_in_text(&mut self) {
        let source = self.source();
        let selection = self.document.selection;
        let story = source.story_of(selection.focus.paragraph);
        let together = selection.anchor.paragraph == selection.focus.paragraph
            || source.story_of(selection.anchor.paragraph) == story;
        if story.is_some() && together {
            return;
        }
        let stands = |at: EditPosition| source.story_of(at.paragraph).is_some();
        let place = self
            .body_place
            .filter(|place| stands(*place))
            .or_else(|| source.start());
        if let Some(place) = place {
            self.document.selection = Selection::caret(place);
        }
    }
}
