//! One encode pipeline per canvas, with a tee per elementary stream so
//! recording and any number of RTMP destinations share a single encode.
//!
//! ```text
//! appsrc(RGBA) ! queue ! videoconvert ! NV12 ! tee name=rawtee
//!   rawtee ! queue ! {nvh264enc|x264enc} ! h264parse ! tee name=vtee
//! appsrc(F32)  ! audioconvert ! {aac encoder} ! aacparse ! tee name=atee
//!   vtee/atee   ! [branch-rec-*]  queue ! matroskamux ! filesink
//!   rawtee/atee ! [branch-rec-*]  queue ! {nvh265enc|x265enc|…} ! parse ! matroskamux ! filesink
//!                                 (recording with its own codec / bitrate)
//!   vtee/atee ! [branch-rtmp-*] queue ! flvmux streamable=true ! rtmp2sink
//! ```
//! Branches are added and removed while the pipeline runs (idle pad
//! probes + EOS so MKV/FLV are finalized cleanly).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::Mutex;
use uuid::Uuid;

use super::encoder::{apply_properties, choose_audio_encoder, choose_encoder_for, choose_video_encoder, VideoCodec, VideoEncoder};
use super::tracks::{chapter_spans, ffmetadata, Chapter};
use crate::audio::mixer::{Bus, MixOutput};
use crate::capture::gst_util::{self, try_set};
use crate::config::{EncoderSettings, Settings};
use crate::model::Canvas;
use crate::render::ReadFrame;

#[derive(Debug, Clone, PartialEq)]
pub enum BranchKind {
    /// `encoder`: None shares the canvas' H.264 stream; Some runs a separate
    /// encoder (HEVC, or a different bitrate) fed from the raw tee.
    Recording {
        path: PathBuf,
        remux_to_mp4: bool,
        encoder: Option<RecordingEncoder>,
    },
    Rtmp {
        destination: Uuid,
    },
    /// Encoded packets into the in-memory replay ring (see `replay`).
    Replay,
    /// Raw canvas frames into a v4l2loopback device (see `vcam`).
    VirtualCamera {
        device: PathBuf,
    },
}

/// A recording's own encoder (see [`BranchKind::Recording`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingEncoder {
    pub encoder: VideoEncoder,
    pub settings: EncoderSettings,
}

impl RecordingEncoder {
    /// The separate recording encoder the settings ask for, or None when the
    /// recording can share the stream encode (H.264 at the stream bitrate).
    pub fn from_settings(s: &Settings) -> Option<Self> {
        let e = &s.encoder;
        let own_bitrate = e.recording_bitrate_kbps != 0 && e.recording_bitrate_kbps != e.video_bitrate_kbps;
        if e.recording_codec == VideoCodec::H264 && !own_bitrate {
            return None;
        }
        let mut settings = e.clone();
        if e.recording_bitrate_kbps != 0 {
            settings.video_bitrate_kbps = e.recording_bitrate_kbps;
        }
        Some(Self { encoder: choose_encoder_for(e.recording_codec, e.encoder), settings })
    }
}

#[derive(Debug, Clone)]
pub enum OutputEvent {
    BranchFailed { canvas: Canvas, branch: String, error: String },
    BranchClosed { canvas: Canvas, branch: String },
    RecordingSaved { path: PathBuf },
    ClipSaved { path: PathBuf },
    ClipFailed { error: String },
    RemuxFailed { path: PathBuf, error: String },
    PipelineFailed { canvas: Canvas, error: String },
}

struct Branch {
    kind: BranchKind,
    bin: gst::Bin,
    /// The tee `vpad` was requested from (vtee or rawtee).
    vtee: gst::Element,
    vpad: gst::Pad,
    /// Audio tee pads: master first, then the extra multitrack buses.
    apads: Vec<(gst::Element, gst::Pad)>,
    bytes: Arc<AtomicU64>,
    started: Instant,
    chapters: Vec<Chapter>,
}

#[derive(Debug, Clone)]
pub struct BranchStats {
    pub id: String,
    pub kind: BranchKind,
    pub bytes: u64,
    pub started: Instant,
}

pub struct OutputPipeline {
    pub canvas: Canvas,
    pub encoder: VideoEncoder,
    pipeline: gst::Pipeline,
    vsrc: gst_app::AppSrc,
    asrc: gst_app::AppSrc,
    vtee: gst::Element,
    rawtee: gst::Element,
    atee: gst::Element,
    /// Extra encoded audio buses for multitrack recording (after Master).
    extra_audio: Vec<(Bus, gst_app::AppSrc, gst::Element)>,
    fps: u32,
    width: u32,
    height: u32,
    branches: Mutex<HashMap<String, Branch>>,
    audio_samples: AtomicU64,
    audio_base: Mutex<Option<gst::ClockTime>>,
    pub frames_pushed: AtomicU64,
    pub frames_dropped: AtomicU64,
    /// Index (on the fps grid of the pipeline clock) of the last video frame
    /// pushed. Frames arrive from GPU readback in bursts, so they are
    /// stamped from this grid rather than with `do-timestamp` (which gave a
    /// burst identical timestamps and broke the MP4 remux).
    last_vframe: Mutex<Option<u64>>,
    /// Running time of the first video frame and when it arrived: video
    /// time then advances with a monotonic clock, like audio advances with
    /// its sample count, so a pipeline clock that isn't ready yet (or a
    /// state change) can't stall or reorder the video timestamps.
    vclock: Mutex<Option<(u64, Instant)>>,
    stop_bus: Arc<AtomicBool>,
    events: mpsc::Sender<OutputEvent>,
}

