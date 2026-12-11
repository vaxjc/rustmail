//! Salida legible: tablas alineadas, fechas locales, truncado.

use chrono::{DateTime, Datelike, Local, TimeZone};
use serde_json::Value;

const MESES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const DIAS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

pub fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()));
}

/// Ancho del terminal: `COLUMNS` si está definido; si no, 100.
pub fn term_width() -> usize {
    std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).filter(|&n: &usize| n >= 40).unwrap_or(100)
}

pub fn truncate(s: &str, max: usize) -> String {
    let s = s.replace(['\n', '\r', '\t'], " ");
    if s.chars().count() <= max {
        return s;
    }
    if max <= 1 {
        return "…".chars().take(max).collect();
    }
    let mut t: String = s.chars().take(max - 1).collect();
    t.push('…');
    t
}

/// Imprime una tabla. `flex` es la columna que se recorta si no cabe en el ancho del terminal.
pub fn table(headers: &[&str], rows: &[Vec<String>], flex: Option<usize>) {
    let n = headers.len();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate().take(n) {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    if let Some(f) = flex {
        let total: usize = widths.iter().sum::<usize>() + 2 * (n - 1);
        let tw = term_width();
        if total > tw {
            widths[f] = widths[f].saturating_sub(total - tw).max(headers[f].chars().count()).max(12);
        }
    }
    let line = |cells: Vec<String>| {
        let mut s = String::new();
        for (i, c) in cells.into_iter().enumerate() {
            let c = truncate(&c, widths[i]);
            if i + 1 == n {
                s.push_str(&c);
            } else {
                let pad = widths[i] - c.chars().count();
                s.push_str(&c);
                s.push_str(&" ".repeat(pad + 2));
            }
        }
        println!("{}", s.trim_end());
    };
    line(headers.iter().map(|h| h.to_string()).collect());
    for r in rows {
        line(r.clone());
    }
}

pub fn local(ts: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(ts, 0).single()
}

/// Fecha compacta para listas: «10:30» hoy, «ayer 10:30», «11 dic» este año, «11 dic 2025» antes.
pub fn short_date(ts: i64) -> String {
    let Some(d) = local(ts) else { return "?".into() };
    let now = Local::now();
    let today = now.date_naive();
    let day = d.date_naive();
    if day == today {
        d.format("%H:%M").to_string()
    } else if today.pred_opt() == Some(day) {
        format!("ayer {}", d.format("%H:%M"))
    } else if day.year() == today.year() {
        format!("{} {}", day.day(), MESES[day.month0() as usize])
    } else {
        format!("{} {} {}", day.day(), MESES[day.month0() as usize], day.year())
    }
}

/// Fecha completa: «jue 11 dic 2026 10:30».
pub fn long_date(ts: i64) -> String {
    let Some(d) = local(ts) else { return "?".into() };
    format!(
        "{} {} {} {} {}",
        DIAS[d.weekday().num_days_from_monday() as usize],
        d.day(),
        MESES[d.month0() as usize],
        d.year(),
        d.format("%H:%M")
    )
}

/// Rango de un evento: «jue 11 dic 10:00–10:30», o con fecha de fin si cambia de día.
pub fn event_range(start: i64, end: i64, all_day: bool) -> String {
    let (Some(s), Some(e)) = (local(start), local(end)) else { return "?".into() };
    let day = |d: &DateTime<Local>| {
        let mut t = format!("{} {} {}", DIAS[d.weekday().num_days_from_monday() as usize], d.day(), MESES[d.month0() as usize]);
        if d.year() != Local::now().year() {
            t.push_str(&format!(" {}", d.year()));
        }
        t
    };
    if all_day {
        // El fin de un evento de día completo suele ser medianoche del día siguiente.
        let last = local(end - 1).unwrap_or(e);
        return if last.date_naive() == s.date_naive() {
            format!("{} (todo el día)", day(&s))
        } else {
            format!("{} – {} (todo el día)", day(&s), day(&last))
        };
    }
    if s.date_naive() == e.date_naive() {
        format!("{} {}–{}", day(&s), s.format("%H:%M"), e.format("%H:%M"))
    } else {
        format!("{} {} – {} {}", day(&s), s.format("%H:%M"), day(&e), e.format("%H:%M"))
    }
}

pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn i(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

pub fn yes_no(x: bool) -> String {
    if x { "sí" } else { "no" }.into()
}

/// «Nombre <email>» o solo el email.
pub fn person(p: &Value) -> String {
    let email = s(p, "email");
    match p.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
        Some(n) => format!("{n} <{email}>"),
        None => email.to_string(),
    }
}

/// Nombre corto (o email) para columnas.
pub fn person_short(p: &Value) -> String {
    match p.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => s(p, "email").to_string(),
    }
}

/// Texto aproximado de un HTML (solo para mostrar en terminal cuando no hay versión de texto).
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_lowercase();
                if matches!(t.as_str(), "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "blockquote") {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(ch),
            _ => out.push(ch),
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    let mut lines: Vec<&str> = Vec::new();
    for l in out.lines().map(str::trim_end) {
        if l.trim().is_empty() && lines.last().is_some_and(|p| p.trim().is_empty()) {
            continue;
        }
        lines.push(l);
    }
    lines.join("\n").trim().to_string()
}

pub fn human_size(n: i64) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else {
        format!("{:.1} MB", n / (1024.0 * 1024.0))
    }
}
