//! Monitoring / listen-back: channels set to "monitor" are mixed into a
//! separate bus and played on an output device of the user's choice
//! (headphones), independent of what goes to the stream.
//!
//! The device list comes from GStreamer's device monitor (PipeWire or
//! PulseAudio providers), so the same names show up as in the desktop's
//! sound settings.

use anyhow::{anyhow, Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use serde::{Deserialize, Serialize};

use super::dsp;
use crate::capture::gst_util;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MonitorSettings {
    /// Output device display name; None = the system default output.
    pub device: Option<String>,
    /// Monitor volume (dB), independent of the stream mix.
    pub gain_db: f32,
}

/// An audio output device.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputDevice {
    pub name: String,
    pub class: String,
}

fn sink_devices() -> Vec<gst::Device> {
    let mon = gst::DeviceMonitor::new();
    mon.add_filter(Some("Audio/Sink"), None);
    if mon.start().is_err() {
        return Vec::new();
    }
    let devs = mon.devices().into_iter().collect();
    mon.stop();
    devs
}

/// Output devices for the monitor picker (blocking; call from the UI on
/// demand, not every frame).
pub fn list_output_devices() -> Vec<OutputDevice> {
    let mut v: Vec<OutputDevice> =
        sink_devices().iter().map(|d| OutputDevice { name: d.display_name().to_string(), class: d.device_class().to_string() }).collect();
    v.dedup_by(|a, b| a.name == b.name);
    v
}

/// A running monitor output.
pub struct MonitorOut {
    pipeline: gst::Pipeline,
    src: gst_app::AppSrc,
    pub device: Option<String>,
    last_gain: f32,
}

impl MonitorOut {
    pub fn open(device: Option<&str>) -> Result<Self> {
        let pipeline = gst::Pipeline::new();
        let caps: gst::Caps = gst_util::AUDIO_CAPS.parse().map_err(|_| anyhow!("audio caps"))?;
        let src = gst_app::AppSrc::builder().caps(&caps).format(gst::Format::Time).is_live(true).do_timestamp(true).build();
        src.set_max_bytes(48_000 * 2 * 4 / 5); // 200 ms
        src.set_property("block", false);
        let conv = gst::ElementFactory::make("audioconvert").build()?;
        let res = gst::ElementFactory::make("audioresample").build()?;
        let sink = match device {
            Some(name) => sink_devices()
                .into_iter()
                .find(|d| d.display_name() == name)
                .ok_or_else(|| anyhow!("output device '{name}' not found"))?
                .create_element(Some("monitor-sink"))
                .context("opening the monitor device")?,
            None => gst::ElementFactory::make("autoaudiosink").name("monitor-sink").build().context("no audio output (autoaudiosink)")?,
        };
        // Follow our 10 ms pushes instead of the pipeline clock: lowest
        // latency, and no drift fight with the mixer clock.
        if sink.find_property("sync").is_some() {
            sink.set_property("sync", false);
        }
        pipeline.add_many([src.upcast_ref(), &conv, &res, &sink])?;
        gst::Element::link_many([src.upcast_ref(), &conv, &res, &sink])?;
        pipeline.set_state(gst::State::Playing).map_err(|e| anyhow!("monitor output would not start: {e}"))?;
        tracing::info!("monitor output on {}", device.unwrap_or("the default device"));
        Ok(Self { pipeline, src, device: device.map(str::to_string), last_gain: 1.0 })
    }

    /// Play one block (interleaved stereo f32) at `gain_db`.
    pub fn push(&mut self, samples: &[f32], gain_db: f32) {
        let mut v = samples.to_vec();
        let g = dsp::db_to_lin(gain_db);
        dsp::apply_gain_ramp(&mut v, 2, self.last_gain, g);
        self.last_gain = g;
        if self.src.current_level_bytes() > self.src.max_bytes() / 2 {
            return; // device stalled; drop rather than build latency
        }
        let mut bytes = Vec::with_capacity(v.len() * 4);
        for s in v {
            bytes.extend_from_slice(&s.clamp(-1.0, 1.0).to_le_bytes());
        }
        let _ = self.src.push_buffer(gst::Buffer::from_mut_slice(bytes));
    }

    /// The pipeline reported an error (device unplugged …).
    pub fn failed(&self) -> Option<String> {
        let bus = self.pipeline.bus()?;
        while let Some(msg) = bus.pop() {
            if let gst::MessageView::Error(e) = msg.view() {
                return Some(e.error().to_string());
            }
        }
        None
    }
}

impl Drop for MonitorOut {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
