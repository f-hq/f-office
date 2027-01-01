//! Tests of the check of a commenter's updates: what a commenter's editor sends passes, what an
//! editor's copy or a forged operation makes of the text, its look, its tables and the
//! suggestions and the comments of others does not, and the editor of a commenter refuses what
//! the room would refuse.

use f_office::Alignment;
use f_office::transaction::{
    CellDeletion, CellProperty, CellTextDirection, ParagraphProperty, TableFit, TrackedChangeKind,
};
use f_office_docs::editor::EditRefusal;
use loro::{ContainerTrait as _, LoroDoc, LoroMap, LoroValue};
use proptest::prelude::*;

use super::random::{Seeded, is_no_suggestion, random_edit, review_edit};
use super::review::{ADA, BO, DATE, commenting, marked, replacing, reviewed, sign_in, suggest};
use super::*;
use crate::attributions::Claims;
use crate::comments::CommentContent;
use crate::content::{MARK_KEY, PARAGRAPH_ID, PARAGRAPH_MARK};
use crate::doc::{BASE_ACTOR, DRAWINGS_ACTOR, STORIES_ACTOR};
use crate::stamp::{
    INSERTED, MARK_DELETED, MARK_INSERTED, Stamp, each_revision, revision_of, revision_value,
};
use crate::store::{BODY, BODY_PARAGRAPHS, COMMENTS, META, Story, TABLES, configure, map_at};
use crate::table::{CELLS, CellKey, shared_table};

/// A room of the editor Ada (0) and the commenter Bo (1), with the room's own copy.
pub(super) struct Shared {
    pub(super) room: Room,
    pub(super) server: CollabDoc,
    /// Whom the commenter's updates name.
    pub(super) commenter: Attribution,
}

impl Shared {
    pub(super) fn of(docx: &[u8]) -> Self {
        let mut room = Room::new(docx, &[1, 2]);
        sign_in(room.client(0), "Ada", Some(ADA));
        sign_in(room.client(1), "Bo", Some(BO));
        SourceHost::set_commenting(room.client(1), true);
        let server = super::review::server(&room);
        Self {
            room,
            server,
            commenter: bo(),
        }
    }

    pub(super) fn new(paragraphs: &[&str]) -> Self {
        Self::of(&document(paragraphs, Some((1, 2))))
    }

    /// Takes the update of copy `from` into the room and the other copy, and gives whether it
    /// passes as one of the commenter; none when the copy made none.
    pub(super) fn send(&mut self, from: usize) -> Option<bool> {
        let update = self.room.take(from).pop()?;
        let verdict = self
            .server
            .check_commenter_update(&update, &self.commenter)
            .unwrap();
        self.server.apply_update(&update).unwrap();
        self.room.deliver(1 - from, &[update]);
        verdict
    }

    /// Runs `edit` on the commenter's copy, tracked, and checks that the room takes it.
    pub(super) fn passes(&mut self, edit: impl std::borrow::Borrow<Edit>) {
        let edit = edit.borrow();
        let said = format!("{edit:?}");
        attempt(self.room.client(1), edit).expect(&said);
        assert_eq!(self.send(1), Some(true), "{said}");
    }

    /// Takes four steps `step` of the commenter's history, each of which passes.
    fn walks(&mut self, step: fn(&mut Client) -> Result<Option<Commit>, CollabError>) {
        for index in 0..4 {
            let done = step(self.room.client(1));
            assert!(matches!(done, Ok(Some(_))), "step {index}: {done:?}");
            assert_eq!(self.send(1), Some(true));
        }
    }

    /// Checks that the commenter's editor refuses `edit` and holds what it held, and that the
    /// room refuses the edit from an editor that does not.
    pub(super) fn refused(&mut self, edit: impl Fn(&Client) -> Edit) {
        let before = dump(self.room.clients[1].source());
        let own = edit(&self.room.clients[1]);
        assert_eq!(attempt(self.room.client(1), &own), Err(refusal()));
        assert_eq!(dump(self.room.clients[1].source()), before);
        assert_eq!(self.room.take(1), Vec::<Vec<u8>>::new());
        let snapshot = self.server.export_snapshot().unwrap();
        let mut other = join(&snapshot, 9);
        let name = self.room.clients[1].source().revision_author().unwrap();
        sign_in(&mut other, name, self.commenter.user_id.as_deref());
        let edit = edit(&other);
        attempt(&mut other, &edit).unwrap();
        let update = other.take_update().unwrap().unwrap();
        assert_eq!(self.verdict(&update), Some(false), "{edit:?}");
    }

    /// Checks that the commenter's editor refuses `edit`, which has no form as a suggestion, and
    /// holds what it held, and that the room refuses the edit when it comes as no suggestion.
    fn refused_plain(&mut self, edit: impl Fn(&Client) -> Edit) {
        let before = dump(self.room.clients[1].source());
        let own = edit(&self.room.clients[1]);
        assert!(attempt(self.room.client(1), &own).is_err());
        assert_eq!(dump(self.room.clients[1].source()), before);
        assert_eq!(self.room.take(1), Vec::<Vec<u8>>::new());
        let mut other = join(&self.server.export_snapshot().unwrap(), 9);
        let edit = edit(&other);
        SourceHost::apply(&mut other, &[edit], None, HistoryMode::New).unwrap();
        let update = other.take_update().unwrap().unwrap();
        assert_eq!(self.verdict(&update), Some(false));
    }

    /// What the room says of the update of an agent, a commenter with Ada's name, that edits a
    /// file of the room's document by `edit` in Suggesting mode, and to whom the document then
    /// says that its suggestions belong, each once.
    fn merged(
        &mut self,
        edit: impl FnOnce(&mut SourceDocument),
    ) -> (Option<bool>, Vec<Attribution>) {
        let version = self.server.export_version();
        let docx = self.server.export_docx().unwrap();
        let mut source = open_source(&docx).unwrap();
        source.set_revision_author(Some("Ada".to_owned()));
        source.set_revision_date(Some(DATE.to_owned()));
        source.set_own_tracking(true);
        edit(&mut source);
        let docx = source.write_package(&docx, &Limits::default()).unwrap();
        let mut merging = CollabDoc::load(&self.server.export_snapshot().unwrap()).unwrap();
        let batch = merging.merge_agent_docx(&version, &docx, &agent()).unwrap();
        self.commenter = agent();
        let verdict = self.verdict(&batch.change.update);
        self.server.apply_update(&batch.change.update).unwrap();
        let client = join(&self.server.export_snapshot().unwrap(), 9);
        assert_eq!(
            dump(client.source()),
            dump(&open_source(&docx).unwrap()),
            "the copies show the agent's file"
        );
        let changes = client.source().tracked_changes();
        let mut found: Vec<Attribution> = client
            .change_attributions(&changes)
            .into_iter()
            .flatten()
            .collect();
        each_revision(self.server.loro(), &mut |_, value, _| {
            let (stamp, _) = revision_of(value).unwrap();
            found.push(stamp.attribution());
        });
        found.sort_by_key(|one| format!("{one:?}"));
        found.dedup();
        (verdict, found)
    }

    pub(super) fn verdict(&mut self, update: &[u8]) -> Option<bool> {
        let before = self.server.export_version();
        let verdict = self
            .server
            .check_commenter_update(update, &self.commenter)
            .unwrap();
        assert_eq!(self.server.export_version(), before);
        verdict
    }

    /// What the room says of the operations that `forge` writes into a copy of its document.
    pub(super) fn forged(&mut self, forge: impl FnOnce(&LoroDoc)) -> Option<bool> {
        let doc = LoroDoc::new();
        configure(&doc);
        doc.import(&self.server.export_snapshot().unwrap()).unwrap();
        doc.set_peer_id(77).unwrap();
        let from = doc.oplog_vv();
        forge(&doc);
        doc.commit();
        let update = doc.export(loro::ExportMode::updates(&from)).unwrap();
        self.verdict(&update)
    }
}

pub(super) fn bo() -> Attribution {
    Attribution::user(BO)
}

pub(super) fn refusal() -> CollabError {
    CollabError::Engine(EditRefusal::NotAllowed)
}

/// Runs `edit` on `client` in Suggesting mode.
fn attempt(client: &mut Client, edit: &Edit) -> Result<Commit, CollabError> {
    SourceHost::set_own_tracking(client, true);
    let done = SourceHost::apply(client, std::slice::from_ref(edit), None, HistoryMode::New);
    SourceHost::set_own_tracking(client, false);
    done
}

/// The value of a tracked change by `name` of the attribution `by`.
pub(super) fn stamp(name: &str, by: &Attribution, xml: Option<&str>) -> String {
    let stamp = Stamp {
        author_name: name.to_owned(),
        date: DATE.to_owned(),
        ..Stamp::default()
    };
    revision_value(&stamp.by(by), xml)
}

/// Everything of the first paragraph of `client`.
fn whole(client: &Client) -> EditRange {
    let length = texts(client.source())[0].chars().count();
    range(client, (0, 0), (0, length))
}

#[test]
fn what_a_commenter_suggests_and_takes_back_passes() {
    let mut shared = Shared::new(&["one two", "", "aa", "three"]);
    let two = replacing(&shared.room.clients[1], (4, 7), "2");
    shared.passes(two);
    // Letters beside equal ones, on either side.
    for (at, text) in [(0, "a"), (1, "a"), (4, "a")] {
        let range = range(&shared.room.clients[1], (2, at), (2, at));
        let text = text.to_owned();
        shared.passes(Edit::ReplaceText { range, text });
    }
    let last = range(&shared.room.clients[1], (2, 0), (2, 1));
    shared.passes(Edit::ReplaceText {
        range: last,
        text: String::new(),
    });
    // Paragraphs, also at the end of one and beside an empty one.
    for place in [(1, 0), (0, 3), (3, 5)] {
        let at = range(&shared.room.clients[1], place, place).start;
        shared.passes(Edit::SplitParagraph { at });
    }
    let paragraphs = body_paragraphs(shared.room.clients[1].source());
    shared.passes(Edit::MergeParagraphs {
        first: paragraphs[0],
        second: paragraphs[1],
    });
    // Undo and redo of each step, then the withdrawal of everything.
    shared.walks(SourceHost::undo);
    shared.walks(SourceHost::redo);
    shared.passes(Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    });
    assert_eq!(
        texts(shared.room.clients[0].source()),
        ["one two", "", "aa", "three", ""]
    );
    shared.room.check();
}

#[test]
fn a_commenter_suggests_in_a_table_cell_and_types_a_tab_and_a_line_break() {
    let mut shared = Shared::new(&["one"]);
    let source = shared.room.clients[1].source();
    let table = source.table_elements(tables(source)[0]).unwrap();
    let paragraph = cell_paragraphs(source, table.rows[0].cells[0].cell)[0];
    for text in ["x", "\t", "\n"] {
        let at = typing(shared.room.clients[1].source(), paragraph, 1);
        shared.passes(Edit::ReplaceText {
            range: EditRange::caret(at),
            text: text.to_owned(),
        });
    }
    shared.room.check();
}

