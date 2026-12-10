//! Weavr's dark theme (v1.3): graphite neutrals + one Signal Blue accent,
//! Inter + Phosphor icons, and the shared control kit (solid primary button,
//! buttons, toggle switches, collapsible inspector sections, status chips).
//! Layout rhythm: 4 px grid, 8 px corner radius on cards, 6 px on controls,
//! hairline separators instead of nested boxes.

use egui::{Color32, CornerRadius, FontFamily, FontId, Response, RichText, Sense, Stroke, Vec2};

pub use egui_phosphor::regular as icon;

// --- Palette (v1.3 design system: graphite neutrals + one Signal Blue).
// Colour has one meaning each: ACCENT = interactive / selected / focus;
// LIVE = on air, recording, mute-on, clipping and destructive actions;
// TALLY = preview tally and healthy meters; WARN = warnings only.

/// Centre well behind the canvases.
pub const BG: Color32 = Color32::from_rgb(0x0f, 0x0f, 0x11);
/// Toolbar, sidebars, inspector, mixer.
pub const PANEL: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1f);
/// Popovers, menus, sheets; hover fill on rows.
pub const SURFACE: Color32 = Color32::from_rgb(0x25, 0x25, 0x28);
/// Buttons and the selected segment.
pub const CONTROL: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x30);
/// Control hover.
pub const SURFACE_HI: Color32 = Color32::from_rgb(0x34, 0x34, 0x38);
/// Control pressed.
pub const PRESSED: Color32 = Color32::from_rgb(0x3c, 0x3c, 0x41);
/// Slider rails, switch off, raised borders.
pub const RAIL: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3f);
/// Hairlines between panels and rows.
pub const BORDER: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2f);
/// Border of buttons and popovers (level 1).
pub const CONTROL_BORDER: Color32 = Color32::from_rgb(0x38, 0x38, 0x3d);
/// Text and number field well.
pub const FIELD: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);
pub const FIELD_BORDER: Color32 = Color32::from_rgb(0x32, 0x32, 0x36);
/// Primary label (14.4:1 on PANEL).
pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xec, 0xee);
/// Secondary label: captions, values (6.6:1 on PANEL).
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xa6);
/// Tertiary label: hints, shortcut digits. 5.2:1 on PANEL, 4.7:1 on
/// SURFACE, so it passes WCAG AA wherever it is used as text.
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x8e, 0x8e, 0x93);
/// Disabled labels and purely decorative glyphs (never essential text).
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x4f);
/// Signal Blue: primary button, switch on, focus ring (white on it 4.6:1).
pub const ACCENT: Color32 = Color32::from_rgb(0x1f, 0x6f, 0xeb);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x3b, 0x7f, 0xf0);
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0x1a, 0x5f, 0xcc);
/// Accent as text or icon tint on dark panels (6.1:1 on PANEL).
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x58, 0x9b, 0xff);
/// LIVE badge, REC dot, mute-on, clipping, destructive actions.
pub const LIVE: Color32 = Color32::from_rgb(0xff, 0x45, 0x3a);
/// Recording uses the same red as LIVE (one red in the whole UI).
pub const REC: Color32 = LIVE;
/// Fill for red buttons with white text ("End stream"): white on it 4.6:1.
pub const LIVE_FILL: Color32 = Color32::from_rgb(0xd7, 0x26, 0x1c);
/// Preview tally and healthy meters only.
pub const TALLY: Color32 = Color32::from_rgb(0x30, 0xd1, 0x58);
/// Warnings: low bitrate, reconnecting, meters from -6 dBFS.
pub const WARN: Color32 = Color32::from_rgb(0xff, 0x9f, 0x0a);

/// Selected row or item: the accent at 26 % over the panel. This fill is
/// the only "selected" signal (no side bars, no tinted borders).
pub fn selected_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x1f, 0x6f, 0xeb, 66)
}

/// Type scale: six sizes, after the macOS text styles. Use these for every
/// `RichText::size` / `FontId` in the UI.
pub mod font {
    use egui::FontId;

    /// Welcome and sheet titles only.
    pub const TITLE: f32 = 22.0;
    /// Settings section titles, sheet headers.
    pub const TITLE3: f32 = 15.0;
    /// Panel titles, inspector groups, button labels (semibold).
    pub const HEADLINE: f32 = 13.0;
    /// Rows, fields, menus.
    pub const BODY: f32 = 13.0;
    /// Inspector labels, secondary values.
    pub const CALLOUT: f32 = 12.0;
    /// Captions, stats, sidebar section headers.
    pub const CAPTION: f32 = 11.0;
    /// Badges and keycaps only.
    pub const MICRO: f32 = 10.0;
    /// Icon sizes: toolbars and list rows, dense rows and mixer, chevrons.
    pub const ICON: f32 = 16.0;
    pub const ICON_DENSE: f32 = 14.0;
    pub const ICON_SMALL: f32 = 12.0;
    /// Big glyph for empty states.
    pub const ICON_HERO: f32 = 22.0;

