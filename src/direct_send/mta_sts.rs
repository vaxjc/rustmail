//! Sending-side MTA-STS (RFC 8461): if the destination domain publishes an `enforce` policy,
//! mail is only delivered to the MX hosts it lists, with TLS and a valid certificate. Policies are
//! kept in `mta_sts_cache` until their `max_age`; if the TXT disappears the stored one keeps being used.

use super::net::Net;
use crate::{db::Db, util};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub id: String,
    /// enforce | testing | none
    pub mode: String,
    pub mx: Vec<String>,
    pub max_age: i64,
}

impl Policy {
    pub fn enforce(&self) -> bool {
        self.mode == "enforce"
    }

    /// Can this MX be used according to the policy?
    pub fn allows(&self, host: &str) -> bool {
        self.mx.iter().any(|p| mx_matches(p, host))
    }
}

/// `*.example.com` covers exactly one level (`mx1.example.com`, not `a.b.example.com`).
pub fn mx_matches(pattern: &str, host: &str) -> bool {
    let p = pattern.trim().trim_end_matches('.').to_ascii_lowercase();
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    match p.strip_prefix("*.") {
        Some(rest) => h.split_once('.').is_some_and(|(first, tail)| !first.is_empty() && tail == rest),
        None => p == h,
    }
}

/// Policy text (`version: STSv1`, `mode`, `mx`, `max_age`).
pub fn parse_policy(text: &str, id: &str) -> Result<Policy, String> {
    let mut version = None;
    let mut mode = None;
    let mut mx = Vec::new();
    let mut max_age = None;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        match k.trim() {
            "version" => version = Some(v.to_string()),
            "mode" => mode = Some(v.to_string()),
            "mx" => mx.push(v.to_ascii_lowercase()),
            "max_age" => max_age = v.parse::<i64>().ok(),
            _ => {}
        }
    }
    if version.as_deref() != Some("STSv1") {
        return Err("policy is not STSv1".into());
    }
    let mode = mode.filter(|m| matches!(m.as_str(), "enforce" | "testing" | "none")).ok_or("invalid policy mode")?;
    let max_age = max_age.ok_or("max_age is missing")?.clamp(0, 31_557_600);
    if mode != "none" && mx.is_empty() {
        return Err("policy lists no MX".into());
    }
    Ok(Policy { id: id.to_string(), mode, mx, max_age })
}

/// `v=STSv1; id=...` from the `_mta-sts.<domain>` TXT.
fn txt_id(records: &[String]) -> Option<String> {
    let sts: Vec<&String> = records.iter().filter(|t| t.trim().to_ascii_lowercase().starts_with("v=stsv1")).collect();
    if sts.len() != 1 {
        return None;
    }
    sts[0].split(';').find_map(|p| p.trim().strip_prefix("id=").map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

async fn cached(db: &Db, domain: &str) -> anyhow::Result<Option<Policy>> {
    let row: Option<(String, String, String, i64, i64)> =
        sqlx::query_as("SELECT policy_id, mode, mx, max_age, fetched_at FROM mta_sts_cache WHERE domain = $1")
            .bind(domain)
            .fetch_optional(db)
            .await?;
    Ok(row.and_then(|(id, mode, mx, max_age, fetched)| {
        (fetched + max_age > util::now()).then(|| Policy { id, mode, mx: serde_json::from_str(&mx).unwrap_or_default(), max_age })
    }))
}

/// Current policy for `domain`, or `None` if it publishes none.
pub async fn policy_for(db: &Db, net: &dyn Net, domain: &str) -> anyhow::Result<Option<Policy>> {
    let domain = domain.to_ascii_lowercase();
    let old = cached(db, &domain).await?;
    let Some(id) = net.txt(&format!("_mta-sts.{domain}")).await.ok().and_then(|t| txt_id(&t)) else {
        return Ok(old);
    };
    if old.as_ref().is_some_and(|p| p.id == id) {
        return Ok(old);
    }
    match net.mta_sts_policy(&domain).await.and_then(|t| parse_policy(&t, &id)) {
        Ok(p) => {
            sqlx::query(
                "INSERT INTO mta_sts_cache (domain, policy_id, mode, mx, max_age, fetched_at) VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT(domain) DO UPDATE SET policy_id = excluded.policy_id, mode = excluded.mode, mx = excluded.mx,
                     max_age = excluded.max_age, fetched_at = excluded.fetched_at",
            )
            .bind(&domain)
            .bind(&p.id)
            .bind(&p.mode)
            .bind(serde_json::to_string(&p.mx)?)
            .bind(p.max_age)
            .bind(util::now())
            .execute(db)
            .await?;
            Ok(Some(p))
        }
        Err(e) => {
            tracing::debug!(domain, error = e, "could not download the MTA-STS policy");
            Ok(old)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_and_parse() {
        assert!(mx_matches("*.ejemplo.com", "mx1.ejemplo.com"));
        assert!(!mx_matches("*.ejemplo.com", "a.b.ejemplo.com"));
        assert!(!mx_matches("*.ejemplo.com", "ejemplo.com"));
        assert!(mx_matches("mx.ejemplo.com.", "MX.ejemplo.com"));
        let p = parse_policy("version: STSv1\r\nmode: enforce\r\nmx: *.ejemplo.com\r\nmx: mx.otro.com\r\nmax_age: 86400\r\n", "1").unwrap();
        assert!(p.enforce() && p.allows("a.ejemplo.com") && p.allows("mx.otro.com") && !p.allows("mx.malo.com"));
        assert!(parse_policy("version: STSv1\nmode: enforce\nmax_age: 1\n", "1").is_err());
        assert_eq!(txt_id(&["v=STSv1; id=20261201".into()]).as_deref(), Some("20261201"));
        assert!(txt_id(&["v=STSv1; id=a".into(), "v=STSv1; id=b".into()]).is_none());
    }
}