#[test]
fn the_comments_of_a_commenter_pass_and_anyone_resolves() {
    let mut shared = Shared::new(&["one two"]);
    let theirs = commenting(&shared.room.clients[0], (0, 3), "Ada's");
    edit(shared.room.client(0), theirs);
    shared.send(0);
    let own = commenting(&shared.room.clients[1], (4, 7), "Bo's");
    shared.passes(own);
    let id = |shared: &Shared, text: &str| {
        let threads = shared.room.clients[1].source().comment_threads();
        let mut comments = threads
            .iter()
            .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies));
        comments
            .find(|comment| comment.text == text)
            .unwrap()
            .id
            .clone()
    };
    let (ada, mine) = (id(&shared, "Ada's"), id(&shared, "Bo's"));
    for comment in [&ada, &mine] {
        shared.passes(Edit::ReplyToComment {
            comment: comment.clone(),
            text: format!("reply {comment}"),
            date: None,
        });
        for resolved in [true, false] {
            shared.passes(Edit::ResolveComment {
                comment: comment.clone(),
                resolved,
            });
        }
    }
    shared.refused(|client| Edit::DeleteComment {
        comment: id_of(client, "Ada's"),
    });
    let reply = id(&shared, &format!("reply {ada}"));
    shared.passes(Edit::DeleteComment { comment: reply });
    shared.passes(Edit::DeleteComment { comment: mine });
    // A comment that another person answered stays.
    let own = commenting(&shared.room.clients[1], (4, 7), "again");
    shared.passes(own);
    let answered = Edit::ReplyToComment {
        comment: id_of(&shared.room.clients[0], "again"),
        text: "Ada's answer".to_owned(),
        date: None,
    };
    edit(shared.room.client(0), answered);
    shared.send(0);
    shared.refused(|client| Edit::DeleteComment {
        comment: id_of(client, "again"),
    });
    shared.room.check();
}

/// The ID in `client` of the first comment of a thread with the text `text`.
fn id_of(client: &Client, text: &str) -> String {
    let threads = client.source().comment_threads();
    let thread = threads.iter().find(|thread| thread.comment.text == text);
    thread.unwrap().comment.id.clone()
}

#[test]
fn a_direct_edit_a_format_and_a_change_of_a_table_do_not_pass() {
    let mut shared = Shared::new(&["one two", "three"]);
    let client = &shared.room.clients[1];
    let paragraphs = body_paragraphs(client.source());
    let table = client.source().table_elements(tables(client.source())[0]);
    let cell = table.unwrap().rows[0].cells[0].cell;
    let direct = [
        replacing(client, (3, 3), "x"),
        replacing(client, (0, 3), ""),
        Edit::SplitParagraph {
            at: range(client, (0, 3), (0, 3)).start,
        },
        Edit::MergeParagraphs {
            first: paragraphs[0],
            second: paragraphs[1],
        },
        Edit::SetRunProperties {
            range: whole(client),
            properties: vec![RunProperty::Bold(Some(true))],
        },
        Edit::SetParagraphProperties {
            range: whole(client),
            properties: vec![ParagraphProperty::SpaceAfter(Some(240))],
        },
        Edit::InsertRows {
            cell,
            below: true,
            count: 1,
        },
        Edit::InsertColumns {
            cell,
            right: true,
            count: 1,
        },
    ];
    for change in direct {
        let snapshot = shared.server.export_snapshot().unwrap();
        let mut other = join(&snapshot, 9);
        sign_in(&mut other, "Bo", Some(BO));
        edit(&mut other, change.clone());
        let update = other.take_update().unwrap().unwrap();
        assert_eq!(shared.verdict(&update), Some(false), "{change:?}");
        // The commenter's own copy refuses it too, were its editor to send it untracked.
        let client = shared.room.client(1);
        let done = SourceHost::apply(client, &[change], None, HistoryMode::New);
        assert_eq!(done.unwrap_err(), refusal());
    }
    shared.room.check();
}

/// The edit of `client` that sets `properties` on characters `from` to `to` of its first
/// paragraph.
fn styling(client: &Client, (from, to): (usize, usize), properties: Vec<RunProperty>) -> Edit {
    Edit::SetRunProperties {
        range: range(client, (0, from), (0, to)),
        properties,
    }
}

/// The edit of `client` that sets `alignment` on its first paragraph.
fn aligned(client: &Client, alignment: Alignment) -> Edit {
    Edit::SetParagraphProperties {
        range: range(client, (0, 0), (0, 1)),
        properties: vec![ParagraphProperty::Alignment(Some(alignment))],
    }
}

#[test]
fn formatting_that_a_commenter_suggests_and_takes_back_passes() {
    let mut shared = Shared::new(&["one two", "three"]);
    let plain = dump(shared.room.clients[0].source());
    let bold = vec![RunProperty::Bold(Some(true))];
    let color = vec![RunProperty::Color(Some("00B050".to_owned()))];
    shared.passes(styling(&shared.room.clients[1], (0, 3), bold.clone()));
    // Over a part of what they formatted, and on.
    shared.passes(styling(&shared.room.clients[1], (2, 5), color.clone()));
    let mark = body_paragraphs(shared.room.clients[1].source())[1];
    shared.passes(Edit::SetMarkProperties {
        paragraph: mark,
        properties: bold.clone(),
    });
    shared.passes(aligned(&shared.room.clients[1], Alignment::Center));
    shared.walks(SourceHost::undo);
    assert_eq!(dump(shared.room.clients[0].source()), plain);
    shared.walks(SourceHost::redo);
    // What they insert takes any look.
    let word = replacing(&shared.room.clients[1], (7, 7), " new");
    shared.passes(word);
    shared.passes(styling(&shared.room.clients[1], (8, 11), color));
    shared.passes(Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    });
    assert_eq!(dump(shared.room.clients[0].source()), plain);
    shared.room.check();
}

#[test]
fn formatting_that_another_person_suggested_stays_theirs() {
    let mut shared = Shared::new(&["one two"]);
    let bold = styling(
        &shared.room.clients[0],
        (0, 3),
        vec![RunProperty::Bold(Some(true))],
    );
    suggest(shared.room.client(0), bold);
    let center = aligned(&shared.room.clients[0], Alignment::Center);
    suggest(shared.room.client(0), center);
    shared.send(0);
    let italic = || vec![RunProperty::Italic(Some(true))];
    shared.refused(|client| styling(client, (0, 7), italic()));
    shared.refused(|client| aligned(client, Alignment::End));
    // Beside it the commenter suggests as before.
    shared.passes(styling(&shared.room.clients[1], (4, 7), italic()));
    shared.room.check();
}

#[test]
fn a_forged_formatting_record_does_not_pass() {
    let mut shared = Shared::new(&["one two"]);
    let of = |by: &Attribution, saved: &str| {
        let xml = format!("<w:rPrChange><w:rPr>{saved}</w:rPr></w:rPrChange>");
        stamp("Bo", by, Some(&xml))
    };
    let mut look = |bold: &str, record: Option<String>| {
        shared.forged(|doc| {
            let text = doc.get_text(BODY);
            text.mark(0..3, "w:b", bold).unwrap();
            if let Some(record) = record {
                text.mark(0..3, "w:rPrChange", record).unwrap();
            }
        })
    };
    let ada = Attribution::user(ADA);
    assert_eq!(look("<w:b/>", Some(of(&bo(), ""))), Some(true));
    let forged = [
        // No record, one by another person, and one that lies about what the text was.
        ("<w:b/>", None),
        ("<w:b/>", Some(of(&ada, ""))),
        ("<w:b/>", Some(of(&bo(), "<w:i/>"))),
        ("<w:b/>", Some(stamp("Bo", &bo(), Some("<w:rPrChange/>")))),
        // An element that no copy reads, or that is no formatting.
        (r#"<w:b w:val="maybe"/>"#, Some(of(&bo(), ""))),
        ("<w:i/>", Some(of(&bo(), ""))),
        ("<w:b/></w:rPr><w:t>x</w:t>", Some(of(&bo(), ""))),
    ];
    for (bold, record) in forged {
        let said = format!("{bold} {record:?}");
        assert_eq!(look(bold, record), Some(false), "{said}");
    }
}

#[test]
fn a_formatting_record_that_no_file_may_hold_does_not_pass() {
    let mut shared = Shared::new(&["one two"]);
    // The text is bold and italic, and the paragraph is centered and kept with the next.
    let look = Edit::SetRunProperties {
        range: whole(&shared.room.clients[0]),
        properties: vec![
            RunProperty::Bold(Some(true)),
            RunProperty::Italic(Some(true)),
        ],
    };
    edit(shared.room.client(0), look);
    let place = Edit::SetParagraphProperties {
        range: whole(&shared.room.clients[0]),
        properties: vec![
            ParagraphProperty::KeepNext(Some(true)),
            ParagraphProperty::Alignment(Some(Alignment::Center)),
        ],
    };
    edit(shared.room.client(0), place);
    shared.send(0);
    let mut characters = |record: &str| {
        let record = stamp("Bo", &bo(), Some(record));
        shared.forged(|doc| {
            let text = doc.get_text(BODY);
            text.mark(0..3, "w:u", r#"<w:u w:val="single"/>"#).unwrap();
            text.mark(0..3, "w:rPrChange", record).unwrap();
        })
    };
    let run = |saved: &str| format!("<w:rPrChange><w:rPr>{saved}</w:rPr></w:rPrChange>");
    assert_eq!(characters(&run("<w:b/><w:i/>")), Some(true));
    let hostile = [
        "<w:pPrChange><w:pPr><w:b/><w:i/></w:pPr></w:pPrChange>".to_owned(),
        run("<!-- junk --><w:b/><w:i/>"),
        run("<w:b/><w:b/><w:i/>"),
        run("<w:b/>junk<w:i/>"),
        run("<?junk?><w:b/><w:i/>"),
        run("<w:i/><w:b/>"),
    ];
    for record in hostile {
        assert_eq!(characters(&record), Some(false), "{record}");
    }
    let mut paragraphs = |record: &str| {
        let record = stamp("Bo", &bo(), Some(record));
        shared.forged(|doc| {
            let map = doc.get_map(BODY_PARAGRAPHS);
            let map = map.ensure_mergeable_map(&first_id(doc)).unwrap();
            map.insert("p:w:keepLines", "<w:keepLines/>").unwrap();
            map.insert("p:w:pPrChange", record).unwrap();
        })
    };
    let center = r#"<w:jc w:val="center"/>"#;
    let own = |saved: &str| format!("<w:pPrChange><w:pPr>{saved}</w:pPr></w:pPrChange>");
    let honest = own(&format!("<w:keepNext/>{center}"));
    assert_eq!(paragraphs(&honest), Some(true));
    let hostile = [
        honest.replace("pPr", "rPr"),
        own(&format!("<!-- junk --><w:keepNext/>{center}")),
        own(&format!("<w:keepNext/><w:keepNext/>{center}")),
        own(&format!("{center}<w:keepNext/>")),
    ];
    for record in hostile {
        assert_eq!(paragraphs(&record), Some(false), "{record}");
    }
}

#[test]
fn a_commenter_formats_text_whose_file_spaces_and_orders_its_properties_freely() {
    let docx = document(&["one two"], Some((1, 2)));
    let mut source = open_source(&docx).unwrap();
    let paragraph = body_paragraphs(&source)[0];
    let on = EditRange::new(
        position_on(&source, paragraph, 0, Affinity::After),
        position_on(&source, paragraph, 7, Affinity::Before),
    );
    let look = Edit::SetRunProperties {
        range: on,
        properties: vec![
            RunProperty::Bold(Some(true)),
            RunProperty::Italic(Some(true)),
        ],
    };
    source.apply(&[look], None, HistoryMode::New).unwrap();
    let bold = source.write_package(&docx, &Limits::default()).unwrap();
    let mut operation = f_office::edit::Operation::new(f_office::edit::Verb::Replace);
    operation.part = Some("word/document.xml".to_owned());
    let xml = String::from_utf8(source.main().to_bytes()).unwrap();
    let loose = xml.replace("<w:b/><w:i/>", "\n  <w:i/>\n  <w:b/>\n");
    assert_ne!(loose, xml);
    operation.payload = Some(f_office::edit::Payload::Value(loose));
    let options = f_office::edit::EditOptions::default();
    let target = f_office::Target::default();
    let docx = f_office::edit::apply(&bold, &[], &[operation], target, &options)
        .unwrap()
        .value
        .docx;
    let mut shared = Shared::of(&docx);
    let before = dump(shared.room.clients[0].source());
    let underline = vec![RunProperty::Underline(Some(f_office::Underline::Single))];
    shared.passes(styling(&shared.room.clients[1], (0, 3), underline));
    shared.passes(Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    });
    assert_eq!(dump(shared.room.clients[0].source()), before);
}

/// Whether a change of formatting by another person than `name` stands in `source`, which
/// `name`, a commenter, may not change. The list of the tracked changes leaves out the formatting
/// of deleted text, so the text itself says it.
fn holds_formatting_of_others(source: &SourceDocument, name: &str) -> bool {
    let of_another = |element: &PropertyElement| {
        let mark = element.revision.as_ref();
        element.name.ends_with("PrChange") && mark.is_some_and(|mark| mark.author != name)
    };
    source
        .stories()
        .into_iter()
        .flat_map(|story| source.story_paragraphs(story))
        .any(|paragraph| {
            let held = source.paragraph_elements(paragraph).unwrap();
            let runs = held.spans.iter().flat_map(|span| &span.run);
            (held.properties.iter().chain(&held.mark))
                .chain(runs)
                .any(of_another)
        })
}

#[test]
fn an_acceptance_and_a_rejection_of_what_others_suggested_do_not_pass() {
    let mut shared = Shared::of(&reviewed());
    let theirs = Edit::ReplaceText {
        range: range(&shared.room.clients[0], (1, 0), (1, 2)),
        text: "Ada".to_owned(),
    };
    suggest(shared.room.client(0), theirs);
    shared.send(0);
    let own = Edit::ReplaceText {
        range: range(&shared.room.clients[1], (1, 6), (1, 7)),
        text: "Bo".to_owned(),
    };
    shared.passes(own);
    for author in ["Word User", "Ada"] {
        for accept in [true, false] {
            shared.refused(|_| Edit::ReviewAll {
                author: Some(author.to_owned()),
                accept,
            });
        }
    }
    shared.refused(|_| Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: true,
    });
    shared.passes(Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    });
}

