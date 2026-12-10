//! Start-up guard for GPU / compositor combinations with known driver bugs.
//!
//! Background (Dec 2026): NVIDIA 620.x on Wayland has two Vulkan WSI bugs that
//! can take a client down:
//!
//! * `wp_color_management_surface_v1` is not destroyed by
//!   `vkDestroySwapchainKHR`, so a later `get_surface()` on the same
//!   `wl_surface` makes the compositor (Hyprland 0.57) kill the client with
//!   "CM Surface already exists" (NVIDIA bug 7209277, reported on 620.73.04,
//!   RTX 3060 Ti; no fix announced, 620.85.02 only says "minor bug fixes").
//! * Destroying the last swapchain of a multi-window app segfaults inside
//!   `libnvidia-glcore` (620.70.06).
//!
//! Weavr cannot fix the driver. What it does instead:
//! 1. Detects NVIDIA + Wayland before the window exists (`/sys/module/nvidia`)
//!    and again from the wgpu adapter once it does (vendor 0x10DE).
//! 2. Recreates its swapchain as rarely as possible: resizes are debounced
//!    (egui-wgpu is patched, see `vendor/egui-wgpu`), an unchanged size never
//!    reconfigures, and present mode / format never change at runtime.
//! 3. Offers a fallback: `WEAVR_BACKEND=gl|vulkan`, `--backend`, `--xwayland`
//!    and `--safe-mode`, plus Settings › Advanced.
//! 4. Leaves a marker in `$XDG_STATE_HOME/weavr/` while running; if it is still
//!    there on the next start the previous run did not exit cleanly and the UI
//!    offers to restart in safe mode.
//!
//! Everything here is pure logic over strings/paths so it is unit-tested; the
//! side effects (env vars, marker file) are applied by `main`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// PCI vendor id of NVIDIA.
pub const NVIDIA_VENDOR: u32 = 0x10DE;

/// Default resize debounce on Wayland (ms). The swapchain is reconfigured only
/// once the window size has been stable this long.
pub const DEFAULT_DEBOUNCE_MS: u32 = 120;

/// Which wgpu backend to run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendChoice {
    /// Vulkan, unless safe mode says otherwise.
    #[default]
    Auto,
    Vulkan,
    /// OpenGL ES through EGL (wgpu's GL backend).
    Gl,
}

impl BackendChoice {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Self::Auto),
            "vulkan" | "vk" => Some(Self::Vulkan),
            "gl" | "opengl" | "gles" | "egl" => Some(Self::Gl),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic (Vulkan)",
            Self::Vulkan => "Vulkan",
            Self::Gl => "OpenGL (EGL)",
        }
    }
    /// Value for `WGPU_BACKEND`.
    pub fn wgpu_env(self) -> &'static str {
        match self {
            Self::Auto | Self::Vulkan => "vulkan",
            Self::Gl => "gl",
        }
    }
}

/// Settings › Advanced (persisted in settings.toml).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedSettings {
    pub backend: BackendChoice,
    /// Run through XWayland instead of native Wayland.
    pub xwayland: bool,
    /// Always start in safe mode.
    pub safe_mode: bool,
    /// Resize debounce on Wayland in ms (0 = reconfigure on every resize).
    pub resize_debounce_ms: u32,
    /// Set `__NV_DISABLE_EXPLICIT_SYNC=1` at start (NVIDIA only, if unset).
    pub nv_disable_explicit_sync: bool,
    /// Offer safe mode after an unclean exit.
    pub offer_safe_mode_after_crash: bool,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            backend: BackendChoice::Auto,
            xwayland: false,
            safe_mode: false,
            resize_debounce_ms: DEFAULT_DEBOUNCE_MS,
            nv_disable_explicit_sync: false,
            offer_safe_mode_after_crash: true,
        }
    }
}

/// Command-line / environment overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchFlags {
    pub backend: Option<BackendChoice>,
    pub safe_mode: bool,
    pub xwayland: bool,
    /// Unknown `--backend` value etc.
    pub errors: Vec<String>,
}

