//! Weavr entry point: logging, the GPU/compositor guard (backend choice, safe
//! mode, crash marker), GStreamer, a tokio runtime for the portal and control
//! API, then the eframe window on the wgpu renderer (Vulkan by default).

use anyhow::Context;
use tracing_subscriber::EnvFilter;
use weavr::gpu_guard::{self, CrashMarker, LaunchInfo, Platform};

fn main() -> anyhow::Result<()> {
    // `weavr --action <name>` talks to the running instance and exits.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = weavr::control::cli::run_from_args(&args) {
        std::process::exit(code);
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")))
        .init();

    // --- GPU guard: decide backend / XWayland / resize debounce ------------
    let flags = gpu_guard::parse_flags(&args, |k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    for e in &flags.errors {
        tracing::warn!("{e}");
    }
    let paths = weavr::config::ConfigPaths::new(weavr::config::ConfigPaths::default_dir());
    let advanced = gpu_guard::read_advanced(&paths.settings());
    let platform = Platform::detect();
    let plan = gpu_guard::plan(&platform, &flags, &advanced);
    // The environment as the user gave it, restored for a restart.
    let original_env: Vec<(&str, Option<std::ffi::OsString>)> =
        ["WGPU_BACKEND", "WGPU_POWER_PREF", "WAYLAND_DISPLAY", "__NV_DISABLE_EXPLICIT_SYNC"].into_iter().map(|k| (k, std::env::var_os(k))).collect();
    // An explicit WGPU_BACKEND from the user still wins over everything.
    if std::env::var_os("WGPU_BACKEND").is_none() {
        std::env::set_var("WGPU_BACKEND", plan.backend.wgpu_env());
    }
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        std::env::set_var("WGPU_POWER_PREF", "high");
    }
    if plan.use_xwayland {
        // winit picks X11 when there is no Wayland display.
        std::env::remove_var("WAYLAND_DISPLAY");
    }
    if plan.disable_explicit_sync && std::env::var_os("__NV_DISABLE_EXPLICIT_SYNC").is_none() {
        std::env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
    }
    // WEAVR_RESIZE_DEBOUNCE_MS overrides the plan (testing, or X11 users who
    // want it anyway).
    let debounce = std::env::var("WEAVR_RESIZE_DEBOUNCE_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|ms| std::time::Duration::from_millis(ms.min(1000)))
        .unwrap_or(plan.debounce);
    eframe::egui_wgpu::resize_gate::set_resize_debounce(debounce);
    tracing::info!(
        "graphics: backend={} xwayland={} safe_mode={} resize_debounce={}ms nvidia={:?} wayland={} hyprland={}",
        std::env::var("WGPU_BACKEND").unwrap_or_default(),
        plan.use_xwayland,
        plan.safe_mode,
        debounce.as_millis(),
        platform.nvidia_driver.map(|v| v.to_string()),
        platform.wayland,
        platform.hyprland
    );
    for n in &plan.notes {
        tracing::warn!("{n}");
    }

    // --- crash marker: offer safe mode after an unclean exit --------------
    let marker = CrashMarker::new(&gpu_guard::state_dir());
    let previous_crash = marker.previous_crash(gpu_guard::pid_alive);
    if let Some(p) = &previous_crash {
        tracing::warn!("the previous Weavr run (pid {}, backend {}) did not exit cleanly", p.pid, p.backend);
    }
    if let Err(e) = marker.arm(&std::env::var("WGPU_BACKEND").unwrap_or_default(), plan.safe_mode) {
        tracing::warn!("could not write {}: {e}", marker.path().display());
    }
    gpu_guard::set_launch_info(LaunchInfo { plan: Some(plan), platform, previous_crash, flag_errors: flags.errors });

    gstreamer::init().context("initializing GStreamer")?;
    tracing::info!("GStreamer {}", gstreamer::version_string());

    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().thread_name("weavr-rt").build().context("starting tokio runtime")?;
    let handle = runtime.handle().clone();

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Weavr")
            .with_app_id("weavr")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/brand/icons/weavr-256.png")).unwrap_or_default())
            .with_inner_size([1600.0, 940.0])
            .with_min_inner_size([1100.0, 680.0]),
        // One window, one swapchain, one present mode (AutoVsync) and format
        // for the whole session: Weavr never changes them at runtime, since
        // each change would recreate the swapchain.
        ..Default::default()
    };
    let result = eframe::run_native(
        "Weavr",
        options,
        Box::new(move |cc| {
            let app = weavr::ui::WeavrApp::new(cc, handle).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            Ok(Box::new(app))
        }),
    );
    drop(runtime);
    // Reaching here means eframe returned normally: not a crash.
    marker.disarm();
    if let Some(next) = gpu_guard::take_restart() {
        // "Restart in safe mode" / a graphics setting changed: replace this
        // process with a fresh one.
        use std::os::unix::process::CommandExt;
        let exe = std::env::current_exe().unwrap_or_else(|_| "weavr".into());
        tracing::info!("restarting: {} {}", exe.display(), next.join(" "));
        let mut cmd = std::process::Command::new(exe);
        cmd.args(&next);
        for (k, v) in &original_env {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            };
        }
        let err = cmd.exec();
        tracing::error!("restart failed: {err}");
    }
    result.map_err(|e| anyhow::anyhow!("{e}"))
}
