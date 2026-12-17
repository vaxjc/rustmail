//! One-step setup of Resend, SendGrid, Mailgun, Postmark and Amazon SES against simulated APIs.

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
};
use base64::Engine;
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db,
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    settings, users,
};
use serde_json::{Value, json};
use sha2::Digest;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Mock {
    /// Services where the domain was registered.
    registered: Vec<String>,
    /// Does the DNS check pass?
    dns_ok: bool,
    /// Every call: "METHOD /path body".
    log: Vec<String>,
    challenge: String,
    /// Records in the simulated Cloudflare zone.
    dns: Vec<Value>,
}
type S = Arc<Mutex<Mock>>;

const DOMAIN: &str = "empresa.test";

fn reply(status: u16, v: Value) -> (StatusCode, Json<Value>) {
    (StatusCode::from_u16(status).unwrap(), Json(v))
}

async fn mock(State(s): State<S>, method: Method, uri: Uri, h: HeaderMap, body: Bytes) -> (StatusCode, Json<Value>) {
    let mut m = s.lock().unwrap();
    let text = String::from_utf8_lossy(&body).to_string();
    let path = uri.path().to_string();
    m.log.push(format!("{method} {path} {text}"));
    let b: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let auth = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (service, rest) = path.trim_start_matches('/').split_once('/').unwrap();
    let known = m.registered.iter().any(|r| r == service);
    let get = method == Method::GET;
    let post = method == Method::POST;
    let valid = m.dns_ok;
    match service {
        "resend" => {
            if rest == "oauth/register" {
                assert_eq!(b["token_endpoint_auth_method"], "none");
                return reply(201, json!({"client_id": "rs-1"}));
            }
            if rest == "oauth/token" {
                let f: HashMap<String, String> = form_urlencoded::parse(&body).into_owned().collect();
                let c = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(f["code_verifier"].as_bytes()));
                assert_eq!((c, f["client_id"].as_str()), (m.challenge.clone(), "rs-1"));
                return reply(200, json!({"access_token": "clave-buena", "refresh_token": "r1", "expires_in": 900}));
            }
            if auth != "Bearer clave-buena" {
                return reply(401, json!({"message": "API key is invalid"}));
            }
            let d = json!({"id": "d1", "name": DOMAIN, "status": if valid { "verified" } else { "pending" }, "records": [
                {"record": "SPF", "name": "send", "type": "MX", "value": "feedback-smtp.eu-west-1.amazonses.com", "priority": 10, "status": "pending"},
                {"record": "SPF", "name": "send", "type": "TXT", "value": "v=spf1 include:amazonses.com ~all", "status": "pending"},
                {"record": "DKIM", "name": "resend._domainkey", "type": "TXT", "value": "p=MIGf", "status": "pending"},
                {"record": "Receiving", "name": "", "type": "MX", "value": "inbound-smtp.resend.com", "priority": 10, "status": "pending"},
            ]});
            match (post, rest) {
                (false, "domains") => reply(200, json!({"data": if known { json!([d]) } else { json!([]) }})),
                (true, "domains") => {
                    m.registered.push(service.into());
                    reply(201, d)
                }
                (false, "domains/d1") => reply(200, d),
                (true, "domains/d1/verify") => reply(200, json!({"id": "d1"})),
                (false, "domains/d1/connect-link") => {
                    reply(200, json!({"supported": true, "links": [{"purpose": "sending", "url": "https://dns.test/aplicar"}]}))
                }
                (true, "api-keys") => {
                    assert_eq!(b["permission"], "sending_access");
                    reply(201, json!({"id": "k1", "token": "re_solo_envio"}))
                }
                _ => reply(404, Value::Null),
            }
        }
        "sendgrid" => {
            if auth != "Bearer clave-buena" {
                return reply(401, json!({"errors": [{"message": "authorization required"}]}));
            }
            let d = json!({"id": 7, "domain": DOMAIN, "automatic_security": true, "valid": valid, "dns": {
                "mail_cname": {"type": "cname", "host": "em1.empresa.test", "data": "u1.wl.sendgrid.net"},
                "dkim1": {"type": "cname", "host": "s1._domainkey.empresa.test", "data": "s1.domainkey.u1.wl.sendgrid.net"},
            }});
            match (post, rest) {
                (false, "v3/whitelabel/domains") => reply(200, if known { json!([d]) } else { json!([]) }),
                (true, "v3/whitelabel/domains") => {
                    m.registered.push(service.into());
                    reply(201, d)
                }
                (true, "v3/whitelabel/domains/7/validate") => reply(200, json!({"id": 7, "valid": valid})),
                (true, "v3/api_keys") => {
                    assert_eq!(b["scopes"], json!(["mail.send"]));
                    reply(201, json!({"api_key": "SG.solo_envio"}))
                }
                _ => reply(404, Value::Null),
            }
        }
        "mailgun" => {
            assert!(auth.starts_with("Basic "));
            let d = json!({"domain": {"name": DOMAIN, "state": if valid { "active" } else { "unverified" }},
                "sending_dns_records": [
                    {"record_type": "TXT", "name": DOMAIN, "value": "v=spf1 include:mailgun.org ~all"},
                    {"record_type": "TXT", "name": "k1._domainkey.empresa.test", "value": "k=rsa; p=MIGf"}],
                "receiving_dns_records": [{"record_type": "MX", "value": "mxa.mailgun.org", "priority": "10"}]});
            match (method.as_str(), rest) {
                ("GET", "v4/domains/empresa.test") if known => reply(200, d),
                ("GET", "v4/domains/empresa.test") => reply(404, json!({"message": "Domain not found"})),
                ("POST", "v4/domains") => {
                    m.registered.push(service.into());
                    reply(200, d)
                }
                ("PUT", "v4/domains/empresa.test/verify") => reply(200, d),
                // The user already exists: its password is changed instead.
                ("POST", "v3/domains/empresa.test/credentials") => reply(409, json!({"message": "Login already exists"})),
                ("PUT", "v3/domains/empresa.test/credentials/rustmail") => reply(200, json!({"message": "Password changed"})),
                _ => reply(404, Value::Null),
            }
        }
        "postmark" => {
            assert_eq!(h["x-postmark-account-token"], "clave-buena");
            let d = json!({"ID": 9, "Name": DOMAIN, "DKIMVerified": valid, "ReturnPathDomainVerified": valid,
                "DKIMPendingHost": "2026pm._domainkey.empresa.test", "DKIMPendingTextValue": "k=rsa;p=MIGf", "DKIMHost": "", "DKIMTextValue": "",
                "ReturnPathDomain": "pm-bounces.empresa.test", "ReturnPathDomainCNAMEValue": "pm.mtasv.net"});
            match (method.as_str(), rest) {
                ("GET", "domains") => reply(200, json!({"Domains": if known { json!([{"ID": 9, "Name": DOMAIN}]) } else { json!([]) }})),
                ("POST", "domains") => {
                    m.registered.push(service.into());
                    reply(200, d)
                }
                ("GET", "domains/9") | ("PUT", "domains/9/verifyDkim") | ("PUT", "domains/9/verifyReturnPath") => reply(200, d),
                ("GET", "servers") => reply(200, json!({"Servers": []})),
                ("POST", "servers") => {
                    assert_eq!(b["SmtpApiActivated"], true);
                    reply(200, json!({"ID": 1, "Name": "RustMail", "ApiTokens": ["token-servidor"]}))
                }
                _ => reply(404, Value::Null),
            }
        }
        "ses" => {
            assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=clave-buena/") && auth.contains("/eu-west-1/ses/aws4_request"), "{auth}");
            match (method.as_str(), rest) {
                ("GET", "v2/email/identities/empresa.test") if known => reply(
                    200,
                    json!({"VerifiedForSendingStatus": valid, "MailFromAttributes": {},
                        "DkimAttributes": {"Tokens": ["aaa", "bbb", "ccc"], "Status": "PENDING"}}),
                ),
                ("GET", "v2/email/identities/empresa.test") => reply(404, json!({"message": "not found"})),
                ("POST", "v2/email/identities") => {
                    m.registered.push(service.into());
                    reply(200, json!({}))
                }
                ("PUT", "v2/email/identities/empresa.test/mail-from") => {
                    assert_eq!(b["BehaviorOnMxFailure"], "USE_DEFAULT_VALUE");
                    reply(200, json!({}))
                }
                ("GET", "v2/email/account") => reply(200, json!({"ProductionAccessEnabled": false})),
                _ => reply(404, Value::Null),
            }
        }
        "cf" => {
            let ok = |v: Value| reply(200, json!({"success": true, "errors": [], "result": v}));
            let q: HashMap<String, String> = form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()).into_owned().collect();
            match (method.as_str(), rest) {
                ("GET", "zones") => ok(match q.get("name") {
                    Some(n) if n != DOMAIN => json!([]),
                    _ => json!([{"id": "z1", "name": DOMAIN, "status": "active", "account": {"id": "a1", "name": "E"}}]),
                }),
                ("GET", "zones/z1/dns_records") => {
                    ok(json!(m.dns.iter().filter(|r| r["type"] == q["type"] && r["name"] == q["name"]).collect::<Vec<_>>()))
                }
                ("POST", "zones/z1/dns_records") => {
                    let mut r = b.clone();
                    r["id"] = json!(format!("r{}", m.dns.len()));
                    m.dns.push(r.clone());
                    ok(r)
                }
                (_, p) if p.starts_with("zones/z1/dns_records/") => {
                    let id = p.rsplit('/').next().unwrap().to_string();
                    let r = m.dns.iter_mut().find(|r| r["id"] == id).unwrap();
                    r["content"] = b["content"].clone();
                    ok(r.clone())
                }
                _ => reply(404, Value::Null),
            }
        }
        _ => {
            let _ = get;
            reply(404, Value::Null)
        }
    }
}

