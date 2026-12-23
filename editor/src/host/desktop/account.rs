//! The account of the desktop app: the sign-in through the system browser, the session in the
//! system key store, the profile in the header, Sign out, and the `f-office://` links that the
//! system hands to the app.
//!
//! One account serves every window, as a GPUI [`Global`]. At start it reads the session from the
//! key store and asks the site for the profile. Sign in opens the site's sign-in page with a PKCE
//! challenge; the code comes back through the `f-office://auth/callback` link where the system
//! knows the app as the scheme's handler, through a listener on `127.0.0.1` otherwise, or as a
//! code that the person pastes. A link `f-office://open/<handle>` opens that Drive file in a
//! window, after a sign-in when nobody is signed in. Every call to the site runs off the UI
//! thread, and no token, code or verifier reaches a log.

use std::path::{Component, Path};
use std::sync::Arc;
use std::time::Instant;

use f_office_fonts::FontDb;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, Global, SharedString};

use super::auth::{
    self, AccountUser, AppOrigin, AuthError, CloudFile, LOOPBACK_TTL, LoopbackCallback, Redirect,
    SIGN_IN_TTL, Session, SessionToken, SignInAttempt, SignInCode,
};
use super::config::DesktopConfigStore;
use super::ipc::{CloudHandle, DeepLink};
use super::keychain::{SessionStore, StoredIn};
use super::platform::DesktopPlatform;
use super::update_controller::notify_desktop_windows;
use super::{DesktopOs, DesktopWindows, open_cloud_document};
use crate::channel::Channel;
use crate::chrome::{AccountAction, AccountNotice, AccountProfile, AccountState, AccountStatus};
use crate::host::log_error;

/// What the account needs to open the file of a link in a window.
#[derive(Clone)]
pub struct CloudOpener {
    /// The fonts that lay out the document.
    pub fonts: FontDb,
    /// The number of faces in `fonts`.
    pub face_count: usize,
    /// The desktop configuration of the new window.
    pub config: DesktopConfigStore,
    /// The system that opens the browser.
    pub platform: Arc<dyn DesktopPlatform>,
}

/// Where the browser hands the sign-in code back to this build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackRoute {
    /// The `f-office://auth/callback` link: the system knows this app as the scheme's handler.
    Scheme,
    /// A listener on `127.0.0.1`, for a build that the system does not know as the handler.
    Loopback,
}

/// The route of the build whose executable is `exe` on `os`: the link for the macOS app bundle,
/// whose `Info.plist` names the scheme, and for the Linux package's binary, whose desktop entry
/// names it; the listener for every other build, such as a build of a checkout.
#[must_use]
pub fn route_for(exe: &Path, os: DesktopOs, channel: Channel) -> CallbackRoute {
    let registered = match os {
        DesktopOs::MacOs => in_app_bundle(exe),
        DesktopOs::Unix => exe == Path::new(channel.meta().linux_desktop_bin),
        DesktopOs::Windows => false,
    };
    if registered {
        CallbackRoute::Scheme
    } else {
        CallbackRoute::Loopback
    }
}

/// Whether `exe` lies in the `Contents/MacOS` folder of an app bundle.
fn in_app_bundle(exe: &Path) -> bool {
    let names: Vec<String> = exe
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    names.windows(4).any(|parts| {
        matches!(parts, [bundle, contents, macos, _]
            if bundle.ends_with(".app") && contents == "Contents" && macos == "MacOS")
    })
}

/// The route of the running build.
fn current_route() -> CallbackRoute {
    std::env::current_exe().map_or(CallbackRoute::Loopback, |exe| {
        route_for(&exe, DesktopOs::current(), Channel::CURRENT)
    })
}

