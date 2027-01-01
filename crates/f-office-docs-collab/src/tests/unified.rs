//! Random sessions that use every feature of a live room at once: editors, a signed-in
//! commenter, guests on a commenter's link, agents whose files the room and an editor's copy
//! merge, and accounts that share a name; text, formatting and paragraphs suggested and typed
//! directly, styles, lists and Word's switch of Track Changes, comments, the review of one card,
//! of a range and of a person, undos and redos, copies that lag, go offline, get an update twice
//! or out of order and join again.
//!
//! The room reads every update as the site does before it takes it: the actors of its
//! operations, whom it names, and whether a commenter may send it. A reader of its own, which
//! rejects in the exported file everything that the sender suggested ([`rejection::without`]),
//! says what the check must find: what passes leaves the document as it was, and what a
//! commenter's editor refuses would not.

mod forgery;
mod plan;
mod rejection;

use std::collections::{BTreeMap, VecDeque};

use f_office::transaction::{Edit, HistoryMode, SourceDocument};
use f_office::{Limits, MarkupMode};
use f_office_docs::editor::{EditRefusal, SourceHost};
use loro::{ExportMode, ID, LoroDoc, LoroValue, TextDelta};

use super::objects::with_pictures;
use super::random::{Seeded, claims_of, is_no_suggestion};
use super::review::{DATE, FIRST_FORM, reviewed, sign_in};
use super::stories::with_stories;
use super::{Client, Room, changes_a_table, document, join};
use crate::attributions::Claims;
use crate::doc::open_source;
use crate::stamp::{DELETED, INSERTED, Stamp, revision_of, revision_value};
use crate::store::{BODY, META, configure, stories, string_of};
use crate::{AgentBatch, Attribution, BatchId, CollabDoc, CollabError};
use plan::{Kind, Plan};
use rejection::{Imported, without};

/// A person of a session: a name, which two accounts may share, the account, none for a guest,
/// and whether they only suggest and comment.
struct Person {
    name: &'static str,
    account: Option<&'static str>,
    comments: bool,
}

impl Person {
    fn attribution(&self) -> Attribution {
        self.account
            .map_or_else(Attribution::unverified, Attribution::user)
    }
}

/// The people of a session, one for each copy.
const PEOPLE: [Person; COPIES] = [
    Person {
        name: "Ada",
        account: Some("user-ada"),
        comments: false,
    },
    Person {
        name: "Bo",
        account: Some("user-bo"),
        comments: false,
    },
    Person {
        name: "Ada",
        account: Some("user-cy"),
        comments: true,
    },
    Person {
        name: "Bo",
        account: None,
        comments: true,
    },
    Person {
        name: "Guest",
        account: None,
        comments: true,
    },
];

/// The copies of a session.
const COPIES: usize = 5;
/// The sessions, each from its own seed.
const SESSIONS: u64 = 16;
/// The threads that run the sessions.
const THREADS: u64 = 8;
/// The steps of a session.
const STEPS: usize = 60;
/// What moved text may hold that is no commenter's to move: a picture, a shape or a note.
const NOT_TEXT: [&str; 4] = ["<w:drawing", "<w:pict", "footnoteRef", "endnoteRef"];
/// The steps between two checkpoints.
const CHECKPOINT: usize = 20;

/// What the sessions of a run reach, whatever the random actors of the agents' batches.
const REACHED: [&str; 8] = [
    "passed",
    "suggested",
    "rightly refused",
    "forged",
    "commenter's agent",
    "editor's agent",
    "withdrawn",
    "walked",
];

/// What a session did, so that a test can tell that it reached each part.
type Tally = BTreeMap<&'static str, usize>;

/// The file that an agent made of a version of the room's document.
struct AgentJob {
    version: Vec<u8>,
    file: Vec<u8>,
    /// Whom the agent writes for, and whether that person only suggests.
    agent: Attribution,
    comments: bool,
}

/// A random session of a room.
struct Session {
    seeded: Seeded,
    room: Room,
    /// The room's own copy.
    server: CollabDoc,
    imported: Imported,
    /// The updates on their way to each copy.
    queues: [VecDeque<Vec<u8>>; COPIES],
    offline: [bool; COPIES],
    jobs: Vec<AgentJob>,
    batches: Vec<BatchId>,
    next_actor: u64,
    tally: Tally,
    /// Whether the document has pictures, which its people edit too.
    pictures: bool,
}

