//! Who made a tracked change or a comment of the shared document (**Attribution**), and the
//! values that hold it. The value of a tracked change is its stamp as JSON: the user and the
//! connector behind it, whether the room checked them, the author's name and the date as a DOCX
//! file holds them. The value of a tracked change of a property is its stamp, a separator and
//! the change's element without its author, its date and its annotation number.
//!
//! The edit engine knows only the name, the date and the element, so the bridge compares the
//! two sides by the shown value: the value without its attribution. A value that the shared
//! document takes from the engine is signed by the copy's pen.

use std::collections::{BTreeSet, HashMap};

use f_office::transaction::RevisionMark;
use loro::{Container, LoroDoc, LoroMap, LoroText, LoroValue, TextDelta, ValueOrContainer};
use serde::{Deserialize, Serialize};

use crate::CollabError;
use crate::content::{MARK_KEY, PARAGRAPH_KEY};
use crate::doc::is_first_actor;
use crate::drawing::is_floating_revision;
use crate::store::{
    BODY, BODY_PARAGRAPHS, STORIES, TABLES, map_at, paragraph_ids, stories, string_of,
};

/// The key of the mark of a character that a tracked change inserted.
pub(crate) const INSERTED: &str = "ins";

/// The key of the mark of a character that a tracked change deleted.
pub(crate) const DELETED: &str = "del";

/// The key of the property of a paragraph whose mark a tracked change inserted.
pub(crate) const MARK_INSERTED: &str = "m:w:ins";

/// The key of the property of a paragraph whose mark a tracked change deleted.
pub(crate) const MARK_DELETED: &str = "m:w:del";

/// The key of the mark of a character whose run's formatting a tracked change changed.
pub(crate) const RUN_REVISION: &str = "w:rPrChange";

/// The key of the property of a paragraph the formatting of whose mark a tracked change changed.
pub(crate) const MARK_REVISION: &str = "m:w:rPrChange";

/// The key of the property of a paragraph whose formatting a tracked change changed.
pub(crate) const PARAGRAPH_REVISION: &str = "p:w:pPrChange";

/// The separator of the stamp and the element of a tracked change of a property.
const SEPARATOR: char = '\u{1f}';

/// The local names of the tracked changes among the children of properties.
const PROPERTY_REVISIONS: [&str; 15] = [
    "ins",
    "del",
    "moveFrom",
    "moveTo",
    "rPrChange",
    "pPrChange",
    "sectPrChange",
    "tblPrChange",
    "tblPrExChange",
    "trPrChange",
    "tcPrChange",
    "numberingChange",
    "cellIns",
    "cellDel",
    "cellMerge",
];

/// The name that a DOCX file gets for an account whose name would tell its email address or
/// its ID.
pub(crate) const UNNAMED: &str = "Author";

/// Who stands behind a tracked change, a comment or a reply of the shared document
/// (**Attribution**): the account and the connector, which the room checks against the sender
/// of an update, so that a name in a file is never taken for an account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Attribution {
    /// The account of the person, or of the owner of the agent; none for a guest and for what
    /// came with a file.
    pub user_id: Option<String>,
    /// The connector through which an agent wrote; none for a person.
    pub connector_id: Option<String>,
    /// Whether the account is the sender's own, which the room checks.
    pub verified: bool,
}

impl Attribution {
    /// The attribution of a guest, who has no account, and of what came with a file.
    #[must_use]
    pub fn unverified() -> Self {
        Self::default()
    }

    /// The attribution of the signed-in person whose account is `user_id`.
    #[must_use]
    pub fn user(user_id: impl Into<String>) -> Self {
        Self {
            user_id: Some(user_id.into()),
            connector_id: None,
            verified: true,
        }
    }

    /// The attribution of an agent that writes for the account `owner_user_id` through the
    /// connector `connector_id`.
    #[must_use]
    pub fn agent(owner_user_id: impl Into<String>, connector_id: impl Into<String>) -> Self {
        Self {
            user_id: Some(owner_user_id.into()),
            connector_id: Some(connector_id.into()),
            verified: true,
        }
    }

