//! AI layer: language model providers, configuration and usage.
//!
//! Two API formats:
//! - **Anthropic** (Claude): native Messages API (`/v1/messages`).
//! - **OpenAI-compatible** (`/chat/completions`): OpenAI, OpenRouter, Ollama and any
//!   compatible server (LM Studio, vLLM, Groq, Mistral…).
//!
//! The rest of RustMail speaks its own neutral format ([`ChatRequest`] / [`ChatResponse`]);
//! this module translates it for each provider, with or without *streaming*.

use crate::{db::Db, settings, util};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// Key in the `settings` table with the organization's configuration.
pub const SETTINGS_KEY: &str = "ai";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-opus-5-5";
pub const DEFAULT_ANTHROPIC_FAST_MODEL: &str = "claude-haiku-5-5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    #[default]
    Anthropic,
    Openai,
    Openrouter,
    Ollama,
    /// Any server with the OpenAI API (`base_url` required).
    Compatible,
}

impl ProviderKind {
    pub fn default_base_url(self) -> &'static str {
        match self {
            ProviderKind::Anthropic => "https://api.anthropic.com",
            ProviderKind::Openai => "https://api.openai.com/v1",
            ProviderKind::Openrouter => "https://openrouter.ai/api/v1",
            ProviderKind::Ollama => "http://localhost:11434/v1",
            ProviderKind::Compatible => "",
        }
    }
    pub fn needs_key(self) -> bool {
        !matches!(self, ProviderKind::Ollama | ProviderKind::Compatible)
    }
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::Anthropic => "Anthropic (Claude)",
            ProviderKind::Openai => "OpenAI",
            ProviderKind::Openrouter => "OpenRouter",
            ProviderKind::Ollama => "Ollama",
            ProviderKind::Compatible => "OpenAI-compatible",
        }
    }
}

/// AI features that can be turned on or off separately.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Features {
    /// Draft, rewrite, reply, translate and summarize.
    pub writing: bool,
    /// Classify incoming mail (priority, suggested labels, short summary).
    pub triage: bool,
    /// Daily summary by email.
    pub digest: bool,
    /// Assistant with tools (chat).
    pub assistant: bool,
    /// Meeting transcription and analysis (also needs a transcription service, see [`Transcription`]).
    pub meetings: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self { writing: true, triage: true, digest: true, assistant: true, meetings: true }
    }
}

/// Speech-to-text service for meetings: any server with the OpenAI `/audio/transcriptions` API
/// (OpenAI, Groq, or a Whisper server of your own so the audio never leaves your network).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Transcription {
    pub enabled: bool,
    /// For example `https://api.openai.com/v1`.
    pub base_url: String,
    /// Empty for servers without authentication (a local Whisper).
    pub api_key: String,
    pub model: String,
    /// Minutes of audio per user per month (counted for whoever starts the transcription); 0 = unlimited.
    pub monthly_minutes_per_user: u64,
}

impl Transcription {
    pub fn base(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }
    /// Configuration problems, for the admin; `None` if it can be used.
    pub fn problem(&self) -> Option<String> {
        if self.base().is_empty() {
            return Some("The transcription server URL is missing".into());
        }
        if self.model.trim().is_empty() {
            return Some("Choose a transcription model".into());
        }
        None
    }
}

/// Provider and models.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Provider {
    pub kind: ProviderKind,
    /// Empty = the provider's.
    pub base_url: String,
    pub api_key: String,
    /// Main model (drafting, assistant).
    pub model: String,
    /// Fast, cheap model for bulk tasks (classifying incoming mail). Empty = the main one.
    pub fast_model: String,
}

impl Provider {
    pub fn base(&self) -> String {
        let b = if self.base_url.trim().is_empty() { self.kind.default_base_url() } else { self.base_url.trim() };
        b.trim_end_matches('/').to_string()
    }
    pub fn model_for(&self, tier: Tier) -> String {
        let main =
            if self.model.trim().is_empty() && self.kind == ProviderKind::Anthropic { DEFAULT_ANTHROPIC_MODEL } else { self.model.trim() };
        match tier {
            Tier::Main => main.to_string(),
            Tier::Fast => {
                if !self.fast_model.trim().is_empty() {
                    self.fast_model.trim().to_string()
                } else if self.kind == ProviderKind::Anthropic && self.model.trim().is_empty() {
                    DEFAULT_ANTHROPIC_FAST_MODEL.to_string()
                } else {
                    main.to_string()
                }
            }
        }
    }
    /// Configuration problems, for the user; `None` if it can be used.
    pub fn problem(&self) -> Option<String> {
        if self.kind.needs_key() && self.api_key.trim().is_empty() {
            return Some(format!("The {} API key is missing", self.kind.label()));
        }
        if self.base().is_empty() {
            return Some("The server URL is missing".into());
        }
        if self.kind != ProviderKind::Anthropic && self.model.trim().is_empty() {
            return Some("Choose a model".into());
        }
        None
    }
}

/// Organization configuration (`settings.ai`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider: Provider,
    pub features: Features,
    /// Users can use their own key instead of the organization's.
    pub allow_user_keys: bool,
    /// Tokens (input + output) per user per month with the organization's key; 0 = unlimited.
    pub monthly_tokens_per_user: u64,
    /// Fixed instructions added to every request (company tone, language…).
    pub org_instructions: String,
    /// Speech-to-text for meetings.
    pub transcription: Transcription,
    /// Days a saved summary, translation or list of actions is reused (0 = until the message changes).
    pub cache_ttl_days: u32,
    /// Classification attempts per message when the provider fails (retried by the job queue).
    pub triage_max_attempts: u32,
}

