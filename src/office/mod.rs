//! Capa común de los editores de RustMail (Documentos, Hojas de cálculo, Presentaciones): colaboración en
//! tiempo real con Yjs, comentarios, versiones y conversión. Ver `docs/office-internals.md`.
//!
//! - El contenido de cada documento es un documento nativo de Drive (`Kind::Doc|Sheet|Slides`) cuyo JSON
//!   es una «instantánea» ([`Snapshot`]): el estado Yjs completo en base64 más un texto de vista previa.
//! - Mientras alguien lo tiene abierto, el servidor mantiene en memoria un `yrs::Doc` por documento
//!   ([`Room`]), aplica y reenvía los cambios (protocolo y-sync, ver [`sync`]) y los apunta en el diario
//!   `office_updates`. Cada poco (y al cerrarse la última conexión) compacta: escribe una versión nueva en
//!   Drive con `write_document` y vacía el diario. Así el historial de versiones de Drive funciona.
//! - Restaurar una versión cambia la «época» del documento: los clientes conectados descartan su copia y
//!   vuelven a sincronizar (los cambios de una época anterior nunca se mezclan con la restaurada).
//! - Permisos: los de Drive. Lector = ver y presencia; Comentarista = además comentar; Editor = cambiar.

pub mod comments;
pub mod docmd;
pub mod http;
pub mod sync;

use crate::{
    db::Db,
    drive::{Drive, DriveError, DResult, Item, Kind, Role},
    users::User,
    util,
};
use base64::Engine;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use tokio::sync::broadcast;
use yrs::{updates::decoder::Decode, updates::encoder::Encode, Doc, OffsetKind, Options, ReadTxn, StateVector, Transact, Update};

/// Formato de la instantánea guardada en Drive.
pub const SNAPSHOT_FORMAT: &str = "rustmail.office/1";
/// Formato de las instantáneas guardadas antes de llamarse RustMail: se siguen leyendo.
pub const LEGACY_SNAPSHOT_FORMAT: &str = "orbita.office/1";
/// Sin cambios durante este tiempo, se compacta en una versión de Drive.
pub const SAVE_IDLE: Duration = Duration::from_secs(8);
/// Con cambios continuos, se compacta al menos con esta frecuencia.
pub const SAVE_MAX: Duration = Duration::from_secs(90);
/// Longitud máxima del texto de vista previa guardado en la instantánea.
pub const PREVIEW_CHARS: usize = 1200;
/// Tamaño máximo de un mensaje del WebSocket.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// `yrs::Doc` con las posiciones de texto en UTF-16 (como en JavaScript).
pub fn new_doc() -> Doc {
    Doc::with_options(Options { offset_kind: OffsetKind::Utf16, ..Options::default() })
}

/// Estado Yjs completo como actualización v1.
pub fn encode_state(doc: &Doc) -> Vec<u8> {
    doc.transact().encode_state_as_update_v1(&StateVector::default())
}

/// Aplica una actualización v1 (valida que se pueda decodificar).
pub fn apply_update(doc: &Doc, update: &[u8]) -> anyhow::Result<()> {
    let u = Update::decode_v1(update).map_err(|e| anyhow::anyhow!("actualización Yjs no válida: {e}"))?;
    doc.transact_mut().apply_update(u).map_err(|e| anyhow::anyhow!("actualización Yjs no aplicable: {e}"))?;
    Ok(())
}

pub fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()
}

/// Instantánea de un documento tal como se guarda en Drive.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub epoch: String,
    pub update: Vec<u8>,
    pub text: String,
}

impl Snapshot {
    pub fn to_json(&self, kind: Kind) -> Value {
        json!({
            "format": SNAPSHOT_FORMAT,
            "kind": kind.as_str(),
            "epoch": self.epoch,
            "ydoc": b64(&self.update),
            "text": self.text,
        })
    }

