//! First run and empty states: a welcome card over an empty canvas with
//! scene templates and one-click sources, plus drag-and-drop of files onto
//! the canvas (images, videos/audio, HTML pages, .cube LUTs are ignored).

use egui::RichText;

use super::theme::{self, icon};
use super::WeavrApp;
use crate::model::source::Rgba;
use crate::model::templates::{self, SceneTemplate};
use crate::model::SourceKind;

/// What a dropped file becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum DropKind {
    Image,
    Media,
    Html,
}

pub fn classify_drop(path: &std::path::Path) -> Option<DropKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Some(DropKind::Image),
        "mp4" | "mkv" | "mov" | "webm" | "avi" | "m4v" | "mp3" | "wav" | "ogg" | "flac" | "m4a" | "opus" => Some(DropKind::Media),
        "html" | "htm" => Some(DropKind::Html),
        _ => None,
    }
}

impl WeavrApp {
    pub(super) fn apply_template(&mut self, t: SceneTemplate) {
        let short = self.short_side();
        let main = templates::apply(&mut self.project, t, short);
        self.selected_layer = None;
        self.multi_selected.clear();
        if self.studio {
            self.staged_scene = Some(main);
        }
        self.settings.ui.welcome_done = true;
        self.touch();
        self.toast(format!("Added the {} scenes. Pick your camera and screen in the Inspector.", t.label()));
    }

    /// Whether the welcome card should cover the canvas: the edited scene
    /// is empty and the user hasn't dismissed it for a non-empty project.
    pub(super) fn show_welcome(&self) -> bool {
        let empty_scene = self.edit_scene_id().and_then(|id| self.project.scene(id)).is_some_and(|s| s.layers.is_empty());
        empty_scene && !self.welcome_hidden
    }

