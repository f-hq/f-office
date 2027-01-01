//! The owner of the editor's source in a live room (**Room client**): it hands each edit to the
//! source's own host, writes the commit into the shared document, makes the source hold the
//! updates of the other copies outside the history of the source, and undoes and redoes this
//! copy's own edits through the shared document, so that an undo never takes back what another
//! person wrote.

use std::collections::{BTreeMap, BTreeSet};

use f_office::transaction::{
    Commit, Edit, EditPosition, EditRange, HistoryMode, HistoryPlace, NodeKey, SourceDocument,
    ThreadComment, TrackedChange,
};
use f_office::{HeadingSection, MarkupMode};
use f_office_docs::editor::{EditRefusal, SourceHost};
use loro::{LoroDoc, UndoManager};

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost};
use crate::delta::CollabDelta;
use crate::doc::{AgentBatch, BatchId, CollabDoc, FORM_ORIGIN};
use crate::marked::{MarkedHistory, Place};
use crate::media::{MediaFile, MediaName};
use crate::stamp::{Attribution, public_name};

/// The most undos in a row that skip steps that changed nothing before an undo gives up.
const SKIPPED_STEPS: usize = 64;

/// The binary digits of the count of the IDs of the block of new IDs of each copy.
const ID_BLOCK_BITS: u32 = 10;

/// The count of the IDs of the block of new IDs of each copy, 1024.
const ID_BLOCK: u32 = 1 << ID_BLOCK_BITS;

/// The count of the blocks of new IDs, so that every ID of the last block stays below 2^31,
/// above which a 32-bit signed number cannot hold it.
const ID_BLOCKS: u64 = (1 << (31 - ID_BLOCK_BITS)) - 1;

/// The first ID of the lists, the abstract lists and the comments that the copy of `actor` adds:
/// the start of a block of [`ID_BLOCK`] IDs that the actor picks, so that copies that add
/// them at the same time, also offline, take IDs of their own. Two copies share a block only
/// when their actors leave one remainder.
fn first_new_id(actor: u64) -> u32 {
    let block = u32::try_from(actor % ID_BLOCKS).unwrap_or(0);
    1 + block * ID_BLOCK
}

/// The source host `H` as the bridge drives it: the bridge reads and edits the text that shows
/// every tracked change, as the shared document holds it, whatever the host shows the person.
struct Engine<'a, H> {
    host: &'a mut H,
    /// The source with its shown text, while the host shows another.
    shown: Option<SourceDocument>,
}

impl<'a, H: SourceHost> Engine<'a, H> {
    fn new(host: &'a mut H) -> Self {
        let shown = host.source().shown();
        Self { host, shown }
    }
}

impl<H: SourceHost> EngineHost for Engine<'_, H> {
    fn source(&self) -> &SourceDocument {
        self.shown.as_ref().unwrap_or_else(|| self.host.source())
    }

    fn transact(&mut self, edits: &[Edit]) -> Result<Commit, CollabError> {
        let commit = self
            .host
            .apply(edits, None, HistoryMode::Outside)
            .map_err(|failure| CollabError::Engine(failure.into()))?;
        self.shown = self.host.source().shown();
        Ok(commit)
    }

    fn set_author(&mut self, author: Option<String>) {
        self.host.set_revision_author(author);
    }
}

/// The owner of the editor's source in a live room (**Room client**).
pub struct CollabHost<H> {
    host: H,
    doc: CollabDoc,
    bridge: Bridge,
    undo: UndoManager,
    /// What the comments marked before this copy's steps that took their text away.
    marked: MarkedHistory,
    /// Whether the source shows the composition of an input method, which an update of another
    /// copy waits for.
    composing: bool,
    /// The updates of other copies that came while the source showed a composition, in their
    /// order.
    held: Vec<Vec<u8>>,
    /// Whether the person's own edits are tracked, as in Suggesting mode. The source host's own
    /// tracking is on only while an edit of the person runs.
    tracking: bool,
    /// Who the person is, for the tracked changes and the comments that they make.
    attribution: Attribution,
    /// What gives the time of a tracked change.
    clock: Option<fn() -> Option<String>>,
    /// Why the source stopped following the shared document, after which the copy must join the
    /// room again ([`Self::failure`]).
    failure: Option<CollabError>,
    /// Whether the person only comments and suggests ([`SourceHost::set_commenting`]).
    commenting: bool,
    /// The shared document before the commenter's next edit, which checks the edit as the room
    /// does.
    gate: Option<Box<CollabDoc>>,
}