    pub fn title() -> FontId {
        FontId::new(TITLE, super::semibold())
    }
    pub fn title3() -> FontId {
        FontId::new(TITLE3, super::semibold())
    }
    pub fn headline() -> FontId {
        FontId::new(HEADLINE, super::semibold())
    }
    pub fn body() -> FontId {
        FontId::proportional(BODY)
    }
    pub fn callout() -> FontId {
        FontId::proportional(CALLOUT)
    }
    pub fn caption() -> FontId {
        FontId::proportional(CAPTION)
    }
    pub fn caption_strong() -> FontId {
        FontId::new(CAPTION, super::semibold())
    }
    pub fn micro() -> FontId {
        FontId::new(MICRO, super::semibold())
    }
    pub fn icon(size: f32) -> FontId {
        FontId::new(size, super::icons_family())
    }
}

/// Spacing steps (4 px grid).
pub mod sp {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radii: the only four in the UI (switches, knobs and dots are round).
pub mod radius {
    /// Small controls, fields, segments, badges.
    pub const SMALL: u8 = 4;
    /// Buttons and list rows.
    pub const CONTROL: u8 = 6;
    /// Popovers, menus, cards.
    pub const POPOVER: u8 = 8;
    /// Sheets and windows.
    pub const SHEET: u8 = 10;
}

/// Control and row heights.
pub mod size {
    pub const TOOLBAR: f32 = 48.0;
    pub const TOOLBAR_BUTTON: f32 = 28.0;
    pub const CONTROL: f32 = 24.0;
    pub const SMALL: f32 = 20.0;
    /// Layers, Scenes, Outputs, settings navigation.
    pub const ROW: f32 = 28.0;
    /// One mixer channel.
    pub const MIXER_ROW: f32 = 40.0;
    /// Inspector label column.
    pub const LABEL_COL: f32 = 68.0;
}

/// Inner margin of every side panel (Layers/Scenes, Inspector, mixer).
/// List rows span the full width and inset their own content by `sp::S`,
/// so text lines up at 16 px from the panel edge everywhere.
pub fn panel_margin() -> egui::Margin {
    egui::Margin::symmetric(8, 8)
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = SURFACE;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = SURFACE;
    v.window_stroke = Stroke::new(1.0, CONTROL_BORDER);
    v.window_corner_radius = CornerRadius::same(radius::SHEET);
    v.menu_corner_radius = CornerRadius::same(radius::POPOVER);
    // Level 2 (sheets) and level 1 (popovers): black only, never tinted.
    v.window_shadow = egui::Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(128) };
    v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(115) };
    v.selection.bg_fill = selected_fill();
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.hyperlink_color = ACCENT_TEXT;
    v.warn_fg_color = WARN;
    v.error_fg_color = LIVE;
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT_TEXT);
    let r = CornerRadius::same(radius::CONTROL);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.weak_bg_fill = PANEL;
    v.widgets.noninteractive.bg_fill = FIELD;
    // Buttons: CONTROL fill with a hairline border (weak_bg_fill); bg_fill
    // is the slider rail / checkbox well, kept lighter than the panel.
    v.widgets.inactive.weak_bg_fill = CONTROL;
    v.widgets.inactive.bg_fill = RAIL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, CONTROL_BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.weak_bg_fill = SURFACE_HI;
    v.widgets.hovered.bg_fill = PRESSED;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, RAIL);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.weak_bg_fill = PRESSED;
    v.widgets.active.bg_fill = PRESSED;
    v.widgets.active.bg_stroke = Stroke::new(1.0, RAIL);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.weak_bg_fill = SURFACE_HI;
    v.widgets.open.bg_stroke = Stroke::new(1.0, RAIL);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.indent_has_left_vline = false;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(sp::S, sp::XS);
        s.spacing.button_padding = egui::vec2(sp::S, 3.0);
        s.spacing.interact_size = egui::vec2(40.0, size::CONTROL);
        s.spacing.slider_rail_height = 3.0;
        s.spacing.slider_width = 140.0;
        s.spacing.window_margin = egui::Margin::same(16);
        s.spacing.menu_margin = egui::Margin::same(4);
        s.spacing.combo_width = 160.0;
        s.spacing.icon_width = 16.0;
        s.spacing.icon_width_inner = 8.0;
        s.spacing.icon_spacing = sp::S;
        s.spacing.indent = sp::L;
        s.interaction.tooltip_delay = 0.35;
        s.text_styles.insert(egui::TextStyle::Body, font::body());
        s.text_styles.insert(egui::TextStyle::Button, font::body());
        s.text_styles.insert(egui::TextStyle::Small, font::caption());
        s.text_styles.insert(egui::TextStyle::Heading, font::title3());
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(font::CALLOUT));
    });
}

