//! Studio mode (staged scene + Transition), undo/redo, multi-select,
//! copy/paste of layers and the visual parts of the control API.

use uuid::Uuid;

use super::WeavrApp;
use crate::control::Request;
use crate::model::{Canvas, Layer, LayerId, Project, SceneId, SourceKind, TransitionKind};

/// The project as undo/redo sees it: which scene is live is not an edit,
/// and portal restore tokens are runtime state.
pub(super) fn normalized(p: &Project) -> Project {
    let mut n = p.clone();
    n.active_scene = None;
    for s in &mut n.sources {
        if let SourceKind::Screen { restore_token, .. } = &mut s.kind {
            *restore_token = None;
        }
    }
    n
}

/// Paste `layers` into `scene` with fresh ids, offset so the copy is visible
/// when pasted into the same scene. Returns the new ids.
pub fn paste_layers(scene: &mut crate::model::Scene, layers: &[Layer], offset: f32) -> Vec<LayerId> {
    let mut ids = Vec::new();
    for l in layers {
        let mut n = l.clone();
        n.id = Uuid::new_v4();
        if scene.layers.iter().any(|o| o.name == n.name) {
            n.name = format!("{} copy", n.name);
        }
        for t in &mut n.transforms {
            t.rect.x += offset;
            t.rect.y += offset;
        }
        ids.push(n.id);
        scene.push_layer(n);
    }
    ids
}

impl WeavrApp {
    /// The scene the editor works on: the staged scene in Studio mode,
    /// otherwise the live one.
    pub(super) fn edit_scene_id(&self) -> Option<SceneId> {
        if self.studio {
            self.staged_scene.filter(|id| self.project.scene(*id).is_some()).or(self.project.active_scene)
        } else {
            self.project.active_scene
        }
    }

    /// A click on a scene: stage it in Studio mode, otherwise go live.
    pub(super) fn select_scene(&mut self, id: SceneId) {
        if self.studio {
            self.stage_scene(id);
        } else {
            self.switch_scene(id);
        }
    }

    pub(super) fn stage_scene(&mut self, id: SceneId) {
        if self.project.scene(id).is_none() {
            return;
        }
        if self.staged_scene != Some(id) {
            self.selected_layer = None;
            self.multi_selected.clear();
            self.drag = None;
        }
        self.staged_scene = Some(id);
        self.engine.set_staged(Some(id));
    }

    pub(super) fn set_studio_mode(&mut self, on: bool) {
        self.studio = on;
        if on {
            let s = self.staged_scene.filter(|id| self.project.scene(*id).is_some()).or(self.project.active_scene);
            self.staged_scene = s;
            self.engine.set_staged(s);
        } else {
            self.engine.set_staged(None);
        }
        self.selected_layer = None;
        self.multi_selected.clear();
    }

    /// Studio mode: send the staged scene live with the current transition.
    /// The old live scene becomes the staged one (swap), like OBS.
    pub(super) fn studio_transition(&mut self) {
        let Some(staged) = self.staged_scene else { return };
        let live = self.project.active_scene;
        if live == Some(staged) {
            return;
        }
        self.switch_scene(staged);
        if let Some(l) = live {
            self.staged_scene = Some(l);
            self.engine.set_staged(Some(l));
        }
    }

    /// Click selection: plain click selects one layer, Ctrl/Shift toggles.
    pub(super) fn click_select(&mut self, hit: Option<LayerId>, additive: bool) {
        match (hit, additive) {
            (Some(id), true) => {
                if let Some(p) = self.selected_layer.filter(|p| *p != id && !self.multi_selected.contains(p)) {
                    self.multi_selected.push(p);
                }
                if let Some(i) = self.multi_selected.iter().position(|x| *x == id) {
                    self.multi_selected.remove(i);
                    if self.selected_layer == Some(id) {
                        self.selected_layer = self.multi_selected.last().copied();
                    }
                } else {
                    self.multi_selected.push(id);
                    self.selected_layer = Some(id);
                }
            }
            (hit, _) => {
                self.multi_selected.clear();
                self.selected_layer = hit;
            }
        }
    }

    /// All selected layers in the edited scene, bottom to top.
    pub(super) fn selection(&self) -> Vec<LayerId> {
        let Some(scene) = self.edit_scene_id().and_then(|id| self.project.scene(id)) else { return vec![] };
        scene
            .layers
            .iter()
            .filter(|l| Some(l.id) == self.selected_layer || self.multi_selected.contains(&l.id))
            .map(|l| l.id)
            .collect()
    }

    pub(super) fn copy_selection(&mut self) {
        let Some(scene) = self.edit_scene_id().and_then(|id| self.project.scene(id)) else { return };
        let sel = self.selection();
        self.layer_clipboard = scene.layers.iter().filter(|l| sel.contains(&l.id)).cloned().collect();
        if !self.layer_clipboard.is_empty() {
            let n = self.layer_clipboard.len();
            self.toast(format!("Copied {n} layer{}", if n == 1 { "" } else { "s" }));
        }
    }

