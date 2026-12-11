//! Errores de la CLI y su código de salida (ver docs/AUTOMATION_CONTRACT.md).

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Error devuelto por la API o de red/servidor → 1.
    Api(String),
    /// Error local (archivo, configuración…) → 1.
    Other(String),
    /// Uso incorrecto → 2.
    Usage(String),
    /// Sin autenticar o clave rechazada → 3.
    Auth(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn code(&self) -> i32 {
        match self {
            Error::Api(_) | Error::Other(_) => 1,
            Error::Usage(_) => 2,
            Error::Auth(_) => 3,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(m) | Error::Other(m) | Error::Usage(m) => f.write_str(m),
            Error::Auth(m) => write!(f, "{m}\n  Ejecuta `rustmail-cli login` para guardar una clave válida (o revisa RUSTMAIL_TOKEN)."),
        }
    }
}

pub fn usage(m: impl Into<String>) -> Error {
    Error::Usage(m.into())
}

pub fn other(m: impl Into<String>) -> Error {
    Error::Other(m.into())
}
