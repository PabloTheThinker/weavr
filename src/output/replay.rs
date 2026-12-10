//! Replay buffer / clips: the last N seconds of *encoded* packets of a canvas
//! are kept in memory, and a clip is written by muxing them (no re-encode).
//!
//! [`PacketRing`] is pure and unit-tested. It always starts on a video
//! keyframe, so a saved clip decodes from its first frame. The GStreamer side
//! (`ReplayTap`, `save_clip`) attaches two appsinks to the canvas' encoded
//! video and audio tees and muxes a snapshot through appsrc → matroskamux.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::model::Canvas;

pub const MIN_SECONDS: u32 = 10;
pub const MAX_SECONDS: u32 = 120;
/// Hard memory ceiling per canvas, whatever the bitrate.
pub const MAX_BYTES: usize = 600 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplaySettings {
    /// Keep the replay buffer running (it starts with Weavr).
    pub enabled: bool,
    /// Clip length, 10–120 s.
    pub seconds: u32,
    pub landscape: bool,
    pub portrait: bool,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self { enabled: false, seconds: 30, landscape: true, portrait: false }
    }
}

impl ReplaySettings {
    pub fn sanitize(&mut self) {
        self.seconds = self.seconds.clamp(MIN_SECONDS, MAX_SECONDS);
    }
    pub fn canvases(&self) -> Vec<Canvas> {
        let mut v = Vec::new();
        if self.landscape {
            v.push(Canvas::Landscape);
        }
        if self.portrait {
            v.push(Canvas::Portrait);
        }
        v
    }
    pub fn wants(&self, c: Canvas) -> bool {
        match c {
            Canvas::Landscape => self.landscape,
            Canvas::Portrait => self.portrait,
        }
    }
}

/// One encoded packet.
#[derive(Debug, Clone, PartialEq)]
pub struct Packet<T> {
    pub pts_ns: u64,
    pub video: bool,
    /// Video keyframe (IDR). Ignored for audio.
    pub key: bool,
    pub size: usize,
    pub data: T,
}

/// Time-bounded packet FIFO that always begins with a video keyframe.
#[derive(Debug)]
pub struct PacketRing<T> {
    packets: VecDeque<Packet<T>>,
    keyframes: VecDeque<u64>,
    keep_ns: u64,
    max_bytes: usize,
    bytes: usize,
    newest_ns: u64,
}

impl<T: Clone> PacketRing<T> {
    pub fn new(keep: Duration, max_bytes: usize) -> Self {
        Self {
            packets: VecDeque::new(),
            keyframes: VecDeque::new(),
            keep_ns: keep.as_nanos() as u64,
            max_bytes,
            bytes: 0,
            newest_ns: 0,
        }
    }

    pub fn set_keep(&mut self, keep: Duration) {
        self.keep_ns = keep.as_nanos() as u64;
        self.trim();
    }

