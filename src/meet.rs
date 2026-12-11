//! Meetings: live state of each room (in memory), waiting room and transfers between rooms.
//!
//! The server only does signaling: admitted participants exchange SDP/ICE and audio and
//! video go directly between browsers (WebRTC mesh). Nobody in the waiting room receives or sends
//! signaling: they can't see or hear anything until a host admits them.
//!
//! Breakout rooms: within the same call, hosts create breakout rooms and assign people.
//! Each person is in the main room or in a breakout room ("space"); audio, video and chat are only
//! shared within the same space. Hosts see everyone in every breakout room.

use crate::util;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::mpsc;

const TRANSFER_TTL_SECS: i64 = 120;
const MAX_NAME: usize = 60;
const MAX_CHAT: usize = 2000;
const MAX_BREAKOUTS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::Host => "host",
            Role::Guest => "guest",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Joined,
}

struct Participant {
    name: String,
    role: Role,
    state: State,
    since: i64,
    tx: mpsc::UnboundedSender<String>,
    mic: bool,
    cam: bool,
    screen: bool,
    /// None = main room.
    space: Option<String>,
    /// Profile photo (account users only). Only sent to those with a session (hosts).
    avatar_url: Option<String>,
}

struct Breakout {
    id: String,
    name: String,
}

#[derive(Default)]
struct Room {
    participants: HashMap<String, Participant>,
    breakouts: Vec<Breakout>,
}

struct Transfer {
    code: String,
    expires_at: i64,
}

#[derive(Default)]
pub struct MeetHub {
    rooms: Mutex<HashMap<String, Room>>,
    transfers: Mutex<HashMap<String, Transfer>>,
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
    Deny {
        id: String,
    },
    Move {
        id: String,
        code: String,
    },
    Kick {
        id: String,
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
}

pub struct JoinRequest<'a> {
    pub code: &'a str,
    pub room_name: &'a str,
    pub name: &'a str,
    pub role: Role,
    pub lobby_enabled: bool,
    /// Transferred from another room with a valid token: enters without waiting.
    pub transferred: bool,
    /// Profile photo of the signed-in user (`None` for guests).
    pub avatar_url: Option<String>,
}

pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    let n = util::truncate_chars(n.trim(), MAX_NAME);
    if n.is_empty() { "Invitado".into() } else { n }
}

fn send(p: &Participant, v: &Value) {
    let _ = p.tx.send(v.to_string());
}

impl MeetHub {
    /// Joins the room. Returns the participant id and the channel through which messages will arrive.
    pub fn join(&self, req: JoinRequest<'_>) -> (String, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = util::new_id("p");
        let state = if req.role == Role::Host || req.transferred || !req.lobby_enabled { State::Joined } else { State::Waiting };
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let room = rooms.entry(req.code.to_string()).or_default();
        let p = Participant {
            name: clean_name(req.name),
            role: req.role,
            state,
            since: util::now(),
            tx,
            mic: false,
            cam: false,
            screen: false,
            space: None,
            avatar_url: req.avatar_url,
        };
        send(
            &p,
            &json!({
                "type": "welcome", "self_id": id, "role": req.role.as_str(),
                "state": if state == State::Joined { "joined" } else { "waiting" },
                "room": {"code": req.code, "name": req.room_name},
            }),
        );
        room.participants.insert(id.clone(), p);
        if state == State::Joined {
            send_space(room, &id);
            sync(room);
        }
        if req.role == Role::Host || state == State::Waiting {
            broadcast_lobby(room);
        }
        (id, rx)
    }