/// The file of a session: one that nobody reviewed, one with a Word user's changes and
/// comments, or one with a Word user's changes of formatting too.
fn first_file(kind: usize) -> Vec<u8> {
    match kind {
        0 => document(&["first aa", "", "third one", "the last"], Some((2, 2))),
        1 => with_stories(&reviewed()),
        _ => {
            let docx = with_stories(&reviewed());
            let mut source = open_source(&docx).unwrap();
            source.set_revision_author(Some("Ada".to_owned()));
            source.set_revision_date(Some(DATE.to_owned()));
            source.set_own_tracking(true);
            let seeded = &mut Seeded(7);
            for _ in 0..4 {
                let plan = Plan {
                    kind: Kind::Format,
                    seed: seeded.next(),
                };
                let _ = source.apply(&plan.edits(&source, "Ada"), None, HistoryMode::New);
            }
            source.write_package(&docx, &Limits::default()).unwrap()
        }
    }
}

/// The shared document of a session: that of a first file, or one of the first form, which
/// rises with its first tracked change.
fn first_state(kind: usize, pictures: bool) -> Vec<u8> {
    if kind == 3 {
        return FIRST_FORM.to_vec();
    }
    let mut file = first_file(kind);
    if pictures {
        file = with_pictures(&file);
    }
    let doc = CollabDoc::from_docx(&file).unwrap();
    doc.export_snapshot().unwrap()
}

/// The copy of `person` of the shared document `state`, with the actor `actor`.
fn joined(state: &[u8], actor: u64, person: &Person) -> Client {
    let mut client = join(state, actor);
    sign_in(&mut client, person.name, person.account);
    SourceHost::set_commenting(&mut client, person.comments);
    client
}

/// The document that `doc` holds once it took `update`.
fn after(doc: &CollabDoc, update: &[u8]) -> CollabDoc {
    let mut after = CollabDoc::load(&doc.export_snapshot().unwrap()).unwrap();
    after.apply_update(update).unwrap();
    after
}

/// The version of `doc` that the first operations of `update` followed.
fn before(doc: &LoroDoc, update: &[u8]) -> CollabDoc {
    let start = LoroDoc::decode_import_blob_meta(update, false)
        .unwrap()
        .partial_start_vv;
    let mut version = doc.oplog_vv();
    for (actor, counter) in start.iter() {
        version.set_end(ID::new(*actor, *counter));
    }
    let earlier = doc.fork_at(&doc.vv_to_frontiers(&version)).unwrap();
    CollabDoc::load(&earlier.export(ExportMode::Snapshot).unwrap()).unwrap()
}

/// Runs `edits` on `client`, tracked when `tracked`, and gives why it refused them.
fn run(client: &mut Client, edits: &[Edit], tracked: bool) -> Result<(), EditRefusal> {
    SourceHost::set_own_tracking(client, tracked);
    let done = SourceHost::apply(client, edits, None, HistoryMode::New);
    SourceHost::set_own_tracking(client, false);
    taken(done)
}

/// Why the edit engine or the gate of a commenter refused `done`; any other error fails.
fn taken<T>(done: Result<T, CollabError>) -> Result<(), EditRefusal> {
    match done {
        Ok(_) => Ok(()),
        Err(CollabError::Engine(refused)) => Err(refused),
        Err(error) => panic!("the edit failed: {error:?}"),
    }
}

impl Session {
    fn new(seed: u64, pictures: bool) -> Self {
        let state = first_state(usize::try_from(seed % 4).unwrap(), pictures);
        let mut room = Room {
            files: Vec::new(),
            clients: Vec::new(),
        };
        for (actor, person) in (1..).zip(&PEOPLE) {
            room.clients.push(joined(&state, actor, person));
        }
        let server = CollabDoc::load(&state).unwrap();
        let imported = Claims::of(server.loro()).unwrap().imported().clone();
        Self {
            seeded: Seeded(0x0417_1ED0 + seed),
            room,
            server,
            imported,
            queues: Default::default(),
            offline: [false; COPIES],
            jobs: Vec::new(),
            batches: Vec::new(),
            next_actor: 100,
            tally: Tally::new(),
            pictures,
        }
    }

    /// A random plan of a person or an agent.
    fn plan(&mut self) -> Plan {
        if self.pictures {
            Plan::with_pictures(&mut self.seeded)
        } else {
            Plan::random(&mut self.seeded)
        }
    }

    /// Gives the room's own copy the pictures that the copies stored, and takes those of the
    /// agents whose files it merged.
    fn store_pictures(&mut self) {
        let new = self.server.take_new_media();
        self.room
            .files
            .extend(new.into_iter().map(|file| file.data));
        if !self.server.missing_media().is_empty() {
            for file in &self.room.files {
                self.server.add_media(file);
            }
        }
    }

    /// Gives `doc`, a copy of the room's document, the pictures that the room stores.
    fn give_pictures(&self, doc: &mut CollabDoc) {
        for file in &self.room.files {
            doc.add_media(file);
        }
    }