    pub fn len(&self) -> usize {
        self.packets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Seconds of video currently held (from the first keyframe).
    pub fn buffered(&self) -> Duration {
        match self.keyframes.front() {
            Some(k) => Duration::from_nanos(self.newest_ns.saturating_sub(*k)),
            None => Duration::ZERO,
        }
    }

    pub fn push(&mut self, p: Packet<T>) {
        if p.video {
            if p.key {
                self.keyframes.push_back(p.pts_ns);
            } else if self.keyframes.is_empty() {
                return; // never start on a delta frame
            }
            self.newest_ns = self.newest_ns.max(p.pts_ns);
        } else if self.keyframes.is_empty() {
            return; // audio before the first keyframe is useless
        }
        self.bytes += p.size;
        self.packets.push_back(p);
        self.trim();
    }

    fn cut_at_second_keyframe(&mut self) {
        let Some(&cut) = self.keyframes.get(1) else { return };
        self.keyframes.pop_front();
        while let Some(f) = self.packets.front() {
            if f.pts_ns >= cut {
                break;
            }
            self.bytes -= f.size;
            self.packets.pop_front();
        }
    }

    fn trim(&mut self) {
        // Drop a whole GOP once the *next* keyframe is still old enough to
        // cover the requested window on its own.
        let horizon = self.newest_ns.saturating_sub(self.keep_ns);
        while self.keyframes.len() >= 2 && self.keyframes[1] <= horizon {
            self.cut_at_second_keyframe();
        }
        while self.bytes > self.max_bytes && self.keyframes.len() >= 2 {
            self.cut_at_second_keyframe();
        }
    }

    /// Packets covering (at least) the last `secs`, starting at a keyframe,
    /// in arrival order. Audio older than that keyframe is left out.
    pub fn snapshot(&self, secs: Duration) -> Vec<Packet<T>> {
        let target = self.newest_ns.saturating_sub(secs.as_nanos() as u64);
        let Some(start) = self.keyframes.iter().rev().find(|k| **k <= target).or(self.keyframes.front()).copied() else {
            return Vec::new();
        };
        self.packets.iter().filter(|p| p.pts_ns >= start).cloned().collect()
    }

    pub fn clear(&mut self) {
        self.packets.clear();
        self.keyframes.clear();
        self.bytes = 0;
        self.newest_ns = 0;
    }
}

// ---- GStreamer side ---------------------------------------------------------

/// Shared state between the appsinks and whoever saves a clip.
pub struct ReplayTap {
    pub canvas: Canvas,
    pub ring: Mutex<PacketRing<gst::Buffer>>,
    pub video_caps: Mutex<Option<gst::Caps>>,
    pub audio_caps: Mutex<Option<gst::Caps>>,
}

impl ReplayTap {
    pub fn new(canvas: Canvas, seconds: u32) -> Arc<Self> {
        // Keep one extra GOP of slack so a clip of `seconds` is always full.
        let keep = Duration::from_secs(seconds.clamp(MIN_SECONDS, MAX_SECONDS) as u64 + 2);
        Arc::new(Self {
            canvas,
            ring: Mutex::new(PacketRing::new(keep, MAX_BYTES)),
            video_caps: Mutex::new(None),
            audio_caps: Mutex::new(None),
        })
    }

