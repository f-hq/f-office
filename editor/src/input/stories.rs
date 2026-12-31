//! The pointer and the keys that go into and out of the stories besides the body, as in Word: a
//! double click in the top or the bottom margin of a page opens its header or its footer, made
//! where the page shows none; a double click in the body, or Escape, closes them; a double click
//! on the reference of a note goes into the note, and one on the note's mark back to its
//! reference; Escape leaves a text box. A single click goes into a note or a text box, and into
//! the body from them, by the viewer core's own press.

use f_office::transaction::StoryKey;
use f_office_docx::TextStory;
use gpui::Context;

use crate::contract::{Affinity, EditPosition, EditorCommand, HitKind, PagePoint, Selection};
use crate::doc::PageMargins;
use crate::view::EditorView;

impl EditorView {
    /// Takes the double click of the main button at the viewport point `at` that the viewer core
    /// took last, when it opens or leaves a story: in the top or the bottom margin of a page,
    /// outside the header or the footer of the caret, it opens the header or the footer that the
    /// page shows, or gives the page's section one where it shows none, with the caret at the
    /// click; in the body, from a header or a footer, it closes them with the caret at the
    /// click; on the reference of a note it goes into the note, and on the mark of the note of
    /// the caret back to its reference. Returns whether it took the click: a double click
    /// elsewhere selects the word that the core selected.
    pub(crate) fn open_story_at(&mut self, at: (f64, f64), cx: &mut Context<Self>) -> bool {
        if self.viewport.hit_kind(at) != HitKind::Page {
            return false;
        }
        let Some(point) = self.viewport.page_point_at(at) else {
            return false;
        };
        let Some(margins) = self.doc.page_margins(point.page) else {
            return false;
        };
        let active = self.doc.session().active_story();
        let in_margin = matches!(active, StoryKey::Header(_) | StoryKey::Footer(_));
        match margins.margin_at(point.y) {
            Some(header) => self.open_margin_at(at, point, &margins, header, cx),
            None if in_margin => self.leave_margin_at(at, cx),
            None => self.follow_note_at(at, cx),
        }
    }

    /// Opens the header (`header`) or the footer of the page of `point`, whose margins are
    /// `margins`, with the caret at `at`, unless the caret stands in it already.
    fn open_margin_at(
        &mut self,
        at: (f64, f64),
        point: PagePoint,
        margins: &PageMargins,
        header: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let active = self.doc.session().active_story();
        if margins.shown(header).is_some_and(|shown| shown == active) {
            return false;
        }
        if self.open_margin(point.page, margins, header, cx) {
            let story = if header {
                TextStory::Header { page: point.page }
            } else {
                TextStory::Footer { page: point.page }
            };
            self.caret_to(at, story);
        }
        true
    }

    /// Opens the header (`header`) or the footer that the page `page`, whose margins are
    /// `margins`, shows, with the caret at its start, or gives the page's section one where it
    /// shows none. Returns whether it did.
    fn open_margin(
        &mut self,
        page: usize,
        margins: &PageMargins,
        header: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.doc.set_story_page(page);
        let opened = match margins.shown(header) {
            Some(story) => self.dispatch(EditorCommand::EnterStory(story), cx),
            None => {
                // The page's section takes the new one: the caret goes to the page's body first
                // when it stands in another section or outside the body.
                if let Some(start) = margins.body_start
                    && !self.in_section_of(start)
                {
                    let _ = self.dispatch(EditorCommand::SetSelection(Selection::caret(start)), cx);
                }
                let command = if header {
                    EditorCommand::InsertHeader(margins.pages)
                } else {
                    EditorCommand::InsertFooter(margins.pages)
                };
                self.dispatch(command, cx)
            }
        };
        opened.is_ok()
    }