    /// The attribution of the JSON object `json`, which has the keys `user_id`, `connector_id`
    /// and `verified` and no other, as an entry of
    /// [`CollabDoc::update_attributions`](crate::CollabDoc::update_attributions) has them.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for JSON of another form.
    pub fn from_json(json: &str) -> Result<Self, CollabError> {
        const KEYS: [&str; 3] = ["user_id", "connector_id", "verified"];
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|_| CollabError::Malformed)?;
        let complete = value.as_object().is_some_and(|object| {
            object.len() == KEYS.len() && KEYS.iter().all(|key| object.contains_key(*key))
        });
        if !complete {
            return Err(CollabError::Malformed);
        }
        serde_json::from_value(value).map_err(|_| CollabError::Malformed)
    }
}

/// The stamp of a tracked change, a comment or a reply: its attribution, the author's name, the
/// date, empty for none, and the ID of the move of which a tracked change is a half
/// ([`crate::moves`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    pub(crate) user_id: Option<String>,
    pub(crate) connector_id: Option<String>,
    pub(crate) verified: bool,
    pub(crate) author_name: String,
    pub(crate) date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) moved: Option<String>,
}

impl Stamp {
    /// The stamp of the name and the date of `mark`, without an attribution.
    pub(crate) fn shown(mark: &RevisionMark) -> Self {
        Self {
            author_name: mark.author.clone(),
            date: mark.date.clone().unwrap_or_default(),
            ..Self::default()
        }
    }

    /// Its attribution.
    pub(crate) fn attribution(&self) -> Attribution {
        Attribution {
            user_id: self.user_id.clone(),
            connector_id: self.connector_id.clone(),
            verified: self.verified,
        }
    }

    /// It with the attribution `attribution`.
    pub(crate) fn by(self, attribution: &Attribution) -> Self {
        Self {
            user_id: attribution.user_id.clone(),
            connector_id: attribution.connector_id.clone(),
            verified: attribution.verified,
            ..self
        }
    }

    /// It as the edit engine holds it: without its attribution, and with a name that tells
    /// neither the email address nor the ID of an account.
    pub(crate) fn unsigned(self) -> Self {
        let tells = self.verified
            && self
                .user_id
                .as_deref()
                .is_some_and(|id| !id.is_empty() && self.author_name.contains(id));
        let author_name = if tells {
            UNNAMED.to_owned()
        } else if self.verified {
            public_name(&self.author_name)
        } else {
            self.author_name
        };
        Self {
            author_name,
            date: self.date,
            moved: self.moved,
            ..Self::default()
        }
    }

    /// Its author's name and its date, with the ID of its move in place of the name that the
    /// engine knows the move by ([`Bridge::name_moves`](crate::bridge::Bridge::name_moves)). A
    /// move has a date.
    pub(crate) fn mark(&self) -> RevisionMark {
        let date = (!self.date.is_empty()).then(|| self.date.clone());
        let id = self.moved.as_ref().filter(|_| date.is_some()).cloned();
        let mark = RevisionMark::new(self.author_name.clone(), date);
        match id {
            Some(id) => mark.of_move(id),
            None => mark,
        }
    }

