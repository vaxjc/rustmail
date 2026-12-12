//! Meetings: live state of each room (in memory, mirrored to the database), waiting room, roles,
//! transfers between rooms, persistent chat and reconnection after a disconnect or a restart.
//!
//! The server only does signaling: admitted participants exchange SDP/ICE and audio and
//! video go directly between browsers (WebRTC mesh). Nobody in the waiting room receives or sends
//! signaling: they can't see or hear anything until a host admits them.
//!
//! Roles: each room has an owner, the co-hosts the owner chooses and, if the room keeps the old
//! behaviour (`members_are_hosts`), every signed-in member. Those are hosts: they admit, mute, remove,
//! ban, manage breakout rooms and start transcriptions and recordings. Other members and guests are
//! participants. The role is decided by the socket from the database (see `api::meet`).
//!
//! Breakout rooms: within the same call, hosts create breakout rooms and assign people.
//! Each person is in the main room or in a breakout room ("space"); audio, video and chat are only
//! shared within the same space. Hosts see everyone in every breakout room.
//!
//! Transcription: a host starts it (the transcript row is created by `meet_ai`); everyone admitted is
//! told and asked for consent. Whoever agrees gets a single-use upload grant ([`Grant`]) to send their
//! own microphone's audio to `/api/meet/transcription/chunk`; whoever doesn't isn't recorded.
//!
//! Recording: a host records in their own browser (see `meet_record`); the hub only tells everyone that
//! the call is being recorded and by whom.
//!
//! Persistence: every change that a restarted server needs to rebuild a call (the seats of the
//! participants, the breakout rooms, the recording) and the chat of the main room are sent to a
//! writer task ([`Persist`]) that stores them in order. Each participant gets a resume token: with it,
//! their browser reconnects with the same id and space without going through the waiting room again.

use crate::{db::Db, util};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::sync::mpsc;

const TRANSFER_TTL_SECS: i64 = 120;
const MAX_NAME: usize = 60;
const MAX_CHAT: usize = 2000;
const MAX_BREAKOUTS: usize = 50;
/// Upload grants stay valid this long after their holder leaves or the transcription stops (last chunk).
const GRANT_GRACE_SECS: i64 = 300;
/// A disconnected participant can come back with their resume token for this long.
pub const SEAT_TTL_SECS: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Owner, co-host, or any member in a room where every member is a host.
    Host,
    /// Signed in, without host permissions.
    Member,
    /// Joined with the link without signing in.
    Guest,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Host => "host",
            Role::Member => "member",
            Role::Guest => "guest",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Joined,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Joined => "joined",
        }
    }
}

struct Participant {
    name: String,
    role: Role,
    /// Owner of the room (always a host).
    owner: bool,
    state: State,
    since: i64,
    tx: mpsc::UnboundedSender<String>,
    /// Connection generation: a resumed connection replaces the old one, whose late `leave` is ignored.
    conn: u64,
    mic: bool,
    cam: bool,
    screen: bool,
    /// None = main room.
    space: Option<String>,
    /// Profile photo (account users only). Only sent to those with a session.
    avatar_url: Option<String>,
    /// Account of a signed-in participant (`None` for guests).
    user_id: Option<String>,
    /// Hash of the browser's per-room guest token (to ban it).
    guest_hash: Option<String>,
    ip: Option<String>,
    /// Hash of the resume token (key of their seat in the database).
    seat: String,
    /// Said goodbye ("leave"): their seat is deleted instead of kept for a reconnection.
    leaving: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Breakout {
    pub id: String,
    pub name: String,
}

#[derive(Default)]
struct Room {
    participants: HashMap<String, Participant>,
    breakouts: Vec<Breakout>,
    transcript: Option<Live>,
    /// Groups the chat messages of this call (a new one each time the room fills up again).
    call_id: String,
    call_started: i64,
    recording: Option<Recording>,
    /// Participant id → whether they agreed to appear in the recording in progress (those who
    /// decline are left out of it by the recorder's browser).
    rec_consent: HashMap<String, bool>,
    /// Chat of the main room and announcements are stored (the room's retention isn't 0).
    store_chat: bool,
}

/// A host recording the call in their browser.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub id: String,
    /// Name of the host recording.
    pub by: String,
    /// Participant id of the host recording (`None` until they reconnect after a restart).
    pub by_id: Option<String>,
    /// Account of the host recording (to recognise them when they come back after a restart).
    pub user_id: String,
}

/// Transcription in progress in a room.
struct Live {
    id: String,
    /// Epoch milliseconds.
    started_at: i64,
    /// Name of the host who started it.
    by: String,
    /// Accounts admitted while it was running (they'll be able to read it).
    attendees: HashSet<String>,
    /// Participant id → whether they agreed to be transcribed.
    consent: HashMap<String, bool>,
}

/// Permission to upload one's own audio to a transcript.
#[derive(Debug, Clone)]
pub struct Grant {
    pub code: String,
    pub participant: String,
    pub transcript_id: String,
    /// `u:<user id>` or `g:<name>`.
    pub speaker_key: String,
    pub name: String,
    pub user_id: Option<String>,
    /// Epoch milliseconds when the transcription started.
    pub started_at: i64,
    /// Set when the holder leaves or the transcription stops (epoch seconds).
    pub expires_at: Option<i64>,
}

/// A transcription that ended (stopped by a host or everyone left).
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub id: String,
    pub attendees: Vec<String>,
}

/// What happened when someone left (for the socket, which finishes things in the database).
#[derive(Debug, Default, PartialEq)]
pub struct Left {
    /// The room emptied while transcribing.
    pub transcript: Option<Ended>,
    /// They were recording: the recording stopped.
    pub recording: Option<String>,
}

struct Transfer {
    code: String,
    expires_at: i64,
}

/// Changes to store, in order, by the writer task.
#[derive(Debug)]
pub enum Persist {
    Seat {
        token_hash: String,
        code: String,
        participant_id: String,
        name: String,
        user_id: Option<String>,
        guest_hash: Option<String>,
        state: &'static str,
        space: Option<String>,
        since: i64,
    },
    SeatAway {
        token_hash: String,
        expires_at: i64,
    },
    SeatGone {
        token_hash: String,
    },
    Live {
        code: String,
        call_id: String,
        started_at: i64,
        breakouts: String,
        recording_id: Option<String>,
        recording_by: Option<String>,
    },
    LiveGone {
        code: String,
    },
    Chat {
        code: String,
        call_id: String,
        kind: &'static str,
        name: String,
        user_id: Option<String>,
        text: String,
        at: i64,
    },
}

#[derive(Default)]
pub struct MeetHub {
    rooms: Mutex<HashMap<String, Room>>,
    transfers: Mutex<HashMap<String, Transfer>>,
    /// Upload token → grant. Always locked after `rooms`, never the other way round.
    grants: Mutex<HashMap<String, Grant>>,
    /// Channel to the writer task (`None` in unit tests: nothing is stored).
    persist: Option<mpsc::UnboundedSender<Persist>>,
    /// The server is shutting down: calls aren't ended, so they can resume after the restart.
    closing: AtomicBool,
    conns: AtomicU64,
}

