//! Links without tracking parameters (`utm_*`, `fbclid`, `mc_eid`…).
//!
//! Touches as little as possible: only the `name=value` pairs of the query (and of the fragment, if it
//! looks like a query) whose name is on the list are removed; the rest of the URL stays byte for byte the same.

use super::trackers;

/// Returns the clean URL and how many parameters were removed. Only touches http/https URLs.
pub fn strip_tracking_params(href: &str) -> (String, usize) {
    let lower = href.trim_start().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return (href.to_string(), 0);
    }
    let list = trackers::list();
    let (before_hash, fragment) = match href.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (href, None),
    };
    let (base, query) = match before_hash.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (before_hash, None),
    };
    let mut removed = 0;
    let mut filter = |q: &str| -> String {
        q.split('&')
            .filter(|pair| {
                if pair.is_empty() {
                    return false;
                }
                let name = pair.split('=').next().unwrap_or("");
                let drop = list.is_tracking_param(&percent_decode(name));
                if drop {
                    removed += 1;
                }
                !drop
            })
            .collect::<Vec<_>>()
            .join("&")
    };
    let mut out = base.to_string();
    if let Some(q) = query {
        let q = filter(q);
        if !q.is_empty() {
            out.push('?');
            out.push_str(&q);
        }
    }
    if let Some(f) = fragment {
        // Some newsletters use `#utm_source=…`; a normal anchor (`#section`) is left alone.
        let f2 = if f.contains('=') && !f.contains('/') { filter(f) } else { f.to_string() };
        if !f2.is_empty() {
            out.push('#');
            out.push_str(&f2);
        }
    }
    if removed == 0 {
        return (href.to_string(), 0);
    }
    (out, removed)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_tracking() {
        let (u, n) = strip_tracking_params("https://tienda.example/p?id=7&utm_source=boletin&utm_medium=email&fbclid=abc");
        assert_eq!((u.as_str(), n), ("https://tienda.example/p?id=7", 3));
        let (u, n) = strip_tracking_params("https://tienda.example/p?utm_campaign=x");
        assert_eq!((u.as_str(), n), ("https://tienda.example/p", 1));
        let (u, n) = strip_tracking_params("https://tienda.example/p?a=1&b=2#seccion");
        assert_eq!((u.as_str(), n), ("https://tienda.example/p?a=1&b=2#seccion", 0));
        let (u, n) = strip_tracking_params("https://tienda.example/p?gclid=1&mc_eid=2#utm_source=x");
        assert_eq!((u.as_str(), n), ("https://tienda.example/p", 3));
        let (u, _) = strip_tracking_params("mailto:a@b.example?subject=utm_source");
        assert_eq!(u, "mailto:a@b.example?subject=utm_source");
        let (u, n) = strip_tracking_params("https://a.example/?q=%C3%B1&UTM_Source=x");
        assert_eq!((u.as_str(), n), ("https://a.example/?q=%C3%B1", 1));
    }
}
