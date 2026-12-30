//! The dots of a row's top lines. Each line of a row's top border takes the dot of its own top
//! as a line's top takes it there, with the twips rest of the row's top: at the body's top on
//! its page and below it, where the rest decides a top on half a dot; without a rest, at the
//! page's top the dot of `TopHalves` and lower the nearest dot. The lines down of the row above
//! end at the dot where its top line starts, where the target ends them there, and at a
//! page's foot run on to the top of the line that closes the table's part there, which lies as
//! the line that closes the table below its last row does, below a plain row too. The line that
//! ends a table's part on a page above a row that goes to the next page takes the rest of that
//! row's top too. The line below each part of a row that splits takes the rest at the part's
//! end, and the rows below the row's last part carry the rest there. The cells of a row that
//! splits carry the rests of the row's top, as the cells of a row that does not split do.

use f_office_paint::Item;
use f_office_units::Length;
use f_office_units::scale::LINE;

use crate::layout::testing::{NORMAL, p, pass_with, table};
use crate::numbering::Numbering;

#[test]
fn starts_a_tables_top_line_at_the_dot_of_its_top_as_a_line_top() {
    // A top margin of 1,134 twips lies exactly half a dot past a whole dot of a device of
    // 600 dpi. The table's top line, 1 pt wide, starts at the dot that the target gives a
    // line's top there, which can be the dot above the nearest dot a half down.
    let body = table(
        r#"<w:tblBorders><w:top w:val="single" w:sz="8"/></w:tblBorders>"#,
        &[2000],
        &[("", &[&p("a")])],
    ) + r#"<w:sectPr><w:pgMar w:top="1134"/></w:sectPr>"#;
    let top = Length::from_twips(1134).unwrap();
    let mut moved = false;
    for target in crate::profile::testing::Machine::all() {
        let profile = target.profile().unwrap();
        let device = profile.device();
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        let line = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) => Some(r.y),
                _ => None,
            })
            .min()
            .unwrap();
        assert_eq!(line, device.top_dot(top), "{target}");
        moved |= device.top_dot(top) != device.snap(top);
    }
    assert!(moved);
}

#[test]
fn stacks_the_lines_of_a_double_top_border_from_the_dot_of_the_first_ones_top() {
    // A double border of 0.75 pt lines has a gap of 0.75 pt, 6.25 dots of 0.12 pt each: the first
    // line lies at the dot of its top, and the second below two parts of 6 dots, or of 3 on the
    // test device's dots of 0.24 pt.
    let body = table(
        r#"<w:tblBorders><w:top w:val="double" w:sz="6"/></w:tblBorders>"#,
        &[2000],
        &[("", &[&p("a")])],
    ) + r#"<w:sectPr><w:pgMar w:top="1135"/></w:sectPr>"#;
    let top = Length::from_twips(1135).unwrap();
    for target in crate::profile::testing::Machine::all() {
        let profile = target.profile().unwrap();
        let device = profile.device();
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        let mut tops: Vec<Length> = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) if r.width > r.height => Some(r.y),
                _ => None,
            })
            .collect();
        tops.sort();
        tops.dedup();
        let part = match target {
            crate::profile::testing::Machine::TestDevice => 3,
            crate::profile::testing::Machine::Word => 6,
        };
        let first = device.top_dot(top);
        assert_eq!(tops, [first, first + device.dots(2 * part)], "{target}");
    }
}

