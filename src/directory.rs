//! Who can receive mail here. SMTP checks it at RCPT TO to reject early (550).

use crate::{db::Db, util};

#[derive(Clone)]
pub struct Directory {
    db: Db,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RcptCheck {
    /// Accepted and delivered to these mailboxes (one for a user; several for an alias or list).
    Accept(Vec<String>),
    /// The domain isn't ours: we are not an open relay.
    RelayDenied,
    /// The domain is ours but neither the mailbox nor an alias exists (and there's no catch-all).
    UnknownUser,
}

impl Directory {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Of the accepted mailboxes, those with room for a message of `incoming` bytes (see
    /// `crate::quota`). If none has room, the SMTP reply to refuse it: `452` if any is only full
    /// for now, `552` if the message can never fit.
    pub async fn with_room(&self, mailboxes: Vec<String>, incoming: Option<u64>) -> anyhow::Result<(Vec<String>, Option<&'static str>)> {
        let mut room = Vec::new();
        let mut refusal: Option<crate::quota::Verdict> = None;
        for m in mailboxes {
            match crate::quota::check(&self.db, &m, incoming).await? {
                crate::quota::Verdict::Ok => room.push(m),
                v => {
                    tracing::info!(mailbox = m, verdict = ?v, "mailbox over its storage quota: refused");
                    // Temporary wins: some mailbox may have room again later.
                    if refusal != Some(crate::quota::Verdict::Full) {
                        refusal = Some(v);
                    }
                }
            }
        }
        if room.is_empty()
            && let Some(v) = refusal
        {
            return Ok((room, v.smtp_reply()));
        }
        Ok((room, None))
    }

    /// Order: exact mailbox → alias → TLS-RPT report address → domain catch-all → reject.
    pub async fn check_recipient(&self, rcpt: &str) -> anyhow::Result<RcptCheck> {
        let addr = util::normalize_address(rcpt);
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM mailboxes WHERE address = $1").bind(&addr).fetch_optional(&self.db).await?
        {
            return Ok(RcptCheck::Accept(vec![id]));
        }
        let alias: Vec<String> = sqlx::query_scalar(
            "SELECT u.mailbox_id FROM aliases a JOIN alias_targets t ON t.alias_id = a.id
             JOIN users u ON u.id = t.user_id WHERE a.address = $1 ORDER BY u.email",
        )
        .bind(&addr)
        .fetch_all(&self.db)
        .await?;
        if !alias.is_empty() {
            return Ok(RcptCheck::Accept(alias));
        }
        // Random aliases ("Hide my email"): disabled in "reject" mode → as if it didn't exist.
        match crate::hidden_alias::check_rcpt(&self.db, &addr).await? {
            Some(crate::hidden_alias::RcptDecision::Accept(mailbox)) => return Ok(RcptCheck::Accept(vec![mailbox])),
            Some(crate::hidden_alias::RcptDecision::Reject) => return Ok(RcptCheck::UnknownUser),
            None => {}
        }
        let Some(domain) = util::domain_of(&addr) else {
            return Ok(RcptCheck::UnknownUser);
        };
        // tlsrpt@<domain>: TLS-RPT reports; processed by the inbound worker, no mailbox (see mail_tls::tlsrpt).
        if addr.split('@').next() == Some(crate::mail_tls::tlsrpt::LOCAL_PART) {
            let ours: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(&self.db).await?;
            if ours {
                return Ok(RcptCheck::Accept(vec![crate::mail_tls::tlsrpt::MAILBOX.to_string()]));
            }
        }
        // SRS addresses (bounces of forwarded mail) and the bounce address of auto-replies: no mailbox,
        // handled by the inbound worker (see crate::srs and crate::bounces).
        let local = addr.rsplit_once('@').map(|(l, _)| l).unwrap_or("");
        if crate::srs::is_srs(local) || crate::srs::is_bounce_local(local) {
            let ours: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(&self.db).await?;
            if ours {
                if crate::srs::is_bounce_local(local) {
                    return Ok(RcptCheck::Accept(vec![crate::bounces::MAILBOX.to_string()]));
                }
                let key = crate::srs::key(&self.db).await?;
                return Ok(match crate::srs::reverse(&key, &addr, util::now()) {
                    Some(_) => RcptCheck::Accept(vec![crate::srs::MAILBOX.to_string()]),
                    None => RcptCheck::UnknownUser,
                });
            }
        }
        let ours: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT d.id, u.mailbox_id FROM domains d LEFT JOIN users u ON u.id = d.catch_all_user_id WHERE d.name = $1")
                .bind(&domain)
                .fetch_optional(&self.db)
                .await?;
        Ok(match ours {
            Some((_, Some(catch_all))) => RcptCheck::Accept(vec![catch_all]),
            Some((_, None)) => RcptCheck::UnknownUser,
            None => RcptCheck::RelayDenied,
        })
    }

    /// Is this address already a mailbox or an alias?
    pub async fn address_taken(&self, address: &str) -> anyhow::Result<bool> {
        let addr = util::normalize_address(address);
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE address = $1) OR EXISTS (SELECT 1 FROM aliases WHERE address = $1)
                 OR EXISTS (SELECT 1 FROM hidden_aliases WHERE address = $1)",
        )
        .bind(&addr)
        .fetch_one(&self.db)
        .await?)
    }

    pub async fn domain_id(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT id FROM domains WHERE name = $1").bind(name.trim().to_lowercase()).fetch_optional(&self.db).await?)
    }

    /// Creates a domain and mailbox (for the CLI and tests).
    pub async fn add_mailbox(&self, address: &str) -> anyhow::Result<String> {
        let addr = util::normalize_address(address);
        let domain = util::domain_of(&addr).ok_or_else(|| anyhow::anyhow!("invalid address: {address}"))?;
        let now = util::now();
        sqlx::query("INSERT INTO domains (id, name, created_at) VALUES ($1, $2, $3) ON CONFLICT(name) DO NOTHING")
            .bind(util::new_id("dom"))
            .bind(&domain)
            .bind(now)
            .execute(&self.db)
            .await?;
        let domain_id: String = sqlx::query_scalar("SELECT id FROM domains WHERE name = $1").bind(&domain).fetch_one(&self.db).await?;
        let id = util::new_id("mbx");
        sqlx::query("INSERT INTO mailboxes (id, domain_id, address, created_at) VALUES ($1, $2, $3, $4) ON CONFLICT(address) DO NOTHING")
            .bind(&id)
            .bind(&domain_id)
            .bind(&addr)
            .bind(now)
            .execute(&self.db)
            .await?;
        Ok(sqlx::query_scalar("SELECT id FROM mailboxes WHERE address = $1").bind(&addr).fetch_one(&self.db).await?)
    }
}