/// A sign-in that waits for its code.
struct Pending {
    /// The sign-in's number, which a late answer of an earlier sign-in does not match.
    id: u64,
    attempt: Arc<SignInAttempt>,
    /// The listener of a loopback sign-in, which stops when the sign-in ends.
    _loopback: Option<LoopbackCallback>,
    /// Whether F-Office trades a code for a session now.
    busy: bool,
}

/// Where the account is.
enum Phase {
    /// The key store is still being read.
    Loading,
    /// Nobody is signed in.
    SignedOut,
    /// A sign-in waits for its code.
    SigningIn(Pending),
    /// Someone is signed in with `token`.
    SignedIn {
        token: SessionToken,
        profile: AccountProfile,
    },
}

/// The account of the desktop app.
pub struct DesktopAccountGlobal {
    origin: AppOrigin,
    store: Arc<SessionStore>,
    opener: CloudOpener,
    route: CallbackRoute,
    phase: Phase,
    /// The Drive files whose links came while nobody was signed in, which open after the
    /// sign-in.
    queued: Vec<CloudHandle>,
    notice: Option<(u64, AccountNotice)>,
    /// The last number given to a sign-in or a notice.
    serial: u64,
    /// Where a loopback listener sends the code that it took.
    codes: mpsc::UnboundedSender<(u64, SignInCode)>,
}

impl Global for DesktopAccountGlobal {}

impl DesktopAccountGlobal {
    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn notice(&mut self, notice: AccountNotice) {
        let serial = self.next_serial();
        self.notice = Some((serial, notice));
    }

    fn token(&self) -> Option<SessionToken> {
        match &self.phase {
            Phase::SignedIn { token, .. } => Some(token.clone()),
            _ => None,
        }
    }

    /// Ends the session here: nobody is signed in, and the queued links are dropped.
    fn sign_out_here(&mut self) {
        self.phase = Phase::SignedOut;
        self.queued.clear();
    }
}

/// The account of the app, to change it.
fn account_mut(cx: &mut App) -> Option<&mut DesktopAccountGlobal> {
    if cx.has_global::<DesktopAccountGlobal>() {
        Some(cx.global_mut::<DesktopAccountGlobal>())
    } else {
        None
    }
}

/// The account for the header's account control: `None` while the key store is still being
/// read, and on an app without the account.
#[must_use]
pub fn account_state(cx: &App) -> Option<AccountState> {
    let global = cx.try_global::<DesktopAccountGlobal>()?;
    let status = match &global.phase {
        Phase::Loading => return None,
        Phase::SignedOut => AccountStatus::SignedOut,
        Phase::SigningIn(pending) => AccountStatus::SigningIn { busy: pending.busy },
        Phase::SignedIn { profile, .. } => AccountStatus::SignedIn(profile.clone()),
    };
    Some(AccountState {
        status,
        notice: global.notice,
    })
}

/// Sets up the account of the app: the site from `F_OFFICE_APP_ORIGIN` or f-office.org, the
/// system key store of the channel, and the route of this build. An origin that the variable
/// names wrongly turns the account off, so that no sign-in reaches a site that nobody chose.
pub fn init_account(opener: CloudOpener, cx: &mut App) {
    if cx.has_global::<DesktopAccountGlobal>() {
        return;
    }
    let origin = match AppOrigin::from_env(|name| std::env::var(name).ok()) {
        Ok(origin) => origin,
        Err(error) => {
            log_error(&format!("desktop sign-in is off: {error}"));
            return;
        }
    };
    let store = Arc::new(SessionStore::system(Channel::CURRENT));
    start_account(origin, store, current_route(), opener, cx);
}