#[test]
fn starts_a_lower_rows_top_line_at_the_dot_of_its_twips_rest() {
    // Below a first row of exactly 240 twips, the second row's top lies exactly half a dot past
    // a whole dot at the top margins of 1,134 and 1,146 twips (1,374 and 1,386 twips). A target
    // that adds whole twips in whole 1/4096 pt enters 1,134 twips 0.2 of a part short and
    // 1,146 twips 0.2 of a part past, and 240 twips exactly, so the first top takes the dot above
    // and the second the dot below; a target that adds them exactly takes the nearest dot, a
    // half down, for both.
    let row = r#"<w:trHeight w:val="240" w:hRule="exact"/>"#;
    let mut rested = false;
    for (margin, short) in [(1134, true), (1146, false)] {
        let body = table(
            r#"<w:tblBorders><w:insideH w:val="single" w:sz="8"/></w:tblBorders>"#,
            &[2000],
            &[(row, &[&p("a")]), (row, &[&p("b")])],
        ) + &format!(r#"<w:sectPr><w:pgMar w:top="{margin}"/></w:sectPr>"#);
        let second = Length::from_twips(margin + 240).unwrap();
        for target in crate::profile::testing::Machine::all() {
            let profile = target.profile().unwrap();
            let device = profile.device();
            let list = pass_with(
                &body,
                (NORMAL, None),
                None,
                Numbering::default(),
                (device, profile.quirks()),
            )
            .list;
            let tops: Vec<Length> = list.pages()[0]
                .items()
                .iter()
                .filter_map(|item| match item {
                    Item::Rect(r) if r.width > r.height => Some(r.y),
                    _ => None,
                })
                .collect();
            let summed = device.in_twip_parts(()).is_some();
            let expected = if summed && short {
                device.snap(second) - device.dots(1)
            } else {
                device.snap(second)
            };
            assert_eq!(tops, [expected], "{target} {margin}");
            rested |= expected != device.snap(second);
        }
    }
    assert!(rested);
}

#[test]
fn ends_a_rows_lines_down_at_the_dot_of_the_next_rows_top_line() {
    // Below a first row of exactly 240 twips, the second row's top lies exactly half a dot past
    // a whole dot at the top margin of 1,134 twips, which whole 1/4096 pt enter 0.2 of a part
    // short, so the line across at its top starts at the dot above. On a target that ends a
    // row's lines down where the next row's top line starts (`LineDownEnds::RowLineDot`), the
    // first row's three lines down end at that dot; else at the nearest dot, a half down, one
    // dot inside the line across.
    use crate::quirks::LineDownEnds;
    let side =
        |tag: &str| format!(r#"<w:{tag} w:val="single" w:sz="4" w:space="0" w:color="000000"/>"#);
    let borders = format!(
        "<w:tblBorders>{}{}{}{}{}</w:tblBorders>",
        side("left"),
        side("bottom"),
        side("right"),
        side("insideH"),
        side("insideV"),
    );
    let row = r#"<w:trHeight w:val="240" w:hRule="exact"/>"#;
    let body = table(
        &borders,
        &[2000, 2000],
        &[(row, &[&p("a"), &p("b")]), (row, &[&p("c"), &p("d")])],
    ) + r#"<w:sectPr><w:pgMar w:top="1134"/></w:sectPr>"#;
    let word = crate::profile::testing::Machine::Word.profile().unwrap();
    let device = word.device();
    let second = Length::from_twips(1134 + 240).unwrap();
    let line_top = device.snap(second) - device.dots(1);
    let ends = |variant: LineDownEnds| {
        let profile = word.with_variant(variant);
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        // Each rectangle's top, width and height.
        let rects: Vec<(Length, Length, Length)> = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) => Some((r.y, r.width, r.height)),
                _ => None,
            })
            .collect();
        let across: Vec<Length> = rects
            .iter()
            .filter(|&&(y, width, height)| width > height && y < second + device.dots(2))
            .map(|&(y, ..)| y)
            .collect();
        assert!(
            !across.is_empty() && across.iter().all(|&y| y == line_top),
            "{across:?}"
        );
        let mut down: Vec<Length> = rects
            .iter()
            .filter(|&&(y, width, height)| height > width && y < line_top)
            .map(|&(y, _, height)| y + height)
            .collect();
        assert_eq!(down.len(), 3, "{down:?}");
        down.sort();
        down.dedup();
        down
    };
    assert_eq!(ends(LineDownEnds::RowLineDot), [line_top]);
    assert_eq!(ends(LineDownEnds::Snapped), [device.snap(second)]);
}

