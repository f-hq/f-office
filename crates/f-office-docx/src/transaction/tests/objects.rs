//! Tests of the edits of a drawing: each on a drawing as Word writes it, by the markup that it
//! writes and what the source then says of the drawing, with the package checked and the edit
//! undone and redone.

use f_office_opc::Limits;
use f_office_paint::ImageFormat;
use f_office_units::{Edges, Length};
use f_office_xml::NodeKey;

use super::super::markup::elements;
use super::super::objects::properties;
use super::super::{
    ChangeScope, Edit, EditPosition, EditRange, HeaderPages, HistoryMode, ImageFile, ObjectFile,
    ObjectKind, ObjectMarkup, ObjectOrder, ObjectPart, ObjectPlace, ObjectProperties, ObjectWrap,
    PasteFormat, Refusal, RevisionMark, SourceDocument, TrackedChangeKind,
};
use super::package::{
    Applied, all_paragraphs, apply_checked, apply_checked_by, body, open, part_text, word_package,
};
use crate::ns::{W, WP};
use crate::testing::WordParts;
use crate::text_source::Affinity;

const INCH: i64 = 914_400;

/// The graphic of a picture of two inches by one, with the crop `crop` and the turn `turn`.
fn graphic(crop: &str, turn: &str) -> String {
    format!(
        concat!(
            r#"<wp:cNvGraphicFramePr/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#,
            r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name=""/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip r:embed="rIdPicture"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm{turn}><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
            r#"</pic:pic></a:graphicData></a:graphic>"#,
        ),
        crop = crop,
        turn = turn
    )
}

/// The drawing `id` in line with the text.
pub(super) fn inline(id: u32) -> String {
    format!(
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1828800" cy="914400"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{id}" name="Picture {id}" descr="old"/>{}</wp:inline></w:drawing>"#,
        graphic("", "")
    )
}

/// The drawing `id` that floats at an inch from the margins with the wrap `wrap` at the place
/// `order` of the order of the drawings.
pub(super) fn anchor(id: u32, order: u32, wrap: &str) -> String {
    format!(
        concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="{order}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="margin"><wp:align>left</wp:align></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="margin"><wp:posOffset>914400</wp:posOffset></wp:positionV><wp:extent cx="1828800" cy="914400"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            r#"{wrap}<wp:docPr id="{id}" name="Picture {id}"/>{graphic}</wp:anchor></w:drawing>"#,
        ),
        order = order,
        id = id,
        wrap = wrap,
        graphic = graphic("", "")
    )
}

/// A package whose body holds `paragraphs`, with the file of their pictures.
pub(super) fn package(paragraphs: &str) -> Vec<u8> {
    word_package(paragraphs, |builder| {
        builder
            .relationship("word/document.xml", "rIdPicture", "image", "media/old.png")
            .part("word/media/old.png", png())
    })
}

/// The bytes of a PNG file of one pixel's header.
pub(super) fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
    bytes.extend_from_slice(&[0x1F, 0x15, 0xC4, 0x89]);
    bytes
}

/// The drawings of the main part, in the order of the document.
pub(super) fn drawings(source: &SourceDocument) -> Vec<NodeKey> {
    let part = source.main();
    let mut found = Vec::new();
    for paragraph in all_paragraphs(source) {
        let mut stack = vec![paragraph];
        while let Some(node) = stack.pop() {
            if part.is(node, W, "drawing") {
                found.push(node);
                continue;
            }
            let mut children: Vec<NodeKey> = part.children(node).collect();
            children.reverse();
            stack.extend(children);
        }
    }
    found
}

/// What the source says of its drawing `index`.
pub(super) fn seen(source: &SourceDocument, index: usize) -> ObjectProperties {
    properties(source.main(), drawings(source)[index]).unwrap()
}

/// `inches` hundredths of an inch.
pub(super) fn inches(inches: i64) -> Length {
    Length::from_emus(inches * INCH / 100).unwrap()
}

/// The package of a paragraph with an inline picture between two words, with the edit that
/// `edit` makes of the picture applied and checked.
fn inline_edited(edit: impl FnOnce(NodeKey, NodeKey) -> Edit) -> Applied {
    let original = package(&format!(
        "<w:p><w:r><w:t>one</w:t></w:r><w:r>{}</w:r><w:r><w:t>two</w:t></w:r></w:p>",
        inline(1)
    ));
    apply_checked(&original, |source| {
        vec![edit(drawings(source)[0], all_paragraphs(source)[0])]
    })
}

