//! Per-source filter chain (gain, gate, compressor, 3-band EQ, limiter,
//! polarity) plus the look-ahead limiter, delay line and pan/mono stage used
//! by the mixer. Everything works in place on interleaved stereo f32.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::dsp::{self, Compressor, CompressorSettings, GateSettings, NoiseGate};

// ---- look-ahead limiter -------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimiterSettings {
    /// Output ceiling in dBFS.
    pub ceiling_db: f32,
    pub release_ms: f32,
    /// Look-ahead (and added latency) in ms.
    pub lookahead_ms: f32,
}

impl Default for LimiterSettings {
    fn default() -> Self {
        Self { ceiling_db: -1.0, release_ms: 80.0, lookahead_ms: 5.0 }
    }
}

/// Brick-wall limiter with look-ahead. The output never exceeds the ceiling:
/// the smoothed gain is clamped to the gain the delayed sample itself needs.
#[derive(Debug, Clone, Default)]
pub struct Limiter {
    delay: VecDeque<(f32, f32, f32)>, // (l, r, required gain)
    window: VecDeque<(u64, f32)>,     // monotonic min of required gain
    n: u64,
    gain: f32,
    lookahead: usize,
    sr: f32,
}

impl Limiter {
    pub fn new() -> Self {
        Self { gain: 1.0, ..Default::default() }
    }

    /// Current gain reduction in dB (<= 0), for a meter.
    pub fn reduction_db(&self) -> f32 {
        dsp::lin_to_db(self.gain).min(0.0)
    }

    pub fn process(&mut self, buf: &mut [f32], sr: f32, s: &LimiterSettings) {
        let look = ((s.lookahead_ms.clamp(0.0, 20.0) * 0.001 * sr) as usize).max(1);
        if look != self.lookahead || sr != self.sr {
            // (Re)initialise; a click here is fine (settings change only).
            *self = Self { gain: 1.0, lookahead: look, sr, ..Default::default() };
            for _ in 0..look {
                self.delay.push_back((0.0, 0.0, 1.0));
            }
        }
        let ceil = dsp::db_to_lin(s.ceiling_db.min(0.0)).max(1e-4);
        let rel = dsp::time_coeff(s.release_ms.max(1.0), sr);
        // Attack reaches the target within the look-ahead window.
        let att = dsp::time_coeff((s.lookahead_ms.max(0.05)) / 3.0, sr);
        for frame in buf.chunks_mut(2) {
            let (l, r) = (frame[0], *frame.get(1).unwrap_or(&frame[0]));
            let peak = l.abs().max(r.abs());
            let req = if peak > ceil { ceil / peak } else { 1.0 };
            // sliding window minimum over the last look+1 required gains
            while self.window.back().map(|(_, g)| *g >= req).unwrap_or(false) {
                self.window.pop_back();
            }
            self.window.push_back((self.n, req));
            while self.window.front().map(|(i, _)| *i + (look as u64) < self.n).unwrap_or(false) {
                self.window.pop_front();
            }
            self.n += 1;
            let target = self.window.front().map(|(_, g)| *g).unwrap_or(1.0);
            let c = if target < self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * c;
            self.delay.push_back((l, r, req));
            let (dl, dr, dreq) = self.delay.pop_front().unwrap_or((0.0, 0.0, 1.0));
            let g = self.gain.min(dreq);
            frame[0] = dl * g;
            if frame.len() > 1 {
                frame[1] = dr * g;
            }
        }
    }
}