#[test]
fn runs_a_rows_lines_down_on_to_the_line_at_the_page_foot() {
    // The first row of exactly 240 twips ends exactly half a dot past a whole dot below a top
    // margin of 1,134 twips, with a rest that takes the dot above, and the second row does not
    // fit below it, so the first row ends the page. The line that closes the table's part
    // there lies at the dot below, which it takes from its own bottom edge, and each of the
    // first row's three lines down runs on to its top, wherever the target ends a row's lines
    // down at a row end.
    use crate::quirks::LineDownEnds;
    let side =
        |tag: &str| format!(r#"<w:{tag} w:val="single" w:sz="4" w:space="0" w:color="000000"/>"#);
    let borders = format!(
        "<w:tblBorders>{}{}{}{}{}</w:tblBorders>",
        side("left"),
        side("bottom"),
        side("right"),
        side("insideH"),
        side("insideV"),
    );
    let first = r#"<w:trHeight w:val="240" w:hRule="exact"/>"#;
    let second = r#"<w:cantSplit/><w:trHeight w:val="13100" w:hRule="exact"/>"#;
    let body = table(
        &borders,
        &[2000, 2000],
        &[(first, &[&p("a"), &p("b")]), (second, &[&p("c"), &p("d")])],
    ) + r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1134" w:bottom="1440"/></w:sectPr>"#;
    let word = crate::profile::testing::Machine::Word.profile().unwrap();
    let device = word.device();
    let end = Length::from_twips(1134 + 240).unwrap();
    let foot = device.snap(end);
    for variant in [LineDownEnds::RowLineDot, LineDownEnds::Snapped] {
        let profile = word.with_variant(variant);
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        assert_eq!(list.pages().len(), 2, "{variant:?}");
        // Each rectangle's top, width and height on the first page.
        let rects: Vec<(Length, Length, Length)> = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) => Some((r.y, r.width, r.height)),
                _ => None,
            })
            .collect();
        let across: Vec<Length> = rects
            .iter()
            .filter(|&&(y, width, height)| width > height && y > end - device.dots(4))
            .map(|&(y, ..)| y)
            .collect();
        assert!(
            !across.is_empty() && across.iter().all(|&y| y == foot),
            "{variant:?} {across:?}"
        );
        let mut down: Vec<Length> = rects
            .iter()
            .filter(|&&(y, width, height)| height > width && y < foot)
            .map(|&(y, _, height)| y + height)
            .collect();
        assert_eq!(down.len(), 3, "{variant:?} {down:?}");
        down.sort();
        down.dedup();
        assert_eq!(down, [foot], "{variant:?}");
    }
}

#[test]
fn places_the_line_at_a_page_foot_below_a_plain_row_as_the_line_that_closes_the_table() {
    // The first row of exactly 240 twips ends its page, since the second row cannot split and
    // does not fit below it. Its bottom border of 1.5 pt (12.5 dots, drawn 12) lies at the
    // page's foot. Below a plain row, whose lines are all single and `auto`, the target that
    // places that line as the line that closes the table starts it 13 dots above its end, one
    // dot higher than its drawn width above it, and keeps its drawn width; below a row of black
    // lines, which is not plain, it lies at its drawn width above its end either way. The lines
    // down end at the line's top, and their ends start there, also where it lies above the dot
    // of the row's end. The line that closes the table on the next page does not move.
    use crate::quirks::PageFootLines;
    let word = crate::profile::testing::Machine::Word.profile().unwrap();
    let device = word.device();
    let lowest = |color: &str, variant: PageFootLines| {
        let side = |tag: &str, size: u32| {
            format!(r#"<w:{tag} w:val="single" w:sz="{size}" w:space="0" w:color="{color}"/>"#)
        };
        let borders = format!(
            "<w:tblBorders>{}{}{}{}{}{}</w:tblBorders>",
            side("top", 12),
            side("left", 12),
            side("bottom", 12),
            side("right", 12),
            side("insideH", 4),
            side("insideV", 4),
        );
        let first = r#"<w:trHeight w:val="240" w:hRule="exact"/>"#;
        let second = r#"<w:cantSplit/><w:trHeight w:val="13100" w:hRule="exact"/>"#;
        let body = table(
            &borders,
            &[2000, 2000],
            &[(first, &[&p("a"), &p("b")]), (second, &[&p("c"), &p("d")])],
        ) + r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1134" w:bottom="1440"/></w:sectPr>"#;
        let profile = word.with_variant(variant);
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        assert_eq!(list.pages().len(), 2, "{color} {variant:?}");
        // The top and the height of the lowest line across of each page: of its pieces between
        // the lines down, which are far wider than the ends of the lines down through it.
        let pages: Vec<(Length, Length)> = (0..2)
            .map(|page| {
                list.pages()[page]
                    .items()
                    .iter()
                    .filter_map(|item| match item {
                        Item::Rect(r) if r.width > device.dots(100) => Some((r.y, r.height)),
                        _ => None,
                    })
                    .max_by_key(|&(y, height)| y + height)
                    .unwrap()
            })
            .collect();
        // The lines down end at the top of the line at the first page's foot, and their ends
        // fill the line's whole height: no piece ends inside it, and each piece that ends at
        // its bottom starts at its top.
        let (top, bottom) = (pages[0].0, pages[0].0 + pages[0].1);
        for item in list.pages()[0].items() {
            if let Item::Rect(r) = item {
                let end = r.y + r.height;
                assert!(!(top < end && end < bottom), "{color} {variant:?} {r:?}");
                if end == bottom {
                    assert_eq!(r.y, top, "{color} {variant:?} {r:?}");
                }
            }
        }
        pages
    };
    let drawn = lowest("auto", PageFootLines::DrawnWidth);
    let as_end = lowest("auto", PageFootLines::AsTableEnd);
    assert_eq!(drawn[0].1, device.dots(12));
    assert_eq!(as_end[0], (drawn[0].0 - device.dots(1), drawn[0].1));
    assert_eq!(as_end[1], drawn[1]);
    let black = lowest("000000", PageFootLines::AsTableEnd);
    assert_eq!(black, lowest("000000", PageFootLines::DrawnWidth));
    assert_eq!(black[0], drawn[0]);
}

/// The tops of the lines across of the first page of `body` that lie within a dot of `near`.
fn tops_near(body: &str, target: crate::profile::testing::Machine, near: Length) -> Vec<Length> {
    tops_near_on(body, target, 0, near)
}

/// The tops of the lines across of page `page` of `body` that lie within a dot of `near`.
fn tops_near_on(
    body: &str,
    target: crate::profile::testing::Machine,
    page: usize,
    near: Length,
) -> Vec<Length> {
    let profile = target.profile().unwrap();
    let device = profile.device();
    let list = pass_with(
        body,
        (NORMAL, None),
        None,
        Numbering::default(),
        (device, profile.quirks()),
    )
    .list;
    let mut tops: Vec<Length> = list.pages()[page]
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Rect(r)
                if r.width > r.height && (r.y - near).units().abs() <= device.dots(1).units() =>
            {
                Some(r.y)
            }
            _ => None,
        })
        .collect();
    tops.dedup();
    tops
}

