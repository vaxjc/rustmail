//! Quién puede recibir correo aquí. Lo consulta el SMTP en RCPT TO para rechazar pronto (550).

use crate::{db::Db, util};

#[derive(Clone)]
pub struct Directory {
    db: Db,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RcptCheck {
    /// Se acepta y se entrega en estos buzones (uno para un usuario; varios para un alias o lista).
    Accept(Vec<String>),
    /// El dominio no es nuestro: no somos relay abierto.
    RelayDenied,
    /// El dominio es nuestro pero ni el buzón ni un alias existen (y no hay catch-all).
    UnknownUser,
}

impl Directory {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Orden: buzón exacto → alias → dirección de informes TLS-RPT → catch-all del dominio → rechazo.
    pub async fn check_recipient(&self, rcpt: &str) -> anyhow::Result<RcptCheck> {
        let addr = util::normalize_address(rcpt);
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM mailboxes WHERE address = ?")
                .bind(&addr)
                .fetch_optional(&self.db)
                .await?
        {
            return Ok(RcptCheck::Accept(vec![id]));
        }
        let alias: Vec<String> = sqlx::query_scalar(
            "SELECT u.mailbox_id FROM aliases a JOIN alias_targets t ON t.alias_id = a.id
             JOIN users u ON u.id = t.user_id WHERE a.address = ? ORDER BY u.email",
        )
        .bind(&addr)
        .fetch_all(&self.db)
        .await?;
        if !alias.is_empty() {
            return Ok(RcptCheck::Accept(alias));
        }
        // Alias aleatorios («Ocultar mi correo»): desactivado en modo «rechazar» → como si no existiera.
        match crate::hidden_alias::check_rcpt(&self.db, &addr).await? {
            Some(crate::hidden_alias::RcptDecision::Accept(mailbox)) => return Ok(RcptCheck::Accept(vec![mailbox])),
            Some(crate::hidden_alias::RcptDecision::Reject) => return Ok(RcptCheck::UnknownUser),
            None => {}
        }
        let Some(domain) = util::domain_of(&addr) else {
            return Ok(RcptCheck::UnknownUser);
        };
        // tlsrpt@<dominio>: informes TLS-RPT; los procesa el worker de entrada, sin buzón (ver mail_tls::tlsrpt).
        if addr.split('@').next() == Some(crate::mail_tls::tlsrpt::LOCAL_PART) {
            let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = ?)")
                .bind(&domain)
                .fetch_one(&self.db)
                .await?;
            if ours {
                return Ok(RcptCheck::Accept(vec![crate::mail_tls::tlsrpt::MAILBOX.to_string()]));
            }
        }
        let ours: Option<(String, Option<String>)> = sqlx::query_as(
            "SELECT d.id, u.mailbox_id FROM domains d LEFT JOIN users u ON u.id = d.catch_all_user_id WHERE d.name = ?",
        )
        .bind(&domain)
        .fetch_optional(&self.db)
        .await?;
        Ok(match ours {
            Some((_, Some(catch_all))) => RcptCheck::Accept(vec![catch_all]),
            Some((_, None)) => RcptCheck::UnknownUser,
            None => RcptCheck::RelayDenied,
        })
    }

    /// ¿Esta dirección ya es un buzón o un alias?
    pub async fn address_taken(&self, address: &str) -> anyhow::Result<bool> {
        let addr = util::normalize_address(address);
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE address = ?1) OR EXISTS (SELECT 1 FROM aliases WHERE address = ?1)
                 OR EXISTS (SELECT 1 FROM hidden_aliases WHERE address = ?1)",
        )
        .bind(&addr)
        .fetch_one(&self.db)
        .await?)
    }

    pub async fn domain_id(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT id FROM domains WHERE name = ?")
            .bind(name.trim().to_lowercase())
            .fetch_optional(&self.db)
            .await?)
    }

    /// Alta de dominio y buzón (para el CLI y los tests).
    pub async fn add_mailbox(&self, address: &str) -> anyhow::Result<String> {
        let addr = util::normalize_address(address);
        let domain = util::domain_of(&addr)
            .ok_or_else(|| anyhow::anyhow!("dirección inválida: {address}"))?;
        let now = util::now();
        sqlx::query("INSERT INTO domains (id, name, created_at) VALUES (?, ?, ?) ON CONFLICT(name) DO NOTHING")
            .bind(util::new_id("dom"))
            .bind(&domain)
            .bind(now)
            .execute(&self.db)
            .await?;
        let domain_id: String = sqlx::query_scalar("SELECT id FROM domains WHERE name = ?")
            .bind(&domain)
            .fetch_one(&self.db)
            .await?;
        let id = util::new_id("mbx");
        sqlx::query("INSERT INTO mailboxes (id, domain_id, address, created_at) VALUES (?, ?, ?, ?) ON CONFLICT(address) DO NOTHING")
            .bind(&id)
            .bind(&domain_id)
            .bind(&addr)
            .bind(now)
            .execute(&self.db)
            .await?;
        Ok(
            sqlx::query_scalar("SELECT id FROM mailboxes WHERE address = ?")
                .bind(&addr)
                .fetch_one(&self.db)
                .await?,
        )
    }
}