/// Defaults of [`AiConfig::cache_ttl_days`] and [`AiConfig::triage_max_attempts`].
pub const DEFAULT_CACHE_TTL_DAYS: u32 = 30;
pub const DEFAULT_TRIAGE_ATTEMPTS: u32 = 4;
pub const MAX_TRIAGE_ATTEMPTS: u32 = 10;

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: Provider::default(),
            features: Features::default(),
            allow_user_keys: true,
            monthly_tokens_per_user: 0,
            org_instructions: String::new(),
            transcription: Transcription::default(),
            cache_ttl_days: DEFAULT_CACHE_TTL_DAYS,
            triage_max_attempts: DEFAULT_TRIAGE_ATTEMPTS,
        }
    }
}

// ---------- Long texts (map-reduce) ----------

/// Splits `text` into pieces of at most `max` characters, cutting at the last paragraph break, line
/// break, end of sentence or space that fits (in that order); a word longer than `max` is cut.
/// Joining the pieces gives back the text without its leading and trailing whitespace.
pub fn split_chunks(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some((limit, _)) = rest.char_indices().nth(max) else {
            out.push(rest.to_string());
            break;
        };
        let window = &rest[..limit];
        let cut = ["\n\n", "\n", ". ", "! ", "? ", "。", " "]
            .iter()
            .filter_map(|sep| window.rfind(sep).map(|i| i + sep.len()))
            .find(|&i| i > limit / 3)
            .unwrap_or(limit);
        out.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    out
}

/// Deletes saved writing results (summaries, translations, actions, quick replies) older than the
/// organization's lifetime (`cache_ttl_days`; 0 keeps them until the message changes). Returns how many.
pub async fn purge_expired_cache(db: &Db, now: i64) -> anyhow::Result<u64> {
    let days = load(db).await?.cache_ttl_days;
    if days == 0 {
        return Ok(0);
    }
    Ok(sqlx::query("DELETE FROM ai_write_cache WHERE created_at < $1").bind(now - days as i64 * 86400).execute(db).await?.rows_affected())
}

pub async fn load(db: &Db) -> anyhow::Result<AiConfig> {
    Ok(settings::get::<AiConfig>(db, SETTINGS_KEY).await?.unwrap_or_default())
}

pub async fn save(db: &Db, cfg: &AiConfig) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, cfg).await
}

/// "…abcd" to show a key without revealing it.
pub fn key_hint(k: &str) -> String {
    let k = k.trim();
    if k.is_empty() {
        return String::new();
    }
    let tail: String = k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

/// Provider a user uses: their own (if allowed and configured) or the organization's.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub provider: Provider,
    pub features: Features,
    pub org_instructions: String,
    /// Uses the organization's key (counts toward the monthly limit).
    pub org_key: bool,
    pub monthly_limit: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UserAi {
    /// The user turned AI off for their account.
    pub disabled: bool,
    /// Own provider (optional).
    pub own: Option<Provider>,
    /// Features turned off by the user.
    pub triage: Option<bool>,
    pub digest: Option<bool>,
    /// Local hour (0–23) of the daily summary.
    pub digest_hour: Option<u8>,
    /// Personal instructions (style signature, language, tone).
    pub instructions: String,
    /// Classification: automatically apply the suggested labels (off by default).
    #[serde(default)]
    pub auto_label: Option<bool>,
    /// Desktop notifications only for what's important (high priority or "notify" rules).
    #[serde(default)]
    pub notify_only_important: Option<bool>,
    /// Days without a reply before suggesting a follow-up (3 by default).
    #[serde(default)]
    pub followup_days: Option<u8>,
    /// IANA time zone (`Europe/Madrid`) for dates of extracted actions and the daily digest; `None` =
    /// the server's (see `crate::tz`).
    #[serde(default)]
    pub timezone: Option<String>,
}

pub async fn load_user(db: &Db, user_id: &str) -> anyhow::Result<UserAi> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT config FROM ai_user_settings WHERE user_id = $1").bind(user_id).fetch_optional(db).await?;
    let raw = match raw {
        Some(r) => Some(crate::crypto::secret::open(db, &user_secret_purpose(user_id), &r).await?),
        None => None,
    };
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
}

/// Purpose (AAD) for encrypting `ai_user_settings.config` (it can contain the user's AI key).
pub fn user_secret_purpose(user_id: &str) -> String {
    format!("ai_user:{user_id}")
}

pub async fn save_user(db: &Db, user_id: &str, u: &UserAi) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO ai_user_settings (user_id, config, updated_at) VALUES ($1, $2, $3) ON CONFLICT(user_id) DO UPDATE SET config = $2, updated_at = $3")
        .bind(user_id)
        .bind(crate::crypto::secret::seal(db, &user_secret_purpose(user_id), &serde_json::to_string(u)?).await?)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(())
}

