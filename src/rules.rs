//! Mailbox rules on receipt: blocked senders, filters, muted and snoozed conversations,
//! auto-forwarding and auto-reply (RFC 3834). Also the sweep that returns snoozed mail to the Inbox
//! and applying a filter to existing mail.
//!
//! Order when a message arrives in a mailbox with a user:
//! 1. Filters (in the user's order; actions add up until one says "stop"). The sender's manual
//!    category ("always put mail from this sender in Promotions") replaces the automatic one.
//! 2. Folder: Inbox → Archive (skip the Inbox) → Trash (delete) → Spam (blocked, unless "never spam").
//! 3. After saving: muted → Archive; snoozed → back to the Inbox; star, labels, "Important".
//! 4. Forwards (filters + auto-forwarding) and auto-reply, except Spam and Trash. If they fail,
//!    the message is already saved: the error is logged and not retried (avoids duplicates).

use crate::{
    auth::AuthVerdict,
    db::Db,
    directory::{Directory, RcptCheck},
    events::Events,
    ingest::{IngestError, Ingestor, ParsedMail, StoreOpts},
    queue::Queue,
    send::{OUTBOUND_JOB, OutboundJob},
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users::User,
    util,
};
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::{collections::BTreeSet, time::Duration};
use tokio::sync::watch;
use tracing::{info, warn};

/// One auto-reply per sender every 4 days.
pub const VACATION_INTERVAL: i64 = 4 * 86400;
/// Maximum forwarding hops for the same message (avoids loops between accounts).
const MAX_FORWARD_HOPS: usize = 3;
pub const FORWARD_HEADER: &str = "X-RustMail-Forwarded-For";
/// The same header with the old name ("Órbita"): still counted to break loops with
/// messages that already went through an earlier version.
pub const LEGACY_FORWARD_HEADER: &str = "X-Orbita-Forwarded-For";
/// When applying a filter to existing mail, at most these messages are checked (the most recent).
const EXISTING_SCAN_LIMIT: i64 = 5000;

// ---------- Criteria and actions ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeOp {
    Larger,
    Smaller,
}

/// What an advanced condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CondField {
    /// Any header, by name (`header`).
    Header,
    /// `Name <address>` of the sender.
    From,
    /// Every To and Cc recipient.
    To,
    Subject,
    /// Text body.
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CondOp {
    Contains,
    NotContains,
    /// The whole value, ignoring case, accents and surrounding spaces.
    Equals,
    /// Regular expression (case-insensitive), see [`compile_regex`].
    Matches,
    NotMatches,
    /// Headers only: the header is present (with any value) or absent.
    Exists,
    NotExists,
}

/// Advanced condition: a field (or any header), an operator and a value. All of a filter's
/// conditions must hold, together with the simple criteria.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub field: CondField,
    /// Header name (only with `field: header`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub header: String,
    pub op: CondOp,
    #[serde(default)]
    pub value: String,
}

/// At most this many advanced conditions per filter.
pub const MAX_CONDITIONS: usize = 20;
/// Longest regular expression accepted (characters).
pub const MAX_REGEX_CHARS: usize = 500;
/// Compiled program and lazy DFA limits: a pathological pattern fails to compile instead of
/// using memory. The `regex` crate always runs in linear time (no backtracking).
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// Compiles a filter's regular expression (case-insensitive) with size limits.
pub fn compile_regex(pattern: &str) -> Result<regex::Regex, String> {
    if pattern.chars().count() > MAX_REGEX_CHARS {
        return Err(format!("The regular expression is too long (maximum {MAX_REGEX_CHARS} characters)"));
    }
    regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_SIZE_LIMIT)
        .nest_limit(64)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => "The regular expression is too complex".to_string(),
            _ => {
                let detail = e.to_string().lines().last().unwrap_or("").trim().to_string();
                format!("Invalid regular expression: {}", util::truncate_chars(&detail, 200))
            }
        })
}

/// Filter criteria. Free text: space-separated terms (all must appear), `"phrase"`,
/// and `OR` between terms for alternatives. In `from` and `to` a comma also means `OR`.
/// `conditions` add any header, exact values and regular expressions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Criteria {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub has_words: String,
    pub not_words: String,
    pub has_attachment: bool,
    pub size_op: Option<SizeOp>,
    /// Bytes.
    pub size_bytes: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

fn valid_header_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 100 && n.bytes().all(|b| b.is_ascii_graphic() && b != b':')
}

impl Criteria {
    /// Trims and validates. Error if no criteria are left.
    pub fn normalized(mut self) -> Result<Self, String> {
        for f in [&mut self.from, &mut self.to, &mut self.subject, &mut self.has_words, &mut self.not_words] {
            *f = util::truncate_chars(f.trim(), 500);
        }
        match (self.size_op, self.size_bytes) {
            (Some(_), Some(b)) if b > 0 => {}
            (Some(_), _) => return Err("Enter a size greater than zero".into()),
            (None, _) => self.size_bytes = None,
        }
        if self.conditions.len() > MAX_CONDITIONS {
            return Err(format!("A filter can have at most {MAX_CONDITIONS} conditions"));
        }
        for c in &mut self.conditions {
            c.header = c.header.trim().to_string();
            if c.field == CondField::Header {
                if !valid_header_name(&c.header) {
                    return Err("Enter a valid header name (letters, digits and dashes, without “:”)".into());
                }
            } else {
                c.header.clear();
                if matches!(c.op, CondOp::Exists | CondOp::NotExists) {
                    return Err("“Exists” and “doesn't exist” only apply to headers".into());
                }
            }
            if matches!(c.op, CondOp::Exists | CondOp::NotExists) {
                c.value.clear();
                continue;
            }
            if !matches!(c.op, CondOp::Matches | CondOp::NotMatches) {
                c.value = c.value.trim().to_string();
            }
            c.value = util::truncate_chars(&c.value, 1000);
            if c.value.is_empty() {
                return Err("Each condition needs a value".into());
            }
            if matches!(c.op, CondOp::Matches | CondOp::NotMatches) {
                compile_regex(&c.value)?;
            }
        }
        let empty = self.from.is_empty()
            && self.to.is_empty()
            && self.subject.is_empty()
            && self.has_words.is_empty()
            && self.not_words.is_empty()
            && !self.has_attachment
            && self.size_op.is_none()
            && self.conditions.is_empty();
        if empty {
            return Err("The filter needs at least one criterion".into());
        }
        Ok(self)
    }

    /// Some condition looks at headers (they aren't stored: existing mail needs the original MIME).
    pub fn needs_headers(&self) -> bool {
        self.conditions.iter().any(|c| c.field == CondField::Header)
    }

