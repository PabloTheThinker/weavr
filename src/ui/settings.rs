//! Settings window: video, encoder, destinations (keys in keyring),
//! recording and the control API.

use egui::RichText;

use super::theme::{self, icon};
use super::{SettingsTab, WeavrApp};
use crate::config::{Destination, EncoderPref, EncoderPreset, RecordingFormat};
use crate::model::Canvas;
use crate::output::encoder::{self, VideoCodec};
use crate::secrets;

impl WeavrApp {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let before = self.settings.clone();
        let screen = ctx.content_rect();
        let size = egui::vec2(820.0f32.min(screen.width() - 80.0), 640.0f32.min(screen.height() - 80.0));
        // Dim the studio behind the dialog.
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("settings-dim"))).rect_filled(
            screen,
            0,
            egui::Color32::from_black_alpha(110),
        );
        egui::Window::new(RichText::new("Settings").font(theme::font::title3()))
            .id(egui::Id::unique("weavr-settings"))
            .open(&mut open)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    // Left navigation, grouped like Meld's settings.
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        #[allow(clippy::type_complexity)]
                        let groups: [(&str, &[(SettingsTab, &str, &str)]); 3] = [
                            (
                                "Studio",
                                &[
                                    (SettingsTab::Video, icon::MONITOR, "Video"),
                                    (SettingsTab::Transitions, icon::FILM_SLATE, "Transitions"),
                                    (SettingsTab::Audio, icon::SPEAKER_HIGH, "Audio"),
                                ],
                            ),
                            (
                                "Output",
                                &[
                                    (SettingsTab::Destinations, icon::BROADCAST, "Stream destinations"),
                                    (SettingsTab::Recording, icon::RECORD, "Recording & clips"),
                                    (SettingsTab::Output, icon::CPU, "Encoder"),
                                    (SettingsTab::VirtualCamera, icon::WEBCAM, "Virtual camera"),
                                ],
                            ),
                            (
                                "Advanced",
                                &[
                                    (SettingsTab::Hotkeys, icon::KEYBOARD, "Hotkeys"),
                                    (SettingsTab::Control, icon::PLUGS_CONNECTED, "Control API"),
                                    (SettingsTab::Graphics, icon::GRAPHICS_CARD, "Graphics"),
                                ],
                            ),
                        ];
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, (g, tabs)) in groups.into_iter().enumerate() {
                            ui.add_space(if i == 0 { 0.0 } else { theme::sp::M });
                            ui.horizontal(|ui| {
                                ui.set_min_height(theme::size::SMALL + 4.0);
                                ui.add_space(theme::sp::S);
                                theme::heading(ui, g);
                            });
                            for (t, glyph, label) in tabs {
                                let sel = self.settings_tab == *t;
                                // Left-aligned nav row (icon + label), filled when selected.
                                // One "selected" signal: the accent-tinted fill.
                                let (rect, r) = theme::list_row(ui, theme::size::ROW, sel, egui::Sense::click());
                                let col = if sel || r.hovered() { theme::TEXT } else { theme::TEXT_DIM };
                                ui.painter().text(
                                    rect.left_center() + egui::vec2(16.0, 0.0),
                                    egui::Align2::CENTER_CENTER,
                                    *glyph,
                                    theme::font::icon(theme::font::ICON),
                                    col,
                                );
                                ui.painter().text(rect.left_center() + egui::vec2(32.0, 0.0), egui::Align2::LEFT_CENTER, *label, theme::font::body(), col);
                                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                                if r.clicked() {
                                    self.settings_tab = *t;
                                }
                            }
                        }
                    });
                    ui.add_space(theme::sp::S);
                    let (sep, _) = ui.allocate_exact_size(egui::vec2(1.0, ui.available_height()), egui::Sense::hover());
                    ui.painter().rect_filled(sep, 0, theme::BORDER);
                    ui.add_space(theme::sp::L);
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical().id_salt("settings-body").auto_shrink([false, false]).show(ui, |ui| match self.settings_tab {
                            SettingsTab::Video => self.video_tab(ui),
                            SettingsTab::Output => self.encoder_tab(ui),
                            SettingsTab::Destinations => self.destinations_tab(ui),
                            SettingsTab::Recording => self.recording_tab(ui),
                            SettingsTab::Control => self.control_tab(ui),
                            SettingsTab::Audio => self.audio_tab(ui),
                            SettingsTab::VirtualCamera => self.vcam_tab(ui),
                            SettingsTab::Hotkeys => self.hotkeys_tab(ui),
                            SettingsTab::Graphics => self.graphics_tab(ui),
                            SettingsTab::Transitions => {
                                ui.label(RichText::new("Used when you switch scenes. Portrait can follow Landscape or have its own.").color(theme::TEXT_DIM));
                                ui.add_space(theme::sp::S);
                                ui.set_max_width(420.0);
                                self.transition_card_ui(ui);
                            }
                        });
                    });
                });
            });
        self.show_settings = open;
        if self.settings != before {
            if self.settings.video.short_side != before.video.short_side {
                self.project.rescale(before.video.short_side, self.settings.video.short_side);
            }
            self.settings.sanitize();
            self.touch();
        }
    }

    fn busy(&self) -> bool {
        self.engine.outputs.is_recording() || self.engine.outputs.any_streaming()
    }

    fn video_tab(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        if busy {
            ui.label(RichText::new("Stop recording/streaming to change video settings.").color(theme::WARN));
        }
        ui.add_enabled_ui(!busy, |ui| {
            egui::Grid::new("video").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Resolution");
                let segs = [theme::Segment::new(720, "720p"), theme::Segment::new(1080, "1080p"), theme::Segment::new(1440, "1440p")];
                theme::segmented(ui, "set-res", &mut self.settings.video.short_side, &segs, None);
                ui.end_row();
                ui.label("");
                let (lw, lh) = Canvas::Landscape.size(self.settings.video.short_side);
                let (pw, ph) = Canvas::Portrait.size(self.settings.video.short_side);
                ui.label(RichText::new(format!("Landscape {lw}×{lh} · Portrait {pw}×{ph}")).color(theme::TEXT_DIM));
                ui.end_row();
                ui.label("Frame rate");
                let segs = [theme::Segment::new(30, "30 fps"), theme::Segment::new(60, "60 fps")];
                theme::segmented(ui, "set-fps", &mut self.settings.video.fps, &segs, None);
                ui.end_row();
            });
        });
    }

    fn encoder_tab(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        if busy {
            ui.label(RichText::new("Changes apply the next time you start an output.").color(theme::WARN));
        }
        let e = &mut self.settings.encoder;
        egui::Grid::new("enc").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Encoder");
            let segs = [
                theme::Segment::new(EncoderPref::Auto, "Auto"),
                theme::Segment::new(EncoderPref::Nvenc, "NVENC"),
                theme::Segment::new(EncoderPref::X264, "x264"),
            ];
            theme::segmented(ui, "set-enc", &mut e.encoder, &segs, None);
            ui.end_row();
            ui.label("Preset");
            let segs: Vec<theme::Segment<'_, EncoderPreset>> = EncoderPreset::ALL.iter().map(|p| theme::Segment::new(*p, p.label())).collect();
            theme::segmented(ui, "set-preset", &mut e.preset, &segs, None);
            ui.end_row();
            ui.label("Video bitrate");
            ui.add(egui::DragValue::new(&mut e.video_bitrate_kbps).range(500..=50_000).speed(50).suffix(" kb/s"));
            ui.end_row();
            ui.label("Audio bitrate");
            egui::ComboBox::from_id_salt("abr").selected_text(format!("{} kb/s", e.audio_bitrate_kbps)).show_ui(ui, |ui| {
                for b in [96, 128, 160, 192, 256, 320] {
                    ui.selectable_value(&mut e.audio_bitrate_kbps, b, format!("{b} kb/s"));
                }
            });
            ui.end_row();
            ui.label("Keyframe interval");
            ui.add(egui::DragValue::new(&mut e.keyframe_interval_s).range(1..=10).suffix(" s"));
            ui.end_row();
            ui.label("Recording codec");
            let segs = [theme::Segment::new(VideoCodec::H264, "H.264"), theme::Segment::new(VideoCodec::Hevc, "HEVC")];
            theme::segmented(ui, "set-rcodec", &mut e.recording_codec, &segs, None);
            ui.end_row();
            ui.label("Recording bitrate");
            ui.horizontal(|ui| {
                let mut same = e.recording_bitrate_kbps == 0;
                if ui.checkbox(&mut same, "Same as stream").changed() {
                    e.recording_bitrate_kbps = if same { 0 } else { (e.video_bitrate_kbps * 2).min(150_000) };
                }
                if !same {
                    ui.add(egui::DragValue::new(&mut e.recording_bitrate_kbps).range(500..=150_000).speed(100).suffix(" kb/s"));
                }
            });
            ui.end_row();
        });
        ui.add_space(theme::sp::S);
        ui.label(
            RichText::new(
                "Auto uses NVENC when the NVIDIA driver and CUDA are usable, else x264/x265. Each canvas in use gets one H.264 encoder shared by \
                 its streams, recording and replay buffer. A HEVC recording, or one with its own bitrate, gets a second encoder.",
            )
            .size(theme::font::CAPTION)
            .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::sp::S);
        self.encoder_info_ui(ui);
    }

    /// Encoder info: what GStreamer offers, what works, what is in use.
    fn encoder_info_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Encoder info").default_open(false).show(ui, |ui| {
            let refresh = ui.small_button("Re-probe encoders").on_hover_text("Run the detection again (e.g. after a driver update)").clicked();
            let r = encoder::encoder_report(refresh);
            ui.label(
                RichText::new(format!("{}  ·  AAC: {}", r.gst_version, r.aac.map(|a| a.factory()).unwrap_or("none (install gst-libav)")))
                    .size(theme::font::CAPTION),
            );
            ui.label(RichText::new(format!("H.264 → {}   ·   HEVC → {}", r.h264.factory(), r.hevc.factory())).strong());
            egui::Grid::new("encprobe").num_columns(3).spacing([16.0, 2.0]).show(ui, |ui| {
                for p in &r.probes {
                    ui.label(RichText::new(p.encoder.factory()).monospace());
                    ui.label(p.encoder.label());
                    let (t, c) = match (p.present, p.works) {
                        (true, true) => ("works", theme::ACCENT_TEXT),
                        (true, false) => ("installed, cannot open (driver/CUDA?)", theme::WARN),
                        _ => ("not installed", theme::TEXT_DIM),
                    };
                    ui.label(RichText::new(t).color(c));
                    ui.end_row();
                }
            });
            ui.add_space(theme::sp::XS);
            theme::heading(ui, "In use");
            let pipes = self.engine.outputs.pipelines.read().clone();
            let mut any = false;
            for p in pipes.iter().flatten() {
                any = true;
                for (enc, outs) in p.encoders() {
                    let outs: Vec<String> = outs.into_iter().map(|o| self.output_label(&o)).collect();
                    let outs = if outs.is_empty() { "replay buffer / idle".to_string() } else { outs.join(", ") };
                    ui.label(format!("{} canvas  →  {} ({})  →  {}", p.canvas.label(), enc.label(), enc.factory(), outs));
                }
            }
            if !any {
                ui.label(RichText::new("No encoder running.").color(theme::TEXT_DIM));
            }
        });
    }

    /// Human name for an output id from `OutputPipeline::encoders`.
    fn output_label(&self, o: &str) -> String {
        if let Some(id) = o.strip_prefix("rtmp:").and_then(|s| uuid::Uuid::parse_str(s).ok()) {
            return self.settings.destinations.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_else(|| "Stream".into());
        }
        o.to_string()
    }

    fn destinations_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Stream keys are stored in your system keyring, never in the config file.").size(theme::font::CAPTION).color(theme::TEXT_DIM));
        ui.add_space(theme::sp::XS);
        let mut remove = None;
        let dests = self.settings.destinations.clone();
        for (i, d) in dests.iter().enumerate() {
            let live = self.engine.outputs.is_streaming(d.id);
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(!live, |ui| {
                    let dst = &mut self.settings.destinations[i];
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut dst.enabled, "").on_hover_text("Include when pressing Go Live");
                        ui.add(egui::TextEdit::singleline(&mut dst.name).desired_width(140.0));
                        let segs = [theme::Segment::new(Canvas::Landscape, "Landscape"), theme::Segment::new(Canvas::Portrait, "Portrait")];
                        theme::segmented(ui, &format!("dst-canvas-{}", dst.id), &mut dst.canvas, &segs, None);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").on_hover_text("Remove destination").clicked() {
                                remove = Some(dst.id);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Server");
                        ui.add(egui::TextEdit::singleline(&mut dst.url).desired_width(f32::INFINITY).hint_text("rtmps://…"));
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Key");
                    let buf = self.key_inputs.entry(d.id).or_default();
                    ui.add(egui::TextEdit::singleline(buf).password(true).desired_width(220.0).hint_text("paste stream key"));
                    if ui.button("Save key").clicked() {
                        let k = buf.trim().to_string();
                        let msg = match secrets::set_stream_key(d.id, &k) {
                            Ok(()) if k.is_empty() => "Key removed".to_string(),
                            Ok(()) => format!("Saved {}", secrets::mask(&k)),
                            Err(e) => format!("{e:#}"),
                        };
                        buf.clear();
                        self.key_status.insert(d.id, msg);
                    }
                    if ui.small_button("Check").on_hover_text("Is a key stored?").clicked() {
                        let msg = match secrets::get_stream_key(d.id) {
                            Ok(Some(k)) => format!("Stored: {}", secrets::mask(&k)),
                            Ok(None) => "No key stored".into(),
                            Err(e) => format!("{e:#}"),
                        };
                        self.key_status.insert(d.id, msg);
                    }
                });
                if let Some(s) = self.key_status.get(&d.id) {
                    ui.label(RichText::new(s).size(theme::font::CAPTION).color(theme::TEXT_DIM));
                }
            });
            ui.add_space(theme::sp::XS);
        }
        if let Some(id) = remove {
            self.settings.destinations.retain(|d| d.id != id);
            let _ = secrets::delete_stream_key(id);
        }
        ui.menu_button("+ Add destination", |ui| {
            for p in Destination::presets() {
                if ui.button(&p.name).clicked() {
                    let mut d = Destination::new(&p.name, &p.url, p.canvas);
                    d.enabled = true;
                    self.settings.destinations.push(d);
                    ui.close();
                }
            }
        });
        ui.label(
            RichText::new(
                "TikTok and other platforms show their server URL with the key in their live dashboard. Portrait destinations stream the 1080×1920 canvas.",
            )
            .size(theme::font::CAPTION)
            .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::sp::S);
        theme::heading(ui, "Auto-reconnect");
        let r = &mut self.settings.reconnect;
        ui.checkbox(&mut r.enabled, "Reconnect a destination when its connection drops")
            .on_hover_text("Only the dropped destination is retried. Other destinations and the recording keep running.");
        ui.add_enabled_ui(r.enabled, |ui| {
            egui::Grid::new("reconnect").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Attempts");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut r.max_retries).range(0..=1000));
                    ui.label(RichText::new(if r.max_retries == 0 { "(keep trying)" } else { "" }).color(theme::TEXT_DIM));
                });
                ui.end_row();
                ui.label("First delay");
                ui.add(egui::DragValue::new(&mut r.base_delay_s).range(1..=60).suffix(" s"));
                ui.end_row();
                ui.label("Longest delay");
                ui.add(egui::DragValue::new(&mut r.max_delay_s).range(1..=600).suffix(" s"));
                ui.end_row();
                ui.label("Stall timeout");
                ui.add(egui::DragValue::new(&mut r.stall_timeout_s).range(5..=120).suffix(" s"))
                    .on_hover_text("A stream that sends nothing for this long counts as dropped.");
                ui.end_row();
            });
        });
        ui.label(
            RichText::new("Delays double after each failed attempt and reset after 30 s of stable streaming. Changes apply to the next Go Live.")
                .size(theme::font::CAPTION)
                .color(theme::TEXT_DIM),
        );
    }

    fn recording_tab(&mut self, ui: &mut egui::Ui) {
        let busy = self.engine.outputs.is_recording();
        ui.add_enabled_ui(!busy, |ui| {
            let r = &mut self.settings.recording;
            egui::Grid::new("rec").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Folder");
                let mut s = r.folder.to_string_lossy().to_string();
                if ui.add(egui::TextEdit::singleline(&mut s).desired_width(320.0)).changed() {
                    r.folder = s.into();
                }
                ui.end_row();
                ui.label("Format");
                let segs = [
                    theme::Segment::new(RecordingFormat::Mp4Remux, "MP4").tip("Records MKV (crash-safe) and remuxes to MP4 when you stop"),
                    theme::Segment::new(RecordingFormat::Mkv, "MKV"),
                ];
                theme::segmented(ui, "set-rformat", &mut r.format, &segs, None);
                ui.end_row();
                ui.label("Canvas");
                let segs = [theme::Segment::new(Canvas::Landscape, "Landscape"), theme::Segment::new(Canvas::Portrait, "Portrait")];
                theme::segmented(ui, "set-rcanvas", &mut r.canvas, &segs, None);
                ui.end_row();
            });
        });
        ui.add_space(theme::sp::S);
        theme::heading(ui, "Replay buffer");
        let replay_on = self.engine.outputs.replay_active();
        let r = &mut self.settings.replay;
        ui.checkbox(&mut r.enabled, "Start the replay buffer with Weavr");
        egui::Grid::new("replay").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Clip length");
            ui.add(egui::Slider::new(&mut r.seconds, crate::output::replay::MIN_SECONDS..=crate::output::replay::MAX_SECONDS).suffix(" s"));
            ui.end_row();
            ui.label("Canvases");
            ui.add_enabled_ui(!replay_on, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut r.landscape, "Landscape");
                    ui.checkbox(&mut r.portrait, "Portrait");
                });
            });
            ui.end_row();
        });
        ui.label(
            RichText::new("Keeps the last seconds of the encoded stream in memory (no extra encode) and saves them as \"Weavr Clip …\" in the recording folder. Running it keeps the encoder busy even when you are not live.")
                .size(theme::font::CAPTION)
                .color(theme::TEXT_DIM),
        );
    }

    fn control_tab(&mut self, ui: &mut egui::Ui) {
        let c = &mut self.settings.control;
        ui.checkbox(&mut c.enabled, "Enable WebSocket control API (localhost only)");
        ui.horizontal(|ui| {
            ui.label("Port");
            ui.add(egui::DragValue::new(&mut c.port).range(1024..=65535));
        });
        ui.label(RichText::new(format!("ws://127.0.0.1:{}  ·  changes apply after restarting Weavr", c.port)).monospace().size(theme::font::CAPTION));
        ui.add_space(theme::sp::S);
        ui.label(RichText::new("Example: {\"type\":\"switch_scene\",\"scene\":\"Scene 2\"}").monospace().size(theme::font::CAPTION).color(theme::TEXT_DIM));
    }

    fn audio_tab(&mut self, ui: &mut egui::Ui) {
        theme::heading(ui, "Monitoring (listen-back)");
        let id = egui::Id::unique("weavr-monitor-devices");
        let mut devs: Option<Vec<String>> = ui.data(|d| d.get_temp(id));
        if devs.is_none() {
            let list: Vec<String> = crate::audio::monitor::list_output_devices().into_iter().map(|d| d.name).collect();
            ui.data_mut(|d| d.insert_temp(id, list.clone()));
            devs = Some(list);
        }
        let devs = devs.unwrap_or_default();
        let m = &mut self.settings.monitor;
        egui::Grid::new("monitor").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Device");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("monitor-dev").width(300.0).selected_text(m.device.clone().unwrap_or_else(|| "System default".into())).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut m.device, None, "System default");
                        for d in &devs {
                            ui.selectable_value(&mut m.device, Some(d.clone()), d);
                        }
                    },
                );
                if ui.small_button("⟳").on_hover_text("Rescan devices").clicked() {
                    ui.data_mut(|d| d.remove::<Vec<String>>(id));
                }
            });
            ui.end_row();
            ui.label("Volume");
            ui.add(egui::Slider::new(&mut m.gain_db, -40.0..=6.0).suffix(" dB"));
            ui.end_row();
        });
        ui.label(
            RichText::new("Set a channel's Monitor to \"Monitor only\" or \"Monitor and output\" in its ⚙ panel to hear it here.")
                .size(theme::font::CAPTION)
                .color(theme::TEXT_DIM),
        );

        ui.add_space(theme::sp::S);
        theme::heading(ui, "Output buses");
        let busy = self.busy();
        let a = &mut self.project.audio;
        let mut changed = false;
        changed |= ui.checkbox(&mut a.limiter_enabled, "Limiter on master, tracks and VOD").changed();
        ui.add_enabled_ui(a.limiter_enabled, |ui| {
            changed |= ui.add(egui::Slider::new(&mut a.limiter.ceiling_db, -12.0..=0.0).text("Ceiling").suffix(" dBFS")).changed();
        });
        changed |= ui
            .checkbox(&mut a.drift_correction, "Clock-drift correction")
            .on_hover_text(
                "Resamples each device very slightly so mics and desktop audio on different clocks never drift, click or build up delay (adds ~30 ms).",
            )
            .changed();

        ui.add_space(theme::sp::S);
        theme::heading(ui, "Multitrack recording");
        ui.add_enabled_ui(!busy, |ui| {
            let mt = &mut self.settings.multitrack;
            ui.checkbox(&mut mt.enabled, "Record extra audio tracks (MKV/MP4 track 1 is always Master)");
            ui.add_enabled_ui(mt.enabled, |ui| {
                egui::Grid::new("tracks").num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                    for t in 0..crate::audio::mixer::MAX_TRACKS {
                        ui.checkbox(&mut mt.tracks[t], format!("Track {}", t + 1));
                        let mut name = self.project.audio.track_names.get(t).cloned().unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut name).hint_text(format!("Track {}", t + 1)).desired_width(160.0)).changed() {
                            let names = &mut self.project.audio.track_names;
                            if names.len() <= t {
                                names.resize(t + 1, String::new());
                            }
                            names[t] = name;
                            changed = true;
                        }
                        ui.end_row();
                    }
                });
                ui.checkbox(&mut mt.vod, "VOD track (master without channels whose VOD box is unticked)");
            });
        });
        if busy {
            ui.label(RichText::new("Stop recording/streaming/replay to change the track layout.").size(theme::font::CAPTION).color(theme::WARN));
        }
        ui.label(RichText::new("Assign channels to tracks with the 1–6 toggles in each channel's ⚙ panel.").size(theme::font::CAPTION).color(theme::TEXT_DIM));
        if changed {
            self.touch();
        }
    }

    fn vcam_tab(&mut self, ui: &mut egui::Ui) {
        use crate::output::vcam;
        let devs = vcam::devices();
        let running = self.engine.outputs.virtual_camera();
        if devs.is_empty() {
            ui.label(RichText::new("No v4l2loopback device found.").color(theme::WARN));
            ui.label("Install the module once (Arch: pacman -S v4l2loopback-dkms), then load it:");
            ui.horizontal(|ui| {
                ui.label(RichText::new(vcam::MODPROBE).monospace());
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(vcam::MODPROBE.to_string());
                }
            });
            ui.label("To load it at every boot:");
            ui.label(RichText::new(vcam::PERSIST).monospace().size(theme::font::CAPTION));
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(vcam::PERSIST.to_string());
            }
        }
        let v = &mut self.settings.virtual_camera;
        ui.add_enabled_ui(running.is_none(), |ui| {
            egui::Grid::new("vcam").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Canvas");
                let segs = [theme::Segment::new(Canvas::Landscape, "Landscape"), theme::Segment::new(Canvas::Portrait, "Portrait")];
                theme::segmented(ui, "set-vcanvas", &mut v.canvas, &segs, None);
                ui.end_row();
                ui.label("Device");
                let label = |p: &std::path::Path| {
                    devs.iter().find(|d| d.path == p).map(|d| format!("{} ({})", d.path.display(), d.label)).unwrap_or_else(|| p.display().to_string())
                };
                egui::ComboBox::from_id_salt("vcam-dev").selected_text(v.device.as_deref().map(label).unwrap_or_else(|| "Automatic".into())).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut v.device, None, "Automatic (prefers the \"Weavr\" card)");
                        for d in &devs {
                            ui.selectable_value(&mut v.device, Some(d.path.clone()), label(&d.path));
                        }
                    },
                );
                ui.end_row();
            });
        });
        ui.add_space(theme::sp::S);
        match running {
            Some((c, dev)) => {
                ui.label(RichText::new(format!("● Virtual camera on: {} → {}", c.label(), dev.display())).color(theme::ACCENT_TEXT));
                if ui.button("Stop virtual camera").clicked() {
                    self.engine.outputs.stop_virtual_camera();
                }
            }
            None => {
                if ui.add_enabled(!devs.is_empty(), egui::Button::new("Start virtual camera")).clicked() {
                    let _ = self.toggle_virtual_camera();
                }
            }
        }
        ui.label(
            RichText::new("Apps see the canvas as a webcam (YUY2). With exclusive_caps=1, Chrome and Zoom list it only while Weavr is sending.")
                .size(theme::font::CAPTION)
                .color(theme::TEXT_DIM),
        );
    }

    fn hotkeys_tab(&mut self, ui: &mut egui::Ui) {
        use crate::hotkeys::{self, Action, Binding, Combo};
        let capture_id = egui::Id::unique(super::topbar::HOTKEY_CAPTURE);
        let row_id = egui::Id::unique("weavr-hotkey-row");
        let capturing_row: Option<usize> = ui.data(|d| d.get_temp(row_id));
        // Every action: fixed ones, each scene by position, each audio source.
        let mut actions: Vec<Action> = Action::FIXED.to_vec();
        actions.extend((1..=self.project.scenes.len().min(9)).map(Action::Scene));
        actions.extend(self.project.audio.channels.iter().filter_map(|c| self.project.source(c.source)).map(|s| Action::ToggleMute(s.name.clone())));
        let mut remove = None;
        let mut changed = false;
        egui::Grid::new("hotkeys").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
            for (i, b) in self.settings.hotkeys.bindings.iter_mut().enumerate() {
                let label = Action::parse(&b.action).map(|a| a.label()).unwrap_or_else(|| format!("? {}", b.action));
                egui::ComboBox::from_id_salt(("hk-action", i)).width(220.0).selected_text(label).show_ui(ui, |ui| {
                    for a in &actions {
                        if ui.selectable_label(b.action == a.name(), a.label()).clicked() {
                            b.action = a.name();
                            changed = true;
                        }
                    }
                });
                if capturing_row == Some(i) {
                    ui.label(RichText::new("press keys… (Esc cancels)").color(theme::ACCENT));
                    let got = ui.input(|inp| {
                        inp.events.iter().find_map(|e| match e {
                            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                            _ => None,
                        })
                    });
                    if let Some((key, m)) = got {
                        if key != egui::Key::Escape {
                            b.keys = Combo::from_event(key, m).to_string_canonical();
                            changed = true;
                        }
                        ui.data_mut(|d| {
                            d.remove::<usize>(row_id);
                            d.insert_temp(capture_id, false);
                        });
                    }
                } else if ui
                    .button(if b.keys.is_empty() { "Set keys".to_string() } else { b.keys.clone() })
                    .on_hover_text("Click, then press the key combination")
                    .clicked()
                {
                    ui.data_mut(|d| {
                        d.insert_temp(row_id, i);
                        d.insert_temp(capture_id, true);
                    });
                }
                if ui.small_button("✕").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.settings.hotkeys.bindings.remove(i);
            ui.data_mut(|d| {
                d.remove::<usize>(row_id);
                d.insert_temp(capture_id, false);
            });
        }
        if ui.button("+ Add hotkey").clicked() {
            self.settings.hotkeys.bindings.push(Binding { action: Action::ToggleRecording.name(), keys: String::new() });
        }
        // Duplicate combos would fire twice.
        let mut seen = std::collections::HashSet::new();
        for b in &self.settings.hotkeys.bindings {
            if let Some(c) = Combo::parse(&b.keys) {
                if !seen.insert(c.to_string_canonical()) {
                    ui.label(RichText::new(format!("{} is used twice", c.to_string_canonical())).size(theme::font::CAPTION).color(theme::WARN));
                }
            }
        }
        let _ = changed;
        ui.add_space(theme::sp::S);
        ui.label(RichText::new("These work while the Weavr window has focus.").size(theme::font::CAPTION).color(theme::TEXT_DIM));
        ui.separator();
        theme::heading(ui, "While Weavr is in the background");
        if hotkeys::is_hyprland() {
            ui.label("Hyprland: add these lines to ~/.config/hypr/hyprland.conf (they run `weavr --action`, which talks to this window over the control API):");
            let text = hotkeys::hyprland_config(&self.settings.hotkeys.bindings, &hotkeys::exe_path());
            let mut shown = text.clone();
            ui.add(egui::TextEdit::multiline(&mut shown).code_editor().desired_rows(4).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                ui.label(RichText::new("then run: hyprctl reload").monospace().size(theme::font::CAPTION));
            });
            if !self.settings.control.enabled {
                ui.label(RichText::new("Turn on the control API (Control API tab) for these binds to work.").color(theme::WARN));
            }
        } else {
            ui.checkbox(&mut self.settings.hotkeys.global, "Register with the desktop's global shortcuts portal");
            ui.horizontal(|ui| {
                if ui.button("Register now").clicked() {
                    let ctx = ui.ctx().clone();
                    hotkeys::spawn_portal(&self.rt, self.settings.hotkeys.bindings.clone(), move || ctx.request_repaint());
                }
                let st = hotkeys::portal_status();
                if !st.is_empty() {
                    ui.label(RichText::new(st).size(theme::font::CAPTION).color(theme::TEXT_DIM));
                }
            });
            ui.label(
                RichText::new("Or bind any key in your desktop to the command `weavr --action <name>` (list them with `weavr --list-actions`).")
                    .size(theme::font::CAPTION)
                    .color(theme::TEXT_DIM),
            );
        }
    }
}
