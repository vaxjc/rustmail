//! Users, passwords (Argon2id) and sessions (random token; only its SHA-256 in the DB).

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
    anyhow::ensure!(password.chars().count() >= 8, "password must be at least 8 characters");
    anyhow::ensure!(password.len() <= 1024, "password is too long");
    Ok(())
}

/// Creates user and mailbox. The first user of the installation is an administrator.
pub async fn create_user(db: &Db, email: &str, name: &str, password: &str) -> anyhow::Result<User> {
    check_password(password)?;
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "name cannot be empty");
    let hash = hash_password(password)?;
    let mailbox_id = Directory::new(db.clone()).add_mailbox(email).await?;
    let id = util::new_id("usr");
    let email = util::normalize_address(email);
    let is_admin: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM users)").fetch_one(db).await?;
    sqlx::query("INSERT INTO users (id, email, name, password_hash, mailbox_id, created_at, is_admin) VALUES ($1, $2, $3, $4, $5, $6, $7)")
        .bind(&id)
        .bind(&email)
        .bind(name)
        .bind(hash)
        .bind(&mailbox_id)
        .bind(util::now())
        .bind(is_admin)
        .execute(db)
        .await?;
    // Their default calendar, where new events go.
    crate::calendars::default_calendar(db, &id).await?;
    Ok(User { id, email, name: name.to_string(), is_admin, mailbox_id })
}

pub async fn set_password(db: &Db, user_id: &str, password: &str) -> anyhow::Result<()> {
    check_password(password)?;
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2").bind(hash_password(password)?).bind(user_id).execute(db).await?;
    Ok(())
}

pub async fn password_matches(db: &Db, user_id: &str, password: &str) -> anyhow::Result<bool> {
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1").bind(user_id).fetch_optional(db).await?;
    Ok(hash.is_some_and(|h| verify_password(password, &h)))
}

/// Closes all of the user's sessions except `keep` (the current token, if it should be kept).
pub async fn revoke_sessions(db: &Db, user_id: &str, keep: Option<&str>) -> anyhow::Result<u64> {
    let keep = keep.map(token_hash).unwrap_or_default();
    Ok(sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash != $2")
        .bind(user_id)
        .bind(keep)
        .execute(db)
        .await?
        .rows_affected())
}

/// Checks credentials. If the user doesn't exist a hash is computed anyway, so the response time
/// doesn't reveal which addresses exist.
pub async fn authenticate(db: &Db, email: &str, password: &str) -> anyhow::Result<Option<User>> {
    let row: Option<(String, String, String, bool, String, String, bool)> =
        sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id, password_hash, disabled FROM users WHERE email = $1")
            .bind(util::normalize_address(email))
            .fetch_optional(db)
            .await?;
    match row {
        // A disabled account responds the same as a wrong password.
        Some((id, email, name, is_admin, mailbox_id, hash, disabled)) if verify_password(password, &hash) && !disabled => {
            sqlx::query("UPDATE users SET last_login_at = $1 WHERE id = $2").bind(util::now()).bind(&id).execute(db).await?;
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
    sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES ($1, $2, $3, $4)")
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
         WHERE s.token_hash = $1 AND s.expires_at > $2 AND u.disabled = FALSE",
    )
    .bind(token_hash(token))
    .bind(util::now())
    .fetch_optional(db)
    .await?)
}

pub async fn delete_session(db: &Db, token: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(token_hash(token)).execute(db).await?;
    Ok(())
}

pub async fn user_by_email(db: &Db, email: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE email = $1")
        .bind(util::normalize_address(email))
        .fetch_optional(db)
        .await?)
}

/// Result of [`set_admin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminChange {
    Changed,
    /// It already had that role.
    Unchanged,
    NotFound,
    /// It's the only active administrator: removing the role would leave no one to administer.
    LastAdmin,
}

/// Gives or removes the administrator role (the `rustmail promote` and `demote` commands, without the
/// web app). Never leaves the installation without an active administrator.
pub async fn set_admin(db: &Db, email: &str, admin: bool) -> anyhow::Result<AdminChange> {
    let mut tx = db.begin().await?;
    // Serializes concurrent changes of the role (two demotes at the same time).
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE").execute(&mut *tx).await?;
    let row: Option<(String, bool, bool)> = sqlx::query_as("SELECT id, is_admin, disabled FROM users WHERE email = $1")
        .bind(util::normalize_address(email))
        .fetch_optional(&mut *tx)
        .await?;
    let Some((id, is_admin, disabled)) = row else { return Ok(AdminChange::NotFound) };
    if is_admin == admin {
        return Ok(AdminChange::Unchanged);
    }
    if !admin && !disabled {
        let others: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE is_admin = TRUE AND disabled = FALSE AND id != $1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
        if others == 0 {
            return Ok(AdminChange::LastAdmin);
        }
    }
    sqlx::query("UPDATE users SET is_admin = $1 WHERE id = $2").bind(admin).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(AdminChange::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn login_and_sessions() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let u = create_user(&db, "Ana@RustMail.test", "Ana", "secreto123").await.unwrap();
        assert!(authenticate(&db, "ana@rustmail.test", "mala-clave").await.unwrap().is_none());
        let ok = authenticate(&db, "ana@rustmail.test", "secreto123").await.unwrap().unwrap();
        assert_eq!(ok.id, u.id);
        let token = create_session(&db, &u.id).await.unwrap();
        assert_eq!(user_for_session(&db, &token).await.unwrap().unwrap().email, "ana@rustmail.test");
        delete_session(&db, &token).await.unwrap();
        assert!(user_for_session(&db, &token).await.unwrap().is_none());
        assert!(create_user(&db, "b@rustmail.test", "B", "corta").await.is_err());
        assert!(u.is_admin, "the first user is an administrator");
        let b = create_user(&db, "b@rustmail.test", "B", "secreto456").await.unwrap();
        assert!(!b.is_admin);
        sqlx::query("UPDATE users SET disabled = TRUE WHERE id = $1").bind(&b.id).execute(&db).await.unwrap();
        assert!(authenticate(&db, "b@rustmail.test", "secreto456").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn promote_and_demote() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        create_user(&db, "ana@rustmail.test", "Ana", "secreto123").await.unwrap();
        create_user(&db, "bea@rustmail.test", "Bea", "secreto123").await.unwrap();
        assert_eq!(set_admin(&db, "nadie@rustmail.test", true).await.unwrap(), AdminChange::NotFound);
        assert_eq!(set_admin(&db, "ana@rustmail.test", false).await.unwrap(), AdminChange::LastAdmin);
        assert_eq!(set_admin(&db, "Bea@RustMail.test", true).await.unwrap(), AdminChange::Changed);
        assert_eq!(set_admin(&db, "bea@rustmail.test", true).await.unwrap(), AdminChange::Unchanged);
        assert_eq!(set_admin(&db, "ana@rustmail.test", false).await.unwrap(), AdminChange::Changed);
        assert!(!user_by_email(&db, "ana@rustmail.test").await.unwrap().unwrap().is_admin);
        // A disabled admin doesn't count as the one left.
        sqlx::query("UPDATE users SET disabled = TRUE WHERE email = 'ana@rustmail.test'").execute(&db).await.unwrap();
        set_admin(&db, "ana@rustmail.test", true).await.unwrap();
        assert_eq!(set_admin(&db, "bea@rustmail.test", false).await.unwrap(), AdminChange::LastAdmin);
    }
}