    /// The criteria with their regular expressions compiled once (for evaluating many messages).
    pub fn matcher(&self) -> Matcher<'_> {
        let regexes = self
            .conditions
            .iter()
            .map(|c| if matches!(c.op, CondOp::Matches | CondOp::NotMatches) { compile_regex(&c.value).ok() } else { None })
            .collect();
        Matcher { c: self, regexes }
    }

    pub fn matches(&self, f: &Facts) -> bool {
        self.matcher().matches(f)
    }

    fn simple_matches(&self, f: &Facts) -> bool {
        let from = fold(&format!("{} {}", f.from_addr, f.from_name));
        let to = fold(&f.to.join(" "));
        let subject = fold(&f.subject);
        let all = || fold(&format!("{} {} {} {} {}", f.subject, f.body, f.from_addr, f.from_name, f.to.join(" ")));
        (self.from.is_empty() || expr_matches(&self.from, true, &from))
            && (self.to.is_empty() || expr_matches(&self.to, true, &to))
            && (self.subject.is_empty() || expr_matches(&self.subject, false, &subject))
            && (!self.has_attachment || f.has_attachment)
            && match (self.size_op, self.size_bytes) {
                (Some(SizeOp::Larger), Some(b)) => f.size > b,
                (Some(SizeOp::Smaller), Some(b)) => f.size < b,
                _ => true,
            }
            && (self.has_words.is_empty() && self.not_words.is_empty() || {
                let hay = all();
                (self.has_words.is_empty() || expr_matches(&self.has_words, false, &hay))
                    && (self.not_words.is_empty() || !groups(&self.not_words, false).iter().flatten().any(|t| hay.contains(t.as_str())))
            })
    }
}

/// [`Criteria`] ready to evaluate (see [`Criteria::matcher`]).
pub struct Matcher<'a> {
    c: &'a Criteria,
    regexes: Vec<Option<regex::Regex>>,
}

impl Matcher<'_> {
    pub fn matches(&self, f: &Facts) -> bool {
        self.c.simple_matches(f) && self.c.conditions.iter().zip(&self.regexes).all(|(c, re)| condition_matches(c, re.as_ref(), f))
    }
}

fn condition_matches(c: &Condition, re: Option<&regex::Regex>, f: &Facts) -> bool {
    let values: Vec<String> = match c.field {
        CondField::Header => {
            let name = c.header.to_ascii_lowercase();
            f.headers.iter().filter(|(n, _)| *n == name).map(|(_, v)| v.clone()).collect()
        }
        CondField::From => vec![if f.from_name.is_empty() { f.from_addr.clone() } else { format!("{} <{}>", f.from_name, f.from_addr) }],
        CondField::To => f.to.clone(),
        CondField::Subject => vec![f.subject.clone()],
        CondField::Body => vec![f.body.clone()],
    };
    let one = |v: &str| -> bool {
        match c.op {
            CondOp::Contains | CondOp::NotContains => fold(v).contains(&fold(&c.value)),
            CondOp::Equals => fold(v.trim()) == fold(c.value.trim()),
            // An expression that can't be compiled never matches.
            CondOp::Matches | CondOp::NotMatches => re.is_some_and(|r| r.is_match(v)),
            CondOp::Exists | CondOp::NotExists => true,
        }
    };
    match c.op {
        CondOp::Exists => !values.is_empty(),
        CondOp::NotExists => values.is_empty(),
        // Negative operators: no occurrence of the field may match (an absent header satisfies them).
        CondOp::NotContains | CondOp::NotMatches => !values.iter().any(|v| one(v)),
        _ => values.iter().any(|v| one(v)),
    }
}

/// Filter actions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Actions {
    /// Skip the Inbox (archive).
    pub archive: bool,
    pub mark_read: bool,
    pub star: bool,
    pub label_id: Option<String>,
    /// Only organization addresses or confirmed forwarding addresses.
    pub forward_to: Option<String>,
    /// To the Trash.
    pub delete: bool,
    pub never_spam: bool,
    pub important: bool,
    /// Don't apply the filters that come after this one.
    pub stop: bool,
}

impl Actions {
    pub fn is_empty(&self) -> bool {
        !(self.archive
            || self.mark_read
            || self.star
            || self.label_id.is_some()
            || self.forward_to.is_some()
            || self.delete
            || self.never_spam
            || self.important
            || self.stop)
    }
}

/// What filters look at in a message.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub from_addr: String,
    pub from_name: String,
    /// To and CC.
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    pub has_attachment: bool,
    pub size: i64,
    /// Headers (lowercase name, unfolded and decoded value), only when some filter needs them.
    pub headers: Vec<(String, String)>,
}

impl Facts {
    pub fn from_parsed(p: &ParsedMail, size: usize) -> Self {
        Facts {
            from_addr: p.from_addr.clone(),
            from_name: p.from_name.clone().unwrap_or_default(),
            to: p.to.iter().chain(&p.cc).cloned().collect(),
            subject: p.subject.clone().unwrap_or_default(),
            body: p.text_body.clone().unwrap_or_else(|| p.snippet.clone()),
            has_attachment: p.has_attachments,
            size: size as i64,
            headers: Vec::new(),
        }
    }
}

/// Every header of a MIME message: lowercase name and value without line folding, with
/// RFC 2047 encoded words (`=?utf-8?…?=`) decoded.
pub fn header_list(raw: &[u8]) -> Vec<(String, String)> {
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return Vec::new() };
    msg.headers_raw()
        .map(|(name, value)| {
            let unfolded = value.replace("\r\n", "").replace('\n', "");
            let v = unfolded.trim();
            let decoded = if v.contains("=?") {
                // The parser decodes encoded words in free-text headers such as Subject.
                let probe = format!("Subject: {v}\r\n\r\n");
                MessageParser::default().parse_headers(probe.as_bytes()).and_then(|m| m.subject().map(str::to_string))
            } else {
                None
            };
            (name.to_ascii_lowercase(), decoded.unwrap_or_else(|| v.to_string()))
        })
        .collect()
}

/// Lowercase and without accents (like the search index).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Groups of alternatives: `a OR b c` → [[a, b], [c]]. All groups must match.
fn groups(expr: &str, commas_are_or: bool) -> Vec<Vec<String>> {
    let mut toks: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let flush = |cur: &mut String, was_quoted: &mut bool, toks: &mut Vec<(String, bool)>| {
        if !cur.is_empty() {
            toks.push((std::mem::take(cur), *was_quoted));
        }
        *was_quoted = false;
    };
    for c in expr.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                was_quoted = true;
            }
            ',' if commas_are_or && !quoted => {
                flush(&mut cur, &mut was_quoted, &mut toks);
                toks.push(("OR".into(), false));
            }
            c if c.is_whitespace() && !quoted => flush(&mut cur, &mut was_quoted, &mut toks),
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut was_quoted, &mut toks);
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut join = false;
    for (t, q) in toks {
        if !q && t == "OR" {
            join = !out.is_empty();
            continue;
        }
        let t = fold(t.trim());
        if t.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(g) if join => g.push(t),
            _ => out.push(vec![t]),
        }
        join = false;
    }
    out
}

