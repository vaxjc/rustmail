//! Shared layer of RustMail's editors (Documents, Spreadsheets, Presentations): real-time
//! collaboration with Yjs, comments, versions and conversion. See `docs/office-internals.md`.
//!
//! - Each document's content is a native Drive document (`Kind::Doc|Sheet|Slides`) whose JSON
//!   is a "snapshot" ([`Snapshot`]): the complete Yjs state in base64 plus a preview text.
//! - While someone has it open, the server keeps a `yrs::Doc` per document in memory
//!   ([`Room`]), applies and relays the changes (y-sync protocol, see [`sync`]) and records them in the
//!   `office_updates` journal. Every so often (and when the last connection closes) it compacts: writes a new
//!   version to Drive with `write_document` and empties the journal. That's how Drive's version history works.
//! - Restoring a version changes the document's "epoch": connected clients discard their copy and
//!   sync again (changes from an earlier epoch are never mixed with the restored one).
//! - Permissions: Drive's. Viewer = view and presence; Commenter = also comment; Editor = change.

pub mod comments;
pub mod docmd;
pub mod http;
pub mod sync;

use crate::{
    db::Db,
    drive::{DResult, Drive, DriveError, Item, Kind, Role},
    users::User,
    util,
};
use base64::Engine;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::broadcast;
use yrs::{Doc, OffsetKind, Options, ReadTxn, StateVector, Transact, Update, updates::decoder::Decode, updates::encoder::Encode};

/// Format of the snapshot stored in Drive.
pub const SNAPSHOT_FORMAT: &str = "rustmail.office/1";
/// Format of snapshots stored before the RustMail rename: still read.
pub const LEGACY_SNAPSHOT_FORMAT: &str = "orbita.office/1";
/// After this long without changes, it's compacted into a Drive version.
pub const SAVE_IDLE: Duration = Duration::from_secs(8);
/// With continuous changes, it's compacted at least this often.
pub const SAVE_MAX: Duration = Duration::from_secs(90);
/// Maximum length of the preview text stored in the snapshot.
pub const PREVIEW_CHARS: usize = 1200;
/// Maximum size of a WebSocket message.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// `yrs::Doc` with text positions in UTF-16 (as in JavaScript).
pub fn new_doc() -> Doc {
    Doc::with_options(Options { offset_kind: OffsetKind::Utf16, ..Options::default() })
}

/// Complete Yjs state as a v1 update.
pub fn encode_state(doc: &Doc) -> Vec<u8> {
    doc.transact().encode_state_as_update_v1(&StateVector::default())
}

/// Applies a v1 update (validates that it can be decoded).
pub fn apply_update(doc: &Doc, update: &[u8]) -> anyhow::Result<()> {
    let u = Update::decode_v1(update).map_err(|e| anyhow::anyhow!("invalid Yjs update: {e}"))?;
    doc.transact_mut().apply_update(u).map_err(|e| anyhow::anyhow!("Yjs update can't be applied: {e}"))?;
    Ok(())
}

pub fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()
}

/// A document's snapshot as stored in Drive.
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

    /// `None` if the JSON isn't a RustMail snapshot (e.g. a document created by hand with another format).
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

/// Preview text: for documents it's computed on the server; for the rest the editor sends it.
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
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = $1 AND disabled = FALSE")
        .bind(id)
        .fetch_optional(db)
        .await?)
}

// ---------- Rooms ----------

/// Message for every connection in a room (except the originating one).
#[derive(Clone, Debug)]
pub struct Broadcast {
    pub from: u64,
    pub data: Arc<Vec<u8>>,
    /// After sending it, close the connection (epoch change).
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
    /// Drive version the in-memory snapshot starts from.
    version: i64,
    kind: Kind,
    /// Change counter and the last one already saved to Drive.
    seq: u64,
    saved_seq: u64,
    first_dirty: Option<i64>,
    last_change: i64,
    last_editor: Option<User>,
    preview: Option<String>,
    conns: HashMap<u64, Conn>,
    /// Presence: Yjs client → (clock, JSON state, connection).
    awareness: HashMap<u64, (u64, String, u64)>,
    closed: bool,
    retry_after: i64,
}

