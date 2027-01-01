//! The shared document of one document (**Shared document**): its Loro document, which holds
//! the untouched bytes of the document's first version beside the body, and the changes that
//! each update made, for the bridge to the edit engine.
//!
//! Every copy can open the first version again and know its IDs: the first version's
//! operations are those of one fixed actor, written in one order with IDs counted from zero,
//! so that a copy writes the same operations into a document of its own and finds the same IDs
//! there. A copy that joins, and the export of a file, open the first version, find its IDs so,
//! and make it hold the current version with the few edits that lead there.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use f_office::transaction::{PersonEntry, SourceDocument};
use f_office::{Limits, MarkupMode, Options, PreparedDocument};
use loro::{
    CommitOptions, Container, EncodedBlobMode, ExportMode, Frontiers, IdSpan, LoroDoc, LoroValue,
    Subscription, TextDelta, ValueOrContainer, VersionVector,
};

use crate::CollabError;
use crate::attributions::{Claims, Past, take_strays};
use crate::bridge::{Bridge, ENGINE_ORIGIN};
use crate::commenter::is_commenter_update;
use crate::comments::Comments;
use crate::content::Marks;
use crate::definitions::{self, Writing};
use crate::delta::{CollabDelta, deltas_of};
use crate::drawing::is_drawing_key;
use crate::media::{Media, MediaFile, MediaName, kept_pictures, names_in};
use crate::stamp::{Attribution, Pen};
use crate::store::{META, configure, stories, string_of, string_values};

/// The form of the shared document that this version writes for a new document: with the
/// tracked changes and the comments of the document.
const SCHEMA: i64 = 2;
/// The first form, which this version reads too: without tracked changes and comments. A shared
/// document of it takes the form [`SCHEMA`] with its first tracked change or comment.
const FIRST_SCHEMA: i64 = 1;
/// The form of a shared document that holds a definition of the styles part or the numbering
/// part, or Word's switch of Track Changes, that a copy wrote. A shared document takes it with
/// the first of them, so that a version that does not read them opens it no more.
const DEFINED_SCHEMA: i64 = 3;
/// The form of a shared document that holds the stories besides the body
/// ([`crate::stories`]). Every copy of this version makes the stories of a shared document of an
/// earlier form itself, with the same operations of one actor ([`STORIES_ACTOR`]), and the first
/// change that it writes then raises the form, so that a version that does not read them opens
/// it no more.
const STORIES_SCHEMA: i64 = 4;
/// The form of a shared document whose drawings are of the form of [`crate::drawing`]: it holds
/// the floating ones, names a picture by its bytes, and keeps each part of a drawing that an edit
/// changed beside it. Every copy of this version adds the floating drawings of the first version
/// to a shared document of an earlier form itself, as the actor [`DRAWINGS_ACTOR`], and the first
/// change that it writes raises the form, as with [`STORIES_SCHEMA`].
const DRAWINGS_SCHEMA: i64 = 5;
/// The key that says that a shared document holds the floating drawings of its first version.
const DRAWINGS_KEY: &str = "drawings";
/// The key that says that a shared document holds the stories besides the body.
const STORIES_KEY: &str = "stories";
/// The key that names a shared document that began in the first form.
const RAISED_KEY: &str = "raised";
/// The origin of the commit that raises the form, which no undo takes back.
pub(crate) const FORM_ORIGIN: &str = "f-office/form";

/// The origin of the commits of the definitions and the switch of Track Changes that a copy
/// wrote: it begins with [`FORM_ORIGIN`], so that no undo takes them back.
const DEFINITIONS_ORIGIN: &str = "f-office/form-definitions";

/// The origin of what [`CollabDoc::settle_undo`] takes back: it begins with [`FORM_ORIGIN`], so
/// that no undo takes it back in turn.
const SETTLED_ORIGIN: &str = "f-office/form-undo";
/// The key of the form in the map of the document's own values.
const SCHEMA_KEY: &str = "schema";
/// The key of the bytes of the first version.
const BASE_KEY: &str = "base";
/// The actor of the operations of a document's first version.
pub(crate) const BASE_ACTOR: u64 = 0;
/// The actor of the operations of the stories besides the body of a document's first version,
/// which come after those of [`BASE_ACTOR`]: a number that no room gives a copy, such as the
/// next of a count, since a shared document of an earlier form may hold operations of those.
pub(crate) const STORIES_ACTOR: u64 = 0x464F_5354_4F52_4945;

/// The actor of the operations of the floating drawings of a document's first version, which come
/// after those of [`STORIES_ACTOR`]: a number that no room gives a copy, as that one.
pub(crate) const DRAWINGS_ACTOR: u64 = 0x464F_4452_4157_494E;

/// Whether `actor` is one of the actors of a document's first version, whose operations no copy
/// makes of its own.
pub(crate) const fn is_first_actor(actor: u64) -> bool {
    matches!(actor, BASE_ACTOR | STORIES_ACTOR | DRAWINGS_ACTOR)
}

