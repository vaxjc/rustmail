//! Web Key Directory (draft-koch-openpgp-webkey-service): publish users' keys and look up
//! those of other domains.
//!
//! - Advanced method: `https://openpgpkey.<domain>/.well-known/openpgpkey/<domain>/hu/<hash>?l=<local>`
//! - Direct method:   `https://<domain>/.well-known/openpgpkey/hu/<hash>?l=<local>`
//!
//! `<hash>` = z-base-32 of the SHA-1 of the lowercased local part. The response is the binary key.

use super::{http::host_of, pgp};
use crate::{api::AppState, db::Db, util};
use axum::{
    Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::time::Duration;

const ZBASE32: &[u8; 32] = b"ybndrfg8ejkmcpqxot1uwisza345h769";

pub fn zbase32(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for &b in data {
        buf = (buf << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ZBASE32[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ZBASE32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// WKD hash of the local part (only ASCII letters are lowercased, as the draft says).
pub fn local_hash(local: &str) -> String {
    zbase32(&Sha1::digest(local.to_ascii_lowercase().as_bytes()))
}

/// Lookup URLs (advanced first) for an address.
pub fn lookup_urls(email: &str) -> Option<[String; 2]> {
    let (local, domain) = email.rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    let h = local_hash(local);
    let l: String = local
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    Some([
        format!("https://openpgpkey.{domain}/.well-known/openpgpkey/{domain}/hu/{h}?l={l}"),
        format!("https://{domain}/.well-known/openpgpkey/hu/{h}?l={l}"),
    ])
}

/// Binary key published for `<hash>@<domain>`, if it exists and its owner allows publishing it.
pub async fn published_key(db: &Db, domain: &str, hash: &str) -> anyhow::Result<Option<Vec<u8>>> {
    if !super::policy(db).await.allow_pgp {
        return Ok(None);
    }
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT u.email, k.public_key_bin FROM user_pgp_keys k JOIN users u ON u.id = k.user_id
         WHERE u.disabled = FALSE AND k.publish_wkd = TRUE AND lower(u.email) LIKE '%@' || $1",
    )
    .bind(&domain)
    .fetch_all(db)
    .await?;
    let now = util::now();
    for (email, bin) in rows {
        let Some((local, d)) = email.rsplit_once('@') else { continue };
        if d.eq_ignore_ascii_case(&domain) && local_hash(local) == hash {
            // An expired key isn't published.
            let expired: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_pgp_keys k JOIN users u ON u.id = k.user_id WHERE lower(u.email) = lower($1) AND k.expires_at IS NOT NULL AND k.expires_at <= $2)")
                .bind(&email)
                .bind(now)
                .fetch_one(db)
                .await?;
            if !expired {
                return Ok(Some(bin));
            }
        }
    }
    Ok(None)
}

async fn our_domain(db: &Db, domain: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)")
        .bind(domain.trim_end_matches('.'))
        .fetch_one(db)
        .await
        .unwrap_or(false)
}

#[derive(Deserialize)]
pub struct LocalParam {
    l: Option<String>,
}

fn cors(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("public, max-age=3600"));
    r
}

fn not_found() -> Response {
    cors(
        (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "No key published for that address\n")
            .into_response(),
    )
}

async fn serve(st: &AppState, domain: &str, hash: &str, l: Option<&str>) -> Response {
    if hash.len() != 32 || !hash.bytes().all(|b| ZBASE32.contains(&b)) {
        return not_found();
    }
    // `?l=` is optional; if present, it must match the hash.
    if l.is_some_and(|l| local_hash(l) != hash) {
        return not_found();
    }
    match published_key(&st.db, domain, hash).await {
        Ok(Some(bin)) => cors((StatusCode::OK, [(header::CONTENT_TYPE, "application/octet-stream")], bin).into_response()),
        Ok(None) => not_found(),
        Err(e) => {
            tracing::warn!(error = %e, "WKD: error looking up the key");
            cors(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// Direct method: the domain comes from `Host`.
async fn direct(
    State(st): State<AppState>,
    Path(hash): Path<String>,
    Query(q): Query<LocalParam>,
    req: axum::extract::Request,
) -> Response {
    let host = host_of(peer(&req), req.headers());
    let domain = host.strip_prefix("openpgpkey.").unwrap_or(&host).to_string();
    serve(&st, &domain, &hash, q.l.as_deref()).await
}

/// Advanced method: the domain is in the path.
async fn advanced(State(st): State<AppState>, Path((domain, hash)): Path<(String, String)>, Query(q): Query<LocalParam>) -> Response {
    serve(&st, &domain.to_ascii_lowercase(), &hash, q.l.as_deref()).await
}

async fn policy_file(st: &AppState, domain: &str) -> Response {
    if super::policy(&st.db).await.allow_pgp && our_domain(&st.db, domain).await {
        cors((StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "# RustMail OpenPGP key directory\n").into_response())
    } else {
        not_found()
    }
}

/// TCP peer of the request (to decide whether to trust `X-Forwarded-Host`).
fn peer(req: &axum::extract::Request) -> Option<std::net::IpAddr> {
    req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip())
}

async fn policy_direct(State(st): State<AppState>, req: axum::extract::Request) -> Response {
    let host = host_of(peer(&req), req.headers());
    policy_file(&st, host.strip_prefix("openpgpkey.").unwrap_or(&host)).await
}

async fn policy_advanced(State(st): State<AppState>, Path(domain): Path<String>) -> Response {
    policy_file(&st, &domain.to_ascii_lowercase()).await
}

/// Public routes (no session) under `/.well-known/openpgpkey/`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/.well-known/openpgpkey/hu/{hash}", get(direct))
        .route("/.well-known/openpgpkey/policy", get(policy_direct))
        .route("/.well-known/openpgpkey/{domain}/hu/{hash}", get(advanced))
        .route("/.well-known/openpgpkey/{domain}/policy", get(policy_advanced))
}

// ---------- Lookup on other domains ----------

/// Looks up an external address's key via WKD (advanced and, failing that, direct). With the same
/// anti-SSRF defenses as the image proxy: no internal addresses, no redirects, 64 KB and 8 s.
pub async fn fetch_external(db: &Db, email: &str) -> Option<pgp::ParsedKey> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let allow = crate::privacy::proxy::allow_list(db).await;
    for url in lookup_urls(email)? {
        let Ok(u) = reqwest::Url::parse(&url) else { continue };
        let Some(host) = u.host_str().map(str::to_string) else { continue };
        let Ok(addrs) = crate::privacy::proxy::resolve_checked(&host, &allow).await else { continue };
        let Ok(client) = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .user_agent("WKD/1.0")
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .resolve_to_addrs(&host, &addrs)
            .build()
        else {
            continue;
        };
        let Ok(mut resp) = client.get(u).send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let mut body = Vec::new();
        let mut too_big = false;
        while let Ok(Some(chunk)) = resp.chunk().await {
            if body.len() + chunk.len() > 64 * 1024 {
                too_big = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        if too_big {
            continue;
        }
        if let Ok(k) = pgp::parse_public_key(&body) {
            if k.has_email(email) {
                return Some(k);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_the_draft_example() {
        // Example from the draft: Joe.Doe@Example.ORG
        assert_eq!(local_hash("Joe.Doe"), "iy9q119eutrkn8s1mk4r39qejnbu3n5q");
        let [adv, dir] = lookup_urls("Joe.Doe@Example.ORG").unwrap();
        assert_eq!(adv, "https://openpgpkey.example.org/.well-known/openpgpkey/example.org/hu/iy9q119eutrkn8s1mk4r39qejnbu3n5q?l=Joe.Doe");
        assert_eq!(dir, "https://example.org/.well-known/openpgpkey/hu/iy9q119eutrkn8s1mk4r39qejnbu3n5q?l=Joe.Doe");
    }

    #[test]
    fn zbase32_basics() {
        assert_eq!(zbase32(&[]), "");
        assert_eq!(zbase32(&[0]), "yy");
        assert_eq!(zbase32(&[0xff]), "9h");
    }
}
