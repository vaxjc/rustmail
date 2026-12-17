//! "Update now" (Admin → Overview). A container can't replace itself, and giving RustMail access to
//! Docker would give it the whole machine, so it only *asks* for the update. Who carries it out:
//!
//! - `Host`: a small service that `deploy/install.sh` installs on the server. RustMail leaves a file in
//!   `$RUSTMAIL_UPDATE_DIR/request` and reads the result from `$RUSTMAIL_UPDATE_DIR/status` (read-only
//!   in the container). The file's content is ignored: the only thing it can ask for is "update".
//! - `Webhook`: the deploy URL of the panel that runs the container (Forja, Portainer…), saved
//!   encrypted and never shown again.
//!
//! The database is always backed up first (migrations can't be undone); without a backup there's no update.

use crate::{
    crypto::{backup, kek::KekProvider, keys::MasterKey},
    db::Db,
    envvar, settings, updates, util,
};
use serde::{Deserialize, Serialize};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Notify, watch};

/// Deploy URL ("token" in the name: stored encrypted, see `settings::is_sensitive`).
const WEBHOOK: &str = "updates_webhook_token";
/// Last update asked for ([`Run`]).
const RUN: &str = "updates_run";
/// If the version hasn't changed in this time, the update is considered failed.
const TIMEOUT: i64 = 15 * 60;
const PREFIX: &str = "before-update-";
const KEEP_BACKUPS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    Host(PathBuf),
    Webhook(String),
}

impl Method {
    pub fn name(&self) -> &'static str {
        match self {
            Method::Host(_) => "host",
            Method::Webhook(_) => "webhook",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Backup,
    Installing,
    Done,
    Failed,
}

/// Why it failed; the web app translates it and shows `Run::detail` next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Backup,
    Interrupted,
    /// The request couldn't be made.
    Request,
    /// The panel answered that it isn't deploying.
    Rejected,
    /// The server's update service reported an error.
    Host,
    /// It was asked for, but the version didn't change.
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub from: String,
    pub to: String,
    pub stage: Stage,
    pub started_at: i64,
    pub updated_at: i64,
    pub reason: Option<Reason>,
    pub detail: Option<String>,
    /// File name of the backup, in the `update-backups` folder next to the mail storage.
    pub backup: Option<String>,
}

fn host_dir() -> Option<PathBuf> {
    envvar::non_empty("RUSTMAIL_UPDATE_DIR").map(|d| PathBuf::from(d.trim())).filter(|d| d.join("request").is_dir())
}

pub async fn method(db: &Db) -> anyhow::Result<Option<Method>> {
    if let Some(d) = host_dir() {
        return Ok(Some(Method::Host(d)));
    }
    Ok(settings::get::<String>(db, WEBHOOK).await?.map(Method::Webhook))
}

/// The URL is a credential: in clear (http) only inside the server's own network.
pub fn valid_webhook(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let u = url::Url::parse(raw).ok().filter(|_| raw.len() <= 2000)?;
    let host = u.host_str()?.trim_matches(['[', ']']);
    let internal = match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => !host.contains('.') || host.ends_with(".internal") || host.ends_with(".local"),
    };
    (u.scheme() == "https" || (u.scheme() == "http" && internal)).then(|| u.to_string())
}

pub async fn set_webhook(db: &Db, url: Option<String>) -> anyhow::Result<()> {
    match url {
        Some(u) => settings::set(db, WEBHOOK, &u).await,
        None => settings::remove(db, WEBHOOK).await,
    }
}

/// The update service's answer (`failed …`), if it's later than the request.
fn host_failure(dir: &Path, since: i64) -> Option<String> {
    let f = dir.join("status").join("result");
    let at = std::fs::metadata(&f).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    if at < since {
        return None;
    }
    let text = std::fs::read_to_string(&f).ok()?;
    text.trim().strip_prefix("failed").map(|d| util::truncate_chars(d.trim(), 300))
}

fn resolve(mut run: Run, current: &str, now: i64, host: Option<&Path>) -> Run {
    let fail = |run: &mut Run, reason, detail| {
        run.stage = Stage::Failed;
        run.reason = Some(reason);
        run.detail = detail;
    };
    if current != run.from {
        run.stage = Stage::Done;
        run.reason = None;
        run.detail = None;
    } else if run.stage == Stage::Installing {
        if let Some(d) = host.and_then(|h| host_failure(h, run.updated_at)) {
            fail(&mut run, Reason::Host, Some(d).filter(|d| !d.is_empty()));
        } else if now - run.updated_at > TIMEOUT {
            fail(&mut run, Reason::Timeout, None);
        }
    }
    run
}

