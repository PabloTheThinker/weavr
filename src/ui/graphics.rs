//! Settings › Advanced › Graphics, and the "didn't close cleanly" dialog that
//! offers safe mode (see `crate::gpu_guard`).

use egui::RichText;

use super::theme::{self, icon};
use super::WeavrApp;
use crate::gpu_guard::{self, BackendChoice};

impl WeavrApp {
    /// Settings › Graphics.
    pub(super) fn graphics_tab(&mut self, ui: &mut egui::Ui) {
        let launch = gpu_guard::launch_info();
        let plan = launch.plan.clone();
        ui.label(RichText::new("How Weavr draws its window. Changes apply after a restart.").color(theme::TEXT_DIM));
        ui.add_space(theme::sp::S);

        theme::heading(ui, "This session");
        ui.add_space(theme::sp::XS);
        egui::Grid::new("gfx-now").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            let a = &self.gpu_report;
            ui.label(RichText::new("GPU").color(theme::TEXT_DIM));
            ui.label(&a.name);
            ui.end_row();
            ui.label(RichText::new("Backend").color(theme::TEXT_DIM));
            ui.label(&a.backend);
            ui.end_row();
            ui.label(RichText::new("Driver").color(theme::TEXT_DIM));
            ui.label(if a.driver_info.is_empty() { "unknown".to_string() } else { a.driver_info.clone() });
            ui.end_row();
            ui.label(RichText::new("Display").color(theme::TEXT_DIM));
            let disp = match &plan {
                Some(p) if p.use_xwayland => "XWayland".to_string(),
                _ if launch.platform.wayland => {
                    if launch.platform.hyprland {
                        "Wayland (Hyprland)".to_string()
                    } else {
                        "Wayland".to_string()
                    }
                }
                _ => "X11".to_string(),
            };
            ui.label(disp);
            ui.end_row();
            if let Some(p) = &plan {
                ui.label(RichText::new("Resize").color(theme::TEXT_DIM));
                let d = eframe::egui_wgpu::resize_gate::resize_debounce();
                let _ = p;
                ui.label(if d.is_zero() {
                    "Swapchain follows every resize".to_string()
                } else {
                    format!("Swapchain rebuilt {} ms after a resize settles", d.as_millis())
                });
                ui.end_row();
                ui.label(RichText::new("Swapchain builds").color(theme::TEXT_DIM));
                ui.label(format!(
                    "{} (resizes skipped: {})",
                    eframe::egui_wgpu::resize_gate::reconfigure_count(),
                    eframe::egui_wgpu::resize_gate::skipped_resize_count()
                ));
                ui.end_row();
                if p.safe_mode {
                    ui.label(RichText::new("Mode").color(theme::TEXT_DIM));
                    ui.label(RichText::new(format!("{}  Safe mode", icon::LIFEBUOY)).color(theme::WARN));
                    ui.end_row();
                }
            }
        });
        if let Some(p) = &plan {
            if p.nvidia_wayland && !p.issues.is_empty() {
                ui.add_space(theme::sp::S);
                theme::card().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(icon::WARNING).color(theme::WARN));
                        ui.label(
                            RichText::new(
                                "This NVIDIA driver has a known Wayland bug that can close Vulkan apps when their swapchain is rebuilt. \
                                 Weavr rebuilds it as rarely as possible. If Weavr still closes on resize, choose Safe mode or OpenGL below.",
                            )
                            .color(theme::TEXT),
                        );
                    });
                });
            }
        }
        ui.add_space(theme::sp::M);

        theme::heading(ui, "Next start");
        ui.add_space(theme::sp::XS);
        let adv = &mut self.settings.advanced;
        egui::Grid::new("gfx-next").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label("Renderer");
            ui.horizontal(|ui| {
                for b in [BackendChoice::Auto, BackendChoice::Vulkan, BackendChoice::Gl] {
                    let label = match b {
                        BackendChoice::Auto => "Automatic",
                        BackendChoice::Vulkan => "Vulkan",
                        BackendChoice::Gl => "OpenGL",
                    };
                    ui.selectable_value(&mut adv.backend, b, label).on_hover_text(b.label());
                }
            });
            ui.end_row();
            ui.label("Use XWayland");
            theme::toggle_switch(ui, &mut adv.xwayland).on_hover_text("Run as an X11 window. Avoids Wayland driver bugs; may look soft with fractional scaling.");
            ui.end_row();
            ui.label("Always start in safe mode");
            theme::toggle_switch(ui, &mut adv.safe_mode).on_hover_text("XWayland when available, otherwise OpenGL");
            ui.end_row();
            ui.label("Resize debounce");
            ui.add(egui::Slider::new(&mut adv.resize_debounce_ms, 0..=500).suffix(" ms")).on_hover_text("Wayland only. 0 rebuilds the swapchain on every resize.");
            ui.end_row();
            ui.label("Disable NVIDIA explicit sync");
            theme::toggle_switch(ui, &mut adv.nv_disable_explicit_sync)
                .on_hover_text("Sets __NV_DISABLE_EXPLICIT_SYNC=1 on NVIDIA + Wayland (a workaround for \"surface already exists\" protocol errors). Only if you see those errors.");
            ui.end_row();
            ui.label("Offer safe mode after a crash");
            theme::toggle_switch(ui, &mut adv.offer_safe_mode_after_crash);
            ui.end_row();
        });
        ui.add_space(theme::sp::S);
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Restart Weavr now", icon::ARROW_CLOCKWISE)).clicked() {
                self.restart(&[]);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ui.button(format!("{}  Restart in safe mode", icon::LIFEBUOY)).clicked() {
                self.restart(&["--safe-mode"]);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.add_space(theme::sp::S);
        ui.label(
            RichText::new("Command line: weavr --safe-mode · weavr --backend gl · WEAVR_BACKEND=gl weavr").size(theme::font::CAPTION).color(theme::TEXT_FAINT),
        );
    }

    /// Save, then ask `main` to start again with `extra` args once this
    /// instance has shut down.
    fn restart(&mut self, extra: &[&str]) {
        if let Err(e) = crate::config::save(&self.paths, &self.project, &self.settings) {
            self.toast(format!("Could not save before restarting: {e:#}"));
            return;
        }
        let args: Vec<String> = std::env::args().collect();
        gpu_guard::request_restart(gpu_guard::restart_args(&args, extra));
    }

    /// After an unclean exit: offer safe mode once.
    pub(super) fn crash_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.crash_prompt {
            return;
        }
        let launch = gpu_guard::launch_info();
        let in_safe = launch.plan.as_ref().is_some_and(|p| p.safe_mode);
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("crash-dim"))).rect_filled(screen, 0, egui::Color32::from_black_alpha(120));
        egui::Window::new(RichText::new("Weavr didn't close properly").font(theme::font::title3()))
            .id(egui::Id::unique("weavr-crash-dialog"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .fixed_size(egui::vec2(440.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let gpu_hint = if self.gpu_report.nvidia && launch.platform.wayland {
                    " On NVIDIA with Wayland this is often a driver bug when the window is resized."
                } else {
                    ""
                };
                ui.label(RichText::new(format!("The last session ended unexpectedly.{gpu_hint}")).color(theme::TEXT));
                if in_safe {
                    ui.label(RichText::new("You're in safe mode now. If it keeps happening, try Settings › Graphics › OpenGL.").color(theme::TEXT_DIM));
                } else {
                    ui.label(
                        RichText::new("Safe mode runs Weavr through XWayland (or OpenGL), which avoids the Wayland driver paths that usually cause this.")
                            .color(theme::TEXT_DIM),
                    );
                }
                ui.add_space(theme::sp::S);
                ui.horizontal(|ui| {
                    if !in_safe && theme::primary_button(ui, icon::LIFEBUOY, "Restart in safe mode", theme::size::TOOLBAR_BUTTON, theme::ACCENT).clicked() {
                        self.crash_prompt = false;
                        self.restart(&["--safe-mode"]);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.add_sized([120.0, 32.0], egui::Button::new("Continue")).clicked() {
                        self.crash_prompt = false;
                    }
                });
                if !in_safe {
                    let mut always = self.settings.advanced.safe_mode;
                    if ui.checkbox(&mut always, "Always start in safe mode").changed() {
                        self.settings.advanced.safe_mode = always;
                        self.touch();
                    }
                }
            });
    }
}