/// Which provider the user uses, or why they can't use AI.
pub async fn resolve(db: &Db, user_id: &str) -> Result<Resolved, AiError> {
    let org = load(db).await.map_err(AiError::internal)?;
    let user = load_user(db, user_id).await.map_err(AiError::internal)?;
    if user.disabled {
        return Err(AiError::Disabled("You turned AI off in your settings".into()));
    }
    let mut features = org.features.clone();
    if let Some(t) = user.triage {
        features.triage &= t;
    }
    if let Some(d) = user.digest {
        features.digest &= d;
    }
    // Vault: there's no mail text on the server; AI over mail stays off (the assistant still works
    // with calendar, tasks and Drive).
    if crate::vault::mail_ai_blocked(db, user_id).await {
        features.triage = false;
        features.digest = false;
        features.writing = false;
    }
    let instructions =
        [org.org_instructions.trim(), user.instructions.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n\n");
    if org.allow_user_keys {
        if let Some(own) = user.own.filter(|p| p.problem().is_none()) {
            // With their own key, features depend only on what the admin left on.
            return Ok(Resolved { provider: own, features, org_instructions: instructions, org_key: false, monthly_limit: 0 });
        }
    }
    if !org.enabled {
        return Err(AiError::Disabled("AI isn't turned on on this server. An administrator can turn it on in Admin → AI".into()));
    }
    if let Some(p) = org.provider.problem() {
        return Err(AiError::Disabled(format!("AI isn't configured correctly: {p}")));
    }
    Ok(Resolved {
        provider: org.provider,
        features,
        org_instructions: instructions,
        org_key: true,
        monthly_limit: org.monthly_tokens_per_user,
    })
}

// ---------- Usage ----------

/// Records a call's usage.
pub async fn record_usage(db: &Db, user_id: &str, feature: &str, model: &str, usage: Usage, org_key: bool) {
    let _ = sqlx::query("INSERT INTO ai_usage (user_id, feature, model, input_tokens, output_tokens, org_key, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7)")
        .bind(user_id)
        .bind(feature)
        .bind(model)
        .bind(usage.input_tokens as i64)
        .bind(usage.output_tokens as i64)
        .bind(org_key)
        .bind(util::now())
        .execute(db)
        .await;
}

/// Start of the current month (UTC).
pub fn month_start(now: i64) -> i64 {
    use chrono::{Datelike, TimeZone, Utc};
    let d = Utc.timestamp_opt(now, 0).single().unwrap_or_else(Utc::now);
    Utc.with_ymd_and_hms(d.year(), d.month(), 1, 0, 0, 0).single().map(|x| x.timestamp()).unwrap_or(0)
}

pub async fn month_tokens(db: &Db, user_id: &str) -> anyhow::Result<u64> {
    let n: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(input_tokens + output_tokens)::bigint, 0) FROM ai_usage WHERE user_id = $1 AND org_key = TRUE AND created_at >= $2")
        .bind(user_id)
        .bind(month_start(util::now()))
        .fetch_one(db)
        .await?;
    Ok(n.max(0) as u64)
}

/// Error if the user has already used up their monthly quota with the organization's key.
pub async fn check_quota(db: &Db, user_id: &str, r: &Resolved) -> Result<(), AiError> {
    if !r.org_key || r.monthly_limit == 0 {
        return Ok(());
    }
    let used = month_tokens(db, user_id).await.map_err(AiError::internal)?;
    if used >= r.monthly_limit {
        return Err(AiError::Quota(format!(
            "You've used your AI quota for this month ({used} of {} tokens). Ask an administrator for more or use your own key.",
            r.monthly_limit
        )));
    }
    Ok(())
}

// ---------- Neutral format ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Main,
    Fast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        #[serde(default)]
        is_error: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Msg {
    pub role: Role,
    pub parts: Vec<Part>,
}

impl Msg {
    pub fn user(text: impl Into<String>) -> Self {
        Msg { role: Role::User, parts: vec![Part::Text { text: text.into() }] }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Msg { role: Role::Assistant, parts: vec![Part::Text { text: text.into() }] }
    }
}

#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub system: String,
    pub messages: Vec<Msg>,
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
    /// JSON response with this schema (structured outputs).
    pub json_schema: Option<Value>,
    pub tier: Tier,
}

