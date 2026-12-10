//! Center: Landscape and Portrait canvases side by side, with selection,
//! move/resize handles and snapping.

use egui::{Color32, Pos2, RichText, Sense, Stroke, StrokeKind};

use super::theme::{self, icon};
use super::{DragState, WeavrApp};
use crate::model::layout::{self, Handle, Rect, ViewMapping};
use crate::model::Canvas;

fn to_egui(r: &Rect) -> egui::Rect {
    egui::Rect::from_min_size(Pos2::new(r.x, r.y), egui::vec2(r.w, r.h))
}

/// Split the available width between the visible canvases so both share one height.
pub fn split_regions(avail: Rect, sizes: &[(Canvas, (u32, u32))], gap: f32) -> Vec<(Canvas, Rect)> {
    if sizes.is_empty() {
        return vec![];
    }
    let aspect_sum: f32 = sizes.iter().map(|(_, (w, h))| *w as f32 / *h as f32).sum();
    let usable_w = (avail.w - gap * (sizes.len() as f32 - 1.0)).max(1.0);
    let h = (usable_w / aspect_sum).min(avail.h);
    let total_w = h * aspect_sum + gap * (sizes.len() as f32 - 1.0);
    let mut x = avail.x + (avail.w - total_w) * 0.5;
    let y = avail.y + (avail.h - h) * 0.5;
    sizes
        .iter()
        .map(|(c, (w, hh))| {
            let cw = h * *w as f32 / *hh as f32;
            let r = Rect::new(x, y, cw, h);
            x += cw + gap;
            (*c, r)
        })
        .collect()
}

/// Corner index (tl, tr, br, bl) for a corner handle.
fn corner_index(h: Handle) -> Option<usize> {
    match h {
        Handle::TopLeft => Some(0),
        Handle::TopRight => Some(1),
        Handle::BottomRight => Some(2),
        Handle::BottomLeft => Some(3),
        _ => None,
    }
}

/// New radius for one corner when Alt-dragging its handle: the drag along
/// the corner's inward diagonal (in the box's own frame) adds to the radius.
pub fn corner_radius_drag(h: Handle, start_radius: f32, ldx: f32, ldy: f32, max: f32) -> f32 {
    let (sx, sy) = match h {
        Handle::TopLeft => (1.0, 1.0),
        Handle::TopRight => (-1.0, 1.0),
        Handle::BottomRight => (-1.0, -1.0),
        Handle::BottomLeft => (1.0, -1.0),
        _ => return start_radius,
    };
    let inward = (ldx * sx + ldy * sy) / std::f32::consts::SQRT_2;
    (start_radius + inward).clamp(0.0, max.max(0.0))
}

fn cursor_for(h: Handle, rotation: f32) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    let base = match h {
        Handle::Body => return C::Move,
        Handle::Rotate => return C::Grab,
        Handle::Right | Handle::Left => 0.0,
        Handle::TopRight | Handle::BottomLeft => 45.0,
        Handle::Top | Handle::Bottom => 90.0,
        Handle::TopLeft | Handle::BottomRight => 135.0,
    };
    // Screen angle of the resize axis, folded into 0..180.
    let a = (base - rotation).rem_euclid(180.0);
    match ((a + 22.5) / 45.0) as i32 % 4 {
        0 => C::ResizeHorizontal,
        1 => C::ResizeNeSw,
        2 => C::ResizeVertical,
        _ => C::ResizeNwSe,
    }
}

/// Which canvases the centre shows (the canvas toolbar's segmented control).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasShow {
    Landscape,
    Portrait,
    Both,
}

impl CanvasShow {
    pub fn from_flags(landscape: bool, portrait: bool) -> Self {
        match (landscape, portrait) {
            (true, false) => Self::Landscape,
            (false, true) => Self::Portrait,
            _ => Self::Both,
        }
    }
    pub fn flags(self) -> (bool, bool) {
        match self {
            Self::Landscape => (true, false),
            Self::Portrait => (false, true),
            Self::Both => (true, true),
        }
    }
}

/// Fixed zoom steps offered next to "Fit" (screen px per canvas px).
pub const ZOOM_STEPS: [f32; 3] = [0.25, 0.5, 1.0];