    /// It as JSON.
    fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// The name `name` for a DOCX file: a name that holds an email address gives a neutral one.
pub(crate) fn public_name(name: &str) -> String {
    let address = name.split_whitespace().any(|word| {
        word.split_once('@')
            .is_some_and(|(before, after)| !before.is_empty() && !after.is_empty())
    });
    if address {
        UNNAMED.to_owned()
    } else {
        name.to_owned()
    }
}

/// Whether the values of the mark or the property `key` are those of tracked changes.
pub(crate) fn is_revision_key(key: &str) -> bool {
    if matches!(key, INSERTED | DELETED) || is_floating_revision(key) {
        return true;
    }
    let name = key
        .strip_prefix(PARAGRAPH_KEY)
        .or_else(|| key.strip_prefix(MARK_KEY))
        .unwrap_or(key);
    name.split_once(':')
        .is_some_and(|(_, local)| PROPERTY_REVISIONS.contains(&local))
}

/// The value of a tracked change of the stamp `stamp`, whose element is `xml` for a change of a
/// property.
pub(crate) fn revision_value(stamp: &Stamp, xml: Option<&str>) -> String {
    let stamp = stamp.json();
    match xml {
        Some(xml) => format!("{stamp}{SEPARATOR}{xml}"),
        None => stamp,
    }
}

/// The stamp and the element of the value `value` of a tracked change; none for a value of
/// another form.
pub(crate) fn revision_of(value: &str) -> Option<(Stamp, Option<&str>)> {
    let (stamp, xml) = match value.split_once(SEPARATOR) {
        Some((stamp, xml)) => (stamp, Some(xml)),
        None => (value, None),
    };
    Some((serde_json::from_str(stamp).ok()?, xml))
}

/// The value `value` of the mark or the property `key` as the edit engine holds it: that of a
/// tracked change without its attribution, and none for one of another form, such as a change
/// that the first form of the shared document kept as plain markup.
pub(crate) fn shown_value(key: &str, value: &str) -> Option<String> {
    if !is_revision_key(key) {
        return Some(value.to_owned());
    }
    let (stamp, xml) = revision_of(value)?;
    // The change of a character or a drawing has no element, and a property's has one.
    (xml.is_none() == (matches!(key, INSERTED | DELETED) || is_floating_revision(key)))
        .then(|| revision_value(&stamp.unsigned(), xml))
}

/// The value of a tracked change that the shared document held, and the texts that it stood on.
type HeldRevision = (String, BTreeSet<String>);

/// What writes the engine's changes into the shared document (**Pen**): it gives the new
/// paragraph marks, tables, rows, columns and comments their IDs, and signs the tracked changes
/// and the comments that the copy makes.
pub(crate) struct Pen<'a> {
    actor: u64,
    next: &'a mut u64,
    author: Option<String>,
    attribution: Attribution,
    /// The values of the tracked changes that the shared document held, by their keys and their
    /// shown values,
    /// each with the texts that it stood on: people of one name may share a shown value.
    held: HashMap<(String, String), Vec<HeldRevision>>,
    /// The shared document that it learned them from, as it is now.
    doc: Option<LoroDoc>,
    /// Whether it signed a value.
    signed: bool,
    /// The keys of the floating drawings that stay in a paragraph which does not show them, each
    /// with the ID of the paragraph ([`crate::anchors`]).
    pub(crate) hidden: BTreeSet<(String, String)>,
}

impl<'a> Pen<'a> {
    /// The pen of the actor `actor`, whose next ID is `next`, which signs as `attribution` with
    /// the name `author`.
    pub(crate) fn new(
        actor: u64,
        next: &'a mut u64,
        author: Option<String>,
        attribution: Attribution,
    ) -> Self {
        Self {
            actor,
            next,
            author,
            attribution,
            held: HashMap::new(),
            doc: None,
            signed: false,
            hidden: BTreeSet::new(),
        }
    }

    /// Learns the tracked changes that `doc` holds, so that content that goes to another place
    /// keeps who changed it.
    pub(crate) fn learn(&mut self, doc: &LoroDoc) {
        self.doc = Some(doc.clone());
        let held = &mut self.held;
        each_revision(doc, &mut |key, value, texts| {
            let Some(shown) = shown_value(key, value) else {
                return;
            };
            let values = held.entry((key.to_owned(), shown)).or_default();
            match values.iter_mut().find(|(known, _)| known == value) {
                Some((_, known)) => known.extend(texts),
                None => values.push((value.to_owned(), texts)),
            }
        });
        // The same value for the same document on every copy, whatever the order of its maps.
        for values in held.values_mut() {
            values.sort();
        }
    }

    /// Whether it writes the first version of a document.
    pub(crate) const fn writes_first(&self) -> bool {
        is_first_actor(self.actor)
    }

    /// A new ID.
    pub(crate) fn id(&mut self) -> String {
        let id = format!("{:x}.{}", self.actor, self.next);
        *self.next += 1;
        id
    }

    /// Whether it signed a value.
    pub(crate) const fn signed(&self) -> bool {
        self.signed
    }

    /// The stamp `stamp` signed by the copy.
    pub(crate) fn sign_stamp(&mut self, stamp: Stamp) -> Stamp {
        self.signed = true;
        stamp.by(&self.attribution)
    }

    /// Whether the value `value` of the mark `key`, which text of the copy's own took from the
    /// text around it, names another account, so that the text needs a stamp of its own: one
    /// under the name of the copy's author, or any when the copy writes an agent's file, whose
    /// author it does not know.
    pub(crate) fn is_namesake(&self, key: &str, value: &str) -> bool {
        matches!(key, INSERTED | DELETED)
            && revision_of(value).is_some_and(|(stamp, _)| {
                stamp.attribution() != self.attribution
                    && (self.author.is_none() || self.author == Some(stamp.unsigned().author_name))
            })
    }

