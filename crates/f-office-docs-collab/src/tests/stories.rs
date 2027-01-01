//! Tests of the stories besides the body in a room: copies that write in one header, footer,
//! note or text box at the same time, that make and take away stories, and that open a shared
//! document of an earlier form together; the suggestions of a commenter there, the file of an
//! agent, and a shared position.

use f_office::transaction::{HeaderPages, SectionProperty};
use f_office_docx::testing::text_box;
use loro::{ExportMode, LoroDoc};

use super::review::{ADA, sign_in};
use super::*;
use crate::doc::write_base;

/// Types `text` at the end of `story` of `source`.
fn typed(source: &SourceDocument, story: StoryKey, text: &str) -> Edit {
    Edit::ReplaceText {
        range: EditRange::caret(source.story_range(story).unwrap().end),
        text: text.to_owned(),
    }
}

/// The document `docx` with a header, a footer, a footnote, an endnote and a text box in its
/// line, each with a text of its own.
pub(super) fn with_stories(docx: &[u8]) -> Vec<u8> {
    let mut source = open_source(docx).unwrap();
    let make = |source: &mut SourceDocument, edit: Edit, text: &str| {
        let made = source.apply(&[edit], None, HistoryMode::New).unwrap();
        let at = made.selection.unwrap().end;
        replace(source, EditRange::caret(at), text);
    };
    let pages = HeaderPages::Default;
    let start = |source: &SourceDocument| source.start().unwrap();
    let last = |source: &SourceDocument| {
        let last = *body_paragraphs(source).last().unwrap();
        typing(source, last, usize::MAX)
    };
    let edit = Edit::InsertHeader {
        at: start(&source),
        pages,
    };
    make(&mut source, edit, "The header");
    let edit = Edit::InsertFooter {
        at: start(&source),
        pages,
    };
    make(&mut source, edit, "The footer");
    let edit = Edit::InsertFootnote { at: last(&source) };
    make(&mut source, edit, "A note.");
    let edit = Edit::InsertEndnote { at: last(&source) };
    make(&mut source, edit, "The end.");
    let edit = Edit::InsertObject {
        files: Vec::new(),
        at: last(&source),
        xml: text_box("Boxed"),
    };
    source.apply(&[edit], None, HistoryMode::New).unwrap();
    source.write_package(docx, &Limits::default()).unwrap()
}

/// The file of the tests.
fn file() -> Vec<u8> {
    with_stories(&document(&["first", "second", "third"], None))
}

/// The text of `story`.
fn text_of(source: &SourceDocument, story: StoryKey) -> String {
    source.plain_text(source.story_range(story))
}

/// The texts of the stories of `source` besides its body, in one order.
fn stories_of(source: &SourceDocument) -> Vec<String> {
    stories_in_order(source)
        .into_iter()
        .skip(1)
        .map(|story| text_of(source, story))
        .collect()
}

/// Types `text` at the end of the story `index` of copy `copy`.
fn type_in(room: &mut Room, copy: usize, index: usize, text: &str) {
    let client = room.client(copy);
    let story = stories_in_order(client.source())[index];
    let typing = typed(client.source(), story, text);
    edit(client, typing);
}

#[test]
fn copies_write_in_every_story_at_once() {
    let mut room = Room::new(&file(), &[1, 2, 3]);
    let before = [
        "The header",
        "The footer",
        "\u{fffc} A note.",
        "\u{fffc} The end.",
        "Boxed",
    ];
    assert_eq!(stories_of(room.clients[0].source()), before);
    for index in 1..=before.len() {
        for copy in 0..3 {
            type_in(&mut room, copy, index, &format!(" by {copy}"));
        }
    }
    room.sync();
    room.check();
    let after = stories_of(room.clients[2].source());
    let holds_all = |(text, before): (&String, &str)| {
        let once = |copy| text.matches(&format!(" by {copy}")).count() == 1;
        text.starts_with(before) && (0..3).all(once)
    };
    assert!(after.iter().zip(before).all(holds_all), "{after:?}");
    // The body did not change, and an undo takes back the copy's own words alone.
    assert_eq!(texts(room.clients[0].source()).len(), 3);
    for _ in 0..before.len() {
        SourceHost::undo(room.client(1)).unwrap().unwrap();
    }
    room.sync();
    room.check();
    let after = stories_of(room.clients[0].source());
    let holds_two = |text: &String| !text.contains(" by 1") && text.contains(" by 2");
    assert!(after.iter().all(holds_two), "{after:?}");
}

