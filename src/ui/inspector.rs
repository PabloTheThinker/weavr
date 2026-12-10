//! Right column: Outputs (stream destinations, recording, virtual camera as
//! switches) and the Inspector, one contextual panel for the selected layer
//! with collapsible sections: Source, Transform, Crop & shape, Style, Effects.

use egui::{DragValue, RichText};

use super::layers::{crop_preset, icon_for, CropPreset};
use super::theme::{self, icon};
use super::{SettingsTab, WeavrApp};
use crate::model::effects::BlendMode;
use crate::model::layout::{normalize_deg, FitMode, Rect};
use crate::model::{Canvas, LayerId};
use crate::output::StreamState;

/// Short summary for a closed "Crop & shape" section.
pub fn shape_summary(l: &crate::model::Layer, c: Canvas) -> String {
    let r = l.transform(c).rect;
    let radii = l.radii();
    let circle = (r.w - r.h).abs() < 1.0 && radii.iter().all(|x| (*x - r.w * 0.5).abs() < 1.0);
    let mut parts = Vec::new();
    if circle {
        parts.push("Circle".to_string());
    } else if radii.iter().any(|x| *x > 0.0) {
        parts.push(format!("{:.0} px corners", radii[0]));
    }
    if !l.crop.is_zero() {
        parts.push("Cropped".into());
    }
    if parts.is_empty() {
        "None".into()
    } else {
        parts.join(" · ")
    }
}

/// Short summary for a closed "Source" section: the file for file-backed
/// sources, the URL host for pages, otherwise the source's status.
pub fn source_summary(kind: &crate::model::SourceKind, status: &str) -> String {
    use crate::model::SourceKind as K;
    let file = |p: &str| std::path::Path::new(p).file_name().map(|f| f.to_string_lossy().to_string());
    let picked = match kind {
        K::Image { path } | K::MediaFile { path, .. } => file(path),
        K::Browser(b) => Some(
            b.url
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_start_matches("file://")
                .split('/')
                .next_back()
                .unwrap_or_default()
                .to_string(),
        )
        .filter(|s| !s.is_empty()),
        _ => None,
    };
    if status.starts_with("Error") {
        return status.to_string();
    }
    picked.unwrap_or_else(|| status.to_string())
}

/// Short summary for a closed "Style" section.
pub fn style_summary(l: &crate::model::Layer) -> String {
    let mut s = format!("{:.0}%", l.opacity * 100.0);
    if l.blend != BlendMode::Normal {
        s.push_str(&format!(" · {}", l.blend.label()));
    }
    if l.flip_h || l.flip_v {
        s.push_str(" · Flipped");
    }
    s
}

