//! RustMail updates itself: "Update now" (Admin → Overview), or on its own if an administrator turned that on.
//!
//! It doesn't need Docker or the panel that runs the container. It backs up the database, downloads the
//! release's file for this system (program + web app), checks it against the SHA-256 that GitHub publishes,
//! tries it out and leaves it in `<data>/app/<version>`. Then it stops in order and starts the new program in
//! its place (`exec`: same process, so the container doesn't stop).
//!
//! The image keeps the version it was built with, so each start goes through [`launch`], which hands over to
//! the downloaded version if it's newer. If a downloaded version fails to start [`MAX_ATTEMPTS`] times before
//! it has ever worked, it's set aside and the one before runs again. Once the image is as new, the downloaded
//! copy is deleted.

use crate::{
    crypto::{backup, kek::KekProvider, keys::MasterKey},
    db::Db,
    envvar, settings, updates, util,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    sync::{Mutex, Notify, watch},
};

/// Last update asked for ([`Run`]).
const RUN: &str = "updates_run";
/// Install new versions without asking (`bool`).
const AUTO: &str = "updates_auto";
/// Set by [`launch`] for the process it starts: the downloaded version that is running.
const ACTIVE: &str = "RUSTMAIL_SELF_UPDATED";
const MAX_ATTEMPTS: u32 = 3;
const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;
const PREFIX: &str = "before-update-";
const KEEP_BACKUPS: usize = 3;

// ---------- Which version runs ----------

/// `<data>/app/current.json`: the downloaded version to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Current {
    version: String,
    /// It has started properly at least once: from then on it's never set aside.
    #[serde(default)]
    confirmed: bool,
    /// Starts since it was installed without getting to work.
    #[serde(default)]
    attempts: u32,
    /// Downloaded version that was running when this one was installed: what to go back to.
    #[serde(default)]
    previous: Option<String>,
}

/// What [`launch`] has to do.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    /// The version in the image is as new or there's nothing downloaded.
    Own,
    /// There's a newer one, but it doesn't start: the previous downloaded one, or else the image's.
    SetAside(Option<String>),
    Downloaded(Current),
}

/// Is this process a downloaded version, not the image's?
fn downloaded() -> bool {
    std::env::var(ACTIVE).is_ok_and(|v| v == updates::current())
}

fn disabled() -> bool {
    envvar::non_empty("RUSTMAIL_SELF_UPDATE").is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "off" | "no"))
}

fn data_dir() -> PathBuf {
    let blobs = PathBuf::from(envvar::var("RUSTMAIL_BLOB_DIR").unwrap_or_else(|_| "data/blobs".into()));
    blobs.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into())
}

fn app_dir(data: &Path) -> PathBuf {
    data.join("app")
}

fn read_current(app: &Path) -> Option<Current> {
    let c: Current = serde_json::from_slice(&std::fs::read(app.join("current.json")).ok()?).ok()?;
    // The version is a folder name: nothing but numbers and dots.
    updates::is_version(&c.version).then_some(c)
}

fn write_current(app: &Path, c: &Current) -> std::io::Result<()> {
    let tmp = app.join(".current.json");
    std::fs::write(&tmp, serde_json::to_vec(c)?)?;
    std::fs::rename(tmp, app.join("current.json"))
}

fn choose(app: &Path, own: &str) -> Choice {
    match read_current(app) {
        Some(c) if updates::newer(&c.version, own) && app.join(&c.version).join("rustmail").is_file() => {
            if c.confirmed || c.attempts < MAX_ATTEMPTS {
                return Choice::Downloaded(c);
            }
            let usable = |v: &String| updates::is_version(v) && updates::newer(v, own) && app.join(v).join("rustmail").is_file();
            Choice::SetAside(c.previous.filter(usable))
        }
        _ => Choice::Own,
    }
}