    /// `None` si el JSON no es una instantánea de RustMail (p. ej. un documento creado a mano con otro formato).
    pub fn from_json(v: &Value) -> Option<Snapshot> {
        if !matches!(v["format"].as_str(), Some(SNAPSHOT_FORMAT | LEGACY_SNAPSHOT_FORMAT)) {
            return None;
        }
        Some(Snapshot {
            epoch: v["epoch"].as_str().unwrap_or_default().to_string(),
            update: unb64(v["ydoc"].as_str().unwrap_or_default())?,
            text: v["text"].as_str().unwrap_or_default().to_string(),
        })
    }
}

/// Texto de vista previa: para documentos se calcula en el servidor; para el resto lo envía el editor.
fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

pub fn path_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Doc => "docs",
        Kind::Sheet => "sheets",
        Kind::Slides => "slides",
        _ => "drive",
    }
}

async fn load_user(db: &Db, id: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = ? AND disabled = 0").bind(id).fetch_optional(db).await?)
}

// ---------- Salas ----------

/// Mensaje para todas las conexiones de una sala (salvo la de origen).
#[derive(Clone, Debug)]
pub struct Broadcast {
    pub from: u64,
    pub data: Arc<Vec<u8>>,
    /// Tras enviarlo, cerrar la conexión (cambio de época).
    pub close: bool,
}

struct Conn {
    user: User,
    role: Role,
    clients: HashSet<u64>,
}

struct State {
    doc: Doc,
    epoch: String,
    /// Versión de Drive de la que parte la instantánea en memoria.
    version: i64,
    kind: Kind,
    /// Contador de cambios y el último ya guardado en Drive.
    seq: u64,
    saved_seq: u64,
    first_dirty: Option<i64>,
    last_change: i64,
    last_editor: Option<User>,
    preview: Option<String>,
    conns: HashMap<u64, Conn>,
    /// Presencia: cliente Yjs → (reloj, estado JSON, conexión).
    awareness: HashMap<u64, (u64, String, u64)>,
    closed: bool,
    retry_after: i64,
}

/// Documento abierto en memoria.
pub struct Room {
    pub item_id: String,
    drive: Drive,
    state: Mutex<State>,
    pub(crate) tx: broadcast::Sender<Broadcast>,
    save_lock: tokio::sync::Mutex<()>,
}

/// Qué ve una conexión al entrar.
pub struct Welcome {
    pub conn: u64,
    pub epoch: String,
    pub version: i64,
    pub state_vector: Vec<u8>,
    pub awareness: Vec<u8>,
}

impl Room {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn epoch(&self) -> String {
        self.lock().epoch.clone()
    }

    pub fn version(&self) -> i64 {
        self.lock().version
    }

    pub fn kind(&self) -> Kind {
        self.lock().kind
    }

    pub fn dirty(&self) -> bool {
        let s = self.lock();
        s.seq != s.saved_seq
    }

    /// Lee el documento en memoria (sin cambiarlo).
    pub fn with_doc<R>(&self, f: impl FnOnce(&Doc) -> R) -> R {
        f(&self.lock().doc)
    }

    /// Respuesta al paso 1 de un cliente: lo que le falta.
    pub fn diff_for(&self, state_vector: &[u8]) -> anyhow::Result<Vec<u8>> {
        let sv = StateVector::decode_v1(state_vector).map_err(|e| anyhow::anyhow!("vector de estado no válido: {e}"))?;
        Ok(self.lock().doc.transact().encode_state_as_update_v1(&sv))
    }

    pub fn role_of_conn(&self, conn: u64) -> Option<Role> {
        self.lock().conns.get(&conn).map(|c| c.role)
    }

    pub fn set_role(&self, conn: u64, role: Role) {
        if let Some(c) = self.lock().conns.get_mut(&conn) {
            c.role = role;
        }
    }

    fn send(&self, from: u64, data: Vec<u8>, close: bool) {
        let _ = self.tx.send(Broadcast { from, data: Arc::new(data), close });
    }

    /// Mensaje de control para todos (`{"t": ...}`).
    pub fn notify(&self, msg: &Value) {
        self.send(0, sync::control(msg), false);
    }

