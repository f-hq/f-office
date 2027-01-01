//! Tests of the tracked moves of a room: a move that one copy suggests is one move in every copy
//! and in the file, its review takes both of its halves, two moves at once stay two, and a
//! commenter moves text as a suggestion but never makes a half of another person's move.

use f_office::transaction::{PasteFormat, TrackedChangeKind};

use super::commenter::{Shared, bo};
use super::review::{ADA, BO, DATE, room};
use super::*;
use crate::Attribution;
use crate::content::PARAGRAPH_MARK;
use crate::stamp::{
    DELETED, INSERTED, MARK_DELETED, MARK_INSERTED, Stamp, each_revision, revision_of,
    revision_value,
};
use crate::store::BODY;

/// A place of the body: a paragraph and a character.
type At = (usize, usize);

/// The edits that move the text from `from` to `to` of the body of `source` to `at`, as a drag in
/// the editor does.
pub(super) fn moving(source: &SourceDocument, taken: EditRange, at: EditPosition) -> Vec<Edit> {
    let side = |affinity| EditPosition::new(at.paragraph, at.offset, affinity);
    vec![
        Edit::Paste {
            range: EditRange::caret(side(Affinity::After)),
            fragment: source.copy(taken).unwrap(),
            format: PasteFormat::KeepSource,
        },
        Edit::FinishMove {
            from: taken,
            to: EditRange::new(side(Affinity::Before), side(Affinity::After)),
        },
    ]
}

/// Moves the text from `from` to `to` of the body of `client` to `at`, as a suggestion.
fn moves(client: &mut Client, (from, to): (At, At), at: At) -> Result<Commit, CollabError> {
    let taken = range(client, from, to);
    let at = range(client, at, at).start;
    let edits = moving(client.source(), taken, at);
    SourceHost::set_own_tracking(client, true);
    let done = SourceHost::apply(client, &edits, None, HistoryMode::New);
    SourceHost::set_own_tracking(client, false);
    done
}

/// The kinds of the tracked changes of `source` with their texts.
fn kinds(source: &SourceDocument) -> Vec<(TrackedChangeKind, String)> {
    let changes = source.tracked_changes().into_iter();
    changes.map(|change| (change.kind, change.text)).collect()
}

/// The markup of the body of `source`.
fn markup(source: &SourceDocument) -> String {
    let main = source.main();
    String::from_utf8(main.node_bytes(main.root_element().unwrap())).unwrap()
}

