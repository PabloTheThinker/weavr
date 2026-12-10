//! eframe/egui front-end, laid out like Meld Studio: top bar (status, Clip,
//! Record, Go Live), layers + scenes (left), canvases + mixer (centre),
//! outputs + the contextual inspector (right).

mod browser;
mod effects;
mod graphics;
mod inspector;
mod layers;
mod mixer;
mod preview;
mod scenes;
mod settings;
mod studio;
pub mod theme;
mod topbar;
mod transitions;
mod welcome;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::capture::devices::{self, DeviceInfo};
use crate::capture::SourceEvent;
use crate::config::{self, Autosaver, ConfigPaths, Settings};
use crate::control::{self, AudioState, Pending, Request, Response, StateSnapshot};
use crate::engine::Engine;
use crate::model::layout::Handle;
use crate::model::{Canvas, LayerId, Project, SceneId, SourceId, SourceKind};
use crate::output::Health;
use crate::secrets;
use crate::stats::CpuSampler;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Video,
    Output,
    Destinations,
    Recording,
    Control,
    Audio,
    Hotkeys,
    VirtualCamera,
    Transitions,
    Graphics,
}

#[derive(Debug, Clone)]
struct DragState {
    canvas: Canvas,
    layer: LayerId,
    handle: Handle,
    start_rect: crate::model::Rect,
    start_pointer: (f32, f32),
    start_rotation: f32,
    start_radii: [f32; 4],
    /// Alt-dragging a corner edits that corner's radius.
    radius_mode: bool,
    /// Other selected layers moved along with a body drag (id, start rect).
    others: Vec<(LayerId, crate::model::Rect)>,
}

pub struct WeavrApp {
    pub project: Project,
    pub settings: Settings,
    paths: ConfigPaths,
    autosave: Autosaver,
    engine: Engine,
    rt: tokio::runtime::Handle,
    dirty: bool,
    selected_layer: Option<LayerId>,
    edit_canvas: Canvas,
    rename_scene: Option<(SceneId, String)>,
    rename_layer: Option<(LayerId, String)>,
    drag: Option<DragState>,
    show_settings: bool,
    settings_tab: SettingsTab,
    key_inputs: HashMap<Uuid, String>,
    key_status: HashMap<Uuid, String>,
    toasts: Vec<(String, Instant)>,
    control_rx: Option<mpsc::Receiver<Pending>>,
    cpu: CpuSampler,
    health: Health,
    last_stats: Instant,
    cameras: Vec<DeviceInfo>,
    mics: Vec<DeviceInfo>,
    monitors: Vec<DeviceInfo>,
    file_tx: mpsc::Sender<(SourceId, PathBuf)>,
    file_rx: mpsc::Receiver<(SourceId, PathBuf)>,
    mixer_detail: Option<SourceId>,
    /// Studio mode: edit a staged scene, then send it live with Transition.
    studio: bool,
    staged_scene: Option<SceneId>,
    /// Undo/redo over the project.
    history: crate::model::history::History<Project>,
    /// Set by undo/redo so the restore is not recorded as a new edit.
    history_skip: bool,
    /// Extra selected layers (Ctrl/Shift-click); `selected_layer` is the primary.
    multi_selected: Vec<LayerId>,
    /// Copied layers (Ctrl+C), pasted with Ctrl+V into the edited scene.
    layer_clipboard: Vec<crate::model::Layer>,
    /// Name typed for a new effect preset.
    preset_name: String,
    /// File-picker requests for stinger videos and LUTs (token -> target).
    visual_picks: HashMap<Uuid, transitions::VisualPick>,
    /// Which canvas' transition the transition card edits.
    transition_canvas: Canvas,
    /// Parsed-.cube check per LUT path for the effects card (size or error).
    lut_status: HashMap<String, Result<usize, String>>,
    browser_ui: browser::BrowserUi,
    /// The welcome card over an empty scene was closed (this session).
    welcome_hidden: bool,
    /// Weavr mark for the top bar and welcome card.
    logo: Option<egui::TextureHandle>,
    /// GPU / driver of this session (Settings › Graphics, crash dialog).
    gpu_report: crate::gpu_guard::AdapterReport,
    /// The previous run did not exit cleanly: offer safe mode.
    crash_prompt: bool,
    /// The transition popover under Scenes is open.
    transition_popover: bool,
    /// A combo box inside that popover was open last frame.
    transition_combo_open: bool,
    /// Canvas zoom from the canvas toolbar (None = fit to the window).
    canvas_zoom: Option<f32>,
}

