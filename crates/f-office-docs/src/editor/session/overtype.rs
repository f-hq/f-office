//! Overtype (**Overtype**): typed text takes the place of the characters after the caret, as in
//! Word once the status bar says so. A typed character replaces one character as a reader sees
//! it, up to the end of the paragraph, to a break and to an object in the line, where it goes in
//! as in Insert. Text that a tracked change already deleted stays as it is, and the character
//! after it gives way.

use std::ops::Range;

use f_office::transaction::{Edit, EditPosition, EditRange, NodeKey};

use super::EditorSession;
use super::autoformat::within;
use crate::editor::{SourceHost, words};

/// The character that stands for an object or a note's mark in a paragraph's text.
const OBJECT: char = '\u{FFFC}';

/// The most characters that the text of one input replaces.
const MOST: usize = 1_000;

/// The characters of a paragraph that typed text replaces, each by its bytes, in the order of
/// the text.
#[derive(Clone, Debug, Default)]
pub(super) struct Overtyped {
    characters: Vec<Range<usize>>,
}

impl Overtyped {
    /// What of `text`, a paragraph's text, text typed at `offset` replaces, where the bytes
    /// `removed` are deleted already.
    fn of(text: &str, offset: usize, removed: &[Range<usize>]) -> Self {
        let rest = text.get(offset..).unwrap_or_default();
        let end = rest.find(['\n', OBJECT]).unwrap_or(rest.len());
        let rest = rest.get(..end).unwrap_or_default();
        let bounds = words::graphemes(rest);
        let characters = bounds
            .iter()
            .zip(bounds.iter().skip(1))
            .map(|(start, end)| offset + start..offset + end)
            .filter(|one| {
                !removed
                    .iter()
                    .any(|gone| gone.start < one.end && one.start < gone.end)
            })
            .take(MOST)
            .collect();
        Self { characters }
    }

    /// The edits before the typing of `text` that delete what it replaces past the first
    /// stretch, and that stretch, in whose place `text` goes; none at the end of a paragraph.
    pub(super) fn by(&self, paragraph: NodeKey, text: &str) -> Option<(Vec<Edit>, EditRange)> {
        let count = words::graphemes(text).len().saturating_sub(1);
        let mut taken = self.characters.iter().take(count);
        let mut stretches = vec![taken.next()?.clone()];
        for one in taken {
            match stretches.last_mut() {
                Some(last) if last.end == one.start => last.end = one.end,
                _ => stretches.push(one.clone()),
            }
        }
        let (first, rest) = stretches.split_first()?;
        let deleted = rest.iter().map(|range| Edit::ReplaceText {
            range: within(paragraph, range),
            text: String::new(),
        });
        Some((deleted.collect(), within(paragraph, first)))
    }
}

impl<H: SourceHost> EditorSession<H> {
    /// What text typed at the caret `at` replaces: nothing in Insert.
    pub(super) fn overtyped(&self, at: EditPosition) -> Overtyped {
        if !self.view_state.overtype {
            return Overtyped::default();
        }
        let Ok(text) = self.paragraph_text(at.paragraph) else {
            return Overtyped::default();
        };
        let removed = self.source().removed_text(at.paragraph);
        Overtyped::of(&text, at.offset, &removed)
    }
}

#[cfg(test)]
mod tests {
    use super::Overtyped;

    /// The start and the end of each character of `text` that typing at `offset` replaces, where
    /// the bytes from `removed.0` to `removed.1` are deleted.
    fn replaced(text: &str, offset: usize, removed: (usize, usize)) -> Vec<(usize, usize)> {
        let removed = std::slice::from_ref(&(removed.0..removed.1)).to_vec();
        (Overtyped::of(text, offset, &removed).characters.iter())
            .map(|one| (one.start, one.end))
            .collect()
    }

    #[test]
    fn typed_text_replaces_whole_characters_up_to_a_break_or_an_object() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        for (text, offset, found) in [
            ("abc", 1, vec![(1, 2), (2, 3)]),
            ("abc", 3, vec![]),
            ("a\nb", 0, vec![(0, 1)]),
            ("\u{FFFC}b", 0, vec![]),
            // A letter with a combining accent, and a family of three, are one character.
            ("e\u{301}x", 0, vec![(0, 3), (3, 4)]),
            (family, 0, vec![(0, family.len())]),
        ] {
            assert_eq!(replaced(text, offset, (0, 0)), found, "{text:?}");
        }
    }

    #[test]
    fn deleted_text_stays() {
        assert_eq!(replaced("abcd", 1, (1, 3)), [(3, 4)]);
    }
}
