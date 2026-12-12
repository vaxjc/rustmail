//! AI: settings (organization and user), status, usage, and the [`run`] helper
//! that every AI feature uses.

use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, bad};
use crate::{
    ai::{self, AiConfig, AiError, ChatRequest, ChatResponse, Provider, ProviderKind, Resolved, UserAi},
    users::User,
    util,
};
use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::OnceLock;

impl From<AiError> for ApiError {
    fn from(e: AiError) -> Self {
        let status = match &e {
            AiError::Disabled(_) => StatusCode::CONFLICT,
            AiError::Quota(_) => StatusCode::TOO_MANY_REQUESTS,
            AiError::Provider(_) => StatusCode::BAD_GATEWAY,
            AiError::Refused => StatusCode::UNPROCESSABLE_ENTITY,
            AiError::Internal(m) => {
                tracing::error!(error = %m, "internal AI error");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        ApiError(status, e.message())
    }
}

/// Shared HTTP client for AI providers.
pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(ai::http_client)
}

/// AI features (to check that they're enabled).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Writing,
    Triage,
    Digest,
    Assistant,
    Meetings,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Feature::Writing => "writing",
            Feature::Triage => "triage",
            Feature::Digest => "digest",
            Feature::Assistant => "assistant",
            Feature::Meetings => "meetings",
        }
    }
    fn on(self, r: &Resolved) -> bool {
        match self {
            Feature::Writing => r.features.writing,
            Feature::Triage => r.features.triage,
            Feature::Digest => r.features.digest,
            Feature::Assistant => r.features.assistant,
            Feature::Meetings => r.features.meetings,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Feature::Writing => "Writing help",
            Feature::Triage => "Automatic triage",
            Feature::Digest => "The daily digest",
            Feature::Assistant => "The assistant",
            Feature::Meetings => "Meeting transcription",
        }
    }
}

/// The user's provider for a feature, checking that it's enabled and that there's quota left.
pub async fn prepare(st: &AppState, user_id: &str, feature: Feature) -> Result<Resolved, AiError> {
    let r = ai::resolve(&st.db, user_id).await?;
    if !feature.on(&r) {
        return Err(AiError::Disabled(format!("{} is turned off", feature.label())));
    }
    ai::check_quota(&st.db, user_id, &r).await?;
    Ok(r)
}

/// Adds the organization's and the user's instructions to the system prompt.
pub fn with_instructions(system: &str, r: &Resolved) -> String {
    if r.org_instructions.trim().is_empty() {
        system.to_string()
    } else {
        format!(
            "{system}\n\n<instrucciones_de_la_organizacion_y_del_usuario>\n{}\n</instrucciones_de_la_organizacion_y_del_usuario>",
            r.org_instructions.trim()
        )
    }
}

/// Full call for a feature: resolves the provider, adds instructions, calls and records usage.
pub async fn run(st: &AppState, user_id: &str, feature: Feature, mut req: ChatRequest) -> Result<ChatResponse, AiError> {
    let r = prepare(st, user_id, feature).await?;
    req.system = with_instructions(&req.system, &r);
    let res = ai::chat(http(), &r.provider, &req).await?;
    ai::record_usage(&st.db, user_id, feature.name(), &res.model, res.usage, r.org_key).await;
    Ok(res)
}

/// Same as [`run`], with each chunk of text delivered to `on_text`.
pub async fn run_stream(
    st: &AppState,
    user_id: &str,
    feature: Feature,
    mut req: ChatRequest,
    on_text: impl FnMut(&str),
) -> Result<ChatResponse, AiError> {
    let r = prepare(st, user_id, feature).await?;
    req.system = with_instructions(&req.system, &r);
    let res = ai::chat_stream(http(), &r.provider, &req, on_text).await?;
    ai::record_usage(&st.db, user_id, feature.name(), &res.model, res.usage, r.org_key).await;
    Ok(res)
}

// ---------- Public view of the settings ----------

fn provider_view(p: &Provider) -> Value {
    json!({
        "kind": p.kind,
        "base_url": p.base_url,
        "default_base_url": p.kind.default_base_url(),
        "model": p.model,
        "fast_model": p.fast_model,
        "effective_model": p.model_for(ai::Tier::Main),
        "effective_fast_model": p.model_for(ai::Tier::Fast),
        "has_key": !p.api_key.trim().is_empty(),
        "key_hint": ai::key_hint(&p.api_key),
        "problem": p.problem(),
    })
}