fn expr_matches(expr: &str, commas_are_or: bool, hay: &str) -> bool {
    let g = groups(expr, commas_are_or);
    !g.is_empty() && g.iter().all(|alts| alts.iter().any(|t| hay.contains(t.as_str())))
}

// ---------- DB helpers ----------

pub async fn user_for_mailbox(db: &Db, mailbox_id: &str) -> Result<Option<User>, sqlx::Error> {
    sqlx::query_as::<_, User>("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE mailbox_id = $1 AND disabled = FALSE")
        .bind(mailbox_id)
        .fetch_optional(db)
        .await
}

#[derive(Debug, Clone)]
pub struct StoredFilter {
    pub id: String,
    pub criteria: Criteria,
    pub actions: Actions,
}

/// A user's filters in the order they apply.
pub async fn load_filters(db: &Db, user_id: &str) -> Result<Vec<StoredFilter>, sqlx::Error> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, criteria, actions FROM mail_filters WHERE user_id = $1 ORDER BY position, created_at, id")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, c, a)| {
            Some(StoredFilter { id, criteria: serde_json::from_str(&c).ok()?, actions: serde_json::from_str(&a).ok()? })
        })
        .collect())
}

/// The tab the user chose for mail from this sender ("always put it in Promotions"), if any.
pub async fn sender_category(db: &Db, user_id: &str, sender: &str) -> Result<Option<crate::category::Category>, sqlx::Error> {
    let sender = util::normalize_address(sender);
    if sender.is_empty() {
        return Ok(None);
    }
    let c: Option<String> = sqlx::query_scalar("SELECT category FROM sender_categories WHERE user_id = $1 AND address = $2")
        .bind(user_id)
        .bind(&sender)
        .fetch_optional(db)
        .await?;
    Ok(c.as_deref().and_then(crate::category::Category::parse))
}

pub async fn is_blocked(db: &Db, user_id: &str, sender: &str) -> Result<bool, sqlx::Error> {
    let sender = util::normalize_address(sender);
    if sender.is_empty() {
        return Ok(false);
    }
    let domain = util::domain_of(&sender).map(|d| format!("@{d}")).unwrap_or_default();
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_senders WHERE user_id = $1 AND (address = $2 OR address = $3))")
        .bind(user_id)
        .bind(&sender)
        .bind(&domain)
        .fetch_one(db)
        .await
}

/// Can this user forward to `addr`? Yes if it's an organization address (not their own)
/// or a confirmed forwarding address.
pub async fn forward_allowed(db: &Db, user: &User, addr: &str) -> anyhow::Result<bool> {
    let addr = util::normalize_address(addr);
    if addr.is_empty() || addr == user.email.to_lowercase() || !util::valid_address(&addr) {
        return Ok(false);
    }
    let verified: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM forwarding_addresses WHERE user_id = $1 AND address = $2 AND status = 'verified')",
    )
    .bind(&user.id)
    .bind(&addr)
    .fetch_one(db)
    .await?;
    if verified {
        return Ok(true);
    }
    Ok(match Directory::new(db.clone()).check_recipient(&addr).await? {
        RcptCheck::Accept(mbs) => !mbs.iter().all(|m| *m == user.mailbox_id),
        _ => false,
    })
}

// ---------- Automated / bulk mail headers ----------

#[derive(Debug, Default, Clone)]
pub struct HeadInfo {
    /// `Auto-Submitted` other than `no`.
    pub auto_submitted: bool,
    /// `Precedence: bulk | list | junk`.
    pub bulk: bool,
    /// Some `List-*` header.
    pub list: bool,
    /// `X-Auto-Response-Suppress: All | OOF | AutoReply`.
    pub suppress: bool,
    /// Values of `X-RustMail-Forwarded-For` (and of the old `X-Orbita-Forwarded-For`): forwarding hops.
    pub forwarded_for: Vec<String>,
    pub message_id: Option<String>,
}

pub fn head_info(raw: &[u8]) -> HeadInfo {
    let mut h = HeadInfo::default();
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return h };
    for (name, value) in msg.headers_raw() {
        let n = name.to_ascii_lowercase();
        let v = value.trim().to_ascii_lowercase();
        match n.as_str() {
            "auto-submitted" => h.auto_submitted |= !v.is_empty() && v != "no",
            "precedence" => h.bulk |= matches!(v.as_str(), "bulk" | "list" | "junk"),
            "x-auto-response-suppress" => h.suppress |= ["all", "oof", "autoreply"].iter().any(|k| v.split(',').any(|p| p.trim() == *k)),
            "x-rustmail-forwarded-for" | "x-orbita-forwarded-for" => h.forwarded_for.push(v),
            n if n.starts_with("list-") => h.list = true,
            _ => {}
        }
    }
    h.message_id = msg.message_id().map(str::to_string);
    h
}

/// Does it look like an address that doesn't accept replies (no-reply, bounces, system robots)?
pub fn is_robot_address(addr: &str) -> bool {
    let local = addr.split('@').next().unwrap_or("").to_ascii_lowercase();
    let squashed: String = local.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    squashed.starts_with("noreply")
        || squashed.starts_with("donotreply")
        || squashed.starts_with("bounce")
        || squashed.starts_with("mailerdaemon")
        || matches!(squashed.as_str(), "postmaster" | "listserv" | "majordomo")
        || local.starts_with("owner-")
        || local.ends_with("-request")
}

// ---------- Delivery with rules (`ingest` hook) ----------

