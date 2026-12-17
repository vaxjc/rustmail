use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::{Authenticator, DnsAuth, NoAuth},
    blob::{BlobStore, FsBlobStore},
    config::Config,
    db,
    directory::Directory,
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::SmtpServer,
    users,
};
use std::sync::Arc;
use tokio::{net::TcpListener, sync::watch};
use tracing::info;

const USAGE: &str = "Usage:
  rustmail serve                 Starts SMTP + workers
  rustmail add-user <email> <name> <password>   Creates a user with their mailbox
  rustmail add-mailbox <email>   Registers a mailbox (and its domain)
  rustmail promote <email>       Makes an existing user an administrator
  rustmail demote <email>        Removes the administrator role (never the last active one)
  rustmail inbox <email>         Lists a mailbox's threads
  rustmail seed-demo             Loads sample users and data (demo@rustmail.local / demo1234)
  rustmail keys init [--out FILE] | status | rotate --new-key-file FILE | rotate --data
                                 Master key for encryption at rest (see docs/security.md)
  rustmail backup create --out FILE [--no-blobs] | restore --in FILE [--key-file K] [--force]
  rustmail direct-check [--domain D]... [--hostname H] [--no-probe] [--json]   Can this server send mail? (DNS records to create)";

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--version") {
        println!("rustmail {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // A newer version downloaded by "Update now" takes over this process here.
    rustmail::self_update::launch(&args);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(run(args.clone()))?;
    if rustmail::self_update::restarting() {
        runtime.shutdown_timeout(std::time::Duration::from_secs(5));
        rustmail::self_update::restart(&args);
        anyhow::bail!("the new version could not be started");
    }
    Ok(())
}

async fn run(args: Vec<String>) -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let cfg = Config::from_env()?;
    // Trusted proxies (RUSTMAIL_TRUSTED_PROXIES): a value that can't be parsed stops startup.
    rustmail::trust::validate_env()?;
    // Encryption-at-rest commands: they work with the key and the DB on their own (they don't generate keys).
    if let Some(res) = crypto_command(&args).await {
        return res;
    }
    // Safe startup: if there is encrypted data and the key is missing (or wrong), it doesn't start; on a
    // fresh install it generates the master key next to the data directory and warns to back it up.
    let started = match rustmail::crypto::startup(&cfg.database_url, &cfg.blob_dir).await {
        Ok(s) => s,
        Err(e) => {
            rustmail::self_update::startup_failed(&e);
            eprintln!("RustMail can't start: {e}");
            std::process::exit(1);
        }
    };
    if let Some(path) = &started.runtime.generated_key {
        tracing::warn!(file = %path.display(), "master key generated: store it off the server; if it's lost, the data is lost");
        eprintln!("{}", rustmail::crypto::generated_key_banner(path));
    }
    let keyring = started.keyring.clone();
    let pool = started.db.clone();
    let directory = Directory::new(pool.clone());
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve"] | [] => serve(cfg, pool, directory, keyring).await,
        ["add-mailbox", email] => {
            let id = directory.add_mailbox(email).await?;
            println!("Mailbox {email} → {id}");
            Ok(())
        }
        ["inbox", email] => inbox(&pool, email).await,
        ["seed-demo"] => seed_demo(&cfg, &pool, &keyring).await,
        ["direct-check", rest @ ..] => rustmail::direct_send::cli_check(&cfg, &pool, rest).await,
        ["add-user", email, name, password] => {
            let u = users::create_user(&pool, email, name, password).await?;
            println!("User {} ({}) created", u.email, u.name);
            Ok(())
        }
        ["promote", email] => set_admin(&pool, email, true).await,
        ["demote", email] => set_admin(&pool, email, false).await,
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

