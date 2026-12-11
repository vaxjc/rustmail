//! «Ocultar mi correo»: alias aleatorios (p. ej. `nube.parque.42@dominio`) que entregan en el buzón
//! de su dueño. Cada alias se puede desactivar (rechazo 550 o descarte silencioso), lleva contadores
//! (recibidos, bloqueados), fecha de último uso y una nota («tienda X») para saber quién filtró o vendió
//! la dirección. Se puede responder y escribir desde el alias (identidades de Redactar): en ese caso el
//! remitente no lleva el nombre real del usuario.
//!
//! Dónde se engancha:
//! - `directory::check_recipient`: un alias activo (o desactivado en modo «descartar») se acepta y va al
//!   buzón del dueño; uno desactivado en modo «rechazar» responde «no existe» y cuenta como bloqueado.
//! - `rules::deliver`: [`on_deliver`] descarta (y cuenta) lo que llega a un alias desactivado y
//!   [`record_delivery`] anota qué alias recibió cada mensaje y suma «recibidos».
//! - `send`: [`sender_aliases`] (enviar como) y [`is_hidden`] (sin nombre real en el remitente).

use crate::{db::Db, settings, users::User, util};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SETTINGS_KEY: &str = "hidden_aliases";
pub const DEFAULT_MAX_PER_USER: i64 = 20;
const MAX_NOTE: usize = 200;

/// Ajustes de la organización (Administración → Alias y listas).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Los usuarios pueden crear alias.
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_max")]
    pub max_per_user: i64,
    /// Dominio de los alias; `None` = el dominio de la dirección de cada usuario.
    #[serde(default)]
    pub domain: Option<String>,
}

fn yes() -> bool {
    true
}
fn default_max() -> i64 {
    DEFAULT_MAX_PER_USER
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: true, max_per_user: DEFAULT_MAX_PER_USER, domain: None }
    }
}

pub async fn settings(db: &Db) -> anyhow::Result<Settings> {
    Ok(settings::get(db, SETTINGS_KEY).await?.unwrap_or_default())
}

pub async fn save_settings(db: &Db, s: &Settings) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, s).await
}

/// Cambio parcial de los ajustes (`PUT /admin/hidden-aliases`): lo que no se envía se conserva;
/// `domain: null` (o vacío) vuelve al dominio de cada usuario.
#[derive(Debug, Default, Deserialize)]
pub struct SettingsPatch {
    pub enabled: Option<bool>,
    pub max_per_user: Option<i64>,
    #[serde(default, deserialize_with = "util::double_option")]
    pub domain: Option<Option<String>>,
}

impl SettingsPatch {
    pub fn apply(self, s: &mut Settings) {
        if let Some(e) = self.enabled {
            s.enabled = e;
        }
        if let Some(m) = self.max_per_user {
            s.max_per_user = m;
        }
        if let Some(d) = self.domain {
            s.domain = d.map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty());
        }
    }
}

/// Dominio en el que se crean los alias de este usuario.
pub fn alias_domain(s: &Settings, user: &User) -> Option<String> {
    s.domain.clone().filter(|d| !d.is_empty()).or_else(|| util::domain_of(&user.email))
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Alias {
    pub id: String,
    pub user_id: String,
    pub address: String,
    pub note: String,
    pub enabled: bool,
    pub on_disabled: String,
    pub received: i64,
    pub blocked: i64,
    pub last_used_at: Option<i64>,
    pub created_at: i64,
}

pub const COLUMNS: &str = "id, user_id, address, note, enabled, on_disabled, received, blocked, last_used_at, created_at";

impl Alias {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "address": self.address,
            "note": self.note,
            "enabled": self.enabled,
            "on_disabled": self.on_disabled,
            "received": self.received,
            "blocked": self.blocked,
            "last_used_at": self.last_used_at,
            "created_at": self.created_at,
        })
    }
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Alias>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM hidden_aliases WHERE user_id = ? ORDER BY created_at DESC, id DESC"))).bind(user_id).fetch_all(db).await?)
}

/// Alias de este usuario (nunca de otro).
pub async fn get(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<Alias>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM hidden_aliases WHERE id = ? AND user_id = ?"))).bind(id).bind(user_id).fetch_optional(db).await?)
}