    /// Aplica un cambio de un editor: memoria, reenvío a los demás y diario. Devuelve tras guardarlo en el diario.
    pub async fn apply(&self, from: u64, user: &User, update: &[u8]) -> anyhow::Result<()> {
        {
            let s = self.lock();
            if s.closed {
                anyhow::bail!("la sala está cerrada");
            }
            apply_update(&s.doc, update)?;
        }
        self.record(from, user, update).await
    }

    /// Presencia de una conexión: se fuerza el nombre y correo reales del usuario y no se aceptan clientes ajenos.
    pub fn awareness(&self, conn: u64, user: &User, data: &[u8]) -> anyhow::Result<()> {
        let entries = sync::decode_awareness(data)?;
        let mut out = Vec::new();
        {
            let mut s = self.lock();
            for mut e in entries {
                if let Some((_, _, owner)) = s.awareness.get(&e.client_id) {
                    if *owner != conn {
                        continue;
                    }
                }
                if e.state != "null" {
                    let mut v: Value = serde_json::from_str(&e.state).unwrap_or_else(|_| json!({}));
                    if !v.is_object() {
                        v = json!({});
                    }
                    let color = v["user"]["color"].as_str().filter(|c| c.len() <= 32).map(str::to_string);
                    v["user"] = json!({"id": user.id, "name": if user.name.is_empty() { &user.email } else { &user.name }, "email": user.email, "color": color});
                    e.state = v.to_string();
                    if e.state.len() > 64 * 1024 {
                        continue;
                    }
                    s.awareness.insert(e.client_id, (e.clock, e.state.clone(), conn));
                    if let Some(c) = s.conns.get_mut(&conn) {
                        c.clients.insert(e.client_id);
                    }
                } else {
                    s.awareness.remove(&e.client_id);
                }
                out.push(e);
            }
        }
        if !out.is_empty() {
            self.send(conn, sync::awareness(&sync::encode_awareness(&out)), false);
        }
        Ok(())
    }

    /// Todas las presencias actuales (para quien entra o lo pide).
    pub fn awareness_all(&self) -> Option<Vec<u8>> {
        let s = self.lock();
        if s.awareness.is_empty() {
            return None;
        }
        let entries: Vec<sync::AwarenessEntry> =
            s.awareness.iter().map(|(id, (clock, state, _))| sync::AwarenessEntry { client_id: *id, clock: *clock, state: state.clone() }).collect();
        Some(sync::encode_awareness(&entries))
    }

    pub fn set_preview(&self, text: &str) {
        self.lock().preview = Some(clip(text, PREVIEW_CHARS));
    }

    /// Personas conectadas (para la API).
    pub fn present(&self) -> Vec<Value> {
        let s = self.lock();
        let mut seen = HashSet::new();
        s.conns.values().filter(|c| seen.insert(c.user.id.clone())).map(|c| json!({"id": c.user.id, "name": c.user.name, "email": c.user.email})).collect()
    }

    fn should_save(&self, now: i64) -> bool {
        let s = self.lock();
        s.seq != s.saved_seq
            && now >= s.retry_after
            && (now - s.last_change >= SAVE_IDLE.as_secs() as i64 || s.first_dirty.is_some_and(|f| now - f >= SAVE_MAX.as_secs() as i64))
    }

