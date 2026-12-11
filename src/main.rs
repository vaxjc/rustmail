use rustmail::{
    api::{self, AppState, HttpConfig},
    events::Events,
    users,
    auth::{Authenticator, DnsAuth, NoAuth},
    blob::{BlobStore, FsBlobStore},
    config::Config,
    db,
    directory::Directory,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::SmtpServer,
};
use std::sync::Arc;
use tokio::{net::TcpListener, sync::watch};
use tracing::info;

const USAGE: &str = "Uso:
  rustmail serve                 Arranca SMTP + workers
  rustmail add-user <email> <nombre> <contraseña>   Crea un usuario con su buzón
  rustmail add-mailbox <email>   Da de alta un buzón (y su dominio)
  rustmail inbox <email>         Lista los hilos de un buzón
  rustmail seed-demo             Carga usuarios y datos de ejemplo (demo@rustmail.local / demo1234)
  rustmail keys init [--out ARCHIVO] | status | rotate --new-key-file ARCHIVO | rotate --data
                                 Clave maestra del cifrado en reposo (ver docs/seguridad.md)
  rustmail db encrypt [--keep-plain]   Cifra la BD con SQLCipher (binario con --features sqlcipher)
  rustmail backup create --out ARCHIVO [--sin-blobs] | restore --in ARCHIVO [--key-file K] [--force]
  rustmail direct-check [--domain D]... [--hostname H] [--no-probe] [--json]   ¿Puede este servidor enviar correo? (DNS a crear)";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cfg = Config::from_env()?;
    // Proxies de confianza (RUSTMAIL_TRUSTED_PROXIES): un valor que no se entiende no arranca.
    rustmail::trust::validate_env()?;
    if let Some(path) = cfg
        .database_url
        .strip_prefix("sqlite://")
        .and_then(|p| p.split('?').next())
    {
        if let Some(dir) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Comandos del cifrado en reposo: trabajan con la clave y la BD por su cuenta (no generan claves).
    if let Some(res) = crypto_command(&args).await {
        return res;
    }
    // Arranque seguro: si hay datos cifrados y falta la clave (o no es la buena), no arranca; en una
    // instalación nueva genera la clave maestra junto al directorio de datos y avisa de que se guarde.
    let started = match rustmail::crypto::startup(&cfg.database_url, &cfg.blob_dir).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("RustMail no puede arrancar: {e}");
            std::process::exit(1);
        }
    };
    if let Some(path) = &started.runtime.generated_key {
        tracing::warn!(archivo = %path.display(), "clave maestra generada: guárdala fuera del servidor; si se pierde, se pierden los datos");
        eprintln!("{}", rustmail::crypto::generated_key_banner(path));
    }
    let keyring = started.keyring.clone();
    let pool = started.db.clone();
    let directory = Directory::new(pool.clone());
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["serve"] | [] => serve(cfg, pool, directory, keyring).await,
        ["add-mailbox", email] => {
            let id = directory.add_mailbox(email).await?;
            println!("Buzón {email} → {id}");
            Ok(())
        }
        ["inbox", email] => inbox(&pool, email).await,
        ["seed-demo"] => seed_demo(&cfg, &pool, &keyring).await,
        ["direct-check", rest @ ..] => rustmail::direct_send::cli_check(&cfg, &pool, rest).await,
        ["add-user", email, name, password] => {
            let u = users::create_user(&pool, email, name, password).await?;
            println!("Usuario {} ({}) creado", u.email, u.name);
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

async fn serve(cfg: Config, pool: db::Db, directory: Directory, keyring: rustmail::crypto::Keyring) -> anyhow::Result<()> {
    // Todo lo que se guarda en el almacén (correo, adjuntos, Drive) se cifra en reposo.
    let blobs: Arc<dyn BlobStore> = rustmail::crypto::EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&cfg.blob_dir)), keyring.clone());
    let queue = Queue::new(pool.clone());
    let auth: Arc<dyn Authenticator> = if cfg.verify_auth {
        Arc::new(DnsAuth::new(&cfg.hostname)?)
    } else {
        Arc::new(NoAuth)
    };
    let events = Events::default();
    let mut ingestor = Ingestor::new(pool.clone(), blobs.clone(), auth, events.clone());
    ingestor.relay_url = cfg.relay_url.clone();
    if cfg.relay_url.is_none() {
        tracing::info!("sin RUSTMAIL_RELAY_URL: el servidor de envío se configura en Administración → Envío y recepción");
    }

    let (stop_tx, stop_rx) = watch::channel(false);
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..cfg.workers {
        tasks.spawn(ingest::run_worker(
            queue.clone(),
            ingestor.clone(),
            stop_rx.clone(),
        ));
    }
    // Cifrado en reposo: secretos y blobs antiguos (reanudable) y reenvoltura tras rotar la clave de datos.
    tasks.spawn(rustmail::crypto::migrate::run_maintenance(keyring.clone(), cfg.blob_dir.clone(), stop_rx.clone()));
    // Copias de seguridad cifradas programadas al almacenamiento S3/R2 (si se activan).
    let work_dir = cfg.blob_dir.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| ".".into());
    tasks.spawn(rustmail::crypto::backup::run_scheduler(pool.clone(), keyring.master.clone(), cfg.blob_dir.clone(), work_dir, stop_rx.clone()));
    // Devuelve a Recibidos las conversaciones pospuestas cuando llega su hora.
    tasks.spawn(rustmail::rules::run_sweeper(pool.clone(), ingestor.events.clone(), stop_rx.clone()));
    // Bóveda: borra el MIME en claro de lo que ya se guardó cifrado en cuanto nada lo necesita.
    tasks.spawn(rustmail::vault::run_sweeper(pool.clone(), ingestor.blobs.clone(), stop_rx.clone()));
    // IA: resumen diario a la hora de cada usuario (hora local del servidor) y seguimientos.
    tasks.spawn(rustmail::ai_triage::run_scheduler(pool.clone(), stop_rx.clone()));
    // Drive: vacía la papelera de más de 30 días, subidas abandonadas y contenido huérfano.
    tasks.spawn(rustmail::drive::Drive::new(pool.clone(), blobs.clone()).run_sweeper(stop_rx.clone()));
    // Correo: caduca mensajes y copias protegidas vencidas (deja la lápida) y borra cifrados huérfanos.
    tasks.spawn(rustmail::protected::run_sweeper(ingestor.clone(), stop_rx.clone()));
    // Privacidad: borra las IP más antiguas que el plazo de «Retención de IPs» (cada hora).
    tasks.spawn(rustmail::privacy::retention::run_cleaner(pool.clone(), stop_rx.clone()));
    let listener = TcpListener::bind(cfg.smtp_addr).await?;
    // Cifrado del correo entrante: certificado del MX (PEM o ACME), STARTTLS y TLS implícito opcional.
    let cf_api = rustmail::envvar::var("RUSTMAIL_CLOUDFLARE_API").unwrap_or_else(|_| rustmail::cloudflare::DEFAULT_API.into());
    let tls_hub = rustmail::mail_tls::TlsHub::new(rustmail::mail_tls::TlsOptions::from_env(&cfg.hostname, &cf_api)?);
    tls_hub.load_initial().await;
    tasks.spawn(tls_hub.clone().run(pool.clone(), stop_rx.clone()));
    // Envío desde el propio servidor (cola directa) y, en el rol `relay`, el servidor de envío autenticado (587/465).
    rustmail::direct_send::start(&cfg, pool.clone(), blobs.clone(), queue.clone(), tls_hub.clone(), stop_rx.clone(), &mut tasks).await?;
    let mut state = AppState::new(
        pool.clone(),
        ingestor.clone(),
        queue.clone(),
        events,
        HttpConfig {
            base_url: cfg.base_url.clone(),
            ice_servers: cfg.ice_servers.clone(),
            secure_cookies: cfg.secure_cookies,
            web_dir: cfg.web_dir.clone(),
            hostname: cfg.hostname.clone(),
            smtp_addr: cfg.smtp_addr.to_string(),
            max_message_bytes: cfg.limits.max_message_bytes,
            cloudflare_api: rustmail::envvar::var("RUSTMAIL_CLOUDFLARE_API").unwrap_or_else(|_| rustmail::cloudflare::DEFAULT_API.into()),
        },
    );
    state.mail_tls = tls_hub.clone();
    let http = tokio::net::TcpListener::bind(cfg.http_addr).await?;
    info!(addr = %cfg.http_addr, "HTTP escuchando");
    let mut http_stop = stop_rx.clone();
    tasks.spawn(async move {
        let app = api::router(state);
        // Con la IP del cliente: límites de intentos de inicio de sesión y lista de sesiones.
        let res = axum::serve(http, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(async move {
            let _ = http_stop.changed().await;
        });
        if let Err(e) = res.await {
            tracing::error!(error = %e, "HTTP se detuvo");
        }
    });
    let smtp = SmtpServer::new(&cfg, directory, blobs, queue).with_tls(tls_hub.clone());
    if let Some(addr) = tls_hub.options().smtps_addr {
        let tls_listener = TcpListener::bind(addr).await?;
        let (smtps, smtps_stop) = (smtp.clone(), stop_rx.clone());
        tasks.spawn(async move {
            if let Err(e) = smtps.serve_implicit_tls(tls_listener, smtps_stop).await {
                tracing::error!(error = %e, "SMTP con TLS implícito se detuvo");
            }
        });
    }
    let smtp_stop = stop_rx.clone();
    tasks.spawn(async move {
        if let Err(e) = smtp.serve(listener, smtp_stop).await {
            tracing::error!(error = %e, "SMTP se detuvo");
        }
    });

    shutdown_signal().await;
    info!("apagando: terminando trabajos en curso…");
    let _ = stop_tx.send(true);
    while tasks.join_next().await.is_some() {}
    Ok(())
}

