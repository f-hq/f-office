//! The one paragraph that holds a floating drawing (**Held drawing**). Two copies that move one
//! floating drawing to two paragraphs at the same time each write it there, so that the shared
//! document then holds it at both. Every copy shows it at the same one of them: at the first
//! in the order of the text, which a split or a join of a paragraph leaves as it is. The others keep their value, which a copy that may change
//! no drawing must leave alone, until the next copy that moves or removes the drawing takes them
//! away with it. Where the paragraph that shows the drawing goes, the next one shows it. A drawing that a
//! group holds ([`crate::groups`]) is shown by none of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use f_office::transaction::{
    Affinity, Commit, Edit, EditPosition, NodeKey, ObjectWrap, SourceDocument,
};
use loro::LoroDoc;

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost};
use crate::content::{Marks, Paragraph};
use crate::drawing::{FLOATING_KEY, is_drawing_of, is_floating};
use crate::store::{Story, map_at, paragraph_ids, shown_values, stories};

/// The paragraphs that hold floating drawings which another paragraph shows, by the ID of the
/// drawing and that of the paragraph.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hidden {
    places: BTreeMap<(String, String), Vec<NodeKey>>,
    /// The engine's paragraph that shows each of those drawings.
    homes: BTreeMap<String, NodeKey>,
    /// The group that holds each of those drawings that none of the paragraphs shows.
    groups: BTreeMap<String, String>,
}

impl Hidden {
    /// Whether the drawing of the key `key` in the paragraph of the ID `paragraph`, the engine's
    /// `node`, is one that another paragraph shows. A join may give the ID to another paragraph.
    pub(crate) fn holds(&self, key: &str, (paragraph, node): (&str, NodeKey)) -> bool {
        let id = key.strip_prefix(FLOATING_KEY).unwrap_or(key);
        let place = (id.to_owned(), paragraph.to_owned());
        let nodes = self.places.get(&place);
        nodes.is_some_and(|nodes| nodes.contains(&node))
    }

    /// The keys of the drawings with the IDs of the paragraphs that do not show them, for the
    /// pen of a write, which leaves them as they are.
    pub(crate) fn kept(&self) -> BTreeSet<(String, String)> {
        let places = self.places.keys();
        places
            .map(|(id, paragraph)| (format!("{FLOATING_KEY}{id}"), paragraph.clone()))
            .collect()
    }

    /// The places without those of the drawings that `shown` does not name.
    pub(crate) fn of_drawings(&self, shown: &HashMap<NodeKey, String>) -> Self {
        let ids: BTreeSet<&String> = shown.values().collect();
        let mut kept = self.clone();
        kept.places.retain(|(id, _), _| ids.contains(id));
        kept
    }
}

/// Whether the element `drawing` is a drawing of `source` that floats.
fn floats(source: &SourceDocument, drawing: NodeKey) -> bool {
    crate::bridge::attached(source, drawing)
        && source
            .object_properties(drawing)
            .is_some_and(|held| held.wrap != ObjectWrap::InLine)
}

/// Where a floating drawing stood before this copy moved it: the ID of the paragraph, and what the
/// paragraph said of the drawing.
type Left = (String, Marks);

/// The floating drawings among the properties `held` of a paragraph by their IDs, each with all
/// that the paragraph says of it.
fn drawings_of(held: &Marks) -> BTreeMap<String, Marks> {
    let mut found: BTreeMap<String, Marks> = BTreeMap::new();
    for key in held.keys().filter(|key| is_floating(key)) {
        let own = held.iter().filter(|(name, _)| is_drawing_of(name, key));
        let own = own.map(|(name, value)| (name.clone(), value.clone()));
        let id = key.strip_prefix(FLOATING_KEY).unwrap_or(key);
        found.insert(id.to_owned(), own.collect());
    }
    found
}

/// The story of `doc` whose text holds the mark of the paragraph `id`.
fn story_with(doc: &LoroDoc, id: &str) -> Option<Story> {
    let mut all = stories(doc).into_iter();
    all.find(|story| paragraph_ids(&story.text).contains(id))
}

/// Whether a paragraph of `doc` holds the floating drawing `id`.
fn is_held(doc: &LoroDoc, id: &str) -> bool {
    let key = format!("{FLOATING_KEY}{id}");
    stories(doc).iter().any(|story| {
        let own = paragraph_ids(&story.text).into_iter();
        own.filter_map(|paragraph| map_at(&story.paragraphs, &paragraph))
            .any(|held| held.get(&key).is_some())
    })
}

/// A paragraph of the engine that holds a floating drawing in the shared document: its ID, its
/// element, and the drawing when it shows it.
struct Holder {
    paragraph: String,
    node: NodeKey,
    drawing: Option<NodeKey>,
}

