//! The collapsed headings of the view (**Collapsed heading**), as Word's Expand/Collapse: the
//! blocks below a collapsed heading take no room on the pages, for this person alone, and the
//! document stays as it is. A caret that goes to hidden text, such as Find's or an undo's,
//! expands the headings over it.

use std::collections::BTreeSet;

use f_office::HeadingSection;
use f_office::transaction::{Affinity, EditPosition, NodeKey};

use super::EditorSession;
use crate::editor::commands::{CommandOutcome, EditorCommand};
use crate::editor::{EditRefusal, Selection, SourceHost};

/// Whether the commands of the headings run `cmd`.
pub(super) const fn handles(cmd: &EditorCommand) -> bool {
    matches!(
        cmd,
        EditorCommand::SetHeadingCollapsed { .. } | EditorCommand::SetAllHeadingsCollapsed(_)
    )
}

impl<H: SourceHost> EditorSession<H> {
    /// The headings of the body in order, with whether each is collapsed; none in a session
    /// without pages.
    #[must_use]
    pub fn heading_sections(&self) -> Vec<HeadingSection> {
        self.document.host.heading_sections()
    }

    pub(super) fn dispatch_headings(
        &mut self,
        cmd: &EditorCommand,
    ) -> Result<CommandOutcome, EditRefusal> {
        let sections = self.heading_sections();
        let before: BTreeSet<NodeKey> = (sections.iter())
            .filter(|section| section.collapsed)
            .map(|section| section.paragraph)
            .collect();
        let after: BTreeSet<NodeKey> = match *cmd {
            EditorCommand::SetHeadingCollapsed { heading, collapsed } => {
                let known = sections
                    .iter()
                    .any(|section| section.paragraph == heading && section.has_content);
                let mut after = before.clone();
                if !collapsed {
                    after.remove(&heading);
                } else if known {
                    after.insert(heading);
                }
                after
            }
            EditorCommand::SetAllHeadingsCollapsed(true) => (sections.iter())
                .filter(|section| section.has_content)
                .map(|section| section.paragraph)
                .collect(),
            _ => BTreeSet::new(),
        };
        if after == before {
            return Ok(CommandOutcome::NoOp);
        }
        self.document
            .host
            .set_collapsed_headings(after)
            .map_err(Into::into)?;
        // A selection that the headings hide goes to the end of the heading that shows over it.
        let hidden = |place: EditPosition| self.document.host.headings_over(place.paragraph);
        let over = hidden(self.document.selection.focus)
            .into_iter()
            .chain(hidden(self.document.selection.anchor))
            .next();
        if let Some(heading) = over {
            let end = self.paragraph_text(heading)?.len();
            self.document.selection =
                Selection::caret(EditPosition::new(heading, end, Affinity::Before));
        }
        Ok(CommandOutcome::ViewUpdated)
    }

    /// Expands the collapsed headings over the selection when both its ends lie in hidden text:
    /// a selection from shown text over hidden text keeps them.
    pub(super) fn show_selection(&mut self) -> Result<(), EditRefusal> {
        let host = &self.document.host;
        let selection = self.document.selection;
        let over = host.headings_over(selection.focus.paragraph);
        if over.is_empty() || host.headings_over(selection.anchor.paragraph).is_empty() {
            return Ok(());
        }
        let kept = (host.heading_sections().into_iter())
            .filter(|section| section.collapsed && !over.contains(&section.paragraph))
            .map(|section| section.paragraph)
            .collect();
        let host = &mut self.document.host;
        host.set_collapsed_headings(kept).map_err(Into::into)
    }
}
