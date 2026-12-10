//! Engine: the video thread (composite at canvas fps, feed previews and
//! encoders) and the audio thread (10 ms mixer clock). The UI thread owns
//! the editable `Project` and publishes immutable snapshots here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, wgpu};
use parking_lot::{Mutex, RwLock};

use crate::audio::dsp::Meter;
use crate::capture::{SharedSources, SourceManager};
use crate::config::Settings;
use crate::model::transition::{ActiveTransition, TransitionKind};
use crate::model::{Canvas, Project, SceneId, SourceId};
use crate::output::{OutputManager, SharedOutputs};
use crate::render::stinger::{StingerDeck, StingerInfo};
use crate::render::{frame, Compositor};

/// What the engine threads read every tick.
#[derive(Clone)]
pub struct Snapshot {
    pub project: Arc<Project>,
    pub settings: Arc<Settings>,
    pub transition: Option<ActiveTransition>,
    /// Canvases the UI is currently showing.
    pub preview: [bool; 2],
    /// Studio mode: the staged scene to render into the staged textures.
    pub staged: Option<SceneId>,
}

#[derive(Debug, Default, Clone)]
pub struct MeterSnapshot {
    pub channels: HashMap<SourceId, Meter>,
    pub master: Meter,
    /// Recording tracks 1..6 and the VOD mix.
    pub tracks: [Meter; crate::audio::mixer::MAX_TRACKS],
    pub vod: Meter,
    /// Per-channel gain reduction / ducking readouts.
    pub readouts: HashMap<SourceId, crate::audio::mixer::ChannelReadout>,
    /// Per-source clock-drift correction (ppm).
    pub drift_ppm: HashMap<SourceId, f64>,
}

#[derive(Debug, Default)]
pub struct VideoStats {
    pub render_lag_frames: AtomicU64,
    pub readback_drops: AtomicU64,
    /// Last frame's render time in microseconds.
    pub render_us: AtomicU64,
}

