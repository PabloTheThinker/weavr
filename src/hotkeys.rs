//! Hotkeys: every Weavr action has a stable name (`toggle_recording`,
//! `scene:2`, `mute:Mic` …) that works the same from
//! - an in-window shortcut (egui, while Weavr has focus),
//! - the xdg-desktop-portal GlobalShortcuts portal (KDE, GNOME 48+ …),
//! - a compositor bind that runs `weavr --action <name>`, which talks to the
//!   running instance over the control API. On Hyprland that is the
//!   reliable path, so the editor prints ready-to-paste `bind = …` lines.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// A named action.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    ToggleRecording,
    StartRecording,
    StopRecording,
    GoLive,
    EndStream,
    ToggleReplay,
    SaveClip,
    AddChapter,
    ToggleVirtualCamera,
    /// 1-based scene position.
    Scene(usize),
    /// Source name (case-insensitive) or id.
    ToggleMute(String),
}

impl Action {
    /// Actions that need no parameter, in menu order.
    pub const FIXED: [Action; 9] = [
        Action::ToggleRecording,
        Action::StartRecording,
        Action::StopRecording,
        Action::GoLive,
        Action::EndStream,
        Action::ToggleReplay,
        Action::SaveClip,
        Action::AddChapter,
        Action::ToggleVirtualCamera,
    ];

    pub fn name(&self) -> String {
        match self {
            Action::ToggleRecording => "toggle_recording".into(),
            Action::StartRecording => "start_recording".into(),
            Action::StopRecording => "stop_recording".into(),
            Action::GoLive => "go_live".into(),
            Action::EndStream => "end_stream".into(),
            Action::ToggleReplay => "toggle_replay".into(),
            Action::SaveClip => "save_clip".into(),
            Action::AddChapter => "add_chapter".into(),
            Action::ToggleVirtualCamera => "toggle_virtual_camera".into(),
            Action::Scene(n) => format!("scene:{n}"),
            Action::ToggleMute(s) => format!("mute:{s}"),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Action::ToggleRecording => "Start/stop recording".into(),
            Action::StartRecording => "Start recording".into(),
            Action::StopRecording => "Stop recording".into(),
            Action::GoLive => "Go live".into(),
            Action::EndStream => "End stream".into(),
            Action::ToggleReplay => "Replay buffer on/off".into(),
            Action::SaveClip => "Save clip".into(),
            Action::AddChapter => "Add chapter marker".into(),
            Action::ToggleVirtualCamera => "Virtual camera on/off".into(),
            Action::Scene(n) => format!("Switch to scene {n}"),
            Action::ToggleMute(s) => format!("Mute/unmute {s}"),
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        let s = s.trim();
        if let Some(n) = s.strip_prefix("scene:") {
            return n.trim().parse().ok().filter(|n| *n >= 1).map(Action::Scene);
        }
        if let Some(src) = s.strip_prefix("mute:") {
            let src = src.trim();
            return (!src.is_empty()).then(|| Action::ToggleMute(src.to_string()));
        }
        Action::FIXED.iter().find(|a| a.name() == s).cloned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Action name, see [`Action::name`].
    pub action: String,
    /// "Ctrl+Shift+R", "F9", "Super+Alt+1" …
    pub keys: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeySettings {
    pub bindings: Vec<Binding>,
    /// Also register the bindings with the GlobalShortcuts portal so they
    /// work while Weavr is not focused (where the desktop supports it).
    pub global: bool,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self { bindings: Vec::new(), global: true }
    }
}

/// Parsed key combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
    pub key: egui::Key,
}

impl Combo {
    pub fn parse(s: &str) -> Option<Combo> {
        let mut c = Combo { ctrl: false, shift: false, alt: false, logo: false, key: egui::Key::Escape };
        let mut key = None;
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => c.ctrl = true,
                "shift" => c.shift = true,
                "alt" => c.alt = true,
                "super" | "logo" | "meta" | "win" | "mod4" => c.logo = true,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = key_from_name(part);
                    key?;
                }
            }
        }
        c.key = key?;
        Some(c)
    }

    pub fn from_event(key: egui::Key, m: egui::Modifiers) -> Combo {
        Combo { ctrl: m.ctrl, shift: m.shift, alt: m.alt, logo: m.mac_cmd || (m.command && !m.ctrl), key }
    }

    /// Canonical "Ctrl+Shift+R".
    pub fn to_string_canonical(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        if self.logo {
            v.push("Super".into());
        }
        if self.ctrl {
            v.push("Ctrl".into());
        }
        if self.alt {
            v.push("Alt".into());
        }
        if self.shift {
            v.push("Shift".into());
        }
        v.push(self.key.name().to_string());
        v.join("+")
    }

    pub fn egui_shortcut(&self) -> egui::KeyboardShortcut {
        let mut m = egui::Modifiers::NONE;
        m.ctrl = self.ctrl;
        m.shift = self.shift;
        m.alt = self.alt;
        m.command = self.ctrl;
        egui::KeyboardShortcut::new(m, self.key)
    }

    /// The xdg "shortcuts" spec trigger: "CTRL+SHIFT+r".
    pub fn portal_trigger(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        if self.ctrl {
            v.push("CTRL".into());
        }
        if self.alt {
            v.push("ALT".into());
        }
        if self.shift {
            v.push("SHIFT".into());
        }
        if self.logo {
            v.push("LOGO".into());
        }
        v.push(keysym(self.key));
        v.join("+")
    }

    /// Hyprland `bind = MODS, key, exec, weavr --action name`.
    pub fn hyprland_bind(&self, exe: &str, action: &str) -> String {
        let mut mods: Vec<&str> = Vec::new();
        if self.logo {
            mods.push("SUPER");
        }
        if self.ctrl {
            mods.push("CTRL");
        }
        if self.alt {
            mods.push("ALT");
        }
        if self.shift {
            mods.push("SHIFT");
        }
        let quoted = if action.chars().all(|c| c.is_ascii_alphanumeric() || "_:-".contains(c)) {
            action.to_string()
        } else {
            format!("'{}'", action.replace('\'', "'\\''"))
        };
        format!("bind = {}, {}, exec, {exe} --action {quoted}", mods.join(" "), keysym(self.key))
    }
}

