//! Browser source runtime: runs a web page in an off-screen engine and
//! feeds its frames into the source's `FrameSlot` (straight RGBA, alpha
//! kept) and its audio into the source's ring, so the page shows up in the
//! compositor and the mixer like any other source.
//!
//! Engines implement [`PageEngine`]; today that is WPE WebKit through
//! GStreamer `wpesrc` (always built, detected at run time).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use parking_lot::Mutex;

use super::frames::{FrameSlot, SharedRing, VideoFrame};
use super::{gst_util, SourceStatus};
use crate::browser::input::{gst_navigation_fields, BrowserInput, NavValue};
use crate::browser::location::{self, Resolved};
use crate::browser::{choose_engine, pixels, script, widgets, Availability, BrowserSettings, Engine};

/// After a page (re)load, the custom CSS and the OBS shim are (re)applied
/// at these delays. The script is idempotent; repeating it covers pages
/// that load slowly or rebuild their DOM.
const ON_LOAD_DELAYS_MS: [u64; 5] = [250, 1000, 2500, 5000, 10000];
/// WebKit blocks unmuted media until the page has had a user gesture, which
/// would silence alert sounds. A Shift press/release (no visible effect)
/// gives the page that activation; OBS does the same job with Chromium's
/// `--autoplay-policy=no-user-gesture-required`.
const ACTIVATION_KEY: &str = "Shift_L";
/// Grace period before a hidden page is shut down, so a scene transition
/// can still show it fading out.
const HIDE_GRACE: Duration = Duration::from_millis(1500);

/// Where an engine delivers its output.
#[derive(Clone)]
pub struct PageSinks {
    pub slot: Arc<FrameSlot>,
    /// None when the page's audio is not routed to the mixer.
    pub audio: Option<Arc<PadMixer>>,
    pub status: Arc<Mutex<SourceStatus>>,
    /// The page draws its own background (alpha forced to 255).
    pub opaque: bool,
}

/// One off-screen web engine instance. `start` loads the page fresh,
/// `stop` tears it down (freeing CPU and memory); both may be called again.
pub trait PageEngine: Send + Sync {
    fn start(&self) -> Result<()>;
    fn stop(&self);
    /// Stop and wait (up to `timeout`) for the teardown to finish. Used when
    /// the source goes away for good, so the app never exits while WebKit is
    /// still tearing a page down (that aborts the process).
    fn stop_and_wait(&self, timeout: std::time::Duration) {
        let _ = timeout;
        self.stop();
    }
    fn is_running(&self) -> bool;
    fn run_js(&self, js: &str);
    fn reload(&self) {
        self.run_js(script::reload());
    }
    fn input(&self, ev: &BrowserInput);
}

// ---------------------------------------------------------------------------
// Audio: several page streams mixed into the source's one ring.

/// Mixes the audio pads of one page (each `<audio>`/`<video>`/WebAudio
/// stream is its own pad) into the source's ring buffer.
pub struct PadMixer {
    ring: SharedRing,
    state: Mutex<MixState>,
}

#[derive(Default)]
struct MixState {
    /// Absolute index (in samples) one past the last sample ever queued.
    end_abs: u64,
    /// Per-pad absolute write position.
    pads: HashMap<String, u64>,
}

impl PadMixer {
    pub fn new(ring: SharedRing) -> Arc<Self> {
        Arc::new(Self { ring, state: Mutex::new(MixState::default()) })
    }

    /// Queue interleaved stereo F32 samples from `pad`.
    pub fn push(&self, pad: &str, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut st = self.state.lock();
        let mut ring = self.ring.lock();
        let len = ring.len() as u64;
        let front = st.end_abs.saturating_sub(len);
        // A new pad, or one that fell behind the reader, starts at the front.
        let pos = st.pads.get(pad).copied().unwrap_or(front).max(front);
        let offset = ((pos - front) as usize).min(len as usize) & !1; // keep L/R aligned
        let appended = ring.mix_at(offset, samples);
        st.end_abs += appended as u64;
        st.pads.insert(pad.to_string(), front + offset as u64 + samples.len() as u64);
    }

    pub fn remove_pad(&self, pad: &str) {
        self.state.lock().pads.remove(pad);
    }
}

