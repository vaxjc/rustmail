//! `rustmail-cli`: command-line client for the RustMail HTTP API.
//! Contract: docs/AUTOMATION_CONTRACT.md, section "CLI `rustmail-cli`".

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
use error::{Result, usage};
use serde_json::{Value, json};

/// Context shared by all commands.
pub struct Ctx {
    pub json: bool,
    pub profile: String,
}

impl Ctx {
    pub fn api(&self) -> Result<Api> {
        let (url, token) = config::credentials(&self.profile)?;
        Api::new(url, token)
    }

    /// With `--json` prints the response; otherwise runs the human-readable formatter.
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
            eprintln!("rustmail-cli: could not start: {e}");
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
                println!("Server: {}", api.base);
                if out::b(u, "is_admin") {
                    println!("Admin: yes");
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
        Cmd::Backup(c) => local::backup(c).await,
    }
}

async fn login(ctx: &Ctx, url: Option<String>) -> Result<()> {
    let path = config::path()?;
    // Read before prompting for anything: if it has open permissions, it is rejected here.
    let mut cfg = config::load(&path)?.unwrap_or_default();
    let raw_url = url
        .or_else(|| config::env_nonempty("RUSTMAIL_URL"))
        .or_else(|| cfg.profiles.get(&ctx.profile).map(|p| p.url.clone()))
        .ok_or_else(|| usage("Specify the server: rustmail-cli login --url https://mail.example.com"))?;
    let base = config::normalize_url(&raw_url)?;

    if input::stdin_is_tty() {
        eprintln!("Create a key at {base} → My account → API keys and paste it here (it won't be shown).");
    }
    let token = input::secret("API key: ", false)?.trim().to_string();
    if token.is_empty() {
        return Err(usage("No key received"));
    }
    if !token.starts_with("obk_") {
        return Err(usage("That doesn't look like a RustMail API key (they start with \"obk_\")"));
    }
    let api = Api::new(base.clone(), token.clone())?;
    let me = api.get("/auth/me", &[]).await?;
    cfg.profiles.insert(ctx.profile.clone(), config::Profile { url: base.clone(), token });
    config::save(&path, &cfg)?;
    ctx.show(&me, |me| {
        println!("Session saved for {} at {base} (profile \"{}\").", out::person(&me["user"]), ctx.profile);
        println!("Config: {}", path.display());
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
        println!("Key for profile \"{}\" removed from this computer.", ctx.profile);
        println!("The key is still active on the server: revoke it at {} → My account → API keys if you no longer need it.", p.url);
    } else {
        println!("There was no key saved in profile \"{}\".", ctx.profile);
    }
    Ok(())
}
