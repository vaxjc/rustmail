//! Importing a mailbox from an mbox file (Settings → Import).
//!
//! The upload is stored as a blob (encrypted at rest like the rest) and an `mbox_import` job processes
//! it in the background: the file is read as a stream and split into messages ([`Splitter`]), each one
//! goes through the same MIME parsing as incoming mail and is stored in the user's mailbox without
//! filters, forwarding or auto-replies. Messages the user sent go to Sent, the rest to the chosen
//! folder, all marked as read. Progress (`mail_imports`) is saved every few messages: a job that is
//! retried after a crash resumes from the last saved message, and messages whose `Message-ID` is
//! already in the mailbox are skipped (importing the same file twice doesn't duplicate anything).

use crate::{
    auth::AuthVerdict,
    db::Db,
    ingest::{self, Ingestor, StoreOpts},
    queue::{Job, Queue},
    smtp::InboundJob,
    util,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tracing::{info, warn};

pub const IMPORT_JOB: &str = "mbox_import";
/// Largest mbox file accepted.
pub const MAX_MBOX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// A single message larger than this is skipped (counted as failed).
pub const MAX_MESSAGE_BYTES: usize = 50 * 1024 * 1024;
/// Progress is saved (and the job's lease extended) every this many messages or seconds.
const CHECKPOINT_MESSAGES: usize = 25;
const CHECKPOINT_EVERY: Duration = Duration::from_secs(3);

// ---------- Splitting ----------

/// One message of the file: its byte range and content (`None` if it was larger than
/// [`MAX_MESSAGE_BYTES`] and wasn't kept in memory).
#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: u64,
    pub end: u64,
    pub raw: Option<Vec<u8>>,
}

/// Splits an mbox file fed in chunks. A message starts at a line beginning with `From ` that
/// follows an empty line (or the start of the file), or that looks like an envelope line
/// (`From sender date` with a time).
pub struct Splitter {
    buf: Vec<u8>,
    /// File offset of `buf[0]`.
    base: u64,
    /// File offset where the current message starts.
    msg_start: u64,
    /// Index in `buf` from which to look for the next separator.
    scan: usize,
    /// The current message passed the size limit: its bytes are being discarded.
    oversized: bool,
    max_message: usize,
}

impl Splitter {
    /// `offset`: where in the file the first chunk starts (a message boundary).
    pub fn new(offset: u64) -> Self {
        Self::with_limit(offset, MAX_MESSAGE_BYTES)
    }

    pub fn with_limit(offset: u64, max_message: usize) -> Self {
        Self { buf: Vec::new(), base: offset, msg_start: offset, scan: 1, oversized: false, max_message }
    }

    fn is_separator(&self, j: usize) -> bool {
        let b = &self.buf;
        if j == 0 || b[j - 1] != b'\n' || !b[j..].starts_with(b"From ") {
            return false;
        }
        let blank_before = (j >= 2 && b[j - 2] == b'\n') || (j >= 3 && &b[j - 3..j] == b"\n\r\n");
        if blank_before {
            return true;
        }
        // `From sender Mon Jan  1 10:00:00 2024`: a time on the line.
        let line_end = b[j..].iter().position(|c| *c == b'\n').map(|e| j + e).unwrap_or(b.len());
        let line = &b[j..line_end];
        line.len() < 200
            && line
                .windows(5)
                .any(|w| w[0].is_ascii_digit() && w[1].is_ascii_digit() && w[2] == b':' && w[3].is_ascii_digit() && w[4].is_ascii_digit())
    }

