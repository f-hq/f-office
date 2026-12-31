//! The parts of a document's source beside its main part (**Source parts**): the relationships
//! of the main part, the content types part, and the parts that the edits read and change, such
//! as the numbering, the styles and the pictures. They are the main part's view of the staged
//! package that holds them ([`StagedPackage`]). A version of the source keeps its parts as it
//! keeps its main part: a copy costs a few references, and the versions share every part that
//! neither changed, so that an undo makes the parts of an earlier version current again as they
//! were.

use std::collections::BTreeSet;
use std::sync::Arc;

use f_office_opc::Package;
use f_office_xml::{Limits, XmlPart};

use super::staged::{StagedPackage, StagedPartChange};
use super::{EditDefinitions, Refusal};
use crate::part_names::key;

/// The parts of a document's source beside its main part, in one version.
#[derive(Clone, Debug)]
pub(crate) struct SourceParts {
    /// The name of the main part, whose relationships and folder the parts are found by.
    main: String,
    /// The name of the part that holds the story at work, whose relationships its hyperlinks and
    /// pictures name; none for a story of the main part.
    story: Option<String>,
    /// The parts that the edits read, changed, added and removed.
    staged: StagedPackage,
    /// The IDs of the relationships that an edit stopped naming in one place, such as the
    /// relationship of a removed hyperlink's address, each after the name of the part whose
    /// relationship it is. The relationships part keeps them, and the parts as written leave out
    /// each that no attribute of its part names.
    released: Arc<BTreeSet<(String, String)>>,
}

/// A part of a document's source that its edits changed or added, with its new bytes
/// (**Changed part**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangedPart {
    /// The part's name, without a leading `/`.
    pub name: String,
    /// The part's bytes.
    pub bytes: Arc<[u8]>,
    /// Whether the package as read lacked the part.
    pub added: bool,
}

impl SourceParts {
    /// The parts of the source whose main part is `main`, read within `limits`, before any
    /// part is added.
    pub(crate) fn new(main: &str, limits: Limits) -> Self {
        Self {
            main: main.trim_start_matches('/').to_owned(),
            story: None,
            staged: StagedPackage::new(limits),
            released: Arc::new(BTreeSet::new()),
        }
    }