/// Two copies that split, format and delete in one footnote end with one note.
#[test]
fn copies_edit_the_paragraphs_of_one_note() {
    let mut room = Room::new(&file(), &[1, 2]);
    let note = |source: &SourceDocument| stories_in_order(source)[3];
    let client = room.client(0);
    let range = client.source().story_range(note(client.source())).unwrap();
    edit(client, Edit::SplitParagraph { at: range.end });
    type_in(&mut room, 0, 3, "Second paragraph");
    let client = room.client(1);
    let first = client
        .source()
        .story_start(note(client.source()))
        .unwrap()
        .paragraph;
    let word = EditRange::new(
        position_on(client.source(), first, 2, Affinity::After),
        position_on(client.source(), first, 4, Affinity::Before),
    );
    edit(
        client,
        Edit::SetRunProperties {
            range: word,
            properties: vec![RunProperty::Bold(Some(true))],
        },
    );
    room.sync();
    room.check();
    assert_eq!(
        text_of(room.clients[1].source(), note(room.clients[1].source())),
        "\u{fffc} A note.\nSecond paragraph"
    );
}

/// New notes of two copies at the same time are two notes, and each goes with its reference and
/// comes back with it.
#[test]
fn new_notes_go_and_come_back_with_their_references() {
    let mut room = Room::new(&document(&["one two", "three"], None), &[1, 2]);
    for (copy, at) in [(0, 3), (1, 7)] {
        let client = room.client(copy);
        let at = range(client, (0, at), (0, at)).start;
        edit(client, Edit::InsertFootnote { at });
        type_in(&mut room, copy, 1, &format!("Note of {copy}"));
    }
    room.sync();
    room.check();
    let both = ["\u{fffc} Note of 0", "\u{fffc} Note of 1"];
    assert_eq!(stories_of(room.clients[0].source()), both);
    type_in(&mut room, 0, 2, " and 0");
    room.sync();
    // Copy 1 cuts the text with both references.
    delete(room.client(1), (0, 0), (0, 9));
    room.sync();
    room.check();
    assert_eq!(stories_of(room.clients[0].source()), [""; 0]);
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(
        stories_of(room.clients[0].source()),
        ["\u{fffc} Note of 0", "\u{fffc} Note of 1 and 0"]
    );
}

/// Two copies that bring one note back at the same time, each by the undo of its own cut, may
/// leave its reference in the text twice. Both notes then show one text, whichever of them a
/// person writes in, and one of them keeps following it when the other goes.
#[test]
fn a_note_that_stands_twice_shows_one_text() {
    let mut room = Room::new(&document(&["one two"], None), &[1, 2]);
    let client = room.client(0);
    let at = range(client, (0, 3), (0, 3)).start;
    edit(client, Edit::InsertFootnote { at });
    type_in(&mut room, 0, 1, "Note");
    room.sync();
    // The file of an agent holds the reference at another place, twice over.
    let doc = room.clients[0].doc();
    let text = doc.loro().get_text(crate::store::BODY);
    let marks = text.to_delta().into_iter().find_map(|item| match item {
        loro::TextDelta::Insert {
            insert,
            attributes: Some(marks),
        } if insert == "\u{fffc}" => Some(marks),
        _ => None,
    });
    let other = LoroDoc::new();
    crate::store::configure(&other);
    other.import(&doc.export_snapshot().unwrap()).unwrap();
    let body = other.get_text(crate::store::BODY);
    body.insert(0, "\u{fffc}").unwrap();
    for (key, value) in marks.unwrap() {
        body.mark(0..1, &key, value).unwrap();
    }
    other.commit();
    let update = other.export(ExportMode::all_updates()).unwrap();
    for copy in 0..2 {
        room.deliver(copy, std::slice::from_ref(&update));
    }
    room.check();
    let both = |text: &str| [format!("\u{fffc} {text}"), format!("\u{fffc} {text}")];
    assert_eq!(stories_of(room.clients[1].source()), both("Note"));
    for index in 1..=2 {
        type_in(&mut room, 0, index, "!");
        let here = stories_of(room.clients[0].source());
        assert_eq!(here[0], here[1]);
        room.sync();
        room.check();
    }
    assert_eq!(stories_of(room.clients[1].source()), both("Note!!"));
    delete(room.client(1), (0, 0), (0, 1));
    type_in(&mut room, 0, 2, "?");
    room.sync();
    room.check();
    assert_eq!(stories_of(room.clients[0].source()).len(), 1);
}