/// Checks that each range of a move in `source` has its end, and that its name is that of the
/// range of the other half, `count` moves in all.
fn check_ranges(source: &SourceDocument, count: usize) {
    let xml = markup(source);
    let mut names = [Vec::new(), Vec::new()];
    for (half, names) in ["moveFrom", "moveTo"].iter().zip(&mut names) {
        let opening = format!("<w:{half}RangeStart ");
        // Another range may start before this one ends.
        for (at, _) in xml.match_indices(&opening) {
            let start = &xml[at..];
            let value = |name: &str| {
                let (_, rest) = start.split_once(&format!("{name}=\"")).unwrap();
                rest.split_once('"').unwrap().0.to_owned()
            };
            let end = format!(r#"<w:{half}RangeEnd w:id="{}"/>"#, value("w:id"));
            assert_eq!(start.matches(&end).count(), 1, "{xml}");
            names.push(value("w:name"));
        }
        assert_eq!(
            xml.matches(&format!("<w:{half}RangeEnd ")).count(),
            names.len()
        );
        names.sort();
    }
    assert_eq!(names[0], names[1], "{xml}");
    assert_eq!(names[0].len(), count, "{xml}");
}

#[test]
fn a_suggested_move_is_one_move_in_every_copy_and_in_the_file() {
    let mut room = room(&["one two three", "four", "five"]);
    moves(room.client(0), ((0, 4), (0, 8)), (1, 4)).unwrap();
    room.sync();
    room.check();
    let wanted = [
        (TrackedChangeKind::MoveFrom, "two ".to_owned()),
        (TrackedChangeKind::MoveTo, "two ".to_owned()),
    ];
    let file = room.clients[1].doc().export_docx().unwrap();
    for source in [room.clients[1].source(), &open_source(&file).unwrap()] {
        assert_eq!(kinds(source), wanted);
        check_ranges(source, 1);
        assert!(!markup(source).contains("<w:delText"));
    }
    let changes = room.clients[1].source().tracked_changes();
    let made = room.clients[1].change_attributions(&changes);
    assert_eq!(
        made,
        [Some(Attribution::user(ADA)), Some(Attribution::user(ADA))]
    );
    // The file reads in again as the same moves.
    let again = Room::new(&file, &[1, 2]);
    again.check();
    assert_eq!(kinds(again.clients[1].source()), wanted);
}

#[test]
fn a_move_of_whole_paragraphs_keeps_their_marks() {
    let mut room = room(&["one", "two", "three", "four"]);
    moves(room.client(0), ((0, 0), (2, 0)), (3, 0)).unwrap();
    room.sync();
    room.check();
    let other = room.clients[1].source();
    check_ranges(other, 1);
    let xml = markup(other);
    // Two paragraphs: each half holds two marks and the text of two runs.
    for half in ["moveFrom", "moveTo"] {
        assert_eq!(xml.matches(&format!("<w:{half} ")).count(), 4, "{xml}");
    }
    assert_eq!(
        texts(other)[..6],
        ["one", "two", "three", "one", "two", "four"]
    );
}

#[test]
fn a_review_of_one_half_takes_the_move_in_every_copy() {
    for accept in [true, false] {
        for index in [0, 1] {
            let mut room = room(&["one two three", "four"]);
            moves(room.client(0), ((0, 4), (0, 8)), (1, 4)).unwrap();
            room.sync();
            let change = room.clients[1].source().tracked_changes()[index].shown;
            let (range, scope) = (change, None);
            let review = if accept {
                Edit::AcceptRevisions { range, scope }
            } else {
                Edit::RejectRevisions { range, scope }
            };
            edit(room.client(1), review);
            room.sync();
            room.check();
            let source = room.clients[0].source();
            let wanted = if accept {
                ["one three", "fourtwo "]
            } else {
                ["one two three", "four"]
            };
            assert_eq!(texts(source)[..2], wanted);
            assert_eq!(kinds(source), []);
            check_ranges(source, 0);
            SourceHost::undo(room.client(1)).unwrap().unwrap();
            room.sync();
            room.check();
            assert_eq!(kinds(room.clients[0].source()).len(), 2);
            check_ranges(room.clients[0].source(), 1);
        }
    }
}

#[test]
fn a_move_goes_and_comes_back_with_the_steps_of_its_copy() {
    let mut room = room(&["one two three", "four"]);
    moves(room.client(0), ((0, 4), (0, 8)), (1, 4)).unwrap();
    room.sync();
    type_at(room.client(1), 1, 0, "typed ");
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(kinds(room.clients[1].source()), []);
    SourceHost::redo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    check_ranges(room.clients[1].source(), 1);
}

#[test]
fn two_people_who_move_text_at_once_make_two_moves() {
    let mut room = room(&["one two three", "four", "five six seven"]);
    moves(room.client(0), ((0, 4), (0, 8)), (1, 4)).unwrap();
    moves(room.client(1), ((2, 5), (2, 9)), (1, 0)).unwrap();
    room.sync();
    room.check();
    for client in &room.clients {
        check_ranges(client.source(), 2);
    }
    // Text that someone types in moved text is no part of the move.
    SourceHost::set_own_tracking(room.client(1), true);
    let typed = Edit::ReplaceText {
        range: range(&room.clients[1], (0, 6), (0, 6)),
        text: "X".to_owned(),
    };
    SourceHost::apply(room.client(1), &[typed], None, HistoryMode::New).unwrap();
    SourceHost::set_own_tracking(room.client(1), false);
    room.sync();
    room.check();
    check_ranges(room.clients[0].source(), 2);
}

/// Every stamp of the document `doc`, with the key of its change.
fn stamps(doc: &loro::LoroDoc) -> Vec<(String, Stamp)> {
    let mut found = Vec::new();
    each_revision(doc, &mut |key, value, _| {
        found.push((key.to_owned(), revision_of(value).unwrap().0));
    });
    found
}

#[test]
fn a_move_is_an_insertion_and_a_deletion_of_one_id_in_the_shared_document() {
    let mut room = room(&["one", "two", "three"]);
    moves(room.client(0), ((0, 0), (1, 0)), (2, 5)).unwrap();
    let found = stamps(room.clients[0].doc().loro());
    let id = found[0].1.moved.clone();
    assert!(id.is_some());
    assert!(found.iter().all(|(_, stamp)| stamp.moved == id));
    let mut keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys, [DELETED, INSERTED, MARK_DELETED, MARK_INSERTED]);
}

/// A room whose commenter suggested to move a word, which the room took.
fn with_a_move() -> Shared {
    let mut shared = Shared::new(&["one two three", "four", "five"]);
    moves(shared.room.client(1), ((0, 4), (0, 8)), (1, 4)).unwrap();
    assert_eq!(shared.send(1), Some(true));
    shared.room.check();
    shared
}

