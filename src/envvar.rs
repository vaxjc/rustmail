//! `RUSTMAIL_*` environment variables with backwards compatibility.
//!
//! RustMail used to be called "Órbita" (`ORBITA_*` variables) and, internally, "mailcore"
//! (`MAILCORE_*`). So existing installations keep working, [`var`] reads `RUSTMAIL_X` first
//! and, if it's not set, `ORBITA_X` and then `MAILCORE_X`. When it uses an old name it
//! warns once per variable ("deprecated variable, use RUSTMAIL_X").

use std::collections::HashSet;
use std::env::VarError;
use std::sync::Mutex;

/// Current prefix.
pub const PREFIX: &str = "RUSTMAIL_";
/// Old prefixes still accepted, in order of preference.
pub const LEGACY_PREFIXES: [&str; 2] = ["ORBITA_", "MAILCORE_"];

static WARNED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Old names equivalent to `name` (`RUSTMAIL_X` → `ORBITA_X`, `MAILCORE_X`). Empty if `name`
/// doesn't start with `RUSTMAIL_`.
pub fn legacy_names(name: &str) -> Vec<String> {
    match name.strip_prefix(PREFIX) {
        Some(rest) => LEGACY_PREFIXES.iter().map(|p| format!("{p}{rest}")).collect(),
        None => Vec::new(),
    }
}

/// Like [`std::env::var`], but with the old names as a fallback (see the module).
pub fn var(name: &str) -> Result<String, VarError> {
    match std::env::var(name) {
        Err(VarError::NotPresent) => {}
        other => return other,
    }
    for old in legacy_names(name) {
        match std::env::var(&old) {
            Err(VarError::NotPresent) => continue,
            other => {
                warn_once(&old, name);
                return other;
            }
        }
    }
    Err(VarError::NotPresent)
}

/// `Some(value)` if the variable (or its old name) exists and isn't empty (surrounding whitespace trimmed).
pub fn non_empty(name: &str) -> Option<String> {
    var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Warns once that an old name is being used.
pub fn warn_once(old: &str, new: &str) {
    let mut g = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if !g.get_or_insert_with(HashSet::new).insert(old.to_string()) {
        return;
    }
    notice(&format!("deprecated variable {old}, use {new} ({old} is still read for compatibility)"));
}

/// Compatibility notice: to the log if it's already set up; otherwise (CLI), to standard error.
pub fn notice(msg: &str) {
    if tracing::dispatcher::has_been_set() {
        tracing::warn!("{msg}");
    } else {
        eprintln!("aviso: {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy() {
        assert_eq!(legacy_names("RUSTMAIL_BASE_URL"), vec!["ORBITA_BASE_URL", "MAILCORE_BASE_URL"]);
        assert!(legacy_names("HOME").is_empty());
        // Test variables with names nothing else uses.
        unsafe {
            std::env::set_var("MAILCORE_ZZ_PRUEBA_ENVVAR", "viejo");
        }
        assert_eq!(var("RUSTMAIL_ZZ_PRUEBA_ENVVAR").unwrap(), "viejo");
        unsafe {
            std::env::set_var("ORBITA_ZZ_PRUEBA_ENVVAR", "medio");
        }
        assert_eq!(var("RUSTMAIL_ZZ_PRUEBA_ENVVAR").unwrap(), "medio");
        unsafe {
            std::env::set_var("RUSTMAIL_ZZ_PRUEBA_ENVVAR", " nuevo ");
        }
        assert_eq!(non_empty("RUSTMAIL_ZZ_PRUEBA_ENVVAR").as_deref(), Some("nuevo"));
        assert!(var("RUSTMAIL_ZZ_NO_EXISTE").is_err());
    }
}
