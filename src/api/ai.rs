//! IA: configuración (organización y usuario), estado, consumo y el ayudante [`run`]
//! que usan todas las funciones de IA.

use super::{bad, AdminUser, ApiError, ApiResult, AppState, CurrentUser};
use crate::{
    ai::{self, AiConfig, AiError, ChatRequest, ChatResponse, Provider, ProviderKind, Resolved, UserAi},
    users::User,
    util,
};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::OnceLock;

impl From<AiError> for ApiError {
    fn from(e: AiError) -> Self {
        let status = match &e {
            AiError::Disabled(_) => StatusCode::CONFLICT,
            AiError::Quota(_) => StatusCode::TOO_MANY_REQUESTS,
            AiError::Provider(_) => StatusCode::BAD_GATEWAY,
            AiError::Refused => StatusCode::UNPROCESSABLE_ENTITY,
            AiError::Internal(m) => {
                tracing::error!(error = %m, "error interno de IA");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        ApiError(status, e.message())
    }
}

/// Cliente HTTP compartido para los proveedores de IA.
pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(ai::http_client)
}

/// Funciones de IA (para comprobar que están activas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Writing,
    Triage,
    Digest,
    Assistant,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Feature::Writing => "writing",
            Feature::Triage => "triage",
            Feature::Digest => "digest",
            Feature::Assistant => "assistant",
        }
    }
    fn on(self, r: &Resolved) -> bool {
        match self {
            Feature::Writing => r.features.writing,
            Feature::Triage => r.features.triage,
            Feature::Digest => r.features.digest,
            Feature::Assistant => r.features.assistant,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Feature::Writing => "La ayuda para escribir",
            Feature::Triage => "La clasificación automática",
            Feature::Digest => "El resumen diario",
            Feature::Assistant => "El asistente",
        }
    }
}

/// Proveedor del usuario para una función, comprobando que está activa y que queda cupo.
pub async fn prepare(st: &AppState, user_id: &str, feature: Feature) -> Result<Resolved, AiError> {
    let r = ai::resolve(&st.db, user_id).await?;
    if !feature.on(&r) {
        return Err(AiError::Disabled(format!("{} está desactivada", feature.label())));
    }
    ai::check_quota(&st.db, user_id, &r).await?;
    Ok(r)
}

/// Añade las instrucciones de la organización y del usuario al prompt de sistema.
pub fn with_instructions(system: &str, r: &Resolved) -> String {
    if r.org_instructions.trim().is_empty() {
        system.to_string()
    } else {
        format!("{system}\n\n<instrucciones_de_la_organizacion_y_del_usuario>\n{}\n</instrucciones_de_la_organizacion_y_del_usuario>", r.org_instructions.trim())
    }
}

/// Llamada completa para una función: resuelve el proveedor, añade instrucciones, llama y registra el consumo.
pub async fn run(st: &AppState, user_id: &str, feature: Feature, mut req: ChatRequest) -> Result<ChatResponse, AiError> {
    let r = prepare(st, user_id, feature).await?;
    req.system = with_instructions(&req.system, &r);
    let res = ai::chat(http(), &r.provider, &req).await?;
    ai::record_usage(&st.db, user_id, feature.name(), &res.model, res.usage, r.org_key).await;
    Ok(res)
}

/// Igual que [`run`], con cada trozo de texto entregado a `on_text`.
pub async fn run_stream(st: &AppState, user_id: &str, feature: Feature, mut req: ChatRequest, on_text: impl FnMut(&str)) -> Result<ChatResponse, AiError> {
    let r = prepare(st, user_id, feature).await?;
    req.system = with_instructions(&req.system, &r);
    let res = ai::chat_stream(http(), &r.provider, &req, on_text).await?;
    ai::record_usage(&st.db, user_id, feature.name(), &res.model, res.usage, r.org_key).await;
    Ok(res)
}

// ---------- Vista pública de la configuración ----------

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
    json!(kinds
        .iter()
        .map(|k| json!({
            "kind": k,
            "label": k.label(),
            "default_base_url": k.default_base_url(),
            "needs_key": k.needs_key(),
            "default_model": if *k == ProviderKind::Anthropic { ai::DEFAULT_ANTHROPIC_MODEL } else { "" },
            "default_fast_model": if *k == ProviderKind::Anthropic { ai::DEFAULT_ANTHROPIC_FAST_MODEL } else { "" },
        }))
        .collect::<Vec<_>>())
}

