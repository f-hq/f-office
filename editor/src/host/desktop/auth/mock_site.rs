//! A stand-in for the site's desktop sign-in API on `127.0.0.1`, for the tests. It issues sign-in
//! codes for a PKCE challenge and a redirect, trades each code once for a session when the
//! verifier and the redirect match, and serves the profile, the sign-out and the Drive files that
//! a test adds. It keeps every request line and header so that a test can look for a secret in
//! them.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{AppOrigin, s256_challenge};

/// The profile of the one user of the site.
pub(crate) const USER_NAME: &str = "Ada Lovelace";

/// The address of that user.
pub(crate) const USER_EMAIL: &str = "ada@example.com";

/// A Drive file of the site.
struct File {
    name: String,
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct SiteState {
    /// Each open sign-in code with its challenge and redirect.
    codes: HashMap<String, (String, String)>,
    sessions: HashSet<String>,
    files: HashMap<String, File>,
    /// The request line and the headers of each request.
    heads: Vec<String>,
    /// The body of each request.
    bodies: Vec<String>,
    /// The number of codes issued.
    issued: u64,
    /// The number of sessions made.
    made: u64,
}

/// The site, which stops when it is dropped.
pub(crate) struct MockSite {
    addr: SocketAddr,
    state: Arc<Mutex<SiteState>>,
    stop: Arc<AtomicBool>,
}

impl MockSite {
    /// Starts the site on a free port of `127.0.0.1`.
    pub(crate) fn start() -> Self {
        let listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind the site");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("address");
        let state = Arc::new(Mutex::new(SiteState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_state, thread_stop) = (Arc::clone(&state), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &thread_state),
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self { addr, state, stop }
    }

    /// The site's origin.
    pub(crate) fn origin(&self) -> AppOrigin {
        AppOrigin::parse(&format!("http://{}", self.addr)).expect("loopback origin")
    }

    /// Issues a sign-in code for the challenge and the redirect of a sign-in, as the site's
    /// `/auth/desktop` page does once the person signed in.
    pub(crate) fn issue_code(&self, challenge: &str, redirect_uri: &str) -> String {
        let mut state = self.state.lock().expect("lock");
        state.issued += 1;
        let code = format!("fo_dcode_{:0>32}", state.issued);
        state.codes.insert(
            code.clone(),
            (challenge.to_owned(), redirect_uri.to_owned()),
        );
        code
    }

    /// Adds a Drive file of the user.
    pub(crate) fn add_file(&self, handle: &str, name: &str, mime: &str, bytes: &[u8]) {
        self.state.lock().expect("lock").files.insert(
            handle.to_owned(),
            File {
                name: name.to_owned(),
                mime: mime.to_owned(),
                bytes: bytes.to_vec(),
            },
        );
    }

    /// The number of sessions that the site holds.
    pub(crate) fn sessions(&self) -> usize {
        self.state.lock().expect("lock").sessions.len()
    }

    /// Ends every session, as the site does when the person signs out on another device.
    pub(crate) fn end_sessions(&self) {
        self.state.lock().expect("lock").sessions.clear();
    }

    /// The request lines and headers that the site got.
    pub(crate) fn heads(&self) -> Vec<String> {
        self.state.lock().expect("lock").heads.clone()
    }

    /// The bodies of the requests that the site got.
    pub(crate) fn bodies(&self) -> Vec<String> {
        self.state.lock().expect("lock").bodies.clone()
    }
}

impl Drop for MockSite {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Reads one request and answers it.
fn serve(stream: TcpStream, state: &Mutex<SiteState>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(&stream);
    let mut head = String::new();
    let mut length = 0_usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
        head.push_str(&line);
    }
    let mut body = vec![0_u8; length];
    let _ = reader.read_exact(&mut body);
    let body = String::from_utf8_lossy(&body).into_owned();
    let (status, content_type, answer) = route(&head, &body, state);
    let mut stream = stream;
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.write_all(&answer);
}

/// The status, the content type and the body of the answer to a request.
fn route(head: &str, body: &str, state: &Mutex<SiteState>) -> (&'static str, String, Vec<u8>) {
    let mut state = state.lock().expect("lock");
    state.heads.push(head.to_owned());
    state.bodies.push(body.to_owned());
    let mut words = head.split_ascii_whitespace();
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let bearer = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("authorization")
            .then(|| value.trim().strip_prefix("Bearer ").map(str::to_owned))
            .flatten()
    });
    let signed_in = bearer
        .as_ref()
        .is_some_and(|token| state.sessions.contains(token));
    let json_answer = |status, value: Value| {
        (
            status,
            "application/json".to_owned(),
            value.to_string().into_bytes(),
        )
    };
    let no_session = || json_answer("401 Unauthorized", json!({ "error": "no_session" }));
    match (method, path) {
        ("POST", "/api/auth/desktop/exchange") => {
            let request: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let field = |name: &str| request.get(name).and_then(Value::as_str).unwrap_or("");
            let granted = state
                .codes
                .remove(field("code"))
                .is_some_and(|(challenge, redirect)| {
                    s256_challenge(field("code_verifier")) == challenge
                        && field("redirect_uri") == redirect
                        && !field("device_label").is_empty()
                });
            if !granted {
                return json_answer("400 Bad Request", json!({ "error": "invalid_grant" }));
            }
            state.made += 1;
            let token = format!("fo_sess_{:0>43}", state.made);
            state.sessions.insert(token.clone());
            json_answer(
                "200 OK",
                json!({
                    "token": token,
                    "expires_at": "2027-01-23T00:00:00.000Z",
                    "user": user(),
                }),
            )
        }
        ("GET", "/api/me") if signed_in => {
            json_answer("200 OK", json!({ "user": user(), "limits": {} }))
        }
        ("POST", "/api/auth/logout") if signed_in => {
            if let Some(token) = bearer {
                state.sessions.remove(&token);
            }
            json_answer("200 OK", json!({ "ok": true }))
        }
        (_, path) if path.starts_with("/api/") && !signed_in => no_session(),
        ("GET", path) if path.starts_with("/api/files/") => {
            let rest = path.trim_start_matches("/api/files/");
            let (handle, content) = match rest.strip_suffix("/content") {
                Some(handle) => (handle, true),
                None => (rest, false),
            };
            match state.files.get(handle) {
                None => json_answer("404 Not Found", json!({ "error": "not_found" })),
                Some(file) if content => ("200 OK", file.mime.clone(), file.bytes.clone()),
                Some(file) => json_answer(
                    "200 OK",
                    json!({
                        "id": handle,
                        "name": file.name,
                        "type": "file",
                        "kind": "document",
                        "mime_type": file.mime,
                        "revision": 1,
                        "size_bytes": file.bytes.len(),
                        "updated_at": "2026-12-23T00:00:00.000Z",
                        "expires_at": null,
                        "trashed": false,
                    }),
                ),
            }
        }
        _ => json_answer("404 Not Found", json!({ "error": "not_found" })),
    }
}

/// The site's user, as `/api/me` and the exchange give it.
fn user() -> Value {
    json!({
        "id": "user-1",
        "display_name": USER_NAME,
        "email": USER_EMAIL,
        "avatar_url": null,
        "type": "user",
        "plan": "free",
    })
}
