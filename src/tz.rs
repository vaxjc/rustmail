//! Users' time zones (IANA names such as `Europe/Madrid`), chosen in the AI settings and filled in
//! from the browser by default. Used for the dates of extracted actions, the daily digest (sent at each
//! user's local hour) and file names. Without a valid zone, the server's local time is used, as before.

use chrono::{Local, NaiveDate, TimeZone};
use jiff::{Timestamp, tz::TimeZone as Tz};

/// The zone if the name is valid.
pub fn parse(name: &str) -> Option<Tz> {
    let n = name.trim();
    if n.is_empty() || n.len() > 64 {
        return None;
    }
    Tz::get(n).ok()
}

/// The canonical name if it's a valid zone (to store it).
pub fn clean(name: &str) -> Option<String> {
    parse(name).map(|_| name.trim().to_string())
}

/// Local date and time at `ts` (Unix seconds) in the zone (or the server's).
fn civil(ts: i64, tz: Option<&str>) -> Option<chrono::NaiveDateTime> {
    match tz.and_then(parse) {
        Some(z) => {
            let dt = Timestamp::from_second(ts).ok()?.to_zoned_datetime(z).datetime();
            NaiveDate::from_ymd_opt(dt.year() as i32, dt.month() as u32, dt.day() as u32)?.and_hms_opt(
                dt.hour() as u32,
                dt.minute() as u32,
                dt.second() as u32,
            )
        }
        None => Local.timestamp_opt(ts, 0).single().map(|d| d.naive_local()),
    }
}

/// `ts` formatted (chrono format) in the user's zone.
pub fn format_local(ts: i64, tz: Option<&str>, fmt: &str) -> String {
    civil(ts, tz).map(|d| d.format(fmt).to_string()).unwrap_or_default()
}

/// Local date at `ts`.
pub fn local_date(ts: i64, tz: Option<&str>) -> NaiveDate {
    civil(ts, tz).map(|d| d.date()).unwrap_or_default()
}

/// Local hour (0–23) at `ts`.
pub fn local_hour(ts: i64, tz: Option<&str>) -> u32 {
    use chrono::Timelike;
    civil(ts, tz).map(|d| d.hour()).unwrap_or(0)
}

/// Unix seconds of the start of the local day that contains `ts`.
pub fn day_start(ts: i64, tz: Option<&str>) -> i64 {
    let d = local_date(ts, tz);
    match tz.and_then(parse) {
        Some(z) => jiff::civil::date(chrono::Datelike::year(&d) as i16, chrono::Datelike::month(&d) as i8, chrono::Datelike::day(&d) as i8)
            .to_zoned_datetime(z)
            .map(|zd| zd.timestamp().as_second())
            .unwrap_or(ts),
        None => d.and_hms_opt(0, 0, 0).and_then(|n| Local.from_local_datetime(&n).earliest()).map(|d| d.timestamp()).unwrap_or(ts),
    }
}

/// Offset from UTC in minutes at `ts` (for prompts: `+01:00`).
pub fn offset_label(ts: i64, tz: Option<&str>) -> String {
    let secs = match tz.and_then(parse) {
        Some(z) => Timestamp::from_second(ts).map(|t| z.to_offset(t).seconds()).unwrap_or(0),
        None => Local.timestamp_opt(ts, 0).single().map(|d| d.offset().local_minus_utc()).unwrap_or(0),
    };
    let sign = if secs < 0 { '-' } else { '+' };
    let m = secs.unsigned_abs() / 60;
    format!("{sign}{:02}:{:02}", m / 60, m % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones() {
        assert!(parse("Europe/Madrid").is_some());
        assert!(parse("Mars/Olympus").is_none());
        assert_eq!(clean(" America/New_York "), Some("America/New_York".into()));
        // 2026-12-10 23:30 UTC: already the 11th in Madrid (UTC+1), still the 10th in New York.
        let ts = 1_796_945_400;
        assert_eq!(format_local(ts, Some("UTC"), "%Y-%m-%d %H:%M"), "2026-12-10 23:30");
        assert_eq!(local_date(ts, Some("Europe/Madrid")).to_string(), "2026-12-11");
        assert_eq!(local_hour(ts, Some("Europe/Madrid")), 0);
        assert_eq!(local_date(ts, Some("America/New_York")).to_string(), "2026-12-10");
        assert_eq!(day_start(ts, Some("Europe/Madrid")), 1_796_943_600);
        assert_eq!(offset_label(ts, Some("Asia/Kolkata")), "+05:30");
        assert_eq!(offset_label(ts, Some("America/New_York")), "-05:00");
    }
}