/// Mixer height: 120..=360 px and never more than 40 % of the window.
fn clamp_mixer_height(h: f32, available: f32) -> f32 {
    let h = if h.is_finite() { h } else { crate::config::DEFAULT_MIXER_HEIGHT };
    let max = (available * 0.4).clamp(120.0, 360.0);
    h.clamp(120.0, max)
}

/// Height of the Layers/Scenes splitter grab area.
const SPLIT_HANDLE: f32 = 10.0;
/// Each list keeps at least its header and ~3 rows.
const MIN_LIST: f32 = 140.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct LeftSplit {
    layers: f32,
    scenes: f32,
    /// The clamped fraction of the column given to Scenes.
    fraction: f32,
}

/// Divide the left column between Layers and Scenes.
fn left_split(height: f32, scenes_fraction: f32) -> LeftSplit {
    let usable = (height - SPLIT_HANDLE).max(0.0);
    let f = if scenes_fraction.is_finite() { scenes_fraction } else { crate::config::DEFAULT_SCENES_FRACTION };
    let mut scenes = usable * f.clamp(0.1, 0.9);
    if usable >= 2.0 * MIN_LIST {
        scenes = scenes.clamp(MIN_LIST, usable - MIN_LIST);
    } else {
        scenes = usable * 0.5;
    }
    let fraction = if usable > 0.0 { scenes / usable } else { 0.5 };
    LeftSplit { layers: usable - scenes, scenes, fraction }
}

/// Most toasts on screen at once; older ones are dropped first.
pub const MAX_TOASTS: usize = 3;

/// Add a toast: an identical message already showing is refreshed instead
/// of stacked, and at most `MAX_TOASTS` are kept.
pub fn push_toast(toasts: &mut Vec<(String, Instant)>, msg: String, now: Instant) {
    toasts.retain(|(m, _)| *m != msg);
    toasts.push((msg, now));
    while toasts.len() > MAX_TOASTS {
        toasts.remove(0);
    }
}

fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(include_bytes!("../../assets/weavr-mark.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("weavr-mark", ci, egui::TextureOptions::LINEAR))
}

impl WeavrApp {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: tokio::runtime::Handle) -> anyhow::Result<Self> {
        theme::apply(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx);
        let logo = load_logo(&cc.egui_ctx);
        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Weavr needs the wgpu (Vulkan) renderer"))?;
        let info = render_state.adapter.get_info();
        tracing::info!("GPU: {} ({:?}, driver {} {})", info.name, info.backend, info.driver, info.driver_info);
        let gpu_report = crate::gpu_guard::AdapterReport::new(&info.name, info.vendor, &format!("{:?}", info.backend), &info.driver, &info.driver_info);
        let launch = crate::gpu_guard::launch_info();
        if gpu_report.nvidia && launch.platform.wayland && launch.plan.as_ref().is_some_and(|p| !p.use_xwayland) && format!("{:?}", info.backend) == "Vulkan" {
            tracing::warn!(
                "NVIDIA {} on Wayland/Vulkan: swapchain guard active (resize debounce {} ms). If Weavr closes with a protocol error, run `weavr --safe-mode`.",
                gpu_report.driver.map(|v| v.to_string()).unwrap_or_else(|| info.driver_info.clone()),
                eframe::egui_wgpu::resize_gate::resize_debounce().as_millis()
            );
        }
        crate::engine::install_gpu_error_handler(&render_state.device);

        let paths = ConfigPaths::new(ConfigPaths::default_dir());
        let (project, settings) = config::load(&paths);
        let engine = Engine::new(render_state, cc.egui_ctx.clone(), rt.clone(), &project, &settings);

        let control_rx = if settings.control.enabled {
            let (tx, rx) = mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            control::spawn_server(&rt, settings.control.port, tx, move || ctx.request_repaint());
            Some(rx)
        } else {
            None
        };
        let (file_tx, file_rx) = mpsc::channel();
        let crash_prompt = launch.previous_crash.is_some() && settings.advanced.offer_safe_mode_after_crash;
        Ok(Self {
            gpu_report,
            crash_prompt,
            transition_popover: false,
            transition_combo_open: false,
            canvas_zoom: None,
            selected_layer: None,
            edit_canvas: Canvas::Landscape,
            rename_scene: None,
            rename_layer: None,
            drag: None,
            show_settings: false,
            settings_tab: SettingsTab::Video,
            key_inputs: HashMap::new(),
            key_status: HashMap::new(),
            toasts: Vec::new(),
            control_rx,
            cpu: CpuSampler::default(),
            health: Health::default(),
            last_stats: Instant::now() - Duration::from_secs(5),
            cameras: devices::list_cameras(),
            mics: Vec::new(),
            monitors: Vec::new(),
            file_tx,
            file_rx,
            mixer_detail: None,
            studio: false,
            staged_scene: None,
            history: crate::model::history::History::new(studio::normalized(&project), 100),
            history_skip: false,
            multi_selected: Vec::new(),
            layer_clipboard: Vec::new(),
            preset_name: String::new(),
            visual_picks: HashMap::new(),
            transition_canvas: Canvas::Landscape,
            lut_status: HashMap::new(),
            browser_ui: Default::default(),
            welcome_hidden: false,
            logo,
            project,
            settings,
            paths,
            autosave: Autosaver::new(Duration::from_millis(800)),
            engine,
            rt,
            dirty: false,
        })
    }

    /// Call after any edit to project or settings.
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        tracing::info!("{m}");
        push_toast(&mut self.toasts, m, Instant::now());
    }

    fn short_side(&self) -> u32 {
        self.settings.video.short_side
    }

    // ---- actions shared by UI and control API -------------------------------

    pub fn switch_scene(&mut self, id: SceneId) {
        if self.project.active_scene == Some(id) || self.project.scene(id).is_none() {
            return;
        }
        let from = self.project.active_scene;
        if self.studio && self.staged_scene.is_none() {
            self.staged_scene = from;
            self.engine.set_staged(from);
        }
        self.project.active_scene = Some(id);
        self.selected_layer = None;
        self.drag = None;
        self.engine.begin_transition(from, id, &self.project);
        self.touch();
    }

    pub fn toggle_record(&mut self) {
        if self.engine.outputs.is_recording() {
            self.engine.outputs.stop_recording();
            self.toast("Recording stopped, finalizing file…");
        } else {
            match self.engine.outputs.start_recording(&self.settings) {
                Ok(p) => self.toast(format!("Recording to {}", p.display())),
                Err(e) => self.toast(format!("Could not start recording: {e:#}")),
            }
        }
    }

    pub fn start_destination(&mut self, id: Uuid) -> Result<(), String> {
        let Some(dest) = self.settings.destinations.iter().find(|d| d.id == id).cloned() else {
            return Err("unknown destination".into());
        };
        let key = match secrets::get_stream_key(id) {
            Ok(Some(k)) => k,
            Ok(None) => return Err(format!("{}: no stream key saved (Settings → Destinations)", dest.name)),
            Err(e) => return Err(format!("{}: {e:#}", dest.name)),
        };
        self.engine.outputs.start_stream(&dest, &key, &self.settings).map_err(|e| format!("{e:#}"))
    }

    pub fn go_live(&mut self) {
        let ids: Vec<Uuid> = self.settings.destinations.iter().filter(|d| d.enabled).map(|d| d.id).collect();
        if ids.is_empty() {
            self.show_settings = true;
            self.settings_tab = SettingsTab::Destinations;
            self.toast("Add a destination first");
            return;
        }
        for id in ids {
            if let Err(e) = self.start_destination(id) {
                self.toast(e);
            }
        }
    }

    pub fn end_stream(&mut self) {
        self.engine.outputs.stop_all_streams();
        self.toast("Stream ended");
    }

    fn find_source(&self, key: &str) -> Option<SourceId> {
        if let Ok(id) = Uuid::parse_str(key) {
            return self.project.source(id).map(|s| s.id);
        }
        self.project.sources.iter().find(|s| s.name.eq_ignore_ascii_case(key)).map(|s| s.id)
    }

    fn find_destination(&self, key: &str) -> Option<Uuid> {
        if let Ok(id) = Uuid::parse_str(key) {
            return Some(id);
        }
        self.settings.destinations.iter().find(|d| d.name.eq_ignore_ascii_case(key)).map(|d| d.id)
    }

    pub fn state_snapshot(&self) -> StateSnapshot {
        StateSnapshot {
            scenes: self.project.scenes.iter().map(|s| s.name.clone()).collect(),
            active_scene: self.project.active().map(|s| s.name.clone()),
            recording: self.engine.outputs.is_recording(),
            streaming: self
                .settings
                .destinations
                .iter()
                .filter(|d| self.engine.outputs.is_streaming(d.id))
                .map(|d| d.name.clone())
                .collect(),
            audio: self
                .project
                .audio
                .channels
                .iter()
                .filter_map(|c| {
                    let name = self.project.source(c.source)?.name.clone();
                    Some(AudioState {
                        source: name,
                        muted: self.project.audio.effective_muted(c.source, self.project.active_scene),
                        gain_db: self.project.audio.effective_gain_db(c.source, self.project.active_scene),
                    })
                })
                .collect(),
            studio_mode: self.studio,
            staged_scene: if self.studio { self.staged_scene.and_then(|id| self.project.scene(id)).map(|s| s.name.clone()) } else { None },
            replay: self.engine.outputs.replay_active(),
            virtual_camera: self.engine.outputs.virtual_camera().is_some(),
        }
    }

    fn handle_request(&mut self, req: Request) -> Response {
        let res: Result<(), String> = match req {
            Request::GetState => Ok(()),
            Request::SwitchScene { scene } => {
                let id = Uuid::parse_str(&scene).ok().filter(|id| self.project.scene(*id).is_some()).or_else(|| self.project.find_scene_by_name(&scene).map(|s| s.id));
                match id {
                    Some(id) => {
                        self.switch_scene(id);
                        Ok(())
                    }
                    None => Err(format!("no scene named '{scene}'")),
                }
            }
            Request::StartRecording => {
                if !self.engine.outputs.is_recording() {
                    self.toggle_record();
                }
                if self.engine.outputs.is_recording() { Ok(()) } else { Err("recording did not start".into()) }
            }
            Request::StopRecording => {
                if self.engine.outputs.is_recording() {
                    self.toggle_record();
                }
                Ok(())
            }
            Request::ToggleRecording => {
                self.toggle_record();
                Ok(())
            }
            Request::StartStream { destination: None } => {
                self.go_live();
                if self.engine.outputs.any_streaming() { Ok(()) } else { Err("no destination started".into()) }
            }
            Request::StartStream { destination: Some(d) } => match self.find_destination(&d) {
                Some(id) => self.start_destination(id),
                None => Err(format!("no destination '{d}'")),
            },
            Request::StopStream { destination: None } => {
                self.end_stream();
                Ok(())
            }
            Request::StopStream { destination: Some(d) } => match self.find_destination(&d) {
                Some(id) => {
                    self.engine.outputs.stop_stream(id);
                    Ok(())
                }
                None => Err(format!("no destination '{d}'")),
            },
            Request::SetMute { source, muted } => match self.find_source(&source) {
                Some(id) => {
                    self.project.audio.set_muted(id, self.project.active_scene, muted);
                    self.touch();
                    Ok(())
                }
                None => Err(format!("no source '{source}'")),
            },
            Request::ToggleMute { source } => match self.find_source(&source) {
                Some(id) => {
                    self.project.audio.toggle_muted(id, self.project.active_scene);
                    self.touch();
                    Ok(())
                }
                None => Err(format!("no source '{source}'")),
            },
            other => self.handle_visual_request(other),
        };
        match res {
            Ok(()) => Response::ok(self.state_snapshot()),
            Err(e) => {
                let mut r = Response::err(e);
                r.state = Some(self.state_snapshot());
                r
            }
        }
    }

    /// Ask the portal for a file (works on Hyprland without GTK).
    fn pick_file(&self, source: SourceId, title: &'static str) {
        let tx = self.file_tx.clone();
        self.rt.spawn(async move {
            use ashpd::desktop::file_chooser::SelectedFiles;
            match SelectedFiles::open_file().title(title).modal(true).multiple(false).send().await.and_then(|r| r.response()) {
                Ok(files) => {
                    if let Some(uri) = files.uris().first() {
                        if let Ok((path, _)) = gstreamer::glib::filename_from_uri(uri.as_str()) {
                            let _ = tx.send((source, path));
                        }
                    }
                }
                Err(e) => tracing::warn!("file chooser: {e}"),
            }
        });
    }

    fn pump_background(&mut self) {
        // Control API.
        let mut pending = Vec::new();
        if let Some(rx) = &self.control_rx {
            while let Ok(p) = rx.try_recv() {
                pending.push(p);
            }
        }
        for p in pending {
            let r = self.handle_request(p.request);
            let _ = p.reply.send(r);
        }
        // Capture events (portal restore tokens).
        while let Ok(ev) = self.engine.sources.events.try_recv() {
            match ev {
                SourceEvent::RestoreToken { source, token } => {
                    if let Some(s) = self.project.source_mut(source) {
                        if let SourceKind::Screen { restore_token, .. } = &mut s.kind {
                            *restore_token = Some(token);
                            self.touch();
                        }
                    }
                }
            }
        }
        // File picker results.
        while let Ok((id, path)) = self.file_rx.try_recv() {
            if self.take_visual_pick(id, &path) {
                continue;
            }
            if let Some(s) = self.project.source_mut(id) {
                let p = path.to_string_lossy().to_string();
                match &mut s.kind {
                    SourceKind::Image { path } | SourceKind::MediaFile { path, .. } => *path = p,
                    SourceKind::Text { font, .. } => *font = p,
                    SourceKind::Browser(b) => b.url = p,
                    _ => {}
                }
                self.touch();
            }
        }
        // Output events.
        for n in self.engine.outputs.poll() {
            self.toast(n);
        }
        // Stats twice a second.
        if self.last_stats.elapsed() >= Duration::from_millis(500) {
            self.cpu.sample();
            self.health = self.engine.outputs.health();
            // GPU readback stalls count as dropped frames too.
            self.health.frames_dropped += self.engine.video_stats.readback_drops.load(std::sync::atomic::Ordering::Relaxed);
            self.last_stats = Instant::now();
        }
    }

    fn flush_edits(&mut self) {
        if self.dirty {
            self.dirty = false;
            self.engine.publish(&self.project, &self.settings);
            self.autosave.mark_dirty(Instant::now());
        }
        if self.autosave.due(Instant::now()) {
            if let Err(e) = config::save(&self.paths, &self.project, &self.settings) {
                self.toast(format!("Autosave failed: {e:#}"));
            }
        }
    }

    /// Layers (top) and Scenes (bottom) with a draggable splitter between
    /// them. The split is a fraction of the column, clamped so both lists
    /// always keep their header and a few rows.
    fn left_column_ui(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        let split = left_split(full.height(), self.settings.ui.scenes_fraction);
        let layers_rect = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), full.top() + split.layers));
        let handle_rect = egui::Rect::from_min_max(egui::pos2(full.left(), layers_rect.bottom()), egui::pos2(full.right(), layers_rect.bottom() + SPLIT_HANDLE));
        let scenes_rect = egui::Rect::from_min_max(egui::pos2(full.left(), handle_rect.bottom()), full.max);

        ui.scope_builder(egui::UiBuilder::new().max_rect(layers_rect), |ui| {
            ui.set_clip_rect(layers_rect.intersect(ui.clip_rect()));
            self.layers_ui(ui);
        });
        let resp = ui.interact(handle_rect, egui::Id::unique("left-split"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
        let line_y = handle_rect.center().y;
        let col = if resp.hovered() || resp.dragged() { theme::ACCENT } else { theme::BORDER };
        ui.painter().hline(full.x_range(), line_y, egui::Stroke::new(1.0, col));
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let frac = ((full.bottom() - pos.y) / full.height()).clamp(0.0, 1.0);
                self.settings.ui.scenes_fraction = left_split(full.height(), frac).fraction;
                self.touch();
            }
        }
        if resp.double_clicked() {
            self.settings.ui.scenes_fraction = crate::config::DEFAULT_SCENES_FRACTION;
            self.touch();
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(scenes_rect), |ui| {
            ui.set_clip_rect(scenes_rect.intersect(ui.clip_rect()));
            self.scenes_ui(ui);
        });
        ui.allocate_rect(full, egui::Sense::hover());
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|(_, t)| t.elapsed() < Duration::from_secs(5));
        if self.toasts.is_empty() {
            return;
        }
        // Bottom-centre of the canvas area, above the mixer; newest at the bottom.
        egui::Area::new(egui::Id::unique("weavr-toasts"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -200.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                for (m, t) in &self.toasts {
                    let age = t.elapsed().as_secs_f32();
                    let alpha = ((5.0 - age) / 0.4).clamp(0.0, 1.0);
                    ui.set_opacity(alpha);
                    egui::Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(egui::Stroke::new(1.0, theme::CONTROL_BORDER))
                        .corner_radius(theme::radius::POPOVER)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: egui::Color32::from_black_alpha(115) })
                        .show(ui, |ui| {
                            ui.set_max_width(460.0);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(theme::icon::INFO).color(theme::TEXT_DIM));
                                ui.label(egui::RichText::new(m).color(theme::TEXT));
                            });
                        });
                    ui.add_space(theme::sp::S);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

