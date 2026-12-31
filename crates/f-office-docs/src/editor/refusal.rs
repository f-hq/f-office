//! Why an editor command changed nothing.

use std::fmt;

use f_office::transaction::Refusal;

/// Why an editor command changed nothing (**Edit refusal**): the document's source refused one
/// of its edits, its owner could not make the new version, or the command does not apply where
/// the selection is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditRefusal {
    /// The source refused an edit of the command, and its version stays as it was.
    Refused(Refusal),
    /// The owner of the source could not make the new version, with what it said.
    Host(String),
    /// The command was given for another revision of the session than the current one.
    RevisionMismatch {
        /// The revision that the command was given for.
        expected: u64,
        /// The session's current revision.
        actual: u64,
    },
    /// The command needs a place that the selection does not give, such as a table command
    /// outside a table.
    InvalidPosition,
    /// The two ends of a selection stand in two stories, such as a header and the body.
    AcrossStories,
    /// Word turns the command off in the story of the selection, such as a comment in a footnote.
    NotInStory,
    /// A value of the command is outside what it takes, with why.
    InvalidArgument(String),
    /// No transaction is left to undo.
    NothingToUndo,
    /// No undone transaction is left to redo.
    NothingToRedo,
    /// The editing mode or the person's access does not allow the command: no change in
    /// Viewing, and for a person who may only comment, no acceptance and no review or removal
    /// of what another person wrote.
    NotAllowed,
    /// The document is open read-only, so that its file cannot be saved in its place.
    ReadOnly,
    /// The document is shared for editing at the same time, and does not take this change yet,
    /// such as one of a header.
    NotShareable,
    /// The shared copy of the document could not take the change.
    SharedCopy,
}

impl EditRefusal {
    /// The message that a person reads in the editor's notice of the refusal.
    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Self::Refused(Refusal::Locked) => {
                "This change is not allowed because the selection is locked.".to_owned()
            }
            Self::Refused(Refusal::NotEditable) => {
                "This content cannot be edited in this version.".to_owned()
            }
            Self::Refused(Refusal::AcrossContainers) => {
                "The selection crosses the edge of a table cell or a content control.".to_owned()
            }
            Self::Host(reason) => format!("The document could not be laid out: {reason}."),
            Self::RevisionMismatch { expected, actual } => {
                format!("Document changed concurrently (expected rev {expected}, actual {actual}).")
            }
            Self::InvalidPosition => "The command does not apply at the selection.".to_owned(),
            Self::AcrossStories => {
                "A selection stays in the body, or in one header, footer, note or text box."
                    .to_owned()
            }
            Self::NotInStory | Self::Refused(Refusal::NotInStory) => {
                "This command is not available in a header, a footer, a note or a text box."
                    .to_owned()
            }
            Self::Refused(refusal) => format!("The change was refused: {refusal}."),
            Self::InvalidArgument(reason) => reason.clone(),
            Self::NothingToUndo => "Nothing to undo.".to_owned(),
            Self::NothingToRedo => "Nothing to redo.".to_owned(),
            Self::ReadOnly => {
                "This document is open read-only. Save a copy to keep the changes.".to_owned()
            }
            Self::NotAllowed => "This change is not allowed in this mode.".to_owned(),
            Self::NotShareable => {
                "This change is not available in shared documents yet.".to_owned()
            }
            Self::SharedCopy => {
                "The shared document could not take the change. Try again.".to_owned()
            }
        }
    }
}

impl fmt::Display for EditRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for EditRefusal {}

impl From<Refusal> for EditRefusal {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<f_office::EditFailure> for EditRefusal {
    fn from(failure: f_office::EditFailure) -> Self {
        match failure {
            f_office::EditFailure::Refused(refusal) => Self::Refused(refusal),
            other => Self::Host(other.to_string()),
        }
    }
}
