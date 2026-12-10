//! Stinger playback for transitions. The video thread keeps the configured
//! stinger file decoded and paused on its first frame, so a transition can
//! start it instantly; frames go to the compositor as `STINGER_SOURCE`.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::Mutex;

use crate::capture::frames::FrameSlot;
use crate::capture::gst_util;
use crate::model::transition::{ActiveTransition, TransitionKind, STINGER_SOURCE};
use crate::model::Project;

use super::Compositor;

/// Known stinger durations (ms) by path, published for `Engine::begin_transition`.
pub type StingerInfo = Arc<Mutex<HashMap<String, u64>>>;

pub struct StingerPlayer {
    pipeline: gst::Pipeline,
    pub slot: Arc<FrameSlot>,
    pub path: String,
    playing: bool,
}

impl StingerPlayer {
    pub fn open(path: &str) -> Result<Self> {
        let abs = std::fs::canonicalize(path).map_err(|e| anyhow!("{path}: {e}"))?;
        let uri = gst::glib::filename_to_uri(&abs, None).map_err(|e| anyhow!("{e}"))?.to_string();
        let slot = FrameSlot::new();
        let pipeline = gst::Pipeline::new();
        let dec = gst::ElementFactory::make("uridecodebin").property("uri", &uri).build()?;
        pipeline.add(&dec)?;
        let pw = pipeline.downgrade();
        let vslot = slot.clone();
        dec.connect_pad_added(move |_, pad| {
            let Some(pipeline) = pw.upgrade() else { return };
            let Some(caps) = pad.current_caps().or_else(|| Some(pad.query_caps(None))) else { return };
            let is_video = caps.structure(0).is_some_and(|s| s.name().starts_with("video/"));
            // Audio is dropped for now (stinger audio is not mixed yet).
            let desc = if is_video {
                "queue max-size-buffers=3 ! videoconvert ! video/x-raw,format=RGBA ! appsink name=vsink sync=true"
            } else {
                "fakesink sync=true"
            };
            let Ok(bin) = gst::parse::bin_from_description(desc, true) else { return };
            if let Some(sink) = bin.by_name("vsink").and_then(|e| e.downcast::<gst_app::AppSink>().ok()) {
                gst_util::attach_video_sink(&sink, vslot.clone());
            }
            if pipeline.add(&bin).is_err() {
                return;
            }
            let _ = bin.sync_state_with_parent();
            if let Some(sinkpad) = bin.static_pad("sink") {
                let _ = pad.link(&sinkpad);
            }
        });
        pipeline.set_state(gst::State::Paused).map_err(|e| anyhow!("stinger {path}: {e:?}"))?;
        Ok(Self { pipeline, slot, path: path.to_string(), playing: false })
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.pipeline.query_duration::<gst::ClockTime>().map(|d| d.mseconds())
    }

    pub fn play(&mut self) {
        let _ = self.pipeline.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::ClockTime::ZERO);
        let _ = self.pipeline.set_state(gst::State::Playing);
        self.playing = true;
    }

    /// Back to the first frame, paused and ready for the next transition.
    pub fn rewind(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Paused);
        let _ = self.pipeline.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::ClockTime::ZERO);
        self.slot.clear();
        self.playing = false;
    }

    pub fn error(&self) -> Option<String> {
        let bus = self.pipeline.bus()?;
        while let Some(msg) = bus.pop() {
            if let gst::MessageView::Error(e) = msg.view() {
                return Some(e.error().to_string());
            }
        }
        None
    }
}

impl Drop for StingerPlayer {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// The stinger path a project would use (Landscape setting wins when the two
/// canvases name different files; one stinger video plays at a time).
pub fn configured_path(p: &Project) -> Option<String> {
    let l = &p.transition;
    let pt = p.portrait_transition.as_ref().unwrap_or(l);
    [l, pt]
        .into_iter()
        .find(|s| s.kind == TransitionKind::Stinger && !s.stinger.path.trim().is_empty())
        .map(|s| s.stinger.path.trim().to_string())
}

/// Video-thread side: keeps a player ready and feeds its frames.
#[derive(Default)]
pub struct StingerDeck {
    player: Option<StingerPlayer>,
    failed: Option<String>,
    active_start: Option<f64>,
    seq: u64,
}

impl StingerDeck {
    pub fn update(&mut self, project: &Project, tr: Option<&ActiveTransition>, comp: &mut Compositor, info: &StingerInfo) {
        let want = configured_path(project);
        // (Re)open when the configured file changes.
        if want.as_deref() != self.player.as_ref().map(|p| p.path.as_str()) && self.active_start.is_none() {
            self.player = None;
            comp.remove_source(STINGER_SOURCE);
            if let Some(path) = &want {
                if self.failed.as_deref() != Some(path.as_str()) {
                    match StingerPlayer::open(path) {
                        Ok(p) => {
                            self.player = Some(p);
                            self.failed = None;
                        }
                        Err(e) => {
                            tracing::warn!("stinger: {e:#}");
                            self.failed = Some(path.clone());
                        }
                    }
                }
            }
        }
        let Some(player) = &mut self.player else { return };
        if let Some(d) = player.duration_ms() {
            let mut i = info.lock();
            if i.get(&player.path) != Some(&d) {
                i.insert(player.path.clone(), d);
            }
        }
        if let Some(e) = player.error() {
            tracing::warn!("stinger {}: {e}", player.path);
        }
        match tr.filter(|t| t.uses_stinger()) {
            Some(t) => {
                if self.active_start != Some(t.start_ms) {
                    self.active_start = Some(t.start_ms);
                    comp.remove_source(STINGER_SOURCE);
                    self.seq = 0;
                    player.play();
                }
                if let Some((seq, f)) = player.slot.take_if_newer(self.seq) {
                    self.seq = seq;
                    comp.upload(STINGER_SOURCE, seq, &f);
                }
            }
            None => {
                if self.active_start.take().is_some() {
                    player.rewind();
                    comp.remove_source(STINGER_SOURCE);
                }
            }
        }
    }
}
