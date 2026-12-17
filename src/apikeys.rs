//! API keys (`obk_…`): for the CLI, the MCP server and automations.
//! They act as their owner, limited by a scope. Only the token's SHA-256 lives in the DB.

use crate::{db::Db, users::User, util};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "obk_";
pub const MAX_PER_USER: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum Scope {
    Read,
    Write,
    Admin,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Write => "write",
            Scope::Admin => "admin",
        }
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ApiKey {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub scope: Scope,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub expires_at: Option<i64>,
}

/// Request authenticated with a key (stored in the request extensions).
#[derive(Debug, Clone)]
pub struct KeyAuth {
    pub key_id: String,
    pub scope: Scope,
    pub user: User,
}

fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn looks_like_key(token: &str) -> bool {
    token.starts_with(PREFIX)
}

pub async fn create(db: &Db, user_id: &str, name: &str, scope: Scope, expires_in_days: Option<i64>) -> anyhow::Result<(ApiKey, String)> {
    let bytes: [u8; 32] = rand::random();
    let token = format!("{PREFIX}{}", hex::encode(bytes));
    let now = util::now();
    let key = ApiKey {
        id: util::new_id("key"),
        name: name.to_string(),
        prefix: token[..PREFIX.len() + 8].to_string(),
        scope,
        created_at: now,
        last_used_at: None,
        expires_at: expires_in_days.map(|d| now + d * 86400),
    };
    sqlx::query(
        "INSERT INTO api_keys (id, user_id, name, prefix, token_hash, scope, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&key.id)
    .bind(user_id)
    .bind(&key.name)
    .bind(&key.prefix)
    .bind(hash(&token))
    .bind(scope.as_str())
    .bind(now)
    .bind(key.expires_at)
    .execute(db)
    .await?;
    Ok((key, token))
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<ApiKey>> {
    Ok(sqlx::query_as(
        "SELECT id, name, prefix, scope, created_at, last_used_at, expires_at FROM api_keys WHERE user_id = $1 ORDER BY created_at DESC, id DESC",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

pub async fn count(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM api_keys WHERE user_id = $1").bind(user_id).fetch_one(db).await?)
}

pub async fn revoke(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM api_keys WHERE id = $1 AND user_id = $2").bind(id).bind(user_id).execute(db).await?.rows_affected() > 0)
}

/// Valid, unexpired key with an active owner → its user and scope.
pub async fn authenticate(db: &Db, token: &str) -> anyhow::Result<Option<KeyAuth>> {
    if !looks_like_key(token) {
        return Ok(None);
    }
    let now = util::now();
    let row: Option<(String, String, String, bool, String, String, Scope, Option<i64>)> = sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.mailbox_id, k.id, k.scope, k.last_used_at
         FROM api_keys k JOIN users u ON u.id = k.user_id
         WHERE k.token_hash = $1 AND (k.expires_at IS NULL OR k.expires_at > $2) AND u.disabled = FALSE",
    )
    .bind(hash(token))
    .bind(now)
    .fetch_optional(db)
    .await?;
    let Some((id, email, name, is_admin, mailbox_id, key_id, scope, last_used)) = row else {
        return Ok(None);
    };
    // "Last used" with one-minute resolution: avoids a write per request.
    if last_used.is_none_or(|t| now - t >= 60) {
        sqlx::query("UPDATE api_keys SET last_used_at = $1 WHERE id = $2").bind(now).bind(&key_id).execute(db).await?;
    }
    Ok(Some(KeyAuth { key_id, scope, user: User { id, email, name, is_admin, mailbox_id } }))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    /// Web session only.
    WebOnly,
    /// The key's scope isn't enough.
    Scope,
}

/// Can a key with this scope do `method path`? `path` without the `/api` prefix.
/// Admin routes additionally require the owner to be an administrator (checked by `AdminUser`).
pub fn check(method: &str, path: &str, scope: Scope) -> Result<(), Denied> {
    // Auto-forwarding: leaves a mail exit path that outlives the key; web session only.
    // AI settings: they store provider keys; web session only.
    // Sign-in security (second step, passkeys, policy): web session only.
    // Drive storage: stores the S3 provider keys; web session only.
    // Encryption at rest (key rotation and backups): web session only.
    // Vault and PGP: the key (wrappers, encrypted private key, recovery, WKD and Autocrypt publishing
    // options) and enabling or disabling the Vault; a stolen API key must not be able to touch them.
    // (The handlers check it too, as defense in depth.)
    // Single sign-on (the provider and its secret), the recovery email and the audit log's retention:
    // whoever controls them can take over accounts or erase the trail; web session only.
    // Updating from the web app and the deploy URL it uses: web session only.
    // Profile photo (`/account/avatar`): NOT web-only; changing or removing your own requires `write` scope
    // (like the name in PATCH /account) and someone else's (`/admin/users/{id}/avatar`), `admin` scope.
    const WEB_ONLY: [&str; 24] = [
        "/account/api-keys",
        "/account/password",
        "/account/sessions",
        "/setup",
        "/ws",
        "/meet/ws/",
        "/auth/log",
        "/mail/forwarding",
        "/ai/settings",
        "/admin/ai",
        "/auth/mfa",
        "/auth/passkey",
        "/account/security",
        "/admin/security",
        "/admin/drive/storage",
        "/admin/encryption",
        "/vault/key",
        "/vault/enable",
        "/vault/disable",
        "/admin/sso",
        "/account/recovery-email",
        "/admin/audit/settings",
        "/admin/updates/install",
        "/admin/updates/webhook",
    ];
    // Read-only exceptions inside a web-only route: sending limits aren't secret (each
    // user sees their own at /mail/send-limits) and an admin automation can use reading them.
    // Changing them stays web-only: like the rest of the security policy, a stolen key must not
    // be able to relax the anti-abuse defenses.
    const KEY_READABLE: [&str; 1] = ["/admin/security/send-limits"];
    let reading = matches!(method, "GET" | "HEAD" | "OPTIONS");
    let readable = reading && KEY_READABLE.contains(&path);
    // Real-time editing of Documents/Spreadsheets/Presentations (`/office/{id}/ws`): web only.
    let office_ws = path.starts_with("/office/") && path.ends_with("/ws");
    if !readable && (office_ws || WEB_ONLY.iter().any(|p| path == *p || path.starts_with(p))) {
        return Err(Denied::WebOnly);
    }
    let needed = if reading {
        Scope::Read
    } else if path.starts_with("/admin/") {
        Scope::Admin
    } else {
        Scope::Write
    };
    if scope >= needed { Ok(()) } else { Err(Denied::Scope) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes() {
        use Scope::*;
        assert_eq!(check("GET", "/mail/threads", Read), Ok(()));
        assert_eq!(check("POST", "/mail/send", Read), Err(Denied::Scope));
        assert_eq!(check("POST", "/mail/send", Write), Ok(()));
        assert_eq!(check("GET", "/admin/users", Read), Ok(()));
        assert_eq!(check("POST", "/admin/users", Write), Err(Denied::Scope));
        assert_eq!(check("DELETE", "/admin/users/x", Admin), Ok(()));
        assert_eq!(check("POST", "/account/api-keys", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/account/api-keys", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/account/password", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/meet/ws/abc", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/auth/logout", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/auth/me", Read), Ok(()));
        assert_eq!(check("PATCH", "/account", Write), Ok(()));
        assert_eq!(check("GET", "/mail/forwarding", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/mail/filters", Write), Ok(()));
        assert_eq!(check("PUT", "/mail/vacation", Read), Err(Denied::Scope));
        assert_eq!(check("POST", "/auth/mfa/totp", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/auth/passkey/start", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/account/security", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/account/sessions", Admin), Err(Denied::WebOnly));
        assert_eq!(check("PUT", "/admin/security/policy", Admin), Err(Denied::WebOnly));
        // Vault: the key and enable/disable, web only; the rest of /vault follows the normal scope.
        for p in [
            "/vault/key",
            "/vault/key/secret",
            "/vault/key/public",
            "/vault/key/recovery",
            "/vault/key/password-wrap",
            "/vault/key/options",
            "/vault/enable",
            "/vault/disable",
        ] {
            for m in ["GET", "PUT", "PATCH", "POST", "DELETE"] {
                assert_eq!(check(m, p, Admin), Err(Denied::WebOnly), "{m} {p}");
            }
        }
        assert_eq!(check("GET", "/vault/status", Read), Ok(()));
        assert_eq!(check("POST", "/vault/send", Write), Ok(()));
        // Real-time editing.
        assert_eq!(check("GET", "/office/doc_1/ws", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/office/items/doc_1/info", Read), Ok(()));
        // Sending limits: reading yes (admin owner, like all of /admin), changing no.
        assert_eq!(check("GET", "/admin/security/send-limits", Read), Ok(()));
        assert_eq!(check("GET", "/admin/security/send-limits", Admin), Ok(()));
        assert_eq!(check("PUT", "/admin/security/send-limits", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/admin/security", Admin), Err(Denied::WebOnly));
        assert_eq!(check("PUT", "/admin/sso", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/admin/updates/install", Admin), Err(Denied::WebOnly));
        assert_eq!(check("PUT", "/admin/updates/webhook", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/admin/updates/check", Admin), Ok(()));
        assert_eq!(check("GET", "/admin/sso", Admin), Err(Denied::WebOnly));
        assert_eq!(check("PUT", "/account/recovery-email", Admin), Err(Denied::WebOnly));
        assert_eq!(check("PUT", "/admin/audit/settings", Admin), Err(Denied::WebOnly));
        assert_eq!(check("POST", "/admin/security/failures/unblock", Admin), Err(Denied::WebOnly));
        assert_eq!(check("GET", "/admin/audit", Admin), Ok(()));
        assert_eq!(check("GET", "/admin/audit/export", Admin), Ok(()));
        // Profile photos: your own with `write`; someone else's with `admin`; viewing them, with `read`.
        assert_eq!(check("PUT", "/account/avatar", Write), Ok(()));
        assert_eq!(check("DELETE", "/account/avatar", Read), Err(Denied::Scope));
        assert_eq!(check("PUT", "/admin/users/usr_1/avatar", Write), Err(Denied::Scope));
        assert_eq!(check("PUT", "/admin/users/usr_1/avatar", Admin), Ok(()));
        assert_eq!(check("GET", "/users/usr_1/avatar", Read), Ok(()));
        // Signature images: viewing with `read`; uploading and deleting, with `write`.
        assert_eq!(check("GET", "/mail/signature-images/sgi_1", Read), Ok(()));
        assert_eq!(check("POST", "/mail/signature-images", Read), Err(Denied::Scope));
        assert_eq!(check("POST", "/mail/signature-images", Write), Ok(()));
        assert_eq!(check("DELETE", "/mail/signature-images/sgi_1", Write), Ok(()));
    }

    #[tokio::test]
    async fn create_auth_revoke() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let u = crate::users::create_user(&db, "ana@rustmail.test", "Ana", "secreto123").await.unwrap();
        let (k, token) = create(&db, &u.id, "CI", Scope::Write, Some(30)).await.unwrap();
        assert!(token.starts_with("obk_") && token.len() == 68);
        assert!(token.starts_with(&k.prefix));
        let a = authenticate(&db, &token).await.unwrap().unwrap();
        assert_eq!((a.user.id.as_str(), a.scope), (u.id.as_str(), Scope::Write));
        assert!(list(&db, &u.id).await.unwrap()[0].last_used_at.is_some());
        assert!(authenticate(&db, "obk_falsa").await.unwrap().is_none());
        assert!(revoke(&db, &u.id, &k.id).await.unwrap());
        assert!(authenticate(&db, &token).await.unwrap().is_none());
        let (_, expired) = create(&db, &u.id, "vieja", Scope::Read, Some(0)).await.unwrap();
        assert!(authenticate(&db, &expired).await.unwrap().is_none());
    }
}
