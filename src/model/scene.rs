//! Scenes, layers and the project (scene collection + sources).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::layout::{Crop, Rect, Transform};
use super::effects::{BlendMode, Effect, EffectPreset};
use super::source::{SourceConfig, SourceId, SourceKind};

pub type SceneId = Uuid;
pub type LayerId = Uuid;

/// The two output canvases, like Meld's dual-format layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Canvas {
    Landscape,
    Portrait,
}

impl Canvas {
    pub const ALL: [Canvas; 2] = [Canvas::Landscape, Canvas::Portrait];
    pub fn label(&self) -> &'static str {
        match self {
            Canvas::Landscape => "Landscape",
            Canvas::Portrait => "Portrait",
        }
    }
    /// Canvas size for a given "short side" (1080 -> 1920x1080 / 1080x1920).
    pub fn size(&self, short_side: u32) -> (u32, u32) {
        let long = (short_side as u64 * 16 / 9) as u32;
        let long = long + (long % 2); // encoders want even sizes
        match self {
            Canvas::Landscape => (long, short_side),
            Canvas::Portrait => (short_side, long),
        }
    }
    pub fn index(&self) -> usize {
        match self {
            Canvas::Landscape => 0,
            Canvas::Portrait => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub source: SourceId,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Per-canvas placement. Index with `Canvas::index()`.
    pub transforms: [Transform; 2],
    /// Show on each canvas (Landscape, Portrait).
    #[serde(default = "both")]
    pub on_canvas: [bool; 2],
    #[serde(default)]
    pub crop: Crop,
    /// Corner radius in canvas px.
    #[serde(default)]
    pub corner_radius: f32,
    /// 0.0..=1.0
    #[serde(default = "one")]
    pub opacity: f32,
    /// Mirror the content horizontally / vertically.
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    /// Independent corner radii [top-left, top-right, bottom-right,
    /// bottom-left] in canvas px. `None` = every corner uses `corner_radius`.
    #[serde(default)]
    pub corner_radii: Option<[f32; 4]>,
    #[serde(default)]
    pub blend: BlendMode,
    /// Effect stack, applied in order.
    #[serde(default)]
    pub effects: Vec<Effect>,
}

fn yes() -> bool {
    true
}
fn both() -> [bool; 2] {
    [true, true]
}
fn one() -> f32 {
    1.0
}

impl Layer {
    pub fn new(name: impl Into<String>, source: SourceId, short_side: u32) -> Self {
        let (lw, lh) = Canvas::Landscape.size(short_side);
        let (pw, ph) = Canvas::Portrait.size(short_side);
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            source,
            visible: true,
            locked: false,
            transforms: [Transform::full(lw as f32, lh as f32), Transform::full(pw as f32, ph as f32)],
            on_canvas: [true, true],
            crop: Crop::default(),
            corner_radius: 0.0,
            opacity: 1.0,
            flip_h: false,
            flip_v: false,
            corner_radii: None,
            blend: BlendMode::Normal,
            effects: Vec::new(),
        }
    }
    /// Effective radii [tl, tr, br, bl].
    pub fn radii(&self) -> [f32; 4] {
        self.corner_radii.unwrap_or([self.corner_radius; 4])
    }
    pub fn transform(&self, c: Canvas) -> &Transform {
        &self.transforms[c.index()]
    }
    pub fn transform_mut(&mut self, c: Canvas) -> &mut Transform {
        &mut self.transforms[c.index()]
    }
    pub fn shown_on(&self, c: Canvas) -> bool {
        self.visible && self.on_canvas[c.index()]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: SceneId,
    pub name: String,
    /// Bottom-to-top draw order: `layers[0]` is drawn first (furthest back).
    #[serde(default)]
    pub layers: Vec<Layer>,
}

impl Scene {
    pub fn new(name: impl Into<String>) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), layers: Vec::new() }
    }
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }
    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }
    /// Add on top.
    pub fn push_layer(&mut self, layer: Layer) -> LayerId {
        let id = layer.id;
        self.layers.push(layer);
        id
    }
    pub fn remove_layer(&mut self, id: LayerId) -> Option<Layer> {
        let i = self.layer_index(id)?;
        Some(self.layers.remove(i))
    }
    /// Move a layer up (towards the top/front) by `delta` (negative = down).
    pub fn move_layer(&mut self, id: LayerId, delta: isize) -> bool {
        let Some(i) = self.layer_index(id) else { return false };
        let j = (i as isize + delta).clamp(0, self.layers.len() as isize - 1) as usize;
        if i == j {
            return false;
        }
        let l = self.layers.remove(i);
        self.layers.insert(j, l);
        true
    }
    /// Topmost visible, unlocked layer under a canvas point.
    pub fn hit_test(&self, canvas: Canvas, x: f32, y: f32) -> Option<LayerId> {
        self.layers
            .iter()
            .rev()
            .filter(|l| l.shown_on(canvas) && !l.locked)
            .find(|l| l.transform(canvas).contains(x, y))
            .map(|l| l.id)
    }
    /// Every unlocked, visible layer under the point, topmost first.
    pub fn hits_at(&self, canvas: Canvas, x: f32, y: f32) -> Vec<LayerId> {
        self.layers
            .iter()
            .rev()
            .filter(|l| l.shown_on(canvas) && !l.locked && l.transform(canvas).contains(x, y))
            .map(|l| l.id)
            .collect()
    }
    /// The layer a click/drag at the point should grab: the selected layer
    /// when the point is inside it (so a full-canvas overlay on top doesn't
    /// steal every click), else the topmost layer there. With `cycle`
    /// (alt-click) it picks the next layer below the selected one, wrapping.
    pub fn pick(&self, canvas: Canvas, x: f32, y: f32, selected: Option<LayerId>, cycle: bool) -> Option<LayerId> {
        let hits = self.hits_at(canvas, x, y);
        let pos = selected.and_then(|s| hits.iter().position(|h| *h == s));
        match (pos, cycle) {
            (Some(i), true) => Some(hits[(i + 1) % hits.len()]),
            (Some(i), false) => Some(hits[i]),
            (None, _) => hits.first().copied(),
        }
    }
    /// Deep copy with fresh scene and layer ids (sources are shared).
    pub fn duplicate(&self, name: impl Into<String>) -> Scene {
        let mut s = self.clone();
        s.id = Uuid::new_v4();
        s.name = name.into();
        for l in &mut s.layers {
            l.id = Uuid::new_v4();
        }
        s
    }
}

