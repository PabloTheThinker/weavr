//! Turning what the user typed (URL, local path, built-in widget) into the
//! URL the web engine loads. Pure apart from the filesystem checks.

use std::path::{Path, PathBuf};

use super::widgets;

/// Scheme for the built-in overlay widgets, e.g.
/// `weavr-widget:countdown?minutes=5&title=Starting%20soon`.
pub const WIDGET_SCHEME: &str = "weavr-widget:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// A web URL (http, https, about, data).
    Web(String),
    /// A local file, as a file:// URL (query string kept).
    File { url: String, path: PathBuf },
}

impl Resolved {
    pub fn url(&self) -> &str {
        match self {
            Resolved::Web(u) => u,
            Resolved::File { url, .. } => url,
        }
    }
}

/// Resolve user input. `home` expands `~`, `widget_dir` is where the
/// built-in widget files are written.
pub fn resolve(input: &str, home: Option<&Path>, widget_dir: &Path) -> Result<Resolved, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("enter a URL or choose a local HTML file".into());
    }
    let lower = s.to_ascii_lowercase();

    if lower.starts_with(WIDGET_SCHEME) {
        let rest = &s[WIDGET_SCHEME.len()..];
        let (name, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path = widgets::materialize(name, widget_dir).map_err(|e| format!("widget '{name}': {e}"))?;
        let mut url = file_url(&path);
        if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        return Ok(Resolved::File { url, path });
    }

    if lower.starts_with("http://") || lower.starts_with("https://") {
        if s.chars().any(char::is_whitespace) {
            return Err("a URL cannot contain spaces".into());
        }
        let after = &s[s.find("://").unwrap() + 3..];
        let host = after.split(['/', '?', '#']).next().unwrap_or("");
        if host.is_empty() {
            return Err("the URL has no host".into());
        }
        return Ok(Resolved::Web(s.to_string()));
    }
    if lower.starts_with("about:") || lower.starts_with("data:") {
        return Ok(Resolved::Web(s.to_string()));
    }

    if lower.starts_with("file://") {
        let rest = &s[7..];
        let (path_part, _query) = split_query(rest);
        let path = PathBuf::from(percent_decode(path_part));
        if !path.is_file() {
            return Err(format!("file not found: {}", path.display()));
        }
        return Ok(Resolved::File { url: s.to_string(), path });
    }

    // A local path?
    let looks_like_path = s.starts_with('/') || s.starts_with("~/") || s.starts_with("./") || s.starts_with("../");
    let has_html_ext = {
        let (p, _) = split_query(s);
        let p = p.to_ascii_lowercase();
        p.ends_with(".html") || p.ends_with(".htm")
    };
    if looks_like_path || (has_html_ext && !s.contains("://") && Path::new(split_query(s).0).exists()) {
        let (p, query) = split_query(s);
        let path = expand_home(p, home);
        if !path.is_file() {
            return Err(format!("file not found: {}", path.display()));
        }
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let mut url = file_url(&path);
        if let Some(q) = query {
            url.push('?');
            url.push_str(q);
        }
        return Ok(Resolved::File { url, path });
    }

    // Bare host: "localhost:3000/x" or "streamelements.com/overlay/..."
    if !s.chars().any(char::is_whitespace) && !s.contains("://") {
        let host = s.split(['/', '?', '#']).next().unwrap_or("");
        let host_only = host.split(':').next().unwrap_or("");
        if host_only == "localhost" || host_only.parse::<std::net::Ipv4Addr>().is_ok() {
            return Ok(Resolved::Web(format!("http://{s}")));
        }
        if host_only.contains('.') && !host_only.starts_with('.') && !host_only.ends_with('.') {
            return Ok(Resolved::Web(format!("https://{s}")));
        }
    }
    Err(format!("not a URL or an existing file: {s}"))
}

fn split_query(s: &str) -> (&str, Option<&str>) {
    match s.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    }
}

pub fn expand_home(p: &str, home: Option<&Path>) -> PathBuf {
    match (p.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(p),
    }
}

/// `file://` URL for an absolute path, percent-encoding everything outside
/// the RFC 3986 unreserved set (and `/`).
pub fn file_url(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::from("file://");
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encode a query value (for widget parameters).
pub fn encode_query_value(v: &str) -> String {
    let mut out = String::new();
    for b in v.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Parse `a=1&b=x%20y` into pairs (for the widget editor).
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(&k.replace('+', " ")), percent_decode(&v.replace('+', " ")))
        })
        .collect()
}