/// Busca por id o por dirección (la CLI y el MCP aceptan ambos).
pub async fn find(db: &Db, user_id: &str, id_or_address: &str) -> anyhow::Result<Option<Alias>> {
    if let Some(a) = get(db, user_id, id_or_address).await? {
        return Ok(Some(a));
    }
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM hidden_aliases WHERE address = ? AND user_id = ?")))
        .bind(util::normalize_address(id_or_address))
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// Datos no válidos (400).
    #[error("{0}")]
    Invalid(String),
    /// La política de la organización no lo permite o se ha llegado al máximo (403).
    #[error("{0}")]
    Forbidden(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Palabras para las direcciones: cortas, sin tildes y sin significado comprometido.
const WORDS: &[&str] = &[
    "nube", "parque", "rio", "sol", "luna", "mar", "bosque", "faro", "puerto", "roca", "valle", "cielo", "lago", "monte", "isla",
    "campo", "arena", "brisa", "cometa", "estrella", "trigo", "pino", "olivo", "cedro", "sauce", "nieve", "lluvia", "trueno", "niebla",
    "aurora", "ocaso", "alba", "duna", "costa", "bahia", "cabo", "colina", "pradera", "senda", "puente", "torre", "jardin", "huerto",
    "molino", "fuente", "piedra", "coral", "perla", "ambar", "jade", "cobre", "plata", "hierro", "vela", "ancla", "remo", "barco",
    "tren", "globo", "kiwi", "mango", "limon", "nuez", "menta", "canela", "trebol", "girasol", "lirio", "tulipan", "abeto", "roble",
    "zorro", "lince", "buho", "garza", "nutria", "ciervo", "delfin", "gaviota", "colibri", "tortuga", "panda", "koala", "puma",
];

/// Parte local aleatoria: `palabra.palabra.NN`.
pub fn random_local() -> String {
    let pick = || WORDS[rand::random_range(0..WORDS.len())];
    let a = pick();
    let mut b = pick();
    while b == a {
        b = pick();
    }
    format!("{a}.{b}.{}", rand::random_range(10..100))
}

/// ¿Está ya en uso como buzón, alias de la organización o alias aleatorio?
pub async fn address_taken(db: &Db, address: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE address = ?1) OR EXISTS (SELECT 1 FROM aliases WHERE address = ?1)
             OR EXISTS (SELECT 1 FROM hidden_aliases WHERE address = ?1)",
    )
    .bind(util::normalize_address(address))
    .fetch_one(db)
    .await?)
}

/// Crea un alias aleatorio para el usuario (respetando los ajustes de la organización).
pub async fn create(db: &Db, user: &User, note: &str) -> Result<Alias, CreateError> {
    let s = settings(db).await?;
    if !s.enabled {
        return Err(CreateError::Forbidden("La organización no permite crear alias para ocultar tu correo".into()));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_aliases WHERE user_id = ?").bind(&user.id).fetch_one(db).await.map_err(anyhow::Error::from)?;
    if count >= s.max_per_user {
        return Err(CreateError::Forbidden(format!("Has llegado al máximo de {} alias. Borra alguno que ya no uses.", s.max_per_user)));
    }
    let domain = alias_domain(&s, user).ok_or_else(|| CreateError::Invalid("No hay dominio para los alias".into()))?;
    let note = util::truncate_chars(note.trim(), MAX_NOTE);
    for _ in 0..20 {
        let address = format!("{}@{domain}", random_local());
        if address_taken(db, &address).await? {
            continue;
        }
        let id = util::new_id("hal");
        let now = util::now();
        let res = sqlx::query("INSERT INTO hidden_aliases (id, user_id, address, note, created_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(address) DO NOTHING")
            .bind(&id)
            .bind(&user.id)
            .bind(&address)
            .bind(&note)
            .bind(now)
            .execute(db)
            .await
            .map_err(anyhow::Error::from)?;
        if res.rows_affected() == 1 {
            return Ok(get(db, &user.id, &id).await?.ok_or_else(|| anyhow::anyhow!("alias recién creado no encontrado"))?);
        }
    }
    Err(CreateError::Internal(anyhow::anyhow!("no se encontró una dirección libre para el alias")))
}

/// Cambios de un alias. `None` = sin cambios.
#[derive(Debug, Default, Deserialize)]
pub struct Patch {
    pub note: Option<String>,
    pub enabled: Option<bool>,
    pub on_disabled: Option<String>,
}

pub async fn update(db: &Db, user_id: &str, id: &str, p: &Patch) -> Result<Option<Alias>, CreateError> {
    let Some(cur) = get(db, user_id, id).await? else { return Ok(None) };
    let note = p.note.as_deref().map(|n| util::truncate_chars(n.trim(), MAX_NOTE)).unwrap_or(cur.note);
    let enabled = p.enabled.unwrap_or(cur.enabled);
    let on_disabled = match p.on_disabled.as_deref() {
        None => cur.on_disabled,
        Some(v @ ("reject" | "drop")) => v.to_string(),
        Some(_) => return Err(CreateError::Invalid("on_disabled debe ser «reject» (rechazar) o «drop» (descartar)".into())),
    };
    sqlx::query("UPDATE hidden_aliases SET note = ?, enabled = ?, on_disabled = ? WHERE id = ? AND user_id = ?")
        .bind(&note)
        .bind(enabled)
        .bind(&on_disabled)
        .bind(id)
        .bind(user_id)
        .execute(db)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(get(db, user_id, id).await?)
}

pub async fn delete(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM hidden_aliases WHERE id = ? AND user_id = ?").bind(id).bind(user_id).execute(db).await?.rows_affected() > 0)
}

// ---------- Entrega ----------

/// Qué hacer con una dirección en RCPT TO (lo usa `Directory::check_recipient`).
pub enum RcptDecision {
    /// Entregar en este buzón (también si está desactivado en modo «descartar»: se descarta al entregar).
    Accept(String),
    /// Desactivado en modo «rechazar»: ya se ha contado como bloqueado.
    Reject,
}

pub async fn check_rcpt(db: &Db, address: &str) -> anyhow::Result<Option<RcptDecision>> {
    let row: Option<(String, bool, String, String)> = sqlx::query_as(
        "SELECT h.id, h.enabled, h.on_disabled, u.mailbox_id FROM hidden_aliases h JOIN users u ON u.id = h.user_id WHERE h.address = ?",
    )
    .bind(util::normalize_address(address))
    .fetch_optional(db)
    .await?;
    let Some((id, enabled, on_disabled, mailbox)) = row else { return Ok(None) };
    if enabled || on_disabled == "drop" {
        return Ok(Some(RcptDecision::Accept(mailbox)));
    }
    sqlx::query("UPDATE hidden_aliases SET blocked = blocked + 1 WHERE id = ?").bind(&id).execute(db).await?;
    Ok(Some(RcptDecision::Reject))
}

/// Resultado de [`on_deliver`].
pub enum Delivery {
    /// No es un alias aleatorio de este buzón.
    NotAlias,
    /// Alias activo: entregar y, después, [`record_delivery`].
    Deliver(String),
    /// Alias desactivado: no se entrega (ya contado como bloqueado).
    Drop,
}

/// Antes de guardar un mensaje en un buzón: ¿llegó por un alias aleatorio?
pub async fn on_deliver(db: &Db, rcpt_address: &str, mailbox_id: &str) -> anyhow::Result<Delivery> {
    let row: Option<(String, bool)> = sqlx::query_as(
        "SELECT h.id, h.enabled FROM hidden_aliases h JOIN users u ON u.id = h.user_id WHERE h.address = ? AND u.mailbox_id = ?",
    )
    .bind(util::normalize_address(rcpt_address))
    .bind(mailbox_id)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        None => Delivery::NotAlias,
        Some((id, true)) => Delivery::Deliver(id),
        Some((id, false)) => {
            sqlx::query("UPDATE hidden_aliases SET blocked = blocked + 1 WHERE id = ?").bind(&id).execute(db).await?;
            Delivery::Drop
        }
    })
}

