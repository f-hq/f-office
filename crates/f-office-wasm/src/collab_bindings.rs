//! The live room's `wasm-bindgen` bindings: [`JsSharedDocument`] and [`JsAgentBatch`], wrapping
//! the shared document of `f-office-docs-collab` ([`CollabDoc`]) in the same WebAssembly module
//! as [`crate::JsRenderer`], so that the room on the server and a page load the CRDT of a
//! document, exchange its updates and write its checkpoints without a second module.

use f_office::transaction::{PersonEntry, WordAccount};
use f_office_docs_collab::{AgentBatch, Attribution, BatchId, CollabDoc, MediaFile, MediaName};
use wasm_bindgen::prelude::*;

use crate::docs_bindings::js;

/// The shared document that `state` holds, whose first version is the `.docx` file `base`, or
/// why it is none.
fn loaded(state: &[u8], base: &[u8]) -> Result<CollabDoc, String> {
    let doc = CollabDoc::load(state).map_err(|error| error.to_string())?;
    if doc.base_docx().map_err(|error| error.to_string())? != base {
        return Err("the state's first version is another file than the one given".to_owned());
    }
    Ok(doc)
}

/// Whom the changes of the account `user_id` through the connector `connector_id` name.
fn signer(user_id: Option<String>, connector_id: Option<String>) -> Attribution {
    match (user_id, connector_id) {
        (Some(user), Some(connector)) => Attribution::agent(user, connector),
        (Some(user), None) => Attribution::user(user),
        (None, _) => Attribution::unverified(),
    }
}

/// The JSON array of the numbers `actors` as decimal strings.
fn decimals(actors: &[u64]) -> String {
    let quoted: Vec<String> = actors.iter().map(|actor| format!("\"{actor}\"")).collect();
    format!("[{}]", quoted.join(","))
}

/// The shared document of one document for JavaScript, as [`CollabDoc`] says.
#[wasm_bindgen(js_name = SharedDocument)]
#[derive(Debug)]
pub struct JsSharedDocument(CollabDoc);

#[wasm_bindgen(js_class = SharedDocument)]
impl JsSharedDocument {
    /// The shared document of the `.docx` file `docx`, as its first version
    /// ([`CollabDoc::from_docx`]).
    ///
    /// # Errors
    ///
    /// Throws for a file that the engine does not read.
    #[wasm_bindgen(js_name = fromDocx)]
    pub fn from_docx(docx: &[u8]) -> Result<Self, JsError> {
        CollabDoc::from_docx(docx).map(Self).map_err(js)
    }

    /// The shared document that `state` holds, whose first version is the `.docx` file `base`
    /// ([`CollabDoc::load`]): a snapshot, or an update of its whole history.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no state of a shared document, for a state of another form,
    /// and for a state whose first version is another file than `base`.
    pub fn load(state: &[u8], base: &[u8]) -> Result<Self, JsError> {
        loaded(state, base)
            .map(Self)
            .map_err(|error| JsError::new(&error))
    }