/// Stores the message in the recipient's mailbox applying their user's rules.
pub async fn deliver(
    ing: &Ingestor,
    job: &InboundJob,
    rcpt: &InboundRecipient,
    p: &ParsedMail,
    v: &AuthVerdict,
    raw: &[u8],
) -> Result<(), IngestError> {
    // Retry of a job already done: the rules were already applied (and we mustn't forward twice).
    let done: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = $1 AND (blob_key = $2 OR src_blob = $2))")
            .bind(&rcpt.mailbox_id)
            .bind(&job.blob_key)
            .fetch_one(&ing.db)
            .await?;
    if done {
        return Ok(());
    }
    // Random alias ("Hide my email"): if it's turned off, the message is silently dropped (and counts as blocked).
    let hidden_alias = match crate::hidden_alias::on_deliver(&ing.db, &rcpt.address, &rcpt.mailbox_id).await? {
        crate::hidden_alias::Delivery::Drop => return Ok(()),
        crate::hidden_alias::Delivery::Deliver(id) => Some(id),
        crate::hidden_alias::Delivery::NotAlias => None,
    };
    let Some(user) = user_for_mailbox(&ing.db, &rcpt.mailbox_id).await? else {
        ing.store(job, &rcpt.mailbox_id, p, v, &StoreOpts::inbound()).await?;
        return Ok(());
    };

    // Manual category for this sender (chosen when moving a conversation between tabs).
    let recategorized;
    let p = match sender_category(&ing.db, &user.id, &p.from_addr).await? {
        Some(c) if c != p.category => {
            recategorized = ParsedMail { category: c, ..p.clone() };
            &recategorized
        }
        _ => p,
    };
    let filters = load_filters(&ing.db, &user.id).await?;
    let mut facts = Facts::from_parsed(p, job.size);
    if filters.iter().any(|f| f.criteria.needs_headers()) {
        facts.headers = header_list(raw);
    }
    // Vault: only routing header filters (sender, recipient, attachments, size).
    let vault = crate::vault::is_vault_mailbox(&ing.db, &rcpt.mailbox_id).await;
    crate::vault::observe_autocrypt(&ing.db, &user, &p.from_addr, &v.dmarc, raw).await;
    let mut acts = Actions::default();
    let mut labels: Vec<String> = Vec::new();
    let mut forwards: Vec<String> = Vec::new();
    for f in filters {
        if (vault && crate::vault::filter_uses_content(&f.criteria)) || !f.criteria.matches(&facts) {
            continue;
        }
        let a = f.actions;
        let stop = a.stop;
        acts.archive |= a.archive;
        acts.mark_read |= a.mark_read;
        acts.star |= a.star;
        acts.delete |= a.delete;
        acts.never_spam |= a.never_spam;
        acts.important |= a.important;
        labels.extend(a.label_id);
        forwards.extend(a.forward_to);
        if stop {
            break;
        }
    }
    let blocked = is_blocked(&ing.db, &user.id, &p.from_addr).await?;

    let mut folder = "inbox";
    if acts.archive {
        folder = "archive";
    }
    if acts.delete {
        folder = "trash";
    }
    if blocked && !acts.never_spam {
        folder = "spam";
    }
    let (message_id, thread_id) =
        ing.store(job, &rcpt.mailbox_id, p, v, &StoreOpts { folder, is_read: acts.mark_read, thread_hint: None }).await?;
    if let Some(alias_id) = &hidden_alias {
        crate::hidden_alias::record_delivery(&ing.db, alias_id, &message_id).await?;
    }

    let (muted, snoozed): (bool, Option<i64>) =
        sqlx::query_as("SELECT muted, snoozed_until FROM threads WHERE id = $1").bind(&thread_id).fetch_one(&ing.db).await?;
    if folder == "inbox" && muted {
        folder = "archive";
        set_folder(&ing.db, &message_id, folder).await?;
    }
    if folder == "inbox" && snoozed.is_some() {
        // A new reply wakes the conversation up, as in typical webmail.
        unsnooze(&ing.db, &rcpt.mailbox_id, &thread_id, Some(util::now())).await?;
    }
    if acts.star {
        sqlx::query("UPDATE messages SET is_starred = TRUE WHERE id = $1").bind(&message_id).execute(&ing.db).await?;
    }
    for label in &labels {
        sqlx::query("INSERT INTO thread_labels (thread_id, label_id) SELECT $1, id FROM labels WHERE id = $2 AND user_id = $3 ON CONFLICT DO NOTHING")
            .bind(&thread_id)
            .bind(label)
            .bind(&user.id)
            .execute(&ing.db)
            .await?;
    }
    if acts.important {
        sqlx::query("UPDATE threads SET important = TRUE WHERE id = $1").bind(&thread_id).execute(&ing.db).await?;
    }

    if folder != "spam" && folder != "trash" {
        let head = head_info(raw);
        // Account-wide auto-forwarding.
        let auto: Option<(String, String)> = sqlx::query_as(
            "SELECT f.address, f.disposition FROM mail_forwarding f JOIN forwarding_addresses a ON a.user_id = f.user_id AND a.address = f.address
             WHERE f.user_id = $1 AND f.enabled = TRUE AND a.status = 'verified'",
        )
        .bind(&user.id)
        .fetch_optional(&ing.db)
        .await?;
        if let Some((addr, _)) = &auto {
            forwards.push(addr.clone());
        }
        let targets: BTreeSet<String> = forwards.iter().map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect();
        for target in targets {
            match forward_allowed(&ing.db, &user, &target).await {
                Ok(true) => {
                    if let Err(e) = forward_copy(ing, &user, raw, &head, &target, &job.envelope_from).await {
                        warn!(error = %e, user = user.email, "could not forward");
                    }
                }
                Ok(false) => warn!(user = user.email, target, "forwarding to an address that isn't allowed: skipped"),
                Err(e) => warn!(error = %e, "could not check the forwarding"),
            }
        }
        if let Some((_, disposition)) = auto {
            match disposition.as_str() {
                "read" => mark_read(&ing.db, &message_id, &thread_id).await?,
                "archive" if folder == "inbox" => set_folder(&ing.db, &message_id, "archive").await?,
                "trash" => set_folder(&ing.db, &message_id, "trash").await?,
                _ => {}
            }
        }
        if let Err(e) = vacation_reply(ing, &user, p, &head, job, &thread_id).await {
            warn!(error = %e, user = user.email, "could not send the auto-reply");
        }
    }
    if folder == "inbox" && !vault {
        // AI classification: only queued; receiving never waits for the model.
        crate::ai_triage::after_deliver(&ing.db, &user, &message_id, &p.from_addr).await;
    }
    ing.events.mail(&rcpt.mailbox_id);
    Ok(())
}

async fn set_folder(db: &Db, message_id: &str, folder: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET folder = $1 WHERE id = $2").bind(folder).bind(message_id).execute(db).await?;
    Ok(())
}

async fn mark_read(db: &Db, message_id: &str, thread_id: &str) -> Result<(), sqlx::Error> {
    let res = sqlx::query("UPDATE messages SET is_read = TRUE WHERE id = $1 AND is_read = FALSE").bind(message_id).execute(db).await?;
    if res.rows_affected() > 0 {
        sqlx::query("UPDATE threads SET unread_count = GREATEST(unread_count - 1, 0) WHERE id = $1").bind(thread_id).execute(db).await?;
    }
    Ok(())
}