/// Sets up the account with the site `origin`, the key store `store` and the route `route`, and
/// reads the session from the store off the UI thread.
pub fn start_account(
    origin: AppOrigin,
    store: Arc<SessionStore>,
    route: CallbackRoute,
    opener: CloudOpener,
    cx: &mut App,
) {
    let (codes, mut code_rx) = mpsc::unbounded::<(u64, SignInCode)>();
    cx.set_global(DesktopAccountGlobal {
        origin,
        store: Arc::clone(&store),
        opener,
        route,
        phase: Phase::Loading,
        queued: Vec::new(),
        notice: None,
        serial: 0,
        codes,
    });
    cx.spawn(async move |cx| {
        while let Some((id, code)) = code_rx.next().await {
            cx.update(|cx| exchange(id, &code, cx));
        }
    })
    .detach();
    let load = cx.background_executor().spawn(async move { store.load() });
    cx.spawn(async move |cx| {
        let token = load.await;
        cx.update(|cx| loaded(token, cx));
    })
    .detach();
}

/// Takes the session that the key store held, and asks the site whose it is.
fn loaded(token: Option<SessionToken>, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    if !matches!(global.phase, Phase::Loading) {
        return;
    }
    match token {
        Some(token) => {
            global.phase = Phase::SignedIn {
                token: token.clone(),
                profile: AccountProfile::default(),
            };
            refresh_profile(token, cx);
            open_queued(cx);
        }
        None => {
            global.phase = Phase::SignedOut;
            if !global.queued.is_empty() {
                begin_sign_in(cx);
            }
        }
    }
    notify_desktop_windows(cx);
}

/// Asks the site for the profile of `token`: a session that the site ended signs out here, and
/// a site out of reach keeps the session.
fn refresh_profile(token: SessionToken, cx: &mut App) {
    let Some(global) = cx.try_global::<DesktopAccountGlobal>() else {
        return;
    };
    let origin = global.origin.clone();
    let asked = token.clone();
    let task = cx
        .background_executor()
        .spawn(async move { auth::fetch_profile(&origin, &asked) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let Some(global) = account_mut(cx) else {
                return;
            };
            if global.token().as_ref() != Some(&token) {
                return;
            }
            match result {
                Ok(user) => {
                    global.phase = Phase::SignedIn {
                        token,
                        profile: profile_of(&user),
                    };
                }
                Err(AuthError::SessionEnded) => {
                    session_ended(cx);
                }
                Err(error) => log_error(&format!("cannot read the account: {error}")),
            }
            notify_desktop_windows(cx);
        });
    })
    .detach();
}

/// The profile that the header shows of `user`.
fn profile_of(user: &AccountUser) -> AccountProfile {
    AccountProfile {
        display_name: user.display_name.clone().map(SharedString::from),
        email: user.email.clone().map(SharedString::from),
    }
}

/// The site ended the session: signs out here, wipes the key store and says so.
fn session_ended(cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    global.sign_out_here();
    global.notice(AccountNotice::SessionEnded);
    wipe_store(cx);
}

/// Removes the session from the key store, off the UI thread.
fn wipe_store(cx: &mut App) {
    let Some(global) = cx.try_global::<DesktopAccountGlobal>() else {
        return;
    };
    let store = Arc::clone(&global.store);
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = store.clear() {
                log_error(&format!(
                    "cannot remove the sign-in from this computer: {error}"
                ));
            }
        })
        .detach();
}

/// Carries out an action of the header's account control.
pub fn run_account_action(action: AccountAction, cx: &mut App) {
    match action {
        AccountAction::SignIn => begin_sign_in(cx),
        AccountAction::CancelSignIn => cancel_sign_in(cx),
        AccountAction::SubmitCode(text) => submit_code(&text, cx),
        AccountAction::SignOut => sign_out(cx),
    }
    notify_desktop_windows(cx);
}