impl ChatRequest {
    pub fn simple(system: impl Into<String>, user: impl Into<String>) -> Self {
        ChatRequest {
            system: system.into(),
            messages: vec![Msg::user(user)],
            tools: vec![],
            max_tokens: 16000,
            json_schema: None,
            tier: Tier::Main,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal,
    Other,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatResponse {
    pub parts: Vec<Part>,
    pub stop: Stop,
    pub usage: Usage,
    pub model: String,
}

impl ChatResponse {
    pub fn text(&self) -> String {
        self.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("")
    }
    pub fn tool_uses(&self) -> Vec<(String, String, Value)> {
        self.parts
            .iter()
            .filter_map(|p| if let Part::ToolUse { id, name, input } = p { Some((id.clone(), name.clone(), input.clone())) } else { None })
            .collect()
    }
    /// The text as JSON (structured outputs). Tolerates ```json fences from models that don't respect them.
    pub fn json(&self) -> Result<Value, AiError> {
        let t = self.text();
        let t = t.trim();
        let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
        let t = t.strip_suffix("```").unwrap_or(t).trim();
        serde_json::from_str(t).map_err(|_| AiError::Provider("The model didn't return valid JSON".into()))
    }
}

#[derive(Debug, Clone)]
pub enum AiError {
    /// AI off or not configured (409).
    Disabled(String),
    /// Quota used up (429).
    Quota(String),
    /// Provider error (502).
    Provider(String),
    /// The model refused the request.
    Refused,
    Internal(String),
}

impl AiError {
    pub fn internal(e: impl std::fmt::Display) -> Self {
        AiError::Internal(e.to_string())
    }
    pub fn message(&self) -> String {
        match self {
            AiError::Disabled(m) | AiError::Quota(m) | AiError::Provider(m) | AiError::Internal(m) => m.clone(),
            AiError::Refused => "The model declined to answer this request.".into(),
        }
    }
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// HTTP client for providers (long timeouts: a model can take minutes).
pub fn http_client() -> reqwest::Client {
    // reqwest comes without a default crypto provider: without this, the first HTTPS call (or the client itself) fails.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(600)).build().expect("HTTP client")
}

/// Call without *streaming*.
pub async fn chat(http: &reqwest::Client, p: &Provider, req: &ChatRequest) -> Result<ChatResponse, AiError> {
    chat_stream(http, p, req, |_| {}).await
}

/// Call with *streaming*: `on_text` receives each chunk of text as it arrives.
/// Returns the full response (text, requested tools, stop reason and usage).
pub async fn chat_stream(
    http: &reqwest::Client,
    p: &Provider,
    req: &ChatRequest,
    mut on_text: impl FnMut(&str),
) -> Result<ChatResponse, AiError> {
    if let Some(problem) = p.problem() {
        return Err(AiError::Disabled(problem));
    }
    let model = p.model_for(req.tier);
    let res = match p.kind {
        ProviderKind::Anthropic => anthropic(http, p, &model, req, &mut on_text).await?,
        _ => openai(http, p, &model, req, &mut on_text).await?,
    };
    if res.stop == Stop::Refusal {
        return Err(AiError::Refused);
    }
    Ok(res)
}

/// A provider model: `id` (what's stored) and, if the provider gives one, a readable name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ModelInfo {
    fn new(id: &str, name: Option<&str>) -> Self {
        let name = name.map(str::trim).filter(|n| !n.is_empty() && *n != id).map(str::to_string);
        ModelInfo { id: id.to_string(), name }
    }
}

/// Maximum pages requested from Anthropic (1000 models each).
const ANTHROPIC_MAX_PAGES: usize = 10;

/// Lists the models the provider offers (to choose in the configuration).
///
/// - **Anthropic**: `GET /v1/models`, paginated (`has_more` / `last_id`, at most
///   [`ANTHROPIC_MAX_PAGES`] pages), with `display_name`, in the provider's order (newest first).
/// - **OpenAI**: `GET /models`, without those that aren't for chat (see [`openai_chat_model`]).
/// - **OpenRouter**: `GET /models`, with `name`.
/// - **Ollama**: if the URL ends in `/v1`, the compatible API (`/v1/models`); otherwise, the native
///   one (`/api/tags`, `models[].name`). If the first one answers 404, it tries the other.
/// - **Compatible**: `GET /models` as is.
///
/// Except Anthropic, sorted by `id`. Errors for the user (invalid key, unreachable URL…).
pub async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, AiError> {
    let base = p.base();
    if base.is_empty() {
        return Err(AiError::Provider("The server URL is missing".into()));
    }
    let mut models = match p.kind {
        ProviderKind::Anthropic => {
            let mut all = Vec::new();
            let mut after: Option<String> = None;
            for _ in 0..ANTHROPIC_MAX_PAGES {
                let mut url = format!("{base}/v1/models?limit=1000");
                if let Some(a) = &after {
                    url.push_str("&after_id=");
                    url.push_str(&query_escape(a));
                }
                let v = get_models_json(http, p, &url).await?;
                let (page, next) = parse_anthropic_models(&v);
                all.extend(page);
                match next {
                    Some(n) if after.as_deref() != Some(n.as_str()) => after = Some(n),
                    _ => break,
                }
            }
            return Ok(dedup(all));
        }
        ProviderKind::Ollama => {
            let root = base.strip_suffix("/v1").unwrap_or(&base).to_string();
            let (first, second) = if base.ends_with("/v1") {
                (format!("{base}/models"), format!("{root}/api/tags"))
            } else {
                (format!("{root}/api/tags"), format!("{root}/v1/models"))
            };
            let v = match get_models_json(http, p, &first).await {
                Err(AiError::Provider(m)) if m.contains(" 404:") => {
                    get_models_json(http, p, &second).await.map_err(|_| AiError::Provider(m))?
                }
                r => r?,
            };
            parse_models(p.kind, &v)
        }
        _ => parse_models(p.kind, &get_models_json(http, p, &format!("{base}/models")).await?),
    }
    .ok_or_else(|| AiError::Provider(format!("The response from {} isn't a list of models (is the URL correct?)", p.kind.label())))?;
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(dedup(models))
}

/// Authenticated `GET` that must return JSON; HTTP errors are translated with [`provider_error`].
async fn get_models_json(http: &reqwest::Client, p: &Provider, url: &str) -> Result<Value, AiError> {
    let r = auth(http.get(url).timeout(Duration::from_secs(20)), p).send().await.map_err(net_err)?;
    let st = r.status();
    let text = r.text().await.map_err(net_err)?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !st.is_success() {
        return Err(AiError::Provider(provider_error(p.kind, st.as_u16(), &v)));
    }
    if v.is_null() {
        return Err(AiError::Provider(format!("The response from {} isn't JSON (is the URL correct?)", p.kind.label())));
    }
    Ok(v)
}

fn query_escape(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn dedup(v: Vec<ModelInfo>) -> Vec<ModelInfo> {
    let mut seen = std::collections::HashSet::new();
    v.into_iter().filter(|m| seen.insert(m.id.clone())).collect()
}

/// One page of Anthropic's `GET /v1/models`: models and, if there are more, the `last_id` to continue.
fn parse_anthropic_models(v: &Value) -> (Vec<ModelInfo>, Option<String>) {
    let models = v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| Some(ModelInfo::new(m["id"].as_str()?, m["display_name"].as_str()))).collect())
        .unwrap_or_default();
    let next = if v["has_more"].as_bool() == Some(true) { v["last_id"].as_str().map(str::to_string) } else { None };
    (models, next)
}

/// Models from an OpenAI-compatible response (`data[].id`, with `name` if present, e.g. OpenRouter)
/// or from Ollama's native API (`models[].name`). `None` if it has neither shape.
fn parse_models(kind: ProviderKind, v: &Value) -> Option<Vec<ModelInfo>> {
    if let Some(a) = v["data"].as_array() {
        let all = a.iter().filter_map(|m| Some(ModelInfo::new(m["id"].as_str()?, m["name"].as_str())));
        return Some(if kind == ProviderKind::Openai { all.filter(|m| openai_chat_model(&m.id)).collect() } else { all.collect() });
    }
    if let Some(a) = v["models"].as_array() {
        // Native Ollama: `name` is the identifier (`llama3.3:latest`); `model` is usually the same.
        return Some(
            a.iter().filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()).map(|id| ModelInfo::new(id, None))).collect(),
        );
    }
    None
}