// ---------- Internal sending of already built MIME ----------

/// Delivers `raw` to these recipients: organization ones through the inbound queue, the rest through the relay.
pub async fn dispatch_raw(ing: &Ingestor, envelope_from: &str, raw: &[u8], rcpts: &[String]) -> anyhow::Result<()> {
    let queue = Queue::new(ing.db.clone());
    let dir = Directory::new(ing.db.clone());
    let mut local: Vec<InboundRecipient> = Vec::new();
    let mut external: Vec<String> = Vec::new();
    for a in rcpts {
        let a = util::normalize_address(a);
        match dir.check_recipient(&a).await? {
            RcptCheck::Accept(mbs) => {
                for mailbox_id in mbs {
                    if !local.iter().any(|r| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => warn!(rcpt = a, "recipient doesn't exist in the organization: skipped"),
            RcptCheck::RelayDenied => {
                if !external.contains(&a) {
                    external.push(a);
                }
            }
        }
    }
    // Forwards and auto-replies never go to suppressed addresses (they bounced or complained before).
    for (a, reason) in crate::bounces::suppressed(&ing.db, &external).await? {
        warn!(rcpt = a, reason, "recipient on the suppression list: skipped");
        external.retain(|x| *x != a);
    }
    if local.is_empty() && external.is_empty() {
        return Ok(());
    }
    let blob_key = ing.blobs.put(raw).await?;
    if !local.is_empty() {
        let job = InboundJob {
            blob_key: blob_key.clone(),
            size: raw.len(),
            remote_ip: "127.0.0.1".into(),
            helo: util::domain_of(envelope_from).unwrap_or_else(|| "localhost".into()),
            envelope_from: envelope_from.to_string(),
            recipients: local,
            received_at: util::now(),
            trusted: true,
        };
        queue.enqueue(INBOUND_JOB, &job).await?;
    }
    if !external.is_empty() {
        queue.enqueue(OUTBOUND_JOB, &OutboundJob { blob_key, from: envelope_from.to_string(), recipients: external }).await?;
    }
    Ok(())
}

/// Forwards the original MIME (intact) with a trace header that breaks loops. The envelope sender is
/// the original one rewritten with SRS at the user's domain (see crate::srs): the destination checks SPF
/// against our domain, and a bounce goes back to the original sender, not to the user's mailbox.
async fn forward_copy(ing: &Ingestor, user: &User, raw: &[u8], head: &HeadInfo, target: &str, envelope_from: &str) -> anyhow::Result<()> {
    if head.forwarded_for.len() >= MAX_FORWARD_HOPS || head.forwarded_for.iter().any(|h| h.contains(target)) {
        warn!(user = user.email, target, "forwarding skipped: the message already went through here (possible loop)");
        return Ok(());
    }
    // Header written by hand: both values go through util::header_safe (no CR/LF).
    let mut out =
        format!("{FORWARD_HEADER}: {} {}\r\n", util::header_safe(&user.email.to_lowercase()), util::header_safe(target)).into_bytes();
    out.extend_from_slice(raw);
    let our_domain = util::domain_of(&user.email).unwrap_or_else(|| "localhost".into());
    let sender = crate::srs::forward_sender(&ing.db, envelope_from, &our_domain).await?;
    dispatch_raw(ing, &sender, &out, &[target.to_string()]).await?;
    info!(user = user.email, target, "message forwarded");
    Ok(())
}

/// Builds a simple message (text and, if any, HTML) with extra headers at the top.
pub fn build_mime(
    from_name: &str,
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
    html: Option<&str>,
    in_reply_to: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> anyhow::Result<Vec<u8>> {
    use lettre::message::{Mailbox, MultiPart, header::ContentType};
    let domain = util::domain_of(from).unwrap_or_else(|| "localhost".into());
    // Name, subject and ids can come from a received email: no line breaks and with valid ids.
    let from_mb = Mailbox::new(Some(util::header_safe(from_name)).filter(|n| !n.trim().is_empty()), from.parse()?);
    let mut b = lettre::Message::builder()
        .from(from_mb)
        .to(to.parse::<Mailbox>()?)
        .subject(util::header_safe(subject))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)));
    if let Some(id) = in_reply_to.and_then(util::msg_id_header) {
        b = b.in_reply_to(id.clone()).references(id);
    }
    let msg = match html {
        Some(h) if !h.trim().is_empty() => b.multipart(MultiPart::alternative_plain_html(text.to_string(), h.to_string()))?,
        _ => b.header(ContentType::TEXT_PLAIN).body(text.to_string())?,
    };
    let mut out = Vec::new();
    for (k, v) in extra_headers {
        // Name: field characters only (RFC 5322 §3.6.8); value: no CR/LF or control characters.
        let k: String = k.chars().filter(|c| c.is_ascii_graphic() && *c != ':').collect();
        if !k.is_empty() {
            out.extend_from_slice(format!("{k}: {}\r\n", util::header_safe(v)).as_bytes());
        }
    }
    out.extend_from_slice(&msg.formatted());
    Ok(out)
}

// ---------- Auto-reply ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow)]
pub struct Vacation {
    pub enabled: bool,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub subject: String,
    pub html: String,
    pub text: String,
    pub contacts_only: bool,
    pub internal_only: bool,
}

impl Vacation {
    pub fn active_at(&self, now: i64) -> bool {
        self.enabled && self.starts_at.is_none_or(|s| now >= s) && self.ends_at.is_none_or(|e| now < e)
    }
}

pub async fn load_vacation(db: &Db, user_id: &str) -> Result<Vacation, sqlx::Error> {
    Ok(sqlx::query_as::<_, Vacation>(
        "SELECT enabled, starts_at, ends_at, subject, html, text, contacts_only, internal_only FROM mail_vacation WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

/// Replies (at most once every 4 days per sender) if auto-reply is on and
/// the message isn't automated, bulk or from a list. Returns whether it replied.
async fn vacation_reply(
    ing: &Ingestor,
    user: &User,
    p: &ParsedMail,
    head: &HeadInfo,
    job: &InboundJob,
    thread_id: &str,
) -> anyhow::Result<bool> {
    let vac = load_vacation(&ing.db, &user.id).await?;
    let now = util::now();
    if !vac.active_at(now) {
        return Ok(false);
    }
    let sender = util::normalize_address(&p.from_addr);
    let envelope = util::normalize_address(&job.envelope_from);
    // RFC 3834: never to bounces (empty envelope sender), automated, bulk or list mail.
    if sender.is_empty()
        || envelope.is_empty()
        || sender == user.email.to_lowercase()
        || head.auto_submitted
        || head.bulk
        || head.list
        || head.suppress
        || p.has_unsubscribe
        || p.category != crate::category::Category::Primary
        || is_robot_address(&sender)
        || is_robot_address(&envelope)
    {
        return Ok(false);
    }
    if vac.internal_only {
        let domain = util::domain_of(&sender).unwrap_or_default();
        let ours: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(&ing.db).await?;
        if !ours {
            return Ok(false);
        }
    }
    if vac.contacts_only {
        // Contacts = people this user has written to at some point.
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = $1 AND folder = 'sent'
               AND (',' || to_addrs || ',' ILIKE '%,' || $2 || ',%' OR ',' || COALESCE(cc_addrs, '') || ',' ILIKE '%,' || $2 || ',%'))",
        )
        .bind(&user.mailbox_id)
        .bind(&sender)
        .fetch_one(&ing.db)
        .await?;
        if !known {
            return Ok(false);
        }
    }
    // Atomic reservation of the 4-day slot: two simultaneous deliveries don't reply twice.
    let claimed = sqlx::query(
        "INSERT INTO vacation_replies (user_id, sender, replied_at) VALUES ($1, $2, $3)
         ON CONFLICT(user_id, sender) DO UPDATE SET replied_at = excluded.replied_at WHERE vacation_replies.replied_at <= $3 - $4",
    )
    .bind(&user.id)
    .bind(&sender)
    .bind(now)
    .bind(VACATION_INTERVAL)
    .execute(&ing.db)
    .await?
    .rows_affected()
        > 0;
    if !claimed {
        return Ok(false);
    }

    let reply_to = p.reply_to.first().cloned().unwrap_or_else(|| sender.clone());
    let subject = if vac.subject.trim().is_empty() {
        let orig = p.subject.clone().unwrap_or_default();
        if orig.to_lowercase().starts_with("re:") { orig } else { format!("Re: {orig}") }
    } else {
        vac.subject.clone()
    };
    let raw = build_mime(
        &user.name,
        &user.email,
        &reply_to,
        &subject,
        &vac.text,
        Some(vac.html.as_str()).filter(|h| !h.trim().is_empty()),
        p.message_id.as_deref(),
        &[("Auto-Submitted", "auto-replied"), ("X-Auto-Response-Suppress", "All")],
    )?;
    // Envelope sender: the domain's bounce address, so a bounce is recorded instead of landing in the mailbox.
    let bounce = crate::srs::bounce_address(&util::domain_of(&user.email).unwrap_or_else(|| "localhost".into()));
    dispatch_raw(ing, &bounce, &raw, std::slice::from_ref(&reply_to)).await?;

    // Copy in Sent, within the same conversation.
    if let Some(parsed) = crate::ingest::parse_mail(&raw) {
        let key = ing.blobs.put(&raw).await?;
        let copy = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "127.0.0.1".into(),
            helo: "localhost".into(),
            envelope_from: user.email.clone(),
            recipients: vec![],
            received_at: util::now(),
            trusted: true,
        };
        let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
        let opts = StoreOpts { folder: "sent", is_read: true, thread_hint: Some(thread_id.to_string()) };
        ing.store(&copy, &user.mailbox_id, &parsed, &verdict, &opts).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    info!(user = user.email, to = reply_to, "auto-reply sent");
    Ok(true)
}

// ---------- Snooze ----------

/// Snoozes conversations until `until`: their Inbox messages become `snoozed`. If the conversation
/// wasn't in the Inbox (e.g. archived), its last received message is snoozed. Returns how many.
pub async fn snooze(db: &Db, mailbox_id: &str, thread_ids: &[String], until: i64) -> Result<usize, sqlx::Error> {
    let mut tx = db.begin().await?;
    let mut n = 0;
    for id in thread_ids {
        let moved = sqlx::query("UPDATE messages SET folder = 'snoozed' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox'")
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if moved == 0 {
            sqlx::query(
                "UPDATE messages SET folder = 'snoozed' WHERE id = (SELECT id FROM messages WHERE thread_id = $1 AND mailbox_id = $2
                   AND folder IN ('archive', 'snoozed') ORDER BY received_at DESC LIMIT 1)",
            )
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?;
        }
        n += sqlx::query("UPDATE threads SET snoozed_until = $1, resurfaced_at = NULL WHERE id = $2 AND mailbox_id = $3")
            .bind(until)
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?
            .rows_affected() as usize;
    }
    tx.commit().await?;
    Ok(n)
}

/// Returns a conversation's snoozed mail to the Inbox. With `resurface_at`, it moves to the top of the
/// list as if it had arrived at that instant.
pub async fn unsnooze(db: &Db, mailbox_id: &str, thread_id: &str, resurface_at: Option<i64>) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE messages SET folder = 'inbox' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'snoozed'")
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE threads SET snoozed_until = NULL, resurfaced_at = COALESCE($1, resurfaced_at) WHERE id = $2 AND mailbox_id = $3")
        .bind(resurface_at)
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Returns to the Inbox (and marks its last message unread) snoozed mail whose time has come.
pub async fn sweep_snoozed(db: &Db, events: &Events, now: i64) -> anyhow::Result<usize> {
    let due: Vec<(String, String)> =
        sqlx::query_as("SELECT id, mailbox_id FROM threads WHERE snoozed_until IS NOT NULL AND snoozed_until <= $1 LIMIT 500")
            .bind(now)
            .fetch_all(db)
            .await?;
    for (thread_id, mailbox_id) in &due {
        unsnooze(db, mailbox_id, thread_id, Some(now)).await?;
        sqlx::query(
            "UPDATE messages SET is_read = FALSE WHERE id = (SELECT id FROM messages WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox' ORDER BY received_at DESC LIMIT 1)",
        )
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(db)
        .await?;
        events.mail(mailbox_id);
    }
    if !due.is_empty() {
        info!(n = due.len(), "snoozed conversations returned to the Inbox");
    }
    Ok(due.len())
}

/// Periodic sweep of snoozed mail (every 20 s).
pub async fn run_sweeper(db: Db, events: Events, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Err(e) = sweep_snoozed(&db, &events, util::now()).await {
            warn!(error = %e, "error returning snoozed conversations");
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(20)) => {}
        }
    }
}

