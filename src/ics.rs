//! iCalendar (RFC 5545 / iTIP RFC 5546): the invitations, updates and cancellations sent to guests, so
//! any calendar recognizes them as events, and reading the replies (`METHOD:REPLY`) their calendars send.

use crate::recur;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

/// What an iTIP message does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// New invitation or a change to it (with a higher `SEQUENCE`).
    Request,
    /// The event was cancelled.
    Cancel,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Request => "REQUEST",
            Method::Cancel => "CANCEL",
        }
    }
}

/// A guest's answer, as stored in `event_attendees.status`.
pub fn partstat(status: &str) -> &'static str {
    match status {
        "accepted" => "ACCEPTED",
        "declined" => "DECLINED",
        "tentative" => "TENTATIVE",
        _ => "NEEDS-ACTION",
    }
}

/// The opposite of [`partstat`]; `None` for values a reply can't carry.
pub fn status_of(partstat: &str) -> Option<&'static str> {
    match partstat.to_ascii_uppercase().as_str() {
        "ACCEPTED" => Some("accepted"),
        "DECLINED" => Some("declined"),
        "TENTATIVE" => Some("tentative"),
        _ => None,
    }
}

pub struct IcsEvent<'a> {
    /// Unique and stable: `<event id>@<domain>`.
    pub uid: &'a str,
    pub sequence: i32,
    pub title: &'a str,
    pub description: Option<&'a str>,
    pub location: Option<&'a str>,
    /// Link to the video call, if any.
    pub url: Option<&'a str>,
    /// Epoch seconds.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// IANA time zone of the event (`UTC` writes times in UTC).
    pub tzid: &'a str,
    pub organizer_name: &'a str,
    pub organizer_email: &'a str,
    /// `(email, status)`.
    pub attendees: &'a [(String, String)],
    /// Recurrence rule (`FREQ=WEEKLY;BYDAY=MO`), if it repeats.
    pub rrule: Option<&'a str>,
    /// Occurrences removed from the series (their original start).
    pub exdates: &'a [i64],
    /// For a changed occurrence of a series: the start it replaces (`RECURRENCE-ID`).
    pub recurrence_id: Option<i64>,
}

/// Escapes a TEXT value (RFC 5545 §3.3.11).
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// A parameter value: quoted, without the characters it can't hold.
fn param(s: &str) -> String {
    let clean: String = s.chars().filter(|c| !c.is_control() && *c != '"').collect();
    format!("\"{clean}\"")
}

/// Folds a content line at 75 octets without splitting a UTF-8 character (§3.1).
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

fn utc(ts: i64) -> String {
    recur::fmt_utc(ts)
}

/// Only safe characters in an email that goes in a `mailto:`.
fn mailto(email: &str) -> String {
    let clean: String = email.chars().filter(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, ';' | ':' | ',' | '"')).collect();
    format!("mailto:{clean}")
}

/// The zone of an event: `None` for UTC (times written with `Z`).
fn zone(tzid: &str) -> Option<Tz> {
    tzid.parse::<Tz>().ok().filter(|tz| !matches!(tz.name(), "UTC" | "Etc/UTC" | "Etc/GMT" | "GMT" | "Zulu" | "Etc/Zulu" | "Universal"))
}

/// A date or date-time property (`DTSTART`, `DTEND`, `EXDATE`, `RECURRENCE-ID`) with its values.
fn when_prop(name: &str, values: &[i64], tz: Option<Tz>, all_day: bool) -> String {
    if all_day {
        let v: Vec<String> =
            values.iter().map(|t| recur::local_date(tz.unwrap_or(chrono_tz::UTC), *t).format("%Y%m%d").to_string()).collect();
        return format!("{name};VALUE=DATE:{}", v.join(","));
    }
    match tz {
        Some(tz) => {
            let v: Vec<String> = values.iter().map(|t| recur::local(tz, *t).format("%Y%m%dT%H%M%S").to_string()).collect();
            format!("{name};TZID={}:{}", tz.name(), v.join(","))
        }
        None => format!("{name}:{}", values.iter().map(|t| utc(*t)).collect::<Vec<_>>().join(",")),
    }
}