impl OutputPipeline {
    pub fn new(canvas: Canvas, settings: &Settings, events: mpsc::Sender<OutputEvent>) -> Result<Arc<Self>> {
        let (width, height) = settings.canvas_size(canvas);
        let fps = settings.video.fps;
        let venc = choose_video_encoder(settings.encoder.encoder);
        let aenc = choose_audio_encoder().ok_or_else(|| anyhow!("no AAC encoder found (install gst-libav)"))?;
        let extra_buses: Vec<Bus> = settings.multitrack.buses().into_iter().skip(1).collect();
        let mut extra_desc = String::new();
        for i in 0..extra_buses.len() {
            extra_desc.push_str(&format!(
                " appsrc name=asrc{i} is-live=true format=time do-timestamp=false block=false caps={acaps} \
                 ! queue ! audioconvert ! {aenc} name=aenc{i} ! aacparse ! tee name=atee{i} allow-not-linked=true",
                aenc = aenc.factory(),
                acaps = gst_util::AUDIO_CAPS,
            ));
        }
        let desc = format!(
            "appsrc name=vsrc is-live=true format=time do-timestamp=false block=false \
               caps=video/x-raw,format=RGBA,width={width},height={height},framerate={fps}/1 \
             ! queue max-size-buffers=4 max-size-bytes=0 max-size-time=0 leaky=downstream \
             ! videoconvert n-threads=4 ! video/x-raw,format=NV12 ! tee name=rawtee allow-not-linked=true \
             rawtee. ! queue max-size-buffers=3 max-size-bytes=0 max-size-time=0 leaky=downstream \
             ! {venc} name=venc ! h264parse config-interval=-1 \
             ! video/x-h264,stream-format=avc,alignment=au ! tee name=vtee allow-not-linked=true \
             appsrc name=asrc is-live=true format=time do-timestamp=false block=false caps={acaps} \
             ! queue ! audioconvert ! {aenc} name=aenc ! aacparse ! tee name=atee allow-not-linked=true{extra_desc}",
            venc = venc.factory(),
            aenc = aenc.factory(),
            acaps = gst_util::AUDIO_CAPS,
        );
        let pipeline = gst_util::launch(&desc).context("building encoder pipeline")?;
        let get = |n: &str| pipeline.by_name(n).ok_or_else(|| anyhow!("missing {n}"));
        let venc_el = get("venc")?;
        let applied = apply_properties(&venc_el, &venc.property_candidates(&settings.encoder, fps));
        tracing::debug!("{} properties: {applied:?}", venc.factory());
        let mut extra_audio = Vec::new();
        for (i, bus) in extra_buses.iter().enumerate() {
            let el = get(&format!("aenc{i}"))?;
            for (k, v) in aenc.properties(settings.encoder.audio_bitrate_kbps) {
                try_set(&el, k, &v);
            }
            let src = get(&format!("asrc{i}"))?.downcast::<gst_app::AppSrc>().map_err(|_| anyhow!("asrc{i}"))?;
            src.set_max_bytes(48_000 * 2 * 4);
            extra_audio.push((*bus, src, get(&format!("atee{i}"))?));
        }
        let aenc_el = get("aenc")?;
        for (k, v) in aenc.properties(settings.encoder.audio_bitrate_kbps) {
            try_set(&aenc_el, k, &v);
        }
        let vsrc = get("vsrc")?.downcast::<gst_app::AppSrc>().map_err(|_| anyhow!("vsrc"))?;
        let asrc = get("asrc")?.downcast::<gst_app::AppSrc>().map_err(|_| anyhow!("asrc"))?;
        vsrc.set_max_bytes((width * height * 4 * 3) as u64);
        asrc.set_max_bytes(48_000 * 2 * 4); // 1 s
        let this = Arc::new(Self {
            canvas,
            encoder: venc,
            vtee: get("vtee")?,
            rawtee: get("rawtee")?,
            atee: get("atee")?,
            extra_audio,
            fps,
            pipeline,
            vsrc,
            asrc,
            width,
            height,
            branches: Mutex::new(HashMap::new()),
            audio_samples: AtomicU64::new(0),
            audio_base: Mutex::new(None),
            frames_pushed: AtomicU64::new(0),
            frames_dropped: AtomicU64::new(0),
            last_vframe: Mutex::new(None),
            vclock: Mutex::new(None),
            stop_bus: Arc::new(AtomicBool::new(false)),
            events,
        });
        this.watch_bus();
        this.pipeline.set_state(gst::State::Playing).map_err(|e| anyhow!("could not start encoder ({}): {e}", venc.label()))?;
        tracing::info!("{} output pipeline up: {}x{}@{} with {}", canvas.label(), width, height, fps, venc.label());
        Ok(this)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Audio buses this pipeline encodes (Master first).
    pub fn buses(&self) -> Vec<Bus> {
        std::iter::once(Bus::Master).chain(self.extra_audio.iter().map(|(b, _, _)| *b)).collect()
    }

    fn watch_bus(self: &Arc<Self>) {
        let Some(bus) = self.pipeline.bus() else { return };
        let stop = self.stop_bus.clone();
        let events = self.events.clone();
        let canvas = self.canvas;
        std::thread::Builder::new()
            .name(format!("out-bus-{}", canvas.label()))
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else { continue };
                    if let gst::MessageView::Error(e) = msg.view() {
                        let error = e.error().to_string();
                        let branch = msg.src().and_then(|s| branch_of(s.clone()));
                        tracing::error!("output {}: {error} {:?}", canvas.label(), e.debug());
                        let _ = events.send(match branch {
                            Some(branch) => OutputEvent::BranchFailed { canvas, branch, error },
                            None => OutputEvent::PipelineFailed { canvas, error },
                        });
                    }
                }
            })
            .ok();
    }

    /// Push a composited frame. Drops (and counts) when the encoder is behind.
    pub fn push_video(&self, f: ReadFrame) {
        if f.width != self.width || f.height != self.height || f.data.len() != (f.width * f.height * 4) as usize {
            self.frames_dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if self.vsrc.current_level_bytes() + f.data.len() as u64 > self.vsrc.max_bytes() {
            let n = self.frames_dropped.fetch_add(1, Ordering::Relaxed);
            if n < 3 || n.is_multiple_of(300) {
                tracing::debug!("{}: encoder queue full, frame dropped", self.canvas.label());
            }
            return;
        }
        let now = {
            let mut vc = self.vclock.lock();
            let (base, t0) = *vc.get_or_insert_with(|| (self.running_time().map(|t| t.nseconds()).unwrap_or(0), Instant::now()));
            base + t0.elapsed().as_nanos() as u64
        };
        let Some(idx) = next_frame_index(&mut self.last_vframe.lock(), now, self.fps) else {
            let n = self.frames_dropped.fetch_add(1, Ordering::Relaxed);
            if n < 3 || n.is_multiple_of(300) {
                tracing::debug!("{}: video frame ahead of the clock dropped (now {now} ns)", self.canvas.label());
            }
            return;
        };
        let fd = frame_ns(self.fps);
        let mut buf = gst::Buffer::from_mut_slice(f.data);
        {
            let b = buf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_nseconds(idx * fd));
            b.set_duration(gst::ClockTime::from_nseconds(fd));
        }
        if self.vsrc.push_buffer(buf).is_ok() {
            self.frames_pushed.fetch_add(1, Ordering::Relaxed);
        } else {
            self.frames_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Push mixed audio (interleaved stereo f32). Timestamps are derived from
    /// the sample count, anchored to the running time of the first block.
    pub fn push_audio(&self, samples: &[f32]) {
        self.push_blocks(samples, |_| None);
    }

    /// Push one mixer tick: Master to the main audio encoder and each
    /// multitrack bus to its own, all with the same timestamps.
    pub fn push_audio_mix(&self, mix: &MixOutput) {
        self.push_blocks(&mix.master, |b| Some(mix.bus(b)));
    }

    fn push_blocks<'a>(&self, samples: &[f32], bus: impl Fn(Bus) -> Option<&'a [f32]>) {
        let base = {
            let mut b = self.audio_base.lock();
            if b.is_none() {
                let rt = self.running_time().unwrap_or(gst::ClockTime::ZERO);
                *b = Some(rt);
            }
            b.unwrap()
        };
        let frames = (samples.len() / 2) as u64;
        let done = self.audio_samples.fetch_add(frames, Ordering::Relaxed);
        let pts = base + gst::ClockTime::from_nseconds(done * 1_000_000_000 / 48_000);
        let dur = gst::ClockTime::from_nseconds(frames * 1_000_000_000 / 48_000);
        let make = |samples: &[f32]| {
            let mut bytes = Vec::with_capacity(samples.len() * 4);
            for s in samples {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            // A bus with no data this tick (shouldn't happen) is silent.
            bytes.resize(frames as usize * 8, 0);
            let mut buf = gst::Buffer::from_mut_slice(bytes);
            {
                let b = buf.get_mut().unwrap();
                b.set_pts(pts);
                b.set_duration(dur);
            }
            buf
        };
        let _ = self.asrc.push_buffer(make(samples));
        for (b, src, _) in &self.extra_audio {
            let data = bus(*b).unwrap_or(samples);
            let _ = src.push_buffer(make(data));
        }
    }

    fn running_time(&self) -> Option<gst::ClockTime> {
        let clock = self.pipeline.clock()?;
        let now = clock.time();
        let base = self.pipeline.base_time()?;
        now.checked_sub(base)
    }

    pub fn has_branches(&self) -> bool {
        !self.branches.lock().is_empty()
    }

    pub fn stats(&self) -> Vec<BranchStats> {
        self.branches
            .lock()
            .iter()
            .map(|(id, b)| BranchStats { id: id.clone(), kind: b.kind.clone(), bytes: b.bytes.load(Ordering::Relaxed), started: b.started })
            .collect()
    }

    /// Add a recording (MKV) or RTMP branch. Returns its id.
    pub fn add_branch(&self, kind: BranchKind, rtmp_url: Option<&str>) -> Result<String> {
        let mut from_raw = false;
        let mut with_audio = true;
        // Extra audio queues/pads for multitrack recordings.
        let extra = |n: usize| -> String {
            (0..n).map(|i| format!(" queue name=aq{i} max-size-buffers=0 max-size-bytes=0 max-size-time=3000000000 ! mux.audio_{}", i + 1)).collect()
        };
        let n_extra = if matches!(kind, BranchKind::Recording { .. }) { self.extra_audio.len() } else { 0 };
        let (id, desc) = match &kind {
            BranchKind::Recording { encoder: None, .. } => (
                format!("branch-rec-{}", Uuid::new_v4().simple()),
                // Pads are named explicitly: with ANY caps at parse time the
                // muxer would otherwise hand the audio queue a video pad.
                // async=false: a sink added to a PLAYING live pipeline would
                // otherwise preroll and wait forever for a state change.
                "matroskamux name=mux writing-app=Weavr ! filesink name=sink async=false \
                 queue name=vq max-size-buffers=0 max-size-bytes=0 max-size-time=3000000000 ! mux.video_0 \
                 queue name=aq max-size-buffers=0 max-size-bytes=0 max-size-time=3000000000 ! mux.audio_0"
                    .to_string()
                    + &extra(n_extra),
            ),
            BranchKind::Recording { encoder: Some(re), .. } => {
                from_raw = true;
                let codec = re.encoder.codec();
                (
                    format!("branch-rec-{}", Uuid::new_v4().simple()),
                    format!(
                        "matroskamux name=mux writing-app=Weavr ! filesink name=sink async=false \
                         queue name=vq leaky=downstream max-size-buffers=6 max-size-bytes=0 max-size-time=0 \
                         ! videoconvert ! {enc} name=renc ! {parser} config-interval=-1 ! {caps} \
                         ! queue max-size-buffers=0 max-size-bytes=0 max-size-time=3000000000 ! mux.video_0 \
                         queue name=aq max-size-buffers=0 max-size-bytes=0 max-size-time=3000000000 ! mux.audio_0{extra}",
                        enc = re.encoder.factory(),
                        parser = codec.parser(),
                        caps = codec.parsed_caps(),
                        extra = extra(n_extra),
                    ),
                )
            }
            BranchKind::VirtualCamera { .. } => {
                from_raw = true;
                with_audio = false;
                (
                    format!("branch-vcam-{}", Uuid::new_v4().simple()),
                    "queue name=vq leaky=downstream max-size-buffers=2 max-size-bytes=0 max-size-time=0 \
                     ! videoconvert ! video/x-raw,format=YUY2 ! v4l2sink name=sink sync=false async=false"
                        .to_string(),
                )
            }
            BranchKind::Replay => return Err(anyhow!("replay branches are added with add_replay_branch")),
            BranchKind::Rtmp { .. } => (
                format!("branch-rtmp-{}", Uuid::new_v4().simple()),
                "flvmux name=mux streamable=true ! rtmp2sink name=sink async-connect=true async=false \
                 queue name=vq leaky=downstream max-size-buffers=0 max-size-bytes=0 max-size-time=4000000000 ! mux.video \
                 queue name=aq leaky=downstream max-size-buffers=0 max-size-bytes=0 max-size-time=4000000000 ! mux.audio"
                    .to_string(),
            ),
        };
        let bin = gst::parse::bin_from_description_with_name(&desc, false, &id).context("building output branch")?;
        let sink = bin.by_name("sink").ok_or_else(|| anyhow!("branch sink"))?;
        match &kind {
            BranchKind::Recording { path, encoder, .. } => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
                }
                sink.set_property("location", path.to_string_lossy().to_string());
                // Start the file at 0 (it joins a running pipeline), so the
                // chapter offsets measured from the branch start line up.
                if let Some(mux) = bin.by_name("mux") {
                    try_set(&mux, "offset-to-zero", "true");
                }
                if let (Some(re), Some(el)) = (encoder, bin.by_name("renc")) {
                    let applied = apply_properties(&el, &re.encoder.property_candidates(&re.settings, self.fps));
                    tracing::debug!("recording {} properties: {applied:?}", re.encoder.factory());
                }
            }
            BranchKind::Rtmp { .. } => {
                let url = rtmp_url.ok_or_else(|| anyhow!("missing RTMP url"))?;
                sink.set_property("location", url);
            }
            BranchKind::VirtualCamera { device } => {
                sink.set_property("device", device.to_string_lossy().to_string());
            }
            BranchKind::Replay => {}
        }
        let vq = bin.by_name("vq").unwrap().static_pad("sink").unwrap();
        bin.add_pad(&gst::GhostPad::builder_with_target(&vq)?.name("video").build())?;
        if with_audio {
            let aq = bin.by_name("aq").unwrap().static_pad("sink").unwrap();
            bin.add_pad(&gst::GhostPad::builder_with_target(&aq)?.name("audio").build())?;
        }
        for i in 0..n_extra {
            let q = bin.by_name(&format!("aq{i}")).unwrap().static_pad("sink").unwrap();
            bin.add_pad(&gst::GhostPad::builder_with_target(&q)?.name(format!("audio{i}")).build())?;
        }

        // Count bytes leaving the muxer for the bitrate readout.
        let bytes = Arc::new(AtomicU64::new(0));
        if let Some(sp) = sink.static_pad("sink") {
            let counter = bytes.clone();
            sp.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(gst::PadProbeData::Buffer(b)) = &info.data {
                    counter.fetch_add(b.size() as u64, Ordering::Relaxed);
                }
                gst::PadProbeReturn::Ok
            });
        }

        self.attach(id, kind, bin, from_raw, bytes)
    }

    /// Add a branch bin (with "video"/"audio" ghost pads) to the running
    /// pipeline and link it to the tees.
    /// Optional pads: "audio" (master) and "audio0".. (extra buses).
    fn attach(&self, id: String, kind: BranchKind, bin: gst::Bin, from_raw: bool, bytes: Arc<AtomicU64>) -> Result<String> {
        let gv = bin.static_pad("video").ok_or_else(|| anyhow!("branch video pad"))?;
        let mut audio_targets: Vec<(gst::Element, gst::Pad)> = Vec::new();
        if let Some(ga) = bin.static_pad("audio") {
            audio_targets.push((self.atee.clone(), ga));
        }
        for (i, (_, _, tee)) in self.extra_audio.iter().enumerate() {
            if let Some(p) = bin.static_pad(&format!("audio{i}")) {
                audio_targets.push((tee.clone(), p));
            }
        }
        self.pipeline.add(&bin)?;
        bin.sync_state_with_parent()?;
        let vtee = if from_raw { self.rawtee.clone() } else { self.vtee.clone() };
        let vpad = vtee.request_pad_simple("src_%u").ok_or_else(|| anyhow!("tee pad"))?;
        vpad.link(&gv).map_err(|e| anyhow!("link video: {e:?}"))?;
        let mut apads = Vec::new();
        for (tee, target) in audio_targets {
            let p = tee.request_pad_simple("src_%u").ok_or_else(|| anyhow!("tee pad"))?;
            p.link(&target).map_err(|e| anyhow!("link audio: {e:?}"))?;
            apads.push((tee, p));
        }
        // New consumers need a keyframe + SPS/PPS right away.
        let ev = gstreamer_video::UpstreamForceKeyUnitEvent::builder().all_headers(true).build();
        gv.push_event(ev);
        self.branches.lock().insert(id.clone(), Branch { kind, bin, vtee, vpad, apads, bytes, started: Instant::now(), chapters: Vec::new() });
        Ok(id)
    }

    /// Add a chapter marker to every recording on this canvas. Returns the
    /// number of recordings that got it.
    pub fn add_chapter(&self, title: &str) -> usize {
        let mut n = 0;
        for b in self.branches.lock().values_mut() {
            if matches!(b.kind, BranchKind::Recording { .. }) {
                let at_ns = b.started.elapsed().as_nanos() as u64;
                b.chapters.push(Chapter { at_ns, title: title.to_string() });
                n += 1;
            }
        }
        n
    }

    /// Attach the replay buffer: two appsinks on the encoded tees feeding `tap`.
    pub fn add_replay_branch(&self, tap: &Arc<super::replay::ReplayTap>) -> Result<String> {
        let id = format!("branch-replay-{}", Uuid::new_v4().simple());
        let desc = "queue name=vq max-size-buffers=0 max-size-bytes=0 max-size-time=2000000000 leaky=downstream \
                    ! appsink name=vsink sync=false async=false max-buffers=0 \
                    queue name=aq max-size-buffers=0 max-size-bytes=0 max-size-time=2000000000 leaky=downstream \
                    ! appsink name=asink sync=false async=false max-buffers=0";
        let bin = gst::parse::bin_from_description_with_name(desc, false, &id).context("building replay branch")?;
        let sink = |n: &str| bin.by_name(n).and_then(|e| e.downcast::<gst_app::AppSink>().ok()).ok_or_else(|| anyhow!("replay {n}"));
        tap.attach(&sink("vsink")?, &sink("asink")?);
        let vq = bin.by_name("vq").unwrap().static_pad("sink").unwrap();
        let aq = bin.by_name("aq").unwrap().static_pad("sink").unwrap();
        bin.add_pad(&gst::GhostPad::builder_with_target(&vq)?.name("video").build())?;
        bin.add_pad(&gst::GhostPad::builder_with_target(&aq)?.name("audio").build())?;
        self.attach(id, BranchKind::Replay, bin, false, Arc::new(AtomicU64::new(0)))
    }

    /// Which encoders this pipeline runs: the shared stream encoder plus one
    /// per recording with its own codec/bitrate (for the Encoder view).
    pub fn encoders(&self) -> Vec<(VideoEncoder, Vec<String>)> {
        let mut shared = Vec::new();
        let mut own = Vec::new();
        for b in self.branches.lock().values() {
            let name = match &b.kind {
                BranchKind::Recording { .. } => "Recording".to_string(),
                BranchKind::Rtmp { destination } => format!("rtmp:{destination}"),
                BranchKind::Replay => "Replay buffer".to_string(),
                BranchKind::VirtualCamera { .. } => "Virtual camera (raw)".to_string(),
            };
            match &b.kind {
                BranchKind::Recording { encoder: Some(re), .. } => own.push((re.encoder, vec![name])),
                _ => shared.push(name),
            }
        }
        let mut v = vec![(self.encoder, shared)];
        v.extend(own);
        v
    }

    /// Detach a branch, finalize its file/stream with EOS, and clean up on a
    /// helper thread. MP4 remux (if requested) runs afterwards.
    pub fn remove_branch(&self, id: &str) {
        let Some(b) = self.branches.lock().remove(id) else { return };
        // matroskamux only writes chapters it knows when the file starts, so
        // they are added by a lossless remux after the file is finalized.
        let spans = chapter_spans(&b.chapters, b.started.elapsed().as_nanos() as u64);
        let (eos_tx, eos_rx) = mpsc::channel::<()>();
        let needs_eos = b.bin.by_name("sink").is_some();
        if let Some(sp) = b.bin.by_name("sink").and_then(|s| s.static_pad("sink")) {
            let tx = Mutex::new(Some(eos_tx));
            sp.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
                if let Some(gst::PadProbeData::Event(ev)) = &info.data {
                    if ev.type_() == gst::EventType::Eos {
                        if let Some(tx) = tx.lock().take() {
                            let _ = tx.send(());
                        }
                        return gst::PadProbeReturn::Drop;
                    }
                }
                gst::PadProbeReturn::Ok
            });
        }
        let pads: Vec<(gst::Element, gst::Pad)> = std::iter::once((b.vtee.clone(), b.vpad.clone())).chain(b.apads.iter().cloned()).collect();
        for (tee, pad) in pads {
            pad.add_probe(gst::PadProbeType::IDLE, move |pad, _| {
                if let Some(peer) = pad.peer() {
                    let _ = pad.unlink(&peer);
                    peer.send_event(gst::event::Eos::new());
                }
                tee.release_request_pad(pad);
                gst::PadProbeReturn::Remove
            });
        }
        let pipeline = self.pipeline.clone();
        let events = self.events.clone();
        let canvas = self.canvas;
        let id = id.to_string();
        std::thread::spawn(move || {
            let finalized = !needs_eos || eos_rx.recv_timeout(Duration::from_secs(8)).is_ok();
            if !finalized {
                tracing::warn!("{id}: EOS did not arrive in time; closing anyway");
            }
            if !needs_eos {
                std::thread::sleep(Duration::from_millis(100)); // let the idle probes unlink
            }
            let _ = b.bin.set_state(gst::State::Null);
            let _ = pipeline.remove(&b.bin);
            let _ = events.send(OutputEvent::BranchClosed { canvas, branch: id });
            if let BranchKind::Recording { path, remux_to_mp4, .. } = b.kind {
                if !spans.is_empty() {
                    let side = path.with_extension("chapters.txt");
                    if let Err(e) = std::fs::write(&side, ffmetadata(&spans)) {
                        tracing::warn!("writing {}: {e}", side.display());
                    }
                    if !remux_to_mp4 {
                        if let Err(e) = add_chapters_to_mkv(&path, &spans) {
                            tracing::warn!("chapters not embedded in {} ({e:#}); see the .chapters.txt file", path.display());
                        }
                    }
                }
                if remux_to_mp4 {
                    match remux_mkv_to_mp4(&path) {
                        Ok(mp4) => {
                            let _ = std::fs::remove_file(&path);
                            let _ = events.send(OutputEvent::RecordingSaved { path: mp4 });
                        }
                        Err(e) => {
                            let _ = events.send(OutputEvent::RemuxFailed { path: path.clone(), error: format!("{e:#}") });
                            let _ = events.send(OutputEvent::RecordingSaved { path });
                        }
                    }
                } else {
                    let _ = events.send(OutputEvent::RecordingSaved { path });
                }
            }
        });
    }

    /// Stop everything immediately (branches are closed with EOS first).
    pub fn shutdown(&self) {
        let ids: Vec<String> = self.branches.lock().keys().cloned().collect();
        for id in ids {
            self.remove_branch(&id);
        }
        // Give the EOS a moment to reach file sinks before tearing down.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && self.pipeline.children().iter().any(|c| c.name().starts_with("branch-")) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.vsrc.end_of_stream();
        let _ = self.asrc.end_of_stream();
        self.stop_bus.store(true, Ordering::Relaxed);
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Drop for OutputPipeline {
    fn drop(&mut self) {
        self.stop_bus.store(true, Ordering::Relaxed);
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// Nanoseconds per frame at `fps`.
pub fn frame_ns(fps: u32) -> u64 {
    1_000_000_000 / fps.max(1) as u64
}

/// Frame index for a frame arriving at running time `now_ns`: the nearest
/// slot on the fps grid, but always after the previous frame, so a burst of
/// frames gets consecutive, strictly increasing timestamps. A frame that
/// would land more than half a second ahead of the clock is dropped (None)
/// so a long burst can't push video ahead of audio.
pub fn next_frame_index(last: &mut Option<u64>, now_ns: u64, fps: u32) -> Option<u64> {
    let fd = frame_ns(fps);
    let nearest = (now_ns + fd / 2) / fd;
    let idx = match *last {
        Some(l) if nearest <= l => l + 1,
        _ => nearest,
    };
    if idx.saturating_mul(fd) > now_ns + 500_000_000 {
        return None;
    }
    *last = Some(idx);
    Some(idx)
}

/// A Matroska TOC (one edition) from chapter spans.
pub fn build_toc(spans: &[(u64, u64, String)]) -> gst::Toc {
    let mut toc = gst::Toc::new(gst::TocScope::Global);
    let mut edition = gst::TocEntry::new(gst::TocEntryType::Edition, "weavr-edition");
    for (i, (a, b, title)) in spans.iter().enumerate() {
        let mut ch = gst::TocEntry::new(gst::TocEntryType::Chapter, &format!("weavr-chapter-{i}"));
        {
            let chm = ch.get_mut().unwrap();
            chm.set_start_stop_times(*a as i64, *b as i64);
            let mut tags = gst::TagList::new();
            tags.get_mut().unwrap().add::<gst::tags::Title>(&title.as_str(), gst::TagMergeMode::Replace);
            chm.set_tags(tags);
        }
        edition.get_mut().unwrap().append_sub_entry(ch);
    }
    toc.get_mut().unwrap().append_entry(edition);
    toc
}

/// Walk up the object tree to the owning branch bin, if any.
fn branch_of(mut obj: gst::Object) -> Option<String> {
    loop {
        let name = obj.name().to_string();
        if name.starts_with("branch-") {
            return Some(name);
        }
        obj = obj.parent()?;
    }
}

/// Recording file name: "Weavr 2026-12-07 16-19-05 Landscape.mkv".
pub fn recording_path(folder: &Path, canvas: Canvas, now: std::time::SystemTime) -> PathBuf {
    let secs = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil_from_unix(secs as i64 + local_offset_secs());
    folder.join(format!("Weavr {y:04}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02} {}.mkv", canvas.label()))
}

fn local_offset_secs() -> i64 {
    // GLib knows the local timezone; avoids pulling in a date crate.
    gst::glib::DateTime::now_local().map(|d| d.utc_offset().as_seconds()).unwrap_or(0)
}

/// Days-from-civil inverse (Howard Hinnant), UTC seconds -> Y-M-D h:m:s.
pub fn civil_from_unix(t: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = t.div_euclid(86_400);
    let rem = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
}

/// Lossless remux MKV -> MP4 (faststart), blocking.
pub fn remux_mkv_to_mp4(mkv: &Path) -> Result<PathBuf> {
    let mp4 = mkv.with_extension("mp4");
    let res = remux_matroska(mkv, &mp4, false, None).and_then(|()| {
        let len = std::fs::metadata(&mp4).map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            Err(anyhow!("remux wrote an empty file"))
        } else {
            Ok(())
        }
    });
    match res {
        Ok(()) => Ok(mp4),
        Err(e) => {
            // Never leave a partial / 0-byte .mp4 next to the good .mkv.
            let _ = std::fs::remove_file(&mp4);
            Err(e)
        }
    }
}

/// Rewrite a finished MKV with chapters (lossless remux, then replace).
pub fn add_chapters_to_mkv(mkv: &Path, spans: &[(u64, u64, String)]) -> Result<()> {
    let tmp = mkv.with_extension("chapters-tmp.mkv");
    let res = remux_matroska(mkv, &tmp, true, Some(&build_toc(spans)));
    match res {
        Ok(()) => std::fs::rename(&tmp, mkv).with_context(|| format!("replacing {}", mkv.display())),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Demux a Matroska file and mux every H.264/H.265/AAC stream into `out`
/// (MP4 with faststart, or Matroska with an optional TOC). Blocking.
fn remux_matroska(mkv: &Path, out: &Path, to_mkv: bool, toc: Option<&gst::Toc>) -> Result<()> {
    let p = gst::Pipeline::new();
    let src = gst::ElementFactory::make("filesrc").property("location", mkv.to_string_lossy().to_string()).build()?;
    let demux = gst::ElementFactory::make("matroskademux").build()?;
    let mux = if to_mkv {
        let m = gst::ElementFactory::make("matroskamux").build()?;
        try_set(&m, "writing-app", "Weavr");
        if let (Some(toc), Some(setter)) = (toc, m.dynamic_cast_ref::<gst::TocSetter>()) {
            setter.set_toc(Some(toc));
        }
        m
    } else {
        let m = gst::ElementFactory::make("mp4mux").build()?;
        try_set(&m, "faststart", "true");
        m
    };
    let sink = gst::ElementFactory::make("filesink").property("location", out.to_string_lossy().to_string()).build()?;
    p.add_many([&src, &demux, &mux, &sink])?;
    src.link(&demux)?;
    mux.link(&sink)?;
    let pw = p.downgrade();
    let mux_c = mux.clone();
    demux.connect_pad_added(move |_, pad| {
        let Some(p) = pw.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let name = caps.structure(0).map(|s| s.name().to_string()).unwrap_or_default();
        let (parser, tmpl) = if name.starts_with("video/x-h264") {
            ("h264parse", "video_%u")
        } else if name.starts_with("video/x-h265") {
            ("h265parse", "video_%u")
        } else if name.starts_with("audio/mpeg") {
            ("aacparse", "audio_%u")
        } else {
            return;
        };
        let Ok(q) = gst::ElementFactory::make("queue").build() else { return };
        let Ok(parse) = gst::ElementFactory::make(parser).build() else { return };
        if p.add_many([&q, &parse]).is_err() {
            return;
        }
        let _ = q.sync_state_with_parent();
        let _ = parse.sync_state_with_parent();
        let _ = pad.link(&q.static_pad("sink").unwrap());
        let _ = q.link(&parse);
        if let Some(mp) = mux_c.request_pad_simple(tmpl) {
            let _ = parse.static_pad("src").unwrap().link(&mp);
        }
    });
    p.set_state(gst::State::Playing)?;
    let bus = p.bus().unwrap();
    // Long recordings take a while; only give up on a stuck pipeline.
    let started = Instant::now();
    let res = loop {
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_seconds(1)) else {
            if started.elapsed() > Duration::from_secs(1800) {
                break Err(anyhow!("remux timed out"));
            }
            continue;
        };
        match msg.view() {
            gst::MessageView::Eos(_) => break Ok(()),
            gst::MessageView::Error(e) => break Err(anyhow!("remux failed: {}", e.error())),
            _ => {}
        }
    };
    let _ = p.set_state(gst::State::Null);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_frames_get_increasing_timestamps() {
        let fd = frame_ns(30);
        let mut last = None;
        // four frames read back at the same instant
        let ids: Vec<u64> = (0..4).map(|_| next_frame_index(&mut last, 10 * fd, 30).unwrap()).collect();
        assert_eq!(ids, vec![10, 11, 12, 13]);
        // the clock catches up: back on the grid, never going backwards
        assert_eq!(next_frame_index(&mut last, 13 * fd, 30), Some(14));
        assert_eq!(next_frame_index(&mut last, 20 * fd, 30), Some(20));
        // a huge burst is capped at ~0.5 s ahead of the clock
        let mut last = None;
        let n = (0..100).filter_map(|_| next_frame_index(&mut last, 0, 30)).count();
        assert!(n <= 16, "{n}");
    }

    #[test]
    fn failed_remux_leaves_no_mp4() {
        gst::init().unwrap();
        let dir = std::env::temp_dir().join(format!("weavr-remux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mkv = dir.join("broken.mkv");
        std::fs::write(&mkv, b"not a matroska file").unwrap();
        assert!(remux_mkv_to_mp4(&mkv).is_err());
        assert!(!mkv.with_extension("mp4").exists(), "partial mp4 removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // 2026-12-07 21:19:05 UTC
        assert_eq!(civil_from_unix(1_796_678_345), (2026, 12, 7, 21, 19, 5));
        // leap day 2024-02-29 12:00:00
        assert_eq!(civil_from_unix(1_709_208_000), (2024, 2, 29, 12, 0, 0));
    }
}