/// Two copies that give one section a header at the same time write in one header, which stays
/// after the undo of one and goes with the undo of both.
#[test]
fn two_copies_make_one_header() {
    let mut room = Room::new(&document(&["one", "two"], None), &[1, 2]);
    for copy in 0..2 {
        let client = room.client(copy);
        let at = client.source().start().unwrap();
        let pages = HeaderPages::Default;
        edit(client, Edit::InsertHeader { at, pages });
        type_in(&mut room, copy, 1, &format!("by {copy}"));
    }
    room.sync();
    room.check();
    let headers = stories_of(room.clients[0].source());
    assert_eq!(headers.len(), 1);
    assert!(headers[0].contains("by 0") && headers[0].contains("by 1"));
    for copy in 0..2 {
        while SourceHost::undo(room.client(copy)).unwrap().is_some() {}
        room.sync();
        room.check();
        let left = stories_of(room.clients[0].source()).len();
        assert_eq!(left, 1 - copy);
    }
    let left = stories_of(room.clients[1].source());
    let state = shared_state(room.clients[1].doc());
    assert!(left.is_empty(), "{left:?} {:?}", state.get("margins"));
}

/// A copy that takes a header that another made follows its text and its removal.
#[test]
fn a_copy_follows_the_header_that_another_made() {
    let mut room = Room::new(&document(&["one", "two"], None), &[1, 2, 3]);
    for copy in 0..2 {
        let client = room.client(copy);
        let at = client.source().start().unwrap();
        let pages = HeaderPages::First;
        edit(client, Edit::InsertHeader { at, pages });
        room.sync();
        room.check();
        type_in(&mut room, copy, 1, "Head");
        room.sync();
        room.check();
    }
    assert_eq!(stories_of(room.clients[2].source()), ["HeadHead"]);
    let client = room.client(2);
    let at = client.source().start().unwrap();
    let pages = HeaderPages::First;
    edit(client, Edit::RemoveHeader { at, pages });
    room.sync();
    room.check();
    assert_eq!(stories_of(room.clients[0].source()), [""; 0]);
}

/// The start of the last paragraph of the body of `client`.
fn last(client: &Client) -> EditPosition {
    let paragraph = *client.source().paragraphs().last().unwrap();
    EditPosition::new(paragraph, 0, Affinity::After)
}

/// The page setup of the last section, which stands in no paragraph, and the removal of the
/// header that the file came with reach the other copy, and their undo takes them back.
#[test]
fn copies_share_the_last_section() {
    let mut room = Room::new(&file(), &[1, 2]);
    let before = dump(room.clients[1].source());
    let client = room.client(0);
    let range = EditRange::caret(last(client));
    let properties = vec![SectionProperty::Columns {
        count: 2,
        space: 360,
    }];
    edit(client, Edit::SetSectionProperties { range, properties });
    room.sync();
    room.check();
    let setup = |client: &Client| client.source().page_setup(last(client));
    assert_eq!(setup(&room.clients[1]).columns, 2);
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(dump(room.clients[1].source()), before);
    SourceHost::redo(room.client(0)).unwrap().unwrap();
    room.sync();
    room.check();
    let after = dump(room.clients[1].source());
    let client = room.client(1);
    let (at, pages) = (last(client), HeaderPages::Default);
    edit(client, Edit::RemoveHeader { at, pages });
    room.sync();
    room.check();
    assert_eq!(stories_of(room.clients[0].source()).len(), 4);
    SourceHost::undo(room.client(1)).unwrap().unwrap();
    room.sync();
    room.check();
    assert_eq!(dump(room.clients[0].source()), after);
}

/// The edit that types `text` at `at`.
fn written(at: EditPosition, text: &str) -> Edit {
    let (range, text) = (EditRange::caret(at), text.to_owned());
    Edit::ReplaceText { range, text }
}