/// Everything the user builds: sources and scenes. Saved as project.toml.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub sources: Vec<SourceConfig>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    pub active_scene: Option<SceneId>,
    #[serde(default)]
    pub audio: crate::audio::mixer::MixerConfig,
    #[serde(default)]
    pub transition: super::transition::TransitionSettings,
    /// Transition used on the Portrait canvas; `None` = same as `transition`.
    #[serde(default)]
    pub portrait_transition: Option<super::transition::TransitionSettings>,
    /// Saved effect stacks ("presets") reusable on any layer.
    #[serde(default)]
    pub effect_presets: Vec<EffectPreset>,
}

impl Default for Project {
    fn default() -> Self {
        let mut p = Project {
            sources: vec![],
            scenes: vec![],
            active_scene: None,
            audio: Default::default(),
            transition: Default::default(),
            portrait_transition: None,
            effect_presets: Vec::new(),
        };
        let id = p.add_scene("Scene 1");
        p.active_scene = Some(id);
        p
    }
}

impl Project {
    pub fn scene(&self, id: SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id)
    }
    pub fn scene_mut(&mut self, id: SceneId) -> Option<&mut Scene> {
        self.scenes.iter_mut().find(|s| s.id == id)
    }
    pub fn scene_index(&self, id: SceneId) -> Option<usize> {
        self.scenes.iter().position(|s| s.id == id)
    }
    pub fn active(&self) -> Option<&Scene> {
        self.active_scene.and_then(|id| self.scene(id))
    }
    pub fn source(&self, id: SourceId) -> Option<&SourceConfig> {
        self.sources.iter().find(|s| s.id == id)
    }
    pub fn source_mut(&mut self, id: SourceId) -> Option<&mut SourceConfig> {
        self.sources.iter_mut().find(|s| s.id == id)
    }
    /// Transition settings used on a canvas.
    pub fn transition_for(&self, c: Canvas) -> super::transition::TransitionSettings {
        match c {
            Canvas::Portrait => self.portrait_transition.clone().unwrap_or_else(|| self.transition.clone()),
            Canvas::Landscape => self.transition.clone(),
        }
    }
    pub fn find_scene_by_name(&self, name: &str) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// A name not already used by a scene, e.g. "Scene 3".
    pub fn unique_scene_name(&self, base: &str) -> String {
        if !self.scenes.iter().any(|s| s.name == base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !self.scenes.iter().any(|s| &s.name == n)).unwrap()
    }

    pub fn add_scene(&mut self, name: &str) -> SceneId {
        let name = self.unique_scene_name(name);
        let s = Scene::new(name);
        let id = s.id;
        self.scenes.push(s);
        if self.active_scene.is_none() {
            self.active_scene = Some(id);
        }
        id
    }

    pub fn rename_scene(&mut self, id: SceneId, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        match self.scene_mut(id) {
            Some(s) => {
                s.name = name.to_string();
                true
            }
            None => false,
        }
    }

    pub fn duplicate_scene(&mut self, id: SceneId) -> Option<SceneId> {
        let i = self.scene_index(id)?;
        let name = self.unique_scene_name(&format!("{} copy", self.scenes[i].name));
        let dup = self.scenes[i].duplicate(name);
        let new_id = dup.id;
        self.scenes.insert(i + 1, dup);
        Some(new_id)
    }

    /// Remove a scene; refuses to delete the last one. Fixes up the active scene.
    pub fn remove_scene(&mut self, id: SceneId) -> bool {
        if self.scenes.len() <= 1 {
            return false;
        }
        let Some(i) = self.scene_index(id) else { return false };
        self.scenes.remove(i);
        self.audio.scene_overrides.remove(&id);
        if self.active_scene == Some(id) {
            self.active_scene = Some(self.scenes[i.min(self.scenes.len() - 1)].id);
        }
        true
    }

    /// Move scene from index `from` to index `to` in the list.
    pub fn reorder_scene(&mut self, from: usize, to: usize) -> bool {
        if from >= self.scenes.len() || to >= self.scenes.len() || from == to {
            return false;
        }
        let s = self.scenes.remove(from);
        self.scenes.insert(to, s);
        true
    }

    /// Register a source and add a layer for it on top of `scene`.
    pub fn add_source_to_scene(&mut self, scene: SceneId, src: SourceConfig, short_side: u32) -> Option<LayerId> {
        let sid = src.id;
        let has_video = src.kind.has_video();
        let name = src.name.clone();
        let text_or_color = matches!(src.kind, SourceKind::Text { .. });
        self.sources.push(src);
        self.audio.ensure_channel(sid, self.sources.iter().find(|s| s.id == sid).map(|s| s.kind.has_audio()).unwrap_or(false));
        if !has_video {
            return None; // audio-only sources live in the mixer, not as layers
        }
        let mut layer = Layer::new(name, sid, short_side);
        if text_or_color {
            // Text should not be stretched over the full canvas by default.
            for c in Canvas::ALL {
                let (cw, ch) = c.size(short_side);
                let t = layer.transform_mut(c);
                t.rect = Rect::new(cw as f32 * 0.1, ch as f32 * 0.4, cw as f32 * 0.8, ch as f32 * 0.2);
            }
        }
        self.scene_mut(scene).map(|s| s.push_layer(layer))
    }

    /// Add an existing source as a new layer.
    pub fn add_layer_for_source(&mut self, scene: SceneId, source: SourceId, short_side: u32) -> Option<LayerId> {
        let name = self.source(source)?.name.clone();
        let layer = Layer::new(name, source, short_side);
        self.scene_mut(scene).map(|s| s.push_layer(layer))
    }

    /// Delete sources no layer references and that have no audio channel use.
    pub fn remove_source(&mut self, id: SourceId) {
        self.sources.retain(|s| s.id != id);
        for sc in &mut self.scenes {
            sc.layers.retain(|l| l.source != id);
        }
        self.audio.channels.retain(|c| c.source != id);
        for o in self.audio.scene_overrides.values_mut() {
            o.remove(&id);
        }
    }

    /// Rescale every layer when the canvas short side changes (e.g. 1080 -> 720).
    pub fn rescale(&mut self, from_short: u32, to_short: u32) {
        if from_short == to_short || from_short == 0 {
            return;
        }
        let s = to_short as f32 / from_short as f32;
        for sc in &mut self.scenes {
            for l in &mut sc.layers {
                for t in &mut l.transforms {
                    t.rect = Rect::new(t.rect.x * s, t.rect.y * s, t.rect.w * s, t.rect.h * s);
                }
                l.corner_radius *= s;
                if let Some(r) = &mut l.corner_radii {
                    *r = r.map(|v| v * s);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::source::{Rgba, SourceKind};

    fn color_src() -> SourceConfig {
        SourceConfig::new("Color", SourceKind::Color { color: Rgba([1, 2, 3, 255]), size: (16, 16) })
    }

    #[test]
    fn pick_prefers_selected_and_alt_cycles() {
        use crate::model::layout::Rect;
        let mut sc = Scene::new("s");
        let mut cam = Layer::new("cam", Uuid::new_v4(), 1080);
        cam.transform_mut(Canvas::Landscape).rect = Rect::new(100.0, 100.0, 400.0, 300.0);
        let mut overlay = Layer::new("overlay", Uuid::new_v4(), 1080);
        overlay.transform_mut(Canvas::Landscape).rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let (cam_id, ov_id) = (cam.id, overlay.id);
        sc.push_layer(cam);
        sc.push_layer(overlay);
        // nothing selected: topmost wins
        assert_eq!(sc.pick(Canvas::Landscape, 200.0, 200.0, None, false), Some(ov_id));
        // the selected camera under a full-canvas overlay stays grabbable
        assert_eq!(sc.pick(Canvas::Landscape, 200.0, 200.0, Some(cam_id), false), Some(cam_id));
        // outside the camera the overlay is picked
        assert_eq!(sc.pick(Canvas::Landscape, 1000.0, 900.0, Some(cam_id), false), Some(ov_id));
        // alt-click cycles downwards and wraps
        assert_eq!(sc.pick(Canvas::Landscape, 200.0, 200.0, Some(ov_id), true), Some(cam_id));
        assert_eq!(sc.pick(Canvas::Landscape, 200.0, 200.0, Some(cam_id), true), Some(ov_id));
        // a locked overlay never steals clicks
        sc.layer_mut(ov_id).unwrap().locked = true;
        assert_eq!(sc.pick(Canvas::Landscape, 200.0, 200.0, None, false), Some(cam_id));
    }

    #[test]
    fn canvas_sizes() {
        assert_eq!(Canvas::Landscape.size(1080), (1920, 1080));
        assert_eq!(Canvas::Portrait.size(1080), (1080, 1920));
        assert_eq!(Canvas::Landscape.size(720), (1280, 720));
    }

    #[test]
    fn default_project_has_one_active_scene() {
        let p = Project::default();
        assert_eq!(p.scenes.len(), 1);
        assert_eq!(p.active_scene, Some(p.scenes[0].id));
    }

    #[test]
    fn add_rename_duplicate_reorder_remove() {
        let mut p = Project::default();
        let a = p.scenes[0].id;
        let b = p.add_scene("Scene 1");
        assert_eq!(p.scene(b).unwrap().name, "Scene 1 2");
        assert!(p.rename_scene(b, "  Just Chatting "));
        assert_eq!(p.scene(b).unwrap().name, "Just Chatting");
        assert!(!p.rename_scene(b, "   "));

        p.add_source_to_scene(a, color_src(), 1080).unwrap();
        let d = p.duplicate_scene(a).unwrap();
        assert_eq!(p.scenes[1].id, d);
        assert_eq!(p.scene(d).unwrap().name, "Scene 1 copy");
        let (la, ld) = (&p.scene(a).unwrap().layers[0], &p.scene(d).unwrap().layers[0]);
        assert_ne!(la.id, ld.id);
        assert_eq!(la.source, ld.source);

        assert!(p.reorder_scene(2, 0));
        assert_eq!(p.scenes[0].id, b);
        assert!(!p.reorder_scene(0, 9));

        p.active_scene = Some(b);
        assert!(p.remove_scene(b));
        assert_eq!(p.active_scene, Some(p.scenes[0].id));
        assert!(p.remove_scene(d));
        assert!(!p.remove_scene(a), "last scene must stay");
    }

    #[test]
    fn layer_reorder_and_hit_test() {
        let mut p = Project::default();
        let s = p.scenes[0].id;
        let l1 = p.add_source_to_scene(s, color_src(), 1080).unwrap();
        let l2 = p.add_source_to_scene(s, color_src(), 1080).unwrap();
        let sc = p.scene_mut(s).unwrap();
        // l2 on top
        assert_eq!(sc.hit_test(Canvas::Landscape, 10.0, 10.0), Some(l2));
        sc.layer_mut(l2).unwrap().locked = true;
        assert_eq!(sc.hit_test(Canvas::Landscape, 10.0, 10.0), Some(l1));
        sc.layer_mut(l2).unwrap().locked = false;
        assert!(sc.move_layer(l2, -1));
        assert_eq!(sc.layers[0].id, l2);
        assert!(!sc.move_layer(l2, -5));
        sc.layer_mut(l1).unwrap().visible = false;
        assert_eq!(sc.hit_test(Canvas::Landscape, 10.0, 10.0), Some(l2));
        sc.layer_mut(l2).unwrap().on_canvas[1] = false;
        assert_eq!(sc.hit_test(Canvas::Portrait, 10.0, 10.0), None);
    }

    #[test]
    fn audio_sources_do_not_create_layers() {
        let mut p = Project::default();
        let s = p.scenes[0].id;
        let mic = SourceConfig::new("Mic", SourceKind::AudioInput { device: None });
        let mic_id = mic.id;
        assert!(p.add_source_to_scene(s, mic, 1080).is_none());
        assert!(p.audio.channels.iter().any(|c| c.source == mic_id));
        p.remove_source(mic_id);
        assert!(p.audio.channels.is_empty());
    }

    #[test]
    fn rescale_layers() {
        let mut p = Project::default();
        let s = p.scenes[0].id;
        p.add_source_to_scene(s, color_src(), 1080).unwrap();
        p.rescale(1080, 720);
        let r = p.scenes[0].layers[0].transform(Canvas::Landscape).rect;
        assert_eq!((r.w, r.h), (1280.0, 720.0));
    }
}