#[test]
fn a_person_of_the_same_name_is_another_one() {
    let mut shared = Shared::new(&["one"]);
    sign_in(shared.room.client(0), "Bo", Some(ADA));
    let theirs = replacing(&shared.room.clients[0], (3, 3), " two");
    suggest(shared.room.client(0), theirs);
    shared.send(0);
    // Text typed within it is the commenter's own.
    let within = replacing(&shared.room.clients[1], (5, 5), "x");
    shared.passes(within);
    // The edit engine takes the text away as the writer's own, which the name says it is.
    shared.refused(|client| replacing(client, (4, 5), ""));
}

#[test]
fn a_commenter_adds_no_style_and_turns_no_switch_and_takes_an_editors() {
    use f_office::transaction::BuiltInStyle;
    let mut shared = Shared::new(&["one"]);
    shared.refused(|_| Edit::AddStyle {
        style: BuiltInStyle::Heading(6),
    });
    shared.refused(|_| Edit::SetTrackRevisions { on: true });
    // An editor's style and switch, which raise the form, reach the commenter, whose next
    // suggestion passes.
    let style = Edit::AddStyle {
        style: BuiltInStyle::Heading(5),
    };
    edit(shared.room.client(0), style);
    shared.send(0);
    edit(shared.room.client(0), Edit::SetTrackRevisions { on: true });
    shared.send(0);
    assert!(shared.room.clients[1].source().tracks_revisions());
    let two = replacing(&shared.room.clients[1], (3, 3), " two");
    shared.passes(two);
    shared.room.check();
}

#[test]
fn an_undo_of_what_another_person_accepted_is_refused() {
    let mut shared = Shared::new(&["one"]);
    let two = replacing(&shared.room.clients[1], (3, 3), " two");
    shared.passes(two);
    let accept = Edit::AcceptRevisions {
        scope: None,
        range: whole(&shared.room.clients[0]),
    };
    edit(shared.room.client(0), accept);
    shared.send(0);
    assert_eq!(SourceHost::undo(shared.room.client(1)), Err(refusal()));
    assert_eq!(shared.room.clients[1].failure(), None);
    assert_eq!(shared.send(1), None);
    // The copy goes on, with its own actor.
    let three = replacing(&shared.room.clients[1], (0, 0), "x");
    shared.passes(three);
    assert!(SourceHost::undo(shared.room.client(1)).unwrap().is_some());
    assert_eq!(shared.send(1), Some(true));
    shared.room.check();
}

#[test]
fn an_undo_of_a_withdrawal_puts_the_comment_of_another_person_back_and_passes() {
    let mut shared = Shared::new(&["one"]);
    let two = replacing(&shared.room.clients[1], (3, 3), " two");
    shared.passes(two);
    let theirs = commenting(&shared.room.clients[0], (4, 7), "Ada's");
    edit(shared.room.client(0), theirs);
    shared.send(0);
    let withdrawal = replacing(&shared.room.clients[1], (3, 7), "");
    shared.passes(withdrawal);
    let marks = |shared: &Shared| [0, 1].map(|copy| marked(&shared.room.clients[copy]));
    assert_eq!(marks(&shared), ["", ""]);
    let steps = [
        (SourceHost::undo as fn(&mut Client) -> _, "two"),
        (SourceHost::redo, ""),
        (SourceHost::undo, "two"),
    ];
    for (step, text) in steps {
        assert!(step(shared.room.client(1)).unwrap().is_some());
        assert_eq!(shared.send(1), Some(true));
        assert_eq!(marks(&shared), [text; 2]);
    }
    shared.room.check();
}

/// A room whose file has changes and a comment of a Word user, with a suggestion and a comment
/// of Ada's, and a guest as the commenter.
fn with_a_guest() -> Shared {
    let mut shared = Shared::of(&reviewed());
    let theirs = replacing(&shared.room.clients[0], (6, 6), "Ada");
    suggest(shared.room.client(0), theirs);
    let theirs = commenting(&shared.room.clients[0], (6, 8), "Ada's");
    edit(shared.room.client(0), theirs);
    shared.send(0);
    shared.commenter = Attribution::unverified();
    sign_in(shared.room.client(1), "Guest", None);
    shared
}

/// The review of every change of `author`.
fn review_of(author: &str, accept: bool) -> Edit {
    Edit::ReviewAll {
        author: Some(author.to_owned()),
        accept,
    }
}

#[test]
fn a_split_that_another_person_formatted_goes_by_its_rejection_alone() {
    let mut shared = Shared::new(&["one two"]);
    let at = range(&shared.room.clients[1], (0, 3), (0, 3)).start;
    shared.passes(Edit::SplitParagraph { at });
    let client = &shared.room.clients[1];
    assert!(client.made_changes(&client.source().tracked_changes()));
    let second = range(&shared.room.clients[0], (1, 0), (1, 4));
    let space = f_office::transaction::ParagraphProperty::SpaceAfter(Some(240));
    let format = Edit::SetParagraphProperties {
        range: second,
        properties: vec![space],
    };
    edit(shared.room.client(0), format);
    shared.send(0);
    shared.refused(|client| {
        let paragraphs = body_paragraphs(client.source());
        Edit::MergeParagraphs {
            first: paragraphs[0],
            second: paragraphs[1],
        }
    });
    let split = shared.room.clients[1].source().tracked_changes()[0].shown;
    shared.passes(Edit::RejectRevisions {
        range: split,
        scope: None,
    });
    assert_eq!(texts(shared.room.clients[0].source())[0], "one two");
    shared.room.check();
}

#[test]
fn a_guest_suggests_and_comments_and_takes_it_back() {
    let mut shared = with_a_guest();
    let at = |shared: &Shared, from, to| range(&shared.room.clients[1], (1, from), (1, to));
    let range = at(&shared, 5, 5);
    let text = " four".to_owned();
    shared.passes(Edit::ReplaceText { range, text });
    let (range, text) = (at(&shared, 0, 2), String::new());
    shared.passes(Edit::ReplaceText { range, text });
    let range = at(&shared, 0, 3);
    let text = "Guest's".to_owned();
    shared.passes(Edit::AddComment {
        range,
        text,
        date: None,
    });
    for text in ["Guest's", "Ada's"] {
        shared.passes(Edit::ReplyToComment {
            comment: id_of(&shared.room.clients[1], text),
            text: "An answer".to_owned(),
            date: None,
        });
    }
    shared.passes(Edit::DeleteComment {
        comment: id_of(&shared.room.clients[1], "Guest's"),
    });
    shared.refused(|_| review_of("Guest", true));
    // A person of an account takes nothing of a guest's back.
    let mut other = join(&shared.server.export_snapshot().unwrap(), 9);
    attempt(&mut other, &review_of("Guest", false)).unwrap();
    let update = other.take_update().unwrap().unwrap();
    let verdict = shared.server.check_commenter_update(&update, &bo());
    assert_eq!(verdict, Ok(Some(false)));
    shared.passes(review_of("Guest", false));
    shared.room.check();
}

#[test]
fn a_guest_changes_nothing_of_an_account_or_of_the_file() {
    let mut shared = with_a_guest();
    for text in ["Ada's", "Why three?"] {
        shared.refused(|client| Edit::DeleteComment {
            comment: id_of(client, text),
        });
    }
    // Also under the name of the one who made it.
    for (author, name) in [
        ("Ada", "Guest"),
        ("Ada", "Ada"),
        ("Word User", "Guest"),
        ("Word User", "Word User"),
    ] {
        sign_in(shared.room.client(1), name, None);
        for accept in [true, false] {
            shared.refused(|_| review_of(author, accept));
        }
    }
    // Nor does a guest write what is no suggestion, or in the name of an account.
    let direct = shared.forged(|doc| doc.get_text(BODY).insert(0, "x").unwrap());
    let signed = shared.forged(|doc| {
        let value = stamp("Ada", &Attribution::user(ADA), None);
        doc.get_text(BODY).insert(0, "x").unwrap();
        doc.get_text(BODY).mark(0..1, INSERTED, value).unwrap();
    });
    assert_eq!([direct, signed], [Some(false); 2]);
    shared.room.check();
}

#[test]
fn an_update_that_lacks_operations_waits_and_bytes_that_are_none_fail() {
    let mut shared = Shared::new(&["one"]);
    let first = replacing(&shared.room.clients[1], (3, 3), "x");
    suggest(shared.room.client(1), first);
    let first = shared.room.take(1).pop().unwrap();
    let second = replacing(&shared.room.clients[1], (4, 4), "y");
    suggest(shared.room.client(1), second);
    let second = shared.room.take(1).pop().unwrap();
    assert_eq!(shared.verdict(&second), None);
    assert_eq!(shared.verdict(&first), Some(true));
    // The names in the update are read too.
    let ada = Attribution::user(ADA);
    let other = shared.server.check_commenter_update(&first, &ada);
    assert_eq!(other, Ok(Some(false)));
    shared.server.apply_update(&first).unwrap();
    assert_eq!(shared.verdict(&second), Some(true));
    shared.server.apply_update(&second).unwrap();
    assert_eq!(shared.verdict(&second), Some(true), "one that it holds");
    assert_eq!(
        shared.server.check_commenter_update(b"nothing", &bo()),
        Err(CollabError::Malformed)
    );
}

