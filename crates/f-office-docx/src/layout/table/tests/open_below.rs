//! Tests for uncovered bottom border sub-spans above `w:gridBefore`, `w:gridAfter`, RTL, and
//! page breaks.

use std::fmt::Write as _;

use f_office_paint::{Item, Rect, Rgb};
use f_office_units::Length;

use crate::Pass;
use crate::layout::testing::{NORMAL, pass_with};
use crate::numbering::Numbering;

fn pt(n: i64) -> Length {
    Length::from_points(n).expect("valid points")
}

fn tc(span: u32, extra_pr: &str, text: &str) -> String {
    let w = span * 1800;
    let gs = if span > 1 {
        format!(r#"<w:gridSpan w:val="{span}"/>"#)
    } else {
        String::new()
    };
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/>{gs}{extra_pr}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn tr(gb: u32, ga: u32, extra_pr: &str, cells: &str) -> String {
    let mut pr = String::from(extra_pr);
    if gb > 0 {
        let _ = write!(
            pr,
            r#"<w:gridBefore w:val="{gb}"/><w:wBefore w:w="{}" w:type="dxa"/>"#,
            gb * 1800
        );
    }
    if ga > 0 {
        let _ = write!(
            pr,
            r#"<w:gridAfter w:val="{ga}"/><w:wAfter w:w="{}" w:type="dxa"/>"#,
            ga * 1800
        );
    }
    let tr_pr = if pr.is_empty() {
        String::new()
    } else {
        format!("<w:trPr>{pr}</w:trPr>")
    };
    format!("<w:tr>{tr_pr}{cells}</w:tr>")
}

fn red_bot_blue_inh() -> &'static str {
    concat!(
        r#"<w:tblBorders>"#,
        r#"<w:top w:val="single" w:sz="4" w:color="000000"/>"#,
        r#"<w:left w:val="single" w:sz="4" w:color="000000"/>"#,
        r#"<w:bottom w:val="single" w:sz="24" w:color="C00000"/>"#,
        r#"<w:right w:val="single" w:sz="4" w:color="000000"/>"#,
        r#"<w:insideH w:val="single" w:sz="8" w:color="0000C0"/>"#,
        r#"<w:insideV w:val="single" w:sz="4" w:color="000000"/>"#,
        r#"</w:tblBorders>"#,
    )
}

fn four_col_tbl(tbl_pr: &str, rows: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblLayout w:type="fixed"/>{tbl_pr}</w:tblPr><w:tblGrid><w:gridCol w:w="1800"/><w:gridCol w:w="1800"/><w:gridCol w:w="1800"/><w:gridCol w:w="1800"/></w:tblGrid>{rows}</w:tbl>"#
    )
}

fn lay_out_default(body: &str) -> Pass {
    let profile = crate::profile::Profile::of(crate::Target::default()).unwrap();
    pass_with(
        body,
        (NORMAL, Some(15)),
        None,
        Numbering::default(),
        (profile.device(), profile.quirks()),
    )
}

