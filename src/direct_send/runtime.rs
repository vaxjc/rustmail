//! Startup (from `rustmail serve`) and the `rustmail direct-check` command used by the installer.

use super::{Engine, Role, net::SystemNet, readiness, submission::SubmissionServer};
use crate::{blob::BlobStore, config::Config, db::Db, mail_tls::TlsHub, queue::Queue};
use std::{net::SocketAddr, sync::Arc};
use tokio::{net::TcpListener, sync::watch, task::JoinSet};

fn addr(key: &str, default: Option<&str>) -> anyhow::Result<Option<SocketAddr>> {
    match crate::envvar::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).or(default.map(str::to_string)) {
        Some(v) if v == "off" || v == "no" => Ok(None),
        Some(v) => Ok(Some(v.parse().map_err(|e| anyhow::anyhow!("{key}={v}: {e}"))?)),
        None => Ok(None),
    }
}

/// Reads the environment, starts the direct queue engine and, in the `relay` role (or with
/// `RUSTMAIL_SUBMISSION_ADDR`), the authenticated submission server.
pub async fn start(
    cfg: &Config,
    db: Db,
    blobs: Arc<dyn BlobStore>,
    queue: Queue,
    tls: TlsHub,
    stop: watch::Receiver<bool>,
    tasks: &mut JoinSet<()>,
) -> anyhow::Result<()> {
    let role = super::init_from_env(&db).await?;
    let engine = Engine::new(db.clone(), blobs.clone(), queue, Arc::new(SystemNet::new()?), &cfg.hostname);
    tasks.spawn(engine.clone().run(stop.clone()));
    let relay = role == Role::Relay;
    tracing::info!(role = ?role, mode = ?super::send_mode(&db).await?, "mail sending");
    // In Docker the container isn't root: 5587/5465 inside, published as 587/465.
    let plain = addr("RUSTMAIL_SUBMISSION_ADDR", relay.then_some("0.0.0.0:5587"))?;
    let implicit = addr("RUSTMAIL_SUBMISSIONS_ADDR", relay.then_some("0.0.0.0:5465"))?;
    let server = SubmissionServer::new(db, blobs, &cfg.hostname, cfg.limits.max_message_bytes).with_tls(tls.clone()).with_engine(engine);
    if relay && !tls.available() {
        tracing::warn!("submission server has no TLS certificate yet: STARTTLS and port 465 won't work until it does (Admin → Encryption)");
    }
    if let Some(a) = plain {
        let l = TcpListener::bind(a).await?;
        let (s, st) = (server.clone(), stop.clone());
        tasks.spawn(async move {
            if let Err(e) = s.serve(l, st).await {
                tracing::error!(error = %e, "the submission server stopped");
            }
        });
    }
    if let Some(a) = implicit {
        let l = TcpListener::bind(a).await?;
        tasks.spawn(async move {
            if let Err(e) = server.serve_implicit_tls(l, stop).await {
                tracing::error!(error = %e, "the submission server (TLS) stopped");
            }
        });
    }
    Ok(())
}

/// `rustmail direct-check [--domain D]... [--hostname H] [--no-probe] [--json]`
pub async fn cli_check(cfg: &Config, db: &Db, args: &[&str]) -> anyhow::Result<()> {
    let mut domains = Vec::new();
    let mut hostname = cfg.hostname.clone();
    let (mut probe, mut as_json, mut include_mx) = (true, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match *a {
            "--domain" => domains.push(it.next().ok_or_else(|| anyhow::anyhow!("missing domain after --domain"))?.to_ascii_lowercase()),
            "--hostname" => hostname = it.next().ok_or_else(|| anyhow::anyhow!("missing name after --hostname"))?.to_string(),
            "--no-probe" => probe = false,
            "--json" => as_json = true,
            "--mx" => include_mx = true,
            other => anyhow::bail!("unknown option: {other}"),
        }
    }
    if domains.is_empty() {
        domains = sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(db).await?;
    }
    for d in &domains {
        super::dkim::ensure_keys(db, d).await?;
    }
    let settings = super::direct_settings(db).await?;
    let net = SystemNet::new()?;
    let r =
        readiness::run(db, &net, readiness::Input { hostname: &hostname, domains, settings: &settings, probe_port25: probe, include_mx })
            .await?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&r)?);
        return Ok(());
    }
    print!("{}", render(&r));
    Ok(())
}

/// Text for the terminal (the installer prints it too).
pub fn render(r: &readiness::Report) -> String {
    use readiness::Level;
    let mark = |l: Level| match l {
        Level::Ok => "  ✓",
        Level::Warn => "  !",
        Level::Fail => "  ✗",
        Level::Unknown => "  ?",
    };
    let mut out = format!("Can this server send mail? ({}, IP {})\n\n", r.hostname, r.ip.as_deref().unwrap_or("unknown"));
    for c in &r.checks {
        out.push_str(&format!("{} {}: {}\n", mark(c.status), c.title, c.detail));
        if let Some(f) = &c.fix {
            out.push_str(&format!("      → {f}\n"));
        }
    }
    out.push_str("\nDNS records you need:\n");
    for d in &r.records {
        out.push_str(&format!("{} {:<5} {}\n        {}\n        ({})\n", mark(d.status), d.kind, d.host, d.value, d.note));
    }
    out.push_str(if r.ready { "\nReady to send.\n" } else { "\nThere are still things to fix (✗) before sending from this server.\n" });
    out
}
