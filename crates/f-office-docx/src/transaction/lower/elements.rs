//! The edits of the source's elements one by one: one child of an element of properties set or
//! removed, the widths of a table's grid set, and an element that stands in the text as one
//! character inserted in a run of its own. They change what the other edits leave as written,
//! so that a copy of the document that shares its edits with other copies can write every
//! property of the file back as another copy wrote it.

use f_office_xml::NodeKey;

use super::super::elements::{is_revision, revisions_within};
use super::super::markup::{body_of, check_unlocked, elements_within, w_child, w_name};
use super::super::stories::box_contents;
use super::super::{
    BlockChange, Edit, EditPosition, EditRange, ObjectFile, PropertyOwner, Refusal, RevisionMark,
};
use super::Work;
use super::moves::is_half;
use super::order::{
    CELL, PARAGRAPH, ROW, ROW_PROPERTIES, RUN, TABLE, TABLE_CHILDREN, TABLE_EXCEPTIONS,
};
use crate::ns::{W, WP};
use crate::text_source::Affinity;

/// The elements of a run that are no element standing in the text as one character: its text,
/// its properties and the text of its deletion.
const NOT_OBJECTS: [&str; 3] = ["t", "rPr", "delText"];

/// The element of properties that an edit of one property element changes, with the order of
/// its children, whether it may be removed when the edit leaves it empty, and the block whose
/// change the edit records.
struct Target {
    properties: NodeKey,
    order: &'static [&'static str],
    removable: bool,
    block: NodeKey,
}

