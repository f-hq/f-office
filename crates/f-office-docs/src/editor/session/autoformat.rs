//! What Word formats while a person types (**`AutoFormat As You Type`**), with Word's defaults:
//! straight quotes become curly ones, two hyphens between words a dash, a typed list marker a
//! list, and an address a hyperlink. Each is a step of the history of its own after the typed
//! character's, so that one Undo gives back what the person typed.

use f_office::LinkTarget;
use f_office::transaction::{
    Affinity, BuiltInStyle, Edit, EditPosition, EditRange, HistoryMode, ListDefinition, NodeKey,
};

use super::EditorSession;
use super::insert::{LINK_STYLE, normalize_external_url};
use crate::editor::commands::EditorCommand;
use crate::editor::steps::EditStep;
use crate::editor::{EditRefusal, Selection, SourceHost};

/// The characters after which a quote opens, besides white space.
const OPENERS: [char; 8] = [
    '(', '[', '{', '<', '\u{2014}', '\u{2013}', '\u{201C}', '\u{2018}',
];

/// The punctuation that ends a sentence and not the address before it.
const AFTER_ADDRESS: [char; 10] = ['.', ',', ';', ':', '!', '?', ')', ']', '"', '\u{201D}'];

/// The starts of the addresses that Word makes hyperlinks.
const ADDRESS_STARTS: [&str; 5] = ["http://", "https://", "ftp://", "mailto:", "www."];

/// A list that a marker typed at the start of a paragraph makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Bullet,
    Hyphen,
    /// A number with this character after it.
    Number(char),
}

impl Marker {
    /// The list that the paragraph text `typed` before a space asks for.
    fn of(typed: &str) -> Option<Self> {
        Some(match typed {
            "*" => Self::Bullet,
            "-" => Self::Hyphen,
            "1." => Self::Number('.'),
            "1)" => Self::Number(')'),
            _ => return None,
        })
    }

    fn list(self) -> ListDefinition {
        let (mut list, text) = match self {
            Self::Bullet => return ListDefinition::bullets(),
            Self::Number('.') => return ListDefinition::numbers(),
            Self::Number(after) => (ListDefinition::numbers(), format!("%1{after}")),
            Self::Hyphen => (ListDefinition::bullets(), "-".to_owned()),
        };
        if let Some(first) = list.levels.first_mut() {
            first.text = text;
        }
        list
    }
}

/// A replacement of bytes of a paragraph's text, or a hyperlink on them.
#[derive(Debug, PartialEq, Eq)]
enum Fix {
    Text(std::ops::Range<usize>, char),
    Link(std::ops::Range<usize>, String),
}

/// The curly quote for the straight quote `quote` typed after `before`.
fn curly(quote: char, before: &str) -> char {
    let opens = before
        .chars()
        .next_back()
        .is_none_or(|last| last.is_whitespace() || OPENERS.contains(&last));
    match (quote, opens) {
        ('"', true) => '\u{201C}',
        ('"', false) => '\u{201D}',
        (_, true) => '\u{2018}',
        (_, false) => '\u{2019}',
    }
}

/// What Word makes of the last word of `text`, which a space or the paragraph's end follows now.
fn of_ended_word(text: &str) -> Option<Fix> {
    let start = text.rfind(char::is_whitespace).map_or(0, |at| {
        at + text[at..].chars().next().map_or(0, char::len_utf8)
    });
    let word = text.get(start..).filter(|word| !word.is_empty())?;
    if let Some((within, target)) = address_in(word) {
        return Some(Fix::Link(start + within.start..start + within.end, target));
    }
    let letter = |end: Option<char>| end.is_some_and(char::is_alphanumeric);
    if let Some((left, right)) = word.rsplit_once("--") {
        let joined = letter(left.chars().next_back()) && letter(right.chars().next());
        let at = start + left.len();
        return joined.then_some(Fix::Text(at..at + 2, '\u{2014}'));
    }
    // Word puts the shorter dash where the hyphens stand between spaces.
    let before = text.get(..start)?.strip_suffix(' ')?;
    let (left, hyphens) = before.rsplit_once(' ')?;
    let spaced = matches!(hyphens, "-" | "--")
        && letter(word.chars().next())
        && left
            .chars()
            .next_back()
            .is_some_and(|last| !last.is_whitespace());
    let at = left.len() + 1;
    spaced.then_some(Fix::Text(at..at + hyphens.len(), '\u{2013}'))
}

