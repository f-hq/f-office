//! The people part of the source (`w15:people`), which names the authors of the tracked changes
//! and the comments. Word numbers a document's authors from it first, and gives each its color
//! by its number, so an edit that writes a change of a new author names there first the authors
//! that the document has, in the order that gave them their colors, and then the new one: every
//! author keeps its color, in Word too.

use std::fmt::Write as _;

use f_office_opc::{CONTENT_TYPES_PART, relationships_part};
use f_office_xml::{XmlPart, escaped};

use super::Work;
use super::comments::{append_child, prefix_of};
use crate::authors::{AuthorOrder, AuthorParts, AuthorVisit, people_of};
use crate::kinds;
use crate::ns::{self, W15};
use crate::transaction::staged::StagedPackage;
use crate::transaction::{Refusal, SourceDocument, SourceParts};

/// The parts of a version of the source, whose authors [`AuthorOrder`] reads.
pub(in crate::transaction) struct VersionParts<'v> {
    pub(in crate::transaction) main: &'v XmlPart,
    pub(in crate::transaction) parts: &'v SourceParts,
}

impl AuthorParts for VersionParts<'_> {
    type Tree = XmlPart;

    fn by_type(&self, suffix: &str) -> Option<String> {
        self.parts.part_by_type(suffix)
    }

    fn by_id(&self, id: &str) -> Option<String> {
        self.parts
            .relationship(id)
            .filter(|(_, _, external)| !external)
            .map(|(_, target, _)| target)
    }

    fn main(&mut self, visit: &mut AuthorVisit<'_, XmlPart>) {
        if let Ok(root) = self.main.root_element() {
            visit(self.main, root);
        }
    }

    fn part(&mut self, name: &str, visit: &mut AuthorVisit<'_, XmlPart>) {
        if let Some(part) = self.parts.xml(name)
            && let Ok(root) = part.root_element()
        {
            visit(part, root);
        }
    }
}

/// What the people part of a staged package names: the authors in its order, and the part's
/// name when the package has one.
pub(crate) struct People {
    part: Option<String>,
    named: Vec<String>,
}

impl People {
    /// The people part of `staged`, whose main document part is `main`, whose relationships and
    /// people part the stage has read. None when the stage cannot take the part: its content
    /// types are not known, or the relationships or the people part do not read.
    pub(crate) fn of(staged: &StagedPackage, main: &str) -> Option<Self> {
        let relationships = relationships_part(main);
        if !staged.holds(CONTENT_TYPES_PART)
            || (staged.holds(&relationships) && staged.xml(&relationships).is_none())
        {
            return None;
        }
        let part = staged.part_by_type(main, ns::REL_PEOPLE);
        let mut named = Vec::new();
        if let Some(name) = &part {
            let xml = staged.xml(name)?;
            named.extend(people_of(xml, xml.root_element().ok()?).map(str::to_owned));
        }
        Some(Self { part, named })
    }

    /// Whether the part names `author`.
    pub(crate) fn names(&self, author: &str) -> bool {
        self.named.iter().any(|named| named == author)
    }

    /// Names in the part the authors of `order` whom it lacks, in their order, and then those of
    /// `authors` whom neither has: every author of the document keeps the number that gives its
    /// color. An entry holds the name alone, with no account of the person. A package without
    /// the part gets one.
    pub(crate) fn add(
        self,
        staged: &mut StagedPackage,
        main: &str,
        order: &AuthorOrder,
        authors: &[&str],
    ) -> Result<(), Refusal> {
        let mut new: Vec<&str> = Vec::new();
        for author in (order.names().iter().map(String::as_str)).chain(authors.iter().copied()) {
            if !self.names(author) && !new.contains(&author) {
                new.push(author);
            }
        }
        let name = match self.part {
            Some(name) => name,
            None => add_part(staged, main)?,
        };
        let part = staged.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        let x = prefix_of(part, W15)?;
        let mut people = String::new();
        for person in new {
            let _ = write!(people, r#"<{x}:person {x}:author="{}"/>"#, escaped(person));
        }
        append_child(part, &people)
    }
}

/// Adds an empty people part to `staged`, whose main document part is `main`, and gives its
/// name.
fn add_part(staged: &mut StagedPackage, main: &str) -> Result<String, Refusal> {
    let name = staged.free_word_name(main, "people");
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w15:people xmlns:w15=\"{W15}\"></w15:people>"
    );
    staged.add_xml(&name, &xml)?;
    staged.ensure_override(&name, kinds::PEOPLE_CONTENT_TYPE)?;
    staged.add_relationship(main, (kinds::PEOPLE_RELATIONSHIP, &name), false)?;
    Ok(name)
}