async fn inbox(pool: &db::Db, email: &str) -> anyhow::Result<()> {
    let rows: Vec<(String, Option<String>, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT t.id, t.subject, t.snippet, t.message_count, t.unread_count FROM threads t
         JOIN mailboxes m ON m.id = t.mailbox_id WHERE m.address = ?
         ORDER BY t.last_message_at DESC LIMIT 50",
    )
    .bind(email.to_lowercase())
    .fetch_all(pool)
    .await?;
    for (id, subject, snippet, count, unread) in rows {
        println!(
            "{id}  [{count} msg, {unread} sin leer]  {}  — {}",
            subject.unwrap_or_default(),
            snippet.unwrap_or_default()
        );
    }
    Ok(())
}

/// Datos de ejemplo para probar la interfaz. Idempotente a medias: si los usuarios existen, no hace nada.
async fn seed_demo(cfg: &Config, pool: &db::Db, keyring: &rustmail::crypto::Keyring) -> anyhow::Result<()> {
    use rustmail::{calendar, send::{self, SendRequest}, smtp::{InboundJob, InboundRecipient, INBOUND_JOB}, util};
    if users::user_by_email(pool, "demo@rustmail.local").await?.is_some() {
        println!("Los datos de ejemplo ya existen. Entra con demo@rustmail.local / demo1234");
        return Ok(());
    }
    let demo = users::create_user(pool, "demo@rustmail.local", "Daniela Demo", "demo1234").await?;
    let laura = users::create_user(pool, "laura@rustmail.local", "Laura Ventas", "demo1234").await?;
    let blobs: Arc<dyn BlobStore> = rustmail::crypto::EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&cfg.blob_dir)), keyring.clone());
    let queue = Queue::new(pool.clone());
    let ing = Ingestor::new(pool.clone(), blobs.clone(), Arc::new(NoAuth), Events::default());

    let msg = |to: &str, subject: &str, text: &str| SendRequest {
        to: vec![to.into()], cc: vec![], bcc: vec![], subject: subject.into(), text: text.into(), html: None, reply_to_message_id: None, ..Default::default()
    };
    send::send_message(&ing, &queue, &laura, msg("demo@rustmail.local", "Cliente interesado en el plan anual", "Hola Daniela,\n\nEl cliente de ayer quiere una demo el jueves. ¿Te encargas tú?\n\nLaura")).await?;
    send::send_message(&ing, &queue, &laura, msg("demo@rustmail.local", "Informe de ventas de noviembre", "Te adjunto el resumen: +18% respecto a octubre.")).await?;
    send::send_message(&ing, &queue, &demo, msg("laura@rustmail.local", "Guion de llamada", "Laura, te paso el guion actualizado para las llamadas de mañana.")).await?;

    // Correo externo de ejemplo: un boletín (Promociones) y un correo HTML de un cliente.
    let mailbox = demo.mailbox_id.clone();
    for raw in [
        "From: Tienda Ejemplo <ofertas@tienda.example>\r\nTo: demo@rustmail.local\r\nSubject: 30% en todo el catalogo\r\nList-Unsubscribe: <https://tienda.example/baja>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<h1 style=\"color:#c2410c\">Solo hoy</h1><p>30% de descuento en todo.</p><script>alert(1)</script>",
        "From: Marta Cliente <marta@cliente.example>\r\nTo: demo@rustmail.local\r\nSubject: Duda sobre la factura\r\nMessage-ID: <factura1@cliente.example>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nBuenos dias, en la factura 2026-114 aparece un importe distinto al presupuesto. Me lo podeis revisar?\r\n",
    ] {
        let key = blobs.put(raw.as_bytes()).await?;
        queue.enqueue(INBOUND_JOB, &InboundJob {
            blob_key: key, size: raw.len(), remote_ip: "192.0.2.10".into(), helo: "mail.example".into(),
            envelope_from: "remitente@example.com".into(),
            recipients: vec![InboundRecipient { address: "demo@rustmail.local".into(), mailbox_id: mailbox.clone() }],
            received_at: util::now(), trusted: false,
        }).await?;
    }
    while ingest::run_once(&queue, &ing).await? {}

    // Calendario: una demo con videollamada mañana a las 10:00 UTC y una reunión interna.
    let tomorrow = (util::now() / 86400 + 1) * 86400;
    let ev = |title: &str, h: i64, dur: i64, meet: bool, with: &[&str]| calendar::EventInput {
        title: Some(title.into()), start_at: Some(tomorrow + h * 3600), end_at: Some(tomorrow + h * 3600 + dur * 60),
        with_meet: Some(meet), attendees: Some(with.iter().map(|s| s.to_string()).collect()), ..Default::default()
    };
    calendar::create(pool, &demo, ev("Demo con cliente", 10, 45, true, &["laura@rustmail.local"])).await.map_err(anyhow::Error::msg)?;
    calendar::create(pool, &demo, ev("Reunión de equipo", 15, 30, false, &[])).await.map_err(anyhow::Error::msg)?;

    // Salas: recepción con sala de espera y una sala por comercial.
    for (owner, name) in [(&demo, "Recepción de ventas"), (&demo, "Sala de Daniela"), (&laura, "Sala de Laura")] {
        sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES (?, ?, ?, 1, ?)")
            .bind(rustmail::meet::new_room_code()).bind(name).bind(&owner.id).bind(util::now()).execute(pool).await?;
    }
    println!("Listo. Entra con demo@rustmail.local / demo1234 (o laura@rustmail.local / demo1234).");
    Ok(())
}