// ---------- Filters on existing mail ----------

/// Conversations (id, subject) with some message matching the criteria, most recent first.
/// Looks at up to `EXISTING_SCAN_LIMIT` messages; never Trash or Sent; Spam only if `include_spam`.
/// With header conditions the original MIME of each message is read: fewer messages are checked.
const EXISTING_HEADER_SCAN_LIMIT: i64 = 1000;

pub async fn matching_threads(
    db: &Db,
    blobs: &dyn crate::blob::BlobStore,
    mailbox_id: &str,
    c: &Criteria,
    include_spam: bool,
) -> anyhow::Result<Vec<(String, Option<String>)>> {
    let needs_headers = c.needs_headers();
    let matcher = c.matcher();
    let rows = sqlx::query(
        "SELECT m.thread_id, t.subject AS tsubject, m.from_addr, m.from_name, m.to_addrs, m.cc_addrs, m.subject, m.text_body, m.snippet,
                m.has_attachments, m.size, m.folder, m.blob_key, m.vault
         FROM messages m JOIN threads t ON t.id = m.thread_id
         WHERE m.mailbox_id = $1 AND m.folder NOT IN ('trash', 'sent')
         ORDER BY m.received_at DESC LIMIT $2",
    )
    .bind(mailbox_id)
    .bind(if needs_headers { EXISTING_HEADER_SCAN_LIMIT } else { EXISTING_SCAN_LIMIT })
    .fetch_all(db)
    .await?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in rows {
        if !include_spam && r.get::<String, _>("folder") == "spam" {
            continue;
        }
        let tid: String = r.get("thread_id");
        if seen.contains(&tid) {
            continue;
        }
        let split =
            |v: Option<String>| -> Vec<String> { v.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect() };
        let mut to = split(r.get("to_addrs"));
        to.extend(split(r.get("cc_addrs")));
        let mut f = Facts {
            from_addr: r.get("from_addr"),
            from_name: r.get::<Option<String>, _>("from_name").unwrap_or_default(),
            to,
            subject: r.get::<Option<String>, _>("subject").unwrap_or_default(),
            body: r.get::<Option<String>, _>("text_body").or_else(|| r.get("snippet")).unwrap_or_default(),
            has_attachment: r.get::<bool, _>("has_attachments"),
            size: r.get("size"),
            headers: Vec::new(),
        };
        if needs_headers {
            // Vault messages are stored encrypted: their headers can't be read here.
            if r.get::<bool, _>("vault") {
                continue;
            }
            match blobs.get(&r.get::<String, _>("blob_key")).await {
                Ok(raw) => f.headers = header_list(&raw),
                Err(e) => {
                    warn!(error = %e, "could not read a message to check its headers");
                    continue;
                }
            }
        }
        if matcher.matches(&f) {
            seen.insert(tid.clone());
            out.push((tid, r.get("tsubject")));
        }
    }
    Ok(out)
}