/// The lines of one `VEVENT`.
fn vevent(method: Option<Method>, ev: &IcsEvent, now: i64, lines: &mut Vec<String>) {
    let tz = zone(ev.tzid);
    lines.push("BEGIN:VEVENT".into());
    lines.push(format!("UID:{}", text(ev.uid)));
    lines.push(format!("SEQUENCE:{}", ev.sequence.max(0)));
    lines.push(format!("DTSTAMP:{}", utc(now)));
    if let Some(r) = ev.recurrence_id {
        lines.push(when_prop("RECURRENCE-ID", &[r], tz, ev.all_day));
    }
    lines.push(when_prop("DTSTART", &[ev.start], tz, ev.all_day));
    lines.push(when_prop("DTEND", &[if ev.all_day { ev.end.max(ev.start + 86_400) } else { ev.end }], tz, ev.all_day));
    if let Some(r) = ev.rrule.filter(|r| !r.is_empty()) {
        let clean: String = r.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '=' | ';' | ',' | '-' | '+')).collect();
        lines.push(format!("RRULE:{clean}"));
        if !ev.exdates.is_empty() {
            lines.push(when_prop("EXDATE", ev.exdates, tz, ev.all_day));
        }
    }
    lines.push(format!("SUMMARY:{}", text(ev.title)));
    let mut description = ev.description.unwrap_or("").to_string();
    if let Some(u) = ev.url {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(u);
    }
    if !description.is_empty() {
        lines.push(format!("DESCRIPTION:{}", text(&description)));
    }
    match (ev.location.filter(|l| !l.trim().is_empty()), ev.url) {
        (Some(l), _) => lines.push(format!("LOCATION:{}", text(l))),
        (None, Some(u)) => lines.push(format!("LOCATION:{}", text(u))),
        _ => {}
    }
    if let Some(u) = ev.url {
        lines.push(format!("URL:{}", text(u)));
    }
    if !ev.organizer_email.is_empty() {
        lines.push(format!("ORGANIZER;CN={}:{}", param(ev.organizer_name), mailto(ev.organizer_email)));
    }
    for (email, status) in ev.attendees {
        lines.push(format!("ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT={};RSVP=TRUE:{}", partstat(status), mailto(email)));
    }
    lines.push(format!("STATUS:{}", if method == Some(Method::Cancel) { "CANCELLED" } else { "CONFIRMED" }));
    lines.push("TRANSP:OPAQUE".into());
    lines.push("END:VEVENT".into());
}

/// The `VCALENDAR` of an invitation (`REQUEST`) or cancellation (`CANCEL`) of one event.
pub fn calendar(method: Method, ev: &IcsEvent, now: i64) -> String {
    calendar_of(Some(method), std::slice::from_ref(ev), None, now)
}

/// A `VCALENDAR` with several events: a series and its changed occurrences (same `UID`), or a whole
/// feed (`method` `None`: published, not an invitation). Each time zone used gets its `VTIMEZONE`.
pub fn calendar_of(method: Option<Method>, evs: &[IcsEvent], name: Option<&str>, now: i64) -> String {
    let mut lines: Vec<String> =
        vec!["BEGIN:VCALENDAR".into(), "PRODID:-//RustMail//Calendar//EN".into(), "VERSION:2.0".into(), "CALSCALE:GREGORIAN".into()];
    lines.push(format!("METHOD:{}", method.map(Method::as_str).unwrap_or("PUBLISH")));
    if let Some(n) = name {
        lines.push(format!("X-WR-CALNAME:{}", text(n)));
    }
    // One VTIMEZONE per zone, with the rules of the year of its earliest event.
    let mut zones: Vec<(Tz, i64)> = Vec::new();
    for e in evs.iter().filter(|e| !e.all_day) {
        if let Some(tz) = zone(e.tzid) {
            match zones.iter_mut().find(|(z, _)| *z == tz) {
                Some((_, first)) => *first = (*first).min(e.start),
                None => zones.push((tz, e.start)),
            }
        }
    }
    for (tz, first) in zones {
        lines.extend(vtimezone(tz, recur::local(tz, first).year()));
    }
    for e in evs {
        vevent(method, e, now, &mut lines);
    }
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in lines {
        fold(&l, &mut out);
    }
    out
}