#[test]
fn ends_a_pages_part_of_a_table_at_the_dot_of_the_rest_of_the_row_that_moves_on() {
    // Below a top margin of 1,134 twips, two rows of exactly 240 twips end at 1,614 twips,
    // exactly half a dot past a whole dot, and so does the end of a line of 3 pt (25 dots)
    // below them. A target that enters whole twips in whole 1/4096 pt enters the margin 0.2 of
    // a part short and takes the dot above there. On a page of 3,154 twips the third row,
    // which cannot split, goes to the next page, and the line that ends the table's part on
    // the first page lies at the dot of the third row's top line on a page that holds it.
    let row = r#"<w:cantSplit/><w:trHeight w:val="240" w:hRule="exact"/>"#;
    let line = r#"w:val="single" w:sz="24""#;
    let table = table(
        &format!("<w:tblBorders><w:bottom {line}/><w:insideH {line}/></w:tblBorders>"),
        &[2000],
        &[(row, &[&p("a")]), (row, &[&p("b")]), (row, &[&p("c")])],
    );
    let page = |height: u32| {
        format!(
            r#"{table}<w:sectPr><w:pgSz w:w="12240" w:h="{height}"/><w:pgMar w:top="1134" w:bottom="1440"/></w:sectPr>"#
        )
    };
    let foot = Length::from_twips(1134 + 480).unwrap();
    let mut rested = false;
    for target in crate::profile::testing::Machine::all() {
        let device = target.profile().unwrap().device();
        let held = tops_near(&page(15840), target, foot);
        assert_eq!(held.len(), 1, "{target}");
        assert_eq!(tops_near(&page(3154), target, foot), held, "{target}");
        rested |= held[0] != device.snap(foot);
    }
    assert!(rested);
}