/// The page title shown for a source: host for web pages, file name for files.
pub fn short_label(input: &str) -> String {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix(WIDGET_SCHEME) {
        return rest.split('?').next().unwrap_or(rest).to_string();
    }
    if let Some(i) = s.find("://") {
        let after = &s[i + 3..];
        let host = after.split(['/', '?', '#']).next().unwrap_or(after);
        if !host.is_empty() {
            return host.to_string();
        }
    }
    Path::new(split_query(s).0).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn web_urls_pass_through() {
        let d = tmp();
        let r = resolve("https://streamelements.com/overlay/abc/def", None, d.path()).unwrap();
        assert_eq!(r, Resolved::Web("https://streamelements.com/overlay/abc/def".into()));
        assert!(resolve("http://", None, d.path()).is_err());
        assert!(resolve("https://a b.com", None, d.path()).is_err());
        assert!(resolve("", None, d.path()).is_err());
    }

    #[test]
    fn bare_hosts_get_a_scheme() {
        let d = tmp();
        assert_eq!(resolve("streamlabs.com/alert-box/v3/X", None, d.path()).unwrap().url(), "https://streamlabs.com/alert-box/v3/X");
        assert_eq!(resolve("localhost:8080/chat", None, d.path()).unwrap().url(), "http://localhost:8080/chat");
        assert_eq!(resolve("127.0.0.1:3000", None, d.path()).unwrap().url(), "http://127.0.0.1:3000");
        assert!(resolve("hello world", None, d.path()).is_err());
        assert!(resolve("nodots", None, d.path()).is_err());
    }

    #[test]
    fn local_files_become_file_urls() {
        let d = tmp();
        let f = d.path().join("my overlay #1.html");
        std::fs::write(&f, "<html></html>").unwrap();
        let canon = std::fs::canonicalize(&f).unwrap();
        let r = resolve(f.to_str().unwrap(), None, d.path()).unwrap();
        match &r {
            Resolved::File { url, path } => {
                assert!(url.starts_with("file:///"));
                assert!(url.ends_with("my%20overlay%20%231.html"), "{url}");
                assert_eq!(path, &canon);
            }
            _ => panic!("expected file"),
        }
        // with a query string
        let r = resolve(&format!("{}?x=1", f.display()), None, d.path()).unwrap();
        assert!(r.url().ends_with(".html?x=1"));
        // ~ expansion
        let r = resolve("~/my overlay #1.html", Some(d.path()), d.path()).unwrap();
        assert!(matches!(r, Resolved::File { .. }));
        // missing
        assert!(resolve("/definitely/not/here.html", None, d.path()).unwrap_err().contains("not found"));
        // file:// round trip
        let r2 = resolve(&file_url(&canon), None, d.path()).unwrap();
        assert!(matches!(r2, Resolved::File { .. }));
    }

    #[test]
    fn widgets_resolve_to_files_with_params() {
        let d = tmp();
        let r = resolve("weavr-widget:countdown?minutes=5&title=Starting%20soon", None, d.path()).unwrap();
        let Resolved::File { url, path } = r else { panic!() };
        assert!(path.exists());
        assert!(url.ends_with("countdown.html?minutes=5&title=Starting%20soon"));
        assert!(resolve("weavr-widget:nope", None, d.path()).is_err());
    }

    #[test]
    fn query_helpers() {
        assert_eq!(encode_query_value("Hi there & bye"), "Hi%20there%20%26%20bye");
        let q = parse_query("a=1&title=Hi%20there&empty=&flag");
        assert_eq!(q[1], ("title".into(), "Hi there".into()));
        assert_eq!(q[3], ("flag".into(), "".into()));
        assert_eq!(percent_decode("%E2%9C%93ok%2"), "✓ok%2");
    }

    #[test]
    fn labels() {
        assert_eq!(short_label("https://streamelements.com/overlay/x"), "streamelements.com");
        assert_eq!(short_label("/home/p/overlays/chat.html"), "chat.html");
        assert_eq!(short_label("weavr-widget:ticker?text=x"), "ticker");
    }
}
