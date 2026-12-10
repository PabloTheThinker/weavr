//! Browser source settings (pure data, serde backward compatible).

use serde::{Deserialize, Serialize};

/// The same default CSS OBS and Meld put in a new browser source: a clear
/// background, no margin and no scrollbars, so alert/chat overlays sit on
/// the canvas without a white box.
pub const DEFAULT_CSS: &str = "body { background-color: rgba(0, 0, 0, 0); margin: 0px auto; overflow: hidden; }";

pub const MIN_SIZE: u32 = 16;
pub const MAX_SIZE: u32 = 4096;
pub const MIN_FPS: u32 = 1;
pub const MAX_FPS: u32 = 60;

/// Which web engine renders the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserBackend {
    /// WPE WebKit through GStreamer `wpesrc` (package `gst-plugin-wpe`).
    Wpe,
    /// The best engine available (today always WPE WebKit). Unknown values
    /// from newer versions (e.g. a future Chromium engine) load as Auto.
    #[default]
    #[serde(other)]
    Auto,
}

impl BrowserBackend {
    pub const ALL: [BrowserBackend; 2] = [BrowserBackend::Auto, BrowserBackend::Wpe];
    pub fn label(self) -> &'static str {
        match self {
            BrowserBackend::Auto => "Auto",
            BrowserBackend::Wpe => "WPE WebKit",
        }
    }
}

/// Settings of one browser source. Every field has a default so older
/// project files, and files written by newer versions with extra fields,
/// keep loading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    /// An http(s) URL, a `file://` URL, a local path to an .html file, or a
    /// built-in widget (`weavr-widget:countdown?...`).
    pub url: String,
    /// Page viewport in pixels (the source's native size).
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Extra CSS injected into every page load.
    pub css: String,
    /// Render the page without a background so it keys over the canvas.
    pub transparent: bool,
    /// Stop the page (and free its memory/CPU) when no visible layer in the
    /// active scene uses it. It starts fresh when shown again.
    pub shutdown_when_hidden: bool,
    /// Reload the page every time it becomes visible.
    pub refresh_when_shown: bool,
    /// Route the page's audio into the mixer as its own channel. Off means
    /// the page is silent.
    pub audio: bool,
    pub backend: BrowserBackend,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            url: String::new(),
            width: 1920,
            height: 1080,
            fps: 30,
            css: DEFAULT_CSS.to_string(),
            transparent: true,
            shutdown_when_hidden: false,
            refresh_when_shown: false,
            audio: true,
            backend: BrowserBackend::Auto,
        }
    }
}

impl BrowserSettings {
    pub fn with_url(url: impl Into<String>) -> Self {
        Self { url: url.into(), ..Self::default() }
    }

    /// Size and fps clamped to what the engine accepts.
    pub fn sanitized(&self) -> Self {
        let mut s = self.clone();
        s.width = s.width.clamp(MIN_SIZE, MAX_SIZE);
        s.height = s.height.clamp(MIN_SIZE, MAX_SIZE);
        s.fps = s.fps.clamp(MIN_FPS, MAX_FPS);
        s.url = s.url.trim().to_string();
        s
    }

    /// The part of the settings that needs the page to be recreated when it
    /// changes. CSS and the show/hide behaviour are applied live.
    pub fn restart_key(&self) -> Self {
        let s = self.sanitized();
        Self { css: String::new(), shutdown_when_hidden: false, refresh_when_shown: false, ..s }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_obs_style() {
        let s = BrowserSettings::default();
        assert_eq!((s.width, s.height, s.fps), (1920, 1080, 30));
        assert!(s.transparent && s.audio);
        assert!(s.css.contains("rgba(0, 0, 0, 0)"));
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: BrowserSettings = serde_json::from_str(r#"{"url":"https://example.com","fps":60,"future_field":1}"#).unwrap();
        assert_eq!(s.url, "https://example.com");
        assert_eq!(s.fps, 60);
        assert_eq!(s.width, 1920);
        assert_eq!(s.backend, BrowserBackend::Auto);
    }

    #[test]
    fn unknown_backend_loads_as_auto() {
        let s: BrowserSettings = serde_json::from_str(r#"{"backend":"cef"}"#).unwrap();
        assert_eq!(s.backend, BrowserBackend::Auto);
        let s: BrowserSettings = serde_json::from_str(r#"{"backend":"wpe"}"#).unwrap();
        assert_eq!(s.backend, BrowserBackend::Wpe);
    }

    #[test]
    fn sanitize_clamps() {
        let s = BrowserSettings { width: 0, height: 100_000, fps: 500, url: "  x  ".into(), ..Default::default() }.sanitized();
        assert_eq!((s.width, s.height, s.fps), (MIN_SIZE, MAX_SIZE, MAX_FPS));
        assert_eq!(s.url, "x");
    }

    #[test]
    fn restart_key_ignores_live_fields() {
        let a = BrowserSettings::with_url("https://a");
        let mut b = a.clone();
        b.css = "body{color:red}".into();
        b.refresh_when_shown = true;
        b.shutdown_when_hidden = true;
        assert_eq!(a.restart_key(), b.restart_key());
        b.width = 800;
        assert_ne!(a.restart_key(), b.restart_key());
        let mut c = a.clone();
        c.url = "https://b".into();
        assert_ne!(a.restart_key(), c.restart_key());
    }
}
