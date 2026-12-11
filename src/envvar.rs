//! Variables de entorno `RUSTMAIL_*` con compatibilidad hacia atrás.
//!
//! RustMail se llamaba antes «Órbita» (variables `ORBITA_*`) y, internamente, «mailcore»
//! (`MAILCORE_*`). Para que las instalaciones existentes sigan funcionando, [`var`] lee primero
//! `RUSTMAIL_X` y, si no está definida, `ORBITA_X` y después `MAILCORE_X`. Cuando usa un nombre
//! antiguo lo avisa una sola vez por variable («variable obsoleta, usa RUSTMAIL_X»).

use std::collections::HashSet;
use std::env::VarError;
use std::sync::Mutex;

/// Prefijo actual.
pub const PREFIX: &str = "RUSTMAIL_";
/// Prefijos antiguos que se siguen aceptando, por orden de preferencia.
pub const LEGACY_PREFIXES: [&str; 2] = ["ORBITA_", "MAILCORE_"];

static WARNED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Nombres antiguos equivalentes a `name` (`RUSTMAIL_X` → `ORBITA_X`, `MAILCORE_X`). Vacío si `name`
/// no empieza por `RUSTMAIL_`.
pub fn legacy_names(name: &str) -> Vec<String> {
    match name.strip_prefix(PREFIX) {
        Some(rest) => LEGACY_PREFIXES.iter().map(|p| format!("{p}{rest}")).collect(),
        None => Vec::new(),
    }
}

/// Como [`std::env::var`], pero con los nombres antiguos como alternativa (ver el módulo).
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

/// `Some(valor)` si la variable (o su nombre antiguo) existe y no está vacía (sin espacios a los lados).
pub fn non_empty(name: &str) -> Option<String> {
    var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Avisa una vez de que se usa un nombre antiguo.
pub fn warn_once(old: &str, new: &str) {
    let mut g = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if !g.get_or_insert_with(HashSet::new).insert(old.to_string()) {
        return;
    }
    notice(&format!("variable obsoleta {old}, usa {new} (se sigue leyendo {old} por compatibilidad)"));
}

/// Aviso de compatibilidad: al registro si ya está configurado; si no (CLI), a la salida de errores.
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
        // Variables de prueba con nombres que no usa nada más.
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