impl<H: std::fmt::Debug> std::fmt::Debug for CollabHost<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CollabHost")
            .field("host", &self.host)
            .field("doc", &self.doc)
            .finish_non_exhaustive()
    }
}

impl<H: SourceHost> CollabHost<H> {
    /// The room client of the source host `host`, whose source is the first version of `doc`
    /// ([`CollabDoc::base_docx`]) as it was read, unedited, and the commit that makes it hold
    /// the current version of `doc`, if that differs.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Diverged`] when the source is not that first version, and the
    /// engine's refusals.
    pub fn join(mut host: H, doc: CollabDoc) -> Result<(Self, Option<Commit>), CollabError> {
        host.set_own_tracking(false);
        host.set_first_new_id(Some(first_new_id(doc.actor())));
        let base = doc.base_docx()?;
        let mut bridge = {
            let shown = host.source().shown();
            doc.bridge(shown.as_ref().unwrap_or_else(|| host.source()), &base)?
        };
        let commits = bridge.apply(
            doc.loro(),
            &[CollabDelta::Document],
            &mut Engine::new(&mut host),
        )?;
        let (undo, marked) = history_of(&doc);
        let client = Self {
            host,
            undo,
            doc,
            bridge,
            marked,
            composing: false,
            held: Vec::new(),
            tracking: false,
            attribution: Attribution::unverified(),
            clock: None,
            failure: None,
            commenting: false,
            gate: None,
        };
        Ok((client, joined(commits)))
    }

    /// Why the source no longer follows the shared document, so that the copy must join the
    /// room again; none while it follows. A change of the shared document that the source could
    /// not take sets it, and so does an edit of the source that the shared document could not
    /// take. Each later update, take and shared position then fails with it.
    #[must_use]
    pub const fn failure(&self) -> Option<&CollabError> {
        self.failure.as_ref()
    }

    /// Fails with [`Self::failure`] when the source no longer follows the shared document.
    fn check_follows(&self) -> Result<(), CollabError> {
        match &self.failure {
            Some(failure) => Err(failure.clone()),
            None => Ok(()),
        }
    }

    /// Keeps `failure` as the reason why the source no longer follows the shared document, unless
    /// an earlier one is kept.
    fn keep_failure(&mut self, failure: CollabError) {
        self.failure.get_or_insert(failure);
    }

    /// The result `taken` of a change of the shared document that the source follows: each
    /// error but that of bytes that are no update leaves the source behind the shared document.
    fn followed<T>(&mut self, taken: Result<T, CollabError>) -> Result<T, CollabError> {
        taken.inspect_err(|error| {
            if *error != CollabError::Malformed {
                self.keep_failure(error.clone());
            }
        })
    }

    /// Sets who the person is: the tracked changes and the comments that they make from now on
    /// name the account of `attribution`, which the room checks. A person without an account
    /// is unverified, as every copy is until this is set.
    pub fn set_attribution(&mut self, attribution: Attribution) {
        self.attribution = attribution;
    }

    /// Sets what gives the time now, as `w:date` holds it, such as `2026-12-25T10:11:12Z`: the
    /// date of the person's tracked changes, which have none without it.
    pub fn set_clock(&mut self, clock: fn() -> Option<String>) {
        self.clock = Some(clock);
    }

    /// Who the person is ([`Self::set_attribution`]).
    #[must_use]
    pub const fn attribution(&self) -> &Attribution {
        &self.attribution
    }

    /// The source host.
    pub const fn host(&self) -> &H {
        &self.host
    }

    /// The source host, for what it does beside the transactions of the source, such as its
    /// layout. A transaction made through it does not reach the shared document.
    pub const fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    /// The shared document.
    pub const fn doc(&self) -> &CollabDoc {
        &self.doc
    }

    /// Takes the update `update` of another copy into the shared document and the source, and
    /// gives the commit that changed the source, if it changed. While the source shows the
    /// composition of an input method, the update waits, and [`Self::release_held`] takes it
    /// after the composition.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update, which change nothing,
    /// and [`Self::failure`] once the source no longer follows the shared document. Each other
    /// error, such as [`CollabError::Diverged`] when the source is not the one that the room
    /// client knows, becomes that failure, so that the copy must join again.
    pub fn apply_update(&mut self, update: &[u8]) -> Result<Option<Commit>, CollabError> {
        self.check_follows()?;
        if self.composing {
            LoroDoc::decode_import_blob_meta(update, false).map_err(|_| CollabError::Malformed)?;
            self.held.push(update.to_vec());
            return Ok(None);
        }
        let taken = self
            .doc
            .apply_update(update)
            .and_then(|deltas| self.follow(&deltas));
        self.followed(taken)
    }

