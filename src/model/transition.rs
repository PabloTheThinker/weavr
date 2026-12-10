//! Scene transitions: Cut, Fade, Morph (layers that share a source glide),
//! Move (layers matched by name glide, like Meld / OBS Move) and Stinger
//! (a video plays over the switch, optionally with a track matte).
//! Pure functions that turn (from scene, to scene, progress) into a list of
//! things to draw.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::effects::{BlendMode, EffectKind};
use super::layout::{Crop, Transform};
use super::scene::{Canvas, Layer, Scene, SceneId};
use super::source::SourceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Cut,
    Fade,
    #[default]
    Morph,
    Move,
    Stinger,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 5] =
        [TransitionKind::Cut, TransitionKind::Fade, TransitionKind::Morph, TransitionKind::Move, TransitionKind::Stinger];
    pub fn label(&self) -> &'static str {
        match self {
            TransitionKind::Cut => "Cut",
            TransitionKind::Fade => "Fade",
            TransitionKind::Morph => "Morph",
            TransitionKind::Move => "Move",
            TransitionKind::Stinger => "Stinger",
        }
    }
    pub fn hint(&self) -> &'static str {
        match self {
            TransitionKind::Cut => "Switch instantly",
            TransitionKind::Fade => "Crossfade the two scenes",
            TransitionKind::Morph => "Layers that use the same source glide to their new place",
            TransitionKind::Move => "Layers with the same name glide to their new place (falls back to same source)",
            TransitionKind::Stinger => "Play a video over the switch; the scene changes at the cut point",
        }
    }
}

/// Easing curves for Fade / Morph / Move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    /// Overshoots a little and settles (back-out).
    Overshoot,
    Bounce,
}

impl Easing {
    pub const ALL: [Easing; 6] = [Easing::Linear, Easing::EaseIn, Easing::EaseOut, Easing::EaseInOut, Easing::Overshoot, Easing::Bounce];
    pub fn label(&self) -> &'static str {
        match self {
            Easing::Linear => "Linear",
            Easing::EaseIn => "Ease in",
            Easing::EaseOut => "Ease out",
            Easing::EaseInOut => "Ease in-out",
            Easing::Overshoot => "Overshoot",
            Easing::Bounce => "Bounce",
        }
    }
    /// Map linear progress 0..1 to eased progress (0 -> 0, 1 -> 1; Overshoot
    /// goes slightly past 1 in between).
    pub fn apply(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOut => ease_in_out(t),
            Easing::Overshoot => {
                let c1 = 1.70158;
                let c3 = c1 + 1.0;
                1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
            }
            Easing::Bounce => bounce_out(t),
        }
    }
}

fn bounce_out(t: f32) -> f32 {
    let (n1, d1) = (7.5625, 2.75);
    if t < 1.0 / d1 {
        n1 * t * t
    } else if t < 2.0 / d1 {
        let t = t - 1.5 / d1;
        n1 * t * t + 0.75
    } else if t < 2.5 / d1 {
        let t = t - 2.25 / d1;
        n1 * t * t + 0.9375
    } else {
        let t = t - 2.625 / d1;
        n1 * t * t + 0.984375
    }
}

/// How a stinger video carries its track matte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MatteLayout {
    /// No matte: the scene cuts at the cut point under the video.
    #[default]
    None,
    /// Colour on the left half, matte on the right half.
    SideBySide,
    /// Colour on the top half, matte on the bottom half.
    TopBottom,
    /// The whole video is the matte; nothing is drawn on top.
    MaskOnly,
}

