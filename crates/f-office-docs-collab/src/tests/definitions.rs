//! Tests of the definitions of the styles part and the numbering part and of Word's switch of
//! Track Changes in a room: the styles and the list that three copies add at once reach every
//! copy and the file; an undo takes a new style off its paragraph and keeps its definition, and
//! a redo puts it on again; two copies apart that each add a list keep two lists of their own
//! IDs, also after an undo of one; a definition of the first version that a copy removes goes
//! from every copy and the file; the switch that one copy turns on
//! tracks the edits of every copy; an agent's file brings its new style and its switch, which
//! the undo of its batch keeps, also for a batch that changed nothing else; and the
//! form of the shared document rises to the third with the first definition, from the second
//! and from the first, which keeps its tracked changes out.

use f_office::Limits;
use f_office::transaction::{
    Affinity, BuiltInStyle, DefinitionKey, Edit, EditPosition, EditRange, HistoryMode,
    LevelDefinition, ListDefinition, ParagraphProperty,
};
use f_office_docs::editor::SourceHost;

use super::review::{FIRST_FORM, FIRST_FORM_REVIEWED, form, reviewed, room_of, sign_in};
use super::{
    Client, Room, agent, body_paragraphs, definitions_of, document, dump, edit, join, range, texts,
    type_at,
};
use crate::CollabError;
use crate::doc::open_source;

/// The key of the style `id`.
fn style(id: &str) -> DefinitionKey {
    DefinitionKey::Style(id.to_owned())
}

/// Whether the source of `client` defines `key`.
fn defines(client: &Client, key: &DefinitionKey) -> bool {
    let markup = client.source().definition_markup();
    markup.iter().any(|(held, _)| held == key)
}

/// The edits that give paragraph `paragraph` of `client` the built-in style `style` of the ID
/// `id`, which the first adds to the styles part.
fn styling(client: &Client, paragraph: usize, style: BuiltInStyle, id: &str) -> [Edit; 2] {
    let at = range(client, (paragraph, 0), (paragraph, 0));
    [
        Edit::AddStyle { style },
        Edit::SetParagraphProperties {
            range: at,
            properties: vec![ParagraphProperty::Style(Some(id.to_owned()))],
        },
    ]
}

/// Gives paragraph `paragraph` of `client` the built-in style `style` of the ID `id`.
fn styled(client: &mut Client, paragraph: usize, style: BuiltInStyle, id: &str) {
    let edits = styling(client, paragraph, style, id);
    SourceHost::apply(client, &edits, None, HistoryMode::New).unwrap();
}

/// Makes paragraph `paragraph` of `client` the item of a new bulleted list.
fn listed(client: &mut Client, paragraph: usize) {
    let at = range(client, (paragraph, 0), (paragraph, 0));
    let list = ListDefinition::new(vec![LevelDefinition::new("bullet", "o", 1, (720, 360))]);
    edit(client, Edit::NewList { range: at, list });
}

/// Whether the shared document of every copy of `room` names the form `number`.
fn all_of_form(room: &Room, number: i64) -> bool {
    let named = format!("I64({number})");
    room.clients
        .iter()
        .all(|client| form(client).contains(&named))
}

#[test]
fn the_styles_and_the_list_that_three_copies_add_at_once_reach_every_copy_and_the_file() {
    let mut room = Room::new(&document(&["one", "two", "three"], None), &[1, 2, 3]);
    assert!(!defines(&room.clients[0], &style("Heading4")));
    styled(room.client(0), 0, BuiltInStyle::Heading(4), "Heading4");
    styled(room.client(1), 2, BuiltInStyle::Heading(5), "Heading5");
    listed(room.client(2), 1);
    room.sync();
    room.check();
    for client in &room.clients {
        assert!(defines(client, &style("Heading4")) && defines(client, &style("Heading5")));
    }
    let exported = open_source(&room.clients[1].doc().export_docx().unwrap()).unwrap();
    let lists = exported.definition_markup();
    assert!(
        lists
            .iter()
            .any(|(key, _)| matches!(key, DefinitionKey::List(_)))
    );
    assert!(all_of_form(&room, 5));
    assert_eq!(texts(room.clients[2].source()), ["one", "two", "three"]);
}