    /// The pictures that a drawing of the source shows a gray one for, since this copy lacks their
    /// bytes: the host fetches them by their hashes and gives them to [`Self::add_media`].
    #[must_use]
    pub fn missing_media(&self) -> Vec<MediaName> {
        self.doc.media().wanted()
    }

    /// Takes the bytes of the pictures `files`, which the host fetched, and gives the commit that
    /// shows them in the source, if a drawing waited for one. The bytes are of the pictures whose
    /// hashes they have. While the source shows the composition of an input method, they wait for
    /// the next call.
    ///
    /// # Errors
    ///
    /// Returns [`Self::failure`] once the source no longer follows the shared document, and the
    /// engine's refusals.
    pub fn add_media<'f>(
        &mut self,
        files: impl IntoIterator<Item = &'f [u8]>,
    ) -> Result<Option<Commit>, CollabError> {
        self.check_follows()?;
        for file in files {
            self.doc.add_media(file);
        }
        self.show_media()
    }

    /// Shows the pictures that came and that a drawing waits for, once the source shows no
    /// composition.
    fn show_media(&mut self) -> Result<Option<Commit>, CollabError> {
        if self.composing || !self.doc.media().take_arrived() {
            return Ok(None);
        }
        let shown = self.bridge.show_pictures(&mut Engine::new(&mut self.host));
        self.followed(shown)
    }

    /// The pictures that this copy brought into the shared document since the last call, for the
    /// host to store by their hashes, so that the other copies can fetch them.
    pub fn take_new_media(&mut self) -> Vec<MediaFile> {
        self.doc.take_new_media()
    }

    /// Whether updates of other copies, or pictures that came, wait for the end of a composition.
    #[must_use]
    pub fn holds_updates(&self) -> bool {
        !self.held.is_empty() || self.doc.media().has_arrived()
    }

    /// Takes the updates of other copies that waited for a composition, once the source shows
    /// none, into the shared document and the source, in their order, and gives the commit
    /// that changed the source, if it changed.
    ///
    /// # Errors
    ///
    /// As [`Self::apply_update`]; the updates after a refused one are dropped, and the copy
    /// must join again.
    pub fn release_held(&mut self) -> Result<Option<Commit>, CollabError> {
        self.check_follows()?;
        if self.composing {
            return Ok(None);
        }
        let mut commits = Vec::new();
        for update in std::mem::take(&mut self.held) {
            let taken = self
                .doc
                .apply_update(&update)
                .and_then(|deltas| self.follow(&deltas));
            commits.extend(self.followed(taken)?);
        }
        commits.extend(self.show_media()?);
        Ok(joined(commits))
    }

    /// The operations that this copy made since it last handed them over, as one update for
    /// the room ([`CollabDoc::take_update`]): the person's own edits and undos, and the batches
    /// of agents that it merged.
    ///
    /// # Errors
    ///
    /// Returns [`Self::failure`] once the source no longer follows the shared document, so that
    /// no update of a copy that must join again reaches the room, and the CRDT's error.
    pub fn take_update(&mut self) -> Result<Option<Vec<u8>>, CollabError> {
        self.check_follows()?;
        self.doc.take_update()
    }

    /// Writes the DOCX file `docx`, which an agent made from the document as it was at the
    /// version `version`, as the agent's change ([`CollabDoc::merge_agent_docx`]), makes the
    /// source hold it, and hands its update over with this copy's own operations
    /// ([`Self::take_update`]). The change is no step of this copy's history: the agent's batch
    /// has an undo of its own.
    ///
    /// # Errors
    ///
    /// As [`CollabDoc::merge_agent_docx`] and [`Self::apply_update`].
    pub fn merge_agent_docx(
        &mut self,
        version: &[u8],
        docx: &[u8],
        agent: &Attribution,
    ) -> Result<(AgentBatch, Option<Commit>), CollabError> {
        self.check_follows()?;
        let batch = self.doc.merge_agent_docx(version, docx, agent)?;
        let taken = self.follow(&batch.change.deltas);
        let commit = self.followed(taken)?;
        Ok((batch, commit))
    }

    /// Undoes the agent's batch `batch` alone ([`CollabDoc::undo_agent_batch`]) as one step of
    /// this copy's history, which an undo takes back, and makes the source hold the change.
    ///
    /// # Errors
    ///
    /// As [`CollabDoc::undo_agent_batch`] and [`Self::apply_update`].
    pub fn undo_agent_batch(&mut self, batch: &BatchId) -> Result<Option<Commit>, CollabError> {
        self.check_follows()?;
        self.undo.group_end();
        let change = self.doc.undo_agent_batch(batch)?;
        let taken = self.follow(&change.deltas);
        self.followed(taken)
    }

    /// Makes the source hold the changes `deltas` of the shared document.
    fn follow(&mut self, deltas: &[CollabDelta]) -> Result<Option<Commit>, CollabError> {
        if deltas.is_empty() {
            return Ok(None);
        }
        let commits =
            self.bridge
                .apply(self.doc.loro(), deltas, &mut Engine::new(&mut self.host))?;
        // A transaction of the source takes back the composition that it showed.
        self.composing &= commits.is_empty();
        Ok(joined(commits))
    }

    /// The shared position of `position` (**Shared position**): the place in the shared
    /// document's text that keeps its characters' neighbors while others edit around it, for a
    /// person's caret, selection or comment that other copies show.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NotShared`] for a place in a paragraph that the shared document
    /// does not hold, such as in a comment, and [`Self::failure`] once the source no longer
    /// follows the shared document.
    pub fn encode_position(&self, position: EditPosition) -> Result<Vec<u8>, CollabError> {
        self.check_follows()?;
        let shown = self.host.source().shown();
        let source = shown.as_ref().unwrap_or_else(|| self.host.source());
        let position = self.host.source().place_in_shown(position);
        self.bridge
            .encode_position(self.doc.loro(), source, position)
    }

    /// The place of the source that the shared position `shared` names now; none when its text
    /// is gone. A shared position whose character is deleted names the place of that
    /// character.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no shared position, and
    /// [`Self::failure`] once the source no longer follows the shared document.
    pub fn resolve_position(&self, shared: &[u8]) -> Result<Option<EditPosition>, CollabError> {
        self.check_follows()?;
        let shown = self.host.source().shown();
        let source = shown.as_ref().unwrap_or_else(|| self.host.source());
        let found = self
            .bridge
            .resolve_position(self.doc.loro(), source, shared)?;
        Ok(found.map(|position| self.host.source().place_of_shown(position)))
    }

    /// The shared range of `range`: the shared positions of its start and its end.
    ///
    /// # Errors
    ///
    /// As [`Self::encode_position`].
    pub fn encode_range(&self, range: EditRange) -> Result<(Vec<u8>, Vec<u8>), CollabError> {
        Ok((
            self.encode_position(range.start)?,
            self.encode_position(range.end)?,
        ))
    }

    /// Who made each of the tracked changes `changes` of the source, as the shared document
    /// holds it: none for a change that it does not hold, and for one that several people made.
    #[must_use]
    pub fn change_attributions(&self, changes: &[TrackedChange]) -> Vec<Option<Attribution>> {
        let shown = self.host.source().shown();
        let source = shown.as_ref().unwrap_or_else(|| self.host.source());
        let doc = self.doc.loro();
        changes
            .iter()
            .map(|change| self.bridge.change_attribution(doc, source, change))
            .collect()
    }

    /// Who wrote the comment or the reply `comment`, by its ID in the source, as the shared
    /// document holds it: none for one that it does not hold.
    #[must_use]
    pub fn comment_attribution(&self, comment: &str) -> Option<Attribution> {
        self.bridge.comment_attribution(self.doc.loro(), comment)
    }

    /// The ID in the shared document of the comment or the reply `comment`, which it has in every
    /// copy, by its ID in this copy's source: none for one that the shared document does not hold.
    #[must_use]
    pub fn shared_comment_id(&self, comment: &str) -> Option<String> {
        self.bridge.comments.shared_id(comment)
    }

    /// Writes the commit `commit`, which the source host made, into the shared document as one
    /// step of this copy's history, or as part of the last when `mode` joins it.
    fn write(&mut self, commit: &Commit, mode: HistoryMode) -> Result<(), CollabError> {
        if mode != HistoryMode::Join {
            self.undo.group_end();
            self.undo.group_start()?;
        }
        let author = self.host.source().revision_author().map(str::to_owned);
        let shown = self.host.source().shown();
        let written = {
            let (doc, mut pen) = self.doc.with_pen(author, self.attribution.clone());
            match &shown {
                Some(source) => {
                    self.bridge
                        .write_shown_commit(doc, source, &commit.changes, &mut pen)
                }
                None => {
                    self.bridge
                        .write_commit(doc, self.host.source(), &commit.changes, &mut pen)
                }
            }
        };
        self.doc.commit_engine();
        if written.is_ok() && !self.bridge.born.is_empty() {
            let author = self.host.source().revision_author().map(str::to_owned);
            let source = shown.as_ref().unwrap_or_else(|| self.host.source());
            let (doc, mut pen) = self.doc.with_pen(author, self.attribution.clone());
            pen.learn(doc);
            if self.bridge.write_born((doc, source), &mut pen)? {
                self.doc.commit_apart();
            }
        }
        // The definitions go in a commit of their own that no undo takes back: a paragraph of
        // another copy may name a list or a style that this copy added, whatever it undoes.
        if matches!(written, Ok(true)) {
            self.bridge
                .write_definitions(self.doc.loro(), self.host.source())?;
            self.doc.commit_apart();
        }
        self.doc.raise_schema()?;
        written.map(|_| ())
    }

    /// Runs `edit` on the source host as an edit of the person: tracked in Suggesting mode, and
    /// with the time now for its tracked changes.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NotShared`] in Suggesting mode for a shared document that holds
    /// no tracked changes.
    fn own_edit(
        &mut self,
        edit: impl FnOnce(&mut H) -> Result<Commit, H::Failure>,
    ) -> Result<Commit, CollabError> {
        if self.tracking && self.bridge.plain {
            return Err(CollabError::NotShared);
        }
        self.host
            .set_revision_date(self.clock.and_then(|now| now()));
        self.host.set_own_tracking(self.tracking);
        let commit = edit(&mut self.host);
        self.host.set_own_tracking(false);
        commit.map_err(|failure| CollabError::Engine(failure.into()))
    }

    /// The place of this copy's history, with what the comments mark there.
    fn place(&self) -> Place {
        MarkedHistory::place(self.doc.loro(), self.bridge.comments.ids())
    }

    /// Puts the ranges of the comments on the text that an undo or a redo from `place` brought
    /// back, and keeps those whose text it took away.
    fn settle_marked(&mut self, place: Place) -> Result<(), CollabError> {
        self.marked.note(self.doc.loro(), place);
        if self.marked.restore(self.doc.loro())? {
            self.doc.commit_settled();
        }
        Ok(())
    }

    /// Makes the gate of a commenter hold what the shared document holds, before the next edit.
    fn ready_gate(&mut self) -> Result<(), CollabError> {
        if !self.commenting {
            self.gate = None;
            return Ok(());
        }
        if let Some(gate) = &mut self.gate {
            let missing = self.doc.export_updates_since(&gate.export_state_vector())?;
            gate.apply_update(&missing)?;
        } else {
            let state = self.doc.export_snapshot()?;
            self.gate = Some(Box::new(CollabDoc::load(&state)?));
        }
        Ok(())
    }

    /// Whether the room takes what the shared document holds since [`Self::ready_gate`], by the
    /// check that the room makes of a commenter's update. What it does not take leaves the
    /// shared document, and the steps of this copy's history with it: another person accepted
    /// what an undo would take away, or suggested the text that a deletion would remove.
    fn passes_gate(&mut self) -> Result<bool, CollabError> {
        let Some(gate) = &mut self.gate else {
            return Ok(true);
        };
        let update = self.doc.export_updates_since(&gate.export_state_vector())?;
        if gate.check_commenter_update(&update, &self.attribution)? == Some(true) {
            return Ok(true);
        }
        self.doc.go_back_to(gate)?;
        (self.undo, self.marked) = history_of(&self.doc);
        Ok(false)
    }

    /// The commit `commit` of an edit of the person, with the changes of the source that follow
    /// from what it wrote into the shared document ([`Bridge::sync_written`]).
    fn with_following(&mut self, commit: Commit) -> Result<Commit, CollabError> {
        if self.bridge.stale.is_empty()
            && self.bridge.stale_tables.is_empty()
            && !self.bridge.revived
            && !self.bridge.is_contested()
        {
            return Ok(commit);
        }
        let selection = commit.selection;
        let taken = (self.bridge)
            .sync_written(self.doc.loro(), &mut Engine::new(&mut self.host))
            .map(joined);
        let Some(following) = self.followed(taken)? else {
            return Ok(commit);
        };
        let mut commit = commit.then(following);
        commit.selection = selection;
        Ok(commit)
    }

    /// Writes the commit `commit` of an edit of the person ([`Self::write`]), unless the person
    /// is a commenter and the room would refuse it.
    fn write_own(&mut self, commit: &Commit, mode: HistoryMode) -> Result<(), CollabError> {
        if !self.commenting {
            return self.write(commit, mode);
        }
        self.ready_gate()?;
        let bridge = self.bridge.clone();
        self.write(commit, mode)?;
        if self.passes_gate()? {
            return Ok(());
        }
        self.bridge = bridge;
        Err(CollabError::Engine(EditRefusal::NotAllowed))
    }

    /// Undoes or redoes this copy's last step through `step`, skipping steps that changed
    /// nothing, and makes the source hold the change. The step changes the shared document
    /// first, so that each of its errors leaves the source behind it. With `brings_back`, for an
    /// undo, it takes no picture away that this copy only moved ([`Bridge::bring_back`]).
    fn step(
        &mut self,
        step: fn(&mut UndoManager) -> loro::LoroResult<bool>,
        left: fn(&UndoManager) -> bool,
        brings_back: bool,
    ) -> Result<Option<Commit>, CollabError> {
        self.undo.group_end();
        self.ready_gate()?;
        for _ in 0..SKIPPED_STEPS {
            if !left(&self.undo) {
                return Ok(None);
            }
            let before = self.doc.loro().oplog_vv();
            let place = self.place();
            let movable = if brings_back {
                self.bridge.movable(self.doc.loro())
            } else {
                BTreeMap::new()
            };
            let stepped = step(&mut self.undo)
                .map_err(CollabError::from)
                .and_then(|stepped| self.doc.settle_undo(&before).map(|()| stepped))
                .and_then(|stepped| self.settle_marked(place).map(|()| stepped))
                .and_then(|stepped| {
                    if self.bridge.bring_back(self.doc.loro(), movable)? {
                        self.doc.commit_settled();
                    }
                    Ok(stepped)
                });
            if self.followed(stepped)? {
                let passed = self.passes_gate();
                if !self.followed(passed)? {
                    return Err(CollabError::Engine(EditRefusal::NotAllowed));
                }
                let deltas = self.doc.take_deltas();
                let taken = self.follow(&deltas);
                return self.followed(taken);
            }
        }
        Ok(None)
    }
}