impl MatteLayout {
    pub const ALL: [MatteLayout; 4] = [MatteLayout::None, MatteLayout::SideBySide, MatteLayout::TopBottom, MatteLayout::MaskOnly];
    pub fn label(&self) -> &'static str {
        match self {
            MatteLayout::None => "No matte",
            MatteLayout::SideBySide => "Packed: side by side",
            MatteLayout::TopBottom => "Packed: top / bottom",
            MatteLayout::MaskOnly => "Matte only",
        }
    }
    /// (colour UV rect, matte UV rect) as (x, y, w, h) in the video frame.
    pub fn uv_rects(&self) -> ([f32; 4], [f32; 4]) {
        match self {
            MatteLayout::None => ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0]),
            MatteLayout::SideBySide => ([0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 1.0]),
            MatteLayout::TopBottom => ([0.0, 0.0, 1.0, 0.5], [0.0, 0.5, 1.0, 0.5]),
            MatteLayout::MaskOnly => ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StingerSettings {
    /// Video file (WebM with alpha, MP4, MOV…).
    #[serde(default)]
    pub path: String,
    /// When the scene switches, in ms from the start of the video.
    #[serde(default = "default_cut")]
    pub cut_ms: u32,
    #[serde(default)]
    pub matte: MatteLayout,
    #[serde(default)]
    pub invert_matte: bool,
}

fn default_cut() -> u32 {
    500
}