// ---------------------------------------------------------------------------
// The handle the rest of Weavr talks to.

pub struct BrowserHandle {
    pub engine: Engine,
    /// The URL actually loaded.
    pub url: String,
    pub size: (u32, u32),
    pub slot: Arc<FrameSlot>,
    page: Box<dyn PageEngine>,
    settings: Mutex<BrowserSettings>,
    status: Arc<Mutex<SourceStatus>>,
    shown: AtomicBool,
    /// Bumped on every start/reload/show/hide; scheduled work checks it.
    generation: AtomicU64,
}

impl BrowserHandle {
    /// Create the page for a source. Errors (no engine, bad URL) are
    /// returned for the source status line.
    pub fn create(
        label: &str,
        settings: &BrowserSettings,
        slot: Arc<FrameSlot>,
        ring: Option<SharedRing>,
        status: Arc<Mutex<SourceStatus>>,
        shown: bool,
    ) -> Result<Arc<Self>> {
        let s = settings.sanitized();
        let engine = choose_engine(s.backend, Availability::detect()).map_err(|e| anyhow!(e))?;
        let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
        let resolved = location::resolve(&s.url, home.as_deref(), &widgets::default_dir()).map_err(|e| anyhow!(e))?;
        let url = resolved.url().to_string();
        if let Resolved::File { path, .. } = &resolved {
            tracing::debug!("browser '{label}': local file {}", path.display());
        }
        let sinks = PageSinks {
            slot: slot.clone(),
            audio: if s.audio { ring.map(PadMixer::new) } else { None },
            status: status.clone(),
            opaque: !s.transparent,
        };
        let page: Box<dyn PageEngine> = match engine {
            Engine::Wpe => Box::new(WpePage::new(label, &url, &s, sinks)),
        };
        let h = Arc::new(Self {
            engine,
            url,
            size: (s.width, s.height),
            slot,
            page,
            settings: Mutex::new(s.clone()),
            status: status.clone(),
            shown: AtomicBool::new(shown),
            generation: AtomicU64::new(0),
        });
        if s.shutdown_when_hidden && !shown {
            *status.lock() = SourceStatus::Idle("Paused while hidden".into());
        } else {
            h.page.start()?;
            h.schedule_on_load();
        }
        Ok(h)
    }

    pub fn settings(&self) -> BrowserSettings {
        self.settings.lock().clone()
    }

    pub fn is_running(&self) -> bool {
        self.page.is_running()
    }

    /// Reload the page (the ⟳ button). Starts it if it was shut down.
    pub fn reload(self: &Arc<Self>) {
        if self.page.is_running() {
            self.page.reload();
        } else if let Err(e) = self.page.start() {
            *self.status.lock() = SourceStatus::Error(format!("{e:#}"));
            return;
        }
        self.schedule_on_load();
    }

    pub fn input(&self, ev: &BrowserInput) {
        self.page.input(ev);
    }

    pub fn run_js(&self, js: &str) {
        self.page.run_js(js);
    }

    /// Settings that apply without recreating the page (CSS, show/hide behaviour).
    pub fn update_live(self: &Arc<Self>, new: &BrowserSettings) {
        let new = new.sanitized();
        let css_changed = {
            let mut cur = self.settings.lock();
            let changed = cur.css != new.css;
            *cur = new;
            changed
        };
        if css_changed && self.page.is_running() {
            let css = self.settings.lock().css.clone();
            self.page.run_js(&script::inject_css(&css));
        }
    }

