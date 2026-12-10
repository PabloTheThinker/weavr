//! Browser source UI: the settings editor (URL/file/widget, size, fps, CSS,
//! transparency, audio, show/hide behaviour, reload) and the Interact
//! window that forwards mouse and keyboard to the page.

use std::collections::HashMap;

use egui::{DragValue, RichText};

use super::{theme, WeavrApp};
use crate::browser::input::{self, BrowserInput};
use crate::browser::settings::{DEFAULT_CSS, MAX_FPS, MAX_SIZE, MIN_FPS, MIN_SIZE};
use crate::browser::{location, widgets, BrowserBackend, BrowserSettings};
use crate::model::SourceId;

const SIZE_PRESETS: [(u32, u32, &str); 5] =
    [(1920, 1080, "1920×1080"), (1280, 720, "1280×720"), (1080, 1920, "1080×1920 (portrait)"), (800, 600, "800×600"), (400, 700, "400×700 (chat)")];

/// UI-only state for browser sources.
#[derive(Default)]
pub struct BrowserUi {
    /// Source whose Interact window is open.
    pub interact: Option<SourceId>,
    tex: Option<(SourceId, egui::TextureHandle)>,
    last_seq: u64,
    /// Keyboard goes to the page (the user clicked into it).
    pub focused: bool,
    last_pointer: Option<(f64, f64)>,
    held: Vec<i32>,
    /// URL being typed, committed on Enter / focus loss so each keystroke
    /// does not reload the page.
    url_edit: HashMap<SourceId, String>,
    /// Pending page size, applied with a button (it recreates the page).
    size_edit: HashMap<SourceId, (u32, u32)>,
    /// Widget parameter values being typed.
    widget_edit: HashMap<SourceId, Vec<(String, String)>>,
}

impl BrowserUi {
    /// True while key presses belong to the page, so global shortcuts
    /// (Delete, Ctrl+1…9) must not fire.
    pub fn captures_keyboard(&self) -> bool {
        self.interact.is_some() && self.focused
    }
}