/// The bytes of the address that `word` holds and where it links to.
fn address_in(word: &str) -> Option<(std::ops::Range<usize>, String)> {
    let opened = word.trim_start_matches(OPENERS);
    let start = word.len() - opened.len();
    let address = opened.trim_end_matches(AFTER_ADDRESS);
    let lower = address.to_ascii_lowercase();
    let rest = ADDRESS_STARTS
        .iter()
        .find_map(|scheme| lower.strip_prefix(scheme));
    let target = match rest {
        Some(rest) if rest.starts_with(char::is_alphanumeric) => normalize_external_url(address),
        None if is_mail(address) => format!("mailto:{address}"),
        _ => return None,
    };
    Some((start..start + address.len(), target))
}

/// Whether `word` is an e-mail address.
fn is_mail(word: &str) -> bool {
    let plain = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
    };
    word.split_once('@').is_some_and(|(name, domain)| {
        plain(name)
            && plain(domain)
            && domain
                .rsplit_once('.')
                .is_some_and(|(host, top)| !host.is_empty() && top.len() > 1)
    })
}

/// The bytes `range` of the text of `paragraph`.
pub(super) fn within(paragraph: NodeKey, range: &std::ops::Range<usize>) -> EditRange {
    EditRange::new(
        EditPosition::new(paragraph, range.start, Affinity::After),
        EditPosition::new(paragraph, range.end, Affinity::Before),
    )
}

impl<H: SourceHost> EditorSession<H> {
    /// Formats what the person typed when `text`, the last typed text, is a character that ends
    /// a word, a list marker or a quote. What was typed stays when the document refuses it.
    pub(super) fn format_typed(&mut self, text: &str) {
        // Any other character reads nothing of the document.
        if !matches!(text, "\"" | "'" | " ") {
            return;
        }
        let at = self.document.selection.focus;
        let Ok(whole) = self.paragraph_text(at.paragraph) else {
            return;
        };
        let Some(before) = whole
            .get(..at.offset)
            .and_then(|end| end.strip_suffix(text))
        else {
            return;
        };
        let formatted = match text {
            "\"" | "'" => {
                let quote = curly(text.chars().next().unwrap_or_default(), before);
                let range = before.len()..at.offset;
                self.apply_fix(at.paragraph, &Fix::Text(range, quote))
            }
            " " => match Marker::of(before) {
                Some(marker) => self.start_list(at, marker),
                None => self.format_ended_word(at.paragraph, before),
            },
            _ => return,
        };
        // Typing goes on in a step of its own, so that one Undo takes the formatting alone.
        if formatted.is_ok_and(|formatted| formatted) {
            self.typing = None;
        }
    }

    /// Formats the last word of `paragraph`, which Enter just ended.
    pub(super) fn format_paragraph_end(&mut self, paragraph: NodeKey) {
        if let Ok(text) = self.paragraph_text(paragraph) {
            // What was typed stays when the document refuses the change.
            let _ = self.format_ended_word(paragraph, &text);
        }
    }

    /// Whether the last word of `text`, the start of the text of `paragraph`, took a format.
    fn format_ended_word(&mut self, paragraph: NodeKey, text: &str) -> Result<bool, EditRefusal> {
        match of_ended_word(text) {
            Some(fix) => self.apply_fix(paragraph, &fix),
            None => Ok(false),
        }
    }