#[test]
fn starts_a_row_line_below_grid_lines_at_the_dot_of_their_entered_pitch() {
    // Below a top margin of 1,446 twips and 12 lines of a line grid of 361 twips, the table's
    // top lies at 5,778 twips, exactly half a dot past a whole dot. The margin enters 0.2 of a
    // part of 1/4096 pt past its exact length. A target that enters the grid's pitch as any
    // length of whole twips adds 0.2 of a part for each line and takes the dot below; one that
    // enters it rounded down adds 0.8 of a part short for each line and takes the dot above.
    let lines: String = (0..12).map(|line| p(&format!("l{line}"))).collect();
    let body = lines
        + &table(
            r#"<w:tblBorders><w:top w:val="single" w:sz="4"/></w:tblBorders>"#,
            &[2000],
            &[("", &[&p("a")])],
        )
        + r#"<w:sectPr><w:pgMar w:top="1446"/><w:docGrid w:type="lines" w:linePitch="361"/></w:sectPr>"#;
    let top = Length::from_twips(1446 + 12 * 361).unwrap();
    let mut moved = false;
    for target in crate::profile::testing::Machine::all() {
        let profile = target.profile().unwrap();
        let device = profile.device();
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, profile.quirks()),
        )
        .list;
        let tops: Vec<Length> = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) if r.width > r.height => Some(r.y),
                _ => None,
            })
            .collect();
        // The rest of the margin and of the 12 lines, in fifths of a part.
        let rest = device.twip_parts(1446).map(|margin| {
            let line = device.grid_line_parts(361, LINE).unwrap();
            margin * 5 - 1446 * 1024 + 12 * (line * 5 - 361 * 1024)
        });
        let expected = if rest.is_some_and(|rest| rest < 0) {
            device.snap(top) - device.dots(1)
        } else {
            device.snap(top)
        };
        assert_eq!(tops, [expected], "{target}");
        moved |= expected != device.snap(top);
    }
    assert!(moved);
}

#[test]
fn stacks_the_parts_of_a_table_line_of_several_lines_in_whole_dots() {
    // `thinThickThinMediumGap` at 3 pt: thin lines and gaps of 1.5 pt, 12.5 dots of 0.12 pt,
    // and the line of 3 pt, 25 dots. Each part takes whole dots, 12, 12, 25, 12 and 12, one after
    // the other from the first line's top; on the test device's dots of 0.24 pt, 6, 6, 13, 6 and 6.
    let body = table(
        r#"<w:tblBorders><w:top w:val="thinThickThinMediumGap" w:sz="24"/></w:tblBorders>"#,
        &[2000],
        &[("", &[&p("a")])],
    );
    for target in crate::profile::testing::Machine::all() {
        let profile = target.profile().unwrap();
        let quirks = profile.quirks();
        let device = profile.device();
        let list = pass_with(
            &body,
            (NORMAL, None),
            None,
            Numbering::default(),
            (device, quirks),
        )
        .list;
        let mut lines: Vec<(Length, Length)> = list.pages()[0]
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Rect(r) if r.width > r.height => Some((r.y, r.height)),
                _ => None,
            })
            .collect();
        lines.sort();
        lines.dedup();
        let first = lines[0].0;
        let (thin, thick) = match target {
            crate::profile::testing::Machine::TestDevice => (6, 13),
            crate::profile::testing::Machine::Word => (12, 25),
        };
        assert_eq!(
            lines,
            [
                (first, device.dots(thin)),
                (first + device.dots(2 * thin), device.dots(thick)),
                (first + device.dots(3 * thin + thick), device.dots(thin)),
            ],
            "{target}"
        );
    }
}

/// A table of one column of 2,000 twips with the rows `rows`, whose lines below and between
/// its rows are 3 pt (25 dots) wide, on pages `height` twips high below a top margin of 1,134
/// twips and above a bottom margin of 1,000 twips.
fn lined_table(rows: &[(&str, &[&str])], height: u32) -> String {
    lined_table_below(rows, height, 1134)
}

/// The table of [`lined_table`] below a top margin of `top` twips.
fn lined_table_below(rows: &[(&str, &[&str])], height: u32, top: u32) -> String {
    let line = r#"w:val="single" w:sz="24""#;
    table(
        &format!("<w:tblBorders><w:bottom {line}/><w:insideH {line}/></w:tblBorders>"),
        &[2000],
        rows,
    ) + &format!(
        r#"<w:sectPr><w:pgSz w:w="12240" w:h="{height}"/><w:pgMar w:top="{top}" w:right="1440" w:bottom="1000" w:left="1440"/></w:sectPr>"#
    )
}

