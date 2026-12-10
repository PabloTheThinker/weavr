//! Adaptive resampling / clock-drift correction.
//!
//! Every capture device runs on its own clock, so "48 kHz" from a USB mic
//! and from the desktop monitor differ by tens to hundreds of ppm. With a
//! plain FIFO the ring slowly fills (latency grows, then drops audio) or
//! drains (silence gaps, clicks). [`DriftCorrector`] keeps each source's ring
//! at a small target fill by resampling it with a ratio steered by a PI
//! controller on the (smoothed) fill level. The resampler is rubato's
//! `FastFixedOut` (polynomial interpolation, fixed output block, ratio
//! changes ramped inside a block so steering never clicks).

use rubato::{FastFixedOut, PolynomialDegree, Resampler};

use crate::capture::frames::AudioRing;

/// Max steering, relative. 0.5 % is ~5000 ppm, far above real clock drift,
/// yet inaudible as a pitch change (< 0.09 semitone).
const MAX_ADJ: f64 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftParams {
    /// Ring fill (frames) the controller holds.
    pub target_frames: usize,
    /// Fill above which audio is dropped at once (e.g. after a stall).
    pub max_frames: usize,
    pub kp: f64,
    pub ki: f64,
}

impl Default for DriftParams {
    fn default() -> Self {
        // 30 ms of cushion; jump-correct beyond 200 ms.
        Self { target_frames: 1440, max_frames: 9600, kp: 2.0e-6, ki: 2.0e-9 }
    }
}

pub struct DriftCorrector {
    rs: FastFixedOut<f32>,
    frames_out: usize,
    p: DriftParams,
    primed: bool,
    level_ema: f64,
    integral: f64,
    adj: f64,
    in_buf: [Vec<f32>; 2],
    out_buf: [Vec<f32>; 2],
    pub underruns: u64,
    pub jumps: u64,
}

impl std::fmt::Debug for DriftCorrector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriftCorrector").field("adj_ppm", &(self.adj * 1e6)).field("level", &self.level_ema).finish()
    }
}

impl DriftCorrector {
    pub fn new(frames_out: usize, p: DriftParams) -> Self {
        let rs = FastFixedOut::<f32>::new(1.0, 1.0 + 4.0 * MAX_ADJ, PolynomialDegree::Cubic, frames_out, 2).expect("valid resampler config");
        Self {
            rs,
            frames_out,
            p,
            primed: false,
            level_ema: p.target_frames as f64,
            integral: 0.0,
            adj: 0.0,
            in_buf: [Vec::new(), Vec::new()],
            out_buf: [vec![0.0; frames_out], vec![0.0; frames_out]],
            underruns: 0,
            jumps: 0,
        }
    }

    /// Current correction in ppm (+ = source runs fast, we consume faster).
    pub fn ppm(&self) -> f64 {
        self.adj * 1e6
    }

    /// Smoothed ring fill in frames.
    pub fn level(&self) -> f64 {
        self.level_ema
    }