/// Parse `--safe-mode`, `--xwayland`, `--backend <b>` / `--backend=<b>` and
/// the `WEAVR_BACKEND`, `WEAVR_SAFE_MODE`, `WEAVR_XWAYLAND` variables. CLI
/// wins over the environment.
pub fn parse_flags(args: &[String], env: impl Fn(&str) -> Option<String>) -> LaunchFlags {
    let mut f = LaunchFlags::default();
    let truthy = |v: Option<String>| v.map(|v| matches!(v.trim(), "1" | "true" | "yes" | "on")).unwrap_or(false);
    if let Some(v) = env("WEAVR_BACKEND") {
        match BackendChoice::parse(&v) {
            Some(b) => f.backend = Some(b),
            None => f.errors.push(format!("WEAVR_BACKEND={v}: expected gl or vulkan")),
        }
    }
    f.safe_mode = truthy(env("WEAVR_SAFE_MODE"));
    f.xwayland = truthy(env("WEAVR_XWAYLAND"));
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        let val = if a == "--backend" {
            it.next().cloned()
        } else {
            a.strip_prefix("--backend=").map(str::to_string)
        };
        if a == "--backend" || a.starts_with("--backend=") {
            match val.as_deref().and_then(BackendChoice::parse) {
                Some(b) => f.backend = Some(b),
                None => f.errors.push(format!("--backend {}: expected gl or vulkan", val.unwrap_or_default())),
            }
        } else if a == "--safe-mode" {
            f.safe_mode = true;
        } else if a == "--xwayland" {
            f.xwayland = true;
        }
    }
    f
}

/// What we know about the session before a window exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Platform {
    /// A Wayland display is available (and would be used by winit).
    pub wayland: bool,
    /// An X11 display (XWayland) is available.
    pub x11: bool,
    /// Hyprland is the compositor.
    pub hyprland: bool,
    /// NVIDIA proprietary/open kernel module version, if loaded.
    pub nvidia_driver: Option<DriverVersion>,
}

impl Platform {
    pub fn detect() -> Self {
        Self::detect_with(|k| std::env::var(k).ok().filter(|v| !v.is_empty()), Path::new("/"))
    }
    /// `root` lets tests point at a fake `/sys` + `/proc`.
    pub fn detect_with(env: impl Fn(&str) -> Option<String>, root: &Path) -> Self {
        let nvidia_driver = std::fs::read_to_string(root.join("sys/module/nvidia/version"))
            .ok()
            .and_then(|s| DriverVersion::parse(s.trim()))
            .or_else(|| std::fs::read_to_string(root.join("proc/driver/nvidia/version")).ok().and_then(|s| DriverVersion::from_proc(&s)));
        Self {
            wayland: env("WAYLAND_DISPLAY").is_some(),
            x11: env("DISPLAY").is_some(),
            hyprland: env("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
            nvidia_driver,
        }
    }
}

/// `major.minor.patch` of an NVIDIA driver (patch may be 0 when absent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DriverVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl DriverVersion {
    /// "620.73.04" / "580.95" (the format NVIDIA uses everywhere).
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.trim().split('.');
        let major = parts.next()?.trim().parse().ok()?;
        let minor = parts.next()?.trim().parse().ok()?;
        let patch = match parts.next() {
            Some(p) => p.trim().parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch })
    }
    /// The first `NNN.NN(.NN)` token of `/proc/driver/nvidia/version`.
    pub fn from_proc(text: &str) -> Option<Self> {
        text.lines()
            .find(|l| l.contains("NVRM"))
            .unwrap_or(text)
            .split_whitespace()
            .filter(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.contains('.'))
            .find_map(Self::parse)
    }
    /// From wgpu's `AdapterInfo::driver_info` ("620.73.04" or "NVIDIA 620.73.04").
    pub fn from_adapter_info(driver_info: &str) -> Option<Self> {
        driver_info.split(|c: char| c.is_whitespace() || c == ',').find_map(Self::parse)
    }
}

impl std::fmt::Display for DriverVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{:02}", self.major, self.minor, self.patch)
    }
}

