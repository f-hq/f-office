//! The faults that the unified and the random sessions found, each as the few steps that show
//! it.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use loro::cursor::Side;

use super::commenter::{Shared, bo, first_id, refusal, stamp};
use super::review::{ADA, BO, FIRST_FORM, commenting, replacing, sign_in, suggest};
use super::*;
use crate::content::{BlockContent, Marks, PARAGRAPH_ID, PARAGRAPH_MARK, Paragraph, Run};
use crate::engine::{engine_blocks, text_edits};
use crate::groups::Groups;
use crate::media::{FirstPictures, Media};
use crate::moves::MoveNames;
use crate::store::{BODY, STORY_TEXT, TABLES, map_at, text_at};
use crate::stories::Reading;
use crate::table::CELLS;

/// The stories, margins, floating drawings and pictures of a copy that knows none of them.
type Nothing = (
    HashMap<NodeKey, String>,
    BTreeSet<String>,
    HashMap<NodeKey, String>,
    FirstPictures,
    Media,
    BTreeMap<String, String>,
    Groups,
);

/// The reading of a copy that knows no story but the body and no picture, and keeps tracked
/// changes.
fn reading() -> Reading<'static> {
    static NONE: LazyLock<Nothing> = LazyLock::new(Default::default);
    Reading {
        plain: false,
        first: false,
        stories: &NONE.0,
        margins: &NONE.1,
        unknown: RefCell::default(),
        moves: MoveNames::new(&NONE.5),
        floating: &NONE.2,
        unnamed: RefCell::default(),
        pictures: Some(&NONE.3),
        media: &NONE.4,
        new_fields: None,
        groups: &NONE.6,
    }
}

/// The paragraphs of the first cell of the first table of `client`.
fn first_cell(client: &Client) -> Vec<NodeKey> {
    let source = client.source();
    let table = source.table_elements(tables(source)[0]).unwrap();
    cell_paragraphs(source, table.rows[0].cells[0].cell)
}

/// The edit that types `text` at the start of the paragraph `paragraph` of `client`.
fn typed(client: &Client, paragraph: NodeKey, text: &str) -> Edit {
    Edit::ReplaceText {
        range: EditRange::caret(typing(client.source(), paragraph, 0)),
        text: text.to_owned(),
    }
}

/// The rejection of everything that the people of the name `name` suggested.
fn taking_back(name: &str) -> Edit {
    Edit::ReviewAll {
        author: Some(name.to_owned()),
        accept: false,
    }
}

#[test]
fn the_update_of_an_agents_batch_raises_the_form_of_every_copy() {
    let mut server = CollabDoc::load(FIRST_FORM).unwrap();
    let mut other = CollabDoc::load(FIRST_FORM).unwrap();
    let docx = server.export_docx().unwrap();
    let mut source = open_source(&docx).unwrap();
    source.set_revision_author(Some("Helper".to_owned()));
    source.set_own_tracking(true);
    let first = body_paragraphs(&source)[0];
    let at = EditRange::caret(typing(&source, first, 0));
    replace(&mut source, at, "x");
    let file = source.write_package(&docx, &Limits::default()).unwrap();
    let version = server.export_version();
    let batch = server.merge_agent_docx(&version, &file, &agent()).unwrap();
    other.apply_update(&batch.change.update).unwrap();
    assert_eq!(other.export_state_vector(), server.export_state_vector());
}

#[test]
fn a_guest_formats_what_another_guest_suggested() {
    let mut shared = Shared::new(&["one"]);
    shared.commenter = Attribution::unverified();
    sign_in(shared.room.client(1), "Bo", None);
    let word = replacing(&shared.room.clients[1], (3, 3), " two");
    shared.passes(word);
    sign_in(shared.room.client(1), "Guest", None);
    let styled = |shared: &Shared, bold| Edit::SetRunProperties {
        range: range(&shared.room.clients[1], (0, 4), (0, 7)),
        properties: vec![RunProperty::Bold(Some(bold))],
    };
    for bold in [true, false] {
        let edit = styled(&shared, bold);
        shared.passes(edit);
    }
    assert!(SourceHost::undo(shared.room.client(1)).unwrap().is_some());
    assert_eq!(shared.send(1), Some(true));
    shared.room.check();
}

