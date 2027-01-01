//! Tests of new drawings in a room: every shape and text box, groups, and captions reach the other
//! copies and the written file, in Editing and in Suggesting mode; people who work on one drawing
//! or one group at once end with one document; and a commenter makes none of them.

use f_office::transaction::{
    AcrossAlign, AcrossFrom, AxisPlace, CaptionPlace, DownFrom, GroupMember, NewCaption, NewShape,
    ObjectKind, ObjectPlace, ObjectPosition, ObjectWrap, PictureStyle, ShapeKind, WrapPoint,
};

use super::commenter::Shared;
use super::objects::{file, inches};
use super::random::keep_checkpoint;
use super::review::{ADA, sign_in, suggest};
use super::*;

const SHAPES: [ShapeKind; 6] = [
    ShapeKind::Rectangle,
    ShapeKind::RoundedRectangle,
    ShapeKind::Oval,
    ShapeKind::Line,
    ShapeKind::Arrow,
    ShapeKind::TextBox,
];

/// The place beside the paragraph `index` of the body of `client` at `left` and `top` hundredths
/// of an inch.
fn beside(client: &Client, index: usize, (left, top): (i64, i64)) -> ObjectPlace {
    ObjectPlace::WithText {
        paragraph: body_paragraphs(client.source())[index],
        left: inches(left),
        top: inches(top),
    }
}

/// The edit that draws the shape `kind` beside the paragraph `index` of `client`.
fn drawn(client: &Client, kind: ShapeKind, index: usize) -> Edit {
    let shape = NewShape::new(kind, inches(150), inches(75));
    let at = beside(client, index, (50, 25));
    Edit::InsertShape { at, shape }
}

/// The floating drawings of `client` in their order from the back to the front.
fn floating(client: &Client) -> Vec<NodeKey> {
    let source = client.source();
    let order = |drawing: &NodeKey| {
        let held = source.object_properties(*drawing).unwrap();
        held.wrap.floats().then_some(held.order)
    };
    let mut found = source.drawings();
    found.retain(|drawing| order(drawing).is_some());
    found.sort_by_key(|drawing| order(drawing));
    found
}

/// The edit that groups the drawings `members` of `client` beside its paragraph `index`.
fn grouped(client: &Client, members: &[NodeKey], index: usize) -> Edit {
    let places = [(100, 100), (300, 150), (150, 250), (50, 50)];
    let members = (members.iter().zip(places))
        .map(|(object, (left, top))| GroupMember::new(*object, inches(left), inches(top)))
        .collect();
    let at = beside(client, index, (100, 50));
    Edit::GroupObjects { members, at }
}

/// The caption of the label `label` with `text` at `place`.
fn caption(label: &str, text: &str, place: CaptionPlace) -> Edit {
    let caption = NewCaption::new(label.to_owned(), text.to_owned(), place);
    Edit::InsertCaption { caption }
}

/// Keeps the file of `room` for Word under the name `name` and the number `step`.
fn keep(room: &Room, name: &str, step: usize) {
    let docx = room.clients[0].doc().export_docx().unwrap();
    keep_checkpoint(name, 0, step, &docx);
}

/// Types `text` in the text box that the last edit of `client` made.
fn type_in_box(client: &mut Client, made: &Commit, text: &str) {
    let range = made.selection.unwrap();
    let text = text.to_owned();
    edit(client, Edit::ReplaceText { range, text });
}

/// The texts of the text boxes of `client`.
fn boxes(client: &Client) -> Vec<String> {
    let source = client.source();
    let stories = source.stories().into_iter();
    stories
        .filter(|story| matches!(story, StoryKey::TextBox(_)))
        .map(|story| source.plain_text(source.story_range(story)))
        .collect()
}

#[test]
fn every_shape_reaches_the_other_copies_drawn_and_suggested() {
    let mut room = Room::new(&document(&["one", "two"], None), &[1, 2, 3]);
    sign_in(room.client(1), "Ada", Some(ADA));
    for (step, kind) in SHAPES.into_iter().enumerate() {
        let (count, suggested) = (step % 2, step % 3 == 1);
        let made = drawn(&room.clients[count], kind, count);
        if suggested {
            let made = drawn(&room.clients[1], kind, count);
            suggest(room.client(1), made);
        } else {
            let made = edit(room.client(count), made);
            if kind == ShapeKind::TextBox {
                type_in_box(room.client(count), &made, "In the box");
            }
        }
        room.sync();
        room.check();
        assert_eq!(room.clients[2].source().drawings().len(), step + 1);
    }
    keep(&room, "shapes", 0);
    assert_eq!(boxes(&room.clients[2]), ["In the box"]);
    for copy in 0..2 {
        while SourceHost::undo(room.client(copy)).unwrap().is_some() {}
    }
    room.sync();
    room.check();
    assert!(room.clients[2].source().drawings().is_empty());
}

