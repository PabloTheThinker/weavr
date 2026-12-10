//! Effect-stack card in the layer properties: add, enable/disable, reorder,
//! remove and tune effects, pick .cube LUT files, and save/apply presets.

use egui::{DragValue, RichText};

use super::transitions::VisualPick;
use super::{theme, WeavrApp};
use crate::model::effects::{parse_cube, Effect, EffectKind, EffectPreset};
use crate::model::source::Rgba;
use crate::model::{LayerId, SceneId};

/// Things the user did in the stack this frame, applied after drawing.
enum FxAction {
    Add(EffectKind),
    Remove(usize),
    Move(usize, isize),
    PickLut(usize),
    SavePreset,
    ApplyPreset(usize, bool),
    DeletePreset(usize),
}

/// Validate a .cube file for the UI: `Ok(size)` or a short error.
pub fn check_lut(path: &str) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_cube(&text).map(|l| l.size)
}

/// Move `effects[i]` by `delta` places; returns true if anything moved.
pub fn move_effect(effects: &mut Vec<Effect>, i: usize, delta: isize) -> bool {
    if i >= effects.len() {
        return false;
    }
    let j = (i as isize + delta).clamp(0, effects.len() as isize - 1) as usize;
    if i == j {
        return false;
    }
    let e = effects.remove(i);
    effects.insert(j, e);
    true
}

fn slider(ui: &mut egui::Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(theme::font::CALLOUT));
        ui.add(egui::Slider::new(v, range));
    });
}

fn color_row(ui: &mut egui::Ui, label: &str, c: &mut Rgba) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(theme::font::CALLOUT));
        ui.color_edit_button_srgba_unmultiplied(&mut c.0);
    });
}

/// Parameter widgets for one effect. Returns true if a LUT file pick was asked for.
fn params_ui(ui: &mut egui::Ui, kind: &mut EffectKind, lut_status: Option<&Result<usize, String>>) -> bool {
    let mut pick = false;
    match kind {
        EffectKind::ChromaKey { key, similarity, smoothness, spill } => {
            color_row(ui, "Key color", key);
            slider(ui, "Similarity", similarity, 0.0..=1.0);
            slider(ui, "Smoothness", smoothness, 0.0..=1.0);
            slider(ui, "Spill", spill, 0.0..=1.0);
        }
        EffectKind::ColorCorrection { brightness, contrast, saturation, hue, gamma, temperature } => {
            slider(ui, "Brightness", brightness, -1.0..=1.0);
            slider(ui, "Contrast", contrast, 0.0..=3.0);
            slider(ui, "Saturation", saturation, 0.0..=3.0);
            slider(ui, "Hue", hue, -180.0..=180.0);
            slider(ui, "Gamma", gamma, 0.1..=4.0);
            slider(ui, "Temperature", temperature, -1.0..=1.0);
        }
        EffectKind::Lut { path, intensity } => {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(path).desired_width(150.0).hint_text("look.cube"));
                if ui.small_button("…").on_hover_text("Choose a .cube file").clicked() {
                    pick = true;
                }
            });
            match lut_status {
                Some(Ok(n)) => {
                    ui.label(RichText::new(format!("{n}³ LUT")).size(theme::font::CAPTION).color(theme::TEXT_DIM));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).size(theme::font::CAPTION).color(theme::LIVE));
                }
                None => {}
            }
            slider(ui, "Intensity", intensity, 0.0..=1.0);
        }
        EffectKind::Blur { radius } => slider(ui, "Radius", radius, 0.0..=64.0),
        EffectKind::DropShadow { offset_x, offset_y, blur, color } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Offset").size(theme::font::CALLOUT));
                ui.add(DragValue::new(offset_x).speed(0.5).suffix(" px"));
                ui.add(DragValue::new(offset_y).speed(0.5).suffix(" px"));
            });
            slider(ui, "Softness", blur, 0.0..=128.0);
            color_row(ui, "Color", color);
        }
        EffectKind::Sharpen { amount } => slider(ui, "Amount", amount, 0.0..=3.0),
    }
    pick
}