#[test]
fn a_formatting_record_on_the_own_text_of_a_commenter_holds_formatting_alone() {
    let mut shared = Shared::new(&["one"]);
    let word = replacing(&shared.room.clients[1], (0, 0), "new ");
    shared.passes(word);
    let mut verdict = |saved: &str| {
        let record = format!("<w:rPrChange><w:rPr>{saved}</w:rPr></w:rPrChange>");
        let record = stamp("Guest", &bo(), Some(&record));
        shared.forged(|doc| {
            let text = doc.get_text(BODY);
            text.mark(0..3, "w:b", "<w:b/>").unwrap();
            text.mark(0..3, "w:rPrChange", record).unwrap();
        })
    };
    assert_eq!(verdict(""), Some(true));
    for saved in ["<!-- junk -->", r#"<w:i w:val="maybe"/>"#, "<w:t>x</w:t>"] {
        assert_eq!(verdict(saved), Some(false), "{saved}");
    }
}

#[test]
fn a_second_mark_of_the_id_of_a_paragraph_does_not_pass() {
    let mut shared = Shared::new(&["one", "two"]);
    let forged = shared.forged(|doc| {
        let text = doc.get_text(BODY);
        let at = text.to_string().chars().position(|ch| ch == PARAGRAPH_MARK);
        let at = at.unwrap() + 1;
        text.insert(at, &PARAGRAPH_MARK.to_string()).unwrap();
        text.mark(at..at + 1, PARAGRAPH_ID, first_id(doc)).unwrap();
    });
    assert_eq!(forged, Some(false));
}

#[test]
fn a_comment_on_the_empty_paragraph_after_a_table_stays_when_another_person_types_there() {
    let mut shared = Shared::new(&["one"]);
    let last = |client: &Client| *body_paragraphs(client.source()).last().unwrap();
    let at = EditPosition::new(last(&shared.room.clients[0]), 0, Affinity::After);
    let comment = Edit::AddComment {
        range: EditRange::caret(at),
        text: "And then?".to_owned(),
        date: None,
    };
    edit(shared.room.client(0), comment);
    let word = typed(
        &shared.room.clients[1],
        last(&shared.room.clients[1]),
        "This",
    );
    suggest(shared.room.client(1), word);
    shared.send(0);
    assert_eq!(shared.send(1), Some(true));
    for client in &shared.room.clients {
        assert_eq!(client.source().comment_threads().len(), 1);
    }
    shared.room.check();
}

#[test]
fn a_rejected_paragraph_of_a_cell_goes_from_every_copy() {
    for accept in [true, false] {
        let mut shared = Shared::new(&["one"]);
        let at = typing(
            shared.room.clients[1].source(),
            first_cell(&shared.room.clients[1])[0],
            0,
        );
        shared.passes(Edit::SplitParagraph { at });
        let change = shared.room.clients[0].source().tracked_changes()[0].clone();
        let (range, scope) = (change.shown, Some(change.scope()));
        let review = if accept {
            Edit::AcceptRevisions { range, scope }
        } else {
            Edit::RejectRevisions { range, scope }
        };
        edit(shared.room.client(0), review);
        shared.send(0);
        let count = if accept { 2 } else { 1 };
        assert_eq!(first_cell(&shared.room.clients[1]).len(), count);
        shared.room.check();
    }
}

#[test]
fn a_refused_edit_keeps_the_updates_that_wait_for_earlier_ones() {
    let mut shared = Shared::new(&["one"]);
    let updates = ["a", "b"].map(|text| {
        type_at(shared.room.client(0), 0, 0, text);
        shared.room.take(0).pop().unwrap()
    });
    shared.room.deliver(1, &updates[1..]);
    let direct = replacing(&shared.room.clients[1], (0, 1), "x");
    let done = SourceHost::apply(shared.room.client(1), &[direct], None, HistoryMode::New);
    assert_eq!(done.unwrap_err(), refusal());
    shared.room.deliver(1, &updates[..1]);
    assert_eq!(texts(shared.room.clients[1].source())[0], "baone");
    shared.room.check();
}

