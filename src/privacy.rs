//! Privacidad al leer correo y registros mínimos.
//!
//! - [`content`]: reescribe el HTML ya saneado: las imágenes remotas pasan por el proxy de RustMail
//!   ([`proxy`]), los rastreadores ([`trackers`]) se quitan y los enlaces pierden los parámetros de
//!   seguimiento ([`links`]).
//! - [`senders`] y [`lookalike`]: avisos sobre el remitente (autenticación, suplantación del propio
//!   dominio, primera vez, dominios parecidos, Reply-To distinto).
//! - [`prefs`]: preferencias de cada usuario (Configuración → Privacidad).
//! - [`retention`]: cuánto tiempo se guardan las IP (o si no se guardan) y la limpieza periódica.
//! - [`headers`]: cabeceras de seguridad de todas las respuestas y `/.well-known/security.txt`.

pub mod content;
pub mod headers;
pub mod links;
pub mod lookalike;
pub mod prefs;
pub mod proxy;
pub mod retention;
pub mod senders;
pub mod trackers;