// ---------- VTIMEZONE ----------

fn offset_at(tz: Tz, t: i64) -> i32 {
    use chrono::Offset;
    tz.offset_from_utc_datetime(&DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default().naive_utc()).fix().local_minus_utc()
}

/// Offset changes of `tz` during `year`: `(instant, offset before, offset after)`.
fn transitions(tz: Tz, year: i32) -> Vec<(i64, i32, i32)> {
    let (Some(a), Some(b)) = (Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).single(), Utc.with_ymd_and_hms(year + 1, 1, 1, 0, 0, 0).single())
    else {
        return vec![];
    };
    let (mut t, end) = (a.timestamp(), b.timestamp());
    let mut cur = offset_at(tz, t);
    let mut out = Vec::new();
    while t < end {
        let n = (t + 86_400).min(end);
        let o = offset_at(tz, n);
        if o != cur {
            let (mut lo, mut hi) = (t, n);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if offset_at(tz, mid) == cur { lo = mid } else { hi = mid }
            }
            let after = offset_at(tz, hi);
            out.push((hi, cur, after));
            cur = after;
        }
        t = n;
    }
    out
}

fn fmt_offset(secs: i32) -> String {
    let sign = if secs < 0 { '-' } else { '+' };
    let a = secs.unsigned_abs();
    let (h, m, s) = (a / 3600, a % 3600 / 60, a % 60);
    if s == 0 { format!("{sign}{h:02}{m:02}") } else { format!("{sign}{h:02}{m:02}{s:02}") }
}

/// `(month, ordinal, weekday)` of a date: 2 = second, -1 = last.
fn yearly_position(d: NaiveDate) -> (u32, i8, chrono::Weekday) {
    let ord = if d.day() + 7 > recur::days_in_month(d.year(), d.month()) { -1 } else { ((d.day() - 1) / 7 + 1) as i8 };
    (d.month(), ord, d.weekday())
}

/// The date with that position in `year`.
fn date_at(year: i32, (m, ord, wd): (u32, i8, chrono::Weekday)) -> Option<NaiveDate> {
    recur::weekday_days(year, m, ord, wd).first().and_then(|d| NaiveDate::from_ymd_opt(year, m, *d))
}

fn day_code(w: chrono::Weekday) -> &'static str {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][w.num_days_from_monday() as usize]
}