#[test]
fn a_withdrawal_beside_an_empty_paragraph_leaves_the_text_of_others() {
    let mut shared = Shared::new(&["first", "", "third one"]);
    let before = shared.server.export_docx().unwrap();
    let empty = body_paragraphs(shared.room.clients[1].source())[1];
    let word = typed(&shared.room.clients[1], empty, "x");
    shared.passes(word);
    let end = range(&shared.room.clients[1], (2, 9), (2, 9)).start;
    shared.passes(Edit::SplitParagraph { at: end });
    shared.passes(taking_back("Bo"));
    assert!(shared.server.export_docx().unwrap() == before);
}

#[test]
fn text_typed_where_another_person_removed_the_paragraph_makes_no_new_one() {
    // An empty paragraph before the table.
    let mut shared = Shared::new(&["one", "two"]);
    delete(shared.room.client(0), (1, 0), (1, 3));
    shared.send(0);
    let word = Edit::ReplaceText {
        range: range(&shared.room.clients[1], (1, 0), (1, 0)),
        text: "x".to_owned(),
    };
    suggest(shared.room.client(1), word);
    let crossed = shared.room.take(1).pop().unwrap();
    let paragraphs = body_paragraphs(shared.room.clients[0].source());
    edit(
        shared.room.client(0),
        Edit::MergeParagraphs {
            first: paragraphs[0],
            second: paragraphs[1],
        },
    );
    let update = shared.room.take(0).pop().unwrap();
    shared.server.apply_update(&update).unwrap();
    let left = |doc: &CollabDoc| {
        let mut source = open_source(&doc.export_docx().unwrap()).unwrap();
        source
            .apply(&[taking_back("Bo")], None, HistoryMode::New)
            .unwrap();
        texts(&source)
    };
    let before = left(&shared.server);
    let verdict = shared.verdict(&crossed);
    shared.server.apply_update(&crossed).unwrap();
    assert_ne!(left(&shared.server), before);
    assert_eq!(verdict, Some(false));
}

#[test]
fn a_commenter_writes_where_a_comment_of_another_person_ends_before_it_starts() {
    let mut shared = Shared::new(&["one", "two"]);
    let mut other = join(&shared.server.export_snapshot().unwrap(), 9);
    // Ada comments where another person starts a new paragraph at the same time.
    let comment = Edit::AddComment {
        range: range(&shared.room.clients[0], (1, 0), (1, 0)),
        text: "Here?".to_owned(),
        date: None,
    };
    edit(shared.room.client(0), comment);
    shared.send(0);
    enter(&mut other, 1, 0);
    let update = other.take_update().unwrap().unwrap();
    shared.server.apply_update(&update).unwrap();
    for copy in 0..2 {
        shared.room.deliver(copy, std::slice::from_ref(&update));
    }
    let word = replacing(&shared.room.clients[1], (3, 3), "x");
    shared.passes(word);
    shared.room.check();
}

#[test]
fn a_commenter_writes_in_a_story_that_lost_its_last_mark() {
    let mut shared = Shared::new(&["one"]);
    let mut other = join(&shared.server.export_snapshot().unwrap(), 9);
    sign_in(&mut other, "Ada", Some(ADA));
    // Two people who delete paragraphs at once can leave a text without its last mark.
    let doc = other.doc().loro();
    doc.get_map(TABLES).for_each(|_, table| {
        let table = table.into_container().unwrap().into_map().unwrap();
        map_at(&table, CELLS).unwrap().for_each(|_, cell| {
            let cell = cell.into_container().unwrap().into_map().unwrap();
            let text = text_at(&cell, STORY_TEXT).unwrap();
            text.delete(text.len_unicode() - 1, 1).unwrap();
        });
    });
    other.doc().loro().commit();
    let update = other.take_update().unwrap().unwrap();
    shared.server.apply_update(&update).unwrap();
    for copy in 0..2 {
        shared.room.deliver(copy, std::slice::from_ref(&update));
    }
    let paragraph = first_cell(&shared.room.clients[1])[0];
    let word = typed(&shared.room.clients[1], paragraph, "x");
    shared.passes(word);
    let theirs = commenting(&shared.room.clients[1], (0, 3), "And this?");
    shared.passes(theirs);
    shared.room.check();
    assert_eq!(shared.commenter, Attribution::user(BO));
}