fn key_from_name(s: &str) -> Option<egui::Key> {
    if let Some(k) = egui::Key::from_name(s) {
        return Some(k);
    }
    // Accept lowercase letters and bare digits.
    let up = s.to_ascii_uppercase();
    egui::Key::from_name(&up).or_else(|| if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() { egui::Key::from_name(&format!("Num{s}")) } else { None })
}

/// X keysym-ish name for a key (what Hyprland and the portal expect).
fn keysym(k: egui::Key) -> String {
    let n = k.name();
    if let Some(d) = n.strip_prefix("Num") {
        if d.len() == 1 {
            return d.to_string();
        }
    }
    if n.len() == 1 {
        return n.to_ascii_lowercase();
    }
    match k {
        egui::Key::Space => "space".into(),
        egui::Key::Enter => "Return".into(),
        egui::Key::Escape => "Escape".into(),
        egui::Key::PageUp => "Prior".into(),
        egui::Key::PageDown => "Next".into(),
        _ => n.to_string(),
    }
}

pub fn is_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

/// Path of the running executable for `bind = … exec` lines.
pub fn exe_path() -> String {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().to_string()).filter(|p| !p.contains(' ')).unwrap_or_else(|| "weavr".into())
}

/// Lines to paste into ~/.config/hypr/hyprland.conf.
pub fn hyprland_config(bindings: &[Binding], exe: &str) -> String {
    let mut out = String::from("# Weavr hotkeys (generated)\n");
    for b in bindings {
        match Combo::parse(&b.keys) {
            Some(c) if Action::parse(&b.action).is_some() => {
                out.push_str(&c.hyprland_bind(exe, &b.action));
                out.push('\n');
            }
            _ => out.push_str(&format!("# skipped (unparsed): {} = {}\n", b.action, b.keys)),
        }
    }
    out
}

// ---- GlobalShortcuts portal --------------------------------------------------

/// Actions the portal activated, drained by the UI every frame.
static PORTAL_ACTIVATED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// What the portal said (for the settings page).
static PORTAL_STATUS: Mutex<String> = Mutex::new(String::new());

