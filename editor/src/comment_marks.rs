//! The marks on the comments of a document that the app keeps beside its file (**Comment
//! marks**): who reacted to a comment with which emoji, and the comments that mention the reader.
//! The Word file holds none of them. A mark names its comment by the **comment key**
//! ([`f_office_docx::ThreadComment::key`]), which a save and another copy keep. The host gives
//! each whole list, and until its next one the editor shows what the reader did
//! ([`CommentMarks::apply`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gpui::RenderImage;

use crate::roster::{Collaborator, Roster};

/// The emoji that the reaction picker offers, row by row. Each is one fully qualified emoji of
/// Unicode's recommended set.
pub const REACTION_EMOJI: [[&str; 6]; 3] = [
    [
        "\u{1f44d}",
        "\u{2764}\u{fe0f}",
        "\u{1f604}",
        "\u{1f389}",
        "\u{1f64f}",
        "\u{1f440}",
    ],
    [
        "\u{2705}",
        "\u{1f44f}",
        "\u{1f680}",
        "\u{1f4af}",
        "\u{1f525}",
        "\u{1f4a1}",
    ],
    [
        "\u{1f914}",
        "\u{1f62e}",
        "\u{1f622}",
        "\u{1f615}",
        "\u{1f44e}",
        "\u{2753}",
    ],
];

/// The most people that the list of a mention offers; more letters of a name find the others.
pub const PEOPLE_MOST: usize = 6;

/// The most characters after an `@` that the list of a mention reads as the start of a name.
const QUERY_MOST: usize = 40;

/// The pictures of emoji, by the emoji, for a host whose fonts draw none.
pub type EmojiPictures = BTreeMap<String, Arc<RenderImage>>;

/// One emoji on one comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    /// The comment's key.
    pub comment_key: String,
    /// The emoji.
    pub emoji: String,
    /// The accounts of the people who reacted with it, as many as the host names.
    pub user_ids: Vec<String>,
    /// How many people reacted with it.
    pub count: usize,
    /// Whether the reader is one of them.
    pub reacted: bool,
}

/// A comment that mentions the reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    /// The comment's key.
    pub comment_key: String,
    /// Whether the reader has not seen the comment yet.
    pub unread: bool,
}

/// What the reader does with the marks of a comment, which the host stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkAction {
    /// Puts the reader's emoji on a comment, or takes it back.
    React {
        /// The comment's key.
        comment_key: String,
        /// The emoji.
        emoji: String,
        /// Whether the emoji goes on.
        on: bool,
    },
    /// Says whom a comment of the reader's names.
    Mention {
        /// The comment's key.
        comment_key: String,
        /// The accounts of everyone whom the comment names, each once.
        user_ids: Vec<String>,
    },
    /// Says that the reader saw these comments, which mention them.
    Read(Vec<String>),
}

/// Which marks the host keeps. The editor offers no control for a mark that it does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkSupport {
    /// Whether the host stores reactions.
    pub reactions: bool,
    /// Whether the host stores mentions.
    pub mentions: bool,
}

/// The marks of one document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommentMarks {
    reactions: Vec<Reaction>,
    mentions: BTreeMap<String, bool>,
}

impl CommentMarks {
    /// Takes the host's whole list of reactions.
    pub fn set_reactions(&mut self, reactions: Vec<Reaction>) {
        self.reactions = reactions;
        self.reactions.retain(|reaction| reaction.count > 0);
    }

    /// Takes the host's whole list of the comments that mention the reader.
    pub fn set_mentions(&mut self, mentions: Vec<Mention>) {
        self.mentions = mentions
            .into_iter()
            .map(|mention| (mention.comment_key, mention.unread))
            .collect();
    }

    /// Every reaction.
    #[must_use]
    pub fn reactions(&self) -> &[Reaction] {
        &self.reactions
    }

    /// The reactions to the comment `key`, in the host's order.
    pub fn reactions_on<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Reaction> {
        self.reactions
            .iter()
            .filter(move |reaction| reaction.comment_key == key)
    }

