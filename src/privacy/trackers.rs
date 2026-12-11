//! Curated tracker list (`trackers.txt`, embedded in the binary).

use std::sync::OnceLock;

const LIST_TXT: &str = include_str!("trackers.txt");

#[derive(Debug, Default)]
pub struct TrackerList {
    domains: Vec<String>,
    /// (domain, path prefix). No domain: path fragment on any domain.
    paths: Vec<(Option<String>, String)>,
    params: Vec<String>,
    param_prefixes: Vec<String>,
}

pub fn list() -> &'static TrackerList {
    static L: OnceLock<TrackerList> = OnceLock::new();
    L.get_or_init(|| TrackerList::parse(LIST_TXT))
}

/// `host` is `domain` or one of its subdomains.
pub fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

impl TrackerList {
    pub fn parse(txt: &str) -> Self {
        let mut l = TrackerList::default();
        let mut section = "";
        for line in txt.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = match &line[1..line.len() - 1] {
                    // The Spanish names are those of older copies of the list.
                    "domains" | "dominios" => "d",
                    "paths" | "rutas" => "r",
                    "params" | "parametros" => "p",
                    _ => "",
                };
                continue;
            }
            let v = line.to_ascii_lowercase();
            match section {
                "d" => l.domains.push(v),
                "r" => match v.split_once('/') {
                    Some(("", _)) => l.paths.push((None, v)),
                    Some((d, p)) => l.paths.push((Some(d.to_string()), format!("/{p}"))),
                    None => {}
                },
                "p" => match v.strip_suffix('*') {
                    Some(prefix) => l.param_prefixes.push(prefix.to_string()),
                    None => l.params.push(v),
                },
                _ => {}
            }
        }
        l
    }

    /// If the (http/https) URL is a known tracker, returns the responsible domain.
    pub fn match_url(&self, url: &str) -> Option<String> {
        let (host, path) = split_url(url)?;
        if self.domains.iter().any(|d| host_matches(&host, d)) {
            return Some(host);
        }
        for (d, p) in &self.paths {
            let hit = match d {
                Some(d) => host_matches(&host, d) && path.starts_with(p.as_str()),
                None => path.contains(p.as_str()),
            };
            if hit {
                return Some(host);
            }
        }
        None
    }

    pub fn is_tracking_param(&self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        self.params.iter().any(|p| *p == n) || self.param_prefixes.iter().any(|p| n.starts_with(p.as_str()))
    }

    pub fn len(&self) -> usize {
        self.domains.len() + self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// (lowercase host without port, lowercase path without query) of an http(s) URL.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")).or_else(|| lower.strip_prefix("//"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    let host = host.trim_end_matches('.').to_string();
    let after = &rest[end..];
    let path_end = after.find(['?', '#']).unwrap_or(after.len());
    let path = if after.starts_with('/') { after[..path_end].to_string() } else { "/".to_string() };
    (!host.is_empty()).then_some((host, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_loads_and_matches() {
        let l = list();
        assert!(l.len() > 20);
        assert_eq!(l.match_url("https://mailtrack.io/trace/mail/abc.png").as_deref(), Some("mailtrack.io"));
        assert_eq!(l.match_url("https://x.us1.list-manage.com/track/open.php?u=1").as_deref(), Some("x.us1.list-manage.com"));
        assert!(l.match_url("https://x.us1.list-manage.com/images/logo.png").is_none());
        assert!(l.match_url("https://tienda.example/img/oferta.jpg").is_none());
        assert!(l.match_url("https://tienda.example/track/open?id=9").is_some());
        assert!(l.match_url("https://notmailtrack.io/a.png").is_none());
        // Analytics and ads: whole domains and specific paths on the main domain.
        assert_eq!(l.match_url("https://www.google-analytics.com/collect?v=1&t=event").as_deref(), Some("www.google-analytics.com"));
        assert_eq!(l.match_url("https://ad.doubleclick.net/ddm/ad/abc;ord=1").as_deref(), Some("ad.doubleclick.net"));
        assert!(l.match_url("https://googleads.g.doubleclick.net/pagead/viewthroughconversion/1/").is_some());
        assert!(l.match_url("https://www.googletagmanager.com/ns.html?id=GTM-1").is_some());
        assert!(l.match_url("https://www.google.com/pagead/1x1.gif").is_some());
        assert!(l.match_url("https://www.google.com/images/branding/logo.png").is_none());
        assert!(l.is_tracking_param("utm_source") && l.is_tracking_param("UTM_Campaign") && l.is_tracking_param("fbclid"));
        assert!(!l.is_tracking_param("id") && !l.is_tracking_param("page"));
    }

    #[test]
    fn split() {
        assert_eq!(split_url("https://User@Ejemplo.COM:8443/A/b?x#y"), Some(("ejemplo.com".into(), "/a/b".into())));
        assert_eq!(split_url("http://ejemplo.com?x=1"), Some(("ejemplo.com".into(), "/".into())));
        assert_eq!(split_url("mailto:a@b.c"), None);
    }
}