impl Default for StingerSettings {
    fn default() -> Self {
        Self { path: String::new(), cut_ms: default_cut(), matte: MatteLayout::None, invert_matte: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionSettings {
    pub kind: TransitionKind,
    pub duration_ms: u32,
    #[serde(default)]
    pub easing: Easing,
    #[serde(default)]
    pub stinger: StingerSettings,
}

impl Default for TransitionSettings {
    fn default() -> Self {
        Self { kind: TransitionKind::Morph, duration_ms: 400, easing: Easing::EaseInOut, stinger: StingerSettings::default() }
    }
}

/// Smooth ease-in-out (cubic).
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// The source id the compositor uses for the stinger video's frames.
pub const STINGER_SOURCE: SourceId = Uuid::from_u128(0x5717_6e72_0000_4000_8000_0000_0000_0001);

/// One textured quad for the compositor.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    pub source: SourceId,
    pub transform: Transform,
    pub crop: Crop,
    /// Corner radii [tl, tr, br, bl] in canvas px.
    pub radii: [f32; 4],
    pub opacity: f32,
    /// Mirror horizontally / vertically.
    pub flip: [bool; 2],
    pub blend: BlendMode,
    /// Enabled, non-trivial effects, in order.
    pub effects: Vec<EffectKind>,
}

impl DrawItem {
    /// A plain opaque quad with no effects.
    pub fn new(source: SourceId, transform: Transform) -> Self {
        Self {
            source,
            transform,
            crop: Crop::default(),
            radii: [0.0; 4],
            opacity: 1.0,
            flip: [false, false],
            blend: BlendMode::Normal,
            effects: Vec::new(),
        }
    }
    pub fn from_layer(l: &Layer, canvas: Canvas) -> Self {
        DrawItem {
            source: l.source,
            transform: *l.transform(canvas),
            crop: l.crop,
            radii: l.radii(),
            opacity: l.opacity.clamp(0.0, 1.0),
            flip: [l.flip_h, l.flip_v],
            blend: l.blend,
            effects: l.effects.iter().filter(|e| e.enabled && !e.kind.is_noop()).map(|e| e.kind.clone()).collect(),
        }
    }
}

/// What the compositor should render for one canvas this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum FramePlan {
    /// Draw these items directly into the canvas (bottom to top).
    Direct(Vec<DrawItem>),
    /// Render `from` and `to` to their own targets, then blend `to` over
    /// `from` with alpha `t` (a true crossfade).
    Crossfade { from: Vec<DrawItem>, to: Vec<DrawItem>, t: f32 },
    /// A stinger in progress. Without a matte the canvas shows `from`
    /// before the cut and `to` after it; with a matte, `to` is revealed
    /// where the matte is white. The stinger video (`STINGER_SOURCE`) is
    /// drawn on top unless the layout is `MaskOnly`.
    Stinger { from: Vec<DrawItem>, to: Vec<DrawItem>, cut: bool, matte: MatteLayout, invert: bool },
}

pub fn scene_items(scene: &Scene, canvas: Canvas) -> Vec<DrawItem> {
    keyed_items(scene, canvas).into_iter().map(|(_, it)| it).collect()
}

/// Items with the layer name (lower-cased, trimmed) as a key for Move.
fn keyed_items(scene: &Scene, canvas: Canvas) -> Vec<(String, DrawItem)> {
    scene
        .layers
        .iter()
        .filter(|l| l.shown_on(canvas) && l.opacity > 0.0)
        .map(|l| (l.name.trim().to_lowercase(), DrawItem::from_layer(l, canvas)))
        .collect()
}

/// Build a frame plan. `t` is linear progress 0..1 (easing applied inside).
pub fn plan(from: Option<&Scene>, to: &Scene, canvas: Canvas, settings: &TransitionSettings, t: f32) -> FramePlan {
    let Some(from) = from else { return FramePlan::Direct(scene_items(to, canvas)) };
    if t >= 1.0 || settings.kind == TransitionKind::Cut {
        return FramePlan::Direct(scene_items(to, canvas));
    }
    let e = settings.easing.apply(t);
    match settings.kind {
        TransitionKind::Cut => unreachable!(),
        TransitionKind::Fade => {
            FramePlan::Crossfade { from: scene_items(from, canvas), to: scene_items(to, canvas), t: e.clamp(0.0, 1.0) }
        }
        TransitionKind::Morph => FramePlan::Direct(morph(&scene_items(from, canvas), &scene_items(to, canvas), e)),
        TransitionKind::Move => FramePlan::Direct(move_by_name(&keyed_items(from, canvas), &keyed_items(to, canvas), e)),
        TransitionKind::Stinger => FramePlan::Stinger {
            from: scene_items(from, canvas),
            to: scene_items(to, canvas),
            cut: t >= stinger_cut_fraction(settings),
            matte: settings.stinger.matte,
            invert: settings.stinger.invert_matte,
        },
    }
}

/// Cut point as a fraction of the transition's duration.
pub fn stinger_cut_fraction(s: &TransitionSettings) -> f32 {
    if s.duration_ms == 0 {
        return 0.0;
    }
    (s.stinger.cut_ms as f32 / s.duration_ms as f32).clamp(0.0, 1.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn tween(f: &DrawItem, it: &DrawItem, e: f32) -> DrawItem {
    let late = e >= 0.5;
    DrawItem {
        source: it.source,
        transform: f.transform.lerp(&it.transform, e),
        crop: lerp_crop(&f.crop, &it.crop, e),
        radii: [0, 1, 2, 3].map(|i| lerp(f.radii[i], it.radii[i], e).max(0.0)),
        opacity: lerp(f.opacity, it.opacity, e).clamp(0.0, 1.0),
        flip: if late { it.flip } else { f.flip },
        blend: if late { it.blend } else { f.blend },
        effects: if late { it.effects.clone() } else { f.effects.clone() },
    }
}

fn fade(it: &DrawItem, k: f32) -> DrawItem {
    DrawItem { opacity: (it.opacity * k).clamp(0.0, 1.0), ..it.clone() }
}

/// Generic matcher: each `to` item takes the first unused `from` item whose
/// key matches under each key function in turn (earlier functions win).
fn match_items(from: &[DrawItem], to: &[DrawItem], keys: &[&dyn Fn(usize, bool) -> Option<String>]) -> Vec<Option<usize>> {
    let mut used = vec![false; from.len()];
    let mut out = vec![None; to.len()];
    for key in keys {
        let mut pool: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, _) in from.iter().enumerate().rev() {
            if !used[i] {
                if let Some(k) = key(i, true) {
                    pool.entry(k).or_default().push(i);
                }
            }
        }
        for (j, slot) in out.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            if let Some(fi) = key(j, false).and_then(|k| pool.get_mut(&k)).and_then(|v| v.pop()) {
                used[fi] = true;
                *slot = Some(fi);
            }
        }
    }
    out
}

fn assemble(from: &[DrawItem], to: &[DrawItem], matches: &[Option<usize>], e: f32) -> Vec<DrawItem> {
    let k_out = (1.0 - e).clamp(0.0, 1.0);
    let k_in = e.clamp(0.0, 1.0);
    // to-index each from-item was matched to
    let mut to_of = vec![None; from.len()];
    for (j, m) in matches.iter().enumerate() {
        if let Some(fi) = m {
            to_of[*fi] = Some(j);
        }
    }
    // Each unmatched outgoing item keeps its place relative to the matched
    // items: it is drawn just above wherever the nearest matched item below
    // it ends up (e.g. above a shared, opaque background) so it visibly
    // fades out instead of vanishing behind it. With nothing matched below
    // it goes to the bottom.
    let mut above: Vec<Vec<DrawItem>> = vec![Vec::new(); to.len() + 1]; // slot 0 = bottom
    let mut anchor = 0usize;
    for (i, it) in from.iter().enumerate() {
        match to_of[i] {
            Some(j) => anchor = anchor.max(j + 1),
            None => above[anchor].push(fade(it, k_out)),
        }
    }
    let mut out: Vec<DrawItem> = std::mem::take(&mut above[0]);
    for (j, it) in to.iter().enumerate() {
        out.push(match matches[j] {
            Some(fi) => tween(&from[fi], it, e),
            None => fade(it, k_in),
        });
        out.append(&mut above[j + 1]);
    }
    out
}

/// Morph: items with the same source are matched in order and interpolated;
/// unmatched `from` items fade out underneath, unmatched `to` items fade in.
pub fn morph(from: &[DrawItem], to: &[DrawItem], e: f32) -> Vec<DrawItem> {
    let by_source = |i: usize, is_from: bool| Some(if is_from { from[i].source } else { to[i].source }.to_string());
    let m = match_items(from, to, &[&by_source]);
    assemble(from, to, &m, e)
}

/// Move: items are matched by layer name first (case-insensitive), then by
/// shared source, and interpolated; the rest fade.
pub fn move_by_name(from: &[(String, DrawItem)], to: &[(String, DrawItem)], e: f32) -> Vec<DrawItem> {
    let fi: Vec<DrawItem> = from.iter().map(|(_, i)| i.clone()).collect();
    let ti: Vec<DrawItem> = to.iter().map(|(_, i)| i.clone()).collect();
    let by_name = |i: usize, is_from: bool| {
        let n = if is_from { &from[i].0 } else { &to[i].0 };
        (!n.is_empty()).then(|| n.clone())
    };
    let by_source = |i: usize, is_from: bool| Some(if is_from { fi[i].source } else { ti[i].source }.to_string());
    let m = match_items(&fi, &ti, &[&by_name, &by_source]);
    assemble(&fi, &ti, &m, e)
}

fn lerp_crop(a: &Crop, b: &Crop, t: f32) -> Crop {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Crop { left: l(a.left, b.left), top: l(a.top, b.top), right: l(a.right, b.right), bottom: l(a.bottom, b.bottom) }
}

/// Runtime state of an in-flight transition, driven by an external clock (ms).
/// Each canvas has its own settings and duration (Portrait can differ).
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveTransition {
    pub from: SceneId,
    pub to: SceneId,
    pub start_ms: f64,
    pub settings: [TransitionSettings; 2],
}

impl ActiveTransition {
    pub fn new(from: SceneId, to: SceneId, start_ms: f64, settings: [TransitionSettings; 2]) -> Self {
        Self { from, to, start_ms, settings }
    }
    fn duration(&self, c: Canvas) -> f64 {
        let s = &self.settings[c.index()];
        if s.kind == TransitionKind::Cut { 0.0 } else { s.duration_ms as f64 }
    }
    pub fn progress(&self, c: Canvas, now_ms: f64) -> f32 {
        let d = self.duration(c);
        if d <= 0.0 {
            return 1.0;
        }
        (((now_ms - self.start_ms) / d) as f32).clamp(0.0, 1.0)
    }
    /// Both canvases finished.
    pub fn done(&self, now_ms: f64) -> bool {
        Canvas::ALL.iter().all(|c| self.progress(*c, now_ms) >= 1.0)
    }
    pub fn uses_stinger(&self) -> bool {
        self.settings.iter().any(|s| s.kind == TransitionKind::Stinger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::layout::Rect;
    use crate::model::scene::Layer;

    fn scene_with(layers: &[(SourceId, Rect)]) -> Scene {
        let mut s = Scene::new("s");
        for (src, r) in layers {
            let mut l = Layer::new("l", *src, 1080);
            l.transform_mut(Canvas::Landscape).rect = *r;
            s.push_layer(l);
        }
        s
    }

    fn named(layers: &[(&str, SourceId, Rect)]) -> Scene {
        let mut s = Scene::new("s");
        for (n, src, r) in layers {
            let mut l = Layer::new(*n, *src, 1080);
            l.transform_mut(Canvas::Landscape).rect = *r;
            s.push_layer(l);
        }
        s
    }

    fn settings(kind: TransitionKind) -> TransitionSettings {
        TransitionSettings { kind, ..Default::default() }
    }

    #[test]
    fn easing_endpoints() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
        assert!(ease_in_out(0.25) < 0.25);
        for e in Easing::ALL {
            assert!(e.apply(0.0).abs() < 1e-5, "{e:?} at 0");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-5, "{e:?} at 1");
        }
        assert!(Easing::EaseIn.apply(0.3) < 0.3 && Easing::EaseOut.apply(0.3) > 0.3);
        assert_eq!(Easing::Linear.apply(0.42), 0.42);
        // Overshoot goes past 1 before settling.
        assert!((0..100).map(|i| Easing::Overshoot.apply(i as f32 / 100.0)).any(|v| v > 1.0));
        // Bounce stays within 0..1 and is monotone-ish at the end.
        assert!((0..=100).map(|i| Easing::Bounce.apply(i as f32 / 100.0)).all(|v| (0.0..=1.0001).contains(&v)));
    }