impl eframe::App for WeavrApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pump_background();

        theme::track_focus_mode(&ctx);
        egui::Panel::top("topbar")
            .exact_size(theme::size::TOOLBAR)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(ui, |ui| self.topbar_ui(ui));
        let side = egui::Frame::new().fill(theme::PANEL).inner_margin(theme::panel_margin());
        egui::Panel::left("left")
            .resizable(true)
            .default_size(232.0)
            .size_range(200.0..=380.0)
            .frame(side)
            .show(ui, |ui| self.left_column_ui(ui));
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(296.0)
            .size_range(272.0..=480.0)
            .frame(side)
            .show(ui, |ui| self.inspector_ui(ui));
        // The mixer's height is ours (settings.ui.mixer_height) rather than
        // egui's remembered panel size, which could latch onto the tiny size
        // of the very first frame; a grab strip on its top edge resizes it.
        let mixer_h = clamp_mixer_height(self.settings.ui.mixer_height, ui.available_rect_before_wrap().height());
        egui::Panel::bottom("mixer")
            .exact_size(mixer_h)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(theme::panel_margin()))
            .show(ui, |ui| {
                let top = ui.max_rect().top() - 8.0;
                let grab = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left() - 8.0, top - 3.0), egui::pos2(ui.max_rect().right() + 8.0, top + 4.0));
                let r = ui.interact(grab, egui::Id::unique("mixer-grab"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
                if r.hovered() || r.dragged() {
                    ui.painter().hline(grab.x_range(), top, egui::Stroke::new(2.0, theme::ACCENT));
                }
                if r.dragged() {
                    self.settings.ui.mixer_height = clamp_mixer_height(mixer_h - r.drag_delta().y, f32::INFINITY);
                    self.touch();
                }
                if r.double_clicked() {
                    self.settings.ui.mixer_height = crate::config::DEFAULT_MIXER_HEIGHT;
                    self.touch();
                }
                self.mixer_ui(ui)
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ui, |ui| self.preview_ui(ui));
        self.handle_dropped_files(&ctx);
        self.drop_hint_ui(&ctx);

        if self.show_settings {
            self.settings_window(&ctx);
        }
        self.browser_interact_ui(&ctx);
        self.crash_dialog_ui(&ctx);
        self.toasts_ui(&ctx);

        // Keyboard: Ctrl+1..9 switches scenes, Delete removes the selected layer.
        let (num, del) = ctx.input(|i| {
            let mut n = None;
            if i.modifiers.ctrl {
                for (k, idx) in [
                    (egui::Key::Num1, 0),
                    (egui::Key::Num2, 1),
                    (egui::Key::Num3, 2),
                    (egui::Key::Num4, 3),
                    (egui::Key::Num5, 4),
                    (egui::Key::Num6, 5),
                    (egui::Key::Num7, 6),
                    (egui::Key::Num8, 7),
                    (egui::Key::Num9, 8),
                ] {
                    if i.key_pressed(k) {
                        n = Some(idx);
                    }
                }
            }
            (n, i.key_pressed(egui::Key::Delete))
        });
        // While the user types into a browser page, keys belong to the page.
        let (num, del) = if self.browser_ui.captures_keyboard() { (None, false) } else { (num, del) };
        if let Some(i) = num {
            if let Some(id) = self.project.scenes.get(i).map(|s| s.id) {
                self.select_scene(id);
            }
        }
        if del && !ctx.egui_wants_keyboard_input() {
            self.delete_selection();
        }
        self.visual_shortcuts(&ctx);
        self.track_history(&ctx);
        self.flush_edits();
    }

    fn on_exit(&mut self) {
        if let Err(e) = config::save(&self.paths, &self.project, &self.settings) {
            tracing::error!("save on exit failed: {e:#}");
        }
        self.engine.shutdown();
    }
}

