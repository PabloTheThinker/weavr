//! Top bar: brand, stream health, Settings, Record, Go Live.

use egui::{RichText, Vec2};

use super::theme::{self, icon};
use super::{fmt_duration, SettingsTab, WeavrApp};
use crate::hotkeys::{Action, Combo};

/// egui temp-data key: true while the hotkey editor captures a combo.
pub(super) const HOTKEY_CAPTURE: &str = "weavr-hotkey-capture";

impl WeavrApp {
    pub(super) fn topbar_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(note) = self.engine.outputs.autostart(&self.settings) {
            self.toast(note);
        }
        let portal_id = egui::Id::unique("weavr-portal-started");
        if !ui.ctx().data(|d| d.get_temp::<bool>(portal_id).unwrap_or(false)) {
            ui.ctx().data_mut(|d| d.insert_temp(portal_id, true));
            self.register_global_hotkeys(ui.ctx());
        }
        self.process_hotkeys(ui.ctx());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::sp::S;
            // --- Brand + where you are -------------------------------------
            if let Some(tex) = &self.logo {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::new(18.0, 18.0)));
            }
            ui.label(RichText::new("Weavr").font(theme::font::headline()).color(theme::TEXT));
            ui.label(RichText::new(icon::CARET_RIGHT).size(theme::font::ICON_SMALL).color(theme::TEXT_FAINT));
            if let Some(s) = self.project.active() {
                ui.add(egui::Label::new(RichText::new(&s.name).color(theme::TEXT_DIM)).truncate());
            }
            ui.add_space(theme::sp::M);
            // --- Edit / Studio ----------------------------------------------
            let mut studio = self.studio;
            let segs = [
                theme::Segment::new(false, "Edit").glyph(icon::STACK).tip("Edit the live scene directly"),
                theme::Segment::new(true, "Studio").glyph(icon::SQUARE_SPLIT_HORIZONTAL).tip("Edit a preview scene, then send it live with a transition"),
            ];
            if theme::segmented(ui, "edit-studio", &mut studio, &segs, None).changed() {
                self.set_studio_mode(studio);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::sp::S;
                if theme::icon_button(ui, icon::GEAR_SIX, self.show_settings).on_hover_text("Settings").clicked() {
                    self.show_settings = !self.show_settings;
                }
                // --- Go Live (primary) / End stream ------------------------
                let live = self.engine.outputs.any_streaming();
                let h = theme::size::TOOLBAR_BUTTON;
                let btn = if live {
                    let t = self.health.live_since.map(|t| fmt_duration(t.elapsed())).unwrap_or_default();
                    theme::primary_button(ui, icon::STOP, &format!("End stream  {t}"), h, theme::LIVE_FILL)
                } else {
                    theme::primary_button(ui, icon::BROADCAST, "Go Live", h, theme::ACCENT)
                };
                let n_dest = self.settings.destinations.len();
                let tip = if live {
                    "End the stream on every destination".to_string()
                } else if n_dest == 0 {
                    "Add a stream destination first (Outputs › Add one)".to_string()
                } else {
                    format!("Go live on {} destination{}", n_dest, if n_dest == 1 { "" } else { "s" })
                };
                if btn.on_hover_text(theme::with_shortcut(&tip, self.hotkey_for("go_live").as_deref())).clicked() {
                    if live {
                        self.end_stream()
                    } else if n_dest == 0 {
                        self.show_settings = true;
                        self.settings_tab = SettingsTab::Destinations;
                    } else {
                        self.go_live()
                    }
                }
                // --- Record: neutral, with a red dot ----------------------------
                let rec = self.engine.outputs.is_recording();
                let rec_text = match self.health.recording_since {
                    Some(t) if rec => fmt_duration(t.elapsed()),
                    _ => "Record".to_string(),
                };
                let r = theme::button(ui, "\u{25CF}", &rec_text, h);
                if rec {
                    ui.painter().rect_stroke(r.rect, theme::radius::CONTROL, egui::Stroke::new(1.0, theme::REC), egui::StrokeKind::Inside);
                }
                if r.on_hover_text(theme::with_shortcut(if rec { "Stop recording" } else { "Start recording" }, self.hotkey_for("toggle_recording").as_deref()))
                    .clicked()
                {
                    self.toggle_record();
                }
                self.replay_ui(ui);
                ui.add_space(theme::sp::XS);
                self.health_ui(ui);
            });
        });
    }

    /// The first key combo bound to a named action, for tooltips.
    pub(super) fn hotkey_for(&self, action: &str) -> Option<String> {
        self.settings.hotkeys.bindings.iter().find(|b| b.action == action).map(|b| b.keys.clone())
    }

    /// Compact one-line status: encoder, fps, drops (value in primary text,
    /// label in secondary), plus LIVE / reconnecting when they apply.
    /// Details on hover; the least important readouts drop out first on
    /// narrow windows.
    fn health_ui(&mut self, ui: &mut egui::Ui) {
        let h = &self.health;
        let fps = self.settings.video.fps;
        let detail = format!(
            "CPU {:.0}% (Weavr {:.0}%)\nDropped frames {} ({:.1}%)\nEncoder {}",
            self.cpu.system,
            self.cpu.process,
            h.frames_dropped,
            h.drop_percent(),
            h.encoder_label.unwrap_or("idle")
        );
        let avail = ui.available_width();
        let drop_col = if h.drop_percent() > 1.0 { theme::WARN } else { theme::TEXT };
        let mut items: Vec<(String, &str, egui::Color32)> = vec![(format!("{}", h.frames_dropped), "dropped", drop_col)];
        if avail > 170.0 {
            items.insert(0, (format!("{fps}"), "fps", theme::TEXT));
        }
        if avail > 300.0 {
            items.insert(0, (format!("{:.0}%", self.cpu.system), "CPU", theme::TEXT));
        }
        if avail > 420.0 {
            items.insert(0, (h.encoder_label.unwrap_or("Idle").to_string(), "", theme::TEXT));
        }
        let mut job = egui::text::LayoutJob::default();
        for (i, (v, label, col)) in items.iter().enumerate() {
            if i > 0 {
                job.append("    ", 0.0, egui::TextFormat::simple(theme::font::caption(), theme::TEXT_DIM));
            }
            job.append(v, 0.0, egui::TextFormat::simple(theme::font::caption(), *col));
            if !label.is_empty() {
                job.append(&format!(" {label}"), 0.0, egui::TextFormat::simple(theme::font::caption(), theme::TEXT_DIM));
            }
        }
        ui.add(egui::Label::new(job).selectable(false)).on_hover_text(detail);
        if h.reconnecting > 0 {
            ui.add_space(theme::sp::XS);
            theme::chip(ui, &format!("{} Reconnecting {}", icon::ARROWS_CLOCKWISE, h.reconnecting), theme::WARN);
        }
        if let Some(since) = h.live_since {
            let low = h.stream_kbps < 0.5 * self.settings.encoder.video_bitrate_kbps as f64 && since.elapsed().as_secs() > 5;
            ui.add_space(theme::sp::XS);
            live_badge(ui, h.stream_kbps, low).on_hover_text(if low { "Bitrate is under half the target" } else { "Streaming" });
        } else if h.recording_since.is_some() {
            ui.label(RichText::new(format!("{:.0} kb/s", h.record_kbps)).font(theme::font::caption()).color(theme::TEXT_DIM));
        }
    }

    /// Replay buffer: the Clip button (it starts the buffer when it's off;
    /// right-click to stop it).
    fn replay_ui(&mut self, ui: &mut egui::Ui) {
        let active = self.engine.outputs.replay_active();
        let want = self.settings.replay.seconds as u64;
        let held = self.engine.outputs.replay_buffered().iter().map(|(_, d)| d.as_secs()).min().unwrap_or(0);
        let text = if active { format!("Clip {}s", held.min(want)) } else { "Clip".to_string() };
        let tip = if active {
            theme::with_shortcut(
                &format!("Save the last {want} s to the recording folder (right-click to turn the buffer off)"),
                self.hotkey_for("save_clip").as_deref(),
            )
        } else {
            "Start the replay buffer: keeps the last seconds in memory so you can save a clip".to_string()
        };
        let r = theme::button(ui, icon::SCISSORS, &text, theme::size::TOOLBAR_BUTTON).on_hover_text(tip);
        if r.clicked() {
            if active {
                self.save_clip();
            } else {
                self.start_replay();
            }
        }
        if active {
            // a blue dot shows the buffer is running
            ui.painter().circle_filled(r.rect.right_top() + Vec2::new(-6.0, 6.0), 2.5, theme::ACCENT_TEXT);
            r.context_menu(|ui| {
                if ui.button(format!("{}  Turn the replay buffer off", icon::STOP)).clicked() {
                    self.engine.outputs.stop_replay();
                    self.toast("Replay buffer off");
                    ui.close();
                }
            });
        }
    }

    pub(super) fn start_replay(&mut self) -> bool {
        match self.engine.outputs.start_replay(&self.settings) {
            Ok(()) => {
                self.toast(format!("Replay buffer on ({} s)", self.settings.replay.seconds));
                true
            }
            Err(e) => {
                self.toast(format!("Could not start the replay buffer: {e:#}"));
                false
            }
        }
    }

    pub(super) fn save_clip(&mut self) -> bool {
        match self.engine.outputs.save_clip(&self.settings) {
            Ok(_) => true,
            Err(e) => {
                self.toast(format!("Could not save a clip: {e:#}"));
                false
            }
        }
    }

    /// Control API requests added in v1.1 (replay, clips, chapters, named
    /// actions). Returns Err(message) on failure.
    pub(super) fn handle_extra_request(&mut self, req: crate::control::Request) -> Result<(), String> {
        use crate::control::Request;
        match req {
            Request::StartReplay => {
                if self.engine.outputs.replay_active() || self.start_replay() {
                    Ok(())
                } else {
                    Err("replay buffer did not start".into())
                }
            }
            Request::StopReplay => {
                self.engine.outputs.stop_replay();
                Ok(())
            }
            Request::ToggleReplay => {
                if self.engine.outputs.replay_active() {
                    self.engine.outputs.stop_replay();
                    Ok(())
                } else if self.start_replay() {
                    Ok(())
                } else {
                    Err("replay buffer did not start".into())
                }
            }
            Request::SaveClip => self.engine.outputs.save_clip(&self.settings).map(|_| ()).map_err(|e| format!("{e:#}")),
            Request::AddChapter { title } => self.add_chapter(title.as_deref()),
            Request::Action { name } => match Action::parse(&name) {
                Some(a) => self.run_action(a),
                None => Err(format!("unknown action '{name}' (weavr --list-actions)")),
            },
            _ => Err("not supported".into()),
        }
    }

    pub(super) fn add_chapter(&mut self, title: Option<&str>) -> Result<(), String> {
        match self.engine.outputs.add_chapter(title) {
            Ok(t) => {
                self.toast(format!("Chapter: {t}"));
                Ok(())
            }
            Err(e) => Err(format!("{e:#}")),
        }
    }

    pub(super) fn toggle_virtual_camera(&mut self) -> Result<(), String> {
        if self.engine.outputs.virtual_camera().is_some() {
            self.engine.outputs.stop_virtual_camera();
            self.toast("Virtual camera off");
            return Ok(());
        }
        match self.engine.outputs.start_virtual_camera(&self.settings) {
            Ok(dev) => {
                self.toast(format!("Virtual camera on ({})", dev.display()));
                Ok(())
            }
            Err(e) => {
                let msg = format!("Virtual camera: {e:#}");
                self.toast(msg.clone());
                Err(msg)
            }
        }
    }

    /// Run a named action (hotkeys, portal, `weavr --action`, control API).
    pub(super) fn run_action(&mut self, a: Action) -> Result<(), String> {
        tracing::debug!("action {}", a.name());
        match a {
            Action::ToggleRecording => {
                self.toggle_record();
                Ok(())
            }
            Action::StartRecording => {
                if !self.engine.outputs.is_recording() {
                    self.toggle_record();
                }
                if self.engine.outputs.is_recording() {
                    Ok(())
                } else {
                    Err("recording did not start".into())
                }
            }
            Action::StopRecording => {
                if self.engine.outputs.is_recording() {
                    self.toggle_record();
                }
                Ok(())
            }
            Action::GoLive => {
                self.go_live();
                if self.engine.outputs.any_streaming() {
                    Ok(())
                } else {
                    Err("no destination started".into())
                }
            }
            Action::EndStream => {
                self.end_stream();
                Ok(())
            }
            Action::ToggleReplay => self.handle_extra_request(crate::control::Request::ToggleReplay),
            Action::SaveClip => {
                if self.save_clip() {
                    Ok(())
                } else {
                    Err("no clip saved".into())
                }
            }
            Action::AddChapter => self.add_chapter(None).inspect_err(|e| self.toast(e.clone())),
            Action::ToggleVirtualCamera => self.toggle_virtual_camera(),
            Action::Scene(n) => match self.project.scenes.get(n.wrapping_sub(1)).map(|s| s.id) {
                Some(id) => {
                    self.switch_scene(id);
                    Ok(())
                }
                None => Err(format!("there is no scene {n}")),
            },
            Action::ToggleMute(src) => {
                let id = uuid::Uuid::parse_str(&src)
                    .ok()
                    .filter(|id| self.project.source(*id).is_some())
                    .or_else(|| self.project.sources.iter().find(|s| s.name.eq_ignore_ascii_case(&src)).map(|s| s.id));
                match id {
                    Some(id) => {
                        self.project.audio.toggle_muted(id, self.project.active_scene);
                        self.touch();
                        Ok(())
                    }
                    None => Err(format!("no source '{src}'")),
                }
            }
        }
    }

    /// Hand the bindings to the GlobalShortcuts portal (not on Hyprland,
    /// where compositor binds + `weavr --action` are used instead).
    pub(super) fn register_global_hotkeys(&mut self, ctx: &egui::Context) {
        if self.settings.hotkeys.global && !crate::hotkeys::is_hyprland() && !self.settings.hotkeys.bindings.is_empty() {
            let ctx = ctx.clone();
            crate::hotkeys::spawn_portal(&self.rt, self.settings.hotkeys.bindings.clone(), move || ctx.request_repaint());
        }
    }

    /// In-window shortcuts and portal activations.
    fn process_hotkeys(&mut self, ctx: &egui::Context) {
        let mut fire: Vec<String> = crate::hotkeys::take_portal_actions();
        // Not while typing, and not while the editor captures a new combo.
        let capturing = ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(HOTKEY_CAPTURE)).unwrap_or(false));
        // Keys typed into a browser page (Interact) belong to the page.
        if !ctx.egui_wants_keyboard_input() && !capturing && !self.browser_ui.captures_keyboard() {
            for b in &self.settings.hotkeys.bindings {
                if let Some(c) = Combo::parse(&b.keys) {
                    if ctx.input_mut(|i| i.consume_shortcut(&c.egui_shortcut())) {
                        fire.push(b.action.clone());
                    }
                }
            }
        }
        for name in fire {
            if let Some(a) = Action::parse(&name) {
                if let Err(e) = self.run_action(a) {
                    self.toast(e);
                }
            }
        }
    }
}

/// LIVE badge: the only uppercase label in the UI (micro, white on red),
/// followed by the stream bitrate. Amber when the bitrate is low.
fn live_badge(ui: &mut egui::Ui, kbps: f64, low: bool) -> egui::Response {
    let rate = format!("{kbps:.0} kb/s");
    let g = ui.painter().layout_no_wrap(rate, theme::font::caption(), theme::TEXT_DIM);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0 + 6.0 + g.size().x, 16.0), egui::Sense::hover());
    let p = ui.painter();
    let tag = egui::Rect::from_min_size(rect.left_top(), Vec2::new(36.0, 16.0));
    p.rect_filled(tag, theme::radius::SMALL, if low { theme::WARN } else { theme::LIVE_FILL });
    p.text(tag.center(), egui::Align2::CENTER_CENTER, "LIVE", theme::font::micro(), egui::Color32::WHITE);
    p.galley(egui::pos2(tag.right() + 6.0, rect.center().y - g.size().y * 0.5), g, theme::TEXT_DIM);
    resp
}
