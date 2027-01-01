//! The editor's document in a live room: the updates of another copy reach the document's
//! session as commits outside its history, the engine lays out only the paragraphs that they
//! change, an undo takes back only the person's own edits, and an update of another copy's
//! keystroke on a kitchen-sink document of 50 pages takes at most the budget of a remote update
//! (`remote-update-apply` in `perf-budgets.tsv`) at its median. The files of one person and of two
//! in a room go to `editor/target/tmp/word/` so they can be opened and checked in Microsoft Word.
//!
//! In `editor/`: `cargo test --test room_updates -- --nocapture` prints the times.

#![cfg(not(target_family = "wasm"))]

use std::time::Instant;

use f_office_docs_collab::CollabDoc;
use f_office_editor::contract::{
    ChangeScope, EditRange, EditingMode, EditorCommand, ObjectChange, ObjectPlace, ObjectWrap,
    TableEdit,
};
use f_office_editor::doc::{DocSession, build_sample_docx};
use f_office_fonts::FontDb;
use f_office_kitchen_sink::{Anchor, TINY_PNG, kitchen_sink};
use f_office_units::Length;

/// Carlito, the font of the synthetic documents, which stands for the Calibri that their
/// document defaults name.
const CARLITO: &[u8] = include_bytes!(concat!(
    env!("F_OFFICE_UNIT_TEST_FONTS"),
    "/Carlito-Regular.ttf"
));

/// The keystrokes of the other copy whose updates the timed test applies.
const KEYSTROKES: usize = 60;

/// The budget of `metric` at `statistic` in `perf-budgets.tsv`, in milliseconds.
fn budget(metric: &str, statistic: &str) -> f64 {
    let table = include_str!("perf-budgets.tsv");
    table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let mut columns = line.split('\t');
            (columns.next() == Some(metric) && columns.next() == Some(statistic))
                .then(|| columns.next().and_then(|ms| ms.parse().ok()))
                .flatten()
        })
        .unwrap_or_else(|| panic!("perf-budgets.tsv has a budget {metric}/{statistic}"))
}

/// The shared document of the room of `docx`, as the room hands it to a copy that joins.
fn room_of(docx: &[u8]) -> Vec<u8> {
    CollabDoc::from_docx(docx)
        .expect("the document is a shared document")
        .export_snapshot()
        .expect("the room writes its document")
}

/// The fonts of a document: Carlito.
fn fonts() -> FontDb {
    let mut fonts = FontDb::new();
    fonts.add_font(CARLITO.to_vec()).expect("Carlito reads");
    fonts
}

/// A copy of the room's document `state` in an editor, laid out whole.
fn join(state: &[u8]) -> DocSession {
    DocSession::open_room(fonts(), 1, state, None).expect("the copy joins the room")
}

/// The body text of `doc`.
fn text(doc: &DocSession) -> String {
    let flat = doc.flat_text();
    flat.get(0..flat.len()).expect("the body text")
}

/// Types `typed` in `doc` after the word of `anchor`.
fn type_after(doc: &mut DocSession, anchor: Anchor, typed: &str) {
    let marker = anchor.marker();
    let at = text(doc)
        .find(marker)
        .map(|start| start + marker.len())
        .unwrap_or_else(|| panic!("the document holds the anchor {marker}"));
    let position = doc
        .flat_offset_to_edit_position(at)
        .expect("a place of the body");
    doc.dispatch(EditorCommand::ReplaceRange {
        range: EditRange::caret(position),
        text: typed.to_owned(),
    })
    .expect("the session types the text");
}

/// Hands the operations of `from` since its last take to `to`, and gives whether `to` changed.
fn hand_over(from: &mut DocSession, to: &mut DocSession) -> bool {
    let update = from
        .take_room_update()
        .expect("the copy writes its update")
        .expect("the copy made operations");
    to.apply_room_update(&update)
        .expect("the copy takes the update")
}

