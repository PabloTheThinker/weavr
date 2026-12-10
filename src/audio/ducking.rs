//! Sidechain ducking: a channel (e.g. music) is turned down while another
//! channel (the trigger, e.g. the mic) is above a threshold.
//!
//! The trigger level is the trigger channel's post-fader peak from the
//! previous 10 ms block, so channels can be processed in any order (and two
//! channels may duck each other) at the cost of 10 ms of detection latency.

use serde::{Deserialize, Serialize};

use super::dsp;
use crate::model::SourceId;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuckSettings {
    pub enabled: bool,
    /// Source whose level triggers ducking.
    pub trigger: Option<SourceId>,
    /// Trigger level above which ducking engages (dBFS).
    pub threshold_db: f32,
    /// How far to turn this channel down (dB, negative).
    pub amount_db: f32,
    pub attack_ms: f32,
    /// Keep ducking this long after the trigger drops (bridges pauses
    /// between words).
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for DuckSettings {
    fn default() -> Self {
        Self { enabled: false, trigger: None, threshold_db: -35.0, amount_db: -15.0, attack_ms: 60.0, hold_ms: 400.0, release_ms: 600.0 }
    }
}

/// Per-channel ducking state. Gain moves in dB, linearly in time.
#[derive(Debug, Clone, Default)]
pub struct Ducker {
    gain_db: f32,
    hold_left_s: f32,
}

impl Ducker {
    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    /// Advance one block. Returns (gain at block start, gain at block end)
    /// as linear factors, for a click-free ramp.
    pub fn step(&mut self, trigger_peak_db: f32, dt_s: f32, s: &DuckSettings) -> (f32, f32) {
        let start = dsp::db_to_lin(self.gain_db);
        if !s.enabled || s.trigger.is_none() {
            self.gain_db = 0.0;
            self.hold_left_s = 0.0;
            return (start, 1.0);
        }
        let amount = s.amount_db.clamp(-60.0, 0.0);
        let active = if trigger_peak_db >= s.threshold_db {
            self.hold_left_s = s.hold_ms.max(0.0) * 0.001;
            true
        } else if self.hold_left_s > 0.0 {
            self.hold_left_s -= dt_s;
            true
        } else {
            false
        };
        let (target, time_ms) = if active { (amount, s.attack_ms) } else { (0.0, s.release_ms) };
        // Full swing (|amount| dB) takes `time_ms`.
        let rate = if time_ms <= 0.0 { f32::INFINITY } else { amount.abs().max(1.0) / (time_ms * 0.001) };
        let step = rate * dt_s;
        if self.gain_db > target {
            self.gain_db = (self.gain_db - step).max(target);
        } else {
            self.gain_db = (self.gain_db + step).min(target);
        }
        (start, dsp::db_to_lin(self.gain_db))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ducks_while_trigger_speaks_then_recovers() {
        let s = DuckSettings {
            enabled: true,
            trigger: Some(uuid::Uuid::nil()),
            threshold_db: -30.0,
            amount_db: -12.0,
            attack_ms: 50.0,
            hold_ms: 100.0,
            release_ms: 500.0,
        };
        let mut d = Ducker::default();
        let dt = 0.01;
        // quiet trigger: nothing happens
        for _ in 0..10 {
            assert_eq!(d.step(-50.0, dt, &s), (1.0, 1.0));
        }
        // speaking: reaches -12 dB within the attack time
        for _ in 0..5 {
            d.step(-10.0, dt, &s);
        }
        assert!((d.gain_db() + 12.0).abs() < 1e-3, "{}", d.gain_db());
        // brief pause shorter than hold: stays ducked
        for _ in 0..8 {
            d.step(-60.0, dt, &s);
        }
        assert!((d.gain_db() + 12.0).abs() < 1e-3);
        // long silence: back to 0 dB after hold + release
        for _ in 0..60 {
            d.step(-60.0, dt, &s);
        }
        assert_eq!(d.gain_db(), 0.0);
    }

    #[test]
    fn disabled_or_no_trigger_is_unity() {
        let mut d = Ducker::default();
        let s = DuckSettings { enabled: true, trigger: None, ..Default::default() };
        assert_eq!(d.step(0.0, 0.01, &s), (1.0, 1.0));
        let s = DuckSettings { enabled: false, trigger: Some(uuid::Uuid::nil()), ..Default::default() };
        assert_eq!(d.step(0.0, 0.01, &s), (1.0, 1.0));
    }

    #[test]
    fn ramp_endpoints_are_continuous() {
        let s = DuckSettings { enabled: true, trigger: Some(uuid::Uuid::nil()), ..Default::default() };
        let mut d = Ducker::default();
        let (_, e1) = d.step(0.0, 0.01, &s);
        let (s2, _) = d.step(0.0, 0.01, &s);
        assert_eq!(e1, s2);
        assert!(e1 < 1.0);
    }
}