/// The start of the header that the last section of `client` shows.
fn shown_header(client: &Client) -> Option<EditPosition> {
    let source = client.source();
    source.shown_margin(last(client), HeaderPages::Default, true)
}

/// Checks that each copy of `room` shows the header of the text `text`, or none.
fn check_header(room: &mut Room, text: Option<&str>) {
    room.sync();
    room.check();
    for client in &room.clients {
        let shown = shown_header(client).map(|start| {
            let map = client.source().text(start.paragraph).unwrap();
            map.text().to_owned()
        });
        assert_eq!(shown.as_deref(), text);
    }
}

/// A room whose second copy gave the section the header `new` while the first brought the
/// header of the file back, which it had removed.
fn with_two_headers() -> Room {
    let mut room = Room::new(&file(), &[1, 2, 3]);
    let pages = HeaderPages::Default;
    let client = room.client(0);
    let at = last(client);
    edit(client, Edit::RemoveHeader { at, pages });
    check_header(&mut room, None);
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    let client = room.client(1);
    let at = last(client);
    edit(client, Edit::InsertHeader { at, pages });
    let start = shown_header(client).unwrap();
    edit(client, written(start, "new"));
    room
}

/// A section keeps one header when a copy gives it a new one while another brings the file's
/// header back: every copy shows the file's, whatever came to it first. An edit of the body
/// leaves the new one's entry as it is, so that a redo that takes the file's away again shows
/// the new one.
#[test]
fn the_header_of_the_file_stands_before_a_new_one_when_it_comes_back() {
    let whole = stories_of(Room::new(&file(), &[1]).clients[0].source());
    let mut room = with_two_headers();
    check_header(&mut room, Some("The header"));
    assert_eq!(stories_of(room.clients[1].source()), whole);
    for copy in 1..3 {
        let client = room.client(copy);
        let at = client.source().start().unwrap();
        edit(client, written(at, "x"));
        check_header(&mut room, Some("The header"));
    }
    SourceHost::redo(room.client(0)).unwrap().unwrap();
    check_header(&mut room, Some("new"));
    SourceHost::undo(room.client(0)).unwrap().unwrap();
    check_header(&mut room, Some("The header"));
}

/// A person who removes the header of such a section removes both.
#[test]
fn the_removal_of_a_header_takes_the_one_behind_it_too() {
    let mut room = with_two_headers();
    check_header(&mut room, Some("The header"));
    let client = room.client(2);
    let (at, pages) = (last(client), HeaderPages::Default);
    edit(client, Edit::RemoveHeader { at, pages });
    check_header(&mut room, None);
}

/// A header that another copy made stays the same one through a change of the page setup, with
/// the caret in it.
#[test]
fn a_new_header_stays_through_a_page_setup() {
    let mut room = Room::new(&file(), &[1, 2]);

    let client = room.client(1);
    let (at, pages) = (last(client), HeaderPages::First);
    edit(client, Edit::InsertHeader { at, pages });
    room.sync();
    let header = |client: &Client| client.source().shown_margin(last(client), pages, true);
    let held = header(&room.clients[1]).unwrap();
    let client = room.client(0);
    let range = EditRange::caret(last(client));
    let properties = vec![SectionProperty::Columns {
        count: 3,
        space: 360,
    }];
    edit(client, Edit::SetSectionProperties { range, properties });
    room.sync();
    room.check();
    assert_eq!(header(&room.clients[1]), Some(held));
}

