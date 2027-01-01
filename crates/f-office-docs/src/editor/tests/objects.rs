//! The commands of the pointer: a drag of the selected text, the formats of the text that was
//! just pasted, and the edits of a picture, each one step of the history.

use f_office::Length;
use f_office::transaction::{
    AcrossFrom, AxisPlace, CaptionPlace, DownFrom, Fragment, GroupMember, ObjectPlace,
    ObjectPosition, ObjectWrap, PasteFormat, PictureBorder, PictureStyle, ShapeKind, StoryKey,
    WrapPoint, WrapSides,
};

use super::insert::png;
use super::*;
use crate::editor::commands::{ObjectAction, ObjectChange};
use crate::editor::steps::ObjectStep;

/// Drags the text from `from` to `to` of the paragraph `index` to `target`, and gives the text
/// and the selected text after it.
fn dragged(
    session: &mut EditorSession,
    (index, from, to): (usize, usize, usize),
    target: (usize, usize),
    copy: bool,
) -> (String, String) {
    select(session, index, from, to);
    let to = place(session, target.0, target.1);
    run(session, EditorCommand::MoveSelection { to, copy });
    let range = session.selection_range();
    let text_of = session.source().text(range.start.paragraph).unwrap();
    let chosen = text_of.text()[range.start.offset..range.end.offset].to_owned();
    (text(session), chosen)
}

fn words(text: &str) -> EditorSession {
    session_of(&format!(
        r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>"#
    ))
}

#[test]
fn a_dragged_word_takes_its_space_along_in_one_step() {
    let before = "First bullet item\nend";
    for (range, target, after, chosen) in [
        // To the end of the text, to its start, between two words and into another paragraph.
        ((0, 0, 5), (0, 17), "bullet item First\nend", "First"),
        ((0, 13, 17), (0, 0), "item First bullet\nend", "item"),
        ((0, 0, 5), (0, 13), "bullet First item\nend", "First"),
        ((0, 6, 12), (1, 3), "First item\nend bullet", "bullet"),
        ((0, 6, 12), (1, 0), "First item\nbullet end", "bullet"),
        // A word taken with its space, and a part of a word.
        ((0, 0, 6), (0, 17), "bullet item First\nend", "First"),
        ((0, 1, 3), (0, 17), "Fst bullet itemir\nend", "ir"),
    ] {
        let mut session = words("First bullet item");
        let found = dragged(&mut session, range, target, false);
        assert_eq!(
            found,
            (after.to_owned(), chosen.to_owned()),
            "{range:?} to {target:?}"
        );
        run(&mut session, EditorCommand::Undo);
        assert_eq!(text(&session), before);
        assert!(!session.can_undo(), "the move is one step");
    }
}

#[test]
fn a_drag_with_ctrl_copies_and_a_drop_on_the_selection_changes_nothing() {
    let mut session = words("First bullet item");
    let found = dragged(&mut session, (0, 0, 5), (1, 3), true);
    assert_eq!(found.0, "First bullet item\nend First");
    let mut session = words("First bullet item");
    select(&mut session, 0, 6, 12);
    for offset in [6, 9, 12] {
        let to = place(&session, 0, offset);
        assert!(session.selection_holds(to));
        let outcome = run(
            &mut session,
            EditorCommand::MoveSelection { to, copy: false },
        );
        assert_eq!(outcome, CommandOutcome::NoOp);
    }
    assert!(!session.can_undo());
}

#[test]
fn a_drag_in_suggesting_mode_is_a_tracked_move() {
    let mut session = words("First bullet item");
    session.set_revision_author(Some("Alice".to_owned()));
    let date = Some("2026-12-31T10:11:12Z".to_owned());
    session.host_mut().set_revision_date(date);
    run(
        &mut session,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    let (after, chosen) = dragged(&mut session, (0, 6, 12), (1, 3), false);
    assert_eq!(after, "First item\nend bullet", "without what moved away");
    assert_eq!(chosen, "bullet");
    let xml = main_xml(&session);
    assert!(xml.contains("<w:moveFrom ") && xml.contains("<w:moveTo "));
    assert!(!xml.contains("<w:del ") && !xml.contains("<w:ins "));
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "First bullet item\nend");
}

