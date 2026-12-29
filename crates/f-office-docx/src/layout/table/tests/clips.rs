//! The clips of table cells (quirk `CellClip`).

use f_office_paint::{DisplayList, Group, GroupPlaces, Item, PathCommand};

use crate::grid::DOT;
use crate::layout::testing::{
    SINGLE, filler, find_all, marked, on_base_with, p, pass_with, rects, table,
};
use crate::numbering::Numbering;
use crate::quirks::{CellClip, TableLines};

/// A table of one exact row of 20 pt whose one cell holds three lines of text, which cross the
/// row's bottom, with lines on every side, then a paragraph after the table, on a device that
/// draws table lines as `lines` says.
fn cut_cell(clip: CellClip, lines: TableLines) -> DisplayList {
    let borders = format!(
        "<w:tblBorders><w:top {SINGLE}/><w:left {SINGLE}/><w:bottom {SINGLE}/><w:right {SINGLE}/></w:tblBorders>"
    );
    let cell = p("a") + &p("b") + &p("c");
    let row = r#"<w:trHeight w:val="400" w:hRule="exact"/>"#;
    let body = table(&borders, &[2880], &[(row, &[&cell])]) + &p("d");
    let (device, quirks) = on_base_with(|p| p.with_variant(clip).with_variant(lines));
    pass_with(
        &body,
        ("", None),
        None,
        Numbering::default(),
        (device, quirks),
    )
    .list
}

/// The groups of the first page that have a clip.
fn clipped_groups(list: &DisplayList) -> Vec<&Group> {
    list.pages()[0]
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Group(group) if group.clip.is_some() => Some(group),
            _ => None,
        })
        .collect()
}

/// The box around the points of a group's clip, in device dots: left, top, right and bottom.
fn clip_box(group: &Group) -> (i64, i64, i64, i64) {
    let points: Vec<_> = group
        .clip
        .iter()
        .flat_map(|clip| &clip.commands)
        .filter_map(|command| match command {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p),
            _ => None,
        })
        .collect();
    let dots = |v: f_office_units::Length| v.units() / DOT;
    (
        points.iter().map(|p| dots(p.x)).min().unwrap(),
        points.iter().map(|p| dots(p.y)).min().unwrap(),
        points.iter().map(|p| dots(p.x)).max().unwrap(),
        points.iter().map(|p| dots(p.y)).max().unwrap(),
    )
}

#[test]
fn a_target_that_cuts_a_cell_groups_its_content_under_a_clip_on_the_inner_edges_of_its_lines() {
    for lines in [TableLines::RoundsStarts, TableLines::RoundsCenters] {
        cut_on_the_inner_edges(&cut_cell(CellClip::InsideLines, lines));
    }
}

fn cut_on_the_inner_edges(list: &DisplayList) {
    let groups = clipped_groups(list);
    assert_eq!(groups.len(), 1);
    let (left, top, right, bottom) = clip_box(groups[0]);
    // The lines of the table: the top and the bottom line run across, the left and the right
    // line down.
    let lines = rects(list, 0);
    let across: Vec<_> = lines.iter().filter(|r| r.2 > r.3).collect();
    let down: Vec<_> = lines.iter().filter(|r| r.3 > r.2).collect();
    let (top_line, bottom_line) = (
        across.iter().min_by_key(|r| r.1),
        across.iter().max_by_key(|r| r.1),
    );
    let (left_line, right_line) = (
        down.iter().min_by_key(|r| r.0),
        down.iter().max_by_key(|r| r.0),
    );
    assert_eq!(top, top_line.map(|r| r.1 + r.3).unwrap());
    assert_eq!(bottom, bottom_line.map(|r| r.1).unwrap());
    assert_eq!(left, left_line.map(|r| r.0 + r.2).unwrap());
    assert_eq!(right, right_line.map(|r| r.0).unwrap());
    // The third line of the cell lies below the row and its clip; the paragraph after the
    // table lies in no group.
    let (_, _, c) = find_all(list, 'c')[0];
    assert!(c > bottom);
    assert!(list.pages()[0].items().iter().any(|item| matches!(
        item,
        Item::Glyphs(run) if run.text.contains('d')
    )));
}

