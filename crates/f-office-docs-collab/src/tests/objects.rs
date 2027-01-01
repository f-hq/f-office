//! Tests of the pictures and the shapes in a room: every edit of one reaches the other copies, in
//! a line of text and floating, two people who change different parts of one both keep their
//! change, an undo takes back the copy's own change alone, a tracked deletion is one in every
//! copy, and a picture whose bytes come late shows a gray one until then.

use std::sync::Arc;

use f_office::transaction::{
    AcrossAlign, AcrossFrom, AxisPlace, DownFrom, HeaderPages, ImageFile, Inline, ObjectFile,
    ObjectOrder, ObjectPlace, ObjectPosition, ObjectProperties, ObjectWrap, PictureBorder,
    PictureStyle, WrapPoint, WrapSides,
};
use f_office::{Edges, ImageFormat, Length};

use super::review::{ADA, sign_in, suggest};
use super::*;
use crate::drawing::is_drawing_key;
use crate::media::{PNG_START, push_chunk, stand_in_name};
use crate::stamp::{each_revision, revision_of};

/// The EMUs of an inch.
const INCH: i64 = 914_400;

/// `hundredths` hundredths of an inch.
pub(super) fn inches(hundredths: i64) -> Length {
    Length::from_emus(hundredths * INCH / 100).unwrap()
}

/// A PNG file of one pixel whose gray is `seed`, which every reader takes.
pub(super) fn png(seed: u8) -> Vec<u8> {
    let sum = [0, 2 + seed, 0, 1 + seed];
    let pixel = [0x78, 0x01, 0x01, 0x02, 0x00, 0xFD, 0xFF, 0x00, seed];
    let mut bytes = PNG_START.to_vec();
    push_chunk(&mut bytes, *b"IDAT", &[&pixel[..], &sum[..]].concat());
    push_chunk(&mut bytes, *b"IEND", &[]);
    bytes
}

/// The picture of the file [`png`] of `seed`.
pub(super) fn image(seed: u8) -> ImageFile {
    ImageFile::new(ImageFormat::Png, png(seed), (inches(200), inches(100))).unwrap()
}

/// The edit that puts the picture of `seed` at `at`.
pub(super) fn picture(at: EditPosition, seed: u8) -> Edit {
    Edit::InsertPicture {
        at,
        picture: Inline::new(image(seed), format!("picture {seed}")),
    }
}

/// A file with the paragraphs `one`, `two` and `three`, a picture in the line of the first, a
/// floating one held by the second, and one in a header.
pub(super) fn file() -> Vec<u8> {
    with_pictures(&document(&["one", "two", "three"], None))
}

/// The document `docx` with a picture in the line of its first paragraph, a floating one held by
/// the second, and one in a new header.
pub(super) fn with_pictures(docx: &[u8]) -> Vec<u8> {
    let mut source = open_source(docx).unwrap();
    let paragraphs = body_paragraphs(&source);
    let apply = |source: &mut SourceDocument, edit: Edit| {
        source.apply(&[edit], None, HistoryMode::New).unwrap()
    };
    let at = typing(&source, paragraphs[0], usize::MAX);
    apply(&mut source, picture(at, 1));
    let at = typing(&source, paragraphs[1], 0);
    apply(&mut source, picture(at, 2));
    let object = drawing_in(&source, paragraphs[1]);
    apply(
        &mut source,
        floated(object, paragraphs[1], ObjectWrap::Square),
    );
    let at = source.start().unwrap();
    let pages = HeaderPages::Default;
    let made = apply(&mut source, Edit::InsertHeader { at, pages });
    apply(&mut source, picture(made.selection.unwrap().end, 3));
    source.write_package(docx, &Limits::default()).unwrap()
}

/// The edit that lets the drawing `object` float with the wrap `wrap` beside `paragraph`.
pub(super) fn floated(object: NodeKey, paragraph: NodeKey, wrap: ObjectWrap) -> Edit {
    Edit::SetObjectWrap {
        object,
        wrap,
        at: Some(ObjectPlace::WithText {
            paragraph,
            left: inches(50),
            top: inches(25),
        }),
    }
}