pub struct Engine {
    pub snapshot: Arc<RwLock<Snapshot>>,
    pub sources: SourceManager,
    pub outputs: OutputManager,
    pub meters: Arc<Mutex<MeterSnapshot>>,
    pub preview_textures: Arc<Mutex<[Option<egui::TextureId>; 2]>>,
    /// Studio-mode preview (staged scene) textures, one per canvas.
    pub staged_textures: Arc<Mutex<[Option<egui::TextureId>; 2]>>,
    /// Durations of stinger files the video thread has opened.
    pub stinger_info: StingerInfo,
    pub video_stats: Arc<VideoStats>,
    epoch: Instant,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Engine {
    pub fn new(
        render_state: &egui_wgpu::RenderState,
        ctx: egui::Context,
        rt: tokio::runtime::Handle,
        project: &Project,
        settings: &Settings,
    ) -> Self {
        let snapshot = Arc::new(RwLock::new(Snapshot {
            project: Arc::new(project.clone()),
            settings: Arc::new(settings.clone()),
            transition: None,
            preview: [settings.ui.show_landscape, settings.ui.show_portrait],
            staged: None,
        }));
        let sources = SourceManager::new(rt);
        sources.sync(project);
        let outputs = OutputManager::new();
        let meters = Arc::new(Mutex::new(MeterSnapshot::default()));
        let preview_textures = Arc::new(Mutex::new([None, None]));
        let staged_textures = Arc::new(Mutex::new([None, None]));
        let stinger_info = StingerInfo::default();
        let video_stats = Arc::new(VideoStats::default());
        let stop = Arc::new(AtomicBool::new(false));
        let epoch = Instant::now();

        let mut threads = Vec::new();
        {
            let device = render_state.device.clone();
            let queue = render_state.queue.clone();
            let renderer = render_state.renderer.clone();
            let (snapshot, srcs, outs, tex, stats, stop) =
                (snapshot.clone(), sources.shared(), outputs.shared(), preview_textures.clone(), video_stats.clone(), stop.clone());
            let extra = VideoExtras { staged_textures: staged_textures.clone(), stinger_info: stinger_info.clone() };
            threads.push(
                std::thread::Builder::new()
                    .name("weavr-video".into())
                    .spawn(move || video_thread(device, queue, renderer, ctx, snapshot, srcs, outs, tex, stats, stop, epoch, extra))
                    .expect("spawn video thread"),
            );
        }
        {
            let (snapshot, srcs, outs, meters, stop) = (snapshot.clone(), sources.shared(), outputs.shared(), meters.clone(), stop.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("weavr-audio".into())
                    .spawn(move || crate::audio::thread::audio_thread(snapshot, srcs, outs, meters, stop))
                    .expect("spawn audio thread"),
            );
        }
        Self { snapshot, sources, outputs, meters, preview_textures, staged_textures, stinger_info, video_stats, epoch, stop, threads }
    }

    pub fn now_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    /// Publish the edited project/settings to the engine threads.
    pub fn publish(&self, project: &Project, settings: &Settings) {
        let mut s = self.snapshot.write();
        s.project = Arc::new(project.clone());
        s.settings = Arc::new(settings.clone());
        s.preview = [settings.ui.show_landscape, settings.ui.show_portrait];
        drop(s);
        self.sources.sync(project);
    }

    /// Start a transition from the currently displayed scene to `to`.
    /// The caller sets `project.active_scene = Some(to)` and publishes.
    pub fn begin_transition(&self, from: Option<SceneId>, to: SceneId, project: &Project) {
        let Some(from) = from else { return };
        if from == to {
            return;
        }
        let mut settings = [project.transition_for(Canvas::Landscape), project.transition_for(Canvas::Portrait)];
        // A stinger lasts as long as its video (when the video thread knows it).
        for s in &mut settings {
            if s.kind == TransitionKind::Stinger {
                if let Some(d) = self.stinger_info.lock().get(s.stinger.path.trim()) {
                    s.duration_ms = *d as u32;
                }
            }
        }
        let mut s = self.snapshot.write();
        s.transition = Some(ActiveTransition::new(from, to, self.now_ms(), settings));
    }

    /// Studio mode: set (or clear) the scene rendered into the staged textures.
    pub fn set_staged(&self, staged: Option<SceneId>) {
        self.snapshot.write().staged = staged;
    }

    /// True while a transition is still running.
    pub fn transition_running(&self) -> bool {
        self.snapshot.read().transition.as_ref().is_some_and(|t| !t.done(self.now_ms()))
    }

    pub fn shutdown(&mut self) {
        self.outputs.shutdown();
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.shutdown();
        }
    }
}

/// Extra handles for the video thread (kept in one struct so the thread
/// signature stays manageable).
struct VideoExtras {
    staged_textures: Arc<Mutex<[Option<egui::TextureId>; 2]>>,
    stinger_info: StingerInfo,
}

