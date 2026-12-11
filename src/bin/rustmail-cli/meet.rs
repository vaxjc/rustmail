//! `rustmail-cli meet …`

use crate::{cli::MeetCmd, error::Result, mail::seg, out, Ctx};
use serde_json::{json, Value};

pub async fn run(ctx: &Ctx, cmd: MeetCmd) -> Result<()> {
    let api = ctx.api()?;
    match cmd {
        MeetCmd::List => {
            let v = api.get("/meet/rooms", &[]).await?;
            ctx.show(&v, |v| {
                let rooms = out::arr(v, "rooms");
                if rooms.is_empty() {
                    println!("No hay salas de reunión.");
                    return;
                }
                let rows: Vec<Vec<String>> = rooms
                    .iter()
                    .map(|r| {
                        vec![
                            out::s(r, "code").to_string(),
                            out::s(r, "name").to_string(),
                            out::person_short(&r["owner"]),
                            out::yes_no(out::b(r, "lobby_enabled")),
                            format!("{} / {}", out::i(r, "live_count"), out::i(r, "waiting_count")),
                        ]
                    })
                    .collect();
                out::table(&["CÓDIGO", "NOMBRE", "PROPIETARIO", "SALA DE ESPERA", "DENTRO / ESPERANDO"], &rows, Some(1));
                println!("Enlace: {}/meet/<código>", api.base);
            });
        }
        MeetCmd::Create { name, no_lobby } => {
            let v = api.post("/meet/rooms", json!({"name": name, "lobby_enabled": !no_lobby})).await?;
            ctx.show(&v, |v| {
                let r: &Value = &v["room"];
                println!("Sala creada: {}", out::s(r, "name"));
                println!("  Código: {}", out::s(r, "code"));
                println!("  Enlace: {}/meet/{}", api.base, out::s(r, "code"));
                if !out::b(r, "lobby_enabled") {
                    println!("  Sin sala de espera: los invitados entran directamente.");
                }
            });
        }
        MeetCmd::Delete { code } => {
            let v = api.delete(&format!("/meet/rooms/{}", seg(&code)?)).await?;
            ctx.show(&v, |_| println!("Sala eliminada."));
        }
    }
    Ok(())
}
