//! `rustmail-cli alias …`: random aliases to hide your email ("Hide my email").

use crate::{Ctx, error::Result, mail::seg, out};
use clap::Subcommand;
use serde_json::{Value, json};

pub const ALIAS_EXAMPLES: &str = "\
Examples:
  rustmail-cli alias new --note \"bike shop\"
  rustmail-cli alias ls
  rustmail-cli alias off cloud.park.42@example.com             (rejects incoming mail)
  rustmail-cli alias off hal_01jf3k... --drop                    (silently drops it)
  rustmail-cli alias on cloud.park.42@example.com";

#[derive(Subcommand, Debug)]
pub enum AliasCmd {
    /// Creates a random alias that delivers to your mailbox.
    New {
        /// Note to remember where you use it (e.g. "store X").
        #[arg(long, short = 'n', value_name = "TEXT")]
        note: Option<String>,
    },
    /// Lists your aliases with their counters.
    Ls,
    /// Disables an alias.
    Off {
        /// Alias id (hal_…) or address.
        #[arg(value_name = "ALIAS")]
        alias: String,
        /// Drops the mail without notifying the sender (by default it is rejected).
        #[arg(long)]
        drop: bool,
    },
    /// Re-enables an alias.
    On {
        /// Alias id (hal_…) or address.
        #[arg(value_name = "ALIAS")]
        alias: String,
    },
}

fn print_alias(a: &Value) {
    let state = if out::b(a, "enabled") {
        "active".to_string()
    } else if out::s(a, "on_disabled") == "drop" {
        "disabled (drops)".into()
    } else {
        "disabled (rejects)".into()
    };
    println!("{}  {state}", out::s(a, "address"));
    if !out::s(a, "note").is_empty() {
        println!("  Note: {}", out::s(a, "note"));
    }
    println!("  Id: {}", out::s(a, "id"));
}

pub async fn run(ctx: &Ctx, cmd: AliasCmd) -> Result<()> {
    let api = ctx.api()?;
    match cmd {
        AliasCmd::New { note } => {
            let v = api.post("/mail/hidden-aliases", json!({"note": note.unwrap_or_default()})).await?;
            ctx.show(&v, |v| {
                println!("Alias created:");
                print_alias(&v["alias"]);
            });
        }
        AliasCmd::Ls => {
            let v = api.get("/mail/hidden-aliases", &[]).await?;
            ctx.show(&v, |v| {
                let list = out::arr(v, "aliases");
                if list.is_empty() {
                    println!("You don't have any aliases yet. Create one with: rustmail-cli alias new --note \"store X\"");
                    return;
                }
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|a| {
                        let last = a["last_used_at"].as_i64().map(out::short_date).unwrap_or_else(|| "—".into());
                        vec![
                            out::s(a, "address").to_string(),
                            if out::b(a, "enabled") { "yes".into() } else { "no".into() },
                            out::i(a, "received").to_string(),
                            out::i(a, "blocked").to_string(),
                            last,
                            out::s(a, "note").to_string(),
                        ]
                    })
                    .collect();
                out::table(&["ADDRESS", "ACTIVE", "RECEIVED", "BLOCKED", "LAST USED", "NOTE"], &rows, Some(5));
            });
        }
        AliasCmd::Off { alias, drop } => {
            let body = json!({"enabled": false, "on_disabled": if drop { "drop" } else { "reject" }});
            let v = api.patch(&format!("/mail/hidden-aliases/{}", seg(&alias)?), body).await?;
            ctx.show(&v, |v| {
                println!("Alias disabled:");
                print_alias(&v["alias"]);
            });
        }
        AliasCmd::On { alias } => {
            let v = api.patch(&format!("/mail/hidden-aliases/{}", seg(&alias)?), json!({"enabled": true})).await?;
            ctx.show(&v, |v| {
                println!("Alias enabled:");
                print_alias(&v["alias"]);
            });
        }
    }
    Ok(())
}
