//! Device discovery for the source settings UI.

use gstreamer as gst;
use gstreamer::prelude::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Value for the element's `device` property (v4l2 path or pulse source name).
    pub id: String,
    pub label: String,
}

/// V4L2 capture nodes from sysfs. Skips metadata nodes (index != 0).
pub fn list_cameras() -> Vec<DeviceInfo> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/video4linux") else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let base = e.path();
        let index = std::fs::read_to_string(base.join("index")).unwrap_or_default();
        if index.trim() != "0" {
            continue;
        }
        let label = std::fs::read_to_string(base.join("name")).unwrap_or_else(|_| name.clone());
        out.push(DeviceInfo { id: format!("/dev/{name}"), label: format!("{} ({name})", label.trim()) });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Audio capture devices known to GStreamer's device monitor (PulseAudio /
/// pipewire-pulse provider). `monitors` selects sink monitors (desktop audio).
pub fn list_audio_sources(monitors: bool) -> Vec<DeviceInfo> {
    let mon = gst::DeviceMonitor::new();
    mon.add_filter(Some("Audio/Source"), None);
    if mon.start().is_err() {
        return vec![];
    }
    let mut out = Vec::new();
    for d in mon.devices() {
        let Some(el) = d.create_element(None).ok() else { continue };
        if !el.has_property("device") {
            continue;
        }
        let Ok(Some(id)) = el.property_value("device").get::<Option<String>>() else { continue };
        let is_monitor = id.ends_with(".monitor");
        if is_monitor == monitors {
            out.push(DeviceInfo { id, label: d.display_name().to_string() });
        }
    }
    mon.stop();
    out
}
