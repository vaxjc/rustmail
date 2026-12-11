//! `rustmail-cli`: cliente de línea de comandos de la API HTTP de RustMail.
//! Contrato: docs/AUTOMATION_CONTRACT.md, sección «CLI `rustmail-cli`».

mod admin;
mod alias;
mod cal;
mod cli;
mod client;
mod config;
mod drive;
mod error;
mod input;
mod local;
mod mail;
mod meet;
mod out;
mod tasks;
mod when;

use clap::FromArgMatches;
use cli::{Cli, Cmd};
use client::Api;
use error::{usage, Result};
use serde_json::{json, Value};

/// Contexto común a todos los comandos.
pub struct Ctx {
    pub json: bool,
    pub profile: String,
}

impl Ctx {
    pub fn api(&self) -> Result<Api> {
        let (url, token) = config::credentials(&self.profile)?;
        Api::new(url, token)
    }

    /// Con `--json` imprime la respuesta; si no, ejecuta el formateador legible.
    pub fn show(&self, v: &Value, human: impl FnOnce(&Value)) {
        if self.json {
            out::print_json(v);
        } else {
            human(v);
        }
    }
}

fn main() {
    client::install_crypto();
    let args = match cli::command().try_get_matches().and_then(|m| Cli::from_arg_matches(&m)) {
        Ok(a) => a,
        Err(e) => cli::exit_with(e),
    };
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("rustmail-cli: no se pudo iniciar: {e}");
            std::process::exit(1);
        }
    };
    let ctx = Ctx { json: args.json, profile: args.profile };
    if let Err(e) = rt.block_on(run(&ctx, args.cmd)) {
        eprintln!("rustmail-cli: {e}");
        std::process::exit(e.code());
    }
}

async fn run(ctx: &Ctx, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Version => {
            if ctx.json {
                out::print_json(&json!({"version": env!("CARGO_PKG_VERSION")}));
            } else {
                println!("rustmail-cli {}", env!("CARGO_PKG_VERSION"));
            }
            Ok(())
        }
        Cmd::Login(a) => login(ctx, a.url).await,
        Cmd::Logout => logout(ctx),
        Cmd::Whoami => {
            let api = ctx.api()?;
            let v = api.get("/auth/me", &[]).await?;
            ctx.show(&v, |v| {
                let u = &v["user"];
                println!("{}", out::person(u));
                println!("Servidor: {}", api.base);
                if out::b(u, "is_admin") {
                    println!("Administrador: sí");
                }
            });
            Ok(())
        }
        Cmd::Mail(c) => mail::run(ctx, c).await,
        Cmd::Cal(c) => cal::run(ctx, c).await,
        Cmd::Meet(c) => meet::run(ctx, c).await,
        Cmd::Drive(c) => drive::run(ctx, c).await,
        Cmd::Alias(c) => alias::run(ctx, c).await,
        Cmd::Tasks(c) => tasks::run(ctx, c).await,
        Cmd::Admin(c) => admin::run(ctx, c).await,
        Cmd::Keys(c) => local::keys(c).await,
        Cmd::Db(c) => local::db(c).await,
        Cmd::Backup(c) => local::backup(c).await,
    }
}

async fn login(ctx: &Ctx, url: Option<String>) -> Result<()> {
    let path = config::path()?;
    // Se lee antes de pedir nada: si tiene permisos abiertos, se rechaza aquí.
    let mut cfg = config::load(&path)?.unwrap_or_default();
    let raw_url = url
        .or_else(|| config::env_nonempty("RUSTMAIL_URL"))
        .or_else(|| cfg.profiles.get(&ctx.profile).map(|p| p.url.clone()))
        .ok_or_else(|| usage("Indica el servidor: rustmail-cli login --url https://correo.empresa.com"))?;
    let base = config::normalize_url(&raw_url)?;

    if input::stdin_is_tty() {
        eprintln!("Crea una clave en {base} → Mi cuenta → Claves de API y pégala aquí (no se mostrará).");
    }
    let token = input::secret("Clave de API: ", false)?.trim().to_string();
    if token.is_empty() {
        return Err(usage("No se recibió ninguna clave"));
    }
    if !token.starts_with("obk_") {
        return Err(usage("Eso no parece una clave de API de RustMail (empiezan por «obk_»)"));
    }
    let api = Api::new(base.clone(), token.clone())?;
    let me = api.get("/auth/me", &[]).await?;
    cfg.profiles.insert(ctx.profile.clone(), config::Profile { url: base.clone(), token });
    config::save(&path, &cfg)?;
    ctx.show(&me, |me| {
        println!("Sesión guardada para {} en {base} (perfil «{}»).", out::person(&me["user"]), ctx.profile);
        println!("Configuración: {}", path.display());
    });
    Ok(())
}

fn logout(ctx: &Ctx) -> Result<()> {
    let path = config::path()?;
    let mut cfg = config::load(&path)?.unwrap_or_default();
    let removed = cfg.profiles.remove(&ctx.profile);
    if removed.is_some() {
        config::save(&path, &cfg)?;
    }
    if ctx.json {
        out::print_json(&json!({"ok": true, "removed": removed.is_some(), "profile": ctx.profile}));
    } else if let Some(p) = removed {
        println!("Clave del perfil «{}» borrada de este equipo.", ctx.profile);
        println!(
            "La clave sigue activa en el servidor: revócala en {} → Mi cuenta → Claves de API si ya no la necesitas.",
            p.url
        );
    } else {
        println!("No había ninguna clave guardada en el perfil «{}».", ctx.profile);
    }
    Ok(())
}