/// The canvas mapping for a zoom: None fits the region; a fixed zoom is
/// used only while it fits, so the canvas never spills over the panels.
pub fn zoomed(region: Rect, cw: f32, ch: f32, zoom: Option<f32>) -> ViewMapping {
    let fit = ViewMapping::fit(region, cw, ch);
    match zoom {
        Some(z) if z < fit.scale() => {
            let (w, h) = (cw * z, ch * z);
            ViewMapping::fit(Rect::new(region.x + (region.w - w) * 0.5, region.y + (region.h - h) * 0.5, w, h), cw, ch)
        }
        _ => fit,
    }
}

/// Label of the zoom popup button.
pub fn zoom_label(zoom: Option<f32>, fit_scale: f32) -> String {
    match zoom {
        Some(z) if z < fit_scale => format!("{:.0}%", z * 100.0),
        _ => "Fit".to_string(),
    }
}

impl WeavrApp {
    pub(super) fn preview_ui(&mut self, ui: &mut egui::Ui) {
        // Canvas toolbar: which canvases are shown (segmented), and at the
        // right the zoom popup and the help tip.
        if !self.settings.ui.show_landscape && !self.settings.ui.show_portrait {
            self.settings.ui.show_landscape = true;
            self.settings.ui.show_portrait = true;
        }
        let fit_scale = ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::unique("weavr-fit-scale"))).unwrap_or(1.0);
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            let mut show = CanvasShow::from_flags(self.settings.ui.show_landscape, self.settings.ui.show_portrait);
            let segs = [
                theme::Segment::new(CanvasShow::Landscape, "Landscape").glyph(icon::RECTANGLE).tip("Show only the 16:9 canvas"),
                theme::Segment::new(CanvasShow::Portrait, "Portrait").glyph(icon::DEVICE_MOBILE).tip("Show only the 9:16 canvas"),
                theme::Segment::new(CanvasShow::Both, "Both").tip("Show both canvases side by side"),
            ];
            if theme::segmented(ui, "canvas-show", &mut show, &segs, None).changed() {
                (self.settings.ui.show_landscape, self.settings.ui.show_portrait) = show.flags();
                self.touch();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::icon_button(ui, icon::QUESTION, false).on_hover_text(
                    "Drag to move · drag a handle to resize\nShift: free resize · 15° rotation steps\nAlt-drag a corner: corner radius\nAlt-click: select the layer underneath\nCtrl+C / Ctrl+V: copy and paste layers\nCtrl+Z / Ctrl+Shift+Z: undo / redo\nCtrl+1…9: switch scenes",
                );
                let label = zoom_label(self.canvas_zoom, fit_scale);
                let r = theme::popup_button(ui, &label, true).on_hover_text("Canvas zoom");
                egui::Popup::menu(&r).width(170.0).show(|ui| {
                    if ui.selectable_label(self.canvas_zoom.is_none(), "Fit to window").clicked() {
                        self.canvas_zoom = None;
                        ui.close();
                    }
                    for z in ZOOM_STEPS {
                        let fits = z <= fit_scale + 1e-3;
                        let item = ui.add_enabled(fits, egui::Button::selectable(self.canvas_zoom == Some(z), format!("{:.0}%", z * 100.0)));
                        let item = if fits { item } else { item.on_disabled_hover_text("The window is too small for this zoom") };
                        if item.clicked() {
                            self.canvas_zoom = Some(z);
                            ui.close();
                        }
                    }
                });
            });
        });
        ui.add_space(theme::sp::XS);

        let avail = ui.available_rect_before_wrap();
        // 24 px under the canvases for their captions
        let avail = Rect::new(avail.min.x, avail.min.y, avail.width(), (avail.height() - 24.0).max(40.0));
        let mut shown = Vec::new();
        if self.settings.ui.show_landscape {
            shown.push((Canvas::Landscape, self.settings.canvas_size(Canvas::Landscape)));
        }
        if self.settings.ui.show_portrait {
            shown.push((Canvas::Portrait, self.settings.canvas_size(Canvas::Portrait)));
        }
        if shown.is_empty() {
            return;
        }
        let textures = *self.engine.preview_textures.lock();
        if self.studio {
            let staged_tex = *self.engine.staged_textures.lock();
            let bar = 40.0;
            let row_h = ((avail.h - bar) * 0.5).max(40.0);
            let top = Rect::new(avail.x, avail.y, avail.w, row_h);
            let mid = Rect::new(avail.x, avail.y + row_h, avail.w, bar);
            let bottom = Rect::new(avail.x, avail.y + row_h + bar, avail.w, row_h);
            let mut fit = f32::INFINITY;
            for (canvas, region) in split_regions(top, &shown, 16.0) {
                let (cw, ch) = self.settings.canvas_size(canvas);
                let map = zoomed(region, cw as f32, ch as f32, self.canvas_zoom);
                fit = fit.min(ViewMapping::fit(region, cw as f32, ch as f32).scale());
                self.canvas_ui(ui, canvas, map, staged_tex[canvas.index()], true, "PREVIEW");
            }
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("weavr-fit-scale"), fit));
            self.studio_bar_ui(ui, mid);
            for (canvas, region) in split_regions(bottom, &shown, 16.0) {
                let (cw, ch) = self.settings.canvas_size(canvas);
                let map = zoomed(region, cw as f32, ch as f32, self.canvas_zoom);
                self.canvas_ui(ui, canvas, map, textures[canvas.index()], false, "PROGRAM");
            }
        } else {
            let mut fit = f32::INFINITY;
            for (canvas, region) in split_regions(avail, &shown, 16.0) {
                let (cw, ch) = self.settings.canvas_size(canvas);
                let map = zoomed(region, cw as f32, ch as f32, self.canvas_zoom);
                fit = fit.min(ViewMapping::fit(region, cw as f32, ch as f32).scale());
                self.canvas_ui(ui, canvas, map, textures[canvas.index()], true, "");
            }
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("weavr-fit-scale"), fit));
        }
        let area = egui::Rect::from_min_size(Pos2::new(avail.x, avail.y), egui::vec2(avail.w, avail.h));
        if self.show_welcome() {
            self.welcome_ui(ui, area);
        }
        ui.allocate_rect(area, Sense::hover());
    }

    /// The strip between Preview and Program in Studio mode.
    fn studio_bar_ui(&mut self, ui: &mut egui::Ui, r: Rect) {
        let rect = to_egui(&r);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let staged = self.staged_scene.and_then(|id| self.project.scene(id)).map(|s| s.name.clone()).unwrap_or_default();
        let live = self.project.active().map(|s| s.name.clone()).unwrap_or_default();
        child.add_space((rect.width() * 0.5 - 260.0).max(0.0));
        child.label(RichText::new(format!("{}  {staged}", icon::EYE)).color(theme::TALLY));
        child.add_space(theme::sp::M);
        let busy = self.engine.transition_running();
        let label = format!("Transition · {}", self.project.transition.kind.label());
        child.add_enabled_ui(!busy, |ui| {
            if theme::primary_button(ui, icon::ARROW_FAT_LINES_DOWN, &label, theme::size::TOOLBAR_BUTTON, theme::ACCENT)
                .on_hover_text("Send the preview live   Enter")
                .clicked()
            {
                self.studio_transition();
            }
        });
        child.add_space(theme::sp::M);
        child.label(RichText::new(format!("{}  {live}", icon::BROADCAST)).color(theme::LIVE));
    }

    fn canvas_ui(&mut self, ui: &mut egui::Ui, canvas: Canvas, map: ViewMapping, tex: Option<egui::TextureId>, interactive: bool, tag: &str) {
        let screen = to_egui(&map.screen);
        let id = ui.scope_id().with(("canvas", canvas, tag));
        let sense = if interactive { Sense::click_and_drag() } else { Sense::hover() };
        let resp = ui.interact(screen, id, sense);
        let painter = ui.painter_at(screen.expand(40.0));
        painter.rect_filled(screen, 0, Color32::BLACK);
        if let Some(t) = tex {
            painter.image(t, screen, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        } else {
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, "Starting GPU…", theme::font::body(), theme::TEXT_DIM);
        }
        let (border, width) = match tag {
            "PROGRAM" => (theme::LIVE, 2.0),
            "PREVIEW" => (theme::TALLY, 2.0),
            _ => (Color32::from_white_alpha(16), 1.0),
        };
        painter.rect_stroke(screen, 0, Stroke::new(width, border), StrokeKind::Outside);
        // Caption: name in secondary, size and rate in tertiary.
        let (name, name_col) = match tag {
            "PROGRAM" => (format!("Program · {}", canvas.label()), theme::LIVE),
            "PREVIEW" => (format!("Preview · {}", canvas.label()), theme::TALLY),
            _ => (canvas.label().to_string(), theme::TEXT_DIM),
        };
        let mut job = egui::text::LayoutJob::default();
        job.append(&name, 0.0, egui::TextFormat::simple(theme::font::caption(), name_col));
        job.append(
            &format!("   {} × {} · {} fps", map.canvas_w as u32, map.canvas_h as u32, self.settings.video.fps),
            0.0,
            egui::TextFormat::simple(theme::font::caption(), theme::TEXT_FAINT),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(screen.width().max(60.0));
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        painter.galley(screen.left_bottom() + egui::vec2(0.0, 8.0), g, theme::TEXT_DIM);
        if !interactive {
            return;
        }
        let Some(scene_id) = self.edit_scene_id() else { return };

        let scale = map.scale().max(1e-3);
        let tol = 9.0 / scale; // handle hit radius in canvas px
        let rot_offset = 26.0 / scale; // rotate knob distance above the top edge
        let pointer = ui.ctx().pointer_interact_pos().or_else(|| ui.ctx().pointer_hover_pos());
        let to_canvas = |p: Pos2| map.to_canvas(p.x, p.y);
        let to_screen = |(x, y): (f32, f32)| {
            let (sx, sy) = map.to_screen(x, y);
            Pos2::new(sx, sy)
        };

        // Start a drag. Hit-test where the button went down, not where the
        // pointer is now: on a slow frame it may already have left a small
        // handle (rotate knob, corners).
        if resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
            if let (Some(p), Some(scene)) = (origin, self.project.scene(scene_id)) {
                let (cx, cy) = to_canvas(p);
                let mut start = None;
                if let Some(sel) = self.selected_layer.and_then(|l| scene.layer(l)) {
                    if sel.shown_on(canvas) && !sel.locked {
                        if let Some(h) = layout::hit_handle_rotated(sel.transform(canvas), cx, cy, tol, rot_offset) {
                            start = Some((sel.id, h));
                        }
                    }
                }
                if start.is_none() {
                    if let Some(lid) = scene.pick(canvas, cx, cy, self.selected_layer, false) {
                        start = Some((lid, Handle::Body));
                    }
                }
                if let Some((layer, handle)) = start {
                    let l = scene.layer(layer).unwrap();
                    let t = *l.transform(canvas);
                    let alt = ui.input(|i| i.modifiers.alt);
                    // Multi-select: dragging a selected layer's body moves the whole selection.
                    let others: Vec<(crate::model::LayerId, Rect)> = if handle == Handle::Body && self.multi_selected.contains(&layer) {
                        self.multi_selected
                            .iter()
                            .filter(|id| **id != layer)
                            .filter_map(|id| scene.layer(*id).map(|o| (*id, o.transform(canvas).rect)))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if !self.multi_selected.contains(&layer) {
                        self.multi_selected.clear();
                    }
                    self.selected_layer = Some(layer);
                    self.edit_canvas = canvas;
                    self.drag = Some(DragState {
                        canvas,
                        layer,
                        handle,
                        start_rect: t.rect,
                        start_pointer: (cx, cy),
                        start_rotation: t.rotation,
                        start_radii: l.radii(),
                        radius_mode: alt && handle.is_corner(),
                        others,
                    });
                }
            }
        }
        // Continue the drag.
        if resp.dragged() {
            if let (Some(d), Some(p)) = (self.drag.clone(), pointer) {
                if d.canvas == canvas {
                    let (cx, cy) = to_canvas(p);
                    let (dx, dy) = (cx - d.start_pointer.0, cy - d.start_pointer.1);
                    let shift = ui.input(|i| i.modifiers.shift);
                    let no_snap = ui.input(|i| i.modifiers.alt);
                    if let Some(sc) = self.project.scene_mut(scene_id) {
                        if d.radius_mode {
                            if let (Some(i), Some(l)) = (corner_index(d.handle), sc.layer_mut(d.layer)) {
                                let (ldx, ldy) = layout::rotate_about(dx, dy, (0.0, 0.0), -d.start_rotation);
                                let max = d.start_rect.w.min(d.start_rect.h) * 0.5;
                                let mut radii = d.start_radii;
                                radii[i] = corner_radius_drag(d.handle, d.start_radii[i], ldx, ldy, max);
                                l.corner_radii = Some(radii);
                            }
                        } else if d.handle == Handle::Rotate {
                            if let Some(l) = sc.layer_mut(d.layer) {
                                let c = d.start_rect.center();
                                l.transform_mut(canvas).rotation = layout::rotation_from_drag(c, d.start_pointer, (cx, cy), d.start_rotation, shift);
                            }
                        } else {
                            let mut r = layout::drag_handle_rotated(&d.start_rect, d.start_rotation, d.handle, dx, dy, !shift, 8.0);
                            if d.handle == Handle::Body && !no_snap {
                                r = layout::snap_to_canvas(r, map.canvas_w, map.canvas_h, 10.0 / scale);
                            }
                            let (mx, my) = (r.x - d.start_rect.x, r.y - d.start_rect.y);
                            if let Some(l) = sc.layer_mut(d.layer) {
                                l.transform_mut(canvas).rect = r;
                            }
                            for (oid, orect) in &d.others {
                                if let Some(o) = sc.layer_mut(*oid).filter(|o| !o.locked) {
                                    let t = o.transform_mut(canvas);
                                    t.rect.x = orect.x + mx;
                                    t.rect.y = orect.y + my;
                                }
                            }
                        }
                    }
                    self.touch();
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.clicked() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
            if let (Some(p), Some(scene)) = (origin, self.project.scene(scene_id)) {
                let (cx, cy) = to_canvas(p);
                let cycle = ui.input(|i| i.modifiers.alt);
                let hit = scene.pick(canvas, cx, cy, self.selected_layer, cycle);
                let additive = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift);
                self.click_select(hit, additive);
                self.edit_canvas = canvas;
            }
        }

        // Overlays: hover outline, selection box and handles.
        let Some(scene) = self.project.scene(scene_id) else { return };
        let outline = |t: &crate::model::layout::Transform| -> Vec<Pos2> { t.corners().iter().map(|c| to_screen(*c)).collect() };
        if let Some(p) = pointer.filter(|p| screen.contains(*p)) {
            let (cx, cy) = to_canvas(p);
            if let Some(h) = scene.hit_test(canvas, cx, cy) {
                if Some(h) != self.selected_layer {
                    let pts = outline(scene.layer(h).unwrap().transform(canvas));
                    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.0, Color32::from_white_alpha(90))));
                }
            }
        }
        for id in &self.multi_selected {
            if Some(*id) == self.selected_layer {
                continue;
            }
            if let Some(l) = scene.layer(*id).filter(|l| l.shown_on(canvas)) {
                painter.add(egui::Shape::closed_line(outline(l.transform(canvas)), Stroke::new(1.0, theme::ACCENT_TEXT.linear_multiply(0.6))));
            }
        }
        if let Some(sel) = self.selected_layer.and_then(|l| scene.layer(l)) {
            if sel.shown_on(canvas) {
                let t = sel.transform(canvas);
                let col = if sel.locked { theme::WARN } else { theme::ACCENT_TEXT };
                painter.add(egui::Shape::closed_line(outline(t), Stroke::new(1.0, col)));
                if !sel.locked {
                    // Rotate knob above the top edge.
                    let (tcx, _) = t.rect.center();
                    let top = to_screen(t.to_world(tcx, t.rect.y));
                    let knob = to_screen(t.to_world(tcx, t.rect.y - rot_offset));
                    painter.line_segment([top, knob], Stroke::new(1.0, col));
                    painter.circle_filled(knob, 5.0, Color32::WHITE);
                    painter.circle_stroke(knob, 5.0, Stroke::new(1.0, col));
                    for h in Handle::CORNERS_AND_EDGES {
                        let (ax, ay) = h.anchor(&t.rect);
                        let c = to_screen(t.to_world(ax, ay));
                        let hr = egui::Rect::from_center_size(c, egui::vec2(7.0, 7.0));
                        painter.rect_filled(hr, 1, Color32::WHITE);
                        painter.rect_stroke(hr, 1, Stroke::new(1.0, theme::ACCENT), StrokeKind::Outside);
                    }
                    // Size tag (canvas pixels): inside the box along its bottom edge so it never
                    // covers the layer below; under the box only when the box is too small.
                    if t.rotation == 0.0 {
                        let label = format!("{:.0} × {:.0}", t.rect.w, t.rect.h);
                        let g = painter.layout_no_wrap(label, theme::font::micro(), Color32::WHITE);
                        let bottom = to_screen(t.to_world(t.rect.center().0, t.rect.y + t.rect.h));
                        let top = to_screen(t.to_world(t.rect.center().0, t.rect.y));
                        let left = to_screen(t.to_world(t.rect.x, t.rect.y));
                        let right = to_screen(t.to_world(t.rect.x + t.rect.w, t.rect.y));
                        let size = g.size() + egui::vec2(10.0, 2.0);
                        let fits_inside = bottom.y - top.y >= size.y + 30.0 && right.x - left.x >= size.x + 24.0;
                        let dy = if fits_inside { -(8.0 + size.y * 0.5) } else { 8.0 + 7.0 };
                        let tag = egui::Rect::from_center_size(bottom + egui::vec2(0.0, dy), size);
                        painter.rect_filled(tag, theme::radius::SMALL, theme::ACCENT);
                        painter.galley(tag.center() - g.size() * 0.5, g, Color32::WHITE);
                    }
                    if t.rotation != 0.0 && self.drag.as_ref().is_some_and(|d| d.handle == Handle::Rotate) {
                        painter.text(
                            knob + egui::vec2(10.0, -10.0),
                            egui::Align2::LEFT_BOTTOM,
                            format!("{:.0}°", t.rotation),
                            theme::font::caption(),
                            Color32::WHITE,
                        );
                    }
                }
            }
        }
        // Cursor feedback.
        if let Some(p) = pointer.filter(|p| screen.contains(*p)) {
            let (cx, cy) = to_canvas(p);
            let icon = self
                .selected_layer
                .and_then(|l| scene.layer(l))
                .filter(|l| l.shown_on(canvas) && !l.locked)
                .and_then(|l| layout::hit_handle_rotated(l.transform(canvas), cx, cy, tol, rot_offset).map(|h| (h, l.transform(canvas).rotation)))
                .map(|(h, rot)| cursor_for(h, rot));
            if let Some(icon) = icon {
                ui.ctx().set_cursor_icon(icon);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_drag_corner_radius() {
        // Dragging the top-left corner inward (down-right) grows its radius.
        let r = corner_radius_drag(Handle::TopLeft, 0.0, 10.0, 10.0, 50.0);
        assert!((r - 14.142).abs() < 1e-2, "{r}");
        // Bottom-right inward is up-left; clamped at the max.
        assert_eq!(corner_radius_drag(Handle::BottomRight, 40.0, -100.0, -100.0, 50.0), 50.0);
        assert_eq!(corner_radius_drag(Handle::TopRight, 5.0, 100.0, -100.0, 50.0), 0.0);
        assert_eq!(corner_radius_drag(Handle::Top, 5.0, 1.0, 1.0, 50.0), 5.0);
    }

    #[test]
    fn cursors_follow_rotation() {
        assert_eq!(cursor_for(Handle::Right, 0.0), egui::CursorIcon::ResizeHorizontal);
        assert_eq!(cursor_for(Handle::Right, 90.0), egui::CursorIcon::ResizeVertical);
        assert_eq!(cursor_for(Handle::TopLeft, 0.0), egui::CursorIcon::ResizeNwSe);
    }

    #[test]
    fn zoom_never_exceeds_fit() {
        let region = Rect::new(0.0, 0.0, 800.0, 450.0);
        let fit = zoomed(region, 1280.0, 720.0, None);
        assert!((fit.scale() - 0.625).abs() < 1e-4);
        let half = zoomed(region, 1280.0, 720.0, Some(0.5));
        assert!((half.scale() - 0.5).abs() < 1e-4);
        assert!((half.screen.x - 80.0).abs() < 1e-3, "centred: {}", half.screen.x);
        let full = zoomed(region, 1280.0, 720.0, Some(1.0));
        assert!((full.scale() - 0.625).abs() < 1e-4, "100% falls back to fit");
        assert_eq!(zoom_label(Some(1.0), 0.625), "Fit");
        assert_eq!(zoom_label(Some(0.5), 0.625), "50%");
        assert_eq!(zoom_label(None, 0.625), "Fit");
    }

    #[test]
    fn canvas_show_round_trips() {
        for s in [CanvasShow::Landscape, CanvasShow::Portrait, CanvasShow::Both] {
            let (l, p) = s.flags();
            assert_eq!(CanvasShow::from_flags(l, p), s);
        }
        assert_eq!(CanvasShow::from_flags(false, false), CanvasShow::Both);
    }

    #[test]
    fn regions_share_height_and_fit() {
        let avail = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let r = split_regions(avail, &[(Canvas::Landscape, (1920, 1080)), (Canvas::Portrait, (1080, 1920))], 10.0);
        assert_eq!(r.len(), 2);
        let (a, b) = (r[0].1, r[1].1);
        assert!((a.h - b.h).abs() < 1e-3);
        assert!(a.w + b.w + 10.0 <= 1000.0 + 1e-3);
        assert!((a.w / a.h - 16.0 / 9.0).abs() < 1e-3);
        assert!((b.x - (a.right() + 10.0)).abs() < 1e-3);
        // height-limited
        let r = split_regions(Rect::new(0.0, 0.0, 5000.0, 300.0), &[(Canvas::Landscape, (1920, 1080))], 10.0);
        assert!((r[0].1.h - 300.0).abs() < 1e-3);
    }
}