/// Call once per frame: remembers whether the keyboard (Tab) or the
/// pointer moved focus last, so focus rings show for keyboard users only.
pub fn track_focus_mode(ctx: &egui::Context) {
    let (tab, pointer) = ctx.input(|i| (i.key_pressed(egui::Key::Tab), i.pointer.any_pressed()));
    let id = egui::Id::unique("weavr-keyboard-focus");
    if tab {
        ctx.data_mut(|d| d.insert_temp(id, true));
    } else if pointer {
        ctx.data_mut(|d| d.insert_temp(id, false));
    }
}

fn keyboard_focus(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("weavr-keyboard-focus")).unwrap_or(false))
}

/// 2 px accent ring, 1 px outside `rect`, when `resp` has keyboard focus.
pub fn focus_ring(ui: &egui::Ui, resp: &Response, rect: egui::Rect, rounding: u8) {
    if resp.has_focus() && keyboard_focus(ui.ctx()) {
        ui.painter().rect_stroke(rect.expand(1.0), rounding + 1, Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
    }
}

/// Font family for headings and primary buttons (Inter SemiBold).
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Inter (OFL, embedded) for the UI, Phosphor (MIT) for icons, and DejaVu
/// Sans from the system as a fallback for any other symbol.
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
}

/// Inter for text, Phosphor for icons, system fallbacks last.
///
/// Fallback order matters: egui takes a glyph from the first font in the
/// family that has it. The bundled Inter has its private-use-area alternates
/// removed from the cmap (see assets/fonts/Inter-OFL.txt), so every Phosphor
/// code point (U+E000–U+F8FF) falls through to Phosphor, which sits right
/// after the text font. Phosphor can't go first: it maps a–z to the blank
/// glyphs its ligatures are built from. The `icons` family puts Phosphor
/// first for places that draw a lone glyph.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf"))));
    fonts.font_data.insert("inter-semibold".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"))));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mut semi = vec!["inter-semibold".to_string()];
    semi.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default().into_iter().filter(|f| f != "inter"));
    fonts.families.insert(semibold(), semi);
    let candidates = [
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    ];
    for (i, path) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("fallback-{i}");
            fonts.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            for fam in [FontFamily::Proportional, FontFamily::Monospace, semibold()] {
                fonts.families.entry(fam).or_default().push(name.clone());
            }
        }
    }
    // Monospace readouts can carry icons too.
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        if !mono.iter().any(|f| f == "phosphor") {
            let at = mono.len().min(1);
            mono.insert(at, "phosphor".into());
        }
    }
    let mut icons = vec!["phosphor".to_string()];
    icons.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default().into_iter().filter(|f| f != "phosphor"));
    fonts.families.insert(icons_family(), icons);
    fonts
}

/// Phosphor first: for a lone icon glyph.
pub fn icons_family() -> FontFamily {
    FontFamily::Name("icons".into())
}

/// Kept for callers of the v1.1 name.
pub fn install_fallback_fonts(ctx: &egui::Context) {
    install_fonts(ctx);
}

/// Rounded section card (used inside dialogs and popovers).
pub fn card() -> egui::Frame {
    egui::Frame::new().fill(SURFACE).corner_radius(CornerRadius::same(radius::POPOVER)).inner_margin(egui::Margin::same(12)).stroke(Stroke::new(1.0, BORDER))
}

/// Sub-group label inside a section: caption, semibold, title case.
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(font::caption_strong()).color(TEXT_DIM));
}

/// Panel title (headline).
pub fn title(ui: &mut egui::Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(font::headline()).color(TEXT))
}

