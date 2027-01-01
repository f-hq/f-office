//! The change bars beside the lines, with the records of earlier properties in the definitions.

use f_office_opc::{Limits, Package};
use f_office_paint::Item;
use f_office_units::Length;

use crate::revisions::MarkupMode;
use crate::testing::{self, WordParts as _};

/// The attributes of the records of earlier properties of the tests below.
const RECORD: &str = r#"w:id="1" w:author="Author A" w:date="2026-01-02T03:04:00Z""#;

/// The change bars on the first page of a document of one paragraph whose styles part holds
/// `styles`, and whose paragraph takes the first level of the list `numbering` when it is
/// there, read with the markup `mode`: the rectangles as wide as a change bar, which nothing
/// else on that page draws.
fn change_bars(styles: &str, numbering: Option<&str>, mode: MarkupMode) -> usize {
    let list = if numbering.is_some() {
        r#"<w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>"#
    } else {
        ""
    };
    let body = format!(
        r#"<w:p>{list}<w:r><w:t>one</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#
    );
    let mut builder =
        testing::docx(&body).word_part("s1", "styles", "styles.xml", "styles", styles);
    if let Some(numbering) = numbering {
        builder = builder.word_part("n1", "numbering", "numbering.xml", "numbering", numbering);
    }
    let bytes = builder.zip().unwrap();
    let package = Package::open(&bytes, &Limits::default()).unwrap();
    let options = crate::Options {
        markup_mode: mode,
        ..crate::Options::default()
    };
    let pages = crate::layout(
        &package,
        (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
        &options,
    )
    .unwrap()
    .value;
    let width = Length::from_units(crate::params::CHANGE_BAR_WIDTH * crate::grid::DOT);
    pages.pages()[0]
        .items()
        .iter()
        .filter(|item| matches!(item, Item::Rect(rect) if rect.width == width))
        .count()
}

#[test]
fn a_print_without_markup_takes_the_changes_of_the_styles_and_the_list_levels() {
    // The run properties of `Normal` and of a list's first level, each with a record of its
    // earlier properties.
    let normal = format!(
        r#"<w:docDefaults><w:rPrDefault/><w:pPrDefault/></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:sz w:val="22"/><w:rPrChange {RECORD}><w:rPr><w:sz w:val="24"/></w:rPr></w:rPrChange></w:rPr></w:style>"#
    );
    let level = format!(
        r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:rPr><w:b/><w:rPrChange {RECORD}><w:rPr/></w:rPrChange></w:rPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#
    );
    let cases = [
        (normal.as_str(), None),
        (testing::PLAIN_STYLES, Some(level.as_str())),
    ];
    for (styles, numbering) in cases {
        assert_eq!(
            change_bars(styles, numbering, MarkupMode::NoMarkup),
            0,
            "{numbering:?}"
        );
        assert_eq!(
            change_bars(styles, numbering, MarkupMode::AllMarkup),
            1,
            "{numbering:?}"
        );
    }
}

/// A drawing of a picture 100 pt wide and `height` points high that `holder` places.
fn picture(height: i64, floats: bool) -> String {
    let (width, height) = (1_270_000, height * 12_700);
    let graphic = format!(
        r#"<wp:docPr id="1" name="Picture"/><wp:cNvGraphicFramePr/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name=""/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="image"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width}" cy="{height}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
    );
    let extent = format!(r#"<wp:extent cx="{width}" cy="{height}"/>"#);
    if floats {
        format!(
            r#"<w:drawing xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:anchor simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>2540000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>{extent}<wp:wrapNone/>{graphic}</wp:anchor></w:drawing>"#
        )
    } else {
        format!(
            r#"<w:drawing xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:inline>{extent}{graphic}</wp:inline></w:drawing>"#
        )
    }
}

/// The rectangles on the page of a paragraph with "one" and, in the element `change`, a run with
/// the properties `props` and the drawing `drawing`.
fn rects(change: &str, props: &str, drawing: &str) -> Vec<f_office_paint::Rect> {
    let run = format!("<w:r><w:rPr>{props}</w:rPr>{drawing}</w:r>");
    let run = if change.is_empty() {
        run
    } else {
        format!("<w:{change} {RECORD}>{run}</w:{change}>")
    };
    let body = format!(
        r#"<w:p><w:r><w:t>one</w:t></w:r>{run}</w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#
    );
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[
        0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89,
    ]);
    let bytes = testing::docx(&body)
        .relationship("word/document.xml", "image", "image", "media/image1.png")
        .part("word/media/image1.png", png)
        .zip()
        .unwrap();
    let package = Package::open(&bytes, &Limits::default()).unwrap();
    let pages = crate::layout(
        &package,
        (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
        &crate::Options {
            markup_mode: MarkupMode::AllMarkup,
            ..crate::Options::default()
        },
    )
    .unwrap()
    .value;
    let items = pages.pages()[0].items().iter();
    items
        .filter_map(|item| match item {
            Item::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .collect()
}

/// Whether `rect` is a line as thick as the one through a removed picture, on a device of any
/// resolution, and long as the picture.
fn through_picture(rect: &f_office_paint::Rect) -> bool {
    let line = crate::params::REMOVED_PICTURE_LINE;
    let dot = Length::from_units(crate::grid::DOT);
    rect.height > line - dot && rect.height < line + dot && rect.width > line * 20
}

/// How many of `rects` are lines as thick as the one through a removed picture, and how many are
/// change bars.
fn lines_and_bars(rects: &[f_office_paint::Rect]) -> (usize, usize) {
    let bar = Length::from_units(crate::params::CHANGE_BAR_WIDTH * crate::grid::DOT);
    (
        rects.iter().filter(|rect| through_picture(rect)).count(),
        rects.iter().filter(|rect| rect.width == bar).count(),
    )
}

#[test]
fn a_removed_picture_in_line_has_a_line_through_its_middle_and_a_bar() {
    for (change, props, floats, expected) in [
        ("del", "", false, (1, 1)),
        ("moveFrom", "", false, (1, 1)),
        ("ins", "", false, (0, 1)),
        ("", "", false, (0, 0)),
        ("", "<w:strike/>", false, (0, 0)),
        ("del", "", true, (0, 1)),
        ("", "", true, (0, 0)),
    ] {
        let found = lines_and_bars(&rects(change, props, &picture(36, floats)));
        assert_eq!(found, expected, "{change} {props} {floats}");
    }
}

/// Word's lines on pictures of these heights stand at the middle less half the line.
#[test]
fn the_line_through_a_removed_picture_stands_at_its_middle_at_every_height() {
    let tops: Vec<Length> = [36, 72, 120]
        .into_iter()
        .map(|height| {
            let rects = rects("del", "", &picture(height, false));
            rects.iter().find(|rect| through_picture(rect)).unwrap().y
        })
        .collect();
    // The top of the first line of the page stays, so the middle goes down by half the growth.
    let dot = Length::from_units(crate::grid::DOT);
    let near = |found: Length, points: i64| {
        let expected = Length::from_emus(points * 12_700).unwrap();
        (found - expected).max(expected - found) <= dot
    };
    assert!(near(tops[1] - tops[0], 18), "{tops:?}");
    assert!(near(tops[2] - tops[1], 24), "{tops:?}");
}

/// The change bars of the first page of a document of the blocks `body`, in the markup `mode`,
/// each as its top and its height in points.
fn bars_of(body: &str, mode: MarkupMode) -> Vec<(f64, f64)> {
    let body = format!(
        r#"{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#
    );
    let bytes = testing::docx(&body).zip().unwrap();
    let package = Package::open(&bytes, &Limits::default()).unwrap();
    let options = crate::Options {
        markup_mode: mode,
        ..crate::Options::default()
    };
    let pages = crate::layout(
        &package,
        (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
        &options,
    )
    .unwrap()
    .value;
    let width = Length::from_units(crate::params::CHANGE_BAR_WIDTH * crate::grid::DOT);
    pages.pages()[0]
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Rect(rect) if rect.width == width => {
                Some((rect.y.points_f64(), rect.height.points_f64()))
            }
            _ => None,
        })
        .collect()
}

/// A table of one column of three rows 40 pt high, the second with the change `mark`.
fn table_of_a_tracked_row(mark: &str) -> String {
    let row = |mark: &str, text: &str| {
        format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="800" w:hRule="exact"/>{mark}</w:trPr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc></w:tr>"#
        )
    };
    let rows = [row("", "a"), row(mark, "b"), row("", "c")].concat();
    format!(r#"<w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl><w:p/>"#)
}

#[test]
fn a_screen_shows_a_change_bar_beside_the_whole_of_a_tracked_row() {
    let inserted = table_of_a_tracked_row(&format!("<w:ins {RECORD}/>"));
    let deleted = table_of_a_tracked_row(&format!("<w:del {RECORD}/>"));
    for body in [&inserted, &deleted] {
        let bars = bars_of(body, MarkupMode::InlineMarkup);
        assert_eq!(bars.len(), 1, "{bars:?}");
        assert!((bars[0].1 - 40.0).abs() < 0.5, "{bars:?}");
        assert!((bars[0].0 - 112.0).abs() < 0.5, "{bars:?}");
        // A print marks the lines of the row's text alone, and nothing of this row's changed.
        assert_eq!(bars_of(body, MarkupMode::AllMarkup), []);
        assert_eq!(bars_of(body, MarkupMode::NoMarkup), []);
    }
    let simple = bars_of(&inserted, MarkupMode::SimpleMarkup);
    assert_eq!(simple, bars_of(&inserted, MarkupMode::InlineMarkup));
}

#[test]
fn simple_markup_marks_what_stays_after_a_deletion() {
    let whole = |text: &str| {
        format!(
            "<w:p><w:pPr><w:rPr><w:del {RECORD}/></w:rPr></w:pPr><w:del {RECORD}><w:r><w:delText>{text}</w:delText></w:r></w:del></w:p>"
        )
    };
    let plain = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let tops = |body: &str| -> Vec<f64> {
        bars_of(body, MarkupMode::SimpleMarkup)
            .into_iter()
            .map(|(top, _)| top)
            .collect()
    };
    let line = tops(&format!(
        "<w:p><w:ins {RECORD}><w:r><w:t>a</w:t></w:r></w:ins></w:p>"
    ));
    assert_eq!(line.len(), 1);
    // The paragraph after the deleted one, or the one before it at the end.
    assert_eq!(tops(&[whole("a"), plain("b"), plain("c")].concat()), line);
    // The row after the deleted one.
    let table = table_of_a_tracked_row(&format!("<w:del {RECORD}/>"));
    assert_eq!(tops(&table).len(), 1);
    assert_eq!(tops(&[plain("a"), plain("b")].concat()), Vec::<f64>::new());
}

#[test]
fn the_bar_of_a_line_in_a_table_cell_stands_outside_the_clip_of_the_cell() {
    let inserted = format!("<w:ins {RECORD}><w:r><w:t>c</w:t></w:r></w:ins>");
    let body = table_of_a_tracked_row("").replace("<w:r><w:t>c</w:t></w:r>", &inserted);
    for mode in [
        MarkupMode::AllMarkup,
        MarkupMode::InlineMarkup,
        MarkupMode::SimpleMarkup,
    ] {
        assert_eq!(bars_of(&body, mode).len(), 1, "{mode:?}");
    }
    assert_eq!(bars_of(&body, MarkupMode::NoMarkup), []);
}