#[test]
fn a_commenter_suggests_a_move_and_takes_it_back() {
    let mut shared = with_a_move();
    check_ranges(shared.room.clients[0].source(), 1);
    SourceHost::undo(shared.room.client(1)).unwrap().unwrap();
    assert_eq!(shared.send(1), Some(true));
    SourceHost::redo(shared.room.client(1)).unwrap().unwrap();
    assert_eq!(shared.send(1), Some(true));
    let all = Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    };
    shared.passes(all);
    shared.room.check();
    assert_eq!(
        texts(shared.room.clients[0].source())[..2],
        ["one two three", "four"]
    );
    // Whole paragraphs too.
    moves(shared.room.client(1), ((0, 0), (1, 0)), (2, 4)).unwrap();
    assert_eq!(shared.send(1), Some(true));
    shared.room.check();
}

/// The value of a suggestion of Bo's that is a half of the move `id`, for a paragraph's mark when
/// `xml`.
fn half(id: &str, date: &str, xml: Option<&str>) -> String {
    let stamp = Stamp {
        author_name: "Bo".to_owned(),
        date: date.to_owned(),
        moved: Some(id.to_owned()),
        ..Stamp::default()
    };
    revision_value(&stamp.by(&bo()), xml)
}

#[test]
fn a_commenter_makes_no_half_of_another_persons_move() {
    let mut shared = Shared::new(&["one two three", "four", "five"]);
    moves(shared.room.client(0), ((0, 4), (0, 8)), (1, 4)).unwrap();
    shared.send(0);
    let held = stamps(shared.server.loro())[0].1.moved.clone().unwrap();
    let forged = |shared: &mut Shared, value: &str, typed: bool| {
        shared.forged(|doc| {
            let text = doc.get_text(BODY);
            if typed {
                text.insert(0, "x").unwrap();
                text.mark(0..1, INSERTED, value).unwrap();
            } else {
                text.mark(0..1, DELETED, value).unwrap();
            }
        })
    };
    let alias = format!("f:move{held}");
    for typed in [true, false] {
        // A move of their own is one that they may suggest.
        assert_eq!(
            forged(&mut shared, &half("4d.0", DATE, None), typed),
            Some(true)
        );
        for id in [held.as_str(), &alias, "", "move7", "4D.0", "4d.0\"/><w:p/>"] {
            let value = half(id, DATE, None);
            assert_eq!(forged(&mut shared, &value, typed), Some(false), "{id}");
        }
        let undated = half("4d.0", "", None);
        assert_eq!(forged(&mut shared, &undated, typed), Some(false));
    }
    // The mark of a paragraph, which its properties hold.
    for (id, wanted) in [("4d.0", true), (held.as_str(), false)] {
        let verdict = shared.forged(|doc| {
            let text = doc.get_text(BODY);
            let at = text.to_string().chars().position(|ch| ch == PARAGRAPH_MARK);
            text.insert(at.unwrap(), &PARAGRAPH_MARK.to_string())
                .unwrap();
            let at = at.unwrap();
            text.mark(at..at + 1, crate::content::PARAGRAPH_ID, "4d.9")
                .unwrap();
            let own = doc.get_map(crate::store::BODY_PARAGRAPHS);
            let own = own.ensure_mergeable_map("4d.9").unwrap();
            own.insert(MARK_INSERTED, half(id, DATE, Some("<w:ins/>")))
                .unwrap();
        });
        assert_eq!(verdict, Some(wanted), "{id}");
    }
}

#[test]
fn a_guest_makes_no_half_of_a_move_of_the_file() {
    let mut source = open_source(&document(&["one two three", "four"], None)).unwrap();
    source.set_revision_author(Some("Word".to_owned()));
    source.set_revision_date(Some(DATE.to_owned()));
    source.set_own_tracking(true);
    let blank = document(&["one two three", "four"], None);
    let paragraphs = body_paragraphs(&source);
    let taken = EditRange::new(
        position_on(&source, paragraphs[0], 4, Affinity::After),
        position_on(&source, paragraphs[0], 8, Affinity::Before),
    );
    let edits = moving(&source, taken, typing(&source, paragraphs[1], 4));
    source.apply(&edits, None, HistoryMode::New).unwrap();
    let docx = source.write_package(&blank, &Limits::default()).unwrap();
    let mut shared = Shared::of(&docx);
    shared.room.check();
    check_ranges(shared.room.clients[0].source(), 1);
    shared.commenter = Attribution::unverified();
    let held = stamps(shared.server.loro())[0].1.moved.clone().unwrap();
    for (id, wanted) in [(held.as_str(), false), ("4d.0", true)] {
        let stamp = Stamp {
            author_name: "Guest".to_owned(),
            date: DATE.to_owned(),
            moved: Some(id.to_owned()),
            ..Stamp::default()
        };
        let value = revision_value(&stamp, None);
        let verdict = shared.forged(|doc| {
            doc.get_text(BODY).mark(0..1, DELETED, value).unwrap();
        });
        assert_eq!(verdict, Some(wanted), "{id}");
    }
}