/// Messages the server accepts.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Signal {
        to: String,
        data: Value,
    },
    Chat {
        text: String,
    },
    Media {
        mic: bool,
        cam: bool,
        screen: bool,
    },
    Admit {
        id: String,
    },
    AdmitAll {},
    /// Declines someone in the waiting room. With `ban`, they can't ask again.
    Deny {
        id: String,
        #[serde(default)]
        ban: bool,
    },
    Move {
        id: String,
        code: String,
    },
    /// Removes someone from the call. With `ban`, they can't come back with the link.
    Kick {
        id: String,
        #[serde(default)]
        ban: bool,
    },
    /// A host asks someone to mute (their browser turns the microphone off).
    Mute {
        id: String,
    },
    /// The owner makes a signed-in participant a co-host of the room (or takes it away).
    SetCohost {
        id: String,
        on: bool,
    },
    /// Creates a breakout room. With `take`, the host brings that person to the new breakout room.
    CreateBreakout {
        name: String,
        #[serde(default)]
        take: Option<String>,
    },
    RenameBreakout {
        id: String,
        name: String,
    },
    /// Closes a breakout room: whoever was inside goes back to the main room.
    CloseBreakout {
        id: String,
    },
    /// Closes all breakout rooms and gathers everyone in the main room.
    CloseAllBreakouts {},
    /// Puts a person in a breakout room (`breakout: null` = main). With `with_me`, the host goes too.
    Assign {
        id: String,
        breakout: Option<String>,
        #[serde(default)]
        with_me: bool,
    },
    /// The host switches space alone.
    Go {
        breakout: Option<String>,
    },
    /// A host's announcement to all breakout rooms.
    Announce {
        text: String,
    },
    /// Starts transcribing (handled by the socket, which creates the transcript first).
    StartTranscript {
        #[serde(default)]
        template: String,
        #[serde(default)]
        language: String,
    },
    /// Stops transcribing (handled by the socket).
    StopTranscript {},
    /// A participant agrees (or not) to have their voice transcribed.
    TranscriptConsent {
        allow: bool,
    },
    /// The stored chat of the call (handled by the socket, which reads it from the database).
    ChatHistory {},
    /// A host starts recording in their browser (handled by the socket, which creates the recording).
    StartRecording {},
    /// Stops the recording (any host).
    StopRecording {},
    /// A participant agrees (or not) to appear in the recording.
    RecordingConsent {
        allow: bool,
    },
    /// Leaving on purpose: the seat isn't kept for a reconnection.
    Leave {},
}

/// A seat to resume: the participant comes back with the same id, state and space.
#[derive(Debug, Clone)]
pub struct Resume {
    pub participant_id: String,
    pub joined: bool,
    pub space: Option<String>,
    pub since: i64,
}

pub struct JoinRequest<'a> {
    pub code: &'a str,
    pub room_name: &'a str,
    pub name: &'a str,
    pub role: Role,
    pub owner: bool,
    pub lobby_enabled: bool,
    /// Transferred from another room with a valid token: enters without waiting.
    pub transferred: bool,
    /// Profile photo of the signed-in user (`None` for guests).
    pub avatar_url: Option<String>,
    /// Account of the signed-in user (`None` for guests).
    pub user_id: Option<String>,
    pub guest_hash: Option<String>,
    pub ip: Option<String>,
    /// The room keeps its chat.
    pub store_chat: bool,
    /// Reconnection with a valid resume token.
    pub resume: Option<Resume>,
    /// Resume token (new or the one being resumed).
    pub token: String,
}

/// Who a host is about to ban (to store the ban).
#[derive(Debug, Clone, PartialEq)]
pub struct BanTarget {
    pub user_id: Option<String>,
    pub guest_hash: Option<String>,
    pub name: String,
    pub ip: Option<String>,
}

/// What the socket needs to read the chat history of a participant.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatScope {
    pub call_id: String,
    /// Hosts and members also see earlier calls; guests only the one they're in.
    pub earlier_calls: bool,
}

pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    let n = util::truncate_chars(n.trim(), MAX_NAME);
    if n.is_empty() { "Invitado".into() } else { n }
}