#[allow(clippy::too_many_arguments)]
fn video_thread(
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    ctx: egui::Context,
    snapshot: Arc<RwLock<Snapshot>>,
    sources: SharedSources,
    outputs: SharedOutputs,
    textures: Arc<Mutex<[Option<egui::TextureId>; 2]>>,
    stats: Arc<VideoStats>,
    stop: Arc<AtomicBool>,
    epoch: Instant,
    extra: VideoExtras,
) {
    let settings = snapshot.read().settings.clone();
    let sizes = [settings.canvas_size(Canvas::Landscape), settings.canvas_size(Canvas::Portrait)];
    let mut comp = Compositor::new(device.clone(), queue, sizes);
    {
        let mut r = renderer.write();
        let mut t = textures.lock();
        for c in Canvas::ALL {
            t[c.index()] = Some(r.register_native_texture(&device, comp.canvas_view(c), wgpu::FilterMode::Linear));
        }
        let mut st = extra.staged_textures.lock();
        for c in Canvas::ALL {
            st[c.index()] = Some(r.register_native_texture(&device, comp.staged_view(c), wgpu::FilterMode::Linear));
        }
    }
    let mut stinger = StingerDeck::default();
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let snap = snapshot.read().clone();
        let fps = snap.settings.video.fps.max(1);
        let frame = Duration::from_secs_f64(1.0 / fps as f64);
        let t0 = Instant::now();

        // Canvas size changes (Settings -> resolution).
        for c in Canvas::ALL {
            let (w, h) = snap.settings.canvas_size(c);
            if comp.ensure_canvas_size(c, w, h) {
                if let Some(id) = textures.lock()[c.index()] {
                    renderer.write().update_egui_texture_from_wgpu_texture(&device, comp.canvas_view(c), wgpu::FilterMode::Linear, id);
                }
                if let Some(id) = extra.staged_textures.lock()[c.index()] {
                    renderer.write().update_egui_texture_from_wgpu_texture(&device, comp.staged_view(c), wgpu::FilterMode::Linear, id);
                }
            }
        }

        // Upload new source frames.
        {
            let map = sources.read();
            for (id, rt) in map.iter() {
                if let Some(slot) = &rt.video {
                    if let Some((seq, f)) = slot.take_if_newer(comp.last_seq(*id)) {
                        comp.upload(*id, seq, &f);
                    }
                }
            }
            comp.retain_sources(|id| map.contains_key(id));
        }

        // Transition bookkeeping.
        let now_ms = epoch.elapsed().as_secs_f64() * 1000.0;
        let mut tr = snap.transition.clone();
        if let Some(t) = &tr {
            if t.done(now_ms) {
                snapshot.write().transition = None;
                tr = None;
            }
        }
        let outs = outputs.read().clone();
        let want_out = [outs[0].is_some(), outs[1].is_some()];
        let project = &snap.project;
        stinger.update(project, tr.as_ref(), &mut comp, &extra.stinger_info);
        let program = [snap.preview[0] || want_out[0], snap.preview[1] || want_out[1]];
        let plans = frame::build_plans(project, tr.as_ref(), now_ms, program, snap.staged, snap.preview);
        comp.render_slots(&plans, want_out);
        comp.poll_readback(|f| {
            if let Some(p) = &outs[f.canvas.index()] {
                p.push_video(f);
            }
        });
        stats.readback_drops.store(comp.dropped_readbacks, Ordering::Relaxed);
        stats.render_us.store(t0.elapsed().as_micros() as u64, Ordering::Relaxed);
        ctx.request_repaint();

        next += frame;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > frame {
            stats.render_lag_frames.fetch_add(1, Ordering::Relaxed);
            next = now; // fell behind; do not try to catch up in a burst
        }
    }
}

/// wgpu's default uncaptured-error handler panics. A surface that fails to
/// reconfigure on resize ("Failed to wait for GPU to come idle", seen on
/// slow drivers) must not take the studio down mid-stream: egui-wgpu skips
/// the frame and reconfigures on the next one. So errors are logged
/// (rate-limited) instead. Out-of-memory is logged as such.
pub fn install_gpu_error_handler(device: &wgpu::Device) {
    let count = Arc::new(AtomicU64::new(0));
    device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        let n = count.fetch_add(1, Ordering::Relaxed);
        if !should_log_gpu_error(n) {
            return;
        }
        let surface = is_surface_error(&e.to_string());
        match (&e, surface) {
            (wgpu::Error::OutOfMemory { .. }, _) => tracing::error!("GPU out of memory: {e}"),
            (_, true) => tracing::warn!("GPU surface error (frame skipped, will retry): {e}"),
            _ => tracing::error!("GPU error (#{}): {e}", n + 1),
        }
    }));
}

/// Log the first 20 errors, then every 500th, so a persistent error can't
/// flood the log at 60 fps.
pub fn should_log_gpu_error(n: u64) -> bool {
    n < 20 || n.is_multiple_of(500)
}

/// Errors that come from (re)configuring or acquiring the window surface.
pub fn is_surface_error(msg: &str) -> bool {
    msg.contains("Surface::configure") || msg.contains("get_current_texture") || msg.contains("Surface") && msg.contains("configur")
}