#[test]
fn an_agents_move_stays_a_move() {
    let mut room = room(&["one two three", "four"]);
    moves(room.client(1), ((0, 4), (0, 8)), (1, 4)).unwrap();
    room.sync();
    let mut server = super::review::server(&room);
    let version = server.export_version();
    let docx = server.export_docx().unwrap();
    let mut source = open_source(&docx).unwrap();
    source.set_revision_author(Some("Agent".to_owned()));
    source.set_revision_date(Some(DATE.to_owned()));
    source.set_own_tracking(true);
    let paragraphs = body_paragraphs(&source);
    let taken = EditRange::new(
        position_on(&source, paragraphs[0], 0, Affinity::After),
        position_on(&source, paragraphs[0], 3, Affinity::Before),
    );
    let edits = moving(&source, taken, typing(&source, paragraphs[1], 0));
    source.apply(&edits, None, HistoryMode::New).unwrap();
    let docx = source.write_package(&docx, &Limits::default()).unwrap();
    let agent = Attribution::agent(ADA, "connector");
    let batch = server.merge_agent_docx(&version, &docx, &agent).unwrap();
    room.deliver(0, std::slice::from_ref(&batch.change.update));
    room.deliver(1, std::slice::from_ref(&batch.change.update));
    room.check();
    check_ranges(room.clients[1].source(), 2);
    let found = stamps(server.loro());
    let of = |by: &Attribution| {
        let own = found.iter().filter(|(_, stamp)| stamp.attribution() == *by);
        own.filter(|(_, stamp)| stamp.moved.is_some()).count()
    };
    assert_eq!((of(&agent), of(&Attribution::user(BO))), (2, 2));
}

/// The file of one person who suggests a moved word, moved paragraphs and a picture, lets another
/// picture float, and comments with an answer.
fn one_persons_file() -> Vec<u8> {
    let docx = super::objects::file();
    let mut source = open_source(&docx).unwrap();
    source.set_revision_author(Some("Ada".to_owned()));
    source.set_revision_date(Some(DATE.to_owned()));
    source.set_own_tracking(true);
    let place = |source: &SourceDocument, (index, at): At, affinity| {
        position_on(source, body_paragraphs(source)[index], at, affinity)
    };
    for (from, to, at) in [((2, 1), (2, 3), (1, 0)), ((0, 0), (1, 0), (2, 5))] {
        let taken = EditRange::new(
            place(&source, from, Affinity::After),
            place(&source, to, Affinity::Before),
        );
        let at = place(&source, at, Affinity::After);
        let edits = moving(&source, taken, at);
        source.apply(&edits, None, HistoryMode::New).unwrap();
    }
    let at = typing(&source, body_paragraphs(&source)[1], 2);
    let on = EditRange::new(
        place(&source, (1, 0), Affinity::After),
        place(&source, (1, 2), Affinity::Before),
    );
    let date = Some(DATE.to_owned());
    let comment = Edit::AddComment {
        range: on,
        text: "a comment".to_owned(),
        date: date.clone(),
    };
    for edit in [super::objects::picture(at, 5), comment] {
        source.apply(&[edit], None, HistoryMode::New).unwrap();
    }
    let reply = Edit::ReplyToComment {
        comment: source.comment_threads()[0].comment.id.clone(),
        text: "an answer".to_owned(),
        date,
    };
    source.apply(&[reply], None, HistoryMode::New).unwrap();
    source.write_package(&docx, &Limits::default()).unwrap()
}

#[test]
fn one_persons_file_opens_again_and_comes_into_a_room_as_it_is() {
    let docx = one_persons_file();
    let source = open_source(&docx).unwrap();
    check_ranges(&source, 2);
    super::random::keep_checkpoint("single", 0, 0, &docx);
    let room = Room::new(&docx, &[1, 2]);
    room.check();
    assert_eq!(dump(room.clients[1].source()), dump(&source));
    let out = room.clients[1].doc().export_docx().unwrap();
    super::random::keep_checkpoint("single", 0, 1, &out);
}