    /// Whether the document that the pen learned still holds the text `text` under the tracked
    /// change `value` of `key`, so that the same change on other text is a new one, whose author
    /// has the same name, and not that text at another place.
    fn stands(&self, key: &str, value: &str, text: &str) -> bool {
        self.doc.as_ref().is_some_and(|doc| {
            stories(doc).iter().any(|story| match key {
                INSERTED | DELETED => marked_texts(&story.text)
                    .get(&(key.to_owned(), value.to_owned()))
                    .is_some_and(|texts| holds(texts, text)),
                // Several paragraphs may have a copy of another change of a property.
                MARK_INSERTED | MARK_DELETED => paragraph_ids(&story.text).iter().any(|id| {
                    map_at(&story.paragraphs, id)
                        .and_then(|held| string_of(held.get(key)?.as_value()))
                        .as_deref()
                        == Some(value)
                }),
                _ => false,
            })
        })
    }

    /// The value for the shared document of the shown value `shown` of the mark or the property
    /// `key`, which stands on the text `text`, empty for a property. A tracked change by the
    /// copy's own author is the copy's; another one that came to another place keeps the
    /// attribution that the shared document held for it on that text, and one that it did not
    /// hold there, or still holds where it was, is the copy's too, which brought it.
    pub(crate) fn sign(&mut self, key: &str, shown: &str, text: &str) -> String {
        if !is_revision_key(key) {
            return shown.to_owned();
        }
        let Some((stamp, xml)) = revision_of(shown) else {
            return shown.to_owned();
        };
        let own = self.author.as_ref() == Some(&stamp.author_name);
        let name = (key.to_owned(), shown.to_owned());
        let held = self.held.get(&name).filter(|_| !own).and_then(|values| {
            values
                .iter()
                .find(|(held, texts)| holds(texts, text) && !self.stands(key, held, text))
        });
        if let Some((held, _)) = held {
            self.signed = true;
            return held.clone();
        }
        revision_value(&self.sign_stamp(stamp), xml)
    }
}

/// The texts that each tracked change holds, by its key and its value.
pub(crate) type MarkedTexts = HashMap<(String, String), BTreeSet<String>>;

/// Whether `text` is a part of one of `texts`.
pub(crate) fn holds(texts: &BTreeSet<String>, text: &str) -> bool {
    texts.iter().any(|known| known.contains(text))
}

/// The stretches of `text` that each tracked change holds.
pub(crate) fn marked_texts(text: &LoroText) -> MarkedTexts {
    let mut found = MarkedTexts::new();
    let mut open: HashMap<(String, String), String> = HashMap::new();
    for item in text.to_delta() {
        let TextDelta::Insert { insert, attributes } = item else {
            continue;
        };
        let mut still = HashMap::new();
        for (key, value) in attributes.unwrap_or_default() {
            if let LoroValue::String(value) = value
                && is_revision_key(&key)
            {
                let name = (key, value.to_string());
                let mut stretch = open.remove(&name).unwrap_or_default();
                stretch.push_str(&insert);
                still.insert(name, stretch);
            }
        }
        for (name, stretch) in std::mem::replace(&mut open, still) {
            found.entry(name).or_default().insert(stretch);
        }
    }
    for (name, stretch) in open {
        found.entry(name).or_default().insert(stretch);
    }
    found
}

/// What takes a tracked change: its key, its value and the texts that it holds, an empty one
/// for a change of a property.
pub(crate) type TakeRevision<'a> = &'a mut dyn FnMut(&str, &str, BTreeSet<String>);

/// Calls `take` with each tracked change that `doc` holds.
pub(crate) fn each_revision(doc: &LoroDoc, take: TakeRevision<'_>) {
    text_revisions(&doc.get_text(BODY), take);
    for root in [BODY_PARAGRAPHS, TABLES, STORIES] {
        map_revisions(&doc.get_map(root), take);
    }
}

/// Calls `take` with each tracked change that `map` or a container in it holds.
fn map_revisions(map: &LoroMap, take: TakeRevision<'_>) {
    map.for_each(|key, value| match value {
        ValueOrContainer::Value(LoroValue::String(value)) if is_revision_key(key) => {
            take(key, &value, BTreeSet::from([String::new()]));
        }
        ValueOrContainer::Container(Container::Map(inner)) => map_revisions(&inner, take),
        ValueOrContainer::Container(Container::Text(text)) => text_revisions(&text, take),
        _ => {}
    });
}