async fn serve(cfg: Config, pool: db::Db, directory: Directory, keyring: rustmail::crypto::Keyring) -> anyhow::Result<()> {
    // Everything saved in the store (mail, attachments, Drive) is encrypted at rest.
    let blobs: Arc<dyn BlobStore> = rustmail::crypto::EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&cfg.blob_dir)), keyring.clone());
    let queue = Queue::new(pool.clone());
    let auth: Arc<dyn Authenticator> = if cfg.verify_auth { Arc::new(DnsAuth::new(&cfg.hostname)?) } else { Arc::new(NoAuth) };
    let events = Events::default();
    let mut ingestor = Ingestor::new(pool.clone(), blobs.clone(), auth, events.clone());
    ingestor.relay_url = cfg.relay_url.clone();
    ingestor.hostname = cfg.hostname.clone();
    if cfg.relay_url.is_none() {
        tracing::info!("no RUSTMAIL_RELAY_URL: the outgoing server is configured in Admin → Sending and receiving");
    }

    // Calls live in memory: a transcription that was running when the server stopped is closed and analysed.
    if let Err(e) = rustmail::meet_ai::close_orphans(&pool, &queue).await {
        tracing::warn!(error = %e, "could not close the transcriptions left open");
    }
    // Calls in progress when the server stopped can be resumed for a few minutes (see meet::after_restart).
    if let Err(e) = rustmail::meet::after_restart(&pool).await {
        tracing::warn!(error = %e, "could not prepare the calls to resume");
    }

    let (stop_tx, stop_rx) = watch::channel(false);
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..cfg.workers {
        tasks.spawn(ingest::run_worker(queue.clone(), ingestor.clone(), stop_rx.clone()));
    }
    // Encryption at rest: old secrets and blobs (resumable) and rewrapping after rotating the data key.
    tasks.spawn(rustmail::crypto::migrate::run_maintenance(keyring.clone(), cfg.blob_dir.clone(), stop_rx.clone()));
    // Scheduled encrypted backups to S3/R2 storage or to RUSTMAIL_BACKUP_DIR (if enabled).
    let work_dir = cfg.blob_dir.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| ".".into());
    tasks.spawn(rustmail::crypto::backup::run_scheduler(
        pool.clone(),
        cfg.database_url.clone(),
        keyring.master.clone(),
        cfg.blob_dir.clone(),
        work_dir.clone(),
        stop_rx.clone(),
    ));
    // "Update now" in Admin → Overview: backs up the database, downloads the new version and restarts with it.
    tasks.spawn(rustmail::self_update::run_worker(
        pool.clone(),
        cfg.database_url.clone(),
        keyring.master.clone(),
        work_dir,
        stop_rx.clone(),
    ));
    // Returns snoozed conversations to the Inbox when their time comes.
    tasks.spawn(rustmail::rules::run_sweeper(pool.clone(), ingestor.events.clone(), stop_rx.clone()));
    // Vault: deletes the plaintext MIME of what has already been stored encrypted as soon as nothing needs it.
    tasks.spawn(rustmail::vault::run_sweeper(pool.clone(), ingestor.blobs.clone(), stop_rx.clone()));
    // AI: daily digest at each user's chosen time (server local time) and follow-ups.
    tasks.spawn(rustmail::ai_triage::run_scheduler(pool.clone(), stop_rx.clone()));
    // Drive: empties trash older than 30 days, abandoned uploads and orphaned content.
    tasks.spawn(rustmail::drive::Drive::new(pool.clone(), blobs.clone()).run_sweeper(stop_rx.clone()));
    // Mail: expires protected messages and copies past their date (leaving the tombstone) and deletes orphaned ciphertexts.
    tasks.spawn(rustmail::protected::run_sweeper(ingestor.clone(), stop_rx.clone()));
    // Freeing space: unreferenced blobs, unused uploads, finished jobs and expired sessions (see cleanup.rs).
    tasks.spawn(rustmail::cleanup::run_scheduler(
        pool.clone(),
        blobs.clone(),
        cfg.blob_dir.clone(),
        rustmail::cleanup::CleanupConfig::from_env(),
        stop_rx.clone(),
    ));
    // Calendar: reminders (in the app and by email) and subscriptions to calendars elsewhere.
    tasks.spawn(rustmail::reminders::run_worker(ingestor.clone(), queue.clone(), stop_rx.clone()));
    tasks.spawn(rustmail::cal_sync::run_refresher(pool.clone(), ingestor.events.clone(), stop_rx.clone()));
    // Privacy: deletes IPs older than the "IP retention" period (every hour).
    tasks.spawn(rustmail::privacy::retention::run_cleaner(pool.clone(), stop_rx.clone()));
    // Is there a new version? Once a day; only a notice for administrators (see updates.rs).
    tasks.spawn(rustmail::updates::run_scheduler(pool.clone(), stop_rx.clone()));
    // Meet: chat retention, expired seats and recordings nobody finished.
    tasks.spawn(rustmail::meet_record::run_maintenance(ingestor.clone(), stop_rx.clone()));
    let listener = TcpListener::bind(cfg.smtp_addr).await?;
    // Encryption of incoming mail: MX certificate (PEM or ACME), STARTTLS and optional implicit TLS.
    let cf_api = rustmail::envvar::var("RUSTMAIL_CLOUDFLARE_API").unwrap_or_else(|_| rustmail::cloudflare::DEFAULT_API.into());
    let tls_hub = rustmail::mail_tls::TlsHub::new(rustmail::mail_tls::TlsOptions::from_env(&cfg.hostname, &cf_api)?);
    tls_hub.load_initial().await;
    tasks.spawn(tls_hub.clone().run(pool.clone(), stop_rx.clone()));
    // Domains below a Cloudflare zone: one Email Routing rule per address, kept up to date.
    tasks.spawn(rustmail::cloudflare::run_rule_sync(pool.clone(), cf_api.clone(), stop_rx.clone()));
    // Sending from the server itself (direct queue) and, in the `relay` role, the authenticated submission server (587/465).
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
    let meet_hub = state.meet.clone();
    let http = tokio::net::TcpListener::bind(cfg.http_addr).await?;
    info!(addr = %cfg.http_addr, "HTTP listening");
    let mut http_stop = stop_rx.clone();
    tasks.spawn(async move {
        let app = api::router(state);
        // With the client IP: sign-in attempt limits and the session list.
        let res = axum::serve(http, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(async move {
            let _ = http_stop.changed().await;
        });
        if let Err(e) = res.await {
            tracing::error!(error = %e, "HTTP stopped");
        }
    });
    let smtp = SmtpServer::new(&cfg, directory, blobs, queue).with_tls(tls_hub.clone());
    if let Some(addr) = tls_hub.options().smtps_addr {
        let tls_listener = TcpListener::bind(addr).await?;
        let (smtps, smtps_stop) = (smtp.clone(), stop_rx.clone());
        tasks.spawn(async move {
            if let Err(e) = smtps.serve_implicit_tls(tls_listener, smtps_stop).await {
                tracing::error!(error = %e, "SMTP with implicit TLS stopped");
            }
        });
    }
    let smtp_stop = stop_rx.clone();
    tasks.spawn(async move {
        if let Err(e) = smtp.serve(listener, smtp_stop).await {
            tracing::error!(error = %e, "SMTP stopped");
        }
    });

    rustmail::self_update::confirm();

    tokio::select! {
        _ = shutdown_signal() => {}
        _ = rustmail::self_update::restart_requested() => {}
    }
    // Calls aren't ended while the server stops: their participants reconnect when it's back.
    meet_hub.set_closing();
    info!("shutting down: finishing in-progress jobs…");
    let _ = stop_tx.send(true);
    let finish = async { while tasks.join_next().await.is_some() {} };
    if rustmail::self_update::restarting() {
        // Nobody stops this process from outside: a connection that doesn't close can't hold up the update.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(25), finish).await;
        tasks.abort_all();
    } else {
        finish.await;
    }
    Ok(())
}

