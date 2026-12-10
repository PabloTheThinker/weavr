//! The mixer: per-source filter chain, sync offset, pan, gain/mute and
//! ducking; per-scene mute overrides and a Meld-style "link" toggle; and
//! the output buses (master, six recording tracks, VOD, monitor).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::dsp::{self, CompressorSettings, GateSettings, Levels, Meter};
use super::ducking::{DuckSettings, Ducker};
use super::filters::{self, ChainState, DelayLine, FilterKind, FilterSlot, Limiter, LimiterSettings};
use crate::model::{SceneId, SourceId};

/// Whether mixer changes apply everywhere or only to the active scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioLink {
    /// One mix for all scenes.
    #[default]
    Global,
    /// Mute/gain changes are stored as overrides on the active scene.
    PerScene,
}

/// Where a channel is heard besides the outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MonitorMode {
    /// Outputs only.
    #[default]
    Off,
    /// Monitor device only; left out of every output mix.
    MonitorOnly,
    /// Monitor device and the outputs.
    MonitorAndOutput,
}

impl MonitorMode {
    pub fn label(&self) -> &'static str {
        match self {
            MonitorMode::Off => "Off",
            MonitorMode::MonitorOnly => "Monitor only",
            MonitorMode::MonitorAndOutput => "Monitor and output",
        }
    }
    fn to_outputs(self) -> bool {
        self != MonitorMode::MonitorOnly
    }
    fn to_monitor(self) -> bool {
        self != MonitorMode::Off
    }
}

/// Assignable recording tracks besides Master.
pub const MAX_TRACKS: usize = 6;

/// One mixer channel. v1 kept a fixed gate + compressor here; those load
/// into `filters` (see [`ChannelConfigRepr`]) so old projects keep their
/// sound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "ChannelConfigRepr")]
pub struct ChannelConfig {
    pub source: SourceId,
    pub gain_db: f32,
    pub muted: bool,
    /// Per-source filter chain, run in order before the fader.
    pub filters: Vec<FilterSlot>,
    /// -1 (left) .. +1 (right).
    pub pan: f32,
    pub mono: bool,
    /// Delay this source (ms) to line it up with video.
    pub sync_offset_ms: f32,
    pub ducking: DuckSettings,
    pub monitor: MonitorMode,
    /// Bit i = recording track i+1.
    pub tracks: u8,
    /// Part of the VOD mix (untick for music you may not archive).
    pub vod: bool,
}

/// The on-disk shape: every v1.1 field is optional, and the v1 `gate` and
/// `compressor` are read (never written) and moved into the chain.
#[derive(Deserialize)]
struct ChannelConfigRepr {
    source: SourceId,
    #[serde(default)]
    gain_db: f32,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    filters: Option<Vec<FilterSlot>>,
    #[serde(default)]
    pan: f32,
    #[serde(default)]
    mono: bool,
    #[serde(default)]
    sync_offset_ms: f32,
    #[serde(default)]
    ducking: DuckSettings,
    #[serde(default)]
    monitor: MonitorMode,
    #[serde(default = "default_tracks")]
    tracks: u8,
    #[serde(default = "yes")]
    vod: bool,
    #[serde(default)]
    gate: Option<GateSettings>,
    #[serde(default)]
    compressor: Option<CompressorSettings>,
}

fn default_tracks() -> u8 {
    1
}
fn yes() -> bool {
    true
}

impl From<ChannelConfigRepr> for ChannelConfig {
    fn from(r: ChannelConfigRepr) -> Self {
        let filters = match r.filters {
            Some(f) => f,
            None => {
                // v1 project: keep the gate/compressor (enabled or not, so the
                // user's tuned values survive) in the v1 order.
                let mut f = Vec::new();
                if let Some(g) = r.gate {
                    f.push(FilterSlot { enabled: g.enabled, filter: FilterKind::NoiseGate(g) });
                }
                if let Some(c) = r.compressor {
                    f.push(FilterSlot { enabled: c.enabled, filter: FilterKind::Compressor(c) });
                }
                f
            }
        };
        Self {
            source: r.source,
            gain_db: r.gain_db,
            muted: r.muted,
            filters,
            pan: r.pan,
            mono: r.mono,
            sync_offset_ms: r.sync_offset_ms,
            ducking: r.ducking,
            monitor: r.monitor,
            tracks: r.tracks & ((1 << MAX_TRACKS) - 1),
            vod: r.vod,
        }
    }
}

