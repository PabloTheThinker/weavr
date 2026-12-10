//! Gain, noise gate, compressor and meters. Operate in place on interleaved
//! stereo f32 blocks.

use serde::{Deserialize, Serialize};

pub const SILENCE_DB: f32 = -100.0;

pub fn db_to_lin(db: f32) -> f32 {
    if db <= SILENCE_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

pub fn lin_to_db(x: f32) -> f32 {
    if x <= 1e-5 {
        SILENCE_DB
    } else {
        (20.0 * x.log10()).max(SILENCE_DB)
    }
}

/// One-pole smoothing coefficient for a time constant in ms.
pub fn time_coeff(ms: f32, sample_rate: f32) -> f32 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (ms * 0.001 * sample_rate)).exp()
    }
}

/// Apply a gain that ramps linearly from `from` to `to` across the block
/// (avoids zipper noise when a fader moves).
pub fn apply_gain_ramp(buf: &mut [f32], channels: usize, from: f32, to: f32) {
    let frames = buf.len() / channels.max(1);
    if frames == 0 {
        return;
    }
    if (from - to).abs() < 1e-7 {
        for s in buf.iter_mut() {
            *s *= to;
        }
        return;
    }
    for (i, frame) in buf.chunks_mut(channels).enumerate() {
        let g = from + (to - from) * ((i + 1) as f32 / frames as f32);
        for s in frame {
            *s *= g;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GateSettings {
    pub enabled: bool,
    pub threshold_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for GateSettings {
    fn default() -> Self {
        Self { enabled: false, threshold_db: -45.0, attack_ms: 2.0, hold_ms: 150.0, release_ms: 120.0 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NoiseGate {
    gain: f32,
    hold_left: f32,
}

impl NoiseGate {
    pub fn new() -> Self {
        Self { gain: 0.0, hold_left: 0.0 }
    }
    pub fn gain(&self) -> f32 {
        self.gain
    }
    pub fn process(&mut self, buf: &mut [f32], channels: usize, sr: f32, s: &GateSettings) {
        if !s.enabled {
            self.gain = 1.0;
            return;
        }
        let thr = db_to_lin(s.threshold_db);
        let att = time_coeff(s.attack_ms, sr);
        let rel = time_coeff(s.release_ms, sr);
        let hold = s.hold_ms * 0.001 * sr;
        for frame in buf.chunks_mut(channels) {
            let peak = frame.iter().fold(0f32, |m, x| m.max(x.abs()));
            let target = if peak >= thr {
                self.hold_left = hold;
                1.0
            } else if self.hold_left > 0.0 {
                self.hold_left -= 1.0;
                1.0
            } else {
                0.0
            };
            let c = if target > self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * c;
            for x in frame.iter_mut() {
                *x *= self.gain;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompressorSettings {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
}

impl Default for CompressorSettings {
    fn default() -> Self {
        Self { enabled: false, threshold_db: -18.0, ratio: 4.0, attack_ms: 5.0, release_ms: 80.0, makeup_db: 0.0 }
    }
}

/// Static gain reduction (dB, <= 0) for a level in dB. Hard knee.
pub fn compressor_gain_db(level_db: f32, threshold_db: f32, ratio: f32) -> f32 {
    if level_db <= threshold_db || ratio <= 1.0 {
        0.0
    } else {
        let over = level_db - threshold_db;
        -(over - over / ratio)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Compressor {
    env_db: f32,
}

impl Compressor {
    pub fn new() -> Self {
        Self { env_db: SILENCE_DB }
    }
    /// Current gain reduction in dB (<= 0), for a GR meter.
    pub fn reduction_db(&self, s: &CompressorSettings) -> f32 {
        compressor_gain_db(self.env_db, s.threshold_db, s.ratio)
    }
    pub fn process(&mut self, buf: &mut [f32], channels: usize, sr: f32, s: &CompressorSettings) {
        if !s.enabled {
            return;
        }
        let att = time_coeff(s.attack_ms, sr);
        let rel = time_coeff(s.release_ms, sr);
        let makeup = db_to_lin(s.makeup_db);
        for frame in buf.chunks_mut(channels) {
            let peak = frame.iter().fold(0f32, |m, x| m.max(x.abs()));
            let lvl = lin_to_db(peak);
            let c = if lvl > self.env_db { att } else { rel };
            self.env_db = lvl + (self.env_db - lvl) * c;
            let g = db_to_lin(compressor_gain_db(self.env_db, s.threshold_db, s.ratio)) * makeup;
            for x in frame.iter_mut() {
                *x *= g;
            }
        }
    }
}

/// Peak and RMS of one block, in dBFS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    pub peak_db: f32,
    pub rms_db: f32,
}

impl Default for Levels {
    fn default() -> Self {
        Self { peak_db: SILENCE_DB, rms_db: SILENCE_DB }
    }
}

pub fn measure(buf: &[f32]) -> Levels {
    if buf.is_empty() {
        return Levels::default();
    }
    let mut peak = 0f32;
    let mut sum = 0f64;
    for &x in buf {
        peak = peak.max(x.abs());
        sum += (x as f64) * (x as f64);
    }
    let rms = (sum / buf.len() as f64).sqrt() as f32;
    Levels { peak_db: lin_to_db(peak), rms_db: lin_to_db(rms) }
}

/// UI meter with fast attack, slow decay and a peak-hold marker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    pub peak_db: f32,
    pub rms_db: f32,
    pub hold_db: f32,
    hold_age_s: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self { peak_db: SILENCE_DB, rms_db: SILENCE_DB, hold_db: SILENCE_DB, hold_age_s: 0.0 }
    }
}

impl Meter {
    /// Decay rate in dB per second.
    pub const DECAY_DB_S: f32 = 24.0;
    pub const HOLD_S: f32 = 1.5;

    pub fn update(&mut self, l: Levels, dt_s: f32) {
        let decay = Self::DECAY_DB_S * dt_s;
        self.peak_db = l.peak_db.max(self.peak_db - decay).max(SILENCE_DB);
        self.rms_db = l.rms_db.max(self.rms_db - decay).max(SILENCE_DB);
        if l.peak_db >= self.hold_db {
            self.hold_db = l.peak_db;
            self.hold_age_s = 0.0;
        } else {
            self.hold_age_s += dt_s;
            if self.hold_age_s > Self::HOLD_S {
                self.hold_db = (self.hold_db - decay).max(self.peak_db);
            }
        }
    }
    /// Map dB to a 0..1 meter fraction (-60 dB .. 0 dB).
    pub fn fraction(db: f32) -> f32 {
        ((db + 60.0) / 60.0).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = amp * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin();
                [v, v]
            })
            .collect()
    }

    #[test]
    fn db_conversions() {
        assert!((db_to_lin(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_lin(-6.0206) - 0.5).abs() < 1e-4);
        assert!((lin_to_db(0.5) + 6.0206).abs() < 1e-3);
        assert_eq!(db_to_lin(SILENCE_DB), 0.0);
        assert_eq!(lin_to_db(0.0), SILENCE_DB);
    }

    #[test]
    fn gain_ramp_hits_target() {
        let mut b = vec![1.0; 8];
        apply_gain_ramp(&mut b, 2, 0.0, 1.0);
        assert!((b[6] - 1.0).abs() < 1e-6 && (b[7] - 1.0).abs() < 1e-6);
        assert!(b[0] < b[2]);
        let mut b = vec![1.0; 4];
        apply_gain_ramp(&mut b, 2, 0.5, 0.5);
        assert!(b.iter().all(|&x| x == 0.5));
    }

    #[test]
    fn measure_sine() {
        let b = sine(0.5, 4800);
        let l = measure(&b);
        assert!((l.peak_db + 6.02).abs() < 0.1, "{l:?}");
        // RMS of a sine is peak - 3.01 dB
        assert!((l.rms_db + 9.03).abs() < 0.1, "{l:?}");
        assert_eq!(measure(&[]).peak_db, SILENCE_DB);
    }

    #[test]
    fn gate_closes_on_quiet_and_opens_on_loud() {
        let s = GateSettings { enabled: true, threshold_db: -40.0, attack_ms: 1.0, hold_ms: 20.0, release_ms: 5.0 };
        let mut g = NoiseGate::new();
        let mut quiet = sine(0.001, 4800); // -60 dB
        g.process(&mut quiet, 2, 48000.0, &s);
        assert!(g.gain() < 0.01);
        assert!(measure(&quiet[4000..]).peak_db < -90.0);
        let mut loud = sine(0.5, 4800);
        g.process(&mut loud, 2, 48000.0, &s);
        assert!(g.gain() > 0.99);
        assert!(measure(&loud[4000..]).peak_db > -6.5);
    }

    #[test]
    fn disabled_gate_passes_through() {
        let mut g = NoiseGate::new();
        let mut b = sine(0.001, 480);
        let orig = b.clone();
        g.process(&mut b, 2, 48000.0, &GateSettings::default());
        assert_eq!(b, orig);
    }

    #[test]
    fn compressor_curve() {
        assert_eq!(compressor_gain_db(-30.0, -20.0, 4.0), 0.0);
        assert!((compressor_gain_db(-8.0, -20.0, 4.0) + 9.0).abs() < 1e-5);
        assert_eq!(compressor_gain_db(0.0, -20.0, 1.0), 0.0);
    }

    #[test]
    fn compressor_reduces_loud_signal() {
        let s = CompressorSettings { enabled: true, threshold_db: -20.0, ratio: 4.0, attack_ms: 0.5, release_ms: 50.0, makeup_db: 0.0 };
        let mut c = Compressor::new();
        let mut b = sine(1.0, 9600); // 0 dBFS peak
        c.process(&mut b, 2, 48000.0, &s);
        let l = measure(&b[9000..]);
        // ideal: -20 + 20/4 = -15 dB; envelope ripple allows some slack
        assert!(l.peak_db < -10.0 && l.peak_db > -20.0, "{l:?}");
        assert!(c.reduction_db(&s) < -5.0);
    }

    #[test]
    fn meter_decays_and_holds() {
        let mut m = Meter::default();
        m.update(Levels { peak_db: -6.0, rms_db: -12.0 }, 0.01);
        assert_eq!(m.peak_db, -6.0);
        assert_eq!(m.hold_db, -6.0);
        m.update(Levels::default(), 0.5);
        assert!((m.peak_db - (-6.0 - 12.0)).abs() < 1e-4);
        assert_eq!(m.hold_db, -6.0, "hold survives 0.5 s");
        m.update(Levels::default(), 2.0);
        assert!(m.hold_db < -6.0);
        assert_eq!(Meter::fraction(0.0), 1.0);
        assert_eq!(Meter::fraction(-80.0), 0.0);
    }
}