/// Tras guardar: suma «recibidos», actualiza «último uso» y anota el alias del mensaje (insignia).
pub async fn record_delivery(db: &Db, alias_id: &str, message_id: &str) -> anyhow::Result<()> {
    let now = util::now();
    let mut tx = db.begin().await?;
    let address: Option<String> = sqlx::query_scalar("SELECT address FROM hidden_aliases WHERE id = ?").bind(alias_id).fetch_optional(&mut *tx).await?;
    let Some(address) = address else { return Ok(()) };
    let res = sqlx::query("INSERT INTO hidden_alias_messages (message_id, alias_id, address) VALUES (?, ?, ?) ON CONFLICT(message_id) DO NOTHING")
        .bind(message_id)
        .bind(alias_id)
        .bind(&address)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 1 {
        sqlx::query("UPDATE hidden_aliases SET received = received + 1, last_used_at = ? WHERE id = ?").bind(now).bind(alias_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

// ---------- Envío ----------

/// Alias activos del usuario con los que puede enviar (identidades de Redactar).
pub async fn sender_aliases(db: &Db, user_id: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT address FROM hidden_aliases WHERE user_id = ? AND enabled = 1 ORDER BY created_at").bind(user_id).fetch_all(db).await?)
}

/// ¿Es un alias aleatorio? (El remitente entonces no lleva el nombre real.)
pub async fn is_hidden(db: &Db, address: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hidden_aliases WHERE address = ?)").bind(util::normalize_address(address)).fetch_one(db).await?)
}

/// Enviar desde el alias cuenta como uso.
pub async fn touch_sent(db: &Db, address: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE hidden_aliases SET last_used_at = ? WHERE address = ?").bind(util::now()).bind(util::normalize_address(address)).execute(db).await?;
    Ok(())
}

/// Alias que recibió un mensaje de este buzón (para responder desde él).
pub async fn for_message(db: &Db, user: &User, message_id: &str) -> anyhow::Result<Option<Value>> {
    let row: Option<(String, String, Option<String>, Option<bool>)> = sqlx::query_as(
        "SELECT x.alias_id, x.address, h.note, h.enabled FROM hidden_alias_messages x JOIN messages m ON m.id = x.message_id
         LEFT JOIN hidden_aliases h ON h.id = x.alias_id AND h.user_id = ?
         WHERE x.message_id = ? AND m.mailbox_id = ?",
    )
    .bind(&user.id)
    .bind(message_id)
    .bind(&user.mailbox_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(id, address, note, enabled)| {
        json!({"id": id, "address": address, "note": note.unwrap_or_default(), "enabled": enabled.unwrap_or(false), "deleted": enabled.is_none()})
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_locals_look_right() {
        for _ in 0..200 {
            let l = random_local();
            let parts: Vec<&str> = l.split('.').collect();
            assert_eq!(parts.len(), 3, "{l}");
            assert_ne!(parts[0], parts[1]);
            let n: u32 = parts[2].parse().unwrap();
            assert!((10..100).contains(&n));
            assert!(util::valid_address(&format!("{l}@rustmail.test")), "{l}");
        }
    }
}