/// Heuristic for OpenAI's list, which mixes chat models with those of other APIs: removes
/// those whose names mark them as embeddings, speech (tts, whisper, transcribe, audio, realtime), images
/// (dall-e, gpt-image), moderation, search or the old completion ones (babbage, davinci). If a
/// new model slips through or is missing, it can be typed by hand in the configuration.
pub fn openai_chat_model(id: &str) -> bool {
    const SKIP: &[&str] = &[
        "embedding",
        "tts",
        "whisper",
        "dall-e",
        "moderation",
        "realtime",
        "audio",
        "image",
        "transcribe",
        "search",
        "babbage",
        "davinci",
        "computer-use",
        "sora",
    ];
    let id = id.to_ascii_lowercase();
    !SKIP.iter().any(|s| id.contains(s))
}

fn auth(rb: reqwest::RequestBuilder, p: &Provider) -> reqwest::RequestBuilder {
    let key = p.api_key.trim();
    match p.kind {
        ProviderKind::Anthropic => rb.header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION),
        _ if key.is_empty() => rb,
        _ => rb.bearer_auth(key),
    }
}

fn net_err(e: reqwest::Error) -> AiError {
    if e.is_timeout() {
        AiError::Provider("The AI provider took too long to respond".into())
    } else if e.is_connect() {
        AiError::Provider("Couldn't connect to the AI provider (is the URL correct and the server running?)".into())
    } else {
        AiError::Provider(format!("Network error with the AI provider: {e}"))
    }
}

fn provider_error(kind: ProviderKind, status: u16, v: &Value) -> String {
    let detail = v["error"]["message"].as_str().or_else(|| v["error"].as_str()).or_else(|| v["message"].as_str()).unwrap_or("").to_string();
    let hint = match status {
        401 | 403 => "the API key isn't valid or doesn't have permission",
        404 => "the model or the URL doesn't exist",
        429 => "provider usage limit reached; try again in a moment",
        529 | 503 => "the provider is overloaded; try again in a moment",
        _ => "provider error",
    };
    if detail.is_empty() {
        format!("{} answered {status}: {hint}", kind.label())
    } else {
        format!("{} answered {status}: {hint} ({detail})", kind.label())
    }
}

/// Reads an SSE stream and delivers each `data:` as JSON.
async fn sse(res: reqwest::Response, mut on_event: impl FnMut(Value) -> Result<(), AiError>) -> Result<(), AiError> {
    let mut stream = res.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(net_err)?;
        buf.extend_from_slice(&chunk);
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(data) = line.strip_prefix("data:") {
                let data = data.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    on_event(v)?;
                }
            }
        }
    }
    Ok(())
}

// ---------- Anthropic ----------

/// Models that accept `fallbacks: "default"` (retry on another model if the current one refuses).
fn anthropic_supports_fallbacks(model: &str) -> bool {
    matches!(model, "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5" | "claude-fable-5-1" | "claude-fable-5-2")
}

fn anthropic_body(model: &str, req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let content: Vec<Value> = m
                .parts
                .iter()
                .map(|p| match p {
                    Part::Text { text } => json!({"type": "text", "text": text}),
                    Part::ToolUse { id, name, input } => json!({"type": "tool_use", "id": id, "name": name, "input": input}),
                    Part::ToolResult { tool_use_id, content, is_error } => {
                        json!({"type": "tool_result", "tool_use_id": tool_use_id, "content": content, "is_error": is_error})
                    }
                })
                .collect();
            json!({"role": m.role, "content": content})
        })
        .collect();
    let mut body = json!({"model": model, "max_tokens": req.max_tokens, "stream": true, "messages": messages});
    if !req.system.is_empty() {
        body["system"] = json!(req.system);
    }
    // Low effort for quick tasks (classifying); medium for the rest.
    let effort = if req.tier == Tier::Fast { "low" } else { "medium" };
    let mut output_config = json!({"effort": effort});
    if let Some(schema) = &req.json_schema {
        output_config["format"] = json!({"type": "json_schema", "schema": schema});
    }
    body["output_config"] = output_config;
    if !req.tools.is_empty() {
        body["tools"] = json!(
            req.tools
                .iter()
                .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema, "eager_input_streaming": true}))
                .collect::<Vec<_>>()
        );
    }
    if anthropic_supports_fallbacks(model) {
        body["fallbacks"] = json!("default");
    }
    body
}