    /// Makes `fix` in the text of `paragraph`, with the caret where it is in the text.
    fn apply_fix(&mut self, paragraph: NodeKey, fix: &Fix) -> Result<bool, EditRefusal> {
        let edits = match fix {
            Fix::Text(range, with) => vec![Edit::ReplaceText {
                range: within(paragraph, range),
                text: with.to_string(),
            }],
            Fix::Link(range, target) => {
                let range = within(paragraph, range);
                let format = self.source().selection_format(range)?;
                if format.active_link_url.is_some() {
                    return Ok(false);
                }
                vec![
                    Edit::AddStyle {
                        style: BuiltInStyle::Hyperlink,
                    },
                    Edit::SetHyperlink {
                        range,
                        target: LinkTarget::External(target.clone()),
                        style: Some(LINK_STYLE.to_owned()),
                        tooltip: None,
                    },
                ]
            }
        };
        let caret = self.document.selection.focus;
        self.document.doing = EditStep::AutoFormat;
        let commit = self.commit(&edits, HistoryMode::New)?;
        if let Fix::Text(range, _) = fix
            && caret.paragraph == paragraph
            && caret.offset == range.end
        {
            self.caret_after(&commit);
        } else {
            let caret = commit.positions.map(caret);
            self.document.selection = Selection::caret(caret);
        }
        Ok(true)
    }

    /// Makes the paragraph of `at`, whose text starts with the marker `marker` and a space, a
    /// list without them. A paragraph of a list keeps its text, and so does one of a story
    /// where Word has no lists.
    fn start_list(&mut self, at: EditPosition, marker: Marker) -> Result<bool, EditRefusal> {
        let listed = self.source().own_list(at.paragraph).is_some();
        if listed || self.is_turned_off(&EditorCommand::ToggleBulletedList) {
            return Ok(false);
        }
        let list = marker.list();
        let range = EditRange::caret(EditPosition::typing(at.paragraph, 0));
        let edits = [
            Edit::ReplaceText {
                range: within(at.paragraph, &(0..at.offset)),
                text: String::new(),
            },
            Edit::NewList { range, list },
        ];
        self.document.doing = EditStep::AutoFormat;
        self.commit(&edits, HistoryMode::New)?;
        self.document.selection = Selection::caret(EditPosition::typing(at.paragraph, 0));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{Fix, curly, of_ended_word};

    #[test]
    fn a_quote_opens_at_the_start_of_a_word_and_closes_after_one() {
        for (before, quote, shown) in [
            ("", '"', '\u{201C}'),
            ("say ", '"', '\u{201C}'),
            ("(", '\'', '\u{2018}'),
            ("word", '"', '\u{201D}'),
            ("don", '\'', '\u{2019}'),
            ("end.", '"', '\u{201D}'),
        ] {
            assert_eq!(curly(quote, before), shown, "{before:?}");
        }
    }

    #[test]
    fn hyphens_between_words_become_a_dash() {
        let dash = |text| match of_ended_word(text) {
            Some(Fix::Text(range, dash)) => Some((range, dash)),
            _ => None,
        };
        assert_eq!(dash("one--two"), Some((3..5, '\u{2014}')));
        assert_eq!(dash("one -- two"), Some((4..6, '\u{2013}')));
        assert_eq!(dash("one - two"), Some((4..5, '\u{2013}')));
        for text in [
            "one-two",
            "one--",
            "--two",
            "one---two",
            "- two",
            "one -- -x",
        ] {
            assert_eq!(dash(text), None, "{text}");
        }
    }

    #[test]
    fn an_address_becomes_a_link_without_the_punctuation_around_it() {
        let link = |text| match of_ended_word(text) {
            Some(Fix::Link(range, target)) => Some((range, target)),
            _ => None,
        };
        let found = |range, target: &str| Some((range, target.to_owned()));
        assert_eq!(
            link("see (https://example.com/a--b)."),
            found(5..29, "https://example.com/a--b")
        );
        assert_eq!(
            link("www.example.com"),
            found(0..15, "https://www.example.com")
        );
        assert_eq!(
            link("to a.b@example.com,"),
            found(3..18, "mailto:a.b@example.com")
        );
        for text in ["http://", "www.", "a@b", "example.com", "@x.org"] {
            assert_eq!(link(text), None, "{text}");
        }
    }
}
