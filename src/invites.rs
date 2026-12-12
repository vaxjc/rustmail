//! Calendar emails: invitations, updates and cancellations, each with its iCalendar so any calendar
//! (RustMail, Outlook, Apple, Thunderbird…) recognizes the event, and a personal link to answer.
//!
//! One email per guest, because each carries its own answer link. They aren't kept in the
//! organizer's Sent folder (like invitations from any calendar): the event is the record.

use crate::{
    calendar::Event,
    directory::{Directory, RcptCheck},
    ics::{self, IcsEvent, Method},
    ingest::Ingestor,
    queue::Queue,
    send::{OUTBOUND_JOB, OutboundJob},
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    util,
};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Invite,
    Update,
    Cancel,
}

/// Who organizes: the event's owner (or the owner of a booking page).
pub struct Organizer<'a> {
    pub name: &'a str,
    pub email: &'a str,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// "Tue 16 Dec 2026, 10:00–10:30 (Europe/Madrid)", in the event's own zone (the guest's calendar
/// shows it in their own time).
pub fn when(ev: &Event) -> String {
    let tz = ev.tz();
    let f = |t: i64, fmt: &str| {
        chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&tz).format(fmt).to_string()).unwrap_or_default()
    };
    if ev.all_day {
        return f(ev.start_at, "%a %d %b %Y");
    }
    let zone = if tz == chrono_tz::UTC { "UTC".to_string() } else { format!("({})", tz.name()) };
    format!("{}–{} {zone}", f(ev.start_at, "%a %d %b %Y, %H:%M"), f(ev.end_at, "%H:%M"))
}

pub fn ics_event<'a>(
    ev: &'a Event,
    uid: &'a str,
    sequence: i32,
    url: Option<&'a str>,
    org: &'a Organizer,
    attendees: &'a [(String, String)],
) -> IcsEvent<'a> {
    let is_override = ev.series_id.as_deref().is_some_and(|s| s != ev.id);
    IcsEvent {
        uid,
        sequence,
        title: &ev.title,
        description: ev.description.as_deref(),
        location: ev.location.as_deref(),
        url,
        start: ev.start_at,
        end: ev.end_at,
        all_day: ev.all_day,
        tzid: &ev.timezone,
        organizer_name: org.name,
        organizer_email: org.email,
        attendees,
        rrule: if is_override { None } else { ev.rrule.as_deref() },
        exdates: if is_override { &[] } else { &ev.exdates },
        recurrence_id: if is_override { ev.recurrence_id } else { None },
    }
}

/// The iCalendar of the event as the guests see it: a series carries its rule, the removed
/// occurrences and each changed occurrence (same `UID`, with `RECURRENCE-ID`).
pub fn ics_for(ev: &Event, overrides: &[Event], org: &Organizer, method: Method, base_url: &str) -> String {
    let domain = util::domain_of(org.email).unwrap_or_else(|| "rustmail".into());
    let uid = format!("{}@{domain}", ev.key());
    let url = ev.meet_code.as_ref().map(|c| format!("{base_url}/meet/{c}"));
    let attendees: Vec<(String, String)> = ev.attendees.iter().map(|a| (a.email.clone(), a.status.clone())).collect();
    let urls: Vec<Option<String>> = overrides.iter().map(|o| o.meet_code.as_ref().map(|c| format!("{base_url}/meet/{c}"))).collect();
    let mut all = vec![ics_event(ev, &uid, ev.sequence, url.as_deref(), org, &attendees)];
    if method != Method::Cancel {
        for (o, u) in overrides.iter().zip(&urls) {
            all.push(ics_event(o, &uid, ev.sequence, u.as_deref(), org, &attendees));
        }
    }
    ics::calendar_of(Some(method), &all, None, util::now())
}

