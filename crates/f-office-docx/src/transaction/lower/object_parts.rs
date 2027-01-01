//! The edits with which a copy of a document takes a drawing from another copy: a floating
//! drawing put into a paragraph or taken out, one part of a drawing given the value that it has
//! there, and the files of the pictures that the markup names.

use f_office_xml::{NodeKey, ResolvedAttribute};

use super::super::markup::{elements_within, index_in_parent, w_name};
use super::super::object_files::file_attribute;
use super::super::object_markup::piece_of;
use super::super::objects::{ObjectFile, ObjectParts, child, replace_keeping_drawings};
use super::super::{BlockChange, Edit, ObjectPart, Refusal, RevisionMark};
use super::{Work, first_key};
use crate::ns::{A, R, WP, WP14};

/// The attributes of an anchor that are values of a part of their own.
const OWN_ATTRIBUTES: [&str; 2] = ["simplePos", "relativeHeight"];

/// The elements of a size relative to an area of the page.
const RELATIVE_SIZES: [&str; 2] = ["sizeRelH", "sizeRelV"];

/// Whether `attribute` has no prefix and declares no namespace.
fn is_plain(attribute: &ResolvedAttribute<'_>) -> bool {
    attribute.name.prefix.is_none() && attribute.name.local != "xmlns"
}