/// Hex SHA-256 of a token (resume tokens and guest tokens are only stored hashed).
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Hash of a browser's guest token for one room: the same browser looks different in each room.
pub fn guest_hash(code: &str, token: &str) -> Option<String> {
    let t = token.trim();
    (t.len() >= 16 && t.len() <= 128 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .then(|| token_hash(&format!("{code}:{t}")))
}

pub fn new_token() -> String {
    hex::encode(rand::random::<[u8; 24]>())
}

fn send(p: &Participant, v: &Value) {
    let _ = p.tx.send(v.to_string());
}

impl MeetHub {
    /// A hub that stores what a restarted server needs (seats, breakout rooms, chat) in `db`.
    /// Needs a Tokio runtime (the writer is a task).
    pub fn persistent(db: Db) -> Self {
        // Without a runtime (some unit tests) nothing is stored.
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return Self::default() };
        let (tx, rx) = mpsc::unbounded_channel();
        rt.spawn(write_loop(db, rx));
        Self { persist: Some(tx), ..Default::default() }
    }

    fn store(&self, p: Persist) {
        if let Some(tx) = &self.persist {
            let _ = tx.send(p);
        }
    }

    /// The server is shutting down: from now on calls aren't ended when people disconnect.
    pub fn set_closing(&self) {
        self.closing.store(true, Ordering::SeqCst);
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    fn store_seat(&self, code: &str, id: &str, p: &Participant) {
        self.store(Persist::Seat {
            token_hash: p.seat.clone(),
            code: code.to_string(),
            participant_id: id.to_string(),
            name: p.name.clone(),
            user_id: p.user_id.clone(),
            guest_hash: p.guest_hash.clone(),
            state: p.state.as_str(),
            space: p.space.clone(),
            since: p.since,
        });
    }

    fn store_live(&self, code: &str, room: &Room) {
        self.store(Persist::Live {
            code: code.to_string(),
            call_id: room.call_id.clone(),
            started_at: room.call_started,
            breakouts: serde_json::to_string(&room.breakouts).unwrap_or_else(|_| "[]".into()),
            recording_id: room.recording.as_ref().map(|r| r.id.clone()),
            recording_by: room.recording.as_ref().map(|r| r.by.clone()),
        });
    }

    /// Rebuilds a call after a restart, before the first participant comes back (no-op if the room
    /// is already live in memory).
    pub fn restore(&self, code: &str, call_id: &str, started_at: i64, breakouts: Vec<Breakout>, recording: Option<Recording>) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        if rooms.contains_key(code) {
            return;
        }
        rooms.insert(
            code.to_string(),
            Room { call_id: call_id.to_string(), call_started: started_at, breakouts, recording, ..Default::default() },
        );
    }

    /// Joins the room. Returns the participant id, the channel through which messages will arrive
    /// and the connection generation (for [`MeetHub::leave`]).
    pub fn join(&self, req: JoinRequest<'_>) -> (String, mpsc::UnboundedReceiver<String>, u64) {
        let (tx, rx) = mpsc::unbounded_channel();
        let conn = self.conns.fetch_add(1, Ordering::Relaxed) + 1;
        let resumed = req.resume.is_some();
        let id = req.resume.as_ref().map(|r| r.participant_id.clone()).unwrap_or_else(|| util::new_id("p"));
        let state = match &req.resume {
            Some(r) if r.joined => State::Joined,
            _ if req.role == Role::Host || req.role == Role::Member || req.transferred || !req.lobby_enabled => State::Joined,
            Some(_) => State::Waiting,
            None => State::Waiting,
        };
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let new_room = !rooms.contains_key(req.code);
        let room = rooms.entry(req.code.to_string()).or_default();
        if new_room || room.call_id.is_empty() {
            room.call_id = util::new_id("call");
            room.call_started = util::now();
        }
        room.store_chat = req.store_chat;
        // A connection that comes back while the old one is still open replaces it.
        let old = room.participants.remove(&id);
        let space = match (&req.resume, &old) {
            (_, Some(o)) if valid_space(room, &o.space) => o.space.clone(),
            (Some(r), None) if valid_space(room, &r.space) => r.space.clone(),
            _ => None,
        };
        let (mic, cam, screen) = old.as_ref().map(|o| (o.mic, o.cam, o.screen)).unwrap_or_default();
        // The host who was recording comes back after a restart: the recording is theirs again.
        if let Some(rec) = room.recording.as_mut().filter(|r| r.by_id.is_none() && req.user_id.as_deref() == Some(r.user_id.as_str())) {
            rec.by_id = Some(id.clone());
        }
        let p = Participant {
            name: clean_name(req.name),
            role: req.role,
            owner: req.owner,
            state,
            since: req.resume.as_ref().map(|r| r.since).unwrap_or_else(util::now),
            tx,
            conn,
            mic,
            cam,
            screen,
            space,
            avatar_url: req.avatar_url,
            user_id: req.user_id,
            guest_hash: req.guest_hash,
            ip: req.ip,
            seat: token_hash(&req.token),
            leaving: false,
        };
        send(
            &p,
            &json!({
                "type": "welcome", "self_id": id, "role": req.role.as_str(), "owner": req.owner,
                "state": state.as_str(), "resumed": resumed, "resume_token": req.token,
                "room": {"code": req.code, "name": req.room_name},
            }),
        );
        self.store_seat(req.code, &id, &p);
        room.participants.insert(id.clone(), p);
        if new_room {
            self.store_live(req.code, room);
        }
        if state == State::Joined {
            self.on_admitted(room, req.code, &id);
            send_space(room, &id);
            sync(room);
        }
        if req.role == Role::Host || state == State::Waiting {
            broadcast_lobby(room);
        }
        (id, rx, conn)
    }

    /// Leaves (disconnection). Idempotent; ignored if `conn` was already replaced by a reconnection.
    /// If the room is left empty while transcribing, the transcription ends: the caller closes it.
    pub fn leave(&self, code: &str, id: &str, conn: u64) -> Left {
        let mut out = Left::default();
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return out };
        if room.participants.get(id).is_some_and(|p| p.conn != conn) {
            return out;
        }
        if let Some(p) = room.participants.remove(id) {
            if p.leaving {
                self.store(Persist::SeatGone { token_hash: p.seat.clone() });
            } else {
                self.store(Persist::SeatAway { token_hash: p.seat.clone(), expires_at: util::now() + SEAT_TTL_SECS });
            }
            match p.state {
                State::Joined => {
                    peer_left(room, id, &p.space);
                    sync(room);
                }
                State::Waiting => broadcast_lobby(room),
            }
            if !self.closing() && room.recording.as_ref().is_some_and(|r| r.by_id.as_deref() == Some(id)) {
                out.recording = room.recording.take().map(|r| r.id);
                room.rec_consent.clear();
                announce_recording(room);
                self.store_live(code, room);
            }
        }
        self.expire_grants(|g| g.code == code && g.participant == id);
        if room.participants.is_empty() && !self.closing() {
            out.transcript = room.transcript.take().map(end);
            if let Some(e) = &out.transcript {
                self.expire_grants(|g| g.transcript_id == e.id);
            }
            if let Some(r) = room.recording.take() {
                out.recording.get_or_insert(r.id);
            }
            rooms.remove(code);
            self.store(Persist::LiveGone { code: code.to_string() });
        }
        out
    }

    /// Sends a raw message to one participant.
    pub fn send_to(&self, code: &str, id: &str, msg: &str) {
        let rooms = self.rooms.lock().expect("healthy mutex");
        if let Some(p) = rooms.get(code).and_then(|r| r.participants.get(id)) {
            let _ = p.tx.send(msg.to_string());
        }
    }

    fn with_participant<T>(&self, code: &str, id: &str, f: impl FnOnce(&Room, &Participant) -> T) -> Option<T> {
        let rooms = self.rooms.lock().expect("healthy mutex");
        let room = rooms.get(code)?;
        room.participants.get(id).map(|p| f(room, p))
    }

    /// Whether `id` is an admitted host (only they start and stop transcriptions).
    pub fn is_host(&self, code: &str, id: &str) -> bool {
        self.with_participant(code, id, |_, p| p.role == Role::Host && p.state == State::Joined).unwrap_or(false)
    }

    /// Whether `id` is the room's owner, in the call.
    pub fn is_owner(&self, code: &str, id: &str) -> bool {
        self.with_participant(code, id, |_, p| p.owner && p.state == State::Joined).unwrap_or(false)
    }

    /// Account of a participant.
    pub fn user_of(&self, code: &str, id: &str) -> Option<String> {
        self.with_participant(code, id, |_, p| p.user_id.clone()).flatten()
    }

    /// Who `from` (a host) wants to ban: nobody can ban the owner or themselves.
    pub fn ban_target(&self, code: &str, from: &str, id: &str) -> Option<BanTarget> {
        let rooms = self.rooms.lock().expect("healthy mutex");
        let room = rooms.get(code)?;
        room.participants.get(from).filter(|p| p.role == Role::Host && p.state == State::Joined)?;
        let p = room.participants.get(id).filter(|p| !p.owner && id != from)?;
        Some(BanTarget { user_id: p.user_id.clone(), guest_hash: p.guest_hash.clone(), name: p.name.clone(), ip: p.ip.clone() })
    }

    /// Which chat `id` may read (admitted and in the main room).
    pub fn chat_scope(&self, code: &str, id: &str) -> Option<ChatScope> {
        self.with_participant(code, id, |room, p| {
            (p.state == State::Joined && p.space.is_none() && room.store_chat)
                .then(|| ChatScope { call_id: room.call_id.clone(), earlier_calls: p.role != Role::Guest })
        })
        .flatten()
    }

    /// Changes the role of the participants with an account (the owner changed co-hosts or the room
    /// settings). `role_of(user_id)` gives each one's new role; each is told and the lists are resent.
    pub fn apply_roles(&self, code: &str, role_of: impl Fn(&str) -> Role) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        let mut changed = false;
        for p in room.participants.values_mut() {
            let Some(u) = p.user_id.as_deref() else { continue };
            let role = if p.owner { Role::Host } else { role_of(u) };
            if role != p.role {
                p.role = role;
                changed = true;
                send(p, &json!({"type": "role", "role": role.as_str(), "owner": p.owner}));
            }
        }
        if changed {
            sync(room);
            broadcast_lobby(room);
        }
    }

    /// Transcript being recorded in the room, if any.
    pub fn transcript_id(&self, code: &str) -> Option<String> {
        let rooms = self.rooms.lock().expect("healthy mutex");
        rooms.get(code).and_then(|r| r.transcript.as_ref()).map(|t| t.id.clone())
    }

    /// The room's recording in progress, if any.
    pub fn recording(&self, code: &str) -> Option<Recording> {
        let rooms = self.rooms.lock().expect("healthy mutex");
        rooms.get(code).and_then(|r| r.recording.clone())
    }

    /// Marks the room as being recorded by `from` (a host). `false` if they can't or another
    /// recording is already running: the caller discards `id`.
    pub fn start_recording(&self, code: &str, from: &str, id: &str) -> bool {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return false };
        let Some(me) = room.participants.get(from).filter(|p| p.role == Role::Host && p.state == State::Joined) else { return false };
        if room.recording.is_some() {
            return false;
        }
        let Some(user_id) = me.user_id.clone() else { return false };
        room.recording = Some(Recording { id: id.to_string(), by: me.name.clone(), by_id: Some(from.to_string()), user_id });
        // The one recording agrees by starting it; everyone else is asked.
        room.rec_consent = HashMap::from([(from.to_string(), true)]);
        announce_recording(room);
        sync(room);
        self.store_live(code, room);
        true
    }

    /// Stops the room's recording (any host, or whoever is recording). Returns its id.
    pub fn stop_recording(&self, code: &str, from: &str) -> Option<String> {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let room = rooms.get_mut(code)?;
        let me = room.participants.get(from)?;
        let rec = room.recording.as_ref()?;
        if !(me.role == Role::Host || rec.by_id.as_deref() == Some(from)) {
            return None;
        }
        let id = room.recording.take().map(|r| r.id);
        room.rec_consent.clear();
        announce_recording(room);
        self.store_live(code, room);
        sync(room);
        id
    }

    /// The recording `id` ended outside the call (its host finished or discarded it from the page):
    /// the room is told it's no longer being recorded.
    pub fn clear_recording(&self, code: &str, id: &str) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        if room.recording.as_ref().is_some_and(|r| r.id == id) {
            room.recording = None;
            room.rec_consent.clear();
            announce_recording(room);
            self.store_live(code, room);
            sync(room);
        }
    }

    /// Marks the room as transcribing (the transcript `id` already exists). `false` if it can't be
    /// done (not a host, or another transcription is already running): the caller discards `id`.
    pub fn start_transcript(&self, code: &str, from: &str, id: &str, started_at: i64) -> bool {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return false };
        let Some(me) = room.participants.get(from).filter(|p| p.role == Role::Host && p.state == State::Joined) else { return false };
        if room.transcript.is_some() {
            return false;
        }
        let by = me.name.clone();
        let attendees = joined(room).filter_map(|p| p.user_id.clone()).collect();
        room.transcript = Some(Live { id: id.to_string(), started_at, by, attendees, consent: HashMap::new() });
        let ids: Vec<String> = room.participants.iter().filter(|(_, p)| p.state == State::Joined).map(|(k, _)| k.clone()).collect();
        for pid in ids {
            send_transcript_state(room, &pid);
        }
        sync(room);
        true
    }

    /// Stops the room's transcription (the caller closes it).
    pub fn stop_transcript(&self, code: &str) -> Option<Ended> {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let room = rooms.get_mut(code)?;
        let ended = end(room.transcript.take()?);
        self.expire_grants(|g| g.transcript_id == ended.id);
        Some(ended)
    }

    /// Tells the room the transcription stopped. Called once the transcript is saved as finished, so
    /// whoever opens the transcripts right away already finds it.
    pub fn announce_stopped(&self, code: &str) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        if room.transcript.is_some() {
            return; // a new one already started
        }
        let msg = json!({"type": "transcript", "active": false});
        for p in joined(room) {
            send(p, &msg);
        }
        sync(room);
    }

    /// The grant behind an upload token, if it's still valid.
    pub fn grant(&self, token: &str) -> Option<Grant> {
        let mut grants = self.grants.lock().expect("healthy mutex");
        let now = util::now();
        grants.retain(|_, g| g.expires_at.is_none_or(|e| e > now));
        grants.get(token).cloned()
    }

    fn expire_grants(&self, which: impl Fn(&Grant) -> bool) {
        let at = util::now() + GRANT_GRACE_SECS;
        for g in self.grants.lock().expect("healthy mutex").values_mut().filter(|g| which(g)) {
            g.expires_at = Some(g.expires_at.map_or(at, |e| e.min(at)));
        }
    }

    fn consent(&self, room: &mut Room, code: &str, from: &str, allow: bool) {
        let Some(live) = room.transcript.as_mut() else { return };
        let Some(p) = room.participants.get(from).filter(|p| p.state == State::Joined) else { return };
        live.consent.insert(from.to_string(), allow);
        if allow {
            let token = hex::encode(rand::random::<[u8; 16]>());
            let speaker_key = match &p.user_id {
                Some(u) => format!("u:{u}"),
                None => format!("g:{}", p.name),
            };
            let grant = Grant {
                code: code.to_string(),
                participant: from.to_string(),
                transcript_id: live.id.clone(),
                speaker_key,
                name: p.name.clone(),
                user_id: p.user_id.clone(),
                started_at: live.started_at,
                expires_at: None,
            };
            send(
                p,
                &json!({"type": "transcript_grant", "id": live.id, "token": token, "started_at": live.started_at, "server_now": chrono::Utc::now().timestamp_millis()}),
            );
            self.grants.lock().expect("healthy mutex").insert(token, grant);
        } else {
            let id = live.id.clone();
            let now = util::now();
            for g in self.grants.lock().expect("healthy mutex").values_mut().filter(|g| g.participant == from && g.transcript_id == id) {
                g.expires_at = Some(now);
            }
        }
        sync(room);
    }

    /// Someone has just been admitted (or came back): if the room is transcribing, they're told (and
    /// asked, unless they already agreed: then they get a new upload grant) and, with an account,
    /// they'll be able to read the transcript. They also learn about a recording in progress.
    fn on_admitted(&self, room: &mut Room, code: &str, id: &str) {
        let Some(user) = room.participants.get(id).map(|p| p.user_id.clone()) else { return };
        if let Some(p) = room.participants.get(id)
            && let Some(rec) = &room.recording
        {
            send(p, &recording_msg(Some(rec)));
        }
        let Some(live) = room.transcript.as_mut() else { return };
        if let Some(u) = user {
            live.attendees.insert(u);
        }
        let agreed = live.consent.get(id) == Some(&true);
        send_transcript_state(room, id);
        if agreed {
            self.consent(room, code, id, true);
        }
    }

    /// (in the room, waiting)
    pub fn counts(&self, code: &str) -> (usize, usize) {
        let rooms = self.rooms.lock().expect("healthy mutex");
        rooms
            .get(code)
            .map(|r| {
                let live = r.participants.values().filter(|p| p.state == State::Joined).count();
                (live, r.participants.len() - live)
            })
            .unwrap_or((0, 0))
    }

    /// Whether an account is in the call (admitted) — to decide whether to send a push notification.
    pub fn user_present(&self, code: &str, user_id: &str) -> bool {
        let rooms = self.rooms.lock().expect("healthy mutex");
        rooms.get(code).is_some_and(|r| joined(r).any(|p| p.user_id.as_deref() == Some(user_id)))
    }

    /// A single-use token to enter `target` directly.
    pub fn create_transfer(&self, target: &str) -> String {
        let bytes: [u8; 16] = rand::random();
        let token = hex::encode(bytes);
        let mut t = self.transfers.lock().expect("healthy mutex");
        let now = util::now();
        t.retain(|_, v| v.expires_at > now);
        t.insert(token.clone(), Transfer { code: target.to_string(), expires_at: now + TRANSFER_TTL_SECS });
        token
    }

    pub fn take_transfer(&self, token: &str, code: &str) -> bool {
        let mut t = self.transfers.lock().expect("healthy mutex");
        match t.remove(token) {
            Some(tr) if tr.code == code && tr.expires_at > util::now() => true,
            Some(tr) => {
                // Token for another room: it's returned, not spent.
                t.insert(token.to_string(), tr);
                false
            }
            None => false,
        }
    }

    /// Makes a signed-in participant a co-host (or a member again). Only for the owner; the caller
    /// already stored it in the database.
    pub fn set_role(&self, code: &str, id: &str, role: Role) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        let Some(p) = room.participants.get_mut(id).filter(|p| !p.owner && p.user_id.is_some()) else { return };
        if p.role == role {
            return;
        }
        p.role = role;
        send(p, &json!({"type": "role", "role": role.as_str(), "owner": false}));
        sync(room);
        broadcast_lobby(room);
    }

    /// Processes a client message. `target_exists` was already checked against the DB for `Move`.
    pub fn handle(&self, code: &str, from: &str, msg: ClientMsg, target_exists: bool) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        let Some(me) = room.participants.get(from) else { return };
        let (my_role, my_state) = (me.role, me.state);
        let is_host = my_role == Role::Host && my_state == State::Joined;

        match msg {
            ClientMsg::Signal { to, data } => {
                let my_space = room.participants[from].space.clone();
                let target_ok = room.participants.get(&to).is_some_and(|p| p.state == State::Joined && p.space == my_space);
                if my_state == State::Joined && target_ok {
                    send(&room.participants[&to], &json!({"type": "signal", "from": from, "data": data}));
                }
            }
            ClientMsg::Chat { text } => {
                let text = util::truncate_chars(text.trim(), MAX_CHAT);
                if my_state != State::Joined || text.is_empty() {
                    return;
                }
                let me = &room.participants[from];
                let at = util::now();
                let msg = json!({"type": "chat", "from": from, "name": me.name, "text": text, "at": at});
                for p in joined(room).filter(|p| p.space == me.space) {
                    send(p, &msg);
                }
                // Only the main room's chat is stored: a breakout room is a private conversation.
                if room.store_chat && me.space.is_none() {
                    self.store(Persist::Chat {
                        code: code.to_string(),
                        call_id: room.call_id.clone(),
                        kind: "chat",
                        name: me.name.clone(),
                        user_id: me.user_id.clone(),
                        text,
                        at,
                    });
                }
            }
            ClientMsg::Media { mic, cam, screen } => {
                if let Some(p) = room.participants.get_mut(from) {
                    (p.mic, p.cam, p.screen) = (mic, cam, screen);
                }
                if my_state == State::Joined {
                    sync(room);
                }
            }
            ClientMsg::Leave {} => {
                if let Some(p) = room.participants.get_mut(from) {
                    p.leaving = true;
                }
            }
            ClientMsg::TranscriptConsent { allow } => self.consent(room, code, from, allow),
            ClientMsg::RecordingConsent { allow } => {
                if my_state == State::Joined && room.recording.is_some() {
                    room.rec_consent.insert(from.to_string(), allow);
                    sync(room);
                }
            }
            // The socket handles them before they get here (they need the database).
            ClientMsg::StartTranscript { .. }
            | ClientMsg::StopTranscript {}
            | ClientMsg::ChatHistory {}
            | ClientMsg::StartRecording {}
            | ClientMsg::StopRecording {}
            | ClientMsg::SetCohost { .. } => {}
            _ if !is_host => {
                send(&room.participants[from], &json!({"type": "error", "message": "Only a host can do that"}));
            }
            ClientMsg::Admit { id } => {
                if let Some(p) = room.participants.get(&id) {
                    self.admit_seat(code, &id, p);
                }
                if admit(room, &id) {
                    self.on_admitted(room, code, &id);
                }
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::AdmitAll {} => {
                let waiting: Vec<String> =
                    room.participants.iter().filter(|(_, p)| p.state == State::Waiting).map(|(id, _)| id.clone()).collect();
                for id in waiting {
                    if let Some(p) = room.participants.get(&id) {
                        self.admit_seat(code, &id, p);
                    }
                    if admit(room, &id) {
                        self.on_admitted(room, code, &id);
                    }
                }
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::Deny { id, ban } => {
                if let Some(p) = room.participants.get(&id).filter(|p| p.state == State::Waiting) {
                    let reason = if ban { "You can't join this call" } else { "The host didn't let you in" };
                    send(p, &json!({"type": "denied", "reason": reason, "banned": ban}));
                    self.store(Persist::SeatGone { token_hash: p.seat.clone() });
                    // Removing it drops its channel and its WebSocket closes.
                    room.participants.remove(&id);
                    broadcast_lobby(room);
                }
            }
            ClientMsg::Kick { id, ban } => {
                if id == from || room.participants.get(&id).is_some_and(|p| p.owner) {
                    return error(room, from, "You can't remove the room's owner");
                }
                if let Some(p) = room.participants.remove(&id) {
                    self.expire_grants(|g| g.code == code && g.participant == id);
                    self.store(Persist::SeatGone { token_hash: p.seat.clone() });
                    send(&p, &json!({"type": "kicked", "banned": ban}));
                    if p.state == State::Joined {
                        peer_left(room, &id, &p.space);
                    }
                    if room.recording.as_ref().is_some_and(|r| r.by_id.as_deref() == Some(id.as_str())) {
                        // Their browser stops and saves it when its socket closes.
                        room.recording = None;
                        room.rec_consent.clear();
                        announce_recording(room);
                        self.store_live(code, room);
                    }
                    sync(room);
                    broadcast_lobby(room);
                }
            }
            ClientMsg::Mute { id } => {
                if let Some(p) = room.participants.get(&id).filter(|p| p.state == State::Joined && id != from) {
                    send(p, &json!({"type": "muted", "by": room.participants[from].name}));
                }
            }
            ClientMsg::Move { id, code: target } => {
                if !target_exists || target == code {
                    send(&room.participants[from], &json!({"type": "error", "message": "That room doesn't exist"}));
                    return;
                }
                if id == from {
                    return;
                }
                let Some(p) = room.participants.remove(&id) else { return };
                self.expire_grants(|g| g.code == code && g.participant == id);
                self.store(Persist::SeatGone { token_hash: p.seat.clone() });
                drop(rooms); // the token is created under another lock; don't nest them
                let token = self.create_transfer(&target);
                send(&p, &json!({"type": "moved", "code": target, "token": token}));
                let mut rooms = self.rooms.lock().expect("healthy mutex");
                if let Some(room) = rooms.get_mut(code) {
                    if p.state == State::Joined {
                        peer_left(room, &id, &p.space);
                        sync(room);
                    }
                    broadcast_lobby(room);
                }
            }
            ClientMsg::CreateBreakout { name, take } => {
                if room.breakouts.len() >= MAX_BREAKOUTS {
                    return error(room, from, "You've reached the maximum number of breakout rooms");
                }
                let n = room.breakouts.len() + 1;
                let name = util::truncate_chars(name.trim(), MAX_NAME);
                let name = if name.is_empty() { format!("Subsala {n}") } else { name };
                let bid = util::new_id("b");
                room.breakouts.push(Breakout { id: bid.clone(), name });
                if let Some(target) = take.filter(|t| t != from && is_joined(room, t)) {
                    self.set_space(room, code, &target, Some(bid.clone()));
                    self.set_space(room, code, from, Some(bid));
                }
                self.store_live(code, room);
                sync(room);
            }
            ClientMsg::RenameBreakout { id, name } => {
                let name = util::truncate_chars(name.trim(), MAX_NAME);
                if let Some(b) = room.breakouts.iter_mut().find(|b| b.id == id).filter(|_| !name.is_empty()) {
                    b.name = name;
                    // Whoever is inside sees the new name in their banner.
                    let inside: Vec<String> =
                        room.participants.iter().filter(|(_, p)| p.space.as_deref() == Some(&id)).map(|(k, _)| k.clone()).collect();
                    for pid in inside {
                        send_space(room, &pid);
                    }
                    self.store_live(code, room);
                    sync(room);
                }
            }
            ClientMsg::CloseBreakout { id } => {
                let Some(pos) = room.breakouts.iter().position(|b| b.id == id) else { return };
                room.breakouts.remove(pos);
                let inside: Vec<String> =
                    room.participants.iter().filter(|(_, p)| p.space.as_deref() == Some(&id)).map(|(k, _)| k.clone()).collect();
                for pid in inside {
                    self.set_space(room, code, &pid, None);
                }
                self.store_live(code, room);
                sync(room);
            }
            ClientMsg::CloseAllBreakouts {} => {
                room.breakouts.clear();
                let inside: Vec<String> = room.participants.iter().filter(|(_, p)| p.space.is_some()).map(|(k, _)| k.clone()).collect();
                for pid in inside {
                    self.set_space(room, code, &pid, None);
                }
                self.store_live(code, room);
                sync(room);
            }
            ClientMsg::Assign { id, breakout, with_me } => {
                if !valid_space(room, &breakout) {
                    return error(room, from, "That breakout room no longer exists");
                }
                if !is_joined(room, &id) {
                    return error(room, from, "That person is no longer in the call");
                }
                self.set_space(room, code, &id, breakout.clone());
                if with_me && id != from {
                    self.set_space(room, code, from, breakout);
                }
                sync(room);
            }
            ClientMsg::Go { breakout } => {
                if !valid_space(room, &breakout) {
                    return error(room, from, "That breakout room no longer exists");
                }
                self.set_space(room, code, from, breakout);
                sync(room);
            }
            ClientMsg::Announce { text } => {
                let text = util::truncate_chars(text.trim(), MAX_CHAT);
                if text.is_empty() {
                    return;
                }
                let at = util::now();
                let me = &room.participants[from];
                let msg = json!({"type": "announce", "from": from, "name": me.name, "text": text, "at": at});
                for p in joined(room) {
                    send(p, &msg);
                }
                if room.store_chat {
                    self.store(Persist::Chat {
                        code: code.to_string(),
                        call_id: room.call_id.clone(),
                        kind: "announce",
                        name: me.name.clone(),
                        user_id: me.user_id.clone(),
                        text,
                        at,
                    });
                }
            }
        }
    }

    fn admit_seat(&self, code: &str, id: &str, p: &Participant) {
        if p.state == State::Waiting {
            self.store(Persist::Seat {
                token_hash: p.seat.clone(),
                code: code.to_string(),
                participant_id: id.to_string(),
                name: p.name.clone(),
                user_id: p.user_id.clone(),
                guest_hash: p.guest_hash.clone(),
                state: "joined",
                space: p.space.clone(),
                since: p.since,
            });
        }
    }

    /// Moves an admitted participant to another space. Does nothing if it was already there. Doesn't call `sync`.
    fn set_space(&self, room: &mut Room, code: &str, id: &str, space: Option<String>) {
        let Some(p) = room.participants.get_mut(id).filter(|p| p.state == State::Joined) else { return };
        if p.space == space {
            return;
        }
        let old = std::mem::replace(&mut p.space, space);
        let p = &room.participants[id];
        self.store_seat(code, id, p);
        peer_left(room, id, &old);
        send_space(room, id);
    }
}