    pub(super) fn paste_clipboard(&mut self) {
        if self.layer_clipboard.is_empty() {
            return;
        }
        let Some(sid) = self.edit_scene_id() else { return };
        // Only paste layers whose source still exists.
        let clip: Vec<Layer> = self.layer_clipboard.iter().filter(|l| self.project.source(l.source).is_some()).cloned().collect();
        let same_scene = self.project.scene(sid).is_some_and(|s| clip.iter().any(|c| s.layer(c.id).is_some()));
        let offset = if same_scene { 24.0 } else { 0.0 };
        if let Some(scene) = self.project.scene_mut(sid) {
            let ids = paste_layers(scene, &clip, offset);
            self.selected_layer = ids.last().copied();
            self.multi_selected = ids;
            self.touch();
        }
    }

    pub(super) fn delete_selection(&mut self) {
        let sel = self.selection();
        if sel.len() <= 1 {
            self.delete_selected_layer();
            return;
        }
        if let Some(scene) = self.edit_scene_id().and_then(|id| self.project.scene_mut(id)) {
            scene.layers.retain(|l| !sel.contains(&l.id));
        }
        self.selected_layer = None;
        self.multi_selected.clear();
        self.touch();
    }

    pub(super) fn undo(&mut self) {
        let cur = normalized(&self.project);
        if let Some(prev) = self.history.undo(&cur) {
            self.restore(prev);
            self.toast("Undo");
        }
    }

    pub(super) fn redo(&mut self) {
        let cur = normalized(&self.project);
        if let Some(next) = self.history.redo(&cur) {
            self.restore(next);
            self.toast("Redo");
        }
    }

    /// Put a history snapshot back, keeping what is live and runtime tokens.
    fn restore(&mut self, mut p: Project) {
        let live = self.project.active_scene.filter(|id| p.scene(*id).is_some());
        p.active_scene = live.or_else(|| p.scenes.first().map(|s| s.id));
        for s in &mut p.sources {
            if let SourceKind::Screen { restore_token, .. } = &mut s.kind {
                if let Some(SourceKind::Screen { restore_token: cur, .. }) = self.project.source(s.id).map(|c| &c.kind) {
                    restore_token.clone_from(cur);
                }
            }
        }
        if p.active_scene != self.project.active_scene {
            // The live scene was deleted by the restore: cut to the new one.
            self.engine.set_staged(None);
        }
        self.project = p;
        if self.staged_scene.is_some_and(|id| self.project.scene(id).is_none()) {
            self.staged_scene = self.project.active_scene;
        }
        if self.studio {
            self.engine.set_staged(self.staged_scene);
        }
        let scene = self.edit_scene_id().and_then(|id| self.project.scene(id));
        if self.selected_layer.is_some_and(|l| scene.and_then(|s| s.layer(l)).is_none()) {
            self.selected_layer = None;
        }
        self.multi_selected.retain(|l| scene.and_then(|s| s.layer(*l)).is_some());
        self.drag = None;
        // Restoring is not a new edit: publish without recording a step.
        self.dirty = true;
        self.history_skip = true;
    }

    /// Record undo steps; call once per frame before `flush_edits`.
    pub(super) fn track_history(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if std::mem::take(&mut self.history_skip) {
            // The change this frame came from undo/redo itself.
            return;
        }
        if self.dirty {
            self.history.note_change(now);
        }
        let gesture = ctx.input(|i| i.pointer.any_down()) || self.drag.is_some();
        let typing = ctx.egui_wants_keyboard_input();
        let quiet = if typing { 0.6 } else { 0.0 };
        // Only snapshot when an edit is waiting (cloning the project every
        // frame would be wasteful).
        if self.history.pending() {
            let cur = normalized(&self.project);
            self.history.observe(&cur, now, gesture, quiet);
        }
    }