impl Work<'_> {
    /// Makes one edit of a drawing as another copy of the document has it.
    pub(super) fn shared_object(&mut self, edit: &Edit) -> Result<(), Refusal> {
        match edit {
            Edit::InsertFloating {
                paragraph,
                xml,
                files,
                inserted,
                deleted,
            } => self.insert_floating(
                *paragraph,
                (xml, files),
                (inserted.as_ref(), deleted.as_ref()),
            ),
            Edit::RemoveFloating { object } => self.remove_floating(*object),
            Edit::SetPictureFiles { object, files } => {
                self.bring_files(*object, files)?;
                self.object_changed(*object)
            }
            Edit::SetObjectPart {
                object,
                part,
                value,
                files,
            } => self.set_object_part(*object, *part, (value, files)),
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// Puts the floating drawing `markup` at the start of the paragraph `paragraph`, as content
    /// of the tracked changes `inserted` and `deleted`.
    fn insert_floating(
        &mut self,
        paragraph: NodeKey,
        (markup, files): (&str, &[ObjectFile]),
        marks: (Option<&RevisionMark>, Option<&RevisionMark>),
    ) -> Result<(), Refusal> {
        let before = self.text_map(paragraph)?.text().len();
        let index = self.properties_count(paragraph);
        let name = w_name(&self.part, paragraph, "r")?;
        let run = format!("<{name}>{markup}</{name}>");
        let keys = self.part.replace_children(paragraph, index..index, &run)?;
        let run = first_key(&keys)?;
        let object = self.part.children(run).next();
        let object = object.filter(|_| self.part.child_count(run) == 1);
        let object = object.ok_or(Refusal::InvalidValue)?;
        if !elements_within(&self.part, object).any(|node| self.part.is(node, WP, "anchor")) {
            return Err(Refusal::InvalidValue);
        }
        self.fill_shell(object)?;
        self.bring_files(object, files)?;
        self.mark_stretch(&[run], marks.0, marks.1)?;
        // A floating drawing takes no place in the text.
        if self.text_map(paragraph)?.text().len() != before {
            return Err(Refusal::InvalidValue);
        }
        self.changes
            .record(BlockChange::Changed { node: paragraph });
        Ok(())
    }

    /// Takes the floating drawing `object` out, whatever tracked change holds it.
    fn remove_floating(&mut self, object: NodeKey) -> Result<(), Refusal> {
        let parts = ObjectParts::of(&self.part, object).ok_or(Refusal::NoSuchElement)?;
        if !parts.anchored {
            return Err(Refusal::InvalidValue);
        }
        self.object_changed(object)?;
        self.release_picture(parts);
        let unit = self.object_unit(object);
        let outer = self.part.parent(unit).ok_or(Refusal::NotEditable)?;
        self.remove(unit)?;
        self.remove_emptied(vec![outer])
    }

    /// Gives the elements of `object` that name one of `files` the ID of a relationship of the
    /// part at work to that file, which the package takes when it lacks it: of one that an edit
    /// added, so that the drawing tells a file that came with an edit from one that the package had,
    /// also when the two hold the same bytes.
    pub(super) fn bring_files(
        &mut self,
        object: NodeKey,
        files: &[ObjectFile],
    ) -> Result<(), Refusal> {
        if files.is_empty() {
            return Ok(());
        }
        let named: Vec<((NodeKey, &str), String)> = elements_within(&self.part, object)
            .filter_map(|node| {
                let attribute = file_attribute(&self.part, node)?;
                let id = self.part.attribute(node, Some(R), attribute)?;
                Some(((node, attribute), id.to_owned()))
            })
            .collect();
        for ((node, attribute), id) in named {
            let Some(file) = files.iter().find(|file| file.id == id) else {
                continue;
            };
            let relationship = self.picture_relationship(&file.data, &file.extension, true)?;
            self.parts.release_relationship(&id);
            self.part
                .set_attribute(node, Some(R), attribute, &relationship)?;
        }
        Ok(())
    }

    /// Puts `markup` in place of the element `node`, whose text it writes again
    /// ([`replace_keeping_drawings`]).
    pub(super) fn write_again(&mut self, node: NodeKey, markup: &str) -> Result<(), Refusal> {
        let parent = self.part.parent(node).ok_or(Refusal::NotEditable)?;
        let index = index_in_parent(&self.part, node).ok_or(Refusal::NotEditable)?;
        replace_keeping_drawings(&mut self.part, parent, index..index + 1, markup)?;
        Ok(())
    }

    /// The child of `parent` with the name `name` and its index among the children.
    fn child_at(&self, parent: NodeKey, name: (&str, &str)) -> Result<(NodeKey, usize), Refusal> {
        let node = child(&self.part, parent, name).ok_or(Refusal::NoSuchElement)?;
        let index = index_in_parent(&self.part, node).ok_or(Refusal::NoSuchElement)?;
        Ok((node, index))
    }

    /// Puts `markup` in place of the child of `parent` with the name `name`, or right after the
    /// child `after` when `parent` has none.
    fn put_after(
        &mut self,
        parent: NodeKey,
        (name, after): ((&str, &str), (&str, &str)),
        markup: &str,
    ) -> Result<(), Refusal> {
        if let Some(old) = child(&self.part, parent, name) {
            self.remove(old)?;
        }
        if !markup.is_empty() {
            let at = self.child_at(parent, after)?.1 + 1;
            self.part.replace_children(parent, at..at, markup)?;
        }
        Ok(())
    }

    /// Sets the attribute `local` of `node` to `value`, as markup holds it, or removes it for an
    /// empty one.
    fn put_attribute(&mut self, node: NodeKey, local: &str, value: &str) -> Result<(), Refusal> {
        if value.is_empty() {
            self.part.remove_attribute(node, None, local)?;
            return Ok(());
        }
        let quoted = value.replace('"', "&quot;");
        let read = self.attributes_of(node, &format!(r#" {local}="{quoted}""#))?;
        for (name, value) in read {
            self.part.set_attribute(node, None, &name, &value)?;
        }
        Ok(())
    }

    /// The attributes without a prefix that `markup`, which stands in a start tag, gives, with
    /// their values as a reader reads them beside the children of `parent`.
    fn attributes_of(
        &mut self,
        parent: NodeKey,
        markup: &str,
    ) -> Result<Vec<(String, String)>, Refusal> {
        let end = self.part.child_count(parent);
        let keys = self
            .part
            .replace_children(parent, end..end, &format!("<x{markup}/>"))?;
        let node = first_key(&keys)?;
        let read = self
            .part
            .attributes(node)
            .into_iter()
            .filter(is_plain)
            .map(|attribute| (attribute.name.local.to_owned(), attribute.value.to_string()))
            .collect();
        self.part
            .replace_children(parent, end..end + keys.len(), "")?;
        Ok(read)
    }

    /// Gives the drawing `object` the value `value` of the part `part`, whose pictures are
    /// `files`.
    fn set_object_part(
        &mut self,
        object: NodeKey,
        part: ObjectPart,
        (value, files): (&str, &[ObjectFile]),
    ) -> Result<(), Refusal> {
        let parts = ObjectParts::of(&self.part, object).ok_or(Refusal::NoSuchElement)?;
        let holder = parts.holder;
        match part {
            ObjectPart::Size => self.put_size(parts, value)?,
            ObjectPart::Reach => {
                self.put_after(holder, ((WP, "effectExtent"), (WP, "extent")), value)?;
            }
            ObjectPart::Turn => {
                let transform = parts.transform(&self.part).ok_or(Refusal::NoSuchElement)?;
                self.put_attribute(transform, "rot", value)?;
            }
            ObjectPart::Crop => {
                let fill = parts.fill(&self.part).ok_or(Refusal::NoSuchElement)?;
                self.put_after(fill, ((A, "srcRect"), (A, "blip")), value)?;
            }
            ObjectPart::Description => {
                let own = self.child_at(holder, (WP, "docPr"))?.0;
                self.put_attribute(own, "descr", value)?;
            }
            ObjectPart::Ratio => {
                self.put_after(holder, ((WP, "cNvGraphicFramePr"), (WP, "docPr")), value)?;
            }
            ObjectPart::Look => {
                let shape = parts.shape.ok_or(Refusal::NoSuchElement)?;
                child(&self.part, shape, (A, "xfrm")).ok_or(Refusal::NoSuchElement)?;
                self.put_look(shape, value)?;
            }
            ObjectPart::Order => self.put_attribute(holder, "relativeHeight", value)?,
            ObjectPart::Place => {
                self.put_attribute(holder, "simplePos", piece_of(value, 0))?;
                let end = self.child_at(holder, (WP, "extent"))?.1;
                self.part
                    .replace_children(holder, 0..end, piece_of(value, 1))?;
            }
            ObjectPart::Wrap => self.put_wrap(holder, value)?,
            ObjectPart::Picture => {
                let fill = parts.fill(&self.part).ok_or(Refusal::NoSuchElement)?;
                self.release_picture(parts);
                let at = self.child_at(fill, (A, "blip"))?.1;
                self.part.replace_children(fill, at..at + 1, value)?;
                self.child_at(fill, (A, "blip"))?;
                self.bring_files(fill, files)?;
            }
        }
        // A value of another form than the part's leaves a drawing that does not read.
        ObjectParts::of(&self.part, object).ok_or(Refusal::InvalidValue)?;
        self.object_changed(object)
    }

    /// Gives the drawing of `parts` the size `value`.
    fn put_size(&mut self, parts: ObjectParts, value: &str) -> Result<(), Refusal> {
        let holder = parts.holder;
        let at = self.child_at(holder, (WP, "extent"))?.1;
        self.part
            .replace_children(holder, at..at + 1, piece_of(value, 0))?;
        self.child_at(holder, (WP, "extent"))?;
        let own = piece_of(value, 1);
        if let Some(transform) = parts.transform(&self.part).filter(|_| !own.is_empty()) {
            let at = self.child_at(transform, (A, "ext"))?.1;
            self.part.replace_children(transform, at..at + 1, own)?;
            self.child_at(transform, (A, "ext"))?;
        }
        for local in RELATIVE_SIZES {
            if let Some(old) = child(&self.part, holder, (WP14, local)) {
                self.remove(old)?;
            }
        }
        let end = self.part.child_count(holder);
        self.part
            .replace_children(holder, end..end, piece_of(value, 2))?;
        Ok(())
    }

    /// Lets the text flow around the holder `holder` of a drawing as `value` says.
    fn put_wrap(&mut self, holder: NodeKey, value: &str) -> Result<(), Refusal> {
        let wanted = self.attributes_of(holder, piece_of(value, 0))?;
        let held: Vec<String> = self
            .part
            .attributes(holder)
            .into_iter()
            .filter(is_plain)
            .map(|attribute| attribute.name.local.to_owned())
            .filter(|local| !OWN_ATTRIBUTES.contains(&local.as_str()))
            .collect();
        for local in held {
            if !wanted.iter().any(|(name, _)| *name == local) {
                self.part.remove_attribute(holder, None, &local)?;
            }
        }
        for (local, value) in &wanted {
            self.part.set_attribute(holder, None, local, value)?;
        }
        let before = match child(&self.part, holder, (WP, "effectExtent")) {
            Some(reach) => index_in_parent(&self.part, reach).ok_or(Refusal::NoSuchElement)?,
            None => self.child_at(holder, (WP, "extent"))?.1,
        };
        let end = self.child_at(holder, (WP, "docPr"))?.1;
        self.part
            .replace_children(holder, before + 1..end, piece_of(value, 1))?;
        Ok(())
    }
}
