//! Tests of the tracked changes and the comments of a shared document: those of a file, those
//! that a copy makes, what the other copies and the exported file hold, whom the updates name,
//! and a shared document of the first form.

use f_office::transaction::{
    BuiltInStyle, FormatChange, ListDefinition, ParagraphProperty, RunProperty, TrackedChange,
    TrackedChangeKind,
};
use f_office::{Alignment, MarkupMode};

use super::*;

/// The account of the first copy's person.
pub(super) const ADA: &str = "user-ada-1";

/// The account of the second copy's person.
pub(super) const BO: &str = "user-bo-2";

/// The date of the tests' changes.
pub(super) const DATE: &str = "2026-12-30T10:00:00Z";

/// Makes `client` the copy of the person `name` of the account `account`, or of a guest.
pub(super) fn sign_in(client: &mut Client, name: &str, account: Option<&str>) {
    SourceHost::set_revision_author(client, Some(name.to_owned()));
    client.set_attribution(account.map_or_else(Attribution::unverified, Attribution::user));
    client.set_clock(|| Some(DATE.to_owned()));
}

/// A room of Ada and Bo with the paragraphs `paragraphs`.
pub(super) fn room(paragraphs: &[&str]) -> Room {
    let mut room = Room::new(&document(paragraphs, Some((1, 2))), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Bo", Some(BO));
    room
}

/// Runs `edit` on `client` in Suggesting mode.
pub(super) fn suggest(client: &mut Client, change: Edit) {
    SourceHost::set_own_tracking(client, true);
    edit(client, change);
    SourceHost::set_own_tracking(client, false);
}

/// The edit of `client` that puts `text` in place of characters `from` to `to` of its first
/// paragraph.
pub(super) fn replacing(client: &Client, (from, to): (usize, usize), text: &str) -> Edit {
    Edit::ReplaceText {
        range: range(client, (0, from), (0, to)),
        text: text.to_owned(),
    }
}

/// The edit of `client` that puts a comment on characters `from` to `to` of its first paragraph.
pub(super) fn commenting(client: &Client, (from, to): (usize, usize), text: &str) -> Edit {
    Edit::AddComment {
        range: range(client, (0, from), (0, to)),
        text: text.to_owned(),
        date: Some(DATE.to_owned()),
    }
}

/// The ID of the first comment of `client`.
fn first_comment(client: &Client) -> String {
    client.source().comment_threads()[0].comment.id.clone()
}

/// The tracked changes of `client`: the author and the text of each.
pub(super) fn changes(client: &Client) -> Vec<(String, String)> {
    client
        .source()
        .tracked_changes()
        .into_iter()
        .map(|change| (change.author, change.text))
        .collect()
}

/// The parts of the file `docx` whose text names `needle`.
fn parts_naming(docx: &[u8], needle: &str) -> Vec<String> {
    let package = f_office_opc::Package::open(docx, &f_office_opc::Limits::default()).unwrap();
    package
        .part_names()
        .filter(|name| {
            let bytes = package.part(name).unwrap();
            String::from_utf8_lossy(bytes).contains(needle)
        })
        .map(str::to_owned)
        .collect()
}

/// A file with a tracked insertion, a tracked deletion and a comment with a reply, by Word users.
pub(super) fn reviewed() -> Vec<u8> {
    let docx = document(&["one two", "three"], Some((1, 2)));
    let mut source = open_source(&docx).unwrap();
    source.set_revision_author(Some("Word User".to_owned()));
    source.set_revision_date(Some(DATE.to_owned()));
    source.set_own_tracking(true);
    let paragraph = body_paragraphs(&source)[0];
    let range = EditRange::new(
        position_on(&source, paragraph, 0, Affinity::After),
        position_on(&source, paragraph, 3, Affinity::Before),
    );
    replace(&mut source, range, "ONE");
    source.set_own_tracking(false);
    let paragraph = body_paragraphs(&source)[1];
    let on = EditRange::new(
        position_on(&source, paragraph, 0, Affinity::After),
        position_on(&source, paragraph, 5, Affinity::Before),
    );
    let comment = Edit::AddComment {
        range: on,
        text: "Why three?".to_owned(),
        date: Some(DATE.to_owned()),
    };
    source.apply(&[comment], None, HistoryMode::New).unwrap();
    let reply = Edit::ReplyToComment {
        comment: source.comment_threads()[0].comment.id.clone(),
        text: "Because".to_owned(),
        date: Some(DATE.to_owned()),
    };
    source.apply(&[reply], None, HistoryMode::New).unwrap();
    source.write_package(&docx, &Limits::default()).unwrap()
}

/// What the update of `client`'s own operations claims, as the room reads it.
fn claims(server: &mut CollabDoc, update: &[u8]) -> String {
    server.update_attributions(update).unwrap().unwrap()
}

/// The claim of the account `account`.
fn claim(account: &str) -> String {
    format!(r#"[{{"user_id":"{account}","connector_id":null,"verified":true}}]"#)
}

/// The claims of an insertion and a deletion of the account `account`.
fn claims_of_two(account: &str) -> String {
    let one = claim(account);
    let one = one.trim_matches(['[', ']']);
    format!("[{one},{one}]")
}

/// The room's copy of the shared document of `room`.
pub(super) fn server(room: &Room) -> CollabDoc {
    CollabDoc::load(&room.clients[0].doc().export_snapshot().unwrap()).unwrap()
}

/// The update of `room`'s copy `index`, which it gives every other copy.
fn sent(room: &mut Room, index: usize) -> Vec<u8> {
    let update = room.take(index).pop().unwrap();
    for to in 0..room.clients.len() {
        if to != index {
            room.deliver(to, std::slice::from_ref(&update));
        }
    }
    update
}

#[test]
fn the_tracked_changes_and_comments_of_a_file_come_in_as_no_accounts() {
    let docx = reviewed();
    let mut room = Room::new(&docx, &[1, 2]);
    room.check();
    let changes = changes(&room.clients[0]);
    assert!(changes.iter().all(|(author, _)| author == "Word User"));
    let state = format!("{:?}", room.clients[0].doc().loro().get_deep_value());
    assert!(state.contains("Why three?") && state.contains(r#"\"verified\":false"#));
    assert!(!state.contains(r#"\"verified\":true"#));
    let threads = room.clients[1].source().comment_threads();
    assert_eq!(threads[0].replies[0].text, "Because");
    assert_eq!(threads[0].comment.date.as_deref(), Some(DATE));
    type_at(room.client(0), 1, 5, "!");
    room.sync();
    room.check();
    let exported = open_source(&room.clients[1].doc().export_docx().unwrap()).unwrap();
    assert_eq!(exported.tracked_changes().len(), changes.len());
}

#[test]
fn a_suggestion_reaches_the_other_copy_with_its_author_and_date() {
    let mut room = room(&["one two"]);
    let change = replacing(room.client(0), (4, 7), "three");
    suggest(room.client(0), change);
    // Bo types within the word that goes at the same time.
    type_at(room.client(1), 0, 5, "XY");
    room.sync();
    room.check();
    assert_eq!(texts(room.clients[0].source())[0], "one tXYwothree");
    let mut found = changes(&room.clients[1]);
    found.sort();
    let ada = |text: &str| ("Ada".to_owned(), text.to_owned());
    // What Bo typed within the deleted word at the same time goes with it.
    assert_eq!(found, [ada("tXYwo"), ada("three")]);
}

/// Ada suggests another word, and Bo accepts (`accept`) or rejects the change and then undoes
/// it: every copy follows, and the room finds no claim in what Bo sends.
fn check_decision(accept: bool) {
    let mut room = room(&["one two"]);
    let mut server = server(&room);
    let change = replacing(room.client(0), (4, 7), "three");
    suggest(room.client(0), change);
    let update = sent(&mut room, 0);
    assert_eq!(claims(&mut server, &update), claims_of_two(ADA));
    server.apply_update(&update).unwrap();
    let suggested = dump(room.clients[1].source());
    let range = range(&room.clients[1], (0, 0), (0, 12));
    let (decision, kept) = if accept {
        (Edit::AcceptRevisions { range, scope: None }, "one three")
    } else {
        (Edit::RejectRevisions { range, scope: None }, "one two")
    };
    edit(room.client(1), decision);
    let update = sent(&mut room, 1);
    assert_eq!(claims(&mut server, &update), "[]");
    server.apply_update(&update).unwrap();
    room.check();
    assert_eq!(texts(room.clients[0].source())[0], kept);
    assert_eq!(changes(&room.clients[0]), []);
    SourceHost::undo(room.client(1)).unwrap();
    let update = sent(&mut room, 1);
    assert_eq!(claims(&mut server, &update), "[]");
    room.check();
    assert_eq!(dump(room.clients[0].source()), suggested);
}

#[test]
fn a_copy_that_hides_the_tracked_changes_edits_and_follows_the_same_document() {
    // The original shows the deleted text at the end, which takes no typing.
    for (mode, back) in [(MarkupMode::NoMarkup, 0), (MarkupMode::Original, 6)] {
        let mut room = room(&["one two", "three"]);
        let change = Edit::ReplaceText {
            range: range(room.client(0), (0, 4), (1, 2)),
            text: "new".to_owned(),
        };
        suggest(room.client(0), change);
        SourceHost::set_markup_mode(room.client(1), mode).unwrap();
        room.sync();
        room.check();
        let source = room.clients[1].source();
        let first = source.paragraphs()[0];
        let end = source.text(first).unwrap().text().len() - back;
        let at = position_on(source, first, end, Affinity::Before);
        let shared = room.clients[1].encode_position(at).unwrap();
        assert_eq!(
            room.clients[1].resolve_position(&shared),
            Ok(Some(at)),
            "{mode:?}"
        );
        type_each(room.client(1), 0, end, "xy", false);
        type_at(room.client(0), 0, 0, "ab");
        room.sync();
        room.check();
    }
}

#[test]
fn an_acceptance_reaches_the_other_copy_and_an_undo_takes_it_back() {
    check_decision(true);
}

#[test]
fn a_rejection_reaches_the_other_copy_and_an_undo_takes_it_back() {
    check_decision(false);
}

#[test]
fn a_comment_keeps_its_text_and_takes_replies_a_resolution_and_a_removal() {
    let mut room = room(&["one two three"]);
    let comment = commenting(room.client(0), (4, 7), "Which?");
    edit(room.client(0), comment);
    type_at(room.client(1), 0, 0, "zero ");
    room.sync();
    room.check();
    let source = room.clients[1].source();
    let on = source.comment_threads()[0].range.unwrap();
    let text = source.text(on.start.paragraph).unwrap();
    assert_eq!(&text.text()[on.start.offset..on.end.offset], "two");
    for (client, text) in [(1, "This"), (0, "That")] {
        let comment = first_comment(&room.clients[client]);
        edit(
            room.client(client),
            Edit::ReplyToComment {
                comment,
                text: text.to_owned(),
                date: Some(DATE.to_owned()),
            },
        );
    }
    room.sync();
    room.check();
    let threads = room.clients[0].source().comment_threads();
    assert_eq!(threads[0].replies.len(), 2);
    let comment = first_comment(&room.clients[1]);
    let resolved = Edit::ResolveComment {
        comment,
        resolved: true,
    };
    edit(room.client(1), resolved);
    room.sync();
    room.check();
    assert!(room.clients[0].source().comment_threads()[0].resolved);
    let comment = first_comment(&room.clients[0]);
    edit(room.client(0), Edit::DeleteComment { comment });
    room.sync();
    room.check();
    assert_eq!(room.clients[1].source().comment_threads(), []);
    SourceHost::undo(room.client(0)).unwrap();
    room.sync();
    room.check();
    let threads = room.clients[1].source().comment_threads();
    assert_eq!(threads[0].replies.len(), 2);
    assert!(threads[0].resolved);
}

#[test]
fn an_exported_file_names_no_account_and_no_address() {
    let mut room = room(&["one two"]);
    sign_in(room.client(1), "bo@example.com", Some(BO));
    for index in 0..2 {
        let change = replacing(room.client(index), (0, 1), "x");
        suggest(room.client(index), change);
        let comment = commenting(room.client(index), (3, 5), "note");
        edit(room.client(index), comment);
    }
    room.sync();
    room.check();
    let docx = room.clients[0].doc().export_docx().unwrap();
    for needle in [ADA, BO, "bo@example.com"] {
        assert_eq!(parts_naming(&docx, needle), [""; 0], "{needle}");
    }
    assert_ne!(parts_naming(&docx, "Ada"), [""; 0]);
    assert_eq!(room.clients[1].doc().export_docx().unwrap(), docx);
}

#[test]
fn an_update_names_the_author_of_each_change_that_it_adds() {
    let mut room = room(&["one two"]);
    let mut server = server(&room);
    let comment = commenting(room.client(0), (0, 3), "Mine");
    edit(room.client(0), comment);
    let update = sent(&mut room, 0);
    let known = server.export_version();
    // A reading changes nothing, so a second one finds the same.
    assert_eq!(claims(&mut server, &update), claim(ADA));
    assert_eq!(claims(&mut server, &update), claim(ADA));
    assert_eq!(server.export_version(), known);
    server.apply_update(&update).unwrap();
    assert_eq!(claims(&mut server, &update), "[]");
    sign_in(room.client(1), "Guest", None);
    let change = replacing(room.client(1), (0, 0), "g");
    suggest(room.client(1), change);
    let update = sent(&mut room, 1);
    assert_eq!(
        claims(&mut server, &update),
        r#"[{"user_id":null,"connector_id":null,"verified":false}]"#
    );
}

#[test]
fn an_update_that_lacks_operations_has_no_claims_and_bytes_that_are_none_are_refused() {
    let mut room = room(&["one two"]);
    let mut server = server(&room);
    type_at(room.client(0), 0, 0, "plain ");
    let first = sent(&mut room, 0);
    assert_eq!(claims(&mut server, &first), "[]");
    type_at(room.client(0), 0, 0, "more ");
    let second = sent(&mut room, 0);
    assert_eq!(server.update_attributions(&second), Ok(None));
    assert_eq!(
        server.update_attributions(b"no update"),
        Err(CollabError::Malformed)
    );
    server.apply_update(&first).unwrap();
    assert_eq!(claims(&mut server, &second), "[]");
}

#[test]
fn a_stamp_of_another_person_on_new_words_is_a_claim() {
    let mut room = room(&["one two"]);
    let mut server = server(&room);
    let change = replacing(room.client(0), (3, 3), " more");
    suggest(room.client(0), change);
    let update = sent(&mut room, 0);
    server.apply_update(&update).unwrap();
    let forger = server.loro().fork();
    crate::store::configure(&forger);
    let text = forger.get_text("body");
    let stamp = crate::store::Story::body(&forger)
        .text
        .to_delta()
        .into_iter()
        .find_map(|item| match item {
            loro::TextDelta::Insert {
                attributes: Some(attributes),
                ..
            } => attributes.get("ins").cloned(),
            _ => None,
        })
        .unwrap();
    let from = forger.oplog_vv();
    text.insert(0, "forged").unwrap();
    text.mark(0..6, "ins", stamp).unwrap();
    forger.commit();
    let claimed = forger.export(loro::ExportMode::updates(&from)).unwrap();
    assert_eq!(claims(&mut server, &claimed), claim(ADA));
    // The refused update leaves nothing behind.
    type_at(room.client(1), 0, 0, "open ");
    let update = sent(&mut room, 1);
    assert_eq!(claims(&mut server, &update), "[]");
}

#[test]
fn an_agent_signs_what_is_new_in_its_file_and_keeps_the_rest() {
    let mut room = room(&["one two"]);
    let comment = commenting(room.client(0), (0, 3), "Mine");
    edit(room.client(0), comment);
    let change = replacing(room.client(0), (3, 3), " more");
    suggest(room.client(0), change);
    room.sync();
    let mut server = server(&room);
    let version = server.export_version();
    let file = server.export_docx().unwrap();
    let mut source = open_source(&file).unwrap();
    source.set_revision_author(Some("Helper".to_owned()));
    source.set_own_tracking(true);
    let paragraph = body_paragraphs(&source)[0];
    let at = EditRange::caret(typing(&source, paragraph, 0));
    replace(&mut source, at, "Agent ");
    let reply = Edit::ReplyToComment {
        comment: source.comment_threads()[0].comment.id.clone(),
        text: "Done".to_owned(),
        date: None,
    };
    source.apply(&[reply], None, HistoryMode::New).unwrap();
    let file = source.write_package(&file, &Limits::default()).unwrap();
    let mut writer = CollabDoc::load(&server.export_snapshot().unwrap()).unwrap();
    let batch = writer.merge_agent_docx(&version, &file, &agent()).unwrap();
    let found = claims(&mut server, &batch.change.update);
    let own = r#"{"user_id":"owner","connector_id":"connector","verified":true}"#;
    assert_eq!(found, format!("[{own},{own}]"));
    room.deliver(0, std::slice::from_ref(&batch.change.update));
    room.deliver(1, std::slice::from_ref(&batch.change.update));
    room.check();
    let threads = room.clients[0].source().comment_threads();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].replies[0].author, "Helper");
}

/// A shared document of the first form, as version 0.16.1 stored it, of a document without
/// tracked changes and comments, with an agent's edit after its first version.
pub(super) const FIRST_FORM: &[u8] = include_bytes!("data/form-1-plain.bin");

/// A shared document of the first form, as version 0.16.1 stored it, of [`reviewed`].
pub(super) const FIRST_FORM_REVIEWED: &[u8] = include_bytes!("data/form-1-reviewed.bin");

/// The room of Ada and Bo on the shared document of the snapshot `snapshot`.
pub(super) fn room_of(snapshot: &[u8]) -> Room {
    let mut room = Room {
        files: Vec::new(),
        clients: vec![join(snapshot, 1), join(snapshot, 2)],
    };
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Bo", Some(BO));
    room
}

/// The form that the shared document of `client` names.
pub(super) fn form(client: &Client) -> String {
    format!("{:?}", client.doc().loro().get_map("meta").get("schema"))
}

#[test]
fn a_shared_document_of_the_first_form_takes_suggestions_and_comments() {
    let mut room = room_of(FIRST_FORM);
    assert_eq!(texts(room.clients[0].source())[0], "one 2 two");
    room.check();
    assert!(form(&room.clients[0]).contains("I64(1)"));
    type_at(room.client(0), 0, 0, "a ");
    assert!(form(&room.clients[0]).contains("I64(5)"));
    let change = replacing(room.client(0), (0, 1), "b");
    suggest(room.client(0), change);
    let comment = commenting(room.client(1), (0, 3), "Mine");
    edit(room.client(1), comment);
    room.sync();
    room.check();
    assert!(
        room.clients
            .iter()
            .all(|client| form(client).contains("I64(5)"))
    );
    assert_eq!(changes(&room.clients[1]).len(), 2);
    assert_eq!(room.clients[0].source().comment_threads().len(), 1);
    let snapshot = room.clients[0].doc().export_snapshot().unwrap();
    let joined = join(&snapshot, 3);
    assert_eq!(dump(joined.source()), dump(room.clients[0].source()));
}

#[test]
fn the_tracked_changes_of_a_document_of_the_first_form_stay_in_its_file() {
    let mut room = room_of(FIRST_FORM_REVIEWED);
    type_at(room.client(0), 1, 0, "a ");
    let change = replacing(room.client(0), (0, 0), "b");
    SourceHost::set_own_tracking(room.client(0), true);
    let refused = SourceHost::apply(room.client(0), &[change], None, HistoryMode::New);
    assert_eq!(refused.map(|_| ()), Err(CollabError::NotShared));
    SourceHost::set_own_tracking(room.client(0), false);
    room.sync();
    let docx = room.clients[1].doc().export_docx().unwrap();
    let source = open_source(&docx).unwrap();
    let before = open_source(&reviewed()).unwrap();
    assert_eq!(
        source.tracked_changes().len(),
        before.tracked_changes().len()
    );
    assert_eq!(source.comment_threads().len(), 1);
    assert_eq!(texts(&source)[1], "a three");
}

/// The attributions of the tracked changes of `client` with the text `text`.
fn made_by(client: &Client, text: &str) -> Vec<Option<Attribution>> {
    let mut changes = client.source().tracked_changes();
    changes.retain(|change| change.text == text);
    client.change_attributions(&changes)
}

/// A room of two people of the name Ada, the first with an account and the second a guest, who
/// each suggest a letter; the first comments on it.
fn two_of_one_name() -> Room {
    let mut room = Room::new(&reviewed(), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Ada", None);
    let change = replacing(room.client(0), (5, 5), "a");
    suggest(room.client(0), change);
    let comment = commenting(room.client(0), (5, 6), "Mine");
    edit(room.client(0), comment);
    room.sync();
    let change = replacing(room.client(1), (7, 7), "b");
    suggest(room.client(1), change);
    room.sync();
    room
}

#[test]
fn a_change_names_the_account_that_made_it_and_never_the_name_in_the_file() {
    let mut room = two_of_one_name();
    for mode in [MarkupMode::InlineMarkup, MarkupMode::NoMarkup] {
        for client in &mut room.clients {
            SourceHost::set_markup_mode(client, mode).unwrap();
            assert_eq!(made_by(client, "a"), [Some(Attribution::user(ADA))]);
            assert_eq!(made_by(client, "b"), [Some(Attribution::unverified())]);
        }
    }
}

#[test]
fn a_person_owns_what_their_account_made_and_not_what_carries_their_name() {
    let room = two_of_one_name();
    let owns = |client: &Client, text: &str| {
        let mut changes = client.source().tracked_changes();
        changes.retain(|change| change.text == text);
        assert_eq!(changes.len(), 1);
        client.made_changes(&changes)
    };
    let own = |text: &str| [0, 1].map(|index| owns(&room.clients[index], text));
    assert_eq!(own("a"), [true, false]);
    assert_eq!(own("b"), [false, true]);
    let wrote = [0, 1].map(|index| {
        let client = &room.clients[index];
        let threads = client.source().comment_threads();
        let mine = threads.iter().map(|thread| &thread.comment);
        mine.filter(|comment| client.wrote_comment(comment)).count()
    });
    assert_eq!(wrote, [1, 0]);
}

/// The text that the first comment of `client` marks.
pub(super) fn marked(client: &Client) -> String {
    let source = client.source();
    let on = source.comment_threads()[0].range.unwrap();
    assert_eq!(on.start.paragraph, on.end.paragraph);
    let text = source.text(on.start.paragraph).unwrap();
    text.text()[on.start.offset..on.end.offset].to_owned()
}

/// Checks after a sync that the first comment of both copies marks `text`.
fn check_marked(room: &mut Room, text: &str) {
    room.sync();
    room.check();
    assert_eq!([0, 1].map(|index| marked(&room.clients[index])), [text; 2]);
}

#[test]
fn an_undo_of_a_deletion_puts_the_comment_back_on_its_text_in_every_copy() {
    let mut room = room(&["one two three"]);
    let comment = commenting(room.client(0), (4, 7), "Which?");
    edit(room.client(0), comment);
    room.sync();
    // The other person deletes more than the commented word, and types elsewhere.
    let deletion = replacing(room.client(1), (2, 9), "");
    edit(room.client(1), deletion);
    check_marked(&mut room, "");
    type_at(room.client(0), 0, 0, "Zero. ");
    room.sync();
    for _ in 0..2 {
        SourceHost::undo(room.client(1)).unwrap();
        check_marked(&mut room, "two");
        SourceHost::redo(room.client(1)).unwrap();
        check_marked(&mut room, "");
    }
    SourceHost::undo(room.client(1)).unwrap();
    room.sync();
    // Text that goes into the word is part of it again.
    type_at(room.client(0), 0, "Zero. one tw".len(), "oo");
    check_marked(&mut room, "twooo");
}

#[test]
fn the_undos_of_a_word_deleted_letter_by_letter_put_the_comment_back() {
    for joined in [false, true] {
        let mut room = room(&["one two three"]);
        let comment = commenting(room.client(0), (4, 7), "Which?");
        edit(room.client(0), comment);
        for end in (5..=7).rev() {
            let letter = replacing(room.client(0), (end - 1, end), "");
            let mode = if joined && end < 7 {
                HistoryMode::Join
            } else {
                HistoryMode::New
            };
            SourceHost::apply(room.client(0), &[letter], None, mode).unwrap();
        }
        check_marked(&mut room, "");
        let steps: &[&str] = if joined {
            &["two"]
        } else {
            &["t", "tw", "two"]
        };
        for text in steps {
            SourceHost::undo(room.client(0)).unwrap();
            check_marked(&mut room, text);
        }
    }
}

#[test]
fn an_undo_of_a_replacement_puts_the_comment_back_on_the_first_words() {
    let mut room = room(&["one two three"]);
    let comment = commenting(room.client(0), (4, 7), "Which?");
    edit(room.client(0), comment);
    let replacement = replacing(room.client(0), (4, 7), "second");
    edit(room.client(0), replacement);
    room.sync();
    SourceHost::undo(room.client(0)).unwrap();
    check_marked(&mut room, "two");
}

/// The edit of `client` that makes characters `from` to `to` of its first paragraph bold.
fn bolding(client: &Client, (from, to): (usize, usize)) -> Edit {
    Edit::SetRunProperties {
        range: range(client, (0, from), (0, to)),
        properties: vec![RunProperty::Bold(Some(true))],
    }
}

/// The edit of `client` that sets `alignment` on its paragraphs `first` to `last`.
fn aligning(client: &Client, (first, last): (usize, usize), alignment: Alignment) -> Edit {
    Edit::SetParagraphProperties {
        range: range(client, (first, 0), (last, 1)),
        properties: vec![ParagraphProperty::Alignment(Some(alignment))],
    }
}

/// The attributions of the changes of formatting of `client`, by their kind.
fn formatted_by(client: &Client, kind: TrackedChangeKind) -> Vec<Option<Attribution>> {
    let mut changes = client.source().tracked_changes();
    changes.retain(|change| change.kind == kind);
    client.change_attributions(&changes)
}

/// Reviews the only change of the kind `kind` of `client`.
fn review_only(client: &mut Client, kind: TrackedChangeKind, accept: bool) {
    let mut changes = client.source().tracked_changes();
    changes.retain(|change| change.kind == kind);
    assert_eq!(changes.len(), 1);
    let (range, scope) = (changes[0].shown, Some(changes[0].scope()));
    let decision = if accept {
        Edit::AcceptRevisions { range, scope }
    } else {
        Edit::RejectRevisions { range, scope }
    };
    edit(client, decision);
}

#[test]
fn suggested_formatting_reaches_the_other_copy_with_the_account_that_made_it() {
    let mut room = room(&["one two", "three"]);
    let mut server = server(&room);
    let bold = bolding(room.client(0), (0, 3));
    suggest(room.client(0), bold);
    let update = sent(&mut room, 0);
    assert_eq!(claims(&mut server, &update), claim(ADA));
    server.apply_update(&update).unwrap();
    let center = aligning(room.client(1), (0, 1), Alignment::Center);
    suggest(room.client(1), center);
    let update = sent(&mut room, 1);
    let claimed = claims(&mut server, &update);
    assert!(claimed.contains(BO) && !claimed.contains(ADA), "{claimed}");
    server.apply_update(&update).unwrap();
    room.sync();
    room.check();
    for client in &room.clients {
        let ada = Some(Attribution::user(ADA));
        let bo = Some(Attribution::user(BO));
        assert_eq!(formatted_by(client, TrackedChangeKind::Formatting), [ada]);
        assert_eq!(
            formatted_by(client, TrackedChangeKind::ParagraphFormatting),
            [bo]
        );
    }
}

/// Ada suggests formatting of the kind `kind`, and Bo accepts (`accept`) or rejects it and then
/// undoes it: every copy follows, and the room finds no claim in what Bo sends.
fn check_format_decision(kind: TrackedChangeKind, accept: bool) {
    let mut room = room(&["one two", "three"]);
    let mut server = server(&room);
    let plain = dump(room.clients[1].source());
    let change = if kind == TrackedChangeKind::Formatting {
        bolding(room.client(0), (0, 3))
    } else {
        aligning(room.client(0), (0, 0), Alignment::End)
    };
    suggest(room.client(0), change);
    let update = sent(&mut room, 0);
    server.apply_update(&update).unwrap();
    let suggested = dump(room.clients[1].source());
    review_only(room.client(1), kind, accept);
    let update = sent(&mut room, 1);
    assert_eq!(claims(&mut server, &update), "[]");
    server.apply_update(&update).unwrap();
    room.check();
    assert_eq!(changes(&room.clients[0]), []);
    let left = dump(room.clients[0].source());
    assert_eq!(left == plain, !accept, "{left:?}");
    SourceHost::undo(room.client(1)).unwrap();
    let update = sent(&mut room, 1);
    assert_eq!(claims(&mut server, &update), "[]");
    room.check();
    assert_eq!(dump(room.clients[0].source()), suggested);
}

#[test]
fn an_accepted_format_reaches_every_copy_and_an_undo_takes_it_back() {
    check_format_decision(TrackedChangeKind::Formatting, true);
    check_format_decision(TrackedChangeKind::ParagraphFormatting, true);
}

#[test]
fn a_rejected_format_reaches_every_copy_and_an_undo_takes_it_back() {
    check_format_decision(TrackedChangeKind::Formatting, false);
    check_format_decision(TrackedChangeKind::ParagraphFormatting, false);
}

#[test]
fn formatting_suggested_by_two_people_at_once_gives_every_copy_one_change() {
    let mut room = room(&["one two"]);
    let bold = bolding(room.client(0), (0, 7));
    suggest(room.client(0), bold);
    let italic = Edit::SetRunProperties {
        range: range(room.client(1), (0, 0), (0, 7)),
        properties: vec![RunProperty::Italic(Some(true))],
    };
    suggest(room.client(1), italic);
    room.sync();
    room.check();
    let source = room.clients[0].source();
    let listed = source.tracked_changes();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(
        listed[0].formats,
        [FormatChange::Bold(true), FormatChange::Italic(true)]
    );
    review_only(room.client(0), TrackedChangeKind::Formatting, false);
    room.sync();
    room.check();
    let xml = String::from_utf8(room.clients[1].source().main().to_bytes()).unwrap();
    assert!(!xml.contains("<w:b/>") && !xml.contains("<w:i/>"), "{xml}");
}

#[test]
fn a_file_with_suggested_formatting_comes_in_again_as_it_went_out() {
    let mut room = room(&["one two", "three"]);
    let bold = bolding(room.client(0), (0, 3));
    suggest(room.client(0), bold);
    let center = aligning(room.client(0), (1, 1), Alignment::Center);
    suggest(room.client(0), center);
    room.sync();
    let files: Vec<Vec<u8>> = room
        .clients
        .iter()
        .map(|client| client.doc().export_docx().unwrap())
        .collect();
    assert_eq!(
        files[0], files[1],
        "the numbers of the changes are the same"
    );
    let again = Room::new(&files[0], &[1, 2]);
    let listed = |client: &Client| -> Vec<(TrackedChangeKind, String, Vec<FormatChange>)> {
        let changes = client.source().tracked_changes();
        let of = |change: TrackedChange| (change.kind, change.author, change.formats);
        changes.into_iter().map(of).collect()
    };
    assert_eq!(listed(&again.clients[1]), listed(&room.clients[0]));
    assert_eq!(listed(&again.clients[1]).len(), 2);
    assert_eq!(parts_naming(&files[0], ADA), [""; 0]);
}

#[test]
fn a_suggested_heading_and_a_suggested_list_reach_every_copy_with_their_definitions() {
    let mut room = room(&["one", "two"]);
    let plain = dump(room.clients[1].source());
    let heading = BuiltInStyle::Heading(4);
    let edits = [
        vec![
            Edit::AddStyle { style: heading },
            Edit::SetParagraphProperties {
                range: range(room.client(0), (0, 0), (0, 1)),
                properties: vec![ParagraphProperty::Style(heading.id())],
            },
        ],
        vec![Edit::NewList {
            range: range(room.client(0), (1, 0), (1, 1)),
            list: ListDefinition::numbers(),
        }],
    ];
    SourceHost::set_own_tracking(room.client(0), true);
    for edits in edits {
        SourceHost::apply(room.client(0), &edits, None, HistoryMode::New).unwrap();
    }
    SourceHost::set_own_tracking(room.client(0), false);
    room.sync();
    room.check();
    let formats: Vec<Vec<FormatChange>> = room.clients[1]
        .source()
        .tracked_changes()
        .into_iter()
        .map(|change| change.formats)
        .collect();
    assert_eq!(
        formats,
        [
            vec![FormatChange::Style(heading.id())],
            vec![FormatChange::List(true)],
        ]
    );
    let reject = Edit::ReviewAll {
        author: Some("Ada".to_owned()),
        accept: false,
    };
    edit(room.client(1), reject);
    room.sync();
    room.check();
    assert_eq!(dump(room.clients[0].source()), plain);
}

/// The keys of the comments and the replies of `source`, by their texts.
fn comment_keys(source: &SourceDocument) -> Vec<(String, String)> {
    let threads = source.comment_threads().into_iter();
    let mut found: Vec<(String, String)> = threads
        .flat_map(|thread| std::iter::once(thread.comment).chain(thread.replies))
        .map(|comment| (comment.text.clone(), comment.key()))
        .collect();
    found.sort();
    found
}

#[test]
fn a_comment_has_one_key_in_every_copy_and_in_every_save() {
    let mut room = Room::new(&reviewed(), &[1, 2]);
    sign_in(room.client(0), "Ada", Some(ADA));
    sign_in(room.client(1), "Bo", Some(BO));
    // Both comment at once, and then answer.
    for (copy, text) in [(0, "one"), (1, "other")] {
        let comment = commenting(&room.clients[copy], (0, 2), text);
        edit(room.client(copy), comment);
    }
    room.sync();
    let thread = room.clients[1].source().comment_threads();
    let on = thread.iter().find(|thread| thread.comment.text == "one");
    let reply = Edit::ReplyToComment {
        comment: on.unwrap().comment.id.clone(),
        text: "an answer".to_owned(),
        date: Some(DATE.to_owned()),
    };
    edit(room.client(1), reply);
    room.sync();
    room.check();
    let keys = comment_keys(room.clients[0].source());
    assert_eq!(comment_keys(room.clients[1].source()), keys);
    let mut unique: Vec<&String> = keys.iter().map(|(_, key)| key).collect();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "{keys:?}");
    // The file, a copy that joins, and a room that begins with the file.
    let docx = room.clients[0].doc().export_docx().unwrap();
    assert_eq!(comment_keys(&open_source(&docx).unwrap()), keys);
    let joined = join(&room.clients[0].doc().export_snapshot().unwrap(), 7);
    assert_eq!(comment_keys(joined.source()), keys);
    let again = Room::new(&docx, &[1, 2]);
    assert_eq!(comment_keys(again.clients[1].source()), keys);
    // An undo and a redo bring a comment back with its key.
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    room.sync();
    SourceHost::redo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(comment_keys(room.clients[1].source()), keys);
}

#[test]
fn two_comments_that_say_one_paragraph_id_get_two_in_every_copy() {
    let mut room = room(&["one two"]);
    // Two copies whose actors share a block of new IDs.
    for copy in [0, 1] {
        SourceHost::set_first_new_id(room.client(copy), Some(77));
        let comment = commenting(&room.clients[copy], (0, 2), ["one", "other"][copy]);
        edit(room.client(copy), comment);
    }
    room.sync();
    room.check();
    let keys = comment_keys(room.clients[0].source());
    assert_eq!(comment_keys(room.clients[1].source()), keys);
    assert_ne!(keys[0].1, keys[1].1);
    let docx = room.clients[1].doc().export_docx().unwrap();
    assert_eq!(comment_keys(&open_source(&docx).unwrap()), keys);
}