impl Work<'_> {
    /// Makes one edit of elements one by one, and gives the selection after it: none when it
    /// moves no text.
    pub(super) fn elements(&mut self, edit: &Edit) -> Result<Option<EditRange>, Refusal> {
        match edit {
            Edit::SetPropertyElement { owner, name, xml } => {
                self.set_property_element(*owner, name, xml.as_deref(), None)
            }
            Edit::SetPropertyRevision {
                owner,
                name,
                xml,
                mark,
            } => self.set_property_element(*owner, name, Some(xml), Some(mark)),
            Edit::SetGridColumns { table, widths } => {
                self.set_grid_columns(*table, widths).map(|()| None)
            }
            Edit::SetRowGrid {
                row,
                before,
                cells,
                after,
            } => self
                .set_row_grid(*row, (*before, *after), cells)
                .map(|()| None),
            Edit::InsertObject { at, xml, files } => {
                let at = self.positions.map(*at);
                self.insert_object(at, xml, files)
                    .map(|after| Some(EditRange::caret(after)))
            }
            _ => Err(Refusal::NoSuchElement),
        }
    }

    /// Sets the child `name` of the properties of `owner` to `markup`, or removes it for
    /// `None`; a tracked change takes the author and the date of `mark`.
    fn set_property_element(
        &mut self,
        owner: PropertyOwner,
        name: &str,
        markup: Option<&str>,
        mark: Option<&RevisionMark>,
    ) -> Result<Option<EditRange>, Refusal> {
        if let PropertyOwner::Runs(range) = owner {
            let range = self.positions.map_range(range);
            self.each_run(range, |work, properties, _| {
                work.put_property_element(properties, RUN, name, (markup, mark))
            })?;
            return Ok(Some(range));
        }
        if owner == PropertyOwner::Body {
            return self.set_last_section(name, (markup, mark)).map(|()| None);
        }
        let target = self.property_target(owner, name)?;
        self.put_property_element(target.properties, target.order, name, (markup, mark))?;
        if target.removable {
            self.remove_if_empty(target.properties)?;
        }
        if let PropertyOwner::Mark(paragraph) = owner {
            self.remove_empty_paragraph_properties(paragraph)?;
        }
        self.changes
            .record(BlockChange::Changed { node: target.block });
        Ok(None)
    }

    /// Sets the properties of the last section, the child `name` of the body, to `markup`, or
    /// removes them for `None`.
    fn set_last_section(
        &mut self,
        name: &str,
        markup: (Option<&str>, Option<&RevisionMark>),
    ) -> Result<(), Refusal> {
        let body = body_of(&self.part).ok_or(Refusal::NoSuchElement)?;
        if !self.names_child(body, name, "sectPr")? {
            return Err(Refusal::InvalidValue);
        }
        self.put_property_element(body, &["sectPr"], name, markup)?;
        let node = w_child(&self.part, body, "sectPr").unwrap_or(body);
        self.changes.record(BlockChange::Changed { node });
        Ok(())
    }

    /// The properties that an edit of the child `name` of the properties of `owner` changes,
    /// made when missing.
    fn property_target(&mut self, owner: PropertyOwner, name: &str) -> Result<Target, Refusal> {
        let target = match owner {
            PropertyOwner::Runs(_) | PropertyOwner::Body => return Err(Refusal::NoSuchElement),
            PropertyOwner::Mark(paragraph) => {
                self.text_map(paragraph)?;
                check_unlocked(&self.part, paragraph)?;
                Target {
                    properties: self.mark_properties(paragraph)?,
                    order: RUN,
                    removable: true,
                    block: paragraph,
                }
            }
            PropertyOwner::Paragraph(paragraph) => {
                self.text_map(paragraph)?;
                check_unlocked(&self.part, paragraph)?;
                let properties = self.paragraph_properties(paragraph)?;
                if self.names_child(properties, name, "rPr")? {
                    return Err(Refusal::InvalidValue);
                }
                Target {
                    properties,
                    order: PARAGRAPH,
                    removable: true,
                    block: paragraph,
                }
            }
            PropertyOwner::Cell(node) => {
                let cell = self.ancestor(node, "tc").ok_or(Refusal::NoSuchElement)?;
                let table = self.ancestor(cell, "tbl").ok_or(Refusal::NoSuchElement)?;
                check_unlocked(&self.part, cell)?;
                Target {
                    properties: self.cell_properties(cell)?,
                    order: CELL,
                    removable: true,
                    block: table,
                }
            }
            PropertyOwner::Row(node) => {
                let row = self.ancestor(node, "tr").ok_or(Refusal::NoSuchElement)?;
                let table = self.ancestor(row, "tbl").ok_or(Refusal::NoSuchElement)?;
                check_unlocked(&self.part, row)?;
                Target {
                    properties: self.row_properties(row)?,
                    order: ROW_PROPERTIES,
                    removable: true,
                    block: table,
                }
            }
            PropertyOwner::RowExceptions(node) => {
                let row = self.ancestor(node, "tr").ok_or(Refusal::NoSuchElement)?;
                let table = self.ancestor(row, "tbl").ok_or(Refusal::NoSuchElement)?;
                check_unlocked(&self.part, row)?;
                Target {
                    properties: self.ensure_child(row, ROW, "tblPrEx")?,
                    order: TABLE_EXCEPTIONS,
                    removable: true,
                    block: table,
                }
            }
            PropertyOwner::Table(node) => {
                let table = self.ancestor(node, "tbl").ok_or(Refusal::NoSuchElement)?;
                check_unlocked(&self.part, table)?;
                Target {
                    properties: self.ensure_child(table, TABLE_CHILDREN, "tblPr")?,
                    order: TABLE,
                    removable: false,
                    block: table,
                }
            }
        };
        Ok(target)
    }

    /// Whether the qualified name `name`, read at `at`, names the WordprocessingML element
    /// `w:{local}`.
    fn names_child(&self, at: NodeKey, name: &str, local: &str) -> Result<bool, Refusal> {
        let (namespace, own) = self.resolve_name(at, name)?;
        Ok(namespace == W && own == local)
    }

    /// The namespace and the local name of the qualified name `name`, read at `at`.
    fn resolve_name<'n>(&self, at: NodeKey, name: &'n str) -> Result<(String, &'n str), Refusal> {
        let (prefix, local) = name.split_once(':').ok_or(Refusal::InvalidValue)?;
        if local.is_empty() || local.contains(':') {
            return Err(Refusal::InvalidValue);
        }
        let namespace = self
            .part
            .prefix_namespace(at, prefix)
            .ok_or(Refusal::InvalidValue)?;
        Ok((namespace.to_owned(), local))
    }

    /// Puts the element `markup` in place of the child `name` of `parent`, or at its place in
    /// `order` when `parent` has none, or removes that child for `None`. An element of another
    /// namespace than WordprocessingML goes before the record of earlier properties, the last
    /// name of `order`, or at the end. Each tracked change that the element is or holds takes
    /// the next annotation number, and one that it is the author and the date of `mark`.
    fn put_property_element(
        &mut self,
        parent: NodeKey,
        order: &[&str],
        name: &str,
        (markup, mark): (Option<&str>, Option<&RevisionMark>),
    ) -> Result<(), Refusal> {
        let (namespace, local) = self.resolve_name(parent, name)?;
        let own = self
            .part
            .children(parent)
            .position(|child| self.part.is(child, &namespace, local));
        let held = own.and_then(|index| self.part.child(parent, index));
        self.half_moves.frees |= held.is_some_and(|held| is_half(&self.part, held));
        let Some(markup) = markup else {
            if let Some(index) = own {
                self.part.replace_children(parent, index..index + 1, "")?;
            }
            return Ok(());
        };
        let range = match own {
            Some(index) => index..index + 1,
            None if namespace == W => {
                let index = self.ordered_index(parent, order, local);
                index..index
            }
            None => {
                let index = order
                    .last()
                    .and_then(|record| w_child(&self.part, parent, record))
                    .and_then(|record| self.part.children(parent).position(|child| child == record))
                    .unwrap_or_else(|| self.part.child_count(parent));
                index..index
            }
        };
        let keys = self.part.replace_children(parent, range, markup)?;
        match keys.as_slice() {
            [element] if self.part.is(*element, &namespace, local) => {
                self.sign_element(*element, mark)
            }
            _ => Err(Refusal::InvalidValue),
        }
    }

    /// Gives each tracked change that `element` is or holds the next annotation number, and
    /// `element` itself, which then is one, the author and the date of `mark`.
    fn sign_element(
        &mut self,
        element: NodeKey,
        mark: Option<&RevisionMark>,
    ) -> Result<(), Refusal> {
        for change in revisions_within(&self.part, element) {
            self.renumber(change)?;
        }
        let Some(mark) = mark else {
            return Ok(());
        };
        if !is_revision(&self.part, element) {
            return Err(Refusal::InvalidValue);
        }
        if let Some(name) = mark.move_name().filter(|_| is_half(&self.part, element)) {
            self.half_moves.changes.insert(element, name.to_owned());
        }
        self.part
            .set_attribute(element, Some(W), "author", &mark.author)?;
        match &mark.date {
            Some(date) => {
                self.part.set_attribute(element, Some(W), "date", date)?;
            }
            None => {
                self.part.remove_attribute(element, Some(W), "date")?;
            }
        }
        Ok(())
    }

    /// Inserts the element `markup` at `at` in a run of its own, and gives the place after it.
    fn insert_object(
        &mut self,
        at: EditPosition,
        markup: &str,
        files: &[ObjectFile],
    ) -> Result<EditPosition, Refusal> {
        let before = self.text_map(at.paragraph)?.text().len();
        let run = self.insert_own_run(at, &|_| markup.to_owned())?;
        let objects: Vec<NodeKey> = self
            .part
            .children(run)
            .filter(|child| self.part.name(*child).is_some())
            .filter(|child| !self.part.is(*child, W, "rPr"))
            .collect();
        match objects.as_slice() {
            [object]
                if !NOT_OBJECTS
                    .iter()
                    .any(|local| self.part.is(*object, W, local)) => {}
            _ => return Err(Refusal::InvalidValue),
        }
        for object in objects {
            self.fill_shell(object)?;
            self.bring_files(object, files)?;
        }
        let width = self
            .text_map(at.paragraph)?
            .text()
            .len()
            .checked_sub(before)
            .filter(|width| *width > 0)
            .ok_or(Refusal::InvalidValue)?;
        self.text_changed(at.paragraph, at.offset..at.offset, width);
        Ok(EditPosition::new(
            at.paragraph,
            at.offset + width,
            Affinity::Before,
        ))
    }

    /// Gives each drawing of the new object `object` a number that no other drawing has, each text
    /// box that holds nothing an empty paragraph, and a reference to a note without an ID a new
    /// note.
    pub(super) fn fill_shell(&mut self, object: NodeKey) -> Result<(), Refusal> {
        self.numbers.note_drawing();
        let own: Vec<NodeKey> = elements_within(&self.part, object)
            .filter(|node| self.part.is(*node, WP, "docPr"))
            .collect();
        for node in own {
            let held = self.part.attribute(node, None, "id");
            let held: Option<u64> = held.and_then(|id| id.trim().parse().ok());
            let id = self.numbers.bring_drawing(held);
            if id != held {
                let id = id.ok_or(Refusal::NoFreeNumber)?.to_string();
                self.part.set_attribute(node, None, "id", &id)?;
            }
        }
        for content in box_contents(&self.part, object) {
            if self.part.child_count(content) == 0 {
                let markup = format!("<{}/>", w_name(&self.part, content, "p")?);
                self.part.replace_children(content, 0..0, &markup)?;
            }
        }
        self.make_referenced_note(object)
    }
}
