//! A stand-in for the live rooms of the test site ([`super::mock_site::MockSite`]), as the site's
//! room of a Word file works: it takes the WebSocket joins of `/api/files/<handle>/ws`, greets
//! each with a hello and the room's other sessions, tells the others that it came, and relays
//! each presence, with the time since that session's last action, and each leave to the other
//! sessions of the file. A test changes a person's role, takes their access away, names a new
//! version, or breaks a person's connections.

use std::io::Write as _;
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Value, json};

use crate::host::desktop::websocket::tests::{ServerReader, server_text};
use crate::host::desktop::websocket::{Opcode, accept_of, encode_frame};

/// The colors that the room gives, in turn.
const COLORS: [u32; 3] = [0x00d1_3438, 0x0000_78d4, 0x005c_2e91];

/// A person who joins a room: the user's ID, their name, and their role on the file.
#[derive(Clone, Debug)]
pub(crate) struct RoomPerson {
    pub(crate) user_id: String,
    pub(crate) name: Option<String>,
    pub(crate) role: String,
}

/// A session of a room.
struct Member {
    session_id: String,
    handle: String,
    person: RoomPerson,
    color: u32,
    /// The end of the connection that the room writes to.
    stream: TcpStream,
    /// What the session shares: its version, its selection and its view.
    shared: Value,
    /// When the session joined or last sent a presence of an action.
    active_at: Instant,
}

