//! TLS-RPT (RFC 8460): los remitentes que aplican MTA-STS o DANE mandan cada día un informe JSON
//! (normalmente comprimido con gzip) con las sesiones TLS que lograron y las que fallaron.
//!
//! Se publica `_smtp._tls.<dominio> TXT "v=TLSRPTv1; rua=mailto:tlsrpt@<dominio>"`. Esa dirección
//! la acepta RustMail sin buzón (ver `Directory::check_recipient`): el worker de entrada reconoce el
//! destinatario especial [`MAILBOX`], extrae los informes y los guarda resumidos en `tls_reports`.

use crate::{db::Db, util};
use flate2::read::GzDecoder;
use mail_parser::{MessageParser, MimeHeaders};
use serde::{Deserialize, Serialize};
use std::io::Read;

/// Parte local de la dirección de informes en cada dominio.
pub const LOCAL_PART: &str = "tlsrpt";
/// «Buzón» especial que devuelve el directorio para esa dirección.
pub const MAILBOX: &str = "__tlsrpt__";
/// Tamaño máximo de un informe descomprimido (defensa contra bombas gzip).
const MAX_JSON: u64 = 8 * 1024 * 1024;

pub fn address(domain: &str) -> String {
    format!("{LOCAL_PART}@{domain}")
}

pub fn txt_record(domain: &str) -> String {
    format!("v=TLSRPTv1; rua=mailto:{}", address(domain))
}

#[derive(Debug, Deserialize)]
struct RawReport {
    #[serde(rename = "organization-name", default)]
    organization_name: String,
    #[serde(rename = "date-range")]
    date_range: RawRange,
    #[serde(rename = "contact-info", default)]
    contact_info: Option<String>,
    #[serde(rename = "report-id", default)]
    report_id: String,
    #[serde(default)]
    policies: Vec<RawPolicyEntry>,
}

#[derive(Debug, Deserialize)]
struct RawRange {
    #[serde(rename = "start-datetime")]
    start: String,
    #[serde(rename = "end-datetime")]
    end: String,
}

#[derive(Debug, Deserialize)]
struct RawPolicyEntry {
    policy: RawPolicy,
    #[serde(default)]
    summary: RawSummary,
    #[serde(rename = "failure-details", default)]
    failure_details: Vec<RawFailure>,
}

#[derive(Debug, Deserialize)]
struct RawPolicy {
    #[serde(rename = "policy-type", default)]
    policy_type: String,
    #[serde(rename = "policy-domain", default)]
    policy_domain: String,
}

#[derive(Debug, Deserialize, Default)]
struct RawSummary {
    #[serde(rename = "total-successful-session-count", default)]
    success: i64,
    #[serde(rename = "total-failure-session-count", default)]
    failure: i64,
}