    /// Compacta: escribe una versión nueva en Drive con el estado actual y vacía el diario.
    /// Devuelve la versión escrita (o `None` si no había cambios).
    pub async fn save(&self) -> DResult<Option<i64>> {
        let _g = self.save_lock.lock().await;
        for attempt in 0..3 {
            let max_id: Option<i64> = sqlx::query_scalar("SELECT MAX(id) FROM office_updates WHERE item_id = ?").bind(&self.item_id).fetch_one(&self.drive.db).await?;
            let (json, seq, version, editor, kind, epoch) = {
                let s = self.lock();
                if s.seq == s.saved_seq {
                    return Ok(None);
                }
                let text = match s.kind {
                    Kind::Doc => clip(&docmd::to_text(&s.doc), PREVIEW_CHARS),
                    _ => s.preview.clone().unwrap_or_default(),
                };
                let snap = Snapshot { epoch: s.epoch.clone(), update: encode_state(&s.doc), text };
                (snap.to_json(s.kind), s.seq, s.version, s.last_editor.clone(), s.kind, s.epoch.clone())
            };
            let owner_id: String = sqlx::query_scalar("SELECT owner_user_id FROM drive_items WHERE id = ?")
                .bind(&self.item_id)
                .fetch_optional(&self.drive.db)
                .await?
                .ok_or(DriveError::NotFound)?;
            // Escribe quien hizo el último cambio (queda como autor de la versión); si ya no puede, el propietario.
            let writer = match editor {
                Some(u) if self.drive.can(&u, &self.item_id, Role::Editor).await? => u,
                _ => load_user(&self.drive.db, &owner_id).await?.ok_or(DriveError::NotFound)?,
            };
            match self.drive.write_document(&writer, &self.item_id, &json, Some(version)).await {
                Ok(item) => {
                    {
                        let mut s = self.lock();
                        s.version = item.version;
                        s.saved_seq = s.saved_seq.max(seq);
                        s.first_dirty = if s.seq == s.saved_seq { None } else { Some(util::now()) };
                    }
                    if let Some(max) = max_id {
                        sqlx::query("DELETE FROM office_updates WHERE item_id = ? AND id <= ?").bind(&self.item_id).bind(max).execute(&self.drive.db).await?;
                    }
                    self.notify(&json!({"t": "version", "version": item.version, "at": item.updated_at}));
                    return Ok(Some(item.version));
                }
                Err(DriveError::Conflict(_)) if attempt < 2 => {
                    // Alguien escribió en Drive a la vez (otra sala que se cerraba, o la API): se fusiona y se reintenta.
                    let owner = load_user(&self.drive.db, &owner_id).await?.ok_or(DriveError::NotFound)?;
                    let latest = self.drive.read_document(&owner, &self.item_id).await?;
                    match Snapshot::from_json(&latest.content) {
                        Some(snap) if snap.epoch == epoch => {
                            let mut s = self.lock();
                            apply_update(&s.doc, &snap.update).map_err(DriveError::Internal)?;
                            s.version = latest.item.version;
                        }
                        other => {
                            // Contenido de otra época (restaurado o escrito por fuera): manda lo de Drive.
                            let snap = other.unwrap_or_else(|| Snapshot { epoch: util::new_id("ep"), update: vec![], text: String::new() });
                            self.reset(snap, latest.item.version, kind);
                            return Ok(None);
                        }
                    }
                }
                Err(e) => {
                    let mut s = self.lock();
                    s.retry_after = util::now() + 30;
                    return Err(e);
                }
            }
        }
        Ok(None)
    }

    /// Sustituye el documento en memoria (nueva época) y echa a todos para que vuelvan a sincronizar.
    fn reset(&self, snap: Snapshot, version: i64, kind: Kind) {
        let doc = new_doc();
        if !snap.update.is_empty() {
            if let Err(e) = apply_update(&doc, &snap.update) {
                tracing::warn!(error = %e, item = %self.item_id, "instantánea dañada");
            }
        }
        {
            let mut s = self.lock();
            s.doc = doc;
            s.epoch = snap.epoch.clone();
            s.version = version;
            s.kind = kind;
            s.saved_seq = s.seq;
            s.first_dirty = None;
            s.awareness.clear();
        }
        self.send(0, sync::control(&json!({"t": "reset", "epoch": snap.epoch, "version": version})), true);
    }
}

// ---------- Hub ----------

/// Todas las salas abiertas del servidor (en `AppState::office`).
#[derive(Default)]
pub struct Hub {
    rooms: tokio::sync::Mutex<HashMap<String, Arc<Room>>>,
    next_conn: AtomicU64,
}

