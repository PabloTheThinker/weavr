//! Recording and streaming. `OutputManager` lives on the UI thread and owns
//! up to one `OutputPipeline` per canvas; the engine threads push frames and
//! audio into whichever pipelines exist.

pub mod encoder;
pub mod pipeline;
pub mod reconnect;
pub mod replay;
pub mod tracks;
pub mod vcam;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::Instant;

use anyhow::{anyhow, Result};
use parking_lot::RwLock;
use uuid::Uuid;

use crate::config::{Destination, RecordingFormat, Settings};
use crate::model::Canvas;
pub use pipeline::{BranchKind, OutputEvent, OutputPipeline, RecordingEncoder};
use reconnect::{Backoff, ReconnectSettings, StallWatch};

pub type SharedOutputs = Arc<RwLock<[Option<Arc<OutputPipeline>>; 2]>>;

/// Rolling bitrate from a byte counter.
#[derive(Debug, Clone, Default)]
pub struct RateMeter {
    last: Option<(u64, Instant)>,
    pub kbps: f64,
}

impl RateMeter {
    pub fn update(&mut self, bytes: u64, now: Instant) {
        if let Some((b0, t0)) = self.last {
            let dt = now.duration_since(t0).as_secs_f64();
            if dt >= 0.5 {
                let inst = (bytes.saturating_sub(b0)) as f64 * 8.0 / 1000.0 / dt;
                // light smoothing
                self.kbps = if self.kbps == 0.0 { inst } else { self.kbps * 0.6 + inst * 0.4 };
                self.last = Some((bytes, now));
            }
        } else {
            self.last = Some((bytes, now));
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Health {
    pub stream_kbps: f64,
    pub record_kbps: f64,
    pub frames_pushed: u64,
    pub frames_dropped: u64,
    pub live_since: Option<Instant>,
    pub recording_since: Option<Instant>,
    pub encoder_label: Option<&'static str>,
    /// Destinations waiting to reconnect.
    pub reconnecting: usize,
}

impl Health {
    pub fn drop_percent(&self) -> f64 {
        let total = self.frames_pushed + self.frames_dropped;
        if total == 0 {
            0.0
        } else {
            self.frames_dropped as f64 * 100.0 / total as f64
        }
    }
}

/// What a destination is doing right now (for the top bar).
#[derive(Debug, Clone, PartialEq)]
pub enum StreamState {
    Live,
    /// Waiting to retry after a drop.
    Reconnecting {
        attempt: String,
        at: Instant,
        error: String,
    },
    /// Gave up (or reconnect is off). Cleared by the next start.
    Failed {
        error: String,
    },
}

/// One destination the user started. It stays here while it reconnects, so
/// the LIVE timer and the Stop button keep working through a drop.
struct StreamEntry {
    canvas: Canvas,
    name: String,
    url: String,
    /// None while waiting to reconnect.
    branch: Option<String>,
    settings: Settings,
    backoff: Backoff,
    retry_at: Option<Instant>,
    last_error: String,
    since: Instant,
    connected_at: Instant,
    stall: StallWatch,
}

pub struct OutputManager {
    pub pipelines: SharedOutputs,
    events_tx: mpsc::Sender<OutputEvent>,
    events_rx: mpsc::Receiver<OutputEvent>,
    recording: Option<(Canvas, String, PathBuf)>,
    streams: HashMap<Uuid, StreamEntry>,
    failed: HashMap<Uuid, String>,
    rates: HashMap<String, RateMeter>,
    /// Virtual camera: canvas, branch id, device.
    vcam: Option<(Canvas, String, PathBuf)>,
    /// Replay buffer per canvas: the tap and its branch id.
    replay: [Option<(Arc<replay::ReplayTap>, String)>; 2],
    /// What the user asked for (kept so a failed encoder can be re-tapped).
    replay_wanted: Option<Settings>,
    replay_retry_at: Option<Instant>,
    autostarted: bool,
}

impl Default for OutputManager {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputManager {
    pub fn new() -> Self {
        let (events_tx, events_rx) = mpsc::channel();
        Self {
            pipelines: Arc::new(RwLock::new([None, None])),
            events_tx,
            events_rx,
            recording: None,
            streams: HashMap::new(),
            failed: HashMap::new(),
            rates: HashMap::new(),
            vcam: None,
            replay: [None, None],
            replay_wanted: None,
            replay_retry_at: None,
            autostarted: false,
        }
    }

    pub fn shared(&self) -> SharedOutputs {
        self.pipelines.clone()
    }

    fn ensure_pipeline(&self, canvas: Canvas, settings: &Settings) -> Result<Arc<OutputPipeline>> {
        if let Some(p) = &self.pipelines.read()[canvas.index()] {
            if p.size() == settings.canvas_size(canvas) {
                if p.buses() == settings.multitrack.buses() {
                    return Ok(p.clone());
                }
                if p.has_branches() {
                    // Track layout changed while something runs: keep going
                    // with the old layout rather than refuse to record.
                    tracing::warn!("{}: audio track changes apply once its outputs stop", canvas.label());
                    return Ok(p.clone());
                }
            }
        }
        // Size changed while idle (settings edit) — rebuild.
        if let Some(old) = self.pipelines.write()[canvas.index()].take() {
            if old.has_branches() {
                self.pipelines.write()[canvas.index()] = Some(old);
                return Err(anyhow!("stop the current outputs on {} before changing resolution", canvas.label()));
            }
            old.shutdown();
        }
        let p = OutputPipeline::new(canvas, settings, self.events_tx.clone())?;
        self.pipelines.write()[canvas.index()] = Some(p.clone());
        Ok(p)
    }

    fn release_if_idle(&self, canvas: Canvas) {
        // Keep the encoder warm while a destination on it waits to reconnect.
        if self.streams.values().any(|e| e.canvas == canvas) || self.replay[canvas.index()].is_some() {
            return;
        }
        let mut w = self.pipelines.write();
        if let Some(p) = &w[canvas.index()] {
            if !p.has_branches() {
                let p = w[canvas.index()].take().unwrap();
                drop(w);
                std::thread::spawn(move || p.shutdown());
            }
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// True while the destination is live *or* reconnecting.
    pub fn is_streaming(&self, dest: Uuid) -> bool {
        self.streams.contains_key(&dest)
    }

    pub fn any_streaming(&self) -> bool {
        !self.streams.is_empty()
    }

    pub fn stream_state(&self, dest: Uuid) -> Option<StreamState> {
        if let Some(e) = self.streams.get(&dest) {
            return Some(match (e.branch.is_some(), e.retry_at) {
                (true, _) => StreamState::Live,
                (false, at) => StreamState::Reconnecting { attempt: e.backoff.progress(), at: at.unwrap_or_else(Instant::now), error: e.last_error.clone() },
            });
        }
        self.failed.get(&dest).map(|error| StreamState::Failed { error: error.clone() })
    }

    pub fn any_reconnecting(&self) -> bool {
        self.streams.values().any(|e| e.branch.is_none())
    }

    pub fn dismiss_failure(&mut self, dest: Uuid) {
        self.failed.remove(&dest);
    }

    /// Retry a reconnecting destination right now.
    pub fn retry_now(&mut self, dest: Uuid) {
        if let Some(e) = self.streams.get_mut(&dest) {
            if e.branch.is_none() {
                e.retry_at = Some(Instant::now());
            }
        }
    }

    pub fn start_recording(&mut self, settings: &Settings) -> Result<PathBuf> {
        if self.recording.is_some() {
            return Err(anyhow!("already recording"));
        }
        let canvas = settings.recording.canvas;
        let p = self.ensure_pipeline(canvas, settings)?;
        let path = pipeline::recording_path(&settings.recording.folder, canvas, std::time::SystemTime::now());
        let kind = BranchKind::Recording {
            path: path.clone(),
            remux_to_mp4: settings.recording.format == RecordingFormat::Mp4Remux,
            encoder: pipeline::RecordingEncoder::from_settings(settings),
        };
        match p.add_branch(kind, None) {
            Ok(id) => {
                self.recording = Some((canvas, id, path.clone()));
                Ok(path)
            }
            Err(e) => {
                self.release_if_idle(canvas);
                Err(e)
            }
        }
    }

    pub fn stop_recording(&mut self) {
        if let Some((canvas, id, _)) = self.recording.take() {
            if let Some(p) = &self.pipelines.read()[canvas.index()] {
                p.remove_branch(&id);
            }
            self.rates.remove(&id);
        }
    }

    // ---- replay buffer ------------------------------------------------------

    /// One-time start-up work (the replay buffer when it is set to start
    /// with Weavr). Call every frame; returns a notice the first time only.
    pub fn autostart(&mut self, settings: &Settings) -> Option<String> {
        if self.autostarted {
            return None;
        }
        self.autostarted = true;
        if settings.replay.enabled {
            if let Err(e) = self.start_replay(settings) {
                return Some(format!("Replay buffer could not start: {e:#}"));
            }
        }
        None
    }

    /// True while at least one canvas keeps a replay buffer.
    pub fn replay_active(&self) -> bool {
        self.replay.iter().any(|r| r.is_some())
    }

    /// Seconds currently held per canvas (for the top bar).
    pub fn replay_buffered(&self) -> Vec<(Canvas, std::time::Duration)> {
        self.replay.iter().flatten().map(|(t, _)| (t.canvas, t.buffered())).collect()
    }

    /// Start the replay buffer on the canvases `settings.replay` names (and
    /// stop it on the others). Encoding starts if it was not running.
    pub fn start_replay(&mut self, settings: &Settings) -> Result<()> {
        let mut rs = settings.replay.clone();
        rs.sanitize();
        let wanted = rs.canvases();
        if wanted.is_empty() {
            return Err(anyhow!("pick at least one canvas for the replay buffer (Settings → Recording)"));
        }
        self.replay_wanted = Some(settings.clone());
        self.replay_retry_at = None;
        let mut first_err = None;
        for canvas in [Canvas::Landscape, Canvas::Portrait] {
            if !rs.wants(canvas) {
                self.stop_replay_on(canvas);
                continue;
            }
            if let Some((tap, _)) = &self.replay[canvas.index()] {
                tap.ring.lock().set_keep(std::time::Duration::from_secs(rs.seconds as u64 + 2));
                continue;
            }
            let res = self.ensure_pipeline(canvas, settings).and_then(|p| {
                let tap = replay::ReplayTap::new(canvas, rs.seconds);
                let id = p.add_replay_branch(&tap)?;
                Ok((tap, id))
            });
            match res {
                Ok(r) => self.replay[canvas.index()] = Some(r),
                Err(e) => {
                    self.release_if_idle(canvas);
                    first_err.get_or_insert(e);
                }
            }
        }
        match first_err {
            Some(e) if !self.replay_active() => {
                self.replay_wanted = None;
                Err(e)
            }
            Some(e) => {
                tracing::warn!("replay buffer partly started: {e:#}");
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn stop_replay_on(&mut self, canvas: Canvas) {
        if let Some((_, id)) = self.replay[canvas.index()].take() {
            if let Some(p) = &self.pipelines.read()[canvas.index()] {
                p.remove_branch(&id);
            }
        }
    }

    pub fn stop_replay(&mut self) {
        self.replay_wanted = None;
        self.replay_retry_at = None;
        for c in [Canvas::Landscape, Canvas::Portrait] {
            self.stop_replay_on(c);
        }
    }

    /// Write the last N seconds of every running replay buffer to the
    /// recording folder. Muxing runs on a helper thread; the result arrives
    /// as `ClipSaved` / `ClipFailed` through `poll`. Returns the paths.
    pub fn save_clip(&self, settings: &Settings) -> Result<Vec<PathBuf>> {
        if !self.replay_active() {
            return Err(anyhow!("the replay buffer is off"));
        }
        let secs = std::time::Duration::from_secs(settings.replay.seconds.clamp(replay::MIN_SECONDS, replay::MAX_SECONDS) as u64);
        let now = std::time::SystemTime::now();
        let mut paths = Vec::new();
        for (tap, _) in self.replay.iter().flatten() {
            let path = replay::clip_path(&settings.recording.folder, tap.canvas, now);
            let (tap, events, p) = (tap.clone(), self.events_tx.clone(), path.clone());
            std::thread::Builder::new()
                .name("weavr-clip".into())
                .spawn(move || {
                    let _ = events.send(match replay::save_clip(&tap, secs, &p) {
                        Ok(_) => OutputEvent::ClipSaved { path: p },
                        Err(e) => OutputEvent::ClipFailed { error: format!("{e:#}") },
                    });
                })
                .ok();
            paths.push(path);
        }
        Ok(paths)
    }

    // ---- chapters -----------------------------------------------------------

    /// Mark a chapter in the running recording (Matroska chapters, plus a
    /// `.chapters.txt` FFmetadata file next to it).
    pub fn add_chapter(&self, title: Option<&str>) -> Result<String> {
        let Some((canvas, _, _)) = &self.recording else { return Err(anyhow!("not recording")) };
        let p = self.pipelines.read()[canvas.index()].clone().ok_or_else(|| anyhow!("not recording"))?;
        let since = p.stats().into_iter().filter(|s| matches!(s.kind, BranchKind::Recording { .. })).map(|s| s.started.elapsed()).max().unwrap_or_default();
        let title = match title.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => t.to_string(),
            None => format!("Chapter at {}", tracks::fmt_hms(since)),
        };
        if p.add_chapter(&title) == 0 {
            return Err(anyhow!("not recording"));
        }
        Ok(title)
    }

    // ---- virtual camera -------------------------------------------------------

    pub fn virtual_camera(&self) -> Option<(Canvas, PathBuf)> {
        self.vcam.as_ref().map(|(c, _, d)| (*c, d.clone()))
    }

    /// Start the virtual camera on the configured canvas and device.
    pub fn start_virtual_camera(&mut self, settings: &Settings) -> Result<PathBuf> {
        if let Some((_, _, d)) = &self.vcam {
            return Ok(d.clone());
        }
        if gstreamer::ElementFactory::find("v4l2sink").is_none() {
            return Err(anyhow!("GStreamer's v4l2sink is missing (install gst-plugins-good)"));
        }
        let vs = &settings.virtual_camera;
        let device = vcam::pick(&vcam::devices(), vs.device.as_deref()).ok_or_else(|| anyhow!("{}", vcam::setup_hint()))?;
        let canvas = vs.canvas;
        let p = self.ensure_pipeline(canvas, settings)?;
        match p.add_branch(BranchKind::VirtualCamera { device: device.clone() }, None) {
            Ok(id) => {
                self.vcam = Some((canvas, id, device.clone()));
                Ok(device)
            }
            Err(e) => {
                self.release_if_idle(canvas);
                Err(e)
            }
        }
    }

    pub fn stop_virtual_camera(&mut self) {
        if let Some((canvas, id, _)) = self.vcam.take() {
            if let Some(p) = &self.pipelines.read()[canvas.index()] {
                p.remove_branch(&id);
            }
        }
    }

    /// Start one destination with its stream key.
    pub fn start_stream(&mut self, dest: &Destination, key: &str, settings: &Settings) -> Result<()> {
        if self.streams.contains_key(&dest.id) {
            return Ok(());
        }
        let url = dest.publish_url(key);
        if !(url.starts_with("rtmp://") || url.starts_with("rtmps://")) {
            return Err(anyhow!("{}: URL must start with rtmp:// or rtmps://", dest.name));
        }
        self.failed.remove(&dest.id);
        let p = self.ensure_pipeline(dest.canvas, settings)?;
        match p.add_branch(BranchKind::Rtmp { destination: dest.id }, Some(&url)) {
            Ok(id) => {
                let now = Instant::now();
                self.streams.insert(
                    dest.id,
                    StreamEntry {
                        canvas: dest.canvas,
                        name: dest.name.clone(),
                        url,
                        branch: Some(id),
                        settings: settings.clone(),
                        backoff: Backoff::new(&settings.reconnect),
                        retry_at: None,
                        last_error: String::new(),
                        since: now,
                        connected_at: now,
                        stall: StallWatch::default(),
                    },
                );
                Ok(())
            }
            Err(e) => {
                self.release_if_idle(dest.canvas);
                Err(e)
            }
        }
    }

    pub fn stop_stream(&mut self, dest: Uuid) {
        self.failed.remove(&dest);
        if let Some(e) = self.streams.remove(&dest) {
            if let Some(id) = e.branch {
                if let Some(p) = &self.pipelines.read()[e.canvas.index()] {
                    p.remove_branch(&id);
                }
                self.rates.remove(&id);
            } else {
                self.release_if_idle(e.canvas);
            }
        }
    }

    pub fn stop_all_streams(&mut self) {
        let ids: Vec<Uuid> = self.streams.keys().copied().collect();
        for d in ids {
            self.stop_stream(d);
        }
    }

    /// A destination's branch died: schedule a reconnect or give up.
    /// Returns a notice for the UI.
    fn stream_dropped(&mut self, dest: Uuid, error: String) -> Option<String> {
        let e = self.streams.get_mut(&dest)?;
        if let Some(id) = e.branch.take() {
            if let Some(p) = &self.pipelines.read()[e.canvas.index()] {
                p.remove_branch(&id);
            }
            self.rates.remove(&id);
        }
        e.last_error = error.clone();
        let rs: &ReconnectSettings = &e.settings.reconnect;
        let delay = if rs.enabled { e.backoff.next_delay() } else { None };
        match delay {
            Some(d) => {
                e.retry_at = Some(Instant::now() + d);
                Some(format!("{}: connection lost ({error}). Reconnecting in {} s (attempt {})", e.name, d.as_secs(), e.backoff.progress()))
            }
            None => {
                let e = self.streams.remove(&dest).unwrap();
                let msg = if e.settings.reconnect.enabled {
                    format!("{}: gave up reconnecting ({error})", e.name)
                } else {
                    format!("{}: stream ended ({error})", e.name)
                };
                self.failed.insert(dest, error);
                self.release_if_idle(e.canvas);
                Some(msg)
            }
        }
    }

    /// Re-add branches whose retry time has come, and watch live branches
    /// for stalls and for a stable connection (which resets the backoff).
    fn supervise(&mut self, notes: &mut Vec<String>) {
        let now = Instant::now();
        let due: Vec<Uuid> =
            self.streams.iter().filter(|(_, e)| e.branch.is_none() && e.retry_at.map(|t| now >= t).unwrap_or(false)).map(|(k, _)| *k).collect();
        for dest in due {
            let (canvas, url, settings) = {
                let e = &self.streams[&dest];
                (e.canvas, e.url.clone(), e.settings.clone())
            };
            let res = self.ensure_pipeline(canvas, &settings).and_then(|p| p.add_branch(BranchKind::Rtmp { destination: dest }, Some(&url)));
            match res {
                Ok(id) => {
                    let e = self.streams.get_mut(&dest).unwrap();
                    tracing::info!("{}: reconnect attempt {}", e.name, e.backoff.progress());
                    e.branch = Some(id);
                    e.retry_at = None;
                    e.connected_at = now;
                    e.stall = StallWatch::default();
                }
                Err(err) => {
                    if let Some(n) = self.stream_dropped(dest, format!("{err:#}")) {
                        notes.push(n);
                    }
                }
            }
        }
        // Stall watchdog + backoff reset after 30 s of healthy streaming.
        let pipes = self.pipelines.read().clone();
        let mut stalled = Vec::new();
        for (dest, e) in self.streams.iter_mut() {
            let Some(id) = &e.branch else { continue };
            let Some(p) = &pipes[e.canvas.index()] else { continue };
            let Some(st) = p.stats().into_iter().find(|s| &s.id == id) else { continue };
            let timeout = std::time::Duration::from_secs(e.settings.reconnect.stall_timeout_s as u64);
            // Grace period for the TCP/TLS + RTMP handshake.
            if now.duration_since(e.connected_at) > timeout && e.stall.stalled(st.bytes, now, timeout) {
                stalled.push(*dest);
            } else if e.backoff.attempt > 0 && now.duration_since(e.connected_at) > std::time::Duration::from_secs(30) && st.bytes > 0 {
                tracing::info!("{}: connection stable again", e.name);
                e.backoff.reset();
            }
        }
        for dest in stalled {
            if let Some(n) = self.stream_dropped(dest, "no data sent (network stalled)".into()) {
                notes.push(n);
            }
        }
    }

    /// Handle pipeline events; returns human-readable notices for the UI.
    pub fn poll(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                OutputEvent::BranchFailed { canvas, branch, error } => {
                    if self.vcam.as_ref().map(|v| v.1 == branch).unwrap_or(false) {
                        self.vcam = None;
                        notes.push(format!("Virtual camera stopped: {error}"));
                        if let Some(p) = &self.pipelines.read()[canvas.index()] {
                            p.remove_branch(&branch);
                        }
                        continue;
                    }
                    if self.replay[canvas.index()].as_ref().map(|r| r.1 == branch).unwrap_or(false) {
                        self.replay[canvas.index()] = None;
                        notes.push(format!("Replay buffer stopped: {error}"));
                        if let Some(p) = &self.pipelines.read()[canvas.index()] {
                            p.remove_branch(&branch);
                        }
                        self.release_if_idle(canvas);
                        continue;
                    }
                    if self.recording.as_ref().map(|r| r.1 == branch).unwrap_or(false) {
                        self.recording = None;
                        notes.push(format!("Recording stopped: {error}"));
                    }
                    if let Some(dest) = self.streams.iter().find(|(_, v)| v.branch.as_deref() == Some(branch.as_str())).map(|(k, _)| *k) {
                        if let Some(n) = self.stream_dropped(dest, error) {
                            notes.push(n);
                        }
                    } else if let Some(p) = &self.pipelines.read()[canvas.index()] {
                        p.remove_branch(&branch);
                    }
                }
                OutputEvent::BranchClosed { canvas, .. } => self.release_if_idle(canvas),
                OutputEvent::RecordingSaved { path } => notes.push(format!("Recording saved: {}", path.display())),
                OutputEvent::ClipSaved { path } => notes.push(format!("Clip saved: {}", path.display())),
                OutputEvent::ClipFailed { error } => notes.push(format!("Clip failed: {error}")),
                OutputEvent::RemuxFailed { path, error } => notes.push(format!("MP4 remux failed ({error}); kept {}", path.display())),
                OutputEvent::PipelineFailed { canvas, error } => {
                    notes.push(format!("{} encoder failed: {error}", canvas.label()));
                    if self.recording.as_ref().map(|r| r.0 == canvas).unwrap_or(false) {
                        self.recording = None;
                    }
                    if self.vcam.as_ref().map(|v| v.0 == canvas).unwrap_or(false) {
                        self.vcam = None;
                        notes.push("Virtual camera stopped".into());
                    }
                    if self.replay[canvas.index()].take().is_some() && self.replay_wanted.is_some() {
                        self.replay_retry_at = Some(Instant::now() + std::time::Duration::from_secs(5));
                    }
                    if let Some(p) = self.pipelines.write()[canvas.index()].take() {
                        std::thread::spawn(move || p.shutdown());
                    }
                    // Streams on that canvas reconnect onto a fresh encoder.
                    let dests: Vec<Uuid> = self.streams.iter().filter(|(_, v)| v.canvas == canvas).map(|(k, _)| *k).collect();
                    for d in dests {
                        if let Some(e) = self.streams.get_mut(&d) {
                            e.branch = None; // the whole pipeline is gone
                        }
                        if let Some(n) = self.stream_dropped(d, error.clone()) {
                            notes.push(n);
                        }
                    }
                }
            }
        }
        self.supervise(&mut notes);
        if self.replay_retry_at.map(|t| Instant::now() >= t).unwrap_or(false) {
            self.replay_retry_at = None;
            if let Some(settings) = self.replay_wanted.clone() {
                if let Err(e) = self.start_replay(&settings) {
                    notes.push(format!("Replay buffer could not restart: {e:#}"));
                }
            }
        }
        notes
    }

    pub fn health(&mut self) -> Health {
        let now = Instant::now();
        let mut h = Health::default();
        let pipes = self.pipelines.read().clone();
        for p in pipes.iter().flatten() {
            h.frames_pushed += p.frames_pushed.load(Ordering::Relaxed);
            h.frames_dropped += p.frames_dropped.load(Ordering::Relaxed);
            h.encoder_label = Some(p.encoder.label());
            for st in p.stats() {
                let r = self.rates.entry(st.id.clone()).or_default();
                r.update(st.bytes, now);
                match st.kind {
                    BranchKind::Recording { .. } => {
                        h.record_kbps += r.kbps;
                        h.recording_since = Some(st.started);
                    }
                    BranchKind::Rtmp { .. } => {
                        h.stream_kbps += r.kbps;
                    }
                    BranchKind::Replay | BranchKind::VirtualCamera { .. } => {}
                }
            }
        }
        // LIVE timer runs from the first start, through reconnects.
        h.live_since = self.streams.values().map(|e| e.since).min();
        h.reconnecting = self.streams.values().filter(|e| e.branch.is_none()).count();
        h
    }

    pub fn shutdown(&mut self) {
        self.stop_virtual_camera();
        self.stop_replay();
        self.stop_recording();
        self.stop_all_streams();
        let pipes: Vec<_> = self.pipelines.write().iter_mut().filter_map(|p| p.take()).collect();
        for p in pipes {
            p.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rate_meter() {
        let mut r = RateMeter::default();
        let t0 = Instant::now();
        r.update(0, t0);
        r.update(750_000, t0 + Duration::from_secs(1));
        assert!((r.kbps - 6000.0).abs() < 1e-6);
        // not enough time elapsed -> unchanged
        r.update(10_000_000, t0 + Duration::from_millis(1100));
        assert!((r.kbps - 6000.0).abs() < 1e-6);
    }

    #[test]
    fn drop_percent() {
        let h = Health { frames_pushed: 990, frames_dropped: 10, ..Default::default() };
        assert!((h.drop_percent() - 1.0).abs() < 1e-9);
        assert_eq!(Health::default().drop_percent(), 0.0);
    }
}
