//! The pictures of a live room between the editor and its host: the person's update waits for the
//! host to store the picture that it names, but not for one that does not come, and a picture of
//! another copy shows a gray one until the host gives its bytes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::rc::Rc;
use std::time::Duration;

use f_office_docs_collab::{CollabDoc, MediaFile, MediaName};
use f_office_editor::contract::{
    DocHost, EditorCommand, HostAction, HostCapabilities, NullHost, SyncStatus,
};
use f_office_editor::doc::{DocSession, load_test_fonts};
use f_office_editor::host::{AppHost, HostedView, Replacement};
use gpui::{Context, Task, TestAppContext, VisualTestContext};

use crate::support::{ShellRig, dispatch, open_shell_of, plain};

/// The store of the room, which a host reaches after a time, or not at all.
#[derive(Clone, Default)]
struct Store {
    files: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    /// How many of the next calls fail.
    fails: Rc<Cell<usize>>,
    /// How long a call takes.
    takes: Rc<Cell<Duration>>,
    /// The calls so far.
    calls: Rc<Cell<usize>>,
    /// How many times the host heard that an update can be taken.
    heard: Rc<Cell<usize>>,
}

impl Store {
    /// Counts a call, and gives whether it fails.
    fn call(&self) -> bool {
        self.calls.set(self.calls.get() + 1);
        let fails = self.fails.get();
        self.fails.set(fails.saturating_sub(1));
        fails > 0
    }
}

/// The host of a page with the store `store`.
#[derive(Default)]
struct StoringHost {
    page: NullHost,
    store: Store,
}

impl DocHost for StoringHost {
    fn capabilities(&self) -> HostCapabilities {
        self.page.capabilities()
    }

    fn document_title(&self) -> &str {
        self.page.document_title()
    }

    fn sync_status(&self) -> SyncStatus {
        self.page.sync_status()
    }

    fn send_action(&mut self, action: HostAction) {
        self.page.send_action(action);
    }

    fn save_docx(&mut self, docx: &[u8]) -> Result<(), String> {
        self.page.save_docx(docx)
    }
}

impl AppHost for StoringHost {
    fn collab_changed(&mut self) {
        self.store.heard.set(self.store.heard.get() + 1);
    }

    fn store_media(
        &mut self,
        file: &MediaFile,
        cx: &mut Context<HostedView<Self>>,
    ) -> Option<Task<Result<(), String>>> {
        let (store, file) = (self.store.clone(), file.clone());
        let wait = cx.background_executor().timer(store.takes.get());
        Some(cx.spawn(async move |_, _| {
            wait.await;
            if store.call() {
                return Err("offline".to_owned());
            }
            store
                .files
                .borrow_mut()
                .insert(file.name.sha256.clone(), file.data.to_vec());
            Ok(())
        }))
    }

    fn fetch_media(
        &mut self,
        name: &MediaName,
        cx: &mut Context<HostedView<Self>>,
    ) -> Option<Task<Option<Vec<u8>>>> {
        let (store, sha256) = (self.store.clone(), name.sha256.clone());
        Some(cx.spawn(async move |_, _| {
            let fails = store.call();
            let held = store.files.borrow().get(&sha256).cloned();
            held.filter(|_| !fails)
        }))
    }
}

/// A PNG file of one color.
fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(64, 48, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the test encodes its picture");
    bytes
}

/// The command that inserts [`png`] at the caret.
fn insert() -> EditorCommand {
    EditorCommand::InsertImage {
        bytes: png(),
        filename: Some("chart.png".to_owned()),
    }
}

/// A copy of the room's document `state`.
fn join(state: &[u8]) -> DocSession {
    let (fonts, face_count) = load_test_fonts();
    DocSession::open_room(fonts, face_count, state, None).expect("the copy joins the room")
}

/// The editor of a page in a room with the store `store`, and another copy of the room's
/// document.
fn open_room(
    cx: &mut TestAppContext,
    store: Store,
) -> (ShellRig<StoringHost>, DocSession, &mut VisualTestContext) {
    let docx = plain(&["one", "two"]);
    let state = CollabDoc::from_docx(&docx)
        .and_then(|shared| shared.export_snapshot())
        .expect("the room writes its document");
    let host = StoringHost {
        store,
        ..StoringHost::default()
    };
    let (rig, cx) = open_shell_of(cx, &docx, host);
    let doc = join(&state);
    rig.hosted.update(cx, |hosted, cx| {
        hosted.replace_document(doc, Replacement::AnotherFile, 0.0, cx);
    });
    cx.run_until_parked();
    (rig, join(&state), cx)
}

