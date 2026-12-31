//! A table on its line that the editor moves off it, as Word's move handle does: the table takes
//! a floating place across from and down from the text, with Word's distances to the text
//! beside it, and stands by the move from where it stood on its line.

use f_office_units::Length;

use crate::layout::testing::{NORMAL, du, find, lay_out, p, table};

/// The paragraph "a", a table of one cell 3000 twips wide that holds "l", with the properties
/// `placement` before its width, and the paragraph "z".
fn body(placement: &str) -> String {
    let properties = format!(r#"{placement}<w:tblW w:w="3000" w:type="dxa"/>"#);
    p("a") + &table(&properties, &[3000], &[("", &[&p("l")])]) + &p("z")
}

/// The place of a table moved by `x` and `y` twips off its line, as the editor writes it.
fn moved(x: i64, y: i64) -> String {
    format!(
        r#"<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:horzAnchor="text" w:tblpX="{x}" w:tblpY="{y}"/>"#
    )
}

#[test]
fn a_table_moved_off_its_line_stands_by_the_move_from_where_it_stood() {
    for mode in [None, Some(14), Some(15)] {
        let (_, x, y) = find(&lay_out(&body(""), NORMAL, mode), 'l');
        let (_, same_x, same_y) = find(&lay_out(&body(&moved(0, 0)), NORMAL, mode), 'l');
        assert_eq!((same_x, same_y), (x, y), "{mode:?}");
        let (_, moved_x, moved_y) = find(&lay_out(&body(&moved(720, 480)), NORMAL, mode), 'l');
        assert_eq!(moved_x - x, 720 * Length::UNITS_PER_TWIP, "{mode:?}");
        assert_eq!(moved_y - y, du(480), "{mode:?}");
    }
}