/// First thing in `main`: if there's a newer downloaded version, this process becomes it and doesn't return.
pub fn launch(args: &[String]) {
    if disabled() {
        return;
    }
    let app = app_dir(&data_dir());
    let serving = matches!(args.first().map(String::as_str), None | Some("serve"));
    match choose(&app, updates::current()) {
        Choice::Own => {
            if serving && !downloaded() && app.join("current.json").exists() {
                let _ = std::fs::remove_dir_all(&app);
            }
        }
        Choice::SetAside(previous) => {
            eprintln!("The last RustMail version installed doesn't start: using {}", previous.as_deref().unwrap_or(updates::current()));
            if let Some(v) = previous {
                let e = replace_process(&app.join(&v), &v, args);
                eprintln!("RustMail {v} can't be started ({e}): using {}", updates::current());
            }
        }
        Choice::Downloaded(mut c) => {
            if serving && !c.confirmed {
                c.attempts += 1;
                // If it can't be counted, a version that doesn't start would never be set aside.
                if let Err(e) = write_current(&app, &c) {
                    eprintln!("RustMail {} can't be used ({e}): using {}", c.version, updates::current());
                    return;
                }
            }
            let dir = app.join(&c.version);
            let e = replace_process(&dir, &c.version, args);
            eprintln!("RustMail {} can't be started ({e}): using {}", c.version, updates::current());
        }
    }
}

/// Only returns if it fails.
#[cfg(unix)]
fn replace_process(dir: &Path, version: &str, args: &[String]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let dir = match dir.canonicalize() {
        Ok(d) => d,
        Err(e) => return e,
    };
    std::process::Command::new(dir.join("rustmail")).args(args).env(ACTIVE, version).env("RUSTMAIL_WEB_DIR", dir.join("web")).exec()
}

#[cfg(not(unix))]
fn replace_process(_: &Path, _: &str, _: &[String]) -> std::io::Error {
    std::io::Error::other("not supported on this system")
}

/// The server is up: the version that is running works, and the earlier ones are no longer needed.
pub fn confirm() {
    let app = app_dir(&data_dir());
    let Some(mut c) = read_current(&app).filter(|c| c.version == updates::current()) else { return };
    if !c.confirmed {
        c.confirmed = true;
        if let Err(e) = write_current(&app, &c) {
            tracing::warn!(error = %e, "could not record that the new version works");
            return;
        }
    }
    for e in std::fs::read_dir(&app).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(|n| n != c.version && updates::is_version(n)) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// The database is from a later version than this program: the downloaded version got as far as migrating it, so
/// going back can't work. It's given more attempts, in case what stopped it was temporary.
pub fn startup_failed(e: &anyhow::Error) {
    let migrated = matches!(e.downcast_ref::<sqlx::migrate::MigrateError>(), Some(sqlx::migrate::MigrateError::VersionMissing(_)));
    let app = app_dir(&data_dir());
    if migrated
        && let Choice::SetAside(_) = choose(&app, updates::current())
        && let Some(mut c) = read_current(&app)
    {
        c.attempts = 0;
        let _ = write_current(&app, &c);
    }
}

static RESTART: AtomicBool = AtomicBool::new(false);

fn restart_signal() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Resolves when the server has to stop to change version.
pub async fn restart_requested() {
    restart_signal().notified().await
}

/// After stopping in order: was it to change version?
pub fn restarting() -> bool {
    RESTART.load(Ordering::SeqCst)
}

/// Starts this same program again, which goes through [`launch`]. Only returns if it fails.
pub fn restart(args: &[String]) {
    launch(args);
}

// ---------- Update ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Backup,
    Downloading,
    Restarting,
    Done,
    Failed,
}

/// Why it failed; the web app translates it and shows `Run::detail` next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Backup,
    /// The server stopped halfway through.
    Interrupted,
    Download,
    /// The downloaded version doesn't start on this system.
    Start,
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

impl Run {
    fn active(&self) -> bool {
        matches!(self.stage, Stage::Backup | Stage::Downloading | Stage::Restarting)
    }
}