impl Bridge {
    /// What each of the paragraphs `nodes` of `source` says of its floating drawings in `doc`, by
    /// its ID there.
    pub(crate) fn drawings_in(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        nodes: &[NodeKey],
    ) -> BTreeMap<String, BTreeMap<String, Marks>> {
        if self.floating.is_empty() {
            return BTreeMap::new();
        }
        let mut found = BTreeMap::new();
        for node in nodes {
            let Ok((story, entries)) = self.story_with_entries(doc, source, *node) else {
                continue;
            };
            let entry = entries.iter().find(|entry| entry.node == *node);
            if let Some(id) = entry.and_then(|entry| entry.id.clone()) {
                let held = drawings_of(&story.stored_properties(&id));
                found.insert(id, held);
            }
        }
        found
    }

    /// Keeps where each drawing stood that a commit of this copy moved from one paragraph to
    /// another: `before` and `after` say what the paragraphs held.
    pub(crate) fn note_moves(
        &mut self,
        before: BTreeMap<String, BTreeMap<String, Marks>>,
        after: &BTreeMap<String, BTreeMap<String, Marks>>,
    ) {
        for (paragraph, drawings) in before {
            for (id, said) in drawings {
                let holds = |one: &String| after.get(one).is_some_and(|all| all.contains_key(&id));
                if !holds(&paragraph) && after.keys().any(holds) {
                    self.moved.insert(id, (paragraph.clone(), said));
                }
            }
        }
    }

    /// The moved drawings that `doc` holds, which an undo may take away ([`Self::bring_back`]).
    pub(crate) fn movable(&self, doc: &LoroDoc) -> BTreeMap<String, Left> {
        let held = self.moved.iter().filter(|(id, _)| is_held(doc, id));
        held.map(|(id, left)| (id.clone(), left.clone())).collect()
    }

    /// Writes each of the drawings `held` that an undo or a redo took away from every paragraph of
    /// `doc` back to where it stood before this copy moved it, and says whether there was one.
    /// Two people who move one drawing at once both take it from its place, so that the undo of
    /// neither brings it back there.
    pub(crate) fn bring_back(
        &mut self,
        doc: &LoroDoc,
        held: BTreeMap<String, Left>,
    ) -> Result<bool, CollabError> {
        let mut wrote = false;
        for (id, (paragraph, said)) in held {
            let story = story_with(doc, &paragraph);
            if !is_held(doc, &id) {
                if let Some(story) = story {
                    let map = story.paragraphs.ensure_mergeable_map(&paragraph)?;
                    for (key, value) in said {
                        map.insert(&key, value)?;
                    }
                    wrote = true;
                }
                self.moved.remove(&id);
            } else if story.is_some_and(|story| {
                let key = format!("{FLOATING_KEY}{id}");
                story.stored_properties(&paragraph).contains_key(&key)
            }) {
                // It is back: a later undo may take away the drawing itself.
                self.moved.remove(&id);
            }
        }
        Ok(wrote)
    }

    /// The paragraphs that hold a drawing which a local commit to `source` moved or removed and
    /// that do not show it: the commit takes it from them too.
    pub(crate) fn left_behind(&mut self, source: &SourceDocument) -> Vec<NodeKey> {
        if self.hidden.places.is_empty() {
            return Vec::new();
        }
        let here: HashMap<&String, Option<NodeKey>> = self
            .floating
            .iter()
            .filter(|(drawing, _)| floats(source, **drawing))
            .map(|(drawing, id)| (id, source.paragraph_around(*drawing)))
            .collect();
        let moved: BTreeSet<String> = self
            .hidden
            .homes
            .iter()
            .filter(|(id, home)| here.get(id).copied().flatten() != Some(**home))
            .map(|(id, _)| id)
            // The drawings of a group that the commit took apart or removed go with it.
            .chain(
                (self.hidden.groups.iter())
                    .filter_map(|(id, group)| (!here.contains_key(group)).then_some(id)),
            )
            .cloned()
            .collect();
        let mut left = Vec::new();
        self.hidden.places.retain(|(id, _), nodes| {
            let goes = moved.contains(id);
            if goes {
                left.append(nodes);
            }
            !goes
        });
        self.hidden.homes.retain(|id, _| !moved.contains(id));
        self.hidden.groups.retain(|id, _| !moved.contains(id));
        left.retain(|node| crate::bridge::attached(source, *node));
        left
    }