/// The only drawing of the paragraph `paragraph` of `source`.
fn drawing_in(source: &SourceDocument, paragraph: NodeKey) -> NodeKey {
    let elements = source.paragraph_elements(paragraph).unwrap();
    let inline = elements.spans.iter().filter_map(|span| span.drawing);
    let floating = elements.floating.iter().map(|object| object.drawing);
    let found: Vec<NodeKey> = inline.chain(floating).collect();
    assert_eq!(found.len(), 1, "{elements:?}");
    found[0]
}

/// The drawing of the paragraph `index` of the body of `client`.
fn drawing(client: &Client, index: usize) -> NodeKey {
    let source = client.source();
    drawing_in(source, body_paragraphs(source)[index])
}

/// What `client` says of the drawing of the paragraph `index` of its body.
fn seen(client: &Client, index: usize) -> ObjectProperties {
    client
        .source()
        .object_properties(drawing(client, index))
        .unwrap()
}

/// The bytes of the pictures that `client` shows, sorted.
fn shown_pictures(client: &Client) -> Vec<Arc<[u8]>> {
    let source = client.source();
    let mut found: Vec<Arc<[u8]>> = source
        .drawings()
        .into_iter()
        .flat_map(|drawing| source.picture_files(drawing))
        .map(|file| source.picture_bytes(&file.part).unwrap())
        .collect();
    found.sort();
    found
}

/// Every edit of a drawing but its insertion, of the drawing `object` of `source`, which
/// `paragraph` holds.
pub(super) fn every_edit(object: NodeKey, paragraph: NodeKey) -> Vec<Edit> {
    vec![
        Edit::ResizeObject {
            object,
            width: inches(150),
            height: inches(75),
        },
        Edit::RotateObject {
            object,
            rotation: 30 * 60_000,
        },
        floated(object, paragraph, ObjectWrap::Tight),
        Edit::MoveObject {
            object,
            to: ObjectPlace::OnPage {
                paragraph,
                left: inches(300),
                top: inches(400),
            },
        },
        Edit::SetWrapPoints {
            object,
            points: Some(
                [(0, 0), (10_800, 21_600), (21_600, 0)]
                    .map(|(x, y)| WrapPoint { x, y })
                    .to_vec(),
            ),
        },
        Edit::SetObjectPosition {
            object,
            position: ObjectPosition::new(
                (AcrossFrom::Margin, AxisPlace::Align(AcrossAlign::Right)),
                (DownFrom::Line, AxisPlace::Offset(inches(10))),
            ),
        },
        Edit::SetTextWrapping {
            object,
            sides: WrapSides::Largest,
            distances: Edges {
                left: inches(10),
                top: inches(5),
                right: inches(20),
                bottom: inches(0),
            },
        },
        Edit::KeepAspect { object, on: true },
        Edit::SetPictureStyle {
            object,
            style: Some(PictureStyle::DropShadowRectangle),
        },
        Edit::SetPictureBorder {
            object,
            border: Some(PictureBorder::new("3366FF".to_owned(), inches(3))),
        },
        Edit::SetWrapPoints {
            object,
            points: None,
        },
        Edit::KeepAspect { object, on: false },
        Edit::ReorderObject {
            object,
            order: ObjectOrder::Front,
        },
        Edit::ReorderObject {
            object,
            order: ObjectOrder::Back,
        },
        Edit::CropPicture {
            object,
            crop: Edges {
                left: 10_000,
                top: 0,
                right: 20_000,
                bottom: 5_000,
            },
            width: inches(100),
            height: inches(75),
        },
        Edit::SetAltText {
            object,
            text: "a \"cat\" & <dog>".to_owned(),
        },
        Edit::SetAltText {
            object,
            text: String::new(),
        },
        Edit::ReplacePicture {
            object,
            file: image(9),
        },
        Edit::SetObjectWrap {
            object,
            wrap: ObjectWrap::InLine,
            at: None,
        },
        Edit::DeleteObject { object },
    ]
}