/// Document open in memory.
pub struct Room {
    pub item_id: String,
    drive: Drive,
    state: Mutex<State>,
    pub(crate) tx: broadcast::Sender<Broadcast>,
    save_lock: tokio::sync::Mutex<()>,
}

/// What a connection sees on joining.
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

    /// Reads the in-memory document (without changing it).
    pub fn with_doc<R>(&self, f: impl FnOnce(&Doc) -> R) -> R {
        f(&self.lock().doc)
    }

    /// Response to a client's step 1: what it's missing.
    pub fn diff_for(&self, state_vector: &[u8]) -> anyhow::Result<Vec<u8>> {
        let sv = StateVector::decode_v1(state_vector).map_err(|e| anyhow::anyhow!("invalid state vector: {e}"))?;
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

    /// Control message for everyone (`{"t": ...}`).
    pub fn notify(&self, msg: &Value) {
        self.send(0, sync::control(msg), false);
    }

    /// Applies an editor's change: memory, relay to the others and journal. Returns after saving it to the journal.
    pub async fn apply(&self, from: u64, user: &User, update: &[u8]) -> anyhow::Result<()> {
        {
            let s = self.lock();
            if s.closed {
                anyhow::bail!("the room is closed");
            }
            apply_update(&s.doc, update)?;
        }
        self.record(from, user, update).await
    }

    /// A connection's presence: the user's real name and email are enforced and other clients aren't accepted.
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

    /// All current presences (for whoever joins or asks).
    pub fn awareness_all(&self) -> Option<Vec<u8>> {
        let s = self.lock();
        if s.awareness.is_empty() {
            return None;
        }
        let entries: Vec<sync::AwarenessEntry> = s
            .awareness
            .iter()
            .map(|(id, (clock, state, _))| sync::AwarenessEntry { client_id: *id, clock: *clock, state: state.clone() })
            .collect();
        Some(sync::encode_awareness(&entries))
    }

    pub fn set_preview(&self, text: &str) {
        self.lock().preview = Some(clip(text, PREVIEW_CHARS));
    }

    /// Connected people (for the API).
    pub fn present(&self) -> Vec<Value> {
        let s = self.lock();
        let mut seen = HashSet::new();
        s.conns
            .values()
            .filter(|c| seen.insert(c.user.id.clone()))
            .map(|c| json!({"id": c.user.id, "name": c.user.name, "email": c.user.email}))
            .collect()
    }

    fn should_save(&self, now: i64) -> bool {
        let s = self.lock();
        s.seq != s.saved_seq
            && now >= s.retry_after
            && (now - s.last_change >= SAVE_IDLE.as_secs() as i64 || s.first_dirty.is_some_and(|f| now - f >= SAVE_MAX.as_secs() as i64))
    }

    /// Compacts: writes a new version to Drive with the current state and empties the journal.
    /// Returns the written version (or `None` if there were no changes).
    pub async fn save(&self) -> DResult<Option<i64>> {
        let _g = self.save_lock.lock().await;
        for attempt in 0..3 {
            let max_id: Option<i64> = sqlx::query_scalar("SELECT MAX(id) FROM office_updates WHERE item_id = $1")
                .bind(&self.item_id)
                .fetch_one(&self.drive.db)
                .await?;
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
            let owner_id: String = sqlx::query_scalar("SELECT owner_user_id FROM drive_items WHERE id = $1")
                .bind(&self.item_id)
                .fetch_optional(&self.drive.db)
                .await?
                .ok_or(DriveError::NotFound)?;
            // Written by whoever made the last change (they become the version's author); if they no longer can, the owner.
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
                        sqlx::query("DELETE FROM office_updates WHERE item_id = $1 AND id <= $2")
                            .bind(&self.item_id)
                            .bind(max)
                            .execute(&self.drive.db)
                            .await?;
                    }
                    self.notify(&json!({"t": "version", "version": item.version, "at": item.updated_at}));
                    return Ok(Some(item.version));
                }
                Err(DriveError::Conflict(_)) if attempt < 2 => {
                    // Someone wrote to Drive at the same time (another room closing, or the API): merge and retry.
                    let owner = load_user(&self.drive.db, &owner_id).await?.ok_or(DriveError::NotFound)?;
                    let latest = self.drive.read_document(&owner, &self.item_id).await?;
                    match Snapshot::from_json(&latest.content) {
                        Some(snap) if snap.epoch == epoch => {
                            let mut s = self.lock();
                            apply_update(&s.doc, &snap.update).map_err(DriveError::Internal)?;
                            s.version = latest.item.version;
                        }
                        other => {
                            // Content from another epoch (restored or written from outside): Drive's wins.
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

    /// Replaces the in-memory document (new epoch) and kicks everyone out so they sync again.
    fn reset(&self, snap: Snapshot, version: i64, kind: Kind) {
        let doc = new_doc();
        if !snap.update.is_empty() {
            if let Err(e) = apply_update(&doc, &snap.update) {
                tracing::warn!(error = %e, item = %self.item_id, "damaged snapshot");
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

/// All the server's open rooms (in `AppState::office`).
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
    // Journal changes not yet compacted (e.g. after a restart).
    let rows: Vec<Vec<u8>> = sqlx::query_scalar("SELECT data FROM office_updates WHERE item_id = $1 AND epoch = $2 ORDER BY id")
        .bind(item_id)
        .bind(&epoch)
        .fetch_all(&drive.db)
        .await?;
    for r in &rows {
        if let Err(e) = apply_update(&doc, r) {
            tracing::warn!(error = %e, item = item_id, "journal change can't be applied");
        }
    }
    Ok((d.item, doc, epoch, preview))
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open room (if any), without loading it.
    pub async fn get(&self, item_id: &str) -> Option<Arc<Room>> {
        self.rooms.lock().await.get(item_id).cloned()
    }

    /// Opens (or reuses) the document's room. The caller must have checked at least `Role::Viewer`.
    pub async fn room(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str) -> DResult<Arc<Room>> {
        let mut rooms = self.rooms.lock().await;
        if let Some(r) = rooms.get(item_id) {
            return Ok(r.clone());
        }
        let (item, doc, epoch, preview) = load_snapshot(drive, user, item_id).await?;
        let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM office_updates WHERE item_id = $1 AND epoch = $2")
            .bind(item_id)
            .bind(&epoch)
            .fetch_one(&drive.db)
            .await?;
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
        // Autosave.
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
                        tracing::warn!(error = %e, item = %room.item_id, "could not save the document");
                    }
                }
            }
        });
        Ok(room)
    }

    /// Registers a connection in the room.
    pub fn join(&self, room: &Room, user: &User, role: Role) -> Welcome {
        let conn = self.next_conn.fetch_add(1, Ordering::Relaxed) + 1;
        let mut s = room.lock();
        s.conns.insert(conn, Conn { user: user.clone(), role, clients: HashSet::new() });
        let state_vector = s.doc.transact().state_vector().encode_v1();
        drop(s);
        Welcome { conn, epoch: room.epoch(), version: room.version(), state_vector, awareness: room.awareness_all().unwrap_or_default() }
    }

    /// Removes a connection: deletes its presence and, if it was the last one, saves and closes the room.
    pub async fn leave(self: &Arc<Self>, room: &Arc<Room>, conn: u64) {
        let gone: Vec<sync::AwarenessEntry> = {
            let mut s = room.lock();
            let clients = s.conns.remove(&conn).map(|c| c.clients).unwrap_or_default();
            clients
                .into_iter()
                .filter_map(|id| {
                    s.awareness.remove(&id).map(|(clock, _, _)| sync::AwarenessEntry {
                        client_id: id,
                        clock: clock + 1,
                        state: "null".into(),
                    })
                })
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
                tracing::warn!(error = %e, item = %room.item_id, "could not save the document on close");
            }
        }
    }

    /// Reads the document (in memory if open; otherwise, from Drive + journal). Requires viewer access.
    pub async fn read<R>(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, f: impl FnOnce(&Doc) -> R) -> DResult<(Item, R)> {
        let item = drive.access(user, item_id, Role::Viewer).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("Not a RustMail document".into()));
        }
        if let Some(room) = self.get(item_id).await {
            return Ok((item, room.with_doc(f)));
        }
        let (_, doc, _, _) = load_snapshot(drive, user, item_id).await?;
        Ok((item, f(&doc)))
    }

    /// Changes the document as `user` (editor): live for anyone who has it open, with journal and
    /// a new Drive version. `f` receives the `yrs::Doc` and runs its transactions; whatever changes is relayed.
    pub async fn edit<R>(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, f: impl FnOnce(&Doc) -> R) -> DResult<R> {
        let item = drive.access(user, item_id, Role::Editor).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("Not a RustMail document".into()));
        }
        if item.trashed_at.is_some() {
            return Err(DriveError::Invalid("It's in the trash".into()));
        }
        let room = self.room(drive, user, item_id).await?;
        // A "virtual" connection keeps the room open while the change lasts.
        let w = self.join(&room, user, Role::Editor);
        let res = async {
            let (out, update) = room.with_doc(|doc| {
                let before = doc.transact().state_vector();
                let out = f(doc);
                let update = doc.transact().encode_diff_v1(&before);
                (out, update)
            });
            // `with_doc` already changed the memory: it's recorded as a change (journal + relay) without applying it again.
            room.record(0, user, &update).await.map_err(DriveError::Internal)?;
            room.save().await?;
            Ok::<R, DriveError>(out)
        }
        .await;
        self.leave(&room, w.conn).await;
        res
    }

    /// Saves the document's pending changes now, if it's open. Returns the Drive version.
    pub async fn flush(&self, item_id: &str) -> DResult<Option<i64>> {
        match self.get(item_id).await {
            Some(room) => room.save().await,
            None => Ok(None),
        }
    }

    /// Creates a new native document with an optional initial Yjs state (v1 update).
    pub async fn create(
        drive: &Drive,
        user: &User,
        parent: Option<&str>,
        kind: Kind,
        name: &str,
        initial: Option<&[u8]>,
        preview: Option<&str>,
    ) -> DResult<Item> {
        Self::create_with(
            drive,
            user,
            parent,
            kind,
            name,
            |doc| {
                if let Some(u) = initial {
                    apply_update(doc, u)?;
                }
                Ok(())
            },
            preview,
        )
        .await
    }

    /// Like [`Hub::create`], but the initial content is written by `init` on an empty `yrs::Doc`.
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
            return Err(DriveError::Invalid("Invalid document type (doc, sheet or slides)".into()));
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

    /// Restores an earlier version: pending changes are saved, the old content is written as a new
    /// version (new epoch) and anyone who has it open reloads.
    pub async fn restore(self: &Arc<Self>, drive: &Drive, user: &User, item_id: &str, version: i64) -> DResult<Item> {
        let item = drive.access(user, item_id, Role::Editor).await?;
        if !item.kind().is_native() {
            return Err(DriveError::Invalid("Not a RustMail document".into()));
        }
        self.flush(item_id).await?;
        let meta = drive.content_meta(user, item_id, Some(version)).await?;
        let data = drive.read_all(&meta, crate::drive::content::MAX_DOCUMENT_BYTES).await?;
        let old: Value = serde_json::from_slice(&data).map_err(|e| DriveError::Internal(anyhow::anyhow!("damaged version: {e}")))?;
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
        sqlx::query("DELETE FROM office_updates WHERE item_id = $1").bind(item_id).execute(&drive.db).await?;
        if let Some(r) = &room {
            r.reset(snap, written.version, kind);
        }
        Ok(written)
    }

    /// Notifies whoever has the document open (e.g. `{"t": "comments"}` after changing comments).
    pub async fn notify(&self, item_id: &str, msg: &Value) {
        if let Some(r) = self.get(item_id).await {
            r.notify(msg);
        }
    }
}

impl Room {
    /// Records a change already applied in memory (journal + relay).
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
        sqlx::query("INSERT INTO office_updates (item_id, epoch, user_id, data, created_at) VALUES ($1, $2, $3, $4, $5)")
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