fn error(room: &Room, to: &str, message: &str) {
    if let Some(p) = room.participants.get(to) {
        send(p, &json!({"type": "error", "message": message}));
    }
}

fn is_joined(room: &Room, id: &str) -> bool {
    room.participants.get(id).is_some_and(|p| p.state == State::Joined)
}

fn valid_space(room: &Room, space: &Option<String>) -> bool {
    space.as_ref().is_none_or(|b| room.breakouts.iter().any(|x| &x.id == b))
}

fn space_name<'a>(room: &'a Room, space: &Option<String>) -> Option<&'a str> {
    space.as_ref().and_then(|b| room.breakouts.iter().find(|x| &x.id == b)).map(|b| b.name.as_str())
}

/// Tells those in space `space` that `id` left.
fn peer_left(room: &Room, id: &str, space: &Option<String>) {
    for other in joined(room).filter(|p| &p.space == space) {
        send(other, &json!({"type": "peer_left", "id": id}));
    }
}

/// Tells `id` which space it's in now. The client closes its connections and makes offers to the new ones.
fn send_space(room: &Room, id: &str) {
    if let Some(p) = room.participants.get(id) {
        send(p, &json!({"type": "space", "breakout": p.space, "name": space_name(room, &p.space)}));
    }
}

fn joined(room: &Room) -> impl Iterator<Item = &Participant> {
    room.participants.values().filter(|p| p.state == State::Joined)
}