    /// Called whenever the project changes: the source became visible or
    /// hidden in the active scene.
    pub fn set_shown(self: &Arc<Self>, shown: bool) {
        let was = self.shown.swap(shown, Ordering::AcqRel);
        if was == shown {
            return;
        }
        let s = self.settings();
        let g = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if shown {
            if !self.page.is_running() {
                match self.page.start() {
                    Ok(()) => self.schedule_on_load(),
                    Err(e) => *self.status.lock() = SourceStatus::Error(format!("{e:#}")),
                }
            } else if s.refresh_when_shown {
                self.page.reload();
                self.schedule_on_load();
            } else {
                self.page.run_js(&script::obs_shim(true));
            }
        } else {
            if self.page.is_running() {
                self.page.run_js(&script::obs_shim(false));
            }
            if s.shutdown_when_hidden {
                let weak = Arc::downgrade(self);
                std::thread::Builder::new()
                    .name("browser-hide".into())
                    .spawn(move || {
                        std::thread::sleep(HIDE_GRACE);
                        let Some(h) = weak.upgrade() else { return };
                        if h.generation.load(Ordering::Acquire) != g || h.shown.load(Ordering::Acquire) {
                            return;
                        }
                        h.page.stop();
                        // Leave a transparent frame so nothing stale flashes on the next show.
                        h.slot.publish(VideoFrame::solid(2, 2, [0, 0, 0, 0]));
                        *h.status.lock() = SourceStatus::Idle("Paused while hidden".into());
                    })
                    .ok();
            }
        }
    }

    /// Let the page play sound without a click (see [`ACTIVATION_KEY`]).
    pub fn grant_activation(&self) {
        for pressed in [true, false] {
            self.page.input(&BrowserInput::Key { name: ACTIVATION_KEY.to_string(), pressed });
        }
    }

    /// Apply custom CSS and the OBS shim a few times after a (re)load, and
    /// grant the page user activation so its media can autoplay.
    fn schedule_on_load(self: &Arc<Self>) {
        let g = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let weak: Weak<Self> = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("browser-onload".into())
            .spawn(move || {
                let mut elapsed = 0;
                for d in ON_LOAD_DELAYS_MS {
                    std::thread::sleep(Duration::from_millis(d - elapsed));
                    elapsed = d;
                    let Some(h) = weak.upgrade() else { return };
                    if h.generation.load(Ordering::Acquire) != g || !h.page.is_running() {
                        return;
                    }
                    let css = h.settings.lock().css.clone();
                    h.page.run_js(&script::on_load(&css, h.shown.load(Ordering::Acquire)));
                    h.grant_activation();
                }
            })
            .ok();
    }
}

impl Drop for BrowserHandle {
    fn drop(&mut self) {
        self.page.stop_and_wait(std::time::Duration::from_secs(3));
    }
}

// ---------------------------------------------------------------------------
// WPE WebKit through GStreamer `wpesrc`.

struct WpeRun {
    pipeline: gst::Pipeline,
    web: gst::Element,
    vsink: gst_app::AppSink,
    stop: Arc<AtomicBool>,
}

pub struct WpePage {
    label: String,
    url: String,
    settings: BrowserSettings,
    sinks: PageSinks,
    run: Mutex<Option<WpeRun>>,
}

impl WpePage {
    pub fn new(label: &str, url: &str, settings: &BrowserSettings, sinks: PageSinks) -> Self {
        Self { label: label.to_string(), url: url.to_string(), settings: settings.sanitized(), sinks, run: Mutex::new(None) }
    }