    /// The actor of this copy's own operations.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn actor(&self) -> u64 {
        self.0.actor()
    }

    /// Makes `actor`, which the room gave at the join, the actor of this copy's own operations
    /// ([`CollabDoc::set_actor`]).
    ///
    /// # Errors
    ///
    /// Throws for an actor that the CRDT refuses.
    #[wasm_bindgen(js_name = setActor)]
    pub fn set_actor(&mut self, actor: u64) -> Result<(), JsError> {
        self.0.set_actor(actor).map_err(js)
    }

    /// The operations that this copy holds, by actor (the **state vector**), which another copy
    /// answers with [`Self::missing`].
    #[wasm_bindgen(js_name = stateVector)]
    #[must_use]
    pub fn state_vector(&self) -> Vec<u8> {
        self.0.export_state_vector()
    }

    /// The update of the operations that this copy holds and the copy of the state vector
    /// `state_vector` lacks.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no state vector.
    pub fn missing(&self, state_vector: &[u8]) -> Result<Vec<u8>, JsError> {
        self.0.export_updates_since(state_vector).map_err(js)
    }

    /// Takes the update `update` of another copy, and gives whether it held an operation that
    /// this copy did not hold.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no update.
    pub fn apply(&mut self, update: &[u8]) -> Result<bool, JsError> {
        let before = self.0.export_version();
        self.0.apply_update(update).map_err(js)?;
        Ok(self.0.export_version() != before)
    }

    /// Whom each tracked change, comment and reply that the update `update` adds, or whose
    /// attribution it changes, names as its author ([`CollabDoc::update_attributions`]): a JSON
    /// array of objects with the keys `user_id`, `connector_id` and `verified`, or `undefined`
    /// when the update needs operations that this copy lacks. This copy stays as it is.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no update.
    #[wasm_bindgen(js_name = updateAttributions)]
    pub fn update_attributions(&mut self, update: &[u8]) -> Result<Option<String>, JsError> {
        self.0.update_attributions(update).map_err(js)
    }

    /// Whether a commenter may send the update `update`, whose sender is `actor_json`, a JSON
    /// object as [`Self::update_attributions`] gives one
    /// ([`CollabDoc::check_commenter_update`]): `true` when it only suggests, comments and takes
    /// back what the sender made, and for operations that this copy holds already, `false` when
    /// it changes anything else, and `undefined` when it needs operations that this copy lacks.
    /// This copy stays as it is.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no update and for an `actor_json` of another form.
    #[wasm_bindgen(js_name = checkCommenterUpdate)]
    pub fn check_commenter_update(
        &mut self,
        update: &[u8],
        actor_json: &str,
    ) -> Result<Option<bool>, JsError> {
        let actor = Attribution::from_json(actor_json).map_err(js)?;
        self.0.check_commenter_update(update, &actor).map_err(js)
    }

    /// The actors of the operations of the update `update` that this copy does not hold yet
    /// ([`CollabDoc::update_actors`]): a JSON array of decimal strings, in the order of the
    /// numbers, since a JavaScript number does not hold every actor. `"0"` stands for every actor
    /// of the first version, whose operations no copy makes. It is `[]` for an update
    /// that this copy holds already, and `undefined` when the update needs operations that
    /// this copy lacks. This copy stays as it is.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no update.
    #[wasm_bindgen(js_name = updateActors)]
    pub fn update_actors(&mut self, update: &[u8]) -> Result<Option<String>, JsError> {
        let actors = self.0.update_actors(update).map_err(js)?;
        Ok(actors.map(|actors| decimals(&actors)))
    }

    /// The stored state of the whole document, which [`Self::load`] takes and a checkpoint
    /// keeps.
    ///
    /// # Errors
    ///
    /// Throws the CRDT's error.
    pub fn snapshot(&self) -> Result<Vec<u8>, JsError> {
        self.0.export_snapshot().map_err(js)
    }

    /// The `.docx` file of the current version, with every part that the shared document does
    /// not hold as the first version had it ([`CollabDoc::export_docx`]).
    ///
    /// # Errors
    ///
    /// Throws when the engine refuses a change that leads from the first version to the
    /// current one.
    #[wasm_bindgen(js_name = exportDocx)]
    pub fn export_docx(&self) -> Result<Vec<u8>, JsError> {
        self.0.export_docx().map_err(js)
    }

    /// The pictures that the document names and whose bytes this copy lacks
    /// ([`CollabDoc::missing_media`]): a JSON array of objects with the keys `sha256`,
    /// `content_type` and `size`. The host gives their bytes to [`Self::add_media`] before
    /// [`Self::export_docx`], which else writes a gray picture in the place of each.
    ///
    /// # Errors
    ///
    /// Throws when the list cannot be written.
    #[wasm_bindgen(js_name = missingMedia)]
    pub fn missing_media(&self) -> Result<String, JsError> {
        let missing = self.0.missing_media();
        let named: Vec<NamedMedia<'_>> = missing.iter().map(NamedMedia::of).collect();
        serde_json::to_string(&named).map_err(js)
    }

    /// Takes the bytes `bytes` of a picture that the document names, by the hash that they have.
    #[wasm_bindgen(js_name = addMedia)]
    pub fn add_media(&mut self, bytes: &[u8]) {
        self.0.add_media(bytes);
    }

    /// The pictures that this copy brought into the document since the last call, such as those of
    /// an agent's file ([`Self::merge_agent_docx`]), for the host to store by their hashes before
    /// it sends the update ([`CollabDoc::take_new_media`]).
    #[wasm_bindgen(js_name = takeNewMedia)]
    pub fn take_new_media(&mut self) -> Vec<JsMediaFile> {
        let new = self.0.take_new_media().into_iter();
        new.map(JsMediaFile).collect()
    }

    /// The current version (the **shared version**), which an agent names as the version that
    /// it read.
    #[must_use]
    pub fn version(&self) -> Vec<u8> {
        self.0.export_version()
    }

    /// Writes the `.docx` file `docx`, which an agent made from the document as it was at the
    /// version `version`, as the agent's change ([`CollabDoc::merge_agent_docx`]). Its new
    /// tracked changes and comments name the account `owner_user_id` and the connector
    /// `connector_id`, or no one without an account.
    ///
    /// # Errors
    ///
    /// Throws for bytes that are no version of this document, and for a file that the engine
    /// does not read.
    #[wasm_bindgen(js_name = mergeAgentDocx)]
    pub fn merge_agent_docx(
        &mut self,
        version: &[u8],
        docx: &[u8],
        owner_user_id: Option<String>,
        connector_id: Option<String>,
    ) -> Result<JsAgentBatch, JsError> {
        self.0
            .merge_agent_docx(version, docx, &signer(owner_user_id, connector_id))
            .map(JsAgentBatch)
            .map_err(js)
    }

    /// Whether this copy holds every operation of the agent's batch of the actor `actor` with
    /// the counters from `counter_start` to `counter_end`, which its undo needs.
    #[wasm_bindgen(js_name = holdsBatch)]
    #[must_use]
    pub fn holds_batch(&self, actor: u64, counter_start: i32, counter_end: i32) -> bool {
        self.0
            .holds_batch(&BatchId::new(actor, counter_start..counter_end))
    }

    /// Undoes the agent's batch of the actor `actor` with the counters from `counter_start` to
    /// `counter_end` alone, and gives the update of the undo ([`CollabDoc::undo_agent_batch`]).
    ///
    /// # Errors
    ///
    /// Throws the CRDT's error, also for a batch that this copy does not hold.
    #[wasm_bindgen(js_name = undoAgentBatch)]
    pub fn undo_agent_batch(
        &mut self,
        actor: u64,
        counter_start: i32,
        counter_end: i32,
    ) -> Result<Vec<u8>, JsError> {
        self.0
            .undo_agent_batch(&BatchId::new(actor, counter_start..counter_end))
            .map(|change| change.update)
            .map_err(js)
    }

    /// The people that Word's people part of the document's first version names, in its
    /// order, with the account that Word recorded for each ([`CollabDoc::imported_authors`]),
    /// for a host that links them to its own accounts: a JSON array of objects with the keys
    /// `author` (the name that the person's tracked changes and comments carry), `provider`
    /// (`w15:providerId`, such as `AD`, `Windows Live` or `None`), `user_id` (`w15:userId`)
    /// and `email` (the address that the ID holds), each of the last three `null` when Word
    /// recorded none. Nothing of it goes into a file that the document writes.
    ///
    /// # Errors
    ///
    /// Throws for a first version that the engine does not read.
    #[wasm_bindgen(js_name = importedAuthors)]
    pub fn imported_authors(&self) -> Result<String, JsError> {
        let entries = self.0.imported_authors().map_err(js)?;
        let authors: Vec<ImportedAuthor<'_>> = entries.iter().map(ImportedAuthor::of).collect();
        serde_json::to_string(&authors).map_err(js)
    }
}

