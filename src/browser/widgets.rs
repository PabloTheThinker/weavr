//! Built-in overlay widgets ("our own way"): local HTML templates that load
//! as browser sources, configured through the query string. No account, no
//! network. Each one also exposes `window.weavrUpdate({...})` for live
//! changes.

use std::path::{Path, PathBuf};

use super::location::{encode_query_value, parse_query, WIDGET_SCHEME};

pub struct WidgetParam {
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
}

pub struct Widget {
    pub name: &'static str,
    pub label: &'static str,
    pub html: &'static str,
    pub params: &'static [WidgetParam],
    /// Suggested source size.
    pub size: (u32, u32),
}

const fn p(key: &'static str, label: &'static str, default: &'static str) -> WidgetParam {
    WidgetParam { key, label, default }
}

static WIDGETS: &[Widget] = &[
    Widget {
        name: "lower-third",
        label: "Lower third",
        html: include_str!("widgets/lower-third.html"),
        params: &[
            p("name", "Name", "Your Name"),
            p("title", "Title", "Your title here"),
            p("accent", "Accent", "#2A45C9"),
            p("align", "Align (left/right)", "left"),
            p("hold", "Hide after (s, 0 = stay)", "0"),
        ],
        size: (1920, 1080),
    },
    Widget {
        name: "countdown",
        label: "Countdown",
        html: include_str!("widgets/countdown.html"),
        params: &[
            p("title", "Title", "Starting soon"),
            p("minutes", "Minutes", "5"),
            p("target", "Or until (2026-12-31T20:00)", ""),
            p("end", "Text at zero", "We're live!"),
            p("accent", "Accent", "#2A45C9"),
        ],
        size: (1920, 1080),
    },
    Widget {
        name: "ticker",
        label: "Now playing / ticker",
        html: include_str!("widgets/ticker.html"),
        params: &[
            p("label", "Label", "Now playing"),
            p("text", "Text (separate items with |)", "Welcome to the stream | Think in systems"),
            p("speed", "Speed (px/s)", "90"),
            p("accent", "Accent", "#2A45C9"),
        ],
        size: (1920, 1080),
    },
];

pub fn all() -> &'static [Widget] {
    WIDGETS
}

pub fn find(name: &str) -> Option<&'static Widget> {
    all().iter().find(|w| w.name == name)
}

/// Write the widget's HTML into `dir` (only when it changed) and return its path.
pub fn materialize(name: &str, dir: &Path) -> Result<PathBuf, String> {
    let w = find(name).ok_or_else(|| "unknown widget".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.html", w.name));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(w.html) {
        let tmp = dir.join(format!(".{}.html.tmp", w.name));
        std::fs::write(&tmp, w.html).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(path)
}

/// Default directory for materialized widgets (~/.local/share/weavr/widgets).
pub fn default_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "weavr")
        .map(|d| d.data_dir().join("widgets"))
        .unwrap_or_else(|| std::env::temp_dir().join("weavr-widgets"))
}

/// Build the source URL for a widget and its parameter values.
pub fn widget_url(name: &str, values: &[(String, String)]) -> String {
    let q: Vec<String> =
        values.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{}={}", encode_query_value(k), encode_query_value(v))).collect();
    if q.is_empty() {
        format!("{WIDGET_SCHEME}{name}")
    } else {
        format!("{WIDGET_SCHEME}{name}?{}", q.join("&"))
    }
}

/// Parse a widget URL back into (widget, values for every declared param).
pub fn parse_widget_url(url: &str) -> Option<(&'static Widget, Vec<(String, String)>)> {
    let rest = url.trim().strip_prefix(WIDGET_SCHEME)?;
    let (name, query) = rest.split_once('?').unwrap_or((rest, ""));
    let w = find(name)?;
    let given = parse_query(query);
    let values = w
        .params
        .iter()
        .map(|p| {
            let v = given.iter().find(|(k, _)| k == p.key).map(|(_, v)| v.clone()).unwrap_or_default();
            (p.key.to_string(), v)
        })
        .collect();
    Some((w, values))
}

/// A URL with every parameter at its default.
pub fn default_url(w: &Widget) -> String {
    let values: Vec<(String, String)> = w.params.iter().map(|p| (p.key.to_string(), p.default.to_string())).collect();
    widget_url(w.name, &values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_widgets_with_html() {
        let names: Vec<_> = all().iter().map(|w| w.name).collect();
        assert_eq!(names, ["lower-third", "countdown", "ticker"]);
        for w in all() {
            assert!(w.html.contains("<html") && w.html.contains("URLSearchParams"), "{}", w.name);
            assert!(w.html.contains("weavrUpdate"));
            for p in w.params {
                assert!(w.html.contains(&format!("'{}'", p.key)), "{} does not read {}", w.name, p.key);
            }
        }
    }

    #[test]
    fn url_round_trip() {
        let w = find("countdown").unwrap();
        let url = default_url(w);
        assert!(url.starts_with("weavr-widget:countdown?title=Starting%20soon&minutes=5"));
        assert!(!url.contains("target="), "empty values are left out");
        let (w2, vals) = parse_widget_url(&url).unwrap();
        assert_eq!(w2.name, "countdown");
        assert_eq!(vals[0], ("title".into(), "Starting soon".into()));
        assert_eq!(vals[2], ("target".into(), "".into()));
        assert_eq!(vals[3].1, "We're live!");
        assert!(parse_widget_url("https://x.com").is_none());
    }

    #[test]
    fn materialize_writes_once() {
        let d = tempfile::tempdir().unwrap();
        let p = materialize("ticker", d.path()).unwrap();
        let m1 = std::fs::metadata(&p).unwrap().modified().unwrap();
        let p2 = materialize("ticker", d.path()).unwrap();
        assert_eq!(p, p2);
        assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), m1);
        assert!(materialize("nope", d.path()).is_err());
    }
}
