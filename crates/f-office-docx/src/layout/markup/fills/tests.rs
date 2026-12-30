//! The fills of the comments' ranges on the pages, and their brackets.

use f_office_paint::{GroupPlaces, Item, PathCommand, Point, Rect};
use f_office_units::Length;

use crate::params::{BRACKET_LINE, CLOSING_BRACKET_GAP, OPENING_BRACKET_GAP};
use crate::testing::WordParts;

/// The page's size and margins of the test documents.
const SECTION: &str = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#;

/// A run of `text`, with its spaces kept.
fn run(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

/// The fills, and the count of the brackets, on the first page of the document of `body`, whose
/// comments part holds the comment 1, on `target` with all markup. The body has no comment
/// reference, so that the page shows no balloon and prints at its own size: its rectangles are the
/// fills, which no other item of these pages draws.
fn fills(body: &str, target: crate::profile::testing::Machine) -> (Vec<Rect>, usize) {
    let items = items(body, target);
    let brackets = items
        .iter()
        .filter(|item| matches!(item, Item::Group(group) if group.places == GroupPlaces::Points))
        .count();
    let fills = items
        .into_iter()
        .filter_map(|item| match item {
            Item::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect();
    (fills, brackets)
}

/// The items on the first page of the document of `body`, whose comments part holds the
/// comment 1, on `target` with all markup.
fn items(body: &str, target: crate::profile::testing::Machine) -> Vec<Item> {
    let comments = r#"<w:comment w:id="1" w:author="Ann"><w:p/></w:comment>"#;
    let bytes = crate::testing::docx(&format!("{body}{SECTION}"))
        .word_part(
            "rIdComments",
            "comments",
            "comments.xml",
            "comments",
            comments,
        )
        .zip()
        .unwrap();
    let package = f_office_opc::Package::open(&bytes, &f_office_opc::Limits::default()).unwrap();
    let options = crate::Options {
        configuration: target.configuration(),
        overrides: target.overrides(),
        markup_mode: crate::revisions::MarkupMode::AllMarkup,
        ..crate::Options::default()
    };
    let pages = crate::layout(
        &package,
        (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
        &options,
    )
    .unwrap()
    .value;
    pages.pages()[0].items().to_vec()
}

/// The fill of the comment's range and the brackets on the first page of the document of `body` on
/// `target`, as for [`items`]: each
/// bracket's bar and serifs, the bounds of each, left, top, right and bottom.
fn pixel_brackets(
    body: &str,
    target: crate::profile::testing::Machine,
) -> (Rect, Vec<[[Length; 4]; 3]>) {
    let items = items(body, target);
    let fill = items
        .iter()
        .find_map(|item| match item {
            Item::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .unwrap();
    let bounds = |item: &Item| {
        let Item::Path(path) = item else {
            panic!("{item:?}");
        };
        let points: Vec<Point> = path.commands.iter().flat_map(PathCommand::points).collect();
        let (xs, ys) = (points.iter().map(|p| p.x), points.iter().map(|p| p.y));
        [
            xs.clone().min().unwrap(),
            ys.clone().min().unwrap(),
            xs.max().unwrap(),
            ys.max().unwrap(),
        ]
    };
    let brackets = items
        .iter()
        .filter_map(|item| match item {
            Item::Group(group) if group.places == GroupPlaces::Points => Some(group),
            _ => None,
        })
        .map(|group| {
            assert_eq!(group.items.len(), 3, "{group:?}");
            [
                bounds(&group.items[0]),
                bounds(&group.items[1]),
                bounds(&group.items[2]),
            ]
        })
        .collect();
    (fill, brackets)
}

/// The fill of a range over the last word of a paragraph and the text `end` after it, on `target`,
/// from the paragraph's properties `ppr`.
fn last_word_fill(ppr: &str, end: &str, target: crate::profile::testing::Machine) -> Rect {
    let body = format!(
        r#"<w:p><w:pPr>{ppr}</w:pPr>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/></w:p>"#,
        run("aaa "),
        run(&format!("bbb{end}"))
    );
    let (fills, brackets) = fills(&body, target);
    assert_eq!((fills.len(), brackets), (1, 2), "{target:?}");
    fills[0].clone()
}

#[test]
fn fills_a_range_on_its_line_without_the_spaces_at_the_line_end() {
    for target in crate::profile::testing::Machine::all() {
        let fill = |end| last_word_fill("", end, target);
        // The two fills agree within a dot, to which the end of the text rounds.
        let (spaced, plain) = (fill(" "), fill(""));
        assert_eq!(
            Rect {
                width: plain.width,
                ..spaced.clone()
            },
            plain,
            "{target:?}"
        );
        let apart = (spaced.width - plain.width).units().abs();
        assert!(apart <= crate::grid::DOT, "{target:?} {apart}");
    }
}

#[test]
fn fills_the_text_of_a_double_line_and_the_whole_box_of_an_exact_one() {
    for target in crate::profile::testing::Machine::all() {
        let height = |rule: &str| last_word_fill(rule, " ", target).height;
        let single = height("");
        let double = height(r#"<w:spacing w:line="480" w:lineRule="auto"/>"#);
        assert_eq!(double, single, "{target:?}");
        let exact = height(r#"<w:spacing w:line="600" w:lineRule="exact"/>"#);
        assert_eq!(Some(exact), Length::from_points(30), "{target:?}");
    }
}

#[test]
fn fills_a_range_without_the_space_before_its_reference_at_the_paragraph_end() {
    let reference = r#"<w:r><w:commentReference w:id="1"/></w:r>"#;
    let inside = format!(
        r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/>{reference}</w:p>"#,
        run("aaa "),
        run("bbb ")
    );
    let outside = format!(
        r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/>{}{reference}</w:p>"#,
        run("aaa "),
        run("bbb"),
        run(" ")
    );
    for target in crate::profile::testing::Machine::all() {
        let page = fills(&inside, target);
        assert!(!page.0.is_empty(), "{target:?}");
        assert_eq!(page, fills(&outside, target), "{target:?}");
    }
}

#[test]
fn fills_nothing_of_an_empty_range() {
    let body = format!(
        r#"<w:p>{}<w:commentRangeStart w:id="1"/><w:commentRangeEnd w:id="1"/>{}</w:p>"#,
        run("aaa "),
        run("bbb")
    );
    for target in crate::profile::testing::Machine::all() {
        assert_eq!(fills(&body, target), (Vec::new(), 0), "{target:?}");
    }
}

#[test]
fn brackets_a_range_over_paragraphs_at_its_first_and_its_last_line() {
    let body = format!(
        r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}</w:p><w:p>{}<w:commentRangeEnd w:id="1"/>{}</w:p>"#,
        run("aaa "),
        run("bbb"),
        run("ccc"),
        run(" ddd")
    );
    for target in crate::profile::testing::Machine::all() {
        let (fills, _) = fills(&body, target);
        assert_eq!(fills.len(), 2, "{target:?}");
        let (first, last) = (&fills[0], &fills[1]);
        assert!(first.y < last.y, "{target:?}");
        // The opening bracket stands at the start of the first fill, and the closing one after the
        // end of the last.
        let (_, brackets) = pixel_brackets(&body, target);
        let [[opening, ..], [closing, ..]] = brackets.as_slice() else {
            panic!("{target:?} {brackets:?}");
        };
        assert!(opening[0] < first.x && first.y < opening[3], "{target:?}");
        assert!(closing[2] > last.x + last.width, "{target:?}");
        assert!(closing[1] < last.y + last.height && opening[3] < last.y + last.height);
    }
}

/// A length of `hundredths` hundredths of a point, the tolerance of the writer's offsets.
fn hundredths(hundredths: i64) -> Length {
    Length::from_units(hundredths * Length::UNITS_PER_POINT / 100)
}

#[test]
fn draws_pixel_bars_outside_the_fill_with_serifs_into_the_range() {
    let body = format!(
        r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/>{}</w:p>"#,
        run("aaa "),
        run("bbb"),
        run(" ccc")
    );
    for target in crate::profile::testing::Machine::all() {
        let (fill, brackets) = pixel_brackets(&body, target);
        let [opening, closing] = brackets.as_slice() else {
            panic!("{target:?} {brackets:?}");
        };
        let opening_left = fill.x - OPENING_BRACKET_GAP;
        let closing_left = fill.x + fill.width + CLOSING_BRACKET_GAP;
        check_pixel_bracket(opening, (opening_left, true), &fill, target);
        check_pixel_bracket(closing, (closing_left, false), &fill, target);
    }
}

/// Checks a bracket of the kind `PixelBar`, its bar's and serifs' bounds `bracket`, against its
/// bar's left edge `left`, whether it opens the range, and the range's fill `fill`.
fn check_pixel_bracket(
    bracket: &[[Length; 4]; 3],
    (left, opening): (Length, bool),
    fill: &Rect,
    target: crate::profile::testing::Machine,
) {
    let near = |a: Length, b: Length| (a - b).units().abs() <= hundredths(1).units();
    let [bar, top, bottom] = bracket;
    assert!(near(bar[0], left), "{target:?} {bracket:?} {fill:?}");
    assert!(
        near(bar[2] - bar[0], BRACKET_LINE),
        "{target:?} {bracket:?}"
    );
    // The bar lies inside the fill's height, and the serifs reach past its ends and into the
    // range.
    assert!(
        bar[1] > fill.y && bar[3] < fill.y + fill.height,
        "{target:?}"
    );
    assert!(
        top[1] < bar[1] && bottom[3] > bar[3],
        "{target:?} {bracket:?}"
    );
    for serif in [top, bottom] {
        let reach = if opening {
            serif[2] - bar[2]
        } else {
            bar[0] - serif[0]
        };
        assert!(reach > Length::ZERO, "{target:?} {bracket:?}");
    }
}

#[test]
fn closes_a_pixel_bar_after_the_space_that_the_fill_leaves_out() {
    let range = |text: &str| {
        format!(
            r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/></w:p>"#,
            run("aaa "),
            run(text)
        )
    };
    for target in crate::profile::testing::Machine::all() {
        let (word_fill, word) = pixel_brackets(&range("bbb"), target);
        let (space_fill, space) = pixel_brackets(&range("bbb "), target);
        // The fill stops at the word in both, to a part of a dot; the closing bar follows the
        // range's space.
        let right = |fill: &Rect| fill.x + fill.width;
        let apart = (right(&word_fill) - right(&space_fill)).units().abs();
        assert!(apart < hundredths(10).units(), "{target:?}");
        let (word_bar, space_bar) = (word[1][0], space[1][0]);
        assert!(
            space_bar[0] > word_bar[2],
            "{target:?} {word_bar:?} {space_bar:?}"
        );
        assert_eq!(word[0], space[0], "{target:?}");
    }
}

#[test]
fn raises_pixel_bars_with_the_line_s_tallest_run_outside_the_range() {
    let line = |after: &str| {
        format!(
            r#"<w:p>{}<w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/>{after}</w:p>"#,
            run("aaa "),
            run("bbb")
        )
    };
    let tall =
        r#"<w:r><w:rPr><w:sz w:val="48"/></w:rPr><w:t xml:space="preserve"> ccc</w:t></w:r>"#;
    for target in crate::profile::testing::Machine::all() {
        let (_, plain) = pixel_brackets(&line(&run(" ccc")), target);
        let (_, raised) = pixel_brackets(&line(tall), target);
        let (plain, raised) = (plain[0][0], raised[0][0]);
        // The bar takes the tall run's heights in whole pixels, though the run lies outside the
        // range.
        assert!(
            raised[3] - raised[1] > plain[3] - plain[1],
            "{target:?} {plain:?} {raised:?}"
        );
    }
}

/// A document with a comment whose thread is resolved as `resolved` says, a deleted word and a
/// change of formatting.
fn reviewed(resolved: bool) -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:commentRangeStart w:id="1"/>{}<w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r><w:del w:id="2" w:author="Ann"><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:rPr><w:b/><w:rPrChange w:id="3" w:author="Ann"><w:rPr/></w:rPrChange></w:rPr><w:t>bold</w:t></w:r></w:p>{SECTION}"#,
        run("aaa ")
    );
    let comments = r#"<w:comment w:id="1" w:author="Ann"><w:p xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" w14:paraId="A1"><w:r><w:t>note</w:t></w:r></w:p></w:comment>"#;
    let done = u8::from(resolved);
    let extended = format!(
        r#"<w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:commentEx w15:paraId="A1" w15:done="{done}"/></w15:commentsEx>"#
    );
    crate::testing::docx(&body)
        .word_part(
            "rIdComments",
            "comments",
            "comments.xml",
            "comments",
            comments,
        )
        .relationship(
            "word/document.xml",
            "rIdExtended",
            "http://schemas.microsoft.com/office/2011/relationships/commentsExtended",
            "commentsExtended.xml",
        )
        .part("word/commentsExtended.xml", extended)
        .zip()
        .unwrap()
}

/// The pages of the document of [`reviewed`] in the markup mode `mode`.
fn marked_up(mode: crate::revisions::MarkupMode, resolved: bool) -> crate::LaidOut {
    let bytes = reviewed(resolved);
    let package = f_office_opc::Package::open(&bytes, &f_office_opc::Limits::default()).unwrap();
    let options = crate::Options {
        markup_mode: mode,
        ..crate::Options::base()
    };
    crate::layout_with_fonts(
        &package,
        (&crate::layout::testing::Fake, &crate::ArtPictures::new()),
        &options,
    )
    .unwrap()
    .value
}

/// The filled boxes of the first page.
fn rects(laid: &crate::LaidOut) -> Vec<Rect> {
    let items = laid.list.pages()[0].items().iter();
    items
        .filter_map(|item| match item {
            Item::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .collect()
}

/// Whether the first page has the gray markup area and its lines are scaled to make room for it.
fn markup_area(laid: &crate::LaidOut) -> (bool, bool) {
    let gray = rects(laid)
        .iter()
        .any(|rect| rect.color == super::super::GRAY);
    let scaled = laid.lines.iter().any(|line| line.markup_scale.is_some());
    (gray, scaled)
}

/// Whether the deleted word shows on the page, where its revision then has a box.
fn shows_the_deletion(laid: &crate::LaidOut) -> bool {
    laid.revisions
        .iter()
        .any(|revision| revision.text == "gone" && !revision.boxes.is_empty())
}

/// The inline mode shows the deleted text as all markup does, on a page of its own size with
/// nothing beside it. All markup prints Word's area with the balloons, also of a resolved comment.
#[test]
fn the_inline_mode_shows_the_changes_without_the_markup_area() {
    use crate::revisions::MarkupMode::{AllMarkup, InlineMarkup, NoMarkup};
    for resolved in [false, true] {
        let balloons = marked_up(AllMarkup, resolved);
        let inline = marked_up(InlineMarkup, resolved);
        assert_eq!(markup_area(&balloons), (true, true), "{resolved}");
        assert_eq!(markup_area(&inline), (false, false), "{resolved}");
        assert!(shows_the_deletion(&balloons) && shows_the_deletion(&inline));
    }
    let left = |mode| marked_up(mode, false).lines[0].text.left;
    assert_eq!(left(InlineMarkup), left(NoMarkup), "the page's own margin");
}

/// The inline mode highlights a comment until its thread is resolved, and all markup prints the
/// range of a resolved comment as that of an open one.
#[test]
fn the_inline_mode_highlights_the_open_comments_alone() {
    use crate::revisions::MarkupMode::{AllMarkup, InlineMarkup};
    let count = |mode, resolved| rects(&marked_up(mode, resolved)).len();
    assert_eq!(count(InlineMarkup, false), count(InlineMarkup, true) + 1);
    assert_eq!(count(AllMarkup, false), count(AllMarkup, true));
}

/// The pages of an editable layout in the inline mode have no fill, which its view draws in the
/// color that the engine gives: a print of the same file has the fill in that color.
#[test]
fn the_inline_pages_of_an_editable_layout_leave_the_highlight_to_their_view() {
    let options = crate::Options {
        markup_mode: crate::revisions::MarkupMode::InlineMarkup,
        ..crate::Options::base()
    };
    let resources = (
        &f_office_fonts::FontDb::default(),
        &crate::ArtPictures::new(),
    );
    let engine =
        crate::EditableLayoutEngine::open_bytes(&reviewed(false), options, resources, None)
            .unwrap();
    let [red, green, blue] = engine.comment_fill("Ann");
    let fill = super::super::rgb([red, green, blue]);
    let filled = |items: &[Item]| {
        let fills = items
            .iter()
            .filter(|item| matches!(item, Item::Rect(rect) if rect.color == fill));
        fills.count()
    };
    let print = marked_up(crate::revisions::MarkupMode::InlineMarkup, false);
    assert_eq!(filled(print.list.pages()[0].items()), 1);
    assert_eq!(filled(engine.pages()[0].items()), 0);
}