impl WeavrApp {
    pub(super) fn inspector_ui(&mut self, ui: &mut egui::Ui) {
        self.outputs_ui(ui);
        ui.add_space(theme::sp::XS);
        ui.horizontal(|ui| {
            ui.add_space(theme::sp::S);
            ui.set_width(ui.available_width() - theme::sp::S);
            theme::hairline(ui);
        });
        let scene_id = self.edit_scene_id();
        let selected = scene_id.and_then(|s| self.selected_layer.filter(|l| self.project.scene(s).and_then(|sc| sc.layer(*l)).is_some()).map(|l| (s, l)));
        egui::ScrollArea::vertical().id_salt("inspector").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| match selected {
                Some((scene, lid)) => self.layer_inspector_ui(ui, scene, lid),
                None => {
                    ui.add_space(theme::sp::XL);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(icon::CURSOR_CLICK).size(theme::font::ICON_HERO).color(theme::TEXT_FAINT));
                        ui.add_space(theme::sp::S);
                        ui.label(RichText::new("Select a layer to edit it").color(theme::TEXT_DIM));
                        ui.label(
                            RichText::new("Click it on the canvas or in Layers.\nAlt-click cycles through stacked layers.")
                                .size(theme::font::CAPTION)
                                .color(theme::TEXT_FAINT),
                        );
                    });
                }
            });
        });
    }

    /// Meld-style Outputs: each destination, recording and the virtual
    /// camera as a row with a switch.
    fn outputs_ui(&mut self, ui: &mut egui::Ui) {
        let mut gear = None;
        theme::panel_header(ui, "Outputs", |ui| {
            gear = Some(theme::icon_button_small(ui, icon::GEAR_SIX, false).on_hover_text("Manage destinations"));
        });
        if gear.is_some_and(|g| g.clicked()) {
            self.show_settings = true;
            self.settings_tab = SettingsTab::Destinations;
        }
        let dests = self.settings.destinations.clone();
        ui.spacing_mut().item_spacing.y = 0.0;
        for d in dests {
            let state = self.engine.outputs.stream_state(d.id);
            ui.horizontal(|ui| {
                ui.set_min_height(theme::size::ROW + 2.0);
                ui.add_space(theme::sp::S);
                let (dot, tip) = match &state {
                    Some(StreamState::Live) => (theme::LIVE, "Live".to_string()),
                    Some(StreamState::Reconnecting { attempt, error, .. }) => (theme::WARN, format!("Reconnecting (attempt {attempt}): {error}")),
                    Some(StreamState::Failed { error }) => (theme::WARN, format!("Failed: {error}")),
                    None => (theme::TEXT_DIM, "Off".to_string()),
                };
                ui.label(RichText::new(icon::BROADCAST).size(theme::font::ICON_DENSE).color(dot)).on_hover_text(tip);
                ui.add(egui::Label::new(RichText::new(&d.name).color(theme::TEXT)).truncate());
                ui.label(RichText::new(d.canvas.label()).size(theme::font::CAPTION).color(theme::TEXT_FAINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(theme::sp::S);
                    let mut on = state.is_some();
                    if theme::toggle_switch(ui, &mut on).on_hover_text(if on { "Stop this destination" } else { "Go live on this destination" }).changed() {
                        if on {
                            if let Err(e) = self.start_destination(d.id) {
                                self.toast(e);
                            }
                        } else {
                            self.engine.outputs.stop_stream(d.id);
                        }
                    }
                    if matches!(state, Some(StreamState::Reconnecting { .. }))
                        && theme::icon_button(ui, icon::ARROW_CLOCKWISE, false).on_hover_text("Retry now").clicked()
                    {
                        self.engine.outputs.retry_now(d.id);
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.set_min_height(theme::size::ROW + 2.0);
            ui.add_space(theme::sp::S);
            let on_now = self.engine.outputs.virtual_camera().is_some();
            ui.label(RichText::new(icon::WEBCAM).size(theme::font::ICON_DENSE).color(if on_now { theme::ACCENT_TEXT } else { theme::TEXT_DIM }));
            ui.label("Virtual Camera");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(theme::sp::S);
                let mut on = on_now;
                if theme::toggle_switch(ui, &mut on).on_hover_text("Send the canvas to a v4l2loopback camera").changed() {
                    let _ = self.toggle_virtual_camera();
                }
            });
        });
        // Add a destination: a quiet accent link row.
        ui.horizontal(|ui| {
            ui.set_min_height(theme::size::ROW + 2.0);
            ui.add_space(theme::sp::S);
            let r = ui.add(egui::Label::new(RichText::new(format!("{}  Add Destination…", icon::PLUS)).color(theme::ACCENT_TEXT)).sense(egui::Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Twitch, YouTube, Kick or any RTMP/SRT server").clicked() {
                self.show_settings = true;
                self.settings_tab = SettingsTab::Destinations;
            }
        });
    }

    fn layer_inspector_ui(&mut self, ui: &mut egui::Ui, scene_id: uuid::Uuid, lid: LayerId) {
        let short = self.short_side();
        let Some(layer) = self.project.scene(scene_id).and_then(|s| s.layer(lid)).cloned() else { return };
        let source_id = layer.source;
        let kind = self.project.source(source_id).map(|s| s.kind.clone());

        // Header: swatch, name, type and how many layers use the source.
        let users = self.project.scenes.iter().flat_map(|s| &s.layers).filter(|l| l.source == source_id).count();
        let (head, head_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::hover());
        {
            let sw = egui::Rect::from_min_size(egui::pos2(head.left(), head.center().y - 10.0), egui::vec2(32.0, 20.0));
            let p = ui.painter();
            let fill = match &kind {
                Some(crate::model::SourceKind::Color { color, .. }) => egui::Color32::from_rgb(color.0[0], color.0[1], color.0[2]),
                _ => theme::CONTROL,
            };
            p.rect_filled(sw, theme::radius::SMALL, fill);
            p.rect_stroke(sw, theme::radius::SMALL, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)), egui::StrokeKind::Inside);
            if !matches!(kind, Some(crate::model::SourceKind::Color { .. })) {
                let g = kind.as_ref().map(icon_for).unwrap_or(icon::QUESTION);
                p.text(sw.center(), egui::Align2::CENTER_CENTER, g, theme::font::icon(theme::font::ICON_SMALL), theme::TEXT_DIM);
            }
            let multi = self.multi_selected.len();
            let right = if multi > 1 {
                let g = p.layout_no_wrap(format!("{multi} selected"), theme::font::caption(), theme::TEXT_DIM);
                let w = g.size().x;
                p.galley(egui::pos2(head.right() - w, head.center().y - g.size().y * 0.5), g, theme::TEXT_DIM);
                w + theme::sp::S
            } else {
                0.0
            };
            let text_x = sw.right() + theme::sp::M;
            let max_w = head.right() - text_x - right;
            let name = theme::truncated(ui, &layer.name, theme::font::headline(), theme::TEXT, max_w);
            p.galley(egui::pos2(text_x, head.center().y - 15.0), name, theme::TEXT);
            if let Some(k) = &kind {
                let sub = if users > 1 { format!("{} · used by {users} layers", k.type_label()) } else { k.type_label().to_string() };
                let g = theme::truncated(ui, &sub, theme::font::caption(), theme::TEXT_DIM, max_w);
                p.galley(egui::pos2(text_x, head.center().y + 2.0), g, theme::TEXT_DIM);
            }
        }
        if users > 1 {
            head_resp.on_hover_text("Source settings are shared by every layer that uses this source");
        }
        theme::hairline(ui);

        // --- Source ------------------------------------------------------------
        let status = self.engine.sources.status(source_id).map(|s| s.label()).unwrap_or_else(|| "Stopped".into());
        let summary = kind.as_ref().map(|k| source_summary(k, &status)).unwrap_or(status);
        theme::section(ui, "insp-source", "Source", &summary, false, |ui| {
            self.source_editor_ui(ui, source_id);
        });

        // --- Transform -----------------------------------------------------------
        let mut l = layer.clone();
        let c = self.edit_canvas;
        let (cw, ch) = c.size(short);
        let summary = {
            let r = l.transform(c).rect;
            format!("{:.0}×{:.0}", r.w, r.h)
        };
        let mut copy_other = false;
        theme::section(ui, "insp-transform", "Transform", &summary, true, |ui| {
            // Two equal columns after the label column.
            let col = ((ui.available_width() - theme::size::LABEL_COL - 2.0 * theme::sp::S) / 2.0).floor();
            let full = col * 2.0 + theme::sp::S;
            theme::row(ui, "Canvas", |ui| {
                let segs = [
                    theme::Segment::new(Canvas::Landscape, "Landscape").tip("Each canvas has its own placement"),
                    theme::Segment::new(Canvas::Portrait, "Portrait").tip("Each canvas has its own placement"),
                ];
                theme::segmented(ui, "insp-canvas", &mut self.edit_canvas, &segs, Some(full));
            });
            let c = self.edit_canvas;
            let t = l.transform_mut(c);
            theme::row(ui, "Position", |ui| {
                theme::num_field(ui, &mut t.rect.x, "X", "", 1.0, -16384.0..=16384.0, 0, col);
                theme::num_field(ui, &mut t.rect.y, "Y", "", 1.0, -16384.0..=16384.0, 0, col);
            });
            theme::row(ui, "Size", |ui| {
                theme::num_field(ui, &mut t.rect.w, "W", "", 1.0, 1.0..=16384.0, 0, col);
                theme::num_field(ui, &mut t.rect.h, "H", "", 1.0, 1.0..=16384.0, 0, col);
            });
            theme::row(ui, "Rotation", |ui| {
                let mut deg = t.rotation;
                if theme::num_field(ui, &mut deg, "°", "", 0.5, -180.0..=180.0, 1, col).changed() {
                    t.rotation = normalize_deg(deg);
                }
                if theme::icon_button(ui, icon::ARROW_CLOCKWISE, false).on_hover_text("Rotate 90°").clicked() {
                    t.rotation = normalize_deg(t.rotation + 90.0);
                }
                if t.rotation != 0.0 && theme::icon_button(ui, icon::ARROW_COUNTER_CLOCKWISE, false).on_hover_text("Reset rotation").clicked() {
                    t.rotation = 0.0;
                }
            });
            theme::row(ui, "Fit", |ui| {
                let segs: Vec<theme::Segment<'_, FitMode>> = FitMode::ALL.iter().map(|m| theme::Segment::new(*m, m.label())).collect();
                theme::segmented(ui, "insp-fit", &mut t.fit, &segs, Some(full));
            });
            theme::row(ui, "Visible", |ui| {
                theme::toggle_switch(ui, &mut l.on_canvas[c.index()]).on_hover_text("Show this layer on this canvas");
                ui.label(RichText::new(format!("On {}", c.label())).font(theme::font::callout()).color(theme::TEXT_DIM));
            });
            let t = l.transform_mut(c);
            theme::row(ui, "Arrange", |ui| {
                if theme::icon_button(ui, icon::ARROWS_OUT, false).on_hover_text("Fill the whole canvas").clicked() {
                    t.rect = Rect::new(0.0, 0.0, cw as f32, ch as f32);
                }
                if theme::icon_button(ui, icon::CROSSHAIR, false).on_hover_text("Center on the canvas").clicked() {
                    t.rect.x = (cw as f32 - t.rect.w) * 0.5;
                    t.rect.y = (ch as f32 - t.rect.h) * 0.5;
                }
                if theme::icon_button(ui, icon::SWAP, false).on_hover_text("Copy this placement to the other canvas (scaled)").clicked() {
                    copy_other = true;
                }
            });
        });
        if copy_other {
            let other = if c == Canvas::Landscape { Canvas::Portrait } else { Canvas::Landscape };
            let (ow, oh) = other.size(short);
            let (sx, sy) = (ow as f32 / cw as f32, oh as f32 / ch as f32);
            let s = sx.min(sy);
            let src = *l.transform(c);
            let o = l.transform_mut(other);
            o.fit = src.fit;
            o.rect = Rect::new(src.rect.x * sx, src.rect.y * sy, src.rect.w * s, src.rect.h * s);
            o.rotation = src.rotation;
        }

        // --- Crop & shape --------------------------------------------------------
        let mut want_circle = false;
        let summary = shape_summary(&l, self.edit_canvas);
        theme::section(ui, "insp-shape", "Crop & shape", &summary, false, |ui| {
            let c = self.edit_canvas;
            theme::row(ui, "Shape", |ui| {
                let t = l.transform_mut(c);
                if ui.button(format!("{} Square", icon::SQUARE)).on_hover_text("Square box, content fills it").clicked() {
                    *t = crop_preset(*t, CropPreset::Square);
                }
                if ui.button(format!("{} Circle", icon::CIRCLE)).clicked() {
                    *t = crop_preset(*t, CropPreset::Square);
                    want_circle = true;
                }
            });
            theme::row(ui, "", |ui| {
                let t = l.transform_mut(c);
                if ui.button("9:16").on_hover_text("Vertical box, content fills it").clicked() {
                    *t = crop_preset(*t, CropPreset::Vertical);
                }
                if ui.button("16:9").on_hover_text("Wide box, content fills it").clicked() {
                    *t = crop_preset(*t, CropPreset::Wide);
                }
            });
            let mut per_corner = l.corner_radii.is_some();
            theme::row(ui, "Corners", |ui| {
                if per_corner {
                    ui.label(RichText::new("per corner").size(theme::font::CAPTION).color(theme::TEXT_DIM));
                } else {
                    ui.add(egui::Slider::new(&mut l.corner_radius, 0.0..=540.0).suffix(" px").clamping(egui::SliderClamping::Never));
                }
            });
            theme::row(ui, "", |ui| {
                if ui.checkbox(&mut per_corner, "Separate corners").on_hover_text("Tip: Alt-drag a corner on the canvas").changed() {
                    l.corner_radii = if per_corner { Some([l.corner_radius; 4]) } else { None };
                    if let Some(r) = l.corner_radii {
                        l.corner_radius = r[0];
                    }
                }
            });
            if let Some(r) = &mut l.corner_radii {
                for (pair, names) in [([0usize, 1usize], ["↖", "↗"]), ([3, 2], ["↙", "↘"])] {
                    theme::row(ui, "", |ui| {
                        for (i, n) in pair.iter().zip(names) {
                            ui.add(DragValue::new(&mut r[*i]).speed(1.0).range(0.0..=4096.0).prefix(format!("{n} ")).suffix(" px"));
                        }
                    });
                }
            }
            ui.add_space(theme::sp::XS);
            theme::heading(ui, "Crop (source pixels)");
            theme::row(ui, "Left / Right", |ui| {
                ui.add(DragValue::new(&mut l.crop.left).speed(1.0).range(0.0..=8192.0));
                ui.add(DragValue::new(&mut l.crop.right).speed(1.0).range(0.0..=8192.0));
            });
            theme::row(ui, "Top / Bottom", |ui| {
                ui.add(DragValue::new(&mut l.crop.top).speed(1.0).range(0.0..=8192.0));
                ui.add(DragValue::new(&mut l.crop.bottom).speed(1.0).range(0.0..=8192.0));
            });
            if !l.crop.is_zero() {
                theme::row(ui, "", |ui| {
                    if ui.button(format!("{} Reset crop", icon::ARROW_COUNTER_CLOCKWISE)).clicked() {
                        l.crop = Default::default();
                    }
                });
            }
        });
        if want_circle {
            let r = l.transform(self.edit_canvas).rect;
            l.corner_radii = None;
            l.corner_radius = r.w.min(r.h) * 0.5;
        }

        // --- Style ---------------------------------------------------------------
        let summary = style_summary(&l);
        theme::section(ui, "insp-style", "Style", &summary, false, |ui| {
            theme::row(ui, "Opacity", |ui| {
                let mut pct = l.opacity * 100.0;
                if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix(" %")).changed() {
                    l.opacity = pct / 100.0;
                }
            });
            theme::row(ui, "Blend", |ui| {
                egui::ComboBox::from_id_salt(("blend", lid)).selected_text(l.blend.label()).width(150.0).show_ui(ui, |ui| {
                    for m in BlendMode::ALL {
                        ui.selectable_value(&mut l.blend, m, m.label());
                    }
                });
            });
            theme::row(ui, "Flip", |ui| {
                ui.toggle_value(&mut l.flip_h, format!("{} Horizontal", icon::FLIP_HORIZONTAL));
                ui.toggle_value(&mut l.flip_v, format!("{} Vertical", icon::FLIP_VERTICAL));
            });
        });
        if l != layer {
            if let Some(dst) = self.project.scene_mut(scene_id).and_then(|s| s.layer_mut(lid)) {
                *dst = l.clone();
                self.touch();
            }
        }

        // --- Effects -------------------------------------------------------------
        let n = layer.effects.len();
        let summary = match n {
            0 => "None".to_string(),
            1 => layer.effects[0].kind.label().to_string(),
            n => format!("{n} effects"),
        };
        theme::section(ui, "insp-effects", "Effects", &summary, n > 0, |ui| self.effects_card_ui(ui, scene_id, lid));

        ui.add_space(theme::sp::S);
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new(RichText::new(format!("{}  Delete layer", icon::TRASH)).color(theme::LIVE)).frame(false))
                .on_hover_text("Delete")
                .clicked()
            {
                self.delete_selected_layer();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn summaries() {
        let mut l = crate::model::Layer::new("cam", Uuid::new_v4(), 1080);
        assert_eq!(shape_summary(&l, Canvas::Landscape), "None");
        assert_eq!(style_summary(&l), "100%");
        l.transform_mut(Canvas::Landscape).rect = Rect::new(0.0, 0.0, 400.0, 400.0);
        l.corner_radius = 200.0;
        assert_eq!(shape_summary(&l, Canvas::Landscape), "Circle");
        l.corner_radius = 24.0;
        l.crop.left = 10.0;
        assert_eq!(shape_summary(&l, Canvas::Landscape), "24 px corners · Cropped");
        l.opacity = 0.5;
        l.blend = BlendMode::Screen;
        assert_eq!(style_summary(&l), "50% · Screen");
        let img = crate::model::SourceKind::Image { path: "/a/b/camera.png".into() };
        assert_eq!(source_summary(&img, "Live"), "camera.png");
        assert_eq!(source_summary(&img, "Error: gone"), "Error: gone");
        let none = crate::model::SourceKind::Image { path: String::new() };
        assert_eq!(source_summary(&none, "Stopped"), "Stopped");
    }
}