/// `linux-amd64`, `linux-arm64`: part of the name of the release's file.
pub fn target() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}-{arch}", std::env::consts::OS)
}

/// Releases only carry files for Linux on these processors (any system in development builds, to test it).
pub fn supported() -> bool {
    !disabled() && (cfg!(debug_assertions) || matches!(target().as_str(), "linux-amd64" | "linux-arm64"))
}

/// The last update asked for. The version that is running says whether it got there.
pub async fn last_run(db: &Db) -> anyhow::Result<Option<Run>> {
    let run = settings::get::<Run>(db, RUN).await?;
    Ok(run.map(|r| resolve(r, updates::current())))
}

fn resolve(mut run: Run, current: &str) -> Run {
    if current == run.to {
        run.stage = Stage::Done;
        run.reason = None;
        run.detail = None;
    }
    run
}

pub async fn auto(db: &Db) -> anyhow::Result<bool> {
    Ok(settings::get(db, AUTO).await?.unwrap_or(false))
}

pub async fn set_auto(db: &Db, on: bool) -> anyhow::Result<()> {
    settings::set(db, AUTO, &on).await
}

/// After each check: installs the new version if that's turned on. One that failed isn't tried again on its own.
pub async fn auto_install(db: &Db) -> anyhow::Result<()> {
    if !auto(db).await? {
        return Ok(());
    }
    let st = updates::status(db).await?;
    let tried = st.run.is_some_and(|r| st.state.latest.is_some_and(|l| l.version == r.to));
    if st.available && st.can_install && !tried {
        let _ = start(db).await?;
    }
    Ok(())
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
    if !st.can_install {
        return Ok(Err("RustMail can't update itself on this system: see the guide"));
    }
    if st.run.is_some_and(|r| r.active()) {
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
        Some((r, d)) => (Some(r), Some(util::truncate_chars(d.trim(), 300)).filter(|d| !d.is_empty())),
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
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(".obk") && *n != name)
        .collect();
    old.sort_unstable_by(|a, b| b.cmp(a));
    for n in old.iter().skip(KEEP_BACKUPS - 1) {
        let _ = std::fs::remove_file(dir.join(n));
    }
    Ok(name)
}

/// Downloads the latest release into `<app>/<version>`, checked and unpacked. Returns its version.
async fn download(feed: &str, app: &Path) -> anyhow::Result<String> {
    let release = updates::fetch_release(feed).await?;
    let version = release.version();
    anyhow::ensure!(updates::newer(&version, updates::current()), "{version} isn't newer");
    let name = format!("rustmail-{version}-{}.tar.gz", target());
    let asset = release.assets.iter().find(|a| a.name == name).ok_or_else(|| anyhow::anyhow!("the release has no {name}"))?;
    let expected = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_ascii_lowercase();
    anyhow::ensure!(expected.len() == 64, "the release has no checksum for {name}");

    let http = reqwest::Client::builder()
        // Nothing in clear along the way, redirects included.
        .https_only(feed.starts_with("https://"))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .user_agent("RustMail")
        .build()?;
    let mut res = http.get(&asset.browser_download_url).send().await.map_err(|e| e.without_url())?;
    anyhow::ensure!(res.status().is_success(), "HTTP {}", res.status().as_u16());
    std::fs::create_dir_all(app)?;
    let file = app.join(".download.tar.gz");
    let (mut out, mut hash, mut size) = (tokio::fs::File::create(&file).await?, Sha256::new(), 0u64);
    while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url())? {
        size += chunk.len() as u64;
        anyhow::ensure!(size <= MAX_DOWNLOAD, "the file is too large");
        hash.update(&chunk);
        out.write_all(&chunk).await?;
    }
    out.sync_all().await?;
    drop(out);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    anyhow::ensure!(got == expected, "the file doesn't match its checksum");

    let (dir, tmp) = (app.join(&version), app.join(".unpacked"));
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        unpack(std::fs::File::open(&file)?, &tmp)?;
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::rename(&tmp, &dir)?;
        Ok(())
    })
    .await??;
    Ok(version)
}

