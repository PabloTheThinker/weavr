//! Transition card (left panel): kind, duration, easing curve, stinger file
//! with cut point and track matte, and a separate Portrait transition.

use egui::{Color32, RichText, Stroke};
use uuid::Uuid;

use super::{theme, WeavrApp};
use crate::model::transition::{Easing, MatteLayout, TransitionSettings};
use crate::model::{Canvas, LayerId, SceneId, TransitionKind};

/// What a pending file-picker result is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VisualPick {
    Stinger(Canvas),
    Lut { scene: SceneId, layer: LayerId, index: usize },
}

/// Draw an easing curve into a small box.
fn curve_preview(ui: &mut egui::Ui, easing: Easing) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 26.0), egui::Sense::hover());
    let p = ui.painter_at(rect.expand(4.0));
    p.rect_stroke(rect, theme::radius::SMALL, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
    let pts: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            let v = easing.apply(t);
            egui::pos2(rect.left() + 3.0 + t * (rect.width() - 6.0), rect.bottom() - 3.0 - v * (rect.height() - 6.0))
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.5, theme::ACCENT)));
}

impl WeavrApp {
    pub(super) fn pick_visual_file(&mut self, target: VisualPick, title: &'static str) {
        let token = Uuid::new_v4();
        self.visual_picks.insert(token, target);
        self.pick_file(token, title);
    }

    /// Route a file-picker result to a stinger or LUT. Returns true if used.
    pub(super) fn take_visual_pick(&mut self, token: Uuid, path: &std::path::Path) -> bool {
        let Some(target) = self.visual_picks.remove(&token) else { return false };
        let p = path.to_string_lossy().to_string();
        match target {
            VisualPick::Stinger(c) => {
                let mut t = self.project.transition_for(c);
                t.stinger.path = p;
                self.set_transition_for(c, t);
            }
            VisualPick::Lut { scene, layer, index } => {
                if let Some(e) = self.project.scene_mut(scene).and_then(|s| s.layer_mut(layer)).and_then(|l| l.effects.get_mut(index)) {
                    if let crate::model::EffectKind::Lut { path, .. } = &mut e.kind {
                        *path = p;
                    }
                }
            }
        }
        self.touch();
        true
    }

    fn set_transition_for(&mut self, c: Canvas, t: TransitionSettings) {
        match c {
            Canvas::Landscape => self.project.transition = t,
            Canvas::Portrait => self.project.portrait_transition = Some(t),
        }
    }

    pub(super) fn transition_card_ui(&mut self, ui: &mut egui::Ui) {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::heading(ui, "Transition");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let segs = [
                    theme::Segment::new(Canvas::Landscape, "").glyph(theme::icon::RECTANGLE).tip("Landscape canvas"),
                    theme::Segment::new(Canvas::Portrait, "").glyph(theme::icon::DEVICE_MOBILE).tip("Portrait canvas"),
                ];
                theme::segmented(ui, "tr-canvas", &mut self.transition_canvas, &segs, None);
            });
        });
        let c = self.transition_canvas;
        if c == Canvas::Portrait {
            let mut same = self.project.portrait_transition.is_none();
            if ui.checkbox(&mut same, "Same as Landscape").changed() {
                self.project.portrait_transition = if same { None } else { Some(self.project.transition.clone()) };
                self.touch();
            }
            if same {
                return;
            }
        }
        let before = self.project.transition_for(c);
        let mut t = before.clone();
        let segs: Vec<theme::Segment<'_, TransitionKind>> = TransitionKind::ALL.iter().map(|k| theme::Segment::new(*k, k.label()).tip(k.hint())).collect();
        theme::segmented(ui, "tr-kind", &mut t.kind, &segs, Some(ui.available_width()));
        match t.kind {
            TransitionKind::Cut => {}
            TransitionKind::Stinger => {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut t.stinger.path).desired_width(110.0).hint_text("stinger.webm"));
                    if ui.small_button("…").on_hover_text("Choose a video").clicked() {
                        self.pick_visual_file(VisualPick::Stinger(c), "Choose a stinger video");
                    }
                });
                let known = self.engine.stinger_info.lock().get(t.stinger.path.trim()).copied();
                ui.horizontal(|ui| {
                    ui.label("Cut at");
                    ui.add(egui::DragValue::new(&mut t.stinger.cut_ms).range(0..=20_000).suffix(" ms"));
                    match known {
                        Some(d) => ui.label(RichText::new(format!("of {d} ms")).size(theme::font::CAPTION).color(theme::TEXT_DIM)),
                        None => ui.label(RichText::new("length unknown").size(theme::font::CAPTION).color(theme::TEXT_DIM)),
                    };
                });
                if known.is_none() {
                    ui.horizontal(|ui| {
                        ui.label("Length");
                        ui.add(egui::Slider::new(&mut t.duration_ms, 100..=5000).suffix(" ms"));
                    });
                }
                egui::ComboBox::from_id_salt(("matte", c)).selected_text(t.stinger.matte.label()).width(150.0).show_ui(ui, |ui| {
                    for m in MatteLayout::ALL {
                        ui.selectable_value(&mut t.stinger.matte, m, m.label());
                    }
                });
                if t.stinger.matte != MatteLayout::None {
                    ui.checkbox(&mut t.stinger.invert_matte, "Invert matte");
                }
            }
            _ => {
                ui.add(egui::Slider::new(&mut t.duration_ms, 100..=3000).suffix(" ms"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("easing", c)).selected_text(t.easing.label()).width(110.0).show_ui(ui, |ui| {
                        for e in Easing::ALL {
                            ui.horizontal(|ui| {
                                curve_preview(ui, e);
                                ui.selectable_value(&mut t.easing, e, e.label());
                            });
                        }
                    });
                    curve_preview(ui, t.easing);
                });
            }
        }
        if t != before {
            self.set_transition_for(c, t);
            self.touch();
        }
        let _ = Color32::WHITE;
    }
}
