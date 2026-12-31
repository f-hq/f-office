//! Tests of the drawings that the engine places on its pages, before and after the edits of
//! them: a drawing keeps its place when it leaves the line, and moves by what an edit says.

use f_office_units::Length;

use super::*;
use crate::transaction::{ObjectPlace, ObjectWrap, PlacedObject};

/// The one drawing on the first page.
fn placed(engine: &EditableLayoutEngine) -> PlacedObject {
    let objects = engine.placed_objects(0);
    assert_eq!(objects.len(), 1, "{objects:?}");
    objects[0].clone()
}

/// The left edge of the column and the top of the paragraph of the text line that starts the
/// paragraph `index` of the body, from which the place of a drawing counts.
fn origin(engine: &EditableLayoutEngine, index: usize) -> (Length, Length) {
    let lines = engine.text_map().page(0);
    let line = lines
        .iter()
        .find(|line| line.story == TextStory::Body && line.paragraph == index && line.start == 0)
        .unwrap();
    (line.column.0, line.top - line.space_before)
}

/// Checks that two placed drawings have their corners within a tenth of a point.
fn assert_near(after: &PlacedObject, before: &PlacedObject) {
    let near = |a: Length, b: Length| (a - b).units().abs() < points(1).units() / 10;
    assert!(
        near(after.bounds.left, before.bounds.left) && near(after.bounds.top, before.bounds.top),
        "{before:?} {after:?}"
    );
}

/// Makes one edit as a step of its own.
fn edit(engine: &mut EditableLayoutEngine, edit: Edit, fonts: (&FontDb, &ArtPictures)) {
    engine
        .edit(&[edit], (None, HistoryMode::New), fonts)
        .unwrap();
}

fn points(points: i64) -> Length {
    Length::from_points(points).unwrap()
}

#[test]
fn a_drawing_keeps_its_place_out_of_the_line_and_moves_with_its_paragraph() {
    let spaced = PICTURE_PARAGRAPH.replacen(
        "<w:p>",
        r#"<w:p><w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr>"#,
        1,
    );
    assert_ne!(spaced, PICTURE_PARAGRAPH);
    let body = format!("{}{spaced}{}", paragraphs_body(2), paragraphs_body(6));
    let original = package_with_picture(&body);
    let (mut engine, fonts, art) = open_with_picture(&body);
    let fonts = (&fonts, &art);
    let before = placed(&engine);
    assert_eq!(before.properties.wrap, ObjectWrap::InLine);
    assert_eq!(before.bounds.width(), before.properties.width);
    let (left, top) = origin(&engine, 2);
    let float = Edit::SetObjectWrap {
        object: before.node,
        wrap: ObjectWrap::InFront,
        at: Some(ObjectPlace::WithText {
            paragraph: before.paragraph,
            left: before.bounds.left - left,
            top: before.bounds.top - top,
        }),
    };
    edit(&mut engine, float, fonts);
    let after = placed(&engine);
    assert_eq!(after.node, before.node);
    assert_near(&after, &before);
    check_fresh_written(&mut engine, fonts, &original);

    let down = Edit::MoveObject {
        object: before.node,
        to: ObjectPlace::OnPage {
            paragraph: before.paragraph,
            left: points(100),
            top: points(200),
        },
    };
    edit(&mut engine, down, fonts);
    let fixed = placed(&engine);
    assert_eq!(
        (fixed.bounds.left, fixed.bounds.top),
        (points(100), points(200))
    );
    check_fresh_written(&mut engine, fonts, &original);

    check_other_edits_keep(&mut engine, &fixed, fonts);
}

/// Checks that an edit of the text above the drawing `fixed`, which stands fixed on the page,
/// moves neither it nor its record, and that a new size is one step.
fn check_other_edits_keep(
    engine: &mut EditableLayoutEngine,
    fixed: &PlacedObject,
    fonts: (&FontDb, &ArtPictures),
) {
    let (key, _) = paragraph_of(engine, 0);
    let typed = Edit::ReplaceText {
        range: EditRange::caret(at(key, 1)),
        text: " more words".to_owned(),
    };
    edit(engine, typed, fonts);
    assert_eq!(&placed(engine), fixed);
    let size = Edit::ResizeObject {
        object: fixed.node,
        width: points(30),
        height: points(40),
    };
    edit(engine, size, fonts);
    let sized = placed(engine);
    assert_eq!(
        (sized.bounds.width(), sized.bounds.height()),
        (points(30), points(40))
    );
    engine.undo(fonts).unwrap().unwrap();
    assert_eq!(&placed(engine), fixed);
}

#[test]
fn a_dropped_drawing_is_held_by_the_paragraph_above_its_corner() {
    let body = format!("{}{PICTURE_PARAGRAPH}", paragraphs_body(6));
    let original = package_with_picture(&body);
    let (mut engine, fonts, art) = open_with_picture(&body);
    let fonts = (&fonts, &art);
    let object = placed(&engine).node;
    let ((left, first), (_, second)) = (origin(&engine, 0), origin(&engine, 1));
    let (key, _) = paragraph_of(&mut engine, 1);
    let corner = (left + points(30), second + points(4));
    let with_text = engine.object_place(0, corner, true).unwrap();
    assert_eq!(
        with_text,
        ObjectPlace::WithText {
            paragraph: key,
            left: points(30),
            top: points(4),
        }
    );
    // Above every paragraph, the first one holds it, and its place lies above the paragraph.
    let above = (left, first - points(20));
    let (top_key, _) = paragraph_of(&mut engine, 0);
    assert_eq!(
        engine.object_place(0, above, true),
        Some(ObjectPlace::WithText {
            paragraph: top_key,
            left: Length::ZERO,
            top: -points(20),
        })
    );
    assert_eq!(
        engine.object_place(0, above, false),
        Some(ObjectPlace::OnPage {
            paragraph: top_key,
            left: above.0,
            top: above.1,
        })
    );
    assert_eq!(engine.object_place(99, above, false), None);

    let edits = [Edit::SetObjectWrap {
        object,
        wrap: ObjectWrap::InFront,
        at: Some(with_text),
    }];
    engine
        .edit(&edits, (None, HistoryMode::New), fonts)
        .unwrap();
    let after = placed(&engine);
    let near = |a: Length, b: Length| (a - b).units().abs() < points(1).units() / 10;
    assert!(
        near(after.bounds.left, corner.0) && near(after.bounds.top, corner.1),
        "{after:?}"
    );
    assert_eq!(after.paragraph, key);
    check_fresh_written(&mut engine, fonts, &original);
}

/// Typing in the paragraph that holds a floating drawing, or in one before an inline drawing,
/// keeps the drawing's record at the place of a layout from scratch.
#[test]
fn typing_keeps_the_places_of_the_drawings() {
    let body = format!(
        "{}{PICTURE_PARAGRAPH}{}",
        paragraphs_body(2),
        paragraphs_body(3)
    );
    let original = package_with_picture(&body);
    let (mut engine, fonts, art) = open_with_picture(&body);
    let fonts = (&fonts, &art);
    for index in [0, 2, 3] {
        let (key, _) = paragraph_of(&mut engine, index);
        let typed = Edit::ReplaceText {
            range: EditRange::caret(at(key, 0)),
            text: "Some more words that fill the line. ".repeat(4),
        };
        engine
            .edit(&[typed], (None, HistoryMode::New), fonts)
            .unwrap();
        let bounds = placed(&engine).bounds;
        check_fresh_written(&mut engine, fonts, &original);
        assert_eq!(placed(&engine).bounds, bounds, "typed in paragraph {index}");
    }
}