/// `rustmail promote` / `demote`: the role without the web app (recorded in the audit log).
async fn set_admin(pool: &db::Db, email: &str, admin: bool) -> anyhow::Result<()> {
    let email = rustmail::util::normalize_address(email);
    match users::set_admin(pool, &email, admin).await? {
        users::AdminChange::Changed => {
            let actor = std::env::var("SUDO_USER").or_else(|_| std::env::var("USER")).unwrap_or_default();
            rustmail::audit::record(
                pool,
                &rustmail::audit::NewEntry {
                    actor_email: if actor.is_empty() { "server command line".into() } else { format!("server command line ({actor})") },
                    via: "cli".into(),
                    action: if admin { "cli:promote" } else { "cli:demote" }.into(),
                    target: Some(email.clone()),
                    details: Some(serde_json::json!({"is_admin": admin})),
                    ..Default::default()
                },
            )
            .await?;
            println!("{email} {}", if admin { "is now an administrator" } else { "is no longer an administrator" });
            Ok(())
        }
        users::AdminChange::Unchanged => {
            println!("{email} {}", if admin { "was already an administrator" } else { "wasn't an administrator" });
            Ok(())
        }
        users::AdminChange::NotFound => {
            eprintln!("There's no user {email}. Create it with `rustmail add-user` or from Admin → Users.");
            std::process::exit(1);
        }
        users::AdminChange::LastAdmin => {
            eprintln!("{email} is the only active administrator: promote someone else first.");
            std::process::exit(1);
        }
    }
}