    fn count(&mut self, what: &'static str) {
        *self.tally.entry(what).or_default() += 1;
    }

    /// Whether copy `copy` holds every operation that the room holds.
    fn is_current(&self, copy: usize) -> bool {
        let held = self.room.clients[copy].doc().loro().oplog_vv();
        self.server.loro().oplog_vv() <= held
    }

    /// The document of the room without what `who` suggested and said.
    fn without(&self, who: &Attribution) -> Option<String> {
        without(&self.server, who, &self.imported)
    }

    /// What the room's check says of the update `update` of `who`, which leaves the room's
    /// document as it is. What it lets through takes nothing away but what `who` made, and adds
    /// nothing else.
    fn judge(&mut self, update: &[u8], who: &Attribution, said: &str) -> bool {
        let version = self.server.export_version();
        let verdict = self.server.check_commenter_update(update, who).unwrap();
        assert_eq!(self.server.export_version(), version);
        let verdict = verdict.expect("the room holds what an update follows");
        if verdict {
            let old = self.without(who);
            let new = without(&after(&self.server, update), who, &self.imported);
            if let (Some(old), Some(new)) = (old, new) {
                assert!(
                    old == new,
                    "the room let {who:?} change more: {said}{}",
                    differing(&old, &new)
                );
                self.count("passed");
            }
        }
        verdict
    }

    /// Checks that the update `update` names no one of `owners`' neighbors as the author of
    /// something, by the room's document, or by `seen`, the one that its sender saw, where
    /// someone else typed at the same time into the text that an undo brings back.
    fn check_claims(
        &mut self,
        update: &[u8],
        owners: &[Attribution],
        seen: impl FnOnce() -> CollabDoc,
    ) {
        let own = |claims: &[Attribution]| claims.iter().all(|claim| owners.contains(claim));
        let claims = claims_of(&mut self.server, update);
        if !own(&claims) {
            let claims = claims_of(&mut seen(), update);
            assert!(own(&claims), "{owners:?} name {claims:?}");
        }
    }

    /// Gives the update `update`, which the room took, to every copy but `from`.
    fn broadcast(&mut self, from: Option<usize>, update: &[u8]) {
        for to in (0..COPIES).filter(|&to| Some(to) != from) {
            self.queues[to].push_back(update.to_vec());
            if self.seeded.chance(4) {
                self.queues[to].push_back(update.to_vec());
            }
        }
    }

    /// Hands what copy `from` made to the room, which reads it and takes it, or makes a
    /// commenter whose update crossed another one join again. `agent` is the batch that the copy
    /// merged since.
    fn send(&mut self, from: usize, said: &str, agent: Option<&BatchId>) {
        let current = self.is_current(from);
        for update in self.room.take(from) {
            let person = &PEOPLE[from];
            let who = person.attribution();
            let actors = self.server.update_actors(&update).unwrap().unwrap();
            let own = self.room.clients[from].doc().actor();
            assert!(!actors.is_empty(), "{said}");
            assert!(
                actors
                    .iter()
                    .all(|actor| *actor == own || agent.is_some_and(|batch| batch.actor == *actor)),
                "{actors:?} for {own}: {said}"
            );
            let mut owners = vec![who.clone()];
            if agent.is_some() {
                owners.push(editors_agent());
            }
            let doc = self.room.clients[from].doc().loro().clone();
            self.check_claims(&update, &owners, || before(&doc, &update));
            let verdict = self.judge(&update, &who, said);
            if person.comments && !verdict {
                assert!(!current, "the room refuses {who:?}: {said}");
                let seen = before(&doc, &update).check_commenter_update(&update, &who);
                assert_eq!(seen, Ok(Some(true)), "what {who:?} saw refuses: {said}");
                self.count("crossed");
                self.join_again(from);
                return;
            }
            self.server.apply_update(&update).unwrap();
            self.store_pictures();
            self.broadcast(Some(from), &update);
        }
    }

    /// Makes copy `copy` one that joins the room now.
    fn join_again(&mut self, copy: usize) {
        self.queues[copy].clear();
        self.next_actor += 1;
        let state = self.server.export_snapshot().unwrap();
        self.room.clients[copy] = joined(&state, self.next_actor, &PEOPLE[copy]);
    }

    /// One random step.
    fn step(&mut self) {
        let copy = self.seeded.below(COPIES);
        match self.seeded.below(40) {
            0..18 => self.edit(copy),
            18..26 => self.deliver(copy),
            26..28 => self.walk(copy, true),
            28 => self.walk(copy, false),
            29..32 => self.agent(),
            32 => self.undo_batch(),
            33 => self.offline[copy] = !self.offline[copy],
            34 => self.show(copy),
            35 if self.seeded.chance(40) => self.join_again(copy),
            _ => self.forge(),
        }
    }