impl WeavrApp {
    /// The "Effects" card for one layer.
    pub(super) fn effects_card_ui(&mut self, ui: &mut egui::Ui, scene_id: SceneId, lid: LayerId) {
        let Some(before) = self.project.scene(scene_id).and_then(|s| s.layer(lid)).map(|l| l.effects.clone()) else { return };
        let mut effects = before.clone();
        let mut actions = Vec::new();

        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::heading(ui, "Effects");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("+ Add", |ui| {
                    ui.set_min_width(170.0);
                    for k in EffectKind::templates() {
                        if ui.button(k.label()).clicked() {
                            actions.push(FxAction::Add(k));
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Presets", |ui| {
                    ui.set_min_width(220.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.preset_name).desired_width(120.0).hint_text("Preset name"));
                        let ok = !self.preset_name.trim().is_empty() && !effects.is_empty();
                        if ui.add_enabled(ok, egui::Button::new("Save")).on_hover_text("Save this layer's stack").clicked() {
                            actions.push(FxAction::SavePreset);
                            ui.close();
                        }
                    });
                    if self.project.effect_presets.is_empty() {
                        ui.label(RichText::new("No presets saved yet").size(theme::font::CAPTION).color(theme::TEXT_DIM));
                    }
                    for (i, p) in self.project.effect_presets.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(&p.name);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("✕").on_hover_text("Delete preset").clicked() {
                                    actions.push(FxAction::DeletePreset(i));
                                }
                                if ui.small_button("Add").on_hover_text("Append to this layer's stack").clicked() {
                                    actions.push(FxAction::ApplyPreset(i, true));
                                    ui.close();
                                }
                                if ui.small_button("Use").on_hover_text("Replace this layer's stack").clicked() {
                                    actions.push(FxAction::ApplyPreset(i, false));
                                    ui.close();
                                }
                            });
                        });
                    }
                });
            });
        });

        if effects.is_empty() {
            ui.label(
                RichText::new("No effects. Add a chroma key, color correction, LUT, blur, shadow or sharpen.")
                    .size(theme::font::CAPTION)
                    .color(theme::TEXT_DIM),
            );
        }
        let n = effects.len();
        for (i, e) in effects.iter_mut().enumerate() {
            ui.push_id(("fx", i), |ui| {
                egui::Frame::new().fill(theme::SURFACE).corner_radius(theme::radius::CONTROL).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut open = false;
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut e.enabled, "").on_hover_text("Enable / disable");
                        let id = ui.make_persistent_id("open");
                        open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
                        let arrow = if open { "▾" } else { "▸" };
                        let txt = RichText::new(format!("{arrow} {}", e.kind.label())).color(if e.enabled { theme::TEXT } else { theme::TEXT_DIM });
                        if ui.add(egui::Label::new(txt).sense(egui::Sense::click())).clicked() {
                            open = !open;
                            ui.data_mut(|d| d.insert_temp(id, open));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").on_hover_text("Remove effect").clicked() {
                                actions.push(FxAction::Remove(i));
                            }
                            if ui.add_enabled(i + 1 < n, egui::Button::new("▼").small()).on_hover_text("Later in the stack").clicked() {
                                actions.push(FxAction::Move(i, 1));
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("▲").small()).on_hover_text("Earlier in the stack").clicked() {
                                actions.push(FxAction::Move(i, -1));
                            }
                        });
                    });
                    if open {
                        let status = match &e.kind {
                            EffectKind::Lut { path, .. } if !path.trim().is_empty() => {
                                let p = path.trim().to_string();
                                Some(self.lut_status.entry(p.clone()).or_insert_with(|| check_lut(&p)).clone())
                            }
                            _ => None,
                        };
                        if params_ui(ui, &mut e.kind, status.as_ref()) {
                            actions.push(FxAction::PickLut(i));
                        }
                    }
                });
            });
            ui.add_space(theme::sp::XXS);
        }

        for a in actions {
            match a {
                FxAction::Add(k) => effects.push(Effect::new(k)),
                FxAction::Remove(i) => {
                    if i < effects.len() {
                        effects.remove(i);
                    }
                }
                FxAction::Move(i, d) => {
                    move_effect(&mut effects, i, d);
                }
                FxAction::PickLut(i) => self.pick_visual_file(VisualPick::Lut { scene: scene_id, layer: lid, index: i }, "Choose a .cube LUT"),
                FxAction::SavePreset => {
                    let name = self.preset_name.trim().to_string();
                    let preset = EffectPreset { name: name.clone(), effects: effects.clone() };
                    match self.project.effect_presets.iter_mut().find(|p| p.name == name) {
                        Some(p) => *p = preset,
                        None => self.project.effect_presets.push(preset),
                    }
                    self.preset_name.clear();
                    self.toast(format!("Saved preset “{name}”"));
                    self.touch();
                }
                FxAction::ApplyPreset(i, append) => {
                    if let Some(p) = self.project.effect_presets.get(i) {
                        if append {
                            effects.extend(p.effects.iter().cloned());
                        } else {
                            effects = p.effects.clone();
                        }
                    }
                }
                FxAction::DeletePreset(i) => {
                    if i < self.project.effect_presets.len() {
                        self.project.effect_presets.remove(i);
                        self.touch();
                    }
                }
            }
        }

        if effects != before {
            // A changed LUT path is re-validated next frame.
            for e in &effects {
                if let EffectKind::Lut { path, .. } = &e.kind {
                    if !before.iter().any(|b| matches!(&b.kind, EffectKind::Lut { path: bp, .. } if bp == path)) {
                        self.lut_status.remove(path.trim());
                    }
                }
            }
            if let Some(l) = self.project.scene_mut(scene_id).and_then(|s| s.layer_mut(lid)) {
                l.effects = effects;
                self.touch();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_effect_clamps() {
        let mut v = vec![Effect::new(EffectKind::Blur { radius: 1.0 }), Effect::new(EffectKind::Sharpen { amount: 1.0 })];
        assert!(move_effect(&mut v, 0, 1));
        assert!(matches!(v[0].kind, EffectKind::Sharpen { .. }));
        assert!(!move_effect(&mut v, 1, 5));
        assert!(!move_effect(&mut v, 7, -1));
    }

    #[test]
    fn check_lut_reports_errors() {
        assert!(check_lut("/nonexistent/x.cube").is_err());
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("id.cube");
        let mut s = String::from("LUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    s += &format!("{r} {g} {b}\n");
                }
            }
        }
        std::fs::write(&p, s).unwrap();
        assert_eq!(check_lut(p.to_str().unwrap()), Ok(2));
    }
}
