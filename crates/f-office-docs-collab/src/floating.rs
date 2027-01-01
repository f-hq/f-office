//! The floating drawings between the edit engine's copy and the shared document: the IDs by
//! which the bridge knows them, and the edits that make a paragraph of the engine hold those of
//! the shared document.

use f_office::transaction::{
    Commit, Edit, FloatingObject, NodeKey, ObjectFile, RevisionMark, SourceDocument, XmlPart,
};
use loro::LoroDoc;

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost};
use crate::content::{Marks, Paragraph, paragraph_of};
use crate::drawing::{
    FLOATING_DELETED, FLOATING_INSERTED, FLOATING_KEY, FLOATING_MEMBERS, changed_parts, is_floating,
};
use crate::engine::part_edits;
use crate::media::{first_pictures, stand_in_name};
use crate::stamp::{Pen, revision_of};
use crate::stories::object_parts;

/// Whether two drawings, each in its part, are one before and after an agent's edits.
type Same = fn((&XmlPart, NodeKey), (&XmlPart, NodeKey)) -> bool;

/// The value of the tracked change `name`, or of another thing beside it, of the floating drawing
/// `key` in `marks`.
fn revision<'m>(marks: &'m Marks, key: &str, name: &str) -> Option<&'m str> {
    marks.get(&format!("{key}{name}")).map(String::as_str)
}

/// The author and the date of the tracked change `value`.
fn mark_of(value: Option<&str>) -> Option<RevisionMark> {
    Some(revision_of(value?)?.0.mark())
}

/// The ID (`wp:docPr/@id`) of the drawing `drawing` of `part`.
fn number_of(part: &XmlPart, drawing: NodeKey) -> Option<&str> {
    let holder = part.children(drawing).next()?;
    let mut children = part.children(holder);
    let own = children.find(|child| part.name(*child).is_some_and(|name| name.local == "docPr"))?;
    part.attribute(own, None, "id")
}

impl Bridge {
    /// Gives each of the floating drawings `unnamed` an ID of the copy of `pen`.
    pub(crate) fn name_drawings(
        &mut self,
        source: &SourceDocument,
        unnamed: &[NodeKey],
        pen: &mut Pen<'_>,
    ) {
        for drawing in unnamed {
            let id = self.groups.id_of(source, *drawing);
            let id = id.filter(|id| self.floating.values().all(|held| held != id));
            self.name_drawing(source, *drawing, id.unwrap_or_else(|| pen.id()));
        }
    }

    /// Knows the floating drawing `drawing` of `source` by the ID `id`.
    pub(crate) fn name_drawing(&mut self, source: &SourceDocument, drawing: NodeKey, id: String) {
        self.groups.know(source, drawing, &id);
        self.floating.insert(drawing, id);
    }

    /// Writes the floating drawings of the first version `source` into the shared document
    /// `doc`, which holds everything else of it. The same first version gives the same
    /// operations, each drawing with its number in the document as its ID.
    pub(crate) fn write_first_drawings(
        &mut self,
        doc: &LoroDoc,
        source: &SourceDocument,
        pen: &mut Pen<'_>,
    ) -> Result<(), CollabError> {
        self.pictures = Some(first_pictures(source));
        let mut holders = Vec::new();
        for (index, drawing) in source.drawings().into_iter().enumerate() {
            self.name_drawing(source, drawing, (index + 1).to_string());
            holders.extend(source.paragraph_around(drawing));
        }
        holders.sort_unstable();
        holders.dedup();
        holders.retain(|paragraph| {
            let elements = source.paragraph_elements(*paragraph);
            elements.is_ok_and(|elements| !elements.floating.is_empty())
        });
        if !holders.is_empty() {
            self.write_touched(doc, source, &holders, pen)?;
            self.write_born((doc, source), pen)?;
        }
        Ok(())
    }

    /// Knows the floating drawings of `source`, a file that an agent made of the file `was`, by
    /// the IDs that `known` knows those of `was` by: one with the same markup, or else with the
    /// same number.
    pub(crate) fn know_drawings_as_in(
        &mut self,
        source: &SourceDocument,
        (was, known): (&SourceDocument, &Self),
    ) {
        let mut left: Vec<(NodeKey, &String)> = was
            .drawings()
            .into_iter()
            .filter_map(|drawing| Some((drawing, known.floating.get(&drawing)?)))
            .collect();
        let mut new = source.drawings();
        let rules: [Same; 2] = [
            |(part, node), (other, old)| part.node_bytes(node) == other.node_bytes(old),
            |(part, node), (other, old)| {
                let number = number_of(part, node);
                number.is_some() && number == number_of(other, old)
            },
        ];
        for same in rules {
            new.retain(|drawing| {
                let here = (source.part_of(*drawing), *drawing);
                let found = left
                    .iter()
                    .position(|(old, _)| same(here, (was.part_of(*old), *old)));
                let Some(at) = found else { return true };
                let (_, id) = left.remove(at);
                if let Some(value) = known.groups.value(id) {
                    self.groups.learn(id, &value);
                }
                self.name_drawing(source, *drawing, id.clone());
                false
            });
        }
    }

