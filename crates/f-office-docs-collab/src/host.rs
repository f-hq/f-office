//! The owner of the editor's source in a live room (**Room client**): it hands each edit to the
//! source's own host, writes the commit into the shared document, makes the source hold the
//! updates of the other copies outside the history of the source, and undoes and redoes this
//! copy's own edits through the shared document, so that an undo never takes back what another
//! person wrote.

use std::sync::{Arc, Mutex, PoisonError};

use f_office::transaction::{
    Affinity, Commit, Edit, EditPosition, EditRange, HistoryMode, SourceDocument,
};
use f_office_docs::editor::SourceHost;
use loro::cursor::{Cursor, Side};
use loro::{Subscription, UndoManager};

use crate::CollabError;
use crate::bridge::{Bridge, EngineHost};
use crate::delta::CollabDelta;
use crate::doc::{AgentBatch, CollabDoc, base_bridge};

/// The most undos in a row that skip steps that changed nothing before an undo gives up.
const SKIPPED_STEPS: usize = 64;

/// The source host `H` as the bridge drives it.
struct Engine<'a, H>(&'a mut H);

impl<H: SourceHost> EngineHost for Engine<'_, H> {
    fn source(&self) -> &SourceDocument {
        self.0.source()
    }

    fn transact(&mut self, edits: &[Edit]) -> Result<Commit, CollabError> {
        self.0
            .apply(edits, None, HistoryMode::Outside)
            .map_err(|failure| CollabError::Engine(failure.into()))
    }
}