    /// A random edit of copy `copy`: tracked for a commenter, and half of the time for an
    /// editor. What the editor of a commenter refuses, the room refuses from another one, for a
    /// change that is more than a suggestion.
    fn edit(&mut self, copy: usize) {
        let person = &PEOPLE[copy];
        let plan = self.plan();
        let tracked = person.comments || self.seeded.chance(50);
        let current = self.is_current(copy);
        let client = self.room.client(copy);
        let edits = plan.edits(client.source(), person.name);
        if edits.is_empty() {
            return;
        }
        let said = format!("{edits:?}");
        match run(client, &edits, tracked) {
            Ok(()) => self.count(if person.comments {
                "suggested"
            } else {
                "edited"
            }),
            Err(EditRefusal::NotAllowed) => {
                assert!(person.comments);
                self.count("refused");
                let shows = client_shows(&self.room.clients[copy]);
                if current && shows {
                    self.check_refusal(copy, plan, &edits);
                }
            }
            Err(_) => self.count("not editable"),
        }
        self.send(copy, &said, None);
    }

    /// Checks that the room refuses `plan`, which the editor of copy `copy` refused, from an
    /// editor that does not, and that the change takes more than a suggestion does, but for a
    /// change of a table's structure, which the room refuses a commenter also as a suggestion.
    fn check_refusal(&mut self, copy: usize, plan: Plan, refused: &[Edit]) {
        if refused.iter().any(is_no_suggestion) {
            // The rejection of a commenter's note would leave the text as it was, but a new
            // story is not theirs to make.
            return;
        }
        let said = &format!("{refused:?}");
        let person = &PEOPLE[copy];
        let who = person.attribution();
        let mut other = joined(&self.server.export_snapshot().unwrap(), 99, person);
        SourceHost::set_commenting(&mut other, false);
        let edits = plan.edits(other.source(), person.name);
        let edits = naming_the_same_comments(edits, refused, (&self.room.clients[copy], &other));
        let brings = |edit: &Edit| {
            matches!(edit, Edit::Paste { fragment, .. } if NOT_TEXT
                .iter()
                .any(|element| fragment.ooxml.contains(element)))
        };
        let named = plan.kind == Kind::Object || refused.iter().any(brings);
        // Copied text holds the numbers that each copy gives its tracked changes.
        let pastes = refused
            .iter()
            .any(|edit| matches!(edit, Edit::Paste { .. }));
        if !named && !pastes {
            assert_eq!(unnamed(&edits), unnamed(refused), "the copies are the same");
        }
        let done = run(&mut other, &edits, true);
        let update = other.take_update().unwrap();
        if named && update.is_none() {
            // The files and the numbers of the pictures are of the copy alone, so that the same plan
            // may choose another picture there.
            return;
        }
        done.unwrap();
        let update = update.unwrap();
        assert!(
            !self.judge(&update, &who, said),
            "only the editor refuses {said}"
        );
        if named {
            // The rejection of a suggested picture leaves the text as it was, but no picture is a
            // commenter's to change, or to move with the text around it.
            self.count("picture refused");
            return;
        }
        if holds_deleted_by_others(self.server.loro(), &who) {
            // Text of theirs that another person suggested to delete is not theirs to take back,
            // while its rejection leaves nothing of it.
            self.count("not theirs to take back");
            return;
        }
        let old = self.without(&who);
        let new = without(&after(&self.server, &update), &who, &self.imported);
        if let (Some(old), Some(new)) = (old, new) {
            let structural = refused.iter().any(changes_a_table);
            assert!(
                structural || old != new,
                "refused a suggestion of {who:?}: {said}"
            );
            self.count("rightly refused");
        }
    }

    /// Undoes (`back`) or redoes a step of copy `copy`.
    fn walk(&mut self, copy: usize, back: bool) {
        let client = self.room.client(copy);
        let done = if back {
            SourceHost::undo(client)
        } else {
            SourceHost::redo(client)
        };
        match taken(done) {
            Ok(()) => self.count("walked"),
            Err(refused) => {
                assert_eq!(refused, EditRefusal::NotAllowed, "a step of copy {copy}");
                assert!(PEOPLE[copy].comments);
                self.count("walk refused");
            }
        }
        self.send(copy, if back { "undo" } else { "redo" }, None);
    }