#[test]
fn a_resized_drawing_takes_the_size_in_its_frame_and_in_its_picture() {
    let applied = inline_edited(|object, _| Edit::ResizeObject {
        object,
        width: inches(150),
        height: inches(75),
    });
    let markup = body(&applied.source);
    assert!(markup.contains(r#"<wp:extent cx="1371600" cy="685800"/>"#));
    assert!(markup.contains(r#"<a:ext cx="1371600" cy="685800"/>"#));
    assert_eq!(seen(&applied.source, 0).width, inches(150));
}

#[test]
fn a_turned_drawing_keeps_room_for_its_corners_and_loses_it_when_it_turns_back() {
    let applied = inline_edited(|object, _| Edit::RotateObject {
        object,
        rotation: 45 * 60_000,
    });
    let markup = body(&applied.source);
    assert!(markup.contains(r#"<a:xfrm rot="2700000">"#), "{markup}");
    // At 45 degrees the box is the frame on its side, one inch by two; the bounds are three
    // inches over the square root of two on both sides.
    let bounds = 3.0 * 914_400.0 / 2.0_f64.sqrt();
    let effect = markup.find("<wp:effectExtent").unwrap();
    let markup_part = &markup[effect..];
    let read = |local: &str| -> f64 {
        let from = markup_part.find(&format!(" {local}=\"")).unwrap() + local.len() + 3;
        let text = &markup_part[from..];
        text[..text.find('"').unwrap()].parse().unwrap()
    };
    assert!((read("l") - (bounds - 914_400.0) / 2.0).abs() < 2.0);
    assert!((read("t") - (bounds - 1_828_800.0) / 2.0).abs() < 2.0);
    let mut source = applied.source;
    let object = drawings(&source)[0];
    let back = Edit::RotateObject {
        object,
        rotation: 360 * 60_000,
    };
    source.apply(&[back], None, HistoryMode::New).unwrap();
    let markup = body(&source);
    assert!(markup.contains(r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#));
    assert!(markup.contains("<a:xfrm><a:off"));
}

#[test]
fn a_drawing_in_line_floats_at_its_place_and_goes_back_in_line() {
    let applied = inline_edited(|object, paragraph| Edit::SetObjectWrap {
        object,
        wrap: ObjectWrap::Square,
        at: Some(ObjectPlace::WithText {
            paragraph,
            left: inches(50),
            top: inches(25),
        }),
    });
    let markup = body(&applied.source);
    assert!(
        markup.contains(concat!(
            r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251658240" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>457200</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>228600</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="1828800" cy="914400"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr"#,
        )),
        "{markup}"
    );
    let mut source = applied.source;
    let paragraph = all_paragraphs(&source)[0];
    assert_eq!(source.text(paragraph).unwrap().text(), "onetwo");
    let own = seen(&source, 0);
    assert_eq!((own.wrap, own.moves_with_text), (ObjectWrap::Square, true));
    let object = drawings(&source)[0];
    let back = Edit::SetObjectWrap {
        object,
        wrap: ObjectWrap::InLine,
        at: None,
    };
    source.apply(&[back], None, HistoryMode::New).unwrap();
    assert_eq!(source.text(paragraph).unwrap().text(), "one\u{FFFC}two");
    assert_eq!(drawings(&source), [object], "the drawing keeps its key");
    assert_eq!(seen(&source, 0).wrap, ObjectWrap::InLine);
}

#[test]
fn a_floating_drawing_takes_each_wrap_that_floats() {
    for (wrap, markup) in [
        (
            ObjectWrap::Square,
            r#"<wp:wrapSquare wrapText="bothSides"/>"#,
        ),
        (
            ObjectWrap::Tight,
            r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="0"><wp:start x="0" y="0"/><wp:lineTo x="0" y="21600"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon></wp:wrapTight>"#,
        ),
        (ObjectWrap::Through, "<wp:wrapThrough "),
        (ObjectWrap::TopAndBottom, "<wp:wrapTopAndBottom/>"),
        (ObjectWrap::Behind, "<wp:wrapNone/>"),
        (ObjectWrap::InFront, "<wp:wrapNone/>"),
    ] {
        let original = package(&format!(
            "<w:p><w:r>{}</w:r><w:r><w:t>one</w:t></w:r></w:p>",
            anchor(1, 5, "<wp:wrapNone/>")
        ));
        let applied = apply_checked(&original, |source| {
            vec![Edit::SetObjectWrap {
                object: drawings(source)[0],
                wrap,
                at: None,
            }]
        });
        assert_eq!(seen(&applied.source, 0).wrap, wrap);
        let written = body(&applied.source);
        assert!(written.contains(markup), "{written}");
        assert!(
            written.contains("<wp:align>left</wp:align>"),
            "its place stays"
        );
    }
}

#[test]
fn a_floating_drawing_moves_to_another_paragraph_or_to_a_fixed_place() {
    let original = package(&format!(
        "<w:p><w:r><w:t>one</w:t>{}<w:t>two</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>next</w:t></w:r></w:p>",
        anchor(1, 5, "<wp:wrapNone/>")
    ));
    let applied = apply_checked(&original, |source| {
        vec![Edit::MoveObject {
            object: drawings(source)[0],
            to: ObjectPlace::WithText {
                paragraph: all_paragraphs(source)[1],
                left: inches(-10),
                top: inches(10),
            },
        }]
    });
    let markup = body(&applied.source);
    assert!(markup.starts_with(
        r#"<w:p><w:r><w:t>one</w:t></w:r><w:r><w:t>two</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing>"#
    ), "{markup}");
    assert!(markup.contains("<wp:posOffset>-91440</wp:posOffset>"));
    assert!(seen(&applied.source, 0).moves_with_text);
    let fixed = apply_checked(&original, |source| {
        vec![Edit::MoveObject {
            object: drawings(source)[0],
            to: ObjectPlace::OnPage {
                paragraph: all_paragraphs(source)[0],
                left: inches(200),
                top: inches(300),
            },
        }]
    });
    assert!(!seen(&fixed.source, 0).moves_with_text);
    assert!(body(&fixed.source).contains(
        r#"<wp:positionV relativeFrom="page"><wp:posOffset>2743200</wp:posOffset></wp:positionV>"#
    ));
}

#[test]
fn an_inline_drawing_moves_along_the_text() {
    let applied = inline_edited(|object, paragraph| Edit::MoveObject {
        object,
        to: ObjectPlace::InText(EditPosition::new(
            paragraph,
            "one\u{FFFC}tw".len(),
            Affinity::After,
        )),
    });
    let paragraph = all_paragraphs(&applied.source)[0];
    assert_eq!(
        applied.source.text(paragraph).unwrap().text(),
        "onetw\u{FFFC}o"
    );
}

#[test]
fn a_crop_cuts_the_picture_and_a_crop_of_nothing_shows_it_whole() {
    let crop = Edges {
        left: 25_000,
        top: 0,
        right: 0,
        bottom: 10_000,
    };
    let applied = inline_edited(|object, _| Edit::CropPicture {
        object,
        crop,
        width: inches(150),
        height: inches(90),
    });
    assert_eq!(seen(&applied.source, 0).crop, crop);
    let markup = body(&applied.source);
    assert!(markup.contains(r#"<a:srcRect l="25000" b="10000"/><a:stretch>"#));
    let mut source = applied.source;
    let object = drawings(&source)[0];
    let whole = Edit::CropPicture {
        object,
        crop: Edges::default(),
        width: inches(200),
        height: inches(100),
    };
    source.apply(&[whole], None, HistoryMode::New).unwrap();
    assert!(!body(&source).contains("srcRect"));
    let gone = Edit::CropPicture {
        object,
        crop: Edges {
            left: 50_000,
            right: 50_000,
            ..Edges::default()
        },
        width: inches(200),
        height: inches(100),
    };
    assert_eq!(
        source.apply(&[gone], None, HistoryMode::New).unwrap_err(),
        Refusal::InvalidValue
    );
}

/// The places of three floating drawings in their order after the drawing `index` moves by
/// `order`, where the first two had one place.
fn reordered(index: usize, order: ObjectOrder) -> Vec<u32> {
    let drawings_of = |orders: [u32; 3]| -> String {
        (1..)
            .zip(orders)
            .map(|(id, order)| format!("<w:r>{}</w:r>", anchor(id, order, "<wp:wrapNone/>")))
            .collect::<Vec<_>>()
            .concat()
    };
    let original = package(&format!("<w:p>{}</w:p>", drawings_of([7, 7, 9])));
    let applied = apply_checked(&original, |source| {
        vec![Edit::ReorderObject {
            object: drawings(source)[index],
            order,
        }]
    });
    (0..3)
        .map(|index| seen(&applied.source, index).order)
        .collect()
}

#[test]
fn a_drawing_moves_in_the_order_by_one_or_to_an_end() {
    assert_eq!(reordered(0, ObjectOrder::Forward), [8, 7, 9]);
    assert_eq!(reordered(0, ObjectOrder::Front), [9, 7, 8]);
    assert_eq!(reordered(2, ObjectOrder::Backward), [7, 9, 8]);
    assert_eq!(reordered(2, ObjectOrder::Back), [8, 9, 7]);
    assert_eq!(reordered(2, ObjectOrder::Front), [7, 7, 9]);
}

/// A text box is a shape that holds text of its own, and a picture holds none.
#[test]
fn a_text_box_holds_text_and_a_picture_holds_none() {
    let source = open(&package(&format!(
        "<w:p><w:r>{}</w:r><w:r>{}</w:r></w:p>",
        crate::testing::text_box("Inside"),
        inline(1)
    )));
    let text_box = seen(&source, 0);
    assert_eq!(text_box.kind, ObjectKind::Shape);
    assert!(text_box.holds_text);
    let picture = seen(&source, 1);
    assert_eq!(picture.kind, ObjectKind::Picture);
    assert!(!picture.holds_text);
}

#[test]
fn a_description_is_set_and_removed() {
    let applied = inline_edited(|object, _| Edit::SetAltText {
        object,
        text: "A <red> square".to_owned(),
    });
    assert_eq!(seen(&applied.source, 0).alt, "A <red> square");
    let applied = inline_edited(|object, _| Edit::SetAltText {
        object,
        text: String::new(),
    });
    assert!(!body(&applied.source).contains("descr"));
}

#[test]
fn another_picture_keeps_the_width_and_drops_the_old_file_s_relationship() {
    let file = ImageFile::new(ImageFormat::Png, png(), (inches(100), inches(100))).unwrap();
    let applied = inline_edited(|object, _| Edit::ReplacePicture { object, file });
    let own = seen(&applied.source, 0);
    assert_eq!((own.width, own.height), (inches(200), inches(200)));
    assert_eq!(own.kind, ObjectKind::Picture);
    let relationships = part_text(&applied.bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(!relationships.contains("rIdPicture"), "{relationships}");
    assert!(relationships.contains("media/image1.png"));
}

#[test]
fn a_deleted_drawing_goes_with_its_run() {
    let applied = inline_edited(|object, _| Edit::DeleteObject { object });
    assert_eq!(
        body(&applied.source),
        "<w:p><w:r><w:t>one</w:t></w:r><w:r><w:t>two</w:t></w:r></w:p>"
    );
}

/// A package that tracks its changes, whose paragraph holds a picture in the run of its text.
fn tracked() -> Vec<u8> {
    let paragraph = format!(
        "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>one</w:t>{}<w:t>two</w:t></w:r></w:p>",
        inline(1)
    );
    word_package(&paragraph, |builder| {
        builder
            .relationship("word/document.xml", "rIdPicture", "image", "media/old.png")
            .part("word/media/old.png", png())
            .word_part(
                "rIdSettings",
                "settings",
                "settings.xml",
                "settings",
                "<w:trackRevisions/>",
            )
    })
}

#[test]
fn a_tracked_deletion_marks_the_drawing_and_keeps_its_picture() {
    let applied = apply_checked_by(&tracked(), Some("Ada"), |source| {
        vec![Edit::DeleteObject {
            object: drawings(source)[0],
        }]
    });
    let markup = body(&applied.source);
    assert!(markup.starts_with(
        r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>one</w:t></w:r><w:del w:id="0" w:author="Ada"><w:r><w:rPr><w:b/></w:rPr><w:drawing>"#
    ), "{markup}");
    assert!(
        markup.ends_with(
            "</w:drawing></w:r></w:del><w:r><w:rPr><w:b/></w:rPr><w:t>two</w:t></w:r></w:p>"
        ),
        "{markup}"
    );
    assert!(seen(&applied.source, 0).deleted);
}

/// A package whose only paragraph holds deleted text, two deleted floating drawings and an
/// inserted one between the texts, each a tracked change of its own.
fn tracked_floating() -> Vec<u8> {
    let changed = |local: &str, id: u32, content: String| {
        format!(r#"<w:{local} w:id="{id}" w:author="Bob"><w:r>{content}</w:r></w:{local}>"#)
    };
    package(&format!(
        "<w:p>{}{}{}{}{}</w:p>",
        changed("del", 1, "<w:delText>ab</w:delText>".to_owned()),
        changed("del", 2, anchor(2, 5, "<wp:wrapNone/>")),
        changed("del", 3, anchor(3, 6, "<wp:wrapNone/>")),
        changed("ins", 4, anchor(4, 7, "<wp:wrapNone/>")),
        changed("del", 5, "<w:delText>cd</w:delText>".to_owned()),
    ))
}

/// The list of changes names a suggested floating drawing after the text of its paragraph,
/// wherever its run stands, and two of them from the back to the front.
#[test]
fn a_change_of_a_floating_drawing_comes_after_those_of_the_text_beside_it() {
    let wrap = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let change = |id: u32, run: &str| {
        format!(r#"<w:ins w:id="{id}" w:author="Ada"><w:r>{run}</w:r></w:ins>"#)
    };
    let text = change(1, "<w:t>new</w:t>");
    let back = change(2, &anchor(1, 10, wrap));
    let front = change(3, &anchor(2, 20, wrap));
    for runs in [
        [&text, &back, &front],
        [&front, &text, &back],
        [&back, &front, &text],
    ] {
        let runs = runs.map(String::as_str).concat();
        let source = open(&package(&format!("<w:p>{runs}</w:p>")));
        let order = |change: &super::super::TrackedChange| match change.scope() {
            ChangeScope::Drawing(drawing) => source.object_properties(drawing).unwrap().order,
            _ => 0,
        };
        let orders: Vec<u32> = source.tracked_changes().iter().map(order).collect();
        assert_eq!(orders, [0, 10, 20]);
    }
}

#[test]
fn each_tracked_floating_drawing_is_a_change_of_its_own_and_its_review_leaves_the_others() {
    let package = tracked_floating();
    let source = open(&package);
    let drawn = drawings(&source);
    let changes = source.tracked_changes();
    let listed: Vec<_> = changes
        .iter()
        .map(|change| (change.kind, change.text.as_str(), change.scope()))
        .collect();
    assert_eq!(
        listed,
        [
            (TrackedChangeKind::Deletion, "abcd", ChangeScope::Text),
            (
                TrackedChangeKind::Deletion,
                "\u{fffc}",
                ChangeScope::Drawing(drawn[0])
            ),
            (
                TrackedChangeKind::Deletion,
                "\u{fffc}",
                ChangeScope::Drawing(drawn[1])
            ),
            (
                TrackedChangeKind::Insertion,
                "\u{fffc}",
                ChangeScope::Drawing(drawn[2])
            ),
        ]
    );
    // What stays of the changes and of the drawings after the review of each change.
    for (index, accept, numbers) in [
        (0, true, vec![2, 3, 4]),
        (0, false, vec![2, 3, 4]),
        (1, true, vec![3, 4]),
        (2, false, vec![2, 3, 4]),
        (3, true, vec![2, 3, 4]),
        (3, false, vec![2, 3]),
    ] {
        let applied = apply_checked(&package, |source| {
            let change = &source.tracked_changes()[index];
            let (range, scope) = (change.shown, Some(change.scope()));
            vec![if accept {
                Edit::AcceptRevisions { range, scope }
            } else {
                Edit::RejectRevisions { range, scope }
            }]
        });
        let markup = body(&applied.source);
        for number in 2..=4 {
            let held = markup.contains(&format!(r#"<wp:docPr id="{number}""#));
            assert_eq!(held, numbers.contains(&number), "{index} {accept} {number}");
        }
        assert_eq!(
            applied.source.tracked_changes().len(),
            3,
            "{index} {accept}"
        );
    }
}

#[test]
fn a_floating_drawing_deleted_with_text_is_one_change_with_it() {
    let package = package(&format!(
        r#"<w:p><w:del w:id="1" w:author="Bob"><w:r>{}</w:r><w:r><w:delText>ab</w:delText></w:r></w:del></w:p>"#,
        anchor(2, 5, "<wp:wrapNone/>")
    ));
    let source = open(&package);
    let changes = source.tracked_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0].text.as_str(), changes[0].scope()),
        ("ab", ChangeScope::Text)
    );
    assert_eq!(changes[0].drawings, drawings(&source));
}

#[test]
fn a_tracked_move_inserts_a_copy_and_marks_the_drawing_deleted() {
    let applied = apply_checked_by(&tracked(), Some("Ada"), |source| {
        vec![Edit::MoveObject {
            object: drawings(source)[0],
            to: ObjectPlace::InText(EditPosition::new(
                all_paragraphs(source)[0],
                1,
                Affinity::After,
            )),
        }]
    });
    let source = &applied.source;
    assert_eq!(drawings(source).len(), 2);
    assert!(!seen(source, 0).deleted);
    assert!(seen(source, 1).deleted);
    let markup = body(source);
    assert!(markup.contains("<w:ins "), "{markup}");
    assert!(markup.contains(r#"<wp:docPr id="2""#), "{markup}");
}

#[test]
fn a_tracked_size_is_no_tracked_change() {
    let applied = apply_checked_by(&tracked(), Some("Ada"), |source| {
        vec![Edit::ResizeObject {
            object: drawings(source)[0],
            width: inches(100),
            height: inches(50),
        }]
    });
    let part = applied.source.main();
    assert!(!elements(part).any(|node| part.is(node, W, "del") || part.is(node, W, "ins")));
}

#[test]
fn an_edit_of_another_element_or_of_a_locked_drawing_is_refused() {
    let locked = package(&format!(
        r#"<w:sdt><w:sdtPr><w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent><w:p><w:r>{}</w:r></w:p></w:sdtContent></w:sdt>"#,
        inline(1)
    ));
    let mut source = open(&locked);
    let (object, paragraph) = (drawings(&source)[0], all_paragraphs(&source)[0]);
    let mut refusal = |object| {
        source
            .apply(&[Edit::DeleteObject { object }], None, HistoryMode::New)
            .unwrap_err()
    };
    assert_eq!(refusal(object), Refusal::Locked);
    assert_eq!(refusal(paragraph), Refusal::NoSuchElement);
}

#[test]
fn a_drawing_in_line_has_a_range_in_the_text_and_a_floating_one_has_none() {
    let body = format!(
        "<w:p><w:r><w:t>ab</w:t></w:r><w:r>{}</w:r></w:p><w:p><w:r>{}</w:r></w:p>",
        inline(1),
        anchor(2, 5, "<wp:wrapNone/>")
    );
    let source = open(&package(&body));
    let nodes = drawings(&source);
    let range = source.object_range(nodes[0]).unwrap();
    assert_eq!((range.start.offset, range.end.offset), (2, 5));
    assert_eq!(source.plain_text(Some(range)), "\u{FFFC}");
    assert_eq!(source.object_range(nodes[1]), None);
}

#[test]
fn a_copied_drawing_is_one_paragraph_with_its_picture_file() {
    let body = format!(
        "<w:p><w:r><w:t>ab</w:t></w:r><w:r>{}</w:r></w:p>",
        inline(1)
    );
    let source = open(&package(&body));
    let copied = source.copy_object(drawings(&source)[0]).unwrap();
    assert!(copied.ooxml.contains("drawing"), "{}", copied.ooxml);
    assert!(!copied.ooxml.contains("ab</w:t>"), "{}", copied.ooxml);
    assert_eq!(copied.plain_text, "");
}

/// A picture of a header takes its edits in the header: another file is a relationship of the
/// header, and its copy brings the picture's file.
#[test]
fn a_drawing_of_a_header_is_edited_in_its_part() {
    let body = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdHeader"/></w:sectPr></w:pPr><w:r><w:t>Body</w:t></w:r></w:p><w:p/>"#;
    let head = format!(
        "<w:p><w:r><w:t>ab</w:t></w:r><w:r>{}</w:r></w:p>",
        inline(1).replace("<wp:inline", &format!(r#"<wp:inline xmlns:wp="{WP}""#))
    );
    let original = word_package(body, |builder| {
        builder
            .word_part("rIdHeader", "header", "header1.xml", "hdr", &head)
            .relationship("word/header1.xml", "rIdPicture", "image", "media/old.png")
            .part("word/media/old.png", png())
    });
    let drawing = |source: &SourceDocument| {
        let header = source.stories()[1];
        let paragraph = source.story_paragraphs(header)[0];
        let part = source.part_of(paragraph);
        elements(part)
            .find(|node| part.is(*node, W, "drawing"))
            .unwrap()
    };
    let source = open(&original);
    let object = drawing(&source);
    let range = source.object_range(object).unwrap();
    assert_eq!((range.start.offset, range.end.offset), (2, 5));
    let copied = source.copy_object(object).unwrap();
    assert!(copied.ooxml.contains("rIdPicture"), "{}", copied.ooxml);

    let applied = apply_checked(&original, |source| {
        let file = ImageFile::new(ImageFormat::Png, png(), (inches(100), inches(100))).unwrap();
        vec![Edit::ReplacePicture {
            object: drawing(source),
            file,
        }]
    });
    let of_header = part_text(&applied.bytes, "word/_rels/header1.xml.rels").unwrap();
    assert!(of_header.contains("media/image1.png"), "{of_header}");
    assert!(!of_header.contains("rIdPicture"), "{of_header}");
    let of_body = part_text(&applied.bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(!of_body.contains("image1.png"), "{of_body}");

    let mut source = open(&original);
    let elsewhere = Edit::MoveObject {
        object: drawing(&source),
        to: ObjectPlace::InText(source.start().unwrap()),
    };
    assert_eq!(
        source
            .apply(&[elsewhere], None, HistoryMode::New)
            .unwrap_err(),
        Refusal::NoSuchParagraph
    );
}

/// The markup of the only drawing of `source`.
fn markup_of(source: &SourceDocument) -> String {
    let drawing = drawings(source)[0];
    String::from_utf8(source.main().node_bytes(drawing)).unwrap()
}

/// The parts of the only drawing of `source`.
fn parts_of(source: &SourceDocument) -> ObjectMarkup {
    ObjectMarkup::of(&markup_of(source)).unwrap()
}

/// The edits of a drawing that change its parts alone, by the names of the parts.
fn part_edits(object: NodeKey, paragraph: NodeKey) -> Vec<(Edit, Vec<ObjectPart>)> {
    use ObjectPart::{Crop, Description, Place, Reach, Size, Turn, Wrap};
    let (width, height) = (inches(150), inches(75));
    let whole = Edges {
        left: 10_000,
        ..Edges::default()
    };
    let to = ObjectPlace::OnPage {
        paragraph,
        left: inches(10),
        top: inches(-20),
    };
    let wrap = |wrap| Edit::SetObjectWrap {
        object,
        wrap,
        at: None,
    };
    let rotation = 45 * 60_000;
    let text = "a \"b\" & <c>".to_owned();
    vec![
        (
            Edit::ResizeObject {
                object,
                width,
                height,
            },
            vec![Size],
        ),
        (Edit::RotateObject { object, rotation }, vec![Reach, Turn]),
        (Edit::SetAltText { object, text }, vec![Description]),
        (
            Edit::CropPicture {
                object,
                crop: whole,
                width: inches(200),
                height: inches(100),
            },
            vec![Crop],
        ),
        (Edit::MoveObject { object, to }, vec![Place]),
        (wrap(ObjectWrap::Tight), vec![Wrap]),
        (wrap(ObjectWrap::Behind), vec![Wrap]),
        (wrap(ObjectWrap::TopAndBottom), vec![Wrap]),
    ]
}

#[test]
fn an_edit_changes_its_own_parts_and_another_copy_takes_them_as_they_are() {
    let paragraph = format!(
        "<w:p><w:r><w:t>one</w:t></w:r><w:r>{}</w:r></w:p>",
        anchor(1, 5, r#"<wp:wrapSquare wrapText="bothSides"/>"#)
    );
    let original = package(&paragraph);
    let source = open(&original);
    let count = part_edits(drawings(&source)[0], all_paragraphs(&source)[0]).len();
    for index in 0..count {
        let (mut one, mut other) = (open(&original), open(&original));
        let before = parts_of(&one);
        let object = drawings(&one)[0];
        let (edit, parts) = part_edits(object, all_paragraphs(&one)[0]).swap_remove(index);
        one.apply(&[edit], None, HistoryMode::New).unwrap();
        let after = parts_of(&one);
        assert_eq!(after.shell(), before.shell());
        let changed: Vec<ObjectPart> = ObjectPart::ALL
            .into_iter()
            .filter(|part| before.value(*part) != after.value(*part))
            .collect();
        assert_eq!(changed, parts);
        let object = drawings(&other)[0];
        let edits: Vec<Edit> = changed
            .into_iter()
            .map(|part| Edit::SetObjectPart {
                object,
                part,
                value: after.value(part).to_owned(),
                files: Vec::new(),
            })
            .collect();
        other.apply(&edits, None, HistoryMode::Outside).unwrap();
        assert_eq!(parts_of(&other), after);
        assert_eq!(drawings(&other)[0], object, "the drawing keeps its key");
        assert_eq!(seen(&other, 0), seen(&one, 0));
        // And back.
        let edits: Vec<Edit> = parts
            .into_iter()
            .map(|part| Edit::SetObjectPart {
                object,
                part,
                value: before.value(part).to_owned(),
                files: Vec::new(),
            })
            .collect();
        other.apply(&edits, None, HistoryMode::Outside).unwrap();
        assert_eq!(parts_of(&other), before);
    }
}

#[test]
fn a_part_of_another_form_changes_nothing() {
    let paragraph = format!("<w:p><w:r>{}</w:r></w:p>", inline(1));
    let mut source = open(&package(&paragraph));
    let before = markup_of(&source);
    let object = drawings(&source)[0];
    for (part, value) in [
        (ObjectPart::Size, "junk"),
        (ObjectPart::Size, ""),
        (ObjectPart::Size, "<wp:docPr id=\"1\"/>"),
        (ObjectPart::Picture, ""),
        (ObjectPart::Picture, "<a:off/>"),
        (ObjectPart::Crop, "<a:srcRect"),
        (ObjectPart::Wrap, " a=\"1\" <"),
    ] {
        let edit = Edit::SetObjectPart {
            object,
            part,
            value: value.to_owned(),
            files: Vec::new(),
        };
        let refused = source.apply(&[edit], None, HistoryMode::Outside);
        assert!(refused.is_err(), "{part:?} {value:?}");
        assert_eq!(markup_of(&source), before);
    }
}

#[test]
fn a_floating_drawing_comes_with_its_file_and_its_tracked_changes_and_goes() {
    let original = package("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
    let mut source = open(&original);
    let paragraph = all_paragraphs(&source)[0];
    let data: std::sync::Arc<[u8]> = std::sync::Arc::from([png(), vec![7]].concat());
    let xml = anchor(1, 5, "<wp:wrapNone/>").replace("rIdPicture", "own");
    let insert = |deleted: Option<RevisionMark>| Edit::InsertFloating {
        paragraph,
        xml: xml.clone(),
        files: vec![ObjectFile::new(
            "own".to_owned(),
            "png".to_owned(),
            data.clone(),
        )],
        inserted: None,
        deleted,
    };
    let mark = RevisionMark::new("Ada", None);
    source
        .apply(&[insert(Some(mark.clone()))], None, HistoryMode::Outside)
        .unwrap();
    let elements = source.paragraph_elements(paragraph).unwrap();
    assert_eq!(elements.text, "one");
    assert_eq!(elements.floating.len(), 1);
    assert_eq!(elements.floating[0].deleted, Some(mark));
    let object = elements.floating[0].drawing;
    let files = source.picture_files(object);
    assert!(files[0].added);
    assert_eq!(source.picture_bytes(&files[0].part), Some(data));
    source
        .apply(
            &[Edit::RemoveFloating { object }],
            None,
            HistoryMode::Outside,
        )
        .unwrap();
    let left = source.paragraph_elements(paragraph).unwrap();
    assert_eq!(left.floating, []);
    assert!(!body(&source).contains("w:del"));
}

#[test]
fn a_suggestion_beside_a_drawing_leaves_the_drawing_the_element_that_it_is() {
    let paragraph = format!(
        "<w:p><w:r><w:t>one</w:t>{}{}<w:t>two</w:t></w:r></w:p>",
        inline(1),
        anchor(2, 5, "<wp:wrapNone/>")
    );
    let mut source = open(&package(&paragraph));
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let before = drawings(&source);
    let paragraph = all_paragraphs(&source)[0];
    let at = |offset, affinity| EditPosition::new(paragraph, offset, affinity);
    let picture = '\u{fffc}'.len_utf8();
    for (from, to) in [(0, 1), (4 + picture, 6 + picture)] {
        let range = EditRange::new(at(from, Affinity::After), at(to, Affinity::Before));
        let text = "x".to_owned();
        let edit = Edit::ReplaceText { range, text };
        source.apply(&[edit], None, HistoryMode::New).unwrap();
        assert!(body(&source).contains("w:del"));
        assert_eq!(drawings(&source), before);
    }
}

#[test]
fn a_review_beside_a_drawing_and_in_its_text_leaves_it_the_element_that_it_is() {
    let change = |local: &str, author: &str, id: u32, inner: &str| {
        format!(r#"<w:{local} w:id="{id}" w:author="{author}">{inner}</w:{local}>"#)
    };
    let boxed = change("ins", "Bo", 9, "<w:r><w:t>new</w:t></w:r>");
    let shape = inline(1).replace(
        "</pic:spPr>",
        &format!(
            "</pic:spPr><w:txbxContent><w:p>{boxed}<w:r><w:t>old</w:t></w:r></w:p></w:txbxContent>"
        ),
    );
    let cut = change("del", "Bo", 8, "<w:r><w:delText>b</w:delText></w:r>");
    let paragraph = change(
        "ins",
        "Ada",
        7,
        &format!("<w:r><w:t>a</w:t>{shape}</w:r>{cut}"),
    );
    let mut source = open(&package(&format!("<w:p>{paragraph}</w:p>")));
    let before = drawings(&source);
    let review = Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    };
    source.apply(&[review], None, HistoryMode::New).unwrap();
    assert!(!body(&source).contains(r#"w:author="Bo""#));
    assert_eq!(drawings(&source), before);
}

#[test]
fn markup_in_a_line_of_text_is_no_floating_drawing() {
    let mut source = open(&package("<w:p><w:r><w:t>one</w:t></w:r></w:p>"));
    let inline = Edit::InsertFloating {
        paragraph: all_paragraphs(&source)[0],
        xml: inline(1),
        files: Vec::new(),
        inserted: None,
        deleted: None,
    };
    let refused = source.apply(&[inline], None, HistoryMode::Outside);
    assert_eq!(refused.unwrap_err(), Refusal::InvalidValue);
}

#[test]
fn a_picture_of_the_file_goes_into_another_document_and_another_story() {
    let paragraph = format!("<w:p><w:r>{}</w:r></w:p>", inline(1));
    let source = open(&package(&paragraph));
    let object = drawings(&source)[0];
    let range = EditRange::new(
        EditPosition::new(all_paragraphs(&source)[0], 0, Affinity::After),
        EditPosition::new(all_paragraphs(&source)[0], 3, Affinity::Before),
    );
    for copied in [source.copy_object(object), source.copy(range)] {
        let copied = copied.unwrap();
        assert!(copied.html.contains(r#"<img src="data:image/png;base64,"#));
        assert!(
            copied
                .html
                .contains(r#"style="width:144pt;height:72pt" alt="old""#)
        );
        let paste = |at| Edit::Paste {
            range: EditRange::caret(at),
            fragment: copied.clone(),
            format: PasteFormat::KeepSource,
        };
        let shown = |source: &SourceDocument| -> Vec<Vec<u8>> {
            let files = source.drawings().into_iter();
            files
                .flat_map(|drawing| source.picture_files(drawing))
                .map(|file| source.picture_bytes(&file.part).unwrap().to_vec())
                .collect()
        };
        // Another document, whose ID of that name is another picture's.
        let other = word_package("<w:p><w:r><w:t>one</w:t></w:r></w:p>", |builder| {
            builder
                .relationship(
                    "word/document.xml",
                    "rIdPicture",
                    "image",
                    "media/other.png",
                )
                .part("word/media/other.png", b"other".to_vec())
        });
        let mut other = open(&other);
        let at = EditPosition::new(all_paragraphs(&other)[0], 0, Affinity::After);
        other.apply(&[paste(at)], None, HistoryMode::New).unwrap();
        assert_eq!(shown(&other), [png()]);
        // A header of the same document, whose relationships are its own, and the body, which
        // names the file as before.
        let mut same = open(&package(&paragraph));
        let at = EditPosition::new(all_paragraphs(&same)[0], 0, Affinity::After);
        let header = Edit::InsertHeader {
            at,
            pages: HeaderPages::Default,
        };
        let made = same.apply(&[header], None, HistoryMode::New).unwrap();
        let at = made.selection.unwrap().end;
        same.apply(&[paste(at)], None, HistoryMode::New).unwrap();
        let at = EditPosition::new(all_paragraphs(&same)[0], 0, Affinity::After);
        same.apply(&[paste(at)], None, HistoryMode::New).unwrap();
        assert_eq!(shown(&same), [png(), png(), png()]);
        assert_eq!(body(&same).matches(r#"r:embed="rIdPicture""#).count(), 2);
        assert!(
            same.changed_parts()
                .iter()
                .all(|part| !part.name.contains("media"))
        );
    }
}

#[test]
fn a_pasted_drawing_takes_its_effects_its_links_and_its_older_form_along() {
    let effects = r#"<a:blip r:embed="rIdPicture"><a:extLst><a:ext uri="{BEBA8EAE-BF5A-486C-A8C5-ECC9F3942E4B}"><a14:imgProps xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"><a14:imgLayer r:embed="rIdLayer"/></a14:imgProps></a:ext></a:extLst></a:blip>"#;
    let drawn = inline(1)
        .replace(r#"<a:blip r:embed="rIdPicture"/>"#, effects)
        .replace(
            r#"descr="old"/>"#,
            r#"descr="old"><a:hlinkClick xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:id="rIdLink"/></wp:docPr>"#,
        );
    assert!(
        drawn.contains("imgLayer") && drawn.contains("hlinkClick"),
        "{drawn}"
    );
    let older = r#"<w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="width:72pt;height:36pt"><v:imagedata r:id="rIdOlder"/></v:shape></w:pict>"#;
    let file = word_package(
        &format!("<w:p><w:r>{drawn}</w:r><w:r>{older}</w:r></w:p>"),
        |builder| {
            builder
                .relationship("word/document.xml", "rIdPicture", "image", "media/old.png")
                .relationship("word/document.xml", "rIdOlder", "image", "media/older.png")
                .relationship("word/document.xml", "rIdLayer", "image", "media/layer.wdp")
                .external_relationship(
                    "word/document.xml",
                    "rIdLink",
                    "hyperlink",
                    "https://example.com/",
                )
                .part("word/media/old.png", png())
                .part("word/media/older.png", [png(), vec![1]].concat())
                .part("word/media/layer.wdp", b"layer".to_vec())
        },
    );
    let source = open(&file);
    let all = source.whole().unwrap();
    let fragment = source.copy(all).unwrap();
    let blank = word_package("<w:p><w:r><w:t>one</w:t></w:r></w:p>", |builder| builder);
    let mut other = open(&blank);
    let at = EditPosition::new(all_paragraphs(&other)[0], 1, Affinity::After);
    let paste = Edit::Paste {
        range: EditRange::caret(at),
        fragment,
        format: PasteFormat::KeepSource,
    };
    other.apply(&[paste], None, HistoryMode::New).unwrap();
    let saved = other.write_package(&blank, &Limits::default()).unwrap();
    let again = open(&saved);
    let held: Vec<Vec<u8>> = again
        .picture_holders()
        .into_iter()
        .flat_map(|holder| again.picture_files(holder))
        .map(|file| again.picture_bytes(&file.part).unwrap().to_vec())
        .collect();
    assert_eq!(held, [png(), b"layer".to_vec(), [png(), vec![1]].concat()]);
    let links = super::package::part_text(&saved, "word/_rels/document.xml.rels").unwrap();
    assert!(
        links.contains(r#"Target="https://example.com/" TargetMode="External""#),
        "{links}"
    );
    let xml = body(&again);
    let link = xml
        .split("hlinkClick")
        .nth(1)
        .unwrap()
        .split("r:id=\"")
        .nth(1)
        .unwrap();
    let id = link.split('"').next().unwrap();
    assert!(links.contains(&format!(r#"Id="{id}""#)), "{id}: {links}");
}
