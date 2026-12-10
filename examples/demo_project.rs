//! Writes a demo project.toml (three scenes) to the directory given as arg 1.
//! Usage: cargo run --example demo_project -- ~/.config/weavr <screen.png> <cam.png>
use weavr::model::layout::Rect;
use weavr::model::scene::{Canvas, Project};
use weavr::model::source::{Rgba, SourceConfig, SourceKind};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[1]);
    let screen = args.get(2).cloned().unwrap_or_default();
    let cam = args.get(3).cloned().unwrap_or_default();
    let mut p = Project::default();
    let s1 = p.active_scene.unwrap();
    p.rename_scene(s1, "Just Coding");
    let ss = 1080;
    let set = |p: &mut Project, sc, l, c: Canvas, r: Rect, radius: f32| {
        let layer = p.scene_mut(sc).unwrap().layer_mut(l).unwrap();
        layer.transform_mut(c).rect = r;
        layer.corner_radius = radius;
    };
    // Scene 1
    let bg = p.add_source_to_scene(s1, SourceConfig::new("Background", SourceKind::Color { color: Rgba([10, 12, 18, 255]), size: (1920, 1080) }), ss).unwrap();
    let _ = bg;
    let scr = p.add_source_to_scene(s1, SourceConfig::new("Screen", SourceKind::Image { path: screen.clone() }), ss).unwrap();
    set(&mut p, s1, scr, Canvas::Landscape, Rect::new(40.0, 40.0, 1440.0, 810.0), 18.0);
    set(&mut p, s1, scr, Canvas::Portrait, Rect::new(0.0, 0.0, 1080.0, 608.0), 0.0);
    let camid = p.add_source_to_scene(s1, SourceConfig::new("Camera", SourceKind::Image { path: cam.clone() }), ss).unwrap();
    set(&mut p, s1, camid, Canvas::Landscape, Rect::new(1500.0, 40.0, 380.0, 214.0), 18.0);
    set(&mut p, s1, camid, Canvas::Portrait, Rect::new(0.0, 640.0, 1080.0, 1080.0), 0.0);
    let t = p
        .add_source_to_scene(
            s1,
            SourceConfig::new(
                "Lower third",
                SourceKind::Text {
                    text: "PABLO THE THINKER  ·  building a Linux streaming app".into(),
                    font: "DejaVu Sans".into(),
                    size: 44.0,
                    color: Rgba([242, 239, 232, 255]),
                },
            ),
            ss,
        )
        .unwrap();
    set(&mut p, s1, t, Canvas::Landscape, Rect::new(40.0, 900.0, 1400.0, 80.0), 0.0);
    set(&mut p, s1, t, Canvas::Portrait, Rect::new(60.0, 1760.0, 960.0, 80.0), 0.0);
    let acc = p.add_source_to_scene(s1, SourceConfig::new("Cobalt bar", SourceKind::Color { color: Rgba([42, 69, 201, 255]), size: (16, 16) }), ss).unwrap();
    set(&mut p, s1, acc, Canvas::Landscape, Rect::new(40.0, 990.0, 220.0, 8.0), 4.0);
    set(&mut p, s1, acc, Canvas::Portrait, Rect::new(60.0, 1850.0, 220.0, 8.0), 4.0);
    // Other scenes
    let s2 = p.add_scene("Just Chatting");
    let c2 = p.add_layer_for_source(s2, p.sources.iter().find(|s| s.name == "Camera").unwrap().id, ss).unwrap();
    let _ = c2;
    let s3 = p.add_scene("Starting Soon");
    let _ = p.add_source_to_scene(
        s3,
        SourceConfig::new(
            "Starting Soon",
            SourceKind::Text { text: "Starting soon".into(), font: "DejaVu Sans".into(), size: 96.0, color: Rgba([242, 239, 232, 255]) },
        ),
        ss,
    );
    p.active_scene = Some(s1);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.toml"), toml::to_string_pretty(&p).unwrap()).unwrap();
    println!("wrote {}", dir.join("project.toml").display());
}