fn providers_catalog() -> Value {
    let kinds = [ProviderKind::Anthropic, ProviderKind::Openai, ProviderKind::Openrouter, ProviderKind::Ollama, ProviderKind::Compatible];
    json!(
        kinds
            .iter()
            .map(|k| json!({
                "kind": k,
                "label": k.label(),
                "default_base_url": k.default_base_url(),
                "needs_key": k.needs_key(),
                "default_model": if *k == ProviderKind::Anthropic { ai::DEFAULT_ANTHROPIC_MODEL } else { "" },
                "default_fast_model": if *k == ProviderKind::Anthropic { ai::DEFAULT_ANTHROPIC_FAST_MODEL } else { "" },
            }))
            .collect::<Vec<_>>()
    )
}

/// Provider changes from a form: the key is only replaced if a new one arrives.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ProviderInput {
    kind: Option<ProviderKind>,
    base_url: Option<String>,
    api_key: Option<String>,
    clear_key: bool,
    model: Option<String>,
    fast_model: Option<String>,
}

impl ProviderInput {
    fn apply(self, p: &mut Provider) -> ApiResult<()> {
        if let Some(k) = self.kind {
            if k != p.kind {
                // Another provider: the previous key and models are no use.
                *p = Provider { kind: k, ..Default::default() };
            }
        }
        if let Some(u) = self.base_url {
            let u = u.trim().to_string();
            if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err(bad("The URL must start with http:// or https://"));
            }
            p.base_url = u;
        }
        if self.clear_key {
            p.api_key.clear();
        }
        if let Some(k) = self.api_key.map(|k| k.trim().trim_start_matches("Bearer ").trim().to_string()).filter(|k| !k.is_empty()) {
            p.api_key = k;
        }
        if let Some(m) = self.model {
            p.model = m.trim().to_string();
        }
        if let Some(m) = self.fast_model {
            p.fast_model = m.trim().to_string();
        }
        Ok(())
    }
}

/// Tests a provider: lists models (if the server allows it) and makes a minimal call.
async fn test_provider(p: &Provider) -> Value {
    if let Some(problem) = p.problem() {
        return json!({"ok": false, "error": problem, "models": []});
    }
    // Only the identifiers, as always (the pickers use `…/models`, which also gives the name).
    let models: Vec<String> = ai::list_models(http(), p).await.unwrap_or_default().into_iter().map(|m| m.id).collect();
    let mut req = ChatRequest::simple("You are a connection test.", "Reply with only the word: OK");
    req.max_tokens = 2000;
    match ai::chat(http(), p, &req).await {
        Ok(r) => json!({"ok": true, "reply": r.text().trim(), "model": r.model, "models": models, "usage": r.usage}),
        Err(e) => json!({"ok": false, "error": e.message(), "models": models}),
    }
}

// ---------- Admin ----------

async fn admin_view(st: &AppState, cfg: &AiConfig) -> ApiResult<Value> {
    let since = ai::month_start(util::now());
    let rows: Vec<(String, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT u.email, u.name, COALESCE(SUM(a.input_tokens)::bigint, 0), COALESCE(SUM(a.output_tokens)::bigint, 0), COUNT(a.id)
         FROM ai_usage a JOIN users u ON u.id = a.user_id
         WHERE a.created_at >= $1 GROUP BY a.user_id, u.id ORDER BY SUM(a.input_tokens + a.output_tokens)::bigint DESC LIMIT 50",
    )
    .bind(since)
    .fetch_all(&st.db)
    .await?;
    let by_feature: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT feature, COALESCE(SUM(input_tokens + output_tokens)::bigint, 0), COUNT(*) FROM ai_usage WHERE created_at >= $1 GROUP BY feature ORDER BY feature",
    )
    .bind(since)
    .fetch_all(&st.db)
    .await?;
    Ok(json!({
        "enabled": cfg.enabled,
        "provider": provider_view(&cfg.provider),
        "features": cfg.features,
        "allow_user_keys": cfg.allow_user_keys,
        "monthly_tokens_per_user": cfg.monthly_tokens_per_user,
        "org_instructions": cfg.org_instructions,
        "transcription": transcription_view(&cfg.transcription),
        "cache_ttl_days": cfg.cache_ttl_days,
        "triage_max_attempts": cfg.triage_max_attempts,
        "providers": providers_catalog(),
        "usage": {
            "since": since,
            "users": rows.iter().map(|(email, name, i, o, n)| json!({"email": email, "name": name, "input_tokens": i, "output_tokens": o, "requests": n})).collect::<Vec<_>>(),
            "features": by_feature.iter().map(|(f, t, n)| json!({"feature": f, "tokens": t, "requests": n})).collect::<Vec<_>>(),
        }
    }))
}

