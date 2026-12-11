//! `rustmail-cli cal …`

use crate::{
    cli::CalCmd,
    error::{usage, Result},
    mail::seg,
    out, when, Ctx,
};
use serde_json::{json, Value};

const DEFAULT_RANGE_DAYS: i64 = 30;
const DEFAULT_DURATION: i64 = 3600;

pub async fn run(ctx: &Ctx, cmd: CalCmd) -> Result<()> {
    match cmd {
        CalCmd::List { from, to } => {
            let from = match from {
                Some(f) => when::parse_range_bound(&f, false)?,
                None => when::today_start(),
            };
            let to = match to {
                Some(t) => when::parse_range_bound(&t, true)?,
                None => from + DEFAULT_RANGE_DAYS * 86400,
            };
            if to <= from {
                return Err(usage("--to debe ser posterior a --from"));
            }
            if to - from > 400 * 86400 {
                return Err(usage("El rango no puede superar 400 días"));
            }
            let api = ctx.api()?;
            let v = api.get("/calendar/events", &[("from", from.to_string()), ("to", to.to_string())]).await?;
            ctx.show(&v, |v| list(v, &api.base));
        }
        CalCmd::Create { title, start, end, duration, attendees, meet } => {
            let start_at = when::parse_datetime(&start)?;
            let end_at = match (end, duration) {
                (Some(e), _) => when::parse_datetime(&e)?,
                (None, Some(d)) => start_at + when::parse_duration(&d)?,
                (None, None) => start_at + DEFAULT_DURATION,
            };
            if end_at <= start_at {
                return Err(usage("El fin debe ser posterior al inicio"));
            }
            let attendees: Vec<String> = attendees.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
            let api = ctx.api()?;
            // `with_meet` hace que el servidor cree la sala y guarde su código en el evento (`meet_code`).
            let v = api
                .post(
                    "/calendar/events",
                    json!({"title": title, "start_at": start_at, "end_at": end_at, "attendees": attendees, "with_meet": meet}),
                )
                .await?;
            ctx.show(&v, |v| {
                let e = &v["event"];
                println!("Evento creado: {}", out::s(e, "id"));
                println!("  {}", out::s(e, "title"));
                println!("  {}", out::event_range(out::i(e, "start_at"), out::i(e, "end_at"), out::b(e, "all_day")));
                if let Some(code) = e.get("meet_code").and_then(Value::as_str) {
                    println!("  Reunión: {}/meet/{code}", api.base);
                }
                let att = out::arr(e, "attendees");
                if !att.is_empty() {
                    let emails: Vec<&str> = att.iter().map(|a| out::s(a, "email")).collect();
                    println!("  Invitados (reciben la invitación por correo): {}", emails.join(", "));
                }
            });
        }
        CalCmd::Delete { event_id } => {
            let api = ctx.api()?;
            let v = api.delete(&format!("/calendar/events/{}", seg(&event_id)?)).await?;
            ctx.show(&v, |_| println!("Evento eliminado."));
        }
    }
    Ok(())
}

fn list(v: &Value, base: &str) {
    let events = out::arr(v, "events");
    if events.is_empty() {
        println!("No hay eventos en ese rango.");
        return;
    }
    let mut events: Vec<&Value> = events.iter().collect();
    events.sort_by_key(|e| out::i(e, "start_at"));
    let rows: Vec<Vec<String>> = events
        .iter()
        .map(|e| {
            let meet = e.get("meet_code").and_then(Value::as_str).map(|c| format!("{base}/meet/{c}")).unwrap_or_default();
            let mut title = out::s(e, "title").to_string();
            if !out::b(e, "is_owner") {
                title = format!("{title} (de {})", out::person_short(&e["owner"]));
            }
            vec![out::s(e, "id").to_string(), out::event_range(out::i(e, "start_at"), out::i(e, "end_at"), out::b(e, "all_day")), title, meet]
        })
        .collect();
    out::table(&["ID", "CUÁNDO", "TÍTULO", "REUNIÓN"], &rows, Some(2));
}