async fn load_snapshot(drive: &Drive, user: &User, item_id: &str) -> DResult<(Item, Doc, String, Option<String>)> {
    let d = drive.read_document(user, item_id).await?;
    let doc = new_doc();
    let (epoch, preview) = match Snapshot::from_json(&d.content) {
        Some(s) => {
            if !s.update.is_empty() {
                apply_update(&doc, &s.update).map_err(DriveError::Internal)?;
            }
            (if s.epoch.is_empty() { util::new_id("ep") } else { s.epoch }, Some(s.text))
        }
        None => (util::new_id("ep"), None),
    };
    // Cambios del diario aún sin compactar (p. ej. tras un reinicio).
    let rows: Vec<Vec<u8>> = sqlx::query_scalar("SELECT data FROM office_updates WHERE item_id = ? AND epoch = ? ORDER BY id").bind(item_id).bind(&epoch).fetch_all(&drive.db).await?;
    for r in &rows {
        if let Err(e) = apply_update(&doc, r) {
            tracing::warn!(error = %e, item = item_id, "cambio del diario no aplicable");
        }
    }
    Ok((d.item, doc, epoch, preview))
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sala abierta (si la hay), sin cargarla.
    pub async fn get(&self, item_id: &str) -> Option<Arc<Room>> {
        self.rooms.lock().await.get(item_id).cloned()
    }

    /// Abre (o reutiliza) la sala del documento. Quien llama debe haber comprobado al menos `Role::Viewer`.
    pub async fn room(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str) -> DResult<Arc<Room>> {
        let mut rooms = self.rooms.lock().await;
        if let Some(r) = rooms.get(item_id) {
            return Ok(r.clone());
        }
        let (item, doc, epoch, preview) = load_snapshot(drive, user, item_id).await?;
        let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM office_updates WHERE item_id = ? AND epoch = ?").bind(item_id).bind(&epoch).fetch_one(&drive.db).await?;
        let (tx, _) = broadcast::channel(1024);
        let now = util::now();
        let room = Arc::new(Room {
            item_id: item_id.to_string(),
            drive: drive.clone(),
            state: Mutex::new(State {
                doc,
                epoch,
                version: item.version,
                kind: item.kind(),
                seq: if pending > 0 { 1 } else { 0 },
                saved_seq: 0,
                first_dirty: (pending > 0).then_some(now),
                last_change: now,
                last_editor: None,
                preview,
                conns: HashMap::new(),
                awareness: HashMap::new(),
                closed: false,
                retry_after: 0,
            }),
            tx,
            save_lock: tokio::sync::Mutex::new(()),
        });
        rooms.insert(item_id.to_string(), room.clone());
        drop(rooms);
        // Autoguardado.
        let weak: Weak<Room> = Arc::downgrade(&room);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(room) = weak.upgrade() else { break };
                if room.lock().closed {
                    break;
                }
                if room.should_save(util::now()) {
                    if let Err(e) = room.save().await {
                        tracing::warn!(error = %e, item = %room.item_id, "no se pudo guardar el documento");
                    }
                }
            }
        });
        Ok(room)
    }

    /// Registra una conexión en la sala.
    pub fn join(&self, room: &Room, user: &User, role: Role) -> Welcome {
        let conn = self.next_conn.fetch_add(1, Ordering::Relaxed) + 1;
        let mut s = room.lock();
        s.conns.insert(conn, Conn { user: user.clone(), role, clients: HashSet::new() });
        let state_vector = s.doc.transact().state_vector().encode_v1();
        drop(s);
        Welcome { conn, epoch: room.epoch(), version: room.version(), state_vector, awareness: room.awareness_all().unwrap_or_default() }
    }

    /// Quita una conexión: borra su presencia y, si era la última, guarda y cierra la sala.
    pub async fn leave(self: &Arc<Self>, room: &Arc<Room>, conn: u64) {
        let gone: Vec<sync::AwarenessEntry> = {
            let mut s = room.lock();
            let clients = s.conns.remove(&conn).map(|c| c.clients).unwrap_or_default();
            clients
                .into_iter()
                .filter_map(|id| s.awareness.remove(&id).map(|(clock, _, _)| sync::AwarenessEntry { client_id: id, clock: clock + 1, state: "null".into() }))
                .collect()
        };
        if !gone.is_empty() {
            room.send(conn, sync::awareness(&sync::encode_awareness(&gone)), false);
        }
        let mut rooms = self.rooms.lock().await;
        let last = {
            let mut s = room.lock();
            if s.conns.is_empty() && !s.closed {
                s.closed = true;
                true
            } else {
                false
            }
        };
        if last {
            if rooms.get(&room.item_id).is_some_and(|r| Arc::ptr_eq(r, room)) {
                rooms.remove(&room.item_id);
            }
            drop(rooms);
            if let Err(e) = room.save().await {
                tracing::warn!(error = %e, item = %room.item_id, "no se pudo guardar el documento al cerrarlo");
            }
        }
    }

    /// Lee el documento (en memoria si está abierto; si no, de Drive + diario). Requiere ser lector.
    pub async fn read<R>(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, f: impl FnOnce(&Doc) -> R) -> DResult<(Item, R)> {
        let item = drive.access(user, item_id, Role::Viewer).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("No es un documento de RustMail".into()));
        }
        if let Some(room) = self.get(item_id).await {
            return Ok((item, room.with_doc(f)));
        }
        let (_, doc, _, _) = load_snapshot(drive, user, item_id).await?;
        Ok((item, f(&doc)))
    }

    /// Cambia el documento como `user` (editor): en vivo para quien lo tenga abierto, con diario y
    /// versión nueva en Drive. `f` recibe el `yrs::Doc` y hace sus transacciones; lo que cambie se reenvía.
    pub async fn edit<R>(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, f: impl FnOnce(&Doc) -> R) -> DResult<R> {
        let item = drive.access(user, item_id, Role::Editor).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("No es un documento de RustMail".into()));
        }
        if item.trashed_at.is_some() {
            return Err(DriveError::Invalid("Está en la papelera".into()));
        }
        let room = self.room(drive, user, item_id).await?;
        // Una conexión «virtual» mantiene la sala abierta mientras dura el cambio.
        let w = self.join(&room, user, Role::Editor);
        let res = async {
            let (out, update) = room.with_doc(|doc| {
                let before = doc.transact().state_vector();
                let out = f(doc);
                let update = doc.transact().encode_diff_v1(&before);
                (out, update)
            });
            // `with_doc` ya cambió la memoria: se registra como cambio (diario + reenvío) sin volver a aplicarlo.
            room.record(0, user, &update).await.map_err(DriveError::Internal)?;
            room.save().await?;
            Ok::<R, DriveError>(out)
        }
        .await;
        self.leave(&room, w.conn).await;
        res
    }

    /// Guarda ya los cambios pendientes del documento, si está abierto. Devuelve la versión de Drive.
    pub async fn flush(&self, item_id: &str) -> DResult<Option<i64>> {
        match self.get(item_id).await {
            Some(room) => room.save().await,
            None => Ok(None),
        }
    }

    /// Crea un documento nativo nuevo con un estado Yjs inicial opcional (actualización v1).
    pub async fn create(drive: &Drive, user: &User, parent: Option<&str>, kind: Kind, name: &str, initial: Option<&[u8]>, preview: Option<&str>) -> DResult<Item> {
        Self::create_with(drive, user, parent, kind, name, |doc| {
            if let Some(u) = initial {
                apply_update(doc, u)?;
            }
            Ok(())
        }, preview)
        .await
    }

    /// Como [`Hub::create`], pero el contenido inicial lo escribe `init` sobre un `yrs::Doc` vacío.
    pub async fn create_with(
        drive: &Drive,
        user: &User,
        parent: Option<&str>,
        kind: Kind,
        name: &str,
        init: impl FnOnce(&Doc) -> anyhow::Result<()>,
        preview: Option<&str>,
    ) -> DResult<Item> {
        if !kind.is_native() {
            return Err(DriveError::Invalid("Tipo de documento no válido (doc, sheet o slides)".into()));
        }
        let doc = new_doc();
        init(&doc).map_err(|e| DriveError::Invalid(e.to_string()))?;
        let text = match kind {
            Kind::Doc => docmd::to_text(&doc),
            _ => preview.unwrap_or_default().to_string(),
        };
        let snap = Snapshot { epoch: util::new_id("ep"), update: encode_state(&doc), text: clip(&text, PREVIEW_CHARS) };
        drive.create_document(user, parent, kind, name, &snap.to_json(kind)).await
    }

    /// Restaura una versión anterior: se guarda lo pendiente, se escribe el contenido viejo como versión
    /// nueva (época nueva) y quien lo tenga abierto recarga.
    pub async fn restore(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, version: i64) -> DResult<Item> {
        let item = drive.access(user, item_id, Role::Editor).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("No es un documento de RustMail".into()));
        }
        self.flush(item_id).await?;
        let meta = drive.content_meta(user, item_id, Some(version)).await?;
        let data = drive.read_all(&meta, crate::drive::content::MAX_DOCUMENT_BYTES).await?;
        let old: Value = serde_json::from_slice(&data).map_err(|e| DriveError::Internal(anyhow::anyhow!("versión dañada: {e}")))?;
        let mut snap = Snapshot::from_json(&old).unwrap_or(Snapshot { epoch: String::new(), update: vec![], text: String::new() });
        snap.epoch = util::new_id("ep");
        let kind = item.kind();
        let room = self.get(item_id).await;
        let _g = match &room {
            Some(r) => Some(r.save_lock.lock().await),
            None => None,
        };
        let current = drive.access(user, item_id, Role::Editor).await?.version;
        let written = drive.write_document(user, item_id, &snap.to_json(kind), Some(current)).await?;
        sqlx::query("DELETE FROM office_updates WHERE item_id = ?").bind(item_id).execute(&drive.db).await?;
        if let Some(r) = &room {
            r.reset(snap, written.version, kind);
        }
        Ok(written)
    }

    /// Avisa a quien tenga el documento abierto (p. ej. `{"t": "comments"}` tras cambiar comentarios).
    pub async fn notify(&self, item_id: &str, msg: &Value) {
        if let Some(r) = self.get(item_id).await {
            r.notify(msg);
        }
    }
}