    /// Whether the comment `key` mentions the reader.
    #[must_use]
    pub fn mentions(&self, key: &str) -> bool {
        self.mentions.contains_key(key)
    }

    /// Whether the comment `key` mentions the reader, who has not seen it yet.
    #[must_use]
    pub fn unread(&self, key: &str) -> bool {
        self.mentions.get(key) == Some(&true)
    }

    /// Shows what the reader `me` did before the host's next lists come: their emoji on a
    /// comment or off it, and the comments that they saw.
    pub fn apply(&mut self, action: &MarkAction, me: Option<&str>) {
        match action {
            MarkAction::React {
                comment_key,
                emoji,
                on,
            } => self.react(comment_key, emoji, *on, me),
            MarkAction::Read(keys) => {
                for key in keys {
                    if let Some(unread) = self.mentions.get_mut(key) {
                        *unread = false;
                    }
                }
            }
            MarkAction::Mention { .. } => {}
        }
    }

    fn react(&mut self, key: &str, emoji: &str, on: bool, me: Option<&str>) {
        let at = (self.reactions.iter())
            .position(|reaction| reaction.comment_key == key && reaction.emoji == emoji);
        let at = at.unwrap_or_else(|| {
            self.reactions.push(Reaction {
                comment_key: key.to_owned(),
                emoji: emoji.to_owned(),
                user_ids: Vec::new(),
                count: 0,
                reacted: false,
            });
            self.reactions.len() - 1
        });
        if let Some(reaction) = self.reactions.get_mut(at)
            && reaction.reacted != on
        {
            reaction.reacted = on;
            reaction.user_ids.retain(|id| Some(id.as_str()) != me);
            if on {
                reaction.count += 1;
                reaction.user_ids.extend(me.map(str::to_owned));
            } else {
                reaction.count = reaction.count.saturating_sub(1);
            }
        }
        self.reactions.retain(|reaction| reaction.count > 0);
    }
}

/// The name of a person that somebody writes now after an `@`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionQuery {
    /// The byte of the `@` in the field's text.
    pub at: usize,
    /// What follows it, up to the caret.
    pub typed: String,
}

impl MentionQuery {
    /// The name that the person writes at the caret, the byte `caret` of `text`: from the last
    /// `@` before it on its line that starts a word. An `@` inside a word, as in an email
    /// address, starts no name.
    #[must_use]
    pub fn at_caret(text: &str, caret: usize) -> Option<Self> {
        let before = text.get(..caret)?;
        let at = before.rfind('@')?;
        let typed = before.get(at + 1..)?;
        let starts_a_word = before
            .get(..at)?
            .chars()
            .next_back()
            .is_none_or(|ch| !ch.is_alphanumeric());
        let is_name = starts_a_word
            && !typed.starts_with(char::is_whitespace)
            && !typed.contains('\n')
            && typed.chars().count() <= QUERY_MOST;
        is_name.then(|| Self {
            at,
            typed: typed.to_owned(),
        })
    }

    /// The people of `roster` but the reader `me` whom the typed letters can mean, at most
    /// [`PEOPLE_MOST`] by name: each has a name whose words start with them, or an email address
    /// that does.
    #[must_use]
    pub fn people<'a>(&self, roster: &'a Roster, me: Option<&str>) -> Vec<&'a Collaborator> {
        let typed = self.typed.to_lowercase();
        let mut found: Vec<&Collaborator> = roster
            .people()
            .filter(|person| Some(person.user_id.as_str()) != me && !person.display_name.is_empty())
            .filter(|person| {
                let email = person.email.as_deref().unwrap_or_default();
                starts_a_word(&person.display_name.to_lowercase(), &typed)
                    || (!email.is_empty() && email.to_lowercase().starts_with(&typed))
            })
            .collect();
        found.sort_by_cached_key(|person| {
            (person.display_name.to_lowercase(), person.user_id.clone())
        });
        found.truncate(PEOPLE_MOST);
        found
    }
}