/// Checks that the update `update` adds no operation of an actor of the first version to a copy
/// that holds the operations `held`.
fn check_no_first_operations(update: &[u8], held: &VersionVector) -> Result<(), CollabError> {
    let update =
        LoroDoc::decode_import_blob_meta(update, true).map_err(|_| CollabError::Malformed)?;
    // The versions of an update are read from its operations; those of a snapshot, which no copy
    // sends as an update, are what its writer says.
    let is_update = update.mode == EncodedBlobMode::Updates;
    let forged = update.partial_end_vv.iter().any(|(actor, end)| {
        is_first_actor(*actor) && held.get(actor).is_none_or(|known| known < end)
    });
    if is_update && !forged {
        Ok(())
    } else {
        Err(CollabError::Malformed)
    }
}

/// The origin of the commits of an agent's edits.
const AGENT_ORIGIN: &str = "f-office/agent";

/// What one change of the shared document made: its update, which the other copies import, and
/// its changes as this copy reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CollabChange {
    /// The update.
    pub update: Vec<u8>,
    /// The changes, in their order.
    pub deltas: Vec<CollabDelta>,
}

/// What an agent wrote into the shared document at once (**Agent batch**): the change, and the
/// name of its operations, which an undo of the batch alone names.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AgentBatch {
    /// The change.
    pub change: CollabChange,
    /// The name of its operations.
    pub id: BatchId,
}

/// The name of the operations of an **agent batch** (**Batch ID**): their actor, new for each
/// batch, and their counters, which a room keeps to undo the batch later.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct BatchId {
    /// The actor of the operations.
    pub actor: u64,
    /// The counters of the operations.
    pub counters: Range<i32>,
}

impl BatchId {
    /// The name of the operations of the actor `actor` with the counters `counters`.
    #[must_use]
    pub const fn new(actor: u64, counters: Range<i32>) -> Self {
        Self { actor, counters }
    }
}

/// The shared document of one document (**Shared document**).
pub struct CollabDoc {
    doc: LoroDoc,
    deltas: Arc<Mutex<Vec<CollabDelta>>>,
    _events: Subscription,
    next_id: u64,
    /// The operations that this copy has handed to the room or taken from it, by actor.
    handed: VersionVector,
    /// The updates that this copy took and that wait for operations that it lacks.
    waiting: Vec<Vec<u8>>,
    /// What the updates that the room is to check claim ([`Self::update_attributions`]).
    claims: Option<Claims>,
    /// What the undos of this copy read of the document's past ([`Self::settle_undo`]).
    past: Option<Past>,
    /// The pictures of this copy.
    media: Media,
}

impl std::fmt::Debug for CollabDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CollabDoc")
            .field("actor", &self.doc.peer_id())
            .field("next_id", &self.next_id)
            .finish_non_exhaustive()
    }
}

impl CollabDoc {
    /// The shared document of the DOCX file `docx`, as its first version, with a new actor of
    /// its own for the edits after it. Its tracked changes and its comments come in with the
    /// names and the dates that the file gives them, as no account's
    /// ([`Attribution::unverified`]).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::File`] for a file that the engine does not read, and the CRDT's
    /// errors.
    pub fn from_docx(docx: &[u8]) -> Result<Self, CollabError> {
        let source = open_source(docx)?;
        let doc = LoroDoc::new();
        let actor = doc.peer_id();
        write_first(&doc, &source, docx, false)?;
        doc.get_map(META).insert(SCHEMA_KEY, DRAWINGS_SCHEMA)?;
        doc.commit_with(CommitOptions::new().origin(FORM_ORIGIN));
        doc.set_peer_id(actor)?;
        Ok(Self::around(doc))
    }

    /// The shared document that `state` holds, with a new actor of its own: a snapshot
    /// ([`Self::export_snapshot`]), or an update of its whole history, as a room gives a copy
    /// that joins with an empty state vector ([`Self::empty_state_vector`]). It holds every
    /// operation of `state` as handed over.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no such state, and
    /// [`CollabError::Schema`] for a shared document of a form that this version does not read.
    pub fn load(state: &[u8]) -> Result<Self, CollabError> {
        let doc = LoroDoc::new();
        configure(&doc);
        let status = doc.import(state).map_err(|_| CollabError::Malformed)?;
        if status.pending.is_some() {
            return Err(CollabError::Malformed);
        }
        let Some(ValueOrContainer::Value(LoroValue::I64(schema))) =
            doc.get_map(META).get(SCHEMA_KEY)
        else {
            return Err(CollabError::Malformed);
        };
        if !matches!(
            schema,
            FIRST_SCHEMA | SCHEMA | DEFINED_SCHEMA | STORIES_SCHEMA | DRAWINGS_SCHEMA
        ) {
            return Err(CollabError::Schema(schema));
        }
        if doc.get_map(META).get(DRAWINGS_KEY).is_none() {
            complete_first(&doc)?;
        }
        Ok(Self::around(doc))
    }