/// Calls `take` with each tracked change that the characters of `text` hold.
fn text_revisions(text: &LoroText, take: TakeRevision<'_>) {
    for ((key, value), texts) in marked_texts(text) {
        take(&key, &value, texts);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::CollabError;

    use super::{
        Attribution, INSERTED, Pen, Stamp, is_revision_key, public_name, revision_of,
        revision_value, shown_value,
    };

    /// The stamp of `name` with the attribution `attribution`.
    fn stamp(name: &str, attribution: &Attribution) -> Stamp {
        Stamp {
            author_name: name.to_owned(),
            date: "2026-12-30T10:00:00Z".to_owned(),
            ..Stamp::default()
        }
        .by(attribution)
    }

    #[test]
    fn the_shown_value_leaves_out_the_attribution_and_keeps_the_element() {
        let signed = stamp("Ada", &Attribution::user("u1"));
        let shown = stamp("Ada", &Attribution::unverified());
        assert_eq!(
            shown_value("w:rPrChange", &revision_value(&signed, Some("<x/>"))),
            Some(revision_value(&shown, Some("<x/>")))
        );
        assert_eq!(shown_value(INSERTED, "<w:ins/>"), None);
        assert_eq!(shown_value("w:b", "<w:b/>").as_deref(), Some("<w:b/>"));
    }

    #[test]
    fn an_attribution_reads_from_an_object_with_its_keys_alone() {
        for one in [
            Attribution::unverified(),
            Attribution::user("u1"),
            Attribution::agent("u1", "c1"),
        ] {
            let json = serde_json::to_string(&one).unwrap();
            assert_eq!(Attribution::from_json(&json), Ok(one));
        }
        for json in [
            "",
            "null",
            "[]",
            r#"{"user_id":"u1","verified":true}"#,
            r#"{"userId":"u1","connectorId":null,"verified":true}"#,
            r#"{"user_id":1,"connector_id":null,"verified":true}"#,
            r#"{"user_id":"u1","connector_id":null,"verified":true,"name":"Ada"}"#,
        ] {
            let read = Attribution::from_json(json);
            assert_eq!(read, Err(CollabError::Malformed), "{json}");
        }
    }

    #[test]
    fn a_name_that_tells_an_address_or_an_account_stays_out_of_the_engine() {
        for name in ["ada@example.com", "Ada (ada@example.com)", "user u1"] {
            let value = revision_value(&stamp(name, &Attribution::user("u1")), None);
            let shown = shown_value(INSERTED, &value).unwrap();
            assert_eq!(revision_of(&shown).unwrap().0.author_name, "Author");
        }
        assert_eq!(public_name("Ada @ Work"), "Ada @ Work");
        let imported = revision_value(&stamp("ada@example.com", &Attribution::unverified()), None);
        assert_eq!(shown_value(INSERTED, &imported), Some(imported));
    }

    #[test]
    fn only_the_children_that_are_tracked_changes_are_revisions() {
        for key in ["ins", "del", "w:rPrChange", "p:w:pPrChange", "m:w:ins"] {
            assert!(is_revision_key(key), "{key}");
        }
        for key in ["w:b", "p:w:jc", "k", "o", "m:w:i"] {
            assert!(!is_revision_key(key), "{key}");
        }
    }

    #[test]
    fn a_pen_signs_its_own_changes_and_keeps_those_of_others() {
        let other = revision_value(&stamp("Bo", &Attribution::user("u2")), None);
        let mut next = 0;
        let mut pen = Pen::new(
            1,
            &mut next,
            Some("Ada".to_owned()),
            Attribution::user("u1"),
        );
        pen.held.insert(
            (INSERTED.to_owned(), shown_value(INSERTED, &other).unwrap()),
            vec![(other.clone(), BTreeSet::from(["their words".to_owned()]))],
        );
        let shown = |name| revision_value(&stamp(name, &Attribution::unverified()), None);
        assert_eq!(pen.sign(INSERTED, &shown("Bo"), "words"), other);
        // Ada's own change, and one that Bo never made on such words.
        for (name, text) in [("Ada", "words"), ("Bo", "other")] {
            let own = pen.sign(INSERTED, &shown(name), text);
            assert_eq!(
                revision_of(&own).unwrap().0.attribution(),
                Attribution::user("u1")
            );
        }
    }
}