    /// Feeds bytes; returns the messages completed by them.
    pub fn push(&mut self, data: &[u8]) -> Vec<Piece> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            // A separator needs its whole line to decide: only look where there's a newline after it.
            let mut found = None;
            let mut j = self.scan.max(1);
            while j + 5 <= self.buf.len() {
                if self.buf[j - 1] == b'\n' && self.buf[j] == b'F' {
                    let complete_line = self.buf[j..].contains(&b'\n');
                    if !complete_line {
                        // A very long line isn't an envelope line: don't wait for its end.
                        if self.buf.len() - j > 1000 {
                            j += 1;
                            continue;
                        }
                        break;
                    }
                    if self.is_separator(j) {
                        found = Some(j);
                        break;
                    }
                }
                j += 1;
            }
            match found {
                Some(j) => {
                    let raw = (!self.oversized).then(|| self.buf[..j].to_vec());
                    out.push(Piece { start: self.msg_start, end: self.base + j as u64, raw });
                    self.buf.drain(..j);
                    self.base += j as u64;
                    self.msg_start = self.base;
                    self.scan = 1;
                    self.oversized = false;
                }
                None => {
                    self.scan = j.max(1);
                    if !self.oversized && self.buf.len() > self.max_message {
                        self.oversized = true;
                    }
                    if self.oversized {
                        // Keep only what's needed to recognise a separator that's still arriving.
                        let keep_from = self.scan.saturating_sub(3).min(self.buf.len());
                        if keep_from > 0 {
                            self.buf.drain(..keep_from);
                            self.base += keep_from as u64;
                            self.scan -= keep_from;
                        }
                    }
                    break;
                }
            }
        }
        out
    }

    /// End of the file: the last message, if there's anything in it.
    pub fn finish(mut self) -> Option<Piece> {
        let end = self.base + self.buf.len() as u64;
        if !self.oversized && self.buf.iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        let raw = (!self.oversized).then(|| std::mem::take(&mut self.buf));
        Some(Piece { start: self.msg_start, end, raw })
    }
}

/// The message without its envelope line (`From …`) or the separating blank line, with
/// `>From ` lines unescaped (mboxrd: one `>` less).
pub fn clean_message(raw: &[u8]) -> Vec<u8> {
    let mut body = raw;
    if body.starts_with(b"From ") {
        body = match body.iter().position(|c| *c == b'\n') {
            Some(p) => &body[p + 1..],
            None => &[],
        };
    }
    while body.ends_with(b"\n") || body.ends_with(b"\r") {
        body = &body[..body.len() - 1];
    }
    let mut out = Vec::with_capacity(body.len() + 2);
    for line in body.split(|c| *c == b'\n') {
        let quotes = line.iter().take_while(|c| **c == b'>').count();
        if quotes > 0 && line[quotes..].starts_with(b"From ") {
            out.extend_from_slice(&line[1..]);
        } else {
            out.extend_from_slice(line);
        }
        out.push(b'\n');
    }
    out
}

// ---------- Job ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPayload {
    pub import_id: String,
}

#[derive(sqlx::FromRow)]
struct ImportRow {
    user_id: String,
    blob_key: String,
    folder: String,
    label_id: Option<String>,
    status: String,
    total_bytes: i64,
    processed_bytes: i64,
    imported: i32,
    duplicates: i32,
    failed: i32,
}

struct Progress {
    offset: u64,
    imported: i32,
    duplicates: i32,
    failed: i32,
}

async fn save(db: &Db, id: &str, p: &Progress) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "UPDATE mail_imports SET processed_bytes = $2, imported = $3, duplicates = $4, failed = $5 WHERE id = $1 RETURNING status",
    )
    .bind(id)
    .bind(p.offset as i64)
    .bind(p.imported)
    .bind(p.duplicates)
    .bind(p.failed)
    .fetch_one(db)
    .await?)
}

async fn finish(db: &Db, id: &str, status: &str, error: Option<&str>) -> anyhow::Result<()> {
    sqlx::query("UPDATE mail_imports SET status = $2, error = $3, finished_at = $4 WHERE id = $1 AND status IN ('queued', 'running')")
        .bind(id)
        .bind(status)
        .bind(error)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(())
}

/// Runs an import job (see the module docs). Errors are retried by the queue; after the last
/// attempt the import is marked as failed.
pub async fn handle_job(ing: &Ingestor, queue: &Queue, job: &Job) -> anyhow::Result<()> {
    let payload = match job.decode::<ImportPayload>() {
        Ok(p) => p,
        Err(e) => {
            queue.fail(job, &e.to_string(), true).await?;
            return Ok(());
        }
    };
    match run(ing, queue, job, &payload.import_id).await {
        Ok(()) => queue.complete(job).await,
        Err(e) => {
            warn!(import = payload.import_id, attempt = job.attempts, error = %e, "mbox import failed");
            let last: bool = sqlx::query_scalar("SELECT attempts >= max_attempts FROM jobs WHERE id = $1")
                .bind(&job.id)
                .fetch_optional(&ing.db)
                .await?
                .unwrap_or(true);
            if last {
                finish(&ing.db, &payload.import_id, "failed", Some("The import stopped because of an internal error")).await?;
            }
            queue.fail(job, &e.to_string(), false).await
        }
    }
}

