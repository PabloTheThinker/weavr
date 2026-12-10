//! Bottom panel: audio mixer with faders, mute, live meters, the
//! global/per-scene link toggle, and the per-channel filter chain,
//! routing (pan, sync offset, monitor, tracks, VOD) and ducking.

use egui::{Color32, RichText};

use super::theme::{self, icon};
use super::WeavrApp;
use crate::audio::dsp::Meter;
use crate::audio::filters::{FilterKind, FilterSlot};
use crate::audio::mixer::{AudioLink, MonitorMode, MAX_TRACKS};
use crate::model::{SourceConfig, SourceId, SourceKind};

/// Colour of a meter segment whose top sits at `db`: green (tally) up to
/// -6 dBFS, amber from -6, red from -1.
pub fn meter_zone(db: f32) -> Color32 {
    if db >= -1.0 {
        theme::LIVE
    } else if db >= -6.0 {
        theme::WARN
    } else {
        theme::TALLY
    }
}

/// Segmented horizontal meter: segments lit to the RMS level, dimmer up to
/// the peak, and a light peak-hold segment.
fn meter_bar(ui: &mut egui::Ui, m: &Meter, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width.max(20.0), 6.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let seg = 4.0;
    let gap = 2.0;
    let n = ((rect.width() + gap) / (seg + gap)).floor().max(1.0) as usize;
    let seg_w = (rect.width() - gap * (n as f32 - 1.0)) / n as f32;
    let rms = Meter::fraction(m.rms_db);
    let peak = Meter::fraction(m.peak_db);
    let hold = Meter::fraction(m.hold_db);
    let hold_i = ((hold * n as f32).ceil() as usize).saturating_sub(1);
    for i in 0..n {
        let top = (i + 1) as f32 / n as f32;
        let db = top * 60.0 - 60.0;
        let x = rect.left() + i as f32 * (seg_w + gap);
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg_w, rect.height()));
        let lit = (i as f32) / (n as f32) < rms;
        let in_peak = (i as f32) / (n as f32) < peak;
        let col = if lit {
            meter_zone(db)
        } else if in_peak {
            meter_zone(db).linear_multiply(0.45)
        } else if m.hold_db > -59.0 && i == hold_i {
            theme::TEXT_DIM
        } else {
            Color32::from_rgb(0x2a, 0x2a, 0x2e)
        };
        p.rect_filled(r, 1, col);
    }
}

