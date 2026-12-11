//! Fechas y duraciones de la línea de comandos.

use crate::error::{usage, Result};
use chrono::{DateTime, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone};

fn local_to_ts(n: NaiveDateTime, raw: &str) -> Result<i64> {
    match Local.from_local_datetime(&n) {
        LocalResult::Single(d) => Ok(d.timestamp()),
        // Cambio de hora: la hora se repite; se toma la primera.
        LocalResult::Ambiguous(a, _) => Ok(a.timestamp()),
        LocalResult::None => Err(usage(format!("«{raw}» no existe en tu zona horaria (cambio de hora)"))),
    }
}

/// «AAAA-MM-DD HH:MM» (hora local), «AAAA-MM-DDTHH:MM[:SS]» (local) o RFC 3339.
pub fn parse_datetime(raw: &str) -> Result<i64> {
    let t = raw.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return Ok(d.timestamp());
    }
    for f in ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(t, f) {
            return local_to_ts(n, raw);
        }
    }
    Err(usage(format!(
        "Fecha no válida: «{raw}». Usa «AAAA-MM-DD HH:MM» (hora local) o RFC 3339, p. ej. 2026-12-11T10:00:00+01:00"
    )))
}

/// Fecha de un rango: día (`AAAA-MM-DD`, a medianoche local) o fecha y hora.
/// Con `end_of_day`, un día suelto se interpreta como el final de ese día (rango incluido).
pub fn parse_range_bound(raw: &str, end_of_day: bool) -> Result<i64> {
    if let Ok(d) = NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d") {
        let d = if end_of_day { d.succ_opt().unwrap_or(d) } else { d };
        return local_to_ts(d.and_hms_opt(0, 0, 0).expect("medianoche"), raw);
    }
    parse_datetime(raw)
}

pub fn today_start() -> i64 {
    let d = Local::now().date_naive();
    local_to_ts(d.and_hms_opt(0, 0, 0).expect("medianoche"), "hoy").unwrap_or_else(|_| Local::now().timestamp())
}

/// «30m», «1h», «1h30m», «90m», «2h15» (minutos implícitos tras horas). Devuelve segundos.
pub fn parse_duration(raw: &str) -> Result<i64> {
    let bad = || usage(format!("Duración no válida: «{raw}». Ejemplos: 30m, 1h, 1h30m"));
    let t = raw.trim().to_lowercase().replace(' ', "");
    if t.is_empty() {
        return Err(bad());
    }
    let mut total: i64 = 0;
    let mut num = String::new();
    let mut seen_h = false;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let n: i64 = num.parse().map_err(|_| bad())?;
        num.clear();
        match c {
            'h' => {
                if seen_h {
                    return Err(bad());
                }
                seen_h = true;
                total += n * 3600;
            }
            'm' => {
                // Admite «min».
                if chars.peek() == Some(&'i') {
                    chars.next();
                    if chars.next() != Some('n') {
                        return Err(bad());
                    }
                }
                total += n * 60;
            }
            _ => return Err(bad()),
        }
    }
    if !num.is_empty() {
        // Número suelto al final: minutos solo tras horas («1h30»).
        if !seen_h {
            return Err(bad());
        }
        total += num.parse::<i64>().map_err(|_| bad())? * 60;
    }
    if total <= 0 || total > 31 * 86400 {
        return Err(bad());
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30m").unwrap(), 1800);
        assert_eq!(parse_duration("1h").unwrap(), 3600);
        assert_eq!(parse_duration("1h30m").unwrap(), 5400);
        assert_eq!(parse_duration("1h30").unwrap(), 5400);
        assert_eq!(parse_duration("45min").unwrap(), 2700);
        assert!(parse_duration("30").is_err());
        assert!(parse_duration("x").is_err());
        assert!(parse_duration("0m").is_err());
    }

    #[test]
    fn datetimes() {
        assert_eq!(parse_datetime("2026-12-11T10:00:00Z").unwrap(), 1_796_983_200);
        assert!(parse_datetime("2026-12-11 10:00").is_ok());
        assert!(parse_datetime("mañana").is_err());
        assert_eq!(parse_range_bound("2026-12-11", true).unwrap() - parse_range_bound("2026-12-11", false).unwrap(), 86400);
    }
}