impl<H: SourceHost> SourceHost for CollabHost<H> {
    type Failure = CollabError;

    fn source(&self) -> &SourceDocument {
        self.host.source()
    }

    fn east_asian_family(&self, family: &str) -> Option<bool> {
        self.host.east_asian_family(family)
    }

    fn apply(
        &mut self,
        edits: &[Edit],
        selection: Option<EditRange>,
        mode: HistoryMode,
    ) -> Result<Commit, CollabError> {
        let commit = self.own_edit(|host| host.apply(edits, selection, HistoryMode::New))?;
        self.composing = false;
        let place = edits.iter().any(takes_text).then(|| self.place());
        let media = self.doc.media().fresh();
        let Err(error) = self.write_own(&commit, mode) else {
            if let Some(place) = place {
                self.marked.note(self.doc.loro(), place);
            }
            return self.with_following(commit);
        };
        self.doc.media().forget_since(media);
        // The source takes the edit back. The shared document took nothing of a change that it
        // does not hold or that a commenter may not make, and after any other error it may hold
        // a part of the edit.
        if let Err(failure) = self.host.undo() {
            self.keep_failure(CollabError::Engine(failure.into()));
        } else if !matches!(
            error,
            CollabError::NotShared | CollabError::Engine(EditRefusal::NotAllowed)
        ) {
            self.keep_failure(error.clone());
        }
        Err(error)
    }

