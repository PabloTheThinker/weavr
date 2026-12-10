//! Quick-start scene templates for the first-run screen ("Just Chatting",
//! "Gameplay + Cam", "Coding"). A template adds ready-made scenes to the
//! project, reusing a camera / screen / mic source when one already exists so
//! applying two templates doesn't open the webcam twice.

use super::layout::{FitMode, Rect};
use super::scene::{Canvas, Layer, Project, SceneId};
use super::source::{Rgba, SourceConfig, SourceId, SourceKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneTemplate {
    JustChatting,
    GameplayCam,
    Coding,
}

impl SceneTemplate {
    pub const ALL: [SceneTemplate; 3] = [SceneTemplate::JustChatting, SceneTemplate::GameplayCam, SceneTemplate::Coding];
    pub fn label(&self) -> &'static str {
        match self {
            SceneTemplate::JustChatting => "Just Chatting",
            SceneTemplate::GameplayCam => "Gameplay + Cam",
            SceneTemplate::Coding => "Coding",
        }
    }
    pub fn blurb(&self) -> &'static str {
        match self {
            SceneTemplate::JustChatting => "Big camera, title, Starting Soon and BRB scenes",
            SceneTemplate::GameplayCam => "Full-screen capture with a camera in the corner",
            SceneTemplate::Coding => "Screen on the left, camera and name on the right",
        }
    }
}

/// Weavr brand background for template scenes (#0E0F15) and its violet.
const BG: Rgba = Rgba([15, 15, 17, 255]);
const ACCENT: Rgba = Rgba([88, 155, 255, 255]);
const INK: Rgba = Rgba([242, 239, 232, 255]);

fn find_or_add(p: &mut Project, name: &str, kind: SourceKind, matches: impl Fn(&SourceKind) -> bool) -> SourceId {
    if let Some(s) = p.sources.iter().find(|s| matches(&s.kind)) {
        return s.id;
    }
    let src = SourceConfig::new(name, kind);
    let id = src.id;
    let has_audio = src.kind.has_audio();
    p.sources.push(src);
    p.audio.ensure_channel(id, has_audio);
    id
}

fn camera(p: &mut Project) -> SourceId {
    find_or_add(p, "Camera", SourceKind::Camera { device: None, width: None, height: None, fps: None }, |k| matches!(k, SourceKind::Camera { .. }))
}
fn screen(p: &mut Project) -> SourceId {
    find_or_add(p, "Screen", SourceKind::Screen { restore_token: None, show_cursor: true }, |k| matches!(k, SourceKind::Screen { .. }))
}
fn mic(p: &mut Project) -> SourceId {
    find_or_add(p, "Microphone", SourceKind::AudioInput { device: None }, |k| matches!(k, SourceKind::AudioInput { .. }))
}
fn background(p: &mut Project) -> SourceId {
    find_or_add(p, "Background", SourceKind::Color { color: BG, size: (1920, 1080) }, |k| matches!(k, SourceKind::Color { color, .. } if *color == BG))
}
fn text(p: &mut Project, name: &str, text: &str, size: f32, color: Rgba) -> SourceId {
    let src = SourceConfig::new(name, SourceKind::Text { text: text.into(), font: "sans-serif".into(), size, color });
    let id = src.id;
    p.sources.push(src);
    id
}

/// A box given as fractions of the canvas (x, y, w, h in 0..1).
type Frac = (f32, f32, f32, f32);

struct Place {
    source: SourceId,
    name: &'static str,
    land: Frac,
    port: Frac,
    fit: FitMode,
    radius: f32,
}

fn place(source: SourceId, name: &'static str, land: Frac, port: Frac) -> Place {
    Place { source, name, land, port, fit: FitMode::Fill, radius: 0.0 }
}

fn add_scene(p: &mut Project, name: &str, short_side: u32, items: Vec<Place>) -> SceneId {
    let id = p.add_scene(name);
    let scene = p.scene_mut(id).expect("just added");
    for it in items {
        let mut l = Layer::new(it.name, it.source, short_side);
        for (c, f) in [(Canvas::Landscape, it.land), (Canvas::Portrait, it.port)] {
            let (cw, ch) = c.size(short_side);
            let t = l.transform_mut(c);
            t.rect = Rect::new(f.0 * cw as f32, f.1 * ch as f32, f.2 * cw as f32, f.3 * ch as f32);
            t.fit = it.fit;
        }
        l.corner_radius = it.radius * short_side as f32 / 1080.0;
        scene.push_layer(l);
    }
    id
}

