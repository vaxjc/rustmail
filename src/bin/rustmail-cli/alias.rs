//! `rustmail-cli alias …`: alias aleatorios para ocultar tu correo («Ocultar mi correo»).

use crate::{error::Result, mail::seg, out, Ctx};
use clap::Subcommand;
use serde_json::{json, Value};

pub const ALIAS_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli alias new --note \"tienda de bicis\"
  rustmail-cli alias ls
  rustmail-cli alias off nube.parque.42@empresa.com            (rechaza lo que llegue)
  rustmail-cli alias off hal_01jf3k... --drop                    (lo descarta sin avisar)
  rustmail-cli alias on nube.parque.42@empresa.com";

#[derive(Subcommand, Debug)]
pub enum AliasCmd {
    /// Crea un alias aleatorio que entrega en tu buzón.
    New {
        /// Nota para recordar dónde lo usas (p. ej. «tienda X»).
        #[arg(long, short = 'n', value_name = "TEXTO")]
        note: Option<String>,
    },
    /// Lista tus alias con sus contadores.
    Ls,
    /// Desactiva un alias.
    Off {
        /// Id (hal_…) o dirección del alias.
        #[arg(value_name = "ALIAS")]
        alias: String,
        /// Descarta el correo sin avisar al remitente (por defecto se rechaza).
        #[arg(long)]
        drop: bool,
    },
    /// Vuelve a activar un alias.
    On {
        /// Id (hal_…) o dirección del alias.
        #[arg(value_name = "ALIAS")]
        alias: String,
    },
}

fn print_alias(a: &Value) {
    let state = if out::b(a, "enabled") { "activo".to_string() } else if out::s(a, "on_disabled") == "drop" { "desactivado (descarta)".into() } else { "desactivado (rechaza)".into() };
    println!("{}  {state}", out::s(a, "address"));
    if !out::s(a, "note").is_empty() {
        println!("  Nota: {}", out::s(a, "note"));
    }
    println!("  Id: {}", out::s(a, "id"));
}

pub async fn run(ctx: &Ctx, cmd: AliasCmd) -> Result<()> {
    let api = ctx.api()?;
    match cmd {
        AliasCmd::New { note } => {
            let v = api.post("/mail/hidden-aliases", json!({"note": note.unwrap_or_default()})).await?;
            ctx.show(&v, |v| {
                println!("Alias creado:");
                print_alias(&v["alias"]);
            });
        }
        AliasCmd::Ls => {
            let v = api.get("/mail/hidden-aliases", &[]).await?;
            ctx.show(&v, |v| {
                let list = out::arr(v, "aliases");
                if list.is_empty() {
                    println!("Aún no tienes alias. Crea uno con: rustmail-cli alias new --note \"tienda X\"");
                    return;
                }
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|a| {
                        let last = a["last_used_at"].as_i64().map(out::short_date).unwrap_or_else(|| "—".into());
                        vec![
                            out::s(a, "address").to_string(),
                            if out::b(a, "enabled") { "sí".into() } else { "no".into() },
                            out::i(a, "received").to_string(),
                            out::i(a, "blocked").to_string(),
                            last,
                            out::s(a, "note").to_string(),
                        ]
                    })
                    .collect();
                out::table(&["DIRECCIÓN", "ACTIVO", "RECIBIDOS", "BLOQUEADOS", "ÚLTIMO USO", "NOTA"], &rows, Some(5));
            });
        }
        AliasCmd::Off { alias, drop } => {
            let body = json!({"enabled": false, "on_disabled": if drop { "drop" } else { "reject" }});
            let v = api.patch(&format!("/mail/hidden-aliases/{}", seg(&alias)?), body).await?;
            ctx.show(&v, |v| {
                println!("Alias desactivado:");
                print_alias(&v["alias"]);
            });
        }
        AliasCmd::On { alias } => {
            let v = api.patch(&format!("/mail/hidden-aliases/{}", seg(&alias)?), json!({"enabled": true})).await?;
            ctx.show(&v, |v| {
                println!("Alias activado:");
                print_alias(&v["alias"]);
            });
        }
    }
    Ok(())
}