#[test]
fn every_edit_of_a_picture_reaches_the_other_copies_and_the_file() {
    for index in [0, 1] {
        let mut room = Room::new(&file(), &[1, 2, 3]);
        room.check();
        let object = drawing(&room.clients[0], index);
        let count = every_edit(object, object).len();
        for step in 0..count {
            // Each copy in turn makes the next edit.
            let client = room.client(step % 3);
            let object = drawing(client, index);
            let paragraph = body_paragraphs(client.source())[index];
            let next = every_edit(object, paragraph).swap_remove(step);
            let said = format!("{next:?}");
            edit(client, next);
            room.sync();
            room.check();
            if step + 1 < count {
                let first = seen(&room.clients[0], index);
                assert_eq!(first, seen(&room.clients[2], index), "{said}");
            }
        }
        assert_eq!(room.clients[1].source().drawings().len(), 2);
    }
}

#[test]
fn two_people_who_change_different_parts_of_a_picture_both_keep_their_change() {
    for index in [0, 1] {
        changes_different_parts(index);
    }
}

/// Three people describe, resize and turn the picture of the paragraph `index` at once, and one
/// of them takes their change back.
fn changes_different_parts(index: usize) {
    let mut room = Room::new(&file(), &[1, 2, 3]);
    let before = drawing(&room.clients[2], index);
    let (width, height, rotation) = (inches(120), inches(60), 90 * 60_000);
    for copy in 0..3 {
        let object = drawing(&room.clients[copy], index);
        let change = match copy {
            0 => Edit::SetAltText {
                object,
                text: "described".to_owned(),
            },
            1 => Edit::ResizeObject {
                object,
                width,
                height,
            },
            _ => Edit::RotateObject { object, rotation },
        };
        edit(room.client(copy), change);
    }
    room.sync();
    room.check();
    let said = |client: &Client| {
        let found = seen(client, index);
        (found.alt, found.width, found.height, found.rotation)
    };
    let described = "described".to_owned();
    let wanted = (described.clone(), width, height, rotation);
    assert_eq!(said(&room.clients[2]), wanted);
    // The drawing is the one that it was, so that a selection of it stays.
    assert_eq!(drawing(&room.clients[2], index), before);
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
    let wanted = (described, inches(200), inches(100), rotation);
    assert_eq!(said(&room.clients[0]), wanted);
}

/// A picture of many bytes, and a room whose first copy put it into its third paragraph.
fn with_a_large_picture() -> (Vec<u8>, Room) {
    let mut room = Room::new(&file(), &[1, 2]);
    let large: Vec<u8> = [png(7), vec![7; 300_000]].concat();
    let file = ImageFile::new(ImageFormat::Png, large.clone(), (inches(200), inches(100)));
    let source = room.clients[0].source();
    let at = typing(source, body_paragraphs(source)[2], 2);
    let picture = Inline::new(file.unwrap(), "large".to_owned());
    edit(room.client(0), Edit::InsertPicture { at, picture });
    (large, room)
}

/// A bitmap of 2,000 by 1,500 white pixels of 24 bits, which deflates more than 1,000 times.
fn white_bitmap() -> Vec<u8> {
    let (width, height) = (2_000_u32, 1_500_u32);
    let pixels = width * height * 3;
    let mut bytes = b"BM".to_vec();
    for number in [54 + pixels, 0, 54, 40, width, height] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend([1_u16, 24].map(u16::to_le_bytes).concat());
    for number in [0, pixels, 2_835, 2_835, 0, 0] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.resize(bytes.len() + usize::try_from(pixels).unwrap(), 0xff);
    bytes
}

/// The markup of a picture of 2 by 1.5 inches in the line whose file the ID `white` names.
const BITMAP: &str = concat!(
    r#"<w:drawing xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#,
    r#" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing""#,
    r#" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#,
    r#" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#,
    r#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1828800" cy="1371600"/>"#,
    r#"<wp:docPr id="7" name="White"/><a:graphic>"#,
    r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>"#,
    r#"<pic:nvPicPr><pic:cNvPr id="7" name="White"/><pic:cNvPicPr/></pic:nvPicPr>"#,
    r#"<pic:blipFill><a:blip r:embed="white"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
    r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1371600"/></a:xfrm>"#,
    r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData>"#,
    r#"</a:graphic></wp:inline></w:drawing>"#,
);

