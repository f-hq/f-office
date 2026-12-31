//! Tracked changes of formatting (**Format change**): a change of a run's or a paragraph mark's
//! properties (`w:rPrChange`) or of a paragraph's (`w:pPrChange`), with its author and date and
//! the properties before it, which a print with all markup describes in a balloon.

use f_office_xml::{Document, NodeId};

use crate::ns::W;
use crate::props::RunProps;
use crate::reader::PartReader;

/// The author and the date of a tracked change of formatting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChangeBy {
    /// The author (`w:author`).
    pub(crate) author: Box<str>,
    /// The date (`w:date`), as written.
    pub(crate) date: Option<Box<str>>,
}

impl ChangeBy {
    /// The author and the date of the change element `change`.
    pub(crate) fn read(doc: &Document, change: NodeId) -> Self {
        Self {
            author: Box::from(doc.attribute(change, Some(W), "author").unwrap_or_default()),
            date: doc.attribute(change, Some(W), "date").map(Box::from),
        }
    }
}

/// A tracked change of the properties of a run or of a paragraph mark (`w:rPrChange`): who made
/// it, and the character style and the direct properties before and after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunChange {
    /// Who made it.
    pub(crate) by: ChangeBy,
    /// The character style before it (`w:rStyle` of the old `w:rPr`).
    pub(crate) old_style: Option<Box<str>>,
    /// The direct properties before it.
    pub(crate) old: RunProps,
    /// The direct properties after it as written, without the color and the line that mark an
    /// insertion or a deletion.
    pub(crate) new: RunProps,
}

impl RunChange {
    /// The change that the run properties `rpr` hold, with `new` the properties that the
    /// reader read from them, or none when `rpr` holds no `w:rPrChange`. The properties before
    /// it give no warnings, as no page draws them.
    pub(crate) fn read(reader: &PartReader, rpr: NodeId, new: &RunProps) -> Option<Box<Self>> {
        let doc = reader.doc;
        let change = doc.child(rpr, W, "rPrChange")?;
        let old = doc.child(change, W, "rPr");
        Some(Box::new(Self {
            by: ChangeBy::read(doc, change),
            old_style: old
                .and_then(|old| doc.child(old, W, "rStyle"))
                .and_then(|style| doc.attribute(style, Some(W), "val"))
                .map(Box::from),
            old: old.map_or_else(RunProps::default, |old| {
                RunProps::read(&mut reader.again(), old)
            }),
            new: RunProps {
                changed: None,
                removed: None,
                ..new.clone()
            },
        }))
    }
}