impl Member {
    /// The session as the other sessions get it, with the time since its last action as the room
    /// measures it now; a viewer's shares no selection.
    fn view(&self) -> Value {
        let field = |name: &str| self.shared.get(name).cloned().unwrap_or(Value::Null);
        let selection = if self.person.role == "viewer" {
            Value::Null
        } else {
            field("selection")
        };
        json!({
            "session_id": self.session_id,
            "actor_id": self.person.user_id,
            "display_name": self.person.name,
            "guest_number": null,
            "avatar_url": null,
            "color_rgb": self.color,
            "file_seq": field("file_seq"),
            "selection": selection,
            "view_top": field("view_top"),
            "role": self.person.role,
            "is_agent": false,
            "inactive_ms": u64::try_from(self.active_at.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    fn send(&mut self, message: &Value) {
        let _ = self.stream.write_all(&server_text(&message.to_string()));
    }

    /// Closes the connection with `code` and `reason`.
    fn close(&mut self, code: u16, reason: &str) {
        let mut payload = code.to_be_bytes().to_vec();
        payload.extend_from_slice(reason.as_bytes());
        let _ = self
            .stream
            .write_all(&encode_frame(Opcode::Close, &payload, None));
    }
}

/// The message of the session `view`.
fn presence_of(view: Value) -> Value {
    json!({ "type": "presence", "schema_version": 1, "session": view })
}

/// The sessions of the rooms, and what each sent.
#[derive(Default)]
pub(crate) struct MockRooms {
    members: Vec<Member>,
    made: usize,
    /// Each message that a session sent, with its person's user ID.
    heard: Vec<(String, Value)>,
}

impl MockRooms {
    /// Sends `message` to the sessions of the file `handle` other than `except`.
    fn tell_others(&mut self, except: &str, handle: &str, message: &Value) {
        for member in &mut self.members {
            if member.session_id != except && member.handle == handle {
                member.send(message);
            }
        }
    }

    /// Takes the session `session_id` out, and tells the others that it left.
    fn leave(&mut self, session_id: &str) {
        let Some(at) = self
            .members
            .iter()
            .position(|member| member.session_id == session_id)
        else {
            return;
        };
        let member = self.members.remove(at);
        let message = json!({
            "type": "presence_leave",
            "schema_version": 1,
            "session_id": session_id,
        });
        self.tell_others(session_id, &member.handle, &message);
    }

    /// Takes the message `message` of the session `session_id`.
    fn heard_from(&mut self, session_id: &str, message: Value) {
        let Some(member) = self
            .members
            .iter_mut()
            .find(|member| member.session_id == session_id)
        else {
            return;
        };
        self.heard
            .push((member.person.user_id.clone(), message.clone()));
        match message.get("type").and_then(Value::as_str) {
            Some("ping") => member.send(&json!({ "type": "pong" })),
            Some("presence") => {
                // A presence is an action unless it says that it is none.
                if message.get("active") != Some(&Value::Bool(false)) {
                    member.active_at = Instant::now();
                }
                member.shared = json!({
                    "file_seq": message.get("file_seq"),
                    "selection": message.get("selection"),
                    "view_top": message.get("view_top"),
                });
                let (view, handle) = (member.view(), member.handle.clone());
                self.tell_others(session_id, &handle, &presence_of(view));
            }
            _ => {}
        }
    }

    /// Gives `role` to the person `user_id` in every room, and tells their sessions and the
    /// others, as a change of sharing does.
    pub(crate) fn set_role(&mut self, user_id: &str, role: &str) {
        let mut changed = Vec::new();
        for member in &mut self.members {
            if member.person.user_id == user_id {
                role.clone_into(&mut member.person.role);
                member.send(&json!({ "type": "access", "role": role }));
                changed.push((
                    member.session_id.clone(),
                    member.handle.clone(),
                    member.view(),
                ));
            }
        }
        for (session_id, handle, view) in changed {
            self.tell_others(&session_id, &handle, &presence_of(view));
        }
    }

    /// Takes away the access of the person `user_id`: each of their sessions hears `revoked`
    /// and closes with 4403, and the others hear that it left.
    pub(crate) fn revoke(&mut self, user_id: &str) {
        let ids: Vec<String> = self
            .members
            .iter_mut()
            .filter(|member| member.person.user_id == user_id)
            .map(|member| {
                member.send(&json!({ "type": "revoked" }));
                member.close(4403, "access_revoked");
                member.session_id.clone()
            })
            .collect();
        for id in ids {
            self.leave(&id);
        }
    }

    /// Breaks the connections of the person `user_id`, as a lost network does.
    pub(crate) fn break_connections(&mut self, user_id: &str) {
        let ids: Vec<String> = self
            .members
            .iter()
            .filter(|member| member.person.user_id == user_id)
            .map(|member| {
                let _ = member.stream.shutdown(Shutdown::Both);
                member.session_id.clone()
            })
            .collect();
        for id in ids {
            self.leave(&id);
        }
    }

    /// Tells the sessions of the file `handle` that its newest version is `seq`.
    pub(crate) fn version(&mut self, handle: &str, seq: u64) {
        let message = json!({ "type": "ops", "seq": seq, "actor": "tab", "count": 0 });
        self.tell_others("", handle, &message);
    }

    /// The number of open sessions of the person `user_id`.
    pub(crate) fn sessions_of(&self, user_id: &str) -> usize {
        self.members
            .iter()
            .filter(|member| member.person.user_id == user_id)
            .count()
    }

    /// The messages that the sessions of the person `user_id` sent.
    pub(crate) fn heard_from_person(&self, user_id: &str) -> Vec<Value> {
        self.heard
            .iter()
            .filter(|(from, _)| from == user_id)
            .map(|(_, message)| message.clone())
            .collect()
    }
}

/// Takes the join of `stream`, whose handshake has the key `key`, into the room of the file
/// `handle` at its version `seq`, for `person`, and reads its messages on a thread of its own.
pub(super) fn join(
    rooms: &Arc<Mutex<MockRooms>>,
    mut stream: TcpStream,
    key: &str,
    handle: &str,
    person: RoomPerson,
    seq: u64,
) {
    let answer = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        accept_of(key)
    );
    let _ = stream.set_read_timeout(None);
    let (Ok(()), Ok(reader)) = (stream.write_all(answer.as_bytes()), stream.try_clone()) else {
        return;
    };
    let session_id = {
        let mut state = rooms.lock().expect("lock");
        state.made += 1;
        let session_id = format!("session-{}", state.made);
        let mut member = Member {
            session_id: session_id.clone(),
            handle: handle.to_owned(),
            color: COLORS[state.made % COLORS.len()],
            person,
            stream,
            shared: json!({}),
            active_at: Instant::now(),
        };
        member.send(&json!({
            "type": "hello",
            "schema_version": 1,
            "seq": seq,
            "role": member.person.role,
            "session_id": session_id,
            "actor_id": member.person.user_id,
            "color_rgb": member.color,
        }));
        let others: Vec<Value> = state
            .members
            .iter()
            .filter(|other| other.handle == handle)
            .map(Member::view)
            .collect();
        member.send(&json!({
            "type": "presence_snapshot",
            "schema_version": 1,
            "sessions": others,
        }));
        let came = presence_of(member.view());
        state.tell_others(&session_id, handle, &came);
        state.members.push(member);
        session_id
    };
    let rooms = Arc::clone(rooms);
    std::thread::spawn(move || listen(&rooms, reader, &session_id));
}

/// Reads the messages of the session `session_id` on `stream` until it closes.
fn listen(rooms: &Mutex<MockRooms>, mut stream: TcpStream, session_id: &str) {
    let mut reader = ServerReader::new();
    while let Some(frame) = reader.next(&mut stream) {
        match frame.opcode {
            Opcode::Text => {
                let message = serde_json::from_slice(&frame.payload).unwrap_or(Value::Null);
                rooms.lock().expect("lock").heard_from(session_id, message);
            }
            Opcode::Close => break,
            _ => {}
        }
    }
    rooms.lock().expect("lock").leave(session_id);
}