#[test]
fn another_copys_edits_reach_the_document_and_an_undo_takes_back_only_its_own() {
    let docx = kitchen_sink(20).expect("the kitchen sink").docx;
    let state = room_of(&docx);
    let mut first = join(&state);
    let mut second = join(&state);
    assert!(first.in_room());
    assert!(
        !first.room_update_waits(),
        "a copy that just joined has nothing to hand over"
    );

    type_after(&mut first, Anchor::Prose, " first");
    assert!(first.room_update_waits());
    assert!(hand_over(&mut first, &mut second));
    assert!(!first.room_update_waits());
    assert_eq!(text(&first), text(&second));

    type_after(&mut second, Anchor::Link, " second");
    assert!(hand_over(&mut second, &mut first));
    assert_eq!(text(&first), text(&second));
    assert!(text(&first).contains(" second"));

    first
        .dispatch(EditorCommand::Undo)
        .expect("the copy undoes its own edit");
    assert!(
        !text(&first).contains("Proseanchor first"),
        "the own edit goes"
    );
    assert!(
        text(&first).contains("Linkanchor second"),
        "the other copy's edit stays"
    );
    assert!(hand_over(&mut first, &mut second));
    assert_eq!(text(&first), text(&second));
}

#[test]
fn an_update_of_another_copy_lays_out_only_its_paragraph() {
    let docx = kitchen_sink(50).expect("the kitchen sink").docx;
    let state = room_of(&docx);
    let mut reader = join(&state);
    let mut writer = join(&state);
    let pages = reader.layout_pages_count();
    type_after(&mut writer, Anchor::Prose, "x");
    assert!(hand_over(&mut writer, &mut reader));
    let update = reader.last_update().expect("the update's layout");
    assert!(
        update.reflowed_pages <= 2,
        "a keystroke lays out {} of {pages} pages again",
        update.reflowed_pages
    );
    assert_eq!(reader.layout_pages_count(), pages);
    assert_eq!(text(&reader), text(&writer));
}