/// Whether `typed` starts a word of `name`.
fn starts_a_word(name: &str, typed: &str) -> bool {
    name.match_indices(typed).any(|(at, _)| {
        name.get(..at)
            .and_then(|before| before.chars().next_back())
            .is_none_or(|ch| !ch.is_alphanumeric())
    })
}

/// One name in the text of a comment: its bytes with the `@`, and the account that it means, none
/// for a name that several people have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The bytes of the `@` and the name.
    pub range: std::ops::Range<usize>,
    /// The accounts of the people with the name.
    pub user_ids: Vec<String>,
}

/// The people of `roster` whom `text` names, each name after an `@` and the longest that fits, as
/// "Ada Lovelace" and not "Ada".
#[must_use]
pub fn names_in(text: &str, roster: &Roster) -> Vec<Named> {
    let mut names: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for person in roster.people() {
        if !person.display_name.is_empty() {
            let accounts = names.entry(&person.display_name).or_default();
            accounts.push(person.user_id.clone());
        }
    }
    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        let Some(after) = text.get(at + 1..) else {
            continue;
        };
        let longest = names
            .iter()
            .filter(|(name, _)| {
                let rest = after.strip_prefix(**name);
                rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
            })
            .max_by_key(|(name, _)| name.len());
        if let Some((name, user_ids)) = longest {
            found.push(Named {
                range: at..at + 1 + name.len(),
                user_ids: user_ids.clone(),
            });
        }
    }
    found
}