/// One picture of [`JsSharedDocument::missing_media`], as JavaScript reads it.
#[derive(serde::Serialize)]
struct NamedMedia<'a> {
    sha256: &'a str,
    content_type: &'static str,
    size: u64,
}

impl<'a> NamedMedia<'a> {
    /// The picture of the name `name`.
    fn of(name: &'a MediaName) -> Self {
        Self {
            sha256: &name.sha256,
            content_type: name.content_type(),
            size: name.size,
        }
    }
}

/// A picture that a copy brought into the shared document, for JavaScript, as [`MediaFile`] says.
#[wasm_bindgen(js_name = MediaFile)]
#[derive(Debug)]
pub struct JsMediaFile(MediaFile);

#[wasm_bindgen(js_class = MediaFile)]
impl JsMediaFile {
    /// The SHA-256 of its bytes in lowercase hexadecimal digits, by which the document names it.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn sha256(&self) -> String {
        self.0.name.sha256.clone()
    }

    /// Its media type, such as `image/png`.
    #[wasm_bindgen(getter, js_name = contentType)]
    #[must_use]
    pub fn content_type(&self) -> String {
        self.0.name.content_type().to_owned()
    }

    /// Its bytes.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.0.data.to_vec()
    }
}

/// One person of [`JsSharedDocument::imported_authors`], as JavaScript reads it.
#[derive(serde::Serialize)]
struct ImportedAuthor<'a> {
    author: &'a str,
    provider: Option<&'a str>,
    user_id: Option<&'a str>,
    email: Option<&'a str>,
}

