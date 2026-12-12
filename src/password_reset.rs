//! Password recovery by email ("Forgot your password?" on the sign-in page).
//!
//! Each person may save a recovery address outside RustMail (Account settings). A request with the
//! account's email sends a link there with a random 32-byte token; the database keeps only its
//! SHA-256. The link lasts 30 minutes, works once, and a new request cancels the previous one.
//! Resetting the password closes every session, forgets trusted devices and pending sign-ins, and
//! leaves a notice in the mailbox. Two-step verification still applies on the next sign-in.
//!
//! The answer to a request is always the same, whether or not the account exists or has a recovery
//! address, and the email is sent in the background so the response time doesn't reveal it either.
//! Requests are limited per IP and per account (see `crate::security::limit_for`).

use crate::{db::Db, ingest::Ingestor, rules, security, users, util};

/// Lifetime of a reset link.
pub const TOKEN_SECS: i64 = 30 * 60;

pub async fn recovery_email(db: &Db, user_id: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar::<_, Option<String>>("SELECT recovery_email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .flatten())
}

/// Checks and normalises a recovery address: valid, and not the account's own address (it has to be
/// readable without signing in).
pub fn check_recovery_email(own: &str, email: &str) -> Result<String, &'static str> {
    let e = util::normalize_address(email);
    if !util::valid_address(&e) || e.len() > 254 {
        return Err("The recovery email isn't valid");
    }
    if e == util::normalize_address(own) {
        return Err("The recovery email must be a different address from this account's (one you can read if you can't sign in)");
    }
    Ok(e)
}

pub async fn set_recovery_email(db: &Db, user_id: &str, email: Option<&str>) -> anyhow::Result<()> {
    sqlx::query("UPDATE users SET recovery_email = $1 WHERE id = $2").bind(email).bind(user_id).execute(db).await?;
    // A link sent to the previous address no longer works.
    sqlx::query("DELETE FROM password_resets WHERE user_id = $1").bind(user_id).execute(db).await?;
    Ok(())
}

/// New reset token for the user (cancels the previous ones). Returns the token in clear (for the link).
pub async fn create_token(db: &Db, user_id: &str) -> anyhow::Result<String> {
    let token = security::random_token();
    let now = util::now();
    sqlx::query("DELETE FROM password_resets WHERE user_id = $1 OR expires_at <= $2").bind(user_id).bind(now).execute(db).await?;
    sqlx::query("INSERT INTO password_resets (token_hash, user_id, created_at, expires_at) VALUES ($1, $2, $3, $4)")
        .bind(security::sha256_hex(&token))
        .bind(user_id)
        .bind(now)
        .bind(now + TOKEN_SECS)
        .execute(db)
        .await?;
    Ok(token)
}

/// Is the token valid (unused and not expired)? Doesn't use it up.
pub async fn token_valid(db: &Db, token: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM password_resets r JOIN users u ON u.id = r.user_id
         WHERE r.token_hash = $1 AND r.used_at IS NULL AND r.expires_at > $2 AND u.disabled = FALSE)",
    )
    .bind(security::sha256_hex(token.trim()))
    .bind(util::now())
    .fetch_one(db)
    .await?)
}

/// Uses up the token (atomically: two requests with the same link can't both win). Returns the user.
pub async fn consume(db: &Db, token: &str) -> anyhow::Result<Option<users::User>> {
    let user_id: Option<String> = sqlx::query_scalar(
        "UPDATE password_resets SET used_at = $2 WHERE token_hash = $1 AND used_at IS NULL AND expires_at > $2 RETURNING user_id",
    )
    .bind(security::sha256_hex(token.trim()))
    .bind(util::now())
    .fetch_optional(db)
    .await?;
    let Some(user_id) = user_id else { return Ok(None) };
    sqlx::query("DELETE FROM password_resets WHERE user_id = $1").bind(&user_id).execute(db).await?;
    security::user_by_id(db, &user_id).await
}