/// Whether a paragraph of the source of `client` names the style `id`.
fn names_style(client: &Client, id: &str) -> bool {
    dump(client.source()).contains(&format!(r#"w:pStyle w:val=\"{id}\""#))
}

/// The IDs of the lists that the source of `client` defines.
fn lists_of(client: &Client) -> Vec<String> {
    let markup = client.source().definition_markup();
    markup
        .into_iter()
        .filter_map(|(key, _)| match key {
            DefinitionKey::List(id) => Some(id),
            _ => None,
        })
        .collect()
}

#[test]
fn an_undo_takes_a_new_style_off_its_paragraph_on_every_copy_and_keeps_its_definition() {
    let mut room = Room::new(&document(&["one", "two"], None), &[1, 2]);
    styled(room.client(0), 1, BuiltInStyle::Heading(6), "Heading6");
    room.sync();
    assert!(
        defines(&room.clients[1], &style("Heading6")) && names_style(&room.clients[1], "Heading6")
    );
    SourceHost::undo(room.client(0)).unwrap();
    room.sync();
    room.check();
    assert!(!names_style(&room.clients[1], "Heading6"));
    // Another copy's paragraph may name the style since, so that it stays defined.
    assert!(defines(&room.clients[1], &style("Heading6")));
    SourceHost::redo(room.client(0)).unwrap();
    room.sync();
    room.check();
    assert!(names_style(&room.clients[1], "Heading6"));
}

#[test]
fn two_copies_apart_that_each_add_a_list_keep_two_lists_whatever_one_undoes() {
    let mut room = Room::new(&document(&["one", "two", "three"], None), &[1, 2]);
    let before = lists_of(&room.clients[0]);
    listed(room.client(0), 0);
    let at = range(&room.clients[1], (2, 0), (2, 0));
    let list = ListDefinition::new(vec![LevelDefinition::new("decimal", "%1.", 1, (720, 360))]);
    edit(room.client(1), Edit::NewList { range: at, list });
    let own = |client: &Client| {
        let mut lists = lists_of(client);
        lists.retain(|id| !before.contains(id));
        lists
    };
    let (first, second) = (own(&room.clients[0]), own(&room.clients[1]));
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_ne!(first, second, "each copy takes a list ID of its own");
    room.sync();
    room.check();
    assert_eq!(own(&room.clients[0]).len(), 2);
    SourceHost::undo(room.client(1)).unwrap();
    room.sync();
    room.check();
    let shown = dump(room.clients[1].source());
    assert!(
        shown.contains(&format!(r#"w:numId w:val=\"{}\""#, first[0])),
        "{shown}"
    );
    assert!(
        !shown.contains(&format!(r#"w:numId w:val=\"{}\""#, second[0])),
        "{shown}"
    );
}

#[test]
fn a_definition_of_the_first_version_that_a_copy_removes_goes_from_every_copy_and_the_file() {
    let mut room = Room::new(&document(&["one"], None), &[1, 2]);
    let (key, _) = room.clients[0].source().definition_markup().pop().unwrap();
    edit(
        room.client(0),
        Edit::SetDefinition {
            key: key.clone(),
            xml: None,
        },
    );
    room.sync();
    room.check();
    assert!(!defines(&room.clients[1], &key));
    let exported = open_source(&room.clients[0].doc().export_docx().unwrap()).unwrap();
    let markup = exported.definition_markup();
    assert!(markup.iter().all(|(held, _)| *held != key));
}

#[test]
fn the_switch_that_one_copy_turns_on_tracks_the_edits_of_every_copy() {
    let mut room = Room::new(&document(&["one two"], None), &[1, 2]);
    sign_in(room.client(0), "Ada", Some("user-ada-1"));
    sign_in(room.client(1), "Bo", Some("user-bo-2"));
    edit(room.client(0), Edit::SetTrackRevisions { on: true });
    room.sync();
    assert!(room.clients[1].source().tracks_revisions());
    type_at(room.client(1), 0, 0, "new ");
    room.sync();
    room.check();
    let changes = room.clients[0].source().tracked_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].author, "Bo");
    let docx = room.clients[0].doc().export_docx().unwrap();
    assert!(open_source(&docx).unwrap().tracks_revisions());
    edit(room.client(1), Edit::SetTrackRevisions { on: false });
    room.sync();
    room.check();
    assert!(!room.clients[0].source().tracks_revisions());
    assert!(all_of_form(&room, 5));
}

#[test]
fn the_file_of_an_agent_brings_its_new_style_and_its_switch() {
    let mut room = Room::new(&document(&["one", "two"], None), &[1, 2]);
    let version = room.clients[0].doc().export_version();
    let file = room.clients[0].doc().export_docx().unwrap();
    let mut source = open_source(&file).unwrap();
    let paragraph = body_paragraphs(&source)[1];
    let at = EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After));
    let edits = [
        Edit::AddStyle {
            style: BuiltInStyle::Heading(6),
        },
        Edit::SetParagraphProperties {
            range: at,
            properties: vec![ParagraphProperty::Style(Some("Heading6".to_owned()))],
        },
        Edit::SetTrackRevisions { on: true },
    ];
    source.apply(&edits, None, HistoryMode::New).unwrap();
    let file = source.write_package(&file, &Limits::default()).unwrap();
    let (batch, _) = room
        .client(0)
        .merge_agent_docx(&version, &file, &agent())
        .unwrap();
    room.sync();
    room.check();
    assert!(defines(&room.clients[1], &style("Heading6")));
    assert!(names_style(&room.clients[1], "Heading6"));
    assert!(room.clients[1].source().tracks_revisions());
    // The undo of the batch takes the style off the paragraph and keeps its definition and
    // the switch, which another copy may use since.
    room.client(0).undo_agent_batch(&batch.id).unwrap();
    room.sync();
    room.check();
    assert!(!names_style(&room.clients[1], "Heading6"));
    assert!(defines(&room.clients[1], &style("Heading6")));
    assert!(room.clients[1].source().tracks_revisions());
}

#[test]
fn the_undo_of_an_agents_file_that_changed_only_the_switch_changes_nothing() {
    let mut room = Room::new(&document(&["one"], None), &[1, 2]);
    let version = room.clients[0].doc().export_version();
    let file = room.clients[0].doc().export_docx().unwrap();
    let mut source = open_source(&file).unwrap();
    let switch = [Edit::SetTrackRevisions { on: true }];
    source.apply(&switch, None, HistoryMode::New).unwrap();
    let file = source.write_package(&file, &Limits::default()).unwrap();
    let (batch, _) = room
        .client(0)
        .merge_agent_docx(&version, &file, &agent())
        .unwrap();
    assert!(batch.id.counters.is_empty(), "{:?}", batch.id);
    room.client(0).undo_agent_batch(&batch.id).unwrap();
    room.sync();
    room.check();
    assert!(room.clients[1].source().tracks_revisions());
    assert_eq!(texts(room.clients[1].source()), ["one"]);
}

#[test]
fn a_shared_document_of_the_second_form_with_changes_and_comments_takes_definitions() {
    let mut room = Room::new(&reviewed(), &[1, 2]);
    sign_in(room.client(0), "Ada", Some("user-ada-1"));
    sign_in(room.client(1), "Bo", Some("user-bo-2"));
    let changes = room.clients[0].source().tracked_changes().len();
    let snapshot = room.clients[0].doc().export_snapshot().unwrap();
    let mut room = Room {
        files: Vec::new(),
        clients: vec![join(&snapshot, 3), join(&snapshot, 4)],
    };
    assert!(all_of_form(&room, 5));
    styled(room.client(0), 1, BuiltInStyle::Heading(6), "Heading6");
    room.sync();
    room.check();
    assert!(all_of_form(&room, 5));
    assert_eq!(room.clients[1].source().tracked_changes().len(), changes);
    assert_eq!(room.clients[1].source().comment_threads().len(), 1);
    let later = join(&room.clients[1].doc().export_snapshot().unwrap(), 5);
    assert!(defines(&later, &style("Heading6")));
}

#[test]
fn a_shared_document_of_the_first_form_takes_definitions() {
    let mut room = room_of(FIRST_FORM);
    styled(room.client(0), 0, BuiltInStyle::Heading(6), "Heading6");
    room.sync();
    room.check();
    assert!(all_of_form(&room, 5));
}

/// A room of the shared document of the first form whose file holds tracked changes, after its
/// second copy gave its second paragraph the style of the fourth heading level.
fn styled_first_form() -> Room {
    let mut room = room_of(FIRST_FORM_REVIEWED);
    styled(room.client(1), 1, BuiltInStyle::Heading(4), "Heading4");
    room.sync();
    room
}

#[test]
fn the_file_of_the_first_form_takes_the_copies_definitions_and_keeps_its_tracked_changes() {
    // The file of this form keeps the tracked changes of its first version, which its copies do
    // not show, so that the copies are compared with each other and the file by what it defines.
    let room = styled_first_form();
    assert_eq!(
        dump(room.clients[0].source()),
        dump(room.clients[1].source())
    );
    let defined = definitions_of(room.clients[1].source());
    assert_eq!(definitions_of(room.clients[0].source()), defined);
    let docx = room.clients[0].doc().export_docx().unwrap();
    let exported = open_source(&docx).unwrap();
    assert_eq!(definitions_of(&exported), defined);
    let before = open_source(&reviewed()).unwrap();
    assert_eq!(
        exported.tracked_changes().len(),
        before.tracked_changes().len()
    );
    assert!(defines(&room.clients[0], &style("Heading4")));
    assert!(all_of_form(&room, 5));
}

#[test]
fn a_shared_document_of_the_first_form_refuses_the_switch_and_tracked_changes() {
    let mut room = styled_first_form();
    let switched = SourceHost::apply(
        room.client(0),
        &[Edit::SetTrackRevisions { on: true }],
        None,
        HistoryMode::New,
    );
    assert_eq!(switched.map(|_| ()), Err(CollabError::NotShared));
    let change = Edit::ReplaceText {
        range: range(&room.clients[0], (0, 0), (0, 0)),
        text: "a".to_owned(),
    };
    SourceHost::set_own_tracking(room.client(0), true);
    let refused = SourceHost::apply(room.client(0), &[change], None, HistoryMode::New);
    assert_eq!(refused.map(|_| ()), Err(CollabError::NotShared));
    SourceHost::set_own_tracking(room.client(0), false);
    room.sync();
    assert_eq!(
        dump(room.clients[0].source()),
        dump(room.clients[1].source())
    );
    assert!(!room.clients[1].source().tracks_revisions());
}
