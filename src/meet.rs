//! Reuniones: estado en vivo de cada sala (en memoria), sala de espera y derivación entre salas.
//!
//! El servidor solo hace de señalización: los participantes admitidos intercambian SDP/ICE y el audio y
//! vídeo van directos entre navegadores (malla WebRTC). Nadie en la sala de espera recibe ni envía
//! señalización: no puede ver ni oír nada hasta que un anfitrión le admite.
//!
//! Subsalas: dentro de una misma llamada los anfitriones crean subsalas y reparten a la gente.
//! Cada persona está en la sala principal o en una subsala ("espacio"); audio, vídeo y chat solo se
//! comparten dentro del mismo espacio. Los anfitriones ven a todos en todas las subsalas.

use crate::util;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Mutex,
};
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
    /// None = sala principal.
    space: Option<String>,
    /// Foto de perfil (solo usuarios con cuenta). Solo se manda a quienes tienen sesión (anfitriones).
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

/// Mensajes que acepta el servidor.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Signal { to: String, data: Value },
    Chat { text: String },
    Media { mic: bool, cam: bool, screen: bool },
    Admit { id: String },
    AdmitAll {},
    Deny { id: String },
    Move { id: String, code: String },
    Kick { id: String },
    /// Crea una subsala. Con `take`, el anfitrión se lleva a esa persona a la subsala nueva.
    CreateBreakout { name: String, #[serde(default)] take: Option<String> },
    RenameBreakout { id: String, name: String },
    /// Cierra una subsala: quienes estaban dentro vuelven a la principal.
    CloseBreakout { id: String },
    /// Cierra todas las subsalas y reúne a todos en la principal.
    CloseAllBreakouts {},
    /// Pone a una persona en una subsala (`breakout: null` = principal). Con `with_me`, el anfitrión va también.
    Assign { id: String, breakout: Option<String>, #[serde(default)] with_me: bool },
    /// El anfitrión se cambia de espacio él solo.
    Go { breakout: Option<String> },
    /// Aviso de un anfitrión a todas las subsalas.
    Announce { text: String },
}

pub struct JoinRequest<'a> {
    pub code: &'a str,
    pub room_name: &'a str,
    pub name: &'a str,
    pub role: Role,
    pub lobby_enabled: bool,
    /// Viene derivado desde otra sala con un token válido: entra sin esperar.
    pub transferred: bool,
    /// Foto de perfil del usuario con sesión (`None` para invitados).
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
    /// Alta en la sala. Devuelve el id del participante y el canal por el que le llegarán mensajes.
    pub fn join(&self, req: JoinRequest<'_>) -> (String, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = util::new_id("p");
        let state = if req.role == Role::Host || req.transferred || !req.lobby_enabled { State::Joined } else { State::Waiting };
        let mut rooms = self.rooms.lock().expect("mutex sano");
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

    /// Baja (desconexión). Idempotente.
    pub fn leave(&self, code: &str, id: &str) {
        let mut rooms = self.rooms.lock().expect("mutex sano");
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

    /// (en la sala, esperando)
    pub fn counts(&self, code: &str) -> (usize, usize) {
        let rooms = self.rooms.lock().expect("mutex sano");
        rooms
            .get(code)
            .map(|r| {
                let live = r.participants.values().filter(|p| p.state == State::Joined).count();
                (live, r.participants.len() - live)
            })
            .unwrap_or((0, 0))
    }

    /// Un token de un solo uso para entrar directamente en `target`.
    pub fn create_transfer(&self, target: &str) -> String {
        let bytes: [u8; 16] = rand::random();
        let token = hex::encode(bytes);
        let mut t = self.transfers.lock().expect("mutex sano");
        let now = util::now();
        t.retain(|_, v| v.expires_at > now);
        t.insert(token.clone(), Transfer { code: target.to_string(), expires_at: now + TRANSFER_TTL_SECS });
        token
    }

    pub fn take_transfer(&self, token: &str, code: &str) -> bool {
        let mut t = self.transfers.lock().expect("mutex sano");
        match t.remove(token) {
            Some(tr) if tr.code == code && tr.expires_at > util::now() => true,
            Some(tr) => {
                // Token de otra sala: se devuelve, no se gasta.
                t.insert(token.to_string(), tr);
                false
            }
            None => false,
        }
    }

    /// Procesa un mensaje del cliente. `target_exists` ya se comprobó contra la BD para `Move`.
    pub fn handle(&self, code: &str, from: &str, msg: ClientMsg, target_exists: bool) {
        let mut rooms = self.rooms.lock().expect("mutex sano");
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
                send(&room.participants[from], &json!({"type": "error", "message": "Solo un anfitrión puede hacer eso"}));
            }
            ClientMsg::Admit { id } => {
                admit(room, &id);
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::AdmitAll {} => {
                let waiting: Vec<String> = room.participants.iter().filter(|(_, p)| p.state == State::Waiting).map(|(id, _)| id.clone()).collect();
                for id in waiting {
                    admit(room, &id);
                }
                sync(room);
                broadcast_lobby(room);
            }
            ClientMsg::Deny { id } => {
                if let Some(p) = room.participants.get(&id).filter(|p| p.state == State::Waiting) {
                    send(p, &json!({"type": "denied", "reason": "El anfitrión no te ha dado acceso"}));
                    // Al quitarlo se suelta su canal y su WebSocket se cierra.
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
                    send(&room.participants[from], &json!({"type": "error", "message": "Esa sala no existe"}));
                    return;
                }
                if id == from {
                    return;
                }
                let Some(p) = room.participants.remove(&id) else { return };
                drop(rooms); // el token se crea con otro candado; no anidarlos
                let token = self.create_transfer(&target);
                send(&p, &json!({"type": "moved", "code": target, "token": token}));
                let mut rooms = self.rooms.lock().expect("mutex sano");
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
                    return error(room, from, "Has llegado al máximo de subsalas");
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
                let inside: Vec<String> = room.participants.iter().filter(|(_, p)| p.space.as_deref() == Some(&id)).map(|(k, _)| k.clone()).collect();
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
                    return error(room, from, "Esa subsala ya no existe");
                }
                if !is_joined(room, &id) {
                    return error(room, from, "Esa persona ya no está en la llamada");
                }
                set_space(room, &id, breakout.clone());
                if with_me && id != from {
                    set_space(room, from, breakout);
                }
                sync(room);
            }
            ClientMsg::Go { breakout } => {
                if !valid_space(room, &breakout) {
                    return error(room, from, "Esa subsala ya no existe");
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

/// Avisa a los del espacio `space` de que `id` se fue.
fn peer_left(room: &Room, id: &str, space: &Option<String>) {
    for other in joined(room).filter(|p| &p.space == space) {
        send(other, &json!({"type": "peer_left", "id": id}));
    }
}

/// Le dice a `id` en qué espacio está ahora. El cliente cierra sus conexiones y ofrece a los nuevos.
fn send_space(room: &Room, id: &str) {
    if let Some(p) = room.participants.get(id) {
        send(p, &json!({"type": "space", "breakout": p.space, "name": space_name(room, &p.space)}));
    }
}

/// Cambia de espacio a un participante admitido. No hace nada si ya estaba ahí. No llama a `sync`.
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

/// Envía a cada admitido la lista de su propio espacio (para la malla WebRTC) y a los anfitriones el mapa
/// completo de subsalas. Los invitados no ven a quién hay en otras subsalas (pueden ser otros clientes).
fn sync(room: &Room) {
    let entry = |id: &String, p: &Participant| {
        json!({"id": id, "name": p.name, "role": p.role.as_str(), "mic": p.mic, "cam": p.cam, "screen": p.screen, "breakout": p.space})
    };
    // Las fotos de perfil solo las ven quienes tienen sesión (los invitados ven iniciales).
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
        let mine: Vec<Value> =
            people.iter().filter(|(_, o)| o.space == p.space).map(|(id, o)| if signed_in { with_avatar(id, o) } else { entry(id, o) }).collect();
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

/// Código de sala con formato `abc-defg-hij`.
pub fn new_room_code() -> String {
    const L: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    let part = |n: usize| (0..n).map(|_| L[rand::random_range(0..L.len())] as char).collect::<String>();
    format!("{}-{}-{}", part(3), part(4), part(3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(rx: &mut mpsc::UnboundedReceiver<String>) -> Value {
        serde_json::from_str(&rx.try_recv().expect("hay mensaje")).unwrap()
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

        // El cliente espera; el anfitrión lo ve en la sala de espera.
        let (guest, mut grx) = hub.join(req("aaa-bbbb-ccc", "Cliente", Role::Guest));
        assert_eq!(next(&mut grx)["state"], "waiting");
        let lobby = drain(&mut hrx).into_iter().find(|m| m["type"] == "lobby").unwrap();
        assert_eq!(lobby["waiting"][0]["name"], "Cliente");
        assert_eq!(hub.counts("aaa-bbbb-ccc"), (1, 1));

        // Mientras espera no puede señalizar a nadie.
        hub.handle("aaa-bbbb-ccc", &guest, ClientMsg::Signal { to: host.clone(), data: json!({"sdp": "x"}) }, false);
        assert!(drain(&mut hrx).is_empty());
        // Ni admitirse a sí mismo.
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

        // Derivar al cliente a otra sala: recibe token y entra directo.
        hub.handle("aaa-bbbb-ccc", &host, ClientMsg::Move { id: guest.clone(), code: "zzz-yyyy-xxx".into() }, true);
        let moved = drain(&mut grx).into_iter().find(|m| m["type"] == "moved").unwrap();
        assert_eq!(moved["code"], "zzz-yyyy-xxx");
        assert!(grx.try_recv().is_err(), "canal cerrado tras derivar");
        assert!(drain(&mut hrx).iter().any(|m| m["type"] == "peer_left"));
        let token = moved["token"].as_str().unwrap();
        assert!(!hub.take_transfer(token, "otra-sala-xxx"), "no vale para otra sala");
        assert!(hub.take_transfer(token, "zzz-yyyy-xxx"));
        assert!(!hub.take_transfer(token, "zzz-yyyy-xxx"), "un solo uso");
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
        let open = |name: &'static str, role| JoinRequest { code: c, room_name: "Ventas", name, role, lobby_enabled: false, transferred: false, avatar_url: None };
        let (ana, mut arx) = hub.join(open("Ana", Role::Host));
        let (luis, mut lrx) = hub.join(open("Luis", Role::Host));
        let (c1, mut c1rx) = hub.join(open("Cliente1", Role::Guest));
        let (c2, mut c2rx) = hub.join(open("Cliente2", Role::Guest));
        for rx in [&mut arx, &mut lrx, &mut c1rx, &mut c2rx] {
            drain(rx);
        }

        // Ana se lleva a Cliente1 a una subsala nueva.
        hub.handle(c, &ana, ClientMsg::CreateBreakout { name: "Cierre con Cliente1".into(), take: Some(c1.clone()) }, false);
        let a = drain(&mut arx);
        assert_eq!(last_of(&a, "space")["name"], "Cierre con Cliente1");
        assert_eq!(names(&last_of(&a, "participants")), ["Ana", "Cliente1"]);
        let map = last_of(&a, "breakouts");
        let bid = map["breakouts"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(map["roster"].as_array().unwrap().len(), 4);
        let g1 = drain(&mut c1rx);
        assert_eq!(names(&last_of(&g1, "participants")), ["Ana", "Cliente1"]);
        assert!(last_of(&g1, "breakouts").is_null(), "un invitado no ve el mapa de subsalas");
        let l = drain(&mut lrx);
        assert_eq!(names(&last_of(&l, "participants")), ["Cliente2", "Luis"]);
        assert!(l.iter().filter(|m| m["type"] == "peer_left").count() == 2);
        drain(&mut c2rx);

        // Aislamiento: ni señalización ni chat cruzan de subsala.
        hub.handle(c, &c2, ClientMsg::Signal { to: c1.clone(), data: json!({}) }, false);
        hub.handle(c, &c2, ClientMsg::Chat { text: "hola".into() }, false);
        assert!(drain(&mut c1rx).is_empty());
        assert_eq!(drain(&mut lrx).len(), 1, "el chat sí llega a su propio espacio");
        // Un invitado no puede moverse ni crear subsalas.
        hub.handle(c, &c2, ClientMsg::Go { breakout: Some(bid.clone()) }, false);
        assert_eq!(last_of(&drain(&mut c2rx), "error")["message"], "Solo un anfitrión puede hacer eso");

        // Luis manda a Cliente2 a la misma subsala; el aviso llega a todos.
        hub.handle(c, &luis, ClientMsg::Assign { id: c2.clone(), breakout: Some(bid.clone()), with_me: false }, false);
        assert_eq!(names(&last_of(&drain(&mut arx), "participants")), ["Ana", "Cliente1", "Cliente2"]);
        hub.handle(c, &luis, ClientMsg::Announce { text: "5 minutos".into() }, false);
        assert_eq!(last_of(&drain(&mut c1rx), "announce")["text"], "5 minutos");
        hub.handle(c, &luis, ClientMsg::Assign { id: c2.clone(), breakout: Some("b_no".into()), with_me: false }, false);
        assert_eq!(last_of(&drain(&mut lrx), "error")["message"], "Esa subsala ya no existe");

        // Cerrar todas: todos vuelven a la principal.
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