#[test]
fn people_who_change_different_sides_of_a_layout_all_keep_their_change() {
    let mut room = Room::new(&file(), &[1, 2, 3]);
    let object = floating(&room.clients[0])[0];
    let (wrap, at) = (ObjectWrap::Tight, None);
    edit(room.client(0), Edit::SetObjectWrap { object, wrap, at });
    room.sync();
    let points: Vec<WrapPoint> = [(0, 0), (10_800, 21_600), (21_600, 0)]
        .map(|(x, y)| WrapPoint { x, y })
        .to_vec();
    let position = ObjectPosition::new(
        (AcrossFrom::Page, AxisPlace::Align(AcrossAlign::Center)),
        (DownFrom::Page, AxisPlace::Offset(inches(300))),
    );
    for copy in 0..3 {
        let object = floating(&room.clients[copy])[0];
        let own = match copy {
            0 => vec![Edit::SetWrapPoints {
                object,
                points: Some(points.clone()),
            }],
            1 => vec![
                Edit::SetObjectPosition { object, position },
                Edit::KeepAspect { object, on: true },
            ],
            _ => vec![Edit::SetPictureStyle {
                object,
                style: Some(PictureStyle::SoftEdgeOval),
            }],
        };
        for change in own {
            edit(room.client(copy), change);
        }
    }
    room.sync();
    room.check();
    keep(&room, "shapes", 1);
    for client in &room.clients {
        let object = floating(client)[0];
        let source = client.source();
        assert_eq!(source.wrap_points(object), Some((points.clone(), true)));
        assert_eq!(source.object_position(object), Some(position));
        assert!(source.keeps_aspect(object));
        let docx = client.doc().export_docx().unwrap();
        let source = open_source(&docx).unwrap();
        let object = source.drawings().into_iter().find(|one| {
            source
                .object_properties(*one)
                .is_some_and(|held| held.wrap.floats())
        });
        let part = source.part_of(object.unwrap());
        let markup = String::from_utf8(part.node_bytes(object.unwrap())).unwrap();
        assert!(markup.contains("<a:softEdge ") && markup.contains(r#"prst="ellipse""#));
    }
}

/// A room of three copies of the file of the tests of pictures with a text box that holds `boxed`
/// and an oval beside its third paragraph.
fn with_shapes() -> Room {
    let mut room = Room::new(&file(), &[1, 2, 3]);
    let own = drawn(&room.clients[0], ShapeKind::TextBox, 2);
    let made = edit(room.client(0), own);
    type_in_box(room.client(0), &made, "boxed");
    let own = drawn(&room.clients[0], ShapeKind::Oval, 2);
    edit(room.client(0), own);
    room.sync();
    room.check();
    room
}

#[test]
fn a_group_takes_the_text_that_another_types_in_its_box_and_comes_apart_for_all() {
    let mut room = with_shapes();
    let before = floating(&room.clients[0]).len();
    let members = floating(&room.clients[0]);
    let own = grouped(&room.clients[0], &members, 2);
    edit(room.client(0), own);
    // Another copy types in the text box that goes into the group.
    let source = room.clients[1].source();
    let story = source
        .stories()
        .into_iter()
        .find(|story| matches!(story, StoryKey::TextBox(_)));
    let range = EditRange::caret(source.story_range(story.unwrap()).unwrap().end);
    let text = " text".to_owned();
    edit(room.client(1), Edit::ReplaceText { range, text });
    room.sync();
    room.check();
    keep(&room, "shapes", 2);
    for client in &room.clients {
        assert_eq!(boxes(client), ["boxed text"]);
        let groups = floating(client);
        assert_eq!(groups.len(), 1);
        let held = client.source().object_properties(groups[0]).unwrap();
        assert_eq!(held.kind, ObjectKind::Group);
    }
    let object = floating(&room.clients[2])[0];
    let at = beside(&room.clients[2], 2, (100, 50));
    edit(room.client(2), Edit::UngroupObject { object, at });
    room.sync();
    room.check();
    keep(&room, "shapes", 3);
    assert_eq!(floating(&room.clients[1]).len(), before);
    assert_eq!(boxes(&room.clients[1]), ["boxed text"]);
    SourceHost::undo(room.client(2)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(floating(&room.clients[1]).len(), 1);
    // The group is the other person's too now: its drawings do not stand beside it.
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    let held = floating(&room.clients[1]).len();
    assert!(held == 1 || held == before, "{held}");
}

#[test]
fn a_drawing_that_one_moves_while_another_groups_it_stands_in_the_group_alone() {
    let mut room = with_shapes();
    let members = floating(&room.clients[0]);
    let own = grouped(&room.clients[0], &members, 2);
    edit(room.client(0), own);
    let object = floating(&room.clients[1])[1];
    let to = beside(&room.clients[1], 0, (10, 10));
    edit(room.client(1), Edit::MoveObject { object, to });
    room.sync();
    room.check();
    assert_eq!(floating(&room.clients[2]).len(), 1);
    // It comes out of the group once, whoever takes the group apart.
    for copy in 1..3 {
        let object = floating(&room.clients[copy])[0];
        let at = beside(&room.clients[copy], 2, (100, 50));
        edit(room.client(copy), Edit::UngroupObject { object, at });
    }
    room.sync();
    room.check();
    assert_eq!(floating(&room.clients[0]).len(), members.len());
    assert_eq!(boxes(&room.clients[0]), ["boxed"]);
}

#[test]
fn two_people_who_group_the_same_drawings_at_once_get_one_group() {
    let mut room = with_shapes();
    for copy in 0..2 {
        let members = floating(&room.clients[copy]);
        let own = grouped(&room.clients[copy], &members, 2);
        edit(room.client(copy), own);
    }
    room.sync();
    room.check();
    keep(&room, "shapes", 4);
    assert_eq!(floating(&room.clients[2]).len(), 1);
    assert_eq!(boxes(&room.clients[2]), ["boxed"]);
}

#[test]
fn captions_reach_every_copy_with_their_numbers() {
    let mut room = Room::new(
        &document(&["one", "two", "three"], Some((1, 2))),
        &[1, 2, 3],
    );
    sign_in(room.client(1), "Ada", Some(ADA));
    let paragraph = |room: &Room, copy: usize, index| {
        let place = body_paragraphs(room.clients[copy].source())[index];
        CaptionPlace::Below(place)
    };
    let own = caption("Figure", ": last", paragraph(&room, 0, 2));
    edit(room.client(0), own);
    room.sync();
    room.check();
    let own = caption("Figure", ": first", paragraph(&room, 1, 0));
    edit(room.client(1), own);
    room.sync();
    room.check();
    let table = tables(room.clients[2].source())[0];
    edit(
        room.client(2),
        caption("Table", "", CaptionPlace::Above(table)),
    );
    let own = caption("Figure", " suggested", paragraph(&room, 1, 0));
    suggest(room.client(1), own);
    room.sync();
    room.check();
    keep(&room, "shapes", 5);
    let source = room.clients[2].source();
    let text = source.plain_text(None);
    // The suggested one leaves the numbers of the others to an update of their fields.
    for wanted in ["Figure 1 suggested", "Figure 1: first", "Table 1"] {
        assert!(text.contains(wanted), "{text}");
    }
    assert!(text.contains("Figure 2: last"), "{text}");
    for client in &room.clients {
        let docx = client.doc().export_docx().unwrap();
        let fields = open_source(&docx).unwrap().text_fields();
        assert_eq!(fields.len(), 4);
    }
    // A person edits beside a number that another made, and another rejects a suggested caption.
    let client = room.client(2);
    let first = body_paragraphs(client.source())[1];
    let at = typing(client.source(), first, usize::MAX);
    let (range, text) = (EditRange::caret(at), " more".to_owned());
    edit(client, Edit::ReplaceText { range, text });
    room.sync();
    room.check();
    let (author, accept) = (None, false);
    edit(room.client(0), Edit::ReviewAll { author, accept });
    room.sync();
    room.check();
    assert_eq!(room.clients[1].source().text_fields().len(), 3);
}

#[test]
fn a_commenter_draws_no_shape_makes_no_group_and_writes_no_caption() {
    let of = |client: &Client, kind| drawn(client, kind, 0);
    for kind in SHAPES {
        let mut shared = Shared::of(&file());
        shared.refused(|client| of(client, kind));
    }
    let docx = with_shapes().clients[0].doc().export_docx().unwrap();
    let mut shared = Shared::of(&docx);
    shared.refused(|client| grouped(client, &floating(client), 2));
    let caption_of = |client: &Client| {
        let place = CaptionPlace::Below(body_paragraphs(client.source())[0]);
        caption("Figure", "", place)
    };
    shared.refused(caption_of);
    shared.refused(|client| {
        let (object, at) = (floating(client)[0], beside(client, 0, (0, 0)));
        caption("Figure", "", CaptionPlace::Beside { object, at })
    });
    let members = floating(&shared.room.clients[0]);
    let own = grouped(&shared.room.clients[0], &members, 2);
    edit(shared.room.client(0), own);
    shared.send(0);
    shared.refused(|client| {
        let (object, at) = (floating(client)[0], beside(client, 2, (0, 0)));
        Edit::UngroupObject { object, at }
    });
}