/// Lets someone in from the waiting room; `false` if they weren't waiting.
fn admit(room: &mut Room, id: &str) -> bool {
    let Some(p) = room.participants.get_mut(id).filter(|p| p.state == State::Waiting) else { return false };
    p.state = State::Joined;
    send(p, &json!({"type": "admitted"}));
    true
}

fn recording_msg(rec: Option<&Recording>) -> Value {
    match rec {
        Some(r) => json!({"type": "recording", "active": true, "id": r.id, "by": r.by, "by_id": r.by_id}),
        None => json!({"type": "recording", "active": false}),
    }
}

/// Tells everyone admitted whether the call is being recorded.
fn announce_recording(room: &Room) {
    let msg = recording_msg(room.recording.as_ref());
    for p in joined(room) {
        send(p, &msg);
    }
}

fn send_transcript_state(room: &Room, id: &str) {
    let (Some(live), Some(p)) = (room.transcript.as_ref(), room.participants.get(id)) else { return };
    send(
        p,
        &json!({
            "type": "transcript", "active": true, "id": live.id, "started_at": live.started_at, "by": live.by,
            "server_now": chrono::Utc::now().timestamp_millis(),
        }),
    );
}

fn end(live: Live) -> Ended {
    let mut attendees: Vec<String> = live.attendees.into_iter().collect();
    attendees.sort();
    Ended { id: live.id, attendees }
}