/// The bytes of each picture of the drawings of `docx`.
fn pictures_of(docx: &[u8]) -> Vec<Vec<u8>> {
    let source = open_source(docx).unwrap();
    let drawings = source.drawings().into_iter();
    drawings
        .flat_map(|drawing| source.picture_files(drawing))
        .map(|file| source.picture_bytes(&file.part).unwrap().to_vec())
        .collect()
}

#[test]
fn a_large_picture_of_one_color_comes_back_from_the_written_file() {
    let bitmap = white_bitmap();
    assert_eq!(bitmap.len(), 9_000_054);
    let mut room = Room::new(&document(&["one"], None), &[1, 2]);
    let source = room.clients[0].source();
    let at = typing(source, body_paragraphs(source)[0], 3);
    let bytes = Arc::from(bitmap.as_slice());
    let files = vec![ObjectFile::new("white".to_owned(), "bmp".to_owned(), bytes)];
    let xml = BITMAP.to_owned();
    edit(room.client(0), Edit::InsertObject { at, xml, files });
    room.sync();
    room.check();
    let whole = std::slice::from_ref(&bitmap);
    for client in &room.clients {
        let written = client.doc().export_docx().unwrap();
        super::random::keep_checkpoint("bitmap", 0, 0, &written);
        assert_eq!(pictures_of(&written), *whole);
        let again = CollabDoc::from_docx(&written).unwrap();
        assert_eq!(pictures_of(&again.export_docx().unwrap()), *whole);
    }
}

#[test]
fn a_picture_goes_into_no_update_and_to_the_host_once() {
    let (large, mut room) = with_a_large_picture();
    let update = room.clients[0].take_update().unwrap().unwrap();
    assert!(update.len() < 4_000, "{}", update.len());
    let new = room.clients[0].take_new_media();
    assert_eq!(new.len(), 1);
    assert_eq!(*new[0].data, *large);
    assert_eq!(new[0].name.content_type(), "image/png");
    assert_eq!(new[0].name.size, large.len() as u64);
    assert_eq!(room.clients[0].take_new_media(), []);
}

#[test]
fn a_picture_shows_once_its_bytes_come() {
    let (large, mut room) = with_a_large_picture();
    let update = room.clients[0].take_update().unwrap().unwrap();
    let name = room.clients[0].take_new_media().remove(0).name;
    let other = room.client(1);
    other.apply_update(&update).unwrap();
    let gray = shown_pictures(other).into_iter();
    let gray: Vec<_> = gray.filter_map(|bytes| stand_in_name(&bytes)).collect();
    let missing = [other.missing_media(), other.doc().missing_media(), gray];
    assert!(missing.iter().all(|names| *names == [name.clone()]));
    // An edit of the gray picture names the right one, and bytes of another show nothing.
    let object = drawing(other, 2);
    let text = "gray".to_owned();
    edit(other, Edit::SetAltText { object, text });
    let shown = other.add_media([png(8).as_slice()]).unwrap();
    assert_eq!((other.take_new_media(), shown), (Vec::new(), None));
    other.add_media([large.as_slice()]).unwrap().unwrap();
    assert_eq!(other.missing_media(), []);
    assert_eq!(seen(other, 2).alt, "gray");
    room.sync();
    room.check();
    let shown = room.clients.iter().map(shown_pictures);
    let shown: Vec<_> = shown.collect();
    assert_eq!(shown[0], shown[1]);
}

#[test]
fn a_file_without_a_picture_s_bytes_shows_a_gray_one_that_reads_as_the_picture() {
    let mut room = Room::new(&file(), &[1, 2]);
    let at = room.clients[0].source().start().unwrap();
    edit(room.client(0), picture(at, 5));
    let mut server = super::review::server(&room);
    let update = room.clients[0].take_update().unwrap().unwrap();
    server.apply_update(&update).unwrap();
    let (version, docx) = (server.export_version(), server.export_docx().unwrap());
    let mut source = open_source(&docx).unwrap();
    let at = source.start().unwrap();
    replace(&mut source, EditRange::caret(at), "agent ");
    let docx = source.write_package(&docx, &Limits::default()).unwrap();
    server.merge_agent_docx(&version, &docx, &agent()).unwrap();
    assert_eq!(server.take_new_media(), []);
    let missing = server.missing_media();
    assert_eq!(missing.len(), 1);
    server.add_media(&png(5));
    assert_eq!(server.missing_media(), []);
    let bytes = pictures_of(&server.export_docx().unwrap());
    assert!(bytes.contains(&png(5)));
    assert!(bytes.iter().all(|bytes| stand_in_name(bytes).is_none()));
}