impl WeavrApp {
    /// Settings editor. Edits `b` in place (the caller commits the changed
    /// source); actions such as reload act on the running page directly.
    pub(super) fn browser_editor_ui(&mut self, ui: &mut egui::Ui, source_id: SourceId, b: &mut BrowserSettings, pick: &mut Option<&'static str>) {
        let handle = self.engine.sources.browser(source_id);

        // --- Page -----------------------------------------------------------
        let committed = b.url.clone();
        let mut buf = self.browser_ui.url_edit.get(&source_id).cloned().unwrap_or_else(|| committed.clone());
        ui.label(RichText::new("URL or local file").size(theme::font::CAPTION).color(theme::TEXT_DIM));
        let r = ui.add(
            egui::TextEdit::singleline(&mut buf)
                .desired_width(f32::INFINITY)
                .hint_text("https://streamelements.com/overlay/…  or  ~/overlays/chat.html"),
        );
        if r.changed() {
            self.browser_ui.url_edit.insert(source_id, buf.clone());
        }
        if r.lost_focus() {
            if let Some(v) = self.browser_ui.url_edit.remove(&source_id) {
                b.url = v.trim().to_string();
            }
        }
        if buf.trim() != committed && !r.has_focus() && self.browser_ui.url_edit.contains_key(&source_id) {
            ui.label(RichText::new("Press Enter to load").size(theme::font::CAPTION).color(theme::WARN));
        }
        ui.horizontal(|ui| {
            if ui.button("Local file…").on_hover_text("Choose an .html file").clicked() {
                *pick = Some("Choose an HTML file");
            }
            ui.menu_button("Built-in widget ▾", |ui| {
                ui.set_min_width(200.0);
                for w in widgets::all() {
                    if ui.button(w.label).clicked() {
                        b.url = widgets::default_url(w);
                        b.width = w.size.0;
                        b.height = w.size.1;
                        self.browser_ui.url_edit.remove(&source_id);
                        self.browser_ui.widget_edit.remove(&source_id);
                        ui.close();
                    }
                }
            });
            if ui.button("⟳ Reload").on_hover_text("Reload the page (also restarts a page that is shut down)").clicked() {
                if let Some(h) = &handle {
                    h.reload();
                }
            }
            if ui.button("🖱 Interact").on_hover_text("Click and type into the page").clicked() {
                self.browser_ui.interact = Some(source_id);
                self.browser_ui.focused = false;
            }
        });

        // Built-in widget parameters (committed when a field is left).
        if let Some((w, parsed)) = widgets::parse_widget_url(&b.url) {
            theme::heading(ui, w.label);
            let mut values = self.browser_ui.widget_edit.get(&source_id).cloned().unwrap_or(parsed);
            let (mut edited, mut commit) = (false, false);
            egui::Grid::new(("widget-params", source_id)).num_columns(2).spacing([6.0, 4.0]).show(ui, |ui| {
                for (p, (_, v)) in w.params.iter().zip(values.iter_mut()) {
                    ui.label(p.label);
                    let r = ui.add(egui::TextEdit::singleline(v).desired_width(170.0).hint_text(p.default));
                    edited |= r.changed();
                    commit |= r.lost_focus();
                    ui.end_row();
                }
            });
            if commit {
                b.url = widgets::widget_url(w.name, &values);
                self.browser_ui.widget_edit.remove(&source_id);
            } else if edited {
                self.browser_ui.widget_edit.insert(source_id, values);
            }
            if let Some(h) = &handle {
                if ui.small_button("Replay animation").clicked() {
                    h.run_js("window.weavrUpdate && window.weavrUpdate({});");
                }
            }
        } else {
            self.browser_ui.widget_edit.remove(&source_id);
        }

        // --- Size and rate --------------------------------------------------
        ui.add_space(theme::sp::XS);
        let (mut w, mut h) = self.browser_ui.size_edit.get(&source_id).copied().unwrap_or((b.width, b.height));
        ui.horizontal(|ui| {
            ui.label("Size");
            ui.add(DragValue::new(&mut w).range(MIN_SIZE..=MAX_SIZE));
            ui.label("×");
            ui.add(DragValue::new(&mut h).range(MIN_SIZE..=MAX_SIZE));
            egui::ComboBox::from_id_salt(("br-size", source_id)).selected_text("Presets").width(80.0).show_ui(ui, |ui| {
                for (pw, ph, label) in SIZE_PRESETS {
                    if ui.selectable_label(w == pw && h == ph, label).clicked() {
                        w = pw;
                        h = ph;
                    }
                }
            });
        });
        if (w, h) != (b.width, b.height) {
            self.browser_ui.size_edit.insert(source_id, (w, h));
            ui.horizontal(|ui| {
                if ui.button("Apply size").on_hover_text("Recreates the page at the new size").clicked() {
                    b.width = w;
                    b.height = h;
                    self.browser_ui.size_edit.remove(&source_id);
                }
                if ui.small_button("Cancel").clicked() {
                    self.browser_ui.size_edit.remove(&source_id);
                }
            });
        } else {
            self.browser_ui.size_edit.remove(&source_id);
        }
        ui.horizontal(|ui| {
            ui.label("FPS");
            egui::ComboBox::from_id_salt(("br-fps", source_id)).selected_text(b.fps.to_string()).width(60.0).show_ui(ui, |ui| {
                for f in [10, 15, 24, 30, 60] {
                    ui.selectable_value(&mut b.fps, f, f.to_string());
                }
            });
            b.fps = b.fps.clamp(MIN_FPS, MAX_FPS);
            ui.label("Engine");
            egui::ComboBox::from_id_salt(("br-engine", source_id)).selected_text(b.backend.label()).show_ui(ui, |ui| {
                for e in BrowserBackend::ALL {
                    ui.selectable_value(&mut b.backend, e, e.label());
                }
            });
        });

        // --- Behaviour -----------------------------------------------------
        ui.checkbox(&mut b.transparent, "Transparent background");
        ui.checkbox(&mut b.audio, "Page audio → mixer").on_hover_text("Adds the page's sound as its own mixer channel. Off: the page is silent.");
        ui.checkbox(&mut b.shutdown_when_hidden, "Shut down when not visible")
            .on_hover_text("Stops the page while no visible layer in the active scene uses it. It loads fresh when shown.");
        ui.checkbox(&mut b.refresh_when_shown, "Refresh when shown").on_hover_text("Reload the page every time it becomes visible.");

        // --- CSS -----------------------------------------------------------
        ui.horizontal(|ui| {
            ui.label("Custom CSS");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Reset").clicked() {
                    b.css = DEFAULT_CSS.to_string();
                }
            });
        });
        ui.add(egui::TextEdit::multiline(&mut b.css).code_editor().desired_rows(3).desired_width(f32::INFINITY));

        // --- Status ----------------------------------------------------------
        if let Some(h) = &handle {
            let state = if h.is_running() { "running" } else { "shut down" };
            ui.label(
                RichText::new(format!("{} · {}×{} · {state}\n{}", h.engine.label(), h.size.0, h.size.1, location::short_label(&h.url)))
                    .size(theme::font::CAPTION)
                    .color(theme::TEXT_DIM),
            );
        } else if let Some(crate::capture::SourceStatus::Error(e)) = self.engine.sources.status(source_id) {
            if e.contains("pacman") {
                theme::card().show(ui, |ui| {
                    ui.label(RichText::new(&e).color(theme::WARN));
                    if ui.small_button("Copy install command").clicked() {
                        ui.ctx().copy_text("sudo pacman -S --needed gst-plugin-wpe".into());
                    }
                });
            }
        }
    }

    /// The Interact window: shows the page and forwards input to it.
    pub(super) fn browser_interact_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.browser_ui.interact else { return };
        let name = self.project.source(id).map(|s| s.name.clone());
        let Some(name) = name else {
            self.browser_ui.interact = None;
            return;
        };
        let handle = self.engine.sources.browser(id);
        let mut open = true;
        egui::Window::new(format!("Interact · {name}"))
            .id(egui::Id::unique("browser-interact"))
            .open(&mut open)
            .default_size([960.0, 600.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                let Some(h) = handle else {
                    ui.label("The page is not running. Check the source settings.");
                    return;
                };
                // Newest frame → texture.
                let stale = self.browser_ui.tex.as_ref().map(|(s, _)| *s != id).unwrap_or(true);
                let since = if stale { 0 } else { self.browser_ui.last_seq };
                if let Some((seq, f)) = h.slot.take_if_newer(since) {
                    let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    match &mut self.browser_ui.tex {
                        Some((s, t)) if *s == id => t.set(img, egui::TextureOptions::LINEAR),
                        _ => self.browser_ui.tex = Some((id, ctx.load_texture("browser-interact", img, egui::TextureOptions::LINEAR))),
                    }
                    self.browser_ui.last_seq = seq;
                }
                ui.horizontal(|ui| {
                    if ui.button("⟳ Reload").clicked() {
                        h.reload();
                    }
                    let hint = if self.browser_ui.focused {
                        "Typing goes to the page · click outside the page to stop"
                    } else {
                        "Click the page to interact"
                    };
                    ui.label(RichText::new(hint).size(theme::font::CAPTION).color(theme::TEXT_DIM));
                });
                let avail = ui.available_size();
                let (dw, dh) = input::fit_size(h.size, (avail.x, (avail.y - 4.0).max(50.0)));
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(dw, dh), egui::Sense::click_and_drag());
                paint_checker(ui.painter(), rect);
                if let Some((_, t)) = &self.browser_ui.tex {
                    ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                }
                if self.browser_ui.focused {
                    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Outside);
                }
                let view = (rect.min.x, rect.min.y, rect.width(), rect.height());
                let to_page = |p: egui::Pos2| input::view_to_page((p.x, p.y), view, h.size);

                let events = ui.input(|i| i.events.clone());
                for ev in events {
                    match ev {
                        egui::Event::PointerMoved(p) if rect.contains(p) || !self.browser_ui.held.is_empty() => {
                            let pp = to_page(p);
                            if self.browser_ui.last_pointer != Some(pp) {
                                self.browser_ui.last_pointer = Some(pp);
                                h.input(&BrowserInput::MouseMove { x: pp.0, y: pp.1 });
                            }
                        }
                        egui::Event::PointerButton { pos, button, pressed, .. } => {
                            let b = input::egui_button(button);
                            if pressed && rect.contains(pos) && resp.hovered() {
                                self.browser_ui.focused = true;
                                self.browser_ui.held.push(b);
                                let pp = to_page(pos);
                                h.input(&BrowserInput::MouseMove { x: pp.0, y: pp.1 });
                                h.input(&BrowserInput::MouseDown { button: b, x: pp.0, y: pp.1 });
                            } else if !pressed && self.browser_ui.held.contains(&b) {
                                self.browser_ui.held.retain(|x| *x != b);
                                let pp = to_page(pos);
                                h.input(&BrowserInput::MouseUp { button: b, x: pp.0, y: pp.1 });
                            } else if pressed && !rect.contains(pos) {
                                self.browser_ui.focused = false;
                            }
                        }
                        egui::Event::MouseWheel { unit, delta, .. } if resp.hovered() => {
                            let lines = match unit {
                                egui::MouseWheelUnit::Line => delta,
                                egui::MouseWheelUnit::Page => delta * 10.0,
                                egui::MouseWheelUnit::Point => delta / 40.0,
                            };
                            if let Some(p) = resp.hover_pos() {
                                let pp = to_page(p);
                                h.input(&BrowserInput::Scroll { x: pp.0, y: pp.1, dx: -lines.x as f64, dy: -lines.y as f64 });
                            }
                        }
                        egui::Event::Text(t) if self.browser_ui.focused => {
                            for e in input::text_events(&t) {
                                h.input(&e);
                            }
                        }
                        egui::Event::Key { key, pressed, .. } if self.browser_ui.focused => {
                            if let Some(name) = input::egui_key_name(key) {
                                h.input(&BrowserInput::Key { name: name.to_string(), pressed });
                            }
                        }
                        _ => {}
                    }
                }
            });
        if !open {
            self.browser_ui.interact = None;
            self.browser_ui.focused = false;
            self.browser_ui.held.clear();
            self.browser_ui.tex = None;
        }
    }
}

/// Checkerboard behind the page so transparency is visible.
fn paint_checker(p: &egui::Painter, rect: egui::Rect) {
    let s = 12.0;
    p.rect_filled(rect, 0.0, egui::Color32::from_gray(40));
    let (nx, ny) = ((rect.width() / s).ceil() as i32, (rect.height() / s).ceil() as i32);
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 0 {
                let min = rect.min + egui::vec2(x as f32 * s, y as f32 * s);
                let r = egui::Rect::from_min_size(min, egui::vec2(s, s)).intersect(rect);
                p.rect_filled(r, 0.0, egui::Color32::from_gray(52));
            }
        }
    }
}
