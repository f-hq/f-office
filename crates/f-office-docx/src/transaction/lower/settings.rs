//! The switch of tracked changes in a document's settings part (`w:trackRevisions`, ECMA-376
//! Part 1, 17.15.1.89): whether Word records the edits of the document as tracked changes, and
//! the switch turned on and off.

use f_office_xml::{NodeKey, XmlPart, escaped};

use super::super::{Refusal, SourceParts};
use super::Work;
use crate::kinds;
use crate::ns::{REL_SETTINGS, W};
use crate::on_off::on_unless_off;
use crate::transaction::stories::tells_even_pages;

/// The elements of the settings (`CT_Settings`) up to the settings of the notes, in the order of
/// the schema of the transitional conformance.
const ORDER: [&str; 80] = [
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
    "trackRevisions",
    "doNotTrackMoves",
    "doNotTrackFormatting",
    "documentProtection",
    "autoFormatOverride",
    "styleLockTheme",
    "styleLockQFSet",
    "defaultTabStop",
    "autoHyphenation",
    "consecutiveHyphenLimit",
    "hyphenationZone",
    "doNotHyphenateCaps",
    "showEnvelope",
    "summaryLength",
    "clickAndTypeStyle",
    "defaultTableStyle",
    "evenAndOddHeaders",
    "bookFoldRevPrinting",
    "bookFoldPrinting",
    "bookFoldPrintingSheets",
    "drawingGridHorizontalSpacing",
    "drawingGridVerticalSpacing",
    "displayHorizontalDrawingGridEvery",
    "displayVerticalDrawingGridEvery",
    "doNotUseMarginsForDrawingGridOrigin",
    "drawingGridHorizontalOrigin",
    "drawingGridVerticalOrigin",
    "doNotShadeFormData",
    "noPunctuationKerning",
    "characterSpacingControl",
    "printTwoOnOne",
    "strictFirstAndLastChars",
    "noLineBreaksAfter",
    "noLineBreaksBefore",
    "savePreviewPicture",
    "doNotValidateAgainstSchema",
    "saveInvalidXml",
    "ignoreMixedContent",
    "alwaysShowPlaceholderText",
    "doNotDemarcateInvalidXml",
    "saveXmlDataOnly",
    "useXSLTWhenSaving",
    "saveThroughXslt",
    "showXMLTags",
    "alwaysMergeEmptyNamespace",
    "updateFields",
    "hdrShapeDefaults",
    "footnotePr",
    "endnotePr",
];

/// The index among the children of `root` where the setting `local` goes: after the last setting
/// that comes before it in [`ORDER`].
fn place_of(part: &XmlPart, root: NodeKey, local: &str) -> usize {
    let before = ORDER.iter().take_while(|known| **known != local);
    let names: Vec<&str> = before.copied().collect();
    part.children(root)
        .enumerate()
        .filter(|(_, child)| names.iter().any(|name| part.is(*child, W, name)))
        .last()
        .map_or(0, |(index, _)| index + 1)
}

/// The switch element of the settings part `part` and its index among the settings, if the
/// part holds one.
fn switch(part: &XmlPart) -> Option<(usize, NodeKey)> {
    let root = part.root_element().ok()?;
    part.children(root)
        .enumerate()
        .find(|(_, child)| part.is(*child, W, "trackRevisions"))
}

/// Whether the settings part `part` turns tracked changes on: it holds the switch, and the
/// switch's value does not turn it off, which `0`, `false` and `off` do (`ST_OnOff`).
pub(crate) fn tracks_revisions(part: &XmlPart) -> bool {
    switch(part).is_some_and(|(_, node)| on_unless_off(part.attribute(node, Some(W), "val")))
}

/// Turns tracked changes on in the settings part `part`, as the element `<w:trackRevisions/>`
/// in its place among the settings, or off, without the element. A part that is already so
/// stays as it is. The element takes the prefix that binds the WordprocessingML namespace in
/// the part, or declares `namespace`, the URI of that namespace in the package's conformance.
///
/// # Errors
///
/// Returns the refusal of the XML part when the part has no root element or refuses the
/// change.
pub(crate) fn set_track_revisions(
    part: &mut XmlPart,
    on: bool,
    namespace: &str,
) -> Result<(), Refusal> {
    let root = part.root_element()?;
    let found = switch(part);
    match (found, on) {
        (None, false) => Ok(()),
        (Some((index, _)), false) => {
            part.replace_children(root, index..index + 1, "")?;
            Ok(())
        }
        (Some(_), true) if tracks_revisions(part) => Ok(()),
        (Some((index, _)), true) => {
            let element = setting_markup((part, root), "trackRevisions", "", namespace);
            part.replace_children(root, index..index + 1, &element)?;
            Ok(())
        }
        (None, true) => {
            let index = place_of(part, root, "trackRevisions");
            let element = setting_markup((part, root), "trackRevisions", "", namespace);
            part.replace_children(root, index..index, &element)?;
            Ok(())
        }
    }
}