impl WeavrApp {
    pub(super) fn mixer_ui(&mut self, ui: &mut egui::Ui) {
        let scene = self.project.active_scene;
        let meters = self.engine.meters.lock().clone();
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.add_space(theme::sp::S);
            theme::title(ui, "Audio");
            ui.add_space(theme::sp::XS);
            let add = theme::icon_button_small(ui, icon::PLUS, false).on_hover_text("Add a microphone or desktop audio");
            egui::Popup::menu(&add).width(200.0).show(|ui| {
                for (g, k) in [(icon::MICROPHONE, SourceKind::AudioInput { device: None }), (icon::SPEAKER_HIGH, SourceKind::DesktopAudio { device: None })] {
                    if ui.button(format!("{g}  {}", k.type_label())).clicked() {
                        let name = (1..)
                            .map(|n| if n == 1 { k.type_label().to_string() } else { format!("{} {n}", k.type_label()) })
                            .find(|n| !self.project.sources.iter().any(|s| &s.name == n))
                            .unwrap();
                        if let Some(sc) = scene {
                            self.project.add_source_to_scene(sc, SourceConfig::new(name, k), self.settings.video.short_side);
                            self.touch();
                        }
                        ui.close();
                    }
                }
            });
            let per_scene = self.project.audio.link == AudioLink::PerScene;
            if theme::icon_button_small(ui, if per_scene { icon::LINK_BREAK } else { icon::LINK }, per_scene)
                .on_hover_text(if per_scene {
                    "Per-scene mix: mute/volume changes are remembered for this scene only (click for one global mix)"
                } else {
                    "Global mix: mixer changes apply to every scene (click to remember them per scene)"
                })
                .clicked()
            {
                self.project.audio.link = if per_scene { AudioLink::Global } else { AudioLink::PerScene };
                self.touch();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(theme::sp::S);
                let mg = self.project.audio.master_gain_db;
                db_readout(ui, mg, 56.0);
                let mut v = mg;
                if theme::fader(ui, &mut v, -30.0..=6.0, 0.0, 120.0).on_hover_text("Master volume (double-click: 0 dB)").changed() {
                    self.project.audio.master_gain_db = (v * 10.0).round() / 10.0;
                    self.touch();
                }
                ui.add_space(theme::sp::S);
                meter_bar(ui, &meters.master, 150.0);
                ui.label(RichText::new("Master").font(theme::font::callout()).color(theme::TEXT_DIM));
            });
        });

        let channels: Vec<(SourceId, String)> =
            self.project.audio.channels.iter().filter_map(|c| self.project.source(c.source).map(|s| (c.source, s.name.clone()))).collect();
        if channels.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(theme::sp::S);
                ui.label(RichText::new(format!("No audio yet. Use {} to add a microphone or desktop audio.", icon::PLUS)).color(theme::TEXT_DIM));
            });
            return;
        }
        egui::ScrollArea::vertical().id_salt("mixer-rows").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (sid, name) in channels {
                ui.push_id(sid, |ui| self.channel_row(ui, sid, &name, scene, meters.channels.get(&sid).copied().unwrap_or_default()));
            }
        });

        if let Some(sid) = self.mixer_detail {
            let mut open = true;
            let title = self.project.source(sid).map(|s| format!("{} · audio", s.name)).unwrap_or_default();
            egui::Window::new(title).id(egui::Id::unique("mixer-detail")).open(&mut open).resizable(false).collapsible(false).show(ui.ctx(), |ui| {
                self.channel_detail(ui, sid);
            });
            if !open {
                self.mixer_detail = None;
            }
        }
    }

    /// One horizontal channel row (40 px): icon and name, meter, fader,
    /// gain readout, then mute / monitor / channel settings.
    fn channel_row(&mut self, ui: &mut egui::Ui, sid: SourceId, name: &str, scene: Option<uuid::Uuid>, meter: Meter) {
        let muted = self.project.audio.effective_muted(sid, scene);
        let has_override = self.project.audio.link == AudioLink::PerScene
            && scene.and_then(|s| self.project.audio.scene_overrides.get(&s)).map(|m| m.contains_key(&sid)).unwrap_or(false);
        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), theme::size::MIXER_ROW), egui::Sense::hover());
        ui.painter().hline(row.x_range(), row.top() + 0.5, egui::Stroke::new(1.0, theme::BORDER));
        let inner = row.shrink2(egui::vec2(theme::sp::S, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = theme::sp::S;
        // Name column (150 px).
        let glyph = self.project.source(sid).map(|s| super::layers::icon_for(&s.kind)).unwrap_or(icon::SPEAKER_HIGH);
        let (name_r, name_resp) = ui.allocate_exact_size(egui::vec2(150.0, 24.0), egui::Sense::hover());
        {
            let p = ui.painter();
            p.text(
                name_r.left_center() + egui::vec2(7.0, 0.0),
                egui::Align2::CENTER_CENTER,
                glyph,
                theme::font::icon(theme::font::ICON_DENSE),
                theme::TEXT_DIM,
            );
            let extra = if has_override { 14.0 } else { 0.0 };
            let g = theme::truncated(ui, name, theme::font::body(), if muted { theme::TEXT_DIM } else { theme::TEXT }, name_r.width() - 22.0 - extra);
            let gw = g.size().x;
            p.galley(egui::pos2(name_r.left() + 22.0, name_r.center().y - g.size().y * 0.5), g, theme::TEXT);
            if has_override {
                p.circle_filled(egui::pos2(name_r.left() + 22.0 + gw + 8.0, name_r.center().y), 3.0, theme::ACCENT_TEXT);
            }
        }
        if has_override {
            name_resp.on_hover_text("This scene has its own mix for this channel");
        } else if name_r.width() < ui.painter().layout_no_wrap(name.to_string(), theme::font::body(), theme::TEXT).size().x + 22.0 {
            name_resp.on_hover_text(name);
        }
        // Right-aligned controls; the meter takes what is left.
        let right_w = 170.0 + 56.0 + 3.0 * 26.0 + 2.0 * 2.0 + 3.0 * theme::sp::S;
        let meter_w = (ui.available_width() - right_w - theme::sp::S).max(40.0);
        meter_bar(ui, &meter, meter_w);
        let mut db = self.project.audio.effective_gain_db(sid, scene);
        let r = theme::fader(ui, &mut db, -60.0..=12.0, 0.0, 170.0).on_hover_text("Volume (double-click: 0 dB)");
        if r.changed() {
            self.project.audio.set_gain_db(sid, scene, (db * 10.0).round() / 10.0);
            self.touch();
        }
        db_readout(ui, db, 56.0);
        let monitor = self.project.audio.channel(sid).map(|c| c.monitor).unwrap_or(MonitorMode::Off);
        ui.spacing_mut().item_spacing.x = 2.0;
        if theme::icon_toggle(ui, "M", muted, theme::LIVE).on_hover_text(if muted { "Unmute" } else { "Mute" }).clicked() {
            self.project.audio.toggle_muted(sid, scene);
            self.touch();
        }
        let cue = monitor != MonitorMode::Off;
        if theme::icon_toggle(ui, icon::HEADPHONES, cue, theme::ACCENT_TEXT)
            .on_hover_text(if cue { "Stop listening on your monitor device" } else { "Listen to this channel on your monitor device" })
            .clicked()
        {
            if let Some(c) = self.project.audio.channel_mut(sid) {
                c.monitor = if cue { MonitorMode::Off } else { MonitorMode::MonitorAndOutput };
                self.touch();
            }
        }
        let tip = self.channel_summary(sid);
        let open = self.mixer_detail == Some(sid);
        if theme::icon_toggle(ui, icon::SLIDERS_HORIZONTAL, open, theme::ACCENT_TEXT).on_hover_text(tip).clicked() {
            self.mixer_detail = if open { None } else { Some(sid) };
        }
    }

    /// Tooltip for a channel's settings button: filters and routing that
    /// differ from the defaults.
    fn channel_summary(&self, sid: SourceId) -> String {
        let mut lines = vec!["Device, filters, routing, tracks, ducking".to_string()];
        if let Some(c) = self.project.audio.channel(sid) {
            let filters: Vec<&str> = c.filters.iter().filter(|f| f.enabled).map(|f| f.filter.label()).collect();
            if !filters.is_empty() {
                lines.push(format!("Filters: {}", filters.join(", ")));
            }
            let tracks: Vec<String> = (0..MAX_TRACKS).filter(|t| c.on_track(*t)).map(|t| (t + 1).to_string()).collect();
            if tracks != ["1"] {
                lines.push(if tracks.is_empty() { "No track".into() } else { format!("Tracks {}", tracks.join(", ")) });
            }
            if !c.vod {
                lines.push("Not in the VOD mix".into());
            }
            if c.sync_offset_ms > 0.5 {
                lines.push(format!("Sync offset +{:.0} ms", c.sync_offset_ms));
            }
            if c.ducking.enabled && c.ducking.trigger.is_some() {
                lines.push("Ducks under another source".into());
            }
        }
        lines.join("\n")
    }

    fn channel_detail(&mut self, ui: &mut egui::Ui, sid: SourceId) {
        if self.project.source(sid).map(|s| s.kind.has_audio() && !s.kind.has_video()).unwrap_or(false) {
            self.source_editor_ui(ui, sid);
            ui.separator();
        }
        let scene = self.project.active_scene;
        let Some(mut ch) = self.project.audio.channel(sid).cloned() else { return };
        let before = ch.clone();
        let readout = self.engine.meters.lock().readouts.get(&sid).copied().unwrap_or_default();
        let others: Vec<(SourceId, String)> = self
            .project
            .audio
            .channels
            .iter()
            .filter(|c| c.source != sid)
            .filter_map(|c| self.project.source(c.source).map(|s| (c.source, s.name.clone())))
            .collect();
        let track_names: Vec<String> = (0..MAX_TRACKS).map(|t| self.project.audio.track_name(t)).collect();
        egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::sp::XS;
            theme::heading(ui, "Filters");
            filter_chain_ui(ui, &mut ch.filters, readout.reduction_db);
            ui.add_space(theme::sp::S);
            theme::heading(ui, "Routing");
            egui::Grid::new("routing").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Pan");
                ui.horizontal(|ui| {
                    let r = ui.add(egui::Slider::new(&mut ch.pan, -1.0..=1.0).fixed_decimals(2));
                    if r.double_clicked() {
                        ch.pan = 0.0;
                    }
                    ui.checkbox(&mut ch.mono, "Mono");
                });
                ui.end_row();
                ui.label("Sync offset");
                ui.add(egui::Slider::new(&mut ch.sync_offset_ms, 0.0..=crate::audio::filters::DelayLine::MAX_MS).suffix(" ms").fixed_decimals(0))
                    .on_hover_text("Delay this source to line it up with video (e.g. a camera that lags).");
                ui.end_row();
                ui.label("Monitor");
                egui::ComboBox::from_id_salt("monitor").selected_text(ch.monitor.label()).show_ui(ui, |ui| {
                    for m in [MonitorMode::Off, MonitorMode::MonitorOnly, MonitorMode::MonitorAndOutput] {
                        ui.selectable_value(&mut ch.monitor, m, m.label());
                    }
                });
                ui.end_row();
                ui.label("Tracks");
                ui.horizontal(|ui| {
                    for (t, name) in track_names.iter().enumerate() {
                        let mut on = ch.on_track(t);
                        if ui.toggle_value(&mut on, format!("{}", t + 1)).on_hover_text(name).changed() {
                            ch.set_track(t, on);
                        }
                    }
                });
                ui.end_row();
                ui.label("VOD mix");
                ui.checkbox(&mut ch.vod, "Include").on_hover_text("Untick for music you may not keep in archives (the VOD track of a multitrack recording).");
                ui.end_row();
            });
            ui.add_space(theme::sp::S);
            theme::heading(ui, "Ducking");
            let d = &mut ch.ducking;
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.enabled, "Turn this down while");
                let label = d.trigger.and_then(|t| others.iter().find(|(id, _)| *id == t)).map(|(_, n)| n.clone()).unwrap_or_else(|| "choose a source".into());
                egui::ComboBox::from_id_salt("duck-trigger").selected_text(label).show_ui(ui, |ui| {
                    for (id, n) in &others {
                        ui.selectable_value(&mut d.trigger, Some(*id), n);
                    }
                });
                ui.label("is speaking");
            });
            ui.add_enabled_ui(d.enabled, |ui| {
                ui.add(egui::Slider::new(&mut d.threshold_db, -60.0..=0.0).text("Threshold").suffix(" dB"));
                ui.add(egui::Slider::new(&mut d.amount_db, -40.0..=0.0).text("Amount").suffix(" dB"));
                ui.add(egui::Slider::new(&mut d.attack_ms, 5.0..=500.0).text("Attack").suffix(" ms"));
                ui.add(egui::Slider::new(&mut d.hold_ms, 0.0..=2000.0).text("Hold").suffix(" ms"));
                ui.add(egui::Slider::new(&mut d.release_ms, 20.0..=3000.0).text("Release").suffix(" ms"));
                if readout.duck_db < -0.1 {
                    ui.label(RichText::new(format!("ducking {:.1} dB", readout.duck_db)).size(theme::font::CAPTION).color(theme::WARN));
                }
            });
        });
        if ch != before {
            if let Some(dst) = self.project.audio.channel_mut(sid) {
                *dst = ch;
                self.touch();
            }
        }
        if self.project.audio.link == AudioLink::PerScene {
            if let Some(sc) = scene {
                ui.separator();
                if ui.button("Use global mix in this scene").clicked() {
                    self.project.audio.clear_override(sid, sc);
                    self.touch();
                }
            }
        }
        let audio_only = self.project.source(sid).map(|s| !s.kind.has_video()).unwrap_or(false);
        if audio_only {
            ui.separator();
            if ui.button(RichText::new("Remove audio source").color(theme::LIVE)).clicked() {
                self.project.remove_source(sid);
                self.mixer_detail = None;
                self.touch();
            }
        }
    }
}