    /// Runs `switch`, a switch of the pages that own their headers and footers, from the
    /// options of the open header (`header`) or footer on the page `page`, and then opens the
    /// header or the footer that the page shows after it, as Word puts the caret into the empty
    /// First Page Header that Different First Page shows.
    pub(crate) fn switch_margins(
        &mut self,
        switch: EditorCommand,
        (page, header): (usize, bool),
        cx: &mut Context<Self>,
    ) {
        if self.dispatch(switch, cx).is_err() {
            return;
        }
        let Some(margins) = self.doc.page_margins(page) else {
            return;
        };
        let active = self.doc.session().active_story();
        if margins.shown(header) != Some(active) {
            self.open_margin(page, &margins, header, cx);
        }
    }

    /// Closes the header and the footer of the caret, with the caret at `at` in the body.
    fn leave_margin_at(&mut self, at: (f64, f64), cx: &mut Context<Self>) -> bool {
        if self.dispatch(EditorCommand::LeaveStory, cx).is_ok() {
            self.caret_to(at, TextStory::Body);
        }
        true
    }

    /// Goes into the note whose reference in the body is the character under `at`, or from the
    /// note of the caret back to its reference when its mark is that character.
    fn follow_note_at(&mut self, at: (f64, f64), cx: &mut Context<Self>) -> bool {
        let Some(place) = self.viewport.text_place_at(at) else {
            return false;
        };
        // The source's place before what the pages show after the place, so that a mark whose
        // object the source holds before it stays after the position.
        let Some(position) = self.doc.edit_position_on_side(place, Affinity::Before) else {
            return false;
        };
        // The character under the press: the one before the place when the press lies left of
        // the place's caret, and else the one after it.
        let before = self
            .viewport
            .caret_box_at(place)
            .is_some_and(|caret| at.0 < caret.left);
        let affinity = if before {
            Affinity::Before
        } else {
            Affinity::After
        };
        let position = EditPosition::new(position.paragraph, position.offset, affinity);
        let active = self.doc.session().active_story();
        let command = if active == StoryKey::Body {
            match self.doc.source().note_at(position) {
                Some(note) => EditorCommand::EnterStory(note),
                None => return false,
            }
        } else if active.is_note() && self.on_note_mark(position, active) {
            EditorCommand::LeaveStory
        } else {
            return false;
        };
        let _ = self.dispatch(command, cx);
        true
    }

    /// Whether the character on the side of the affinity of `position` is the mark of the note
    /// `note`: the first character of its text.
    fn on_note_mark(&self, position: EditPosition, note: StoryKey) -> bool {
        let source = self.doc.source();
        let Some(&first) = source.story_paragraphs(note).first() else {
            return false;
        };
        let mark = source
            .text(first)
            .ok()
            .and_then(|text| text.text().chars().next().map(char::len_utf8));
        // The mark lies before the place after it, and after the place at the text's start.
        position.paragraph == first
            && if matches!(position.affinity, Affinity::Before) {
                Some(position.offset) == mark
            } else {
                position.offset == 0
            }
    }

    /// Whether the caret stands in the body, in the section of the place `at` of the body.
    fn in_section_of(&self, at: EditPosition) -> bool {
        let session = self.doc.session();
        let source = session.source();
        session.active_story() == StoryKey::Body
            && source
                .section_at(session.selection().focus)
                .map(|place| place.index)
                == source.section_at(at).map(|place| place.index)
    }

    /// Puts the caret at the place of `story` nearest to the viewport point `at`, when its page
    /// shows a line of that story.
    fn caret_to(&mut self, at: (f64, f64), story: TextStory) {
        if let Some(place) = self.viewport.text_place_at_in_story(at, story) {
            self.viewport.set_selection(Some((place, place)));
            self.selection_from_core();
        }
    }

    /// Leaves the header, the footer or the text box of the caret on Escape, as Word does, and
    /// returns whether it did: a note keeps the caret.
    pub(crate) fn leave_story_on_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let active = self.doc.session().active_story();
        if !matches!(
            active,
            StoryKey::Header(_) | StoryKey::Footer(_) | StoryKey::TextBox(_)
        ) {
            return false;
        }
        let _ = self.dispatch(EditorCommand::LeaveStory, cx);
        true
    }
}