    fn undo(&mut self) -> Result<Option<Commit>, CollabError> {
        self.step(UndoManager::undo, UndoManager::can_undo, true)
    }

    fn redo(&mut self) -> Result<Option<Commit>, CollabError> {
        self.step(UndoManager::redo, UndoManager::can_redo, false)
    }

    fn compose(&mut self, edits: &[Edit]) -> Result<Commit, CollabError> {
        let commit = self.own_edit(|host| host.compose(edits))?;
        self.composing = true;
        Ok(commit)
    }

    fn end_composition(&mut self) -> Result<Option<Commit>, CollabError> {
        let commit = self
            .host
            .end_composition()
            .map_err(|failure| CollabError::Engine(failure.into()))?;
        self.composing = false;
        Ok(commit)
    }

    /// Sets the name of the person, which goes into the DOCX file: one that holds an email
    /// address gives a neutral name.
    fn set_revision_author(&mut self, author: Option<String>) {
        self.host
            .set_revision_author(author.as_deref().map(public_name));
    }

    fn set_revision_date(&mut self, date: Option<String>) {
        self.host.set_revision_date(date);
    }

    /// Whether the person's account made each of `changes`: another person may have their name.
    /// A person without an account owns the changes without one that carry their name.
    fn made_changes(&self, changes: &[TrackedChange]) -> bool {
        self.host.made_changes(changes)
            && self
                .change_attributions(changes)
                .iter()
                .all(|named| named.as_ref() == Some(&self.attribution))
    }