/// The owner of the editor's source in a live room (**Room client**).
pub struct CollabHost<H> {
    host: H,
    doc: CollabDoc,
    bridge: Bridge,
    undo: UndoManager,
    outbox: Arc<Mutex<Vec<Vec<u8>>>>,
    _local: Subscription,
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
        let base = doc.base_docx()?;
        let mut bridge = base_bridge(host.source(), &base)?;
        let commits = bridge.apply(doc.loro(), &[CollabDelta::Document], &mut Engine(&mut host))?;
        let mut undo = UndoManager::new(doc.loro());
        undo.set_merge_interval(0);
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&outbox);
        let local = doc.loro().subscribe_local_update(Box::new(move |update| {
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(update.clone());
            true
        }));
        let client = Self {
            host,
            doc,
            bridge,
            undo,
            outbox,
            _local: local,
        };
        Ok((client, joined(commits)))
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
    /// gives the commit that changed the source, if it changed.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update, and
    /// [`CollabError::Diverged`] when the source is not the one that the room client knows, so
    /// that the copy must join again.
    pub fn apply_update(&mut self, update: &[u8]) -> Result<Option<Commit>, CollabError> {
        let deltas = self.doc.apply_update(update)?;
        self.follow(&deltas)
    }

    /// The updates of this copy's own operations since the last call, in their order, which
    /// the room sends to the other copies.
    pub fn take_local_updates(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.outbox.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Writes the DOCX file `docx`, which an agent made from the document as it was at the
    /// version `version`, as the agent's change ([`CollabDoc::merge_agent_docx`]), makes the
    /// source hold it, and sends its update with this copy's own updates. The change is no step
    /// of this copy's history: the agent's batch has an undo of its own.
    ///
    /// # Errors
    ///
    /// As [`CollabDoc::merge_agent_docx`] and [`Self::apply_update`].
    pub fn merge_agent_docx(
        &mut self,
        version: &[u8],
        docx: &[u8],
    ) -> Result<(AgentBatch, Option<Commit>), CollabError> {
        let batch = self.doc.merge_agent_docx(version, docx)?;
        self.outbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(batch.change.update.clone());
        let commit = self.follow(&batch.change.deltas)?;
        Ok((batch, commit))
    }

    /// Undoes the agent's batch `batch` alone ([`CollabDoc::undo_agent_batch`]) as one step of
    /// this copy's history, which an undo takes back, and makes the source hold the change.
    ///
    /// # Errors
    ///
    /// As [`CollabDoc::undo_agent_batch`] and [`Self::apply_update`].
    pub fn undo_agent_batch(&mut self, batch: &AgentBatch) -> Result<Option<Commit>, CollabError> {
        self.undo.group_end();
        let change = self.doc.undo_agent_batch(batch)?;
        self.follow(&change.deltas)
    }

    /// Makes the source hold the changes `deltas` of the shared document.
    fn follow(&mut self, deltas: &[CollabDelta]) -> Result<Option<Commit>, CollabError> {
        if deltas.is_empty() {
            return Ok(None);
        }
        let commits = self
            .bridge
            .apply(self.doc.loro(), deltas, &mut Engine(&mut self.host))?;
        Ok(joined(commits))
    }

    /// The shared position of `position` (**Shared position**): the place in the shared
    /// document's text that keeps its characters' neighbors while others edit around it, for a
    /// person's caret, selection or comment that other copies show.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NotShared`] for a place in a paragraph that the shared document
    /// does not hold, such as in a header.
    pub fn encode_position(&self, position: EditPosition) -> Result<Vec<u8>, CollabError> {
        let source = self.host.source();
        let (text, index) = self.bridge.text_place(self.doc.loro(), source, position)?;
        // A shared position names a character and its side: the character before the place,
        // on its right, for a place that keeps the text before it, and else the character
        // after the place, on its left, so that text typed at the place by others goes after or
        // before it.
        let (index, side) = match index.checked_sub(1) {
            Some(before) if position.affinity == Affinity::Before => (before, Side::Right),
            _ => (index, Side::Left),
        };
        let cursor = text.get_cursor(index, side).ok_or(CollabError::NotShared)?;
        Ok(cursor.encode())
    }

    /// The place of the source that the shared position `shared` names now; none when its text
    /// is gone. A shared position whose character is deleted names the place of that
    /// character.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no shared position.
    pub fn resolve_position(&self, shared: &[u8]) -> Result<Option<EditPosition>, CollabError> {
        let cursor = Cursor::decode(shared).map_err(|_| CollabError::Malformed)?;
        let Ok(found) = self.doc.loro().get_cursor_pos(&cursor) else {
            return Ok(None);
        };
        let (index, affinity) = if cursor.side == Side::Right {
            let after = usize::from(found.current.side == Side::Right);
            (found.current.pos + after, Affinity::Before)
        } else {
            (found.current.pos, Affinity::After)
        };
        Ok(self.bridge.source_place(
            self.doc.loro(),
            self.host.source(),
            (&cursor.container, index),
            affinity,
        ))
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

    /// Writes the commit `commit`, which the source host made, into the shared document as one
    /// step of this copy's history, or as part of the last when `mode` joins it.
    fn write(&mut self, commit: &Commit, mode: HistoryMode) -> Result<(), CollabError> {
        if mode != HistoryMode::Join {
            self.undo.group_end();
            self.undo.group_start()?;
        }
        let written = {
            let (doc, mut ids) = self.doc.with_ids();
            self.bridge
                .write_commit(doc, self.host.source(), &commit.changes, &mut ids)
        };
        self.doc.commit_engine();
        written
    }

    /// Undoes or redoes this copy's last step through `step`, skipping steps that changed
    /// nothing, and makes the source hold the change.
    fn step(
        &mut self,
        step: fn(&mut UndoManager) -> loro::LoroResult<bool>,
        left: fn(&UndoManager) -> bool,
    ) -> Result<Option<Commit>, CollabError> {
        self.undo.group_end();
        for _ in 0..SKIPPED_STEPS {
            if !left(&self.undo) {
                return Ok(None);
            }
            if step(&mut self.undo)? {
                let deltas = self.doc.take_deltas();
                return self.follow(&deltas);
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
        let commit = self
            .host
            .apply(edits, selection, HistoryMode::New)
            .map_err(|failure| CollabError::Engine(failure.into()))?;
        match self.write(&commit, mode) {
            Ok(()) => Ok(commit),
            Err(CollabError::NotShared) => {
                let _ = self.host.undo();
                Err(CollabError::NotShared)
            }
            Err(error) => Err(error),
        }
    }

    fn undo(&mut self) -> Result<Option<Commit>, CollabError> {
        self.step(UndoManager::undo, UndoManager::can_undo)
    }

    fn redo(&mut self) -> Result<Option<Commit>, CollabError> {
        self.step(UndoManager::redo, UndoManager::can_redo)
    }

    fn compose(&mut self, edits: &[Edit]) -> Result<Commit, CollabError> {
        self.host
            .compose(edits)
            .map_err(|failure| CollabError::Engine(failure.into()))
    }

    fn end_composition(&mut self) -> Result<Option<Commit>, CollabError> {
        self.host
            .end_composition()
            .map_err(|failure| CollabError::Engine(failure.into()))
    }

    fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }
}

/// The commits `commits`, one after the other, as one.
fn joined(commits: Vec<Commit>) -> Option<Commit> {
    commits.into_iter().reduce(Commit::then)
}