/// Opens the site's sign-in page in the browser for a new sign-in, with the route of this build;
/// a listener that cannot start leaves the code to be pasted.
fn begin_sign_in(cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    if matches!(global.phase, Phase::Loading | Phase::SignedIn { .. }) {
        return;
    }
    let now = Instant::now();
    let redirect = match global.route {
        CallbackRoute::Scheme => Redirect::Scheme,
        CallbackRoute::Loopback => Redirect::Manual,
    };
    let attempt = match SignInAttempt::start(redirect, now) {
        Ok(attempt) => attempt,
        Err(error) => {
            log_error(&format!("cannot start the sign-in: {error}"));
            global.notice(AccountNotice::SignInFailed);
            return;
        }
    };
    let id = global.next_serial();
    let mut loopback = None;
    let attempt = if global.route == CallbackRoute::Loopback {
        let codes = global.codes.clone();
        match LoopbackCallback::start(attempt.state().clone(), LOOPBACK_TTL, move |code| {
            let _ = codes.unbounded_send((id, code));
        }) {
            Ok(listener) => {
                let port = listener.port();
                loopback = Some(listener);
                attempt.with_redirect(Redirect::Loopback(port))
            }
            Err(error) => {
                log_error(&format!("cannot listen for the sign-in: {error}"));
                attempt
            }
        }
    } else {
        attempt
    };
    let url = attempt.authorize_url(&global.origin, &auth::device_label());
    global.phase = Phase::SigningIn(Pending {
        id,
        attempt: Arc::new(attempt),
        _loopback: loopback,
        busy: false,
    });
    let platform = Arc::clone(&global.opener.platform);
    platform.open_url(&url, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SIGN_IN_TTL).await;
        cx.update(|cx| expire(id, cx));
    })
    .detach();
}

/// Ends the sign-in `id` when it still waits after [`SIGN_IN_TTL`].
fn expire(id: u64, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    if matches!(&global.phase, Phase::SigningIn(pending) if pending.id == id && !pending.busy) {
        global.sign_out_here();
        global.notice(AccountNotice::SignInExpired);
        notify_desktop_windows(cx);
    }
}

/// Ends the open sign-in and drops the links that waited for it.
fn cancel_sign_in(cx: &mut App) {
    if let Some(global) = account_mut(cx)
        && matches!(global.phase, Phase::SigningIn(_))
    {
        global.sign_out_here();
    }
}

/// Signs in with a code that the person pasted; a text without the form of a code says so and
/// keeps the sign-in open.
fn submit_code(text: &str, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let Phase::SigningIn(pending) = &global.phase else {
        return;
    };
    let id = pending.id;
    match SignInCode::parse(text.trim()) {
        Some(code) => exchange(id, &code, cx),
        None => global.notice(AccountNotice::CodeRejected),
    }
}

/// Takes the `f-office://auth/callback` link of the sign-in: its state must be the open
/// sign-in's, within [`SIGN_IN_TTL`]. A link with another state, or with no sign-in open, does
/// nothing, so that no page can end or steer a sign-in.
fn take_callback(code: &str, state: &str, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let Phase::SigningIn(pending) = &global.phase else {
        log_error("a sign-in link came with no sign-in open");
        return;
    };
    let id = pending.id;
    if pending.attempt.is_expired(Instant::now()) {
        global.sign_out_here();
        global.notice(AccountNotice::SignInExpired);
        return;
    }
    if pending
        .attempt
        .accept_callback(state, Instant::now())
        .is_err()
    {
        log_error("a sign-in link came with the state of another sign-in");
        return;
    }
    match SignInCode::parse(code) {
        Some(code) => exchange(id, &code, cx),
        None => {
            global.sign_out_here();
            global.notice(AccountNotice::CodeRejected);
        }
    }
}

/// Trades `code` for a session of the sign-in `id`, off the UI thread.
fn exchange(id: u64, code: &SignInCode, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let Phase::SigningIn(pending) = &mut global.phase else {
        return;
    };
    if pending.id != id || pending.busy {
        return;
    }
    pending.busy = true;
    let attempt = Arc::clone(&pending.attempt);
    let origin = global.origin.clone();
    let code = code.clone();
    let task = cx
        .background_executor()
        .spawn(async move { auth::exchange_code(&origin, &code, &attempt, &auth::device_label()) });
    notify_desktop_windows(cx);
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| exchanged(id, result, cx));
    })
    .detach();
}