/// A cell's paragraphs of one exact line of 240 twips each, with the texts `texts`.
fn exact_lines(texts: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut lines = String::new();
    for text in texts {
        let _ = write!(
            lines,
            r#"<w:p><w:pPr><w:spacing w:line="240" w:lineRule="exact"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        );
    }
    lines
}

#[test]
fn ends_the_first_part_of_a_split_row_at_the_dot_of_the_rest_of_its_last_line() {
    // On a page of 2,800 twips a cell of four exact lines of 240 twips splits after its
    // second line, which ends at 1,614 twips, exactly half a dot past a whole dot, and so
    // does the end of the line of 3 pt (25 dots) below the part. That line lies at the dot of
    // the line between two rows of two such lines each on a page that holds them, which a
    // target that enters whole twips in whole 1/4096 pt rounds by the rest of the margin.
    let split = lined_table(&[("", &[&exact_lines(&["a", "a", "a", "b"])])], 2800);
    let held = lined_table(
        &[
            ("", &[&exact_lines(&["a", "a"])]),
            ("", &[&exact_lines(&["a", "b"])]),
        ],
        15840,
    );
    let foot = Length::from_twips(1134 + 480).unwrap();
    let mut rested = false;
    for target in crate::profile::testing::Machine::all() {
        let device = target.profile().unwrap().device();
        let lines = tops_near(&held, target, foot);
        assert_eq!(lines.len(), 1, "{target}");
        assert_eq!(tops_near(&split, target, foot), lines, "{target}");
        rested |= lines[0] != device.snap(foot);
    }
    assert!(rested);
}

#[test]
fn carries_the_rest_of_a_split_rows_last_part_to_the_rows_below_it() {
    // The cell's last line goes on at the next page's top margin, below which a row of
    // exactly 240 twips follows. The lines below the part, at 1,374 twips, and below that
    // row, at 1,614 twips, lie at the dots of the lines of a table of the same two rows at the
    // top margin of a page, where the rows carry the rest of the margin.
    let row = r#"<w:cantSplit/><w:trHeight w:val="240" w:hRule="exact"/>"#;
    let split = lined_table(
        &[("", &[&exact_lines(&["a", "a", "b"])]), (row, &[&p("c")])],
        2800,
    );
    let held = lined_table(&[("", &[&exact_lines(&["b"])]), (row, &[&p("c")])], 15840);
    let mut rested = false;
    for target in crate::profile::testing::Machine::all() {
        let device = target.profile().unwrap().device();
        for end in [1134 + 240, 1134 + 480] {
            let near = Length::from_twips(end).unwrap();
            let lines = tops_near(&held, target, near);
            assert_eq!(lines.len(), 1, "{target} {end}");
            assert_eq!(
                tops_near_on(&split, target, 1, near),
                lines,
                "{target} {end}"
            );
            rested |= lines[0] != device.snap(near);
        }
    }
    assert!(rested);
}

#[test]
fn carries_the_rests_of_a_split_rows_top_into_its_cells() {
    // Below a top margin of 892 twips, a rest of 0.4 of a part, a row of exactly 242 twips,
    // another 0.4, and the line of 3 pt (60 twips) below it start a row of exact lines at
    // 1,194 twips, a length from the page's top whose own rest is -0.2 of a part. The row's
    // cells carry the sum of the rests, 0.8, as the cells of a row that does not split carry
    // it. So the line below the part that ends after two lines, at 1,674 twips on half a dot,
    // lies at the dot of the line below the same two lines in a row that stays whole, which
    // on a target that enters whole twips in whole 1/4096 pt is not the dot of the line of a
    // table at a top margin of 1,194 twips.
    let first = r#"<w:cantSplit/><w:trHeight w:val="242" w:hRule="exact"/>"#;
    let split = lined_table_below(
        &[
            (first, &[&p("c")]),
            ("", &[&exact_lines(&["a", "a", "a", "b"])]),
        ],
        2800,
        892,
    );
    let (c, upper, lower) = (p("c"), exact_lines(&["a", "a"]), exact_lines(&["a", "b"]));
    let held = lined_table_below(
        &[(first, &[&c]), ("", &[&upper]), ("", &[&lower])],
        15840,
        892,
    );
    let alone = lined_table_below(&[("", &[&upper]), ("", &[&lower])], 15840, 1194);
    let foot = Length::from_twips(1194 + 480).unwrap();
    let mut apart = false;
    for target in crate::profile::testing::Machine::all() {
        let lines = tops_near(&held, target, foot);
        assert_eq!(lines.len(), 1, "{target}");
        assert_eq!(tops_near(&split, target, foot), lines, "{target}");
        apart |= tops_near(&alone, target, foot) != lines;
    }
    assert!(apart);
}