pub fn take_portal_actions() -> Vec<String> {
    PORTAL_ACTIVATED.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

pub fn portal_status() -> String {
    PORTAL_STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

fn set_status(s: impl Into<String>) {
    if let Ok(mut st) = PORTAL_STATUS.lock() {
        *st = s.into();
    }
}

/// Register the bindings with the GlobalShortcuts portal and forward
/// activations. Each call starts a new session; the desktop may show a
/// dialog to confirm or change the keys.
pub fn spawn_portal(rt: &tokio::runtime::Handle, bindings: Vec<Binding>, wake: impl Fn() + Send + Sync + 'static) {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let shortcuts: Vec<NewShortcut> = bindings
        .iter()
        .filter_map(|b| {
            let a = Action::parse(&b.action)?;
            let trigger = Combo::parse(&b.keys).map(|c| c.portal_trigger());
            Some(NewShortcut::new(b.action.clone(), a.label()).preferred_trigger(trigger.as_deref()))
        })
        .collect();
    if shortcuts.is_empty() {
        set_status("No hotkeys to register.");
        return;
    }
    rt.spawn(async move {
        let run = async {
            let portal = GlobalShortcuts::new().await?;
            let session = portal.create_session(Default::default()).await?;
            let resp = portal.bind_shortcuts(&session, &shortcuts, None, Default::default()).await?.response()?;
            let bound: Vec<String> = resp.shortcuts().iter().map(|s| format!("{} → {}", s.id(), s.trigger_description())).collect();
            set_status(format!("Registered with the desktop: {}", bound.join(", ")));
            let mut stream = portal.receive_activated().await?;
            while let Some(a) = stream.next().await {
                if let Ok(mut v) = PORTAL_ACTIVATED.lock() {
                    v.push(a.shortcut_id().to_string());
                }
                wake();
            }
            drop(session);
            Ok::<(), ashpd::Error>(())
        };
        if let Err(e) = run.await {
            tracing::info!("GlobalShortcuts portal unavailable: {e}");
            set_status(format!("Global shortcuts portal not available ({e}). Use compositor binds with `weavr --action`."));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_names_round_trip() {
        for a in Action::FIXED.iter().cloned().chain([Action::Scene(3), Action::ToggleMute("Desk Mic".into())]) {
            assert_eq!(Action::parse(&a.name()), Some(a.clone()), "{}", a.name());
            assert!(!a.label().is_empty());
        }
        assert_eq!(Action::parse("scene:0"), None);
        assert_eq!(Action::parse("mute:"), None);
        assert_eq!(Action::parse("explode"), None);
    }

    #[test]
    fn combos_parse_and_format() {
        let c = Combo::parse("ctrl+Shift+r").unwrap();
        assert!(c.ctrl && c.shift && !c.alt && !c.logo);
        assert_eq!(c.key, egui::Key::R);
        assert_eq!(c.to_string_canonical(), "Ctrl+Shift+R");
        assert_eq!(c.portal_trigger(), "CTRL+SHIFT+r");
        assert_eq!(Combo::parse(&c.to_string_canonical()), Some(c));
        let f = Combo::parse("Super+Alt+F9").unwrap();
        assert_eq!(f.hyprland_bind("weavr", "toggle_recording"), "bind = SUPER ALT, F9, exec, weavr --action toggle_recording");
        let d = Combo::parse("Super+1").unwrap();
        assert_eq!(d.hyprland_bind("weavr", "scene:1"), "bind = SUPER, 1, exec, weavr --action scene:1");
        assert_eq!(
            Combo::parse("F10").unwrap().hyprland_bind("/usr/bin/weavr", "mute:Desk Mic"),
            "bind = , F10, exec, /usr/bin/weavr --action 'mute:Desk Mic'"
        );
        assert!(Combo::parse("Ctrl+").is_none());
        assert!(Combo::parse("Ctrl+A+B").is_none());
        assert!(Combo::parse("Hyper+Q").is_none());
    }

    #[test]
    fn hyprland_config_lists_valid_bindings() {
        let b = vec![Binding { action: "save_clip".into(), keys: "F8".into() }, Binding { action: "nope".into(), keys: "F7".into() }];
        let cfg = hyprland_config(&b, "weavr");
        assert!(cfg.contains("bind = , F8, exec, weavr --action save_clip"));
        assert!(cfg.contains("# skipped"));
    }
}