async fn inbox(pool: &db::Db, email: &str) -> anyhow::Result<()> {
    let rows: Vec<(String, Option<String>, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT t.id, t.subject, t.snippet, t.message_count, t.unread_count FROM threads t
         JOIN mailboxes m ON m.id = t.mailbox_id WHERE m.address = $1
         ORDER BY t.last_message_at DESC LIMIT 50",
    )
    .bind(email.to_lowercase())
    .fetch_all(pool)
    .await?;
    for (id, subject, snippet, count, unread) in rows {
        println!("{id}  [{count} msg, {unread} unread]  {}  — {}", subject.unwrap_or_default(), snippet.unwrap_or_default());
    }
    Ok(())
}

/// Sample data to try out the interface. Partly idempotent: if the users exist, it does nothing.
async fn seed_demo(cfg: &Config, pool: &db::Db, keyring: &rustmail::crypto::Keyring) -> anyhow::Result<()> {
    use rustmail::{
        calendar,
        send::{self, SendRequest},
        smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
        util,
    };
    if users::user_by_email(pool, "demo@rustmail.local").await?.is_some() {
        println!("The sample data already exists. Sign in with demo@rustmail.local / demo1234");
        return Ok(());
    }
    let demo = users::create_user(pool, "demo@rustmail.local", "Daniela Demo", "demo1234").await?;
    let laura = users::create_user(pool, "laura@rustmail.local", "Laura Sales", "demo1234").await?;
    let blobs: Arc<dyn BlobStore> = rustmail::crypto::EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&cfg.blob_dir)), keyring.clone());
    let queue = Queue::new(pool.clone());
    let ing = Ingestor::new(pool.clone(), blobs.clone(), Arc::new(NoAuth), Events::default());

    let msg = |to: &str, subject: &str, text: &str| SendRequest {
        to: vec![to.into()],
        cc: vec![],
        bcc: vec![],
        subject: subject.into(),
        text: text.into(),
        html: None,
        reply_to_message_id: None,
        ..Default::default()
    };
    send::send_message(
        &ing,
        &queue,
        &laura,
        msg(
            "demo@rustmail.local",
            "Customer interested in the annual plan",
            "Hi Daniela,\n\nYesterday's customer wants a demo on Thursday. Can you take it?\n\nLaura",
        ),
    )
    .await?;
    send::send_message(&ing, &queue, &laura, msg("demo@rustmail.local", "November sales report", "Here's the summary: +18% over October."))
        .await?;
    send::send_message(
        &ing,
        &queue,
        &demo,
        msg("laura@rustmail.local", "Call script", "Laura, here's the updated script for tomorrow's calls."),
    )
    .await?;

    // Sample external mail: a newsletter (Promotions) and an HTML email from a customer.
    let mailbox = demo.mailbox_id.clone();
    for raw in [
        "From: Example Store <deals@store.example>\r\nTo: demo@rustmail.local\r\nSubject: 30% off the whole catalog\r\nList-Unsubscribe: <https://store.example/unsubscribe>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<h1 style=\"color:#c2410c\">Today only</h1><p>30% off everything.</p><script>alert(1)</script>",
        "From: Marta Customer <marta@customer.example>\r\nTo: demo@rustmail.local\r\nSubject: Question about the invoice\r\nMessage-ID: <invoice1@customer.example>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nGood morning, invoice 2026-114 shows an amount different from the quote. Could you check it?\r\n",
    ] {
        let key = blobs.put(raw.as_bytes()).await?;
        queue
            .enqueue(
                INBOUND_JOB,
                &InboundJob {
                    blob_key: key,
                    size: raw.len(),
                    remote_ip: "192.0.2.10".into(),
                    helo: "mail.example".into(),
                    envelope_from: "sender@example.com".into(),
                    recipients: vec![InboundRecipient { address: "demo@rustmail.local".into(), mailbox_id: mailbox.clone() }],
                    received_at: util::now(),
                    trusted: false,
                },
            )
            .await?;
    }
    while ingest::run_once(&queue, &ing).await? {}

    // Calendar: a demo with a video call tomorrow at 10:00 UTC and an internal meeting.
    let tomorrow = (util::now() / 86400 + 1) * 86400;
    let ev = |title: &str, h: i64, dur: i64, meet: bool, with: &[&str]| calendar::EventInput {
        title: Some(title.into()),
        start_at: Some(tomorrow + h * 3600),
        end_at: Some(tomorrow + h * 3600 + dur * 60),
        with_meet: Some(meet),
        attendees: Some(with.iter().map(|s| s.to_string()).collect()),
        ..Default::default()
    };
    calendar::create(pool, &demo, ev("Customer demo", 10, 45, true, &["laura@rustmail.local"])).await.map_err(anyhow::Error::msg)?;
    calendar::create(pool, &demo, ev("Team meeting", 15, 30, false, &[])).await.map_err(anyhow::Error::msg)?;

    // Rooms: a reception room with a lobby and one room per sales rep.
    for (owner, name) in [(&demo, "Sales reception"), (&demo, "Daniela's room"), (&laura, "Laura's room")] {
        sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES ($1, $2, $3, TRUE, $4)")
            .bind(rustmail::meet::new_room_code())
            .bind(name)
            .bind(&owner.id)
            .bind(util::now())
            .execute(pool)
            .await?;
    }
    println!("Done. Sign in with demo@rustmail.local / demo1234 (or laura@rustmail.local / demo1234).");
    Ok(())
}

/// `keys …` and `backup …` (the same as `rustmail-cli keys …`). `None` if it isn't one of them.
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
            None => Err(anyhow::anyhow!("specify --new-key-file FILE (generated if it doesn't exist) or --data")),
        },
        ["backup", "create", ..] => match value("--out") {
            Some(p) => cli::backup_create(p, !(flag("--no-blobs") || flag("--sin-blobs"))).await,
            None => Err(anyhow::anyhow!("specify --out FILE")),
        },
        ["backup", "restore", ..] => match value("--in") {
            Some(p) => cli::backup_restore(p, value("--key-file"), flag("--force")).await,
            None => Err(anyhow::anyhow!("specify --in FILE")),
        },
        ["keys", ..] | ["backup", ..] => Err(anyhow::anyhow!("unrecognized command; run `rustmail` with no arguments for usage")),
        _ => return None,
    })
}

/// Ctrl+C or SIGTERM (what Docker and systemd send when stopping the service).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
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
