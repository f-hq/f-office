//! Who made the tracked changes and the comments that the review panel shows. In a live room the
//! shared document names the account of each ([`Signatures`]), which the room checked when the
//! change came, and the page or the window names the accounts ([`Roster`]). The name in the Word
//! file says nothing about the account: anybody can write any name there.

use std::collections::{BTreeMap, BTreeSet};

use f_office_docs_collab::Attribution;

/// A person or an agent's account, as the app names it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collaborator {
    /// The account's ID.
    pub user_id: String,
    /// The account's name.
    pub display_name: String,
    /// The address of the account's photo.
    pub avatar_url: Option<String>,
    /// The email address, which only a reader with a role of their own on the file gets.
    pub email: Option<String>,
    /// Whether it is an agent's account.
    pub is_agent: bool,
    /// The hints of the file's authors who are this person, as the page matched them
    /// (`importedAuthors`): each the name of an author or the ID of the Word account that the
    /// file records for one, which the editor asked about. Anybody can write a name or an ID into
    /// a file, so a match gives a card the person's photo and name and keeps it **Imported from
    /// Word**.
    pub imported_authors: Vec<String>,
}

/// The accounts that the editor can name (**Collaborator roster**).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster(BTreeMap<String, Collaborator>);

impl Roster {
    /// The roster of `people`, the last of those with one ID.
    #[must_use]
    pub fn of(people: Vec<Collaborator>) -> Self {
        Self(
            people
                .into_iter()
                .map(|person| (person.user_id.clone(), person))
                .collect(),
        )
    }

    /// The accounts, by their IDs.
    pub fn people(&self) -> impl Iterator<Item = &Collaborator> {
        self.0.values()
    }

    /// The account `user_id`, once the editor can name it.
    #[must_use]
    pub fn person(&self, user_id: &str) -> Option<&Collaborator> {
        self.0.get(user_id)
    }

    /// The account of the file's author of the hints `hints`, its name and the ID of the Word
    /// account that the file records for it: none for hints that the page matched with no
    /// account or with several.
    #[must_use]
    pub fn imported(&self, hints: &[&str]) -> Option<&Collaborator> {
        let is = |person: &&Collaborator| {
            (person.imported_authors.iter()).any(|known| hints.contains(&known.as_str()))
        };
        let mut people = self.0.values().filter(is);
        people.next().filter(|_| people.next().is_none())
    }
}

/// Who made the tracked changes and the comments of one version of the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signatures {
    /// Who the person is in the live room; none for a document in no room, whose changes and
    /// comments name no account.
    pub own: Option<Attribution>,
    /// Who made each tracked change, in the order of the document's tracked changes: none for one
    /// that the shared document does not hold or that several people made.
    pub changes: Vec<Option<Attribution>>,
    /// Who wrote each comment and each reply, by its ID.
    pub comments: BTreeMap<String, Attribution>,
}

impl Signatures {
    /// The IDs of the verified accounts, each once.
    #[must_use]
    pub fn accounts(&self) -> BTreeSet<&str> {
        self.changes
            .iter()
            .flatten()
            .chain(self.comments.values())
            .filter_map(account_of)
            .collect()
    }
}

/// The account that `attribution` names, which only a verified one does.
#[must_use]
pub fn account_of(attribution: &Attribution) -> Option<&str> {
    attribution
        .user_id
        .as_deref()
        .filter(|_| attribution.verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_author_of_the_file_is_the_one_account_that_the_page_matched() {
        let person = |id: &str, names: &[&str]| Collaborator {
            user_id: id.to_owned(),
            display_name: id.to_owned(),
            avatar_url: None,
            email: None,
            is_agent: false,
            imported_authors: names.iter().map(|&name| name.to_owned()).collect(),
        };
        let roster = Roster::of(vec![
            person("ada", &["A. Lovelace", "Author"]),
            person("bo", &["Author", "S::bo@example.com::1f"]),
        ]);
        let account = |hints: &[&str]| roster.imported(hints).map(|person| person.user_id.as_str());
        assert_eq!(account(&["A. Lovelace"]), Some("ada"));
        assert_eq!(account(&["Author"]), None, "two people");
        assert_eq!(account(&["ada"]), None);
        assert_eq!(account(&[]), None);
        // The ID that the file records for an author links them under any name.
        assert_eq!(account(&["Bo Word", "S::bo@example.com::1f"]), Some("bo"));
        assert_eq!(
            account(&["A. Lovelace", "S::bo@example.com::1f"]),
            None,
            "two people"
        );
    }

    #[test]
    fn only_verified_attributions_name_an_account() {
        let mut claimed = Attribution::user("bo");
        claimed.verified = false;
        let signed = Signatures {
            own: Some(Attribution::unverified()),
            changes: vec![Some(Attribution::user("ada")), None, Some(claimed)],
            comments: [("1".to_owned(), Attribution::agent("cy", "c1"))].into(),
        };
        assert_eq!(signed.accounts(), BTreeSet::from(["ada", "cy"]));
    }
}