/// Add the template's scenes and make its main scene active. Returns the
/// main scene. An untouched default project (one empty scene) is replaced
/// rather than kept next to the template.
pub fn apply(p: &mut Project, t: SceneTemplate, short_side: u32) -> SceneId {
    let pristine = p.sources.is_empty() && p.scenes.len() == 1 && p.scenes[0].layers.is_empty();
    let old = pristine.then(|| p.scenes[0].id);
    let full = (0.0, 0.0, 1.0, 1.0);
    let bg = background(p);
    let cam = camera(p);
    mic(p);
    let main = match t {
        SceneTemplate::JustChatting => {
            let title = text(p, "Title", "Just Chatting", 64.0, INK);
            let mut c = place(cam, "Camera", (0.08, 0.08, 0.84, 0.72), (0.05, 0.12, 0.90, 0.56));
            c.radius = 28.0;
            let main = add_scene(
                p,
                "Just Chatting",
                short_side,
                vec![
                    place(bg, "Background", full, full),
                    c,
                    Place { fit: FitMode::Fit, ..place(title, "Title", (0.08, 0.83, 0.84, 0.1), (0.05, 0.72, 0.9, 0.08)) },
                ],
            );
            starting_and_brb(p, bg, short_side);
            main
        }
        SceneTemplate::GameplayCam => {
            let scr = screen(p);
            let mut c = place(cam, "Camera", (0.74, 0.70, 0.235, 0.265), (0.0, 0.5, 1.0, 0.5));
            c.radius = 20.0;
            let main = add_scene(p, "Gameplay", short_side, vec![place(bg, "Background", full, full), place(scr, "Gameplay", full, (0.0, 0.0, 1.0, 0.5)), c]);
            let mut big = place(cam, "Camera", (0.08, 0.08, 0.84, 0.84), (0.05, 0.2, 0.9, 0.6));
            big.radius = 28.0;
            add_scene(p, "Just Chatting", short_side, vec![place(bg, "Background", full, full), big]);
            starting_and_brb(p, bg, short_side);
            main
        }
        SceneTemplate::Coding => {
            let scr = screen(p);
            let name = text(p, "Name", "Live coding", 40.0, INK);
            let mut s = place(scr, "Code", (0.02, 0.035, 0.72, 0.93), (0.0, 0.0, 1.0, 0.45));
            s.fit = FitMode::Fit;
            s.radius = 16.0;
            let mut c = place(cam, "Camera", (0.755, 0.035, 0.225, 0.4), (0.05, 0.5, 0.9, 0.38));
            c.radius = 16.0;
            let n = Place { fit: FitMode::Fit, ..place(name, "Name", (0.755, 0.46, 0.225, 0.07), (0.05, 0.9, 0.9, 0.05)) };
            let main = add_scene(p, "Coding", short_side, vec![place(bg, "Background", full, full), s, c, n]);
            starting_and_brb(p, bg, short_side);
            main
        }
    };
    if let Some(old) = old {
        p.remove_scene(old);
    }
    p.active_scene = Some(main);
    main
}

fn starting_and_brb(p: &mut Project, bg: SourceId, short_side: u32) {
    let full = (0.0, 0.0, 1.0, 1.0);
    for (scene, line) in [("Starting Soon", "Starting soon"), ("Be Right Back", "Be right back")] {
        if p.scenes.iter().any(|s| s.name == scene) {
            continue;
        }
        let t = text(p, scene, line, 96.0, ACCENT);
        add_scene(
            p,
            scene,
            short_side,
            vec![place(bg, "Background", full, full), Place { fit: FitMode::Fit, ..place(t, "Message", (0.1, 0.4, 0.8, 0.2), (0.05, 0.42, 0.9, 0.12)) }],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_replace_the_empty_default_scene() {
        for t in SceneTemplate::ALL {
            let mut p = Project::default();
            let main = apply(&mut p, t, 1080);
            assert_eq!(p.active_scene, Some(main));
            assert!(p.scenes.iter().all(|s| !s.layers.is_empty()), "{t:?}: no empty 'Scene 1' left behind");
            assert!(p.scenes.iter().any(|s| s.name == "Be Right Back"));
            // every layer points at a known source, every box is inside its canvas
            for s in &p.scenes {
                for l in &s.layers {
                    assert!(p.source(l.source).is_some());
                    for c in Canvas::ALL {
                        let (cw, ch) = c.size(1080);
                        let r = l.transform(c).rect;
                        assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= cw as f32 + 0.5 && r.y + r.h <= ch as f32 + 0.5, "{t:?} {} {:?}", l.name, r);
                    }
                }
            }
            // a mic is in the mixer
            assert!(p.sources.iter().any(|s| matches!(s.kind, SourceKind::AudioInput { .. })));
            let mic = p.sources.iter().find(|s| matches!(s.kind, SourceKind::AudioInput { .. })).unwrap().id;
            assert!(p.audio.channels.iter().any(|c| c.source == mic));
        }
    }

    #[test]
    fn second_template_reuses_devices_and_keeps_scenes() {
        let mut p = Project::default();
        apply(&mut p, SceneTemplate::Coding, 720);
        let n = p.scenes.len();
        apply(&mut p, SceneTemplate::GameplayCam, 720);
        assert!(p.scenes.len() > n, "scenes added, not replaced");
        let cams = p.sources.iter().filter(|s| matches!(s.kind, SourceKind::Camera { .. })).count();
        let screens = p.sources.iter().filter(|s| matches!(s.kind, SourceKind::Screen { .. })).count();
        let mics = p.sources.iter().filter(|s| matches!(s.kind, SourceKind::AudioInput { .. })).count();
        assert_eq!((cams, screens, mics), (1, 1, 1));
        // BRB isn't duplicated
        assert_eq!(p.scenes.iter().filter(|s| s.name == "Be Right Back").count(), 1);
    }

    #[test]
    fn project_with_template_round_trips() {
        let mut p = Project::default();
        apply(&mut p, SceneTemplate::JustChatting, 1080);
        let s = toml::to_string(&p).unwrap();
        let back: Project = toml::from_str(&s).unwrap();
        assert_eq!(back, p);
    }
}