impl<'a> ImportedAuthor<'a> {
    /// The person of the people part's entry `entry`.
    fn of(entry: &'a PersonEntry) -> Self {
        let account = entry.account.as_ref();
        Self {
            author: &entry.author,
            provider: account.map(|account| account.provider.as_str()),
            user_id: account.map(|account| account.user.as_str()),
            email: account.and_then(WordAccount::email),
        }
    }
}

/// What an agent wrote into the shared document at once, for JavaScript, as [`AgentBatch`]
/// says.
#[wasm_bindgen(js_name = AgentBatch)]
#[derive(Debug)]
pub struct JsAgentBatch(AgentBatch);

#[wasm_bindgen(js_class = AgentBatch)]
impl JsAgentBatch {
    /// The update of the batch, which the room sends to the other copies.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn update(&self) -> Vec<u8> {
        self.0.change.update.clone()
    }

    /// The actor of the batch's operations.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn actor(&self) -> u64 {
        self.0.id.actor
    }

    /// The counter of the batch's first operation.
    #[wasm_bindgen(getter, js_name = counterStart)]
    #[must_use]
    pub fn counter_start(&self) -> i32 {
        self.0.id.counters.start
    }

    /// The counter after the batch's last operation.
    #[wasm_bindgen(getter, js_name = counterEnd)]
    #[must_use]
    pub fn counter_end(&self) -> i32 {
        self.0.id.counters.end
    }
}

#[cfg(test)]
mod tests {
    use f_office::transaction::{
        Affinity, Block, Edit, EditPosition, EditRange, HistoryMode, ImageFile, Inline,
    };
    use f_office::{BlankDocument, Limits, Options, PreparedDocument, blank_document};

    use f_office_docs_collab::CollabDoc;

    use super::{JsAgentBatch, JsSharedDocument, decimals, loaded};

    /// The file `docx` with `text` typed at the start of its first paragraph.
    fn typed(docx: &[u8], text: &str) -> Vec<u8> {
        edited(docx, |at| Edit::ReplaceText {
            range: EditRange::caret(at),
            text: text.to_owned(),
        })
    }