    /// Gives copy `copy` some of the updates on their way to it, at times out of order.
    fn deliver(&mut self, copy: usize) {
        if self.offline[copy] {
            return;
        }
        for _ in 0..=self.seeded.below(6) {
            let waiting = self.queues[copy].len().min(3);
            if waiting == 0 {
                return;
            }
            let at = if self.seeded.chance(90) {
                0
            } else {
                self.seeded.below(waiting)
            };
            let update = self.queues[copy].remove(at).unwrap();
            self.room.client(copy).apply_update(&update).unwrap();
        }
        if self.pictures && self.seeded.chance(60) {
            self.room.fetch(copy);
        }
    }

    /// Makes copy `copy` show its tracked changes, or hide them, or show the original.
    fn show(&mut self, copy: usize) {
        let modes = [
            MarkupMode::InlineMarkup,
            MarkupMode::NoMarkup,
            MarkupMode::Original,
        ];
        let mode = modes[self.seeded.below(modes.len())];
        SourceHost::set_markup_mode(self.room.client(copy), mode).unwrap();
    }

    /// Gives an agent the room's file, or merges what one made of an earlier one.
    fn agent(&mut self) {
        if self.jobs.is_empty() || self.seeded.chance(30) {
            let comments = self.seeded.chance(60);
            let version = self.server.export_version();
            let docx = self.server.export_docx().unwrap();
            let file = self.agents_file(&docx, comments);
            let agent = if comments {
                commenters_agent()
            } else {
                editors_agent()
            };
            self.jobs.push(AgentJob {
                version,
                file,
                agent,
                comments,
            });
            return;
        }
        let job = self.jobs.remove(0);
        if job.comments {
            self.merge_in_the_room(&job);
        } else if self.seeded.chance(50) {
            let batch = merge(&mut self.server, &job);
            self.store_pictures();
            self.broadcast(None, &batch.change.update);
            self.count("editor's agent in the room");
        } else if self.is_known(0, &job.version) {
            let (batch, _) = self
                .room
                .client(0)
                .merge_agent_docx(&job.version, &job.file, &job.agent)
                .unwrap();
            self.send(0, "a batch", Some(&batch.id));
            self.batches.push(batch.id);
            self.count("editor's agent");
        }
    }

    /// Whether copy `copy` holds the version `version`.
    fn is_known(&self, copy: usize, version: &[u8]) -> bool {
        let doc = self.room.clients[copy].doc().loro();
        let version = loro::Frontiers::decode(version).unwrap();
        doc.frontiers_to_vv(&version).is_some()
    }

    /// The file that an agent makes of `docx`, under a name that others may have: suggestions
    /// and comments alone for the agent of a commenter.
    fn agents_file(&mut self, docx: &[u8], comments: bool) -> Vec<u8> {
        let name = ["Helper", "Ada", "Bo"][self.seeded.below(3)];
        let mut source: SourceDocument = open_source(docx).unwrap();
        source.set_revision_author(Some(name.to_owned()));
        source.set_revision_date(Some(DATE.to_owned()));
        source.set_own_tracking(comments || self.seeded.chance(50));
        for _ in 0..=self.seeded.below(4) {
            let plan = if comments && self.seeded.chance(90) {
                Plan::suggestion(&mut self.seeded)
            } else {
                self.plan()
            };
            let edits = plan.edits(&source, name);
            let _ = source.apply(&edits, None, HistoryMode::New);
        }
        source.write_package(docx, &Limits::default()).unwrap()
    }

    /// Merges the file of `job`, of a commenter's agent, in the room itself once the room's
    /// check of the merge on a copy lets it through.
    fn merge_in_the_room(&mut self, job: &AgentJob) {
        let mut copy = CollabDoc::load(&self.server.export_snapshot().unwrap()).unwrap();
        let batch = merge(&mut copy, job);
        let update = batch.change.update;
        let owners = [job.agent.clone()];
        self.check_claims(&update, &owners, || before(copy.loro(), &update));
        if !self.judge(&update, &job.agent, "an agent's file") {
            self.count("agent refused");
            return;
        }
        let batch = merge(&mut self.server, job);
        self.broadcast(None, &batch.change.update);
        self.count("commenter's agent");
    }

    /// Undoes a batch of the editor's agent in the copy that merged it.
    fn undo_batch(&mut self) {
        let Some(batch) = self.batches.pop() else {
            return;
        };
        if self.room.clients[0].doc().holds_batch(&batch) {
            self.room.client(0).undo_agent_batch(&batch).unwrap();
            self.send(0, "the undo of a batch", None);
            self.count("batch undone");
        }
    }

