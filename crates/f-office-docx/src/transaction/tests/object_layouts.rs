//! Tests of new shapes and text boxes, of wrap points, of the Layout dialog's edits, of the styles
//! of pictures, of groups and of captions: each by the markup that it writes and by what the source
//! then says, with the package checked and the edit undone and redone.

use f_office_units::{Edges, Length};
use f_office_xml::NodeKey;

use super::super::{
    AcrossAlign, AcrossFrom, AxisPlace, CaptionPlace, DownAlign, DownFrom, Edit, EditPosition,
    EditRange, GroupMember, HistoryMode, NewCaption, NewShape, NewTable, ObjectKind, ObjectPlace,
    ObjectPosition, ObjectWrap, PasteFormat, PictureBorder, PictureStyle, Refusal, ShapeKind,
    SourceDocument, WrapPoint, WrapSides,
};
use super::objects::{anchor, drawings, inches, inline, package, png, seen};
use super::package::{
    Applied, all_paragraphs, apply_checked, body, open, read_texts, word_package,
};
use crate::text_source::Affinity;

const SHAPES: [ShapeKind; 6] = [
    ShapeKind::Rectangle,
    ShapeKind::RoundedRectangle,
    ShapeKind::Oval,
    ShapeKind::Line,
    ShapeKind::Arrow,
    ShapeKind::TextBox,
];

/// A package of three paragraphs of text.
fn texts() -> Vec<u8> {
    let paragraph = |text| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    word_package(
        &["one", "two", "three"].map(paragraph).concat(),
        |builder| builder,
    )
}

/// The place beside the paragraph `paragraph` at `left` and `top` hundredths of an inch.
fn beside(paragraph: NodeKey, left: i64, top: i64) -> ObjectPlace {
    ObjectPlace::WithText {
        paragraph,
        left: inches(left),
        top: inches(top),
    }
}

/// A shape of two inches by one.
fn shape(kind: ShapeKind) -> NewShape {
    NewShape::new(kind, inches(200), inches(100))
}

/// Applies `edit` to `source`, or gives its refusal.
fn apply(source: &mut SourceDocument, edit: Edit) -> Result<(), Refusal> {
    source.apply(&[edit], None, HistoryMode::New).map(drop)
}

#[test]
fn each_shape_floats_or_stands_in_line_and_reads_as_a_shape() {
    for kind in SHAPES {
        for in_text in [false, true] {
            let applied = apply_checked(&texts(), |source| {
                let paragraph = all_paragraphs(source)[1];
                let at = if in_text {
                    ObjectPlace::InText(EditPosition::new(paragraph, 1, Affinity::After))
                } else {
                    beside(paragraph, 50, 25)
                };
                let shape = shape(kind);
                vec![Edit::InsertShape { at, shape }]
            });
            let found = seen(&applied.source, 0);
            assert_eq!(found.kind, ObjectKind::Shape);
            assert_eq!((found.width, found.height), (inches(200), inches(100)));
            assert_eq!(found.holds_text, kind == ShapeKind::TextBox);
            let wrap = if in_text {
                ObjectWrap::InLine
            } else {
                ObjectWrap::InFront
            };
            assert_eq!((found.wrap, found.deleted), (wrap, false), "{kind:?}");
        }
    }
}

#[test]
fn a_new_text_box_takes_text_at_once() {
    let original = texts();
    let mut source = open(&original);
    let at = beside(all_paragraphs(&source)[0], 0, 0);
    let shape = shape(ShapeKind::TextBox);
    let commit =
        (source.apply(&[Edit::InsertShape { at, shape }], None, HistoryMode::New)).unwrap();
    let range = commit.selection.unwrap();
    let text = "In the box".to_owned();
    apply(&mut source, Edit::ReplaceText { range, text }).unwrap();
    let inside = range.start.paragraph;
    assert_eq!(source.text(inside).unwrap().text(), "In the box");
    // A text box holds no shape of its own.
    let at = beside(inside, 0, 0);
    let refused = apply(&mut source, Edit::InsertShape { at, shape });
    assert_eq!(refused, Err(Refusal::NotInStory));
}