/// A table whose entry in the shared document goes while a story keeps its place, as when one
/// copy undoes an agent's batch that made it while another copy writes the cell around it, is
/// the table of one empty cell on every copy, as a new read of the shared document gives it.
#[test]
fn a_table_whose_shared_entry_goes_becomes_one_empty_cell_on_every_copy() {
    let mut room = Room::new(&document(&["one"], Some((2, 2))), &[1, 2]);
    let shared_tables = |room: &Room| -> BTreeSet<String> {
        let map = room.clients[0].doc().loro().get_map(TABLES);
        map.keys().map(|key| key.to_string()).collect()
    };
    let before = shared_tables(&room);
    let source = room.clients[0].source();
    let cell = source.table_elements(tables(source)[0]).unwrap().rows[0].cells[1].cell;
    let at = EditPosition::new(cell_paragraphs(source, cell)[0], 0, Affinity::After);
    let table = NewTable::new(2, 2, 3000);
    edit(room.client(0), Edit::InsertTable { at, table });
    room.sync();
    let inner: Vec<String> = shared_tables(&room).difference(&before).cloned().collect();
    assert_eq!(inner.len(), 1);
    let other = room.clients[0].doc().loro().fork();
    let known = other.oplog_vv();
    other.get_map(TABLES).delete(&inner[0]).unwrap();
    other.commit();
    let update = other.export(loro::ExportMode::updates(&known)).unwrap();
    for copy in 0..2 {
        room.deliver(copy, std::slice::from_ref(&update));
    }
    room.check();
    for client in &room.clients {
        let source = client.source();
        let cell = source.table_elements(tables(source)[0]).unwrap().rows[0].cells[1].cell;
        let Some(Block::Table(inner)) = source.cell_blocks(cell).unwrap().first().copied() else {
            panic!("the cell starts with its table");
        };
        let rows = source.table_elements(inner).unwrap().rows;
        assert!(rows.len() == 1 && rows[0].cells.len() == 1);
    }
}

/// A source whose second cell starts with a table, with the cell's paragraph after it, and that
/// cell.
fn table_at_the_start_of_a_cell() -> (SourceDocument, NodeKey) {
    let mut source = open_source(&document(&["one"], Some((2, 2)))).unwrap();
    let cell = source.table_elements(tables(&source)[0]).unwrap().rows[0].cells[1].cell;
    let at = EditPosition::new(cell_paragraphs(&source, cell)[0], 0, Affinity::After);
    let table = NewTable::new(1, 1, 2400);
    let inserted = source.apply(&[Edit::InsertTable { at, table }], None, HistoryMode::New);
    inserted.unwrap();
    let blocks = source.cell_blocks(cell).unwrap();
    assert!(matches!(
        blocks.as_slice(),
        [Block::Table(_), Block::Paragraph(_)]
    ));
    (source, cell)
}

/// A paragraph of the text `text` with no marks.
fn plain_paragraph(text: &str) -> Paragraph {
    Paragraph {
        id: None,
        runs: vec![Run {
            chars: text.chars().collect(),
            marks: Marks::default(),
        }],
        properties: Marks::default(),
    }
}

/// The texts of the blocks of the cell `cell` of `source`, with `table` for a table.
fn cell_texts(source: &SourceDocument, cell: NodeKey) -> Vec<String> {
    let blocks = source.cell_blocks(cell).unwrap();
    let text = |block: &Block| match block {
        Block::Paragraph(paragraph) => source.text(*paragraph).unwrap().text().to_owned(),
        _ => "table".to_owned(),
    };
    blocks.iter().map(text).collect()
}