/// Sidebar section header ("Layers", "Scenes", "Outputs"): a 32 px strip
/// with a caption title inset like the rows below it and optional small
/// icon buttons at the right edge.
pub fn panel_header(ui: &mut egui::Ui, text: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.add_space(sp::S);
        ui.label(RichText::new(text).font(font::caption_strong()).color(TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

/// A thin horizontal rule.
pub fn hairline(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0, BORDER);
}

/// Frameless icon button (24 px) with a hover fill; `active` tints the
/// glyph with the accent text colour.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, active: bool) -> Response {
    icon_button_sized(ui, glyph, active, size::CONTROL, font::ICON)
}

/// Small icon button for headers and dense rows (20 px, 14 px glyph).
pub fn icon_button_small(ui: &mut egui::Ui, glyph: &str, active: bool) -> Response {
    icon_button_sized(ui, glyph, active, size::SMALL, font::ICON_DENSE)
}

fn icon_button_sized(ui: &mut egui::Ui, glyph: &str, active: bool, side: f32, glyph_size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            PRESSED
        } else if resp.hovered() {
            SURFACE_HI
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, radius::SMALL, fill);
        let col = if active {
            ACCENT_TEXT
        } else if resp.hovered() {
            TEXT
        } else {
            TEXT_DIM
        };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, font::icon(glyph_size), col);
        focus_ring(ui, &resp, rect, radius::SMALL);
    }
    resp
}

/// Dense on/off toggle for mixer rows (mute, monitor): 26×22, a glyph or a
/// one-letter label; when on, a 18 % tint of `on_color` with the glyph in
/// that colour.
pub fn icon_toggle(ui: &mut egui::Ui, glyph: &str, on: bool, on_color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let fill = if on {
            on_color.linear_multiply(if hovered { 0.26 } else { 0.18 })
        } else if resp.is_pointer_button_down_on() {
            PRESSED
        } else if hovered {
            SURFACE_HI
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, radius::SMALL, fill);
        let col = if on {
            on_color
        } else if hovered {
            TEXT
        } else {
            TEXT_DIM
        };
        let is_letter = glyph.chars().all(|c| c.is_ascii_alphanumeric());
        let f = if is_letter { font::caption_strong() } else { font::icon(font::ICON_DENSE) };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, f, col);
        focus_ring(ui, &resp, rect, radius::SMALL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Neutral push button with an optional leading glyph (or a red dot when
/// `glyph` is `"\u{25CF}"`). `height` is 28 in the toolbar, 24 elsewhere.
pub fn button(ui: &mut egui::Ui, glyph: &str, text: &str, height: f32) -> Response {
    button_font(ui, glyph, text, height, font::headline())
}

/// `button` with a regular-weight label, for rows of secondary choices.
pub fn button_regular(ui: &mut egui::Ui, glyph: &str, text: &str) -> Response {
    button_font(ui, glyph, text, size::CONTROL, font::body())
}

fn button_font(ui: &mut egui::Ui, glyph: &str, text: &str, height: f32, tf: FontId) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), tf, TEXT);
    let lead = if glyph.is_empty() { 0.0 } else { 14.0 + 6.0 };
    let pad = if height < size::TOOLBAR_BUTTON { 10.0 } else { 12.0 };
    let size = Vec2::new(galley.size().x + lead + 2.0 * pad, height);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            PRESSED
        } else if resp.hovered() {
            SURFACE_HI
        } else {
            CONTROL
        };
        p.rect_filled(rect, radius::CONTROL, fill);
        p.rect_stroke(rect, radius::CONTROL, Stroke::new(1.0, if resp.hovered() { RAIL } else { CONTROL_BORDER }), egui::StrokeKind::Inside);
        let x0 = rect.left() + pad;
        if glyph == "\u{25CF}" {
            p.circle_filled(egui::pos2(x0 + 7.0, rect.center().y), 4.0, REC);
        } else if !glyph.is_empty() {
            p.text(egui::pos2(x0 + 7.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, font::icon(font::ICON_DENSE), TEXT);
        }
        p.galley(egui::pos2(x0 + lead, rect.center().y - galley.size().y * 0.5), galley, TEXT);
        focus_ring(ui, &resp, rect, radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Filled primary action (Go Live, Transition): one solid fill, white
/// semibold label, optional leading glyph. No gradients, no glow.
pub fn primary_button(ui: &mut egui::Ui, glyph: &str, text: &str, height: f32, fill: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), font::headline(), Color32::WHITE);
    let lead = if glyph.is_empty() { 0.0 } else { 14.0 + 6.0 };
    let size = Vec2::new(galley.size().x + lead + 24.0, height);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let fill = if !enabled {
            lerp_color(fill, PANEL, 0.5)
        } else if resp.is_pointer_button_down_on() {
            lerp_color(fill, Color32::BLACK, 0.12)
        } else if resp.hovered() {
            lerp_color(fill, Color32::WHITE, 0.10)
        } else {
            fill
        };
        let p = ui.painter();
        p.rect_filled(rect, radius::CONTROL, fill);
        let x0 = rect.left() + 12.0;
        if !glyph.is_empty() {
            p.text(egui::pos2(x0 + 7.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, font::icon(font::ICON_DENSE), Color32::WHITE);
        }
        p.galley(egui::pos2(x0 + lead, rect.center().y - galley.size().y * 0.5), galley, Color32::WHITE);
        focus_ring(ui, &resp, rect, radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small on/off switch (26×15). Flips `on` when clicked.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(26.0, 15.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
        let bg = lerp_color(RAIL, ACCENT, t);
        ui.painter().rect_filled(rect, 8, bg);
        let r = 5.5;
        let x = egui::lerp((rect.left() + 2.0 + r)..=(rect.right() - 2.0 - r), t);
        ui.painter().circle_filled(egui::pos2(x, rect.center().y), r, Color32::from_rgb(0xe5, 0xe5, 0xe7));
        focus_ring(ui, &resp, rect, 8);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small rounded status chip ("scene", "2 selected").
pub fn chip(ui: &mut egui::Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), font::caption(), color);
    let size = galley.size() + egui::vec2(12.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, radius::SMALL, color.linear_multiply(0.14));
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, color);
    resp
}

/// One option of a segmented control: optional glyph and a label.
pub struct Segment<'a, T> {
    pub value: T,
    pub glyph: &'a str,
    pub label: &'a str,
    pub tooltip: &'a str,
}