/// The update of the page's own edits, as the page takes it.
fn taken(rig: &ShellRig<StoringHost>, cx: &mut VisualTestContext) -> Option<Vec<u8>> {
    rig.view
        .update(cx, |view, _| view.take_room_update())
        .expect("the update is written")
}

/// Lets `time` pass in the app.
fn pass(cx: &mut VisualTestContext, time: Duration) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

#[gpui::test]
fn an_update_waits_for_the_picture_that_it_names(cx: &mut TestAppContext) {
    let store = Store::default();
    store.takes.set(Duration::from_secs(2));
    let (rig, mut other, cx) = open_room(cx, store.clone());
    dispatch(&rig.view, cx, insert());
    assert_eq!(taken(&rig, cx), None, "the picture is on its way");
    let heard = store.heard.get();
    pass(cx, Duration::from_secs(3));
    assert_eq!(
        store.heard.get(),
        heard + 1,
        "the host hears that it can go"
    );
    let update = taken(&rig, cx).expect("the update of the picture");
    assert!(update.len() < png().len() + 4_000);
    other.apply_room_update(&update).expect("the copy takes it");
    let missing = other.missing_media();
    assert_eq!(missing.len(), 1);
    let bytes = store.files.borrow()[&missing[0].sha256].clone();
    assert_eq!(bytes, png());
    assert!(other.add_room_media(&bytes).expect("the picture shows"));
    assert!(other.missing_media().is_empty());
}

#[gpui::test]
fn a_store_that_does_not_answer_holds_no_text_back(cx: &mut TestAppContext) {
    let store = Store::default();
    store.takes.set(Duration::from_secs(3_600));
    let (rig, _, cx) = open_room(cx, store);
    dispatch(&rig.view, cx, insert());
    pass(cx, Duration::from_secs(9));
    assert_eq!(taken(&rig, cx), None);
    pass(cx, Duration::from_secs(2));
    assert!(taken(&rig, cx).is_some());
}

#[gpui::test]
fn a_store_that_fails_is_tried_again_after_the_update_went(cx: &mut TestAppContext) {
    let store = Store::default();
    store.fails.set(2);
    let (rig, _, cx) = open_room(cx, store.clone());
    dispatch(&rig.view, cx, insert());
    cx.run_until_parked();
    assert!(taken(&rig, cx).is_some(), "the failure holds nothing back");
    assert!(store.files.borrow().is_empty());
    pass(cx, Duration::from_secs(1));
    assert_eq!(store.calls.get(), 2);
    pass(cx, Duration::from_secs(2));
    assert_eq!(store.calls.get(), 3);
    assert_eq!(store.files.borrow().len(), 1);
    pass(cx, Duration::from_secs(600));
    assert_eq!(store.calls.get(), 3, "a stored picture is stored once");
}

#[gpui::test]
fn a_picture_of_another_copy_shows_once_the_host_gives_it(cx: &mut TestAppContext) {
    let store = Store::default();
    let (rig, mut other, cx) = open_room(cx, store.clone());
    other
        .dispatch(insert())
        .expect("the copy inserts a picture");
    let new = other.take_new_media();
    let update = other
        .take_room_update()
        .expect("it is written")
        .expect("an update");
    rig.view.update(cx, |view, cx| {
        view.apply_room_update(&update, cx)
            .expect("the page takes it");
    });
    cx.run_until_parked();
    let missing =
        |cx: &mut VisualTestContext| rig.view.read_with(cx, |view, _| view.missing_media().len());
    assert_eq!(missing(cx), 1, "the store has no such picture yet");
    assert_eq!(store.calls.get(), 1);
    // An edit in the meantime asks for nothing a second time.
    dispatch(
        &rig.view,
        cx,
        EditorCommand::InsertText("typed ".to_owned()),
    );
    assert_eq!(store.calls.get(), 1);
    for file in new {
        let mut files = store.files.borrow_mut();
        files.insert(file.name.sha256.clone(), b"another picture".to_vec());
    }
    pass(cx, Duration::from_secs(1));
    assert_eq!(missing(cx), 1, "bytes of another hash show nothing");
    for bytes in store.files.borrow_mut().values_mut() {
        *bytes = png();
    }
    pass(cx, Duration::from_secs(2));
    assert_eq!(missing(cx), 0);
    pass(cx, Duration::from_secs(600));
    assert_eq!(store.calls.get(), 3);
}