    /// Leaves (disconnection). Idempotent.
    pub fn leave(&self, code: &str, id: &str) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        if let Some(p) = room.participants.remove(id) {
            match p.state {
                State::Joined => {
                    peer_left(room, id, &p.space);
                    sync(room);
                }
                State::Waiting => broadcast_lobby(room),
            }
        }
        if room.participants.is_empty() {
            rooms.remove(code);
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

    /// Processes a client message. `target_exists` was already checked against the DB for `Move`.
    pub fn handle(&self, code: &str, from: &str, msg: ClientMsg, target_exists: bool) {
        let mut rooms = self.rooms.lock().expect("healthy mutex");
        let Some(room) = rooms.get_mut(code) else { return };
        let Some(me) = room.participants.get(from) else { return };
        let (my_role, my_state) = (me.role, me.state);
        let is_host = my_role == Role::Host;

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
                let msg = json!({"type": "chat", "from": from, "name": me.name, "text": text, "at": util::now()});
                for p in joined(room).filter(|p| p.space == me.space) {
                    send(p, &msg);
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
            _ if !is_host => {
                send(&room.participants[from], &json!({"type": "error", "message": "Only a host can do that"}));
            }
            ClientMsg::Admit { id } => {
                admit(room, &id);
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::AdmitAll {} => {
                let waiting: Vec<String> =
                    room.participants.iter().filter(|(_, p)| p.state == State::Waiting).map(|(id, _)| id.clone()).collect();
                for id in waiting {
                    admit(room, &id);
                }
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::Deny { id } => {
                if let Some(p) = room.participants.get(&id).filter(|p| p.state == State::Waiting) {
                    send(p, &json!({"type": "denied", "reason": "The host didn't let you in"}));
                    // Removing it drops its channel and its WebSocket closes.
                    room.participants.remove(&id);
                    broadcast_lobby(room);
                }
            }
            ClientMsg::Kick { id } => {
                if id == from {
                    return;
                }
                if let Some(p) = room.participants.remove(&id) {
                    send(&p, &json!({"type": "kicked"}));
                    peer_left(room, &id, &p.space);
                    sync(room);
                    broadcast_lobby(room);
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
                    set_space(room, &target, Some(bid.clone()));
                    set_space(room, from, Some(bid));
                }
                sync(room);
            }
            ClientMsg::RenameBreakout { id, name } => {
                let name = util::truncate_chars(name.trim(), MAX_NAME);
                if let Some(b) = room.breakouts.iter_mut().find(|b| b.id == id).filter(|_| !name.is_empty()) {
                    b.name = name;
                    sync(room);
                }
            }
            ClientMsg::CloseBreakout { id } => {
                let Some(pos) = room.breakouts.iter().position(|b| b.id == id) else { return };
                room.breakouts.remove(pos);
                let inside: Vec<String> =
                    room.participants.iter().filter(|(_, p)| p.space.as_deref() == Some(&id)).map(|(k, _)| k.clone()).collect();
                for pid in inside {
                    set_space(room, &pid, None);
                }
                sync(room);
            }
            ClientMsg::CloseAllBreakouts {} => {
                room.breakouts.clear();
                let inside: Vec<String> = room.participants.iter().filter(|(_, p)| p.space.is_some()).map(|(k, _)| k.clone()).collect();
                for pid in inside {
                    set_space(room, &pid, None);
                }
                sync(room);
            }
            ClientMsg::Assign { id, breakout, with_me } => {
                if !valid_space(room, &breakout) {
                    return error(room, from, "That breakout room no longer exists");
                }
                if !is_joined(room, &id) {
                    return error(room, from, "That person is no longer in the call");
                }
                set_space(room, &id, breakout.clone());
                if with_me && id != from {
                    set_space(room, from, breakout);
                }
                sync(room);
            }
            ClientMsg::Go { breakout } => {
                if !valid_space(room, &breakout) {
                    return error(room, from, "That breakout room no longer exists");
                }
                set_space(room, from, breakout);
                sync(room);
            }
            ClientMsg::Announce { text } => {
                let text = util::truncate_chars(text.trim(), MAX_CHAT);
                if text.is_empty() {
                    return;
                }
                let msg = json!({"type": "announce", "from": from, "name": room.participants[from].name, "text": text, "at": util::now()});
                for p in joined(room) {
                    send(p, &msg);
                }
            }
        }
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

/// Moves an admitted participant to another space. Does nothing if it was already there. Doesn't call `sync`.
fn set_space(room: &mut Room, id: &str, space: Option<String>) {
    let Some(p) = room.participants.get_mut(id).filter(|p| p.state == State::Joined) else { return };
    if p.space == space {
        return;
    }
    let old = std::mem::replace(&mut p.space, space);
    peer_left(room, id, &old);
    send_space(room, id);
}

fn joined(room: &Room) -> impl Iterator<Item = &Participant> {
    room.participants.values().filter(|p| p.state == State::Joined)
}

fn admit(room: &mut Room, id: &str) {
    if let Some(p) = room.participants.get_mut(id).filter(|p| p.state == State::Waiting) {
        p.state = State::Joined;
        send(p, &json!({"type": "admitted"}));
    }
}

/// Sends each admitted participant the list of their own space (for the WebRTC mesh) and the hosts the full
/// breakout room map. Guests don't see who's in other breakout rooms (they may be other customers).
fn sync(room: &Room) {
    let entry = |id: &String, p: &Participant| json!({"id": id, "name": p.name, "role": p.role.as_str(), "mic": p.mic, "cam": p.cam, "screen": p.screen, "breakout": p.space});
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
        let signed_in = p.role == Role::Host;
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
    for p in room.participants.values().filter(|p| p.role == Role::Host) {
        send(p, &msg);
    }
}

/// Room code in `abc-defg-hij` format.
pub fn new_room_code() -> String {
    const L: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    let part = |n: usize| (0..n).map(|_| L[rand::random_range(0..L.len())] as char).collect::<String>();
    format!("{}-{}-{}", part(3), part(4), part(3))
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
        JoinRequest { code, room_name: "Ventas", name, role, lobby_enabled: true, transferred: false, avatar_url: None }
    }

    #[test]
    fn lobby_admit_signal_and_move() {
        let hub = MeetHub::default();
        let (host, mut hrx) = hub.join(req("aaa-bbbb-ccc", "Vendedora", Role::Host));
        assert_eq!(next(&mut hrx)["state"], "joined");
        drain(&mut hrx);

        // The customer waits; the host sees them in the waiting room.
        let (guest, mut grx) = hub.join(req("aaa-bbbb-ccc", "Cliente", Role::Guest));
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
        let open = |name: &'static str, role| JoinRequest {
            code: c,
            room_name: "Ventas",
            name,
            role,
            lobby_enabled: false,
            transferred: false,
            avatar_url: None,
        };
        let (ana, mut arx) = hub.join(open("Ana", Role::Host));
        let (luis, mut lrx) = hub.join(open("Luis", Role::Host));
        let (c1, mut c1rx) = hub.join(open("Cliente1", Role::Guest));
        let (c2, mut c2rx) = hub.join(open("Cliente2", Role::Guest));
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
        let (host, _hrx) = hub.join(req("a", "H", Role::Host));
        let (guest, mut grx) = hub.join(req("a", "  \u{7}  ", Role::Guest));
        hub.handle("a", &host, ClientMsg::Deny { id: guest }, false);
        let msgs = drain(&mut grx);
        assert_eq!(msgs.last().unwrap()["type"], "denied");
        assert_eq!(hub.counts("a"), (1, 0));
        assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME);
        assert_eq!(new_room_code().len(), 12);
    }
}