    /// Build the pipeline: wpesrc → BGRA caps → appsink, plus one audio
    /// branch per page audio stream.
    pub fn build_pipeline(url: &str, s: &BrowserSettings, sinks: &PageSinks) -> Result<(gst::Pipeline, gst::Element, gst_app::AppSink)> {
        let pipeline = gst::Pipeline::new();
        let web = gst::ElementFactory::make("wpesrc")
            .name("web")
            .property("location", url)
            .property("draw-background", !s.transparent)
            .build()
            .map_err(|_| anyhow!(crate::browser::WPE_INSTALL_HINT))?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", s.width as i32)
            .field("height", s.height as i32)
            .field("framerate", gst::Fraction::new(s.fps as i32, 1))
            .build();
        let filter = gst::ElementFactory::make("capsfilter").property("caps", &caps).build()?;
        let vsink = gst_app::AppSink::builder().name("vsink").sync(false).max_buffers(1).drop(true).build();
        pipeline.add_many([&web, &filter, vsink.upcast_ref()])?;
        let vpad = web.static_pad("video").ok_or_else(|| anyhow!("wpesrc has no video pad"))?;
        vpad.link(&filter.static_pad("sink").unwrap()).map_err(|e| anyhow!("link wpesrc: {e:?}"))?;
        filter.link(&vsink)?;
        attach_page_video(&vsink, sinks.slot.clone(), sinks.opaque);

        // Audio: wpesrc adds audio_%u pads while the page plays sound.
        let pw = pipeline.downgrade();
        let mixer = sinks.audio.clone();
        let branches: Arc<Mutex<HashMap<String, gst::Bin>>> = Arc::default();
        let added = branches.clone();
        web.connect_pad_added(move |_, pad| {
            let name = pad.name().to_string();
            if !name.starts_with("audio") {
                return;
            }
            let Some(pipeline) = pw.upgrade() else { return };
            let desc = if mixer.is_some() {
                format!("queue ! audioconvert ! audioresample ! {} ! appsink name=asink sync=false", gst_util::AUDIO_CAPS)
            } else {
                "fakesink sync=false async=false".to_string()
            };
            let Ok(bin) = gst::parse::bin_from_description(&desc, true) else { return };
            if let (Some(m), Some(sink)) = (&mixer, bin.by_name("asink").and_then(|e| e.downcast::<gst_app::AppSink>().ok())) {
                attach_page_audio(&sink, m.clone(), name.clone());
            }
            if pipeline.add(&bin).is_err() {
                return;
            }
            let _ = bin.sync_state_with_parent();
            if let Some(sinkpad) = bin.static_pad("sink") {
                if let Err(e) = pad.link(&sinkpad) {
                    tracing::warn!("browser audio: could not link {name}: {e:?}");
                }
            }
            added.lock().insert(name, bin);
        });
        let pw = pipeline.downgrade();
        let mixer = sinks.audio.clone();
        web.connect_pad_removed(move |_, pad| {
            let name = pad.name().to_string();
            if let Some(m) = &mixer {
                m.remove_pad(&name);
            }
            if let (Some(bin), Some(pipeline)) = (branches.lock().remove(&name), pw.upgrade()) {
                // Tear the branch down off the streaming thread.
                bin.call_async(move |b| {
                    let _ = b.set_state(gst::State::Null);
                    let _ = pipeline.remove(b);
                });
            }
        });
        Ok((pipeline, web, vsink))
    }
}

impl WpePage {
    /// Stop the page; WebKit teardown can take a moment, so it runs off the
    /// caller's thread. The receiver fires when the pipeline reached NULL.
    fn stop_inner(&self) -> Option<std::sync::mpsc::Receiver<()>> {
        let r = self.run.lock().take()?;
        r.stop.store(true, Ordering::Relaxed);
        let p = r.pipeline;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("browser-stop".into())
            .spawn(move || {
                let _ = p.set_state(gst::State::Null);
                drop(p);
                let _ = tx.send(());
            })
            .ok()?;
        Some(rx)
    }
}

impl PageEngine for WpePage {
    fn start(&self) -> Result<()> {
        let mut run = self.run.lock();
        if run.is_some() {
            return Ok(());
        }
        *self.sinks.status.lock() = SourceStatus::Starting;
        let (pipeline, web, vsink) = Self::build_pipeline(&self.url, &self.settings, &self.sinks)?;
        let stop = Arc::new(AtomicBool::new(false));
        gst_util::watch_bus(&pipeline, self.label.clone(), self.sinks.status.clone(), false, stop.clone());
        pipeline.set_state(gst::State::Playing).map_err(|e| anyhow!("could not start the web page: {e}"))?;
        *run = Some(WpeRun { pipeline, web, vsink, stop });
        Ok(())
    }

    fn stop(&self) {
        self.stop_inner();
    }

    fn stop_and_wait(&self, timeout: std::time::Duration) {
        if let Some(done) = self.stop_inner() {
            if done.recv_timeout(timeout).is_err() {
                tracing::warn!("{}: web page teardown still running after {timeout:?}", self.label);
            }
        }
    }

    fn is_running(&self) -> bool {
        self.run.lock().is_some()
    }

    fn run_js(&self, js: &str) {
        if let Some(r) = self.run.lock().as_ref() {
            r.web.emit_by_name::<()>("run-javascript", &[&js]);
        }
    }