/// Sends each admitted participant the list of their own space (for the WebRTC mesh) and the hosts the full
/// breakout room map. Guests don't see who's in other breakout rooms (they may be other customers).
fn sync(room: &Room) {
    // `rec`: agreed to be transcribed (everyone sees it).
    let rec = |id: &String| room.transcript.as_ref().is_some_and(|t| t.consent.get(id) == Some(&true));
    // `in_recording`: while recording, whether they agreed (true), declined (false) or haven't answered (null).
    let in_rec = |id: &String| if room.recording.is_some() { json!(room.rec_consent.get(id)) } else { Value::Null };
    let entry = |id: &String, p: &Participant| json!({"id": id, "name": p.name, "role": p.role.as_str(), "owner": p.owner, "signed_in": p.user_id.is_some(), "mic": p.mic, "cam": p.cam, "screen": p.screen, "breakout": p.space, "rec": rec(id), "in_recording": in_rec(id)});
    // Profile photos are only seen by those with a session (guests see initials).
    let with_avatar = |id: &String, p: &Participant| {
        let mut v = entry(id, p);
        v["avatar_url"] = json!(p.avatar_url);
        v
    };
    let mut people: Vec<(&String, &Participant)> = room.participants.iter().filter(|(_, p)| p.state == State::Joined).collect();
    people.sort_by_key(|(_, p)| p.since);
    let roster: Vec<Value> = people.iter().map(|(id, p)| with_avatar(id, p)).collect();
    let breakouts: Vec<Value> = room.breakouts.iter().map(|b| json!({"id": b.id, "name": b.name})).collect();
    let map = json!({"type": "breakouts", "breakouts": breakouts, "roster": roster});
    for (_, p) in &people {
        let signed_in = p.user_id.is_some();
        let mine: Vec<Value> = people
            .iter()
            .filter(|(_, o)| o.space == p.space)
            .map(|(id, o)| if signed_in { with_avatar(id, o) } else { entry(id, o) })
            .collect();
        send(p, &json!({"type": "participants", "participants": mine}));
        if p.role == Role::Host {
            send(p, &map);
        }
    }
}

fn broadcast_lobby(room: &Room) {
    let mut waiting: Vec<(&String, &Participant)> = room.participants.iter().filter(|(_, p)| p.state == State::Waiting).collect();
    waiting.sort_by_key(|(_, p)| p.since);
    let list: Vec<Value> = waiting.iter().map(|(id, p)| json!({"id": id, "name": p.name, "since": p.since})).collect();
    let msg = json!({"type": "lobby", "waiting": list});
    for p in room.participants.values().filter(|p| p.role == Role::Host && p.state == State::Joined) {
        send(p, &msg);
    }
}

/// Room code in `abc-defg-hij` format.
pub fn new_room_code() -> String {
    const L: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    let part = |n: usize| (0..n).map(|_| L[rand::random_range(0..L.len())] as char).collect::<String>();
    format!("{}-{}-{}", part(3), part(4), part(3))
}

// ---------- Persistence ----------

async fn write_loop(db: Db, mut rx: mpsc::UnboundedReceiver<Persist>) {
    while let Some(p) = rx.recv().await {
        if let Err(e) = write_one(&db, p).await {
            tracing::warn!(error = %e, "could not store the meeting state");
        }
    }
}

async fn write_one(db: &Db, p: Persist) -> Result<(), sqlx::Error> {
    let now = util::now();
    match p {
        Persist::Seat { token_hash, code, participant_id, name, user_id, guest_hash, state, space, since } => {
            sqlx::query(
                "INSERT INTO meet_seats (token_hash, room_code, participant_id, name, user_id, guest_hash, state, space, since, expires_at, updated_at)
                 SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, NULL, $10 WHERE EXISTS (SELECT 1 FROM meet_rooms WHERE code = $2)
                 ON CONFLICT (token_hash) DO UPDATE SET participant_id = $3, name = $4, state = $7, space = $8, expires_at = NULL, updated_at = $10",
            )
            .bind(token_hash)
            .bind(code)
            .bind(participant_id)
            .bind(name)
            .bind(user_id)
            .bind(guest_hash)
            .bind(state)
            .bind(space)
            .bind(since)
            .bind(now)
            .execute(db)
            .await?;
        }
        Persist::SeatAway { token_hash, expires_at } => {
            sqlx::query("UPDATE meet_seats SET expires_at = $1, updated_at = $2 WHERE token_hash = $3")
                .bind(expires_at)
                .bind(now)
                .bind(token_hash)
                .execute(db)
                .await?;
        }
        Persist::SeatGone { token_hash } => {
            sqlx::query("DELETE FROM meet_seats WHERE token_hash = $1").bind(token_hash).execute(db).await?;
        }
        Persist::Live { code, call_id, started_at, breakouts, recording_id, recording_by } => {
            sqlx::query(
                "INSERT INTO meet_live (room_code, call_id, started_at, breakouts, recording_id, recording_by, updated_at)
                 SELECT $1, $2, $3, $4, $5, $6, $7 WHERE EXISTS (SELECT 1 FROM meet_rooms WHERE code = $1)
                 ON CONFLICT (room_code) DO UPDATE SET call_id = $2, started_at = $3, breakouts = $4, recording_id = $5, recording_by = $6, updated_at = $7",
            )
            .bind(code)
            .bind(call_id)
            .bind(started_at)
            .bind(breakouts)
            .bind(recording_id)
            .bind(recording_by)
            .bind(now)
            .execute(db)
            .await?;
        }
        Persist::LiveGone { code } => {
            sqlx::query("DELETE FROM meet_live WHERE room_code = $1").bind(code).execute(db).await?;
        }
        Persist::Chat { code, call_id, kind, name, user_id, text, at } => {
            sqlx::query(
                "INSERT INTO meet_chat (room_code, call_id, kind, sender_name, sender_user_id, text, created_at)
                 SELECT $1, $2, $3, $4, $5, $6, $7 WHERE EXISTS (SELECT 1 FROM meet_rooms WHERE code = $1)",
            )
            .bind(code)
            .bind(call_id)
            .bind(kind)
            .bind(name)
            .bind(user_id)
            .bind(text)
            .bind(at)
            .execute(db)
            .await?;
        }
    }
    Ok(())
}

/// At startup: every seat that was connected when the server stopped can be resumed for
/// [`SEAT_TTL_SECS`] from now; older ones are deleted.
pub async fn after_restart(db: &Db) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query("UPDATE meet_seats SET expires_at = $1 WHERE expires_at IS NULL").bind(now + SEAT_TTL_SECS).execute(db).await?;
    sqlx::query("DELETE FROM meet_seats WHERE expires_at < $1").bind(now).execute(db).await?;
    Ok(())
}