impl ChannelConfig {
    pub fn new(source: SourceId) -> Self {
        Self {
            source,
            gain_db: 0.0,
            muted: false,
            filters: Vec::new(),
            pan: 0.0,
            mono: false,
            sync_offset_ms: 0.0,
            ducking: DuckSettings::default(),
            monitor: MonitorMode::Off,
            tracks: 1,
            vod: true,
        }
    }
    pub fn on_track(&self, track: usize) -> bool {
        track < MAX_TRACKS && self.tracks & (1 << track) != 0
    }
    pub fn set_track(&mut self, track: usize, on: bool) {
        if track < MAX_TRACKS {
            if on {
                self.tracks |= 1 << track;
            } else {
                self.tracks &= !(1 << track);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct ChannelOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerConfig {
    #[serde(default)]
    pub link: AudioLink,
    #[serde(default)]
    pub master_gain_db: f32,
    #[serde(default)]
    pub channels: Vec<ChannelConfig>,
    /// scene -> source -> override. Only consulted in `PerScene` mode.
    #[serde(default)]
    pub scene_overrides: HashMap<SceneId, HashMap<SourceId, ChannelOverride>>,
    /// Brick-wall limiter on every output bus (master, tracks, VOD).
    #[serde(default = "yes")]
    pub limiter_enabled: bool,
    #[serde(default)]
    pub limiter: LimiterSettings,
    /// Names for tracks 1..6 (empty = "Track N").
    #[serde(default)]
    pub track_names: Vec<String>,
    /// Adaptive resampling of each capture device to the mixer clock.
    #[serde(default = "yes")]
    pub drift_correction: bool,
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            link: AudioLink::Global,
            master_gain_db: 0.0,
            channels: vec![],
            scene_overrides: HashMap::new(),
            limiter_enabled: true,
            limiter: LimiterSettings::default(),
            track_names: Vec::new(),
            drift_correction: true,
        }
    }
}

impl MixerConfig {
    pub fn ensure_channel(&mut self, source: SourceId, has_audio: bool) {
        if has_audio && !self.channels.iter().any(|c| c.source == source) {
            self.channels.push(ChannelConfig::new(source));
        }
    }
    pub fn channel(&self, source: SourceId) -> Option<&ChannelConfig> {
        self.channels.iter().find(|c| c.source == source)
    }
    pub fn channel_mut(&mut self, source: SourceId) -> Option<&mut ChannelConfig> {
        self.channels.iter_mut().find(|c| c.source == source)
    }
    fn ov(&self, source: SourceId, scene: Option<SceneId>) -> Option<&ChannelOverride> {
        if self.link != AudioLink::PerScene {
            return None;
        }
        self.scene_overrides.get(&scene?)?.get(&source)
    }
    pub fn effective_muted(&self, source: SourceId, scene: Option<SceneId>) -> bool {
        let base = self.channel(source).map(|c| c.muted).unwrap_or(true);
        self.ov(source, scene).and_then(|o| o.muted).unwrap_or(base)
    }
    pub fn effective_gain_db(&self, source: SourceId, scene: Option<SceneId>) -> f32 {
        let base = self.channel(source).map(|c| c.gain_db).unwrap_or(0.0);
        self.ov(source, scene).and_then(|o| o.gain_db).unwrap_or(base)
    }
    /// Set mute respecting the link mode. Returns the new effective state.
    pub fn set_muted(&mut self, source: SourceId, scene: Option<SceneId>, muted: bool) -> bool {
        match (self.link, scene) {
            (AudioLink::PerScene, Some(sc)) => {
                self.scene_overrides.entry(sc).or_default().entry(source).or_default().muted = Some(muted);
            }
            _ => {
                if let Some(c) = self.channel_mut(source) {
                    c.muted = muted;
                }
            }
        }
        self.effective_muted(source, scene)
    }
    pub fn toggle_muted(&mut self, source: SourceId, scene: Option<SceneId>) -> bool {
        let m = self.effective_muted(source, scene);
        self.set_muted(source, scene, !m)
    }
    pub fn set_gain_db(&mut self, source: SourceId, scene: Option<SceneId>, db: f32) {
        let db = db.clamp(dsp::SILENCE_DB, 12.0);
        match (self.link, scene) {
            (AudioLink::PerScene, Some(sc)) => {
                self.scene_overrides.entry(sc).or_default().entry(source).or_default().gain_db = Some(db);
            }
            _ => {
                if let Some(c) = self.channel_mut(source) {
                    c.gain_db = db;
                }
            }
        }
    }
    pub fn track_name(&self, track: usize) -> String {
        self.track_names.get(track).filter(|n| !n.trim().is_empty()).cloned().unwrap_or_else(|| format!("Track {}", track + 1))
    }
    /// Drop a scene's overrides for one source (back to the global value).
    pub fn clear_override(&mut self, source: SourceId, scene: SceneId) {
        if let Some(m) = self.scene_overrides.get_mut(&scene) {
            m.remove(&source);
        }
    }
}

/// Runtime DSP state for one channel.
#[derive(Debug, Default)]
struct ChannelState {
    chain: ChainState,
    delay: DelayLine,
    ducker: Ducker,
    last_gain: f32,
}

/// Limiter + gain ramp for one output bus.
#[derive(Debug)]
struct BusState {
    limiter: Limiter,
    last_gain: f32,
}

impl Default for BusState {
    fn default() -> Self {
        Self { limiter: Limiter::new(), last_gain: 1.0 }
    }
}

impl BusState {
    fn finish(&mut self, buf: &mut [f32], gain: f32, limiter: Option<&LimiterSettings>, sr: f32) {
        dsp::apply_gain_ramp(buf, super::CHANNELS, self.last_gain, gain);
        self.last_gain = gain;
        if let Some(l) = limiter {
            self.limiter.process(buf, sr, l);
        }
        // Safety clip (the limiter already holds the ceiling).
        for s in buf.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
    }
}

/// Everything one mixer tick produces.
#[derive(Debug, Clone, Default)]
pub struct MixOutput {
    /// Every channel not set to "monitor only": the stream mix.
    pub master: Vec<f32>,
    /// Recording tracks 1..6 (channels assigned to each).
    pub tracks: [Vec<f32>; MAX_TRACKS],
    /// Master minus channels with `vod` off.
    pub vod: Vec<f32>,
    /// What the monitoring device plays.
    pub monitor: Vec<f32>,
}

impl MixOutput {
    /// The bus a recording track id names (see `output::tracks`).
    pub fn bus(&self, b: Bus) -> &[f32] {
        match b {
            Bus::Master => &self.master,
            Bus::Track(i) => self.tracks.get(i as usize).map(|v| v.as_slice()).unwrap_or(&[]),
            Bus::Vod => &self.vod,
        }
    }
}

/// An output bus that can be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bus {
    Master,
    /// 0-based track index.
    Track(u8),
    Vod,
}

impl Bus {
    pub fn label(&self, cfg: &MixerConfig) -> String {
        match self {
            Bus::Master => "Master".into(),
            Bus::Track(i) => cfg.track_name(*i as usize),
            Bus::Vod => "VOD".into(),
        }
    }
}

/// Per-channel readouts for the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChannelReadout {
    /// Gain reduction of the first compressor/limiter in the chain.
    pub reduction_db: f32,
    /// Current ducking gain (dB, <= 0).
    pub duck_db: f32,
}