    /// The copy of `doc`, which takes the changes of its updates.
    fn around(doc: LoroDoc) -> Self {
        let deltas = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&deltas);
        let events = doc.subscribe_root(Arc::new(move |event| {
            if matches!(
                event.origin,
                ENGINE_ORIGIN | FORM_ORIGIN | DEFINITIONS_ORIGIN
            ) {
                return;
            }
            let mut deltas = sink.lock().unwrap_or_else(PoisonError::into_inner);
            for diff in &event.events {
                deltas_of(diff, &mut deltas);
            }
        }));
        let handed = doc.oplog_vv();
        Self {
            doc,
            deltas,
            _events: events,
            next_id: 0,
            handed,
            waiting: Vec::new(),
            claims: None,
            past: None,
            media: Media::default(),
        }
    }

    /// The whole shared document, for a copy that joins or for the store of a room.
    ///
    /// # Errors
    ///
    /// Returns the CRDT's error.
    pub fn export_snapshot(&self) -> Result<Vec<u8>, CollabError> {
        Ok(self.doc.export(ExportMode::Snapshot)?)
    }

    /// The operations that this copy holds, by actor (**State vector**), which another copy
    /// answers with the update of the operations that this copy lacks.
    #[must_use]
    pub fn export_state_vector(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }

    /// The state vector of a copy that holds nothing yet, with which a copy asks a room for
    /// the whole document before it joins.
    #[must_use]
    pub fn empty_state_vector() -> Vec<u8> {
        VersionVector::new().encode()
    }

    /// Whether this copy made operations that it has not handed over ([`Self::take_update`]).
    #[must_use]
    pub fn has_new_operations(&self) -> bool {
        self.doc.oplog_vv() != self.handed
    }

    /// The operations that this copy made since it last handed its operations over, as one
    /// update for the room: its own and those of the agents' batches that it merged, and none
    /// that it took from another copy; `None` when there are none.
    ///
    /// # Errors
    ///
    /// Returns the CRDT's error.
    pub fn take_update(&mut self) -> Result<Option<Vec<u8>>, CollabError> {
        let held = self.doc.oplog_vv();
        if held == self.handed {
            return Ok(None);
        }
        let update = self.doc.export(ExportMode::updates(&self.handed))?;
        self.handed = held;
        Ok(Some(update))
    }

    /// The update of the operations that this copy holds and the copy of the state vector
    /// `state_vector` lacks.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no state vector.
    pub fn export_updates_since(&self, state_vector: &[u8]) -> Result<Vec<u8>, CollabError> {
        let known = VersionVector::decode(state_vector).map_err(|_| CollabError::Malformed)?;
        Ok(self.doc.export(ExportMode::updates(&known))?)
    }

    /// The current version (**Shared version**): the last operations that it holds, which an agent
    /// names as the version that it read.
    #[must_use]
    pub fn export_version(&self) -> Vec<u8> {
        self.doc.oplog_frontiers().encode()
    }

    /// Takes the update `update` of another copy, and gives the changes that it made. An update
    /// that this copy holds already changes nothing, and one that needs operations that this
    /// copy lacks waits for them.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update, and for one that adds
    /// operations of an actor of the first version: this copy holds all of those since it
    /// loaded, so that they are forged.
    pub fn apply_update(&mut self, update: &[u8]) -> Result<Vec<CollabDelta>, CollabError> {
        let before = self.doc.oplog_vv();
        check_no_first_operations(update, &before)?;
        let status = self
            .doc
            .import(update)
            .map_err(|_| CollabError::Malformed)?;
        if status.pending.is_some() {
            self.waiting.push(update.to_vec());
        } else if !status.success.is_empty() {
            self.drop_taken();
        }
        // What the update brought is the room's: it needs no handing over. An actor whose
        // operations this copy still has to hand over keeps them.
        for (actor, counter) in self.doc.oplog_vv().iter() {
            let handed = self.handed.get(actor).copied().unwrap_or(0);
            if handed >= before.get(actor).copied().unwrap_or(0) {
                self.handed.insert(*actor, *counter);
            }
        }
        Ok(self.take_deltas())
    }

    /// Forgets the updates that waited for operations that this copy holds now.
    fn drop_taken(&mut self) {
        let held = self.doc.oplog_vv();
        self.waiting.retain(|update| {
            LoroDoc::decode_import_blob_meta(update, false)
                .is_ok_and(|meta| !held.includes_vv(&meta.partial_end_vv))
        });
    }

    /// The bytes of the document's first version.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] when the shared document holds none.
    pub fn base_docx(&self) -> Result<Vec<u8>, CollabError> {
        match self.doc.get_map(META).get(BASE_KEY) {
            Some(ValueOrContainer::Value(LoroValue::Binary(bytes))) => Ok(bytes.to_vec()),
            _ => Err(CollabError::Malformed),
        }
    }

    /// The DOCX file of the current version: the first version's package, whose parts the
    /// shared document does not hold keep their bytes, with the main part of the current
    /// version. A picture of [`Self::missing_media`] is a gray one in it, which every copy that
    /// reads the file again takes for the picture that it stands for.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::File`] when the file cannot be read or written, and
    /// [`CollabError::Diverged`] when the first version does not lead to the current one.
    pub fn export_docx(&self) -> Result<Vec<u8>, CollabError> {
        let base = self.base_docx()?;
        let (source, _) = self.current(&self.doc, &base)?;
        source
            .write_package(&base, &Limits::default())
            .map_err(|error| CollabError::File(error.to_string()))
    }

    /// The pictures that the shared document names and that this copy lacks the bytes of, for
    /// a host that fetches them by their hashes and gives them to [`Self::add_media`] before it
    /// exports a file: a file written without them shows a gray picture in their place.
    #[must_use]
    pub fn missing_media(&self) -> Vec<MediaName> {
        let mut found = BTreeSet::new();
        let mut take = |values: Marks| {
            let drawings = values.iter().filter(|(key, _)| is_drawing_key(key));
            found.extend(drawings.flat_map(|(_, value)| names_in(value)));
        };
        for story in stories(&self.doc) {
            for item in story.text.to_delta() {
                if let TextDelta::Insert {
                    attributes: Some(attributes),
                    ..
                } = item
                {
                    let values = attributes.iter();
                    take(
                        values
                            .filter_map(|(key, value)| Some((key.clone(), string_of(Some(value))?)))
                            .collect(),
                    );
                }
            }
            story.paragraphs.for_each(|_, paragraph| {
                if let ValueOrContainer::Container(Container::Map(paragraph)) = paragraph {
                    take(string_values(&paragraph));
                }
            });
        }
        found.retain(|name| self.media.bytes(name).is_none());
        found.into_iter().collect()
    }

    /// Takes the bytes `bytes` of a picture that the shared document names, and gives whether a
    /// drawing of this copy waited for them. The bytes are of the picture whose hash they have,
    /// whatever the host asked for.
    pub fn add_media(&mut self, bytes: &[u8]) -> bool {
        self.media.add(bytes)
    }

    /// The pictures that this copy brought into the shared document since the last call, such as
    /// one that an agent's file holds ([`Self::merge_agent_docx`]), for the host to store by
    /// their hashes before it hands the update over.
    pub fn take_new_media(&mut self) -> Vec<MediaFile> {
        self.media.take_fresh()
    }

    /// The pictures of this copy.
    pub(crate) const fn media(&self) -> &Media {
        &self.media
    }

    /// The source of the version that `doc`, this document or a fork of it, holds, made from
    /// the first version `base`, and its bridge.
    fn current(&self, doc: &LoroDoc, base: &[u8]) -> Result<(SourceDocument, Bridge), CollabError> {
        let mut source = open_source(base)?;
        let mut bridge = self.bridge(&source, base)?;
        if bridge.plain {
            // The tracked changes of the first version, which the shared document does not
            // hold, stay in the file as they are.
            source = open_in(base, MarkupMode::NoMarkup)?;
            bridge = base_bridge(&source, base, true)?.0;
            bridge.media = self.media.clone();
            bridge.plain = true;
        }
        bridge.apply(doc, &[CollabDelta::Document], &mut source)?;
        Ok((source, bridge))
    }

    /// The bridge of the source `source` of the first version `base` and this document.
    pub(crate) fn bridge(
        &self,
        source: &SourceDocument,
        base: &[u8],
    ) -> Result<Bridge, CollabError> {
        let began_first = began_first(&self.doc);
        let (mut bridge, revised) = base_bridge(source, base, began_first)?;
        bridge.media = self.media.clone();
        if began_first {
            bridge.plain = revised;
            bridge.comments.leave_out(source);
        }
        Ok(bridge)
    }

    /// The form of the shared document.
    fn schema(&self) -> Option<i64> {
        match self.doc.get_map(META).get(SCHEMA_KEY) {
            Some(ValueOrContainer::Value(LoroValue::I64(schema))) => Some(schema),
            _ => None,
        }
    }

    /// Raises the shared document to the form that what it holds needs, so that a version that
    /// does not read that form opens it no more: a change of this copy comes with the stories
    /// besides the body and the floating drawings, which every copy of this version holds. No
    /// undo takes the form back.
    pub(crate) fn raise_schema(&self) -> Result<(), CollabError> {
        let Some(form) = self.schema().filter(|form| *form < DRAWINGS_SCHEMA) else {
            return Ok(());
        };
        let meta = self.doc.get_map(META);
        meta.insert(SCHEMA_KEY, DRAWINGS_SCHEMA)?;
        if form == FIRST_SCHEMA {
            meta.insert(RAISED_KEY, true)?;
        }
        self.doc
            .commit_with(CommitOptions::new().origin(FORM_ORIGIN));
        Ok(())
    }

    /// The people that the people part of the document's first version names, in its order,
    /// each with the account that Word recorded for it (**Imported author**), for a host that
    /// links them to its own accounts. None of it reaches a file: the export keeps the first
    /// version's people part as the file had it, and names a new author by the name alone.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] when the shared document holds no first version, and
    /// [`CollabError::File`] for a first version that the engine does not read.
    pub fn imported_authors(&self) -> Result<Vec<PersonEntry>, CollabError> {
        Ok(open_source(&self.base_docx()?)?.people_entries())
    }

    /// Whom each tracked change, comment and reply that the update `update` adds, or whose
    /// attribution it changes, names as its author, as a JSON array of objects with the keys
    /// `user_id`, `connector_id` and `verified`, for a room that takes an update only from the
    /// one that it names. One that this document held before, such as one that the undo of an
    /// acceptance brings back or that comes a second time, is left out, unless it now stands on
    /// other text. This document stays as it is. `None` when the update needs operations that
    /// this document lacks.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update.
    pub fn update_attributions(&mut self, update: &[u8]) -> Result<Option<String>, CollabError> {
        let mut claims = self.take_claims()?;
        let Some(found) = claims.read(&self.doc, update)? else {
            return Ok(None);
        };
        self.claims = Some(claims);
        serde_json::to_string(&found)
            .map(Some)
            .map_err(|error| CollabError::Crdt(error.to_string()))
    }

    /// The reader of an update on a copy of this document, which holds what this document
    /// holds. The caller gives it back: one that a failure left half done is dropped.
    fn take_claims(&mut self) -> Result<Claims, CollabError> {
        let mut claims = match self.claims.take() {
            Some(claims) => claims,
            None => Claims::of(&self.doc)?,
        };
        claims.follow(&self.doc)?;
        Ok(claims)
    }

    /// Whether the update `update` is one that the commenter `actor` may send (**Commenter
    /// update**): their own suggestions to insert and to delete text, their own comments and
    /// replies, a thread that they resolve or reopen, and what they take back of their own.
    /// Everything else is `false`: a change of the text, its look or its tables that is no
    /// suggestion, an acceptance, also of their own suggestion, a change of what another person
    /// or a file suggested or wrote, and a name that is not `actor`'s. A guest, who has no
    /// account ([`Attribution::unverified`]), suggests and comments too, and takes back what a
    /// guest made, since nothing tells one guest from another. An update that this document holds already is `true`. This document stays
    /// as it is. `None` when the update needs operations that this document lacks.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update.
    pub fn check_commenter_update(
        &mut self,
        update: &[u8],
        actor: &Attribution,
    ) -> Result<Option<bool>, CollabError> {
        let claims = self.take_claims()?;
        let found =
            is_commenter_update(&self.doc, (claims.copy(), claims.imported()), update, actor)?;
        if found.is_some() {
            self.claims = Some(claims);
        }
        Ok(found)
    }

    /// The actors of the operations of the update `update` that this document does not hold yet,
    /// each once and in order, so that a room takes no operations under the actor of another
    /// person's copy, which would take the place of that copy's next ones. One update may name
    /// several: a copy that merges an agent's edits sends them under an actor of their own
    /// ([`Self::merge_agent_docx`]). An update that this document holds already has none. The
    /// actor 0 stands for every actor of the first version, whose operations no copy makes: that
    /// of its body, which is 0, and that of its other stories. So a room that refuses the actor 0
    /// refuses an update that is forged under any of them, and [`Self::apply_update`] refuses it
    /// too. This document stays as it is. `None` when the update needs operations that this
    /// document lacks.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no update.
    pub fn update_actors(&mut self, update: &[u8]) -> Result<Option<Vec<u64>>, CollabError> {
        let claims = self.take_claims()?;
        let copy = claims.copy();
        let status = copy.import(update).map_err(|_| CollabError::Malformed)?;
        if status.pending.is_some() {
            return Ok(None);
        }
        let held = self.doc.oplog_vv();
        let mut actors: Vec<u64> = copy
            .oplog_vv()
            .iter()
            .filter(|(actor, end)| held.get(actor).is_none_or(|known| known < end))
            .map(|(actor, _)| {
                if is_first_actor(*actor) {
                    BASE_ACTOR
                } else {
                    *actor
                }
            })
            .collect();
        actors.sort_unstable();
        actors.dedup();
        self.claims = Some(claims);
        Ok(Some(actors))
    }

    /// Makes this copy hold what `earlier` holds, a copy of one of its versions, and drops the
    /// operations after it, which no other copy may have taken. The actor and its IDs stay, and
    /// so do the updates that wait.
    pub(crate) fn go_back_to(&mut self, earlier: &Self) -> Result<(), CollabError> {
        let mut back = Self::load(&earlier.export_snapshot()?)?;
        back.set_actor(self.actor())?;
        back.next_id = self.next_id;
        back.handed = self.handed.clone();
        back.media = self.media.clone();
        for update in std::mem::take(&mut self.waiting) {
            back.apply_update(&update)?;
        }
        *self = back;
        Ok(())
    }

    /// The actor of this copy's operations.
    #[must_use]
    pub fn actor(&self) -> u64 {
        self.doc.peer_id()
    }

    /// Makes `actor` the actor of this copy's next operations, as a room gives each copy its
    /// own. Two copies that write with the same actor break the shared document.
    ///
    /// # Errors
    ///
    /// Returns the CRDT's error for the actor of the first version and for an actor that it
    /// refuses.
    pub fn set_actor(&mut self, actor: u64) -> Result<(), CollabError> {
        if is_first_actor(actor) {
            return Err(CollabError::Crdt(
                "the actor of the first version".to_owned(),
            ));
        }
        self.doc.set_peer_id(actor)?;
        self.next_id = 0;
        Ok(())
    }

    /// Writes the DOCX file `docx`, which an agent made from the document as it was at the
    /// version `version`, as the agent's change: each character that the agent changed from
    /// that version, so that what others wrote since stays where it is. The tracked changes and
    /// the comments that are new in the file are those of `agent`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Malformed`] for bytes that are no version of this document, and
    /// the errors of [`Self::from_docx`].
    pub fn merge_agent_docx(
        &mut self,
        version: &[u8],
        docx: &[u8],
        agent: &Attribution,
    ) -> Result<AgentBatch, CollabError> {
        let read = Frontiers::decode(version).map_err(|_| CollabError::Malformed)?;
        let fork = self.doc.fork_at(&read)?;
        configure(&fork);
        let source = open_source(docx)?;
        let actor = fork.peer_id();
        let base = self.base_docx()?;
        let first = open_source(&base)?;
        let known = self.bridge(&first, &base)?;
        let switched_on =
            source.tracks_revisions() && !definitions::shared_tracking(&fork, &known.base);
        if known.plain && (switched_on || is_revised(&source, docx)?) {
            return Err(CollabError::NotShared);
        }
        let has_stories = !fork.get_map(crate::store::STORIES).is_empty()
            || !first.drawings().is_empty()
            || !source.drawings().is_empty()
            || !source.text_fields().is_empty();
        let read = if has_stories || (!known.plain && has_comments(&fork, &source)) {
            Some(self.current(&fork, &base)?)
        } else {
            None
        };
        let comments = match &read {
            Some((_, bridge)) if !known.plain => bridge.comments.kept_in(&fork, &source),
            _ => Comments::default(),
        };
        // The definitions come first, in a commit of their own outside the batch, so that an
        // undo of the batch leaves the styles and the lists that other copies may name since.
        definitions::write(&fork, &source, &known.base, Writing::Added)?;
        fork.commit_with(CommitOptions::new().origin(AGENT_ORIGIN));
        let defined = fork.oplog_vv().get(&actor).copied().unwrap_or(0);
        let mut next = 0;
        let mut pen = Pen::new(actor, &mut next, None, agent.clone());
        pen.learn(&fork);
        let read = (comments, read.as_ref(), &known);
        let pictures = known.pictures.as_ref();
        let pictures = pictures.map_or_default(|held| kept_pictures(held, &first, &source));
        let mut bridge = Bridge::rewrite(&fork, &source, read, pictures, &mut pen)?;
        fork.commit_with(CommitOptions::new().origin(AGENT_ORIGIN));
        let written = fork.oplog_vv().get(&actor).copied().unwrap_or(0);
        // The new stories come after the batch, so that its undo leaves them their text.
        bridge.write_born((&fork, &source), &mut pen)?;
        fork.commit_with(CommitOptions::new().origin(AGENT_ORIGIN));
        let before = self.doc.oplog_vv();
        self.doc
            .import_with(&fork.export(ExportMode::updates(&before))?, AGENT_ORIGIN)
            .map_err(|_| CollabError::Malformed)?;
        self.raise_schema()?;
        // The rise of the form is an operation of this copy, which the others need too.
        let update = self.doc.export(ExportMode::updates(&before))?;
        let from = before.get(&actor).copied().unwrap_or(0).max(defined);
        Ok(AgentBatch {
            change: CollabChange {
                update,
                deltas: self.take_deltas(),
            },
            id: BatchId::new(actor, from..written.max(from)),
        })
    }

    /// Whether this copy holds every operation of the agent's batch `batch`, which an undo of
    /// the batch needs.
    #[must_use]
    pub fn holds_batch(&self, batch: &BatchId) -> bool {
        self.doc
            .oplog_vv()
            .get(&batch.actor)
            .is_some_and(|counter| *counter >= batch.counters.end)
    }

    /// Undoes the agent's batch `batch` alone: each of its operations that later changes left
    /// in effect, as this copy's operations.
    ///
    /// # Errors
    ///
    /// Returns the CRDT's error, also for a batch that this copy does not hold
    /// ([`Self::holds_batch`]).
    pub fn undo_agent_batch(&mut self, batch: &BatchId) -> Result<CollabChange, CollabError> {
        let before = self.doc.oplog_vv();
        // A batch that changed only definitions or the switch of Track Changes holds no
        // operation that an undo takes back.
        if !batch.counters.is_empty() {
            let span = IdSpan::new(batch.actor, batch.counters.start, batch.counters.end);
            self.doc.set_next_commit_origin(AGENT_ORIGIN);
            let commit =
                self.doc
                    .inner()
                    .undo_internal(span, &mut HashMap::default(), None, &mut |_| {})?;
            drop(commit);
            self.doc
                .commit_with(CommitOptions::new().origin(AGENT_ORIGIN));
            self.settle_undo(&before)?;
        }
        Ok(CollabChange {
            update: self.doc.export(ExportMode::updates(&before))?,
            deltas: self.take_deltas(),
        })
    }

    /// Takes back what an undo or a redo since the version `before` brought back too much: the
    /// stamps of tracked changes on characters that never carried them, which would name a
    /// person for text of another.
    pub(crate) fn settle_undo(&mut self, before: &VersionVector) -> Result<(), CollabError> {
        if take_strays(&self.doc, before, &mut self.past)? {
            self.commit_settled();
        }
        Ok(())
    }

    /// Commits what this copy changed of the comments' ranges after an undo, which no undo takes
    /// back.
    pub(crate) fn commit_settled(&self) {
        self.doc
            .commit_with(CommitOptions::new().origin(SETTLED_ORIGIN));
    }

    /// The Loro document.
    pub(crate) const fn loro(&self) -> &LoroDoc {
        &self.doc
    }

    /// The changes that the updates and the undos made since the last call.
    pub(crate) fn take_deltas(&self) -> Vec<CollabDelta> {
        std::mem::take(&mut *self.deltas.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The Loro document and the pen of this copy's own changes, which signs as `attribution`
    /// with the name `author`.
    pub(crate) fn with_pen(
        &mut self,
        author: Option<String>,
        attribution: Attribution,
    ) -> (&LoroDoc, Pen<'_>) {
        let actor = self.doc.peer_id();
        let pen = Pen::new(actor, &mut self.next_id, author, attribution);
        (&self.doc, pen)
    }

    /// Commits what this copy wrote of the engine's changes.
    pub(crate) fn commit_engine(&self) {
        self.doc
            .commit_with(CommitOptions::new().origin(ENGINE_ORIGIN));
    }

    /// Commits the definitions, the switch of Track Changes or the new stories that this copy
    /// wrote, which no undo takes back.
    pub(crate) fn commit_apart(&self) {
        self.doc
            .commit_with(CommitOptions::new().origin(DEFINITIONS_ORIGIN));
    }
}

/// The edit engine's source of the DOCX file `docx`, whose deleted text is part of its text, as
/// the shared document holds it.
///
/// # Errors
///
/// Returns [`CollabError::File`] for a file that the engine does not read.
pub(crate) fn open_source(docx: &[u8]) -> Result<SourceDocument, CollabError> {
    open_in(docx, MarkupMode::InlineMarkup)
}

/// The edit engine's source of the DOCX file `docx`, whose text is read in the markup mode
/// `mode`.
fn open_in(docx: &[u8], mode: MarkupMode) -> Result<SourceDocument, CollabError> {
    let mut options = Options::default();
    options.markup_mode = mode;
    PreparedDocument::open(docx, &options)
        .and_then(|prepared| prepared.source_document())
        .map_err(|error| CollabError::File(error.to_string()))
}

/// Whether the own values of the document `after` differ from those of `before` as a rise of
/// its form makes them differ, or not at all: to the form of the floating drawings from an
/// earlier one.
pub(crate) fn is_raise(before: &LoroDoc, after: &LoroDoc) -> bool {
    let [old, new] = [before, after].map(|doc| doc.get_map(META).get_deep_value());
    let (LoroValue::Map(old), LoroValue::Map(new)) = (old, new) else {
        return false;
    };
    let form = match old.get(SCHEMA_KEY) {
        Some(LoroValue::I64(form)) => *form,
        _ => return *new == *old,
    };
    let mut raised = (*old).clone();
    if form < DRAWINGS_SCHEMA {
        raised.insert(SCHEMA_KEY.to_owned(), LoroValue::I64(DRAWINGS_SCHEMA));
        if form == FIRST_SCHEMA {
            raised.insert(RAISED_KEY.to_owned(), LoroValue::Bool(true));
        }
    }
    *new == *old || *new == raised
}

/// Whether the shared document `doc` began in the first form, whether it took a later one or not.
fn began_first(doc: &LoroDoc) -> bool {
    let meta = doc.get_map(META);
    let first = LoroValue::I64(FIRST_SCHEMA);
    meta.get(RAISED_KEY).is_some()
        || matches!(meta.get(SCHEMA_KEY), Some(ValueOrContainer::Value(form)) if form == first)
}

/// Makes the shared document `doc` of an earlier form hold what it lacks of its first version,
/// the stories besides the body and the floating drawings, with the operations that every copy
/// makes of them: they come right after the first version, so that what copies wrote since stands
/// beside them.
fn complete_first(doc: &LoroDoc) -> Result<(), CollabError> {
    let base = match doc.get_map(META).get(BASE_KEY) {
        Some(ValueOrContainer::Value(LoroValue::Binary(bytes))) => bytes.to_vec(),
        _ => return Err(CollabError::Malformed),
    };
    let first = LoroDoc::new();
    write_first(&first, &open_source(&base)?, &base, began_first(doc))?;
    let mut known = first.oplog_vv();
    known.remove(&DRAWINGS_ACTOR);
    if doc.get_map(META).get(STORIES_KEY).is_none() {
        known.remove(&STORIES_ACTOR);
    }
    doc.import_with(&first.export(ExportMode::updates(&known))?, FORM_ORIGIN)
        .map_err(|_| CollabError::Malformed)?;
    Ok(())
}

/// Whether the shared document `doc` or the file of `source` holds comments.
fn has_comments(doc: &LoroDoc, source: &SourceDocument) -> bool {
    !doc.get_map(crate::store::COMMENTS).is_empty() || !source.comment_threads().is_empty()
}

/// Whether the source `source` of the file `docx` holds tracked changes.
fn is_revised(source: &SourceDocument, docx: &[u8]) -> Result<bool, CollabError> {
    Ok(base_bridge(source, docx, false)?.1)
}

/// Writes the first version, `source` read from `docx`, into the empty document `doc` as the
/// actor of the first version, and gives the bridge of the two and whether the first version
/// holds tracked changes. The operations are those of every earlier form, which knows no story
/// but the body.
pub(crate) fn write_base(
    doc: &LoroDoc,
    source: &SourceDocument,
    docx: &[u8],
) -> Result<(Bridge, bool), CollabError> {
    configure(doc);
    doc.set_peer_id(BASE_ACTOR)?;
    let meta = doc.get_map(META);
    meta.insert(SCHEMA_KEY, SCHEMA)?;
    meta.insert(BASE_KEY, LoroValue::Binary(docx.to_vec().into()))?;
    let mut next = 0;
    let mut pen = Pen::new(BASE_ACTOR, &mut next, None, Attribution::unverified());
    let mut bridge = Bridge::import(doc, source, &mut pen)?;
    let revised = pen.signed();
    // The comments come after the body, so that the body's IDs do not depend on them.
    bridge.write_comments(doc, source, &mut pen)?;
    doc.commit_with(CommitOptions::new().origin(ENGINE_ORIGIN));
    Ok((bridge, revised))
}

/// The bridge of the source `source` of the first version `docx` and of every shared document
/// of it, found by writing the first version into a document of its own, and whether the first
/// version holds tracked changes.
fn base_bridge(
    source: &SourceDocument,
    docx: &[u8],
    began_first: bool,
) -> Result<(Bridge, bool), CollabError> {
    write_first(&LoroDoc::new(), source, docx, began_first)
}

/// Writes the first version as [`write_base`] does, then its stories besides the body as the
/// actor [`STORIES_ACTOR`] and its floating drawings as the actor [`DRAWINGS_ACTOR`], for a shared document that began in the first form when
/// `began_first`, which holds no tracked change of its first version.
fn write_first(
    doc: &LoroDoc,
    source: &SourceDocument,
    docx: &[u8],
    began_first: bool,
) -> Result<(Bridge, bool), CollabError> {
    let (mut bridge, revised) = write_base(doc, source, docx)?;
    doc.set_peer_id(STORIES_ACTOR)?;
    let mut next = 0;
    let mut pen = Pen::new(STORIES_ACTOR, &mut next, None, Attribution::unverified());
    bridge.plain = began_first && revised;
    bridge.write_first_stories(doc, source, &mut pen)?;
    doc.get_map(META).insert(STORIES_KEY, true)?;
    doc.commit_with(CommitOptions::new().origin(FORM_ORIGIN));
    doc.set_peer_id(DRAWINGS_ACTOR)?;
    let mut next = 0;
    let mut pen = Pen::new(DRAWINGS_ACTOR, &mut next, None, Attribution::unverified());
    bridge.write_first_drawings(doc, source, &mut pen)?;
    bridge.plain = false;
    doc.get_map(META).insert(DRAWINGS_KEY, true)?;
    doc.commit_with(CommitOptions::new().origin(FORM_ORIGIN));
    Ok((bridge, revised))
}
