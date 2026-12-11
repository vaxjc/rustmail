//! Usuarios, contraseñas (Argon2id) y sesiones (token aleatorio; en la BD solo su SHA-256).

use crate::{db::Db, directory::Directory, util};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const SESSION_DAYS: i64 = 30;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: String,
    pub email: String,
    pub name: String,
    pub is_admin: bool,
    #[serde(skip)]
    pub mailbox_id: String,
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Ok(Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    Argon2::default().verify_password(password.as_bytes(), hash).is_ok()
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn check_password(password: &str) -> anyhow::Result<()> {
    anyhow::ensure!(password.chars().count() >= 8, "la contraseña debe tener al menos 8 caracteres");
    anyhow::ensure!(password.len() <= 1024, "la contraseña es demasiado larga");
    Ok(())
}

/// Crea usuario y buzón. El primer usuario de la instalación es administrador.
pub async fn create_user(db: &Db, email: &str, name: &str, password: &str) -> anyhow::Result<User> {
    check_password(password)?;
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "el nombre no puede estar vacío");
    let hash = hash_password(password)?;
    let mailbox_id = Directory::new(db.clone()).add_mailbox(email).await?;
    let id = util::new_id("usr");
    let email = util::normalize_address(email);
    let is_admin: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM users)").fetch_one(db).await?;
    sqlx::query("INSERT INTO users (id, email, name, password_hash, mailbox_id, created_at, is_admin) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&email)
        .bind(name)
        .bind(hash)
        .bind(&mailbox_id)
        .bind(util::now())
        .bind(is_admin)
        .execute(db)
        .await?;
    Ok(User { id, email, name: name.to_string(), is_admin, mailbox_id })
}

pub async fn set_password(db: &Db, user_id: &str, password: &str) -> anyhow::Result<()> {
    check_password(password)?;
    sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(hash_password(password)?)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn password_matches(db: &Db, user_id: &str, password: &str) -> anyhow::Result<bool> {
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    Ok(hash.is_some_and(|h| verify_password(password, &h)))
}

/// Cierra todas las sesiones del usuario salvo `keep` (el token actual, si se quiere conservar).
pub async fn revoke_sessions(db: &Db, user_id: &str, keep: Option<&str>) -> anyhow::Result<u64> {
    let keep = keep.map(token_hash).unwrap_or_default();
    Ok(sqlx::query("DELETE FROM sessions WHERE user_id = ? AND token_hash != ?")
        .bind(user_id)
        .bind(keep)
        .execute(db)
        .await?
        .rows_affected())
}

/// Comprueba credenciales. Si el usuario no existe se calcula igualmente un hash, para no revelar
/// por el tiempo de respuesta qué correos existen.
pub async fn authenticate(db: &Db, email: &str, password: &str) -> anyhow::Result<Option<User>> {
    let row: Option<(String, String, String, bool, String, String, bool)> = sqlx::query_as(
        "SELECT id, email, name, is_admin, mailbox_id, password_hash, disabled FROM users WHERE email = ?",
    )
    .bind(util::normalize_address(email))
    .fetch_optional(db)
    .await?;
    match row {
        // Una cuenta desactivada responde igual que una contraseña incorrecta.
        Some((id, email, name, is_admin, mailbox_id, hash, disabled)) if verify_password(password, &hash) && !disabled => {
            sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?").bind(util::now()).bind(&id).execute(db).await?;
            Ok(Some(User { id, email, name, is_admin, mailbox_id }))
        }
        Some(_) => Ok(None),
        None => {
            let _ = hash_password(password);
            Ok(None)
        }
    }
}

pub async fn create_session(db: &Db, user_id: &str) -> anyhow::Result<String> {
    let bytes: [u8; 32] = rand::random();
    let token = hex::encode(bytes);
    let now = util::now();
    sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)")
        .bind(token_hash(&token))
        .bind(user_id)
        .bind(now)
        .bind(now + SESSION_DAYS * 86400)
        .execute(db)
        .await?;
    Ok(token)
}

pub async fn user_for_session(db: &Db, token: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.mailbox_id FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ? AND s.expires_at > ? AND u.disabled = 0",
    )
    .bind(token_hash(token))
    .bind(util::now())
    .fetch_optional(db)
    .await?)
}

pub async fn delete_session(db: &Db, token: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?").bind(token_hash(token)).execute(db).await?;
    Ok(())
}

pub async fn user_by_email(db: &Db, email: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE email = ?")
        .bind(util::normalize_address(email))
        .fetch_optional(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn login_and_sessions() {
        let db = crate::db::connect("sqlite::memory:").await.unwrap();
        let u = create_user(&db, "Ana@RustMail.test", "Ana", "secreto123").await.unwrap();
        assert!(authenticate(&db, "ana@rustmail.test", "mala-clave").await.unwrap().is_none());
        let ok = authenticate(&db, "ana@rustmail.test", "secreto123").await.unwrap().unwrap();
        assert_eq!(ok.id, u.id);
        let token = create_session(&db, &u.id).await.unwrap();
        assert_eq!(user_for_session(&db, &token).await.unwrap().unwrap().email, "ana@rustmail.test");
        delete_session(&db, &token).await.unwrap();
        assert!(user_for_session(&db, &token).await.unwrap().is_none());
        assert!(create_user(&db, "b@rustmail.test", "B", "corta").await.is_err());
        assert!(u.is_admin, "el primer usuario es administrador");
        let b = create_user(&db, "b@rustmail.test", "B", "secreto456").await.unwrap();
        assert!(!b.is_admin);
        sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?").bind(&b.id).execute(&db).await.unwrap();
        assert!(authenticate(&db, "b@rustmail.test", "secreto456").await.unwrap().is_none());
    }
}