/// Refresh helper used by layer properties.
fn refresh_audio_devices(app: &mut WeavrApp) {
    app.mics = devices::list_audio_sources(false);
    app.monitors = devices::list_audio_sources(true);
}

pub fn fmt_duration(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

#[cfg(test)]
mod left_split_tests {
    use super::*;

    #[test]
    fn split_keeps_both_lists_visible() {
        let s = left_split(800.0, 0.4);
        assert!((s.layers + s.scenes + SPLIT_HANDLE - 800.0).abs() < 0.01);
        assert!((s.scenes - 790.0 * 0.4).abs() < 0.01);
        // dragged almost all the way down: scenes keep their minimum
        let s = left_split(800.0, 0.0);
        assert_eq!(s.scenes, MIN_LIST);
        let s = left_split(800.0, 1.0);
        assert_eq!(s.layers, MIN_LIST);
        // tiny window: half and half
        let s = left_split(200.0, 0.9);
        assert!((s.layers - s.scenes).abs() < 0.01);
        assert!(left_split(800.0, f32::NAN).scenes > MIN_LIST);
    }

    #[test]
    fn mixer_height_is_clamped() {
        assert_eq!(clamp_mixer_height(176.0, 900.0), 176.0);
        assert_eq!(clamp_mixer_height(20.0, 900.0), 120.0);
        assert_eq!(clamp_mixer_height(900.0, 900.0), 360.0);
        assert_eq!(clamp_mixer_height(300.0, 500.0), 200.0);
        assert_eq!(clamp_mixer_height(f32::NAN, 900.0), crate::config::DEFAULT_MIXER_HEIGHT);
    }
}
