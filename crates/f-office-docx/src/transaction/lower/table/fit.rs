//! The widths of a table's columns as a whole: Word's Distribute Columns, which gives the
//! columns of a block one width, its AutoFit choices (**Table fit**), and the resize of the
//! whole table that its resize handle makes, which keeps the shares of the columns.

use f_office_units::scale::{FIFTIETHS_PER_PERCENT, PERCENT};
use f_office_xml::NodeKey;

use super::super::super::markup::{check_unlocked, w_child};
use super::super::super::{BlockChange, Refusal};
use super::super::Work;
use super::super::order::{CELL, TABLE, TABLE_CHILDREN};
use super::block::TablePart;
use super::resize::check_column;
use super::width_sum;
use crate::ns::W;

/// The width of a table or a cell that fills its whole room, in fiftieths of a percent
/// (`w:type="pct"`, ECMA-376 Part 1, 17.18.90): 100%.
const WHOLE_ROOM: i64 = FIFTIETHS_PER_PERCENT * PERCENT;

/// How the columns of a table take their widths after Word's AutoFit (**Table fit**).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TableFit {
    /// AutoFit Contents: the table and its cells have automatic widths (`w:type="auto"`) and an
    /// automatic layout, so that each column is as wide as its content needs.
    Contents,
    /// AutoFit Window: the table is as wide as the room between the margins of its column,
    /// 100% (`w:type="pct"`), with an automatic layout, and each cell keeps its share of that
    /// width as a percentage.
    Window,
    /// Fixed Column Width: the table's layout is fixed (`w:tblLayout w:type="fixed"`), so that
    /// its columns keep their widths whatever their content, and the table and each cell take
    /// the widths of the grid's columns in twips.
    FixedWidths,
}

/// The widths of `widths` shared out to make `total`, each in proportion to its own, the
/// twips that the rounding leaves going one each to the columns with the largest remainders,
/// the first of equal ones first. None when the widths have no positive sum, or when a share
/// does not fit the range of the numbers.
fn scaled(widths: &[i64], total: i64) -> Option<Vec<i64>> {
    let sum = widths
        .iter()
        .try_fold(0_i64, |sum, width| sum.checked_add(*width))?;
    if sum <= 0 {
        return None;
    }
    let products: Vec<i64> = widths
        .iter()
        .map(|width| width.checked_mul(total))
        .collect::<Option<_>>()?;
    let mut out: Vec<i64> = products.iter().map(|product| product / sum).collect();
    let mut left = total.checked_sub(
        out.iter()
            .try_fold(0_i64, |all, share| all.checked_add(*share))?,
    )?;
    let mut order: Vec<usize> = (0..widths.len()).collect();
    order.sort_by_key(|index| {
        let remainder = products.get(*index).map_or(0, |product| product % sum);
        (std::cmp::Reverse(remainder), *index)
    });
    for index in order {
        if left <= 0 {
            break;
        }
        if let Some(width) = out.get_mut(index) {
            *width += 1;
            left -= 1;
        }
    }
    Some(out)
}

