//! Browser source: web pages (alerts, chat, widgets) as video + audio layers.
//!
//! Engine: **WPE WebKit** through GStreamer `wpesrc` (Arch:
//! `gst-plugin-wpe`). Always compiled in, detected at run time, with an
//! install hint when it is missing. A Chromium (CEF) engine may come later;
//! [`Engine`] and [`BrowserBackend`] are where it would plug in.
//!
//! The pure parts (settings, URL/file handling, scripts, pixels, input,
//! widgets) live here; the runtime is in `capture::browser`.

pub mod input;
pub mod location;
pub mod pixels;
pub mod script;
pub mod settings;
pub mod widgets;

pub use settings::{BrowserBackend, BrowserSettings};

use crate::model::{Project, SourceId};

/// Shown to the user when no engine is available.
pub const WPE_INSTALL_HINT: &str =
    "No web engine found. Install WPE WebKit for GStreamer:  sudo pacman -S --needed gst-plugin-wpe  (then restart Weavr)";

/// The engine a source will actually run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Wpe,
}

impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Engine::Wpe => "WPE WebKit",
        }
    }
}

/// What is installed / compiled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Availability {
    pub wpe: bool,
}

impl Availability {
    /// Probe the running system (GStreamer must be initialised).
    pub fn detect() -> Self {
        Self { wpe: gstreamer::ElementFactory::find("wpesrc").is_some() }
    }
}

/// Pick the engine for a preference.
pub fn choose_engine(pref: BrowserBackend, avail: Availability) -> Result<Engine, String> {
    match pref {
        BrowserBackend::Auto | BrowserBackend::Wpe if avail.wpe => Ok(Engine::Wpe),
        BrowserBackend::Auto | BrowserBackend::Wpe => Err(WPE_INSTALL_HINT.into()),
    }
}

/// Is the source on screen right now: a visible layer of the active scene
/// that is enabled on at least one canvas.
pub fn source_shown(project: &Project, id: SourceId) -> bool {
    project
        .active()
        .map(|s| s.layers.iter().any(|l| l.source == id && l.visible && l.on_canvas.iter().any(|on| *on)))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SourceConfig, SourceKind};

    #[test]
    fn engine_choice() {
        let none = Availability::default();
        let wpe = Availability { wpe: true };
        assert_eq!(choose_engine(BrowserBackend::Auto, wpe), Ok(Engine::Wpe));
        assert_eq!(choose_engine(BrowserBackend::Wpe, wpe), Ok(Engine::Wpe));
        assert!(choose_engine(BrowserBackend::Auto, none).unwrap_err().contains("pacman -S --needed gst-plugin-wpe"));
        assert!(choose_engine(BrowserBackend::Wpe, none).is_err());
    }

    #[test]
    fn shown_follows_active_scene_and_visibility() {
        let mut p = Project::default();
        let scene = p.active_scene.unwrap();
        let src = SourceConfig::new("Alerts", SourceKind::Browser(BrowserSettings::with_url("https://example.com")));
        let id = src.id;
        let layer = p.add_source_to_scene(scene, src, 1080).unwrap();
        assert!(source_shown(&p, id));
        p.scene_mut(scene).unwrap().layer_mut(layer).unwrap().visible = false;
        assert!(!source_shown(&p, id));
        p.scene_mut(scene).unwrap().layer_mut(layer).unwrap().visible = true;
        p.scene_mut(scene).unwrap().layer_mut(layer).unwrap().on_canvas = [false, false];
        assert!(!source_shown(&p, id));
    }
}