    /// The parts of a package whose parts have the names `names`, which new parts do not take.
    pub(crate) fn with_names<'n>(mut self, names: impl IntoIterator<Item = &'n str>) -> Self {
        self.staged = self.staged.with_names(names);
        self
    }

    /// The parts with the relationship types that start with `types`, as the package's own
    /// relationship to its main part names them: of the strict conformance when they start
    /// with its URI.
    pub(crate) fn with_types(mut self, types: &str) -> Self {
        self.staged = self.staged.with_types(types);
        self
    }

    /// The URI of the namespace `namespace` of the transitional conformance as the package
    /// writes it: the strict one when the package is of the strict conformance.
    pub(crate) fn namespace(&self, namespace: &'static str) -> &'static str {
        self.staged.namespace(namespace)
    }

    /// The parts, which read the files of pictures from `package` when an edit needs them.
    pub(crate) fn with_package(mut self, package: &Package) -> Self {
        self.staged = self.staged.with_package(package);
        self
    }

    /// The bytes of the part `name`, also of one that no edit read, such as the file of a
    /// picture.
    pub(crate) fn file(&self, name: &str) -> Option<Arc<[u8]>> {
        self.staged.file(name)
    }

    /// Whether an edit added the part `name`.
    pub(crate) fn is_added(&self, name: &str) -> bool {
        self.staged.is_added(name)
    }

    /// The name of a file of a picture with the bytes `bytes`, if the package holds one.
    pub(super) fn media_of(&self, bytes: &[u8]) -> Option<String> {
        self.staged.media_of(bytes)
    }

    /// The ID of a relationship of the part that holds the story at work to the picture `name`: of
    /// one that an edit added when `added`.
    pub(super) fn story_picture_id(&self, name: &str, added: bool) -> Option<String> {
        let held = self
            .staged
            .relationships_by_types(self.story_part(), &["/image"]);
        let found = held.into_iter().find(|(id, target)| {
            key(target) == key(name)
                && !(added && self.staged.had_relationship(self.story_part(), id))
        });
        found.map(|(id, _)| id)
    }

    /// The internal target of the relationship `id` of the part `owner`.
    pub(crate) fn target_of(&self, owner: &str, id: &str) -> Option<String> {
        let (_, target, external) = self.staged.relationship(owner, id)?;
        (!external).then_some(target)
    }

    /// Reads the part `name` from `package`, clean, when the parts do not hold it yet.
    pub(crate) fn read_from(&mut self, package: &Package, name: &str) {
        self.staged.read_from(package, name);
    }

    /// The XML parts of the source beside its main part.
    pub(crate) fn xml_parts(&self) -> impl Iterator<Item = &XmlPart> {
        self.staged.xml_parts()
    }

    /// What the edits take from the current version of the main part's styles part: none when
    /// the source has no styles part or its bytes do not read.
    pub(crate) fn definitions(&self) -> EditDefinitions {
        let Some(name) = self.part_by_type(crate::ns::REL_STYLES) else {
            return EditDefinitions::default();
        };
        self.xml(&name)
            .and_then(|part| {
                f_office_xml::Document::parse_with_aliases(
                    &part.to_bytes(),
                    self.limits(),
                    crate::ns::STRICT_ALIASES,
                )
                .ok()
            })
            .map_or_else(EditDefinitions::default, |styles| {
                super::styles::read(&styles, &name)
            })
    }

    /// The name of the main part, without a leading `/`.
    pub(crate) fn main(&self) -> &str {
        &self.main
    }

    /// The XML reader limits used for the parts of this source.
    pub(crate) const fn limits(&self) -> &Limits {
        self.staged.limits()
    }

    /// Whether the source holds the part `name`: as one of its parts, or as a part of the
    /// package that it did not read.
    pub(crate) fn holds(&self, name: &str) -> bool {
        self.staged.holds(name)
    }

    /// The XML part `name`, to read: it stays clean.
    pub(crate) fn xml(&self, name: &str) -> Option<&XmlPart> {
        self.staged.xml(name)
    }

    /// The XML part `name`, to change: the part counts as changed from now on.
    pub(crate) fn xml_mut(&mut self, name: &str) -> Option<&mut XmlPart> {
        self.staged.xml_mut(name)
    }

    /// The XML part of the number `number`; none for the number of the main part.
    pub(crate) fn xml_numbered(&self, number: u32) -> Option<&XmlPart> {
        self.staged.numbered(number).map(|(_, part)| part)
    }

    /// The name of the XML part of the number `number`.
    pub(crate) fn name_numbered(&self, number: u32) -> Option<&str> {
        self.staged.numbered(number).map(|(name, _)| name)
    }

    /// The names of the parts that the main part's relationships whose types end in `suffix`
    /// name, each once.
    pub(crate) fn parts_by_type(&self, suffix: &str) -> Vec<String> {
        self.staged.parts_by_types(&self.main, &[suffix])
    }

    /// The headers and the footers that edits added, each as the ID of the main part's
    /// relationship to it and its name.
    pub(super) fn made_margins(&self) -> Vec<(String, String)> {
        let mut made = self
            .staged
            .relationships_by_types(&self.main, &["/header", "/footer"]);
        made.retain(|(_, name)| self.staged.is_added(name));
        made
    }

    /// Whether the main part names a part of footnotes or of endnotes.
    pub(super) fn has_notes(&self) -> bool {
        let kinds = [crate::ns::REL_FOOTNOTES, crate::ns::REL_ENDNOTES];
        !self.staged.parts_by_types(&self.main, &kinds).is_empty()
    }

    /// Whether an edit added a header or a footer.
    pub(super) fn adds_margins(&self) -> bool {
        self.staged.adds_part_like(&["header", "footer"])
    }

    /// Removes the part `name` that an edit added and that the main part alone names.
    ///
    /// # Errors
    ///
    /// As [`StagedPackage::remove_added`].
    pub(super) fn remove_added(&mut self, name: &str) -> Result<(), Refusal> {
        self.staged.remove_added(&self.main, name)
    }

    /// Adds the new XML part `name` with the markup `xml`, and gives it to change.
    ///
    /// # Errors
    ///
    /// Returns the error of the XML reader for markup that does not read.
    pub(crate) fn add_xml(&mut self, name: &str, xml: &str) -> Result<&mut XmlPart, Refusal> {
        self.staged.add_xml(name, xml)
    }

    /// Adds the new part `name` of the bytes `bytes`.
    pub(crate) fn add_bytes(&mut self, name: &str, bytes: Arc<[u8]>) {
        self.staged.add_bytes(name, bytes);
    }

    /// The staged package of the source, and the name of its main document part.
    pub(crate) fn staged(&self) -> (&StagedPackage, &str) {
        (&self.staged, &self.main)
    }

    /// The staged package of the source, to change, and the name of its main document part.
    pub(crate) fn staged_mut(&mut self) -> (&mut StagedPackage, &str) {
        (&mut self.staged, &self.main)
    }

    /// The names of the parts that the edits changed or added since the last call, in order,
    /// which it forgets.
    pub(crate) fn take_touched(&mut self) -> Vec<String> {
        self.staged.take_touched()
    }

    /// The parts that the edits changed or added, with their bytes, in the order of their
    /// names.
    pub(crate) fn changed(&self) -> Vec<ChangedPart> {
        self.staged
            .changes()
            .iter()
            .filter_map(StagedPartChange::changed_part)
            .collect()
    }

    /// The bytes of the parts that this version adds and `earlier` does not hold, such as new
    /// pictures: what the history keeps for this version beside its XML.
    pub(crate) fn added_bytes(&self, earlier: &Self) -> usize {
        self.staged.added_bytes(&earlier.staged)
    }

    /// The name of the relationships part of the main part.
    pub(crate) fn relationships_name(&self) -> String {
        f_office_opc::relationships_part(&self.main)
    }

    /// Makes the story at work one of the part `part`, or of the main part for none.
    pub(super) fn set_story_part(&mut self, part: Option<String>) {
        self.story = part;
    }

    /// The name of the part that holds the story at work.
    pub(super) fn story_part(&self) -> &str {
        self.story.as_deref().unwrap_or(&self.main)
    }

    /// The relationship `id` of the main part: its type URI, its target (resolved relative to
    /// the main part when internal, or verbatim when external), and whether it is external.
    pub(crate) fn relationship(&self, id: &str) -> Option<(String, String, bool)> {
        self.staged.relationship(&self.main, id)
    }

    /// The relationship `id` of the part that holds the story at work, as
    /// [`Self::relationship`] gives one of the main part.
    pub(super) fn story_relationship(&self, id: &str) -> Option<(String, String, bool)> {
        self.staged.relationship(self.story_part(), id)
    }

    /// The name of the numbering part, which the main part's first numbering relationship
    /// names.
    pub(crate) fn numbering_name(&self) -> Option<String> {
        self.part_by_type(crate::ns::REL_NUMBERING)
    }

    /// The name of the part that the first relationship of the main part whose type ends in
    /// `suffix` names, such as `/numbering`.
    pub(crate) fn part_by_type(&self, suffix: &str) -> Option<String> {
        self.staged.part_by_type(&self.main, suffix)
    }

    /// Adds a relationship of the main part of the type `kind` (the last segment of its URI,
    /// such as `hyperlink`) to `target`, a part's name, or an outside address when `external`,
    /// and gives its ID: `rId` with the first number above those of the IDs of that form.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::Xml`] when the relationships part does not take the relationship.
    pub(crate) fn add_relationship(
        &mut self,
        kind: &str,
        target: &str,
        external: bool,
    ) -> Result<String, Refusal> {
        self.staged
            .add_relationship(&self.main, (kind, target), external)
    }

    /// Adds a relationship of the part that holds the story at work, as
    /// [`Self::add_relationship`] adds one of the main part.
    ///
    /// # Errors
    ///
    /// As [`Self::add_relationship`].
    pub(super) fn add_story_relationship(
        &mut self,
        kind: &str,
        target: &str,
        external: bool,
    ) -> Result<String, Refusal> {
        let source = self.story_part().to_owned();
        self.staged
            .add_relationship(&source, (kind, target), external)
    }

    /// Records that an edit stopped naming the relationship `id` of the part that holds the
    /// story at work in one place. The relationships part keeps it, so that no new relationship
    /// takes its ID, and the parts as written leave it out when no attribute of its part names
    /// it ([`Self::written`]).
    pub(crate) fn release_relationship(&mut self, id: &str) {
        let source = self.story_part().to_owned();
        Arc::make_mut(&mut self.released).insert((source, id.to_owned()));
    }

    /// The changes of the parts that the edits changed, added or removed, but each
    /// relationships part without the released relationships of its part whose IDs are not among
    /// those that `named` gives: the IDs that the attributes of the part of a name hold. It is
    /// called only for a part of which an edit released one.
    pub(crate) fn written(
        &self,
        named: impl Fn(&str) -> BTreeSet<String>,
    ) -> Vec<StagedPartChange> {
        let mut changes = self.staged.changes();
        let sources: BTreeSet<&str> = self
            .released
            .iter()
            .map(|(source, _)| source.as_str())
            .collect();
        for source in sources {
            let named = named(source);
            let unused: BTreeSet<&str> = self
                .released
                .iter()
                .filter(|(from, id)| from == source && !named.contains(id))
                .map(|(_, id)| id.as_str())
                .collect();
            let Some(relationships) = self
                .staged
                .without_relationships(&f_office_opc::relationships_part(source), &unused)
            else {
                continue;
            };
            let written = key(relationships.name());
            changes.retain(|change| key(change.name()) != written);
            let at = changes.partition_point(|change| key(change.name()) < written);
            changes.insert(at, relationships);
        }
        changes
    }

    /// Gives the extension `extension` the content type `content_type` in the content types
    /// part, when no `Default` gives it one.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::NoSuchPart`] when the source holds no content types part, and
    /// [`Refusal::Xml`] when the part refuses the change.
    pub(crate) fn ensure_default(
        &mut self,
        extension: &str,
        content_type: &str,
    ) -> Result<(), Refusal> {
        self.staged.ensure_default(extension, content_type)
    }

    /// Gives the part `name` the content type `content_type` by an `Override` of the content
    /// types part, when none gives it one.
    ///
    /// # Errors
    ///
    /// As [`Self::ensure_default`].
    pub(crate) fn ensure_override(
        &mut self,
        name: &str,
        content_type: &str,
    ) -> Result<(), Refusal> {
        self.staged.ensure_override(name, content_type)
    }

    /// A free name for a new part in the folder `folder` of the form `<stem><number>.<extension>`,
    /// with the first number from 1 that no part of the source has.
    pub(crate) fn free_name(&self, folder: &str, stem: &str, extension: &str) -> String {
        self.staged.free_name(folder, stem, extension)
    }
}