/// The accounts of everyone whom `text` names, each once: the one person with a name, and of
/// several people with one name those whom the writer chose from the list, `chosen`.
#[must_use]
pub fn mentioned(text: &str, roster: &Roster, chosen: &BTreeSet<String>) -> Vec<String> {
    let mut accounts: Vec<String> = Vec::new();
    for named in names_in(text, roster) {
        let alone = named.user_ids.len() == 1;
        for account in named.user_ids {
            if (alone || chosen.contains(&account)) && !accounts.contains(&account) {
                accounts.push(account);
            }
        }
    }
    accounts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, name: &str, email: Option<&str>) -> Collaborator {
        Collaborator {
            user_id: id.to_owned(),
            display_name: name.to_owned(),
            avatar_url: None,
            email: email.map(str::to_owned),
            is_agent: false,
            imported_authors: Vec::new(),
        }
    }

    fn roster() -> Roster {
        Roster::of(vec![
            person("ada", "Ada Lovelace", Some("countess@example.com")),
            person("ada-2", "Ada", None),
            person("grace", "Grace Hopper", None),
            person("bo-1", "Bo", None),
            person("bo-2", "Bo", None),
            person("me", "Me Myself", None),
        ])
    }

    fn reaction(key: &str, emoji: &str, people: &[&str], reacted: bool) -> Reaction {
        Reaction {
            comment_key: key.to_owned(),
            emoji: emoji.to_owned(),
            user_ids: people.iter().map(|&id| id.to_owned()).collect(),
            count: people.len(),
            reacted,
        }
    }

    #[test]
    fn the_readers_reaction_shows_before_the_host_answers() {
        let mut marks = CommentMarks::default();
        marks.set_reactions(vec![
            reaction("0A", "+", &["ada"], false),
            reaction("0A", "x", &[], false),
        ]);
        assert_eq!(
            marks.reactions().len(),
            1,
            "an emoji of nobody is no reaction"
        );
        let react = |emoji: &str, on| MarkAction::React {
            comment_key: "0A".to_owned(),
            emoji: emoji.to_owned(),
            on,
        };
        marks.apply(&react("+", true), Some("me"));
        marks.apply(&react("+", true), Some("me"));
        marks.apply(&react("-", true), Some("me"));
        assert_eq!(
            marks.reactions(),
            [
                reaction("0A", "+", &["ada", "me"], true),
                reaction("0A", "-", &["me"], true),
            ]
        );
        marks.apply(&react("+", false), Some("me"));
        marks.apply(&react("-", false), Some("me"));
        marks.apply(&react("?", false), Some("me"));
        assert_eq!(marks.reactions(), [reaction("0A", "+", &["ada"], false)]);
        assert_eq!(marks.reactions_on("0B").count(), 0);
    }

    #[test]
    fn a_mention_that_the_reader_saw_stays_a_mention() {
        let mut marks = CommentMarks::default();
        let mention = |key: &str| Mention {
            comment_key: key.to_owned(),
            unread: true,
        };
        marks.set_mentions(vec![mention("0A"), mention("0B")]);
        marks.apply(
            &MarkAction::Read(vec!["0A".to_owned(), "0C".to_owned()]),
            None,
        );
        assert!(marks.mentions("0A") && !marks.unread("0A"));
        assert!(marks.unread("0B"));
        assert!(!marks.mentions("0C"));
    }

    #[test]
    fn an_at_sign_that_starts_a_word_starts_a_name() {
        let query = |text: &str| {
            MentionQuery::at_caret(text, text.len()).map(|query| (query.at, query.typed))
        };
        assert_eq!(query("@"), Some((0, String::new())));
        assert_eq!(query("Ask @Ada L"), Some((4, "Ada L".to_owned())));
        assert_eq!(query("(@gr"), Some((1, "gr".to_owned())));
        assert_eq!(query("mail a@b"), None);
        assert_eq!(query("@ no"), None);
        assert_eq!(query("@Ada\nnext"), None);
        assert_eq!(query(&format!("@{}", "a".repeat(41))), None);
        assert_eq!(query("nobody"), None);
        assert_eq!(
            MentionQuery::at_caret("@Ada", 2).map(|query| query.typed),
            Some("A".to_owned())
        );
        assert_eq!(MentionQuery::at_caret("é@", 1), None, "inside a letter");
    }

    #[test]
    fn the_list_finds_a_person_by_each_word_and_by_email_and_leaves_the_reader_out() {
        let roster = roster();
        let found = |typed: &str| -> Vec<String> {
            let query = MentionQuery {
                at: 0,
                typed: typed.to_owned(),
            };
            let people = query.people(&roster, Some("me"));
            people
                .into_iter()
                .map(|person| person.user_id.clone())
                .collect()
        };
        assert_eq!(found(""), ["ada-2", "ada", "bo-1", "bo-2", "grace"]);
        assert_eq!(found("LOVE"), ["ada"]);
        assert_eq!(found("ada"), ["ada-2", "ada"]);
        assert_eq!(found("count"), ["ada"]);
        assert!(found("velace").is_empty());
        assert!(found("me").is_empty());
        let many = (0..20).map(|at| person(&at.to_string(), &format!("P {at}"), None));
        let query = MentionQuery {
            at: 0,
            typed: String::new(),
        };
        let many = Roster::of(many.collect());
        assert_eq!(query.people(&many, None).len(), PEOPLE_MOST);
    }

    #[test]
    fn a_comment_mentions_the_longest_name_and_the_chosen_one_of_two_alike() {
        let roster = roster();
        let chosen = BTreeSet::from(["bo-2".to_owned(), "grace".to_owned()]);
        let of = |text: &str| mentioned(text, &roster, &chosen);
        assert_eq!(of("@Ada Lovelace, see @Ada and @Ada."), ["ada", "ada-2"]);
        assert_eq!(of("@Bo"), ["bo-2"], "the other Bo was not chosen");
        assert!(of("Grace Hopper").is_empty(), "the name left the text");
        assert!(of("@Adam").is_empty());
        assert!(mentioned("@Bo", &roster, &BTreeSet::new()).is_empty());
        let ranges: Vec<_> = names_in("é @Ada!", &roster)
            .into_iter()
            .map(|named| named.range)
            .collect();
        assert_eq!(ranges, vec![3..7]);
    }

    #[test]
    fn the_picker_offers_each_emoji_once() {
        let all: BTreeSet<&str> = REACTION_EMOJI.iter().flatten().copied().collect();
        assert_eq!(all.len(), 18);
    }
}