/// The table of [`cut_cell`] with margins of 144 twips, 30 dots, at the top and the bottom of
/// its cell and no line below it, on a target that cuts each cell.
fn cut_cell_with_margins() -> DisplayList {
    let props = concat!(
        r#"<w:tblBorders><w:top w:val="single" w:sz="6"/><w:left w:val="single" w:sz="6"/>"#,
        r#"<w:right w:val="single" w:sz="6"/></w:tblBorders><w:tblCellMar>"#,
        r#"<w:top w:w="144" w:type="dxa"/><w:bottom w:w="144" w:type="dxa"/></w:tblCellMar>"#,
    );
    let cell = p("a") + &p("b") + &p("c");
    let row = r#"<w:trHeight w:val="400" w:hRule="exact"/>"#;
    let body = table(props, &[2880], &[(row, &[&cell])]) + &p("d");
    let (device, quirks) = on_base_with(|p| {
        p.with_variant(CellClip::InsideLines)
            .with_variant(TableLines::RoundsStarts)
    });
    pass_with(
        &body,
        ("", None),
        None,
        Numbering::default(),
        (device, quirks),
    )
    .list
}

#[test]
fn a_cut_cell_with_margins_keeps_its_clip_to_its_text_area() {
    let list = cut_cell_with_margins();
    let groups = clipped_groups(&list);
    assert_eq!(groups.len(), 1);
    let (_, top, _, bottom) = clip_box(groups[0]);
    let lines = rects(&list, 0);
    let top_line = lines.iter().filter(|r| r.2 > r.3).min_by_key(|r| r.1);
    let left = lines.iter().filter(|r| r.3 > r.2).map(|r| r.0).min();
    // The left line starts with a head down to the content's top; its last piece ends at the
    // row's bottom.
    let left_end = (lines.iter())
        .filter(|r| r.3 > r.2 && Some(r.0) == left)
        .map(|r| r.1 + r.3)
        .max();
    // The clip runs from the top line's inner edge plus the top margin down to the row's
    // bottom, where the left line ends, less the bottom margin.
    let margin = 30;
    assert_eq!(top, top_line.map(|r| r.1 + r.3 + margin).unwrap());
    assert_eq!(bottom, left_end.unwrap() - margin);
    let (_, _, c) = find_all(&list, 'c')[0];
    assert!(c > bottom);
}

/// A table without lines of one column of 2880 twips below one line of filler, whose one row
/// has no set height and whose cell holds three lines that start 1200 twips left of its text,
/// on a target that cuts each cell. A line is 200 twips, 83 1/3 dots, so the row runs from 1640
/// twips down to 2240 twips, and both lie a third of a dot past a whole dot.
fn row_without_lines() -> DisplayList {
    let body = filler(1) + &table("", &[2880], &[("", &[&past(3)])]);
    let (device, quirks) = on_base_with(|p| {
        p.with_variant(CellClip::InsideLines)
            .with_variant(TableLines::RoundsStarts)
    });
    pass_with(
        &body,
        ("", None),
        None,
        Numbering::default(),
        (device, quirks),
    )
    .list
}

/// The top and the bottom of the points of a group's clip, in layout units.
fn clip_top_and_bottom(group: &Group) -> (i64, i64) {
    let downs: Vec<i64> = group
        .clip
        .iter()
        .flat_map(|clip| &clip.commands)
        .filter_map(|command| match command {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p.y.units()),
            _ => None,
        })
        .collect();
    (
        downs.iter().copied().min().unwrap(),
        downs.iter().copied().max().unwrap(),
    )
}

#[test]
fn a_target_that_cuts_a_cell_puts_the_top_and_the_bottom_of_a_clip_without_lines_on_the_device_grid()
 {
    let list = row_without_lines();
    let groups = clipped_groups(&list);
    assert_eq!(groups.len(), 1);
    let (top, bottom) = clip_top_and_bottom(groups[0]);
    let twips = |twips| f_office_units::Length::from_twips(twips).unwrap().units();
    // The row's top and bottom, each on the nearest dot of the device.
    for (edge, row) in [(top, twips(1640)), (bottom, twips(2240))] {
        assert_eq!(edge % DOT, 0);
        assert!((edge - row).abs() <= DOT / 2);
    }
}

