//! The names of the steps of the undo history (**Edit step**): what the person did in each, for
//! the lists of the toolbar's Undo and Redo. The source and a live room each keep a history of
//! their own, which number their steps ([`HistoryPlace`]); the document editor keeps the name
//! of each step by its number.

use std::collections::VecDeque;

use f_office::transaction::HistoryPlace;

use f_office::transaction::ShapeKind;

use super::commands::{EditorCommand, EditorCommandKind, ObjectChange, TableEdit};

/// The most characters of typed text that a step keeps.
const TEXT_MOST: usize = 40;

/// What a person did in one step of the undo history (**Edit step**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditStep {
    /// Typed this text, of which a long one keeps its start and an ellipsis; no text for a new
    /// paragraph.
    Typing(String),
    /// Changed a table.
    Table(TableEdit),
    /// Changed a picture or a shape.
    Object(ObjectStep),
    /// Drew a shape or a text box.
    Shape(ShapeKind),
    /// Ran the command of this kind.
    Command(EditorCommandKind),
    /// The editor formatted what the person just typed, such as a list marker (**`AutoFormat As
    /// You Type`**).
    AutoFormat,
    /// A program changed the document, such as a macro.
    Program,
}

/// What a step did with a picture or a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectStep {
    /// Gave it a size.
    Resize,
    /// Turned it.
    Rotate,
    /// Moved it.
    Move,
    /// Set how the text flows around it.
    Wrap,
    /// Cut the sides of its picture.
    Crop,
    /// Moved it in front of or behind other drawings.
    Order,
    /// Described it.
    AltText,
    /// Showed another picture in its place.
    ChangePicture,
    /// Moved the outline that the text follows around it.
    WrapPoints,
    /// Changed its place, its text wrapping or its lock in the Layout dialog.
    Layout,
    /// Gave its picture a style.
    PictureStyle,
    /// Gave its picture a border.
    PictureBorder,
    /// Took the group apart.
    Ungroup,
    /// Deleted it.
    Delete,
}

impl ObjectStep {
    const fn of(change: &ObjectChange) -> Self {
        match change {
            ObjectChange::Size { .. } => Self::Resize,
            ObjectChange::Rotation(_) => Self::Rotate,
            ObjectChange::Place(_) => Self::Move,
            ObjectChange::Wrap { .. } => Self::Wrap,
            ObjectChange::Crop { .. } => Self::Crop,
            ObjectChange::Order(_) => Self::Order,
            ObjectChange::AltText(_) => Self::AltText,
            ObjectChange::Picture(_) => Self::ChangePicture,
            ObjectChange::WrapPoints(_) => Self::WrapPoints,
            ObjectChange::Position(_)
            | ObjectChange::TextWrapping { .. }
            | ObjectChange::KeepAspect(_) => Self::Layout,
            ObjectChange::PictureStyle(_) => Self::PictureStyle,
            ObjectChange::PictureBorder(_) => Self::PictureBorder,
            ObjectChange::Ungroup(_) => Self::Ungroup,
            ObjectChange::Delete => Self::Delete,
        }
    }

    /// What `changes` do together: a drag of a handle gives a size and then the place that
    /// follows, so the first names them, but one of the Layout dialog alone names them all.
    fn of_all(changes: &[ObjectChange]) -> Self {
        let mut steps = changes.iter().map(Self::of);
        if steps.clone().any(|step| step == Self::Layout) {
            return Self::Layout;
        }
        steps.next().unwrap_or(Self::Move)
    }
}

impl EditStep {
    /// The step that typed `text`.
    pub(super) fn typing(text: &str) -> Self {
        let mut step = Self::Typing(String::new());
        step.join(text);
        step
    }

    /// The step that `cmd` makes when it changes the document.
    pub(super) fn of(cmd: &EditorCommand) -> Self {
        match cmd {
            EditorCommand::InsertText(text)
            | EditorCommand::ImeCommit(text)
            | EditorCommand::ReplaceRange { text, .. } => Self::typing(text),
            EditorCommand::SplitParagraph => Self::Typing(String::new()),
            EditorCommand::EditTable(edit) => Self::Table(*edit),
            EditorCommand::EditObject { changes, .. } => Self::Object(ObjectStep::of_all(changes)),
            EditorCommand::EditObjects(objects) => {
                let changes = objects.first().map_or(&[][..], |(_, changes)| changes);
                Self::Object(ObjectStep::of_all(changes))
            }
            EditorCommand::InsertShape(kind) => Self::Shape(*kind),
            cmd => Self::Command(cmd.kind()),
        }
    }

    /// Adds `more` to the text that the step typed.
    fn join(&mut self, more: &str) {
        let Self::Typing(text) = self else {
            return;
        };
        for ch in more.chars() {
            let length = text.chars().count();
            if length > TEXT_MOST {
                return;
            }
            text.push(if length == TEXT_MOST { '\u{2026}' } else { ch });
        }
    }
}