impl<'a, T> Segment<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self { value, glyph: "", label, tooltip: "" }
    }
    pub fn glyph(mut self, g: &'a str) -> Self {
        self.glyph = g;
        self
    }
    pub fn tip(mut self, t: &'a str) -> Self {
        self.tooltip = t;
        self
    }
}

/// A real segmented control: a field-coloured track with the selected
/// segment raised in CONTROL grey (no accent: the fill is the signal).
/// `width` = None sizes segments to their labels; Some(w) shares w evenly.
/// The response is `changed()` when the user picked another segment.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: &mut T, segments: &[Segment<'_, T>], width: Option<f32>) -> Response {
    let tf = font::callout();
    let pad = 10.0;
    let gaps: Vec<f32> = segments
        .iter()
        .map(|s| {
            let tw = ui.painter().layout_no_wrap(s.label.to_string(), tf.clone(), TEXT).size().x;
            let gw = if s.glyph.is_empty() {
                0.0
            } else if s.label.is_empty() {
                14.0
            } else {
                14.0 + 6.0
            };
            tw + gw + 2.0 * pad
        })
        .collect();
    let n = segments.len().max(1) as f32;
    let seg_w: Vec<f32> = match width {
        Some(w) => vec![((w - 4.0 - 2.0 * (n - 1.0)) / n).max(10.0); segments.len()],
        None => gaps,
    };
    let total = seg_w.iter().sum::<f32>() + 4.0 + 2.0 * (n - 1.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(total, size::CONTROL), Sense::hover());
    let id = ui.make_persistent_id(id_salt);
    let p = ui.painter().clone();
    p.rect_filled(rect, radius::CONTROL, FIELD);
    p.rect_stroke(rect, radius::CONTROL, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    // Segment rects.
    let mut x = rect.left() + 2.0;
    let rects: Vec<egui::Rect> = seg_w
        .iter()
        .map(|w| {
            let r = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), egui::vec2(*w, rect.height() - 4.0));
            x += w + 2.0;
            r
        })
        .collect();
    // The raised "thumb" slides to the selected segment (150 ms).
    if let Some(sel) = segments.iter().position(|s| s.value == *current) {
        let target = rects[sel];
        let left = ui.ctx().animate_value_with_time(id.with("x"), target.left(), 0.15);
        let w = ui.ctx().animate_value_with_time(id.with("w"), target.width(), 0.15);
        let thumb = egui::Rect::from_min_size(egui::pos2(left, target.top()), egui::vec2(w, target.height()));
        p.rect_filled(thumb, radius::SMALL, CONTROL);
        p.rect_stroke(thumb, radius::SMALL, Stroke::new(1.0, Color32::from_white_alpha(10)), egui::StrokeKind::Inside);
    }
    for (i, s) in segments.iter().enumerate() {
        let r = rects[i];
        let sr = ui.interact(r, id.with(i), Sense::click());
        let selected = s.value == *current;
        if sr.hovered() && !selected {
            p.rect_filled(r, radius::SMALL, Color32::from_white_alpha(6));
        }
        let col = if selected || sr.hovered() { TEXT } else { TEXT_DIM };
        let tw = p.layout_no_wrap(s.label.to_string(), tf.clone(), col);
        let gw = if s.glyph.is_empty() {
            0.0
        } else if s.label.is_empty() {
            14.0
        } else {
            14.0 + 6.0
        };
        let mut cx = r.center().x - (tw.size().x + gw) * 0.5;
        if !s.glyph.is_empty() {
            p.text(egui::pos2(cx + 7.0, r.center().y), egui::Align2::CENTER_CENTER, s.glyph, font::icon(13.0), col);
            cx += gw;
        }
        p.galley(egui::pos2(cx, r.center().y - tw.size().y * 0.5), tw, col);
        focus_ring(ui, &sr, r, radius::SMALL);
        let sr = if s.tooltip.is_empty() { sr } else { sr.on_hover_text(s.tooltip) };
        let sr = sr.on_hover_cursor(egui::CursorIcon::PointingHand);
        if sr.clicked() && !selected {
            *current = s.value;
            resp.mark_changed();
        }
        resp = resp.union(sr);
    }
    resp
}