/// Cambios de proveedor desde un formulario: la clave solo se sustituye si llega una nueva.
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
                // Otro proveedor: la clave y los modelos anteriores no sirven.
                *p = Provider { kind: k, ..Default::default() };
            }
        }
        if let Some(u) = self.base_url {
            let u = u.trim().to_string();
            if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err(bad("La URL debe empezar por http:// o https://"));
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

/// Prueba un proveedor: lista modelos (si el servidor lo permite) y hace una llamada mínima.
async fn test_provider(p: &Provider) -> Value {
    if let Some(problem) = p.problem() {
        return json!({"ok": false, "error": problem, "models": []});
    }
    // Solo los identificadores, como siempre (los selectores usan `…/models`, que da también el nombre).
    let models: Vec<String> = ai::list_models(http(), p).await.unwrap_or_default().into_iter().map(|m| m.id).collect();
    let mut req = ChatRequest::simple("Eres una prueba de conexión.", "Responde únicamente con la palabra: OK");
    req.max_tokens = 2000;
    match ai::chat(http(), p, &req).await {
        Ok(r) => json!({"ok": true, "reply": r.text().trim(), "model": r.model, "models": models, "usage": r.usage}),
        Err(e) => json!({"ok": false, "error": e.message(), "models": models}),
    }
}

// ---------- Administración ----------

async fn admin_view(st: &AppState, cfg: &AiConfig) -> ApiResult<Value> {
    let since = ai::month_start(util::now());
    let rows: Vec<(String, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT u.email, u.name, COALESCE(SUM(a.input_tokens), 0), COALESCE(SUM(a.output_tokens), 0), COUNT(a.id)
         FROM ai_usage a JOIN users u ON u.id = a.user_id
         WHERE a.created_at >= ? GROUP BY a.user_id ORDER BY SUM(a.input_tokens + a.output_tokens) DESC LIMIT 50",
    )
    .bind(since)
    .fetch_all(&st.db)
    .await?;
    let by_feature: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT feature, COALESCE(SUM(input_tokens + output_tokens), 0), COUNT(*) FROM ai_usage WHERE created_at >= ? GROUP BY feature ORDER BY feature",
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
}

/// `PUT /admin/ai`: cambios parciales.
pub async fn admin_put(State(st): State<AppState>, AdminUser(_): AdminUser, Json(b): Json<AdminPut>) -> ApiResult<Json<Value>> {
    let mut cfg = ai::load(&st.db).await?;
    if let Some(p) = b.provider {
        p.apply(&mut cfg.provider)?;
    }
    if let Some(f) = b.features {
        let mut cur = serde_json::to_value(&cfg.features).map_err(anyhow::Error::from)?;
        let Some(obj) = f.as_object() else { return Err(bad("«features» debe ser un objeto")) };
        for (k, v) in obj {
            if cur.get(k).is_none() || !v.is_boolean() {
                return Err(bad(format!("Función desconocida o valor no válido: «{k}»")));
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
            return Err(bad("Las instrucciones no pueden pasar de 4000 caracteres"));
        }
        cfg.org_instructions = i.trim().to_string();
    }
    if let Some(e) = b.enabled {
        if e {
            if let Some(p) = cfg.provider.problem() {
                return Err(bad(format!("No se puede activar la IA: {p}")));
            }
        }
        cfg.enabled = e;
    }
    ai::save(&st.db, &cfg).await?;
    Ok(Json(admin_view(&st, &cfg).await?))
}

/// `POST /admin/ai/test`: prueba la configuración guardada o la del formulario (sin guardarla).
pub async fn admin_test(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<ProviderInput>>) -> ApiResult<Json<Value>> {
    let p = with_form(ai::load(&st.db).await?.provider, body.map(|Json(b)| b))?;
    Ok(Json(test_provider(&p).await))
}

/// `POST /admin/ai/models`: modelos del proveedor del formulario (con la clave guardada si no llega otra).
pub async fn admin_models(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<ProviderInput>>) -> ApiResult<Json<Value>> {
    let saved = ai::load(&st.db).await?.provider;
    models_for(saved, body.map(|Json(b)| b)).await
}

/// El proveedor guardado con los cambios del formulario (sin guardarlo). La clave guardada solo se
/// conserva si no llega otra y el proveedor y la URL no cambian: así nunca se manda a un servidor
/// distinto del que eligió quien la guardó.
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

/// Modelos del proveedor guardado con los cambios del formulario. La clave guardada solo se usa si no
/// llega otra y el proveedor y la URL no cambian: así nunca se manda a un servidor distinto.
/// La URL pasa por las mismas comprobaciones que al guardar o probar ([`ProviderInput::apply`]).
async fn models_for(saved: Provider, input: Option<ProviderInput>) -> ApiResult<Json<Value>> {
    let p = with_form(saved, input)?;
    if p.kind.needs_key() && p.api_key.trim().is_empty() {
        return Err(bad(format!("Falta la clave de API de {}", p.kind.label())));
    }
    if p.base().is_empty() {
        return Err(bad("Falta la URL del servidor"));
    }
    let models = ai::list_models(http(), &p).await?;
    Ok(Json(json!({"models": models})))
}

// ---------- Usuario ----------

/// `GET /ai/status`: si el usuario puede usar la IA, con qué y cuánto lleva gastado.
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
        Err(e) => json!({"available": false, "reason": e.message(), "month_tokens": used, "features": ai::Features { writing: false, triage: false, digest: false, assistant: false }}),
    })
}