impl Work<'_> {
    /// Runs [`Edit::DistributeColumns`](crate::transaction::Edit::DistributeColumns) on the
    /// block of cells from the cell of `first` to the cell of `last`.
    pub(super) fn distribute_columns(
        &mut self,
        first: NodeKey,
        last: NodeKey,
    ) -> Result<(), Refusal> {
        let block = self.table_block((first, last), TablePart::Cells)?;
        check_unlocked(&self.part, block.table)?;
        let columns = self.grid_columns(block.table);
        let mut widths: Vec<i64> = columns.iter().map(|(_, width)| *width).collect();
        let (start, end) = block.columns;
        let count = i64::try_from(end - start).map_err(|_| Refusal::InvalidValue)?;
        let total = width_sum(&widths, block.columns);
        if count == 0 || end > widths.len() {
            return Err(Refusal::NoSuchElement);
        }
        let (share, extra) = (total / count, total % count);
        for (index, width) in (0..).zip(widths.get_mut(start..end).unwrap_or_default()) {
            *width = check_column(share + i64::from(index < extra))?;
        }
        self.write_changed_widths(&block.grid, &columns, &widths)?;
        self.changes
            .record(BlockChange::Changed { node: block.table });
        Ok(())
    }

    /// Runs [`Edit::FitTable`](crate::transaction::Edit::FitTable) with the choice `fit` on the
    /// table that holds `node`.
    pub(super) fn fit_table(&mut self, node: NodeKey, fit: TableFit) -> Result<(), Refusal> {
        let table = self.ancestor(node, "tbl").ok_or(Refusal::NoSuchElement)?;
        check_unlocked(&self.part, table)?;
        let grid = self.grid(table);
        let widths: Vec<i64> = (self.grid_columns(table).iter())
            .map(|(_, width)| *width)
            .collect();
        let total: i64 = widths.iter().sum();
        let properties = self.ensure_child(table, TABLE_CHILDREN, "tblPr")?;
        match fit {
            TableFit::Contents => {
                self.set_child(properties, TABLE, "tblW", &[("w", "0"), ("type", "auto")])?;
                self.remove_children(properties, &["tblLayout"])?;
            }
            TableFit::Window => {
                let whole = WHOLE_ROOM.to_string();
                self.set_child(properties, TABLE, "tblW", &[("w", &whole), ("type", "pct")])?;
                self.remove_children(properties, &["tblLayout"])?;
            }
            TableFit::FixedWidths => {
                if widths.iter().any(|width| check_column(*width).is_err()) {
                    return Err(Refusal::InvalidValue);
                }
                let width = total.to_string();
                self.set_child(properties, TABLE, "tblW", &[("w", &width), ("type", "dxa")])?;
                self.set_child(properties, TABLE, "tblLayout", &[("type", "fixed")])?;
            }
        }
        for cell in grid.iter().flat_map(|row| &row.cells) {
            check_unlocked(&self.part, cell.node)?;
            let own = width_sum(&widths, (cell.start, cell.end()));
            let (width, kind) = match fit {
                TableFit::Window if total > 0 => {
                    let share = own.checked_mul(WHOLE_ROOM).ok_or(Refusal::InvalidValue)?;
                    (share / total, "pct")
                }
                TableFit::Contents | TableFit::Window => (0, "auto"),
                TableFit::FixedWidths => (own, "dxa"),
            };
            let cell_properties = self.cell_properties(cell.node)?;
            let width = width.to_string();
            self.set_child(
                cell_properties,
                CELL,
                "tcW",
                &[("w", &width), ("type", kind)],
            )?;
        }
        self.changes.record(BlockChange::Changed { node: table });
        Ok(())
    }

    /// Runs [`Edit::ResizeTable`](crate::transaction::Edit::ResizeTable) to the width `width`
    /// twips on the table that holds `node`.
    pub(super) fn resize_table(&mut self, node: NodeKey, width: u32) -> Result<(), Refusal> {
        let table = self.ancestor(node, "tbl").ok_or(Refusal::NoSuchElement)?;
        check_unlocked(&self.part, table)?;
        let width = i64::from(width);
        let grid = self.grid(table);
        let columns = self.grid_columns(table);
        let before: Vec<i64> = columns.iter().map(|(_, width)| *width).collect();
        let widths = scaled(&before, width).ok_or(Refusal::InvalidValue)?;
        for column in &widths {
            check_column(*column)?;
        }
        self.write_widths(&grid, &columns, &widths, |_| true)?;
        if let Some(properties) = w_child(&self.part, table, "tblPr") {
            let typed = w_child(&self.part, properties, "tblW")
                .and_then(|own| self.part.attribute(own, Some(W), "type"));
            if matches!(typed, Some("dxa" | "pct")) {
                let width = width.to_string();
                self.set_child(properties, TABLE, "tblW", &[("w", &width), ("type", "dxa")])?;
            }
        }
        self.changes.record(BlockChange::Changed { node: table });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::scaled;

    #[test]
    fn scaled_widths_keep_their_shares_and_make_the_total() {
        assert_eq!(scaled(&[100, 200, 300], 1200), Some(vec![200, 400, 600]));
        assert_eq!(scaled(&[1, 1, 1], 10), Some(vec![4, 3, 3]));
        assert_eq!(scaled(&[0, 0], 10), None);
        let widths = scaled(&[3120, 3120, 3121], 7000).unwrap_or_default();
        assert_eq!(widths.iter().sum::<i64>(), 7000);
    }
}