/// A table of three columns of 2000 twips with lines on every side and inside, below 58 lines
/// of filler, whose rows of an exact 400 twips do not split. The middle column's cell merges
/// over rows 2 to 5, and its six lines start 1200 twips left of its text. A page holds 64 lines
/// of 200 twips: the table starts at 13040 twips, rows 1 to 3 fit above 14400, and rows 4 and 5
/// start the next page, where the merged cell carries the lines that its part on the first
/// page does not hold.
fn split_merged_cell(clip: CellClip) -> DisplayList {
    let past: String = "abcdef"
        .chars()
        .map(|ch| marked(r#"<w:ind w:left="-1200"/>"#, &ch.to_string()))
        .collect();
    let start = format!(r#"<w:tcPr><w:vMerge w:val="restart"/></w:tcPr>{past}"#);
    let on = "<w:tcPr><w:vMerge/></w:tcPr><w:p/>";
    let empty = "<w:p/>";
    let row = r#"<w:cantSplit/><w:trHeight w:val="400" w:hRule="exact"/>"#;
    let rows: &[(&str, &[&str])] = &[
        (row, &[empty, empty, empty]),
        (row, &[empty, &start, empty]),
        (row, &[empty, on, empty]),
        (row, &[empty, on, empty]),
        (row, &[empty, on, empty]),
    ];
    lined_table(clip, rows)
}

/// The layout, on a target that cuts cells as `clip` says, of a table of three columns of 2000
/// twips with single lines on every side and inside and the rows `rows`, below 58 lines of
/// filler. A page holds 64 lines of 200 twips, so the table starts 1360 twips above the foot of
/// the first page.
fn lined_table(clip: CellClip, rows: &[(&str, &[&str])]) -> DisplayList {
    let lines = ["top", "left", "bottom", "right", "insideH", "insideV"]
        .map(|name| format!("<w:{name} {SINGLE}/>"))
        .concat();
    let body = filler(58)
        + &table(
            &format!("<w:tblBorders>{lines}</w:tblBorders>"),
            &[2000, 2000, 2000],
            rows,
        );
    let (device, quirks) =
        on_base_with(|p| p.with_variant(clip).with_variant(TableLines::RoundsStarts));
    pass_with(
        &body,
        ("", None),
        None,
        Numbering::default(),
        (device, quirks),
    )
    .list
}

/// `lines` paragraphs of `a`, each starting 1200 twips left of its cell's text.
fn past(lines: usize) -> String {
    (0..lines)
        .map(|_| marked(r#"<w:ind w:left="-1200"/>"#, "a"))
        .collect()
}

/// A table as [`lined_table`] makes it, whose first and last rows have an exact height of 400
/// twips and do not split. The middle cell of the row between them holds `middle`; the row has
/// no set height, so when `middle` is tall it splits at the foot of the first page and goes on
/// on the pages after it.
fn split_row(clip: CellClip, middle: &str) -> DisplayList {
    let empty = "<w:p/>";
    let row = r#"<w:cantSplit/><w:trHeight w:val="400" w:hRule="exact"/>"#;
    let rows: &[(&str, &[&str])] = &[
        (row, &[empty, empty, empty]),
        ("", &[empty, middle, empty]),
        (row, &[empty, empty, empty]),
    ];
    lined_table(clip, rows)
}

/// The lines across page `page` of `list`, as their tops and heights, from top to bottom, each
/// once.
fn sorted_across(list: &DisplayList, page: usize) -> Vec<(i64, i64)> {
    let mut across = across_lines(list, page);
    across.sort_unstable();
    across.dedup();
    across
}

/// The clipped group of page `page` that holds a glyph of the character `ch`.
fn group_holding(list: &DisplayList, page: usize, ch: char) -> Option<&Group> {
    list.pages()[page]
        .items()
        .iter()
        .find_map(|item| match item {
            Item::Group(group)
                if group.clip.is_some()
                    && group.items.iter().any(
                        |inner| matches!(inner, Item::Glyphs(run) if run.text.contains(ch)),
                    ) =>
            {
                Some(group)
            }
            _ => None,
        })
}

/// The lines down page `page` of `list`, as their left edges and widths, from left to right.
fn down_lines(list: &DisplayList, page: usize) -> Vec<(i64, i64)> {
    let mut downs: Vec<_> = (rects(list, page).into_iter())
        .filter(|r| r.3 > r.2)
        .map(|r| (r.0, r.2))
        .collect();
    downs.sort_unstable();
    downs.dedup();
    downs
}

/// The lines across page `page` of `list`, as their tops and heights.
fn across_lines(list: &DisplayList, page: usize) -> Vec<(i64, i64)> {
    (rects(list, page).into_iter())
        .filter(|r| r.2 > r.3)
        .map(|r| (r.1, r.3))
        .collect()
}

/// The box of the clip that holds the glyph of `ch` on page `page` of `list`, whose sides are
/// the inner edges of the lines down the middle column, the second and the third line down the
/// page, and which cuts the glyph, which stands left of it.
fn middle_clip(list: &DisplayList, page: usize, ch: char) -> (i64, i64, i64, i64) {
    let Some(clip) = group_holding(list, page, ch).map(clip_box) else {
        panic!("no clip holds {ch} on page {page}");
    };
    let downs = down_lines(list, page);
    assert_eq!(clip.0, downs[1].0 + downs[1].1, "page {page}");
    assert_eq!(clip.2, downs[2].0, "page {page}");
    assert!(find_all(list, ch)[0].1 / DOT < clip.0, "page {page}");
    clip
}

#[test]
fn a_target_that_cuts_a_cell_cuts_each_page_part_of_a_merged_cell_that_a_page_break_splits() {
    let list = split_merged_cell(CellClip::InsideLines);
    // The merged cell's first line stands on the first page, its last line on the next.
    assert_eq!(find_all(&list, 'a')[0].0, 0);
    assert_eq!(find_all(&list, 'f')[0].0, 1);
    // The part on the first page ends where the line at the page's foot starts.
    let (_, _, _, bottom) = middle_clip(&list, 0, 'a');
    let foot = across_lines(&list, 0).iter().map(|r| r.0).max();
    assert_eq!(Some(bottom), foot);
    // The part on the next page starts below the line at the page's top.
    let (_, top, _, _) = middle_clip(&list, 1, 'f');
    let head = across_lines(&list, 1).into_iter().min_by_key(|r| r.0);
    assert_eq!(Some(top), head.map(|r| r.0 + r.1));
    // A target that does not cut cells puts the same glyphs in the same places, uncut.
    let uncut = split_merged_cell(CellClip::Unclipped);
    assert_eq!(clipped_groups(&uncut), Vec::<&Group>::new());
    for ch in ['a', 'd', 'e', 'f'] {
        assert_eq!(find_all(&list, ch), find_all(&uncut, ch));
    }
}

#[test]
fn a_target_that_cuts_a_cell_cuts_both_parts_of_a_row_that_splits() {
    let list = split_row(CellClip::InsideLines, &past(12));
    assert!(find_all(&list, 'a').iter().any(|glyph| glyph.0 == 1));
    // The part on the first page ends where the line at the page's foot starts.
    let (_, _, _, bottom) = middle_clip(&list, 0, 'a');
    assert_eq!(Some(bottom), sorted_across(&list, 0).last().map(|r| r.0));
    // The part on the next page starts below the line at the page's top and ends where the
    // row's own bottom line starts.
    let (_, top, _, bottom) = middle_clip(&list, 1, 'a');
    let across = sorted_across(&list, 1);
    assert_eq!(top, across[0].0 + across[0].1);
    assert_eq!(bottom, across[1].0);
    // A target that does not cut cells puts the same glyphs in the same places, uncut.
    let uncut = split_row(CellClip::Unclipped, &past(12));
    assert_eq!(clipped_groups(&uncut), Vec::<&Group>::new());
    assert_eq!(find_all(&list, 'a'), find_all(&uncut, 'a'));
}

/// Whether a clipped group among the items of page `page` of `list` has the sides of the
/// middle column's cell: the inner edges of the second and the third line down the page.
fn cuts_the_middle_cell(list: &DisplayList, page: usize) -> bool {
    let downs = down_lines(list, page);
    let sides = (downs[1].0 + downs[1].1, downs[2].0);
    (list.pages()[page].items().iter())
        .filter_map(|item| match item {
            Item::Group(group) if group.clip.is_some() => Some(clip_box(group)),
            _ => None,
        })
        .any(|clip| (clip.0, clip.2) == sides)
}

/// A nested table without lines, 400 twips in from the middle cell's text, whose one cell
/// holds 80 lines of `a` that start 1200 twips left of its text: its row goes on over three
/// pages.
fn long_nested_table() -> String {
    table(
        r#"<w:tblInd w:w="400" w:type="dxa"/>"#,
        &[1000],
        &[("", &[&past(80)])],
    )
}

/// Whether `group`, or a group inside it, holds a glyph of the character `ch`.
fn holds(group: &Group, ch: char) -> bool {
    group.items.iter().any(|item| match item {
        Item::Glyphs(run) => run.text.contains(ch),
        Item::Group(inner) => holds(inner, ch),
        _ => false,
    })
}

#[test]
fn a_target_that_cuts_a_cell_leaves_uncut_each_part_of_a_split_row_whose_cell_leads_with_a_table() {
    // The middle cell starts with the nested table, which goes on over three pages: in each
    // part, the rows of the table that open it lie outside the cell's clip, which opens at the
    // cell's first paragraph, and no part of the cell is cut at its sides.
    let middle = long_nested_table() + "<w:p/>";
    let list = split_row(CellClip::InsideLines, &middle);
    assert!(find_all(&list, 'a').iter().any(|glyph| glyph.0 == 2));
    for page in 0..3 {
        assert!(!cuts_the_middle_cell(&list, page), "page {page}");
    }
    let uncut = split_row(CellClip::Unclipped, &middle);
    assert_eq!(find_all(&list, 'a'), find_all(&uncut, 'a'));
}

#[test]
fn a_target_that_cuts_a_cell_opens_its_clip_in_each_part_of_a_split_row_at_its_own_text() {
    // The middle cell starts with a line of `b`, then holds the nested table, and ends with a
    // line of `c`, both lines 1200 twips left of its text. The part on the first page opens
    // with `b`, and its clip holds the table's rows there too.
    let middle = marked(r#"<w:ind w:left="-1200"/>"#, "b")
        + &long_nested_table()
        + &marked(r#"<w:ind w:left="-1200"/>"#, "c");
    let list = split_row(CellClip::InsideLines, &middle);
    assert_eq!(find_all(&list, 'b')[0].0, 0);
    middle_clip(&list, 0, 'b');
    assert!(group_holding(&list, 0, 'b').is_some_and(|group| holds(group, 'a')));
    opened_at_own_text_after_the_table(&list);
    let uncut = split_row(CellClip::Unclipped, &middle);
    for ch in ['a', 'b', 'c'] {
        assert_eq!(find_all(&list, ch), find_all(&uncut, ch));
    }
}

/// The parts after the first of the middle cell of the test above open with the nested
/// table's rows, which lie outside the cell's clip: the part on the middle page holds no text
/// of the cell, and the clip of the part on the third page opens at `c`, below the table's
/// last rows there.
fn opened_at_own_text_after_the_table(list: &DisplayList) {
    let third = 2;
    assert_eq!(find_all(list, 'c')[0].0, third);
    assert!(!cuts_the_middle_cell(list, 1));
    middle_clip(list, third, 'c');
    assert!(group_holding(list, third, 'c').is_some_and(|group| !holds(group, 'a')));
    assert!(find_all(list, 'a').iter().any(|glyph| glyph.0 == third));
}

#[test]
fn a_target_that_cuts_a_cell_cuts_each_middle_part_of_a_row_over_three_pages() {
    let list = split_row(CellClip::InsideLines, &past(80));
    assert!(find_all(&list, 'a').iter().any(|glyph| glyph.0 == 2));
    // The part on the middle page runs from below the line at its top down to where the line
    // at its foot starts.
    let (_, top, _, bottom) = middle_clip(&list, 1, 'a');
    let across = sorted_across(&list, 1);
    assert_eq!(top, across[0].0 + across[0].1);
    assert_eq!(Some(bottom), across.last().map(|r| r.0));
    // The first and the last parts are cut at the same sides.
    middle_clip(&list, 0, 'a');
    middle_clip(&list, 2, 'a');
}

#[test]
fn a_target_that_does_not_cut_a_cell_draws_its_content_without_a_clip() {
    let cut = cut_cell(CellClip::InsideLines, TableLines::RoundsStarts);
    let uncut = cut_cell(CellClip::Unclipped, TableLines::RoundsStarts);
    assert_eq!(clipped_groups(&uncut), Vec::<&Group>::new());
    // The clip moves nothing.
    for ch in ['a', 'b', 'c', 'd'] {
        assert_eq!(find_all(&cut, ch), find_all(&uncut, ch));
    }
}

#[test]
fn cell_clip_snaps_inline_picture_edges_to_device_dots_including_zero_cell_spacing() {
    // Minimal 16x12 8-bit RGB PNG header (`IHDR` chunk) for layout natural-size reading.
    const TINY_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        0, 16, 0, 0, 0, 12, 8, 2, 0, 0, 0, 0, 0, 0, 0,
    ];
    let cell_with_image = |cx: u32, cy: u32, ind: &str| {
        format!(
            concat!(
                r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0"/>{}</w:pPr>"#,
                r#"<w:r><w:drawing xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
                r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
                r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                r#"<wp:inline><wp:extent cx="{}" cy="{}"/>"#,
                r#"<a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="img1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"#,
                r#"</wp:inline></w:drawing></w:r></w:p>"#,
            ),
            ind, cx, cy
        )
    };
    let layout_with_cell_clip = |tbl: &str| {
        let xml = format!(
            r#"{tbl}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#
        );
        let zip = crate::testing::docx(&xml)
            .relationship(crate::testing::DOCUMENT, "img1", "image", "media/pic.png")
            .part("word/media/pic.png", TINY_PNG.to_vec())
            .zip()
            .unwrap();
        let pkg = f_office_opc::Package::open(&zip, &f_office_opc::Limits::default()).unwrap();
        let opts = crate::Options {
            overrides: crate::profile::Overrides::default()
                .with_quirk("CellClip", "InsideLines")
                .with_quirk("TableLines", "RoundsCenters"),
            ..crate::Options::default()
        };
        crate::layout(
            &pkg,
            (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
            &opts,
        )
        .unwrap()
        .value
    };
    // Unbordered fixed cell with tblInd=1 twip (left = 72.05 pt -> snaps to 600 dots = 72.00 pt),
    // col width 2005 twips (right = 172.30 pt -> snaps to 1436 dots = 172.32 pt), and exact row
    // height 603 twips (bottom = 102.15 pt -> snaps to 851 dots = 102.12 pt). `clip_box` reports
    // coordinates in `DOT` (`2` 600-DPI dots).
    let noborder = table(
        r#"<w:tblInd w:w="1" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#,
        &[2005],
        &[(
            r#"<w:trHeight w:val="603" w:hRule="exact"/>"#,
            &[&cell_with_image(
                1_400_000,
                635_000,
                r#"<w:ind w:left="-120"/>"#,
            )],
        )],
    );
    let list = layout_with_cell_clip(&noborder);
    let pic_group = clipped_groups(&list)
        .into_iter()
        .find(|g| g.places == GroupPlaces::Page)
        .expect("expected page-placed cell picture clip group");
    assert_eq!(clip_box(pic_group), (300, 300, 718, 425));

    // Spaced table with w:tblCellSpacing w:w="0" still clips inline pictures inside its cell box
    // without creating a GroupPlaces::Cell around text/fills.
    let spaced = table(
        r#"<w:tblCellSpacing w:w="0" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblBorders><w:top w:val="single" w:sz="12"/><w:left w:val="single" w:sz="12"/><w:bottom w:val="single" w:sz="12"/><w:right w:val="single" w:sz="12"/></w:tblBorders><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#,
        &[2000],
        &[("", &[&cell_with_image(1_460_500, 508_000, "")])],
    );
    let list = layout_with_cell_clip(&spaced);
    assert!(
        clipped_groups(&list)
            .iter()
            .any(|g| g.places == GroupPlaces::Page),
        "spaced table cell must clip overhanging inline picture"
    );
    assert!(
        clipped_groups(&list)
            .iter()
            .all(|g| g.places != GroupPlaces::Cell),
        "spaced table cell must not add a GroupPlaces::Cell text clip"
    );
}