/// The last update asked for, with its stage worked out now (the server restarts in the middle).
pub async fn last_run(db: &Db) -> anyhow::Result<Option<Run>> {
    let run = settings::get::<Run>(db, RUN).await?;
    Ok(run.map(|r| resolve(r, updates::current(), util::now(), host_dir().as_deref())))
}

fn wake() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Asks for the update to the latest known version. `Err(reason)` if it can't be started.
pub async fn start(db: &Db) -> anyhow::Result<Result<(), &'static str>> {
    static ONE: Mutex<()> = Mutex::const_new(());
    let _one = ONE.lock().await;
    let st = updates::status(db).await?;
    let Some(to) = st.state.latest.filter(|_| st.available).map(|r| r.version) else {
        return Ok(Err("There is no newer version"));
    };
    if st.method.is_none() {
        return Ok(Err("This server has no way to update itself yet: see the guide"));
    }
    if st.run.is_some_and(|r| matches!(r.stage, Stage::Backup | Stage::Installing)) {
        return Ok(Err("An update is already in progress"));
    }
    let now = util::now();
    let run = Run {
        from: updates::current().into(),
        to,
        stage: Stage::Backup,
        started_at: now,
        updated_at: now,
        reason: None,
        detail: None,
        backup: None,
    };
    settings::set(db, RUN, &run).await?;
    wake().notify_one();
    Ok(Ok(()))
}

async fn set_stage(db: &Db, run: &mut Run, stage: Stage, failure: Option<(Reason, String)>) -> anyhow::Result<()> {
    run.stage = stage;
    run.updated_at = util::now();
    (run.reason, run.detail) = match failure {
        Some((r, d)) => (Some(r), Some(util::truncate_chars(&d, 300)).filter(|d| !d.is_empty())),
        None => (None, None),
    };
    settings::set(db, RUN, run).await
}

/// Database only: mail and files aren't touched by an update, and copying them could fill the disk.
async fn back_up(db: &Db, database_url: &str, kek: &dyn KekProvider, dir: &Path) -> anyhow::Result<String> {
    std::fs::create_dir_all(dir)?;
    let date = chrono::DateTime::from_timestamp(util::now(), 0).unwrap_or_default().format("%Y%m%d-%H%M%S");
    let name = format!("{PREFIX}{date}-{}.obk", &ulid::Ulid::generate().to_string().to_lowercase()[20..]);
    let out = dir.join(&name);
    if let Err(e) = backup::create(db, database_url, kek, None, &out).await {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600));
    }
    let mut old: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(".obk"))
        .collect();
    old.sort_unstable_by(|a, b| b.cmp(a));
    for n in old.iter().skip(KEEP_BACKUPS) {
        let _ = std::fs::remove_file(dir.join(n));
    }
    Ok(name)
}

async fn ask(method: &Method) -> Result<(), (Reason, String)> {
    let url = match method {
        Method::Host(dir) => {
            return std::fs::write(dir.join("request").join("update"), b"update\n").map_err(|e| (Reason::Request, e.to_string()));
        }
        Method::Webhook(u) => u,
    };
    // Errors without the URL: it's a credential.
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("RustMail")
        .build()
        .map_err(|e| (Reason::Request, e.to_string()))?;
    let mut res = match http.post(url).header("content-type", "application/json").body("{}").send().await {
        Ok(r) => r,
        // Some panels only answer once they've deployed, which takes longer than this.
        Err(e) if e.is_timeout() && !e.is_connect() => return Ok(()),
        Err(e) => return Err((Reason::Request, e.without_url().to_string())),
    };
    if !res.status().is_success() {
        return Err((Reason::Rejected, format!("HTTP {}", res.status().as_u16())));
    }
    // Forja answers 200 with `{"deployments": 0, "reason": …}` when it decides not to deploy.
    let mut body = Vec::new();
    while let Ok(Some(c)) = res.chunk().await {
        body.extend_from_slice(&c);
        if body.len() > 64 * 1024 {
            return Ok(());
        }
    }
    match serde_json::from_slice::<serde_json::Value>(&body) {
        Ok(v) if v["deployments"].as_i64() == Some(0) => Err((Reason::Rejected, v["reason"].as_str().unwrap_or_default().to_string())),
        _ => Ok(()),
    }
}

