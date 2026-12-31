//! The pictures of a live room between the document and the host ([`HostedView::ask_media`]). The
//! room's shared document names a picture by its hash, so the host stores the bytes of each one
//! that the person inserts, and gives the bytes of each one that another copy inserted; the
//! document shows a gray picture until then. The person's update waits for the first try to store
//! a picture, so that no other copy asks for one that is not there yet, but not for longer than
//! [`HOLD_MOST`]: a store that fails holds no text back, and is tried again.

use std::collections::BTreeSet;
use std::time::Duration;

use f_office_docs_collab::{MediaFile, MediaName};
use gpui::{Context, Task};

use super::{AppHost, HostedView, log_error};

/// The longest that an update waits for the pictures that it names.
const HOLD_MOST: Duration = Duration::from_secs(10);

/// The wait before the second try to store or to get a picture, which doubles for each next one.
const RETRY_FIRST: Duration = Duration::from_secs(1);

/// The longest wait before the next try.
const RETRY_MOST: Duration = Duration::from_secs(60);

/// The most tries to store a picture: a store that refused it so often, such as one that is full,
/// goes on refusing it.
const STORE_TRIES: u32 = 10;

/// The wait after `tries` tries that failed.
fn retry_wait(tries: u32) -> Duration {
    let doubled = RETRY_FIRST.checked_mul(1 << tries.min(16));
    doubled.map_or(RETRY_MOST, |wait| wait.min(RETRY_MOST))
}

/// The pictures of the open document that are on their way between it and the host.
#[derive(Default)]
pub(super) struct RoomMedia {
    /// The hashes of the pictures that the host was asked for.
    asked: BTreeSet<String>,
    /// How many pictures the host stores for the first time now.
    storing: usize,
    /// The number of the times that an update began to wait for them.
    hold: u64,
    /// The number of the open document: what comes for an earlier one is dropped.
    document: u64,
}

impl RoomMedia {
    /// Forgets the pictures of the document that gave way to another one.
    pub(super) fn reset(&mut self) {
        *self = Self {
            document: self.document + 1,
            hold: self.hold,
            ..Self::default()
        };
    }
}

impl<H: AppHost> HostedView<H> {
    /// Gives the host the pictures that the person brought into the live room's document, and asks
    /// it for those that the document shows gray ones for.
    pub(super) fn ask_media(&mut self, cx: &mut Context<Self>) {
        if !self.view.read(cx).doc().in_room() {
            return;
        }
        let (new, missing) = self
            .view
            .update(cx, |view, _| (view.take_new_media(), view.missing_media()));
        for file in new {
            if let Some(stored) = self.host.store_media(&file, cx) {
                self.media.storing += 1;
                self.hold_updates(cx);
                self.hear_stored(file, stored, 0, cx);
            }
        }
        for name in missing {
            if self.media.asked.insert(name.sha256.clone()) {
                self.get_media(name, 0, cx);
            }
        }
    }

    /// Holds the person's update back while the pictures that it names are on their way.
    fn hold_updates(&mut self, cx: &mut Context<Self>) {
        if self.media.storing != 1 {
            return;
        }
        self.media.hold += 1;
        let hold = self.media.hold;
        self.view.update(cx, |view, _| view.hold_room_updates(true));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD_MOST).await;
            let _ = this.update(cx, |this, cx| {
                if this.media.hold == hold {
                    this.release_updates(cx);
                }
            });
        })
        .detach();
    }

    /// Lets the person's update go, and tells the host of one that waited.
    fn release_updates(&mut self, cx: &mut Context<Self>) {
        let view = self.view.clone();
        let waits = view.update(cx, |view, _| {
            view.hold_room_updates(false) && view.doc().room_update_waits()
        });
        if waits {
            self.host.room_update_ready(&view, cx);
        }
    }

    /// Waits for the host to store the picture `file`, after `tries` tries that failed, and tries
    /// again later when it does not.
    fn hear_stored(
        &mut self,
        file: MediaFile,
        stored: Task<Result<(), String>>,
        tries: u32,
        cx: &mut Context<Self>,
    ) {
        let document = self.media.document;
        cx.spawn(async move |this, cx| {
            let answer = stored.await;
            let heard = this.update(cx, |this, cx| {
                if this.media.document != document {
                    return false;
                }
                if tries == 0 {
                    this.media.storing = this.media.storing.saturating_sub(1);
                    if this.media.storing == 0 {
                        this.release_updates(cx);
                    }
                }
                true
            });
            let Err(error) = answer else { return };
            if !heard.unwrap_or(false) {
                return;
            }
            log_error(&format!("a picture was not stored: {error}"));
            if tries + 1 >= STORE_TRIES {
                return;
            }
            cx.background_executor().timer(retry_wait(tries)).await;
            let _ = this.update(cx, |this, cx| {
                if this.media.document == document
                    && let Some(stored) = this.host.store_media(&file, cx)
                {
                    this.hear_stored(file, stored, tries + 1, cx);
                }
            });
        })
        .detach();
    }

    /// Gets the picture `name` from the host after `tries` tries that failed, and shows it.
    fn get_media(&mut self, name: MediaName, tries: u32, cx: &mut Context<Self>) {
        let Some(bytes) = self.host.fetch_media(&name, cx) else {
            return;
        };
        let document = self.media.document;
        cx.spawn(async move |this, cx| {
            let bytes = bytes.await;
            let shown = this.update(cx, |this, cx| {
                if this.media.document != document {
                    return true;
                }
                let Some(bytes) = bytes else { return false };
                let view = this.view.clone();
                let shown = view.update(cx, |view, cx| view.add_room_media(&bytes, cx));
                if let Err(error) = shown {
                    log_error(&format!("a picture was not shown: {error:#}"));
                    return true;
                }
                // Bytes of another hash are those of another picture.
                let missing = view.read(cx).missing_media();
                let came = !missing.contains(&name);
                if came {
                    this.media.asked.remove(&name.sha256);
                }
                came
            });
            if shown.unwrap_or(true) {
                return;
            }
            cx.background_executor().timer(retry_wait(tries)).await;
            let _ = this.update(cx, |this, cx| {
                if this.media.document == document {
                    this.get_media(name, tries + 1, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{RETRY_MOST, retry_wait};

    #[test]
    fn the_wait_doubles_up_to_the_longest() {
        let waits: Vec<Duration> = (0..4).map(retry_wait).collect();
        assert_eq!(waits, [1, 2, 4, 8].map(Duration::from_secs));
        assert_eq!(retry_wait(6), RETRY_MOST);
        assert_eq!(retry_wait(u32::MAX), RETRY_MOST);
    }
}