#[test]
fn operations_that_the_document_holds_already_pass_whoever_made_them() {
    let mut shared = Shared::new(&["one two"]);
    let start = shared.server.export_state_vector();
    // A direct edit, and a suggestion of Ada's with its acceptance.
    let theirs = replacing(&shared.room.clients[0], (0, 3), "ONE");
    edit(shared.room.client(0), theirs);
    let theirs = replacing(&shared.room.clients[0], (4, 7), "TWO");
    suggest(shared.room.client(0), theirs);
    let accept = Edit::AcceptRevisions {
        scope: None,
        range: whole(&shared.room.clients[0]),
    };
    edit(shared.room.client(0), accept);
    let direct = shared.room.take(0).pop().unwrap();
    assert_eq!(shared.verdict(&direct), Some(false));
    shared.server.apply_update(&direct).unwrap();
    shared.room.deliver(1, std::slice::from_ref(&direct));
    assert_eq!(shared.verdict(&direct), Some(true), "sent again");
    // One update of what the room holds and of a new suggestion passes, and one of what it
    // holds and of a new direct edit does not.
    let own = replacing(&shared.room.clients[1], (0, 0), "Bo");
    suggest(shared.room.client(1), own);
    let both = shared.room.clients[1].doc();
    let both = both.export_updates_since(&start).unwrap();
    assert_eq!(shared.verdict(&both), Some(true));
    let more = replacing(&shared.room.clients[0], (0, 0), "x");
    edit(shared.room.client(0), more);
    let more = shared.room.clients[0].doc();
    let more = more.export_updates_since(&start).unwrap();
    assert_eq!(shared.verdict(&more), Some(false));
}

/// A room whose two copies made a suggestion each, the second after it had taken the first's,
/// the update of each, and one update of both.
fn with_two_updates() -> (Shared, [Vec<u8>; 2], Vec<u8>) {
    let mut shared = Shared::new(&["one"]);
    let start = shared.server.export_state_vector();
    let said = [(1, "x"), (0, "y")].map(|(copy, text)| {
        let typed = replacing(&shared.room.clients[copy], (0, 0), text);
        suggest(shared.room.client(copy), typed);
        let update = shared.room.take(copy).pop().unwrap();
        let sent = std::slice::from_ref(&update);
        shared.room.deliver(1 - copy, sent);
        update
    });
    let both = shared.room.clients[0].doc();
    let both = both.export_updates_since(&start).unwrap();
    (shared, said, both)
}

#[test]
fn an_update_names_the_actors_of_its_operations() {
    let (mut shared, [first, second], both) = with_two_updates();
    let version = shared.server.export_version();
    for (update, wanted) in [
        (first.as_slice(), Ok(Some(vec![2]))),
        (&both, Ok(Some(vec![1, 2]))),
        // It needs the first.
        (&second, Ok(None)),
        (b"nothing", Err(CollabError::Malformed)),
        // The failures leave nothing behind.
        (&first, Ok(Some(vec![2]))),
    ] {
        assert_eq!(shared.server.update_actors(update), wanted);
    }
    assert_eq!(shared.server.export_version(), version);
}

#[test]
fn the_operations_that_the_document_holds_name_no_actor() {
    let (mut shared, [first, _], both) = with_two_updates();
    shared.server.apply_update(&first).unwrap();
    assert_eq!(shared.server.update_actors(&first), Ok(Some(vec![])));
    assert_eq!(shared.server.update_actors(&both), Ok(Some(vec![1])));
}

#[test]
fn an_update_names_the_actor_that_its_operations_are_forged_under() {
    let mut shared = Shared::new(&["one"]);
    let typed = replacing(&shared.room.clients[0], (0, 0), "x");
    edit(shared.room.client(0), typed);
    shared.send(0);
    // The first version's three actors, which count as one, Ada's, which the room knows, and the
    // greatest that there is.
    for (actors, named) in [
        (&[BASE_ACTOR][..], BASE_ACTOR),
        (&[STORIES_ACTOR], BASE_ACTOR),
        (&[DRAWINGS_ACTOR], BASE_ACTOR),
        (&[STORIES_ACTOR, BASE_ACTOR, DRAWINGS_ACTOR], BASE_ACTOR),
        (&[1], 1),
        (&[u64::MAX - 1], u64::MAX - 1),
    ] {
        let update = forged_under(&shared.server, actors);
        assert_eq!(shared.server.update_actors(&update), Ok(Some(vec![named])));
    }
}

/// An update of `server` with a tracked insertion under each of `actors`, signed as a file's
/// tracked changes are: by a name without an account.
fn forged_under(server: &CollabDoc, actors: &[u64]) -> Vec<u8> {
    let doc = LoroDoc::new();
    configure(&doc);
    doc.import(&server.export_snapshot().unwrap()).unwrap();
    let from = doc.oplog_vv();
    let stamp = Stamp {
        author_name: "Forged Author".to_owned(),
        date: "2026-12-30T10:00:00Z".to_owned(),
        ..Stamp::default()
    };
    for actor in actors {
        doc.set_peer_id(*actor).unwrap();
        let text = doc.get_text(BODY);
        text.insert(0, "y").unwrap();
        text.mark(0..1, INSERTED, revision_value(&stamp, None))
            .unwrap();
        doc.commit();
    }
    doc.export(loro::ExportMode::updates(&from)).unwrap()
}

/// Operations that a sender forges under an actor of the first version would count as the
/// file's own tracked changes: no copy takes them, before or after it read what an update
/// claims, and nothing of them counts as imported.
#[test]
fn no_copy_takes_operations_forged_under_an_actor_of_the_first_version() {
    for actor in [BASE_ACTOR, STORIES_ACTOR, DRAWINGS_ACTOR] {
        refuses_forged(&mut Shared::of(&reviewed()).server, actor);
        let mut server = Shared::of(&reviewed()).server;
        let update = forged_under(&server, &[actor]);
        let verdict = server.check_commenter_update(&update, &Attribution::unverified());
        assert_eq!(verdict, Ok(Some(false)));
        server.update_attributions(&update).unwrap().unwrap();
        refuses_forged(&mut server, actor);
    }
}

/// Checks that `server` refuses an update that is forged under `actor`, stays as it was and
/// counts nothing of it as imported.
fn refuses_forged(server: &mut CollabDoc, actor: u64) {
    let update = forged_under(server, &[actor]);
    let (version, file) = (server.export_version(), server.export_docx().unwrap());
    assert_eq!(server.apply_update(&update), Err(CollabError::Malformed));
    assert_eq!(server.export_version(), version);
    assert!(server.export_docx().unwrap() == file);
    let claims = Claims::of(server.loro()).unwrap();
    let is_forged = |(_, value): &(String, String)| value.contains("Forged Author");
    assert!(!claims.imported().iter().any(is_forged));
}

/// A reader of claims that knows a document takes nothing as the first version's that came
/// later, even where the document holds it.
#[test]
fn claims_take_nothing_later_as_imported() {
    let server = Shared::of(&reviewed()).server;
    let doc = LoroDoc::new();
    configure(&doc);
    doc.import(&server.export_snapshot().unwrap()).unwrap();
    let mut claims = Claims::of(&doc).unwrap();
    let before = claims.imported().clone();
    assert!(!before.is_empty());
    for actor in [BASE_ACTOR, STORIES_ACTOR, DRAWINGS_ACTOR] {
        doc.import(&forged_under(&server, &[actor])).unwrap();
        claims.follow(&doc).unwrap();
        assert_eq!(*claims.imported(), before);
    }
}

/// A copy takes no snapshot as an update: only the operations of an update say whose they are.
#[test]
fn a_snapshot_is_no_update() {
    let mut shared = Shared::new(&["one"]);
    let typed = replacing(&shared.room.clients[0], (0, 0), "x");
    edit(shared.room.client(0), typed);
    let ahead = shared.room.clients[0].doc();
    let (snapshot, update) = (
        ahead.export_snapshot().unwrap(),
        ahead
            .export_updates_since(&CollabDoc::empty_state_vector())
            .unwrap(),
    );
    assert_eq!(
        shared.server.apply_update(&snapshot),
        Err(CollabError::Malformed)
    );
    assert!(shared.server.apply_update(&update).is_ok());
}

#[test]
fn a_comment_raises_a_document_of_the_first_form() {
    let state = include_bytes!("data/form-1-plain.bin");
    let mut server = CollabDoc::load(state).unwrap();
    let mut client = join(state, 5);
    sign_in(&mut client, "Bo", Some(BO));
    SourceHost::set_commenting(&mut client, true);
    let own = commenting(&client, (0, 1), "?");
    edit(&mut client, own);
    let update = client.take_update().unwrap().unwrap();
    assert_eq!(
        server.check_commenter_update(&update, &bo()),
        Ok(Some(true))
    );
}

/// The ID of the first paragraph of the body of `doc`.
pub(super) fn first_id(doc: &LoroDoc) -> String {
    doc.get_text(BODY)
        .to_delta()
        .into_iter()
        .find_map(|item| match item {
            loro::TextDelta::Insert { attributes, .. } => {
                crate::store::string_of(attributes?.get(PARAGRAPH_ID))
            }
            _ => None,
        })
        .unwrap()
}

#[test]
fn forged_operations_on_the_text_do_not_pass() {
    let mut shared = Shared::new(&["one two"]);
    let own = replacing(&shared.room.clients[1], (0, 0), "Bo");
    shared.passes(own);
    let (mine, ada) = (
        stamp("Bo", &bo(), None),
        stamp("Ada", &Attribution::user(ADA), None),
    );
    let ends = "\u{2029}";
    let text = |doc: &LoroDoc| doc.get_text(BODY);
    let forged = [
        // Text that is a suggestion with a name that is not the sender's, or with none.
        shared.forged(|doc| text(doc).insert(4, "x").unwrap()),
        shared.forged(|doc| {
            text(doc).insert(4, "x").unwrap();
            text(doc).mark(4..5, INSERTED, ada.as_str()).unwrap();
        }),
        shared.forged(|doc| {
            text(doc).insert(4, "x").unwrap();
            text(doc).mark(4..5, INSERTED, "no stamp").unwrap();
        }),
        // Text that stands, made the sender's own to take away, or taken away.
        shared.forged(|doc| text(doc).mark(3..5, INSERTED, mine.as_str()).unwrap()),
        shared.forged(|doc| text(doc).delete(3, 1).unwrap()),
        // The same text again in place of the one that others see.
        shared.forged(|doc| {
            text(doc).delete(3, 1).unwrap();
            text(doc).insert(3, "n").unwrap();
        }),
        // The own suggestion made text that stands.
        shared.forged(|doc| text(doc).unmark(0..2, INSERTED).unwrap()),
        // A look on text that stands, and one of markup that does not read.
        shared.forged(|doc| text(doc).mark(3..5, "w:b", "<w:b/>").unwrap()),
        shared.forged(|doc| {
            text(doc).insert(4, "x").unwrap();
            text(doc).mark(4..5, INSERTED, mine.as_str()).unwrap();
            text(doc).mark(4..5, "w:b", "<w:b").unwrap();
        }),
        // A character that no file holds, and a paragraph's end without its properties.
        shared.forged(|doc| {
            text(doc).insert(4, "\u{1}").unwrap();
            text(doc).mark(4..5, INSERTED, mine.as_str()).unwrap();
        }),
        shared.forged(|doc| {
            text(doc).insert(4, ends).unwrap();
            text(doc).mark(4..5, INSERTED, mine.as_str()).unwrap();
            text(doc).mark(4..5, PARAGRAPH_ID, "new").unwrap();
        }),
        // Another person's deletion under the sender's own text.
        shared.forged(|doc| text(doc).mark(0..1, "del", ada.as_str()).unwrap()),
    ];
    for (index, verdict) in forged.into_iter().enumerate() {
        assert_eq!(verdict, Some(false), "forged {index}");
    }
    // What the forged ones differ from passes.
    let honest = shared.forged(|doc| {
        text(doc).insert(4, "x").unwrap();
        text(doc).mark(4..5, INSERTED, mine.as_str()).unwrap();
        text(doc).mark(6..7, "del", mine.as_str()).unwrap();
    });
    assert_eq!(honest, Some(true));
}

