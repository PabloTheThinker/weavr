//! Source runtimes: start/stop the GStreamer pipelines (or CPU generators)
//! that feed frames and audio for each configured source.

pub mod browser;
pub mod devices;
pub mod frames;
pub mod gst_util;
pub mod portal;
pub mod still;

use std::any::Any;
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::{Mutex, RwLock};

use crate::model::{Project, SourceConfig, SourceId, SourceKind};
use frames::{FrameSlot, SharedRing};

#[derive(Debug, Clone, PartialEq)]
pub enum SourceStatus {
    Starting,
    /// Waiting for the user in the portal picker.
    WaitingForPicker,
    Live,
    Ended,
    Error(String),
    /// Deliberately not running (e.g. a browser source shut down while hidden).
    Idle(String),
}

impl SourceStatus {
    pub fn label(&self) -> String {
        match self {
            SourceStatus::Starting => "Starting".into(),
            SourceStatus::WaitingForPicker => "Pick a screen or window".into(),
            SourceStatus::Live => "Live".into(),
            SourceStatus::Ended => "Ended".into(),
            SourceStatus::Error(e) => format!("Error: {e}"),
            SourceStatus::Idle(why) => why.clone(),
        }
    }
}

/// Things capture tasks report back to the UI thread.
#[derive(Debug, Clone)]
pub enum SourceEvent {
    RestoreToken { source: SourceId, token: String },
}

/// A running source.
pub struct SourceRuntime {
    pub id: SourceId,
    restart_key: SourceKind,
    pub video: Option<Arc<FrameSlot>>,
    pub audio: Option<SharedRing>,
    pub status: Arc<Mutex<SourceStatus>>,
    pipeline: Arc<Mutex<Option<gst::Pipeline>>>,
    stop: Arc<AtomicBool>,
    keepalive: Arc<Mutex<Vec<Box<dyn Any + Send + Sync>>>>,
    /// Set for browser sources: reload, interact, live CSS, show/hide.
    pub browser: Mutex<Option<Arc<browser::BrowserHandle>>>,
}

impl SourceRuntime {
    pub fn status(&self) -> SourceStatus {
        self.status.lock().clone()
    }
}

impl Drop for SourceRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(p) = self.pipeline.lock().take() {
            let _ = p.set_state(gst::State::Null);
        }
        self.keepalive.lock().clear();
    }
}

/// Fields that require a restart when changed (restore token excluded, it is
/// written back by the runtime itself).
fn restart_key(kind: &SourceKind) -> SourceKind {
    match kind {
        SourceKind::Screen { show_cursor, .. } => SourceKind::Screen { restore_token: None, show_cursor: *show_cursor },
        SourceKind::Browser(b) => SourceKind::Browser(b.restart_key()),
        k => k.clone(),
    }
}

pub type SharedSources = Arc<RwLock<HashMap<SourceId, Arc<SourceRuntime>>>>;

pub struct SourceManager {
    rt: tokio::runtime::Handle,
    sources: SharedSources,
    events_tx: mpsc::Sender<SourceEvent>,
    pub events: mpsc::Receiver<SourceEvent>,
}