#[test]
fn a_line_may_be_level_and_an_area_may_not() {
    let original = texts();
    let mut source = open(&original);
    let at = beside(all_paragraphs(&source)[0], 0, 0);
    let flat = |kind| NewShape::new(kind, inches(100), Length::ZERO);
    for kind in SHAPES {
        let shape = flat(kind).flipped(true, false);
        let made = apply(&mut source, Edit::InsertShape { at, shape });
        let is_line = matches!(kind, ShapeKind::Line | ShapeKind::Arrow);
        assert_eq!(made.is_ok(), is_line, "{kind:?}");
    }
    assert!(body(&source).contains(r#"<a:xfrm flipH="1">"#));
    let none = NewShape::new(ShapeKind::Line, Length::ZERO, Length::ZERO);
    let refused = apply(&mut source, Edit::InsertShape { at, shape: none });
    assert_eq!(refused, Err(Refusal::InvalidValue));
}

#[test]
fn a_shape_is_a_suggestion_while_the_edits_are_tracked() {
    for kind in [ShapeKind::Rectangle, ShapeKind::TextBox] {
        for in_text in [false, true] {
            reviews_a_suggested_shape(kind, in_text, false);
            reviews_a_suggested_shape(kind, in_text, true);
        }
    }
}

/// Suggests the shape `kind`, in the line or beside it, and checks what a review leaves.
fn reviews_a_suggested_shape(kind: ShapeKind, in_text: bool, accept: bool) {
    let original = texts();
    let mut source = open(&original);
    let before = body(&source);
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let paragraph = all_paragraphs(&source)[0];
    let at = if in_text {
        ObjectPlace::InText(EditPosition::new(paragraph, 0, Affinity::After))
    } else {
        beside(paragraph, 0, 0)
    };
    let shape = shape(kind);
    apply(&mut source, Edit::InsertShape { at, shape }).unwrap();
    assert!(body(&source).contains("<w:ins "));
    let author = None;
    apply(&mut source, Edit::ReviewAll { author, accept }).unwrap();
    assert!(!body(&source).contains("<w:ins "));
    assert_eq!(body(&source) == before, !accept);
    assert_eq!(drawings(&source).len(), usize::from(accept));
}

/// The package of a picture that floats with the wrap `wrap`, with the edits that `edits` gives
/// for it applied and checked.
fn floating_edited(wrap: &str, edits: impl FnOnce(NodeKey) -> Vec<Edit>) -> Applied {
    let run = anchor(1, 251_658_240, wrap);
    let original = package(&format!(
        "<w:p><w:r>{run}</w:r><w:r><w:t>one</w:t></w:r></w:p>"
    ));
    apply_checked(&original, |source| edits(drawings(source)[0]))
}

const SQUARE: &str = r#"<wp:wrapSquare wrapText="bothSides"/>"#;

const TIGHT: &str = concat!(
    r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="0"><wp:start x="0" y="0"/>"#,
    r#"<wp:lineTo x="0" y="21600"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon></wp:wrapTight>"#,
);

#[test]
fn wrap_points_are_edited_and_reset() {
    let corners = [(0, 0), (10_800, 21_600), (21_600, 0)].map(|(x, y)| WrapPoint { x, y });
    let applied = floating_edited(TIGHT, |object| {
        let points = Some(corners.to_vec());
        vec![Edit::SetWrapPoints { object, points }]
    });
    let object = drawings(&applied.source)[0];
    let held = applied.source.wrap_points(object);
    assert_eq!(held, Some((corners.to_vec(), true)));
    assert!(body(&applied.source).contains(
        r#"<wp:wrapPolygon edited="1"><wp:start x="0" y="0"/><wp:lineTo x="10800" y="21600"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon>"#
    ));
    let mut source = applied.source;
    for points in [vec![], corners[..2].to_vec()] {
        let points = Some(points);
        let refused = apply(&mut source, Edit::SetWrapPoints { object, points });
        assert_eq!(refused, Err(Refusal::InvalidValue));
    }
    let points = None;
    apply(&mut source, Edit::SetWrapPoints { object, points }).unwrap();
    let (reset, edited) = source.wrap_points(object).unwrap();
    assert_eq!((reset.len(), edited), (4, false));
    // A wrap without an outline has no points.
    let wrap = ObjectWrap::Square;
    let at = None;
    apply(&mut source, Edit::SetObjectWrap { object, wrap, at }).unwrap();
    assert_eq!(source.wrap_points(object), None);
    let points = None;
    let refused = apply(&mut source, Edit::SetWrapPoints { object, points });
    assert_eq!(refused, Err(Refusal::NotEditable));
}

#[test]
fn a_position_says_its_area_its_side_and_its_choices() {
    let mut position = ObjectPosition::new(
        (AcrossFrom::Margin, AxisPlace::Align(AcrossAlign::Right)),
        (DownFrom::Page, AxisPlace::Align(DownAlign::Bottom)),
    );
    position.lock_anchor = true;
    position.allow_overlap = false;
    position.in_cell = false;
    let offset = ObjectPosition::new(
        (AcrossFrom::Character, AxisPlace::Offset(inches(-50))),
        (DownFrom::Line, AxisPlace::Offset(inches(25))),
    );
    for wanted in [position, offset] {
        let applied = floating_edited(SQUARE, |object| {
            let position = wanted;
            vec![Edit::SetObjectPosition { object, position }]
        });
        let object = drawings(&applied.source)[0];
        assert_eq!(applied.source.object_position(object), Some(wanted));
        let moves = wanted == offset;
        assert_eq!(seen(&applied.source, 0).moves_with_text, moves);
    }
}

#[test]
fn text_keeps_its_distance_and_its_side() {
    let distances = Edges {
        left: inches(10),
        top: inches(20),
        right: inches(30),
        bottom: Length::ZERO,
    };
    let applied = floating_edited(SQUARE, |object| {
        vec![Edit::SetTextWrapping {
            object,
            sides: WrapSides::Largest,
            distances,
        }]
    });
    let object = drawings(&applied.source)[0];
    let held = applied.source.text_wrapping(object);
    assert_eq!(held, Some((WrapSides::Largest, distances)));
    let mut source = applied.source;
    let (wrap, at) = (ObjectWrap::InFront, None);
    apply(&mut source, Edit::SetObjectWrap { object, wrap, at }).unwrap();
    for (sides, fits) in [(WrapSides::Left, false), (WrapSides::Both, true)] {
        let edit = Edit::SetTextWrapping {
            object,
            sides,
            distances,
        };
        assert_eq!(apply(&mut source, edit).is_ok(), fits);
    }
}

#[test]
fn a_ratio_locks_and_opens() {
    let mut source =
        floating_edited(SQUARE, |object| vec![Edit::KeepAspect { object, on: true }]).source;
    let object = drawings(&source)[0];
    assert!(source.keeps_aspect(object));
    apply(&mut source, Edit::KeepAspect { object, on: false }).unwrap();
    assert!(!source.keeps_aspect(object));
}

#[test]
fn each_picture_style_and_border_writes_what_the_schemas_take() {
    for style in PictureStyle::ALL {
        let applied = floating_edited(SQUARE, |object| {
            let color = "ff8000".to_owned();
            vec![
                Edit::SetPictureStyle {
                    object,
                    style: Some(style),
                },
                Edit::RotateObject {
                    object,
                    rotation: 30 * 60_000,
                },
                Edit::SetPictureBorder {
                    object,
                    border: Some(PictureBorder::new(color, inches(5))),
                },
            ]
        });
        let markup = body(&applied.source);
        assert!(markup.contains("<a:effectLst>"), "{style:?}");
        assert!(markup.contains(r#"<a:ln w="45720"><a:solidFill><a:srgbClr val="FF8000"/>"#));
        assert_eq!(markup.matches("<a:ln ").count(), 1);
        let mut source = applied.source;
        let object = drawings(&source)[0];
        let style = None;
        apply(&mut source, Edit::SetPictureStyle { object, style }).unwrap();
        assert!(!body(&source).contains("<a:effectLst>"));
        for color in ["red", "12345", "#123456", "auto"] {
            let border = Some(PictureBorder::new(color.to_owned(), inches(5)));
            let refused = apply(&mut source, Edit::SetPictureBorder { object, border });
            assert_eq!(refused, Err(Refusal::InvalidValue));
        }
    }
}

#[test]
fn the_border_of_a_picture_reads_as_an_edit_gave_it() {
    let mut source = open(&package(&format!("<w:p><w:r>{}</w:r></w:p>", inline(1))));
    let object = drawings(&source)[0];
    assert_eq!(source.picture_border(object), None);
    let border = Some(PictureBorder::new("FF8000".to_owned(), inches(5)));
    let edit = Edit::SetPictureBorder {
        object,
        border: border.clone(),
    };
    apply(&mut source, edit).unwrap();
    assert_eq!(source.picture_border(object), border);
}

#[test]
fn a_shape_takes_no_picture_style_and_a_picture_saves_its_file() {
    let original = package(&format!("<w:p><w:r>{}</w:r></w:p>", inline(1)));
    let mut source = open(&original);
    let picture = drawings(&source)[0];
    let saved = source.saved_picture(picture).unwrap();
    assert_eq!(&*saved.data, png());
    assert_eq!(
        (&*saved.extension, saved.content_type),
        ("png", "image/png")
    );
    let at = beside(all_paragraphs(&source)[0], 0, 0);
    let shape = shape(ShapeKind::Oval);
    apply(&mut source, Edit::InsertShape { at, shape }).unwrap();
    let mut others = drawings(&source).into_iter();
    let object = others.find(|drawing| *drawing != picture).unwrap();
    assert_eq!(source.saved_picture(object), None);
    let style = Some(PictureStyle::SoftEdgeOval);
    let refused = apply(&mut source, Edit::SetPictureStyle { object, style });
    assert_eq!(refused, Err(Refusal::NotEditable));
}

/// A document with a picture, a text box that holds `boxed` and an arrow, which float in this
/// order from the back to the front, with their places on the page.
fn three_drawings() -> (SourceDocument, Vec<GroupMember>) {
    let run = anchor(1, 251_658_240, SQUARE);
    let original = package(&format!(
        "<w:p><w:r>{run}</w:r><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>"
    ));
    let mut source = open(&original);
    let picture = drawings(&source)[0];
    let paragraph = all_paragraphs(&source)[1];
    for kind in [ShapeKind::TextBox, ShapeKind::Arrow] {
        let at = beside(paragraph, 0, 0);
        let shape = shape(kind);
        let edit = Edit::InsertShape { at, shape };
        let commit = source.apply(&[edit], None, HistoryMode::New).unwrap();
        if let Some(range) = commit.selection.filter(|_| kind == ShapeKind::TextBox) {
            let text = "boxed".to_owned();
            apply(&mut source, Edit::ReplaceText { range, text }).unwrap();
        }
    }
    let mut all = drawings(&source);
    all.sort_by_key(|drawing| source.object_properties(*drawing).unwrap().order);
    assert_eq!(all[0], picture);
    let places = [(100, 100), (400, 150), (200, 300)];
    let members = all
        .into_iter()
        .zip(places)
        .map(|(object, (left, top))| GroupMember::new(object, inches(left), inches(top)))
        .collect();
    (source, members)
}

/// Whether a text box of `source` holds the text `boxed`.
fn has_boxed(source: &SourceDocument) -> bool {
    let mut stories = source.stories().into_iter();
    stories.any(|story| source.plain_text(source.story_range(story)) == "boxed")
}

/// The kind, the size and the place of each drawing of `source`, from the back to the front.
fn laid(source: &SourceDocument) -> Vec<(ObjectKind, Length, Length, ObjectPosition)> {
    let held = |drawing: &NodeKey| source.object_properties(*drawing).unwrap();
    let mut all = drawings(source);
    all.sort_by_key(|drawing| held(drawing).order);
    let said = |drawing: &NodeKey| {
        let (own, place) = (held(drawing), source.object_position(*drawing));
        (own.kind, own.width, own.height, place.unwrap())
    };
    all.iter().map(said).collect()
}

#[test]
fn a_group_holds_its_drawings_and_comes_apart_where_they_stood() {
    let (mut source, members) = three_drawings();
    let stories = source.stories();
    let paragraph = all_paragraphs(&source)[0];
    let at = ObjectPlace::OnPage {
        paragraph,
        left: inches(100),
        top: inches(100),
    };
    apply(&mut source, Edit::GroupObjects { members, at }).unwrap();
    let [(kind, width, height, _)] = laid(&source)[..] else {
        panic!("one drawing stands");
    };
    // From 1 to 6 inches across and from 1 to 4 down.
    let wanted = (ObjectKind::Group, inches(500), inches(300));
    assert_eq!((kind, width, height), wanted);
    // The text box is the story that it was.
    assert_eq!(source.stories(), stories);
    assert!(has_boxed(&source));
    let object = drawings(&source)[0];
    let (width, height) = (inches(1000), inches(600));
    let resize = Edit::ResizeObject {
        object,
        width,
        height,
    };
    apply(&mut source, resize).unwrap();
    apply(&mut source, Edit::UngroupObject { object, at }).unwrap();
    let place = |left, top| {
        ObjectPosition::new(
            (AcrossFrom::Page, AxisPlace::Offset(inches(left))),
            (DownFrom::Page, AxisPlace::Offset(inches(top))),
        )
    };
    let (picture, shape) = (ObjectKind::Picture, ObjectKind::Shape);
    let wanted = [(picture, 100, 100), (shape, 700, 200), (shape, 300, 500)]
        .map(|(kind, left, top)| (kind, inches(400), inches(200), place(left, top)));
    assert_eq!(laid(&source), wanted);
    assert_eq!(source.stories(), stories);
    assert!(has_boxed(&source));
}

#[test]
fn a_turned_group_gives_its_turn_to_its_drawings() {
    let (mut source, members) = three_drawings();
    let paragraph = all_paragraphs(&source)[0];
    let at = beside(paragraph, 0, 0);
    let pair = members[1..].to_vec();
    apply(&mut source, Edit::GroupObjects { members: pair, at }).unwrap();
    let mut groups = drawings(&source).into_iter();
    let object = groups
        .find(|drawing| source.object_properties(*drawing).unwrap().kind == ObjectKind::Group)
        .unwrap();
    // The pair covers four inches by two and a half.
    let rotation = 90 * 60_000;
    apply(&mut source, Edit::RotateObject { object, rotation }).unwrap();
    apply(&mut source, Edit::UngroupObject { object, at }).unwrap();
    let shapes: Vec<_> = (drawings(&source).into_iter())
        .filter(|drawing| *drawing != members[0].object)
        .collect();
    for drawing in &shapes {
        let held = source.object_properties(*drawing).unwrap();
        assert_eq!(held.rotation, rotation);
        assert_eq!((held.width, held.height), (inches(200), inches(100)));
    }
    let box_place = (shapes.iter())
        .find(|drawing| source.object_properties(**drawing).unwrap().holds_text)
        .and_then(|drawing| source.object_position(*drawing))
        .unwrap();
    // Its middle stood 3 inches across and half an inch down in the group, whose middle is at
    // 2 by 1.25: a quarter turn puts it 0.75 inches right of that middle and 1 inch below.
    assert_eq!(box_place.across.1, AxisPlace::Offset(inches(175)));
    assert_eq!(box_place.down.1, AxisPlace::Offset(inches(175)));
}

#[test]
fn a_group_in_a_group_stays_one_when_the_outer_comes_apart() {
    let (mut source, members) = three_drawings();
    let paragraph = all_paragraphs(&source)[0];
    let at = beside(paragraph, 0, 0);
    let pair = members[1..].to_vec();
    apply(&mut source, Edit::GroupObjects { members: pair, at }).unwrap();
    let inner = (drawings(&source).into_iter())
        .find(|drawing| *drawing != members[0].object)
        .unwrap();
    let both = vec![
        members[0],
        GroupMember::new(inner, inches(200), inches(150)),
    ];
    apply(&mut source, Edit::GroupObjects { members: both, at }).unwrap();
    let object = drawings(&source)[0];
    assert_eq!(drawings(&source).len(), 1);
    assert!(body(&source).contains("<wpg:grpSp>"));
    apply(&mut source, Edit::UngroupObject { object, at }).unwrap();
    let kinds: Vec<_> = (0..2).map(|index| seen(&source, index).kind).collect();
    assert!(kinds.contains(&ObjectKind::Group) && kinds.contains(&ObjectKind::Picture));
}

#[test]
fn a_group_takes_two_floating_drawings_of_one_review() {
    let (mut source, members) = three_drawings();
    let paragraph = all_paragraphs(&source)[0];
    let at = beside(paragraph, 0, 0);
    let group = |members: &[GroupMember]| Edit::GroupObjects {
        members: members.to_vec(),
        at,
    };
    for few in [&members[..0], &members[..1], &[members[0], members[0]]] {
        let refused = apply(&mut source, group(few));
        assert!(refused.is_err());
    }
    let (object, wrap) = (members[0].object, ObjectWrap::InLine);
    apply(
        &mut source,
        Edit::SetObjectWrap {
            object,
            wrap,
            at: None,
        },
    )
    .unwrap();
    assert_eq!(
        apply(&mut source, group(&members)),
        Err(Refusal::NotEditable)
    );
    // One that is suggested beside one that is not.
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let known = drawings(&source);
    let shape = shape(ShapeKind::Oval);
    apply(&mut source, Edit::InsertShape { at, shape }).unwrap();
    let new = (drawings(&source).into_iter())
        .find(|drawing| !known.contains(drawing))
        .unwrap();
    let mixed = [members[1], GroupMember::new(new, inches(0), inches(0))];
    assert_eq!(apply(&mut source, group(&mixed)), Err(Refusal::NotEditable));
    apply(&mut source, group(&members[1..])).unwrap();
    assert!(!body(&source).contains("<wpg:wgp><w:ins "));
}

/// The captions of `source` by the texts of its paragraphs of that style.
fn captions(bytes: &[u8]) -> Vec<String> {
    let mut texts = read_texts(bytes);
    texts.retain(|text| text.starts_with("Figure ") || text.starts_with("Table "));
    texts
}

/// The caption `label` with `text` at `place`.
fn caption(label: &str, text: &str, place: CaptionPlace) -> Edit {
    let caption = NewCaption::new(label.to_owned(), text.to_owned(), place);
    Edit::InsertCaption { caption }
}

#[test]
fn captions_are_numbered_in_their_order_and_the_later_ones_follow() {
    let original = texts();
    let applied = apply_checked(&original, |source| {
        let paragraphs = all_paragraphs(source);
        vec![
            caption("Figure", ": last", CaptionPlace::Below(paragraphs[2])),
            caption("Figure", "", CaptionPlace::Below(paragraphs[0])),
            caption("Table", ": own", CaptionPlace::Above(paragraphs[1])),
        ]
    });
    let wanted = ["Figure 1", "Table 1: own", "Figure 2: last"];
    assert_eq!(captions(&applied.bytes), wanted);
    let markup = body(&applied.source);
    assert_eq!(markup.matches(r#"<w:pStyle w:val="Caption"/>"#).count(), 3);
    assert_eq!(markup.matches(r" SEQ Figure \* ARABIC ").count(), 2);
    // The two figures and the caption above stay with what follows them.
    assert_eq!(markup.matches("<w:keepNext/>").count(), 3);
}

#[test]
fn a_caption_goes_above_a_table_and_into_a_box_beside_a_floating_picture() {
    let run = anchor(1, 251_658_240, SQUARE);
    let original = package(&format!(
        "<w:p><w:r>{run}</w:r><w:r><w:t>one</w:t></w:r></w:p>"
    ));
    let mut source = open(&original);
    let paragraph = all_paragraphs(&source)[0];
    let at = EditPosition::new(paragraph, 3, Affinity::Before);
    let table = NewTable::new(2, 2, 3000);
    apply(&mut source, Edit::InsertTable { at, table }).unwrap();
    let table = (source.body_blocks().into_iter())
        .find_map(|block| match block {
            super::super::Block::Table(node) => Some(node),
            _ => None,
        })
        .unwrap();
    apply(
        &mut source,
        caption("Table", "", CaptionPlace::Above(table)),
    )
    .unwrap();
    let object = drawings(&source)[0];
    let at = beside(all_paragraphs(&source)[0], 0, 110);
    let place = CaptionPlace::Beside { object, at };
    let edit = caption("Figure", " A map", place);
    let commit = source.apply(&[edit], None, HistoryMode::New).unwrap();
    let inside = commit.selection.unwrap().start;
    let text = source.text(inside.paragraph).unwrap().text().to_owned();
    assert_eq!((&*text, inside.offset), ("Figure 1 A map", text.len()));
    let boxes: Vec<_> = (drawings(&source).into_iter())
        .filter(|drawing| *drawing != object)
        .collect();
    let held = source.object_properties(boxes[0]).unwrap();
    assert_eq!((held.width, held.wrap), (inches(200), ObjectWrap::Square));
}

/// A caption that is pasted with the paragraphs around it keeps its field, and the deletion of the
/// number that the field shows takes the field away, but for one that the file had.
#[test]
fn an_edit_leaves_no_half_of_the_field_of_a_caption() {
    let applied = apply_checked(&texts(), |source| {
        let block = all_paragraphs(source)[0];
        vec![caption("Figure", ": a", CaptionPlace::Below(block))]
    });
    // A new source of the file holds the field as its own; the paste brings a new one.
    let mut source = open(&applied.bytes);
    let paragraphs = all_paragraphs(&source);
    let start = |paragraph, offset| EditPosition::new(paragraph, offset, Affinity::After);
    let end = |paragraph, offset| EditPosition::new(paragraph, offset, Affinity::Before);
    let around = EditRange::new(start(paragraphs[0], 1), end(paragraphs[2], 2));
    let paste = Edit::Paste {
        range: EditRange::caret(start(paragraphs[3], 0)),
        fragment: source.copy(around).unwrap(),
        format: PasteFormat::KeepSource,
    };
    apply(&mut source, paste).unwrap();
    let new = |source: &SourceDocument| -> Vec<NodeKey> {
        let fields = source.text_fields().into_iter();
        let new = fields.filter(|(_, field)| field.added);
        new.map(|(paragraph, _)| paragraph).collect()
    };
    let pasted = new(&source);
    assert_eq!((source.text_fields().len(), pasted.len()), (2, 1));
    let range = EditRange::new(start(pasted[0], 7), end(pasted[0], 8));
    let text = String::new();
    apply(&mut source, Edit::ReplaceText { range, text }).unwrap();
    assert_eq!((source.text_fields().len(), new(&source)), (1, Vec::new()));
    assert_eq!(body(&source).matches(r#"fldCharType="begin""#).count(), 1);
}

#[test]
fn a_suggested_caption_goes_with_its_rejection() {
    let original = texts();
    let mut source = open(&original);
    let before = body(&source);
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_own_tracking(true);
    let paragraph = all_paragraphs(&source)[1];
    apply(
        &mut source,
        caption("Figure", "", CaptionPlace::Above(paragraph)),
    )
    .unwrap();
    assert!(body(&source).contains("<w:ins "));
    let (author, accept) = (None, false);
    apply(&mut source, Edit::ReviewAll { author, accept }).unwrap();
    assert_eq!(body(&source), before);
}

#[test]
fn a_caption_needs_a_label_that_a_field_can_name() {
    let original = texts();
    let mut source = open(&original);
    let place = CaptionPlace::Above(all_paragraphs(&source)[0]);
    for label in ["", "  ", "a\"b", "a\\b"] {
        let refused = apply(&mut source, caption(label, "", place));
        assert_eq!(refused, Err(Refusal::InvalidValue));
    }
    apply(&mut source, caption("My Label", "", place)).unwrap();
    assert!(body(&source).contains(r" SEQ My_Label \* ARABIC "));
    let caret = EditPosition::new(all_paragraphs(&source)[0], 0, Affinity::After);
    assert!(source.copy(EditRange::caret(caret)).is_ok());
}
