//! Source definitions (what to capture). Runtime state lives in `capture`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type SourceId = Uuid;

/// An RGBA color, 0..=255 per channel, straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba(pub [u8; 4]);

impl Default for Rgba {
    fn default() -> Self {
        Rgba([255, 255, 255, 255])
    }
}

impl Rgba {
    pub fn to_f32(self) -> [f32; 4] {
        let [r, g, b, a] = self.0;
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceKind {
    /// Monitor or window picked through xdg-desktop-portal ScreenCast.
    /// `restore_token` lets us skip the picker next launch.
    Screen {
        #[serde(default)]
        restore_token: Option<String>,
        #[serde(default = "default_true")]
        show_cursor: bool,
    },
    /// Webcam. `device` is a v4l2 path (/dev/video0) or None for the default device.
    Camera {
        #[serde(default)]
        device: Option<String>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fps: Option<u32>,
    },
    Image {
        path: String,
    },
    Color {
        color: Rgba,
        #[serde(default = "default_color_size")]
        size: (u32, u32),
    },
    Text {
        text: String,
        /// Font family (resolved with fontconfig) or a path to a .ttf/.otf.
        font: String,
        size: f32,
        color: Rgba,
    },
    MediaFile {
        path: String,
        #[serde(default = "default_true")]
        looping: bool,
    },
    /// Microphone/line-in. `device` = PulseAudio/PipeWire source name, None = default.
    AudioInput {
        #[serde(default)]
        device: Option<String>,
    },
    /// Desktop audio (monitor of the default sink, or a named sink monitor).
    DesktopAudio {
        #[serde(default)]
        device: Option<String>,
    },
    /// A web page (URL, local HTML file or built-in widget) rendered off-screen.
    Browser(crate::browser::BrowserSettings),
}

fn default_true() -> bool {
    true
}
fn default_color_size() -> (u32, u32) {
    (1920, 1080)
}

impl SourceKind {
    pub fn type_label(&self) -> &'static str {
        match self {
            SourceKind::Screen { .. } => "Screen",
            SourceKind::Camera { .. } => "Camera",
            SourceKind::Image { .. } => "Image",
            SourceKind::Color { .. } => "Color",
            SourceKind::Text { .. } => "Text",
            SourceKind::MediaFile { .. } => "Media",
            SourceKind::AudioInput { .. } => "Microphone",
            SourceKind::DesktopAudio { .. } => "Desktop audio",
            SourceKind::Browser(_) => "Browser",
        }
    }
    pub fn has_video(&self) -> bool {
        !matches!(self, SourceKind::AudioInput { .. } | SourceKind::DesktopAudio { .. })
    }
    pub fn has_audio(&self) -> bool {
        if let SourceKind::Browser(b) = self {
            return b.audio;
        }
        matches!(
            self,
            SourceKind::AudioInput { .. } | SourceKind::DesktopAudio { .. } | SourceKind::MediaFile { .. }
        )
    }
    /// Templates offered in the "Add source" menu.
    pub fn templates() -> Vec<SourceKind> {
        vec![
            SourceKind::Screen { restore_token: None, show_cursor: true },
            SourceKind::Camera { device: None, width: None, height: None, fps: None },
            SourceKind::Image { path: String::new() },
            SourceKind::Color { color: Rgba([42, 69, 201, 255]), size: (1920, 1080) },
            SourceKind::Text {
                text: "Hello from Weavr".into(),
                font: "sans-serif".into(),
                size: 96.0,
                color: Rgba::default(),
            },
            SourceKind::MediaFile { path: String::new(), looping: true },
            SourceKind::Browser(crate::browser::BrowserSettings::default()),
            SourceKind::AudioInput { device: None },
            SourceKind::DesktopAudio { device: None },
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceConfig {
    pub id: SourceId,
    pub name: String,
    #[serde(flatten)]
    pub kind: SourceKind,
}

impl SourceConfig {
    pub fn new(name: impl Into<String>, kind: SourceKind) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), kind }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::BrowserSettings;

    #[derive(Serialize, Deserialize)]
    struct Wrap {
        sources: Vec<SourceConfig>,
    }

    #[test]
    fn browser_source_toml_round_trip() {
        let mut b = BrowserSettings::with_url("https://streamelements.com/overlay/abc");
        b.css = "body { color: \"red\"; }\n".into();
        let w = Wrap { sources: vec![SourceConfig::new("Alerts", SourceKind::Browser(b.clone())), SourceConfig::new("Mic", SourceKind::AudioInput { device: None })] };
        let text = toml::to_string(&w).unwrap();
        assert!(text.contains("kind = \"browser\""), "{text}");
        let back: Wrap = toml::from_str(&text).unwrap();
        assert_eq!(back.sources[0].kind, SourceKind::Browser(b));
        assert_eq!(back.sources[1].kind, SourceKind::AudioInput { device: None });
    }

    #[test]
    fn minimal_browser_entry_loads_with_defaults() {
        let text = "[[sources]]\nid = \"8d3c4c1e-8a59-4a43-9c8e-4b0f5bb0b6a1\"\nname = \"Chat\"\nkind = \"browser\"\nurl = \"https://x.com/chat\"\n";
        let w: Wrap = toml::from_str(text).unwrap();
        let SourceKind::Browser(b) = &w.sources[0].kind else { panic!() };
        assert_eq!(b.url, "https://x.com/chat");
        assert_eq!((b.width, b.height, b.fps), (1920, 1080, 30));
        assert!(w.sources[0].kind.has_audio() && w.sources[0].kind.has_video());
    }

    #[test]
    fn browser_audio_toggle_controls_mixer_channel() {
        let mut b = BrowserSettings::default();
        assert!(SourceKind::Browser(b.clone()).has_audio());
        b.audio = false;
        assert!(!SourceKind::Browser(b).has_audio());
    }
}