// ---- 3-band EQ ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub low_db: f32,
    pub low_hz: f32,
    pub mid_db: f32,
    pub mid_hz: f32,
    pub mid_q: f32,
    pub high_db: f32,
    pub high_hz: f32,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self { low_db: 0.0, low_hz: 120.0, mid_db: 0.0, mid_hz: 1500.0, mid_q: 0.9, high_db: 0.0, high_hz: 8000.0 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    /// RBJ audio-EQ-cookbook filters.
    fn shelf(low: bool, hz: f32, db: f32, sr: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w0 = std::f32::consts::TAU * hz.clamp(10.0, sr * 0.45) / sr;
        let (cw, sw) = (w0.cos(), w0.sin());
        let alpha = sw / 2.0 * std::f32::consts::SQRT_2; // S = 1
        let sa = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if low {
            (
                a * ((a + 1.0) - (a - 1.0) * cw + sa),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                a * ((a + 1.0) - (a - 1.0) * cw - sa),
                (a + 1.0) + (a - 1.0) * cw + sa,
                -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                (a + 1.0) + (a - 1.0) * cw - sa,
            )
        } else {
            (
                a * ((a + 1.0) + (a - 1.0) * cw + sa),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                a * ((a + 1.0) + (a - 1.0) * cw - sa),
                (a + 1.0) - (a - 1.0) * cw + sa,
                2.0 * ((a - 1.0) - (a + 1.0) * cw),
                (a + 1.0) - (a - 1.0) * cw - sa,
            )
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }
    fn peak(hz: f32, db: f32, q: f32, sr: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w0 = std::f32::consts::TAU * hz.clamp(10.0, sr * 0.45) / sr;
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let cw = w0.cos();
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: -2.0 * cw / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: -2.0 * cw / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn run(&mut self, c: &Biquad, x: f32) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

#[derive(Debug, Clone, Default)]
pub struct Eq3 {
    cfg: Option<(EqSettings, f32)>,
    coeffs: [Biquad; 3],
    state: [[BiquadState; 3]; 2],
}

impl Eq3 {
    pub fn process(&mut self, buf: &mut [f32], sr: f32, s: &EqSettings) {
        if self.cfg != Some((*s, sr)) {
            self.coeffs = [
                Biquad::shelf(true, s.low_hz, s.low_db, sr),
                Biquad::peak(s.mid_hz, s.mid_db, s.mid_q, sr),
                Biquad::shelf(false, s.high_hz, s.high_db, sr),
            ];
            self.cfg = Some((*s, sr));
        }
        for frame in buf.chunks_mut(2) {
            for (ch, x) in frame.iter_mut().enumerate() {
                let mut v = *x;
                for (b, c) in self.coeffs.iter().enumerate() {
                    v = self.state[ch][b].run(c, v);
                }
                *x = v;
            }
        }
    }
}

// ---- delay line (sync offset) -----------------------------------------------

/// Fixed delay in frames for interleaved stereo.
#[derive(Debug, Clone, Default)]
pub struct DelayLine {
    buf: VecDeque<f32>,
    frames: usize,
}

impl DelayLine {
    pub const MAX_MS: f32 = 2000.0;

    pub fn frames_for_ms(ms: f32, sr: f32) -> usize {
        (ms.clamp(0.0, Self::MAX_MS) * 0.001 * sr).round() as usize
    }

    /// Delay `buf` by `frames`. Changing the delay inserts silence or skips
    /// audio once.
    pub fn process(&mut self, buf: &mut [f32], frames: usize) {
        if frames != self.frames {
            let want = frames * 2;
            let have = self.buf.len();
            if want > have {
                for _ in 0..want - have {
                    self.buf.push_front(0.0);
                }
            } else {
                self.buf.drain(..have - want);
            }
            self.frames = frames;
        }
        if frames == 0 {
            return;
        }
        self.buf.extend(buf.iter().copied());
        for x in buf.iter_mut() {
            *x = self.buf.pop_front().unwrap_or(0.0);
        }
    }
}

/// Mono fold-down then balance pan (-1 = left .. +1 = right). Centre and
/// unity leave the signal untouched.
pub fn pan_mono(buf: &mut [f32], pan: f32, mono: bool) {
    let pan = pan.clamp(-1.0, 1.0);
    let gl = if pan > 0.0 { 1.0 - pan } else { 1.0 };
    let gr = if pan < 0.0 { 1.0 + pan } else { 1.0 };
    if !mono && gl == 1.0 && gr == 1.0 {
        return;
    }
    for f in buf.chunks_mut(2) {
        if f.len() < 2 {
            continue;
        }
        if mono {
            let m = 0.5 * (f[0] + f[1]);
            f[0] = m;
            f[1] = m;
        }
        f[0] *= gl;
        f[1] *= gr;
    }
}

// ---- the chain ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FilterKind {
    Gain { db: f32 },
    NoiseGate(GateSettings),
    Compressor(CompressorSettings),
    Eq(EqSettings),
    Limiter(LimiterSettings),
    InvertPolarity,
}

impl FilterKind {
    pub fn label(&self) -> &'static str {
        match self {
            FilterKind::Gain { .. } => "Gain",
            FilterKind::NoiseGate(_) => "Noise gate",
            FilterKind::Compressor(_) => "Compressor",
            FilterKind::Eq(_) => "3-band EQ",
            FilterKind::Limiter(_) => "Limiter",
            FilterKind::InvertPolarity => "Invert polarity",
        }
    }
    pub fn templates() -> Vec<FilterKind> {
        vec![
            FilterKind::NoiseGate(GateSettings { enabled: true, ..Default::default() }),
            FilterKind::Compressor(CompressorSettings { enabled: true, ..Default::default() }),
            FilterKind::Eq(EqSettings::default()),
            FilterKind::Gain { db: 0.0 },
            FilterKind::Limiter(LimiterSettings::default()),
            FilterKind::InvertPolarity,
        ]
    }
    fn same_kind(&self, other: &FilterKind) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilterSlot {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub filter: FilterKind,
}

fn yes() -> bool {
    true
}

impl FilterSlot {
    pub fn new(filter: FilterKind) -> Self {
        Self { enabled: true, filter }
    }
}

#[derive(Debug, Clone)]
enum FilterState {
    None,
    Gate(NoiseGate),
    Comp(Compressor),
    Eq(Box<Eq3>),
    Limiter(Box<Limiter>),
}

impl FilterState {
    fn for_kind(k: &FilterKind) -> Self {
        match k {
            FilterKind::NoiseGate(_) => FilterState::Gate(NoiseGate::new()),
            FilterKind::Compressor(_) => FilterState::Comp(Compressor::new()),
            FilterKind::Eq(_) => FilterState::Eq(Box::default()),
            FilterKind::Limiter(_) => FilterState::Limiter(Box::new(Limiter::new())),
            _ => FilterState::None,
        }
    }
}

/// Runtime state for one channel's chain. Survives parameter edits; is
/// rebuilt per slot when a slot's kind changes (add/remove/reorder).
#[derive(Debug, Clone, Default)]
pub struct ChainState {
    states: Vec<(FilterKind, FilterState)>,
}

impl ChainState {
    pub fn process(&mut self, chain: &[FilterSlot], buf: &mut [f32], sr: f32) {
        if self.states.len() != chain.len() || self.states.iter().zip(chain).any(|((k, _), s)| !k.same_kind(&s.filter)) {
            // Keep state for slots that kept their kind at the same index.
            let mut old = std::mem::take(&mut self.states);
            self.states = chain
                .iter()
                .enumerate()
                .map(|(i, s)| match old.get_mut(i) {
                    Some((k, st)) if k.same_kind(&s.filter) => (s.filter, std::mem::replace(st, FilterState::None)),
                    _ => (s.filter, FilterState::for_kind(&s.filter)),
                })
                .collect();
        }
        for (slot, (k, st)) in chain.iter().zip(self.states.iter_mut()) {
            *k = slot.filter;
            if !slot.enabled {
                continue;
            }
            match (&slot.filter, st) {
                (FilterKind::Gain { db }, _) => {
                    let g = dsp::db_to_lin(*db);
                    buf.iter_mut().for_each(|x| *x *= g);
                }
                (FilterKind::InvertPolarity, _) => buf.iter_mut().for_each(|x| *x = -*x),
                (FilterKind::NoiseGate(s), FilterState::Gate(g)) => g.process(buf, 2, sr, &GateSettings { enabled: true, ..*s }),
                (FilterKind::Compressor(s), FilterState::Comp(c)) => c.process(buf, 2, sr, &CompressorSettings { enabled: true, ..*s }),
                (FilterKind::Eq(s), FilterState::Eq(e)) => e.process(buf, sr, s),
                (FilterKind::Limiter(s), FilterState::Limiter(l)) => l.process(buf, sr, s),
                _ => {}
            }
        }
    }

    /// Gain reduction of the first compressor/limiter, for the strip's GR
    /// readout.
    pub fn reduction_db(&self, chain: &[FilterSlot]) -> f32 {
        for (slot, (_, st)) in chain.iter().zip(&self.states) {
            if !slot.enabled {
                continue;
            }
            match (&slot.filter, st) {
                (FilterKind::Compressor(s), FilterState::Comp(c)) => return c.reduction_db(s),
                (FilterKind::Limiter(_), FilterState::Limiter(l)) => return l.reduction_db(),
                _ => {}
            }
        }
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::dsp::measure;

    fn sine(amp: f32, hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = amp * (i as f32 * std::f32::consts::TAU * hz / 48000.0).sin();
                [v, v]
            })
            .collect()
    }

    #[test]
    fn limiter_holds_ceiling() {
        let s = LimiterSettings { ceiling_db: -1.0, release_ms: 50.0, lookahead_ms: 5.0 };
        let mut l = Limiter::new();
        let mut b = sine(2.0, 440.0, 48000); // +6 dBFS
        // a sudden transient too
        b[20000] = 8.0;
        b[20001] = -8.0;
        for chunk in b.chunks_mut(960) {
            l.process(chunk, 48000.0, &s);
        }
        let ceil = dsp::db_to_lin(-1.0);
        let max = b.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(max <= ceil + 1e-5, "max {max} > ceiling {ceil}");
        assert!(measure(&b[40000..]).peak_db > -2.0, "still loud, just limited");
        assert!(l.reduction_db() < -5.0);
    }

    #[test]
    fn limiter_passes_quiet_audio_delayed() {
        let s = LimiterSettings::default();
        let mut l = Limiter::new();
        let orig = sine(0.25, 440.0, 4800);
        let mut b = orig.clone();
        l.process(&mut b, 48000.0, &s);
        let d = (0.005 * 48000.0) as usize * 2;
        for i in d..orig.len() {
            assert!((b[i] - orig[i - d]).abs() < 1e-6);
        }
    }

    #[test]
    fn delay_line_shifts_and_resizes() {
        let mut d = DelayLine::default();
        let mut b: Vec<f32> = (1..=8).map(|x| x as f32).collect();
        d.process(&mut b, 2);
        assert_eq!(b, vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0]);
        let mut b: Vec<f32> = (9..=12).map(|x| x as f32).collect();
        d.process(&mut b, 2);
        assert_eq!(b, vec![5.0, 6.0, 7.0, 8.0]);
        // back to zero delay: passes through
        let mut b = vec![1.0, 1.0];
        d.process(&mut b, 0);
        assert_eq!(b, vec![1.0, 1.0]);
        assert_eq!(DelayLine::frames_for_ms(100.0, 48000.0), 4800);
        assert_eq!(DelayLine::frames_for_ms(99999.0, 48000.0), 96000);
    }

    #[test]
    fn pan_and_mono() {
        let mut b = vec![1.0, 0.0, 1.0, 0.0];
        pan_mono(&mut b, 0.0, true);
        assert_eq!(b, vec![0.5, 0.5, 0.5, 0.5]);
        let mut b = vec![1.0, 1.0];
        pan_mono(&mut b, -1.0, false);
        assert_eq!(b, vec![1.0, 0.0]);
        let mut b = vec![1.0, 1.0];
        pan_mono(&mut b, 0.5, false);
        assert_eq!(b, vec![0.5, 1.0]);
        let mut b = vec![0.3, -0.2];
        pan_mono(&mut b, 0.0, false);
        assert_eq!(b, vec![0.3, -0.2]);
    }

    #[test]
    fn eq_boosts_and_cuts_bands() {
        let mut e = Eq3::default();
        let s = EqSettings { low_db: 6.0, high_db: -12.0, ..Default::default() };
        let mut low = sine(0.1, 50.0, 48000);
        e.process(&mut low, 48000.0, &s);
        let gain_low = measure(&low[48000..]).rms_db - measure(&sine(0.1, 50.0, 48000)[48000..]).rms_db;
        assert!((gain_low - 6.0).abs() < 1.0, "low shelf {gain_low}");
        let mut e = Eq3::default();
        let mut high = sine(0.1, 15000.0, 48000);
        e.process(&mut high, 48000.0, &s);
        let gain_high = measure(&high[48000..]).rms_db - measure(&sine(0.1, 15000.0, 48000)[48000..]).rms_db;
        assert!((gain_high + 12.0).abs() < 1.5, "high shelf {gain_high}");
        // flat EQ is transparent at 1 kHz
        let mut e = Eq3::default();
        let mut mid = sine(0.1, 1000.0, 9600);
        let orig = mid.clone();
        e.process(&mut mid, 48000.0, &EqSettings::default());
        assert!(mid.iter().zip(&orig).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn chain_runs_in_order_and_keeps_state() {
        let chain = vec![
            FilterSlot::new(FilterKind::Gain { db: -6.0206 }),
            FilterSlot { enabled: false, filter: FilterKind::Gain { db: -40.0 } },
            FilterSlot::new(FilterKind::InvertPolarity),
        ];
        let mut st = ChainState::default();
        let mut b = vec![1.0f32; 4];
        st.process(&chain, &mut b, 48000.0);
        assert!(b.iter().all(|x| (x + 0.5).abs() < 1e-4), "{b:?}");
        // serde round trip of the chain
        let toml = toml::to_string(&ChainHolder { filters: chain.clone() }).unwrap();
        let back: ChainHolder = toml::from_str(&toml).unwrap();
        assert_eq!(back.filters, chain);
        // reorder keeps working
        let chain2 = vec![chain[2], chain[0]];
        let mut b = vec![1.0f32; 2];
        st.process(&chain2, &mut b, 48000.0);
        assert!((b[0] + 0.5).abs() < 1e-4);
    }

    #[derive(Serialize, Deserialize)]
    struct ChainHolder {
        filters: Vec<FilterSlot>,
    }
}
