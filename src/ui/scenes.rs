//! Left panel: scenes list (add, rename, reorder, duplicate, delete) and
//! the transition picker.

use egui::RichText;

use super::theme::{self, icon};
use super::WeavrApp;

enum SceneAction {
    Switch(uuid::Uuid),
    StartRename(uuid::Uuid, String),
    CommitRename,
    CancelRename,
    Duplicate(uuid::Uuid),
    Delete(uuid::Uuid),
    Move(usize, usize),
}

impl WeavrApp {
    pub(super) fn scenes_ui(&mut self, ui: &mut egui::Ui) {
        let mut add = None;
        theme::panel_header(ui, "Scenes", |ui| {
            add = Some(theme::icon_button_small(ui, icon::PLUS, false).on_hover_text("New scene"));
        });
        if let Some(r) = add {
            egui::Popup::menu(&r).width(220.0).show(|ui| {
                if ui.button(format!("{}  Empty scene", icon::PLUS)).clicked() {
                    let id = self.project.add_scene("Scene");
                    let name = self.project.scene(id).map(|s| s.name.clone()).unwrap_or_default();
                    self.rename_scene = Some((id, name));
                    self.touch();
                    ui.close();
                }
                ui.separator();
                theme::heading(ui, "From a template");
                for t in crate::model::templates::SceneTemplate::ALL {
                    if ui.button(format!("{}  {}", icon::LAYOUT, t.label())).on_hover_text(t.blurb()).clicked() {
                        self.apply_template(t);
                        ui.close();
                    }
                }
            });
        }

        let mut actions = Vec::new();
        let n = self.project.scenes.len();
        let row_h = theme::size::ROW;
        egui::ScrollArea::vertical().id_salt("scene-list").auto_shrink([false, false]).max_height((ui.available_height() - 40.0).max(56.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, scene) in self.project.scenes.iter().enumerate() {
                let active = self.project.active_scene == Some(scene.id);
                let staged = self.studio && self.staged_scene == Some(scene.id) && !active;
                if let Some((rid, buf)) = &mut self.rename_scene {
                    if *rid == scene.id {
                        let r = ui.add(egui::TextEdit::singleline(buf).id_salt(("rename-scene", scene.id)).desired_width(f32::INFINITY));
                        if !r.has_focus() && !r.lost_focus() {
                            r.request_focus();
                        }
                        if r.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                actions.push(SceneAction::CancelRename);
                            } else {
                                actions.push(SceneAction::CommitRename);
                            }
                        }
                        continue;
                    }
                }
                let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click_and_drag());
                let p = ui.painter();
                // One "selected" signal: the accent-tinted fill. In Studio
                // mode the staged scene says "Preview" (green) and the live
                // one "Program" (red) at the right instead of its shortcut.
                if active {
                    p.rect_filled(rect, theme::radius::CONTROL, theme::selected_fill());
                } else if r.hovered() || staged {
                    p.rect_filled(rect, theme::radius::CONTROL, theme::SURFACE);
                }
                let right = if staged {
                    Some(("Preview", theme::TALLY))
                } else if active && self.studio {
                    Some(("Program", theme::LIVE))
                } else if active && self.engine.outputs.any_streaming() {
                    Some(("Live", theme::LIVE))
                } else {
                    None
                };
                let tag_w = match right {
                    Some((t, c)) => {
                        let g = p.layout_no_wrap(t.to_string(), theme::font::caption(), c);
                        let w = g.size().x;
                        p.galley(egui::pos2(rect.right() - theme::sp::S - w, rect.center().y - g.size().y * 0.5), g, c);
                        w
                    }
                    None if i < 9 => {
                        p.text(
                            rect.right_center() - egui::vec2(theme::sp::S, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            format!("{}", i + 1),
                            theme::font::caption(),
                            theme::TEXT_FAINT,
                        );
                        8.0
                    }
                    None => 0.0,
                };
                let g = theme::truncated(
                    ui,
                    &scene.name,
                    theme::font::body(),
                    if active || staged { theme::TEXT } else { theme::TEXT_DIM },
                    rect.width() - 2.0 * theme::sp::S - tag_w - theme::sp::S,
                );
                p.galley(egui::pos2(rect.left() + theme::sp::S, rect.center().y - g.size().y * 0.5), g, theme::TEXT);
                let r = r.on_hover_text(if i < 9 { format!("Switch scene   Ctrl+{}", i + 1) } else { "Switch scene".into() });
                if r.double_clicked() {
                    actions.push(SceneAction::StartRename(scene.id, scene.name.clone()));
                } else if r.clicked() {
                    actions.push(SceneAction::Switch(scene.id));
                }
                // Drag to reorder.
                if r.drag_stopped() {
                    if let Some(p) = ui.ctx().pointer_interact_pos() {
                        let row = row_h + ui.spacing().item_spacing.y;
                        let delta = ((p.y - r.rect.center().y) / row).round() as isize;
                        if delta != 0 {
                            let to = (i as isize + delta).clamp(0, n as isize - 1) as usize;
                            actions.push(SceneAction::Move(i, to));
                        }
                    }
                }
                r.context_menu(|ui| {
                    ui.set_min_width(170.0);
                    if ui.button(format!("{}  Rename", icon::PENCIL_SIMPLE)).clicked() {
                        actions.push(SceneAction::StartRename(scene.id, scene.name.clone()));
                        ui.close();
                    }
                    if ui.button(format!("{}  Duplicate", icon::COPY)).clicked() {
                        actions.push(SceneAction::Duplicate(scene.id));
                        ui.close();
                    }
                    if i > 0 && ui.button(format!("{}  Move up", icon::ARROW_UP)).clicked() {
                        actions.push(SceneAction::Move(i, i - 1));
                        ui.close();
                    }
                    if i + 1 < n && ui.button(format!("{}  Move down", icon::ARROW_DOWN)).clicked() {
                        actions.push(SceneAction::Move(i, i + 1));
                        ui.close();
                    }
                    ui.separator();
                    if ui.add_enabled(n > 1, egui::Button::new(RichText::new(format!("{}  Delete", icon::TRASH)).color(theme::LIVE))).clicked() {
                        actions.push(SceneAction::Delete(scene.id));
                        ui.close();
                    }
                });
            }
        });

        for a in actions {
            match a {
                SceneAction::Switch(id) => self.select_scene(id),
                SceneAction::StartRename(id, name) => self.rename_scene = Some((id, name)),
                SceneAction::CommitRename => {
                    if let Some((id, name)) = self.rename_scene.take() {
                        if self.project.rename_scene(id, &name) {
                            self.touch();
                        }
                    }
                }
                SceneAction::CancelRename => self.rename_scene = None,
                SceneAction::Duplicate(id) => {
                    self.project.duplicate_scene(id);
                    self.touch();
                }
                SceneAction::Delete(id) => {
                    if self.project.remove_scene(id) {
                        self.touch();
                    }
                }
                SceneAction::Move(from, to) => {
                    if self.project.reorder_scene(from, to) {
                        self.touch();
                    }
                }
            }
        }

        // Footer: the transition as a popup button; its settings open in a
        // popover.
        let t = &self.project.transition;
        let label = if t.kind == crate::model::TransitionKind::Cut { "Cut".to_string() } else { format!("{} · {} ms", t.kind.label(), t.duration_ms) };
        let foot = egui::Rect::from_min_max(
            egui::pos2(ui.max_rect().left() - 8.0, ui.max_rect().bottom() - 40.0),
            egui::pos2(ui.max_rect().right() + 8.0, ui.max_rect().bottom() + 8.0),
        );
        ui.painter().hline(foot.x_range(), foot.top(), egui::Stroke::new(1.0, theme::BORDER));
        let mut foot_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(foot.min + egui::vec2(16.0, 0.0), egui::pos2(foot.right() - 16.0, foot.bottom() - 8.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        foot_ui.label(RichText::new(icon::FILM_SLATE).size(theme::font::ICON_DENSE).color(theme::TEXT_DIM));
        foot_ui.label(RichText::new("Transition").font(theme::font::callout()).color(theme::TEXT_DIM));
        let chip = foot_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| theme::popup_button(ui, &label, false)).inner;
        // The popover's open state is ours, not egui's popup memory: egui
        // keeps one memory-popup open at a time, so opening the Easing /
        // Matte combo boxes inside it used to close the popover. It closes on
        // Esc, on the chip, or on a click outside it while no combo is open.
        let chip = chip.on_hover_text("Scene transition");
        if chip.clicked() {
            self.transition_popover = !self.transition_popover;
        }
        let mut open = self.transition_popover;
        let shown = egui::Popup::from_response(&chip)
            .id(egui::Id::unique("transition-popover"))
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .width(340.0)
            .show(|ui| {
                ui.set_min_width(340.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| self.transition_card_ui(ui));
            });
        if let Some(r) = shown {
            let (clicked, pos, esc) = ui.input(|i| (i.pointer.primary_clicked(), i.pointer.interact_pos(), i.key_pressed(egui::Key::Escape)));
            // The combo may close in the very frame its item is clicked, so
            // last frame's state counts too.
            let now_open = egui::Popup::is_any_open(ui.ctx());
            let combo_open = now_open || self.transition_combo_open;
            self.transition_combo_open = now_open;
            let outside = pos.is_some_and(|p| !r.response.rect.contains(p) && !chip.rect.contains(p));
            if transition_popover_should_close(clicked, outside, combo_open, esc) {
                open = false;
            }
        }
        self.transition_popover = open;
    }
}

/// Close the transition popover? A click outside closes it unless a combo
/// box (whose list lives outside the popover) is open; Esc always does.
fn transition_popover_should_close(clicked: bool, outside: bool, combo_open: bool, esc: bool) -> bool {
    esc || (clicked && outside && !combo_open)
}

#[cfg(test)]
mod popover_tests {
    use super::transition_popover_should_close as close;

    #[test]
    fn popover_survives_combo_clicks() {
        assert!(!close(true, true, true, false), "click in an open combo list");
        assert!(!close(true, false, false, false), "click inside the popover");
        assert!(close(true, true, false, false), "click outside");
        assert!(close(false, false, true, true), "Esc");
        assert!(!close(false, true, false, false));
    }
}
