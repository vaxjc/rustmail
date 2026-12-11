//! Arranque (desde `rustmail serve`) y la orden `rustmail direct-check` que usa el instalador.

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

/// Lee el entorno, lanza el motor de la cola directa y, en el rol `relay` (o con
/// `RUSTMAIL_SUBMISSION_ADDR`), el servidor de envío autenticado.
pub async fn start(cfg: &Config, db: Db, blobs: Arc<dyn BlobStore>, queue: Queue, tls: TlsHub, stop: watch::Receiver<bool>, tasks: &mut JoinSet<()>) -> anyhow::Result<()> {
    let role = super::init_from_env(&db).await?;
    let engine = Engine::new(db.clone(), blobs.clone(), queue, Arc::new(SystemNet::new()?), &cfg.hostname);
    tasks.spawn(engine.clone().run(stop.clone()));
    let relay = role == Role::Relay;
    tracing::info!(rol = ?role, modo = ?super::send_mode(&db).await?, "envío de correo");
    // En Docker el contenedor no es root: 5587/5465 dentro, publicados como 587/465.
    let plain = addr("RUSTMAIL_SUBMISSION_ADDR", relay.then_some("0.0.0.0:5587"))?;
    let implicit = addr("RUSTMAIL_SUBMISSIONS_ADDR", relay.then_some("0.0.0.0:5465"))?;
    let server = SubmissionServer::new(db, blobs, &cfg.hostname, cfg.limits.max_message_bytes).with_tls(tls.clone()).with_engine(engine);
    if relay && !tls.available() {
        tracing::warn!("servidor de envío sin certificado TLS todavía: STARTTLS y el 465 no funcionarán hasta que lo haya (Administración → Cifrado)");
    }
    if let Some(a) = plain {
        let l = TcpListener::bind(a).await?;
        let (s, st) = (server.clone(), stop.clone());
        tasks.spawn(async move {
            if let Err(e) = s.serve(l, st).await {
                tracing::error!(error = %e, "el servidor de envío se detuvo");
            }
        });
    }
    if let Some(a) = implicit {
        let l = TcpListener::bind(a).await?;
        tasks.spawn(async move {
            if let Err(e) = server.serve_implicit_tls(l, stop).await {
                tracing::error!(error = %e, "el servidor de envío (TLS) se detuvo");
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
            "--domain" => domains.push(it.next().ok_or_else(|| anyhow::anyhow!("falta el dominio tras --domain"))?.to_ascii_lowercase()),
            "--hostname" => hostname = it.next().ok_or_else(|| anyhow::anyhow!("falta el nombre tras --hostname"))?.to_string(),
            "--no-probe" => probe = false,
            "--json" => as_json = true,
            "--mx" => include_mx = true,
            other => anyhow::bail!("opción desconocida: {other}"),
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
    let r = readiness::run(db, &net, readiness::Input { hostname: &hostname, domains, settings: &settings, probe_port25: probe, include_mx }).await?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&r)?);
        return Ok(());
    }
    print!("{}", render(&r));
    Ok(())
}

/// Texto para la terminal (también lo imprime el instalador).
pub fn render(r: &readiness::Report) -> String {
    use readiness::Level;
    let mark = |l: Level| match l {
        Level::Ok => "  ✓",
        Level::Warn => "  !",
        Level::Fail => "  ✗",
        Level::Unknown => "  ?",
    };
    let mut out = format!("¿Puede este servidor enviar correo? ({}, IP {})\n\n", r.hostname, r.ip.as_deref().unwrap_or("desconocida"));
    for c in &r.checks {
        out.push_str(&format!("{} {}: {}\n", mark(c.status), c.title, c.detail));
        if let Some(f) = &c.fix {
            out.push_str(&format!("      → {f}\n"));
        }
    }
    out.push_str("\nRegistros DNS que necesitas:\n");
    for d in &r.records {
        out.push_str(&format!("{} {:<5} {}\n        {}\n        ({})\n", mark(d.status), d.kind, d.host, d.value, d.note));
    }
    out.push_str(if r.ready { "\nListo para enviar.\n" } else { "\nAún hay cosas que arreglar (✗) antes de enviar desde este servidor.\n" });
    out
}