/// Ends the sign-in `id` with the site's answer to its code.
fn exchanged(id: u64, result: Result<Session, AuthError>, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    if !matches!(&global.phase, Phase::SigningIn(pending) if pending.id == id) {
        return;
    }
    match result {
        Ok(session) => {
            global.phase = Phase::SignedIn {
                token: session.token.clone(),
                profile: profile_of(&session.user),
            };
            keep_session(session.token, cx);
            open_queued(cx);
            raise_app(cx);
        }
        Err(AuthError::Network(detail)) => {
            log_error(&format!("cannot reach the site to sign in: {detail}"));
            if let Phase::SigningIn(pending) = &mut global.phase {
                pending.busy = false;
            }
            global.notice(AccountNotice::Offline);
        }
        Err(AuthError::CodeRejected) => {
            global.sign_out_here();
            global.notice(AccountNotice::CodeRejected);
        }
        Err(error) => {
            log_error(&format!("cannot sign in: {error}"));
            global.sign_out_here();
            global.notice(AccountNotice::SignInFailed);
        }
    }
    notify_desktop_windows(cx);
}

/// Keeps the session in the key store off the UI thread; says so when neither the key store
/// nor the private file could keep it.
fn keep_session(token: SessionToken, cx: &mut App) {
    let Some(global) = cx.try_global::<DesktopAccountGlobal>() else {
        return;
    };
    let store = Arc::clone(&global.store);
    let task = cx
        .background_executor()
        .spawn(async move { store.save(&token) });
    cx.spawn(async move |cx| {
        let saved = task.await;
        cx.update(|cx| match saved {
            Ok(StoredIn::Keyring | StoredIn::File) => {}
            Err(error) => {
                log_error(&format!(
                    "cannot keep the sign-in on this computer: {error}"
                ));
                if let Some(global) = account_mut(cx) {
                    global.notice(AccountNotice::NotKept);
                }
                notify_desktop_windows(cx);
            }
        });
    })
    .detach();
}

/// Signs out: nobody is signed in here at once, and the site ends the session and the key store
/// forgets it off the UI thread.
fn sign_out(cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let token = global.token();
    global.sign_out_here();
    let origin = global.origin.clone();
    let store = Arc::clone(&global.store);
    cx.background_executor()
        .spawn(async move {
            if let Some(token) = token
                && let Err(error) = auth::revoke_session(&origin, &token)
            {
                log_error(&format!("cannot end the session on the site: {error}"));
            }
            if let Err(error) = store.clear() {
                log_error(&format!(
                    "cannot remove the sign-in from this computer: {error}"
                ));
            }
        })
        .detach();
}

/// Carries out the `f-office://` links that the system handed to the app, and brings the app
/// to the front.
pub fn handle_deep_links(links: Vec<DeepLink>, cx: &mut App) {
    if !cx.has_global::<DesktopAccountGlobal>() {
        log_error("an f-office link came, but desktop sign-in is off");
        return;
    }
    for link in links {
        match link {
            DeepLink::AuthCallback { code, state } => take_callback(&code, &state, cx),
            DeepLink::OpenCloudFile(handle) => open_link(handle, cx),
        }
    }
    raise_app(cx);
    notify_desktop_windows(cx);
}

/// Opens the Drive file of a link, or keeps it for after the sign-in that it starts.
fn open_link(handle: CloudHandle, cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    if let Some(token) = global.token() {
        fetch(handle, token, cx);
        return;
    }
    if !global.queued.contains(&handle) {
        global.queued.push(handle);
    }
    if matches!(global.phase, Phase::SignedOut) {
        begin_sign_in(cx);
    }
}

/// Opens the files whose links waited for the sign-in.
fn open_queued(cx: &mut App) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let Some(token) = global.token() else {
        return;
    };
    for handle in std::mem::take(&mut global.queued) {
        fetch(handle, token.clone(), cx);
    }
}

