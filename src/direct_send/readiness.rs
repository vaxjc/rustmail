//! "Can this server send mail?": live checks before enabling direct
//! delivery (admin console, setup wizard and installer). Each one says what's going on and how to fix it.
//!
//! - Outbound port 25 (connects to the MX of some large mailbox providers, reads the greeting and closes: sends nothing).
//! - Public IP, A record for the server name, PTR (reverse DNS) that matches and is confirmed.
//! - Blocklists (Spamhaus ZEN, Barracuda, SpamCop, Mailspike) via DNS.
//! - Per domain: SPF that includes the IP, DKIM published and DMARC present.

use super::{
    DirectSettings, dkim,
    net::{DnsError, Net},
};
use crate::{
    db::Db,
    dns::{DnsRecord, Status},
    util,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
};

/// Domains whose MX is used to test port 25 (large mailbox providers, always online).
pub const PROBE_DOMAINS: [&str; 3] = ["outlook.com", "yahoo.com", "icloud.com"];

/// Blocklists queried: (zone, name, delisting website).
pub const DNSBLS: [(&str, &str, &str); 4] = [
    ("zen.spamhaus.org", "Spamhaus ZEN", "https://check.spamhaus.org/"),
    ("b.barracudacentral.org", "Barracuda", "https://www.barracudacentral.org/rbl/removal-request"),
    ("bl.spamcop.net", "SpamCop", "https://www.spamcop.net/bl.shtml"),
    ("bl.mailspike.net", "Mailspike", "https://mailspike.org/iplookup.html"),
];

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warn,
    Fail,
    /// Couldn't be checked (e.g. Spamhaus doesn't answer public resolvers).
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub status: Level,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Stable name of this result (e.g. `ptr.mismatch`) so the web app can show it in the user's language;
    /// `title`, `detail` and `fix` are the same thing in English, for the CLI and the API.
    pub code: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

/// Value for a placeholder of the translated text (`Sync`: it lives across DNS lookups).
type Param<'a> = &'a (dyn std::fmt::Display + Sync);

impl Check {
    fn tr(mut self, code: &str, params: &[(&str, Param<'_>)]) -> Self {
        self.code = code.into();
        self.params.extend(params.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        self
    }
}

/// Server provider, recognized by the generic name it gives its IPs, and where its panel sets the PTR.
pub struct Provider {
    pub name: &'static str,
    /// Endings of the PTR names it assigns by default.
    suffixes: &'static [&'static str],
    /// Path in its panel, with its own labels.
    pub steps: &'static str,
}

pub const PROVIDERS: [Provider; 7] = [
    Provider { name: "Contabo", suffixes: &["contaboserver.net"], steps: "Network → DNS Management → Reverse DNS Management" },
    Provider { name: "Hetzner", suffixes: &["your-server.de"], steps: "Server → Networking → Reverse DNS" },
    Provider {
        name: "OVHcloud",
        suffixes: &["ovh.net", "ovh.ca", "ovh.us"],
        steps: "Network → Public IP Addresses → IP → Reverse DNS → Configure",
    },
    Provider { name: "Vultr", suffixes: &["vultrusercontent.com", "vultr.com"], steps: "Instance → Settings → IPv4 → Reverse DNS" },
    Provider {
        name: "Akamai (Linode)",
        suffixes: &["linodeusercontent.com", "members.linode.com"],
        steps: "Linodes → Network → Edit RDNS",
    },
    Provider { name: "Hostinger", suffixes: &["hstgr.cloud"], steps: "VPS → Settings → IP address → Set PTR record" },
    Provider { name: "AWS", suffixes: &["amazonaws.com"], steps: "EC2 → Elastic IPs → Actions → Update reverse DNS" },
];

/// Provider that a PTR name belongs to, if it's still the generic one.
pub fn provider_of(ptr: &str) -> Option<&'static Provider> {
    let n = ptr.trim_end_matches('.').to_ascii_lowercase();
    PROVIDERS.iter().find(|p| p.suffixes.iter().any(|s| n.strip_suffix(s).is_some_and(|rest| rest.ends_with('.'))))
}

/// DNS record to create (or to request from the provider, in the case of the PTR).
#[derive(Debug, Clone, Serialize)]
pub struct DnsLine {
    pub kind: String,
    pub host: String,
    pub value: String,
    pub note: String,
    pub status: Level,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub ip: Option<String>,
    pub hostname: String,
    pub checks: Vec<Check>,
    pub records: Vec<DnsLine>,
    /// No failures at all ("not checkable" doesn't block).
    pub ready: bool,
    pub checked_at: i64,
}

pub struct Input<'a> {
    pub hostname: &'a str,
    pub domains: Vec<String>,
    pub settings: &'a DirectSettings,
    /// Test port 25 against the Internet (tests use the network double).
    pub probe_port25: bool,
    /// Also request the domains' MX (full RustMail receiving via SMTP).
    pub include_mx: bool,
}