/// Bordered numeric field: a FIELD well with a hairline border, a dim
/// prefix ("X", "W", "°"), the value left-aligned and an optional dim
/// suffix. Drag sideways to scrub (Shift: fine), click (or Enter while
/// focused) to type; Enter or clicking away commits, Esc cancels. Accent
/// border and focus ring while editing.
#[allow(clippy::too_many_arguments)]
pub fn num_field(
    ui: &mut egui::Ui,
    value: &mut f32,
    prefix: &str,
    suffix: &str,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    width: f32,
) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, size::CONTROL), Sense::click_and_drag());
    let edit_id = resp.id.with("edit");
    let mut buf: Option<String> = ui.ctx().data(|d| d.get_temp(edit_id));
    let mut just_started = false;
    let (lo, hi) = (*range.start(), *range.end());
    let fmt = |v: f32| format!("{v:.decimals$}");
    if buf.is_none() {
        if resp.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            let d = resp.drag_delta().x as f64 * speed * if fine { 0.1 } else { 1.0 };
            if d != 0.0 {
                let acc_id = resp.id.with("acc");
                let acc: f64 = ui.ctx().data(|dd| dd.get_temp(acc_id)).unwrap_or(*value as f64) + d;
                ui.ctx().data_mut(|dd| dd.insert_temp(acc_id, acc));
                let step = 10f64.powi(-(decimals as i32));
                let nv = ((acc / step).round() * step).clamp(lo as f64, hi as f64) as f32;
                if nv != *value {
                    *value = nv;
                    resp.mark_changed();
                }
            }
        }
        if resp.drag_stopped() {
            ui.ctx().data_mut(|dd| dd.remove::<f64>(resp.id.with("acc")));
        }
        let enter = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (resp.clicked() && !resp.dragged()) || enter {
            buf = Some(fmt(*value));
            just_started = true;
        }
    }
    let p = ui.painter().clone();
    let editing = buf.is_some();
    p.rect_filled(rect, radius::SMALL, FIELD);
    let mut x = rect.left() + 8.0;
    if !prefix.is_empty() {
        let g = p.layout_no_wrap(prefix.to_string(), font::callout(), TEXT_FAINT);
        let w = g.size().x;
        p.galley(egui::pos2(x, rect.center().y - g.size().y * 0.5), g, TEXT_FAINT);
        x += w + 8.0;
    }
    let text_rect = egui::Rect::from_min_max(egui::pos2(x, rect.top() + 1.0), egui::pos2(rect.right() - 6.0, rect.bottom() - 1.0));
    if let Some(mut text) = buf.take() {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.style_mut().visuals.extreme_bg_color = Color32::TRANSPARENT;
        let te = child.add(
            egui::TextEdit::singleline(&mut text)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .font(font::callout())
                .desired_width(text_rect.width())
                .margin(egui::Margin::ZERO),
        );
        if just_started {
            te.request_focus();
            // Select the whole value so typing replaces it.
            if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), edit_id) {
                let n = text.chars().count();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                st.store(ui.ctx(), edit_id);
            }
        }
        if te.lost_focus() {
            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if !cancel {
                let cleaned: String =
                    text.trim().replace('−', "-").chars().filter(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | ',')).collect::<String>().replace(',', ".");
                if let Ok(v) = cleaned.parse::<f32>() {
                    let v = v.clamp(lo, hi);
                    if v != *value {
                        *value = v;
                        resp.mark_changed();
                    }
                }
            }
        } else {
            buf = Some(text);
        }
    } else {
        let mut job = egui::text::LayoutJob::default();
        job.append(&fmt(*value), 0.0, egui::TextFormat::simple(font::callout(), TEXT));
        if !suffix.is_empty() {
            job.append(suffix, 0.0, egui::TextFormat::simple(font::callout(), TEXT_FAINT));
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        p.galley(egui::pos2(text_rect.left(), rect.center().y - g.size().y * 0.5), g, TEXT);
    }
    ui.ctx().data_mut(|d| {
        if let Some(b) = &buf {
            d.insert_temp(edit_id, b.clone());
        } else {
            d.remove::<String>(edit_id);
        }
    });
    let hovered = resp.hovered();
    p.rect_stroke(
        rect,
        radius::SMALL,
        Stroke::new(
            1.0,
            if editing {
                ACCENT
            } else if hovered {
                RAIL
            } else {
                FIELD_BORDER
            },
        ),
        egui::StrokeKind::Inside,
    );
    if editing {
        p.rect_stroke(rect.expand(1.0), radius::SMALL + 1, Stroke::new(2.0, ACCENT.linear_multiply(0.55)), egui::StrokeKind::Outside);
    } else {
        focus_ring(ui, &resp, rect, radius::SMALL);
    }
    if !editing {
        resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
    resp
}

/// A quiet button that opens a popup: label, then a small chevron.
/// `framed` draws it as a field (canvas toolbar "Fit"); unframed it is
/// plain text (the Scenes footer transition picker).
pub fn popup_button(ui: &mut egui::Ui, label: &str, framed: bool) -> Response {
    let tf = font::callout();
    let galley = ui.painter().layout_no_wrap(label.to_string(), tf, TEXT);
    let size = egui::vec2(galley.size().x + 12.0 + if framed { 20.0 } else { 8.0 }, if framed { size::CONTROL } else { size::SMALL });
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if framed {
            p.rect_filled(rect, radius::CONTROL, if resp.hovered() { SURFACE } else { FIELD });
            p.rect_stroke(rect, radius::CONTROL, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_filled(rect.expand2(egui::vec2(4.0, 0.0)), radius::SMALL, SURFACE_HI);
        }
        let x0 = if framed { rect.left() + 10.0 } else { rect.left() };
        p.galley(egui::pos2(x0, rect.center().y - galley.size().y * 0.5), galley, TEXT);
        p.text(
            egui::pos2(rect.right() - if framed { 12.0 } else { 6.0 }, rect.center().y + 1.0),
            egui::Align2::CENTER_CENTER,
            icon::CARET_DOWN,
            font::icon(font::ICON_SMALL - 2.0),
            TEXT_DIM,
        );
        focus_ring(ui, &resp, rect, radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Collapsible inspector section: a full-width clickable header with a
/// chevron, the title, and a dim summary at the right while closed.
pub fn section(ui: &mut egui::Ui, id: &str, title_text: &str, summary: &str, default_open: bool, body: impl FnOnce(&mut egui::Ui)) {
    let id = ui.make_persistent_id(id);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    let open = state.is_open();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size::ROW + 2.0), Sense::click());
    if resp.clicked() {
        state.toggle(ui);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, radius::CONTROL, SURFACE);
        }
        let openness = ui.ctx().animate_bool_with_time(id.with("chev"), open, 0.15);
        let chev_c = rect.left_center() + egui::vec2(8.0, 0.0);
        // Chevron: a caret that rotates from right to down.
        let s = 3.5;
        let rot = egui::emath::Rot2::from_angle(openness * std::f32::consts::FRAC_PI_2);
        let pts = [egui::vec2(-s * 0.5, -s), egui::vec2(s * 0.5, 0.0), egui::vec2(-s * 0.5, s)].map(|v| chev_c + rot * v);
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.5, TEXT_FAINT)));
        p.text(rect.left_center() + egui::vec2(20.0, 0.0), egui::Align2::LEFT_CENTER, title_text, font::headline(), TEXT);
        if !open && !summary.is_empty() {
            let max_w = (rect.width() - 140.0).max(40.0);
            let mut job = egui::text::LayoutJob::simple_singleline(summary.to_string(), font::callout(), TEXT_FAINT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
            let g = p.layout_job(job);
            p.galley(egui::pos2(rect.right() - 4.0 - g.size().x, rect.center().y - g.size().y * 0.5), g, TEXT_FAINT);
        }
        focus_ring(ui, &resp, rect, radius::CONTROL);
    }
    state.show_body_unindented(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 0, top: 0, bottom: 8 }).show(ui, body);
    });
    hairline(ui);
}