/// Mixes per-source blocks into the output buses and keeps meters.
#[derive(Debug, Default)]
pub struct Mixer {
    states: HashMap<SourceId, ChannelState>,
    pub meters: HashMap<SourceId, Meter>,
    pub readouts: HashMap<SourceId, ChannelReadout>,
    pub master_meter: Meter,
    pub track_meters: [Meter; MAX_TRACKS],
    pub vod_meter: Meter,
    /// Post-fader peak of each channel in the previous block (ducking keys).
    last_peak_db: HashMap<SourceId, f32>,
    master: BusState,
    tracks: [BusState; MAX_TRACKS],
    vod: BusState,
    monitor: BusState,
    scratch: Vec<f32>,
}

impl Mixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mix one block. `inputs` maps source -> interleaved stereo samples of
    /// exactly `frames` frames (shorter inputs are treated as padded with
    /// silence). Meters are post-fader.
    pub fn mix(
        &mut self,
        cfg: &MixerConfig,
        scene: Option<SceneId>,
        inputs: &HashMap<SourceId, Vec<f32>>,
        frames: usize,
        sample_rate: f32,
    ) -> MixOutput {
        let ch = super::CHANNELS;
        let n = frames * ch;
        let dt = frames as f32 / sample_rate;
        let mut out = MixOutput {
            master: vec![0f32; n],
            tracks: std::array::from_fn(|_| vec![0f32; n]),
            vod: vec![0f32; n],
            monitor: vec![0f32; n],
        };
        let mut used_tracks = [false; MAX_TRACKS];
        let mut peaks = HashMap::with_capacity(cfg.channels.len());
        for c in &cfg.channels {
            let st = self.states.entry(c.source).or_insert_with(|| ChannelState { last_gain: 1.0, ..Default::default() });
            let meter = self.meters.entry(c.source).or_default();
            let trigger_db = c.ducking.trigger.and_then(|t| self.last_peak_db.get(&t)).copied().unwrap_or(dsp::SILENCE_DB);
            let (d0, d1) = st.ducker.step(trigger_db, dt, &c.ducking);
            let Some(input) = inputs.get(&c.source) else {
                meter.update(Levels::default(), dt);
                peaks.insert(c.source, dsp::SILENCE_DB);
                continue;
            };
            self.scratch.clear();
            self.scratch.extend_from_slice(&input[..input.len().min(n)]);
            self.scratch.resize(n, 0.0);
            st.chain.process(&c.filters, &mut self.scratch, sample_rate);
            st.delay.process(&mut self.scratch, DelayLine::frames_for_ms(c.sync_offset_ms, sample_rate));
            filters::pan_mono(&mut self.scratch, c.pan, c.mono);
            let target = if cfg.effective_muted(c.source, scene) { 0.0 } else { dsp::db_to_lin(cfg.effective_gain_db(c.source, scene)) };
            dsp::apply_gain_ramp(&mut self.scratch, ch, st.last_gain, target);
            st.last_gain = target;
            if (d0, d1) != (1.0, 1.0) {
                dsp::apply_gain_ramp(&mut self.scratch, ch, d0, d1);
            }
            let levels = dsp::measure(&self.scratch);
            peaks.insert(c.source, levels.peak_db);
            meter.update(levels, dt);
            self.readouts.insert(c.source, ChannelReadout { reduction_db: st.chain.reduction_db(&c.filters), duck_db: st.ducker.gain_db() });
            let add = |dst: &mut Vec<f32>, src: &[f32]| dst.iter_mut().zip(src).for_each(|(o, s)| *o += *s);
            if c.monitor.to_outputs() {
                add(&mut out.master, &self.scratch);
                if c.vod {
                    add(&mut out.vod, &self.scratch);
                }
                for (t, used) in used_tracks.iter_mut().enumerate() {
                    if c.on_track(t) {
                        add(&mut out.tracks[t], &self.scratch);
                        *used = true;
                    }
                }
            }
            if c.monitor.to_monitor() {
                add(&mut out.monitor, &self.scratch);
            }
        }
        self.last_peak_db = peaks;
        let mg = dsp::db_to_lin(cfg.master_gain_db);
        let lim = cfg.limiter_enabled.then_some(&cfg.limiter);
        self.master.finish(&mut out.master, mg, lim, sample_rate);
        self.vod.finish(&mut out.vod, mg, lim, sample_rate);
        for (t, bus) in self.tracks.iter_mut().enumerate() {
            // Tracks are stems: no master fader, same limiter (and latency).
            bus.finish(&mut out.tracks[t], 1.0, lim, sample_rate);
            self.track_meters[t].update(if used_tracks[t] { dsp::measure(&out.tracks[t]) } else { Levels::default() }, dt);
        }
        self.monitor.finish(&mut out.monitor, 1.0, None, sample_rate);
        self.master_meter.update(dsp::measure(&out.master), dt);
        self.vod_meter.update(dsp::measure(&out.vod), dt);
        // Forget state for removed channels.
        let live = |k: &SourceId| cfg.channels.iter().any(|c| c.source == *k);
        self.states.retain(|k, _| live(k));
        self.meters.retain(|k, _| live(k));
        self.readouts.retain(|k, _| live(k));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn cfg_with(sources: &[SourceId]) -> MixerConfig {
        let mut c = MixerConfig { limiter_enabled: false, ..Default::default() };
        for s in sources {
            c.ensure_channel(*s, true);
        }
        c
    }

    #[test]
    fn global_vs_per_scene_mute() {
        let src = Uuid::new_v4();
        let (s1, s2) = (Uuid::new_v4(), Uuid::new_v4());
        let mut c = cfg_with(&[src]);
        assert!(!c.effective_muted(src, Some(s1)));
        c.toggle_muted(src, Some(s1));
        assert!(c.effective_muted(src, Some(s1)) && c.effective_muted(src, Some(s2)));
        c.toggle_muted(src, Some(s1));

        c.link = AudioLink::PerScene;
        assert!(c.toggle_muted(src, Some(s1)));
        assert!(c.effective_muted(src, Some(s1)));
        assert!(!c.effective_muted(src, Some(s2)), "override only affects scene 1");
        c.set_gain_db(src, Some(s2), -6.0);
        assert_eq!(c.effective_gain_db(src, Some(s2)), -6.0);
        assert_eq!(c.effective_gain_db(src, Some(s1)), 0.0);
        // switching back to global ignores overrides
        c.link = AudioLink::Global;
        assert!(!c.effective_muted(src, Some(s1)));
        c.link = AudioLink::PerScene;
        c.clear_override(src, s1);
        assert!(!c.effective_muted(src, Some(s1)));
    }

    #[test]
    fn unknown_channel_is_muted() {
        let c = MixerConfig::default();
        assert!(c.effective_muted(Uuid::new_v4(), None));
    }

    #[test]
    fn mix_sums_and_applies_gain_and_mute() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut cfg = cfg_with(&[a, b]);
        cfg.channel_mut(b).unwrap().gain_db = -6.0206;
        let mut m = Mixer::new();
        let mut inputs = HashMap::new();
        inputs.insert(a, vec![0.25f32; 960]);
        inputs.insert(b, vec![0.5f32; 960]);
        let out = m.mix(&cfg, None, &inputs, 480, 48000.0).master;
        assert_eq!(out.len(), 960);
        assert!((out[959] - 0.5).abs() < 1e-3, "{}", out[959]);

        cfg.channel_mut(a).unwrap().muted = true;
        // first block ramps down, second is fully muted
        m.mix(&cfg, None, &inputs, 480, 48000.0);
        let out = m.mix(&cfg, None, &inputs, 480, 48000.0).master;
        assert!((out[0] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn mix_clips_and_pads_short_input() {
        let a = Uuid::new_v4();
        let cfg = cfg_with(&[a]);
        let mut m = Mixer::new();
        let mut inputs = HashMap::new();
        inputs.insert(a, vec![2.0f32; 10]);
        let out = m.mix(&cfg, None, &inputs, 480, 48000.0).master;
        assert_eq!(out.len(), 960);
        assert_eq!(out[0], 1.0);
        assert_eq!(out[100], 0.0);
        assert!(m.master_meter.peak_db > -0.1);
    }

    #[test]
    fn removed_channels_are_forgotten() {
        let a = Uuid::new_v4();
        let mut cfg = cfg_with(&[a]);
        let mut m = Mixer::new();
        m.mix(&cfg, None, &HashMap::new(), 480, 48000.0);
        assert!(m.meters.contains_key(&a));
        cfg.channels.clear();
        m.mix(&cfg, None, &HashMap::new(), 480, 48000.0);
        assert!(m.meters.is_empty());
    }

    #[test]
    fn v1_channels_load_into_the_filter_chain() {
        let src = Uuid::new_v4();
        let v1 = format!(
            r#"{{"source":"{src}","gain_db":-3.0,"muted":false,
               "gate":{{"enabled":true,"threshold_db":-45.0,"hold_ms":150.0,"release_ms":200.0}},
               "compressor":{{"enabled":false,"threshold_db":-20.0,"ratio":3.0,"attack_ms":5.0,"release_ms":100.0,"makeup_db":2.0}}}}"#
        );
        let c: ChannelConfig = serde_json::from_str(&v1).unwrap();
        assert_eq!(c.gain_db, -3.0);
        assert_eq!(c.filters.len(), 2);
        assert!(matches!(c.filters[0].filter, FilterKind::NoiseGate(g) if g.threshold_db == -45.0 && g.enabled));
        assert!(c.filters[0].enabled);
        assert!(!c.filters[1].enabled, "a disabled v1 compressor stays disabled");
        assert_eq!((c.tracks, c.vod, c.monitor), (1, true, MonitorMode::Off));
        // Saved again it has no legacy keys, and round-trips.
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("\"gate\"") && json.contains("filters"));
        assert_eq!(serde_json::from_str::<ChannelConfig>(&json).unwrap(), c);
        // An explicitly empty chain is not refilled from legacy keys.
        let c2: ChannelConfig = serde_json::from_str(&format!(r#"{{"source":"{src}","filters":[],"gate":{{"enabled":true}}}}"#)).unwrap();
        assert!(c2.filters.is_empty());
        // Minimal v1 channel and v1 mixer config.
        let m: MixerConfig = serde_json::from_str(&format!(r#"{{"channels":[{{"source":"{src}"}}]}}"#)).unwrap();
        assert!(m.limiter_enabled && m.drift_correction);
        assert!(m.channels[0].filters.is_empty());
        assert_eq!(m.track_name(0), "Track 1");
    }

    #[test]
    fn buses_route_by_assignment() {
        let (mic, music, phones) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut cfg = cfg_with(&[mic, music, phones]);
        cfg.channel_mut(mic).unwrap().set_track(1, true); // tracks 1+2
        let mu = cfg.channel_mut(music).unwrap();
        mu.vod = false;
        mu.set_track(0, false);
        mu.set_track(2, true); // track 3 only
        cfg.channel_mut(phones).unwrap().monitor = MonitorMode::MonitorOnly;
        cfg.channel_mut(mic).unwrap().monitor = MonitorMode::MonitorAndOutput;
        let mut m = Mixer::new();
        let mut inputs = HashMap::new();
        inputs.insert(mic, vec![0.1f32; 960]);
        inputs.insert(music, vec![0.2f32; 960]);
        inputs.insert(phones, vec![0.4f32; 960]);
        let out = m.mix(&cfg, None, &inputs, 480, 48000.0);
        let v = |b: &[f32]| (b[959] * 10.0).round() / 10.0;
        assert_eq!(v(&out.master), 0.3, "mic + music, not the monitor-only channel");
        assert_eq!(v(&out.vod), 0.1, "VOD leaves the music out");
        assert_eq!(v(&out.tracks[0]), 0.1);
        assert_eq!(v(&out.tracks[1]), 0.1);
        assert_eq!(v(&out.tracks[2]), 0.2);
        assert_eq!(v(&out.tracks[3]), 0.0);
        assert_eq!(v(&out.monitor), 0.5, "mic + monitor-only channel");
        assert_eq!(out.bus(Bus::Track(2))[959], out.tracks[2][959]);
        assert!(m.track_meters[2].peak_db > -20.0 && m.track_meters[4].peak_db < -90.0);
    }

    #[test]
    fn music_ducks_under_the_mic_and_master_is_limited() {
        let (mic, music) = (Uuid::new_v4(), Uuid::new_v4());
        let mut cfg = cfg_with(&[mic, music]);
        cfg.limiter_enabled = true;
        cfg.channel_mut(music).unwrap().ducking = DuckSettings { enabled: true, trigger: Some(mic), threshold_db: -30.0, amount_db: -12.0, attack_ms: 20.0, hold_ms: 0.0, release_ms: 100.0, };
        let mut m = Mixer::new();
        let mut inputs = HashMap::new();
        inputs.insert(music, vec![0.5f32; 960]);
        for _ in 0..5 {
            m.mix(&cfg, None, &inputs, 480, 48000.0);
        }
        assert_eq!(m.readouts[&music].duck_db, 0.0, "mic silent: no ducking");
        inputs.insert(mic, vec![0.9f32; 960]);
        let mut out = MixOutput::default();
        for _ in 0..10 {
            out = m.mix(&cfg, None, &inputs, 480, 48000.0);
        }
        assert!((m.readouts[&music].duck_db + 12.0).abs() < 1e-3, "{}", m.readouts[&music].duck_db);
        // 0.9 + 0.5 would clip; the limiter holds -1 dBFS.
        let ceil = dsp::db_to_lin(-1.0);
        assert!(out.master.iter().all(|x| x.abs() <= ceil + 1e-4));
        assert!(out.master[959] > 0.6, "{}", out.master[959]);
    }
}