#[test]
fn forged_operations_on_the_properties_and_the_tables_do_not_pass() {
    let mut shared = Shared::new(&["one", "two"]);
    let inserted = stamp("Bo", &bo(), Some("<w:ins/>"));
    let deleted = stamp("Bo", &bo(), Some("<w:del/>"));
    let properties = |doc: &LoroDoc, id: &str| {
        let paragraphs = doc.get_map(BODY_PARAGRAPHS);
        paragraphs.ensure_mergeable_map(id).unwrap()
    };
    let new_paragraph = |doc: &LoroDoc, more: &[(&str, &str)]| {
        let text = doc.get_text(BODY);
        text.insert(1, "\u{2029}").unwrap();
        text.mark(1..2, PARAGRAPH_ID, "4d.0").unwrap();
        let map = properties(doc, "4d.0");
        map.insert(MARK_INSERTED, inserted.as_str()).unwrap();
        for (key, value) in more {
            map.insert(key, *value).unwrap();
        }
    };
    let set = |doc: &LoroDoc, key: &str, value: &str| {
        properties(doc, &first_id(doc)).insert(key, value).unwrap();
    };
    let forged = [
        shared.forged(|doc| set(doc, "p:w:jc", "<w:jc w:val=\"center\"/>")),
        shared.forged(|doc| set(doc, &format!("{MARK_KEY}w:b"), "<w:b/>")),
        shared.forged(|doc| set(doc, MARK_INSERTED, &inserted)),
        shared.forged(|doc| set(doc, MARK_DELETED, "<w:del/>")),
        shared.forged(|doc| new_paragraph(doc, &[("p:w:sectPr", "<w:sectPr/>")])),
        shared.forged(|doc| new_paragraph(doc, &[("p:w:jc", "<w:jc")])),
        shared.forged(|doc| {
            let tables = doc.get_map(TABLES);
            let id = tables.keys().next().unwrap().to_string();
            tables.delete(&id).unwrap();
        }),
        shared.forged(|doc| {
            doc.get_map(META).insert("schema", 3).unwrap();
        }),
        shared.forged(|doc| {
            doc.get_map(META).insert("raised", true).unwrap();
        }),
        shared.forged(|doc| {
            doc.get_map("something").insert("key", 1).unwrap();
        }),
        shared.forged(|doc| doc.get_list("list").push(1).unwrap()),
        shared.forged(|doc| {
            let body = doc.get_text(BODY);
            let at = body.to_string().chars().position(|ch| ch == '\u{E000}');
            body.delete(at.unwrap(), 1).unwrap();
        }),
    ];
    for (index, verdict) in forged.into_iter().enumerate() {
        assert_eq!(verdict, Some(false), "forged {index}");
    }
    assert_eq!(shared.forged(|doc| new_paragraph(doc, &[])), Some(true));
    let marked = shared.forged(|doc| set(doc, MARK_DELETED, &deleted));
    assert_eq!(marked, Some(true));
}

#[test]
fn forged_comments_do_not_pass() {
    let mut shared = Shared::new(&["one two"]);
    let theirs = commenting(&shared.room.clients[0], (0, 3), "Ada's");
    edit(shared.room.client(0), theirs);
    shared.send(0);
    let own = commenting(&shared.room.clients[1], (4, 7), "Bo's");
    shared.passes(own);
    let map = shared.server.loro().get_map(COMMENTS);
    let values = crate::store::string_values(&map);
    let key = |text: &str| {
        let found = values.iter().find(|(_, value)| value.contains(text));
        found
            .map(|(key, value)| (key.clone(), value.clone()))
            .unwrap()
    };
    let ((ada, ada_value), (mine, my_value)) = (key("Ada's"), key("Bo's"));
    let range = map.get(&format!("{mine}\u{1f}range")).unwrap();
    let range = range.as_value().unwrap().clone();
    let put = |doc: &LoroDoc, key: &str, value: LoroValue| {
        doc.get_map(COMMENTS).insert(key, value).unwrap();
    };
    let another = my_value.replace("Bo's", "more");
    let forged = [
        // Another person's comment, changed, taken away or moved.
        shared.forged(|doc| put(doc, &ada, ada_value.replace("Ada's", "worse").into())),
        shared.forged(|doc| put(doc, &ada, my_value.clone().into())),
        shared.forged(|doc| doc.get_map(COMMENTS).delete(&ada).unwrap()),
        shared.forged(|doc| put(doc, &format!("{ada}\u{1f}range"), range.clone())),
        // A comment in another person's name, one of no form, one without a place, an answer to
        // nothing, and a value beside a comment that is none.
        shared.forged(|doc| {
            put(doc, "new", ada_value.clone().into());
            put(doc, "new\u{1f}range", range.clone());
        }),
        shared.forged(|doc| put(doc, "new", "text".into())),
        shared.forged(|doc| put(doc, "new", another.clone().into())),
        shared.forged(|doc| {
            let reply = another.replace("\"parent\":null", "\"parent\":\"none\"");
            put(doc, "new", reply.into());
        }),
        shared.forged(|doc| put(doc, &format!("{ada}\u{1f}more"), true.into())),
        shared.forged(|doc| put(doc, "none\u{1f}resolved", true.into())),
        shared.forged(|doc| put(doc, &format!("{ada}\u{1f}resolved"), "yes".into())),
        // The own comment, taken away but for its place.
        shared.forged(|doc| doc.get_map(COMMENTS).delete(&mine).unwrap()),
    ];
    for (index, verdict) in forged.into_iter().enumerate() {
        assert_eq!(verdict, Some(false), "forged {index}");
    }
    let edited = shared.forged(|doc| put(doc, &mine, another.clone().into()));
    assert_eq!(edited, Some(true));
    // A reply that says the paragraph ID of another comment, or none that a file may hold.
    let id = |value: &str| {
        let content = CommentContent::parse(value).unwrap();
        content.paragraph_id().unwrap().to_owned()
    };
    let (theirs, own) = (id(&ada_value), id(&my_value));
    let reply = another.replace("\"parent\":null", &format!("\"parent\":\"{ada}\""));
    for (said, wanted) in [
        ("0ABCDEF1", true),
        (theirs.as_str(), false),
        (&theirs.to_lowercase(), false),
        (&own, false),
        ("00000000", false),
        ("80000000", false),
        ("1234", false),
        ("1\\\"/><w:p", false),
    ] {
        let reply = reply.replace(&own, said);
        let verdict = shared.forged(|doc| put(doc, "4d.1", reply.into()));
        assert_eq!(verdict, Some(wanted), "{said}");
    }
    let renamed = my_value.replace(&own, "0ABCDEF1");
    let renamed = shared.forged(|doc| put(doc, &mine, renamed.into()));
    assert_eq!(renamed, Some(false));
}

#[test]
fn operations_on_a_table_that_went_do_not_pass() {
    let mut shared = Shared::new(&["one"]);
    let cell_text = {
        let doc = shared.server.loro();
        let mut found = None;
        doc.get_map(TABLES).for_each(|_, table| {
            let table = table.into_container().unwrap().into_map().unwrap();
            let cells = crate::store::map_at(&table, crate::table::CELLS).unwrap();
            cells.for_each(|_, cell| {
                let cell = cell.into_container().unwrap().into_map().unwrap();
                found = Some(crate::store::text_at(&cell, "text").unwrap().id());
            });
        });
        found.unwrap()
    };
    // Someone types into the cell without tracking while the table goes.
    let other = LoroDoc::new();
    configure(&other);
    let state = shared.server.export_snapshot().unwrap();
    other.import(&state).unwrap();
    let from = other.oplog_vv();
    let text = other.get_container(cell_text.clone()).unwrap();
    text.into_text().unwrap().insert(0, "x").unwrap();
    let update = other.export(loro::ExportMode::updates(&from)).unwrap();
    assert_eq!(shared.verdict(&update), Some(false));
    let gone = {
        let doc = shared.server.loro();
        let id = doc.get_map(TABLES).keys().next().unwrap().to_string();
        doc.get_map(TABLES).delete(&id).unwrap();
        doc.commit();
        doc.get_path_to_container(&cell_text).is_none()
    };
    assert!(gone);
    assert_eq!(shared.verdict(&update), Some(false));
}

/// The document of the room with every change of Bo's rejected, without its comments; none when
/// the edit engine refuses that, as where the mark of the document's last paragraph is one.
fn without_bo(server: &CollabDoc) -> Option<String> {
    let mut source = open_source(&server.export_docx().unwrap()).unwrap();
    let reject = Edit::ReviewAll {
        author: Some("Bo".to_owned()),
        accept: false,
    };
    match source.apply(&[reject], None, HistoryMode::New) {
        Ok(_) => {}
        Err(refused) => {
            assert!(matches!(
                refused,
                Refusal::NotEditable | Refusal::NoSuchParagraph
            ));
            return None;
        }
    }
    Some(dump_stories(&source))
}

#[test]
fn text_typed_within_a_deletion_of_a_namesake_is_not_deleted() {
    let mut shared = Shared::new(&["third one"]);
    sign_in(shared.room.client(0), "Bo", Some(ADA));
    let theirs = replacing(&shared.room.clients[0], (0, 4), "");
    suggest(shared.room.client(0), theirs);
    shared.send(0);
    let within = replacing(&shared.room.clients[1], (2, 2), "ay");
    shared.passes(within);
    let kinds: Vec<_> = (shared.room.clients[1].source().tracked_changes().iter())
        .map(|change| (change.kind, change.text.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (TrackedChangeKind::Deletion, "th".to_owned()),
            (TrackedChangeKind::Insertion, "ay".to_owned()),
            (TrackedChangeKind::Deletion, "ir".to_owned()),
        ]
    );
    shared.room.check();
}

/// [`Shared::merged`] of the suggestion `edit` in the document "one two" with Ada's suggestions
/// "abc" after "one" and to delete "two".
fn of_a_namesake(edit: impl Fn(&SourceDocument) -> Edit) -> (Option<bool>, Vec<Attribution>) {
    let mut shared = Shared::new(&["one two"]);
    for (range, text) in [((4, 7), ""), ((3, 3), "abc")] {
        let theirs = replacing(&shared.room.clients[0], range, text);
        suggest(shared.room.client(0), theirs);
    }
    shared.send(0);
    shared.merged(|source| {
        let edit = edit(source);
        source.apply(&[edit], None, HistoryMode::New).unwrap();
    })
}

#[test]
fn an_agent_suggests_beside_and_within_what_a_namesake_suggested() {
    let place = |source: &SourceDocument, from, to| {
        let first = source.paragraphs()[0];
        if from == to {
            return EditRange::caret(typing(source, first, from));
        }
        EditRange::new(
            position_on(source, first, from, Affinity::After),
            position_on(source, first, to, Affinity::Before),
        )
    };
    // "one" + "abc" + " " + "two" deleted.
    for (from, to, text) in [
        (6, 6, "xyz"),
        (6, 6, "b"),
        (3, 3, "xyz"),
        (3, 3, "abc"),
        (4, 4, "xyz"),
        (5, 5, "b"),
        (7, 7, "xyz"),
        (8, 8, "w"),
        (10, 10, "o"),
        (0, 1, ""),
        (6, 7, ""),
        (0, 1, "a"),
    ] {
        let (verdict, found) = of_a_namesake(|source| Edit::ReplaceText {
            range: place(source, from, to),
            text: text.to_owned(),
        });
        let case = format!("{text:?} from {from} to {to}");
        assert_eq!(verdict, Some(true), "{case}");
        assert!(found.contains(&agent()), "{case}: {found:?}");
        assert!(found.contains(&Attribution::user(ADA)), "{case}: {found:?}");
    }
    let (verdict, _) = of_a_namesake(|source| Edit::SplitParagraph {
        at: place(source, 1, 1).start,
    });
    assert_eq!(verdict, Some(true));
}