    /// The paragraphs of `source` that hold each floating drawing which more than one paragraph
    /// of the shared document `doc` holds.
    fn contested(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
    ) -> Result<BTreeMap<String, Vec<Holder>>, CollabError> {
        let mut shown: BTreeMap<&String, Vec<NodeKey>> = BTreeMap::new();
        for (drawing, id) in &self.floating {
            if floats(source, *drawing) {
                shown.entry(id).or_default().push(*drawing);
            }
        }
        let hidden: BTreeSet<&String> = self.hidden.places.keys().map(|(id, _)| id).collect();
        let grouped = self.groups.grouped(&shown.keys().copied().collect());
        let mut found = BTreeMap::new();
        for (id, drawings) in shown {
            if drawings.len() < 2 && !hidden.contains(id) && !grouped.contains_key(id) {
                continue;
            }
            let holders: &mut Vec<Holder> = found.entry(id.clone()).or_default();
            for drawing in drawings {
                let node = source
                    .paragraph_around(drawing)
                    .ok_or(CollabError::Diverged)?;
                holders.push(Holder {
                    paragraph: self.shared_paragraph(doc, source, node)?,
                    node,
                    drawing: Some(drawing),
                });
            }
        }
        for ((id, paragraph), nodes) in &self.hidden.places {
            let key = format!("{FLOATING_KEY}{id}");
            let holds = |node: &NodeKey| {
                crate::bridge::attached(source, *node)
                    && self.stored_property(doc, source, *node, &key).is_some()
            };
            let nodes = nodes.iter().copied().filter(holds);
            let holders = nodes.map(|node| Holder {
                paragraph: paragraph.clone(),
                node,
                drawing: None,
            });
            found.entry(id.clone()).or_default().extend(holders);
        }
        Ok(found)
    }

    /// Whether more than one paragraph may hold a floating drawing ([`Self::settle_drawings`]).
    pub(crate) fn is_contested(&self) -> bool {
        let ids: BTreeSet<&String> = self.floating.values().collect();
        ids.len() < self.floating.len()
            || !self.hidden.places.is_empty()
            || !self.groups.grouped(&ids).is_empty()
    }

    /// Makes one paragraph alone show each floating drawing that several paragraphs of the shared
    /// document `doc` hold.
    pub(crate) fn settle_drawings(
        &mut self,
        doc: &LoroDoc,
        host: &mut dyn EngineHost,
        commits: &mut Vec<Commit>,
    ) -> Result<(), CollabError> {
        if !self.is_contested() {
            return Ok(());
        }
        let contested = self.contested(doc, host.source())?;
        // A group that several paragraphs hold stands once, as another drawing does.
        let held = self.floating.values().chain(contested.keys()).collect();
        let grouped = self.groups.grouped(&held);
        self.hidden = Hidden::default();
        let mut stories = Vec::new();
        for (id, mut holders) in contested {
            let start = |one: &Holder| EditPosition::new(one.node, 0, Affinity::After);
            holders.sort_by(|one, other| host.source().order(start(one), start(other)));
            let Some(home) = holders.first().map(|one| one.paragraph.clone()) else {
                continue;
            };
            let group = grouped.get(&id);
            let (shows, hides): (Vec<Holder>, Vec<Holder>) =
                (holders.into_iter()).partition(|one| group.is_none() && one.paragraph == home);
            if let Some(group) = group {
                self.hidden.groups.insert(id.clone(), group.clone());
            }
            if let Some(first) = shows.first().filter(|_| !hides.is_empty()) {
                self.hidden.homes.insert(id.clone(), first.node);
            }
            for one in hides {
                if let Some(object) = one.drawing {
                    commits.push(host.transact(&[Edit::RemoveFloating { object }])?);
                    self.floating.remove(&object);
                }
                let place = (id.clone(), one.paragraph);
                self.hidden.places.entry(place).or_default().push(one.node);
            }
            for one in shows.into_iter().filter(|one| one.drawing.is_none()) {
                let source = host.source();
                let (story, _) = self.story_with_entries(doc, source, one.node)?;
                let wanted = Paragraph {
                    properties: shown_values(&story.stored_properties(&home)),
                    id: Some(home.clone()),
                    ..Paragraph::default()
                };
                stories.extend(self.sync_floating(host, (one.node, &wanted), commits)?);
            }
        }
        let mut synced = std::collections::HashSet::new();
        for id in stories {
            self.sync_named(doc, host, &id, (commits, &mut synced))?;
        }
        Ok(())
    }

    /// The ID in the shared document `doc` of the engine's paragraph `node`, empty for one that it
    /// does not hold.
    fn shared_paragraph(
        &self,
        doc: &LoroDoc,
        source: &SourceDocument,
        node: NodeKey,
    ) -> Result<String, CollabError> {
        let (_, entries) = self.story_with_entries(doc, source, node)?;
        let entry = entries.iter().find(|entry| entry.node == node);
        Ok(entry.and_then(|entry| entry.id.clone()).unwrap_or_default())
    }
}

/// Adds to `wanted`, the properties that the engine gives the paragraph `id`, those of the
/// drawings that another paragraph shows, which the shared document holds as `held`: `kept` names
/// them ([`Hidden::kept`]).
pub(crate) fn with_hidden<'w>(
    wanted: &'w Marks,
    (id, held): (&str, &Marks),
    kept: &BTreeSet<(String, String)>,
) -> std::borrow::Cow<'w, Marks> {
    let mut all = std::borrow::Cow::Borrowed(wanted);
    for (drawing, _) in kept.iter().filter(|(_, paragraph)| paragraph == id) {
        if wanted.contains_key(drawing) {
            continue;
        }
        let own = held.iter().filter(|(key, _)| is_drawing_of(key, drawing));
        let own: Vec<(String, String)> = own
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !own.is_empty() {
            all.to_mut().extend(own);
        }
    }
    all
}