/// The markup of the setting `local` with the content `content`, whose elements take the prefix
/// `w`, written among the children of `root`: with the prefix that binds the WordprocessingML
/// namespace there, or with a declaration of `namespace`, the URI of that namespace in the
/// package's conformance.
fn setting_markup(
    (part, root): (&XmlPart, NodeKey),
    local: &str,
    content: &str,
    namespace: &str,
) -> String {
    let declared = || format!(r#" xmlns:w="{}""#, escaped(namespace));
    match part.qualified_name(root, W, local) {
        Some(name) if content.is_empty() => format!("<{name}/>"),
        Some(name) if name.starts_with("w:") => format!("<{name}>{content}</{name}>"),
        _ if content.is_empty() => format!("<w:{local}{}/>", declared()),
        _ => format!("<w:{local}{}>{content}</w:{local}>", declared()),
    }
}

/// The edits that a protected document leaves to a reader (**Document protection**,
/// `w:documentProtection`, ECMA-376 Part 1, 17.15.1.29).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocumentProtection {
    /// None (`readOnly`).
    ReadOnly,
    /// Comments alone (`comments`).
    Comments,
    /// Edits that are written as tracked changes (`trackedChanges`).
    TrackedChanges,
    /// The content of form fields (`forms`).
    Forms,
}

/// The protection that the settings part of the source whose other parts are `parts` enforces.
pub(crate) fn parts_protection(parts: &SourceParts) -> Option<DocumentProtection> {
    let name = parts.part_by_type(REL_SETTINGS)?;
    let part = parts.xml(&name)?;
    let node = part
        .children(part.root_element().ok()?)
        .find(|child| part.is(*child, W, "documentProtection"))?;
    let enforced = part.attribute(node, Some(W), "enforcement");
    if !enforced.is_some_and(|value| on_unless_off(Some(value))) {
        return None;
    }
    match part.attribute(node, Some(W), "edit")? {
        "readOnly" => Some(DocumentProtection::ReadOnly),
        "comments" => Some(DocumentProtection::Comments),
        "trackedChanges" => Some(DocumentProtection::TrackedChanges),
        "forms" => Some(DocumentProtection::Forms),
        _ => None,
    }
}

/// Whether the settings part of the source whose other parts are `parts` turns tracked changes
/// on.
pub(crate) fn parts_track_revisions(parts: &SourceParts) -> bool {
    parts
        .part_by_type(REL_SETTINGS)
        .and_then(|name| parts.xml(&name))
        .is_some_and(tracks_revisions)
}

impl Work<'_> {
    /// Turns tracked changes on or off in the source's settings part, for the edits after it
    /// too; makes the settings part, with its relationship and its content type, to turn them
    /// on when the source has none.
    pub(super) fn set_track_revisions(&mut self, on: bool) -> Result<(), Refusal> {
        if self.tracking == on {
            return Ok(());
        }
        let name = self.settings_name()?;
        let namespace = self.parts.namespace(W);
        let part = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        set_track_revisions(part, on, namespace)?;
        self.tracking = on;
        Ok(())
    }

    /// Whether the even pages have headers and footers of their own.
    pub(super) fn tells_even_pages(&self) -> bool {
        self.parts
            .part_by_type(REL_SETTINGS)
            .and_then(|name| self.parts.xml(&name))
            .is_some_and(tells_even_pages)
    }

    /// Gives the even pages headers and footers of their own, as Word writes it
    /// (`<w:evenAndOddHeaders/>`), or takes that from them, which leaves no `w:evenAndOddHeaders`;
    /// makes the settings part to turn it on when the source has none.
    pub(super) fn set_even_pages(&mut self, on: bool) -> Result<(), Refusal> {
        if self.tells_even_pages() == on {
            return Ok(());
        }
        let name = self.settings_name()?;
        let part = self.parts.xml(&name).ok_or(Refusal::NoSuchPart)?;
        let root = part.root_element()?;
        let found = part
            .children(root)
            .enumerate()
            .find(|(_, child)| part.is(*child, W, "evenAndOddHeaders"))
            .map(|(index, _)| index);
        let range = match found {
            Some(index) => index..index + 1,
            None => {
                let index = place_of(part, root, "evenAndOddHeaders");
                index..index
            }
        };
        let markup = if on {
            let namespace = self.parts.namespace(W);
            setting_markup((part, root), "evenAndOddHeaders", "", namespace)
        } else {
            String::new()
        };
        let part = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        part.replace_children(root, range, &markup)?;
        Ok(())
    }

    /// Lists the separators `list`, elements `element` whose prefix is `w`, in the settings of
    /// the notes `local` (`w:footnotePr` or `w:endnotePr`), which hold them after their other
    /// settings: a list that is there stays.
    pub(super) fn list_separators(
        &mut self,
        local: &str,
        element: &str,
        list: &str,
    ) -> Result<(), Refusal> {
        let name = self.settings_name()?;
        let part = self.parts.xml(&name).ok_or(Refusal::NoSuchPart)?;
        let root = part.root_element()?;
        let namespace = self.parts.namespace(W);
        let found = part.children(root).find(|child| part.is(*child, W, local));
        let Some(settings) = found else {
            let index = place_of(part, root, local);
            let markup = setting_markup((part, root), local, list, namespace);
            let part = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
            part.replace_children(root, index..index, &markup)?;
            return Ok(());
        };
        if part
            .children(settings)
            .any(|child| part.is(child, W, element))
        {
            return Ok(());
        }
        let list = list.replace("/>", &format!(r#" xmlns:w="{}"/>"#, escaped(namespace)));
        let part = self.parts.xml_mut(&name).ok_or(Refusal::NoSuchPart)?;
        let count = part.child_count(settings);
        part.replace_children(settings, count..count, &list)?;
        Ok(())
    }

    /// The name of the settings part, which the edit adds when the source has none.
    fn settings_name(&mut self) -> Result<String, Refusal> {
        match self.parts.part_by_type(REL_SETTINGS) {
            Some(name) => Ok(name),
            None => self.add_word_part(kinds::SETTINGS),
        }
    }
}
