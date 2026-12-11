//! Sender authentication: SPF, DKIM and DMARC, computed by us.
//!
//! Whatever the sender writes in `Authentication-Results` is worthless: the result is stored in
//! dedicated columns and is never read from the received headers.

use async_trait::async_trait;
use mail_auth::{AuthenticatedMessage, DmarcResult, MessageAuthenticator, SpfResult};
use mail_auth::{dmarc::verify::DmarcParameters, spf::verify::SpfParameters};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthVerdict {
    pub spf: String,
    pub dkim: String,
    pub dmarc: String,
}

impl AuthVerdict {
    pub fn none() -> Self {
        Self { spf: "none".into(), dkim: "none".into(), dmarc: "none".into() }
    }
}

pub struct AuthInput<'a> {
    pub raw: &'a [u8],
    pub remote_ip: IpAddr,
    pub helo: &'a str,
    pub envelope_from: &'a str,
}

#[async_trait]
pub trait Authenticator: Send + Sync + 'static {
    async fn verify(&self, input: AuthInput<'_>) -> AuthVerdict;
}

/// Verifies nothing. For tests and offline development.
pub struct NoAuth;

#[async_trait]
impl Authenticator for NoAuth {
    async fn verify(&self, _: AuthInput<'_>) -> AuthVerdict {
        AuthVerdict::none()
    }
}

/// Real verification against DNS (system resolver).
pub struct DnsAuth {
    inner: MessageAuthenticator,
    hostname: String,
}

impl DnsAuth {
    pub fn new(hostname: impl Into<String>) -> anyhow::Result<Self> {
        Ok(Self { inner: MessageAuthenticator::new_system_conf()?, hostname: hostname.into() })
    }
}

#[async_trait]
impl Authenticator for DnsAuth {
    async fn verify(&self, input: AuthInput<'_>) -> AuthVerdict {
        let Some(msg) = AuthenticatedMessage::parse(input.raw) else {
            return AuthVerdict { spf: "permerror".into(), dkim: "permerror".into(), dmarc: "permerror".into() };
        };
        let dkim = self.inner.verify_dkim(&msg).await;

        // Empty sender (bounces, `MAIL FROM:<>`): SPF is evaluated on the HELO identity.
        let spf = if input.envelope_from.is_empty() {
            self.inner.verify_spf(SpfParameters::verify_ehlo(input.remote_ip, input.helo, &self.hostname)).await
        } else {
            self.inner.verify_spf(SpfParameters::verify_mail_from(input.remote_ip, input.helo, &self.hostname, input.envelope_from)).await
        };
        let mail_from_domain = input.envelope_from.rsplit_once('@').map(|(_, d)| d).unwrap_or(input.helo).to_string();
        let dmarc = self
            .inner
            .verify_dmarc(
                DmarcParameters::new(&msg, &dkim, &mail_from_domain, &spf)
                    // Organizational domain (public suffix list) for relaxed alignment.
                    .with_domain_suffix_fn(|d| psl::domain_str(d).unwrap_or(d)),
            )
            .await;

        let dkim_result = if dkim.is_empty() {
            "none".to_string()
        } else if dkim.iter().any(|o| matches!(o.result(), mail_auth::DkimResult::Pass)) {
            "pass".to_string()
        } else {
            dkim[0].result().to_string()
        };
        let results = [dmarc.dkim_result(), dmarc.spf_result()];
        let dmarc_result = if results.iter().any(|r| matches!(r, DmarcResult::Pass)) {
            "pass"
        } else if results.iter().any(|r| matches!(r, DmarcResult::TempError(_))) {
            "temperror"
        } else if dmarc.dmarc_record().is_none() {
            // Without a published DMARC record there is no policy to apply.
            if results.iter().any(|r| matches!(r, DmarcResult::PermError(_))) { "permerror" } else { "none" }
        } else {
            // There is a record and neither DKIM nor SPF pass aligned: fail, whatever the policy (p=none included).
            "fail"
        }
        .to_string();
        AuthVerdict { spf: spf_str(spf.result()), dkim: dkim_result, dmarc: dmarc_result }
    }
}

fn spf_str(r: SpfResult) -> String {
    match r {
        SpfResult::Pass => "pass",
        SpfResult::Fail => "fail",
        SpfResult::SoftFail => "softfail",
        SpfResult::Neutral => "neutral",
        SpfResult::TempError => "temperror",
        SpfResult::PermError => "permerror",
        SpfResult::None => "none",
    }
    .to_string()
}