async fn anthropic(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    req: &ChatRequest,
    on_text: &mut impl FnMut(&str),
) -> Result<ChatResponse, AiError> {
    let body = anthropic_body(model, req);
    let mut rb = auth(http.post(format!("{}/v1/messages", p.base())), p).json(&body);
    if body.get("fallbacks").is_some() {
        rb = rb.header("anthropic-beta", "server-side-fallback-2026-07-01");
    }
    let res = rb.send().await.map_err(net_err)?;
    let st = res.status();
    if !st.is_success() {
        let v: Value = res.json().await.unwrap_or(Value::Null);
        return Err(AiError::Provider(provider_error(p.kind, st.as_u16(), &v)));
    }
    // Blocks in progress by index: text, or a tool with its JSON in chunks.
    enum Block {
        Text(String),
        Tool { id: String, name: String, json: String },
        Other,
    }
    let mut blocks: Vec<(usize, Block)> = Vec::new();
    let mut stop = Stop::Other;
    let mut usage = Usage::default();
    let mut served_model = model.to_string();
    sse(res, |ev| {
        match ev["type"].as_str().unwrap_or("") {
            "message_start" => {
                let m = &ev["message"];
                if let Some(x) = m["model"].as_str() {
                    served_model = x.to_string();
                }
                usage.input_tokens += m["usage"]["input_tokens"].as_u64().unwrap_or(0)
                    + m["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(0)
                    + m["usage"]["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                usage.output_tokens += m["usage"]["output_tokens"].as_u64().unwrap_or(0);
            }
            "content_block_start" => {
                let i = ev["index"].as_u64().unwrap_or(0) as usize;
                let b = &ev["content_block"];
                let block = match b["type"].as_str() {
                    Some("text") => Block::Text(b["text"].as_str().unwrap_or("").to_string()),
                    Some("tool_use") => Block::Tool {
                        id: b["id"].as_str().unwrap_or("").into(),
                        name: b["name"].as_str().unwrap_or("").into(),
                        json: String::new(),
                    },
                    _ => Block::Other,
                };
                blocks.push((i, block));
            }
            "content_block_delta" => {
                let i = ev["index"].as_u64().unwrap_or(0) as usize;
                let d = &ev["delta"];
                if let Some((_, b)) = blocks.iter_mut().rev().find(|(j, _)| *j == i) {
                    match (b, d["type"].as_str()) {
                        (Block::Text(t), Some("text_delta")) => {
                            let s = d["text"].as_str().unwrap_or("");
                            t.push_str(s);
                            on_text(s);
                        }
                        (Block::Tool { json, .. }, Some("input_json_delta")) => json.push_str(d["partial_json"].as_str().unwrap_or("")),
                        _ => {}
                    }
                }
            }
            "message_delta" => {
                stop = match ev["delta"]["stop_reason"].as_str() {
                    Some("end_turn") | Some("stop_sequence") => Stop::EndTurn,
                    Some("tool_use") => Stop::ToolUse,
                    Some("max_tokens") => Stop::MaxTokens,
                    Some("refusal") => Stop::Refusal,
                    _ => Stop::Other,
                };
                usage.output_tokens = usage.output_tokens.max(ev["usage"]["output_tokens"].as_u64().unwrap_or(0));
            }
            "error" => {
                let msg = ev["error"]["message"].as_str().unwrap_or("provider error").to_string();
                return Err(AiError::Provider(format!("Anthropic: {msg}")));
            }
            _ => {}
        }
        Ok(())
    })
    .await?;
    let mut parts = Vec::new();
    for (_, b) in blocks {
        match b {
            Block::Text(t) if !t.is_empty() => parts.push(Part::Text { text: t }),
            Block::Tool { id, name, json } => {
                // The input arrives in unvalidated chunks: it's parsed strictly.
                let input = if json.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&json).unwrap_or_else(|_| json!({"__invalid_json": json}))
                };
                parts.push(Part::ToolUse { id, name, input });
            }
            _ => {}
        }
    }
    Ok(ChatResponse { parts, stop, usage, model: served_model })
}

// ---------- OpenAI-compatible ----------

fn openai_body(kind: ProviderKind, model: &str, req: &ChatRequest) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    if !req.system.is_empty() {
        messages.push(json!({"role": "system", "content": req.system}));
    }
    for m in &req.messages {
        match m.role {
            Role::User => {
                // Tool results go as `tool` messages; text, as `user`.
                let mut text = String::new();
                for p in &m.parts {
                    match p {
                        Part::Text { text: t } => text.push_str(t),
                        Part::ToolResult { tool_use_id, content, is_error } => {
                            let c = if *is_error { format!("ERROR: {content}") } else { content.clone() };
                            messages.push(json!({"role": "tool", "tool_call_id": tool_use_id, "content": c}));
                        }
                        Part::ToolUse { .. } => {}
                    }
                }
                if !text.is_empty() {
                    messages.push(json!({"role": "user", "content": text}));
                }
            }
            Role::Assistant => {
                let text: String =
                    m.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).collect();
                let calls: Vec<Value> = m
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::ToolUse { id, name, input } => {
                            Some(json!({"id": id, "type": "function", "function": {"name": name, "arguments": input.to_string()}}))
                        }
                        _ => None,
                    })
                    .collect();
                let mut msg = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
                if !calls.is_empty() {
                    msg["tool_calls"] = json!(calls);
                }
                messages.push(msg);
            }
        }
    }
    let mut body = json!({"model": model, "messages": messages, "stream": true, "stream_options": {"include_usage": true}});
    // OpenAI uses `max_completion_tokens`; OpenRouter, Ollama and most compatible servers, `max_tokens`.
    if kind == ProviderKind::Openai {
        body["max_completion_tokens"] = json!(req.max_tokens);
    } else {
        body["max_tokens"] = json!(req.max_tokens);
    }
    if !req.tools.is_empty() {
        body["tools"] = json!(
            req.tools
                .iter()
                .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
                .collect::<Vec<_>>()
        );
    }
    if let Some(schema) = &req.json_schema {
        body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "respuesta", "schema": schema}});
    }
    body
}