fn check(id: impl Into<String>, title: impl Into<String>, status: Level, detail: impl Into<String>, fix: Option<String>) -> Check {
    Check { id: id.into(), title: title.into(), status, detail: detail.into(), fix, code: String::new(), params: BTreeMap::new() }
}

fn is_global_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || (o[0] == 100 && (64..128).contains(&o[1])))
}

fn is_global(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_v4(v4),
        IpAddr::V6(v6) => {
            !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// IP mail goes out with: the configured one, the source one, the route's or the server's A record.
async fn public_ip(net: &dyn Net, s: &DirectSettings, hostname: &str) -> (Option<IpAddr>, Check) {
    let title = "Server public IP";
    for (v, how) in [(&s.public_ip, "set in the settings"), (&s.bind_ipv4, "configured source IP")] {
        if let Ok(ip) = v.parse::<IpAddr>() {
            return (Some(ip), check("ip", title, Level::Ok, format!("{ip} ({how})."), None).tr("ip.ok", &[("ip", &ip)]));
        }
    }
    if let Some(ip) = net.local_ip().filter(|ip| is_global(*ip) && ip.is_ipv4()) {
        return (
            Some(ip),
            check("ip", title, Level::Ok, format!("{ip} (detected on the network interface)."), None).tr("ip.ok", &[("ip", &ip)]),
        );
    }
    let from_dns = net.ips(hostname).await.ok().and_then(|v| v.into_iter().find(|ip| ip.is_ipv4()));
    match from_dns {
        Some(ip) => (
            Some(ip),
            check(
                "ip",
                title,
                Level::Warn,
                format!(
                    "The server is behind NAT (e.g. Docker or a cloud with a private IP). Using {ip}, the one in the A record for {hostname}."
                ),
                Some("If that isn't the IP mail goes out with, enter it in \"Public IP\" in the direct sending settings.".into()),
            )
            .tr("ip.nat", &[("ip", &ip), ("host", &hostname)]),
        ),
        None => (
            None,
            check(
                "ip",
                title,
                Level::Fail,
                "Couldn't determine this server's public IP.",
                Some(format!("Create the A record for {hostname} or enter the IP in the direct sending settings.")),
            )
            .tr("ip.missing", &[("host", &hostname)]),
        ),
    }
}

/// IP mail goes out with (for the SPF proposed in Domains).
pub async fn sending_ip(net: &dyn Net, s: &DirectSettings, hostname: &str) -> Option<IpAddr> {
    public_ip(net, s, hostname).await.0
}

async fn port25(net: &dyn Net) -> Check {
    let title = "Outbound port 25";
    // MX of each test domain and then the probes at the same time (each can take 6 s).
    let mut hosts = Vec::new();
    for d in PROBE_DOMAINS {
        if let Ok(mut mx) = net.mx(d).await {
            if !mx.is_empty() {
                mx.sort_by_key(|(p, _)| *p);
                hosts.push(mx.remove(0).1);
            }
        }
    }
    let results = futures_util::future::join_all(hosts.iter().map(|h| net.probe_port25(h))).await;
    let mut errors = Vec::new();
    for (host, r) in hosts.iter().zip(results) {
        match r {
            Ok(banner) if banner.starts_with("220") => {
                return check(
                    "port25",
                    title,
                    Level::Ok,
                    format!("Open: {host} answered \"{}\".", util::truncate_chars(&banner, 80)),
                    None,
                )
                .tr("port25.open", &[("host", host)]);
            }
            Ok(banner) => errors.push(format!("{host}: unexpected response \"{}\"", util::truncate_chars(&banner, 60))),
            Err(e) => errors.push(format!("{host}: {e}")),
        }
    }
    let (code, joined) = (if errors.is_empty() { "port25.untested" } else { "port25.blocked" }, errors.join("; "));
    check(
        "port25",
        title,
        Level::Fail,
        if errors.is_empty() { "Couldn't test it (is DNS working?).".to_string() } else { format!("Looks blocked. {joined}") },
        Some(
            "Many providers (especially the large clouds) block outbound port 25. Ask your provider to open it \
             (usually through a support form) or use a sending service such as Amazon SES."
                .into(),
        ),
    )
    .tr(code, &[("errors", &joined)])
}

async fn forward(net: &dyn Net, hostname: &str, ip: IpAddr) -> Check {
    let title = format!("A record for {hostname}");
    match net.ips(hostname).await {
        Ok(v) if v.contains(&ip) => {
            check("a", title, Level::Ok, format!("{hostname} points to {ip}."), None).tr("a.ok", &[("host", &hostname), ("ip", &ip)])
        }
        Ok(v) if !v.is_empty() => {
            let found = v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            check(
                "a",
                title,
                Level::Fail,
                format!("{hostname} points to {found}, not to {ip}."),
                Some(format!("Change the A record for {hostname} to {ip}.")),
            )
            .tr("a.mismatch", &[("host", &hostname), ("ip", &ip), ("found", &found)])
        }
        _ => {
            check("a", title, Level::Fail, format!("{hostname} doesn't resolve."), Some(format!("Create the A record {hostname} → {ip}.")))
                .tr("a.missing", &[("host", &hostname), ("ip", &ip)])
        }
    }
}

async fn ptr(net: &dyn Net, hostname: &str, ip: IpAddr) -> Check {
    let title = "Reverse DNS (PTR)";
    let generic = format!(
        "The PTR isn't created in your DNS (Cloudflare, your registrar…): only the company that owns the IP, your VPS provider, can change it. \
         In their dashboard it's usually called \"Reverse DNS\" or \"rDNS\". Set {hostname} for the IP {ip}."
    );
    let fix = Some(generic.clone());
    let base: [(&str, Param<'_>); 2] = [("host", &hostname), ("ip", &ip)];
    let names = match net.ptr(ip).await {
        Ok(v) => v,
        Err(DnsError::Temporary(e)) => {
            return check("ptr", title, Level::Unknown, format!("Couldn't look it up: {e}"), fix).tr("ptr.unknown", &base);
        }
        Err(DnsError::NxDomain) => vec![],
    };
    let want = hostname.trim_end_matches('.').to_ascii_lowercase();
    let names: Vec<String> = names.into_iter().map(|n| n.trim_end_matches('.').to_ascii_lowercase()).collect();
    if names.is_empty() {
        return check(
            "ptr",
            title,
            Level::Fail,
            format!("The IP {ip} has no PTR. Large mailbox providers reject or send to spam mail from IPs without a PTR."),
            fix,
        )
        .tr("ptr.missing", &base);
    }
    if !names.contains(&want) {
        let found = names.join(", ");
        let provider = names.iter().find_map(|n| provider_of(n));
        let fix = match provider {
            Some(p) => Some(format!(
                "{generic} This IP belongs to {}: in its dashboard, {}. If the IP isn't listed there, the server is in another {} account.",
                p.name, p.steps, p.name
            )),
            None => fix,
        };
        let c = check("ptr", title, Level::Fail, format!("The PTR for {ip} is {found}, but the server introduces itself as {want}."), fix)
            .tr("ptr.mismatch", &base)
            .tr("ptr.mismatch", &[("found", &found)]);
        return match provider {
            Some(p) => c.tr("ptr.mismatch", &[("provider", &p.name), ("steps", &p.steps)]),
            None => c,
        };
    }
    match net.ips(&want).await {
        Ok(v) if v.contains(&ip) => {
            check("ptr", title, Level::Ok, format!("{ip} → {want} → {ip} (confirmed both ways)."), None).tr("ptr.ok", &base)
        }
        _ => check(
            "ptr",
            title,
            Level::Warn,
            format!("The PTR is {want}, but {want} doesn't point back to {ip}."),
            Some(format!("Create the A record {want} → {ip}.")),
        )
        .tr("ptr.unconfirmed", &base),
    }
}

fn reverse_v4(ip: Ipv4Addr) -> String {
    let o = ip.octets();
    format!("{}.{}.{}.{}", o[3], o[2], o[1], o[0])
}

async fn blocklists(net: &dyn Net, ip: IpAddr) -> Check {
    let title = "Blocklists (DNSBL)";
    let IpAddr::V4(v4) = ip else {
        return check("dnsbl", title, Level::Unknown, "Only IPv4 is checked.", None).tr("dnsbl.v6", &[]);
    };
    let mut listed = Vec::new();
    let mut unknown = Vec::new();
    let mut clean = Vec::new();
    for (zone, name, url) in DNSBLS {
        match net.a(&format!("{}.{zone}", reverse_v4(v4))).await {
            Err(DnsError::NxDomain) => clean.push(name),
            Ok(v) if v.is_empty() => clean.push(name),
            // Spamhaus answers 127.255.255.x when the query comes through a public resolver or without permission.
            Ok(v) if v.iter().all(|a| a.octets()[..3] == [127, 255, 255]) => {
                unknown.push(format!("{name} (doesn't answer public resolvers: use your own resolver to check it)"))
            }
            Ok(v) if v.iter().any(|a| a.octets()[0] == 127) => listed.push(format!("{name} ({url})")),
            Ok(_) => unknown.push(format!("{name} (odd response)")),
            Err(DnsError::Temporary(e)) => unknown.push(format!("{name} ({e})")),
        }
    }
    if !listed.is_empty() {
        return check(
            "dnsbl",
            title,
            Level::Fail,
            if unknown.is_empty() { format!("The IP {ip} is listed on: {}.", listed.join(", ")) } else { format!("The IP {ip} is listed on: {}. Not checked: {}.", listed.join(", "), unknown.join("; ")) },
            Some("Request delisting on each list's website (usually immediate if the IP is new and clean). If it isn't granted, ask the provider for another IP or use a sending service.".into()),
        )
        .tr("dnsbl.listed", &[("ip", &ip), ("lists", &listed.join(", "))]);
    }
    if !unknown.is_empty() {
        return check(
            "dnsbl",
            title,
            Level::Unknown,
            format!(
                "Clean on {}. Not checked: {}.",
                if clean.is_empty() { "none".to_string() } else { clean.join(", ") },
                unknown.join("; ")
            ),
            None,
        )
        .tr(
            "dnsbl.partial",
            &[("clean", &if clean.is_empty() { "—".to_string() } else { clean.join(", ") }), ("unknown", &unknown.join("; "))],
        );
    }
    check("dnsbl", title, Level::Ok, format!("{ip} isn't listed on {}.", clean.join(", ")), None)
        .tr("dnsbl.ok", &[("ip", &ip), ("lists", &clean.join(", "))])
}

/// Does the published SPF authorize `ip`? Understands ip4/ip6, a, mx, include and redirect (up to 3 levels).
fn spf_allows<'a>(
    net: &'a dyn Net,
    domain: &'a str,
    ip: IpAddr,
    depth: u8,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<bool>> + Send + 'a>> {
    Box::pin(async move {
        if depth > 3 {
            return None;
        }
        let txt = net.txt(domain).await.ok()?;
        let spf: Vec<&String> = txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).collect();
        if spf.len() != 1 {
            return Some(false);
        }
        for term in spf[0].split_whitespace().skip(1) {
            let t = term.trim_start_matches(['+', '~', '?']);
            if term.starts_with('-') {
                continue;
            }
            let lower = t.to_ascii_lowercase();
            let (mech, arg) =
                lower.split_once([':', '=']).map(|(m, a)| (m.to_string(), Some(a.to_string()))).unwrap_or((lower.clone(), None));
            let hit = match mech.as_str() {
                "ip4" | "ip6" => arg.as_deref().is_some_and(|a| cidr_contains(a, ip)),
                "a" => net.ips(arg.as_deref().unwrap_or(domain)).await.is_ok_and(|v| v.contains(&ip)),
                "mx" => {
                    let mut found = false;
                    for (_, h) in net.mx(arg.as_deref().unwrap_or(domain)).await.unwrap_or_default() {
                        if net.ips(&h).await.is_ok_and(|v| v.contains(&ip)) {
                            found = true;
                            break;
                        }
                    }
                    found
                }
                "include" | "redirect" => match &arg {
                    Some(a) => spf_allows(net, a, ip, depth + 1).await == Some(true),
                    None => false,
                },
                _ => false,
            };
            if hit {
                return Some(true);
            }
        }
        Some(false)
    })
}

fn cidr_contains(spec: &str, ip: IpAddr) -> bool {
    let (addr, bits) = spec.split_once('/').map(|(a, b)| (a, b.parse::<u32>().ok())).unwrap_or((spec, None));
    match (addr.parse::<IpAddr>(), ip) {
        (Ok(IpAddr::V4(net)), IpAddr::V4(ip)) => {
            let b = bits.unwrap_or(32).min(32);
            let mask = if b == 0 { 0 } else { u32::MAX << (32 - b) };
            u32::from(net) & mask == u32::from(ip) & mask
        }
        (Ok(IpAddr::V6(net)), IpAddr::V6(ip)) => {
            let b = bits.unwrap_or(128).min(128);
            let mask = if b == 0 { 0 } else { u128::MAX << (128 - b) };
            u128::from(net) & mask == u128::from(ip) & mask
        }
        _ => false,
    }
}

/// Proposed SPF value: the published one with `ip4:` added, or a new one.
pub fn spf_value(existing: &[String], ip: IpAddr, with_mx: bool) -> String {
    let mech = if ip.is_ipv4() { format!("ip4:{ip}") } else { format!("ip6:{ip}") };
    let current: Vec<&String> = existing.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).collect();
    if let [one] = current.as_slice() {
        if one.split_whitespace().any(|w| w.eq_ignore_ascii_case(&mech)) {
            return one.to_string();
        }
        let mut words: Vec<String> = one.split_whitespace().map(str::to_string).collect();
        let pos = words
            .iter()
            .position(|w| w.to_ascii_lowercase().ends_with("all") || w.to_ascii_lowercase().starts_with("redirect="))
            .unwrap_or(words.len());
        words.insert(pos, mech);
        return words.join(" ");
    }
    if with_mx { format!("v=spf1 mx {mech} ~all") } else { format!("v=spf1 {mech} ~all") }
}

fn norm(s: &str) -> String {
    s.split(';')
        .map(|p| p.split_whitespace().collect::<String>().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(";")
}

/// Is the key's DKIM TXT published? (compares the public key, ignoring whitespace).
pub async fn dkim_published(net: &dyn Net, key: &dkim::DkimKey) -> Option<bool> {
    let txt = match net.txt(&key.dns_host()).await {
        Ok(t) => t,
        Err(DnsError::NxDomain) => return Some(false),
        Err(_) => return None,
    };
    let want = norm(&key.dns_value());
    let p = |s: &str| s.split(';').find_map(|x| x.trim().strip_prefix("p=").map(|v| v.split_whitespace().collect::<String>()));
    Some(txt.iter().any(|t| norm(t) == want || p(t) == Some(key.public_key.clone())))
}

#[allow(clippy::too_many_arguments)]
async fn domain_checks(
    db: &Db,
    net: &dyn Net,
    domain: &str,
    hostname: &str,
    ip: Option<IpAddr>,
    include_mx: bool,
    checks: &mut Vec<Check>,
    records: &mut Vec<DnsLine>,
) -> anyhow::Result<()> {
    if include_mx {
        let mx = net.mx(domain).await.unwrap_or_default();
        let ok = mx.iter().any(|(_, h)| h.trim_end_matches('.').eq_ignore_ascii_case(hostname));
        records.push(DnsLine {
            kind: "MX".into(),
            host: domain.into(),
            value: hostname.into(),
            note: "Priority 10. Mail for this domain arrives at this server.".into(),
            status: if ok { Level::Ok } else { Level::Fail },
        });
    }
    let txt = net.txt(domain).await.unwrap_or_default();
    if let Some(ip) = ip {
        let ok = spf_allows(net, domain, ip, 0).await;
        let value = spf_value(&txt, ip, include_mx);
        let status = match ok {
            Some(true) => Level::Ok,
            None => Level::Unknown,
            Some(false) => Level::Fail,
        };
        let spf_count = txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).count();
        let code = match (status, spf_count) {
            (Level::Ok, _) => "spf.ok",
            (_, 0) => "spf.missing",
            (_, n) if n > 1 => "spf.multiple",
            _ => "spf.mismatch",
        };
        let detail = match (status, spf_count) {
            (Level::Ok, _) => format!("The SPF for {domain} authorizes {ip}."),
            (_, 0) => format!("{domain} has no SPF record."),
            (_, n) if n > 1 => format!("{domain} has {n} SPF records; there must be only one."),
            _ => format!("The SPF for {domain} doesn't include the IP {ip}."),
        };
        checks.push(
            check(
                format!("spf:{domain}"),
                format!("SPF for {domain}"),
                status,
                detail,
                (status != Level::Ok).then(|| format!("Publish this TXT on {domain}: {value}")),
            )
            .tr(code, &[("domain", &domain), ("ip", &ip), ("count", &spf_count), ("value", &value)]),
        );
        records.push(DnsLine {
            kind: "TXT".into(),
            host: domain.into(),
            value,
            note: "SPF: authorizes this server to send with your domain (only one per domain).".into(),
            status,
        });
    }
    let keys = dkim::keys_for(db, domain).await?;
    if keys.is_empty() {
        checks.push(
            check(
                format!("dkim:{domain}"),
                format!("DKIM for {domain}"),
                Level::Warn,
                "There's no DKIM key for this domain yet.",
                Some("Generate the key in Admin → Sending and receiving → DKIM signing.".into()),
            )
            .tr("dkim.nokey", &[("domain", &domain)]),
        );
    }
    // The most recent of each algorithm.
    let mut shown = Vec::new();
    for k in keys.iter() {
        if shown.contains(&k.algorithm) {
            continue;
        }
        shown.push(k.algorithm.clone());
        let published = dkim_published(net, k).await;
        if k.algorithm == "ed25519" && published == Some(true) && !k.active {
            dkim::set_active(db, &k.id, true).await?;
        }
        if k.algorithm == "rsa" && published == Some(true) && !k.active {
            // Rotation: the new key is already published; it takes over signing.
            dkim::set_active(db, &k.id, true).await?;
        }
        let status = match published {
            Some(true) => Level::Ok,
            None => Level::Unknown,
            Some(false) if k.algorithm == "ed25519" => Level::Warn,
            Some(false) => Level::Fail,
        };
        if k.algorithm == "rsa" {
            checks.push(check(
                format!("dkim:{domain}"),
                format!("DKIM for {domain}"),
                status,
                match status {
                    Level::Ok => format!("Published at {}.", k.dns_host()),
                    Level::Unknown => format!("Couldn't look up {} right now.", k.dns_host()),
                    _ => format!("The TXT {} is missing.", k.dns_host()),
                },
                (status == Level::Fail).then(|| "Copy the TXT record from the list below to your DNS provider. We sign anyway, but without the key published the signature isn't valid.".into()),
            )
            .tr(
                match status {
                    Level::Ok => "dkim.ok",
                    Level::Unknown => "dkim.unknown",
                    _ => "dkim.missing",
                },
                &[("domain", &domain), ("host", &k.dns_host())]));
        }
        records.push(DnsLine {
            kind: "TXT".into(),
            host: k.dns_host(),
            value: k.dns_value(),
            note: if k.algorithm == "rsa" {
                "DKIM (RSA-2048): signs your messages. Essential.".into()
            } else {
                "DKIM (Ed25519): additional, more modern signature. Optional; it starts being used as soon as you publish it.".into()
            },
            status,
        });
    }

    let dmarc = net.txt(&format!("_dmarc.{domain}")).await.unwrap_or_default();
    let has = dmarc.iter().any(|t| t.to_ascii_lowercase().starts_with("v=dmarc1"));
    let status = if has { Level::Ok } else { Level::Fail };
    let found = dmarc.iter().find(|t| t.to_ascii_lowercase().starts_with("v=dmarc1")).cloned().unwrap_or_default();
    checks.push(
        check(
            format!("dmarc:{domain}"),
            format!("DMARC for {domain}"),
            status,
            if has { format!("Published: {found}") } else { "There's no DMARC record. Large mailbox providers require it.".into() },
            (!has).then(|| format!("Create the TXT _dmarc.{domain} with: v=DMARC1; p=none; adkim=r; aspf=r")),
        )
        .tr(if has { "dmarc.ok" } else { "dmarc.missing" }, &[("domain", &domain), ("value", &found)]),
    );
    records.push(DnsLine {
        kind: "TXT".into(),
        host: format!("_dmarc.{domain}"),
        value: dmarc
            .into_iter()
            .find(|t| t.to_ascii_lowercase().starts_with("v=dmarc1"))
            .unwrap_or_else(|| "v=DMARC1; p=none; adkim=r; aspf=r".into()),
        note: "DMARC: start with p=none; when SPF and DKIM have passed for a few weeks, raise it to p=quarantine.".into(),
        status,
    });
    Ok(())
}

/// Runs all the checks.
pub async fn run(db: &Db, net: &dyn Net, input: Input<'_>) -> anyhow::Result<Report> {
    let hostname = input.hostname.trim_end_matches('.').to_ascii_lowercase();
    let mut checks = Vec::new();
    let mut records = Vec::new();
    if input.probe_port25 {
        checks.push(port25(net).await);
    }
    let (ip, ipcheck) = public_ip(net, input.settings, &hostname).await;
    checks.push(ipcheck);
    let ehlo = input.settings.ehlo(&hostname).to_ascii_lowercase();
    if let Some(ip) = ip {
        checks.push(forward(net, &ehlo, ip).await);
        checks.push(ptr(net, &ehlo, ip).await);
        checks.push(blocklists(net, ip).await);
        let a_ok = net.ips(&ehlo).await.is_ok_and(|v| v.contains(&ip));
        records.push(DnsLine {
            kind: "A".into(),
            host: ehlo.clone(),
            value: ip.to_string(),
            note: "Mail server name → its IP.".into(),
            status: if a_ok { Level::Ok } else { Level::Fail },
        });
        let ptr_ok = checks.iter().any(|c| c.id == "ptr" && c.status == Level::Ok);
        records.push(DnsLine {
            kind: "PTR".into(),
            host: ip.to_string(),
            value: ehlo.clone(),
            note: "Reverse DNS: request it from your VPS provider (\"Reverse DNS\"/\"rDNS\" panel); it doesn't go in your DNS.".into(),
            status: if ptr_ok { Level::Ok } else { Level::Fail },
        });
    }
    if ip.is_some_and(|i| i.is_ipv6()) || input.settings.ip_family != super::IpFamily::Ipv4 {
        checks.push(
            check(
                "ipv6",
                "IPv6",
                Level::Warn,
                "You also send over IPv6.",
                Some("Each outbound IPv6 needs its own PTR and must be in the SPF; otherwise, leave it on \"IPv4 only\".".into()),
            )
            .tr("ipv6.on", &[]),
        );
    }
    for d in &input.domains {
        domain_checks(db, net, d, &hostname, ip, input.include_mx, &mut checks, &mut records).await?;
    }
    let ready = !checks.iter().any(|c| c.status == Level::Fail);
    Ok(Report { ip: ip.map(|i| i.to_string()), hostname, checks, records, ready, checked_at: util::now() })
}

/// For Admin → Domains in direct mode: our own DKIM (TXT) instead of the "provider's" one
/// and the SPF with this server's IP.
pub async fn adjust_domain_records(
    db: &Db,
    net: &dyn Net,
    domain: &str,
    ip: Option<IpAddr>,
    records: &mut Vec<DnsRecord>,
) -> anyhow::Result<()> {
    let keys = dkim::ensure_keys(db, domain).await?;
    let mut dkim_records = Vec::new();
    let mut seen = Vec::new();
    for k in &keys {
        if seen.contains(&k.algorithm) {
            continue;
        }
        seen.push(k.algorithm.clone());
        let published = dkim_published(net, k).await;
        let found = net.txt(&k.dns_host()).await.unwrap_or_default();
        dkim_records.push(DnsRecord {
            purpose: "dkim",
            kind: "TXT",
            host: k.dns_host(),
            value: k.dns_value(),
            priority: None,
            status: match published {
                Some(true) => Status::Ok,
                _ if k.algorithm == "ed25519" => Status::Optional,
                _ if found.is_empty() => Status::Missing,
                _ => Status::Mismatch,
            },
            found,
            note: Some(if k.algorithm == "rsa" {
                "This server's DKIM key (direct delivery). If your DNS panel requires it, split the value into 255-character chunks.".into()
            } else {
                "Additional Ed25519 signature (optional).".into()
            }),
        });
    }
    if let Some(pos) = records.iter().position(|r| r.purpose == "dkim") {
        records.splice(pos..=pos, dkim_records);
    } else {
        records.extend(dkim_records);
    }
    if let (Some(ip), Some(spf)) = (ip, records.iter_mut().find(|r| r.purpose == "spf")) {
        spf.value = spf_value(&spf.found, ip, false);
        let ok = spf_allows(net, domain, ip, 0).await == Some(true);
        spf.status = if ok {
            Status::Ok
        } else if spf.found.is_empty() {
            Status::Missing
        } else {
            Status::Mismatch
        };
        spf.note = Some(format!("Direct delivery: the SPF must authorize this server's IP ({ip})."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spf_and_cidr() {
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        assert!(cidr_contains("203.0.113.0/24", ip));
        assert!(!cidr_contains("203.0.114.0/24", ip));
        assert!(cidr_contains("203.0.113.5", ip));
        assert_eq!(
            spf_value(&["v=spf1 include:amazonses.com ~all".into()], ip, false),
            "v=spf1 include:amazonses.com ip4:203.0.113.5 ~all"
        );
        assert_eq!(spf_value(&[], ip, true), "v=spf1 mx ip4:203.0.113.5 ~all");
        assert_eq!(spf_value(&["v=spf1 ip4:203.0.113.5 -all".into()], ip, false), "v=spf1 ip4:203.0.113.5 -all");
        assert_eq!(provider_of("vmi123.contaboserver.net.").map(|p| p.name), Some("Contabo"));
        assert_eq!(provider_of("static.5.113.0.203.clients.your-server.de").map(|p| p.name), Some("Hetzner"));
        assert!(provider_of("notcontaboserver.net").is_none() && provider_of("mail.example.com").is_none());
        assert_eq!(reverse_v4("1.2.3.4".parse().unwrap()), "4.3.2.1");
        assert!(
            !is_global("10.0.0.1".parse().unwrap())
                && !is_global("100.64.1.1".parse().unwrap())
                && is_global("203.0.113.5".parse().unwrap())
        );
    }
}
