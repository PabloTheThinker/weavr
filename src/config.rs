//! Settings + project persistence in ~/.config/weavr/ (TOML), with a
//! debounced autosaver. Stream keys are NOT stored here (see `secrets`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{Canvas, Project};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EncoderPref {
    /// NVENC if it works on this machine, else x264.
    #[default]
    Auto,
    Nvenc,
    X264,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EncoderPreset {
    Quality,
    #[default]
    Balanced,
    Performance,
}

impl EncoderPreset {
    pub const ALL: [EncoderPreset; 3] = [EncoderPreset::Quality, EncoderPreset::Balanced, EncoderPreset::Performance];
    pub fn label(&self) -> &'static str {
        match self {
            EncoderPreset::Quality => "Quality",
            EncoderPreset::Balanced => "Balanced",
            EncoderPreset::Performance => "Performance",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecordingFormat {
    /// Matroska only (crash-safe).
    Mkv,
    /// Record MKV, remux to MP4 when the recording stops (Meld-style).
    #[default]
    Mp4Remux,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoSettings {
    /// Short side of the canvases: 720, 1080 or 1440.
    pub short_side: u32,
    pub fps: u32,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self { short_side: 1080, fps: 60 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncoderSettings {
    pub encoder: EncoderPref,
    pub preset: EncoderPreset,
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub keyframe_interval_s: u32,
    /// Recording codec. HEVC (or a recording bitrate that differs from the
    /// stream) gives the recording its own encoder.
    #[serde(default)]
    pub recording_codec: crate::output::encoder::VideoCodec,
    /// 0 = same as `video_bitrate_kbps`.
    #[serde(default)]
    pub recording_bitrate_kbps: u32,
}

impl Default for EncoderSettings {
    fn default() -> Self {
        Self {
            encoder: EncoderPref::Auto,
            preset: EncoderPreset::Balanced,
            video_bitrate_kbps: 6000,
            audio_bitrate_kbps: 160,
            keyframe_interval_s: 2,
            recording_codec: Default::default(),
            recording_bitrate_kbps: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingSettings {
    pub folder: PathBuf,
    pub format: RecordingFormat,
    pub canvas: Canvas,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        let folder = directories::UserDirs::new()
            .and_then(|u| u.video_dir().map(|p| p.join("Weavr")))
            .unwrap_or_else(|| PathBuf::from("~/Videos/Weavr"));
        Self { folder, format: RecordingFormat::Mp4Remux, canvas: Canvas::Landscape }
    }
}

/// An RTMP/RTMPS destination. The stream key lives in the keyring under `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Destination {
    pub id: Uuid,
    pub name: String,
    /// e.g. rtmps://a.rtmps.youtube.com/live2
    pub url: String,
    pub canvas: Canvas,
    /// Included when you press Go Live.
    pub enabled: bool,
}

impl Destination {
    pub fn new(name: &str, url: &str, canvas: Canvas) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), url: url.into(), canvas, enabled: true }
    }
    /// Full publish URL: server URL + "/" + key (no double slashes).
    pub fn publish_url(&self, key: &str) -> String {
        let base = self.url.trim().trim_end_matches('/');
        let key = key.trim().trim_start_matches('/');
        if key.is_empty() { base.to_string() } else { format!("{base}/{key}") }
    }
    pub fn presets() -> Vec<Destination> {
        vec![
            Destination::new("YouTube", "rtmps://a.rtmps.youtube.com/live2", Canvas::Landscape),
            Destination::new("Twitch", "rtmp://live.twitch.tv/app", Canvas::Landscape),
            Destination::new("TikTok", "rtmps://", Canvas::Portrait),
            Destination::new("Custom", "rtmp://", Canvas::Landscape),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlSettings {
    pub enabled: bool,
    pub port: u16,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self { enabled: true, port: 4456 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSettings {
    pub show_landscape: bool,
    pub show_portrait: bool,
    /// The first-run welcome (templates) was used or skipped.
    #[serde(default)]
    pub welcome_done: bool,
    /// Share of the left column given to Scenes (Layers get the rest).
    #[serde(default = "default_scenes_fraction")]
    pub scenes_fraction: f32,
    /// Height of the audio mixer (px).
    #[serde(default = "default_mixer_height")]
    pub mixer_height: f32,
}

/// Room for one row of channel strips.
pub const DEFAULT_MIXER_HEIGHT: f32 = 188.0;

fn default_mixer_height() -> f32 {
    DEFAULT_MIXER_HEIGHT
}

/// Scenes take 38 % of the left column by default.
pub const DEFAULT_SCENES_FRACTION: f32 = 0.38;

fn default_scenes_fraction() -> f32 {
    DEFAULT_SCENES_FRACTION
}

impl Default for UiSettings {
    fn default() -> Self {
        Self { show_landscape: true, show_portrait: true, welcome_done: false, scenes_fraction: DEFAULT_SCENES_FRACTION, mixer_height: DEFAULT_MIXER_HEIGHT }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Settings {
    #[serde(default)]
    pub video: VideoSettings,
    #[serde(default)]
    pub encoder: EncoderSettings,
    #[serde(default)]
    pub recording: RecordingSettings,
    #[serde(default)]
    pub destinations: Vec<Destination>,
    #[serde(default)]
    pub control: ControlSettings,
    #[serde(default)]
    pub ui: UiSettings,
    /// RTMP auto-reconnect.
    #[serde(default)]
    pub reconnect: crate::output::reconnect::ReconnectSettings,
    /// Replay buffer / clips.
    #[serde(default)]
    pub replay: crate::output::replay::ReplaySettings,
    /// Extra audio tracks in recordings.
    #[serde(default)]
    pub multitrack: crate::output::tracks::MultitrackSettings,
    /// Listen-back (monitor) output device.
    #[serde(default)]
    pub monitor: crate::audio::monitor::MonitorSettings,
    /// v4l2loopback virtual camera.
    #[serde(default)]
    pub virtual_camera: crate::output::vcam::VirtualCamSettings,
    /// Hotkey bindings (action name -> keys).
    #[serde(default)]
    pub hotkeys: crate::hotkeys::HotkeySettings,
    /// Graphics backend, XWayland, safe mode, resize debounce (Settings › Advanced).
    #[serde(default)]
    pub advanced: crate::gpu_guard::AdvancedSettings,
}

impl Settings {
    /// Clamp values to what the pipeline supports.
    pub fn sanitize(&mut self) {
        if ![720, 1080, 1440].contains(&self.video.short_side) {
            self.video.short_side = 1080;
        }
        if self.video.fps != 30 && self.video.fps != 60 {
            self.video.fps = 60;
        }
        self.encoder.video_bitrate_kbps = self.encoder.video_bitrate_kbps.clamp(500, 50_000);
        self.encoder.audio_bitrate_kbps = self.encoder.audio_bitrate_kbps.clamp(64, 320);
        self.encoder.keyframe_interval_s = self.encoder.keyframe_interval_s.clamp(1, 10);
        self.reconnect.sanitize();
        self.replay.sanitize();
        if self.encoder.recording_bitrate_kbps != 0 {
            self.encoder.recording_bitrate_kbps = self.encoder.recording_bitrate_kbps.clamp(500, 150_000);
        }
    }
    pub fn canvas_size(&self, c: Canvas) -> (u32, u32) {
        c.size(self.video.short_side)
    }
}

/// Where Weavr keeps its files.
#[derive(Debug, Clone)]
pub struct ConfigPaths {
    pub dir: PathBuf,
}

impl ConfigPaths {
    /// ~/.config/weavr (respects $XDG_CONFIG_HOME).
    pub fn default_dir() -> PathBuf {
        directories::BaseDirs::new()
            .map(|b| b.config_dir().join("weavr"))
            .unwrap_or_else(|| PathBuf::from(".weavr"))
    }
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
    pub fn project(&self) -> PathBuf {
        self.dir.join("project.toml")
    }
    pub fn settings(&self) -> PathBuf {
        self.dir.join("settings.toml")
    }
}

pub fn to_toml<T: Serialize>(v: &T) -> Result<String> {
    Ok(toml::to_string_pretty(v)?)
}

pub fn from_toml<T: DeserializeOwned>(s: &str) -> Result<T> {
    Ok(toml::from_str(s)?)
}

/// Write via a temp file + rename so a crash never leaves a half file.
pub fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, contents).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}

/// Load a TOML file, or the default when it does not exist. A file that
/// fails to parse is backed up as *.bad and replaced by the default.
pub fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match std::fs::read_to_string(path) {
        Ok(s) => match from_toml(&s) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("could not parse {}: {e:#}; starting fresh (backup kept as .bad)", path.display());
                let _ = std::fs::copy(path, path.with_extension("toml.bad"));
                T::default()
            }
        },
        Err(_) => T::default(),
    }
}

pub fn load(paths: &ConfigPaths) -> (Project, Settings) {
    let project: Project = load_or_default(&paths.project());
    let mut settings: Settings = load_or_default(&paths.settings());
    settings.sanitize();
    let mut project = project;
    if project.scenes.is_empty() {
        project = Project::default();
    }
    if project.active().is_none() {
        project.active_scene = project.scenes.first().map(|s| s.id);
    }
    (project, settings)
}

pub fn save(paths: &ConfigPaths, project: &Project, settings: &Settings) -> Result<()> {
    write_atomic(&paths.project(), &to_toml(project)?)?;
    write_atomic(&paths.settings(), &to_toml(settings)?)?;
    Ok(())
}

/// Debounced autosave: call `mark_dirty` on every edit and `due` each frame.
#[derive(Debug, Clone)]
pub struct Autosaver {
    debounce: Duration,
    dirty_since: Option<Instant>,
    last_change: Option<Instant>,
    /// Save at least this often while edits keep coming.
    max_delay: Duration,
}

impl Autosaver {
    pub fn new(debounce: Duration) -> Self {
        Self { debounce, dirty_since: None, last_change: None, max_delay: debounce * 10 }
    }
    pub fn mark_dirty(&mut self, now: Instant) {
        self.dirty_since.get_or_insert(now);
        self.last_change = Some(now);
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty_since.is_some()
    }
    /// True once edits have settled for `debounce` (or kept coming for `max_delay`).
    /// Resets the dirty flag when it returns true.
    pub fn due(&mut self, now: Instant) -> bool {
        let (Some(first), Some(last)) = (self.dirty_since, self.last_change) else { return false };
        if now.duration_since(last) >= self.debounce || now.duration_since(first) >= self.max_delay {
            self.dirty_since = None;
            self.last_change = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::source::{Rgba, SourceConfig, SourceKind};

    fn rich_project() -> Project {
        let mut p = Project::default();
        let s = p.scenes[0].id;
        for k in SourceKind::templates() {
            p.add_source_to_scene(s, SourceConfig::new(k.type_label(), k), 1080);
        }
        p.add_source_to_scene(
            s,
            SourceConfig::new("Logo", SourceKind::Color { color: Rgba([1, 2, 3, 4]), size: (8, 8) }),
            1080,
        );
        let mic = p.sources.iter().find(|s| matches!(s.kind, SourceKind::AudioInput { .. })).unwrap().id;
        p.audio.link = crate::audio::mixer::AudioLink::PerScene;
        p.audio.set_muted(mic, Some(s), true);
        p.audio.set_gain_db(mic, Some(s), -3.0);
        p.scenes[0].layers[0].corner_radius = 24.0;
        p.scenes[0].layers[0].crop.left = 10.0;
        p.duplicate_scene(s);
        p
    }

    /// Files written by Weavr v1 (generated by the v1 code at 4cc81e2, see
    /// tests/fixtures/) load into v1.1 with their content intact and every
    /// new field at its default.
    #[test]
    fn v1_config_files_load() {
        let p: Project = from_toml(include_str!("../tests/fixtures/v1_project.toml")).expect("v1 project.toml");
        assert_eq!(p.scenes.len(), 2);
        assert_eq!(p.sources.len(), SourceKind::templates().iter().filter(|k| !matches!(k, SourceKind::Browser(_))).count() + 1);
        let l = &p.scenes[0].layers[0];
        assert_eq!(l.radii(), [24.0; 4]);
        assert_eq!(l.crop.left, 10.0);
        assert!(l.effects.is_empty());
        assert_eq!(l.transforms[0].rotation, 0.0);
        let mic = p.sources.iter().find(|s| matches!(s.kind, SourceKind::AudioInput { .. })).unwrap().id;
        let scene = p.scenes[0].id;
        assert_eq!(p.audio.link, crate::audio::mixer::AudioLink::PerScene);
        assert!(p.audio.effective_muted(mic, Some(scene)));
        assert_eq!(p.audio.effective_gain_db(mic, Some(scene)), -3.0);
        let ch = p.audio.channel(mic).unwrap();
        assert_eq!(ch.filters.len(), 2, "v1 gate + compressor become the filter chain");
        assert!(p.audio.limiter_enabled && p.audio.drift_correction);
        assert!(p.portrait_transition.is_none() && p.effect_presets.is_empty());
        // Saved again with v1.1 and loaded back unchanged.
        assert_eq!(from_toml::<Project>(&to_toml(&p).unwrap()).unwrap(), p);

        let st: Settings = from_toml(include_str!("../tests/fixtures/v1_settings.toml")).expect("v1 settings.toml");
        assert_eq!(st.destinations.len(), Destination::presets().len());
        assert_eq!(st.encoder.video_bitrate_kbps, 6000);
        assert_eq!(st.encoder.recording_codec, crate::output::encoder::VideoCodec::H264);
        assert_eq!(st.reconnect, Default::default());
        assert!(st.hotkeys.bindings.is_empty());
        assert_eq!(from_toml::<Settings>(&to_toml(&st).unwrap()).unwrap(), st);
    }

    #[test]
    fn project_toml_roundtrip() {
        let p = rich_project();
        let s = to_toml(&p).unwrap();
        let back: Project = from_toml(&s).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn project_json_roundtrip() {
        let p = rich_project();
        let s = serde_json::to_string(&p).unwrap();
        let back: Project = serde_json::from_str(&s).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let st = Settings { destinations: Destination::presets(), ..Default::default() };
        let s = to_toml(&st).unwrap();
        assert!(!s.to_lowercase().contains("key ="), "no stream keys in config");
        let back: Settings = from_toml(&s).unwrap();
        assert_eq!(st, back);
        // Missing sections fall back to defaults.
        let partial: Settings = from_toml("[video]\nshort_side = 720\nfps = 30\n").unwrap();
        assert_eq!(partial.video.short_side, 720);
        assert_eq!(partial.encoder, EncoderSettings::default());
    }

    #[test]
    fn sanitize_clamps() {
        let mut st = Settings::default();
        st.video.fps = 144;
        st.video.short_side = 999;
        st.encoder.video_bitrate_kbps = 10;
        st.sanitize();
        assert_eq!((st.video.fps, st.video.short_side, st.encoder.video_bitrate_kbps), (60, 1080, 500));
    }

    #[test]
    fn publish_url_joining() {
        let d = Destination::new("yt", "rtmps://a.rtmps.youtube.com/live2/", Canvas::Landscape);
        assert_eq!(d.publish_url("/abcd-1234"), "rtmps://a.rtmps.youtube.com/live2/abcd-1234");
        assert_eq!(d.publish_url(""), "rtmps://a.rtmps.youtube.com/live2");
    }

    #[test]
    fn save_and_load_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ConfigPaths::new(dir.path().join("weavr"));
        let p = rich_project();
        let st = Settings::default();
        save(&paths, &p, &st).unwrap();
        let (p2, st2) = load(&paths);
        assert_eq!(p, p2);
        assert_eq!(st, st2);
        // corrupt file -> default + backup
        std::fs::write(paths.project(), "this is = = not toml").unwrap();
        let (p3, _) = load(&paths);
        assert_eq!(p3.scenes.len(), 1);
        assert!(paths.project().with_extension("toml.bad").exists());
    }

    #[test]
    fn autosaver_debounces() {
        let mut a = Autosaver::new(Duration::from_millis(500));
        let t0 = Instant::now();
        assert!(!a.due(t0));
        a.mark_dirty(t0);
        assert!(!a.due(t0 + Duration::from_millis(100)));
        a.mark_dirty(t0 + Duration::from_millis(400));
        assert!(!a.due(t0 + Duration::from_millis(800)));
        assert!(a.due(t0 + Duration::from_millis(950)));
        assert!(!a.is_dirty());
        // continuous edits still save after max_delay
        let mut a = Autosaver::new(Duration::from_millis(100));
        for i in 0..20 {
            a.mark_dirty(t0 + Duration::from_millis(i * 60));
        }
        assert!(a.due(t0 + Duration::from_millis(1100)));
    }
}