/// `keys …`, `db encrypt` y `backup …` (los mismos que `rustmail-cli keys …`). `None` si no es uno de ellos.
async fn crypto_command(args: &[String]) -> Option<anyhow::Result<()>> {
    use rustmail::crypto::cli;
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let flag = |name: &str| a.contains(&name);
    let value = |name: &str| a.iter().position(|x| *x == name).and_then(|i| a.get(i + 1)).map(std::path::PathBuf::from);
    Some(match a.as_slice() {
        ["keys", "init", ..] => cli::keys_init(value("--out")),
        ["keys", "status"] => cli::keys_status().await,
        ["keys", "rotate", ..] if flag("--data") => cli::keys_rotate_data().await,
        ["keys", "rotate", ..] => match value("--new-key-file") {
            Some(p) => cli::keys_rotate(p).await,
            None => Err(anyhow::anyhow!("indica --new-key-file ARCHIVO (se genera si no existe) o --data")),
        },
        ["db", "encrypt", ..] => cli::db_encrypt(flag("--keep-plain")).await,
        ["backup", "create", ..] => match value("--out") {
            Some(p) => cli::backup_create(p, !flag("--sin-blobs")).await,
            None => Err(anyhow::anyhow!("indica --out ARCHIVO")),
        },
        ["backup", "restore", ..] => match value("--in") {
            Some(p) => cli::backup_restore(p, value("--key-file"), flag("--force")).await,
            None => Err(anyhow::anyhow!("indica --in ARCHIVO")),
        },
        ["keys", ..] | ["db", ..] | ["backup", ..] => Err(anyhow::anyhow!("comando no reconocido; ver `rustmail` sin argumentos")),
        _ => return None,
    })
}

/// Ctrl+C o SIGTERM (lo que envían Docker y systemd al parar el servicio).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