/// Right-aligned gain readout ("-3.5 dB", "−∞ dB" at the bottom).
fn db_readout(ui: &mut egui::Ui, db: f32, width: f32) {
    let text = if db <= -59.95 { "−∞ dB".to_string() } else { format!("{db:.1} dB").replace('-', "−") };
    let (r, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
    ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, text, theme::font::callout(), theme::TEXT_DIM);
}

/// Editor for one channel's filter chain: add, reorder, bypass, remove and
/// tune each filter.
fn filter_chain_ui(ui: &mut egui::Ui, chain: &mut Vec<FilterSlot>, reduction_db: f32) {
    let mut remove = None;
    let mut swap = None;
    let n = chain.len();
    if n == 0 {
        ui.label(RichText::new("No filters. Add a noise gate or compressor for a microphone.").size(theme::font::CAPTION).color(theme::TEXT_DIM));
    }
    for (i, slot) in chain.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            theme::card().inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut slot.enabled, RichText::new(slot.filter.label()).strong()).on_hover_text("Bypass");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                        if ui.add_enabled(i + 1 < n, egui::Button::new("↓").small()).clicked() {
                            swap = Some((i, i + 1));
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("↑").small()).clicked() {
                            swap = Some((i - 1, i));
                        }
                    });
                });
                ui.add_enabled_ui(slot.enabled, |ui| filter_params_ui(ui, &mut slot.filter));
            });
        });
    }
    if let Some(i) = remove {
        chain.remove(i);
    }
    if let Some((a, b)) = swap {
        chain.swap(a, b);
    }
    ui.horizontal(|ui| {
        ui.menu_button("+ Add filter", |ui| {
            for f in FilterKind::templates() {
                if ui.button(f.label()).clicked() {
                    chain.push(FilterSlot::new(f));
                    ui.close();
                }
            }
        });
        if reduction_db < -0.1 {
            ui.label(RichText::new(format!("GR {reduction_db:.1} dB")).monospace().size(theme::font::CAPTION).color(theme::WARN));
        }
    });
}

