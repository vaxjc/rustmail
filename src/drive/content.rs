//! Contenido de Drive: subir (en flujo y por trozos reanudables), versiones, leer con rangos,
//! documentos nativos (JSON) y limpieza de contenido sin referencias.

use super::{clean_name, invalid, pick_mime, storage, DResult, Drive, DriveError, Item, Kind, Role};
use crate::{
    blob::{self, BlobStore, ByteStream, Stored, TooLarge},
    users::User,
    util,
};
use futures_util::{StreamExt, TryStreamExt};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

/// Máximo absoluto de un archivo (aparte de la cuota).
pub const MAX_FILE_BYTES: u64 = 1 << 40;
/// Tamaño máximo de un trozo en las subidas reanudables.
pub const MAX_CHUNK_BYTES: u64 = 64 * 1024 * 1024;
/// Tamaño máximo del contenido JSON de un documento nativo.
pub const MAX_DOCUMENT_BYTES: usize = 20 * 1024 * 1024;
/// Horas que se guarda una subida reanudable sin terminar.
const UPLOAD_TTL_HOURS: i64 = 24;

/// Contenido de una versión, listo para servir.
#[derive(Debug, Clone)]
pub struct ContentMeta {
    pub item: Item,
    pub version: i64,
    pub size: i64,
    pub mime: String,
    pub sha256: String,
    backend: String,
    key: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Version {
    pub version: i64,
    pub size: i64,
    pub mime: String,
    pub created_at: i64,
    pub created_by_name: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct UploadSession {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub received: i64,
    pub created_at: i64,
}

/// Lo que un documento nativo devuelve al leerse.
#[derive(Debug, Clone)]
pub struct Document {
    pub item: Item,
    pub content: Value,
}

fn too_large(e: &anyhow::Error) -> bool {
    e.downcast_ref::<TooLarge>().is_some()
}

impl Drive {
    /// Guarda un flujo en el almacén configurado, sin pasar de la cuota del propietario.
    async fn store_stream(&self, owner: &str, stream: ByteStream, declared: Option<u64>) -> DResult<(storage::Backend, Arc<dyn BlobStore>, Stored)> {
        let settings = storage::load(&self.db).await?;
        let free = self.remaining(owner).await?;
        let max = free.map(|f| f.max(0) as u64).unwrap_or(MAX_FILE_BYTES).min(MAX_FILE_BYTES);
        if let Some(d) = declared {
            if d > max {
                self.check_quota(owner, d as i64).await?;
                return Err(DriveError::Quota("El archivo es demasiado grande".into()));
            }
        }
        let (backend, store) = self.write_store(&settings).await?;
        match store.put_stream("drive", stream, max).await {
            Ok(s) => Ok((backend, store, s)),
            Err(e) if too_large(&e) => Err(match free {
                Some(_) => DriveError::Quota("No hay espacio suficiente en Drive para este archivo".into()),
                None => DriveError::Quota("El archivo es demasiado grande".into()),
            }),
            Err(e) => Err(DriveError::Internal(e)),
        }
    }

    /// Registra el contenido guardado dentro de la transacción y devuelve su id. Con deduplicación, si ya hay
    /// un contenido idéntico se usa ese y se devuelve la clave nueva para borrarla tras confirmar.
    async fn attach_blob(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        backend: storage::Backend,
        s: &Stored,
        dedupe: bool,
    ) -> anyhow::Result<(String, Option<String>)> {
        let id = util::new_id("blb");
        sqlx::query("INSERT INTO drive_blobs (id, backend, key, size, sha256, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(backend.as_str())
            .bind(&s.key)
            .bind(s.size as i64)
            .bind(&s.sha256)
            .bind(util::now())
            .execute(&mut **tx)
            .await?;
        if dedupe {
            let existing: Option<String> = sqlx::query_scalar("SELECT id FROM drive_blobs WHERE sha256 = ? AND size = ? AND backend = ? AND id <> ? ORDER BY created_at LIMIT 1")
                .bind(&s.sha256)
                .bind(s.size as i64)
                .bind(backend.as_str())
                .bind(&id)
                .fetch_optional(&mut **tx)
                .await?;
            if let Some(old) = existing {
                sqlx::query("DELETE FROM drive_blobs WHERE id = ?").bind(&id).execute(&mut **tx).await?;
                return Ok((old, Some(s.key.clone())));
            }
        }
        Ok((id, None))
    }

    /// Crea un archivo (o documento nativo) nuevo con el contenido del flujo.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_file(
        &self,
        user: &User,
        parent: Option<&str>,
        name: &str,
        mime: Option<&str>,
        kind: Kind,
        stream: ByteStream,
        declared: Option<u64>,
    ) -> DResult<Item> {
        if kind == Kind::Folder {
            return invalid("Para carpetas usa create_folder");
        }
        let name = clean_name(name)?;
        let mime = if kind.is_native() { kind.native_mime().to_string() } else { pick_mime(mime, &name) };
        let (parent_id, owner) = self.target_folder(user, parent).await?;
        let (backend, store, stored) = self.store_stream(&owner, stream, declared).await?;
        let settings = storage::load(&self.db).await?;
        let id = util::new_id("drv");
        let now = util::now();
        let res: anyhow::Result<Option<String>> = async {
            let mut tx = self.db.begin().await?;
            let (blob_id, dup) = Self::attach_blob(&mut tx, backend, &stored, settings.dedupe).await?;
            sqlx::query(
                "INSERT INTO drive_items (id, owner_user_id, parent_id, kind, name, mime, size, blob_id, version, created_by, modified_by, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&owner)
            .bind(&parent_id)
            .bind(kind.as_str())
            .bind(&name)
            .bind(&mime)
            .bind(stored.size as i64)
            .bind(&blob_id)
            .bind(&user.id)
            .bind(&user.id)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO drive_versions (id, item_id, version, blob_id, size, mime, created_by, created_at) VALUES (?, ?, 1, ?, ?, ?, ?, ?)")
                .bind(util::new_id("drvv"))
                .bind(&id)
                .bind(&blob_id)
                .bind(stored.size as i64)
                .bind(&mime)
                .bind(&user.id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(dup)
        }
        .await;
        match res {
            Ok(dup) => {
                if let Some(k) = dup {
                    let _ = store.delete(&k).await;
                }
            }
            Err(e) => {
                let _ = store.delete(&stored.key).await;
                return Err(e.into());
            }
        }
        self.log(&id, &user.id, if kind.is_native() { "created" } else { "uploaded" }, &name).await?;
        self.access(user, &id, Role::Viewer).await
    }

    /// Sube una versión nueva del contenido. Con `expected_version`, falla con `Conflict` si otro la cambió antes.
    pub async fn write_stream(
        &self,
        user: &User,
        id: &str,
        stream: ByteStream,
        declared: Option<u64>,
        mime: Option<&str>,
        expected_version: Option<i64>,
    ) -> DResult<Item> {
        let item = self.access(user, id, Role::Editor).await?;
        if item.is_folder() {
            return invalid("Una carpeta no tiene contenido");
        }
        if item.trashed_at.is_some() {
            return invalid("Está en la papelera");
        }
        if let Some(v) = expected_version {
            if v != item.version {
                return Err(DriveError::Conflict(format!("El contenido cambió (versión {} y esperabas la {v})", item.version)));
            }
        }
        let kind = item.kind();
        let mime = if kind.is_native() { kind.native_mime().to_string() } else { mime.map(|m| pick_mime(Some(m), &item.name)).unwrap_or(item.mime.clone()) };
        let (backend, store, stored) = self.store_stream(&item.owner_user_id, stream, declared).await?;
        let settings = storage::load(&self.db).await?;
        let now = util::now();
        let res: DResult<(Option<String>, Vec<String>)> = async {
            let mut tx = self.db.begin().await?;
            let (blob_id, dup) = Self::attach_blob(&mut tx, backend, &stored, settings.dedupe).await?;
            let updated = sqlx::query(
                "UPDATE drive_items SET blob_id = ?, size = ?, mime = ?, version = version + 1, updated_at = ?, modified_by = ? WHERE id = ? AND version = ?",
            )
            .bind(&blob_id)
            .bind(stored.size as i64)
            .bind(&mime)
            .bind(now)
            .bind(&user.id)
            .bind(id)
            .bind(item.version)
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(DriveError::Conflict("Otra persona cambió el contenido a la vez; vuelve a intentarlo".into()));
            }
            let version = item.version + 1;
            sqlx::query("INSERT INTO drive_versions (id, item_id, version, blob_id, size, mime, created_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
                .bind(util::new_id("drvv"))
                .bind(id)
                .bind(version)
                .bind(&blob_id)
                .bind(stored.size as i64)
                .bind(&mime)
                .bind(&user.id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            // Solo se conservan las últimas N versiones.
            let keep = settings.max_versions.max(1);
            let old: Vec<String> = sqlx::query_scalar("SELECT blob_id FROM drive_versions WHERE item_id = ? AND version <= ?")
                .bind(id)
                .bind(version - keep)
                .fetch_all(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM drive_versions WHERE item_id = ? AND version <= ?").bind(id).bind(version - keep).execute(&mut *tx).await?;
            tx.commit().await?;
            Ok((dup, old))
        }
        .await;
        match res {
            Ok((dup, old)) => {
                if let Some(k) = dup {
                    let _ = store.delete(&k).await;
                }
                self.gc_blobs(&old).await?;
            }
            Err(e) => {
                let _ = store.delete(&stored.key).await;
                return Err(e);
            }
        }
        self.log(id, &user.id, "version", &format!("Versión {}", item.version + 1)).await?;
        self.access(user, id, Role::Viewer).await
    }

    /// Contenido de una versión (la actual por defecto) para leerlo.
    pub async fn content_meta(&self, user: &User, id: &str, version: Option<i64>) -> DResult<ContentMeta> {
        let item = self.access(user, id, Role::Viewer).await?;
        self.content_of(item, version).await
    }

    pub(crate) async fn content_of(&self, item: Item, version: Option<i64>) -> DResult<ContentMeta> {
        if item.is_folder() {
            return invalid("Una carpeta no tiene contenido");
        }
        let v = version.unwrap_or(item.version);
        let row: Option<(i64, String, String, String, String)> = sqlx::query_as(
            "SELECT v.size, v.mime, b.sha256, b.backend, b.key FROM drive_versions v JOIN drive_blobs b ON b.id = v.blob_id WHERE v.item_id = ? AND v.version = ?",
        )
        .bind(&item.id)
        .bind(v)
        .fetch_optional(&self.db)
        .await?;
        let (size, mime, sha256, backend, key) = row.ok_or(DriveError::NotFound)?;
        Ok(ContentMeta { item, version: v, size, mime, sha256, backend, key })
    }

    /// Abre el contenido (con rango opcional `[inicio, fin]`).
    pub async fn open(&self, meta: &ContentMeta, range: Option<(u64, u64)>) -> DResult<ByteStream> {
        let store = self.store_for(&meta.backend).await?;
        if meta.size == 0 {
            return Ok(blob::once(Vec::new()));
        }
        Ok(store.open(&meta.key, range).await?)
    }

    /// Lee entero un contenido pequeño (texto, documentos nativos).
    pub async fn read_all(&self, meta: &ContentMeta, max: usize) -> DResult<Vec<u8>> {
        if meta.size as usize > max {
            return Err(DriveError::Quota("El contenido es demasiado grande para leerlo entero".into()));
        }
        Ok(blob::collect(self.open(meta, None).await?, max).await?)
    }

    pub async fn versions(&self, user: &User, id: &str) -> DResult<Vec<Version>> {
        self.access(user, id, Role::Viewer).await?;
        Ok(sqlx::query_as(
            "SELECT v.version, v.size, v.mime, v.created_at, COALESCE(u.name, '') AS created_by_name
             FROM drive_versions v LEFT JOIN users u ON u.id = v.created_by WHERE v.item_id = ? ORDER BY v.version DESC",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?)
    }

    /// Borra del almacén los contenidos indicados que ya nadie usa.
    pub(crate) async fn gc_blobs(&self, ids: &[String]) -> anyhow::Result<()> {
        for id in ids {
            let row: Option<(String, String)> = sqlx::query_as("SELECT backend, key FROM drive_blobs WHERE id = ?").bind(id).fetch_optional(&self.db).await?;
            let Some((backend, key)) = row else { continue };
            let gone = sqlx::query(
                "DELETE FROM drive_blobs WHERE id = ?1
                   AND NOT EXISTS (SELECT 1 FROM drive_versions WHERE blob_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM drive_items WHERE blob_id = ?1)",
            )
            .bind(id)
            .execute(&self.db)
            .await?
            .rows_affected();
            if gone > 0 {
                match self.store_for(&backend).await {
                    Ok(store) => {
                        if let Err(e) = store.delete(&key).await {
                            tracing::warn!(error = %e, key, "no se pudo borrar contenido de Drive");
                        }
                    }
                    Err(e) => tracing::warn!(error = %e, key, "almacén no disponible para borrar"),
                }
            }
        }
        Ok(())
    }

    // ---------- Documentos nativos (doc, sheet, slides) ----------

    /// Crea un documento nativo con contenido JSON (versión 1).
    pub async fn create_document(&self, user: &User, parent: Option<&str>, kind: Kind, name: &str, content: &Value) -> DResult<Item> {
        if !kind.is_native() {
            return invalid("Tipo de documento no válido (doc, sheet o slides)");
        }
        let data = serde_json::to_vec(content).map_err(anyhow::Error::from)?;
        if data.len() > MAX_DOCUMENT_BYTES {
            return Err(DriveError::Quota("El documento es demasiado grande".into()));
        }
        let len = data.len() as u64;
        self.create_file(user, parent, name, None, kind, blob::once(data), Some(len)).await
    }

    /// Lee el contenido JSON de un documento nativo (hace falta ser lector).
    pub async fn read_document(&self, user: &User, id: &str) -> DResult<Document> {
        let meta = self.content_meta(user, id, None).await?;
        if !meta.item.kind().is_native() {
            return invalid("No es un documento de RustMail");
        }
        let data = self.read_all(&meta, MAX_DOCUMENT_BYTES).await?;
        let content = serde_json::from_slice(&data).map_err(|e| DriveError::Internal(anyhow::anyhow!("documento dañado: {e}")))?;
        Ok(Document { item: meta.item, content })
    }

    /// Guarda una versión nueva del documento (hace falta ser editor). `expected_version` evita pisar cambios ajenos.
    pub async fn write_document(&self, user: &User, id: &str, content: &Value, expected_version: Option<i64>) -> DResult<Item> {
        let item = self.access(user, id, Role::Editor).await?;
        if !item.kind().is_native() {
            return invalid("No es un documento de RustMail");
        }
        let data = serde_json::to_vec(content).map_err(anyhow::Error::from)?;
        if data.len() > MAX_DOCUMENT_BYTES {
            return Err(DriveError::Quota("El documento es demasiado grande".into()));
        }
        let len = data.len() as u64;
        self.write_stream(user, id, blob::once(data), Some(len), None, expected_version).await
    }

    // ---------- Subidas reanudables ----------

    pub async fn upload_start(&self, user: &User, parent: Option<&str>, name: &str, size: i64, mime: Option<&str>) -> DResult<UploadSession> {
        let name = clean_name(name)?;
        if size < 0 || size as u64 > MAX_FILE_BYTES {
            return invalid("Tamaño no válido");
        }
        let (parent_id, owner) = self.target_folder(user, parent).await?;
        self.check_quota(&owner, size).await?;
        let id = util::new_id("drvu");
        let now = util::now();
        let mime = pick_mime(mime, &name);
        sqlx::query("INSERT INTO drive_uploads (id, user_id, parent_id, name, mime, size, received, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?)")
            .bind(&id)
            .bind(&user.id)
            .bind(&parent_id)
            .bind(&name)
            .bind(&mime)
            .bind(size)
            .bind(now)
            .bind(now)
            .execute(&self.db)
            .await?;
        self.upload_status(user, &id).await
    }

    pub async fn upload_status(&self, user: &User, id: &str) -> DResult<UploadSession> {
        sqlx::query_as("SELECT id, parent_id, name, mime, size, received, created_at FROM drive_uploads WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(&user.id)
            .fetch_optional(&self.db)
            .await?
            .ok_or(DriveError::NotFound)
    }

    /// Añade un trozo en la posición `offset` (debe ser exactamente lo ya recibido).
    pub async fn upload_chunk(&self, user: &User, id: &str, offset: i64, stream: ByteStream) -> DResult<UploadSession> {
        let up = self.upload_status(user, id).await?;
        if offset != up.received {
            return Err(DriveError::Conflict(format!("La subida va por el byte {}; envía desde ahí", up.received)));
        }
        let max = ((up.size - up.received).max(0) as u64).min(MAX_CHUNK_BYTES);
        let stored = match self.local.put_stream("drive-parts", stream, max).await {
            Ok(s) => s,
            Err(e) if too_large(&e) => return invalid("El trozo es demasiado grande o se pasa del tamaño anunciado"),
            Err(e) => return Err(e.into()),
        };
        if stored.size == 0 {
            let _ = self.local.delete(&stored.key).await;
            return invalid("Trozo vacío");
        }
        let res: anyhow::Result<bool> = async {
            let mut tx = self.db.begin().await?;
            let ok = sqlx::query("UPDATE drive_uploads SET received = received + ?, updated_at = ? WHERE id = ? AND received = ?")
                .bind(stored.size as i64)
                .bind(util::now())
                .bind(id)
                .bind(offset)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                > 0;
            if ok {
                let seq: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) + 1 FROM drive_upload_parts WHERE upload_id = ?").bind(id).fetch_one(&mut *tx).await?;
                sqlx::query("INSERT INTO drive_upload_parts (upload_id, seq, size, blob_key) VALUES (?, ?, ?, ?)")
                    .bind(id)
                    .bind(seq)
                    .bind(stored.size as i64)
                    .bind(&stored.key)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            Ok(ok)
        }
        .await;
        match res {
            Ok(true) => self.upload_status(user, id).await,
            Ok(false) => {
                let _ = self.local.delete(&stored.key).await;
                Err(DriveError::Conflict("Otro envío de esta subida llegó antes; consulta el progreso y continúa".into()))
            }
            Err(e) => {
                let _ = self.local.delete(&stored.key).await;
                Err(e.into())
            }
        }
    }

    /// Une los trozos en el almacén configurado y crea el archivo.
    pub async fn upload_complete(&self, user: &User, id: &str) -> DResult<Item> {
        let up = self.upload_status(user, id).await?;
        if up.received != up.size {
            return Err(DriveError::Conflict(format!("Faltan datos: llegaron {} de {} bytes", up.received, up.size)));
        }
        let keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM drive_upload_parts WHERE upload_id = ? ORDER BY seq").bind(id).fetch_all(&self.db).await?;
        let local = self.local.clone();
        let stream: ByteStream = Box::pin(
            futures_util::stream::iter(keys.clone())
                .then(move |k| {
                    let local = local.clone();
                    async move { local.open(&k, None).await.map_err(std::io::Error::other) }
                })
                .try_flatten(),
        );
        let item = self.create_file(user, up.parent_id.as_deref(), &up.name, Some(&up.mime), Kind::File, stream, Some(up.size as u64)).await;
        if item.is_ok() {
            self.drop_upload(id, &keys).await?;
        }
        item
    }

    pub async fn upload_cancel(&self, user: &User, id: &str) -> DResult<()> {
        self.upload_status(user, id).await?;
        let keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM drive_upload_parts WHERE upload_id = ?").bind(id).fetch_all(&self.db).await?;
        self.drop_upload(id, &keys).await?;
        Ok(())
    }

    async fn drop_upload(&self, id: &str, keys: &[String]) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM drive_uploads WHERE id = ?").bind(id).execute(&self.db).await?;
        for k in keys {
            let _ = self.local.delete(k).await;
        }
        Ok(())
    }

    pub(crate) async fn purge_stale_uploads(&self) -> anyhow::Result<()> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM drive_uploads WHERE updated_at < ?")
            .bind(util::now() - UPLOAD_TTL_HOURS * 3600)
            .fetch_all(&self.db)
            .await?;
        for id in ids {
            let keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM drive_upload_parts WHERE upload_id = ?").bind(&id).fetch_all(&self.db).await?;
            self.drop_upload(&id, &keys).await?;
        }
        Ok(())
    }

    /// Bucle de mantenimiento (cada hora): papelera caducada, subidas abandonadas, contenido huérfano.
    pub async fn run_sweeper(self, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        loop {
            if let Err(e) = self.sweep().await {
                tracing::warn!(error = %e, "mantenimiento de Drive");
            }
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(3600)) => {}
                _ = shutdown.changed() => return,
            }
        }
    }
}

