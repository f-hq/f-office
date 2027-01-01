//! Groups of floating drawings in the shared document. Each copy makes a group of its own drawings,
//! and takes one apart, in its edit engine. So that two people who do the same at once make one
//! group, or take out the same drawings, the ID of a group follows from the IDs of the drawings
//! that it took, and that of a drawing taken out from the ID of the group and its place in it. The
//! group says which drawings it took (**Grouped drawing**): one that a paragraph still holds on its
//! own, since another person moved it at the same time or brought it back, is not shown beside the
//! group that holds it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use f_office::transaction::{NodeKey, SourceDocument};
use sha2::{Digest as _, Sha256};

/// The separator of the IDs of the drawings that a group took.
const MEMBER_SEPARATOR: char = ' ';

/// The bytes of a hash that an ID holds.
const ID_BYTES: usize = 8;

/// A drawing by the element of its shape, which stays when the drawing goes into a group or comes
/// out: the ID of the drawing that holds it, and its place among the shapes of a group.
type Place = (String, Option<usize>);

/// What a copy knows of the groups and of the shapes of its floating drawings.
#[derive(Clone, Debug, Default)]
pub(crate) struct Groups {
    shapes: HashMap<NodeKey, Place>,
    /// The IDs of the drawings that each group took, with those that the groups among them took.
    members: BTreeMap<String, BTreeSet<String>>,
}

/// The ID of the kind `kind` that follows from `said`.
fn named(kind: char, said: &str) -> String {
    let hash = Sha256::digest(said.as_bytes());
    let digits = hash.iter().take(ID_BYTES);
    digits.fold(kind.to_string(), |id, byte| format!("{id}{byte:02x}"))
}

impl Groups {
    /// Knows the shapes of the drawing `drawing` of `source` by the ID `id`.
    pub(crate) fn know(&mut self, source: &SourceDocument, drawing: NodeKey, id: &str) {
        let Some((own, inside)) = source.drawn_shapes(drawing) else {
            return;
        };
        self.shapes.insert(own, (id.to_owned(), None));
        for (index, shape) in inside.into_iter().enumerate() {
            self.shapes.insert(shape, (id.to_owned(), Some(index)));
        }
    }

    /// The ID of the new drawing `drawing` of `source` when it is a group of known drawings, or one
    /// that came out of a known group; none for another one.
    pub(crate) fn id_of(&mut self, source: &SourceDocument, drawing: NodeKey) -> Option<String> {
        let (own, inside) = source.drawn_shapes(drawing)?;
        if let Some((group, Some(index))) = self.shapes.get(&own) {
            return Some(named('u', &format!("{group} {index}")));
        }
        let mut taken = BTreeSet::new();
        for shape in &inside {
            match self.shapes.get(shape) {
                Some((id, None)) => taken.insert(id.clone()),
                _ => return None,
            };
        }
        if taken.is_empty() {
            return None;
        }
        let said: Vec<&str> = taken.iter().map(String::as_str).collect();
        let id = named('g', &said.join(" "));
        let inner: Vec<String> = taken
            .iter()
            .filter_map(|id| self.members.get(id))
            .flatten()
            .cloned()
            .collect();
        taken.extend(inner);
        self.members.insert(id.clone(), taken);
        Some(id)
    }

    /// The value by which the shared document says which drawings the group `id` took.
    pub(crate) fn value(&self, id: &str) -> Option<String> {
        let members = self.members.get(id)?;
        let said: Vec<&str> = members.iter().map(String::as_str).collect();
        Some(said.join(&MEMBER_SEPARATOR.to_string()))
    }

    /// Knows by that value `value` which drawings the group `id` took.
    pub(crate) fn learn(&mut self, id: &str, value: &str) {
        let members = value.split(MEMBER_SEPARATOR).filter(|id| !id.is_empty());
        let members = members.map(str::to_owned).collect();
        self.members.insert(id.to_owned(), members);
    }

    /// The drawings among `shown` that a group among `shown` holds, each with the group: those
    /// that it took, and a smaller group of drawings that it took too.
    pub(crate) fn grouped(&self, shown: &BTreeSet<&String>) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let groups = self.members.iter().filter(|(id, _)| shown.contains(id));
        for (group, taken) in groups {
            let held = shown.iter().filter(|id| {
                let smaller = self.members.get(**id);
                let smaller =
                    smaller.is_some_and(|own| own.len() < taken.len() && own.is_subset(taken));
                taken.contains(**id) || smaller
            });
            found.extend(held.map(|id| ((*id).clone(), group.clone())));
        }
        found
    }

    /// Forgets the shapes that `is_held` does not find in the document.
    pub(crate) fn prune(&mut self, is_held: impl Fn(NodeKey) -> bool) {
        self.shapes.retain(|shape, _| is_held(*shape));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::Groups;

    #[test]
    fn a_group_holds_what_it_took_and_a_smaller_group_of_the_same() {
        let mut groups = Groups::default();
        groups.learn("g1", "1 2");
        groups.learn("g2", "1 2 3");
        groups.learn("g3", "3 4");
        let all = ["1", "3", "4", "5", "g1", "g2", "g3"].map(str::to_owned);
        let shown: BTreeSet<&String> = all.iter().collect();
        let held = groups.grouped(&shown);
        let held: Vec<(&str, &str)> = held.iter().map(|(id, by)| (&**id, &**by)).collect();
        assert_eq!(held, [("1", "g2"), ("3", "g3"), ("4", "g3"), ("g1", "g2")]);
        assert_eq!(groups.value("g1").as_deref(), Some("1 2"));
    }
}