fn filter_params_ui(ui: &mut egui::Ui, f: &mut FilterKind) {
    match f {
        FilterKind::Gain { db } => {
            ui.add(egui::Slider::new(db, -30.0..=30.0).text("Gain").suffix(" dB"));
        }
        FilterKind::NoiseGate(g) => {
            ui.add(egui::Slider::new(&mut g.threshold_db, -80.0..=0.0).text("Threshold").suffix(" dB"));
            ui.add(egui::Slider::new(&mut g.attack_ms, 0.1..=50.0).text("Attack").suffix(" ms"));
            ui.add(egui::Slider::new(&mut g.hold_ms, 0.0..=1000.0).text("Hold").suffix(" ms"));
            ui.add(egui::Slider::new(&mut g.release_ms, 5.0..=1000.0).text("Release").suffix(" ms"));
        }
        FilterKind::Compressor(c) => {
            ui.add(egui::Slider::new(&mut c.threshold_db, -60.0..=0.0).text("Threshold").suffix(" dB"));
            ui.add(egui::Slider::new(&mut c.ratio, 1.0..=20.0).text("Ratio").suffix(":1"));
            ui.add(egui::Slider::new(&mut c.attack_ms, 0.1..=100.0).text("Attack").suffix(" ms"));
            ui.add(egui::Slider::new(&mut c.release_ms, 10.0..=1000.0).text("Release").suffix(" ms"));
            ui.add(egui::Slider::new(&mut c.makeup_db, 0.0..=24.0).text("Makeup").suffix(" dB"));
        }
        FilterKind::Eq(e) => {
            ui.add(egui::Slider::new(&mut e.low_db, -15.0..=15.0).text("Low").suffix(" dB"));
            ui.add(egui::Slider::new(&mut e.low_hz, 30.0..=500.0).text("Low freq").suffix(" Hz").logarithmic(true));
            ui.add(egui::Slider::new(&mut e.mid_db, -15.0..=15.0).text("Mid").suffix(" dB"));
            ui.add(egui::Slider::new(&mut e.mid_hz, 200.0..=6000.0).text("Mid freq").suffix(" Hz").logarithmic(true));
            ui.add(egui::Slider::new(&mut e.mid_q, 0.3..=4.0).text("Mid Q"));
            ui.add(egui::Slider::new(&mut e.high_db, -15.0..=15.0).text("High").suffix(" dB"));
            ui.add(egui::Slider::new(&mut e.high_hz, 2000.0..=16000.0).text("High freq").suffix(" Hz").logarithmic(true));
        }
        FilterKind::Limiter(l) => {
            ui.add(egui::Slider::new(&mut l.ceiling_db, -20.0..=0.0).text("Ceiling").suffix(" dB"));
            ui.add(egui::Slider::new(&mut l.release_ms, 10.0..=1000.0).text("Release").suffix(" ms"));
        }
        FilterKind::InvertPolarity => {
            ui.label(RichText::new("Flips the waveform (fixes a mic that cancels another).").size(theme::font::CAPTION).color(theme::TEXT_DIM));
        }
    }
}