impl Room {
    /// Registra un cambio ya aplicado en memoria (diario + reenvío).
    async fn record(&self, from: u64, user: &User, update: &[u8]) -> anyhow::Result<()> {
        if update.len() <= 2 {
            return Ok(());
        }
        let epoch = {
            let mut s = self.lock();
            s.seq += 1;
            let now = util::now();
            s.last_change = now;
            s.first_dirty.get_or_insert(now);
            s.last_editor = Some(user.clone());
            s.epoch.clone()
        };
        self.send(from, sync::update(update), false);
        sqlx::query("INSERT INTO office_updates (item_id, epoch, user_id, data, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(&self.item_id)
            .bind(&epoch)
            .bind(&user.id)
            .bind(update)
            .bind(util::now())
            .execute(&self.drive.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    #[test]
    fn snapshot_reads_legacy_format() {
        let s = Snapshot { epoch: "e1".into(), update: vec![1, 2, 3], text: "hola".into() };
        let v = s.to_json(Kind::Doc);
        assert_eq!(v["format"], SNAPSHOT_FORMAT);
        assert_eq!(Snapshot::from_json(&v).unwrap().update, vec![1, 2, 3]);
        let mut old = v.clone();
        old["format"] = json!(LEGACY_SNAPSHOT_FORMAT);
        assert_eq!(Snapshot::from_json(&old).unwrap().text, "hola");
        old["format"] = json!("otro/1");
        assert!(Snapshot::from_json(&old).is_none());
    }
}