#[test]
fn a_redone_drag_leaves_the_selection_in_the_text() {
    let mut session = words("one two three");
    let (after, _) = dragged(&mut session, (0, 0, 4), (0, 8), false);
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "one two three\nend");
    run(&mut session, EditorCommand::Redo);
    assert_eq!(text(&session), after);
    let focus = session.selection().focus;
    let length = session.source().text(focus.paragraph).unwrap().text().len();
    assert_eq!(focus.offset, "two one ".len());
    assert!(focus.offset <= length);
}

/// A bold and red word on the clipboard.
fn red_word() -> Fragment {
    let mut session = session_of(
        r#"<w:p><w:r><w:rPr><w:b/><w:color w:val="C00000"/></w:rPr><w:t>red</w:t></w:r></w:p>"#,
    );
    select(&mut session, 0, 0, 3);
    match run(&mut session, EditorCommand::Copy) {
        CommandOutcome::Clipboard { payload, .. } => payload,
        other => panic!("{other:?}"),
    }
}

/// Checks that the pasted red word takes `format` in place, and its color only from its source.
fn check_format(session: &mut EditorSession, format: PasteFormat) {
    run(session, EditorCommand::SetPasteFormat(format));
    assert_eq!(text(session), "ab red\nend", "{format:?}");
    assert_eq!(session.paste_offer().unwrap().1, format);
    let kept = main_xml(session).contains("C00000");
    assert_eq!(kept, format == PasteFormat::KeepSource, "{format:?}");
}

#[test]
fn the_format_of_a_paste_changes_in_place_and_one_undo_takes_the_paste_back() {
    let mut session = words("ab ");
    select(&mut session, 0, 3, 3);
    run(&mut session, EditorCommand::Paste(red_word()));
    let (end, format) = session.paste_offer().unwrap();
    assert_eq!((end.offset, format), (6, PasteFormat::KeepSource));
    assert_eq!(bold(&mut session, 0, 3, 6), TriState::On);
    select(&mut session, 0, 6, 6);
    assert!(session.paste_offer().is_some(), "a caret keeps the offer");
    for format in [
        PasteFormat::TextOnly,
        PasteFormat::Merge,
        PasteFormat::KeepSource,
    ] {
        check_format(&mut session, format);
    }
    run(&mut session, EditorCommand::Undo);
    assert_eq!(text(&session), "ab \nend");
    assert!(!session.can_undo(), "the paste is one step");
    assert_eq!(session.paste_offer(), None);
}

#[test]
fn typing_ends_the_offer_of_a_paste_and_plain_text_makes_none() {
    let mut session = words("ab ");
    select(&mut session, 0, 3, 3);
    run(&mut session, EditorCommand::Paste(Fragment::plain("text")));
    assert_eq!(session.paste_offer(), None);
    run(&mut session, EditorCommand::Paste(red_word()));
    type_text(&mut session, "x");
    assert_eq!(session.paste_offer(), None);
    let outcome = run(
        &mut session,
        EditorCommand::SetPasteFormat(PasteFormat::TextOnly),
    );
    assert_eq!(outcome, CommandOutcome::NoOp);
}

/// The first drawing of the document.
fn drawing(session: &EditorSession) -> NodeKey {
    let part = session.source().main();
    let mut stack = vec![part.root_element().unwrap()];
    while let Some(node) = stack.pop() {
        if part.name(node).is_some_and(|name| name.local == "drawing") {
            return node;
        }
        stack.extend(part.children(node));
    }
    panic!("the document holds no drawing")
}

