//! Config file `$XDG_CONFIG_HOME/rustmail/config.json` (or `~/.config/rustmail/config.json`).
//! If only the one from earlier versions (`…/orbita/config.json`) exists, that one is used.
//!
//! It contains API keys: it is written atomically with 0600 permissions, and reading it is refused if
//! other users can read or write it.

use crate::error::{Error, Result, other, usage};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    /// Unknown fields: kept when rewriting.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub url: String,
    pub token: String,
}

pub fn path() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            Some(h) => PathBuf::from(h).join(".config"),
            None => return Err(other("Config directory not found: set HOME or XDG_CONFIG_HOME")),
        },
    };
    let new = base.join("rustmail").join("config.json");
    // Before it was called RustMail, the CLI (`orbita`) stored its profiles in `…/orbita/config.json`:
    // if only that file exists it is still used (with a warning).
    let old = base.join("orbita").join("config.json");
    if !new.exists() && old.exists() {
        eprintln!("warning: using the old config {} (move it to {} when you can)", old.display(), new.display());
        return Ok(old);
    }
    Ok(new)
}

/// Reads the config; `None` if it doesn't exist.
pub fn load(path: &Path) -> Result<Option<Config>> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(other(format!("Could not read {}: {e}", path.display()))),
    };
    check_permissions(path, &meta)?;
    let text = fs::read_to_string(path).map_err(|e| other(format!("Could not read {}: {e}", path.display())))?;
    let cfg = serde_json::from_str(&text).map_err(|e| other(format!("The config file {} isn't valid: {e}", path.display())))?;
    Ok(Some(cfg))
}

#[cfg(unix)]
fn check_permissions(path: &Path, meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(other(format!(
            "The config file {p} has permissions {mode:o}: other users can read your API key, \
             so it won't be used.\n  Fix it with `chmod 600 {p}`.\n  If someone could have copied it, revoke that key on the web \
             (My account → API keys) and create another one with `rustmail-cli login`.",
            p = path.display()
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_permissions(_path: &Path, _meta: &fs::Metadata) -> Result<()> {
    Ok(())
}

/// Writes the config atomically (0600 temporary file + rename).
pub fn save(path: &Path, cfg: &Config) -> Result<()> {
    let dir = path.parent().ok_or_else(|| other("Invalid config path"))?;
    create_dir(dir)?;
    let tmp = dir.join(format!(".config.json.tmp-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut body = serde_json::to_vec_pretty(cfg).map_err(|e| other(e.to_string()))?;
    body.push(b'\n');
    let write = || -> std::io::Result<()> {
        let mut f = open_private(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        other(format!("Could not save {}: {e}", path.display()))
    })
}

#[cfg(unix)]
fn create_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| other(format!("Could not create {}: {e}", dir.display())))
}

#[cfg(not(unix))]
fn create_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| other(format!("Could not create {}: {e}", dir.display())))
}

#[cfg(unix)]
fn open_private(p: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(p)
}

#[cfg(not(unix))]
fn open_private(p: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new().write(true).create_new(true).open(p)
}

/// Validates and normalizes the server URL: only `https://`, except `http://` to localhost/127.0.0.1/[::1].
/// Returns the URL without a trailing slash or `/api`.
pub fn normalize_url(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let url = reqwest::Url::parse(raw).map_err(|_| usage(format!("Invalid URL: \"{raw}\". Example: https://mail.example.com")))?;
    let host = url.host_str().unwrap_or("");
    match url.scheme() {
        "https" => {}
        "http" if matches!(host, "localhost" | "127.0.0.1" | "[::1]") => {}
        _ => return Err(usage(format!("Only https:// is supported (http:// only for localhost or 127.0.0.1): \"{raw}\""))),
    }
    if host.is_empty() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(usage(format!("Invalid URL: \"{raw}\". Use only scheme, host and port, e.g. https://mail.example.com")));
    }
    let s = url.as_str().trim_end_matches('/');
    let s = s.strip_suffix("/api").unwrap_or(s);
    Ok(s.trim_end_matches('/').to_string())
}

pub fn env_nonempty(name: &str) -> Option<String> {
    rustmail::envvar::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// URL and key to use: environment variables first, then the profile.
pub fn credentials(profile: &str) -> Result<(String, String)> {
    let env_url = env_nonempty("RUSTMAIL_URL");
    let env_token = env_nonempty("RUSTMAIL_TOKEN");
    if let (Some(u), Some(t)) = (&env_url, &env_token) {
        return Ok((normalize_url(u)?, t.clone()));
    }
    let p = path()?;
    let cfg = load(&p)?;
    let prof = cfg.as_ref().and_then(|c| c.profiles.get(profile)).cloned();
    let Some(prof) = prof else {
        return Err(Error::Auth(match env_url {
            Some(_) => "RUSTMAIL_TOKEN is missing (or a profile saved with `rustmail-cli login`)".into(),
            None => format!("No server configured in profile \"{profile}\""),
        }));
    };
    let url = match env_url {
        Some(u) => {
            let u = normalize_url(&u)?;
            // Don't send the profile's key to another server.
            if env_token.is_none() && normalize_url(&prof.url).ok().as_deref() != Some(u.as_str()) {
                return Err(usage(format!(
                    "RUSTMAIL_URL ({u}) doesn't match the URL of profile \"{profile}\" ({}). Also set RUSTMAIL_TOKEN \
                     so the profile's key isn't sent to another server.",
                    prof.url
                )));
            }
            u
        }
        None => normalize_url(&prof.url)?,
    };
    Ok((url, env_token.unwrap_or(prof.token)))
}
