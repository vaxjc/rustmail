//! Archivo de configuración `$XDG_CONFIG_HOME/rustmail/config.json` (o `~/.config/rustmail/config.json`).
//! Si solo existe el de versiones anteriores (`…/orbita/config.json`), se usa ese.
//!
//! Contiene claves de API: se escribe de forma atómica con permisos 0600 y se niega a leerlo si
//! otros usuarios pueden leerlo o escribirlo.

use crate::error::{other, usage, Error, Result};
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
    /// Campos desconocidos: se conservan al reescribir.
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
            None => return Err(other("No se encontró el directorio de configuración: define HOME o XDG_CONFIG_HOME")),
        },
    };
    let new = base.join("rustmail").join("config.json");
    // Antes de llamarse RustMail, la CLI (`orbita`) guardaba sus perfiles en `…/orbita/config.json`:
    // si solo existe ese archivo se sigue usando (con un aviso).
    let old = base.join("orbita").join("config.json");
    if !new.exists() && old.exists() {
        eprintln!(
            "aviso: se usa la configuración antigua {} (muévela a {} cuando puedas)",
            old.display(),
            new.display()
        );
        return Ok(old);
    }
    Ok(new)
}

/// Lee el config; `None` si no existe.
pub fn load(path: &Path) -> Result<Option<Config>> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(other(format!("No se pudo leer {}: {e}", path.display()))),
    };
    check_permissions(path, &meta)?;
    let text = fs::read_to_string(path).map_err(|e| other(format!("No se pudo leer {}: {e}", path.display())))?;
    let cfg = serde_json::from_str(&text)
        .map_err(|e| other(format!("El archivo de configuración {} no es válido: {e}", path.display())))?;
    Ok(Some(cfg))
}

#[cfg(unix)]
fn check_permissions(path: &Path, meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(other(format!(
            "El archivo de configuración {p} tiene permisos {mode:o}: otros usuarios pueden leer tu clave de API, \
             así que no se usará.\n  Corrígelo con `chmod 600 {p}`.\n  Si alguien pudo copiarla, revoca esa clave en la web \
             (Mi cuenta → Claves de API) y crea otra con `rustmail-cli login`.",
            p = path.display()
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_permissions(_path: &Path, _meta: &fs::Metadata) -> Result<()> {
    Ok(())
}

/// Escribe el config de forma atómica (archivo temporal 0600 + rename).
pub fn save(path: &Path, cfg: &Config) -> Result<()> {
    let dir = path.parent().ok_or_else(|| other("Ruta de configuración inválida"))?;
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
        other(format!("No se pudo guardar {}: {e}", path.display()))
    })
}

#[cfg(unix)]
fn create_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| other(format!("No se pudo crear {}: {e}", dir.display())))
}

#[cfg(not(unix))]
fn create_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| other(format!("No se pudo crear {}: {e}", dir.display())))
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

/// Valida y normaliza la URL del servidor: solo `https://`, salvo `http://` a localhost/127.0.0.1/[::1].
/// Devuelve la URL sin barra final ni `/api`.
pub fn normalize_url(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let url = reqwest::Url::parse(raw).map_err(|_| usage(format!("URL no válida: «{raw}». Ejemplo: https://correo.empresa.com")))?;
    let host = url.host_str().unwrap_or("");
    match url.scheme() {
        "https" => {}
        "http" if matches!(host, "localhost" | "127.0.0.1" | "[::1]") => {}
        _ => {
            return Err(usage(format!(
                "Solo se admite https:// (http:// únicamente para localhost o 127.0.0.1): «{raw}»"
            )))
        }
    }
    if host.is_empty() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(usage(format!("URL no válida: «{raw}». Usa solo esquema, servidor y puerto, p. ej. https://correo.empresa.com")));
    }
    let s = url.as_str().trim_end_matches('/');
    let s = s.strip_suffix("/api").unwrap_or(s);
    Ok(s.trim_end_matches('/').to_string())
}

pub fn env_nonempty(name: &str) -> Option<String> {
    rustmail::envvar::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// URL y clave a usar: variables de entorno primero, después el perfil.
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
            Some(_) => "Falta RUSTMAIL_TOKEN (o un perfil guardado con `rustmail-cli login`)".into(),
            None => format!("No hay ningún servidor configurado en el perfil «{profile}»"),
        }));
    };
    let url = match env_url {
        Some(u) => {
            let u = normalize_url(&u)?;
            // No mandar la clave del perfil a otro servidor.
            if env_token.is_none() && normalize_url(&prof.url).ok().as_deref() != Some(u.as_str()) {
                return Err(usage(format!(
                    "RUSTMAIL_URL ({u}) no coincide con la URL del perfil «{profile}» ({}). Define también RUSTMAIL_TOKEN \
                     para no enviar la clave del perfil a otro servidor.",
                    prof.url
                )));
            }
            u
        }
        None => normalize_url(&prof.url)?,
    };
    Ok((url, env_token.unwrap_or(prof.token)))
}