#[test]
fn a_picture_takes_several_changes_in_one_step_and_the_selection_stays() {
    let mut session = words("ab");
    session.insert_image(png(4, 4), None).unwrap();
    let object = drawing(&session);
    select(&mut session, 1, 1, 2);
    let selection = session.selection();
    let inch = Length::from_points(72).unwrap();
    run(
        &mut session,
        EditorCommand::EditObject {
            object,
            changes: vec![
                ObjectChange::Size {
                    width: inch,
                    height: inch,
                },
                ObjectChange::AltText("A mark".to_owned()),
            ],
        },
    );
    let xml = main_xml(&session);
    assert!(xml.contains(r#"cx="914400" cy="914400""#) && xml.contains(r#"descr="A mark""#));
    assert_eq!(session.selection(), selection);
    run(&mut session, EditorCommand::Undo);
    assert!(!main_xml(&session).contains("A mark"));
    let refused = session.dispatch(EditorCommand::EditObject {
        object,
        changes: vec![ObjectChange::Wrap {
            wrap: ObjectWrap::Square,
            at: None,
        }],
    });
    assert!(
        refused.is_err(),
        "a drawing in line needs a place to float at"
    );
    run(
        &mut session,
        EditorCommand::EditObject {
            object,
            changes: vec![ObjectChange::Delete],
        },
    );
    assert!(!main_xml(&session).contains("w:drawing"));
}

/// Makes `change` of a picture before "ab" with the caret at the end of that text, undoes it and
/// makes it again: where the caret is after each, and the text after one more letter.
fn caret_through_history(change: impl Fn(&EditorSession) -> ObjectChange) -> ([usize; 3], String) {
    let mut session = words("ab");
    session.insert_image(png(4, 4), None).unwrap();
    let (object, changes) = (drawing(&session), vec![change(&session)]);
    select(&mut session, 0, 5, 5);
    let steps = [
        EditorCommand::EditObject { object, changes },
        EditorCommand::Undo,
        EditorCommand::Redo,
    ];
    let carets = steps.map(|step| {
        run(&mut session, step);
        session.selection().focus.offset
    });
    type_text(&mut session, "c");
    (carets, text(&session))
}

#[test]
fn a_redo_moves_the_caret_with_the_text_as_the_edit_did() {
    let expected = ([2, 5, 2], "abc\nend".to_owned());
    let floats = |session: &EditorSession| ObjectChange::Wrap {
        wrap: ObjectWrap::Square,
        at: Some(ObjectPlace::OnPage {
            paragraph: paragraph(session, 0),
            left: Length::from_points(72).unwrap(),
            top: Length::from_points(72).unwrap(),
        }),
    };
    assert_eq!(caret_through_history(floats), expected);
    assert_eq!(caret_through_history(|_| ObjectChange::Delete), expected);
}

#[test]
fn a_cut_picture_pastes_with_its_file_and_a_merged_paste_takes_the_look_of_its_place() {
    let mut session = words("ab");
    session.insert_image(png(4, 4), None).unwrap();
    let object = drawing(&session);
    let outcome = run(
        &mut session,
        EditorCommand::CopyObject { object, cut: true },
    );
    let CommandOutcome::Clipboard { payload, mutated } = outcome else {
        panic!("{outcome:?}")
    };
    assert!(mutated && !main_xml(&session).contains("w:drawing"));
    run(&mut session, EditorCommand::Undo);
    assert!(
        main_xml(&session).contains("w:drawing"),
        "a cut is one step"
    );
    let mut other = words("other");
    select(&mut other, 0, 2, 2);
    run(&mut other, EditorCommand::Paste(payload));
    assert!(main_xml(&other).contains("w:drawing"));
    assert_eq!(text(&other), "ot\u{fffc}her\nend");

    let mut merged = words("ab ");
    select(&mut merged, 0, 3, 3);
    run(&mut merged, EditorCommand::PasteMerged(red_word()));
    assert_eq!(
        merged.paste_offer().map(|(_, format)| format),
        Some(PasteFormat::Merge)
    );
}

#[test]
fn pasted_words_are_parted_from_the_words_beside_them() {
    let pasted = |at: usize| {
        let mut session = words("one two");
        select(&mut session, 0, at, at);
        run(&mut session, EditorCommand::Paste(red_word()));
        let shown = text(&session);
        run(&mut session, EditorCommand::Undo);
        assert_eq!(text(&session), "one two\nend", "one undo takes the paste");
        shown
    };
    let red = red_word().plain_text;
    assert_eq!(pasted(0), format!("{red} one two\nend"));
    assert_eq!(pasted(3), format!("one {red} two\nend"));
    assert_eq!(pasted(4), format!("one {red} two\nend"));
    assert_eq!(pasted(7), format!("one two {red}\nend"));
    assert_eq!(pasted(1), format!("o{red}ne two\nend"), "inside a word");
}

fn inches(count: i64) -> Length {
    Length::from_points(count * 72).unwrap()
}

/// Draws a shape of the kind `kind` at the caret, and gives its drawing.
fn shape(session: &mut EditorSession, kind: ShapeKind) -> NodeKey {
    let known = session.source().drawings();
    run(session, EditorCommand::InsertShape(kind));
    let new = session.source().drawings();
    *new.iter().find(|one| !known.contains(one)).unwrap()
}

#[test]
fn a_new_shape_floats_in_front_of_the_text_at_the_caret() {
    let mut session = words("ab");
    select(&mut session, 0, 1, 1);
    for kind in [
        ShapeKind::Rectangle,
        ShapeKind::RoundedRectangle,
        ShapeKind::Oval,
        ShapeKind::Line,
        ShapeKind::Arrow,
    ] {
        let object = shape(&mut session, kind);
        let shown = session.source().object_properties(object).unwrap();
        assert_eq!(shown.wrap, ObjectWrap::InFront, "{kind:?}");
        assert!(matches!(session.active_story(), StoryKey::Body));
        assert_eq!(session.undo_list(1), [EditStep::Shape(kind)]);
    }
}

#[test]
fn a_new_text_box_takes_the_caret_and_no_shape() {
    let mut session = words("ab");
    shape(&mut session, ShapeKind::TextBox);
    assert!(matches!(session.active_story(), StoryKey::TextBox(_)));
    type_text(&mut session, "in the box");
    assert!(main_xml(&session).contains("in the box"));
    let inside = EditorCommand::InsertShape(ShapeKind::Oval);
    assert!(session.is_turned_off(&inside));
    assert!(
        session.dispatch(inside).is_err(),
        "a text box takes no shape"
    );
}

/// The changes of a picture that the Layout dialog, its wrap points and its look make, with the
/// name of each step.
fn layout_changes() -> Vec<(ObjectChange, ObjectStep)> {
    let corners = [(0, 0), (21_600, 0), (10_800, 21_600)];
    let points = corners.map(|(x, y)| WrapPoint { x, y }).to_vec();
    let position = ObjectPosition::new(
        (AcrossFrom::Page, AxisPlace::Offset(inches(1))),
        (DownFrom::Margin, AxisPlace::Offset(inches(2))),
    );
    let distances = f_office::Edges {
        left: inches(1),
        top: Length::ZERO,
        right: inches(1),
        bottom: Length::ZERO,
    };
    let sides = WrapSides::Left;
    let border = PictureBorder::new("C00000".to_owned(), Length::from_points(3).unwrap());
    vec![
        (
            ObjectChange::WrapPoints(Some(points)),
            ObjectStep::WrapPoints,
        ),
        (ObjectChange::WrapPoints(None), ObjectStep::WrapPoints),
        (ObjectChange::Position(position), ObjectStep::Layout),
        (
            ObjectChange::TextWrapping { sides, distances },
            ObjectStep::Layout,
        ),
        (ObjectChange::KeepAspect(false), ObjectStep::Layout),
        (
            ObjectChange::PictureStyle(Some(PictureStyle::SoftEdgeOval)),
            ObjectStep::PictureStyle,
        ),
        (
            ObjectChange::PictureBorder(Some(border)),
            ObjectStep::PictureBorder,
        ),
    ]
}

/// A session with a floating picture whose text follows its outline.
fn floating_picture() -> (EditorSession, NodeKey) {
    let mut session = words("ab");
    session.insert_image(png(4, 4), None).unwrap();
    let object = drawing(&session);
    let at = Some(ObjectPlace::OnPage {
        paragraph: paragraph(&session, 0),
        left: inches(1),
        top: inches(1),
    });
    let wrap = ObjectWrap::Tight;
    let changes = vec![ObjectChange::Wrap { wrap, at }];
    run(&mut session, EditorCommand::EditObject { object, changes });
    (session, object)
}

#[test]
fn each_change_of_a_layout_is_one_named_step() {
    let (mut session, object) = floating_picture();
    for (change, step) in layout_changes() {
        let before = main_xml(&session);
        let changes = vec![change.clone()];
        run(&mut session, EditorCommand::EditObject { object, changes });
        assert_ne!(main_xml(&session), before, "{change:?}");
        assert_eq!(session.undo_list(1), [EditStep::Object(step)]);
        run(&mut session, EditorCommand::Undo);
        assert_eq!(main_xml(&session), before);
        run(&mut session, EditorCommand::Redo);
    }
    // A dialog that changes a size and a position makes one step of the name of the dialog.
    let size = ObjectChange::Size {
        width: inches(2),
        height: inches(2),
    };
    let (position, _) = layout_changes().swap_remove(2);
    let changes = vec![size, position];
    run(&mut session, EditorCommand::EditObject { object, changes });
    let layout = EditStep::Object(ObjectStep::Layout);
    assert_eq!(session.undo_list(1), [layout]);
    // The picture's own size, as Reset gives it: four pixels of 96 to an inch.
    let pixels = Length::from_points(3).unwrap();
    assert_eq!(session.picture_size(object), Some((pixels, pixels)));
}

#[test]
fn several_objects_move_and_go_in_one_step_and_form_one_group() {
    let mut session = words("ab");
    let objects = [ShapeKind::Rectangle, ShapeKind::Oval].map(|kind| shape(&mut session, kind));
    let count = |session: &EditorSession| session.source().drawings().len();
    let gone = objects.map(|object| (object, vec![ObjectChange::Delete]));
    run(&mut session, EditorCommand::EditObjects(gone.to_vec()));
    assert_eq!(count(&session), 0);
    run(&mut session, EditorCommand::Undo);
    assert_eq!(count(&session), 2);
    let at = ObjectPlace::WithText {
        paragraph: paragraph(&session, 0),
        left: Length::ZERO,
        top: Length::ZERO,
    };
    let member = |object| GroupMember::new(object, Length::ZERO, Length::ZERO);
    let members = objects.map(member).to_vec();
    run(&mut session, EditorCommand::GroupObjects { members, at });
    assert_eq!(count(&session), 1);
    let object = session.source().drawings()[0];
    let changes = vec![ObjectChange::Ungroup(at)];
    run(&mut session, EditorCommand::EditObject { object, changes });
    assert_eq!(count(&session), 2);
    let ungroup = EditStep::Object(ObjectStep::Ungroup);
    let group = EditStep::Command(EditorCommandKind::GroupObjects);
    assert_eq!(session.undo_list(2), [ungroup, group]);
}

fn caption(text: &str, above: bool, place: Option<CaptionPlace>) -> EditorCommand {
    EditorCommand::InsertCaption {
        label: "Figure".to_owned(),
        text: text.to_owned(),
        above,
        place,
    }
}

#[test]
fn a_caption_stands_at_the_paragraph_of_the_caret_and_keeps_a_word_off_its_number() {
    let mut session = words("ab");
    select(&mut session, 0, 1, 1);
    run(&mut session, caption("a map", false, None));
    assert_eq!(text(&session), "ab\nFigure 1 a map\nend");
    select(&mut session, 2, 1, 1);
    run(&mut session, caption(": the end", true, None));
    assert_eq!(text(&session), "ab\nFigure 1 a map\nFigure 2: the end\nend");
    assert_eq!(session.source().text_fields().len(), 2);
}

/// A person who may only comment draws nothing, also not as a suggestion, and a reader nothing at
/// all; the controls of both are off.
#[test]
fn a_commenter_and_a_reader_lay_no_drawing_out() {
    let (mut session, object) = floating_picture();
    let mut commands: Vec<EditorCommand> = (layout_changes().into_iter())
        .map(|(change, _)| EditorCommand::EditObject {
            object,
            changes: vec![change],
        })
        .collect();
    commands.push(EditorCommand::InsertShape(ShapeKind::TextBox));
    commands.push(caption("", false, None));
    commands.push(EditorCommand::OpenObjectLayout);
    commands.push(EditorCommand::OpenInsertCaption);
    let before = main_xml(&session);
    for access in [EditingAccess::Comment, EditingAccess::View] {
        session.set_editing_access(access);
        for command in &commands {
            let refused = session.dispatch(command.clone());
            assert_eq!(refused, Err(EditRefusal::NotAllowed), "{command:?}");
            assert!(access == EditingAccess::View || session.is_turned_off(command));
        }
        for action in [
            ObjectAction::EditWrapPoints,
            ObjectAction::Group,
            ObjectAction::Ungroup,
        ] {
            let command = EditorCommand::ChangeSelectedObject(action);
            assert_eq!(
                session.is_turned_off(&command),
                access == EditingAccess::Comment
            );
        }
        assert_eq!(main_xml(&session), before);
    }
}