/// `client` shows the picture `index` as deleted by the one suggestion of the document, Ada's.
fn assert_one_deletion_by_ada(client: &Client, index: usize) {
    assert!(seen(client, index).deleted);
    let mut named = Vec::new();
    each_revision(client.doc().loro(), &mut |_, value, _| {
        named.push(revision_of(value).unwrap().0.attribution());
    });
    assert_eq!(named, [Attribution::user(ADA)]);
    let changes = client.source().tracked_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        client.change_attributions(&changes),
        [Some(Attribution::user(ADA))]
    );
}

#[test]
fn a_picture_deleted_in_suggesting_mode_is_a_suggestion_in_every_copy() {
    for index in [0, 1] {
        let mut room = Room::new(&file(), &[1, 2]);
        sign_in(room.client(0), "Ada", Some(ADA));
        let object = drawing(&room.clients[0], index);
        suggest(room.client(0), Edit::DeleteObject { object });
        room.sync();
        room.check();
        for client in &room.clients {
            assert_one_deletion_by_ada(client, index);
        }
        let change = room.clients[1].source().tracked_changes().remove(0);
        edit(
            room.client(1),
            Edit::RejectRevisions {
                range: change.shown,
                scope: Some(change.scope()),
            },
        );
        room.sync();
        room.check();
        assert!(!seen(&room.clients[0], index).deleted);
        let object = drawing(&room.clients[0], index);
        suggest(room.client(0), Edit::DeleteObject { object });
        room.sync();
        edit(
            room.client(1),
            Edit::ReviewAll {
                author: None,
                accept: true,
            },
        );
        room.sync();
        room.check();
        assert_eq!(room.clients[0].source().drawings().len(), 2);
    }
}

#[test]
fn a_picture_moves_between_paragraphs_and_comes_back_with_an_undo() {
    let mut room = Room::new(&file(), &[1, 2]);
    for index in [0, 1] {
        let source = room.clients[0].source();
        let object = drawing(&room.clients[0], index);
        let paragraph = body_paragraphs(source)[2];
        let to = if index == 0 {
            ObjectPlace::InText(typing(source, paragraph, 2))
        } else {
            ObjectPlace::WithText {
                paragraph,
                left: inches(10),
                top: inches(10),
            }
        };
        edit(room.client(0), Edit::MoveObject { object, to });
        room.sync();
        room.check();
        assert_eq!(seen(&room.clients[1], 2), seen(&room.clients[0], 2));
        type_at(room.client(1), 0, 0, "typed ");
        SourceHost::undo(room.client(0)).unwrap().unwrap();
        room.sync();
        room.check();
        assert!(!seen(&room.clients[1], index).deleted);
        SourceHost::redo(room.client(0)).unwrap().unwrap();
        SourceHost::undo(room.client(0)).unwrap().unwrap();
        room.sync();
        room.check();
    }
}

#[test]
fn a_picture_goes_with_its_paragraph_and_comes_back_with_it() {
    let mut room = Room::new(&file(), &[1, 2]);
    delete(room.client(0), (0, 1), (2, 1));
    room.sync();
    room.check();
    type_at(room.client(1), 0, 0, "typed ");
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(room.clients[1].source().drawings().len(), 3);
    // A split and a join take the floating one along.
    enter(room.client(1), 1, 1);
    room.sync();
    room.check();
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
}