/// Downloads the Drive file `handle` off the UI thread and opens it in a window.
fn fetch(handle: CloudHandle, token: SessionToken, cx: &mut App) {
    let Some(global) = cx.try_global::<DesktopAccountGlobal>() else {
        return;
    };
    let origin = global.origin.clone();
    let asked = token.clone();
    let wanted = handle.clone();
    let task = cx
        .background_executor()
        .spawn(async move { auth::fetch_cloud_file(&origin, &asked, &wanted) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| fetched(handle, &token, result, cx));
    })
    .detach();
}

/// Opens the downloaded file, or says why it did not come; a session that the site ended keeps
/// the link for after a new sign-in.
fn fetched(
    handle: CloudHandle,
    token: &SessionToken,
    result: Result<CloudFile, AuthError>,
    cx: &mut App,
) {
    let Some(global) = account_mut(cx) else {
        return;
    };
    let notice = match result {
        Ok(file) => {
            let opener = global.opener.clone();
            open_cloud_document(
                &opener.fonts,
                opener.face_count,
                &file.name,
                &file.bytes,
                opener.config,
                opener.platform,
                cx,
            );
            None
        }
        Err(AuthError::SessionEnded) => {
            if global.token().as_ref() == Some(token) {
                session_ended(cx);
                if let Some(global) = account_mut(cx) {
                    global.queued.push(handle);
                }
                begin_sign_in(cx);
            }
            None
        }
        Err(AuthError::NotWordFile) => Some(AccountNotice::NotWordFile),
        Err(AuthError::Network(detail)) => {
            log_error(&format!("cannot reach the site for a file: {detail}"));
            Some(AccountNotice::Offline)
        }
        Err(error) => {
            log_error(&format!("cannot open the file of a link: {error}"));
            Some(AccountNotice::FileUnavailable)
        }
    };
    if let Some(notice) = notice
        && let Some(global) = account_mut(cx)
    {
        global.notice(notice);
    }
    notify_desktop_windows(cx);
}

/// Brings the app and its active window, else its newest window, to the front.
fn raise_app(cx: &mut App) {
    cx.activate(true);
    let windows: Vec<gpui::AnyWindowHandle> = cx
        .try_global::<DesktopWindows>()
        .map(|windows| windows.entries.iter().map(|entry| entry.window).collect())
        .unwrap_or_default();
    let active = windows.iter().copied().find(|window| {
        window
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    });
    if let Some(window) = active.or_else(|| windows.last().copied()) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{CallbackRoute, route_for};
    use crate::channel::Channel;
    use crate::host::desktop::DesktopOs;

    #[test]
    fn only_a_build_that_the_system_knows_takes_the_link_back() {
        let bundle = Path::new("/Applications/F-Office.app/Contents/MacOS/f-office-desktop");
        assert_eq!(
            route_for(bundle, DesktopOs::MacOs, Channel::Stable),
            CallbackRoute::Scheme
        );
        let checkout = Path::new("/home/user/f-office/target/debug/f-office-editor");
        assert_eq!(
            route_for(checkout, DesktopOs::MacOs, Channel::Stable),
            CallbackRoute::Loopback
        );
        let package = Path::new(Channel::Stable.meta().linux_desktop_bin);
        assert_eq!(
            route_for(package, DesktopOs::Unix, Channel::Stable),
            CallbackRoute::Scheme
        );
        assert_eq!(
            route_for(package, DesktopOs::Unix, Channel::Preview),
            CallbackRoute::Loopback
        );
        assert_eq!(
            route_for(checkout, DesktopOs::Unix, Channel::Stable),
            CallbackRoute::Loopback
        );
        assert_eq!(
            route_for(bundle, DesktopOs::Windows, Channel::Stable),
            CallbackRoute::Loopback
        );
    }
}