#[test]
fn a_remote_keystroke_on_fifty_pages_lays_out_within_its_budget() {
    let docx = kitchen_sink(50).expect("the kitchen sink").docx;
    let state = room_of(&docx);
    let mut reader = join(&state);
    let mut writer = join(&state);
    let mut times = Vec::with_capacity(KEYSTROKES);
    for index in 0..KEYSTROKES {
        let typed = if index % 6 == 5 { " " } else { "x" };
        type_after(&mut writer, Anchor::Prose, typed);
        let update = writer
            .take_room_update()
            .expect("the copy writes its update")
            .expect("the copy made operations");
        let start = Instant::now();
        assert!(
            reader
                .apply_room_update(&update)
                .expect("the copy takes the update")
        );
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    assert_eq!(text(&reader), text(&writer));
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    println!(
        "remote update apply on {} pages: median {median:.3} ms, p95 {p95:.3} ms, largest {:.3} ms of {} updates",
        reader.layout_pages_count(),
        times[times.len() - 1],
        times.len()
    );
    let limit = budget("remote-update-apply", "p50");
    assert!(
        median <= limit,
        "the median remote update took {median:.3} ms, over the budget of {limit} ms"
    );
}

/// Runs `command` in `doc`, which takes it.
fn run(doc: &mut DocSession, command: EditorCommand) {
    let shown = format!("{command:?}");
    doc.dispatch(command)
        .unwrap_or_else(|refusal| panic!("{shown:.80}: {refusal:?}"));
}

/// Types `text` at the caret of `doc` one character after the other, with Enter for a line feed.
fn press(doc: &mut DocSession, text: &str) {
    for character in text.chars() {
        run(
            doc,
            match character {
                '\n' => EditorCommand::SplitParagraph,
                character => EditorCommand::InsertText(character.to_string()),
            },
        );
    }
}

/// Inserts a picture at the caret of `doc` that floats with the text around it.
fn float_a_picture(doc: &mut DocSession) {
    let before = doc.source().drawings();
    run(
        doc,
        EditorCommand::InsertImage {
            bytes: TINY_PNG.to_vec(),
            filename: None,
        },
    );
    let object = (doc.source().drawings().into_iter())
        .find(|drawing| !before.contains(drawing))
        .expect("the picture is in the document");
    let paragraph = (doc.source().paragraph_around(object)).expect("a paragraph holds it");
    let inch = Length::from_twips(1440).expect("an inch");
    let changes = vec![
        ObjectChange::Size {
            width: inch,
            height: inch,
        },
        ObjectChange::Wrap {
            wrap: ObjectWrap::Square,
            at: Some(ObjectPlace::WithText {
                paragraph,
                left: inch,
                top: Length::ZERO,
            }),
        },
    ];
    run(doc, EditorCommand::EditObject { object, changes });
}

/// Types text that AutoFormat As You Type formats, adds a table and two floating pictures, and
/// suggests a row of the table and the deletion of both pictures.
fn write_and_suggest(doc: &mut DocSession) {
    press(
        doc,
        "\"Quoted\" text -- with a dash and www.example.com \n1. first\nsecond\n\n- point\n\nend",
    );
    float_a_picture(doc);
    float_a_picture(doc);
    run(doc, EditorCommand::InsertTable { rows: 2, cols: 2 });
    run(doc, EditorCommand::SetEditingMode(EditingMode::Suggesting));
    run(doc, EditorCommand::EditTable(TableEdit::InsertRowBelow));
    for object in doc.source().drawings() {
        run(doc, EditorCommand::CopyObject { object, cut: true });
    }
}

/// Accepts the deletion of the first deleted picture of `doc`, and leaves the other one.
fn accept_one_picture(doc: &mut DocSession) {
    let (range, scope) = (doc.session().tracked_changes().into_iter())
        .map(|change| (change.shown, change.scope()))
        .find(|(_, scope)| matches!(scope, ChangeScope::Drawing(_)))
        .expect("the deleted picture is a change of its own");
    run(doc, EditorCommand::AcceptChange(range, scope));
    assert_eq!(doc.source().drawings().len(), 1);
}

/// Writes the file of `doc` as `name` for the check of Word.
fn write_for_word(doc: &DocSession, name: &str) {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("word");
    std::fs::create_dir_all(&folder).expect("the folder of the files for Word");
    let docx = doc.build_docx_bytes().expect("the file is written");
    DocSession::open_docx_bytes(fonts(), 1, &docx, None).expect("the file opens again");
    std::fs::write(folder.join(name), docx).expect("the file is stored");
}

#[test]
fn the_edits_of_one_person_and_of_two_in_a_room_write_files_for_word() {
    let blank = build_sample_docx(&["Title".to_owned(), String::new()]).expect("a document");
    let mut alone = DocSession::open_docx_bytes(fonts(), 1, &blank, None).expect("it opens");
    alone.set_revision_author(Some("Ada Lovelace".to_owned()));
    write_and_suggest(&mut alone);
    accept_one_picture(&mut alone);
    write_for_word(&alone, "one-person.docx");

    let state = room_of(&blank);
    let (mut first, mut second) = (join(&state), join(&state));
    first.set_revision_author(Some("Ada Lovelace".to_owned()));
    second.set_revision_author(Some("Grace Hopper".to_owned()));
    write_and_suggest(&mut first);
    assert!(hand_over(&mut first, &mut second));
    accept_one_picture(&mut second);
    run(
        &mut second,
        EditorCommand::SetEditingMode(EditingMode::Suggesting),
    );
    press(&mut second, "Grace -- \"too\" ");
    assert!(hand_over(&mut second, &mut first));
    assert_eq!(text(&first), text(&second));
    assert_eq!(
        first.source().drawings().len(),
        second.source().drawings().len()
    );
    write_for_word(&first, "two-people-first.docx");
    write_for_word(&second, "two-people-second.docx");
}