#[test]
fn a_picture_copied_between_the_stories_is_the_same_picture() {
    let mut room = Room::new(&file(), &[1, 2]);
    let source = room.clients[0].source();
    let header = stories_in_order(source)[1];
    let copied = source.copy_object(drawing(&room.clients[0], 0)).unwrap();
    let range = EditRange::caret(source.story_range(header).unwrap().end);
    let paste = Edit::Paste {
        range,
        fragment: copied,
        format: f_office::transaction::PasteFormat::KeepSource,
    };
    edit(room.client(0), paste);
    // The body's own copy of it needs no file.
    let source = room.clients[0].source();
    let copied = source.copy_object(drawing(&room.clients[0], 0)).unwrap();
    let range = EditRange::caret(typing(source, body_paragraphs(source)[2], 1));
    let paste = Edit::Paste {
        range,
        fragment: copied,
        format: f_office::transaction::PasteFormat::KeepSource,
    };
    edit(room.client(0), paste);
    room.sync();
    room.check();
    let shown = shown_pictures(&room.clients[1]);
    assert_eq!(shown.iter().filter(|bytes| ***bytes == *png(1)).count(), 3);
    assert_eq!(shown, shown_pictures(&room.clients[0]));
}

#[test]
fn a_document_of_an_earlier_form_takes_the_floating_drawings_in_every_copy() {
    let docx = file();
    let source = open_source(&docx).unwrap();
    let old = loro::LoroDoc::new();
    crate::doc::write_base(&old, &source, &docx).unwrap();
    let state = old.export(loro::ExportMode::Snapshot).unwrap();
    let mut room = Room {
        clients: vec![join(&state, 1), join(&state, 2)],
        files: Vec::new(),
    };
    for (copy, index) in [(0, 0), (1, 1)] {
        let object = drawing(&room.clients[copy], index);
        let (width, height) = (inches(50), inches(50));
        edit(
            room.client(copy),
            Edit::ResizeObject {
                object,
                width,
                height,
            },
        );
    }
    room.sync();
    room.check();
    assert_eq!(seen(&room.clients[0], 1).width, inches(50));
    assert_eq!(seen(&room.clients[1], 0).width, inches(50));
}

#[test]
fn an_agent_edits_pictures_in_its_file() {
    let mut room = Room::new(&file(), &[1, 2]);
    let client = room.client(0);
    let (version, docx) = (
        client.doc().export_version(),
        client.doc().export_docx().unwrap(),
    );
    let mut source = open_source(&docx).unwrap();
    let paragraphs = body_paragraphs(&source);
    let edits = [
        Edit::SetAltText {
            object: drawing_in(&source, paragraphs[1]),
            text: "by the agent".to_owned(),
        },
        picture(typing(&source, paragraphs[2], 0), 6),
    ];
    source.apply(&edits, None, HistoryMode::New).unwrap();
    let docx = source.write_package(&docx, &Limits::default()).unwrap();
    // A person moves the picture in the meantime.
    let object = drawing(client, 1);
    let paragraph = body_paragraphs(client.source())[1];
    let to = ObjectPlace::OnPage {
        paragraph,
        left: inches(1),
        top: inches(1),
    };
    edit(client, Edit::MoveObject { object, to });
    let (batch, _) = client.merge_agent_docx(&version, &docx, &agent()).unwrap();
    room.sync();
    room.check();
    let found = seen(&room.clients[1], 1);
    assert_eq!(
        (found.alt.as_str(), found.moves_with_text),
        ("by the agent", false)
    );
    let held = |client: &Client| shown_pictures(client).iter().any(|one| **one == *png(6));
    assert!(held(&room.clients[1]));
    room.client(1).undo_agent_batch(&batch.id).unwrap();
    room.sync();
    room.check();
    assert_eq!(seen(&room.clients[0], 1).alt, "picture 2");
    assert!(!held(&room.clients[0]));
}

/// A picture whose bytes the opened file holds too has one name in every copy, whoever brought it.
#[test]
fn a_new_picture_of_the_bytes_of_an_old_one_has_one_name() {
    let mut room = Room::new(&file(), &[1, 2]);
    let at = typing(
        room.clients[0].source(),
        body_paragraphs(room.clients[0].source())[2],
        0,
    );
    edit(room.client(0), picture(at, 1));
    room.sync();
    let state = shared_state(room.clients[0].doc());
    type_at(room.client(1), 2, 2, "x");
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(shared_state(room.clients[0].doc()), state);
}