    /// Checks that the room refuses operations that no commenter's editor writes, also beside a
    /// suggestion that it takes.
    fn forge(&mut self) {
        let by = Attribution::user("user-mallory");
        let kinds = forgery::KINDS + if self.pictures { forgery::PICTURES } else { 0 };
        let kind = self.seeded.below(kinds);
        let doc = LoroDoc::new();
        configure(&doc);
        doc.import(&self.server.export_snapshot().unwrap()).unwrap();
        doc.set_peer_id(77).unwrap();
        let from = doc.oplog_vv();
        if !forgery::forge(kind, &mut self.seeded, &doc, &by) {
            return;
        }
        if self.seeded.chance(40) {
            let stamp = Stamp {
                author_name: "Ada".to_owned(),
                date: DATE.to_owned(),
                ..Stamp::default()
            };
            let text = doc.get_text(BODY);
            text.insert(0, "x").unwrap();
            text.mark(0..1, INSERTED, revision_value(&stamp.by(&by), None))
                .unwrap();
        }
        doc.commit();
        let update = doc.export(ExportMode::updates(&from)).unwrap();
        let version = self.server.export_version();
        let verdict = self.server.check_commenter_update(&update, &by);
        assert_eq!(verdict, Ok(Some(false)), "the forgery {kind} passes");
        assert_eq!(self.server.export_version(), version);
        self.count(if kind < forgery::KINDS {
            "forged"
        } else {
            "picture forged"
        });
    }

    /// Gives every copy the updates on their way to it, and checks that each holds the
    /// room's document, writes the same file and opens it again as that document; then that a
    /// commenter who takes everything back leaves the file byte for byte. Gives the file.
    fn checkpoint(&mut self) -> Vec<u8> {
        self.offline = [false; COPIES];
        self.store_pictures();
        let missing = self.server.missing_media();
        assert!(missing.is_empty(), "no one stored {missing:?}");
        let state = held(&self.server);
        let docx = self.server.export_docx().unwrap();
        for copy in 0..COPIES {
            let client = &mut self.room.clients[copy];
            for update in self.queues[copy].drain(..) {
                client.apply_update(&update).unwrap();
            }
            self.room.fetch(copy);
            let client = &self.room.clients[copy];
            let versions = [client.doc(), &self.server].map(|doc| doc.loro().oplog_vv());
            assert!(
                versions[0] == versions[1],
                "copy {copy} lacks operations: {versions:?}"
            );
            assert!(!client.doc().has_new_operations());
            assert_eq!(held(client.doc()), state, "copy {copy}");
            assert!(client.doc().export_docx().unwrap() == docx, "copy {copy}");
        }
        self.room.check();
        self.check_withdrawal(&docx);
        docx
    }

    /// A new copy of `person` of the room's document `state`, which shows the room's file `docx`.
    fn new_copy(&self, state: &[u8], person: &Person, docx: &[u8]) -> Client {
        let mut client = joined(state, 98, person);
        let files = self.room.files.iter().map(|file| &**file);
        client.add_media(files).unwrap();
        assert_eq!(
            super::dump(client.source()),
            super::dump(&open_source(docx).unwrap()),
            "a copy that joins shows the room's file"
        );
        client
    }

    /// Checks that a new commenter whose suggestions, formatting and comments all pass, and who
    /// then takes them back, leaves the file `docx` of the room byte for byte.
    fn check_withdrawal(&mut self, docx: &[u8]) {
        let person = Person {
            name: "Zoe",
            account: Some("user-zoe"),
            comments: true,
        };
        let who = person.attribution();
        let state = self.server.export_snapshot().unwrap();
        let mut room = CollabDoc::load(&state).unwrap();
        self.give_pictures(&mut room);
        let mut client = self.new_copy(&state, &person, docx);
        let mut take = |client: &mut Client, said: &str| {
            if let Some(update) = client.take_update().unwrap() {
                let verdict = room.check_commenter_update(&update, &who);
                assert_eq!(verdict, Ok(Some(true)), "{said}");
                room.apply_update(&update).unwrap();
            }
        };
        for index in 0..6 {
            let mut plan = Plan::suggestion(&mut self.seeded);
            if index == 3 {
                plan.kind = Kind::Review;
            }
            let edits = plan.edits(client.source(), "Zoe");
            // The state of a thread is anyone's, and stays.
            if edits
                .iter()
                .any(|edit| matches!(edit, Edit::ResolveComment { .. }))
            {
                continue;
            }
            let _ = run(&mut client, &edits, true);
            take(&mut client, &format!("{edits:?}"));
        }
        loop {
            let threads = client.source().comment_threads();
            let mut said = threads
                .iter()
                .flat_map(|thread| thread.replies.iter().chain([&thread.comment]));
            let Some(own) = said.find(|comment| comment.author == "Zoe") else {
                break;
            };
            let comment = own.id.clone();
            run(&mut client, &[Edit::DeleteComment { comment }], true).unwrap();
            take(&mut client, "a comment taken back");
        }
        let reject = Edit::ReviewAll {
            author: Some("Zoe".to_owned()),
            accept: false,
        };
        if let Err(refused) = run(&mut client, &[reject], true) {
            assert_ne!(
                refused,
                EditRefusal::NotAllowed,
                "{}",
                super::dump(client.source())
            );
            self.count("kept");
            return;
        }
        take(&mut client, "everything taken back");
        let left = room.export_docx().unwrap();
        assert_eq!(
            super::dump(&open_source(&left).unwrap()),
            super::dump(&open_source(docx).unwrap())
        );
        assert!(left == docx, "{}", difference(docx, &left));
        self.count("withdrawn");
    }
}