    #[test]
    fn cut_and_finished_are_direct() {
        let src = Uuid::new_v4();
        let a = scene_with(&[(src, Rect::new(0.0, 0.0, 10.0, 10.0))]);
        let b = scene_with(&[(src, Rect::new(100.0, 0.0, 10.0, 10.0))]);
        let direct = FramePlan::Direct(scene_items(&b, Canvas::Landscape));
        assert_eq!(plan(Some(&a), &b, Canvas::Landscape, &settings(TransitionKind::Cut), 0.3), direct);
        assert_eq!(plan(Some(&a), &b, Canvas::Landscape, &settings(TransitionKind::Morph), 1.0), direct);
    }

    #[test]
    fn fade_is_crossfade() {
        let a = scene_with(&[(Uuid::new_v4(), Rect::new(0.0, 0.0, 1.0, 1.0))]);
        let b = scene_with(&[]);
        match plan(Some(&a), &b, Canvas::Landscape, &settings(TransitionKind::Fade), 0.5) {
            FramePlan::Crossfade { from, to, t } => {
                assert_eq!(from.len(), 1);
                assert!(to.is_empty());
                assert!((t - 0.5).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
        // Linear easing passes progress straight through.
        let s = TransitionSettings { easing: Easing::Linear, ..settings(TransitionKind::Fade) };
        let FramePlan::Crossfade { t, .. } = plan(Some(&a), &b, Canvas::Landscape, &s, 0.2) else { panic!() };
        assert!((t - 0.2).abs() < 1e-6);
    }

    #[test]
    fn morph_interpolates_shared_sources_and_fades_others() {
        let cam = Uuid::new_v4();
        let only_a = Uuid::new_v4();
        let only_b = Uuid::new_v4();
        let a = scene_with(&[(only_a, Rect::new(0.0, 0.0, 5.0, 5.0)), (cam, Rect::new(0.0, 0.0, 100.0, 100.0))]);
        let b = scene_with(&[(cam, Rect::new(200.0, 100.0, 300.0, 300.0)), (only_b, Rect::new(1.0, 1.0, 1.0, 1.0))]);
        let FramePlan::Direct(items) = plan(Some(&a), &b, Canvas::Landscape, &settings(TransitionKind::Morph), 0.5) else {
            panic!()
        };
        assert_eq!(items.len(), 3);
        // unmatched from-item first, fading out
        assert_eq!(items[0].source, only_a);
        assert!((items[0].opacity - 0.5).abs() < 1e-6);
        // camera halfway
        assert_eq!(items[1].source, cam);
        assert_eq!(items[1].transform.rect, Rect::new(100.0, 50.0, 200.0, 200.0));
        assert_eq!(items[2].source, only_b);
        assert!((items[2].opacity - 0.5).abs() < 1e-6);
    }

    #[test]
    fn morph_matches_duplicates_in_order() {
        let s = Uuid::new_v4();
        let mk = |x: f32| DrawItem::new(s, Transform { rect: Rect::new(x, 0.0, 1.0, 1.0), ..Default::default() });
        let from = vec![mk(0.0), mk(10.0)];
        let to = vec![from[1].clone()];
        let out = morph(&from, &to, 1.0);
        // first from-item matched to the only to-item, second fades out
        // (opacity 0) drawn above it, where it was in the outgoing scene
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].transform.rect.x, 10.0);
        assert_eq!(out[0].opacity, 1.0);
        assert_eq!(out[1].transform.rect.x, 10.0);
        assert_eq!(out[1].opacity, 0.0);
    }

    #[test]
    fn unmatched_outgoing_fades_above_shared_background() {
        let bg = Uuid::new_v4();
        let overlay = Uuid::new_v4();
        let full = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let a = scene_with(&[(bg, full), (overlay, Rect::new(100.0, 100.0, 200.0, 200.0))]);
        let b = scene_with(&[(bg, full)]);
        for kind in [TransitionKind::Morph, TransitionKind::Move] {
            let FramePlan::Direct(items) = plan(Some(&a), &b, Canvas::Landscape, &settings(kind), 0.5) else { panic!() };
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].source, bg, "{kind:?}: opaque background stays at the bottom");
            assert_eq!(items[1].source, overlay, "{kind:?}: outgoing overlay drawn above it");
            assert!(items[1].opacity > 0.0 && items[1].opacity < 1.0);
        }
    }