/// Driver bugs that matter to Weavr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownIssue {
    /// wp_color_management_surface_v1 leaked on swapchain destroy (620.x).
    ColorManagementSurfaceLeak,
    /// Segfault destroying the last swapchain of a multi-window app (620.x).
    MultiWindowSwapchainSegfault,
}

impl KnownIssue {
    pub fn describe(self) -> &'static str {
        match self {
            Self::ColorManagementSurfaceLeak => {
                "NVIDIA 620 leaks the Wayland colour-management surface when a Vulkan swapchain is recreated; Hyprland then closes the app (\"CM Surface already exists\")"
            }
            Self::MultiWindowSwapchainSegfault => "NVIDIA 620 can crash when the last of several Vulkan windows is closed",
        }
    }
}

/// Issues reported against this driver on Wayland. The whole 620 branch is
/// flagged: the reports are on 620.70.06 and 620.73.04, and 620.85.02's notes
/// ("minor bug fixes") don't say either was fixed.
pub fn known_issues(v: DriverVersion, wayland: bool) -> Vec<KnownIssue> {
    if !wayland || v.major != 620 {
        return Vec::new();
    }
    vec![KnownIssue::ColorManagementSurfaceLeak, KnownIssue::MultiWindowSwapchainSegfault]
}

/// The decided start-up configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub backend: BackendChoice,
    /// Drop `WAYLAND_DISPLAY` so winit uses X11 (XWayland).
    pub use_xwayland: bool,
    pub safe_mode: bool,
    /// Resize debounce for the window swapchain.
    pub debounce: Duration,
    /// Set `__NV_DISABLE_EXPLICIT_SYNC=1` (only when not already set).
    pub disable_explicit_sync: bool,
    /// The NVIDIA + Wayland guard is active.
    pub nvidia_wayland: bool,
    pub issues: Vec<KnownIssue>,
    /// Human-readable lines for the log and Settings › Advanced.
    pub notes: Vec<String>,
}

/// Decide backend / XWayland / debounce from the platform, flags and saved
/// settings. Precedence: CLI/env > settings > defaults.
pub fn plan(p: &Platform, flags: &LaunchFlags, adv: &AdvancedSettings) -> LaunchPlan {
    let mut notes = Vec::new();
    let safe_mode = flags.safe_mode || adv.safe_mode;
    let nvidia_wayland = p.wayland && p.nvidia_driver.is_some();
    let issues = p.nvidia_driver.map(|v| known_issues(v, p.wayland)).unwrap_or_default();

    let mut backend = flags.backend.unwrap_or(adv.backend);
    let mut use_xwayland = (flags.xwayland || adv.xwayland) && p.wayland && p.x11;
    if (flags.xwayland || adv.xwayland) && p.wayland && !p.x11 {
        notes.push("XWayland requested but DISPLAY is not set; staying on Wayland".into());
    }
    if safe_mode {
        // Safe mode leaves Wayland's Vulkan WSI entirely: XWayland when it is
        // there (the NVIDIA bugs above are Wayland-only), otherwise the GL
        // backend. An explicit backend choice is kept.
        if p.wayland && p.x11 {
            use_xwayland = true;
            notes.push("Safe mode: running through XWayland".into());
        } else if backend == BackendChoice::Auto {
            backend = BackendChoice::Gl;
            notes.push("Safe mode: OpenGL backend".into());
        }
    }
    let on_wayland = p.wayland && !use_xwayland;
    // Debouncing only makes sense on Wayland, where the app picks the buffer
    // size; on X11 a stale swapchain is reported suboptimal every frame.
    let mut ms = if on_wayland { adv.resize_debounce_ms.min(1000) } else { 0 };
    if on_wayland && (nvidia_wayland || safe_mode) && ms > 0 && ms < DEFAULT_DEBOUNCE_MS {
        ms = DEFAULT_DEBOUNCE_MS;
    }
    if let Some(v) = p.nvidia_driver {
        if on_wayland {
            notes.push(format!("NVIDIA {v} on Wayland: swapchain guard on (resize debounce {ms} ms)"));
        }
    }
    for i in &issues {
        if on_wayland && backend != BackendChoice::Gl {
            notes.push(format!("Known driver issue: {}", i.describe()));
        }
    }
    let disable_explicit_sync = adv.nv_disable_explicit_sync && p.nvidia_driver.is_some() && on_wayland;
    LaunchPlan {
        backend,
        use_xwayland,
        safe_mode,
        debounce: Duration::from_millis(ms as u64),
        disable_explicit_sync,
        nvidia_wayland: nvidia_wayland && on_wayland,
        issues,
        notes,
    }
}

