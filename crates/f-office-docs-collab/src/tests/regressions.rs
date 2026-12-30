//! The faults that the unified sessions found, each as the few steps that show it.

use super::commenter::{Shared, bo, first_id, refusal, stamp};
use super::review::{ADA, BO, FIRST_FORM, commenting, replacing, sign_in, suggest};
use super::*;
use crate::content::{PARAGRAPH_ID, PARAGRAPH_MARK};
use crate::store::{BODY, STORY_TEXT, TABLES, map_at, text_at};
use crate::table::CELLS;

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
        let (range, scope) = (change.shown, Some(change.kind.scope()));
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
