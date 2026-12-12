//! iCalendar (RFC 5545 / iTIP RFC 5546): the invitations, updates and cancellations sent to guests, so
//! any calendar recognizes them as events, and reading the replies (`METHOD:REPLY`) their calendars send.

use chrono::{DateTime, Utc};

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
    pub organizer_name: &'a str,
    pub organizer_email: &'a str,
    /// `(email, status)`.
    pub attendees: &'a [(String, String)],
    /// Recurrence rule (`FREQ=WEEKLY;BYDAY=MO`), if it repeats.
    pub rrule: Option<&'a str>,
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
    DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

fn date(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default().format("%Y%m%d").to_string()
}

/// Only safe characters in an email that goes in a `mailto:`.
fn mailto(email: &str) -> String {
    let clean: String = email.chars().filter(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, ';' | ':' | ',' | '"')).collect();
    format!("mailto:{clean}")
}

/// The `VCALENDAR` of an invitation (`REQUEST`) or cancellation (`CANCEL`).
pub fn calendar(method: Method, ev: &IcsEvent, now: i64) -> String {
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "PRODID:-//RustMail//Calendar//EN".into(),
        "VERSION:2.0".into(),
        "CALSCALE:GREGORIAN".into(),
        format!("METHOD:{}", method.as_str()),
        "BEGIN:VEVENT".into(),
        format!("UID:{}", text(ev.uid)),
        format!("SEQUENCE:{}", ev.sequence.max(0)),
        format!("DTSTAMP:{}", utc(now)),
    ];
    if ev.all_day {
        lines.push(format!("DTSTART;VALUE=DATE:{}", date(ev.start)));
        lines.push(format!("DTEND;VALUE=DATE:{}", date(ev.end.max(ev.start + 86_400))));
    } else {
        lines.push(format!("DTSTART:{}", utc(ev.start)));
        lines.push(format!("DTEND:{}", utc(ev.end)));
    }
    if let Some(r) = ev.rrule.filter(|r| !r.is_empty()) {
        let clean: String = r.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '=' | ';' | ',' | '-')).collect();
        lines.push(format!("RRULE:{clean}"));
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
    lines.push(format!("ORGANIZER;CN={}:{}", param(ev.organizer_name), mailto(ev.organizer_email)));
    for (email, status) in ev.attendees {
        lines.push(format!("ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT={};RSVP=TRUE:{}", partstat(status), mailto(email)));
    }
    lines.push(format!("STATUS:{}", if method == Method::Cancel { "CANCELLED" } else { "CONFIRMED" }));
    lines.push("TRANSP:OPAQUE".into());
    lines.push("END:VEVENT".into());
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in lines {
        fold(&l, &mut out);
    }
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
            organizer_name: "Ana \"the boss\"",
            organizer_email: "ana@rustmail.test",
            attendees: att,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO\r\nX:evil"),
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
}
