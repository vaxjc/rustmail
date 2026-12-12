//! Password recovery by email (see `crate::password_reset`): the recovery address in Account
//! settings, "Forgot your password?" and the reset link.

use super::{ApiError, ApiResult, AppState, CurrentUser, bad, ok, security::Client};
use crate::{password_reset as pr, security as sec, users, util};
use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

const INVALID_LINK: &str = "This link isn't valid or has expired. Ask for a new one from the sign-in page.";
const TOO_MANY: &str = "Too many requests. Try again later.";

#[derive(Deserialize)]
pub struct RecoveryEmailBody {
    /// `null` or empty: remove it.
    #[serde(default)]
    email: Option<String>,
    password: String,
}

/// Saves (or removes) the recovery address. Asks for the password: whoever controls this address can
/// take over the account.
pub async fn set_recovery_email(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Json(b): Json<RecoveryEmailBody>,
) -> ApiResult<Json<Value>> {
    if !users::password_matches(&st.db, &u.id, &b.password).await? {
        return Err(bad("The password is incorrect"));
    }
    let email = match b.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        Some(e) => Some(pr::check_recovery_email(&u.email, e).map_err(bad)?),
        None => None,
    };
    pr::set_recovery_email(&st.db, &u.id, email.as_deref()).await?;
    sec::record_event(&st.db, &u.id, None, if email.is_some() { "recovery_email_set" } else { "recovery_email_removed" }, &client).await?;
    let text = match &email {
        Some(e) => format!(
            "Hi {},\n\nThe recovery email of your RustMail account is now {e} ({}). Password reset links will be sent there.\n\nIf it wasn't you, change your password and the recovery email in Account settings → Security.",
            u.name,
            sec::when_text(util::now())
        ),
        None => format!(
            "Hi {},\n\nThe recovery email of your RustMail account has been removed ({}). If you forget your password, an admin of your organization will have to reset it.",
            u.name,
            sec::when_text(util::now())
        ),
    };
    if let Err(e) = sec::notify(&st.ing, &u, "Recovery email changed", &text).await {
        tracing::warn!(error = %e, "couldn't deliver the security notice");
    }
    Ok(Json(json!({"ok": true, "recovery_email": email})))
}

#[derive(Deserialize)]
pub struct ForgotBody {
    email: String,
}

/// "Forgot your password?": always the same answer (the account may not exist, be deactivated or
/// have no recovery address). Limited per IP (429) and per account (silently).
pub async fn forgot_password(State(st): State<AppState>, Client(client): Client, Json(b): Json<ForgotBody>) -> ApiResult<Json<Value>> {
    let email = util::normalize_address(&b.email);
    if !util::valid_address(&email) {
        return Err(bad("Enter a valid email"));
    }
    let ip_key = client.ip.as_deref().map(|i| format!("reset-ip:{i}"));
    if sec::throttled(&st.db, &ip_key.iter().cloned().collect::<Vec<_>>()).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    let acct_key = format!("reset-acct:{email}");
    let account_limited = sec::throttled(&st.db, std::slice::from_ref(&acct_key)).await?;
    let mut keys = vec![acct_key];
    keys.extend(ip_key);
    sec::record_failure(&st.db, &keys).await?;
    if !account_limited {
        // In the background: the response time doesn't depend on whether the account exists.
        let st2 = st.clone();
        tokio::spawn(async move {
            if let Err(e) = send_reset(&st2, &email, &client).await {
                tracing::warn!(error = %e, "couldn't send the password reset link");
            }
        });
    }
    Ok(ok())
}

async fn send_reset(st: &AppState, email: &str, client: &sec::ClientInfo) -> anyhow::Result<()> {
    let Some(user) = users::user_by_email(&st.db, email).await? else { return Ok(()) };
    let Some(user) = sec::user_by_id(&st.db, &user.id).await? else { return Ok(()) };
    let Some(to) = pr::recovery_email(&st.db, &user.id).await? else {
        sec::record_event(&st.db, &user.id, None, "password_reset_no_recovery_email", client).await?;
        return Ok(());
    };
    let token = pr::create_token(&st.db, &user.id).await?;
    pr::send_link(&st.ing, &user, &to, &st.cfg.base_url, &token).await?;
    sec::record_event(&st.db, &user.id, None, "password_reset_requested", client).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct TokenBody {
    token: String,
}

/// Is the link still valid? (So the page can say so before the new password is typed.)
pub async fn check_reset_token(State(st): State<AppState>, Json(b): Json<TokenBody>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"valid": b.token.len() <= 200 && pr::token_valid(&st.db, &b.token).await?})))
}

#[derive(Deserialize)]
pub struct ResetBody {
    token: String,
    password: String,
}

/// Sets the new password with the link's token. Closes every session (none is opened here).
pub async fn reset_password(State(st): State<AppState>, Client(client): Client, Json(b): Json<ResetBody>) -> ApiResult<Json<Value>> {
    users::check_password(&b.password).map_err(|e| bad(e.to_string()))?;
    let ip_keys: Vec<String> = sec::ip_key(client.ip.as_deref()).into_iter().collect();
    if sec::throttled(&st.db, &ip_keys).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    let user = if b.token.len() <= 200 { pr::consume(&st.db, &b.token).await? } else { None };
    let Some(user) = user else {
        sec::record_failure(&st.db, &ip_keys).await?;
        return Err(bad(INVALID_LINK));
    };
    users::set_password(&st.db, &user.id, &b.password).await?;
    // Vault/PGP: like a reset by an admin, the key wrapped with the old password no longer opens.
    crate::vault::on_admin_password_reset(&st.db, &user.id).await?;
    pr::after_reset(&st.db, &user.id).await?;
    sec::clear_failures(&st.db, &sec::account_key(&user.email)).await?;
    sec::record_event(&st.db, &user.id, None, "password_reset_by_email", &client).await?;
    let text = format!(
        "Hi {},\n\nThe password of your RustMail account was reset with a link sent to your recovery email ({}). Every device has been signed out.\n\nIf it wasn't you, contact an admin of your organization right away.",
        user.name,
        sec::when_text(util::now())
    );
    if let Err(e) = sec::notify(&st.ing, &user, "Your password was reset", &text).await {
        tracing::warn!(error = %e, "couldn't deliver the security notice");
    }
    Ok(Json(json!({"ok": true, "email": user.email})))
}