/// A label + control row with a fixed label column, used by the inspector.
pub fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(size::ROW);
        let (r, _) = ui.allocate_exact_size(egui::vec2(size::LABEL_COL, size::CONTROL), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, font::callout(), TEXT_DIM);
        add(ui);
    });
}

/// Full-width list row (Layers, Scenes, settings navigation, welcome
/// templates): 28 px, radius 6, hover fill; `selected` gets the accent
/// tint, which is the one "selected" signal. Content is drawn by the
/// caller inside the returned rect (inset 8 px).
pub fn list_row(ui: &mut egui::Ui, height: f32, selected: bool, sense: Sense) -> (egui::Rect, Response) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), sense);
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            selected_fill()
        } else if resp.hovered() || ui.rect_contains_pointer(rect) {
            SURFACE
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, radius::CONTROL, fill);
        focus_ring(ui, &resp, rect, radius::CONTROL);
    }
    (rect, resp)
}

/// Single-line text truncated with an ellipsis to `max_w`.
pub fn truncated(ui: &egui::Ui, text: &str, font_id: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font_id, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(16.0));
    ui.painter().layout_job(job)
}

/// Horizontal fader for mixer rows: 3 px rail, neutral fill, 12 px knob.
/// Double-click resets to `reset`.
pub fn fader(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, reset: f32, width: f32) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, 16.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let x_lo = rect.left() + 6.0;
    let x_hi = rect.right() - 6.0;
    if resp.double_clicked() {
        *value = reset;
        resp.mark_changed();
    } else if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - x_lo) / (x_hi - x_lo)).clamp(0.0, 1.0);
            let v = lo + (hi - lo) * t;
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                resp.mark_changed();
            }
        }
    }
    if resp.has_focus() {
        let step = (hi - lo) / 72.0;
        let (l, r) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if l || r {
            *value = (*value + if r { step } else { -step }).clamp(lo, hi);
            resp.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let kx = egui::lerp(x_lo..=x_hi, t);
        let rail = egui::Rect::from_min_max(egui::pos2(x_lo, rect.center().y - 1.5), egui::pos2(x_hi, rect.center().y + 1.5));
        p.rect_filled(rail, 2, RAIL);
        p.rect_filled(egui::Rect::from_min_max(rail.min, egui::pos2(kx, rail.max.y)), 2, Color32::from_rgb(0x8e, 0x8e, 0x93));
        let hovered = resp.hovered() || resp.dragged();
        p.circle_filled(egui::pos2(kx, rect.center().y + 0.5), 6.5, Color32::from_black_alpha(90));
        p.circle_filled(egui::pos2(kx, rect.center().y), 6.0, if hovered { Color32::WHITE } else { Color32::from_rgb(0xe5, 0xe5, 0xe7) });
        focus_ring(ui, &resp, egui::Rect::from_center_size(egui::pos2(kx, rect.center().y), egui::vec2(12.0, 12.0)), 6);
    }
    resp
}