    /// Keyboard shortcuts for the editing features in this module.
    pub(super) fn visual_shortcuts(&mut self, ctx: &egui::Context) {
        // Keys typed into a browser page (Interact) belong to the page.
        let typing = ctx.egui_wants_keyboard_input() || self.browser_ui.captures_keyboard();
        // Copy/paste arrive as events, not key presses, on most platforms.
        let (copy, paste) = ctx.input(|i| {
            let mut c = false;
            let mut p = false;
            for e in &i.events {
                match e {
                    egui::Event::Copy => c = true,
                    egui::Event::Paste(_) => p = true,
                    _ => {}
                }
            }
            (c, p)
        });
        let (undo, redo, dup, all, enter, esc) = ctx.input_mut(|i| {
            let z = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
            let sz = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
            let y = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Y);
            let d = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::D);
            let a = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::A);
            // Check the Shift variant first so it is not taken as plain Ctrl+Z.
            let redo = i.consume_shortcut(&sz) || i.consume_shortcut(&y);
            let undo = !redo && i.consume_shortcut(&z);
            (undo, redo, i.consume_shortcut(&d), i.consume_shortcut(&a), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape))
        });
        if typing {
            return; // text fields keep their own undo, copy and paste
        }
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if copy {
            self.copy_selection();
        }
        if paste {
            self.paste_clipboard();
        }
        if dup {
            self.copy_selection();
            self.paste_clipboard();
        }
        if all {
            if let Some(scene) = self.edit_scene_id().and_then(|id| self.project.scene(id)) {
                self.multi_selected = scene.layers.iter().filter(|l| !l.locked).map(|l| l.id).collect();
                self.selected_layer = self.multi_selected.last().copied();
            }
        }
        if esc {
            self.multi_selected.clear();
        }
        if enter && self.studio {
            self.studio_transition();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Backspace)) && !self.multi_selected.is_empty() {
            self.delete_selection();
        }
    }

    fn find_scene(&self, key: &str) -> Option<SceneId> {
        Uuid::parse_str(key).ok().filter(|id| self.project.scene(*id).is_some()).or_else(|| self.project.find_scene_by_name(key).map(|s| s.id))
    }

    /// Control API requests owned by the visual features.
    pub(super) fn handle_visual_request(&mut self, req: Request) -> Result<(), String> {
        match req {
            Request::SetStudioMode { enabled } => {
                self.set_studio_mode(enabled);
                Ok(())
            }
            Request::SetStagedScene { scene } => {
                let id = self.find_scene(&scene).ok_or(format!("no scene named '{scene}'"))?;
                if !self.studio {
                    self.set_studio_mode(true);
                }
                self.stage_scene(id);
                Ok(())
            }
            Request::Transition => {
                if !self.studio {
                    return Err("studio mode is off".into());
                }
                self.studio_transition();
                Ok(())
            }
            Request::SetTransition { kind, duration_ms, canvas } => {
                let portrait = matches!(canvas.as_deref(), Some(c) if c.eq_ignore_ascii_case("portrait"));
                let mut t = if portrait { self.project.transition_for(Canvas::Portrait) } else { self.project.transition.clone() };
                if let Some(k) = kind {
                    t.kind = TransitionKind::ALL
                        .into_iter()
                        .find(|x| x.label().eq_ignore_ascii_case(&k))
                        .ok_or(format!("unknown transition '{k}'"))?;
                }
                if let Some(d) = duration_ms {
                    t.duration_ms = d.clamp(0, 10_000);
                }
                if portrait {
                    self.project.portrait_transition = Some(t);
                } else {
                    self.project.transition = t;
                }
                self.touch();
                Ok(())
            }
            Request::SetEffectEnabled { scene, layer, effect, enabled } => {
                let sid = match scene {
                    Some(s) => self.find_scene(&s).ok_or(format!("no scene named '{s}'"))?,
                    None => self.edit_scene_id().ok_or("no scene")?,
                };
                let sc = self.project.scene_mut(sid).ok_or("no scene")?;
                let l = sc
                    .layers
                    .iter_mut()
                    .find(|l| l.name.eq_ignore_ascii_case(&layer) || l.id.to_string() == layer)
                    .ok_or(format!("no layer '{layer}'"))?;
                let e = match effect.parse::<usize>() {
                    Ok(i) => l.effects.get_mut(i),
                    Err(_) => l.effects.iter_mut().find(|e| e.kind.label().eq_ignore_ascii_case(&effect)),
                }
                .ok_or(format!("no effect '{effect}' on '{layer}'"))?;
                e.enabled = enabled;
                self.touch();
                Ok(())
            }
            Request::Undo => {
                self.undo();
                Ok(())
            }
            Request::Redo => {
                self.redo();
                Ok(())
            }
            // Replay, chapters and hotkey actions (output branch).
            other => self.handle_extra_request(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::source::{Rgba, SourceConfig};

    #[test]
    fn paste_gives_fresh_ids_and_offsets() {
        let mut p = Project::default();
        let s = p.scenes[0].id;
        let src = SourceConfig::new("C", SourceKind::Color { color: Rgba([0, 0, 0, 255]), size: (4, 4) });
        let l = p.add_source_to_scene(s, src, 1080).unwrap();
        let copy = vec![p.scene(s).unwrap().layer(l).unwrap().clone()];
        let ids = paste_layers(p.scene_mut(s).unwrap(), &copy, 24.0);
        let sc = p.scene(s).unwrap();
        assert_eq!(sc.layers.len(), 2);
        assert_ne!(ids[0], l);
        assert_eq!(sc.layers[1].name, "C copy");
        assert_eq!(sc.layers[1].transform(Canvas::Landscape).rect.x, 24.0);
        assert_eq!(sc.layers[1].source, sc.layers[0].source);
    }

    #[test]
    fn normalized_ignores_live_scene_and_tokens() {
        let mut a = Project::default();
        a.add_source_to_scene(a.scenes[0].id, SourceConfig::new("S", SourceKind::Screen { restore_token: Some("x".into()), show_cursor: true }), 1080);
        let mut b = a.clone();
        b.active_scene = None;
        if let SourceKind::Screen { restore_token, .. } = &mut b.sources[0].kind {
            *restore_token = Some("y".into());
        }
        assert_eq!(normalized(&a), normalized(&b));
    }
}
