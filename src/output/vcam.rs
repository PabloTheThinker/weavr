//! Virtual camera through v4l2loopback: a canvas' raw frames go to a
//! loopback device that browsers, Zoom, Discord etc. see as a webcam.
//!
//! The kernel module is not loaded by Weavr (that needs root). The settings
//! page shows the one-time command:
//! `sudo modprobe v4l2loopback exclusive_caps=1 card_label=Weavr`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::Canvas;

pub const MODPROBE: &str = "sudo modprobe v4l2loopback exclusive_caps=1 card_label=Weavr";
/// Persist across reboots (Arch: the module ships in `v4l2loopback-dkms`).
pub const PERSIST: &str = "echo v4l2loopback | sudo tee /etc/modules-load.d/v4l2loopback.conf\n\
echo 'options v4l2loopback exclusive_caps=1 card_label=Weavr' | sudo tee /etc/modprobe.d/v4l2loopback.conf";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VirtualCamSettings {
    pub canvas: Canvas,
    /// /dev/videoN; None = the first loopback device (preferring one
    /// labelled "Weavr").
    pub device: Option<PathBuf>,
}

impl Default for VirtualCamSettings {
    fn default() -> Self {
        Self { canvas: Canvas::Landscape, device: None }
    }
}

/// A loopback device found in sysfs.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopbackDevice {
    pub path: PathBuf,
    pub label: String,
}

/// Is the v4l2loopback module loaded?
pub fn module_loaded() -> bool {
    module_loaded_in(Path::new("/sys/module"))
}

pub fn module_loaded_in(sys_module: &Path) -> bool {
    sys_module.join("v4l2loopback").exists()
}

/// Loopback devices (video4linux nodes whose driver is v4l2loopback).
pub fn devices() -> Vec<LoopbackDevice> {
    devices_in(Path::new("/sys/class/video4linux"), Path::new("/dev"))
}

pub fn devices_in(sys_v4l: &Path, dev: &Path) -> Vec<LoopbackDevice> {
    let Ok(rd) = std::fs::read_dir(sys_v4l) else { return Vec::new() };
    let mut v: Vec<LoopbackDevice> = rd
        .flatten()
        .filter_map(|e| {
            let node = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            // The loopback driver links "device/driver" or exposes its
            // module as .../device/driver/module -> v4l2loopback; virtual
            // devices also live under /sys/devices/virtual.
            let is_loop = std::fs::read_link(node.join("device").join("driver").join("module"))
                .map(|p| p.ends_with("v4l2loopback"))
                .unwrap_or(false)
                || std::fs::canonicalize(&node).map(|p| p.to_string_lossy().contains("/virtual/")).unwrap_or(false);
            if !is_loop {
                return None;
            }
            let label = std::fs::read_to_string(node.join("name")).unwrap_or_default().trim().to_string();
            Some(LoopbackDevice { path: dev.join(&name), label })
        })
        .collect();
    v.sort_by(|a, b| a.path.cmp(&b.path));
    v
}

/// The device to use: the configured one if it exists, else the first
/// labelled "Weavr", else the first loopback device.
pub fn pick(devs: &[LoopbackDevice], configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(c) = configured {
        if devs.iter().any(|d| d.path == c) {
            return Some(c.to_path_buf());
        }
    }
    devs.iter().find(|d| d.label.eq_ignore_ascii_case("weavr")).or(devs.first()).map(|d| d.path.clone())
}

/// What to tell the user when there is no device.
pub fn setup_hint() -> String {
    if module_loaded() {
        "v4l2loopback is loaded but no loopback device was found. Reload it with:\n  sudo modprobe -r v4l2loopback && ".to_string() + MODPROBE
    } else {
        format!("The virtual camera needs the v4l2loopback kernel module (Arch: pacman -S v4l2loopback-dkms). Load it once with:\n  {MODPROBE}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_picks_loopback_devices() {
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().join("sys/class/video4linux");
        let virt = tmp.path().join("sys/devices/virtual/video4linux");
        let real = tmp.path().join("sys/devices/pci0000:00/usb1/video4linux");
        for (dir, node, label) in [(&virt, "video9", "Weavr"), (&virt, "video8", "Dummy video device"), (&real, "video0", "HD Webcam")] {
            std::fs::create_dir_all(dir.join(node)).unwrap();
            std::fs::write(dir.join(node).join("name"), format!("{label}\n")).unwrap();
        }
        std::fs::create_dir_all(&sys).unwrap();
        for (dir, node) in [(&virt, "video9"), (&virt, "video8"), (&real, "video0")] {
            std::os::unix::fs::symlink(dir.join(node), sys.join(node)).unwrap();
        }
        let devs = devices_in(&sys, Path::new("/dev"));
        assert_eq!(devs.len(), 2, "{devs:?}");
        assert_eq!(devs[0].path, PathBuf::from("/dev/video8"));
        assert_eq!(pick(&devs, None), Some(PathBuf::from("/dev/video9")), "prefers the Weavr label");
        assert_eq!(pick(&devs, Some(Path::new("/dev/video8"))), Some(PathBuf::from("/dev/video8")));
        assert_eq!(pick(&devs, Some(Path::new("/dev/video0"))), Some(PathBuf::from("/dev/video9")), "not a loopback");
        assert!(pick(&[], None).is_none());
        assert!(!module_loaded_in(tmp.path()));
        assert!(devices_in(&tmp.path().join("nope"), Path::new("/dev")).is_empty());
    }
}