/// Applies the actions (except forwarding) to existing conversations matching the criteria.
pub async fn apply_existing(db: &Db, blobs: &dyn crate::blob::BlobStore, user: &User, c: &Criteria, a: &Actions) -> anyhow::Result<usize> {
    let threads = matching_threads(db, blobs, &user.mailbox_id, c, a.never_spam).await?;
    let mut tx = db.begin().await?;
    let mb = &user.mailbox_id;
    for (id, _) in &threads {
        let run = |sql: &'static str| sqlx::query(sql).bind(id.clone()).bind(mb.clone());
        if a.never_spam {
            run("UPDATE messages SET folder = 'inbox' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'spam'")
                .execute(&mut *tx)
                .await?;
        }
        if a.delete {
            run("UPDATE messages SET folder = 'trash' WHERE thread_id = $1 AND mailbox_id = $2").execute(&mut *tx).await?;
        } else if a.archive {
            run("UPDATE messages SET folder = 'archive' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox'")
                .execute(&mut *tx)
                .await?;
        }
        if a.mark_read {
            run("UPDATE messages SET is_read = TRUE WHERE thread_id = $1 AND mailbox_id = $2").execute(&mut *tx).await?;
            sqlx::query("UPDATE threads SET unread_count = 0 WHERE id = $1").bind(id).execute(&mut *tx).await?;
        }
        if a.star {
            run("UPDATE messages SET is_starred = TRUE WHERE id = (SELECT id FROM messages WHERE thread_id = $1 AND mailbox_id = $2 ORDER BY received_at DESC LIMIT 1)")
                .execute(&mut *tx)
                .await?;
        }
        if let Some(label) = &a.label_id {
            sqlx::query("INSERT INTO thread_labels (thread_id, label_id) SELECT $1, id FROM labels WHERE id = $2 AND user_id = $3 ON CONFLICT DO NOTHING")
                .bind(id)
                .bind(label)
                .bind(&user.id)
                .execute(&mut *tx)
                .await?;
        }
        if a.important {
            sqlx::query("UPDATE threads SET important = TRUE WHERE id = $1 AND mailbox_id = $2")
                .bind(id)
                .bind(mb)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'thread', $2, 'updated', $3)")
            .bind(mb)
            .bind(id)
            .bind(util::now())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(threads.len())
}

// ---------- Auto-reply HTML ----------

/// HTML safe to send: only basic formatting (bold, italic, lists, links).
pub fn clean_rich_html(html: &str) -> String {
    let mut b = ammonia::Builder::default();
    b.tags(["b", "strong", "i", "em", "u", "s", "p", "br", "div", "span", "ul", "ol", "li", "a", "blockquote"].into_iter().collect());
    b.url_schemes(["http", "https", "mailto"].into_iter().collect());
    b.clean(html).to_string()
}

/// Alternative plain text from the HTML (line breaks between blocks, no tags).
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name =
                    tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "blockquote" | "ul" | "ol") && !out.ends_with('\n') {
                    out.push('\n');
                }
                if name == "li" && !tag.starts_with('/') {
                    out.push_str("• ");
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            from_addr: "ana@cliente.example".into(),
            from_name: "Ana Pérez".into(),
            to: vec!["ventas@rustmail.test".into()],
            subject: "Factura de diciembre".into(),
            body: "Adjunto la factura. Gracias.".into(),
            has_attachment: true,
            size: 2_000_000,
            headers: vec![
                ("x-mailer".into(), "Facturador 3.2".into()),
                ("list-id".into(), "<avisos.cliente.example>".into()),
                ("received".into(), "from a".into()),
                ("received".into(), "from b".into()),
            ],
        }
    }

    fn cond(field: CondField, header: &str, op: CondOp, value: &str) -> Criteria {
        Criteria { conditions: vec![Condition { field, header: header.into(), op, value: value.into() }], ..Default::default() }
    }

    #[test]
    fn advanced_conditions() {
        let f = facts();
        use CondField::*;
        use CondOp::*;
        assert!(cond(Header, "X-Mailer", Contains, "facturador").matches(&f), "header names ignore case");
        assert!(!cond(Header, "X-Mailer", NotContains, "facturador").matches(&f));
        assert!(cond(Header, "X-Spam-Flag", NotContains, "yes").matches(&f), "an absent header doesn't contain anything");
        assert!(cond(Header, "List-Id", Exists, "").matches(&f));
        assert!(cond(Header, "X-Spam-Flag", NotExists, "").matches(&f));
        assert!(!cond(Header, "List-Id", NotExists, "").matches(&f));
        assert!(cond(Header, "Received", Equals, "FROM B").matches(&f), "any occurrence");
        assert!(cond(Header, "List-Id", Matches, r"^<avisos\.").matches(&f));
        assert!(cond(Subject, "", Matches, r"factura\s+de\s+(enero|diciembre)").matches(&f));
        assert!(cond(Subject, "", Equals, "factura de diciembre").matches(&f));
        assert!(!cond(Subject, "", Equals, "factura").matches(&f));
        assert!(cond(From, "", Matches, r"@cliente\.example>$").matches(&f));
        assert!(cond(To, "", Contains, "ventas@").matches(&f));
        assert!(cond(Body, "", NotMatches, r"\bpedido\b").matches(&f));
        // Combined with the simple criteria (AND).
        let mut c = cond(Header, "X-Mailer", Contains, "facturador");
        c.from = "bob@x.com".into();
        assert!(!c.matches(&f));
    }

    #[test]
    fn condition_validation() {
        use CondField::*;
        use CondOp::*;
        assert!(cond(Header, "X Bad:", Contains, "x").normalized().is_err());
        assert!(cond(Header, "", Contains, "x").normalized().is_err());
        assert!(cond(Subject, "", Exists, "").normalized().is_err());
        assert!(cond(Subject, "", Contains, "  ").normalized().is_err());
        assert!(cond(Subject, "", Matches, "(unclosed").normalized().is_err());
        assert!(cond(Subject, "", Matches, &"a".repeat(MAX_REGEX_CHARS + 1)).normalized().is_err());
        // A pattern whose compiled program would be huge is refused instead of using memory.
        assert!(compile_regex(r"\w{1000}\w{1000}\w{1000}").is_err());
        let ok = cond(Header, " List-Id ", Exists, "ignored").normalized().unwrap();
        assert_eq!((ok.conditions[0].header.as_str(), ok.conditions[0].value.as_str()), ("List-Id", ""));
        let many = Criteria {
            conditions: vec![Condition { field: Subject, header: String::new(), op: Contains, value: "x".into() }; MAX_CONDITIONS + 1],
            ..Default::default()
        };
        assert!(many.normalized().is_err());
        // Old filters without conditions keep their JSON shape.
        let json = serde_json::to_value(Criteria { from: "a".into(), ..Default::default() }).unwrap();
        assert!(json.get("conditions").is_none());
    }

    #[test]
    fn headers_are_unfolded_and_decoded() {
        let h = header_list(b"From: a@b.com\r\nX-Tag: uno\r\n dos\r\nX-Enc: =?utf-8?q?caf=C3=A9?=\r\n\r\nbody");
        assert!(h.contains(&("x-tag".to_string(), "uno dos".to_string())), "{h:?}");
        assert!(h.contains(&("x-enc".to_string(), "café".to_string())), "{h:?}");
    }

    #[test]
    fn criteria_matching() {
        let f = facts();
        let c = |c: Criteria| c.matches(&f);
        assert!(c(Criteria { from: "ana@cliente.example".into(), ..Default::default() }));
        assert!(c(Criteria { from: "perez".into(), ..Default::default() }), "sin tildes");
        assert!(c(Criteria { from: "bob@x.com, cliente.example".into(), ..Default::default() }), "coma = OR");
        assert!(!c(Criteria { from: "bob@x.com".into(), ..Default::default() }));
        assert!(c(Criteria { subject: "factura".into(), has_attachment: true, ..Default::default() }));
        assert!(c(Criteria { has_words: "\"la factura\" gracias".into(), ..Default::default() }));
        assert!(c(Criteria { has_words: "pedido OR factura".into(), ..Default::default() }));
        assert!(!c(Criteria { has_words: "pedido".into(), ..Default::default() }));
        assert!(!c(Criteria { subject: "factura".into(), not_words: "gracias".into(), ..Default::default() }));
        assert!(c(Criteria { size_op: Some(SizeOp::Larger), size_bytes: Some(1_000_000), ..Default::default() }));
        assert!(!c(Criteria { size_op: Some(SizeOp::Smaller), size_bytes: Some(1_000_000), ..Default::default() }));
        assert!(Criteria::default().normalized().is_err());
        assert!(Criteria { size_op: Some(SizeOp::Larger), ..Default::default() }.normalized().is_err());
    }

    #[test]
    fn robots_and_headers() {
        assert!(is_robot_address("no-reply@x.com"));
        assert!(is_robot_address("NoReply@x.com"));
        assert!(is_robot_address("MAILER-DAEMON@x.com"));
        assert!(is_robot_address("lista-request@x.com"));
        assert!(!is_robot_address("ana@x.com"));
        let h =
            head_info(b"From: a@b.com\r\nAuto-Submitted: auto-generated\r\nList-Id: <x>\r\nX-RustMail-Forwarded-For: a@b c@d\r\n\r\nhola");
        assert!(h.auto_submitted && h.list && h.forwarded_for.len() == 1);
        // Hops with the old header count the same (loops with earlier installations).
        let h = head_info(b"From: a@b.com\r\nX-Orbita-Forwarded-For: a@b c@d\r\nX-RustMail-Forwarded-For: c@d e@f\r\n\r\nhola");
        assert_eq!(h.forwarded_for, vec!["a@b c@d", "c@d e@f"]);
        assert!(LEGACY_FORWARD_HEADER.eq_ignore_ascii_case("x-orbita-forwarded-for"));
        let h = head_info(b"From: a@b.com\r\nAuto-Submitted: no\r\nPrecedence: bulk\r\n\r\nhola");
        assert!(!h.auto_submitted && h.bulk);
    }

    #[test]
    fn rich_html() {
        let html = clean_rich_html(
            r#"<p onclick="x()">Hola <b>equipo</b><script>alert(1)</script></p><ul><li>uno</li></ul><a href="javascript:x">y</a>"#,
        );
        assert!(!html.contains("script") && !html.contains("onclick") && !html.contains("javascript"));
        assert_eq!(html_to_text("<p>Hola <b>equipo</b></p><ul><li>uno</li></ul>"), "Hola equipo\n• uno");
    }
}
