//! The commands of the clipboard: copy, cut, copy a link's address, and paste with or without
//! the copied formatting.

use f_office::transaction::{Affinity, Edit, EditPosition, EditRange, Fragment, PasteFormat};

use super::objects::Pasted;
use super::{EditorSession, inserted, is_empty};
use crate::editor::commands::{CommandOutcome, EditorCommand};
use crate::editor::{EditRefusal, SourceHost};

/// Whether the commands of the clipboard run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::Copy
            | EditorCommand::CopyLink
            | EditorCommand::Cut
            | EditorCommand::Paste(_)
            | EditorCommand::PasteTextOnly(_)
            | EditorCommand::PasteMerged(_)
    )
}

impl<H: SourceHost> EditorSession<H> {
    pub(super) fn dispatch_clipboard(
        &mut self,
        cmd: EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        match cmd {
            EditorCommand::Copy => self.copy(false),
            EditorCommand::Cut => self.copy(true),
            EditorCommand::CopyLink => {
                Ok(self
                    .selection_format()
                    .active_link_url
                    .map_or(CommandOutcome::NoOp, |url| CommandOutcome::Clipboard {
                        payload: Fragment::plain(url),
                        mutated: false,
                    }))
            }
            EditorCommand::Paste(fragment) => self.paste(fragment, PasteFormat::KeepSource),
            EditorCommand::PasteTextOnly(fragment) => self.paste(fragment, PasteFormat::TextOnly),
            EditorCommand::PasteMerged(fragment) => self.paste(fragment, PasteFormat::Merge),
            _ => Ok(CommandOutcome::NoOp),
        }
    }

    /// Copies the selection, and deletes it for `cut` in one step of the history.
    fn copy(&mut self, cut: bool) -> Result<CommandOutcome, EditRefusal> {
        let range = self.selection_range();
        if is_empty(range) {
            return Ok(CommandOutcome::NoOp);
        }
        let payload = self.source().copy(range)?;
        if cut {
            self.commit_to_caret(&[Edit::ReplaceText {
                range,
                text: String::new(),
            }])?;
        }
        Ok(CommandOutcome::Clipboard {
            payload,
            mutated: cut,
        })
    }

    /// Puts `fragment` in place of the selection: its paragraphs and runs with their
    /// formatting, or in the look of the place as `format` says. Plain text takes the
    /// formatting that the caret holds for typed text on top of it. A paste with formatting
    /// offers its other formats ([`Self::paste_offer`]).
    pub(super) fn paste(
        &mut self,
        fragment: Fragment,
        format: PasteFormat,
    ) -> Result<CommandOutcome, EditRefusal> {
        let mut range = self.selection_range();
        if is_empty(range) {
            // Each edit at the caret goes after the text of the one before it.
            let at = range.start;
            range = EditRange::caret(EditPosition::new(at.paragraph, at.offset, Affinity::After));
        }
        let unformatted = fragment.ooxml.is_empty() && fragment.html.is_empty();
        let plain = format == PasteFormat::TextOnly || unformatted;
        let formats = plain && !self.pending.is_empty() && !fragment.plain_text.is_empty();
        let (before, after) = self.pasted_spaces(range, &fragment);
        let space = |wanted: bool| {
            wanted.then(|| Edit::ReplaceText {
                range,
                text: " ".to_owned(),
            })
        };
        let mut edits = Vec::with_capacity(4);
        edits.extend(space(before));
        edits.push(Edit::Paste {
            range,
            fragment: fragment.clone(),
            format,
        });
        edits.extend(space(after));
        if formats {
            edits.push(Edit::SetRunProperties {
                range: inserted(range),
                properties: self.pending.clone(),
            });
        }
        let outcome = self.commit_to_caret(&edits);
        self.pending.clear();
        if outcome.is_ok() && !unformatted {
            let place = (self.source().version(), self.document.selection.focus);
            self.pasted = Some(Pasted::new(fragment, format, place));
        }
        outcome
    }
}
