//! "There's a new version" notice for administrators. Once a day the server asks GitHub which is the
//! latest published release and stores the answer. Nothing is installed unless an administrator presses
//! "Update now" or turned on automatic updates (see `crate::self_update`).
//!
//! The request carries no data about the installation (not even its version): GitHub only sees the
//! server's IP. It's turned off in Admin → Overview or with `RUSTMAIL_UPDATE_CHECK=false`.

use crate::{db::Db, envvar, self_update, settings, util};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::watch;

pub const DEFAULT_FEED: &str = "https://api.github.com/repos/vaxjc/rustmail/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/vaxjc/rustmail/releases";
/// Whether it's on (`bool`; on if it was never set).
const ENABLED: &str = "updates_enabled";
/// Result of the last check ([`State`]).
const STATE: &str = "updates_state";

const EVERY: i64 = 24 * 3600;
const RETRY: i64 = 6 * 3600;
/// Pressing "Check now" repeatedly doesn't send more than one request in this time.
const MIN_INTERVAL: i64 = 60;
const MAX_BODY: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// Page with the release notes.
    pub url: String,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub checked_at: Option<i64>,
    pub latest: Option<Release>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub current: &'static str,
    pub enabled: bool,
    /// Turned off with `RUSTMAIL_UPDATE_CHECK`: it can't be turned on from the web app.
    pub locked: bool,
    /// The latest release is newer than this version.
    pub available: bool,
    /// RustMail can install it by itself on this system.
    pub can_install: bool,
    /// New versions are installed without asking.
    pub auto: bool,
    /// Last update asked for from the web app.
    pub run: Option<self_update::Run>,
    #[serde(flatten)]
    pub state: State,
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn locked() -> bool {
    envvar::non_empty("RUSTMAIL_UPDATE_CHECK").is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "off" | "no"))
}

/// Where the latest release is looked up (`RUSTMAIL_UPDATE_URL` for forks: same format as GitHub's API).
pub fn feed_url() -> String {
    envvar::non_empty("RUSTMAIL_UPDATE_URL").unwrap_or_else(|| DEFAULT_FEED.into())
}

/// `v1.2.3` → (1, 2, 3). Pre-releases and anything else → `None`.
fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let mut it = v.split('+').next()?.split('.').map(|n| n.parse::<u64>().ok());
    let out = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(out)
}

pub(crate) fn is_version(s: &str) -> bool {
    parse(s).is_some_and(|(a, b, c)| format!("{a}.{b}.{c}") == s)
}

pub(crate) fn newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

pub async fn enabled(db: &Db) -> anyhow::Result<bool> {
    Ok(!locked() && settings::get(db, ENABLED).await?.unwrap_or(true))
}

/// Returns `false` if the environment has it turned off and it was asked to turn on.
pub async fn set_enabled(db: &Db, on: bool) -> anyhow::Result<bool> {
    if on && locked() {
        return Ok(false);
    }
    settings::set(db, ENABLED, &on).await?;
    Ok(true)
}

async fn state(db: &Db) -> anyhow::Result<State> {
    Ok(settings::get(db, STATE).await?.unwrap_or_default())
}

pub async fn status(db: &Db) -> anyhow::Result<Status> {
    let state = state(db).await?;
    let enabled = enabled(db).await?;
    let available = enabled && state.latest.as_ref().is_some_and(|r| newer(&r.version, current()));
    let auto = self_update::auto(db).await?;
    let run = self_update::last_run(db).await?;
    Ok(Status { current: current(), enabled, locked: locked(), available, can_install: self_update::supported(), auto, run, state })
}

#[derive(Deserialize)]
pub(crate) struct GithubRelease {
    tag_name: String,
    html_url: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Deserialize)]
pub(crate) struct Asset {
    pub name: String,
    pub browser_download_url: String,
    /// `sha256:…`, worked out by GitHub when the file is uploaded.
    pub digest: Option<String>,
}

impl GithubRelease {
    pub fn version(&self) -> String {
        self.tag_name.trim().trim_start_matches('v').to_string()
    }
}

pub(crate) async fn fetch_release(url: &str) -> anyhow::Result<GithubRelease> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent("RustMail").build()?;
    let mut res = http.get(url).header("accept", "application/vnd.github+json").send().await.map_err(|e| e.without_url())?;
    anyhow::ensure!(res.status().is_success(), "HTTP {}", res.status().as_u16());
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url())? {
        anyhow::ensure!(body.len() + chunk.len() <= MAX_BODY, "response too large");
        body.extend_from_slice(&chunk);
    }
    let r: GithubRelease = serde_json::from_slice(&body).map_err(|_| anyhow::anyhow!("unexpected response"))?;
    anyhow::ensure!(!r.draft && !r.prerelease && parse(&r.tag_name).is_some(), "unexpected version");
    Ok(r)
}

async fn fetch(url: &str) -> anyhow::Result<Release> {
    let r = fetch_release(url).await?;
    Ok(Release {
        version: r.version(),
        // It ends up in a link: only https.
        url: r.html_url.filter(|u| u.starts_with("https://")).unwrap_or_else(|| RELEASES_PAGE.into()),
        published_at: r.published_at,
    })
}

/// Asks now and stores the result. If it fails, the last known release is kept.
pub async fn check(db: &Db, url: &str) -> anyhow::Result<()> {
    let mut st = state(db).await?;
    if st.error.is_none() && st.checked_at.is_some_and(|t| util::now() - t < MIN_INTERVAL) {
        return Ok(());
    }
    match fetch(url).await {
        Ok(r) => {
            if newer(&r.version, current()) && st.latest.as_ref() != Some(&r) {
                tracing::info!(version = %r.version, "there is a new RustMail version");
            }
            st.latest = Some(r);
            st.error = None;
        }
        Err(e) => st.error = Some(util::truncate_chars(&e.to_string(), 200)),
    }
    st.checked_at = Some(util::now());
    settings::set(db, STATE, &st).await
}

async fn check_if_due(db: &Db) -> anyhow::Result<()> {
    if !enabled(db).await? {
        return Ok(());
    }
    let st = state(db).await?;
    let wait = if st.error.is_some() { RETRY } else { EVERY };
    if st.checked_at.is_none_or(|t| util::now() - t >= wait) {
        check(db, &feed_url()).await?;
    }
    self_update::auto_install(db).await
}

pub async fn run_scheduler(db: Db, mut stop: watch::Receiver<bool>) {
    let mut wait = Duration::from_secs(60);
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            _ = tokio::time::sleep(wait) => {}
        }
        if let Err(e) = check_if_due(&db).await {
            tracing::warn!(error = %e, "could not check for a new version");
        }
        wait = Duration::from_secs(3600);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(newer("v0.10.0", "0.9.9") && newer("1.0.0", "0.99.0"));
        assert!(!newer("0.1.0", "0.1.0") && !newer("0.1.0", "0.2.0"));
        assert!(!newer("2.0.0-rc.1", "1.0.0") && !newer("edge", "0.1.0") && !newer("1.2", "0.1.0") && !newer("1.2.3.4", "0.1.0"));
    }
}