    /// Wire the appsinks of a replay branch to this tap.
    pub fn attach(self: &Arc<Self>, vsink: &gst_app::AppSink, asink: &gst_app::AppSink) {
        for (sink, video) in [(vsink, true), (asink, false)] {
            let tap = self.clone();
            sink.set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |s| {
                        let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let Some(mut buf) = sample.buffer_owned() else { return Ok(gst::FlowSuccess::Ok) };
                        // Encoders shift their timestamps (x264enc starts at
                        // 1000 h to keep DTS positive), so video and audio are
                        // only comparable as running time. Store that in the
                        // buffer itself; the clip muxer rebases from it.
                        let seg = sample.segment().and_then(|s| s.downcast_ref::<gst::ClockTime>().cloned());
                        let rt = |t: Option<gst::ClockTime>| match (&seg, t) {
                            (Some(seg), Some(t)) => seg.to_running_time(t),
                            (None, t) => t,
                            _ => None,
                        };
                        let (pts_rt, dts_rt) = (rt(buf.pts()), rt(buf.dts()));
                        let Some(pts) = pts_rt.or(dts_rt) else { return Ok(gst::FlowSuccess::Ok) };
                        {
                            let b = buf.make_mut();
                            b.set_pts(pts_rt);
                            // A DTS before the segment start has no running
                            // time; never let it pass the PTS.
                            b.set_dts(dts_rt.map(|d| d.min(pts)).or(if b.dts().is_some() { Some(pts) } else { None }));
                        }
                        if let Some(caps) = sample.caps() {
                            let slot = if video { &tap.video_caps } else { &tap.audio_caps };
                            let mut c = slot.lock();
                            if c.as_ref() != Some(&caps.to_owned()) {
                                *c = Some(caps.to_owned());
                            }
                        }
                        let key = video && !buf.flags().contains(gst::BufferFlags::DELTA_UNIT);
                        let size = buf.size();
                        tap.ring.lock().push(Packet { pts_ns: pts.nseconds(), video, key, size, data: buf });
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }
    }

    pub fn buffered(&self) -> Duration {
        self.ring.lock().buffered()
    }
}

/// "Weavr Clip 2026-12-07 16-19-05 Landscape.mkv"
pub fn clip_path(folder: &Path, canvas: Canvas, now: std::time::SystemTime) -> PathBuf {
    let rec = super::pipeline::recording_path(folder, canvas, now);
    let name = rec.file_name().map(|n| n.to_string_lossy().replacen("Weavr ", "Weavr Clip ", 1)).unwrap_or_default();
    folder.join(name)
}

/// Mux the last `secs` of the tap into `path` (Matroska). Blocking; run it on
/// a helper thread. Returns the number of packets written.
pub fn save_clip(tap: &ReplayTap, secs: Duration, path: &Path) -> Result<usize> {
    let packets = tap.ring.lock().snapshot(secs);
    if packets.is_empty() {
        return Err(anyhow!("the replay buffer is still empty"));
    }
    let vcaps = tap.video_caps.lock().clone().ok_or_else(|| anyhow!("no video yet"))?;
    let acaps = tap.audio_caps.lock().clone();
    let has_audio = acaps.is_some() && packets.iter().any(|p| !p.video);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let base = packets.iter().find(|p| p.video && p.key).map(|p| p.pts_ns).unwrap_or(packets[0].pts_ns);

    let pipeline = gst::Pipeline::new();
    let mux = gst::ElementFactory::make("matroskamux").property("writing-app", "Weavr").build()?;
    let sink = gst::ElementFactory::make("filesink").property("location", path.to_string_lossy().to_string()).build()?;
    let vsrc = gst_app::AppSrc::builder().caps(&vcaps).format(gst::Format::Time).is_live(false).build();
    vsrc.set_max_bytes(0);
    pipeline.add_many([vsrc.upcast_ref(), &mux, &sink])?;
    mux.link(&sink)?;
    let vpad = mux.request_pad_simple("video_%u").ok_or_else(|| anyhow!("matroskamux video pad"))?;
    vsrc.static_pad("src").unwrap().link(&vpad).map_err(|e| anyhow!("link video: {e:?}"))?;
    let asrc = if has_audio {
        let a = gst_app::AppSrc::builder().caps(acaps.as_ref().unwrap()).format(gst::Format::Time).is_live(false).build();
        a.set_max_bytes(0);
        pipeline.add(&a)?;
        let apad = mux.request_pad_simple("audio_%u").ok_or_else(|| anyhow!("matroskamux audio pad"))?;
        a.static_pad("src").unwrap().link(&apad).map_err(|e| anyhow!("link audio: {e:?}"))?;
        Some(a)
    } else {
        None
    };
    pipeline.set_state(gst::State::Playing).context("starting clip muxer")?;
    let rebase = |t: Option<gst::ClockTime>| t.map(|t| gst::ClockTime::from_nseconds(t.nseconds().saturating_sub(base)));
    let mut written = 0;
    for p in &packets {
        if p.pts_ns < base {
            continue;
        }
        let mut b = p.data.copy();
        {
            let bm = b.make_mut();
            let (pts, dts) = (rebase(bm.pts()), rebase(bm.dts()));
            bm.set_pts(pts);
            bm.set_dts(if p.video { dts.or(pts) } else { dts });
        }
        let res = if p.video {
            vsrc.push_buffer(b)
        } else if let Some(a) = &asrc {
            a.push_buffer(b)
        } else {
            continue;
        };
        res.map_err(|e| anyhow!("pushing clip data: {e:?}"))?;
        written += 1;
    }
    let _ = vsrc.end_of_stream();
    if let Some(a) = &asrc {
        let _ = a.end_of_stream();
    }
    let bus = pipeline.bus().unwrap();
    let res = match bus.timed_pop_filtered(gst::ClockTime::from_seconds(60), &[gst::MessageType::Eos, gst::MessageType::Error]) {
        Some(m) => match m.view() {
            gst::MessageView::Eos(_) => Ok(written),
            gst::MessageView::Error(e) => Err(anyhow!("clip mux failed: {}", e.error())),
            _ => unreachable!(),
        },
        None => Err(anyhow!("clip mux timed out")),
    };
    let _ = pipeline.set_state(gst::State::Null);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    /// 30 fps video with a keyframe every `gop` frames, 50 audio packets/s.
    fn feed(ring: &mut PacketRing<u32>, secs: u64, gop: u64) {
        let frame_ns = S / 30;
        let mut a = 0u64;
        for i in 0..secs * 30 {
            let pts = i * frame_ns;
            ring.push(Packet { pts_ns: pts, video: true, key: i % gop == 0, size: 1000, data: i as u32 });
            while a * (S / 50) <= pts {
                ring.push(Packet { pts_ns: a * (S / 50), video: false, key: false, size: 10, data: 0 });
                a += 1;
            }
        }
    }

    #[test]
    fn keeps_window_and_starts_on_keyframe() {
        let mut r = PacketRing::new(Duration::from_secs(10), usize::MAX);
        feed(&mut r, 60, 60); // keyframe every 2 s
        let first = r.packets.front().unwrap();
        assert!(first.video && first.key, "ring starts at a keyframe");
        let held = r.buffered().as_secs_f64();
        assert!((10.0..12.1).contains(&held), "held {held}s");
        assert_eq!(r.keyframes.len(), r.packets.iter().filter(|p| p.key).count());
        let bytes: usize = r.packets.iter().map(|p| p.size).sum();
        assert_eq!(bytes, r.bytes());
    }

    #[test]
    fn snapshot_covers_requested_length() {
        let mut r = PacketRing::new(Duration::from_secs(32), usize::MAX);
        feed(&mut r, 60, 60);
        let snap = r.snapshot(Duration::from_secs(10));
        assert!(snap[0].video && snap[0].key);
        let span = (r.newest_ns - snap[0].pts_ns) as f64 / S as f64;
        assert!((10.0..12.1).contains(&span), "span {span}");
        assert!(snap.iter().any(|p| !p.video), "audio included");
        assert!(snap.iter().all(|p| p.pts_ns >= snap[0].pts_ns));
        // asking for more than is held gives everything from the first keyframe
        let all = r.snapshot(Duration::from_secs(500));
        assert_eq!(all[0].pts_ns, *r.keyframes.front().unwrap());
    }

    #[test]
    fn ignores_leading_deltas_and_audio() {
        let mut r = PacketRing::new(Duration::from_secs(10), usize::MAX);
        r.push(Packet { pts_ns: 0, video: false, key: false, size: 1, data: 0 });
        r.push(Packet { pts_ns: 1, video: true, key: false, size: 1, data: 0 });
        assert!(r.is_empty());
        assert!(r.snapshot(Duration::from_secs(5)).is_empty());
        r.push(Packet { pts_ns: 2, video: true, key: true, size: 1, data: 0 });
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn byte_cap_drops_whole_gops() {
        let mut r = PacketRing::new(Duration::from_secs(120), 100_000);
        feed(&mut r, 20, 30);
        assert!(r.bytes() <= 100_000 + 30 * 1000 + 600, "{}", r.bytes());
        assert!(r.packets.front().unwrap().key);
        r.set_keep(Duration::from_secs(1));
        assert!(r.buffered() <= Duration::from_millis(2000));
        r.clear();
        assert_eq!((r.len(), r.bytes()), (0, 0));
    }

    #[test]
    fn settings_clamp() {
        let mut s = ReplaySettings { seconds: 500, ..Default::default() };
        s.sanitize();
        assert_eq!(s.seconds, 120);
        s.seconds = 1;
        s.sanitize();
        assert_eq!(s.seconds, 10);
        assert_eq!(ReplaySettings::default().canvases(), vec![Canvas::Landscape]);
    }
}