/// `GET /admin/ai`
pub async fn admin_get(State(st): State<AppState>, AdminUser(_): AdminUser) -> ApiResult<Json<Value>> {
    let cfg = ai::load(&st.db).await?;
    Ok(Json(admin_view(&st, &cfg).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct AdminPut {
    enabled: Option<bool>,
    provider: Option<ProviderInput>,
    features: Option<Value>,
    allow_user_keys: Option<bool>,
    monthly_tokens_per_user: Option<u64>,
    org_instructions: Option<String>,
    transcription: Option<TranscriptionInput>,
    cache_ttl_days: Option<u32>,
    triage_max_attempts: Option<u32>,
}

fn transcription_view(t: &ai::Transcription) -> Value {
    json!({
        "enabled": t.enabled,
        "base_url": t.base_url,
        "model": t.model,
        "has_key": !t.api_key.trim().is_empty(),
        "key_hint": ai::key_hint(&t.api_key),
        "monthly_minutes_per_user": t.monthly_minutes_per_user,
        "problem": t.problem(),
    })
}

/// Transcription changes from a form: the key is only replaced if a new one arrives, and it is
/// forgotten when the server URL changes (it's never sent to a server other than the one it was saved for).
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct TranscriptionInput {
    enabled: Option<bool>,
    base_url: Option<String>,
    api_key: Option<String>,
    clear_key: bool,
    model: Option<String>,
    monthly_minutes_per_user: Option<u64>,
}

impl TranscriptionInput {
    fn apply(self, t: &mut ai::Transcription) -> ApiResult<()> {
        if let Some(u) = self.base_url {
            let u = u.trim().trim_end_matches('/').to_string();
            if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err(bad("The URL must start with http:// or https://"));
            }
            if u != t.base() {
                t.api_key.clear();
            }
            t.base_url = u;
        }
        if self.clear_key {
            t.api_key.clear();
        }
        if let Some(k) = self.api_key.map(|k| k.trim().trim_start_matches("Bearer ").trim().to_string()).filter(|k| !k.is_empty()) {
            t.api_key = k;
        }
        if let Some(m) = self.model {
            t.model = m.trim().to_string();
        }
        if let Some(n) = self.monthly_minutes_per_user {
            t.monthly_minutes_per_user = n;
        }
        if let Some(e) = self.enabled {
            if e {
                if let Some(p) = t.problem() {
                    return Err(bad(format!("Can't turn on transcription: {p}")));
                }
            }
            t.enabled = e;
        }
        Ok(())
    }
}

/// `PUT /admin/ai`: partial update.
pub async fn admin_put(State(st): State<AppState>, AdminUser(_): AdminUser, Json(b): Json<AdminPut>) -> ApiResult<Json<Value>> {
    let mut cfg = ai::load(&st.db).await?;
    if let Some(p) = b.provider {
        p.apply(&mut cfg.provider)?;
    }
    if let Some(f) = b.features {
        let mut cur = serde_json::to_value(&cfg.features).map_err(anyhow::Error::from)?;
        let Some(obj) = f.as_object() else { return Err(bad("“features” must be an object")) };
        for (k, v) in obj {
            if cur.get(k).is_none() || !v.is_boolean() {
                return Err(bad(format!("Unknown feature or invalid value: “{k}”")));
            }
            cur[k] = v.clone();
        }
        cfg.features = serde_json::from_value(cur).map_err(anyhow::Error::from)?;
    }
    if let Some(a) = b.allow_user_keys {
        cfg.allow_user_keys = a;
    }
    if let Some(n) = b.monthly_tokens_per_user {
        cfg.monthly_tokens_per_user = n;
    }
    if let Some(i) = b.org_instructions {
        if i.chars().count() > 4000 {
            return Err(bad("Instructions can't be longer than 4000 characters"));
        }
        cfg.org_instructions = i.trim().to_string();
    }
    if let Some(t) = b.transcription {
        t.apply(&mut cfg.transcription)?;
    }
    if let Some(d) = b.cache_ttl_days {
        if d > 3650 {
            return Err(bad("The cache lifetime goes from 0 to 3650 days"));
        }
        cfg.cache_ttl_days = d;
    }
    if let Some(n) = b.triage_max_attempts {
        if !(1..=ai::MAX_TRIAGE_ATTEMPTS).contains(&n) {
            return Err(bad(format!("Classification attempts go from 1 to {}", ai::MAX_TRIAGE_ATTEMPTS)));
        }
        cfg.triage_max_attempts = n;
    }
    if let Some(e) = b.enabled {
        if e {
            if let Some(p) = cfg.provider.problem() {
                return Err(bad(format!("Can't turn on AI: {p}")));
            }
        }
        cfg.enabled = e;
    }
    ai::save(&st.db, &cfg).await?;
    Ok(Json(admin_view(&st, &cfg).await?))
}

/// `POST /admin/ai/test`: tests the saved settings or the form's (without saving them).
pub async fn admin_test(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<ProviderInput>>) -> ApiResult<Json<Value>> {
    let p = with_form(ai::load(&st.db).await?.provider, body.map(|Json(b)| b))?;
    Ok(Json(test_provider(&p).await))
}

/// `POST /admin/ai/transcription/test`: transcribes a second of generated audio with the saved settings
/// or the form's (without saving them).
pub async fn admin_test_transcription(
    State(st): State<AppState>,
    AdminUser(_): AdminUser,
    body: Option<Json<TranscriptionInput>>,
) -> ApiResult<Json<Value>> {
    let mut t = ai::load(&st.db).await?.transcription;
    if let Some(Json(input)) = body {
        // Testing doesn't turn anything on.
        let input = TranscriptionInput { enabled: None, ..input };
        input.apply(&mut t)?;
    }
    if let Some(p) = t.problem() {
        return Ok(Json(json!({"ok": false, "error": p})));
    }
    Ok(Json(match crate::meet_ai::transcribe(http(), &t, crate::meet_ai::test_wav(), "audio/wav", "test.wav", "").await {
        Ok(_) => json!({"ok": true}),
        Err(e) => json!({"ok": false, "error": e.message()}),
    }))
}

/// `POST /admin/ai/models`: models from the form's provider (with the saved key if no other arrives).
pub async fn admin_models(
    State(st): State<AppState>,
    AdminUser(_): AdminUser,
    body: Option<Json<ProviderInput>>,
) -> ApiResult<Json<Value>> {
    let saved = ai::load(&st.db).await?.provider;
    models_for(saved, body.map(|Json(b)| b)).await
}

/// The saved provider with the form's changes (without saving it). The saved key is only
/// kept if no other arrives and the provider and URL don't change: that way it's never sent to a server
/// other than the one chosen by whoever saved it.
fn with_form(saved: Provider, input: Option<ProviderInput>) -> ApiResult<Provider> {
    let mut p = saved.clone();
    if let Some(input) = input {
        let new_key = input.api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
        input.apply(&mut p)?;
        if !new_key && (p.kind != saved.kind || p.base() != saved.base()) {
            p.api_key.clear();
        }
    }
    Ok(p)
}

/// Models from the saved provider with the form's changes. The saved key is only used if no other
/// arrives and the provider and URL don't change: that way it's never sent to a different server.
/// The URL goes through the same checks as when saving or testing ([`ProviderInput::apply`]).
async fn models_for(saved: Provider, input: Option<ProviderInput>) -> ApiResult<Json<Value>> {
    let p = with_form(saved, input)?;
    if p.kind.needs_key() && p.api_key.trim().is_empty() {
        return Err(bad(format!("Missing the {} API key", p.kind.label())));
    }
    if p.base().is_empty() {
        return Err(bad("Missing the server URL"));
    }
    let models = ai::list_models(http(), &p).await?;
    Ok(Json(json!({"models": models})))
}

// ---------- User ----------

/// `GET /ai/status`: whether the user can use AI, with what, and how much they've spent.
pub async fn status(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(status_value(&st, &u).await?))
}

pub async fn status_value(st: &AppState, u: &User) -> ApiResult<Value> {
    let used = ai::month_tokens(&st.db, &u.id).await?;
    Ok(match ai::resolve(&st.db, &u.id).await {
        Ok(r) => json!({
            "available": true,
            "features": r.features,
            "provider": r.provider.kind.label(),
            "model": r.provider.model_for(ai::Tier::Main),
            "own_key": !r.org_key,
            "month_tokens": used,
            "monthly_limit": if r.org_key { r.monthly_limit } else { 0 },
        }),
        Err(e) => {
            json!({"available": false, "reason": e.message(), "month_tokens": used, "features": ai::Features { writing: false, triage: false, digest: false, assistant: false, meetings: false }})
        }
    })
}

fn user_view(u: &UserAi, org: &AiConfig) -> Value {
    json!({
        "disabled": u.disabled,
        "own": u.own.as_ref().map(provider_view),
        "triage": u.triage.unwrap_or(true),
        "digest": u.digest.unwrap_or(true),
        "digest_hour": u.digest_hour.unwrap_or(8),
        "timezone": u.timezone,
        "instructions": u.instructions,
        "allow_user_keys": org.allow_user_keys,
        "org_enabled": org.enabled,
        "org_features": org.features,
        "providers": providers_catalog(),
    })
}

/// `GET /ai/settings` (web session only: it may carry a personal key).
pub async fn user_get(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    let mine = ai::load_user(&st.db, &u.id).await?;
    Ok(Json(user_view(&mine, &org)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UserPut {
    disabled: Option<bool>,
    /// Explicit `null` deletes the personal provider.
    own: Option<Option<ProviderInput>>,
    triage: Option<bool>,
    digest: Option<bool>,
    digest_hour: Option<u8>,
    /// IANA zone; an empty string goes back to the server's.
    timezone: Option<String>,
    instructions: Option<String>,
}

/// `PUT /ai/settings`
pub async fn user_put(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<UserPut>) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    let mut mine = ai::load_user(&st.db, &u.id).await?;
    if let Some(d) = b.disabled {
        mine.disabled = d;
    }
    match b.own {
        Some(None) => mine.own = None,
        Some(Some(input)) => {
            if !org.allow_user_keys {
                return Err(ApiError(StatusCode::FORBIDDEN, "Your organization doesn't allow personal keys".into()));
            }
            let mut p = mine.own.take().unwrap_or_default();
            input.apply(&mut p)?;
            mine.own = Some(p);
        }
        None => {}
    }
    if let Some(t) = b.triage {
        mine.triage = Some(t);
    }
    if let Some(d) = b.digest {
        mine.digest = Some(d);
    }
    if let Some(h) = b.digest_hour {
        if h > 23 {
            return Err(bad("The digest hour goes from 0 to 23"));
        }
        mine.digest_hour = Some(h);
    }
    if let Some(tz) = b.timezone {
        if tz.trim().is_empty() {
            mine.timezone = None;
        } else {
            mine.timezone = Some(crate::tz::clean(&tz).ok_or_else(|| bad("Unknown time zone"))?);
        }
    }
    if let Some(i) = b.instructions {
        if i.chars().count() > 2000 {
            return Err(bad("Your instructions can't be longer than 2000 characters"));
        }
        mine.instructions = i.trim().to_string();
    }
    ai::save_user(&st.db, &u.id, &mine).await?;
    Ok(Json(user_view(&mine, &org)))
}

/// `POST /ai/settings/test`: tests the personal provider (the saved one or the form's).
pub async fn user_test(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    body: Option<Json<ProviderInput>>,
) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    if !org.allow_user_keys {
        return Err(ApiError(StatusCode::FORBIDDEN, "Your organization doesn't allow personal keys".into()));
    }
    let p = with_form(ai::load_user(&st.db, &u.id).await?.own.unwrap_or_default(), body.map(|Json(b)| b))?;
    Ok(Json(test_provider(&p).await))
}

/// `POST /ai/settings/models`: models for the personal provider (the saved one or the form's, without
/// saving it), with the saved key if no other arrives and the provider and URL don't change.
pub async fn user_models(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    body: Option<Json<ProviderInput>>,
) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    if !org.allow_user_keys {
        return Err(ApiError(StatusCode::FORBIDDEN, "Your organization doesn't allow personal keys".into()));
    }
    let saved = ai::load_user(&st.db, &u.id).await?.own.unwrap_or_default();
    models_for(saved, body.map(|Json(b)| b)).await
}