/// A `VTIMEZONE` for `tz` (RFC 5545 §3.6.5), so other calendars place local times (and repeats) right
/// even if they don't know the zone's name. When the zone changes on "the n-th weekday of a month" at
/// the same time every year (most do), each observance carries a yearly `RRULE`; otherwise each change
/// from the year before to ten years after is listed.
pub fn vtimezone(tz: Tz, year: i32) -> Vec<String> {
    let mut out = vec!["BEGIN:VTIMEZONE".to_string(), format!("TZID:{}", tz.name())];
    let trs = transitions(tz, year);
    let observance = |kind: &str, local: NaiveDateTime, from: i32, to: i32, rule: Option<String>| -> Vec<String> {
        let mut v = vec![
            format!("BEGIN:{kind}"),
            format!("DTSTART:{}", local.format("%Y%m%dT%H%M%S")),
            format!("TZOFFSETFROM:{}", fmt_offset(from)),
            format!("TZOFFSETTO:{}", fmt_offset(to)),
        ];
        if let Some(r) = rule {
            v.push(format!("RRULE:{r}"));
        }
        v.push(format!("END:{kind}"));
        v
    };
    // Wall-clock time just before the change.
    let local_before = |t: i64, from: i32| DateTime::<Utc>::from_timestamp(t + i64::from(from), 0).unwrap_or_default().naive_utc();
    if trs.is_empty() {
        let mid = Utc.with_ymd_and_hms(year, 6, 1, 0, 0, 0).single().map(|d| d.timestamp()).unwrap_or(0);
        let off = offset_at(tz, mid);
        let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default().and_time(NaiveTime::MIN);
        out.extend(observance("STANDARD", epoch, off, off, None));
    } else {
        let yearly = trs.len() == 2
            && trs.iter().all(|&(t, from, to)| {
                let l = local_before(t, from);
                let pos = yearly_position(l.date());
                (1..=3).all(|k| {
                    transitions(tz, year + k).iter().any(|&(t2, f2, to2)| {
                        f2 == from && to2 == to && date_at(year + k, pos).map(|d| d.and_time(l.time())) == Some(local_before(t2, f2))
                    })
                })
            });
        let max_to = trs.iter().map(|t| t.2).max().unwrap_or(0);
        if yearly {
            for &(t, from, to) in &trs {
                let l = local_before(t, from);
                let pos = yearly_position(l.date());
                let start = date_at(1970, pos).unwrap_or_default().and_time(l.time());
                let rule = format!("FREQ=YEARLY;BYMONTH={};BYDAY={}{}", pos.0, pos.1, day_code(pos.2));
                out.extend(observance(if to == max_to { "DAYLIGHT" } else { "STANDARD" }, start, from, to, Some(rule)));
            }
        } else {
            for y in year - 1..=year + 10 {
                for (t, from, to) in transitions(tz, y) {
                    out.extend(observance(if to > from { "DAYLIGHT" } else { "STANDARD" }, local_before(t, from), from, to, None));
                }
            }
        }
    }
    out.push("END:VTIMEZONE".into());
    out
}

/// A reply read from a guest's calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub uid: String,
    pub attendee: String,
    /// `accepted`, `declined` or `tentative`.
    pub status: String,
}

/// Unfolds the lines of an iCalendar text.
fn unfold(ics: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in ics.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t'))
            && let Some(last) = out.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        out.push(line.to_string());
    }
    out
}

/// A content line: name, parameters and value.
type Line = (String, Vec<(String, String)>, String);

/// Splits `NAME;P1=a;P2="b":value` into name, parameters and value.
fn split(line: &str) -> Option<Line> {
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string()))
        .collect();
    Some((name, params, value.to_string()))
}

/// Reads a `METHOD:REPLY`: the event, who answers and what. `None` if it isn't one.
pub fn parse_reply(ics: &str) -> Option<Reply> {
    let lines = unfold(ics);
    let mut method = None;
    let mut uid = None;
    let mut attendee = None;
    let mut in_event = false;
    for l in &lines {
        let Some((name, params, value)) = split(l) else { continue };
        match name.as_str() {
            "METHOD" => method = Some(value.trim().to_ascii_uppercase()),
            "BEGIN" if value.eq_ignore_ascii_case("VEVENT") => in_event = true,
            "END" if value.eq_ignore_ascii_case("VEVENT") => in_event = false,
            "UID" if in_event => uid = Some(value.trim().to_string()),
            "ATTENDEE" if in_event && attendee.is_none() => {
                let ps = params.iter().find(|(k, _)| k == "PARTSTAT").map(|(_, v)| v.as_str()).unwrap_or("");
                let email = value.trim();
                let email = email.strip_prefix("mailto:").or_else(|| email.strip_prefix("MAILTO:")).unwrap_or(email);
                if let Some(st) = status_of(ps) {
                    attendee = Some((email.trim().to_lowercase(), st.to_string()));
                }
            }
            _ => {}
        }
    }
    if method.as_deref() != Some("REPLY") {
        return None;
    }
    let (attendee, status) = attendee?;
    Some(Reply { uid: uid?, attendee, status })
}