    /// A calm sheet centred over the (empty) canvas area: a short list of
    /// templates with one primary action, and a single row of sources.
    pub(super) fn welcome_ui(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let first_run = self.project.sources.is_empty() && !self.settings.ui.welcome_done;
        let w = 560.0f32.min(area.width() - 32.0);
        let est_h = if first_run { 410.0 } else { 150.0 };
        let top = (area.center().y - est_h * 0.5).max(area.top() + 8.0);
        let card = egui::Rect::from_min_size(egui::pos2(area.center().x - w * 0.5, top), egui::vec2(w, est_h));
        let pick_id = egui::Id::unique("weavr-welcome-template");
        let mut pick: usize = ui.ctx().data(|d| d.get_temp(pick_id)).unwrap_or(0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::Frame::new()
            .fill(theme::SURFACE)
            .stroke(egui::Stroke::new(1.0, theme::CONTROL_BORDER))
            .corner_radius(theme::radius::SHEET)
            .inner_margin(egui::Margin::same(24))
            .shadow(egui::Shadow { offset: [0, 12], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) })
            .show(&mut child, |ui| {
                ui.set_width(card.width() - 48.0);
                ui.spacing_mut().item_spacing.y = theme::sp::XS;
                ui.horizontal(|ui| {
                    let headline = if first_run { "Welcome to Weavr" } else { "This scene is empty" };
                    let f = if first_run { theme::font::title() } else { theme::font::title3() };
                    ui.label(RichText::new(headline).font(f).color(theme::TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !first_run && theme::icon_button(ui, icon::X, false).on_hover_text("Hide").clicked() {
                            self.welcome_hidden = true;
                        }
                    });
                });
                let sub = if first_run {
                    "Start from a template or add your first source."
                } else {
                    "Add a source, or drop an image, video or HTML file onto the canvas."
                };
                ui.label(RichText::new(sub).color(theme::TEXT_DIM));
                ui.add_space(theme::sp::L);
                if first_run {
                    theme::heading(ui, "Start from a template");
                    ui.add_space(theme::sp::XS);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, (t, g)) in SceneTemplate::ALL.into_iter().zip([icon::CHATS_CIRCLE, icon::GAME_CONTROLLER, icon::CODE]).enumerate() {
                        let (rect, r) = theme::list_row(ui, 44.0, pick == i, egui::Sense::click());
                        let p = ui.painter();
                        p.text(
                            rect.left_center() + egui::vec2(20.0, 0.0),
                            egui::Align2::CENTER_CENTER,
                            g,
                            theme::font::icon(theme::font::ICON),
                            if pick == i { theme::TEXT } else { theme::TEXT_DIM },
                        );
                        p.text(egui::pos2(rect.left() + 40.0, rect.top() + 7.0), egui::Align2::LEFT_TOP, t.label(), theme::font::body(), theme::TEXT);
                        let blurb = theme::truncated(ui, t.blurb(), theme::font::caption(), theme::TEXT_DIM, rect.width() - 56.0);
                        p.galley(egui::pos2(rect.left() + 40.0, rect.top() + 24.0), blurb, theme::TEXT_DIM);
                        if pick == i {
                            p.text(
                                rect.right_center() - egui::vec2(14.0, 0.0),
                                egui::Align2::CENTER_CENTER,
                                icon::CHECK,
                                theme::font::icon(theme::font::ICON_DENSE),
                                theme::ACCENT_TEXT,
                            );
                        }
                        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.double_clicked() {
                            self.apply_template(t);
                        } else if r.clicked() {
                            pick = i;
                        }
                    }
                    ui.spacing_mut().item_spacing.y = theme::sp::XS;
                    ui.add_space(theme::sp::L);
                    theme::heading(ui, "Or add a source");
                    ui.add_space(theme::sp::XS);
                }
                let quick: [(&str, &str, SourceKind); 6] = [
                    (icon::MONITOR, "Screen", SourceKind::Screen { restore_token: None, show_cursor: true }),
                    (icon::VIDEO_CAMERA, "Camera", SourceKind::Camera { device: None, width: None, height: None, fps: None }),
                    (icon::MICROPHONE, "Mic", SourceKind::AudioInput { device: None }),
                    (icon::GLOBE, "Browser", SourceKind::Browser(crate::browser::BrowserSettings::default())),
                    (icon::IMAGE, "Image", SourceKind::Image { path: String::new() }),
                    (icon::TEXT_T, "Text", SourceKind::Text { text: "Hello from Weavr".into(), font: "sans-serif".into(), size: 96.0, color: Rgba::default() }),
                ];
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(theme::sp::S, theme::sp::S);
                    for (g, label, kind) in quick {
                        if theme::button_regular(ui, g, label).clicked() {
                            let name = if label == "Mic" { Some("Microphone") } else { None };
                            self.add_source_named(kind, name);
                            self.settings.ui.welcome_done = true;
                        }
                    }
                });
                if first_run {
                    ui.add_space(theme::sp::XL);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tip: drop files onto the canvas.").size(theme::font::CAPTION).color(theme::TEXT_FAINT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let t = SceneTemplate::ALL[pick.min(SceneTemplate::ALL.len() - 1)];
                            if theme::primary_button(ui, "", &format!("Use {}", t.label()), theme::size::TOOLBAR_BUTTON, theme::ACCENT).clicked() {
                                self.apply_template(t);
                            }
                            if ui.add(egui::Button::new(RichText::new("Skip").color(theme::TEXT_DIM)).frame(false)).clicked() {
                                self.settings.ui.welcome_done = true;
                                self.welcome_hidden = true;
                                self.touch();
                            }
                        });
                    });
                }
            });
        ui.ctx().data_mut(|d| d.insert_temp(pick_id, pick));
    }

    /// Files dropped on the window become layers in the edited scene.
    pub(super) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let mut skipped = Vec::new();
        for f in dropped {
            let path = f.path().to_path_buf();
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string());
            let p = path.to_string_lossy().to_string();
            let kind = match classify_drop(&path) {
                Some(DropKind::Image) => SourceKind::Image { path: p },
                Some(DropKind::Media) => SourceKind::MediaFile { path: p, looping: true },
                Some(DropKind::Html) => SourceKind::Browser(crate::browser::BrowserSettings { url: p, ..Default::default() }),
                None => {
                    skipped.push(path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                    continue;
                }
            };
            self.add_source_named(kind, name.as_deref());
            self.settings.ui.welcome_done = true;
        }
        if !skipped.is_empty() {
            self.toast(format!("Can't add {}: use an image, video, audio or .html file", skipped.join(", ")));
        }
    }

    /// Outline shown while files hover over the window.
    pub(super) fn drop_hint_ui(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint")));
        painter.rect_filled(screen, 0, egui::Color32::from_black_alpha(140));
        painter.rect_stroke(screen.shrink(12.0), theme::radius::SHEET, egui::Stroke::new(2.0, theme::ACCENT_TEXT), egui::StrokeKind::Inside);
        painter.text(
            screen.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}  Drop to add as a layer", icon::DOWNLOAD_SIMPLE),
            theme::font::title3(),
            theme::TEXT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn drops_are_classified_by_extension() {
        assert_eq!(classify_drop(Path::new("/a/logo.PNG")), Some(DropKind::Image));
        assert_eq!(classify_drop(Path::new("intro.webm")), Some(DropKind::Media));
        assert_eq!(classify_drop(Path::new("song.mp3")), Some(DropKind::Media));
        assert_eq!(classify_drop(Path::new("overlay.html")), Some(DropKind::Html));
        assert_eq!(classify_drop(Path::new("grade.cube")), None);
        assert_eq!(classify_drop(Path::new("README")), None);
    }
}