    /// The file `docx` with the edit that `edit` gives for the start of its first paragraph.
    fn edited(docx: &[u8], edit: impl FnOnce(EditPosition) -> Edit) -> Vec<u8> {
        let mut source = PreparedDocument::open(docx, &Options::default())
            .and_then(|prepared| prepared.source_document())
            .unwrap();
        let Some(Block::Paragraph(paragraph)) = source.body_blocks().first().copied() else {
            panic!("the blank document starts with no paragraph");
        };
        let edit = edit(EditPosition::new(paragraph, 0, Affinity::After));
        source.apply(&[edit], None, HistoryMode::New).unwrap();
        source.write_package(docx, &Limits::default()).unwrap()
    }

    /// Two shared documents of a blank file, the second loaded from the first's snapshot, and
    /// the batch of an agent's edit merged into the first.
    fn two_with_an_agent_batch(docx: &[u8]) -> (JsSharedDocument, JsSharedDocument, JsAgentBatch) {
        let mut first = JsSharedDocument::from_docx(docx).unwrap();
        first.set_actor(1).unwrap();
        let mut second = JsSharedDocument::load(&first.snapshot().unwrap(), docx).unwrap();
        second.set_actor(2).unwrap();
        let read = first.version();
        let agent = first
            .merge_agent_docx(
                &read,
                &typed(&first.export_docx().unwrap(), "agent"),
                Some("owner".to_owned()),
                Some("connector".to_owned()),
            )
            .unwrap();
        (first, second, agent)
    }

    #[test]
    fn two_shared_documents_meet_through_their_updates_and_write_the_same_file() {
        let docx = blank_document(&BlankDocument::default()).unwrap();
        let (first, mut second, agent) = two_with_an_agent_batch(&docx);
        let (actor, start, end) = (agent.actor(), agent.counter_start(), agent.counter_end());
        assert!(end > start);
        assert!(!second.holds_batch(actor, start, end));
        let missing = first.missing(&second.state_vector()).unwrap();
        assert_eq!(
            second.update_attributions(&missing).unwrap().as_deref(),
            Some("[]")
        );
        assert!(second.apply(&missing).unwrap());
        assert!(!second.apply(&missing).unwrap());
        assert!(second.holds_batch(actor, start, end));
        assert_eq!(second.export_docx().unwrap(), first.export_docx().unwrap());
    }

    #[test]
    fn a_commenter_may_not_send_a_direct_edit_unless_the_document_holds_it() {
        let docx = blank_document(&BlankDocument::default()).unwrap();
        let (first, mut second, _) = two_with_an_agent_batch(&docx);
        let update = first.missing(&second.state_vector()).unwrap();
        let guest = r#"{"user_id":null,"connector_id":null,"verified":false}"#;
        let verdict =
            |shared: &mut JsSharedDocument| shared.check_commenter_update(&update, guest).unwrap();
        assert_eq!(verdict(&mut second), Some(false));
        assert!(second.apply(&update).unwrap());
        assert_eq!(verdict(&mut second), Some(true));
    }