/// Carries out the update asked for with [`start`]: backup and then the request.
pub async fn perform(db: &Db, database_url: &str, kek: &dyn KekProvider, backups: &Path, method: &Method) -> anyhow::Result<()> {
    let Some(mut run) = settings::get::<Run>(db, RUN).await?.filter(|r| r.stage == Stage::Backup) else { return Ok(()) };
    match back_up(db, database_url, kek, backups).await {
        Ok(name) => run.backup = Some(name),
        Err(e) => {
            tracing::warn!(error = %e, "update: the backup failed, so it isn't installed");
            return set_stage(db, &mut run, Stage::Failed, Some((Reason::Backup, e.to_string()))).await;
        }
    }
    // Before asking: this process may be stopped at any moment from then on.
    set_stage(db, &mut run, Stage::Installing, None).await?;
    tracing::info!(from = %run.from, to = %run.to, method = method.name(), "update requested");
    if let Err(f) = ask(method).await {
        tracing::warn!(reason = ?f.0, detail = %f.1, "update: the request failed");
        set_stage(db, &mut run, Stage::Failed, Some(f)).await?;
    }
    Ok(())
}

pub async fn run_worker(db: Db, database_url: String, master: Arc<MasterKey>, data_dir: PathBuf, mut stop: watch::Receiver<bool>) {
    // A backup cut short by a restart won't resume by itself.
    if let Ok(Some(mut run)) = settings::get::<Run>(&db, RUN).await
        && run.stage == Stage::Backup
    {
        let _ = set_stage(&db, &mut run, Stage::Failed, Some((Reason::Interrupted, String::new()))).await;
    }
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            _ = wake().notified() => {}
        }
        let res = match method(&db).await {
            Ok(Some(m)) => perform(&db, &database_url, master.provider.as_ref(), &data_dir.join("update-backups"), &m).await,
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = res {
            tracing::warn!(error = %e, "could not start the update");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stage: Stage) -> Run {
        Run { from: "1.0.0".into(), to: "1.1.0".into(), stage, started_at: 0, updated_at: 100, reason: None, detail: None, backup: None }
    }

    #[test]
    fn works_out_the_stage() {
        assert_eq!(resolve(run(Stage::Installing), "1.0.0", 200, None).stage, Stage::Installing);
        assert_eq!(resolve(run(Stage::Installing), "1.1.0", 200, None).stage, Stage::Done);
        let late = resolve(run(Stage::Installing), "1.0.0", 100 + TIMEOUT + 1, None);
        assert_eq!((late.stage, late.reason), (Stage::Failed, Some(Reason::Timeout)));
        // It was slow, but it got there.
        assert_eq!(resolve(late, "1.1.0", 5000, None).stage, Stage::Done);
    }

    #[test]
    fn reads_the_servers_answer_only_if_its_new() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("status")).unwrap();
        let f = dir.path().join("status/result");
        std::fs::write(&f, "failed could not download\n").unwrap();
        let r = resolve(run(Stage::Installing), "1.0.0", 200, Some(dir.path()));
        assert_eq!((r.reason, r.detail.as_deref()), (Some(Reason::Host), Some("could not download")));
        assert_eq!(host_failure(dir.path(), util::now() + 60), None);
        std::fs::write(&f, "running\n").unwrap();
        assert_eq!(resolve(run(Stage::Installing), "1.0.0", 200, Some(dir.path())).stage, Stage::Installing);
    }

    #[test]
    fn webhook_in_clear_only_on_the_internal_network() {
        for ok in ["https://panel.example.com/hook/a", "http://portainer:9000/api/x", "http://10.0.0.5/x", "http://[::1]:9000/x"] {
            assert!(valid_webhook(ok).is_some(), "{ok}");
        }
        for bad in ["http://panel.example.com/hook/a", "http://8.8.8.8/x", "ftp://host/x", "javascript:alert(1)", "hook", ""] {
            assert!(valid_webhook(bad).is_none(), "{bad}");
        }
    }
}
