//! Right panel: layers of the active scene and the selected layer's
//! properties (source settings, transform per canvas, crop, corners, opacity).

use egui::{DragValue, RichText};

use super::theme::{self, icon};
use super::WeavrApp;
use crate::model::layout::{FitMode, Rect, Transform};
use crate::model::source::Rgba;
use crate::model::{LayerId, SourceConfig, SourceId, SourceKind};

enum LayerAction {
    Select(LayerId, bool),
    ToggleVisible(LayerId),
    ToggleLock(LayerId),
    Move(LayerId, isize),
    Delete(LayerId),
    StartRename(LayerId, String),
    CommitRename,
    CancelRename,
    Copy(LayerId),
    Paste,
    Duplicate(LayerId),
    ResetCrop(LayerId),
}

pub(super) fn icon_for(kind: &SourceKind) -> &'static str {
    match kind {
        SourceKind::Screen { .. } => icon::MONITOR,
        SourceKind::Camera { .. } => icon::VIDEO_CAMERA,
        SourceKind::Image { .. } => icon::IMAGE,
        SourceKind::Color { .. } => icon::PALETTE,
        SourceKind::Text { .. } => icon::TEXT_T,
        SourceKind::MediaFile { .. } => icon::FILM_STRIP,
        SourceKind::AudioInput { .. } => icon::MICROPHONE,
        SourceKind::DesktopAudio { .. } => icon::SPEAKER_HIGH,
        SourceKind::Browser(b) if b.url.starts_with(crate::browser::location::WIDGET_SCHEME) => icon::SPARKLE,
        SourceKind::Browser(_) => icon::GLOBE,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CropPreset {
    Square,
    Vertical,
    Wide,
}

/// Reshape a box to a preset aspect around its center, keeping its area
/// close and switching to Fill so the content covers it (Meld's crop shapes).
pub fn crop_preset(t: Transform, p: CropPreset) -> Transform {
    let aspect = match p {
        CropPreset::Square => 1.0,
        CropPreset::Vertical => 9.0 / 16.0,
        CropPreset::Wide => 16.0 / 9.0,
    };
    let (cx, cy) = t.rect.center();
    let area = (t.rect.w * t.rect.h).max(1.0);
    // Keep the shorter side's length for square, otherwise the area.
    let (w, h) = if p == CropPreset::Square {
        let s = t.rect.w.min(t.rect.h);
        (s, s)
    } else {
        let h = (area / aspect).sqrt();
        (h * aspect, h)
    };
    Transform { rect: Rect::new(cx - w * 0.5, cy - h * 0.5, w, h), fit: FitMode::Fill, rotation: t.rotation }
}

const RESOLUTIONS: [(Option<u32>, Option<u32>, &str); 4] =
    [(None, None, "Auto"), (Some(1280), Some(720), "1280×720"), (Some(1920), Some(1080), "1920×1080"), (Some(3840), Some(2160), "3840×2160")];

impl WeavrApp {
    pub(super) fn delete_selected_layer(&mut self) {
        if let (Some(scene), Some(l)) = (self.edit_scene_id(), self.selected_layer) {
            if let Some(s) = self.project.scene_mut(scene) {
                if s.remove_layer(l).is_some() {
                    self.selected_layer = None;
                    self.multi_selected.retain(|x| *x != l);
                    self.touch();
                }
            }
        }
    }

    fn unique_source_name(&self, base: &str) -> String {
        if !self.project.sources.iter().any(|s| s.name == base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !self.project.sources.iter().any(|s| &s.name == n)).unwrap()
    }

    /// Add a source of `kind` named `name` (or the type label) to the edited
    /// scene and select its layer. Image/media ask for a file.
    pub(super) fn add_source_named(&mut self, kind: SourceKind, name: Option<&str>) {
        let Some(scene) = self.edit_scene_id() else { return };
        let name = self.unique_source_name(name.unwrap_or(kind.type_label()));
        let needs_file = match &kind {
            SourceKind::Image { path } if path.is_empty() => Some("Choose an image"),
            SourceKind::MediaFile { path, .. } if path.is_empty() => Some("Choose a video or audio file"),
            _ => None,
        };
        let audio_only = !kind.has_video();
        let src = SourceConfig::new(name.clone(), kind);
        let sid = src.id;
        let layer = self.project.add_source_to_scene(scene, src, self.short_side());
        if let Some(l) = layer {
            self.selected_layer = Some(l);
            self.multi_selected.clear();
        }
        if audio_only {
            self.toast(format!("{name} added to the mixer"));
        }
        if let Some(title) = needs_file {
            self.pick_file(sid, title);
        }
        self.touch();
    }

    /// The "+" picker: common sources first, then the rest, as one menu.
    /// Returns true when something was added.
    pub(super) fn add_source_picker(&mut self, ui: &mut egui::Ui) -> bool {
        let mut added = false;
        theme::heading(ui, "Add a layer");
        let quick: [(&str, &str, SourceKind); 6] = [
            (icon::MONITOR, "Screen", SourceKind::Screen { restore_token: None, show_cursor: true }),
            (icon::VIDEO_CAMERA, "Camera", SourceKind::Camera { device: None, width: None, height: None, fps: None }),
            (icon::GLOBE, "Browser", SourceKind::Browser(crate::browser::BrowserSettings::default())),
            (icon::IMAGE, "Image", SourceKind::Image { path: String::new() }),
            (icon::TEXT_T, "Text", SourceKind::Text { text: "Hello from Weavr".into(), font: "sans-serif".into(), size: 96.0, color: Rgba::default() }),
            (icon::FILM_STRIP, "Media", SourceKind::MediaFile { path: String::new(), looping: true }),
        ];
        for (g, label, kind) in quick {
            if ui.button(format!("{g}  {label}")).clicked() {
                self.add_source_named(kind, None);
                added = true;
            }
        }
        ui.add_space(theme::sp::XS);
        theme::heading(ui, "More");
        if ui.button(format!("{}  Color", icon::PALETTE)).clicked() {
            self.add_source_named(SourceKind::Color { color: Rgba([31, 111, 235, 255]), size: (1920, 1080) }, None);
            added = true;
        }
        for w in crate::browser::widgets::all() {
            if ui.button(format!("{}  Widget: {}", icon::SPARKLE, w.label)).clicked() {
                let b = crate::browser::BrowserSettings { url: crate::browser::widgets::default_url(w), transparent: true, ..Default::default() };
                self.add_source_named(SourceKind::Browser(b), Some(w.label));
                added = true;
            }
        }
        ui.add_space(theme::sp::XS);
        theme::heading(ui, "Audio");
        if ui.button(format!("{}  Microphone", icon::MICROPHONE)).clicked() {
            self.add_source_named(SourceKind::AudioInput { device: None }, Some("Microphone"));
            added = true;
        }
        if ui.button(format!("{}  Desktop audio", icon::SPEAKER_HIGH)).clicked() {
            self.add_source_named(SourceKind::DesktopAudio { device: None }, None);
            added = true;
        }
        let existing: Vec<(SourceId, String)> = self.project.sources.iter().filter(|s| s.kind.has_video()).map(|s| (s.id, s.name.clone())).collect();
        if !existing.is_empty() {
            ui.add_space(theme::sp::XS);
            theme::heading(ui, "Reuse a source");
            egui::ScrollArea::vertical().id_salt("reuse").max_height(140.0).show(ui, |ui| {
                for (id, name) in existing {
                    let glyph = self.project.source(id).map(|s| icon_for(&s.kind)).unwrap_or(icon::SQUARE);
                    if ui
                        .button(format!("{glyph}  {name}"))
                        .on_hover_text("Add another layer that shows this source (changes to the source apply to every layer)")
                        .clicked()
                    {
                        if let Some(scene_id) = self.edit_scene_id() {
                            let short = self.short_side();
                            if let Some(l) = self.project.add_layer_for_source(scene_id, id, short) {
                                self.selected_layer = Some(l);
                                self.multi_selected.clear();
                                self.touch();
                            }
                        }
                        added = true;
                    }
                }
            });
        }
        if added {
            ui.close();
        }
        added
    }

    /// Left panel, top: the layers of the edited scene.
    pub(super) fn layers_ui(&mut self, ui: &mut egui::Ui) {
        let Some(scene_id) = self.edit_scene_id() else { return };
        let mut add_resp = None;
        theme::panel_header(ui, if self.studio { "Layers  ·  preview" } else { "Layers" }, |ui| {
            add_resp = Some(theme::icon_button_small(ui, icon::PLUS, false).on_hover_text("Add a layer"));
        });
        if let Some(r) = add_resp {
            egui::Popup::menu(&r).width(240.0).show(|ui| {
                ui.set_min_width(236.0);
                self.add_source_picker(ui);
            });
        }

        let mut actions = Vec::new();
        let Some(scene) = self.project.scene(scene_id).cloned() else { return };
        let row_h = theme::size::ROW;
        let n = scene.layers.len();
        egui::ScrollArea::vertical().id_salt("layer-list").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if scene.layers.is_empty() {
                ui.add_space(theme::sp::XS);
                ui.horizontal(|ui| {
                    ui.add_space(theme::sp::S);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("No layers yet.").color(theme::TEXT_DIM));
                        ui.label(
                            RichText::new(format!("Use {} or drop a file on the canvas.", icon::PLUS)).size(theme::font::CAPTION).color(theme::TEXT_FAINT),
                        );
                    });
                });
            }
            for (pos, layer) in scene.layers.iter().rev().enumerate() {
                let selected = self.selected_layer == Some(layer.id) || self.multi_selected.contains(&layer.id);
                let src = self.project.source(layer.source);
                // Inline rename replaces the row.
                if let Some((rid, buf)) = &mut self.rename_layer {
                    if *rid == layer.id {
                        let r = ui.add(egui::TextEdit::singleline(buf).id_salt(("rename-layer", layer.id)).desired_width(f32::INFINITY));
                        if !r.has_focus() && !r.lost_focus() {
                            r.request_focus();
                        }
                        if r.lost_focus() {
                            actions.push(if ui.input(|i| i.key_pressed(egui::Key::Escape)) { LayerAction::CancelRename } else { LayerAction::CommitRename });
                        }
                        continue;
                    }
                }
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click_and_drag());
                let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
                // eye / lock hit areas on the right (added after the row so they win)
                let eye_r = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), egui::vec2(20.0, 20.0));
                let lock_r = egui::Rect::from_center_size(egui::pos2(rect.right() - 36.0, rect.center().y), egui::vec2(20.0, 20.0));
                let show_eye = hovered || !layer.visible;
                let show_lock = hovered || layer.locked;
                let eye = ui.interact(eye_r, ui.scope_id().with(("eye", layer.id)), egui::Sense::click());
                let lock = ui.interact(lock_r, ui.scope_id().with(("lock", layer.id)), egui::Sense::click());
                let p = ui.painter();
                // One "selected" signal: the accent-tinted fill.
                if selected {
                    p.rect_filled(rect, theme::radius::CONTROL, theme::selected_fill());
                } else if hovered {
                    p.rect_filled(rect, theme::radius::CONTROL, theme::SURFACE);
                }
                let glyph = src.map(|s| icon_for(&s.kind)).unwrap_or(icon::QUESTION);
                let dim = !layer.visible;
                p.text(
                    rect.left_center() + egui::vec2(16.0, 0.0),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    theme::font::icon(theme::font::ICON),
                    if selected { theme::TEXT } else { theme::TEXT_DIM },
                );
                let name_w = rect.width()
                    - 32.0
                    - if show_lock {
                        52.0
                    } else if show_eye {
                        28.0
                    } else {
                        8.0
                    };
                let galley = theme::truncated(ui, &layer.name, theme::font::body(), if dim { theme::TEXT_FAINT } else { theme::TEXT }, name_w);
                p.galley(egui::pos2(rect.left() + 32.0, rect.center().y - galley.size().y * 0.5), galley, theme::TEXT);
                // Hidden / locked show in secondary text; hover brightens.
                let tint = |r: &egui::Response, _on: bool| if r.hovered() { theme::TEXT } else { theme::TEXT_DIM };
                if show_eye {
                    if eye.hovered() {
                        p.rect_filled(eye_r, theme::radius::SMALL, theme::SURFACE_HI);
                    }
                    let g = if layer.visible { icon::EYE } else { icon::EYE_SLASH };
                    p.text(eye_r.center(), egui::Align2::CENTER_CENTER, g, theme::font::icon(theme::font::ICON_DENSE), tint(&eye, !layer.visible));
                }
                if show_lock {
                    if lock.hovered() {
                        p.rect_filled(lock_r, theme::radius::SMALL, theme::SURFACE_HI);
                    }
                    let g = if layer.locked { icon::LOCK_SIMPLE } else { icon::LOCK_SIMPLE_OPEN };
                    p.text(lock_r.center(), egui::Align2::CENTER_CENTER, g, theme::font::icon(theme::font::ICON_DENSE), tint(&lock, layer.locked));
                }
                if show_eye && eye.on_hover_text(if layer.visible { "Hide" } else { "Show" }).clicked() {
                    actions.push(LayerAction::ToggleVisible(layer.id));
                } else if show_lock && lock.on_hover_text(if layer.locked { "Unlock" } else { "Lock (the canvas can't select or move it)" }).clicked() {
                    actions.push(LayerAction::ToggleLock(layer.id));
                } else if resp.double_clicked() {
                    actions.push(LayerAction::StartRename(layer.id, layer.name.clone()));
                } else if resp.clicked() {
                    let additive = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift || i.modifiers.command);
                    actions.push(LayerAction::Select(layer.id, additive));
                }
                // Drag to reorder: the list is drawn top layer first.
                if resp.dragged() {
                    if let Some(p0) = ui.ctx().pointer_interact_pos() {
                        let target = ((p0.y - rect.top()) / (row_h + ui.spacing().item_spacing.y)).floor() as isize;
                        let line_y = rect.top() + target as f32 * (row_h + ui.spacing().item_spacing.y) - 2.0;
                        if target != 0 {
                            ui.painter().hline(
                                rect.x_range(),
                                line_y.clamp(rect.top() - (pos as f32) * row_h, rect.top() + ((n - pos) as f32) * row_h),
                                egui::Stroke::new(2.0, theme::ACCENT_TEXT),
                            );
                        }
                    }
                }
                if resp.drag_stopped() {
                    if let (Some(p1), Some(p0)) = (ui.ctx().pointer_interact_pos(), Some(rect.top())) {
                        let steps = ((p1.y - p0) / (row_h + ui.spacing().item_spacing.y)).floor() as isize;
                        if steps != 0 {
                            actions.push(LayerAction::Move(layer.id, -steps));
                        }
                    }
                }
                resp.context_menu(|ui| {
                    ui.set_min_width(190.0);
                    if ui.button(format!("{}  Rename", icon::PENCIL_SIMPLE)).clicked() {
                        actions.push(LayerAction::StartRename(layer.id, layer.name.clone()));
                        ui.close();
                    }
                    if ui.button(format!("{}  Duplicate", icon::COPY)).clicked() {
                        actions.push(LayerAction::Duplicate(layer.id));
                        ui.close();
                    }
                    if ui.add(egui::Button::new(format!("{}  Copy", icon::CLIPBOARD)).shortcut_text("Ctrl+C")).clicked() {
                        actions.push(LayerAction::Copy(layer.id));
                        ui.close();
                    }
                    if ui
                        .add_enabled(!self.layer_clipboard.is_empty(), egui::Button::new(format!("{}  Paste", icon::CLIPBOARD_TEXT)).shortcut_text("Ctrl+V"))
                        .clicked()
                    {
                        actions.push(LayerAction::Paste);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(format!("{}  {}", if layer.visible { icon::EYE_SLASH } else { icon::EYE }, if layer.visible { "Hide" } else { "Show" }))
                        .clicked()
                    {
                        actions.push(LayerAction::ToggleVisible(layer.id));
                        ui.close();
                    }
                    if ui.button(format!("{}  {}", icon::LOCK_SIMPLE, if layer.locked { "Unlock" } else { "Lock" })).clicked() {
                        actions.push(LayerAction::ToggleLock(layer.id));
                        ui.close();
                    }
                    if ui.add_enabled(pos > 0, egui::Button::new(format!("{}  Move up", icon::ARROW_UP))).clicked() {
                        actions.push(LayerAction::Move(layer.id, 1));
                        ui.close();
                    }
                    if ui.add_enabled(pos + 1 < n, egui::Button::new(format!("{}  Move down", icon::ARROW_DOWN))).clicked() {
                        actions.push(LayerAction::Move(layer.id, -1));
                        ui.close();
                    }
                    if !layer.crop.is_zero() && ui.button(format!("{}  Reset crop", icon::CROP)).clicked() {
                        actions.push(LayerAction::ResetCrop(layer.id));
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(egui::Button::new(RichText::new(format!("{}  Delete", icon::TRASH)).color(theme::LIVE)).shortcut_text("Del")).clicked() {
                        actions.push(LayerAction::Delete(layer.id));
                        ui.close();
                    }
                });
            }
        });

        for a in actions {
            match a {
                LayerAction::Select(id, additive) => {
                    self.click_select(Some(id), additive);
                    continue;
                }
                LayerAction::Copy(id) => {
                    if self.selected_layer != Some(id) {
                        self.click_select(Some(id), false);
                    }
                    self.copy_selection();
                    continue;
                }
                LayerAction::Paste => {
                    self.paste_clipboard();
                    continue;
                }
                LayerAction::Duplicate(id) => {
                    self.click_select(Some(id), false);
                    let keep = std::mem::take(&mut self.layer_clipboard);
                    self.copy_selection();
                    self.paste_clipboard();
                    self.layer_clipboard = keep;
                    continue;
                }
                LayerAction::CancelRename => {
                    self.rename_layer = None;
                    continue;
                }
                _ => {}
            }
            let Some(s) = self.project.scene_mut(scene_id) else { break };
            match a {
                LayerAction::ToggleVisible(id) => {
                    if let Some(l) = s.layer_mut(id) {
                        l.visible = !l.visible;
                    }
                    self.touch();
                }
                LayerAction::ToggleLock(id) => {
                    if let Some(l) = s.layer_mut(id) {
                        l.locked = !l.locked;
                    }
                    self.touch();
                }
                LayerAction::ResetCrop(id) => {
                    if let Some(l) = s.layer_mut(id) {
                        l.crop = Default::default();
                    }
                    self.touch();
                }
                LayerAction::Move(id, d) => {
                    let mut moved = false;
                    for _ in 0..d.unsigned_abs() {
                        moved |= s.move_layer(id, d.signum());
                    }
                    if moved {
                        self.touch();
                    }
                }
                LayerAction::Delete(id) => {
                    s.remove_layer(id);
                    if self.selected_layer == Some(id) {
                        self.selected_layer = None;
                    }
                    self.multi_selected.retain(|x| *x != id);
                    self.touch();
                }
                LayerAction::StartRename(id, name) => self.rename_layer = Some((id, name)),
                LayerAction::CommitRename => {
                    if let Some((id, name)) = self.rename_layer.take() {
                        let name = name.trim().to_string();
                        if let Some(l) = s.layer_mut(id).filter(|_| !name.is_empty()) {
                            l.name = name;
                            self.touch();
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Editor for a source's own settings (shared by every layer using it).
    pub(super) fn source_editor_ui(&mut self, ui: &mut egui::Ui, source_id: SourceId) {
        let Some(src) = self.project.source(source_id).cloned() else {
            ui.label("Missing source");
            return;
        };
        let status = self.engine.sources.status(source_id).map(|s| s.label()).unwrap_or_else(|| "Stopped".into());
        let status_col = if status.starts_with("Error") {
            theme::WARN
        } else if status == "Live" {
            theme::TEXT_DIM
        } else {
            theme::TEXT_FAINT
        };
        let mut s = src.clone();
        let mut pick: Option<&'static str> = None;
        let mut repick = false;
        theme::row(ui, "Name", |ui| {
            ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(f32::INFINITY));
        });
        theme::row(ui, "Status", |ui| {
            ui.add(egui::Label::new(RichText::new(status).color(status_col).size(theme::font::CALLOUT)).truncate());
        });
        match &mut s.kind {
            SourceKind::Screen { show_cursor, .. } => {
                ui.checkbox(show_cursor, "Capture cursor");
                if ui.button("Pick a different screen/window…").clicked() {
                    repick = true;
                }
            }
            SourceKind::Camera { device, width, height, fps } => {
                ui.horizontal(|ui| {
                    ui.label("Device");
                    let cur = device.clone().unwrap_or_else(|| "Default".into());
                    egui::ComboBox::from_id_salt("cam-dev").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                        ui.selectable_value(device, None, "Default");
                        for d in &self.cameras {
                            ui.selectable_value(device, Some(d.id.clone()), &d.label);
                        }
                    });
                    if ui.small_button("⟳").on_hover_text("Rescan cameras").clicked() {
                        self.cameras = crate::capture::devices::list_cameras();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Resolution");
                    let cur = RESOLUTIONS.iter().find(|r| r.0 == *width && r.1 == *height).map(|r| r.2).unwrap_or("Custom");
                    egui::ComboBox::from_id_salt("cam-res").selected_text(cur).show_ui(ui, |ui| {
                        for (w, h, label) in RESOLUTIONS {
                            if ui.selectable_label(*width == w && *height == h, label).clicked() {
                                *width = w;
                                *height = h;
                            }
                        }
                    });
                    ui.label("FPS");
                    egui::ComboBox::from_id_salt("cam-fps").selected_text(fps.map(|f| f.to_string()).unwrap_or("Auto".into())).show_ui(ui, |ui| {
                        ui.selectable_value(fps, None, "Auto");
                        ui.selectable_value(fps, Some(30), "30");
                        ui.selectable_value(fps, Some(60), "60");
                    });
                });
            }
            SourceKind::Image { path } => {
                theme::row(ui, "File", |ui| {
                    let w = (ui.available_width() - 76.0).max(60.0);
                    ui.add(egui::TextEdit::singleline(path).desired_width(w).hint_text("/path/to/image.png"));
                    if ui.button("Choose…").clicked() {
                        pick = Some("Choose an image");
                    }
                });
            }
            SourceKind::Color { color, size } => {
                ui.horizontal(|ui| {
                    ui.label("Color");
                    ui.color_edit_button_srgba_unmultiplied(&mut color.0);
                    ui.label("Aspect");
                    ui.add(DragValue::new(&mut size.0).range(1..=8192));
                    ui.label("×");
                    ui.add(DragValue::new(&mut size.1).range(1..=8192));
                });
            }
            SourceKind::Text { text, font, size, color } => {
                ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    ui.label("Font");
                    ui.add(egui::TextEdit::singleline(font).desired_width(130.0).hint_text("family or .ttf path"));
                    if ui.small_button("File…").clicked() {
                        pick = Some("Choose a font file");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Size");
                    ui.add(DragValue::new(size).range(4.0..=600.0).suffix(" px"));
                    ui.label("Color");
                    let mut c: Rgba = *color;
                    if ui.color_edit_button_srgba_unmultiplied(&mut c.0).changed() {
                        *color = c;
                    }
                });
            }
            SourceKind::MediaFile { path, looping } => {
                theme::row(ui, "File", |ui| {
                    let w = (ui.available_width() - 76.0).max(60.0);
                    ui.add(egui::TextEdit::singleline(path).desired_width(w).hint_text("/path/to/video.mp4"));
                    if ui.button("Choose…").clicked() {
                        pick = Some("Choose a video or audio file");
                    }
                });
                ui.checkbox(looping, "Loop");
            }
            SourceKind::Browser(b) => {
                self.browser_editor_ui(ui, source_id, b, &mut pick);
            }
            SourceKind::AudioInput { device } | SourceKind::DesktopAudio { device } => {
                let monitors = matches!(src.kind, SourceKind::DesktopAudio { .. });
                ui.horizontal(|ui| {
                    ui.label("Device");
                    let list = if monitors { &self.monitors } else { &self.mics };
                    let cur = device.clone().unwrap_or_else(|| "Default".into());
                    egui::ComboBox::from_id_salt(("aud-dev", source_id)).selected_text(cur).width(170.0).show_ui(ui, |ui| {
                        ui.selectable_value(device, None, "Default");
                        for d in list {
                            ui.selectable_value(device, Some(d.id.clone()), &d.label);
                        }
                    });
                    if ui.small_button("⟳").on_hover_text("Rescan audio devices").clicked() {
                        super::refresh_audio_devices(self);
                    }
                });
            }
        }
        if let Some(title) = pick {
            self.pick_file(source_id, title);
        }
        if repick {
            if let Some(dst) = self.project.source_mut(source_id) {
                if let SourceKind::Screen { restore_token, .. } = &mut dst.kind {
                    *restore_token = None;
                }
            }
            self.engine.sources.restart(&self.project, source_id, true);
            self.touch();
        }
        if s != src {
            if let Some(dst) = self.project.source_mut(source_id) {
                // Keep the restore token the runtime may have written meanwhile.
                let token = match &dst.kind {
                    SourceKind::Screen { restore_token, .. } => restore_token.clone(),
                    _ => None,
                };
                *dst = s;
                if let SourceKind::Screen { restore_token, .. } = &mut dst.kind {
                    if restore_token.is_none() && !repick {
                        *restore_token = token;
                    }
                }
                // A browser source can gain or lose its audio channel.
                let has_audio = dst.kind.has_audio();
                self.project.audio.ensure_channel(source_id, has_audio);
                self.touch();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_presets_keep_center_and_fill() {
        let t = Transform { rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), fit: FitMode::Fit, rotation: 12.0 };
        let sq = crop_preset(t, CropPreset::Square);
        assert_eq!((sq.rect.w, sq.rect.h), (1080.0, 1080.0));
        assert_eq!(sq.rect.center(), t.rect.center());
        assert_eq!(sq.fit, FitMode::Fill);
        assert_eq!(sq.rotation, 12.0);
        let v = crop_preset(t, CropPreset::Vertical);
        assert!((v.rect.w / v.rect.h - 9.0 / 16.0).abs() < 1e-4);
        assert!((v.rect.w * v.rect.h - 1920.0 * 1080.0).abs() < 1.0);
    }
}