    /// Pull exactly `frames_out` interleaved stereo frames from `ring`.
    /// Returns None while the source is idle or still filling its cushion.
    pub fn pull(&mut self, ring: &mut AudioRing) -> Option<Vec<f32>> {
        let level = ring.len() / 2;
        if !self.primed {
            if level < self.p.target_frames {
                return None;
            }
            self.primed = true;
            self.level_ema = level as f64;
        }
        if level == 0 {
            // Source stopped: unprime so it re-buffers when it resumes.
            self.primed = false;
            self.integral = 0.0;
            self.underruns += 1;
            return None;
        }
        // Way too much buffered (stall, suspend): drop down to the target.
        if level > self.p.max_frames {
            let drop = (level - self.p.target_frames) * 2;
            let _ = ring.pop_exact(drop);
            self.level_ema = self.p.target_frames as f64;
            self.integral = 0.0;
            self.jumps += 1;
        }
        let level = ring.len() / 2;
        self.level_ema += (level as f64 - self.level_ema) * 0.02;
        let err = self.level_ema - self.p.target_frames as f64;
        self.integral = (self.integral + err).clamp(-MAX_ADJ / self.p.ki.max(1e-15), MAX_ADJ / self.p.ki.max(1e-15));
        self.adj = (self.p.kp * err + self.p.ki * self.integral).clamp(-MAX_ADJ, MAX_ADJ);
        // ratio = out/in: a filling ring means the source is fast, so take
        // more input per output block.
        let _ = self.rs.set_resample_ratio_relative(1.0 / (1.0 + self.adj), true);

        let need = self.rs.input_frames_next();
        let avail = ring.len() / 2;
        let take = need.min(avail);
        let mut v = ring.pop_exact(take * 2).unwrap_or_default();
        if take < need {
            self.underruns += 1;
            v.resize(need * 2, 0.0);
        }
        for b in self.in_buf.iter_mut() {
            b.clear();
        }
        for [l, r] in v.as_chunks::<2>().0 {
            self.in_buf[0].push(*l);
            self.in_buf[1].push(*r);
        }
        let (_, n_out) = match self.rs.process_into_buffer(&self.in_buf, &mut self.out_buf, None) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("resampler: {e}");
                return Some(vec![0.0; self.frames_out * 2]);
            }
        };
        let mut out = Vec::with_capacity(self.frames_out * 2);
        for i in 0..self.frames_out {
            if i < n_out {
                out.push(self.out_buf[0][i]);
                out.push(self.out_buf[1][i]);
            } else {
                out.extend_from_slice(&[0.0, 0.0]);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simulate a source whose clock runs `ppm` fast/slow delivering 10 ms
    /// packets (with jitter) while the mixer pulls 480 frames every 10 ms.
    fn simulate(ppm: f64, secs: usize) -> (DriftCorrector, AudioRing, Vec<usize>) {
        let mut ring = AudioRing::new(48_000); // 500 ms stereo
        let mut dc = DriftCorrector::new(480, DriftParams::default());
        let rate = 48_000.0 * (1.0 + ppm * 1e-6);
        let mut produced = 0.0f64;
        let mut phase = 0.0f64;
        let mut levels = Vec::new();
        let ticks = secs * 100;
        for t in 0..ticks {
            // producer: deliver what its clock produced by now, in bursts
            // every other tick (jitter)
            let due = rate * (t + 1) as f64 / 100.0;
            if t % 2 == 1 || t + 1 == ticks {
                let n = (due - produced).floor() as usize;
                let mut v = Vec::with_capacity(n * 2);
                for _ in 0..n {
                    let s = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                    phase = (phase + 440.0 / rate).fract();
                    v.extend_from_slice(&[s, s]);
                }
                ring.push(&v);
                produced += n as f64;
            }
            if let Some(out) = dc.pull(&mut ring) {
                assert_eq!(out.len(), 960);
            }
            levels.push(ring.len() / 2);
        }
        (dc, ring, levels)
    }

    #[test]
    fn locks_onto_fast_and_slow_clocks() {
        for ppm in [-800.0, -100.0, 0.0, 250.0, 1500.0] {
            let (dc, ring, levels) = simulate(ppm, 180);
            // after settling, the ring neither overflows nor runs dry
            let tail = &levels[levels.len() - 3000..];
            let (min, max) = (*tail.iter().min().unwrap(), *tail.iter().max().unwrap());
            assert!(min > 0, "ppm {ppm}: ran dry (min {min})");
            assert!(max < 4000, "ppm {ppm}: kept growing (max {max})");
            assert_eq!(ring.overruns, 0, "ppm {ppm}");
            // the controller found the clock offset
            assert!((dc.ppm() - ppm).abs() < 120.0 + ppm.abs() * 0.1, "ppm {ppm}: estimated {}", dc.ppm());
            assert_eq!(dc.jumps, 0);
        }
    }

    #[test]
    fn waits_for_cushion_then_recovers_from_stall() {
        let mut ring = AudioRing::new(96_000);
        let mut dc = DriftCorrector::new(480, DriftParams::default());
        ring.push(&vec![0.1; 960]);
        assert!(dc.pull(&mut ring).is_none(), "still priming");
        ring.push(&vec![0.1; 4000]);
        assert!(dc.pull(&mut ring).is_some());
        // a big backlog is cut back to the target in one go
        ring.push(&vec![0.1; 40_000]);
        dc.pull(&mut ring);
        assert_eq!(dc.jumps, 1);
        assert!(ring.len() / 2 < 2000);
        // drained: returns None and re-primes
        while dc.pull(&mut ring).is_some() {}
        assert!(dc.pull(&mut ring).is_none());
    }
}