async fn run(ing: &Ingestor, queue: &Queue, job: &Job, id: &str) -> anyhow::Result<()> {
    let db = &ing.db;
    let Some(row) = sqlx::query_as::<_, ImportRow>(
        "SELECT user_id, blob_key, folder, label_id, status, total_bytes, processed_bytes, imported, duplicates, failed
         FROM mail_imports WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    else {
        return Ok(());
    };
    if !matches!(row.status.as_str(), "queued" | "running") {
        return Ok(());
    }
    let user: Option<(String, String)> =
        sqlx::query_as("SELECT email, mailbox_id FROM users WHERE id = $1").bind(&row.user_id).fetch_optional(db).await?;
    let Some((email, mailbox_id)) = user else {
        finish(db, id, "failed", Some("The user no longer exists")).await?;
        return Ok(());
    };
    sqlx::query("UPDATE mail_imports SET status = 'running', error = NULL WHERE id = $1").bind(id).execute(db).await?;
    let me = util::normalize_address(&email);

    let total = row.total_bytes.max(0) as u64;
    let offset = (row.processed_bytes.max(0) as u64).min(total);
    let mut progress = Progress { offset, imported: row.imported, duplicates: row.duplicates, failed: row.failed };
    let mut stream: crate::blob::ByteStream = if offset == 0 {
        ing.blobs.open(&row.blob_key, None).await?
    } else if offset >= total {
        Box::pin(futures_util::stream::empty())
    } else {
        ing.blobs.open(&row.blob_key, Some((offset, total - 1))).await?
    };
    let mut splitter = Splitter::new(offset);
    let mut since_save = 0usize;
    let mut last_save = Instant::now();
    let mut done = false;
    while !done {
        let pieces = match stream.next().await {
            Some(chunk) => splitter.push(&chunk?),
            None => {
                done = true;
                std::mem::replace(&mut splitter, Splitter::new(0)).finish().into_iter().collect()
            }
        };
        for piece in pieces {
            if let Some(reason) = import_one(ing, &row, &mailbox_id, &me, &piece, &mut progress).await? {
                progress.offset = piece.start;
                save(db, id, &progress).await?;
                finish(db, id, "failed", Some(reason)).await?;
                ing.events.mail(&mailbox_id);
                return Ok(());
            }
            progress.offset = piece.end;
            since_save += 1;
            if since_save >= CHECKPOINT_MESSAGES || last_save.elapsed() >= CHECKPOINT_EVERY {
                since_save = 0;
                last_save = Instant::now();
                let status = save(db, id, &progress).await?;
                queue.extend_lease(job).await?;
                ing.events.mail(&mailbox_id);
                if status == "cancelled" {
                    info!(import = id, "mbox import cancelled");
                    return Ok(());
                }
            }
        }
    }
    progress.offset = total;
    if save(db, id, &progress).await? != "cancelled" {
        finish(db, id, "done", None).await?;
    }
    ing.events.mail(&mailbox_id);
    info!(import = id, imported = progress.imported, duplicates = progress.duplicates, failed = progress.failed, "mbox import finished");
    Ok(())
}

/// Stores one message. `Some(reason)` stops the whole import (the mailbox is full).
async fn import_one(
    ing: &Ingestor,
    row: &ImportRow,
    mailbox_id: &str,
    me: &str,
    piece: &Piece,
    progress: &mut Progress,
) -> anyhow::Result<Option<&'static str>> {
    let Some(raw) = &piece.raw else {
        progress.failed += 1;
        return Ok(None);
    };
    let raw = clean_message(raw);
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let Some(p) = ingest::parse_mail(&raw) else {
        progress.failed += 1;
        return Ok(None);
    };
    if let Some(mid) = &p.message_id {
        let dup: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = $1 AND message_id = $2)")
            .bind(mailbox_id)
            .bind(mid)
            .fetch_one(&ing.db)
            .await?;
        if dup {
            progress.duplicates += 1;
            return Ok(None);
        }
    }
    if crate::quota::check(&ing.db, mailbox_id, Some(raw.len() as u64)).await? != crate::quota::Verdict::Ok {
        return Ok(Some("The mailbox reached its storage limit"));
    }
    let now = util::now();
    let received_at = p.sent_at.filter(|t| *t > 0 && *t <= now).unwrap_or(now);
    let sent = !me.is_empty() && p.from_addr == me;
    let folder: &'static str = if sent {
        "sent"
    } else if row.folder == "archive" {
        "archive"
    } else {
        "inbox"
    };
    let blob_key = ing.blobs.put(&raw).await?;
    let copy = InboundJob {
        blob_key,
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: "mbox-import".into(),
        envelope_from: p.from_addr.clone(),
        recipients: vec![],
        received_at,
        trusted: true,
    };
    // Authentication can't be checked after the fact: "none" (no warning, no green check).
    let verdict = AuthVerdict { spf: "none".into(), dkim: "none".into(), dmarc: "none".into() };
    let (_, thread_id) = ing
        .store(&copy, mailbox_id, &p, &verdict, &StoreOpts { folder, is_read: true, thread_hint: None })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(label) = &row.label_id {
        sqlx::query("INSERT INTO thread_labels (thread_id, label_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(&thread_id)
            .bind(label)
            .execute(&ing.db)
            .await?;
    }
    progress.imported += 1;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MBOX: &str = "From ana@example.com Mon Jan  1 10:00:00 2024\n\
From: Ana <ana@example.com>\n\
Subject: uno\n\
\n\
Hola\n\
>From here on, escaped\n\
>>From twice\n\
\n\
From bo@example.com Tue Jan  2 11:00:00 2024\n\
From: bo@example.com\n\
Subject: dos\n\
\n\
Adios\n\
From the body without a blank line before, not a separator\n\
\n";

    fn split_all(data: &[u8], chunk: usize, limit: usize) -> Vec<Piece> {
        let mut s = Splitter::with_limit(0, limit);
        let mut out = Vec::new();
        for c in data.chunks(chunk) {
            out.extend(s.push(c));
        }
        out.extend(s.finish());
        out
    }

    #[test]
    fn splits_regardless_of_chunk_size() {
        let whole = split_all(MBOX.as_bytes(), MBOX.len(), usize::MAX);
        assert_eq!(whole.len(), 2);
        for size in [1, 2, 3, 7, 64] {
            assert_eq!(split_all(MBOX.as_bytes(), size, usize::MAX), whole, "chunks of {size}");
        }
        let first = clean_message(whole[0].raw.as_ref().unwrap());
        assert_eq!(
            String::from_utf8(first).unwrap(),
            "From: Ana <ana@example.com>\nSubject: uno\n\nHola\nFrom here on, escaped\n>From twice\n"
        );
        let second = String::from_utf8(clean_message(whole[1].raw.as_ref().unwrap())).unwrap();
        assert!(second.starts_with("From: bo@example.com\n") && second.contains("From the body without"), "{second}");
        // Ranges cover the file without gaps: resuming at a piece's `end` is a message boundary.
        assert_eq!(whole[0].start, 0);
        assert_eq!(whole[0].end, whole[1].start);
        assert_eq!(whole[1].end, MBOX.len() as u64);
        let resumed = {
            let off = whole[1].start as usize;
            let mut s = Splitter::new(off as u64);
            let mut v = s.push(&MBOX.as_bytes()[off..]);
            v.extend(s.finish());
            v
        };
        assert_eq!(resumed, whole[1..]);
    }

    #[test]
    fn envelope_line_without_blank_line_and_crlf() {
        let data =
            "From a@x Mon Jan  1 10:00:00 2024\r\nSubject: a\r\n\r\nuno\r\nFrom b@x Tue Jan  2 11:00:00 2024\r\nSubject: b\r\n\r\ndos\r\n";
        let p = split_all(data.as_bytes(), 5, usize::MAX);
        assert_eq!(p.len(), 2);
        assert!(String::from_utf8_lossy(p[1].raw.as_ref().unwrap()).starts_with("From b@x"));
    }

    #[test]
    fn oversized_messages_are_dropped_but_counted() {
        let big = format!(
            "From a@x Mon Jan  1 10:00:00 2024\nSubject: big\n\n{}\n\nFrom b@x Mon Jan  1 10:00:00 2024\nSubject: small\n\nok\n",
            "x".repeat(10_000)
        );
        let p = split_all(big.as_bytes(), 100, 1000);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].raw, None);
        assert_eq!(p[0].end, p[1].start);
        assert!(p[1].raw.as_ref().unwrap().starts_with(b"From b@x"));
        // No file content: nothing.
        assert!(split_all(b"\n\n", 1, usize::MAX).is_empty());
    }
}