async fn openai(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    req: &ChatRequest,
    on_text: &mut impl FnMut(&str),
) -> Result<ChatResponse, AiError> {
    let body = openai_body(p.kind, model, req);
    let mut rb = auth(http.post(format!("{}/chat/completions", p.base())), p).json(&body);
    if p.kind == ProviderKind::Openrouter {
        rb = rb.header("X-Title", "RustMail");
    }
    let res = rb.send().await.map_err(net_err)?;
    let st = res.status();
    if !st.is_success() {
        let v: Value = res.json().await.unwrap_or(Value::Null);
        return Err(AiError::Provider(provider_error(p.kind, st.as_u16(), &v)));
    }
    let mut text = String::new();
    // Tool calls by index: (id, name, arguments in chunks).
    let mut calls: Vec<(String, String, String)> = Vec::new();
    let mut stop = Stop::Other;
    let mut usage = Usage::default();
    let mut served_model = model.to_string();
    sse(res, |ev| {
        if let Some(e) = ev.get("error").filter(|e| !e.is_null()) {
            let msg = e["message"].as_str().unwrap_or("provider error").to_string();
            return Err(AiError::Provider(format!("{}: {msg}", p.kind.label())));
        }
        if let Some(m) = ev["model"].as_str() {
            served_model = m.to_string();
        }
        if let Some(u) = ev.get("usage").filter(|u| u.is_object()) {
            usage.input_tokens = u["prompt_tokens"].as_u64().unwrap_or(usage.input_tokens);
            usage.output_tokens = u["completion_tokens"].as_u64().unwrap_or(usage.output_tokens);
        }
        if let Some(choice) = ev["choices"].get(0) {
            let d = &choice["delta"];
            if let Some(s) = d["content"].as_str() {
                text.push_str(s);
                on_text(s);
            }
            if let Some(tcs) = d["tool_calls"].as_array() {
                for tc in tcs {
                    let i = tc["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
                    while calls.len() <= i {
                        calls.push((String::new(), String::new(), String::new()));
                    }
                    let c = &mut calls[i];
                    if let Some(id) = tc["id"].as_str() {
                        c.0 = id.to_string();
                    }
                    if let Some(n) = tc["function"]["name"].as_str() {
                        c.1.push_str(n);
                    }
                    if let Some(a) = tc["function"]["arguments"].as_str() {
                        c.2.push_str(a);
                    }
                }
            }
            if let Some(r) = choice["finish_reason"].as_str() {
                stop = match r {
                    "stop" => Stop::EndTurn,
                    "tool_calls" | "function_call" => Stop::ToolUse,
                    "length" => Stop::MaxTokens,
                    "content_filter" => Stop::Refusal,
                    _ => Stop::Other,
                };
            }
        }
        Ok(())
    })
    .await?;
    let mut parts = Vec::new();
    if !text.is_empty() {
        parts.push(Part::Text { text });
    }
    for (i, (id, name, args)) in calls.into_iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        let input = if args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&args).unwrap_or_else(|_| json!({"__invalid_json": args}))
        };
        let id = if id.is_empty() { format!("call_{i}") } else { id };
        parts.push(Part::ToolUse { id, name, input });
    }
    // Some servers (Ollama) say `stop` even when they request tools.
    if stop != Stop::ToolUse && parts.iter().any(|p| matches!(p, Part::ToolUse { .. })) {
        stop = Stop::ToolUse;
    }
    Ok(ChatResponse { parts, stop, usage, model: served_model })
}

#[cfg(test)]
mod tests {

    #[test]
    fn splits_long_text_at_boundaries() {
        let text = "Uno dos tres. Cuatro cinco seis.\n\nSegundo párrafo con más palabras aquí. Y otra frase.";
        let parts = split_chunks(text, 40);
        assert!(parts.iter().all(|p| p.chars().count() <= 40), "{parts:?}");
        assert_eq!(parts[0], "Uno dos tres. Cuatro cinco seis.");
        assert_eq!(parts.join(" ").split_whitespace().collect::<Vec<_>>(), text.split_whitespace().collect::<Vec<_>>());
        assert_eq!(split_chunks("  corto ", 100), vec!["corto"]);
        assert_eq!(split_chunks("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert!(split_chunks("", 10).is_empty());
    }

    use super::*;

    #[test]
    fn defaults_and_problems() {
        let p = Provider::default();
        assert_eq!(p.model_for(Tier::Main), DEFAULT_ANTHROPIC_MODEL);
        assert_eq!(p.model_for(Tier::Fast), DEFAULT_ANTHROPIC_FAST_MODEL);
        assert!(p.problem().unwrap().contains("API key"));
        let o = Provider { kind: ProviderKind::Ollama, model: "llama3.3".into(), ..Default::default() };
        assert!(o.problem().is_none());
        assert_eq!(o.base(), "http://localhost:11434/v1");
        assert_eq!(o.model_for(Tier::Fast), "llama3.3");
        let c = Provider { kind: ProviderKind::Compatible, model: "m".into(), ..Default::default() };
        assert!(c.problem().unwrap().contains("URL"));
        assert_eq!(key_hint("sk-abcdef1234"), "…1234");
    }

    #[test]
    fn anthropic_body_shape() {
        let mut r = ChatRequest::simple("sistema", "hola");
        r.json_schema = Some(json!({"type": "object"}));
        let b = anthropic_body("claude-opus-5-5", &r);
        assert_eq!(b["system"], "sistema");
        assert_eq!(b["output_config"]["effort"], "medium");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["fallbacks"], "default");
        assert!(b.get("temperature").is_none() && b.get("thinking").is_none());
        let mut f = ChatRequest::simple("", "x");
        f.tier = Tier::Fast;
        let b = anthropic_body("claude-haiku-5-5", &f);
        assert_eq!(b["output_config"]["effort"], "low");
        assert!(b.get("fallbacks").is_none());
    }

    #[test]
    fn openai_body_tools_roundtrip() {
        let mut r = ChatRequest::simple("s", "q");
        r.messages
            .push(Msg { role: Role::Assistant, parts: vec![Part::ToolUse { id: "c1".into(), name: "t".into(), input: json!({"a": 1}) }] });
        r.messages.push(Msg {
            role: Role::User,
            parts: vec![Part::ToolResult { tool_use_id: "c1".into(), content: "ok".into(), is_error: false }],
        });
        r.tools.push(ToolDef { name: "t".into(), description: "d".into(), schema: json!({"type": "object"}) });
        let b = openai_body(ProviderKind::Openai, "m", &r);
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[2]["tool_calls"][0]["function"]["arguments"], "{\"a\":1}");
        assert_eq!(msgs[3]["role"], "tool");
        assert!(b.get("max_completion_tokens").is_some());
        assert!(openai_body(ProviderKind::Ollama, "m", &r).get("max_tokens").is_some());
    }