/// Whether `doc` holds text that `who` suggested to insert and another person to delete.
fn holds_deleted_by_others(doc: &LoroDoc, who: &Attribution) -> bool {
    stories(doc).iter().any(|story| {
        story.text.to_delta().into_iter().any(|item| {
            let TextDelta::Insert { attributes, .. } = item else {
                return false;
            };
            let marks = attributes.unwrap_or_default();
            let by = |key: &str| {
                let value = string_of(marks.get(key))?;
                Some(revision_of(&value)?.0.attribution())
            };
            by(INSERTED).as_ref() == Some(who) && by(DELETED).is_some_and(|other| other != *who)
        })
    })
}

/// The lines in which `old` and `new` differ.
fn differing(old: &str, new: &str) -> String {
    let lines = |one: &str, other: &str| {
        let own = one
            .lines()
            .filter(|line| !other.lines().any(|held| held == *line));
        own.collect::<Vec<_>>().join("\n")
    };
    format!(
        "\nbefore:\n{}\nafter:\n{}",
        lines(old, new),
        lines(new, old)
    )
}

/// The first part in which the files `old` and `new` differ, with what each holds there.
fn difference(old: &[u8], new: &[u8]) -> String {
    let limits = f_office_opc::Limits::default();
    let [old, new] = [old, new].map(|docx| f_office_opc::Package::open(docx, &limits).unwrap());
    let read = |package: &f_office_opc::Package, name: &str| {
        package
            .part(name)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    };
    old.part_names()
        .chain(new.part_names())
        .find(|name| read(&old, name) != read(&new, name))
        .map_or_else(
            || "the same parts".to_owned(),
            |name| {
                let [old, new] =
                    [&old, &new].map(|package| read(package, name).unwrap_or_default());
                let same = old
                    .char_indices()
                    .zip(new.chars())
                    .take_while(|((_, one), other)| one == other)
                    .count();
                let around = |text: &str| -> String {
                    text.chars()
                        .skip(same.saturating_sub(200))
                        .take(600)
                        .collect()
                };
                format!("{name}:\n{}\n{}", around(&old), around(&new))
            },
        )
}

/// What the shared document `doc` holds, without the bytes of its first version.
fn held(doc: &CollabDoc) -> BTreeMap<String, String> {
    let LoroValue::Map(roots) = doc.loro().get_deep_value() else {
        panic!("a shared document holds a map");
    };
    let mut held = BTreeMap::new();
    for (root, value) in roots.iter() {
        match value {
            LoroValue::Map(values) => held.extend(
                values
                    .iter()
                    .filter(|(key, _)| (root.as_str(), key.as_str()) != (META, "base"))
                    .map(|(key, value)| (format!("{root}/{key}"), format!("{value:?}"))),
            ),
            value => {
                held.insert(root.clone(), format!("{value:?}"));
            }
        }
    }
    held
}

/// `edits` without the names that one copy alone gives its nodes and its comments.
fn unnamed(edits: &[Edit]) -> String {
    let said = format!("{edits:?}");
    let mut parts = said.split("NodeKey(");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.trim_start_matches(|ch: char| ch.is_ascii_digit()));
    }
    match out.split_once("comment: \"") {
        Some((start, rest)) => {
            format!("{start}{}", rest.trim_start_matches(|ch: char| ch != '"'))
        }
        None => out,
    }
}

/// The comment or the reply that `edit` names, by its ID in the source.
fn comment_of(edit: &mut Edit) -> Option<&mut String> {
    match edit {
        Edit::ReplyToComment { comment, .. }
        | Edit::ResolveComment { comment, .. }
        | Edit::DeleteComment { comment }
        | Edit::MoveComment { comment, .. } => Some(comment),
        _ => None,
    }
}