/// A copy that turns off Different First Page, or Different Odd & Even, where another copy gave
/// those pages a header, turns it off in every copy, and the header stays named; turned on again,
/// every copy shows that header again.
#[test]
fn a_switch_of_the_first_or_the_even_pages_reaches_every_copy() {
    for pages in [HeaderPages::First, HeaderPages::Even] {
        let mut room = Room::new(&document(&["one", "two"], None), &[1, 2]);
        let client = room.client(0);
        let at = last(client);
        edit(client, Edit::InsertHeader { at, pages });
        room.sync();
        room.check();
        let switch = |on: bool, client: &Client| {
            if pages == HeaderPages::First {
                Edit::SetOwnFirstPage {
                    at: last(client),
                    on,
                }
            } else {
                Edit::SetEvenAndOddHeaders { on }
            }
        };
        let shown = |client: &Client| client.source().shown_margin(last(client), pages, true);
        for on in [false, true, false] {
            let client = room.client(1);
            let made = switch(on, client);
            edit(client, made);
            room.sync();
            room.check();
            for (copy, client) in room.clients.iter().enumerate().take(2) {
                let source = client.source();
                assert_eq!(shown(client).is_some(), on, "{pages:?} {on} {copy}");
                assert!(
                    source
                        .section_margins()
                        .iter()
                        .any(|margin| margin.pages == pages)
                );
            }
        }
        // A copy that comes later takes the switch as it stands.
        let state = room.clients[0].doc().export_snapshot().unwrap();
        let joined = join(&state, 3);
        assert_eq!(dump(joined.source()), dump(room.clients[0].source()));
        assert_eq!(shown(&joined), None, "{pages:?}");
    }
}

/// A new text box comes to the other copies with its text, which they then edit.
#[test]
fn a_new_text_box_comes_with_its_text() {
    let mut room = Room::new(&document(&["one"], None), &[1, 2]);
    let client = room.client(0);
    let at = range(client, (0, 3), (0, 3)).start;
    let xml = text_box("New box");
    edit(
        client,
        Edit::InsertObject {
            at,
            xml,
            files: Vec::new(),
        },
    );
    room.sync();
    room.check();
    type_in(&mut room, 0, 1, " a");
    type_in(&mut room, 1, 1, " b");
    room.sync();
    room.check();
    let text = &stories_of(room.clients[0].source())[0];
    assert!(text.starts_with("New box") && text.contains(" a") && text.contains(" b"));
}

/// A shared document of the second form, which knows no story but the body, as the versions
/// before this one wrote it.
fn second_form(docx: &[u8]) -> Vec<u8> {
    let doc = LoroDoc::new();
    write_base(&doc, &open_source(docx).unwrap(), docx).unwrap();
    doc.export(ExportMode::Snapshot).unwrap()
}

/// Copies that open a shared document of an earlier form each make its stories themselves, and
/// have one of each.
#[test]
fn copies_of_an_earlier_form_make_the_same_stories() {
    let state = second_form(&file());
    let mut room = Room {
        files: Vec::new(),
        clients: vec![join(&state, 1), join(&state, 2)],
    };
    assert_eq!(
        shared_state(room.clients[0].doc()),
        shared_state(room.clients[1].doc())
    );
    for index in 1..=5 {
        type_in(&mut room, 0, index, " a");
        type_in(&mut room, 1, index, " b");
    }
    type_at(room.client(0), 0, 0, "x");
    room.sync();
    room.check();
    for text in stories_of(room.clients[0].source()) {
        assert_eq!(
            (text.matches(" a").count(), text.matches(" b").count()),
            (1, 1),
            "{text}"
        );
        assert!(text.len() < 30, "{text}");
    }
    let state = room.clients[0].doc().export_snapshot().unwrap();
    let joined = join(&state, 3);
    assert_eq!(dump(joined.source()), dump(room.clients[0].source()));
}

/// A commenter suggests in every story, and the room takes that and refuses more.
#[test]
fn a_commenter_suggests_in_every_story() {
    let mut room = Room::new(&file(), &[1, 2]);
    let state = room.clients[0].doc().export_snapshot().unwrap();
    let mut server = CollabDoc::load(&state).unwrap();
    SourceHost::set_commenting(room.client(1), true);
    let who = Attribution::user(ADA);
    sign_in(room.client(1), "Ada", Some(ADA));
    for index in 1..=5 {
        let client = room.client(1);
        SourceHost::set_own_tracking(client, true);
        let story = stories_in_order(client.source())[index];
        let whole = client.source().story_range(story).unwrap();
        let typing = typed(client.source(), story, " maybe");
        let bold = Edit::SetRunProperties {
            range: EditRange::new(
                EditPosition::new(whole.end.paragraph, whole.end.offset - 2, Affinity::After),
                whole.end,
            ),
            properties: vec![RunProperty::Bold(Some(true))],
        };
        for suggestion in [typing, bold] {
            edit(room.client(1), suggestion);
            for update in room.take(1) {
                assert_eq!(server.check_commenter_update(&update, &who), Ok(Some(true)));
                server.apply_update(&update).unwrap();
                room.deliver(0, &[update]);
            }
        }
        let source = room.clients[0].source();
        let changes = source.tracked_changes_in(stories_in_order(source)[index]);
        assert_eq!(changes.len(), 2, "story {index}: {changes:?}");
        let named = room.clients[0].change_attributions(&changes);
        assert_eq!(named, [Some(who.clone()), Some(who.clone())]);
    }
    room.check();
}