fn user_view(u: &UserAi, org: &AiConfig) -> Value {
    json!({
        "disabled": u.disabled,
        "own": u.own.as_ref().map(provider_view),
        "triage": u.triage.unwrap_or(true),
        "digest": u.digest.unwrap_or(true),
        "digest_hour": u.digest_hour.unwrap_or(8),
        "instructions": u.instructions,
        "allow_user_keys": org.allow_user_keys,
        "org_enabled": org.enabled,
        "org_features": org.features,
        "providers": providers_catalog(),
    })
}

/// `GET /ai/settings` (solo sesión web: puede llevar una clave propia).
pub async fn user_get(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    let mine = ai::load_user(&st.db, &u.id).await?;
    Ok(Json(user_view(&mine, &org)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UserPut {
    disabled: Option<bool>,
    /// `null` explícito borra el proveedor propio.
    own: Option<Option<ProviderInput>>,
    triage: Option<bool>,
    digest: Option<bool>,
    digest_hour: Option<u8>,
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
                return Err(ApiError(StatusCode::FORBIDDEN, "Tu organización no permite usar claves propias".into()));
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
            return Err(bad("La hora del resumen va de 0 a 23"));
        }
        mine.digest_hour = Some(h);
    }
    if let Some(i) = b.instructions {
        if i.chars().count() > 2000 {
            return Err(bad("Tus instrucciones no pueden pasar de 2000 caracteres"));
        }
        mine.instructions = i.trim().to_string();
    }
    ai::save_user(&st.db, &u.id, &mine).await?;
    Ok(Json(user_view(&mine, &org)))
}

/// `POST /ai/settings/test`: prueba el proveedor propio (el guardado o el del formulario).
pub async fn user_test(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<ProviderInput>>) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    if !org.allow_user_keys {
        return Err(ApiError(StatusCode::FORBIDDEN, "Tu organización no permite usar claves propias".into()));
    }
    let p = with_form(ai::load_user(&st.db, &u.id).await?.own.unwrap_or_default(), body.map(|Json(b)| b))?;
    Ok(Json(test_provider(&p).await))
}

/// `POST /ai/settings/models`: modelos para el proveedor propio (el guardado o el del formulario, sin
/// guardarlo), con la clave guardada si no llega otra y el proveedor y la URL no cambian.
pub async fn user_models(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<ProviderInput>>) -> ApiResult<Json<Value>> {
    let org = ai::load(&st.db).await?;
    if !org.allow_user_keys {
        return Err(ApiError(StatusCode::FORBIDDEN, "Tu organización no permite usar claves propias".into()));
    }
    let saved = ai::load_user(&st.db, &u.id).await?.own.unwrap_or_default();
    models_for(saved, body.map(|Json(b)| b)).await
}
