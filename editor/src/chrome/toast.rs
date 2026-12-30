//! The toast at the bottom center of the document view, for 4 seconds and with no button: the
//! refusal toast, which says in plain words why the document refused a change, the account
//! notice, which says once what went wrong with a sign-in or a link to a Drive file, and the
//! Drive notice, which says once that a file of this computer now saves to Drive, when the host's
//! sync status turns from Local to Saved, with or without Saving between them ([`Upload`]).
//!
//! The **undo toast** is quieter and stands at the bottom left, above the word count pill: it says
//! that a suggestion was accepted or rejected or that a comment was resolved, for 8 seconds, with
//! Undo. It ends early at the person's next edit, because Undo would take that one back.

use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Task, Window, div, px,
};

use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    live_region::LiveRegion,
};

use super::{AccountNotice, AccountState, ChromeState, Command, EditorShell};
use crate::contract::{EditRefusal, EditorCommand, SyncStatus};
use crate::i18n::{MessageKey, is_rtl, t};
use crate::theme::{ChromeTheme, size};

/// How long the toast shows.
pub const TOAST_TIME: Duration = Duration::from_secs(4);

/// How long the undo toast shows: long enough to read it and to reach its button.
pub const UNDO_TOAST_TIME: Duration = Duration::from_secs(8);

/// What the undo toast says after `command`, none for a command that shows no such toast.
pub(super) const fn review_message(command: &Command) -> Option<MessageKey> {
    let Command::Editor(command) = command else {
        return None;
    };
    Some(match command {
        EditorCommand::AcceptChange(_) => MessageKey::EditorReviewAccepted,
        EditorCommand::RejectChange(_) => MessageKey::EditorReviewRejected,
        EditorCommand::AcceptAllChanges(_) => MessageKey::EditorReviewAcceptedAll,
        EditorCommand::RejectAllChanges(_) => MessageKey::EditorReviewRejectedAll,
        EditorCommand::ResolveComment { resolved: true, .. } => {
            MessageKey::EditorReviewResolvedDone
        }
        _ => return None,
    })
}

/// The offer to undo a command of the review.
struct UndoOffer {
    /// What the command did.
    message: MessageKey,
    /// The person's edits up to the command ([`ChromeState::own_edits`]): one more ends the offer.
    edits: u64,
    _timer: Task<()>,
}

/// How far a file of this computer is on its way to Drive, from the host's sync statuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Upload {
    /// The document is no local file, or its upload failed.
    #[default]
    None,
    /// The document is a file of this computer.
    Local,
    /// The file of this computer is saving to Drive.
    Saving,
}

impl Upload {
    /// The step after the host's sync status `sync`, and whether the upload ends there, saved
    /// to Drive, which the Drive notice says.
    #[must_use]
    pub fn after(self, sync: &SyncStatus) -> (Upload, bool) {
        let on_its_way = self != Upload::None;
        match sync {
            SyncStatus::Local { .. } => (Upload::Local, false),
            SyncStatus::Saving if on_its_way => (Upload::Saving, false),
            SyncStatus::Saved => (Upload::None, on_its_way),
            _ => (Upload::None, false),
        }
    }
}

/// Whether a refusal shows a toast. Undo and Redo with no step say nothing, as in Word, where
/// their menu items and buttons are off.
pub fn shows_toast(refusal: &EditRefusal) -> bool {
    !matches!(
        refusal,
        EditRefusal::NothingToUndo | EditRefusal::NothingToRedo
    )
}

/// The refusal that the toast shows and the timer that ends it, and the Drive notice with its
/// timer.
#[derive(Default)]
pub(super) struct ToastState {
    shown: Option<EditRefusal>,
    _timer: Option<Task<()>>,
    /// How far a file of this computer is on its way to Drive.
    upload: Upload,
    /// The timer of the Drive notice while it shows.
    moved: Option<Task<()>>,
    /// The account notice while it shows, with its timer.
    account: Option<(AccountNotice, Task<()>)>,
    /// The serial number of the last account notice that this window showed or skipped.
    account_serial: u64,
    /// The offer of the undo toast while it shows.
    undo: Option<UndoOffer>,
}

impl ToastState {
    /// Skips the account notices up to now: a window that opens shows only the notices after
    /// it.
    pub(super) fn skip_account_notices(&mut self, account: Option<&AccountState>) {
        if let Some((serial, _)) = account.and_then(|account| account.notice) {
            self.account_serial = serial;
        }
    }
}