    #[test]
    fn move_matches_by_name_then_source() {
        let cam_a = Uuid::new_v4();
        let cam_b = Uuid::new_v4(); // a different camera source with the same layer name
        let logo = Uuid::new_v4();
        let a = named(&[
            ("Facecam", cam_a, Rect::new(0.0, 0.0, 100.0, 100.0)),
            ("Logo", logo, Rect::new(0.0, 0.0, 10.0, 10.0)),
        ]);
        let b = named(&[
            ("logo ", logo, Rect::new(100.0, 0.0, 10.0, 10.0)),     // same name (case/space-insensitive)
            ("FACECAM", cam_b, Rect::new(200.0, 0.0, 100.0, 100.0)), // same name, other source
        ]);
        let FramePlan::Direct(items) = plan(Some(&a), &b, Canvas::Landscape, &TransitionSettings { easing: Easing::Linear, ..settings(TransitionKind::Move) }, 0.5) else {
            panic!()
        };
        assert_eq!(items.len(), 2, "everything matched, nothing fades: {items:#?}");
        assert_eq!(items[0].source, logo);
        assert_eq!(items[0].transform.rect.x, 50.0);
        assert_eq!(items[1].source, cam_b, "Move takes the incoming layer's source");
        assert_eq!(items[1].transform.rect.x, 100.0);
        assert_eq!(items[1].opacity, 1.0);
        // Morph would not match the two cameras (different sources).
        let FramePlan::Direct(m) = plan(Some(&a), &b, Canvas::Landscape, &settings(TransitionKind::Morph), 0.5) else { panic!() };
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn move_falls_back_to_source_and_tweens_rotation_and_radii() {
        let src = Uuid::new_v4();
        let mut a = named(&[("Cam", src, Rect::new(0.0, 0.0, 10.0, 10.0))]);
        let mut b = named(&[("Camera (renamed)", src, Rect::new(0.0, 0.0, 10.0, 10.0))]);
        a.layers[0].transform_mut(Canvas::Landscape).rotation = 0.0;
        b.layers[0].transform_mut(Canvas::Landscape).rotation = 90.0;
        b.layers[0].corner_radii = Some([20.0, 0.0, 20.0, 0.0]);
        let s = TransitionSettings { easing: Easing::Linear, ..settings(TransitionKind::Move) };
        let FramePlan::Direct(items) = plan(Some(&a), &b, Canvas::Landscape, &s, 0.5) else { panic!() };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].transform.rotation, 45.0);
        assert_eq!(items[0].radii, [10.0, 0.0, 10.0, 0.0]);
    }

    #[test]
    fn stinger_cuts_at_cut_point() {
        let a = scene_with(&[(Uuid::new_v4(), Rect::new(0.0, 0.0, 1.0, 1.0))]);
        let b = scene_with(&[]);
        let mut s = settings(TransitionKind::Stinger);
        s.duration_ms = 1000;
        s.stinger.cut_ms = 400;
        s.stinger.matte = MatteLayout::SideBySide;
        let at = |t| match plan(Some(&a), &b, Canvas::Landscape, &s, t) {
            FramePlan::Stinger { cut, matte, .. } => {
                assert_eq!(matte, MatteLayout::SideBySide);
                cut
            }
            other => panic!("{other:?}"),
        };
        assert!(!at(0.39));
        assert!(at(0.41));
        assert_eq!(stinger_cut_fraction(&s), 0.4);
        assert_eq!(MatteLayout::TopBottom.uv_rects().1, [0.0, 0.5, 1.0, 0.5]);
    }

    #[test]
    fn active_transition_progress_per_canvas() {
        let land = TransitionSettings { duration_ms: 500, ..settings(TransitionKind::Fade) };
        let port = TransitionSettings { duration_ms: 1000, ..settings(TransitionKind::Morph) };
        let t = ActiveTransition::new(Uuid::nil(), Uuid::nil(), 1000.0, [land, port]);
        assert_eq!(t.progress(Canvas::Landscape, 900.0), 0.0);
        assert!((t.progress(Canvas::Landscape, 1250.0) - 0.5).abs() < 1e-6);
        assert!((t.progress(Canvas::Portrait, 1250.0) - 0.25).abs() < 1e-6);
        assert!(!t.done(1600.0), "portrait still running");
        assert!(t.done(2000.0));
        let cut = ActiveTransition::new(Uuid::nil(), Uuid::nil(), 0.0, [settings(TransitionKind::Cut), settings(TransitionKind::Cut)]);
        assert!(cut.done(0.0));
    }

    #[test]
    fn old_transition_settings_still_load() {
        let s: TransitionSettings = toml::from_str("kind = \"fade\"\nduration_ms = 300\n").unwrap();
        assert_eq!(s.kind, TransitionKind::Fade);
        assert_eq!(s.easing, Easing::EaseInOut);
        assert_eq!(s.stinger.cut_ms, 500);
    }
}