impl SourceManager {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        let (events_tx, events) = mpsc::channel();
        Self { rt, sources: Arc::new(RwLock::new(HashMap::new())), events_tx, events }
    }

    pub fn shared(&self) -> SharedSources {
        self.sources.clone()
    }

    pub fn status(&self, id: SourceId) -> Option<SourceStatus> {
        self.sources.read().get(&id).map(|r| r.status())
    }

    /// Start new sources, stop removed ones, restart changed ones.
    pub fn sync(&self, project: &Project) {
        let mut map = self.sources.write();
        map.retain(|id, rt| project.source(*id).map(|s| restart_key(&s.kind) == rt.restart_key).unwrap_or(false));
        for src in &project.sources {
            if let std::collections::hash_map::Entry::Vacant(e) = map.entry(src.id) {
                e.insert(Arc::new(self.start_with(src, Some(project))));
            }
        }
        // Browser sources: live settings (CSS) and visibility (shutdown when
        // hidden / refresh when shown).
        for src in &project.sources {
            if let SourceKind::Browser(b) = &src.kind {
                if let Some(h) = map.get(&src.id).and_then(|rt| rt.browser.lock().clone()) {
                    h.update_live(b);
                    h.set_shown(crate::browser::source_shown(project, src.id));
                }
            }
        }
    }

    /// The browser page behind a source, if it is a running browser source.
    pub fn browser(&self, id: SourceId) -> Option<Arc<browser::BrowserHandle>> {
        self.sources.read().get(&id).and_then(|rt| rt.browser.lock().clone())
    }

    /// Force a restart (e.g. "Re-pick screen").
    pub fn restart(&self, project: &Project, id: SourceId, forget_restore_token: bool) {
        self.sources.write().remove(&id);
        if let Some(src) = project.source(id) {
            let mut src = src.clone();
            if forget_restore_token {
                if let SourceKind::Screen { restore_token, .. } = &mut src.kind {
                    *restore_token = None;
                }
            }
            let rt = self.start_with(&src, Some(project));
            self.sources.write().insert(id, Arc::new(rt));
        }
    }

    fn start_with(&self, src: &SourceConfig, project: Option<&Project>) -> SourceRuntime {
        let rt = SourceRuntime {
            id: src.id,
            restart_key: restart_key(&src.kind),
            video: src.kind.has_video().then(FrameSlot::new),
            audio: src.kind.has_audio().then(frames::new_ring),
            status: Arc::new(Mutex::new(SourceStatus::Starting)),
            pipeline: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(false)),
            keepalive: Arc::new(Mutex::new(Vec::new())),
            browser: Mutex::new(None),
        };
        if let SourceKind::Browser(b) = &src.kind {
            // A new browser source has no URL yet: that's not an error, the
            // properties panel prompts for one.
            if b.url.trim().is_empty() {
                *rt.status.lock() = SourceStatus::Idle("Add a URL or widget".into());
                return rt;
            }
            let shown = project.map(|p| crate::browser::source_shown(p, src.id)).unwrap_or(true);
            match browser::BrowserHandle::create(&src.name, b, rt.video.clone().unwrap(), rt.audio.clone(), rt.status.clone(), shown) {
                Ok(h) => *rt.browser.lock() = Some(h),
                Err(e) => {
                    tracing::error!("browser source '{}': {e:#}", src.name);
                    *rt.status.lock() = SourceStatus::Error(format!("{e:#}"));
                }
            }
            return rt;
        }
        if let Err(e) = self.start_inner(src, &rt) {
            tracing::error!("source '{}' failed to start: {e:#}", src.name);
            *rt.status.lock() = SourceStatus::Error(format!("{e:#}"));
        }
        rt
    }

    fn start_inner(&self, src: &SourceConfig, rt: &SourceRuntime) -> Result<()> {
        let label = src.name.clone();
        match &src.kind {
            SourceKind::Image { path } => {
                if path.is_empty() {
                    *rt.status.lock() = SourceStatus::Idle("Choose an image file".into());
                    return Ok(());
                }
                rt.video.as_ref().unwrap().publish(still::load_image(path)?);
                *rt.status.lock() = SourceStatus::Live;
            }
            SourceKind::Color { color, size } => {
                rt.video.as_ref().unwrap().publish(still::color_frame(*color, *size));
                *rt.status.lock() = SourceStatus::Live;
            }
            SourceKind::Text { text, font, size, color } => {
                let f = still::load_font(font)?;
                rt.video.as_ref().unwrap().publish(still::rasterize_text(&f, text, *size, *color));
                *rt.status.lock() = SourceStatus::Live;
            }
            SourceKind::Camera { device, width, height, fps } => {
                let dev = device.as_deref().map(|d| format!(" device={d}")).unwrap_or_default();
                // decodebin handles both raw YUYV and MJPEG cameras.
                let p = gst_util::launch(&format!(
                    "v4l2src{dev} do-timestamp=true ! capsfilter name=camcaps ! decodebin ! videoconvert ! \
                     video/x-raw,format=RGBA ! appsink name=vsink sync=false"
                ))?;
                if width.is_some() || height.is_some() || fps.is_some() {
                    let mut s = String::from("image/jpeg");
                    let mut r = String::from("video/x-raw");
                    for (k, v) in [("width", *width), ("height", *height)] {
                        if let Some(v) = v {
                            s += &format!(",{k}={v}");
                            r += &format!(",{k}={v}");
                        }
                    }
                    if let Some(f) = fps {
                        s += &format!(",framerate={f}/1");
                        r += &format!(",framerate={f}/1");
                    }
                    let caps: gst::Caps = format!("{s}; {r}").parse().map_err(|_| anyhow!("bad camera caps"))?;
                    p.by_name("camcaps").unwrap().set_property("caps", &caps);
                }
                gst_util::attach_video_sink(&gst_util::appsink_by_name(&p, "vsink")?, rt.video.clone().unwrap());
                self.run(p, rt, label, false)?;
            }
            SourceKind::AudioInput { device } | SourceKind::DesktopAudio { device } => {
                let dev = match (&src.kind, device) {
                    (_, Some(d)) => d.clone(),
                    (SourceKind::DesktopAudio { .. }, None) => "@DEFAULT_MONITOR@".into(),
                    _ => String::new(),
                };
                let dev = if dev.is_empty() { String::new() } else { format!(" device={dev}") };
                let p = gst_util::launch(&format!(
                    "pulsesrc{dev} buffer-time=40000 latency-time=10000 ! audioconvert ! audioresample ! {} ! appsink name=asink sync=false",
                    gst_util::AUDIO_CAPS
                ))?;
                gst_util::attach_audio_sink(&gst_util::appsink_by_name(&p, "asink")?, rt.audio.clone().unwrap());
                self.run(p, rt, label, false)?;
            }
            SourceKind::MediaFile { path, looping } => {
                if path.is_empty() {
                    *rt.status.lock() = SourceStatus::Idle("Choose a video or audio file".into());
                    return Ok(());
                }
                let p = build_media_pipeline(path, rt.video.clone().unwrap(), rt.audio.clone().unwrap())?;
                self.run(p, rt, label, *looping)?;
            }
            SourceKind::Browser(_) => unreachable!("browser sources start in start_with"),
            SourceKind::Screen { restore_token, show_cursor } => {
                *rt.status.lock() = SourceStatus::WaitingForPicker;
                let (token, cursor) = (restore_token.clone(), *show_cursor);
                let (status, slot, pipe_slot, stop, keep) =
                    (rt.status.clone(), rt.video.clone().unwrap(), rt.pipeline.clone(), rt.stop.clone(), rt.keepalive.clone());
                let events = self.events_tx.clone();
                let id = src.id;
                self.rt.spawn(async move {
                    match portal::open_screencast(token, cursor).await {
                        Ok(ps) => {
                            if stop.load(Ordering::Relaxed) {
                                return; // source was removed while the picker was open
                            }
                            if let Some(t) = &ps.restore_token {
                                let _ = events.send(SourceEvent::RestoreToken { source: id, token: t.clone() });
                            }
                            let res = (|| -> Result<gst::Pipeline> {
                                // always-copy: we need CPU-mappable frames until the DMA-BUF path exists.
                                let p = gst_util::launch(&format!(
                                    "pipewiresrc fd={} path={} always-copy=true do-timestamp=true keepalive-time=1000 ! \
                                     videoconvert ! video/x-raw,format=RGBA ! appsink name=vsink sync=false",
                                    ps.fd.as_raw_fd(),
                                    ps.node_id
                                ))?;
                                gst_util::attach_video_sink(&gst_util::appsink_by_name(&p, "vsink")?, slot);
                                Ok(p)
                            })();
                            match res {
                                Ok(p) => {
                                    gst_util::watch_bus(&p, label, status.clone(), false, stop);
                                    if let Err(e) = p.set_state(gst::State::Playing) {
                                        *status.lock() = SourceStatus::Error(format!("could not start screen capture: {e}"));
                                    }
                                    *pipe_slot.lock() = Some(p);
                                    keep.lock().push(Box::new(ps.fd));
                                    keep.lock().push(ps.keepalive);
                                }
                                Err(e) => *status.lock() = SourceStatus::Error(format!("{e:#}")),
                            }
                        }
                        Err(e) => {
                            tracing::error!("screencast portal: {e:#}");
                            *status.lock() = SourceStatus::Error(format!("{e:#}"));
                        }
                    }
                });
            }
        }
        Ok(())
    }

    fn run(&self, p: gst::Pipeline, rt: &SourceRuntime, label: String, looping: bool) -> Result<()> {
        gst_util::watch_bus(&p, label, rt.status.clone(), looping, rt.stop.clone());
        p.set_state(gst::State::Playing).map_err(|e| anyhow!("could not start pipeline: {e}"))?;
        *rt.pipeline.lock() = Some(p);
        Ok(())
    }
}