impl EditorShell {
    /// Shows a new refusal of the view for [`TOAST_TIME`], then asks the view to forget it.
    pub(super) fn toast_changed(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.toast.undo.as_ref()).is_some_and(|offer| offer.edits != state.own_edits) {
            self.toast.undo = None;
        }
        let (upload, uploaded) = self.toast.upload.after(&state.sync);
        self.toast.upload = upload;
        if uploaded {
            self.toast.moved = Some(cx.spawn_in(window, async move |shell, cx| {
                cx.background_executor().timer(TOAST_TIME).await;
                shell
                    .update(cx, |shell, cx| {
                        shell.toast.moved = None;
                        cx.notify();
                    })
                    .ok();
            }));
        }
        if let Some((serial, notice)) = state.account.as_ref().and_then(|account| account.notice)
            && serial > self.toast.account_serial
        {
            self.toast.account_serial = serial;
            let timer = cx.spawn_in(window, async move |shell, cx| {
                cx.background_executor().timer(TOAST_TIME).await;
                shell
                    .update(cx, |shell, cx| {
                        shell.toast.account = None;
                        cx.notify();
                    })
                    .ok();
            });
            self.toast.account = Some((notice, timer));
        }
        let refusal = state.refusal.clone().filter(shows_toast);
        if refusal == self.toast.shown {
            return;
        }
        self.toast.shown = refusal;
        self.toast._timer = self.toast.shown.as_ref().map(|_| {
            cx.spawn_in(window, async move |shell, cx| {
                cx.background_executor().timer(TOAST_TIME).await;
                shell
                    .update_in(cx, |shell, window, cx| {
                        (shell.target.clear_refusal)(window, cx);
                    })
                    .ok();
            })
        });
    }

    /// Shows the undo toast with `message` for [`UNDO_TOAST_TIME`], after the command that made
    /// the person's edits `edits`.
    pub(super) fn offer_undo(
        &mut self,
        (message, edits): (MessageKey, u64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let timer = cx.spawn_in(window, async move |shell, cx| {
            cx.background_executor().timer(UNDO_TOAST_TIME).await;
            shell
                .update(cx, |shell, cx| {
                    shell.toast.undo = None;
                    cx.notify();
                })
                .ok();
        });
        self.toast.undo = Some(UndoOffer {
            message,
            edits,
            _timer: timer,
        });
        cx.notify();
    }

    /// The undo toast while it shows, above the word count pill when the canvas has one.
    pub(super) fn render_undo_toast(
        &self,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offer = self.toast.undo.as_ref()?;
        let palette = ChromeTheme::palette(cx);
        let message = t(cx, offer.message);
        let bottom = if state.view.show_word_count_pill {
            56.0
        } else {
            16.0
        };
        let toast = div().absolute().bottom(px(bottom));
        let toast = if is_rtl(cx) {
            toast.right(px(16.0))
        } else {
            toast.left(px(16.0))
        };
        let undo = Button::new("undo-toast-undo")
            .ghost()
            .small()
            .label(t(cx, MessageKey::CommonUndo))
            .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.run_editor(EditorCommand::Undo, window, cx);
                shell.focus_document(window, cx);
            }));
        Some(
            toast
                .id("undo-toast")
                .debug_selector(|| "undo-toast".to_owned())
                .occlude()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .pl_3()
                .pr_1()
                .py_1()
                .rounded(px(size::RADIUS_CONTROL))
                .border_1()
                .border_color(palette.border.hsla())
                .bg(palette.popover.hsla())
                .shadow_md()
                .text_size(px(size::TEXT - 1.0))
                .text_color(palette.foreground.hsla())
                .child(message.clone())
                .child(
                    div()
                        .debug_selector(|| "undo-toast-undo".to_owned())
                        .child(undo),
                )
                .child(LiveRegion::new("undo-toast-said", message))
                .into_any_element(),
        )
    }

    pub(super) fn render_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = self.toast.account.as_ref().map(|(notice, _)| *notice);
        let message: SharedString = match (&self.toast.shown, account, &self.toast.moved) {
            (Some(refusal), _, _) => refusal.user_message().into(),
            (None, Some(notice), _) => t(cx, notice.message()),
            (None, None, Some(_)) => t(cx, MessageKey::EditorToastMovedToDrive),
            (None, None, None) => return None,
        };
        let palette = ChromeTheme::palette(cx);
        Some(
            div()
                .absolute()
                .bottom(px(24.0))
                .left_0()
                .right_0()
                .flex()
                .flex_row()
                .justify_center()
                .child(
                    div()
                        .id("toast")
                        .debug_selector(|| "toast".to_owned())
                        .max_w(px(560.0))
                        .px_4()
                        .py_2()
                        .rounded(px(size::RADIUS_CONTROL))
                        .shadow_lg()
                        .bg(palette.foreground.hsla())
                        .text_color(palette.background.hsla())
                        .child(message),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Upload;
    use crate::contract::SyncStatus;

    /// The notices that a run of sync statuses shows, from a start that is no local file.
    fn notices(statuses: &[SyncStatus]) -> usize {
        let mut upload = Upload::None;
        let mut shown = 0;
        for sync in statuses {
            let (next, uploaded) = upload.after(sync);
            upload = next;
            shown += usize::from(uploaded);
        }
        shown
    }

    #[test]
    fn the_drive_notice_shows_once_when_a_local_file_is_saved_to_drive() {
        let local = SyncStatus::Local {
            path: Some("plan.docx".to_owned()),
            modified: true,
        };
        let failed = SyncStatus::NotSaved { reason: None };
        use SyncStatus::{Saved, Saving};
        assert_eq!(notices(&[local.clone(), Saving, Saved, Saving, Saved]), 1);
        assert_eq!(notices(&[local.clone(), Saved]), 1);
        assert_eq!(notices(&[local.clone(), Saving, failed.clone(), Saved]), 0);
        assert_eq!(notices(&[local.clone(), local.clone()]), 0);
        assert_eq!(notices(&[Saved, Saving, Saved]), 0, "no local file moved");
        assert_eq!(notices(&[failed, local, Saving, Saved]), 1);
    }
}