/// A person that the people part names (`w15:person`, **Person entry**): the name that the
/// person's tracked changes and comments give as their author, and the account that Word
/// recorded for the person, when it recorded one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PersonEntry {
    /// The author's name (`w15:author`).
    pub author: String,
    /// The account that Word recorded for the person (`w15:presenceInfo`).
    pub account: Option<WordAccount>,
}

/// The account that Word recorded for a person of the people part (`w15:presenceInfo`,
/// **Word account**): the provider that signed the person in, such as `AD`, `Windows Live` or
/// `None`, and the person's ID there, which for `AD` holds the person's address.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WordAccount {
    /// The provider (`w15:providerId`).
    pub provider: String,
    /// The person's ID with the provider (`w15:userId`).
    pub user: String,
}

impl WordAccount {
    /// The email address that the person's ID holds, if it holds one: Word writes the ID of an
    /// `AD` account as `S::<address>::<object ID>`, and other providers write the address
    /// alone or an ID without one.
    #[must_use]
    pub fn email(&self) -> Option<&str> {
        self.user.split("::").find(|part| is_address(part))
    }
}

/// Whether `text` is an email address: a name, one `@` and a domain with a dot inside it, and
/// no space.
fn is_address(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    let inner_dot = domain
        .find('.')
        .is_some_and(|at| at > 0 && at + 1 < domain.len());
    !name.is_empty()
        && inner_dot
        && !domain.ends_with('.')
        && !text.contains(char::is_whitespace)
        && !domain.contains('@')
}

impl SourceDocument {
    /// The people that the people part of the current version names, in its order, each with
    /// the account that Word recorded for it: none when the source has no people part or its
    /// bytes do not read. A person without an author's name is none.
    #[must_use]
    pub fn people_entries(&self) -> Vec<PersonEntry> {
        let Some(part) = self.people() else {
            return Vec::new();
        };
        let Ok(root) = part.root_element() else {
            return Vec::new();
        };
        part.children(root)
            .filter(|person| part.is(*person, W15, "person"))
            .filter_map(|person| {
                let author = part.attribute(person, Some(W15), "author")?.to_owned();
                let account = part
                    .children(person)
                    .find(|child| part.is(*child, W15, "presenceInfo"))
                    .and_then(|presence| {
                        Some(WordAccount {
                            provider: part
                                .attribute(presence, Some(W15), "providerId")?
                                .to_owned(),
                            user: part.attribute(presence, Some(W15), "userId")?.to_owned(),
                        })
                    });
                Some(PersonEntry { author, account })
            })
            .collect()
    }
}

impl Work<'_> {
    /// Names the revision author in the people part, before the edit that writes the author's
    /// tracked change or comment ([`People::add`]). The part stays as it is when it names the
    /// author, and when its bytes do not read; a source whose package is not known gets none.
    pub(super) fn name_author(&mut self) -> Result<(), Refusal> {
        let author = self.revision_author()?;
        let (staged, main) = self.parts.staged();
        let Some(people) = People::of(staged, main).filter(|people| !people.names(author)) else {
            return Ok(());
        };
        let order = AuthorOrder::of(&mut VersionParts {
            main: self.main_part(),
            parts: &self.parts,
        });
        let (staged, main) = self.parts.staged_mut();
        people.add(staged, main, &order, &[author])
    }
}
