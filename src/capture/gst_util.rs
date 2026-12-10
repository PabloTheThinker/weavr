//! Small GStreamer helpers shared by capture and output.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use parking_lot::Mutex;

use super::frames::{FrameSlot, SharedRing, VideoFrame};
use super::SourceStatus;

/// Caps string for the internal audio format.
pub const AUDIO_CAPS: &str = "audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved";

/// Install a callback that copies each RGBA sample into `slot`.
pub fn attach_video_sink(sink: &gst_app::AppSink, slot: Arc<FrameSlot>) {
    sink.set_property("max-buffers", 1u32);
    sink.set_property("drop", true);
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
                if let Some(f) = VideoFrame::from_strided(info.width(), info.height(), stride, map.as_slice()) {
                    slot.publish(f);
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

/// Install a callback that appends F32LE interleaved stereo into `ring`.
pub fn attach_audio_sink(sink: &gst_app::AppSink, ring: SharedRing) {
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                if let Some(buf) = sample.buffer() {
                    if let Ok(map) = buf.map_readable() {
                        // Buffers are not guaranteed 4-byte aligned; decode bytewise.
                        let samples: Vec<f32> = map
                            .as_slice()
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| f32::from_le_bytes(*b))
                            .collect();
                        ring.lock().push(&samples);
                    }
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

pub fn appsink_by_name(pipeline: &gst::Pipeline, name: &str) -> anyhow::Result<gst_app::AppSink> {
    pipeline
        .by_name(name)
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or_else(|| anyhow::anyhow!("pipeline has no appsink '{name}'"))
}

pub fn launch(desc: &str) -> anyhow::Result<gst::Pipeline> {
    let el = gst::parse::launch(desc).map_err(|e| anyhow::anyhow!("bad pipeline '{desc}': {e}"))?;
    el.downcast::<gst::Pipeline>().map_err(|_| anyhow::anyhow!("not a pipeline: {desc}"))
}

/// Set a property from its string form if the element has it. Returns false
/// (and logs) when the property is missing or the value does not parse, so
/// encoder tuning never crashes on a different plugin version.
pub fn try_set(el: &gst::Element, name: &str, value: &str) -> bool {
    let Some(pspec) = el.find_property(name) else {
        tracing::debug!("{} has no property {name}", el.name());
        return false;
    };
    match <gst::glib::Value as gst::prelude::GstValueExt>::deserialize(value, pspec.value_type()) {
        Ok(v) => {
            el.set_property_from_value(name, &v);
            true
        }
        Err(_) => {
            tracing::warn!("{}: cannot set {name}={value}", el.name());
            false
        }
    }
}

pub fn element_available(factory: &str) -> bool {
    gst::ElementFactory::find(factory).is_some()
}

/// Watch a pipeline's bus on a helper thread until `stop` is set.
/// Errors go into `status`; EOS optionally loops the pipeline.
pub fn watch_bus(pipeline: &gst::Pipeline, label: String, status: Arc<Mutex<SourceStatus>>, loop_on_eos: bool, stop: Arc<AtomicBool>) {
    let Some(bus) = pipeline.bus() else { return };
    let weak = pipeline.downgrade();
    std::thread::Builder::new()
        .name(format!("bus-{label}"))
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else { continue };
                use gst::MessageView;
                match msg.view() {
                    MessageView::Error(e) => {
                        let text = format!("{} ({})", e.error(), e.debug().map(|d| d.to_string()).unwrap_or_default());
                        tracing::error!("source {label}: {text}");
                        *status.lock() = SourceStatus::Error(e.error().to_string());
                    }
                    MessageView::Eos(_) => {
                        if loop_on_eos {
                            if let Some(p) = weak.upgrade() {
                                let _ = p.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::ZERO);
                            }
                        } else {
                            *status.lock() = SourceStatus::Ended;
                        }
                    }
                    MessageView::StateChanged(sc) => {
                        let is_pipeline = msg.src().map(|s| s.type_().is_a(gst::Pipeline::static_type())).unwrap_or(false);
                        if is_pipeline && sc.current() == gst::State::Playing {
                            let mut st = status.lock();
                            if !matches!(*st, SourceStatus::Error(_)) {
                                *st = SourceStatus::Live;
                            }
                        }
                    }
                    MessageView::Warning(w) => tracing::warn!("source {label}: {}", w.error()),
                    _ => {}
                }
            }
        })
        .ok();
}