    #[test]
    fn parse_anthropic_models_pages() {
        let v = json!({
            "data": [
                {"type": "model", "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "created_at": "2026-11-01T00:00:00Z"},
                {"type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5"}
            ],
            "has_more": true, "first_id": "claude-opus-5-5", "last_id": "claude-haiku-5-5"
        });
        let (m, next) = parse_anthropic_models(&v);
        assert_eq!(
            m,
            vec![ModelInfo::new("claude-opus-5-5", Some("Claude Opus 5.5")), ModelInfo::new("claude-haiku-5-5", Some("Claude Haiku 5.5"))]
        );
        assert_eq!(next.as_deref(), Some("claude-haiku-5-5"));
        let (_, next) = parse_anthropic_models(&json!({"data": [], "has_more": false, "last_id": null}));
        assert!(next.is_none());
        assert_eq!(serde_json::to_value(&m[0]).unwrap(), json!({"id": "claude-opus-5-5", "name": "Claude Opus 5.5"}));
    }

    #[test]
    fn parse_openai_filters_non_chat() {
        let v = json!({"object": "list", "data": [
            {"id": "gpt-5.2", "object": "model", "owned_by": "openai"},
            {"id": "gpt-5-mini", "object": "model"},
            {"id": "o4-mini", "object": "model"},
            {"id": "text-embedding-3-large"}, {"id": "tts-1-hd"}, {"id": "whisper-1"}, {"id": "dall-e-3"},
            {"id": "omni-moderation-latest"}, {"id": "gpt-4o-realtime-preview"}, {"id": "gpt-4o-audio-preview"},
            {"id": "gpt-image-1"}, {"id": "gpt-4o-transcribe"}, {"id": "gpt-4o-search-preview"}, {"id": "davinci-002"}
        ]});
        let ids: Vec<String> = parse_models(ProviderKind::Openai, &v).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["gpt-5.2", "gpt-5-mini", "o4-mini"]);
        // A compatible server isn't filtered.
        assert_eq!(parse_models(ProviderKind::Compatible, &v).unwrap().len(), 14);
    }

    #[test]
    fn parse_openrouter_names() {
        let v = json!({"data": [
            {"id": "anthropic/claude-opus-5.5", "name": "Anthropic: Claude Opus 5.5", "context_length": 1000000, "pricing": {"prompt": "0.000005"}},
            {"id": "meta-llama/llama-4", "name": "meta-llama/llama-4"}
        ]});
        let m = parse_models(ProviderKind::Openrouter, &v).unwrap();
        assert_eq!(m[0], ModelInfo::new("anthropic/claude-opus-5.5", Some("Anthropic: Claude Opus 5.5")));
        // A name equal to the id isn't repeated.
        assert_eq!(m[1].name, None);
    }

    #[test]
    fn parse_ollama_native_and_v1() {
        let tags = json!({"models": [
            {"name": "llama3.3:latest", "model": "llama3.3:latest", "size": 42520413916u64, "details": {"family": "llama"}},
            {"model": "qwen3:8b"}
        ]});
        let ids: Vec<String> = parse_models(ProviderKind::Ollama, &tags).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["llama3.3:latest", "qwen3:8b"]);
        let v1 = json!({"object": "list", "data": [{"id": "llama3.3:latest", "object": "model", "owned_by": "library"}]});
        assert_eq!(parse_models(ProviderKind::Ollama, &v1).unwrap()[0].id, "llama3.3:latest");
        assert!(parse_models(ProviderKind::Compatible, &json!({"hola": 1})).is_none());
        assert!(parse_models(ProviderKind::Compatible, &json!("<html>")).is_none());
    }

    #[test]
    fn query_escape_and_dedup() {
        assert_eq!(query_escape("claude-3.5_x~"), "claude-3.5_x~");
        assert_eq!(query_escape("a b/c"), "a%20b%2Fc");
        let d = dedup(vec![ModelInfo::new("a", None), ModelInfo::new("a", Some("A")), ModelInfo::new("b", None)]);
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn month_start_is_first_day() {
        // 2026-12-10T12:00Z → 2026-12-01T00:00Z
        assert_eq!(month_start(1796904000), 1796083200);
    }
}