    /// Makes the floating drawings of the engine's paragraph `node` those of `wanted`, with transactions whose commits go to `commits`. Gives the keys of the
    /// stories of the new ones, which the engine's stories do not hold yet.
    pub(crate) fn sync_floating(
        &mut self,
        host: &mut dyn EngineHost,
        (node, wanted): (NodeKey, &Paragraph),
        commits: &mut Vec<Commit>,
    ) -> Result<Vec<String>, CollabError> {
        let elements = host.source().paragraph_elements(node)?;
        let engine = paragraph_of(host.source(), &elements, &self.reading());
        let id = wanted.id.as_deref().unwrap_or_default();
        let (held, wanted) = (&engine.properties, &wanted.properties);
        let mut edits = Vec::new();
        let mut kept = Vec::new();
        for FloatingObject { drawing, .. } in elements.floating {
            let key = self
                .floating
                .get(&drawing)
                .map(|id| format!("{FLOATING_KEY}{id}"));
            let parts = key.as_ref().and_then(|key| {
                let same = [FLOATING_INSERTED, FLOATING_DELETED]
                    .iter()
                    .all(|name| revision(held, key, name) == revision(wanted, key, name));
                let (held, wanted) = (held.get(key)?, wanted.get(key)?);
                changed_parts(held, wanted).filter(|_| same && !kept.contains(key))
            });
            match (parts, key) {
                (Some(parts), Some(key)) => {
                    edits.extend(part_edits(drawing, parts, &self.media));
                    kept.push(key);
                }
                _ => edits.push(Edit::RemoveFloating { object: drawing }),
            }
        }
        if !edits.is_empty() {
            commits.push(host.transact(&edits)?);
        }
        let mut stories = Vec::new();
        for (key, value) in wanted.iter().filter(|(key, _)| is_floating(key)) {
            if kept.contains(key) || self.hidden.holds(key, (id, node)) {
                continue;
            }
            let (keys, markup) = object_parts(value);
            let before = floating_in(host.source(), node)?;
            let mut insert = [Edit::InsertFloating {
                paragraph: node,
                xml: markup.to_owned(),
                files: self.media.files_of(markup),
                inserted: mark_of(revision(wanted, key, FLOATING_INSERTED)),
                deleted: mark_of(revision(wanted, key, FLOATING_DELETED)),
            }];
            self.name_moves(&mut insert);
            commits.push(host.transact(&insert)?);
            let added = floating_in(host.source(), node)?
                .into_iter()
                .find(|object| before.iter().all(|old| old.drawing != object.drawing));
            let added = added.ok_or(CollabError::Diverged)?;
            let id = key.trim_start_matches(FLOATING_KEY).to_owned();
            if let Some(members) = revision(wanted, key, FLOATING_MEMBERS) {
                self.groups.learn(&id, members);
            }
            self.name_drawing(host.source(), added.drawing, id);
            for (id, story) in keys.into_iter().zip(added.stories) {
                self.know(id, story);
                stories.push(id.to_owned());
            }
        }
        Ok(stories)
    }

    /// Shows the shared pictures whose bytes the copy has where the engine's document shows gray
    /// ones in their place, with one transaction, whose commit it gives if there was one.
    pub(crate) fn show_pictures(
        &self,
        host: &mut dyn EngineHost,
    ) -> Result<Option<Commit>, CollabError> {
        let source = host.source();
        let mut edits = Vec::new();
        for drawing in source.picture_holders() {
            let files: Vec<ObjectFile> = source
                .picture_files(drawing)
                .into_iter()
                .filter(|file| file.added)
                .filter_map(|file| {
                    let name = stand_in_name(&source.picture_bytes(&file.part)?)?;
                    let data = self.media.bytes(&name)?;
                    Some(ObjectFile::new(file.id, name.extension, data))
                })
                .collect();
            if !files.is_empty() {
                edits.push(Edit::SetPictureFiles {
                    object: drawing,
                    files,
                });
            }
        }
        if edits.is_empty() {
            return Ok(None);
        }
        host.transact(&edits).map(Some)
    }
}

/// The floating drawings of the paragraph `node` of `source`.
fn floating_in(source: &SourceDocument, node: NodeKey) -> Result<Vec<FloatingObject>, CollabError> {
    Ok(source.paragraph_elements(node)?.floating)
}