/// The edits `edits` of the copy `to` that a plan made, which the edits `refused` of the copy
/// `from` made of the same plan, with each comment named by the one that `refused` names: the
/// copies list the same comments in other orders, so that a plan picks another one in each.
fn naming_the_same_comments(
    mut edits: Vec<Edit>,
    refused: &[Edit],
    (from, to): (&Client, &Client),
) -> Vec<Edit> {
    let ids: Vec<String> = to
        .source()
        .comment_threads()
        .iter()
        .flat_map(|thread| std::iter::once(&thread.comment).chain(&thread.replies))
        .map(|comment| comment.id.clone())
        .collect();
    for (edit, mine) in edits.iter_mut().zip(refused) {
        let mut mine = mine.clone();
        let (Some(slot), Some(mine)) = (comment_of(edit), comment_of(&mut mine)) else {
            continue;
        };
        let Some(shared) = from.shared_comment_id(mine) else {
            continue;
        };
        if let Some(found) = ids
            .iter()
            .find(|id| to.shared_comment_id(id).as_ref() == Some(&shared))
        {
            slot.clone_from(found);
        }
    }
    edits
}

/// Whether `client` shows the text that the room holds.
fn client_shows(client: &Client) -> bool {
    client.source().shown().is_none()
}

/// Merges the file of `job` into `doc`.
fn merge(doc: &mut CollabDoc, job: &AgentJob) -> AgentBatch {
    doc.merge_agent_docx(&job.version, &job.file, &job.agent)
        .unwrap()
}

/// The agent of the editor Ada.
fn editors_agent() -> Attribution {
    Attribution::agent("user-ada", "connector")
}

/// The agent of the commenter who shares Ada's name.
fn commenters_agent() -> Attribution {
    Attribution::agent("user-cy", "connector")
}

/// Runs the session of seed `seed`, of a document with pictures where `pictures`, checks each of
/// its checkpoints and gives what it did.
fn run_session(seed: u64, pictures: bool) -> Tally {
    let mut session = Session::new(seed, pictures);
    for step in 1..=STEPS {
        session.step();
        if step % CHECKPOINT == 0 {
            let docx = session.checkpoint();
            let kind = if pictures { "all" } else { "unified" };
            super::random::keep_checkpoint(kind, seed, step, &docx);
        }
    }
    session.tally
}

/// Runs the sessions of the seeds below `count` at the same time, on [`THREADS`] threads, and
/// gives what they did; their documents have pictures where `pictures`.
fn run_all(count: u64, pictures: bool) -> Tally {
    let done: Vec<(u64, Option<Tally>)> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..THREADS)
            .map(|part| {
                scope.spawn(move || {
                    (part..count)
                        .step_by(usize::try_from(THREADS).unwrap())
                        .map(|seed| {
                            (
                                seed,
                                std::panic::catch_unwind(|| run_session(seed, pictures)).ok(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    });
    let mut whole = Tally::new();
    for (what, count) in done
        .iter()
        .filter_map(|(_, tally)| tally.as_ref())
        .flatten()
    {
        *whole.entry(what).or_default() += count;
    }
    let failed: Vec<u64> = done
        .iter()
        .filter(|(_, tally)| tally.is_none())
        .map(|(seed, _)| *seed)
        .collect();
    assert_eq!(failed, [0; 0], "the seeds of the sessions that failed");
    whole
}

#[test]
fn unified_sessions_end_with_one_document_and_no_wrong_verdict() {
    let whole = run_all(SESSIONS, false);
    for reached in REACHED {
        assert!(
            whole.contains_key(reached),
            "no session {reached}: {whole:?}"
        );
    }
}

#[test]
fn unified_sessions_with_pictures_end_with_one_document_and_no_wrong_verdict() {
    let whole = run_all(SESSIONS, true);
    for reached in REACHED.iter().chain(&["picture refused", "picture forged"]) {
        assert!(
            whole.contains_key(reached),
            "no session {reached}: {whole:?}"
        );
    }
}

#[test]
#[ignore = "takes minutes: run it after a change of the crate"]
fn many_unified_sessions_end_with_one_document_and_no_wrong_verdict() {
    println!("{:?}", run_all(640, false));
}

#[test]
#[ignore = "takes minutes: run it after a change of the crate"]
fn many_unified_sessions_with_pictures_end_with_one_document_and_no_wrong_verdict() {
    println!("{:?}", run_all(640, true));
}

#[test]
#[ignore = "runs the sessions of the seeds that a variable names"]
fn the_named_unified_sessions_with_pictures() {
    for seed in super::random::named_seeds() {
        let passed = std::panic::catch_unwind(|| run_session(seed, true)).is_ok();
        println!("seed {seed} passed: {passed}");
    }
}

/// A suggestion or its review beside a picture or a text box made another element of it, so that
/// the copy wrote it as a new one, which the room refuses from a commenter.
#[test]
fn a_review_beside_a_picture_writes_no_picture() {
    for seed in [124, 397, 417] {
        run_session(seed, true);
    }
}