/// The names of the steps that a history holds, each by the step's number.
#[derive(Clone, Debug, Default)]
pub(super) struct StepNames {
    /// The number of the first name.
    first: u64,
    names: VecDeque<EditStep>,
}

impl StepNames {
    /// The place in `names` of the step `number`.
    fn index(&self, number: u64) -> Option<usize> {
        usize::try_from(number.checked_sub(self.first)?).ok()
    }

    /// Names the step that took the history from `before` to `after`: a new step, or with
    /// `joins` the last one, whose typed text grows. A change that the history took as no step
    /// has no name.
    pub(super) fn note(
        &mut self,
        (before, after): (HistoryPlace, HistoryPlace),
        joins: bool,
        step: EditStep,
    ) {
        let Some(number) = after.current.checked_sub(1) else {
            return;
        };
        if after.current <= before.current {
            if joins
                && let Some(last) = self.index(number).and_then(|at| self.names.get_mut(at))
                && let EditStep::Typing(more) = &step
            {
                last.join(more);
            }
            return;
        }
        if number < self.first {
            self.names.clear();
        }
        if self.names.is_empty() {
            self.first = number;
        }
        let at = self.index(number).unwrap_or_default();
        self.names.truncate(at);
        // A step that no session named, such as the undo of an agent's batch.
        while self.names.len() < at {
            self.names.push_back(EditStep::Program);
        }
        self.names.push_back(step);
        while self.first < after.first && self.names.pop_front().is_some() {
            self.first += 1;
        }
    }

    fn name(&self, number: u64) -> EditStep {
        self.index(number)
            .and_then(|at| self.names.get(at))
            .cloned()
            .unwrap_or(EditStep::Program)
    }

    /// The names of the last `most` steps before the place `place`, the last first.
    pub(super) fn done(&self, place: HistoryPlace, most: usize) -> Vec<EditStep> {
        (place.first..place.current)
            .rev()
            .take(most)
            .map(|number| self.name(number))
            .collect()
    }

    /// The names of the next `most` undone steps after the place `place`, the next first.
    pub(super) fn undone(&self, place: HistoryPlace, most: usize) -> Vec<EditStep> {
        (place.current..place.end)
            .take(most)
            .map(|number| self.name(number))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{EditStep, StepNames, TEXT_MOST};
    use f_office::transaction::HistoryPlace;

    fn place(first: u64, done: usize, undone: usize) -> HistoryPlace {
        HistoryPlace::new(first, done, undone)
    }

    #[test]
    fn a_long_typed_text_keeps_its_start_and_an_ellipsis() {
        let mut step = EditStep::typing("a");
        for _ in 0..TEXT_MOST * 2 {
            step.join("b");
        }
        let kept = format!("a{}\u{2026}", "b".repeat(TEXT_MOST - 1));
        assert_eq!(step, EditStep::Typing(kept));
    }

    #[test]
    fn names_follow_the_numbers_of_the_steps() {
        let mut names = StepNames::default();
        let typed = |text: &str| EditStep::typing(text);
        names.note((place(0, 0, 0), place(0, 1, 0)), false, typed("a"));
        names.note((place(0, 1, 0), place(0, 1, 0)), true, typed("b"));
        names.note((place(0, 1, 0), place(0, 2, 0)), false, typed("c"));
        // A change that the history did not take leaves the names.
        names.note((place(0, 2, 0), place(0, 2, 0)), false, typed("lost"));
        assert_eq!(names.done(place(0, 2, 0), 9), [typed("c"), typed("ab")]);
        assert_eq!(names.undone(place(0, 0, 2), 9), [typed("ab"), typed("c")]);
        assert_eq!(names.done(place(0, 2, 0), 1), [typed("c")]);
        // A step after an undo takes the place of the undone one.
        names.note((place(0, 1, 1), place(0, 2, 0)), false, typed("d"));
        assert_eq!(names.done(place(0, 2, 0), 9), [typed("d"), typed("ab")]);
        // The history dropped its oldest step.
        names.note((place(0, 2, 0), place(1, 2, 0)), false, typed("e"));
        assert_eq!(names.done(place(1, 2, 0), 9), [typed("e"), typed("d")]);
        // A step that nothing named, and a history that began again.
        names.note((place(1, 3, 0), place(1, 4, 0)), false, typed("f"));
        assert_eq!(
            names.done(place(1, 4, 0), 2),
            [typed("f"), EditStep::Program]
        );
        names.note((place(0, 0, 0), place(0, 1, 0)), false, typed("g"));
        assert_eq!(names.done(place(0, 1, 0), 9), [typed("g")]);
    }
}