/// After a reset: no session, trusted device or pending sign-in of before survives.
pub async fn after_reset(db: &Db, user_id: &str) -> anyhow::Result<()> {
    users::revoke_sessions(db, user_id, None).await?;
    security::revoke_trusted(db, user_id).await?;
    sqlx::query("DELETE FROM pending_logins WHERE user_id = $1").bind(user_id).execute(db).await?;
    Ok(())
}

/// Sends the link to the recovery address (through the outgoing queue, or the inbound one if the
/// address belongs to the organization).
pub async fn send_link(ing: &Ingestor, user: &users::User, to: &str, base_url: &str, token: &str) -> anyhow::Result<()> {
    let domain = util::domain_of(&user.email).unwrap_or_else(|| "localhost".into());
    let from = format!("no-reply@{domain}");
    // In the fragment: it never reaches server logs or a `Referer`.
    let link = format!("{}/reset-password#{token}", base_url.trim_end_matches('/'));
    let minutes = TOKEN_SECS / 60;
    let text = format!(
        "Hi {},\n\nSomeone asked to reset the password of the RustMail account {}.\n\nTo choose a new password, open this link within {minutes} minutes:\n{link}\n\nThe link works only once. Resetting the password signs out every device.\nIf it wasn't you, ignore this email: your password stays the same.",
        user.name, user.email
    );
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let html = format!(
        "<div style=\"font-family:system-ui,sans-serif;line-height:1.5\"><p>Hi {},</p><p>Someone asked to reset the password of the RustMail account <b>{}</b>.</p><p><a href=\"{}\">Choose a new password</a> (the link lasts {minutes} minutes and works only once). Resetting the password signs out every device.</p><p>If it wasn't you, ignore this email: your password stays the same.</p></div>",
        esc(&user.name),
        esc(&user.email),
        esc(&link)
    );
    let raw = rules::build_mime(
        "RustMail",
        &from,
        to,
        "Reset your RustMail password",
        &text,
        Some(&html),
        None,
        &[("Auto-Submitted", "auto-generated")],
    )?;
    rules::dispatch_raw(ing, &from, &raw, &[to.to_string()]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_address_rules() {
        assert_eq!(check_recovery_email("ana@empresa.com", " Ana.Personal@Example.org ").unwrap(), "ana.personal@example.org");
        assert!(check_recovery_email("ana@empresa.com", "ANA@empresa.com").is_err());
        assert!(check_recovery_email("ana@empresa.com", "not an address").is_err());
    }

    #[tokio::test]
    async fn tokens_are_single_use_and_expire() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let u = users::create_user(&db, "ana@empresa.com", "Ana", "secreto123").await.unwrap();
        let first = create_token(&db, &u.id).await.unwrap();
        let second = create_token(&db, &u.id).await.unwrap();
        assert!(!token_valid(&db, &first).await.unwrap(), "a new request cancels the previous link");
        assert!(token_valid(&db, &second).await.unwrap());
        let stored: String = sqlx::query_scalar("SELECT token_hash FROM password_resets").fetch_one(&db).await.unwrap();
        assert_ne!(stored, second, "only the hash is stored");
        assert_eq!(consume(&db, &second).await.unwrap().unwrap().id, u.id);
        assert!(consume(&db, &second).await.unwrap().is_none(), "single-use");

        let t = create_token(&db, &u.id).await.unwrap();
        sqlx::query("UPDATE password_resets SET expires_at = $1").bind(util::now() - 1).execute(&db).await.unwrap();
        assert!(!token_valid(&db, &t).await.unwrap());
        assert!(consume(&db, &t).await.unwrap().is_none(), "expired");

        let t = create_token(&db, &u.id).await.unwrap();
        set_recovery_email(&db, &u.id, Some("ana@example.org")).await.unwrap();
        assert!(!token_valid(&db, &t).await.unwrap(), "changing the recovery address cancels the link");
        assert_eq!(recovery_email(&db, &u.id).await.unwrap().as_deref(), Some("ana@example.org"));
    }
}