/// After the adapter exists: is it NVIDIA, and what driver?
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterReport {
    pub name: String,
    pub backend: String,
    pub nvidia: bool,
    pub driver: Option<DriverVersion>,
    pub driver_info: String,
}

impl AdapterReport {
    pub fn new(name: &str, vendor: u32, backend: &str, driver: &str, driver_info: &str) -> Self {
        Self {
            name: name.to_string(),
            backend: backend.to_string(),
            nvidia: vendor == NVIDIA_VENDOR || driver.to_ascii_lowercase().contains("nvidia"),
            driver: DriverVersion::from_adapter_info(driver_info),
            driver_info: driver_info.to_string(),
        }
    }
}

/// Read only `[advanced]` from settings.toml (before the window exists; a
/// broken file just gives the defaults, `config::load` reports it later).
pub fn read_advanced(settings_toml: &Path) -> AdvancedSettings {
    #[derive(Deserialize, Default)]
    struct Peek {
        #[serde(default)]
        advanced: AdvancedSettings,
    }
    std::fs::read_to_string(settings_toml).ok().and_then(|s| toml::from_str::<Peek>(&s).ok()).map(|p| p.advanced).unwrap_or_default()
}

// --- crash marker -------------------------------------------------------------

/// `$XDG_STATE_HOME/weavr` (default `~/.local/state/weavr`).
pub fn state_dir() -> PathBuf {
    state_dir_with(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

pub fn state_dir_with(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(s) = env("XDG_STATE_HOME") {
        return PathBuf::from(s).join("weavr");
    }
    PathBuf::from(env("HOME").unwrap_or_else(|| "/tmp".into())).join(".local/state/weavr")
}

/// What the marker of an unclean previous run said.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreviousRun {
    pub pid: u32,
    pub backend: String,
    pub safe_mode: bool,
    pub started_unix: u64,
}

/// The "running" marker. Present while Weavr runs; removed on a clean exit.
#[derive(Debug, Clone)]
pub struct CrashMarker {
    path: PathBuf,
}

impl CrashMarker {
    pub fn new(dir: &Path) -> Self {
        Self { path: dir.join("running") }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// The previous run's marker if that run is gone (not a second instance
    /// that is still alive). `alive(pid)` is injectable for tests.
    pub fn previous_crash(&self, alive: impl Fn(u32) -> bool) -> Option<PreviousRun> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        let run = parse_marker(&text);
        if run.pid != 0 && alive(run.pid) {
            return None;
        }
        Some(run)
    }
    pub fn arm(&self, backend: &str, safe_mode: bool) -> std::io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        std::fs::write(&self.path, format!("pid={}\nbackend={backend}\nsafe_mode={safe_mode}\nstarted={now}\n", std::process::id()))
    }
    /// Clean exit: remove the marker (only our own).
    pub fn disarm(&self) {
        if let Ok(text) = std::fs::read_to_string(&self.path) {
            if parse_marker(&text).pid == std::process::id() {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

pub fn parse_marker(text: &str) -> PreviousRun {
    let mut r = PreviousRun::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "pid" => r.pid = v.trim().parse().unwrap_or(0),
            "backend" => r.backend = v.trim().to_string(),
            "safe_mode" => r.safe_mode = v.trim() == "true",
            "started" => r.started_unix = v.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    r
}

/// Is a process with this pid still running (and is it Weavr)?
pub fn pid_alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/comm")) {
        Ok(comm) => pid != std::process::id() && comm.trim().starts_with("weavr"),
        Err(_) => false,
    }
}

// --- what main() and the UI share ----------------------------------------------

/// Start-up facts the UI shows (Settings › Advanced, crash dialog).
#[derive(Debug, Clone, Default)]
pub struct LaunchInfo {
    pub plan: Option<LaunchPlan>,
    pub platform: Platform,
    pub previous_crash: Option<PreviousRun>,
    pub flag_errors: Vec<String>,
}

static LAUNCH: std::sync::OnceLock<LaunchInfo> = std::sync::OnceLock::new();

pub fn set_launch_info(info: LaunchInfo) {
    let _ = LAUNCH.set(info);
}

pub fn launch_info() -> LaunchInfo {
    LAUNCH.get().cloned().unwrap_or_default()
}

static RESTART: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Ask `main` to start Weavr again with these arguments after this instance
/// has shut down cleanly (so the control port and devices are free).
pub fn request_restart(args: Vec<String>) {
    if let Ok(mut r) = RESTART.lock() {
        *r = Some(args);
    }
}

pub fn take_restart() -> Option<Vec<String>> {
    RESTART.lock().ok().and_then(|mut r| r.take())
}

/// The current command line minus graphics flags, plus `extra`.
pub fn restart_args(current: &[String], extra: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = current.iter().skip(1);
    while let Some(a) = it.next() {
        if a == "--backend" {
            it.next();
            continue;
        }
        if a == "--safe-mode" || a == "--xwayland" || a.starts_with("--backend=") {
            continue;
        }
        out.push(a.clone());
    }
    out.extend(extra.iter().map(|s| s.to_string()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| m.get(k).cloned()
    }
    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("weavr").chain(a.iter().copied()).map(String::from).collect()
    }
    fn nv(s: &str) -> Option<DriverVersion> {
        DriverVersion::parse(s)
    }
    fn wayland_nvidia() -> Platform {
        Platform { wayland: true, x11: true, hyprland: true, nvidia_driver: nv("620.73.04") }
    }

    #[test]
    fn driver_versions_parse() {
        assert_eq!(nv("620.73.04"), Some(DriverVersion { major: 620, minor: 73, patch: 4 }));
        assert_eq!(nv("580.95"), Some(DriverVersion { major: 580, minor: 95, patch: 0 }));
        assert_eq!(nv("abc"), None);
        assert_eq!(nv("1.2.3.4"), None);
        assert_eq!(nv("620.85.02").unwrap().to_string(), "620.85.02");
        let proc_text = "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  620.73.04  Release Build  (dvs-builder@U22)  Tue Nov 11\nGCC version:  gcc version 15.2.1";
        assert_eq!(DriverVersion::from_proc(proc_text), nv("620.73.04"));
        assert_eq!(DriverVersion::from_adapter_info("620.85.02"), nv("620.85.02"));
        assert_eq!(DriverVersion::from_adapter_info("NVIDIA 620.70.06"), nv("620.70.06"));
        assert_eq!(DriverVersion::from_adapter_info("Mesa 25.2.4"), nv("25.2.4"));
        assert!(nv("620.85.02") > nv("620.73.04"));
    }

    #[test]
    fn platform_detection_reads_sysfs_and_env() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sys/module/nvidia")).unwrap();
        std::fs::write(dir.path().join("sys/module/nvidia/version"), "620.73.04\n").unwrap();
        let p = Platform::detect_with(env(&[("WAYLAND_DISPLAY", "wayland-1"), ("HYPRLAND_INSTANCE_SIGNATURE", "x")]), dir.path());
        assert!(p.wayland && p.hyprland && !p.x11);
        assert_eq!(p.nvidia_driver, nv("620.73.04"));
        // /proc fallback
        let dir2 = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir2.path().join("proc/driver/nvidia")).unwrap();
        std::fs::write(dir2.path().join("proc/driver/nvidia/version"), "NVRM version: NVIDIA UNIX x86_64 Kernel Module  620.85.02  Release Build\n").unwrap();
        assert_eq!(Platform::detect_with(env(&[]), dir2.path()).nvidia_driver, nv("620.85.02"));
        // no NVIDIA
        let empty = tempfile::tempdir().unwrap();
        let p = Platform::detect_with(env(&[("DISPLAY", ":0")]), empty.path());
        assert!(p.x11 && !p.wayland && p.nvidia_driver.is_none());
    }

    #[test]
    fn known_issues_only_620_on_wayland() {
        assert_eq!(known_issues(nv("620.73.04").unwrap(), true).len(), 2);
        assert_eq!(known_issues(nv("620.85.02").unwrap(), true).len(), 2);
        assert!(known_issues(nv("620.73.04").unwrap(), false).is_empty());
        assert!(known_issues(nv("580.95.05").unwrap(), true).is_empty());
    }

    #[test]
    fn flags_cli_beats_env() {
        let f = parse_flags(&args(&["--backend", "gl"]), env(&[("WEAVR_BACKEND", "vulkan")]));
        assert_eq!(f.backend, Some(BackendChoice::Gl));
        let f = parse_flags(&args(&["--backend=vulkan", "--safe-mode", "--xwayland"]), env(&[]));
        assert_eq!(f.backend, Some(BackendChoice::Vulkan));
        assert!(f.safe_mode && f.xwayland);
        let f = parse_flags(&args(&[]), env(&[("WEAVR_BACKEND", "opengl"), ("WEAVR_SAFE_MODE", "1")]));
        assert_eq!(f.backend, Some(BackendChoice::Gl));
        assert!(f.safe_mode);
        let f = parse_flags(&args(&["--backend", "metal"]), env(&[]));
        assert_eq!(f.backend, None);
        assert_eq!(f.errors.len(), 1);
    }

    #[test]
    fn plan_nvidia_wayland_debounces_and_keeps_vulkan() {
        let p = plan(&wayland_nvidia(), &LaunchFlags::default(), &AdvancedSettings::default());
        assert_eq!(p.backend, BackendChoice::Auto);
        assert_eq!(p.backend.wgpu_env(), "vulkan");
        assert!(!p.use_xwayland);
        assert!(p.nvidia_wayland);
        assert_eq!(p.debounce, Duration::from_millis(DEFAULT_DEBOUNCE_MS as u64));
        assert_eq!(p.issues.len(), 2);
        assert!(!p.disable_explicit_sync);
        // a tiny user debounce is raised to the minimum on NVIDIA
        let adv = AdvancedSettings { resize_debounce_ms: 20, ..Default::default() };
        assert_eq!(plan(&wayland_nvidia(), &LaunchFlags::default(), &adv).debounce, Duration::from_millis(120));
        // 0 = off is respected
        let adv = AdvancedSettings { resize_debounce_ms: 0, ..Default::default() };
        assert_eq!(plan(&wayland_nvidia(), &LaunchFlags::default(), &adv).debounce, Duration::ZERO);
    }

    #[test]
    fn plan_safe_mode_prefers_xwayland_then_gl() {
        let flags = LaunchFlags { safe_mode: true, ..Default::default() };
        let p = plan(&wayland_nvidia(), &flags, &AdvancedSettings::default());
        assert!(p.use_xwayland && p.safe_mode);
        assert_eq!(p.debounce, Duration::ZERO, "no debounce on X11");
        assert!(!p.nvidia_wayland);
        let mut plat = wayland_nvidia();
        plat.x11 = false;
        let p = plan(&plat, &flags, &AdvancedSettings::default());
        assert!(!p.use_xwayland);
        assert_eq!(p.backend, BackendChoice::Gl);
        // an explicit backend survives safe mode
        let flags = LaunchFlags { safe_mode: true, backend: Some(BackendChoice::Vulkan), ..Default::default() };
        assert_eq!(plan(&plat, &flags, &AdvancedSettings::default()).backend, BackendChoice::Vulkan);
    }

    #[test]
    fn plan_x11_and_amd_have_no_debounce_or_issues() {
        let x11 = Platform { x11: true, ..Default::default() };
        let p = plan(&x11, &LaunchFlags::default(), &AdvancedSettings::default());
        assert_eq!(p.debounce, Duration::ZERO);
        assert!(p.issues.is_empty() && !p.nvidia_wayland);
        let amd = Platform { wayland: true, ..Default::default() };
        let p = plan(&amd, &LaunchFlags::default(), &AdvancedSettings::default());
        assert_eq!(p.debounce, Duration::from_millis(120));
        assert!(!p.nvidia_wayland);
    }

    #[test]
    fn explicit_sync_switch_only_applies_to_nvidia_wayland() {
        let adv = AdvancedSettings { nv_disable_explicit_sync: true, ..Default::default() };
        assert!(plan(&wayland_nvidia(), &LaunchFlags::default(), &adv).disable_explicit_sync);
        let amd = Platform { wayland: true, ..Default::default() };
        assert!(!plan(&amd, &LaunchFlags::default(), &adv).disable_explicit_sync);
    }

    #[test]
    fn adapter_report_detects_nvidia() {
        let r = AdapterReport::new("NVIDIA GeForce RTX 3060", 0x10DE, "Vulkan", "NVIDIA", "620.73.04");
        assert!(r.nvidia);
        assert_eq!(r.driver, nv("620.73.04"));
        let r = AdapterReport::new("llvmpipe", 0x10005, "Vulkan", "llvmpipe", "Mesa 25.0.7");
        assert!(!r.nvidia);
    }

    #[test]
    fn crash_marker_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let m = CrashMarker::new(dir.path());
        assert_eq!(m.previous_crash(|_| false), None);
        m.arm("vulkan", false).unwrap();
        // our own pid is "alive" -> a live second instance is not a crash
        assert_eq!(m.previous_crash(|_| true), None);
        let prev = m.previous_crash(|_| false).unwrap();
        assert_eq!(prev.pid, std::process::id());
        assert_eq!(prev.backend, "vulkan");
        assert!(!prev.safe_mode);
        m.disarm();
        assert!(!m.path().exists());
        // a stale marker from another pid is not removed by disarm
        std::fs::write(m.path(), "pid=1\nbackend=gl\nsafe_mode=true\n").unwrap();
        m.disarm();
        assert!(m.path().exists());
        let prev = m.previous_crash(|_| false).unwrap();
        assert!(prev.safe_mode);
    }

    #[test]
    fn read_advanced_ignores_other_sections() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        assert_eq!(read_advanced(&p), AdvancedSettings::default());
        std::fs::write(&p, "[video]\nfps = 60\n[advanced]\nsafe_mode = true\nresize_debounce_ms = 200\n").unwrap();
        let a = read_advanced(&p);
        assert!(a.safe_mode);
        assert_eq!(a.resize_debounce_ms, 200);
        std::fs::write(&p, "not toml [").unwrap();
        assert_eq!(read_advanced(&p), AdvancedSettings::default());
    }

    #[test]
    fn restart_args_replace_graphics_flags() {
        let cur = args(&["--backend", "vulkan", "--xwayland", "--port", "1"]);
        assert_eq!(restart_args(&cur, &["--safe-mode"]), vec!["--port", "1", "--safe-mode"]);
        let cur = args(&["--backend=gl", "--safe-mode"]);
        assert!(restart_args(&cur, &[]).is_empty());
        request_restart(vec!["--safe-mode".into()]);
        assert_eq!(take_restart(), Some(vec!["--safe-mode".to_string()]));
        assert_eq!(take_restart(), None);
    }

    #[test]
    fn state_dir_follows_xdg() {
        assert_eq!(state_dir_with(env(&[("XDG_STATE_HOME", "/s")])), PathBuf::from("/s/weavr"));
        assert_eq!(state_dir_with(env(&[("HOME", "/home/p")])), PathBuf::from("/home/p/.local/state/weavr"));
    }

    #[test]
    fn advanced_settings_default_from_empty_toml() {
        let a: AdvancedSettings = toml::from_str("").unwrap();
        assert_eq!(a, AdvancedSettings::default());
        let a: AdvancedSettings = toml::from_str("backend = \"gl\"\nxwayland = true").unwrap();
        assert_eq!(a.backend, BackendChoice::Gl);
        assert!(a.xwayland);
        assert_eq!(a.resize_debounce_ms, DEFAULT_DEBOUNCE_MS);
    }
}