    fn input(&self, ev: &BrowserInput) {
        if let Some(r) = self.run.lock().as_ref() {
            r.vsink.send_event(navigation_event(ev));
        }
    }
}

/// GStreamer navigation event (what `wpevideosrc` turns into WPE input).
pub fn navigation_event(ev: &BrowserInput) -> gst::Event {
    let (name, fields) = gst_navigation_fields(ev);
    let mut b = gst::Structure::builder("application/x-gst-navigation").field("event", name);
    for (k, v) in fields {
        b = match v {
            NavValue::F(f) => b.field(k, f),
            NavValue::I(i) => b.field(k, i),
            NavValue::S(s) => b.field(k, s),
        };
    }
    gst::event::Navigation::new(b.build())
}

/// Copy each BGRA (premultiplied) sample into the slot as straight RGBA.
pub fn attach_page_video(sink: &gst_app::AppSink, slot: Arc<FrameSlot>, opaque: bool) {
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let (Some(caps), Some(buf)) = (sample.caps(), sample.buffer()) else {
                    return Ok(gst::FlowSuccess::Ok);
                };
                let Ok(info) = gst_video::VideoInfo::from_caps(caps) else {
                    return Ok(gst::FlowSuccess::Ok);
                };
                let Ok(map) = buf.map_readable() else { return Ok(gst::FlowSuccess::Ok) };
                let stride = info.stride()[0] as usize;
                let (w, h) = (info.width(), info.height());
                let data = match info.format() {
                    gst_video::VideoFormat::Bgra => pixels::bgra_premul_to_rgba(map.as_slice(), w, h, stride, opaque),
                    gst_video::VideoFormat::Rgba => pixels::rgba_premul_to_straight(map.as_slice(), w, h, stride, opaque),
                    _ => None,
                };
                if let Some(d) = data {
                    slot.publish(VideoFrame::new(w, h, d));
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

fn attach_page_audio(sink: &gst_app::AppSink, mixer: Arc<PadMixer>, pad: String) {
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                if let Some(buf) = sample.buffer() {
                    if let Ok(map) = buf.map_readable() {
                        let samples: Vec<f32> = map.as_slice().as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                        mixer.push(&pad, &samples);
                    }
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::frames::new_ring;

    #[test]
    fn pad_mixer_sums_concurrent_streams() {
        let ring = new_ring();
        let m = PadMixer::new(ring.clone());
        m.push("audio_0", &[0.25; 8]);
        m.push("audio_1", &[0.5; 4]); // a second sound starts at the same moment
        m.push("audio_0", &[0.25; 4]); // first stream continues after its own end
        let v = ring.lock().pop_exact(12).unwrap();
        assert_eq!(&v[..4], &[0.75; 4]);
        assert_eq!(&v[4..8], &[0.25; 4]);
        assert_eq!(&v[8..12], &[0.25; 4]);
        assert!(ring.lock().is_empty());
    }

    #[test]
    fn pad_mixer_survives_reader_overtaking() {
        let ring = new_ring();
        let m = PadMixer::new(ring.clone());
        m.push("a", &[1.0; 4]);
        let _ = ring.lock().pop_exact(10); // reader drained past the end (underrun)
        m.push("a", &[2.0; 2]);
        m.push("b", &[3.0; 2]);
        assert_eq!(ring.lock().pop_exact(2).unwrap(), vec![5.0, 5.0]);
        m.remove_pad("a");
        m.push("a", &[1.0; 2]);
        assert_eq!(ring.lock().len(), 2);
    }

    #[test]
    fn navigation_event_structure() {
        let _ = gst::init();
        let ev = navigation_event(&BrowserInput::MouseDown { button: 1, x: 10.0, y: 20.0 });
        let s = ev.structure().unwrap();
        assert_eq!(s.name(), "application/x-gst-navigation");
        assert_eq!(s.get::<&str>("event").unwrap(), "mouse-button-press");
        assert_eq!(s.get::<i32>("button").unwrap(), 1);
        assert_eq!(s.get::<f64>("pointer_y").unwrap(), 20.0);
        assert_eq!(gst_video::NavigationEvent::parse(&ev).ok(), Some(gst_video::NavigationEvent::new_mouse_button_press(1, 10.0, 20.0)));
    }
}