// ---------- Reading calendars (import and subscriptions) ----------

/// An event read from an iCalendar file.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub uid: String,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// IANA zone the times are written in (`UTC` for times in UTC).
    pub timezone: String,
    /// The rule as written (checked later).
    pub rrule: Option<String>,
    pub exdates: Vec<i64>,
    /// Set for a changed occurrence of a series.
    pub recurrence_id: Option<i64>,
    pub cancelled: bool,
}

/// Undoes TEXT escaping.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Windows zone names some calendars write in `TZID`, for the most common ones.
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("UTC", "UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("India Standard Time", "Asia/Kolkata"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Eastern Standard Time", "America/New_York"),
    ("Central Standard Time", "America/Chicago"),
    ("Mountain Standard Time", "America/Denver"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Pacific SA Standard Time", "America/Santiago"),
    ("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
];

/// The IANA zone a `TZID` names: the name itself, a path that ends in one
/// (`/mozilla.org/20050126_1/Europe/Madrid`) or a common Windows name.
pub fn zone_named(tzid: &str) -> Option<Tz> {
    let t = tzid.trim().trim_matches('"');
    if let Ok(tz) = t.parse::<Tz>() {
        return Some(tz);
    }
    if let Some((_, iana)) = WINDOWS_ZONES.iter().find(|(w, _)| w.eq_ignore_ascii_case(t)) {
        return iana.parse().ok();
    }
    let parts: Vec<&str> = t.split('/').filter(|p| !p.is_empty()).collect();
    (1..=3.min(parts.len())).rev().find_map(|n| parts[parts.len() - n..].join("/").parse::<Tz>().ok())
}

/// A `DATE` or `DATE-TIME` value: the instant, whether it's a date and the zone it's written in.
fn parse_when(value: &str, params: &[(String, String)], default_tz: Tz) -> Option<(i64, bool, Tz)> {
    let v = value.trim();
    let tz = params.iter().find(|(k, _)| k == "TZID").and_then(|(_, z)| zone_named(z)).unwrap_or(default_tz);
    let is_date = params.iter().any(|(k, v)| k == "VALUE" && v.eq_ignore_ascii_case("DATE")) || v.len() == 8;
    if is_date {
        let d = NaiveDate::parse_from_str(&v[..8.min(v.len())], "%Y%m%d").ok()?;
        return Some((recur::resolve(tz, d.and_time(NaiveTime::MIN)), true, tz));
    }
    if let Some(z) = v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) {
        let d = NaiveDateTime::parse_from_str(z, "%Y%m%dT%H%M%S").ok()?;
        return Some((d.and_utc().timestamp(), false, chrono_tz::UTC));
    }
    let d = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    Some((recur::resolve(tz, d), false, tz))
}

/// `DURATION` (`P1D`, `PT1H30M`, `P2W`, `-PT15M`) in seconds.
pub fn parse_duration(v: &str) -> Option<i64> {
    let v = v.trim();
    let (sign, v) = match v.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, v.strip_prefix('+').unwrap_or(v)),
    };
    let v = v.strip_prefix('P').or_else(|| v.strip_prefix('p'))?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut seen = false;
    for c in v.chars() {
        match c.to_ascii_uppercase() {
            '0'..='9' => num.push(c),
            'T' => {}
            u @ ('W' | 'D' | 'H' | 'M' | 'S') => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                seen = true;
                total += n * match u {
                    'W' => 604_800,
                    'D' => 86_400,
                    'H' => 3600,
                    'M' => 60,
                    _ => 1,
                };
            }
            _ => return None,
        }
    }
    (seen && num.is_empty()).then_some(sign * total)
}