#[derive(Debug, Deserialize)]
struct RawFailure {
    #[serde(rename = "result-type", default)]
    result_type: String,
    #[serde(rename = "sending-mta-ip", default)]
    sending_mta_ip: Option<String>,
    #[serde(rename = "receiving-mx-hostname", default)]
    receiving_mx_hostname: Option<String>,
    #[serde(rename = "failed-session-count", default)]
    failed_session_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Failure {
    pub result_type: String,
    pub sending_mta_ip: Option<String>,
    pub receiving_mx: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PolicyResult {
    pub domain: String,
    /// `sts`, `tlsa` o `no-policy-found`.
    pub policy_type: String,
    pub success: i64,
    pub failure: i64,
    pub failures: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Report {
    pub org: String,
    pub report_id: String,
    pub contact: Option<String>,
    pub start: i64,
    pub end: i64,
    pub policies: Vec<PolicyResult>,
}

fn ts(s: &str) -> anyhow::Result<i64> {
    Ok(chrono::DateTime::parse_from_rfc3339(s.trim()).map_err(|e| anyhow::anyhow!("fecha inválida «{s}»: {e}"))?.timestamp())
}

/// Analiza el JSON de un informe.
pub fn parse_json(bytes: &[u8]) -> anyhow::Result<Report> {
    let r: RawReport = serde_json::from_slice(bytes).map_err(|e| anyhow::anyhow!("informe TLS-RPT inválido: {e}"))?;
    if r.report_id.trim().is_empty() {
        anyhow::bail!("informe TLS-RPT sin report-id");
    }
    Ok(Report {
        org: if r.organization_name.trim().is_empty() { "(sin nombre)".into() } else { r.organization_name.trim().to_string() },
        report_id: r.report_id.trim().to_string(),
        contact: r.contact_info.filter(|c| !c.trim().is_empty()),
        start: ts(&r.date_range.start)?,
        end: ts(&r.date_range.end)?,
        policies: r
            .policies
            .into_iter()
            .map(|p| PolicyResult {
                domain: p.policy.policy_domain.trim().trim_end_matches('.').to_ascii_lowercase(),
                policy_type: p.policy.policy_type,
                success: p.summary.success.max(0),
                failure: p.summary.failure.max(0),
                failures: p
                    .failure_details
                    .into_iter()
                    .map(|f| Failure {
                        result_type: f.result_type,
                        sending_mta_ip: f.sending_mta_ip,
                        receiving_mx: f.receiving_mx_hostname,
                        count: f.failed_session_count.max(0),
                    })
                    .collect(),
            })
            .collect(),
    })
}

/// JSON tal cual o comprimido con gzip (se detecta por la firma), con límite de tamaño.
pub fn decode_payload(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        GzDecoder::new(bytes).take(MAX_JSON + 1).read_to_end(&mut out)?;
        if out.len() as u64 > MAX_JSON {
            anyhow::bail!("informe TLS-RPT demasiado grande");
        }
        return Ok(out);
    }
    if bytes.len() as u64 > MAX_JSON {
        anyhow::bail!("informe TLS-RPT demasiado grande");
    }
    Ok(bytes.to_vec())
}

/// Informes contenidos en un correo: adjuntos `application/tlsrpt+gzip` / `+json` (o `.json[.gz]`).
pub fn extract(raw_mime: &[u8]) -> Vec<Report> {
    let Some(msg) = MessageParser::default().parse(raw_mime) else {
        return vec![];
    };
    let mut out = Vec::new();
    for part in msg.attachments() {
        let ct = part
            .content_type()
            .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")).to_ascii_lowercase())
            .unwrap_or_default();
        let name = part.attachment_name().unwrap_or("").to_ascii_lowercase();
        let looks = ct.starts_with("application/tlsrpt")
            || name.ends_with(".json.gz")
            || name.ends_with(".json")
            || (ct == "application/gzip" && name.ends_with(".gz"));
        if !looks {
            continue;
        }
        match decode_payload(part.contents()).and_then(|j| parse_json(&j)) {
            Ok(r) => out.push(r),
            Err(e) => tracing::warn!(error = %e, "adjunto TLS-RPT ilegible"),
        }
    }
    out
}

/// Guarda las políticas de dominios nuestros. Devuelve cuántas filas nuevas se guardaron.
pub async fn store(db: &Db, r: &Report) -> anyhow::Result<usize> {
    let mut n = 0;
    for p in &r.policies {
        let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = ?)").bind(&p.domain).fetch_one(db).await?;
        if !ours {
            continue;
        }
        let res = sqlx::query(
            "INSERT INTO tls_reports (id, domain, org_name, report_id, contact, start_at, end_at, policy_type,
                success_count, failure_count, failures, received_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(org_name, report_id, domain, policy_type) DO NOTHING",
        )
        .bind(util::new_id("tlr"))
        .bind(&p.domain)
        .bind(&r.org)
        .bind(&r.report_id)
        .bind(&r.contact)
        .bind(r.start)
        .bind(r.end)
        .bind(&p.policy_type)
        .bind(p.success)
        .bind(p.failure)
        .bind(serde_json::to_string(&p.failures)?)
        .bind(util::now())
        .execute(db)
        .await?;
        n += res.rows_affected() as usize;
    }
    Ok(n)
}

/// Extrae y guarda los informes de un correo dirigido a la dirección de TLS-RPT.
pub async fn ingest(db: &Db, raw_mime: &[u8]) -> anyhow::Result<usize> {
    let mut n = 0;
    for r in extract(raw_mime) {
        n += store(db, &r).await?;
    }
    Ok(n)
}

#[derive(Debug, Serialize)]
pub struct OrgSummary {
    pub org: String,
    pub reports: i64,
    pub success: i64,
    pub failure: i64,
    pub last_end: i64,
    /// Fallos por tipo (`certificate-expired`, `starttls-not-supported`…).
    pub failure_types: Vec<(String, i64)>,
}

#[derive(Debug, Serialize)]
pub struct RecentReport {
    pub id: String,
    pub domain: String,
    pub org: String,
    pub policy_type: String,
    pub start: i64,
    pub end: i64,
    pub success: i64,
    pub failure: i64,
    pub failures: Vec<Failure>,
}

/// Resumen por organización remitente de los informes recibidos desde `since`.
pub async fn summary(db: &Db, since: i64) -> anyhow::Result<(Vec<OrgSummary>, Vec<RecentReport>)> {
    type Row = (String, String, String, String, i64, i64, i64, i64, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, domain, org_name, policy_type, start_at, end_at, success_count, failure_count, failures
         FROM tls_reports WHERE end_at >= ? ORDER BY end_at DESC LIMIT 2000",
    )
    .bind(since)
    .fetch_all(db)
    .await?;
    let mut orgs: Vec<OrgSummary> = Vec::new();
    let mut recent = Vec::new();
    for (id, domain, org, policy_type, start, end, success, failure, failures) in rows {
        let failures: Vec<Failure> = serde_json::from_str(&failures).unwrap_or_default();
        let o = match orgs.iter_mut().position(|o| o.org == org) {
            Some(i) => &mut orgs[i],
            None => {
                orgs.push(OrgSummary { org: org.clone(), reports: 0, success: 0, failure: 0, last_end: 0, failure_types: vec![] });
                orgs.last_mut().expect("recién añadido")
            }
        };
        o.reports += 1;
        o.success += success;
        o.failure += failure;
        o.last_end = o.last_end.max(end);
        for f in &failures {
            match o.failure_types.iter_mut().find(|(t, _)| *t == f.result_type) {
                Some((_, n)) => *n += f.count,
                None => o.failure_types.push((f.result_type.clone(), f.count)),
            }
        }
        if recent.len() < 50 {
            recent.push(RecentReport { id, domain, org, policy_type, start, end, success, failure, failures });
        }
    }
    orgs.sort_by(|a, b| b.failure.cmp(&a.failure).then(b.success.cmp(&a.success)));
    for o in &mut orgs {
        o.failure_types.sort_by(|a, b| b.1.cmp(&a.1));
    }
    Ok((orgs, recent))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SAMPLE: &str = r#"{
      "organization-name": "Remitente Ejemplo S.A.",
      "date-range": {"start-datetime": "2026-12-01T00:00:00Z", "end-datetime": "2026-12-01T23:59:59Z"},
      "contact-info": "tls-informes@remitente.example",
      "report-id": "2026-12-01T00:00:00Z_empresa.com",
      "policies": [{
        "policy": {"policy-type": "sts", "policy-string": ["version: STSv1", "mode: testing"], "policy-domain": "empresa.com", "mx-host": ["mx.empresa.com"]},
        "summary": {"total-successful-session-count": 120, "total-failure-session-count": 3},
        "failure-details": [{"result-type": "certificate-expired", "sending-mta-ip": "198.51.100.7", "receiving-mx-hostname": "mx.empresa.com", "failed-session-count": 3}]
      }]
    }"#;

    #[test]
    fn parses_plain_and_gzip() {
        let r = parse_json(SAMPLE.as_bytes()).unwrap();
        assert_eq!(r.org, "Remitente Ejemplo S.A.");
        assert_eq!(r.policies[0].domain, "empresa.com");
        assert_eq!(r.policies[0].success, 120);
        assert_eq!(r.policies[0].failures[0].result_type, "certificate-expired");
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, SAMPLE.as_bytes()).unwrap();
        let z = gz.finish().unwrap();
        assert_eq!(parse_json(&decode_payload(&z).unwrap()).unwrap(), r);
        assert!(parse_json(b"{}").is_err());
        assert_eq!(txt_record("empresa.com"), "v=TLSRPTv1; rua=mailto:tlsrpt@empresa.com");
    }
}