#[test]
fn text_typed_between_two_equal_pictures_is_text() {
    let mut room = Room::new(&document(&["one"], None), &[1, 2]);
    let at = room.clients[0].source().start().unwrap();
    edit(room.client(0), picture(at, 5));
    let source = room.clients[0].source();
    let copied = source.copy_object(drawing(&room.clients[0], 0)).unwrap();
    for _ in 0..2 {
        let range = EditRange::caret(room.clients[0].source().start().unwrap());
        let paste = Edit::Paste {
            range,
            fragment: copied.clone(),
            format: f_office::transaction::PasteFormat::KeepSource,
        };
        edit(room.client(0), paste);
    }
    room.sync();
    type_at(room.client(1), 0, 1, "a\tb");
    type_at(room.client(1), 0, 5, "c");
    room.sync();
    room.check();
    assert_eq!(
        texts(room.clients[0].source()),
        ["\u{fffc}a\tb\u{fffc}c\u{fffc}one"]
    );
}

#[test]
fn no_value_of_the_shared_document_holds_the_bytes_of_a_picture() {
    let mut room = Room::new(&file(), &[1, 2]);
    let at = room.clients[0].source().start().unwrap();
    edit(room.client(0), picture(at, 5));
    room.sync();
    let story = crate::store::Story::body(room.clients[1].doc().loro());
    let mut names = 0;
    for item in story.text.to_delta() {
        let loro::TextDelta::Insert {
            attributes: Some(marks),
            ..
        } = item
        else {
            continue;
        };
        for (_, value) in marks.iter().filter(|(key, _)| is_drawing_key(key)) {
            let value = crate::store::string_of(Some(value)).unwrap();
            names += crate::media::names_in(&value).len();
        }
    }
    assert_eq!(names, 1);
}

/// The edit that moves the drawing `object` beside the paragraph `index` of the body of `client`.
fn beside(client: &Client, object: NodeKey, index: usize) -> Edit {
    let to = ObjectPlace::WithText {
        paragraph: body_paragraphs(client.source())[index],
        left: inches(10),
        top: inches(10),
    };
    Edit::MoveObject { object, to }
}

/// The count of the floating drawings of each paragraph of the body of `source`.
fn floating_counts(source: &SourceDocument) -> Vec<usize> {
    let paragraphs = body_paragraphs(source).into_iter();
    paragraphs
        .map(|one| source.paragraph_elements(one).unwrap().floating.len())
        .collect()
}

/// A room of `copies` copies in which the first two moved the floating picture at the same time to
/// the paragraphs `places`, before the room told them.
fn moved_at_once(places: [usize; 2], copies: u64) -> Room {
    let actors: Vec<u64> = (1..=copies).collect();
    let mut room = Room::new(&file(), &actors);
    for (copy, to) in places.into_iter().enumerate() {
        let object = drawing(&room.clients[copy], 1);
        let change = beside(&room.clients[copy], object, to);
        edit(room.client(copy), change);
    }
    room
}

/// Gives every copy of `room` what the others made, checks them, and gives how many floating
/// pictures each paragraph of the body holds.
fn settled(room: &mut Room) -> Vec<usize> {
    room.sync();
    room.check();
    let counts = floating_counts(room.clients[0].source());
    let docx = room.clients[1].doc().export_docx().unwrap();
    assert_eq!(floating_counts(&open_source(&docx).unwrap()), counts);
    counts
}

/// The floating picture of the body of `client`.
fn floating_picture(client: &Client) -> NodeKey {
    let source = client.source();
    let paragraphs = body_paragraphs(source).into_iter();
    let mut held = paragraphs.flat_map(|one| source.paragraph_elements(one).unwrap().floating);
    held.next().unwrap().drawing
}

/// The two paragraphs to which two people move a picture, each before the other one once.
const AT_ONCE: [[usize; 2]; 2] = [[0, 2], [2, 0]];

