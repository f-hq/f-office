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

    /// The account `user_id`, once the editor can name it.
    #[must_use]
    pub fn person(&self, user_id: &str) -> Option<&Collaborator> {
        self.0.get(user_id)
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