#[test]
fn a_split_beside_that_of_a_namesake_is_the_agents_own() {
    let mut shared = Shared::new(&["one two"]);
    let at = range(&shared.room.clients[0], (0, 3), (0, 3)).start;
    suggest(shared.room.client(0), Edit::SplitParagraph { at });
    shared.send(0);
    let (verdict, found) = shared.merged(|source| {
        let at = typing(source, source.paragraphs()[0], 1);
        source
            .apply(&[Edit::SplitParagraph { at }], None, HistoryMode::New)
            .unwrap();
    });
    assert_eq!(verdict, Some(true));
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn a_suggestion_that_an_agent_moves_stays_its_authors() {
    let mut shared = Shared::new(&["one", "two"]);
    let theirs = replacing(&shared.room.clients[0], (3, 3), "abc");
    suggest(shared.room.client(0), theirs);
    shared.send(0);
    let (_, found) = shared.merged(|source| {
        source.set_own_tracking(false);
        let [first, second] = [0, 1].map(|index| source.paragraphs()[index]);
        let delete = Edit::ReplaceText {
            range: EditRange::new(
                position_on(source, first, 3, Affinity::After),
                position_on(source, first, 6, Affinity::Before),
            ),
            text: String::new(),
        };
        let insert = Edit::ReplaceText {
            range: EditRange::caret(typing(source, second, 3)),
            text: "abc".to_owned(),
        };
        source.apply(&[delete], None, HistoryMode::New).unwrap();
        source.set_own_tracking(true);
        source.apply(&[insert], None, HistoryMode::New).unwrap();
    });
    assert_eq!(found, [Attribution::user(ADA)]);
}

/// Whether `edit` stays within paragraphs of `source` that have the same properties: a join of
/// others would take what one of them has, which is no suggestion.
fn joins_equals(source: &SourceDocument, edit: &Edit) -> bool {
    let joined = match edit {
        Edit::MergeParagraphs { first, second } => vec![*first, *second],
        Edit::ReplaceText { range, .. } => source.paragraphs_of(*range).unwrap_or_default(),
        _ => return true,
    };
    let look = |node| {
        let mut held = paragraph_in(source, node).properties;
        held.retain(|key, _| !matches!(key.as_str(), MARK_INSERTED | MARK_DELETED));
        held
    };
    let looks: Vec<_> = joined.into_iter().map(look).collect();
    looks.windows(2).all(|pair| pair[0] == pair[1])
}

/// Runs `edit` on `client`, or an undo (`back`) or a redo without one, and gives why the client
/// refused it.
fn run(client: &mut Client, edit: Option<&Edit>, back: bool, tracked: bool) -> Option<EditRefusal> {
    SourceHost::set_own_tracking(client, tracked);
    let done = match edit {
        Some(edit) => {
            let edits = std::slice::from_ref(edit);
            SourceHost::apply(client, edits, None, HistoryMode::New).map(|_| ())
        }
        None if back => SourceHost::undo(client).map(|_| ()),
        None => SourceHost::redo(client).map(|_| ()),
    };
    SourceHost::set_own_tracking(client, false);
    match done {
        Ok(()) => None,
        Err(CollabError::Engine(refused)) => Some(refused),
        Err(error) => panic!("the edit failed: {error:?}"),
    }
}

/// The first paragraph of the first cell of the first table of `client`, and that cell.
fn first_cell(client: &Client) -> (NodeKey, NodeKey) {
    let source = client.source();
    let table = source.table_elements(tables(source)[0]).unwrap();
    let cell = table.rows[0].cells[0].cell;
    (cell_paragraphs(source, cell)[0], cell)
}

#[test]
fn a_commenter_suggests_a_format_in_a_table_cell() {
    let mut shared = Shared::new(&["one"]);
    let (paragraph, _) = first_cell(&shared.room.clients[1]);
    let at = typing(shared.room.clients[1].source(), paragraph, 0);
    let text = shared.room.clients[1].source().text(paragraph).unwrap();
    let end = EditPosition::new(paragraph, text.text().len(), Affinity::Before);
    shared.passes(Edit::SetRunProperties {
        range: EditRange::new(at, end),
        properties: vec![RunProperty::Bold(Some(true))],
    });
    shared.room.check();
}

#[test]
fn a_commenter_suggests_no_table_rows_or_table_within_a_cell_and_no_row_deletion() {
    let mut shared = Shared::new(&["one"]);
    shared.refused(|client| Edit::InsertRows {
        cell: first_cell(client).1,
        below: true,
        count: 1,
    });
    shared.refused(|client| Edit::InsertTable {
        at: EditPosition::new(first_cell(client).0, 0, Affinity::After),
        table: NewTable::new(1, 2, 2000),
    });
    shared.refused(|client| Edit::InsertTable {
        at: typing(client.source(), body_paragraphs(client.source())[0], 1),
        table: NewTable::new(2, 1, 2000),
    });
    shared.refused(|client| Edit::DeleteRows {
        first: first_cell(client).1,
        last: first_cell(client).1,
    });
    shared.refused(|client| Edit::DeleteTable {
        table: first_cell(client).1,
    });
    shared.refused(|client| Edit::DeleteCells {
        first: first_cell(client).1,
        last: first_cell(client).1,
        deletion: CellDeletion::EntireRows,
    });
    shared.room.check();
}

/// Each structural edit of a table by its controls, on cells of the first row of the first
/// table: `cell`, the first, whose paragraph is `paragraph`, and `other`, the second.
fn structural_table_edits(paragraph: NodeKey, cell: NodeKey, other: NodeKey) -> Vec<Edit> {
    vec![
        Edit::MergeCells {
            first: cell,
            last: other,
        },
        Edit::DistributeColumns {
            first: cell,
            last: other,
        },
        Edit::FitTable {
            table: cell,
            fit: TableFit::Contents,
        },
        Edit::ResizeTable {
            table: cell,
            width: 5000,
        },
        Edit::MoveTable {
            table: cell,
            x: 720,
            y: 0,
        },
        Edit::DeleteRows {
            first: cell,
            last: cell,
        },
        Edit::DeleteColumns {
            first: cell,
            last: cell,
        },
        Edit::DeleteTable { table: cell },
        Edit::InsertTable {
            at: EditPosition::new(paragraph, 0, Affinity::After),
            table: NewTable::new(1, 1, 2000),
        },
        Edit::SplitCells {
            first: cell,
            last: cell,
            columns: 2,
            rows: 2,
            merge: false,
        },
        Edit::SplitCells {
            first: cell,
            last: other,
            columns: 1,
            rows: 1,
            merge: true,
        },
        Edit::DeleteCells {
            first: cell,
            last: cell,
            deletion: CellDeletion::ShiftLeft,
        },
        Edit::DeleteCells {
            first: cell,
            last: cell,
            deletion: CellDeletion::ShiftUp,
        },
        Edit::DeleteCells {
            first: cell,
            last: cell,
            deletion: CellDeletion::EntireRows,
        },
        Edit::DeleteCells {
            first: other,
            last: other,
            deletion: CellDeletion::EntireColumns,
        },
        Edit::SplitTable { cell },
        Edit::SetHeaderRows {
            first: cell,
            last: other,
            repeat: true,
        },
        Edit::SetCellProperties {
            cells: vec![cell],
            properties: vec![CellProperty::TextDirection(Some(
                CellTextDirection::TopToBottom,
            ))],
        },
    ]
}

#[test]
fn a_change_of_a_table_by_its_controls_does_not_pass() {
    let mut shared = Shared::new(&["one"]);
    // Ada makes the columns unequal, so that Distribute Columns changes them.
    let cell = first_cell(&shared.room.clients[0]).1;
    let change = 600;
    edit(
        shared.room.client(0),
        Edit::ResizeTableColumn { cell, change },
    );
    assert!(shared.send(0).is_some(), "Ada's change reaches the room");
    let client = &shared.room.clients[1];
    let (paragraph, cell) = first_cell(client);
    let source = client.source();
    let other = source.table_elements(tables(source)[0]).unwrap().rows[0].cells[1].cell;
    for change in structural_table_edits(paragraph, cell, other) {
        let snapshot = shared.server.export_snapshot().unwrap();
        let mut other = join(&snapshot, 9);
        sign_in(&mut other, "Bo", Some(BO));
        edit(&mut other, change.clone());
        let update = other.take_update().unwrap().unwrap();
        assert_eq!(shared.verdict(&update), Some(false), "{change:?}");
        let client = shared.room.client(1);
        let done = SourceHost::apply(client, &[change], None, HistoryMode::New);
        assert_eq!(done.unwrap_err(), refusal());
    }
    shared.room.check();
}

/// A room in which every copy shows an empty cell whose entry no copy wrote yet, a free slot:
/// Ada adds a row while another editor adds a column, so that the new row has no cell of the
/// new column.
fn with_free_slot() -> Shared {
    let mut shared = Shared::new(&["one"]);
    let mut other = join(&shared.server.export_snapshot().unwrap(), 9);
    let cell = first_cell(&other).1;
    let column = Edit::InsertColumns {
        cell,
        right: true,
        count: 1,
    };
    edit(&mut other, column);
    let column = other.take_update().unwrap().unwrap();
    let cell = first_cell(&shared.room.clients[0]).1;
    let row = Edit::InsertRows {
        cell,
        below: true,
        count: 1,
    };
    edit(shared.room.client(0), row);
    shared.send(0);
    shared.server.apply_update(&column).unwrap();
    for copy in 0..2 {
        shared.room.deliver(copy, std::slice::from_ref(&column));
    }
    shared.room.check();
    shared
}

/// The ID of the table of the shared document `doc` and the key of its free slot.
fn free_slot(doc: &LoroDoc) -> (String, String) {
    let tables = doc.get_map(TABLES);
    let mut ids = Vec::new();
    tables.for_each(|id, _| ids.push(id.to_owned()));
    let [id] = ids.as_slice() else {
        panic!("one table: {ids:?}");
    };
    let cells = map_at(&map_at(&tables, id).unwrap(), CELLS).unwrap();
    let shared = shared_table(&tables, id).unwrap();
    let free: Vec<String> = shared
        .rows
        .iter()
        .flat_map(|row| &row.slots)
        .map(|slot| slot.key.key())
        .filter(|key| map_at(&cells, key).is_none())
        .collect();
    let [key] = free.as_slice() else {
        panic!("one free slot: {free:?}");
    };
    (id.clone(), key.clone())
}

#[test]
fn a_commenter_suggests_text_in_a_cell_whose_entry_no_copy_wrote_yet() {
    let mut shared = with_free_slot();
    let (table, key) = free_slot(shared.server.loro());
    let source = shared.room.clients[1].source();
    let rows = source.table_elements(tables(source)[0]).unwrap().rows;
    let shown: Vec<usize> = rows.iter().map(|row| row.cells.len()).collect();
    assert_eq!(shown, [3, 3], "every copy shows the free slot as a cell");
    let paragraph = cell_paragraphs(source, rows[1].cells[1].cell)[0];
    let at = typing(source, paragraph, 0);
    shared.passes(Edit::ReplaceText {
        range: EditRange::caret(at),
        text: "new".to_owned(),
    });
    let tables_map = shared.server.loro().get_map(TABLES);
    let cells = map_at(&map_at(&tables_map, &table).unwrap(), CELLS).unwrap();
    assert!(
        map_at(&cells, &key).is_some(),
        "the suggestion is the slot's"
    );
    shared.room.check();
    assert!(dump(shared.room.clients[0].source()).contains("\"new\""));
}

#[test]
fn a_free_slot_takes_no_other_entry_from_a_commenter() {
    let mut shared = with_free_slot();
    let (table, key) = free_slot(shared.server.loro());
    let column = CellKey::parse(&key).unwrap().column;
    let stray = CellKey {
        row: "no-such-row".to_owned(),
        column,
    }
    .key();
    let shading = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/>";
    // The slot with properties or a merge of its own, the slot with text that no one tracked,
    // and a cell of a row that the table lacks.
    let forged: [(&str, Option<&str>, &str); 4] = [
        (&key, Some("p"), "\u{2029}"),
        (&key, Some("merge"), "\u{2029}"),
        (&key, None, "evil\u{2029}"),
        (&stray, None, "\u{2029}"),
    ];
    for (cell, extra, text) in forged {
        let verdict = shared.forged(|doc| {
            let tables = doc.get_map(TABLES);
            let cells = map_at(&map_at(&tables, &table).unwrap(), CELLS).unwrap();
            let entry = cells.insert_container(cell, LoroMap::new()).unwrap();
            let story = Story::ensure_in(&entry).unwrap();
            story.text.insert(0, text).unwrap();
            match extra {
                Some("p") => {
                    let properties = entry.insert_container("p", LoroMap::new()).unwrap();
                    properties.insert("w:shd", shading).unwrap();
                }
                Some(name) => entry.insert(name, "x").unwrap(),
                None => {}
            }
        });
        assert_eq!(verdict, Some(false), "{cell:?} {extra:?} {text:?}");
    }
    shared.room.check();
}

/// The random edit of the kind `kind` of `source`, one of the text or of the review; none for an
/// undo and a redo, and when `source` has no place for it.
fn edit_of(kind: usize, seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    match kind {
        0..=1 => None,
        2..=6 => random_edit(seeded, source),
        _ => review_edit(seeded, source),
    }
}

/// A random session of an editor and a commenter.
struct Session {
    shared: Shared,
    /// The updates of the editor that the room holds and the commenter's copy does not yet.
    late: Vec<Vec<u8>>,
    /// The room's document with every change of the commenter rejected.
    rejected: Option<String>,
}

impl Session {
    fn new(guest: bool) -> Self {
        let docx = document(&["first aa", "", "aab", "last"], Some((2, 2)));
        let mut shared = Shared::of(&docx);
        if guest {
            shared.commenter = Attribution::unverified();
            sign_in(shared.room.client(1), "Bo", None);
        }
        let rejected = without_bo(&shared.server);
        Self {
            shared,
            late: Vec::new(),
            rejected,
        }
    }

    /// One step: what the commenter's editor lets through passes the room, unless an edit
    /// crossed it on its way, and whatever passes leaves the document as it was once every
    /// change of the commenter is rejected.
    fn step(&mut self, seeded: &mut Seeded) {
        let from = usize::from(seeded.chance(70));
        let kind = seeded.below(10);
        let client = self.shared.room.client(from);
        let edit = edit_of(kind, seeded, client.source());
        if edit.is_none() && kind > 1 {
            return;
        }
        let tracked = from == 1 || seeded.chance(50);
        let joins = edit
            .as_ref()
            .is_none_or(|edit| joins_equals(client.source(), edit));
        let others = holds_formatting_of_others(client.source(), "Bo");
        let structural = edit.as_ref().is_some_and(changes_a_table);
        let before = structural.then(|| dump(client.source()));
        let refused = run(client, edit.as_ref(), kind == 0, tracked);
        let after = structural.then(|| dump(client.source()));
        let update = self.shared.room.take(from).pop();
        // Every suggestion that the edit engine takes is one that the room takes, but for a
        // change of a table's structure, which the room refuses a commenter.
        let makes_story = edit.as_ref().is_some_and(is_no_suggestion);
        let suggests = from == 1 && (2..=6).contains(&kind) && !makes_story;
        assert!(
            !suggests || !joins || others || structural || refused != Some(EditRefusal::NotAllowed),
            "refused {edit:?}"
        );
        // The commenter's editor takes such a change only when it changes nothing, such as the
        // deletion of a row that is deleted already, and sends nothing then.
        let idle = before == after && update.is_none();
        assert!(
            !suggests || !structural || refused.is_some() || idle,
            "took {edit:?}"
        );
        if let Some(update) = update {
            self.send(from, update, seeded.chance(70), edit.as_ref());
        }
    }

    /// Sends the update `update` of copy `from`, which `edit` made, to the room, which gives an
    /// editor's to the commenter's copy when `soon`.
    fn send(&mut self, from: usize, update: Vec<u8>, soon: bool, edit: Option<&Edit>) {
        let passed = self.shared.verdict(&update) == Some(true);
        if from == 1 && !passed {
            assert!(!self.late.is_empty(), "refused {edit:?}");
            self.join_again();
            return;
        }
        self.shared.server.apply_update(&update).unwrap();
        if from == 1 {
            self.shared.room.deliver(0, &[update]);
            self.deliver();
        } else {
            self.late.push(update);
            if soon {
                self.deliver();
            }
        }
        let rejected = without_bo(&self.shared.server);
        if passed && let (Some(now), Some(before)) = (&rejected, &self.rejected) {
            assert_eq!(now, before, "{edit:?}");
        }
        self.rejected = rejected;
    }

    /// Gives the commenter's copy what the editor sent.
    fn deliver(&mut self) {
        let late = std::mem::take(&mut self.late);
        self.shared.room.deliver(1, &late);
    }

    /// Makes the commenter's copy, whose edit the room refused, one that joins again.
    fn join_again(&mut self) {
        self.late.clear();
        let snapshot = self.shared.server.export_snapshot().unwrap();
        let actor = self.shared.room.clients[1].doc().actor() + 1;
        let mut client = join(&snapshot, actor);
        let account = self.shared.commenter.user_id.clone();
        sign_in(&mut client, "Bo", account.as_deref());
        SourceHost::set_commenting(&mut client, true);
        self.shared.room.clients[1] = client;
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Each number is the seed of one step.
    #[test]
    fn a_commenter_and_the_room_agree(
        guest in any::<bool>(),
        steps in prop::collection::vec(any::<u64>(), 1..40)
    ) {
        let mut session = Session::new(guest);
        for seed in steps {
            session.step(&mut Seeded(seed));
        }
        session.deliver();
        session.shared.room.check();
    }
}

/// The editor suggests that all rows go, and the commenter then deletes one of them, which is
/// deleted already: the steps that the random test above once found.
#[test]
fn a_session_whose_commenter_deletes_a_deleted_row_agrees() {
    let mut session = Session::new(false);
    for seed in [17_795_866_350_157_397_754, 13_193_235_070_481_939_518] {
        session.step(&mut Seeded(seed));
    }
    session.deliver();
    session.shared.room.check();
}

/// A commenter's deletion of a row whose deletion the editor suggested changes nothing and sends
/// nothing. With a row that is not deleted yet, or untracked, it is refused.
#[test]
fn a_commenter_deletes_no_row_beside_or_within_a_suggested_deletion() {
    let mut shared = Shared::of(&document(&["one"], Some((2, 2))));
    let rows = |client: &Client| {
        let source = client.source();
        let rows = source.table_elements(tables(source)[0]).unwrap().rows;
        (rows[0].cells[0].cell, rows[1].cells[0].cell)
    };
    let (first, _) = rows(&shared.room.clients[0]);
    let gone = Edit::DeleteRows { first, last: first };
    suggest(shared.room.client(0), gone);
    assert_eq!(
        shared.send(0),
        Some(false),
        "Ada's deletion is no commenter's"
    );

    let before = dump(shared.room.clients[1].source());
    let (first, _) = rows(&shared.room.clients[1]);
    let again = Edit::DeleteRows { first, last: first };
    attempt(shared.room.client(1), &again).unwrap();
    assert_eq!(dump(shared.room.clients[1].source()), before);
    assert_eq!(shared.send(1), None);

    shared.refused(|client| {
        let (first, last) = rows(client);
        Edit::DeleteRows { first, last }
    });
    // Untracked, the row would leave the document: the editor and the room refuse that.
    let done = SourceHost::apply(shared.room.client(1), &[again], None, HistoryMode::New);
    assert_eq!(done.unwrap_err(), refusal());
    let mut other = join(&shared.server.export_snapshot().unwrap(), 9);
    sign_in(&mut other, "Bo", Some(BO));
    let (first, _) = rows(&other);
    edit(&mut other, Edit::DeleteRows { first, last: first });
    let update = other.take_update().unwrap().unwrap();
    assert_eq!(shared.verdict(&update), Some(false));
    shared.room.check();
}

/// The commenter clears the color that the editor suggested, on text that they themselves then
/// deleted: the editor's suggestion stays, and the edit is refused before it reaches the room.
#[test]
fn formatting_of_others_on_deleted_text_stays() {
    let mut shared = Shared::new(&["one two"]);
    let color = |value: Option<&str>| vec![RunProperty::Color(value.map(str::to_owned))];
    let theirs = styling(&shared.room.clients[0], (0, 3), color(Some("FF0000")));
    suggest(shared.room.client(0), theirs);
    shared.send(0);
    let gone = replacing(&shared.room.clients[1], (0, 5), "");
    shared.passes(gone);
    assert!(holds_formatting_of_others(
        shared.room.clients[1].source(),
        "Bo"
    ));
    let clears = styling(&shared.room.clients[1], (0, 3), color(None));
    let refused = run(shared.room.client(1), Some(&clears), false, true);
    assert_eq!(refused, Some(EditRefusal::NotAllowed));
    shared.room.check();
}

/// The document of the tests of pictures with the commenter Bo.
fn with_pictures() -> Shared {
    Shared::of(&super::objects::file())
}

/// The first drawing of the paragraph `index` of the body of `client`, with its paragraph.
fn drawing_of(client: &Client, index: usize) -> (NodeKey, NodeKey) {
    let source = client.source();
    let paragraph = body_paragraphs(source)[index];
    let elements = source.paragraph_elements(paragraph).unwrap();
    let inline = elements.spans.iter().find_map(|span| span.drawing);
    let floating = elements.floating.first().map(|object| object.drawing);
    (inline.or(floating).unwrap(), paragraph)
}

#[test]
fn a_commenter_changes_no_picture() {
    for index in [0, 1] {
        let count = {
            let (object, paragraph) = drawing_of(&with_pictures().room.clients[1], index);
            super::objects::every_edit(object, paragraph).len()
        };
        for step in 0..count {
            let mut shared = with_pictures();
            let (object, paragraph) = drawing_of(&shared.room.clients[1], index);
            let edits = super::objects::every_edit(object, paragraph);
            // An order needs a floating drawing, and a wrap in line one that floats: the edits
            // that change nothing here are none to refuse.
            let mut other = join(&shared.server.export_snapshot().unwrap(), 8);
            let before = dump(other.source());
            let (object, paragraph) = drawing_of(&other, index);
            let same = super::objects::every_edit(object, paragraph).swap_remove(step);
            let made = SourceHost::apply(&mut other, &[same], None, HistoryMode::New);
            if made.is_err() || dump(other.source()) == before {
                continue;
            }
            // Tracked and direct, the editor and the room both refuse it.
            shared.refused(|client| {
                let (object, paragraph) = drawing_of(client, index);
                super::objects::every_edit(object, paragraph).swap_remove(step)
            });
            let update = other.take_update().unwrap().unwrap();
            assert_eq!(shared.verdict(&update), Some(false), "{:?}", edits[step]);
        }
    }
}

#[test]
fn a_commenter_inserts_no_picture_also_not_by_a_paste() {
    let mut shared = with_pictures();
    shared.refused(|client| super::objects::picture(client.source().start().unwrap(), 4));
    shared.refused(pasted);
    // The host gets no picture to store that the room refused.
    let copied = {
        let mut other = Room::new(&document(&["other"], None), &[1]);
        let at = other.clients[0].source().start().unwrap();
        edit(other.client(0), super::objects::picture(at, 5));
        let (object, _) = drawing_of(&other.clients[0], 0);
        other.clients[0].source().copy_object(object).unwrap()
    };
    shared.refused(|client| Edit::Paste {
        range: EditRange::caret(client.source().start().unwrap()),
        fragment: copied.clone(),
        format: f_office::transaction::PasteFormat::KeepSource,
    });
    assert_eq!(shared.room.client(1).take_new_media(), []);
}

/// The edit that pastes the first picture of the body of `client` at its start.
fn pasted(client: &Client) -> Edit {
    let (object, _) = drawing_of(client, 0);
    Edit::Paste {
        range: EditRange::caret(client.source().start().unwrap()),
        fragment: client.source().copy_object(object).unwrap(),
        format: f_office::transaction::PasteFormat::KeepSource,
    }
}

#[test]
fn a_commenter_suggests_around_a_picture() {
    let mut shared = with_pictures();
    // Text beside a picture, a paragraph split and joined with a floating one in it.
    for index in [0, 1] {
        let place = |shared: &Shared, at| {
            let source = shared.room.clients[1].source();
            typing(source, body_paragraphs(source)[index], at)
        };
        let range = EditRange::caret(place(&shared, 1));
        let text = "typed".to_owned();
        shared.passes(Edit::ReplaceText { range, text });
        let at = place(&shared, 2);
        shared.passes(Edit::SplitParagraph { at });
        let undone = SourceHost::undo(shared.room.client(1));
        assert!(matches!(undone, Ok(Some(_))), "{undone:?}");
        assert_eq!(shared.send(1), Some(true));
    }
    shared.room.check();
    // The deletion of text with a picture in it would delete the picture.
    shared.refused_plain(|client| Edit::ReplaceText {
        range: range(client, (0, 0), (0, 9)),
        text: String::new(),
    });
}

#[test]
fn a_commenter_takes_back_a_deletion_that_a_picture_went_into_at_the_same_time() {
    let mut shared = Shared::new(&["first paragraph"]);
    // Ada puts a picture into "rst parag" while Bo suggests its deletion, neither seeing the
    // other: the picture joins the deletion.
    let at = {
        let source = shared.room.clients[0].source();
        typing(source, body_paragraphs(source)[0], 6)
    };
    edit(shared.room.client(0), super::objects::picture(at, 3));
    let deletion = replacing(&shared.room.clients[1], (2, 11), "");
    attempt(shared.room.client(1), &deletion).unwrap();
    assert_eq!(shared.send(1), Some(true));
    shared.send(0);
    shared.room.check();
    let changes = shared.room.clients[1].source().tracked_changes();
    assert_eq!(changes.len(), 1);
    // Bo takes the suggestion back, the picture with it, and changes no picture.
    let whole = range(&shared.room.clients[1], (0, 0), (0, 16));
    shared.passes(Edit::RejectRevisions {
        range: whole,
        scope: None,
    });
    shared.room.check();
    for client in &shared.room.clients {
        let source = client.source();
        let changes = source.tracked_changes();
        assert!(changes.is_empty(), "{changes:?}");
        let paragraph = body_paragraphs(source)[0];
        let text = source.text(paragraph).unwrap().text().to_owned();
        assert_eq!(text, "first \u{FFFC}paragraph");
    }
}

#[test]
fn an_editor_who_becomes_a_commenter_takes_no_suggested_picture_back() {
    let mut shared = with_pictures();
    SourceHost::set_commenting(shared.room.client(1), false);
    let paste = pasted(&shared.room.clients[1]);
    suggest(shared.room.client(1), paste);
    assert_eq!(shared.send(1), Some(false));
    SourceHost::set_commenting(shared.room.client(1), true);
    shared.refused(|client| Edit::DeleteObject {
        object: drawing_of(client, 0).0,
    });
}

/// A paragraph that the commenter suggests takes the floating picture of the one that it splits,
/// and no second copy of it.
#[test]
fn a_forged_second_picture_in_a_suggested_paragraph_does_not_pass() {
    let mut shared = with_pictures();
    for doubled in [false, true] {
        let verdict = shared.forged(|doc| {
            let (id, held, _) = held_drawing(doc, true);
            let (key, value) = held.split_once('\n').unwrap();
            let maps = doc.get_map(BODY_PARAGRAPHS);
            let own = maps.ensure_mergeable_map(&id).unwrap();
            let new = maps.ensure_mergeable_map("77.0").unwrap();
            // The paragraph's mark, before that of the paragraph that holds the picture.
            let text = doc.get_text(BODY).to_string();
            let mut marks = text.char_indices().filter(|(_, ch)| *ch == PARAGRAPH_MARK);
            let first = marks.next().unwrap().0;
            let at = text[..first].chars().count() + 1;
            let body = doc.get_text(BODY);
            body.insert(at, &PARAGRAPH_MARK.to_string()).unwrap();
            body.mark(at..at + 1, PARAGRAPH_ID, "77.0").unwrap();
            new.insert(MARK_INSERTED, stamp("Bo", &bo(), Some("<w:ins/>")))
                .unwrap();
            new.insert(key, value).unwrap();
            if !doubled {
                own.delete(key).unwrap();
            }
        });
        assert_eq!(verdict, Some(!doubled), "doubled: {doubled}");
    }
}

#[test]
fn a_picture_taken_to_a_suggested_paragraph_without_an_editors_change_does_not_pass() {
    for changed in [false, true] {
        let mut shared = with_pictures();
        if changed {
            let (object, _) = drawing_of(&shared.room.clients[0], 1);
            let text = "an editor's words".to_owned();
            edit(shared.room.client(0), Edit::SetAltText { object, text });
            shared.send(0);
        }
        let verdict = shared.forged(|doc| {
            let (id, held, _) = held_drawing(doc, true);
            let (key, value) = held.split_once('\n').unwrap();
            let maps = doc.get_map(BODY_PARAGRAPHS);
            let own = maps.ensure_mergeable_map(&id).unwrap();
            let new = maps.ensure_mergeable_map("77.0").unwrap();
            let body = doc.get_text(BODY);
            let text = body.to_string();
            let first = text.chars().position(|ch| ch == PARAGRAPH_MARK).unwrap();
            body.insert(first + 1, &PARAGRAPH_MARK.to_string()).unwrap();
            body.mark(first + 1..first + 2, PARAGRAPH_ID, "77.0")
                .unwrap();
            new.insert(MARK_INSERTED, stamp("Bo", &bo(), Some("<w:ins/>")))
                .unwrap();
            new.insert(key, value).unwrap();
            // What the editor changed stays behind in the old paragraph.
            own.delete(key).unwrap();
        });
        assert_eq!(verdict, Some(!changed), "changed: {changed}");
    }
}

/// The value of the mark or the property `key` that `doc` holds of a drawing, with its place: the
/// character of the body, or the paragraph's ID.
fn held_drawing(doc: &LoroDoc, floating: bool) -> (String, String, usize) {
    if floating {
        let mut found = None;
        doc.get_map(BODY_PARAGRAPHS).for_each(|id, paragraph| {
            if let loro::ValueOrContainer::Container(loro::Container::Map(map)) = paragraph {
                for (key, value) in crate::store::string_values(&map) {
                    if crate::drawing::is_floating(&key) {
                        found = Some((id.to_owned(), format!("{key}\n{value}"), 0));
                    }
                }
            }
        });
        return found.unwrap();
    }
    let mut at = 0;
    for item in doc.get_text(BODY).to_delta() {
        let loro::TextDelta::Insert { insert, attributes } = item else {
            continue;
        };
        if let Some(value) = attributes.unwrap_or_default().get(crate::content::OBJECT) {
            let value = crate::store::string_of(Some(value)).unwrap();
            return (String::new(), value, at);
        }
        at += insert.chars().count();
    }
    panic!("the body holds no picture");
}

#[test]
fn forged_operations_on_a_picture_in_its_line_do_not_pass() {
    use crate::content::OBJECT;
    let stamped = stamp("Bo", &bo(), None);
    let mut shared = with_pictures();
    let mut refuses = |said: &str, forge: &dyn Fn(&LoroDoc, &str, usize)| {
        let verdict = shared.forged(|doc| {
            let (_, value, at) = held_drawing(doc, false);
            forge(doc, &value, at);
        });
        assert_eq!(verdict, Some(false), "{said}");
    };
    let mark = |doc: &LoroDoc, at: usize, key: &str, value: &str| {
        doc.get_text(BODY).mark(at..at + 1, key, value).unwrap();
    };
    for part in [
        "size", "reach", "turn", "crop", "alt", "order", "place", "wrap", "picture", "ratio",
        "look",
    ] {
        refuses(part, &|doc, _, at| mark(doc, at, &format!("o/{part}"), "1"));
        // A part beside text that no picture stands for is no part of a suggestion either.
        refuses(part, &|doc, _, _| {
            let text = doc.get_text(BODY);
            text.insert(0, "x").unwrap();
            mark(doc, 0, INSERTED, &stamped);
            mark(doc, 0, &format!("o/{part}"), "1");
        });
    }
    refuses("another picture", &|doc, value, at| {
        mark(doc, at, OBJECT, &value.replace("cx=", "cy="));
    });
    refuses("the same picture written again", &|doc, value, at| {
        mark(doc, at, OBJECT, value);
    });
    refuses("no picture", &|doc, _, at| {
        doc.get_text(BODY).unmark(at..at + 1, OBJECT).unwrap();
    });
    refuses("a suggested deletion", &|doc, _, at| {
        mark(doc, at, crate::stamp::DELETED, &stamped);
    });
    refuses("a deletion", &|doc, _, at| {
        doc.get_text(BODY).delete(at, 1).unwrap();
    });
    refuses("a suggested insertion", &|doc, value, _| {
        doc.get_text(BODY).insert(0, "\u{fffc}").unwrap();
        mark(doc, 0, INSERTED, &stamped);
        mark(doc, 0, OBJECT, value);
    });
    refuses(
        "a change that another operation wins over",
        &|doc, value, at| {
            mark(doc, at, OBJECT, &value.replace("cx=", "cy="));
            mark(doc, at, OBJECT, value);
        },
    );
}

#[test]
fn forged_operations_on_a_floating_picture_do_not_pass() {
    let mut shared = with_pictures();
    let mut refuses = |said: &str, forge: &dyn Fn(&loro::LoroMap, &loro::LoroMap, &str, &str)| {
        let verdict = shared.forged(|doc| {
            let (id, held, _) = held_drawing(doc, true);
            let (key, value) = held.split_once('\n').unwrap();
            let maps = doc.get_map(BODY_PARAGRAPHS);
            let own = maps.ensure_mergeable_map(&id).unwrap();
            let other = crate::store::paragraph_ids(&doc.get_text(BODY))
                .into_iter()
                .find(|other| *other != id)
                .unwrap();
            let other = maps.ensure_mergeable_map(&other).unwrap();
            forge(&own, &other, key, value);
        });
        assert_eq!(verdict, Some(false), "{said}");
    };
    for part in [
        "size", "reach", "turn", "crop", "alt", "order", "place", "wrap", "picture", "ratio",
        "look",
    ] {
        refuses(part, &|own, _, key, _| {
            own.insert(&format!("{key}/{part}"), "1").unwrap();
        });
    }
    for name in ["ins", "del"] {
        let stamped = stamp("Bo", &bo(), None);
        refuses(name, &|own, _, key, _| {
            own.insert(&format!("{key}/{name}"), stamped.as_str())
                .unwrap();
        });
    }
    refuses("another drawing", &|own, _, key, value| {
        own.insert(key, value.replace("cx=", "cy=")).unwrap();
    });
    refuses("a new drawing", &|own, _, _, value| {
        own.insert("d:77.1", value).unwrap();
    });
    refuses("no drawing", &|own, _, key, _| own.delete(key).unwrap());
    refuses("another paragraph", &|own, other, key, value| {
        own.delete(key).unwrap();
        other.insert(key, value).unwrap();
    });
    refuses("two paragraphs", &|_, other, key, value| {
        other.insert(key, value).unwrap();
    });
    refuses(
        "a change that another operation wins over",
        &|own, _, key, value| {
            own.insert(key, value.replace("cx=", "cy=")).unwrap();
            own.insert(key, value).unwrap();
        },
    );
    refuses("a value of another form", &|own, _, key, _| {
        own.insert(key, 1).unwrap();
    });
}