#[test]
fn a_floating_picture_that_two_people_move_at_once_has_one_place() {
    for places in AT_ONCE {
        let mut room = moved_at_once(places, 3);
        let counts = settled(&mut room);
        assert_eq!(counts.iter().sum::<usize>(), 1, "{counts:?}");
        // Edits beside each place leave it, and the next move takes it alone.
        for paragraph in [0, 1, 2] {
            type_at(room.client(2), paragraph, 0, "t");
        }
        assert_eq!(settled(&mut room), counts);
        let change = beside(&room.clients[2], floating_picture(&room.clients[2]), 1);
        edit(room.client(2), change);
        assert_eq!(settled(&mut room), [0, 1, 0]);
        SourceHost::undo(room.client(2)).unwrap().unwrap();
        assert_eq!(settled(&mut room), counts);
        // A deletion takes it from every place.
        let object = floating_picture(&room.clients[1]);
        edit(room.client(1), Edit::DeleteObject { object });
        assert_eq!(settled(&mut room), [0, 0, 0]);
    }
}

#[test]
fn a_picture_stays_when_a_paragraph_that_it_moved_to_goes() {
    for places in AT_ONCE {
        let mut room = moved_at_once(places, 3);
        // The third copy takes the last paragraph away at the same time.
        delete(room.client(2), (1, 3), (2, 5));
        let counts = settled(&mut room);
        assert_eq!(counts.iter().sum::<usize>(), 1, "{counts:?}");
        SourceHost::undo(room.client(2)).unwrap().unwrap();
        let counts = settled(&mut room);
        assert_eq!(counts.iter().sum::<usize>(), 1, "{counts:?}");
    }
}

#[test]
fn an_undo_of_one_of_two_moves_leaves_the_picture_once() {
    for undone in [0, 1] {
        let mut room = moved_at_once(AT_ONCE[0], 2);
        settled(&mut room);
        for copy in [undone, 1 - undone] {
            // The second undo shows nothing new where the picture is back in its place already.
            SourceHost::undo(room.client(copy)).unwrap();
            let counts = settled(&mut room);
            assert_eq!(counts.iter().sum::<usize>(), 1, "{counts:?}");
        }
        assert_eq!(settled(&mut room), [0, 1, 0]);
    }
}

#[test]
fn a_picture_inserted_in_suggesting_mode_is_a_suggestion_in_every_copy() {
    let mut room = Room::new(&file(), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    let source = room.clients[0].source();
    let at = typing(source, body_paragraphs(source)[2], 2);
    suggest(room.client(0), picture(at, 5));
    room.sync();
    room.check();
    for client in &room.clients {
        let changes = client.source().tracked_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].author, "Ada");
        let by = client.change_attributions(&changes);
        assert_eq!(by, [Some(Attribution::user(ADA))]);
    }
    assert!(
        shown_pictures(&room.clients[1])
            .iter()
            .any(|bytes| **bytes == *png(5))
    );
    for (accept, count) in [(false, 3), (true, 4)] {
        check_review(&mut room, accept, count);
    }
}

/// Checks that the review of every change by the second copy of `room`, which then takes it back,
/// leaves `count` pictures in every copy.
fn check_review(room: &mut Room, accept: bool, count: usize) {
    let all = Edit::ReviewAll {
        author: None,
        accept,
    };
    edit(room.client(1), all);
    room.sync();
    room.check();
    let source = room.clients[0].source();
    assert_eq!(source.drawings().len(), count);
    assert_eq!(source.tracked_changes(), []);
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
}

#[test]
fn a_moved_picture_that_someone_deletes_stays_deleted() {
    let mut room = Room::new(&file(), &[1, 2]);
    let object = drawing(&room.clients[0], 1);
    let change = beside(&room.clients[0], object, 0);
    edit(room.client(0), change);
    let object = floating_picture(&room.clients[0]);
    edit(room.client(0), Edit::DeleteObject { object });
    let count = |room: &Room| {
        let counts = floating_counts(room.clients[1].source());
        counts.iter().sum::<usize>()
    };
    // The deletion, its undo and its redo, and then every step back and forth.
    let steps = [
        (true, 1),
        (false, 0),
        (true, 1),
        (true, 1),
        (false, 1),
        (false, 0),
    ];
    for (back, wanted) in steps {
        let client = room.client(0);
        let done = if back {
            SourceHost::undo(client)
        } else {
            SourceHost::redo(client)
        };
        done.unwrap().unwrap();
        room.sync();
        room.check();
        assert_eq!(count(&room), wanted);
    }
}