/// uridecodebin with branches created on demand, so files without audio (or
/// without video) still play.
fn build_media_pipeline(path: &str, slot: Arc<FrameSlot>, ring: SharedRing) -> Result<gst::Pipeline> {
    let uri = if path.contains("://") {
        path.to_string()
    } else {
        let abs = std::fs::canonicalize(path).map_err(|e| anyhow!("{path}: {e}"))?;
        gst::glib::filename_to_uri(&abs, None).map_err(|e| anyhow!("{e}"))?.to_string()
    };
    let pipeline = gst::Pipeline::new();
    let dec = gst::ElementFactory::make("uridecodebin").property("uri", &uri).build()?;
    pipeline.add(&dec)?;
    let pw = pipeline.downgrade();
    dec.connect_pad_added(move |_, pad| {
        let Some(pipeline) = pw.upgrade() else { return };
        let Some(caps) = pad.current_caps().or_else(|| Some(pad.query_caps(None))) else { return };
        let Some(s) = caps.structure(0) else { return };
        let name = s.name().to_string();
        let desc = if name.starts_with("video/") {
            "queue max-size-buffers=3 ! videoconvert ! video/x-raw,format=RGBA ! appsink name=vsink sync=true".to_string()
        } else if name.starts_with("audio/") {
            format!("queue ! audioconvert ! audioresample ! {} ! appsink name=asink sync=true", gst_util::AUDIO_CAPS)
        } else {
            return;
        };
        let Ok(bin) = gst::parse::bin_from_description(&desc, true) else { return };
        if let Some(sink) = bin.by_name("vsink").and_then(|e| e.downcast::<gst_app::AppSink>().ok()) {
            gst_util::attach_video_sink(&sink, slot.clone());
        }
        if let Some(sink) = bin.by_name("asink").and_then(|e| e.downcast::<gst_app::AppSink>().ok()) {
            gst_util::attach_audio_sink(&sink, ring.clone());
        }
        if pipeline.add(&bin).is_err() {
            return;
        }
        let _ = bin.sync_state_with_parent();
        if let Some(sinkpad) = bin.static_pad("sink") {
            if let Err(e) = pad.link(&sinkpad) {
                tracing::warn!("media: could not link {name}: {e:?}");
            }
        }
    });
    Ok(pipeline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_token_does_not_force_restart() {
        let a = SourceKind::Screen { restore_token: None, show_cursor: true };
        let b = SourceKind::Screen { restore_token: Some("tok".into()), show_cursor: true };
        let c = SourceKind::Screen { restore_token: None, show_cursor: false };
        assert_eq!(restart_key(&a), restart_key(&b));
        assert_ne!(restart_key(&a), restart_key(&c));
    }
}