/// A paragraph that another copy wrote before a table at the start of a cell goes in when the
/// paragraph after the table starts with deleted text, which no text goes next to.
#[test]
fn a_paragraph_before_a_table_at_the_start_of_a_cell_goes_in_before_deleted_text() {
    let (mut source, cell) = table_at_the_start_of_a_cell();
    let after = *cell_paragraphs(&source, cell).last().unwrap();
    let length = source.text(after).unwrap().text().len();
    source.set_revision_author(Some("Bo".to_owned()));
    source.set_own_tracking(true);
    let deletion = Edit::ReplaceText {
        range: EditRange::new(
            EditPosition::new(after, 0, Affinity::After),
            EditPosition::new(after, length, Affinity::Before),
        ),
        text: String::new(),
    };
    source.apply(&[deletion], None, HistoryMode::New).unwrap();
    source.set_own_tracking(false);
    let blocks = source.cell_blocks(cell).unwrap();
    let old = engine_blocks(&source, &blocks, &|_| Some("inner".to_owned()), &reading()).unwrap();
    let wanted = [
        BlockContent::Paragraph(plain_paragraph("new")),
        old[0].content.clone(),
        old[1].content.clone(),
    ];
    let edits = text_edits(&old, &wanted, &Media::default()).unwrap();
    source.apply(&edits, None, HistoryMode::Outside).unwrap();
    let blocks = source.cell_blocks(cell).unwrap();
    assert!(matches!(
        blocks.as_slice(),
        [Block::Paragraph(_), Block::Table(_), Block::Paragraph(_)]
    ));
}

/// Text that another copy wrote before a table at the start of a cell stays before the text
/// that it wrote at the start of the paragraph after the table, although both go in at that
/// paragraph's start.
#[test]
fn text_before_a_table_at_the_start_of_a_cell_stays_before_the_text_after_it() {
    let (mut source, cell) = table_at_the_start_of_a_cell();
    let blocks = source.cell_blocks(cell).unwrap();
    let old = engine_blocks(&source, &blocks, &|_| Some("inner".to_owned()), &reading()).unwrap();
    let BlockContent::Paragraph(after) = &old[1].content else {
        panic!("a paragraph comes after the table");
    };
    let text: String = after.chars().collect();
    let mut typed = after.clone();
    typed.runs.insert(0, plain_paragraph("x").runs.remove(0));
    let wanted = [
        BlockContent::Paragraph(plain_paragraph("new")),
        old[0].content.clone(),
        BlockContent::Paragraph(typed),
    ];
    let edits = text_edits(&old, &wanted, &Media::default()).unwrap();
    source.apply(&edits, None, HistoryMode::Outside).unwrap();
    let expected = ["new".to_owned(), "table".to_owned(), format!("x{text}")];
    assert_eq!(cell_texts(&source, cell), expected);
}

/// The first paragraph of the cell of the only row of the commenter's table of `shared` once
/// Ada merges its two cells, so that it covers both columns.
fn merged_cell(shared: &mut Shared) -> NodeKey {
    let source = shared.room.clients[0].source();
    let row = &source.table_elements(tables(source)[0]).unwrap().rows[0];
    let (first, last) = (row.cells[0].cell, row.cells[1].cell);
    edit(shared.room.client(0), Edit::MergeCells { first, last });
    assert!(shared.send(0).is_some(), "Ada's merge reaches the room");
    let source = shared.room.clients[1].source();
    let cell = source.table_elements(tables(source)[0]).unwrap().rows[0].cells[0].cell;
    cell_paragraphs(source, cell)[0]
}

#[test]
fn a_commenter_takes_back_what_they_suggested_in_a_cell_that_covers_every_column() {
    let mut shared = Shared::new(&["one"]);
    let paragraph = merged_cell(&mut shared);
    let at = typing(shared.room.clients[1].source(), paragraph, 1);
    shared.passes(Edit::SplitParagraph { at });
    let source = shared.room.clients[1].source();
    let at = typing(source, paragraph, 0);
    shared.passes(Edit::ReplaceText {
        range: EditRange::caret(at),
        text: "new ".to_owned(),
    });
    shared.passes(Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    });
    shared.room.check();
    let source = shared.room.clients[0].source();
    let table = source.table_elements(tables(source)[0]).unwrap();
    assert_eq!(table.rows[0].cells.len(), 1);
}