/// Maintenance (every few minutes): chat older than each room's retention, expired seats and calls
/// nobody came back to.
pub async fn sweep(db: &Db) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query(
        "DELETE FROM meet_chat c USING meet_rooms r WHERE r.code = c.room_code AND c.created_at < $1 - r.chat_retention_days::bigint * 86400",
    )
    .bind(now)
    .execute(db)
    .await?;
    sqlx::query("DELETE FROM meet_seats WHERE expires_at IS NOT NULL AND expires_at < $1").bind(now).execute(db).await?;
    sqlx::query(
        "DELETE FROM meet_live l WHERE updated_at < $1 AND NOT EXISTS (SELECT 1 FROM meet_seats s WHERE s.room_code = l.room_code)",
    )
    .bind(now - SEAT_TTL_SECS)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(rx: &mut mpsc::UnboundedReceiver<String>) -> Value {
        serde_json::from_str(&rx.try_recv().expect("there is a message")).unwrap()
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<String>) -> Vec<Value> {
        let mut v = Vec::new();
        while let Ok(m) = rx.try_recv() {
            v.push(serde_json::from_str(&m).unwrap());
        }
        v
    }

    fn req<'a>(code: &'a str, name: &'a str, role: Role) -> JoinRequest<'a> {
        JoinRequest {
            code,
            room_name: "Ventas",
            name,
            role,
            owner: false,
            lobby_enabled: true,
            transferred: false,
            avatar_url: None,
            user_id: (role != Role::Guest).then(|| format!("usr_{name}")),
            guest_hash: None,
            ip: None,
            store_chat: true,
            resume: None,
            token: new_token(),
        }
    }

    fn join(hub: &MeetHub, r: JoinRequest<'_>) -> (String, mpsc::UnboundedReceiver<String>) {
        let (id, rx, _) = hub.join(r);
        (id, rx)
    }

    #[test]
    fn lobby_admit_signal_and_move() {
        let hub = MeetHub::default();
        let (host, mut hrx) = join(&hub, req("aaa-bbbb-ccc", "Vendedora", Role::Host));
        assert_eq!(next(&mut hrx)["state"], "joined");
        drain(&mut hrx);

        // The customer waits; the host sees them in the waiting room.
        let (guest, mut grx) = join(&hub, req("aaa-bbbb-ccc", "Cliente", Role::Guest));
        assert_eq!(next(&mut grx)["state"], "waiting");
        let lobby = drain(&mut hrx).into_iter().find(|m| m["type"] == "lobby").unwrap();
        assert_eq!(lobby["waiting"][0]["name"], "Cliente");
        assert_eq!(hub.counts("aaa-bbbb-ccc"), (1, 1));

        // While waiting they can't signal anyone.
        hub.handle("aaa-bbbb-ccc", &guest, ClientMsg::Signal { to: host.clone(), data: json!({"sdp": "x"}) }, false);
        assert!(drain(&mut hrx).is_empty());
        // Nor admit themselves.
        hub.handle("aaa-bbbb-ccc", &guest, ClientMsg::Admit { id: guest.clone() }, false);
        assert_eq!(next(&mut grx)["type"], "error");

        hub.handle("aaa-bbbb-ccc", &host, ClientMsg::Admit { id: guest.clone() }, false);
        let g = drain(&mut grx);
        assert_eq!(g[0]["type"], "admitted");
        assert!(g.iter().any(|m| m["type"] == "participants" && m["participants"].as_array().unwrap().len() == 2));
        drain(&mut hrx);

        hub.handle("aaa-bbbb-ccc", &guest, ClientMsg::Signal { to: host.clone(), data: json!({"sdp": "oferta"}) }, false);
        let s = next(&mut hrx);
        assert_eq!((s["type"].as_str(), s["from"].as_str()), (Some("signal"), Some(guest.as_str())));

        // Transfer the customer to another room: they get a token and go straight in.
        hub.handle("aaa-bbbb-ccc", &host, ClientMsg::Move { id: guest.clone(), code: "zzz-yyyy-xxx".into() }, true);
        let moved = drain(&mut grx).into_iter().find(|m| m["type"] == "moved").unwrap();
        assert_eq!(moved["code"], "zzz-yyyy-xxx");
        assert!(grx.try_recv().is_err(), "channel closed after transfer");
        assert!(drain(&mut hrx).iter().any(|m| m["type"] == "peer_left"));
        let token = moved["token"].as_str().unwrap();
        assert!(!hub.take_transfer(token, "otra-sala-xxx"), "not valid for another room");
        assert!(hub.take_transfer(token, "zzz-yyyy-xxx"));
        assert!(!hub.take_transfer(token, "zzz-yyyy-xxx"), "single use");
    }

    fn last_of(msgs: &[Value], ty: &str) -> Value {
        msgs.iter().rev().find(|m| m["type"] == ty).cloned().unwrap_or(Value::Null)
    }

    fn names(m: &Value) -> Vec<String> {
        let mut v: Vec<String> = m["participants"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn breakouts_isolate_and_take_along() {
        let hub = MeetHub::default();
        let c = "brk-oooo-uts";
        let open = |name: &'static str, role| JoinRequest { lobby_enabled: false, ..req(c, name, role) };
        let (ana, mut arx) = join(&hub, open("Ana", Role::Host));
        let (luis, mut lrx) = join(&hub, open("Luis", Role::Host));
        let (c1, mut c1rx) = join(&hub, open("Cliente1", Role::Guest));
        let (c2, mut c2rx) = join(&hub, open("Cliente2", Role::Guest));
        for rx in [&mut arx, &mut lrx, &mut c1rx, &mut c2rx] {
            drain(rx);
        }

        // Ana takes Cliente1 to a new breakout room.
        hub.handle(c, &ana, ClientMsg::CreateBreakout { name: "Cierre con Cliente1".into(), take: Some(c1.clone()) }, false);
        let a = drain(&mut arx);
        assert_eq!(last_of(&a, "space")["name"], "Cierre con Cliente1");
        assert_eq!(names(&last_of(&a, "participants")), ["Ana", "Cliente1"]);
        let map = last_of(&a, "breakouts");
        let bid = map["breakouts"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(map["roster"].as_array().unwrap().len(), 4);
        let g1 = drain(&mut c1rx);
        assert_eq!(names(&last_of(&g1, "participants")), ["Ana", "Cliente1"]);
        assert!(last_of(&g1, "breakouts").is_null(), "a guest doesn't see the breakout room map");
        let l = drain(&mut lrx);
        assert_eq!(names(&last_of(&l, "participants")), ["Cliente2", "Luis"]);
        assert!(l.iter().filter(|m| m["type"] == "peer_left").count() == 2);
        drain(&mut c2rx);

        // Isolation: neither signaling nor chat crosses breakout rooms.
        hub.handle(c, &c2, ClientMsg::Signal { to: c1.clone(), data: json!({}) }, false);
        hub.handle(c, &c2, ClientMsg::Chat { text: "hola".into() }, false);
        assert!(drain(&mut c1rx).is_empty());
        assert_eq!(drain(&mut lrx).len(), 1, "chat does reach its own space");
        // A guest can't move or create breakout rooms.
        hub.handle(c, &c2, ClientMsg::Go { breakout: Some(bid.clone()) }, false);
        assert_eq!(last_of(&drain(&mut c2rx), "error")["message"], "Only a host can do that");

        // Renaming: whoever is inside sees the new name.
        hub.handle(c, &luis, ClientMsg::RenameBreakout { id: bid.clone(), name: "Negociación".into() }, false);
        assert_eq!(last_of(&drain(&mut c1rx), "space")["name"], "Negociación");
        assert_eq!(last_of(&drain(&mut lrx), "breakouts")["breakouts"][0]["name"], "Negociación");

        // Luis sends Cliente2 to the same breakout room; the announcement reaches everyone.
        hub.handle(c, &luis, ClientMsg::Assign { id: c2.clone(), breakout: Some(bid.clone()), with_me: false }, false);
        assert_eq!(names(&last_of(&drain(&mut arx), "participants")), ["Ana", "Cliente1", "Cliente2"]);
        hub.handle(c, &luis, ClientMsg::Announce { text: "5 minutos".into() }, false);
        assert_eq!(last_of(&drain(&mut c1rx), "announce")["text"], "5 minutos");
        hub.handle(c, &luis, ClientMsg::Assign { id: c2.clone(), breakout: Some("b_no".into()), with_me: false }, false);
        assert_eq!(last_of(&drain(&mut lrx), "error")["message"], "That breakout room no longer exists");

        // Close all: everyone goes back to the main room.
        hub.handle(c, &luis, ClientMsg::CloseAllBreakouts {}, false);
        let a = drain(&mut arx);
        assert!(last_of(&a, "space")["breakout"].is_null());
        assert_eq!(last_of(&a, "participants")["participants"].as_array().unwrap().len(), 4);
        assert_eq!(last_of(&a, "breakouts")["breakouts"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn deny_and_names() {
        let hub = MeetHub::default();
        let (host, _hrx) = join(&hub, req("a", "H", Role::Host));
        let (guest, mut grx) = join(&hub, req("a", "  \u{7}  ", Role::Guest));
        hub.handle("a", &host, ClientMsg::Deny { id: guest, ban: false }, false);
        let msgs = drain(&mut grx);
        assert_eq!(msgs.last().unwrap()["type"], "denied");
        assert_eq!(hub.counts("a"), (1, 0));
        assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME);
        assert_eq!(new_room_code().len(), 12);
    }

    #[test]
    fn members_are_participants_and_owner_is_protected() {
        let hub = MeetHub::default();
        let c = "rol-esss-abc";
        let (owner, mut orx) = join(&hub, JoinRequest { owner: true, ..req(c, "Dueña", Role::Host) });
        let (member, mut mrx) = join(&hub, req(c, "Colega", Role::Member));
        assert_eq!(next(&mut mrx)["state"], "joined", "members join directly");
        let (guest, mut grx) = join(&hub, req(c, "Cliente", Role::Guest));
        drain(&mut orx);
        drain(&mut mrx);
        // A member doesn't see the waiting room nor can admit.
        hub.handle(c, &member, ClientMsg::Admit { id: guest.clone() }, false);
        assert_eq!(last_of(&drain(&mut mrx), "error")["message"], "Only a host can do that");
        // Promoted to co-host, they can.
        hub.set_role(c, &member, Role::Host);
        let m = drain(&mut mrx);
        assert_eq!(last_of(&m, "role")["role"], "host");
        assert_eq!(last_of(&m, "lobby")["waiting"][0]["name"], "Cliente");
        hub.handle(c, &member, ClientMsg::Admit { id: guest.clone() }, false);
        assert_eq!(drain(&mut grx).iter().filter(|m| m["type"] == "admitted").count(), 1);
        // Nobody removes or bans the owner.
        assert!(hub.ban_target(c, &member, &owner).is_none());
        hub.handle(c, &member, ClientMsg::Kick { id: owner.clone(), ban: false }, false);
        assert_eq!(hub.counts(c), (3, 0));
        // A host asks someone to mute.
        hub.handle(c, &member, ClientMsg::Mute { id: guest.clone() }, false);
        assert_eq!(last_of(&drain(&mut grx), "muted")["by"], "Colega");
        // Ban target of a guest.
        let t = hub.ban_target(c, &owner, &guest).unwrap();
        assert_eq!((t.name.as_str(), t.user_id), ("Cliente", None));
        // Roles recomputed from the room settings: the member stops being a host.
        hub.apply_roles(c, |_| Role::Member);
        assert_eq!(last_of(&drain(&mut mrx), "role")["role"], "member");
        assert!(!hub.is_host(c, &member) && hub.is_host(c, &owner) && hub.is_owner(c, &owner));
    }

    #[test]
    fn resume_keeps_id_space_and_replaces_the_old_connection() {
        let hub = MeetHub::default();
        let c = "res-umee-abc";
        let (host, mut hrx) = join(&hub, req(c, "Host", Role::Host));
        let token = new_token();
        let (guest, mut grx, conn1) = hub.join(JoinRequest { token: token.clone(), ..req(c, "Cliente", Role::Guest) });
        hub.handle(c, &host, ClientMsg::Admit { id: guest.clone() }, false);
        hub.handle(c, &host, ClientMsg::CreateBreakout { name: "Privada".into(), take: Some(guest.clone()) }, false);
        drain(&mut hrx);
        drain(&mut grx);
        // The guest's connection drops and comes back with the same token while the old one is still open.
        let resume = Resume { participant_id: guest.clone(), joined: true, space: None, since: 1 };
        let (again, mut rrx, conn2) =
            hub.join(JoinRequest { resume: Some(resume), token: token.clone(), ..req(c, "Cliente", Role::Guest) });
        assert_eq!(again, guest);
        let w = next(&mut rrx);
        assert_eq!((w["state"].as_str(), w["resumed"].as_bool()), (Some("joined"), Some(true)));
        assert!(drain(&mut rrx).iter().any(|m| m["type"] == "space" && m["name"] == "Privada"), "same breakout room");
        assert!(grx.try_recv().is_err(), "old channel closed");
        // The old connection's late goodbye doesn't remove the new one.
        assert_eq!(hub.leave(c, &guest, conn1), Left::default());
        assert_eq!(hub.counts(c), (2, 0));
        assert!(!drain(&mut hrx).iter().any(|m| m["type"] == "peer_left"));
        hub.leave(c, &guest, conn2);
        assert_eq!(hub.counts(c), (1, 0));
        // After a restart: the room is rebuilt with its breakout rooms and recording.
        let hub2 = MeetHub::default();
        hub2.restore(
            c,
            "call_x",
            5,
            vec![Breakout { id: "b1".into(), name: "Uno".into() }],
            Some(Recording { id: "rec".into(), by: "Host".into(), by_id: None, user_id: "usr_Host".into() }),
        );
        let (_, mut rx2, _) = hub2.join(JoinRequest {
            resume: Some(Resume { participant_id: "p_1".into(), joined: true, space: Some("b1".into()), since: 1 }),
            ..req(c, "Cliente", Role::Guest)
        });
        let msgs = drain(&mut rx2);
        assert_eq!(last_of(&msgs, "space")["name"], "Uno");
        assert_eq!(last_of(&msgs, "recording")["by"], "Host");
        assert_eq!(hub2.chat_scope(c, "p_1"), None, "not in the main room");
    }

    #[test]
    fn recording_state_and_chat_scope() {
        let hub = MeetHub::default();
        let c = "rec-oooo-rds";
        let (host, mut hrx) = join(&hub, JoinRequest { lobby_enabled: false, ..req(c, "Host", Role::Host) });
        let (guest, mut grx) = join(&hub, JoinRequest { lobby_enabled: false, ..req(c, "Cliente", Role::Guest) });
        assert!(!hub.start_recording(c, &guest, "r1"), "only hosts record");
        assert!(hub.start_recording(c, &host, "r1"));
        assert!(!hub.start_recording(c, &host, "r2"), "one at a time");
        let g = drain(&mut grx);
        let r = last_of(&g, "recording");
        assert_eq!((r["active"].as_bool(), r["by"].as_str()), (Some(true), Some("Host")));
        let me = |m: &Value, id: &str| m["participants"].as_array().unwrap().iter().find(|p| p["id"] == id).cloned().unwrap();
        assert!(me(&last_of(&g, "participants"), &guest)["in_recording"].is_null(), "not asked yet");
        // The guest declines: everyone sees it, so the recorder leaves them out.
        hub.handle(c, &guest, ClientMsg::RecordingConsent { allow: false }, false);
        let h = drain(&mut hrx);
        assert_eq!(me(&last_of(&h, "participants"), &guest)["in_recording"], false);
        assert_eq!(me(&last_of(&h, "participants"), &host)["in_recording"], true);
        drain(&mut grx);
        assert!(!hub.chat_scope(c, &guest).unwrap().earlier_calls);
        assert!(hub.chat_scope(c, &host).unwrap().earlier_calls);
        // The recorder leaves: the recording stops and the socket is told which one to finish.
        let conn = hub.rooms.lock().unwrap()[c].participants[&host].conn;
        let out = hub.leave(c, &host, conn);
        assert_eq!(out.recording.as_deref(), Some("r1"));
        assert_eq!(last_of(&drain(&mut grx), "recording")["active"], false);
    }
}