/// What an editor writes in a story directly is no suggestion of a commenter, and neither is a
/// new story nor a page setup.
#[test]
fn a_direct_edit_of_a_story_and_a_new_story_do_not_pass() {
    let mut room = Room::new(&file(), &[1]);
    let state = room.clients[0].doc().export_snapshot().unwrap();
    let mut server = CollabDoc::load(&state).unwrap();
    let client = &room.clients[0];
    let mut edits: Vec<Edit> = (1..=5)
        .map(|index| {
            typed(
                client.source(),
                stories_in_order(client.source())[index],
                "!",
            )
        })
        .collect();
    let at = last(client);
    edits.push(Edit::InsertHeader {
        at,
        pages: HeaderPages::First,
    });
    edits.push(Edit::InsertFootnote { at });
    edits.push(Edit::SetSectionProperties {
        range: EditRange::caret(at),
        properties: vec![SectionProperty::Columns {
            count: 2,
            space: 360,
        }],
    });
    for one in edits {
        edit(room.client(0), one);
        for update in room.take(0) {
            let verdict = server.check_commenter_update(&update, &Attribution::user(ADA));
            assert_eq!(verdict, Ok(Some(false)));
            server.apply_update(&update).unwrap();
        }
    }
}

/// The file of an agent brings its changes of every story, beside what a person wrote there
/// since.
#[test]
fn an_agent_edits_every_story() {
    let mut room = Room::new(&file(), &[1, 2]);
    let version = room.clients[0].doc().export_version();
    let docx = room.clients[0].doc().export_docx().unwrap();
    let mut source = open_source(&docx).unwrap();
    for index in 1..=5 {
        let story = stories_in_order(&source)[index];
        let edit = typed(&source, story, " agent");
        source.apply(&[edit], None, HistoryMode::New).unwrap();
    }
    let at = source.start().unwrap();
    let made = source
        .apply(&[Edit::InsertFootnote { at }], None, HistoryMode::New)
        .unwrap();
    let at = EditRange::caret(made.selection.unwrap().end);
    replace(&mut source, at, "New note");
    let file = source.write_package(&docx, &Limits::default()).unwrap();
    for index in 1..=5 {
        type_in(&mut room, 1, index, " person");
    }
    room.client(0)
        .merge_agent_docx(&version, &file, &agent())
        .unwrap();
    room.sync();
    room.check();
    let stories = stories_of(room.clients[1].source());
    assert_eq!(stories.len(), 6);
    assert_eq!(
        stories
            .iter()
            .filter(|text| text.ends_with("New note"))
            .count(),
        1
    );
    let both = |text: &&String| text.contains(" agent") && text.contains(" person");
    assert_eq!(stories.iter().filter(both).count(), 5, "{stories:?}");
}

/// The caret of a person in a story shows at its text in another copy, whatever comes before
/// it.
#[test]
fn a_caret_in_a_story_is_a_shared_position() {
    let mut room = Room::new(&file(), &[1, 2]);
    for index in 1..=5 {
        let source = room.clients[0].source();
        let story = stories_in_order(source)[index];
        let end = source.story_range(story).unwrap().end;
        let shared = room.clients[0].encode_position(end).unwrap();
        let client = room.client(1);
        let story = stories_in_order(client.source())[index];
        let start = client.source().story_start(story).unwrap();
        edit(
            client,
            Edit::ReplaceText {
                range: EditRange::caret(start),
                text: "before ".to_owned(),
            },
        );
        let source = room.clients[1].source();
        let found = room.clients[1].resolve_position(&shared).unwrap().unwrap();
        assert_eq!(source.story_of(found.paragraph), Some(story));
        assert_eq!(found.offset, source.story_range(story).unwrap().end.offset);
    }
    room.sync();
    room.check();
}