/// The events (`VEVENT`) of an iCalendar text. Times without a zone are read in `default_tz`.
/// Alarms and other nested components are skipped; events without `UID` or `DTSTART` too.
pub fn parse_events(ics: &str, default_tz: Tz) -> Vec<Parsed> {
    let mut out = Vec::new();
    let mut depth_skip = 0usize;
    let mut cur: Option<Vec<Line>> = None;
    for l in unfold(ics) {
        let Some((name, params, value)) = split(&l) else { continue };
        match (name.as_str(), &mut cur) {
            ("BEGIN", None) if value.trim().eq_ignore_ascii_case("VEVENT") => cur = Some(Vec::new()),
            ("BEGIN", Some(_)) => depth_skip += 1,
            ("END", Some(_)) if depth_skip > 0 => depth_skip -= 1,
            ("END", Some(props)) if value.trim().eq_ignore_ascii_case("VEVENT") => {
                if let Some(p) = event_of(props, default_tz) {
                    out.push(p);
                }
                cur = None;
            }
            (_, Some(props)) if depth_skip == 0 => props.push((name, params, value)),
            _ => {}
        }
    }
    out
}

fn event_of(props: &[Line], default_tz: Tz) -> Option<Parsed> {
    let get = |n: &str| props.iter().find(|(k, _, _)| k == n);
    let uid = get("UID").map(|(_, _, v)| unescape(v.trim()))?.chars().take(500).collect::<String>();
    if uid.is_empty() {
        return None;
    }
    let (_, sp, sv) = get("DTSTART")?;
    let (start, all_day, tz) = parse_when(sv, sp, default_tz)?;
    let end = match (get("DTEND"), get("DURATION")) {
        (Some((_, ep, ev)), _) => parse_when(ev, ep, default_tz).map(|e| e.0),
        (None, Some((_, _, d))) => parse_duration(d).map(|d| start + d),
        _ => None,
    }
    .filter(|e| *e > start)
    .unwrap_or(if all_day { start + 86_400 } else { start });
    let text_of = |n: &str| get(n).map(|(_, _, v)| unescape(v)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut exdates = Vec::new();
    for (_, p, v) in props.iter().filter(|(k, _, _)| k == "EXDATE") {
        for x in v.split(',') {
            if let Some((t, _, _)) = parse_when(x, p, tz) {
                exdates.push(t);
            }
        }
    }
    Some(Parsed {
        uid,
        title: text_of("SUMMARY").unwrap_or_default(),
        description: text_of("DESCRIPTION"),
        location: text_of("LOCATION"),
        start,
        end,
        all_day,
        timezone: tz.name().to_string(),
        rrule: get("RRULE").map(|(_, _, v)| v.trim().to_string()),
        exdates,
        recurrence_id: get("RECURRENCE-ID").and_then(|(_, p, v)| parse_when(v, p, tz)).map(|r| r.0),
        cancelled: get("STATUS").is_some_and(|(_, _, v)| v.trim().eq_ignore_ascii_case("CANCELLED")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev<'a>(att: &'a [(String, String)]) -> IcsEvent<'a> {
        IcsEvent {
            uid: "evt_1@rustmail.test",
            sequence: 2,
            title: "Plan, Q1; review",
            description: Some("Line one\nLine two"),
            location: None,
            url: Some("https://rustmail.test/meet/abc-defg-hij"),
            start: 1_765_000_000,
            end: 1_765_003_600,
            all_day: false,
            tzid: "UTC",
            organizer_name: "Ana \"the boss\"",
            organizer_email: "ana@rustmail.test",
            attendees: att,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO\r\nX:evil"),
            exdates: &[],
            recurrence_id: None,
        }
    }

    #[test]
    fn builds_a_valid_request() {
        let att =
            vec![("luis@example.com".to_string(), "accepted".to_string()), ("eva@example.com".to_string(), "needs_action".to_string())];
        let ics = calendar(Method::Request, &ev(&att), 1_765_000_000);
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("METHOD:REQUEST\r\n"));
        assert!(ics.contains("SEQUENCE:2\r\n"));
        assert!(ics.contains("DTSTART:20251206T054640Z\r\n"));
        assert!(ics.contains("SUMMARY:Plan\\, Q1\\; review\r\n"));
        assert!(ics.contains("ORGANIZER;CN=\"Ana the boss\":mailto:ana@rustmail.test"));
        // Long lines come folded (CRLF + space): compared unfolded.
        let flat = ics.replace("\r\n ", "");
        assert!(flat.contains("PARTSTAT=ACCEPTED;RSVP=TRUE:mailto:luis@example.com"));
        assert!(flat.contains("PARTSTAT=NEEDS-ACTION"));
        // A rule can't add lines.
        assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MOXevil\r\n"));
        assert!(!ics.contains("\r\nX:evil"));
        for l in ics.split("\r\n") {
            assert!(l.len() <= 75, "{l}");
        }
        let c = calendar(Method::Cancel, &ev(&att), 1_765_000_000);
        assert!(c.contains("METHOD:CANCEL\r\n") && c.contains("STATUS:CANCELLED\r\n"));
    }

    #[test]
    fn folds_without_splitting_characters() {
        let mut out = String::new();
        fold(&format!("SUMMARY:{}", "ñ".repeat(60)), &mut out);
        assert!(out.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(unfold(&out).concat(), format!("SUMMARY:{}", "ñ".repeat(60)));
    }

    #[test]
    fn reads_replies() {
        let reply = "BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\nUID:evt_1@rustmail.test\r\nATTENDEE;PARTSTAT=ACCEPTED;CN=\"Luis: L\"\r\n :MAILTO:Luis@Example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        assert_eq!(
            parse_reply(reply),
            Some(Reply { uid: "evt_1@rustmail.test".into(), attendee: "luis@example.com".into(), status: "accepted".into() })
        );
        assert_eq!(parse_reply(&reply.replace("REPLY", "REQUEST")), None);
        assert_eq!(parse_reply(&reply.replace("ACCEPTED", "DELEGATED")), None);
    }

    fn ts(s: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp()
    }

    #[test]
    fn series_in_a_zone_with_exceptions_and_overrides() {
        let att: Vec<(String, String)> = vec![];
        let mut master = ev(&att);
        master.tzid = "Europe/Madrid";
        master.start = ts("2026-03-16T09:00:00Z");
        master.end = ts("2026-03-16T10:00:00Z");
        master.rrule = Some("FREQ=WEEKLY;BYDAY=MO;COUNT=4");
        let ex = [ts("2026-03-23T09:00:00Z")];
        master.exdates = &ex;
        let mut moved = ev(&att);
        moved.tzid = "Europe/Madrid";
        moved.rrule = None;
        moved.recurrence_id = Some(ts("2026-03-30T08:00:00Z"));
        moved.start = ts("2026-03-31T08:00:00Z");
        moved.end = ts("2026-03-31T09:00:00Z");
        let ics = calendar_of(Some(Method::Request), &[master, moved], None, 0);
        // Local times with the zone, and the zone described once.
        assert!(ics.contains("DTSTART;TZID=Europe/Madrid:20260316T100000\r\n"), "{ics}");
        assert!(ics.contains("EXDATE;TZID=Europe/Madrid:20260323T100000\r\n"));
        assert!(ics.contains("RECURRENCE-ID;TZID=Europe/Madrid:20260330T100000\r\n"));
        assert!(ics.contains("DTSTART;TZID=Europe/Madrid:20260331T100000\r\n"));
        assert_eq!(ics.matches("BEGIN:VTIMEZONE").count(), 1);
        assert!(
            ics.contains("BEGIN:DAYLIGHT\r\nDTSTART:19700329T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\n"),
            "{ics}"
        );
        assert!(
            ics.contains("BEGIN:STANDARD\r\nDTSTART:19701025T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\n")
        );
        // And it reads back the same.
        let back = parse_events(&ics, chrono_tz::UTC);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].start, ts("2026-03-16T09:00:00Z"));
        assert_eq!(back[0].timezone, "Europe/Madrid");
        assert_eq!(back[0].exdates, vec![ts("2026-03-23T09:00:00Z")]);
        assert_eq!(back[0].rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO;COUNT=4"));
        assert_eq!(back[1].recurrence_id, Some(ts("2026-03-30T08:00:00Z")));
        assert_eq!(back[0].description.as_deref(), Some("Line one\nLine two\n\nhttps://rustmail.test/meet/abc-defg-hij"));
    }

    #[test]
    fn zones_without_daylight_saving_and_all_day_dates() {
        let z = vtimezone("Asia/Tokyo".parse().unwrap(), 2026).join("\n");
        assert!(z.contains("BEGIN:STANDARD\nDTSTART:19700101T000000\nTZOFFSETFROM:+0900\nTZOFFSETTO:+0900"), "{z}");
        // Southern hemisphere: daylight time starts in October.
        let z = vtimezone("Australia/Sydney".parse().unwrap(), 2026).join("\n");
        assert!(
            z.contains(
                "BEGIN:DAYLIGHT\nDTSTART:19701004T020000\nTZOFFSETFROM:+1000\nTZOFFSETTO:+1100\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=1SU"
            ),
            "{z}"
        );
        // An all-day event in Madrid is written as the local date, not the UTC one (the day before).
        let att: Vec<(String, String)> = vec![];
        let mut e = ev(&att);
        e.tzid = "Europe/Madrid";
        e.all_day = true;
        e.rrule = None;
        e.start = ts("2026-12-13T23:00:00Z");
        e.end = ts("2026-12-14T23:00:00Z");
        let ics = calendar(Method::Request, &e, 0);
        assert!(ics.contains("DTSTART;VALUE=DATE:20261214\r\nDTEND;VALUE=DATE:20261215\r\n"), "{ics}");
        assert!(!ics.contains("VTIMEZONE"));
    }

    #[test]
    fn reads_events_from_other_calendars() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:W. Europe Standard Time\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:a1\r\nDTSTART;TZID=W. Europe Standard Time:20261214T090000\r\nDURATION:PT1H30M\r\nSUMMARY:Sync\\, weekly\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\nEXDATE;TZID=\"/mozilla.org/20050126_1/Europe/Berlin\":20261221T090000,20261228T090000\r\n\
BEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDESCRIPTION:alarm text\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:a2\r\nDTSTART;VALUE=DATE:20261225\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:a3\r\nDTSTART:20261201T080000\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nSUMMARY:no uid\r\nDTSTART:20261201T080000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let v = parse_events(ics, "America/New_York".parse().unwrap());
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].title, "Sync, weekly");
        assert_eq!(v[0].timezone, "Europe/Berlin");
        assert_eq!(v[0].start, ts("2026-12-14T08:00:00Z"));
        assert_eq!(v[0].end - v[0].start, 5400);
        assert_eq!(v[0].description, None, "the alarm's description isn't the event's");
        assert_eq!(v[0].exdates, vec![ts("2026-12-21T08:00:00Z"), ts("2026-12-28T08:00:00Z")]);
        assert!(v[1].all_day);
        assert_eq!(v[1].end - v[1].start, 86_400);
        // A floating time is read in the default zone.
        assert_eq!(v[2].start, ts("2026-12-01T13:00:00Z"));
        assert!(v[2].cancelled);
        assert_eq!(parse_duration("-PT15M"), Some(-900));
        assert_eq!(parse_duration("P1W2D"), Some(9 * 86_400));
        assert_eq!(parse_duration("PT"), None);
    }
}
