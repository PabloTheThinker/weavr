//! Lock-light hand-off structures between capture threads (GStreamer
//! streaming threads) and the compositor / mixer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

/// A tightly packed RGBA8 frame (stride = width * 4).
#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub data: Arc<Vec<u8>>,
}

impl VideoFrame {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        debug_assert_eq!(data.len(), (width * height * 4) as usize);
        Self { width, height, data: Arc::new(data) }
    }
    /// Copy rows out of a padded buffer into a tight frame.
    pub fn from_strided(width: u32, height: u32, stride: usize, src: &[u8]) -> Option<Self> {
        let row = width as usize * 4;
        if stride < row || src.len() < stride * (height as usize - 1) + row {
            return None;
        }
        if stride == row {
            return Some(Self::new(width, height, src[..row * height as usize].to_vec()));
        }
        let mut out = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            out.extend_from_slice(&src[y * stride..y * stride + row]);
        }
        Some(Self::new(width, height, out))
    }
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut v = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            v.extend_from_slice(&rgba);
        }
        Self::new(width, height, v)
    }
}

/// Sequence numbers come from one process-wide counter, so a source that is
/// restarted (new slot) never repeats a number the compositor has already
/// seen for that source id (regression: edited Text/Color/Image sources
/// published seq 1 again and the canvas never updated).
static GLOBAL_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_seq() -> u64 {
    GLOBAL_SEQ.fetch_add(1, Ordering::AcqRel) + 1
}

/// Holds the newest frame of a video source. Writers replace, the
/// compositor reads; `seq` tells it whether a re-upload is needed.
#[derive(Debug, Default)]
pub struct FrameSlot {
    frame: Mutex<Option<VideoFrame>>,
    seq: AtomicU64,
}

impl FrameSlot {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn publish(&self, f: VideoFrame) {
        let mut g = self.frame.lock();
        *g = Some(f);
        self.seq.store(next_seq(), Ordering::Release);
    }
    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }
    /// Newest frame if its sequence differs from `last_seen`.
    pub fn take_if_newer(&self, last_seen: u64) -> Option<(u64, VideoFrame)> {
        let s = self.seq();
        if s == last_seen {
            return None;
        }
        self.frame.lock().clone().map(|f| (s, f))
    }
    pub fn clear(&self) {
        let mut g = self.frame.lock();
        *g = None;
        self.seq.store(next_seq(), Ordering::Release);
    }
}

/// FIFO of interleaved f32 samples with a maximum length (oldest dropped).
#[derive(Debug)]
pub struct AudioRing {
    buf: VecDeque<f32>,
    max_samples: usize,
    pub overruns: u64,
    pub underruns: u64,
}

impl AudioRing {
    pub fn new(max_samples: usize) -> Self {
        Self { buf: VecDeque::with_capacity(max_samples), max_samples, overruns: 0, underruns: 0 }
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    pub fn push(&mut self, samples: &[f32]) {
        self.buf.extend(samples.iter().copied());
        if self.buf.len() > self.max_samples {
            let drop = self.buf.len() - self.max_samples;
            self.buf.drain(..drop);
            self.overruns += 1;
        }
    }
    /// Add `samples` into the queue starting `offset` samples after the
    /// front (summing with what is already queued); the part past the end
    /// is appended. Used to mix several streams of one source (e.g. two
    /// sounds playing at once in a browser page). Returns how many samples
    /// were appended.
    pub fn mix_at(&mut self, offset: usize, samples: &[f32]) -> usize {
        let len = self.buf.len();
        let offset = offset.min(len);
        let overlap = (len - offset).min(samples.len());
        for (i, s) in samples[..overlap].iter().enumerate() {
            self.buf[offset + i] += *s;
        }
        let rest = &samples[overlap..];
        if !rest.is_empty() {
            self.push(rest);
        }
        rest.len()
    }

    /// Pop exactly `n` samples, padding with silence on underrun.
    /// Returns None if the ring is completely empty (source idle).
    pub fn pop_exact(&mut self, n: usize) -> Option<Vec<f32>> {
        if self.buf.is_empty() {
            return None;
        }
        let take = n.min(self.buf.len());
        let mut v: Vec<f32> = self.buf.drain(..take).collect();
        if v.len() < n {
            self.underruns += 1;
            v.resize(n, 0.0);
        }
        Some(v)
    }
}

pub type SharedRing = Arc<Mutex<AudioRing>>;

pub fn new_ring() -> SharedRing {
    // 250 ms of stereo audio at 48 kHz
    Arc::new(Mutex::new(AudioRing::new(48_000 * 2 / 4)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strided_copy() {
        // 2x2 with stride 12 (4 bytes padding)
        let mut src = vec![0u8; 24];
        src[0] = 1;
        src[12] = 2;
        let f = VideoFrame::from_strided(2, 2, 12, &src).unwrap();
        assert_eq!(f.data.len(), 16);
        assert_eq!(f.data[0], 1);
        assert_eq!(f.data[8], 2);
        assert!(VideoFrame::from_strided(2, 2, 4, &src).is_none());
    }

    #[test]
    fn slot_seq() {
        let s = FrameSlot::new();
        assert!(s.take_if_newer(0).is_none());
        s.publish(VideoFrame::solid(1, 1, [1, 2, 3, 4]));
        let (seq, f) = s.take_if_newer(0).unwrap();
        assert_eq!(&f.data[..], &[1, 2, 3, 4]);
        assert!(s.take_if_newer(seq).is_none());
    }

    #[test]
    fn restarted_slot_never_reuses_a_seq() {
        let a = FrameSlot::new();
        a.publish(VideoFrame::solid(1, 1, [1, 1, 1, 1]));
        let (seen, _) = a.take_if_newer(0).unwrap();
        // the source restarts with a fresh slot under the same id
        let b = FrameSlot::new();
        b.publish(VideoFrame::solid(1, 1, [2, 2, 2, 2]));
        let (seq, f) = b.take_if_newer(seen).expect("new slot's first frame is newer");
        assert!(seq > seen);
        assert_eq!(f.data[0], 2);
    }

    #[test]
    fn ring_mix_at() {
        let mut r = AudioRing::new(16);
        assert_eq!(r.mix_at(0, &[1.0, 1.0]), 2);
        assert_eq!(r.mix_at(1, &[0.5, 0.5, 0.5]), 2);
        assert_eq!(r.pop_exact(4).unwrap(), vec![1.0, 1.5, 0.5, 0.5]);
        // offset past the end closes the gap instead of leaving a hole
        assert_eq!(r.mix_at(10, &[2.0]), 1);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn ring_overrun_and_underrun() {
        let mut r = AudioRing::new(8);
        assert!(r.pop_exact(4).is_none());
        r.push(&[1.0; 10]);
        assert_eq!(r.len(), 8);
        assert_eq!(r.overruns, 1);
        let v = r.pop_exact(6).unwrap();
        assert_eq!(v, vec![1.0; 6]);
        let v = r.pop_exact(4).unwrap();
        assert_eq!(v, vec![1.0, 1.0, 0.0, 0.0]);
        assert_eq!(r.underruns, 1);
    }
}