/// Only plain files and folders, all inside `to`, and nothing but `rustmail` and `web/`.
fn unpack(from: impl std::io::Read, to: &Path) -> anyhow::Result<()> {
    let mut total = 0u64;
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(from)).entries()? {
        let mut e = entry?;
        let path = e.path()?.into_owned();
        let mut parts = path.components().filter(|c| !matches!(c, std::path::Component::CurDir)).peekable();
        let Some(first) = parts.peek().map(|c| c.as_os_str().to_owned()) else { continue };
        let kind = e.header().entry_type();
        anyhow::ensure!(
            (kind.is_file() || kind.is_dir()) && (first == "rustmail" || first == "web"),
            "unexpected content: {}",
            path.display()
        );
        total += e.size();
        anyhow::ensure!(total <= MAX_UNPACKED, "the content is too large");
        anyhow::ensure!(e.unpack_in(to)?, "unsafe path: {}", path.display());
    }
    anyhow::ensure!(to.join("rustmail").is_file() && to.join("web").join("index.html").is_file(), "the file is incomplete");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to.join("rustmail"), std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Does it run here? (libraries of this image, processor, `noexec` disks).
async fn try_out(bin: &Path, version: &str) -> anyhow::Result<()> {
    let run = tokio::process::Command::new(bin).arg("--version").env(ACTIVE, version).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(30), run).await.map_err(|_| anyhow::anyhow!("it doesn't answer"))??;
    let text = String::from_utf8_lossy(&out.stdout);
    anyhow::ensure!(out.status.success() && text.trim() == format!("rustmail {version}"), "{}", {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.trim().is_empty() { "unexpected answer".to_string() } else { err.trim().to_string() }
    });
    Ok(())
}

fn new_current(version: &str) -> Current {
    Current { version: version.into(), confirmed: false, attempts: 0, previous: downloaded().then(|| updates::current().into()) }
}

/// Carries out the update asked for with [`start`]. `true`: it's ready and the server has to restart.
pub async fn perform(db: &Db, database_url: &str, kek: &dyn KekProvider, data: &Path, feed: &str) -> anyhow::Result<bool> {
    let Some(mut run) = settings::get::<Run>(db, RUN).await?.filter(|r| r.stage == Stage::Backup) else { return Ok(false) };
    match back_up(db, database_url, kek, &data.join("update-backups")).await {
        Ok(name) => run.backup = Some(name),
        Err(e) => {
            tracing::warn!(error = %e, "update: the backup failed, so it isn't installed");
            set_stage(db, &mut run, Stage::Failed, Some((Reason::Backup, e.to_string()))).await?;
            return Ok(false);
        }
    }
    set_stage(db, &mut run, Stage::Downloading, None).await?;
    let app = app_dir(data);
    let version = match download(feed, &app).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, "update: the download failed");
            let _ = std::fs::remove_file(app.join(".download.tar.gz"));
            let _ = std::fs::remove_dir_all(app.join(".unpacked"));
            set_stage(db, &mut run, Stage::Failed, Some((Reason::Download, e.to_string()))).await?;
            return Ok(false);
        }
    };
    run.to = version.clone();
    let ready = match try_out(&app.join(&version).join("rustmail"), &version).await {
        Ok(()) => write_current(&app, &new_current(&version)).map_err(Into::into),
        Err(e) => Err(e),
    };
    if let Err(e) = ready {
        tracing::warn!(error = %e, "update: the new version doesn't run here");
        let _ = std::fs::remove_dir_all(app.join(&version));
        set_stage(db, &mut run, Stage::Failed, Some((Reason::Start, e.to_string()))).await?;
        return Ok(false);
    }
    set_stage(db, &mut run, Stage::Restarting, None).await?;
    tracing::info!(from = %run.from, to = %run.to, "update ready: restarting");
    Ok(true)
}