/// The email for one guest. `answer` is their personal answer link.
#[allow(clippy::too_many_arguments)]
pub fn build(
    ev: &Event,
    overrides: &[Event],
    org: &Organizer,
    rcpt: &str,
    kind: Kind,
    answer: Option<&str>,
    note: Option<&str>,
    base_url: &str,
) -> anyhow::Result<Vec<u8>> {
    let method = if kind == Kind::Cancel { Method::Cancel } else { Method::Request };
    let ics = ics_for(ev, overrides, org, method, base_url);
    let mut when = when(ev);
    if let Some(r) = ev.rrule.as_deref().map(crate::calendar::describe_rule).filter(|r| !r.is_empty()) {
        when = format!("{when} · {r}");
    }
    let (subject, lead) = match kind {
        Kind::Invite => (format!("Invitation: {} — {when}", ev.title), format!("{} invited you to an event.", org.name)),
        Kind::Update => (format!("Updated: {} — {when}", ev.title), format!("{} changed this event.", org.name)),
        Kind::Cancel => (format!("Cancelled: {} — {when}", ev.title), format!("{} cancelled this event.", org.name)),
    };
    let meet = ev.meet_code.as_ref().map(|c| format!("{base_url}/meet/{c}"));
    let mut text = format!("{lead}\n\n{}\nWhen: {when}\n", ev.title);
    let mut html = format!(
        "<div style=\"font-family:system-ui,sans-serif;font-size:15px;color:#1f2030\"><p>{}</p><h2 style=\"font-size:20px;margin:16px 0 8px\">{}</h2>\
         <p style=\"margin:4px 0\"><strong>When:</strong> {}</p>",
        esc(&lead),
        esc(&ev.title),
        esc(&when)
    );
    if let Some(l) = ev.location.as_deref().filter(|l| !l.trim().is_empty()) {
        text.push_str(&format!("Where: {l}\n"));
        html.push_str(&format!("<p style=\"margin:4px 0\"><strong>Where:</strong> {}</p>", esc(l)));
    }
    if let (Some(m), false) = (&meet, kind == Kind::Cancel) {
        text.push_str(&format!("Video call: {m}\n"));
        html.push_str(&format!("<p style=\"margin:4px 0\"><strong>Video call:</strong> <a href=\"{0}\">{0}</a></p>", esc(m)));
    }
    if let Some(d) = ev.description.as_deref().filter(|d| !d.trim().is_empty()) {
        text.push_str(&format!("\n{d}\n"));
        html.push_str(&format!("<p style=\"white-space:pre-wrap;margin:16px 0\">{}</p>", esc(d)));
    }
    if let (Some(a), false) = (answer, kind == Kind::Cancel) {
        text.push_str(&format!("\nWill you attend? Answer here: {a}\n"));
        html.push_str(&format!(
            "<p style=\"margin:20px 0 8px\">Will you attend?</p><p>\
             <a href=\"{0}?r=accepted\" style=\"display:inline-block;padding:8px 16px;margin-right:8px;border-radius:999px;background:#c2410c;color:#fff;text-decoration:none\">Yes</a>\
             <a href=\"{0}?r=tentative\" style=\"display:inline-block;padding:8px 16px;margin-right:8px;border-radius:999px;border:1px solid #c9cad6;color:#1f2030;text-decoration:none\">Maybe</a>\
             <a href=\"{0}?r=declined\" style=\"display:inline-block;padding:8px 16px;border-radius:999px;border:1px solid #c9cad6;color:#1f2030;text-decoration:none\">No</a></p>",
            esc(a)
        ));
    }
    if let Some(n) = note {
        text.push_str(&format!("\n{n}\n"));
        html.push_str(&format!("<p style=\"margin:16px 0\">{}</p>", linkify(n)));
    }
    text.push_str(&format!("\nOrganizer: {} <{}>\n", org.name, org.email));
    html.push_str(&format!(
        "<p style=\"color:#6b6e85;font-size:13px;margin-top:24px\">Organizer: {} &lt;{}&gt;</p></div>",
        esc(org.name),
        esc(org.email)
    ));

    let domain = util::domain_of(org.email).unwrap_or_else(|| "localhost".into());
    let ct = |t: &str| ContentType::parse(t).unwrap_or(ContentType::TEXT_PLAIN);
    let cal = SinglePart::builder().header(ct(&format!("text/calendar; charset=UTF-8; method={}", method.as_str()))).body(ics.clone());
    let alt = MultiPart::alternative().singlepart(SinglePart::plain(text)).singlepart(SinglePart::html(html)).singlepart(cal);
    let file = Attachment::new(if kind == Kind::Cancel { "cancel.ics".into() } else { "invite.ics".into() })
        .body(ics.into_bytes(), ct(&format!("application/ics; method={}", method.as_str())));
    let msg = lettre::Message::builder()
        .from(Mailbox::new(Some(util::header_safe(org.name)).filter(|n| !n.trim().is_empty()), org.email.parse()?))
        .to(rcpt.parse()?)
        .subject(util::header_safe(&subject))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)))
        .multipart(MultiPart::mixed().multipart(alt).singlepart(file))?;
    Ok(msg.formatted())
}