#[test]
fn a_shared_position_at_the_end_of_the_text_names_the_end_of_the_last_paragraph() {
    // Where a copy took a mark away and wrote it again, a position on the mark that went stands
    // at the end of the text, past the mark of the last paragraph.
    let room = Room::new(&document(&["one", "two"], None), &[1]);
    let client = &room.clients[0];
    let text = client.doc().loro().get_text(BODY);
    let cursor = text.get_cursor(text.len_unicode(), Side::Left).unwrap();
    let found = client.resolve_position(&cursor.encode()).unwrap().unwrap();
    let last = *body_paragraphs(client.source()).last().unwrap();
    let end = client.source().text(last).unwrap().text().len();
    assert_eq!((found.paragraph, found.offset), (last, end));
}

/// A file of one paragraph, "first paragraph", with Bo's comment on "st" and Ada's reply,
/// whose references stand in Ada's tracked deletion of " paragra".
fn commented_in_a_deletion() -> Vec<u8> {
    let docx = document(&["first paragraph"], None);
    let mut source = open_source(&docx).unwrap();
    let paragraph = body_paragraphs(&source)[0];
    let on = |source: &SourceDocument, from, to| {
        EditRange::new(
            position_on(source, paragraph, from, Affinity::After),
            position_on(source, paragraph, to, Affinity::Before),
        )
    };
    source.set_revision_author(Some("Bo".to_owned()));
    let comment = Edit::AddComment {
        range: on(&source, 2, 4),
        text: "Why?".to_owned(),
        date: None,
    };
    source.apply(&[comment], None, HistoryMode::New).unwrap();
    source.set_revision_author(Some("Ada".to_owned()));
    let reply = Edit::ReplyToComment {
        comment: source.comment_threads()[0].comment.id.clone(),
        text: "Because".to_owned(),
        date: None,
    };
    source.apply(&[reply], None, HistoryMode::New).unwrap();
    source.set_own_tracking(true);
    let deleted = on(&source, 4, 12);
    replace(&mut source, deleted, "");
    let written = source.write_package(&docx, &Limits::default()).unwrap();
    let xml = String::from_utf8(source.main().to_bytes()).unwrap();
    let references = concat!(
        r#"<w:r><w:commentReference w:id="0"/></w:r>"#,
        r#"<w:r><w:commentReference w:id="1"/></w:r>"#,
    );
    let at = xml.find(references).unwrap();
    let rest = xml[at + references.len()..].to_owned();
    let open = rest.find("<w:del ").unwrap();
    let opened = open + rest[open..].find('>').unwrap() + 1;
    let moved = format!(
        "{}{}{references}{}",
        &xml[..at],
        &rest[..opened],
        &rest[opened..]
    );
    let mut operation = f_office::edit::Operation::new(f_office::edit::Verb::Replace);
    operation.part = Some("word/document.xml".to_owned());
    operation.payload = Some(f_office::edit::Payload::Value(moved));
    let options = f_office::edit::EditOptions::default();
    let target = f_office::Target::default();
    f_office::edit::apply(&written, &[], &[operation], target, &options)
        .unwrap()
        .value
        .docx
}

#[test]
fn an_accepted_deletion_takes_away_the_comment_whose_reference_it_holds_in_every_copy() {
    let mut room = Room::new(&commented_in_a_deletion(), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Bo", Some(BO));
    assert_eq!(room.clients[1].source().comment_threads().len(), 1);
    let accept = Edit::AcceptRevisions {
        range: range(&room.clients[0], (0, 4), (0, 12)),
        scope: None,
    };
    edit(room.client(0), accept);
    room.sync();
    room.check();
    for client in &room.clients {
        let threads = client.source().comment_threads();
        assert!(threads.is_empty(), "{threads:?}");
        let file = open_source(&client.doc().export_docx().unwrap()).unwrap();
        assert_eq!(dump(&file), dump(client.source()));
    }
}