    /// Whether the person's account wrote `comment`, as [`Self::made_changes`] says.
    fn wrote_comment(&self, comment: &ThreadComment) -> bool {
        self.host.wrote_comment(comment)
            && self.comment_attribution(&comment.id).as_ref() == Some(&self.attribution)
    }

    /// Checks each edit, undo and redo of a commenter as the room does, and refuses what the
    /// room would refuse with [`EditRefusal::NotAllowed`].
    fn set_commenting(&mut self, on: bool) {
        self.commenting = on;
        self.gate = None;
    }

    /// Records the switch: the source host tracks only while an edit of the person runs, so
    /// that the edits of other copies come in as they are.
    fn set_own_tracking(&mut self, on: bool) {
        self.tracking = on;
    }

    /// Sets the first ID of the copy's lists in place of the one that the copy took from its
    /// actor when it joined.
    fn set_first_new_id(&mut self, first: Option<u32>) {
        self.host.set_first_new_id(first);
    }

    fn heading_sections(&self) -> Vec<HeadingSection> {
        self.host.heading_sections()
    }

    fn headings_over(&self, paragraph: NodeKey) -> Vec<NodeKey> {
        self.host.headings_over(paragraph)
    }

    /// Collapses the headings for this copy alone: the shared document holds none.
    fn set_collapsed_headings(&mut self, headings: BTreeSet<NodeKey>) -> Result<(), CollabError> {
        self.host
            .set_collapsed_headings(headings)
            .map_err(|failure| CollabError::Engine(failure.into()))
    }