/// Tooltip text with a keyboard shortcut ("Record  ·  Ctrl+R").
pub fn with_shortcut(text: &str, keys: Option<&str>) -> String {
    match keys {
        Some(k) if !k.is_empty() => format!("{text}   {k}"),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_color_endpoints() {
        assert_eq!(lerp_color(ACCENT, ACCENT_TEXT, 0.0), ACCENT);
        assert_eq!(lerp_color(ACCENT, ACCENT_TEXT, 1.0), ACCENT_TEXT);
    }

    #[test]
    fn icon_codepoints_are_not_shadowed_by_inter() {
        use ab_glyph::{Font, FontRef};
        for bytes in [&include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..], &include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")[..]] {
            let inter = FontRef::try_from_slice(bytes).unwrap();
            for glyph in [icon::GEAR_SIX, icon::CAMERA, icon::CARET_RIGHT, icon::ARROWS_CLOCKWISE, icon::EYE, icon::LOCK_SIMPLE, icon::BROADCAST] {
                let c = glyph.chars().next().unwrap();
                assert_eq!(inter.glyph_id(c).0, 0, "Inter maps U+{:04X}", c as u32);
            }
            assert_ne!(inter.glyph_id('A').0, 0);
        }
    }

    #[test]
    fn phosphor_follows_the_text_font_in_every_family() {
        let f = font_definitions();
        for fam in [FontFamily::Proportional, semibold(), FontFamily::Monospace] {
            let list = &f.families[&fam];
            assert_eq!(list.get(1).map(String::as_str), Some("phosphor"), "{fam:?}: {list:?}");
        }
        assert_eq!(f.families[&icons_family()][0], "phosphor");
    }

    #[test]
    fn shortcut_tooltips() {
        assert_eq!(with_shortcut("Record", Some("Ctrl+R")), "Record   Ctrl+R");
        assert_eq!(with_shortcut("Record", None), "Record");
    }
}
