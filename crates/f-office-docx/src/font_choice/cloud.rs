//! The target's Office cloud faces: the faces that Word downloads when a document names them, in
//! place of the faces that its machine installs, by their PostScript names. Where the font
//! choice takes a face from decides whether the target makes the face's bold itself
//! ([`crate::text::TargetFaceSource`]).

use std::collections::BTreeMap;

use f_office_fonts::FaceInfo;

/// The PostScript names of the target's Office cloud faces, from the font environment's `cloud`
/// table, in the order of the names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CloudFaces(Vec<String>);

impl CloudFaces {
    /// The cloud faces of the font environment's `cloud` table: each name whose value is `true`.
    pub(crate) fn of(table: &BTreeMap<String, bool>) -> Self {
        Self(
            table
                .iter()
                .filter(|&(_, &cloud)| cloud)
                .map(|(name, _)| name.clone())
                .collect(),
        )
    }

    /// Whether `face` is one of the target's cloud faces: whether its PostScript name is one of
    /// theirs, compared exactly.
    pub(crate) fn holds(&self, face: &FaceInfo) -> bool {
        face.postscript_name.as_deref().is_some_and(|name| {
            self.0
                .binary_search_by(|own| own.as_str().cmp(name))
                .is_ok()
        })
    }
}