/// At startup: an update that was halfway through and whose version isn't the one running has failed.
async fn close_unfinished(db: &Db) -> anyhow::Result<()> {
    if let Some(mut run) = last_run(db).await?.filter(Run::active) {
        let reason = if run.stage == Stage::Restarting { Reason::Start } else { Reason::Interrupted };
        set_stage(db, &mut run, Stage::Failed, Some((reason, String::new()))).await?;
    }
    Ok(())
}

pub async fn run_worker(db: Db, database_url: String, master: Arc<MasterKey>, data: PathBuf, mut stop: watch::Receiver<bool>) {
    if let Err(e) = close_unfinished(&db).await {
        tracing::warn!(error = %e, "could not close the last update");
    }
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            _ = wake().notified() => {}
        }
        match perform(&db, &database_url, master.provider.as_ref(), &data, &updates::feed_url()).await {
            Ok(true) => {
                RESTART.store(true, Ordering::SeqCst);
                restart_signal().notify_one();
                return;
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "could not update"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(app: &Path, version: &str, confirmed: bool, attempts: u32) {
        let previous = (version == "1.2.0").then(|| "1.1.0".into());
        std::fs::create_dir_all(app.join(version)).unwrap();
        std::fs::write(app.join(version).join("rustmail"), "x").unwrap();
        write_current(app, &Current { version: version.into(), confirmed, attempts, previous }).unwrap();
    }

    #[test]
    fn runs_the_downloaded_version_only_if_its_newer_and_works() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        assert_eq!(choose(app, "1.0.0"), Choice::Own);
        installed(app, "1.1.0", false, 0);
        assert!(matches!(choose(app, "1.0.0"), Choice::Downloaded(_)));
        // The image caught up.
        assert_eq!(choose(app, "1.1.0"), Choice::Own);
        installed(app, "1.1.0", false, MAX_ATTEMPTS);
        assert_eq!(choose(app, "1.0.0"), Choice::SetAside(None));
        // With another downloaded one before, back to that one, which then doesn't go round in circles.
        installed(app, "1.2.0", false, MAX_ATTEMPTS);
        assert_eq!(choose(app, "1.0.0"), Choice::SetAside(Some("1.1.0".into())));
        assert_eq!(choose(app, "1.1.0"), Choice::SetAside(None));
        // It worked once: a later problem (the database down) doesn't bring back the earlier version.
        installed(app, "1.1.0", true, MAX_ATTEMPTS);
        assert!(matches!(choose(app, "1.0.0"), Choice::Downloaded(_)));
        std::fs::remove_file(app.join("1.1.0/rustmail")).unwrap();
        assert_eq!(choose(app, "1.0.0"), Choice::Own);
        std::fs::write(app.join("current.json"), r#"{"version":"../../tmp"}"#).unwrap();
        assert_eq!(choose(app, "1.0.0"), Choice::Own);
    }

    fn archive(files: &[(&str, tar::EntryType)]) -> Vec<u8> {
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (name, kind) in files {
            let mut h = tar::Header::new_gnu();
            // Written by hand: the safe functions refuse `..`.
            h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_entry_type(*kind);
            h.set_mode(0o644);
            h.set_size(1);
            h.set_cksum();
            b.append(&h, &b"x"[..]).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn unpacks_only_what_it_expects() {
        use tar::EntryType::{Regular, Symlink};
        let t = |files: &[(&str, tar::EntryType)]| {
            let dir = tempfile::tempdir().unwrap();
            unpack(&archive(files)[..], dir.path()).map_err(|e| e.to_string())
        };
        t(&[("./rustmail", Regular), ("web/index.html", Regular), ("web/assets/a.js", Regular)]).unwrap();
        assert!(t(&[("rustmail", Regular)]).unwrap_err().contains("incomplete"));
        for bad in [("web/../../evil", Regular), ("../evil", Regular), ("/etc/evil", Regular), ("other", Regular), ("web/link", Symlink)] {
            assert!(t(&[("rustmail", Regular), ("web/index.html", Regular), bad]).is_err(), "{bad:?}");
        }
    }
}