    #[test]
    fn the_actors_of_an_update_are_decimal_strings() {
        let docx = blank_document(&BlankDocument::default()).unwrap();
        let (first, mut second, agent) = two_with_an_agent_batch(&docx);
        let update = first.missing(&second.state_vector()).unwrap();
        let wanted = format!("[\"{}\"]", agent.actor());
        assert_eq!(second.update_actors(&update).unwrap(), Some(wanted));
        assert!(second.apply(&update).unwrap());
        assert_eq!(second.update_actors(&update).unwrap().unwrap(), "[]");
        assert_eq!(decimals(&[7, u64::MAX]), r#"["7","18446744073709551615"]"#);
    }

    #[test]
    fn the_undo_of_an_agent_batch_reaches_the_other_shared_document_and_a_join() {
        let docx = blank_document(&BlankDocument::default()).unwrap();
        let (mut first, mut second, agent) = two_with_an_agent_batch(&docx);
        second
            .apply(&first.missing(&second.state_vector()).unwrap())
            .unwrap();
        let undo = second
            .undo_agent_batch(agent.actor(), agent.counter_start(), agent.counter_end())
            .unwrap();
        assert!(first.apply(&undo).unwrap());
        assert_eq!(first.export_docx().unwrap(), second.export_docx().unwrap());
        assert_eq!(first.export_docx().unwrap(), docx_of(&docx));
        let whole = first.missing(&CollabDoc::empty_state_vector()).unwrap();
        let joined = JsSharedDocument::load(&whole, &docx).unwrap();
        assert_eq!(joined.export_docx().unwrap(), first.export_docx().unwrap());
        assert!(loaded(&whole, &typed(&docx, "other")).is_err());
    }

    /// The file that a shared document of `docx` writes before any edit.
    fn docx_of(docx: &[u8]) -> Vec<u8> {
        JsSharedDocument::from_docx(docx)
            .unwrap()
            .export_docx()
            .unwrap()
    }

    #[test]
    fn a_picture_of_an_agents_file_goes_to_the_store_and_into_the_room_s_file() {
        let blank = blank_document(&BlankDocument::default()).unwrap();
        let mut first = JsSharedDocument::from_docx(&blank).unwrap();
        let mut second = JsSharedDocument::load(&first.snapshot().unwrap(), &blank).unwrap();
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0".to_vec();
        let read = first.version();
        let size = f_office::Length::from_points(72).unwrap();
        let image = ImageFile::new(f_office::ImageFormat::Png, png.clone(), (size, size)).unwrap();
        let docx = edited(&blank, |at| Edit::InsertPicture {
            at,
            picture: Inline::new(image, "a dot".to_owned()),
        });
        let batch = first.merge_agent_docx(&read, &docx, None, None).unwrap();
        let new = first.take_new_media();
        assert_eq!(new.len(), 1);
        assert_eq!(
            (new[0].bytes(), new[0].content_type()),
            (png.clone(), "image/png".to_owned())
        );
        assert_eq!(first.missing_media().unwrap(), "[]");
        assert!(second.apply(&batch.update()).unwrap());
        let wanted = format!(
            r#"[{{"sha256":"{}","content_type":"image/png","size":{}}}]"#,
            new[0].sha256(),
            png.len()
        );
        assert_eq!(second.missing_media().unwrap(), wanted);
        second.add_media(&png);
        assert_eq!(second.missing_media().unwrap(), "[]");
        assert_eq!(second.export_docx().unwrap(), first.export_docx().unwrap());
    }

    #[test]
    fn the_imported_authors_name_the_accounts_of_the_people_part_and_no_file_gains_one() {
        use f_office_docx::testing::{
            CONTENT_TYPES, CONTENT_TYPES_PART, DOCUMENT, package, word_2013_document,
        };
        let people = concat!(
            r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">"#,
            r#"<w15:person w15:author="Ada Word"><w15:presenceInfo w15:providerId="AD" w15:userId="S::ada@example.com::1f2e"/></w15:person>"#,
            r#"<w15:person w15:author="Guest"/>"#,
            "</w15:people>",
        );
        let docx = package(word_2013_document("<w:p><w:r><w:t>one</w:t></w:r></w:p>"))
            .part(CONTENT_TYPES_PART, CONTENT_TYPES)
            .relationship(DOCUMENT, "rIdPeople", "people", "people.xml")
            .part("word/people.xml", people)
            .zip()
            .unwrap();
        let doc = JsSharedDocument::from_docx(&docx).unwrap();
        let authors = doc.imported_authors().unwrap();
        assert_eq!(
            authors,
            concat!(
                r#"[{"author":"Ada Word","provider":"AD","user_id":"S::ada@example.com::1f2e","email":"ada@example.com"},"#,
                r#"{"author":"Guest","provider":null,"user_id":null,"email":null}]"#,
            )
        );
        let exported = doc.export_docx().unwrap();
        let again = JsSharedDocument::from_docx(&exported).unwrap();
        assert_eq!(again.imported_authors().unwrap(), authors);
        let blank = blank_document(&BlankDocument::default()).unwrap();
        let none = JsSharedDocument::from_docx(&blank).unwrap();
        assert_eq!(none.imported_authors().unwrap(), "[]");
    }
}