/// Escapes a note and turns its `http(s)://` links into anchors.
fn linkify(s: &str) -> String {
    s.split(' ')
        .map(|w| if w.starts_with("https://") || w.starts_with("http://") { format!("<a href=\"{0}\">{0}</a>", esc(w)) } else { esc(w) })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sends `kind` to each of `to` (organization mailboxes are delivered locally, the rest go out).
/// Failures are logged: they never undo the change to the event.
pub async fn send(ing: &Ingestor, queue: &Queue, ev: &Event, org: &Organizer<'_>, to: &[String], kind: Kind, base_url: &str) {
    for rcpt in to {
        if rcpt.eq_ignore_ascii_case(org.email) {
            continue;
        }
        if let Err(e) = send_one(ing, queue, ev, org, rcpt, kind, None, base_url).await {
            tracing::warn!(error = %e, event = ev.id, "couldn't send a calendar email");
        }
    }
}

/// One email; `note` is added at the end (e.g. the link to manage a booking).
#[allow(clippy::too_many_arguments)]
pub async fn send_one(
    ing: &Ingestor,
    queue: &Queue,
    ev: &Event,
    org: &Organizer<'_>,
    rcpt: &str,
    kind: Kind,
    note: Option<&str>,
    base_url: &str,
) -> anyhow::Result<()> {
    let token: Option<String> = sqlx::query_scalar("SELECT token FROM event_attendees WHERE event_id = $1 AND email = $2")
        .bind(ev.key())
        .bind(rcpt)
        .fetch_optional(&ing.db)
        .await?
        .flatten();
    // Whoever booked doesn't need to answer: they chose the time.
    let answer = if ev.booking_id.is_some() { None } else { token.map(|t| format!("{base_url}/rsvp/{t}")) };
    // A series goes with its changed occurrences, as its organizer sees them.
    let overrides = match (&ev.rrule, kind) {
        (Some(_), Kind::Invite | Kind::Update) => match crate::calendars::user_by_id(&ing.db, &ev.owner_id).await? {
            Some(owner) => crate::calendar::overrides(&ing.db, &owner, ev.key()).await?,
            None => vec![],
        },
        _ => vec![],
    };
    let raw = build(ev, &overrides, org, rcpt, kind, answer.as_deref(), note, base_url)?;
    deliver(ing, queue, org.email, rcpt, raw).await
}

/// Delivers a ready MIME to one recipient without keeping a copy in Sent.
pub async fn deliver(ing: &Ingestor, queue: &Queue, from: &str, rcpt: &str, raw: Vec<u8>) -> anyhow::Result<()> {
    let key = ing.blobs.put(&raw).await?;
    match Directory::new(ing.db.clone()).check_recipient(rcpt).await? {
        RcptCheck::Accept(mailboxes) => {
            let recipients = mailboxes.into_iter().map(|mailbox_id| InboundRecipient { address: rcpt.to_string(), mailbox_id }).collect();
            let job = InboundJob {
                blob_key: key,
                size: raw.len(),
                remote_ip: "127.0.0.1".into(),
                helo: util::domain_of(from).unwrap_or_else(|| "localhost".into()),
                envelope_from: from.to_string(),
                recipients,
                received_at: util::now(),
                trusted: true,
            };
            queue.enqueue(INBOUND_JOB, &job).await?;
        }
        RcptCheck::UnknownUser => anyhow::bail!("{rcpt} doesn't exist in the organization"),
        RcptCheck::RelayDenied => {
            queue.enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: key, from: from.to_string(), recipients: vec![rcpt.to_string()] }).await?;
        }
    }
    Ok(())
}