    /// Shows the document in the markup mode `mode` for this copy alone: the shared document
    /// holds no markup mode.
    fn set_markup_mode(&mut self, mode: MarkupMode) -> Result<Commit, CollabError> {
        self.host
            .set_markup_mode(mode)
            .map_err(|failure| CollabError::Engine(failure.into()))
    }

    /// The place among this copy's own steps, which the undo manager keeps all.
    fn history_place(&self) -> HistoryPlace {
        HistoryPlace::new(0, self.undo.undo_count(), self.undo.redo_count())
    }

    fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }
}

/// The history of this copy's own steps in `doc`, with what the comments marked before them.
fn history_of(doc: &CollabDoc) -> (UndoManager, MarkedHistory) {
    let mut undo = UndoManager::new(doc.loro());
    undo.set_merge_interval(0);
    undo.add_exclude_origin_prefix(FORM_ORIGIN);
    let marked = MarkedHistory::of(&mut undo);
    (undo, marked)
}

/// Whether `edit` can take text away: each edit but one that puts text at a caret.
fn takes_text(edit: &Edit) -> bool {
    let Edit::ReplaceText { range, .. } = edit else {
        return true;
    };
    (range.start.paragraph, range.start.offset) != (range.end.paragraph, range.end.offset)
}

/// The commits `commits`, one after the other, as one.
fn joined(commits: Vec<Commit>) -> Option<Commit> {
    commits.into_iter().reduce(Commit::then)
}
