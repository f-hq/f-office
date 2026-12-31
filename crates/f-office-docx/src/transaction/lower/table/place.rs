//! The floating place of a table (`w:tblpPr`, ECMA-376 Part 1, 17.4.57) that a drag of Word's
//! move handle sets: a table on its line becomes a floating table where it was, and a floating
//! table moves.

use f_office_xml::NodeKey;

use super::super::super::markup::{check_unlocked, w_child};
use super::super::super::{BlockChange, Refusal};
use super::super::Work;
use super::super::order::{TABLE, TABLE_CHILDREN};
use crate::ns::W;
use crate::params::{FLOATING_TABLE_SIDE_DISTANCE, MAX_EDIT_TABLE_LENGTH};

/// Checks that `offset` twips is an offset of a floating table that an edit sets, and gives it.
fn check_offset(offset: i64) -> Result<i64, Refusal> {
    if offset.abs() <= MAX_EDIT_TABLE_LENGTH {
        Ok(offset)
    } else {
        Err(Refusal::InvalidValue)
    }
}

impl Work<'_> {
    /// Moves the table that holds `node` by `x` twips to the right and `y` twips down, as a
    /// drag of Word's move handle does. A table on its line becomes a floating table: its
    /// place across is measured from its column and its place down from the paragraph after
    /// it (`w:horzAnchor` and `w:vertAnchor` of `text`), `x` twips right of where it stands
    /// and `y` twips below its top, and text keeps the sides' distance of Word's Table
    /// Positioning dialog from it. A floating table's offsets grow by the move. A floating
    /// table placed by an alignment (`w:tblpXSpec` or `w:tblpYSpec`) is refused, and so is an
    /// offset beyond the most length.
    pub(super) fn move_table(&mut self, node: NodeKey, (x, y): (i32, i32)) -> Result<(), Refusal> {
        let table = self.ancestor(node, "tbl").ok_or(Refusal::NoSuchElement)?;
        check_unlocked(&self.part, table)?;
        let properties = self.ensure_child(table, TABLE_CHILDREN, "tblPr")?;
        let (x, y) = (i64::from(x), i64::from(y));
        if let Some(place) = w_child(&self.part, properties, "tblpPr") {
            if ["tblpXSpec", "tblpYSpec"]
                .iter()
                .any(|name| self.part.attribute(place, Some(W), name).is_some())
            {
                return Err(Refusal::NotEditable);
            }
            let offset = |name: &str| -> i64 {
                (self.part.attribute(place, Some(W), name))
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0)
            };
            let across = check_offset(offset("tblpX") + x)?.to_string();
            let down = check_offset(offset("tblpY") + y)?.to_string();
            self.part.set_attribute(place, Some(W), "tblpX", &across)?;
            self.part.set_attribute(place, Some(W), "tblpY", &down)?;
        } else {
            let side = FLOATING_TABLE_SIDE_DISTANCE.to_string();
            let across = check_offset(x)?.to_string();
            let down = check_offset(y)?.to_string();
            self.set_child(
                properties,
                TABLE,
                "tblpPr",
                &[
                    ("leftFromText", &side),
                    ("rightFromText", &side),
                    ("vertAnchor", "text"),
                    ("horzAnchor", "text"),
                    ("tblpX", &across),
                    ("tblpY", &down),
                ],
            )?;
        }
        self.changes.record(BlockChange::Changed { node: table });
        Ok(())
    }
}