fn rects_of(pass: &Pass, hex: &str, pred: impl Fn(&Rect) -> bool) -> Vec<Rect> {
    let color = Rgb::from_hex(hex).unwrap();
    pass.list.pages()[0]
        .items()
        .iter()
        .filter_map(|it| match it {
            Item::Rect(r) if r.color == color && pred(r) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

fn total_x_span(rects: &[Rect]) -> Length {
    let min_x = rects.iter().map(|r| r.x).min().expect("min x");
    let max_x = rects.iter().map(|r| r.x + r.width).max().expect("max x");
    max_x - min_x
}

#[test]
fn partial_grid_after_and_rtl_draw_uncovered_bottom_on_row_seam() {
    let ltr_rows = format!(
        "{}{}{}",
        tr(0, 0, "", &tc(4, "", "R0")),
        tr(
            0,
            2,
            "",
            &format!(
                "{}{}",
                tc(1, r#"<w:tcBorders><w:top w:val="nil"/></w:tcBorders>"#, "A"),
                tc(1, "", "B"),
            ),
        ),
        tr(0, 0, "", &tc(4, "", "R2")),
    );
    let ltr = lay_out_default(&four_col_tbl(red_bot_blue_inh(), &ltr_rows));
    let ltr_blues = rects_of(&ltr, "0000C0", |r| r.width > r.height);
    let seam_y = ltr_blues.iter().map(|r| r.y).min().expect("seam y");
    let seam: Vec<Rect> = ltr_blues.into_iter().filter(|r| r.y == seam_y).collect();
    assert!(seam.iter().any(|r| r.width > pt(170)));
    assert!(total_x_span(&seam) > pt(355));

    let rtl_rows = format!(
        "{}{}",
        tr(0, 0, "", &tc(4, "", "R0")),
        tr(0, 2, "", &tc(2, "", "R1")),
    );
    let rtl = lay_out_default(&four_col_tbl(
        &format!("<w:bidiVisual/>{}", red_bot_blue_inh()),
        &rtl_rows,
    ));
    let rtl_blues = rects_of(&rtl, "0000C0", |r| r.width > pt(150));
    assert!(rtl_blues.len() >= 2 && total_x_span(&rtl_blues) > pt(355));
}

#[test]
fn partial_grid_before_and_after_stops_at_step_verticals_and_reverts_on_page_break() {
    let purple_all = r#"<w:tcBorders><w:top w:val="single" w:sz="8" w:color="800080"/><w:left w:val="single" w:sz="8" w:color="800080"/><w:bottom w:val="single" w:sz="8" w:color="800080"/><w:right w:val="single" w:sz="8" w:color="800080"/></w:tcBorders>"#;
    let red_sides = r#"<w:tcBorders><w:top w:val="single" w:sz="8" w:color="800080"/><w:left w:val="single" w:sz="24" w:color="C00000"/><w:bottom w:val="single" w:sz="8" w:color="800080"/><w:right w:val="single" w:sz="24" w:color="C00000"/></w:tcBorders>"#;
    let step_rows = format!(
        "{}{}",
        tr(0, 0, "", &tc(4, purple_all, "R0")),
        tr(1, 1, "", &tc(2, red_sides, "M")),
    );
    let step = lay_out_default(&four_col_tbl("", &step_rows));
    let verts = rects_of(&step, "C00000", |r| r.height > r.width);
    let left_v = verts.iter().min_by_key(|r| r.x).expect("left vertical");
    let right_v = verts.iter().max_by_key(|r| r.x).expect("right vertical");
    let h = rects_of(&step, "800080", |r| r.width > pt(50));
    assert!(
        h.iter()
            .any(|r| r.x < left_v.x && r.x + r.width <= left_v.x)
    );
    assert!(
        h.iter()
            .any(|r| r.x >= right_v.x + right_v.width && r.width > pt(80))
    );

    let spacer = r#"<w:p><w:pPr><w:spacing w:before="11000" w:after="0" w:line="240" w:lineRule="exact"/></w:pPr><w:r><w:t>Top</w:t></w:r></w:p>"#;
    let break_rows = format!(
        "{}{}",
        tr(
            0,
            0,
            r#"<w:trHeight w:val="900" w:hRule="exact"/><w:cantSplit/>"#,
            &tc(4, "", "P1"),
        ),
        tr(
            0,
            2,
            r#"<w:trHeight w:val="2400" w:hRule="exact"/><w:cantSplit/>"#,
            &tc(2, "", "P2"),
        ),
    );
    let paged = lay_out_default(&format!(
        "{spacer}{}",
        four_col_tbl(red_bot_blue_inh(), &break_rows)
    ));
    assert_eq!(paged.list.pages().len(), 2);
    assert_ne!(
        rects_of(&paged, "C00000", |r| r.width > pt(350)),
        Vec::new()
    );
    assert_eq!(rects_of(&paged, "0000C0", |_| true), Vec::new());
}