async fn call(c: &reqwest::Client, m: reqwest::Method, url: &str, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(m, url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn one_step_setup() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    use reqwest::Method as M;
    let s: S = Default::default();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_url = format!("http://{}", l.local_addr().unwrap());
    let app = Router::new().fallback(mock).with_state(s.clone());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    // The only test in this binary: nothing else reads the environment at the same time.
    unsafe { std::env::set_var("RUSTMAIL_PROVIDERS_API", &mock_url) };

    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@empresa.test", "Ana", "clave-segura-1").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let state = AppState::new(
        db.clone(),
        ing,
        Queue::new(db.clone()),
        events,
        HttpConfig {
            base_url: "https://rustmail.test".into(),
            ice_servers: json!([]),
            secure_cookies: false,
            web_dir: dir.path().join("web"),
            hostname: "mx.rustmail.test".into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1 << 20,
            cloudflare_api: format!("{mock_url}/cf"),
        },
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = format!("http://{}/api", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, api::router(state)).await.unwrap() });
    let ana = reqwest::Client::builder().cookie_store(true).build().unwrap();
    call(&ana, M::POST, &format!("{b}/auth/login"), Some(json!({"email": "ana@empresa.test", "password": "clave-segura-1"}))).await;
    let id: String = sqlx::query_scalar("SELECT id FROM domains WHERE name = $1").bind(DOMAIN).fetch_one(&db).await.unwrap();
    let url = format!("{b}/admin/domains/{id}/sending-setup");

    // Only admins, and nothing without a key.
    assert_eq!(call(&reqwest::Client::new(), M::GET, &url, None).await.0, 401);
    let (st, v) = call(&ana, M::GET, &url, None).await;
    assert_eq!(st, 200);
    assert_eq!(v["providers"].as_array().unwrap().len(), 5);
    assert_eq!(v["dns_at_cloudflare"], false);
    assert_eq!(call(&ana, M::POST, &url, Some(json!({"provider": "sendgrid"}))).await.0, 400);
    assert_eq!(call(&ana, M::POST, &url, Some(json!({"provider": "resend"}))).await.0, 400, "not connected");
    assert_eq!(call(&ana, M::POST, &url, Some(json!({"provider": "ses", "key": "x", "region": "eu-west-1"}))).await.0, 400, "no secret");
    assert_eq!(call(&ana, M::POST, &url, Some(json!({"provider": "mailgun", "key": "x", "region": "evil.test/"}))).await.0, 400);
    let (_, v) = call(&ana, M::POST, &url, Some(json!({"provider": "resend", "key": "mala"}))).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("API key is invalid"), "{v}");

    // A relay that works today must stay until the new one is verified.
    let before = settings::Relay {
        host: "smtp.actual.test".into(),
        port: 587,
        username: "u".into(),
        password: "p".into(),
        security: settings::Security::Starttls,
    };
    settings::set(&db, settings::RELAY, &before).await.unwrap();
    let relay = async || settings::relay(&db).await.unwrap().unwrap();

    // Without Cloudflare: the records to copy (never an MX for the domain itself) and, with Resend, a link.
    let expected: [(&str, &str, u16, &str, &str); 5] = [
        ("resend", "smtp.resend.com", 465, "resend", "re_solo_envio"),
        ("sendgrid", "smtp.sendgrid.net", 465, "apikey", "SG.solo_envio"),
        ("mailgun", "smtp.mailgun.org", 465, "rustmail@empresa.test", ""),
        ("postmark", "smtp.postmarkapp.com", 587, "token-servidor", "token-servidor"),
        ("ses", "email-smtp.eu-west-1.amazonaws.com", 465, "clave-buena", ""),
    ];
    let input = |p: &str| {
        let region = match p {
            "ses" | "resend" => "eu-west-1",
            "postmark" => "",
            _ => "us",
        };
        json!({"provider": p, "key": "clave-buena", "secret": "secreta", "region": region})
    };
    for (p, host, port, user, pass) in expected {
        settings::set(&db, settings::RELAY, &before).await.unwrap();
        s.lock().unwrap().dns_ok = false;
        let (st, v) = call(&ana, M::POST, &url, Some(input(p))).await;
        assert_eq!((st, &v["pending"], &v["ok"]), (200, &json!(true), &json!(false)), "{p}: {v}");
        let recs = v["records"].as_array().unwrap();
        assert!(recs.len() >= 2, "{p}: {v}");
        for r in recs {
            let name = r["name"].as_str().unwrap();
            assert!(name.ends_with(DOMAIN) && !name.ends_with("empresa.test.empresa.test"), "{p}: {r}");
            assert!(!(r["type"] == "MX" && name == DOMAIN), "{p} would take over the domain's mail: {r}");
            assert_eq!(r["published"], false);
        }
        assert_eq!(v["dns_link"].is_string(), p == "resend", "{p}");
        assert_eq!(relay().await.host, before.host, "{p}: the sending server changes only once verified");

        s.lock().unwrap().dns_ok = true;
        let (_, v) = call(&ana, M::POST, &url, Some(input(p))).await;
        assert_eq!(v["ok"], true, "{p}: {v}");
        assert!(!v.to_string().contains("solo_envio") && !v.to_string().contains("token-servidor"), "{p}: credentials aren't returned");
        let r = relay().await;
        assert_eq!((r.host.as_str(), r.port, r.username.as_str()), (host, port, user), "{p}");
        if !pass.is_empty() {
            assert_eq!(r.password, pass);
        }
        assert!(!r.password.is_empty() && r.password != "secreta");
        assert_eq!(v["steps"].to_string().contains("sandbox"), p == "ses", "{p}: {v}");
        let (_, v) = call(&ana, M::GET, &url, None).await;
        let active: Vec<&Value> = v["providers"].as_array().unwrap().iter().filter(|x| x["active"] == true).collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["id"], p);
        // The registration happened once, even though the setup ran twice.
        assert_eq!(s.lock().unwrap().registered.iter().filter(|r| *r == p).count(), 1);
    }
    // The admin key isn't stored anywhere (with SES it's the SMTP username, by Amazon's design).
    let saved: Vec<String> = sqlx::query_scalar("SELECT key FROM settings").fetch_all(&db).await.unwrap();
    assert!(!saved.iter().any(|k| k.contains("provider") || k.contains("resend")), "{saved:?}");

    // With Cloudflare connected the records are published, merging the SPF and keeping the DMARC policy.
    {
        let mut m = s.lock().unwrap();
        m.dns = vec![
            json!({"id": "r0", "type": "TXT", "name": DOMAIN, "content": "v=spf1 include:zoho.test ~all"}),
            json!({"id": "r1", "type": "TXT", "name": "_dmarc.empresa.test", "content": "v=DMARC1; p=reject"}),
        ];
    }
    let (st, v) = call(&ana, M::PUT, &format!("{b}/admin/cloudflare"), Some(json!({"token": "cf-token-0123456789abcdef"}))).await;
    assert_eq!(st, 200, "{v}");
    for p in ["mailgun", "ses"] {
        let (_, v) = call(&ana, M::POST, &url, Some(input(p))).await;
        assert_eq!(v["ok"], true, "{v}");
        assert!(v["records"].as_array().unwrap().iter().all(|r| r["published"] == true));
    }
    {
        let m = s.lock().unwrap();
        let of = |kind: &str, name: &str| -> Vec<String> {
            m.dns.iter().filter(|r| r["type"] == kind && r["name"] == name).map(|r| r["content"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(of("TXT", DOMAIN), ["v=spf1 include:zoho.test include:mailgun.org ~all"]);
        assert_eq!(of("TXT", "_dmarc.empresa.test"), ["v=DMARC1; p=reject"]);
        assert_eq!(of("CNAME", "aaa._domainkey.empresa.test"), ["aaa.dkim.amazonses.com"]);
        assert_eq!(of("MX", "bounce.empresa.test"), ["feedback-smtp.eu-west-1.amazonses.com"]);
        assert!(of("MX", DOMAIN).is_empty());
    }

    // "Connect with Resend": registers this install once, comes back and sets everything up without a key.
    for _ in 0..2 {
        let (st, v) = call(
            &ana,
            M::POST,
            &format!("{b}/admin/providers/resend/start"),
            Some(json!({"next": format!("/admin/domains/{id}?region=eu-west-1")})),
        )
        .await;
        assert_eq!(st, 200, "{v}");
        let auth = reqwest::Url::parse(v["url"].as_str().unwrap()).unwrap();
        let q: HashMap<String, String> = auth.query_pairs().into_owned().collect();
        assert_eq!(q["redirect_uri"], "https://rustmail.test/api/admin/providers/resend/callback");
        s.lock().unwrap().challenge = q["code_challenge"].clone();
        let r = ana.get(format!("{b}/admin/providers/resend/callback?code=c1&state={}", q["state"])).send().await.unwrap();
        assert_eq!(r.url().path(), format!("/admin/domains/{id}"));
        assert_eq!(r.url().query(), Some("region=eu-west-1&resend=connected"));
    }
    assert_eq!(s.lock().unwrap().log.iter().filter(|l| l.contains("/oauth/register")).count(), 1);
    let (_, v) = call(&ana, M::GET, &url, None).await;
    assert_eq!(v["resend_connected"], true);
    let (_, v) = call(&ana, M::POST, &url, Some(json!({"provider": "resend", "region": "eu-west-1"}))).await;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(relay().await.password, "re_solo_envio");
    let (_, v) = call(&ana, M::GET, &url, None).await;
    assert_eq!(v["resend_connected"], false, "the authorization is forgotten when it's done");
}
