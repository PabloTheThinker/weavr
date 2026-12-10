//! GPU tests for the v1.1 visual features: rotation, flip, blend modes,
//! effect passes (chroma key, colour, LUT, blur, sharpen, drop shadow) and
//! the stinger track matte. Runs on whatever wgpu adapter exists (lavapipe in
//! CI); skips cleanly when there is none.

use eframe::egui_wgpu::wgpu;
use uuid::Uuid;
use weavr::capture::frames::VideoFrame;
use weavr::model::effects::{BlendMode, EffectKind};
use weavr::model::layout::{Crop, FitMode, Rect, Transform};
use weavr::model::source::Rgba;
use weavr::model::transition::{DrawItem, FramePlan, MatteLayout, STINGER_SOURCE};
use weavr::model::Canvas;
use weavr::render::{Compositor, ReadFrame};

fn device() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = block(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .ok()?;
    let name = format!("{:?} {}", adapter.get_info().backend, adapter.get_info().name);
    let (d, q) = block(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some((d, q, name))
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    struct W(std::thread::Thread);
    impl Wake for W {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(W(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = Box::pin(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(5));
    }
}

fn item(src: Uuid, r: Rect) -> DrawItem {
    DrawItem { crop: Crop::default(), ..DrawItem::new(src, Transform { rect: r, fit: FitMode::Stretch, rotation: 0.0 }) }
}

fn full(src: Uuid) -> DrawItem {
    item(src, Rect::new(0.0, 0.0, 200.0, 100.0))
}

fn read(comp: &mut Compositor, plan: FramePlan) -> ReadFrame {
    comp.render(&[(Canvas::Landscape, plan)], [true, false]);
    let mut out = None;
    for _ in 0..400 {
        let _ = comp.device().poll(wgpu::PollType::wait_indefinitely());
        comp.poll_readback(|f| out = Some(f));
        if out.is_some() {
            break;
        }
    }
    out.expect("readback")
}

fn px(f: &ReadFrame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.data[i], f.data[i + 1], f.data[i + 2], f.data[i + 3]]
}

fn near(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= tol)
}

/// `w`x`h` frame: left half `a`, right half `b`.
fn halves(w: u32, h: u32, a: [u8; 4], b: [u8; 4]) -> VideoFrame {
    let mut v = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            v.extend_from_slice(if x < w / 2 { &a } else { &b });
        }
    }
    VideoFrame::new(w, h, v)
}

struct Rig {
    comp: Compositor,
    red: Uuid,
    blue: Uuid,
    green: Uuid,
    screen_green: Uuid,
    gray: Uuid,
    white: Uuid,
    split: Uuid,
    /// Held for the whole test, dropped last (after the compositor).
    _serial: std::sync::MutexGuard<'static, ()>,
}

/// Several wgpu devices created in parallel crash lavapipe (SIGSEGV), so
/// the GPU tests in this file run one at a time.
static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn rig() -> Option<Rig> {
    let serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue, name)) = device() else {
        eprintln!("no wgpu adapter; skipping GPU test");
        return None;
    };
    eprintln!("GPU test on {name}");
    let mut comp = Compositor::new(device, queue, [(200, 100), (100, 200)]);
    let mk = |comp: &mut Compositor, f: VideoFrame| {
        let id = Uuid::new_v4();
        comp.upload(id, 1, &f);
        id
    };
    let red = mk(&mut comp, VideoFrame::solid(4, 4, [255, 0, 0, 255]));
    let blue = mk(&mut comp, VideoFrame::solid(4, 4, [0, 0, 255, 255]));
    let green = mk(&mut comp, VideoFrame::solid(4, 4, [0, 255, 0, 255]));
    let screen_green = mk(&mut comp, VideoFrame::solid(4, 4, [0x00, 0xB1, 0x40, 255]));
    let gray = mk(&mut comp, VideoFrame::solid(4, 4, [128, 128, 128, 255]));
    let white = mk(&mut comp, VideoFrame::solid(4, 4, [255, 255, 255, 255]));
    let split = mk(&mut comp, halves(64, 16, [255, 0, 0, 255], [0, 0, 255, 255]));
    Some(Rig { comp, red, blue, green, screen_green, gray, white, split, _serial: serial })
}

#[test]
fn rotation_and_flip() {
    let Some(mut r) = rig() else { return };
    // A 100x20 bar centred at (100, 50), rotated 90° -> vertical.
    let mut it = item(r.red, Rect::new(50.0, 40.0, 100.0, 20.0));
    it.transform.rotation = 90.0;
    let f = read(&mut r.comp, FramePlan::Direct(vec![it]));
    assert!(near(px(&f, 100, 10), [255, 0, 0], 2), "top of the vertical bar: {:?}", px(&f, 100, 10));
    assert!(near(px(&f, 60, 50), [0, 0, 0], 2), "old horizontal extent is empty: {:?}", px(&f, 60, 50));

    // Left half red, right half blue; flipping horizontally swaps them.
    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.split)]));
    assert!(near(px(&f, 20, 50), [255, 0, 0], 2), "{:?}", px(&f, 20, 50));
    let mut it = full(r.split);
    it.flip = [true, false];
    let f = read(&mut r.comp, FramePlan::Direct(vec![it]));
    assert!(near(px(&f, 20, 50), [0, 0, 255], 2), "flipped: {:?}", px(&f, 20, 50));
    assert!(near(px(&f, 180, 50), [255, 0, 0], 2), "flipped: {:?}", px(&f, 180, 50));
}

#[test]
fn blend_modes() {
    let Some(mut r) = rig() else { return };
    let with = |src: Uuid, m: BlendMode| {
        let mut it = item(src, Rect::new(0.0, 0.0, 100.0, 100.0));
        it.blend = m;
        it
    };
    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.gray), with(r.red, BlendMode::Multiply)]));
    assert!(near(px(&f, 50, 50), [128, 0, 0], 3), "multiply: {:?}", px(&f, 50, 50));
    assert!(near(px(&f, 150, 50), [128, 128, 128], 2), "untouched backdrop: {:?}", px(&f, 150, 50));

    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.gray), with(r.red, BlendMode::Screen)]));
    assert!(near(px(&f, 50, 50), [255, 128, 128], 3), "screen: {:?}", px(&f, 50, 50));

    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.gray), with(r.white, BlendMode::Difference)]));
    assert!(near(px(&f, 50, 50), [127, 127, 127], 3), "difference: {:?}", px(&f, 50, 50));

    // Two blend layers in a row plus a normal layer on top.
    let f = read(
        &mut r.comp,
        FramePlan::Direct(vec![
            full(r.gray),
            with(r.red, BlendMode::Multiply),
            with(r.white, BlendMode::Difference),
            item(r.blue, Rect::new(150.0, 0.0, 50.0, 100.0)),
        ]),
    );
    assert!(near(px(&f, 50, 50), [127, 255, 255], 3), "multiply then difference: {:?}", px(&f, 50, 50));
    assert!(near(px(&f, 175, 50), [0, 0, 255], 2), "normal on top: {:?}", px(&f, 175, 50));
}

#[test]
fn effect_passes() {
    let Some(mut r) = rig() else { return };
    let fx = |src: Uuid, e: Vec<EffectKind>| {
        let mut it = full(src);
        it.effects = e;
        it
    };
    // Chroma key at its default settings removes pure green and the standard
    // chroma-key green #00B140 (canvas is cleared to black), keeps red.
    let key = EffectKind::templates()[0].clone();
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.screen_green, vec![key.clone()])]));
    assert!(near(px(&f, 100, 50), [0, 0, 0], 3), "#00B140 keyed out: {:?}", px(&f, 100, 50));
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.green, vec![key.clone()])]));
    assert!(near(px(&f, 100, 50), [0, 0, 0], 3), "keyed out: {:?}", px(&f, 100, 50));
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.red, vec![key])]));
    assert!(near(px(&f, 100, 50), [255, 0, 0], 3), "red survives: {:?}", px(&f, 100, 50));

    // Saturation 0 turns red grey.
    let cc = EffectKind::ColorCorrection { brightness: 0.0, contrast: 1.0, saturation: 0.0, hue: 0.0, gamma: 1.0, temperature: 0.0 };
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.red, vec![cc])]));
    let p = px(&f, 100, 50);
    assert!(p[0] > 20 && (p[0] as i32 - p[1] as i32).abs() <= 3 && (p[1] as i32 - p[2] as i32).abs() <= 3, "grey: {p:?}");

    // An inverting .cube LUT turns red cyan.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invert.cube");
    let mut s = String::from("TITLE \"invert\"\nLUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for rr in 0..2 {
                s += &format!("{} {} {}\n", 1 - rr, 1 - g, 1 - b);
            }
        }
    }
    std::fs::write(&path, s).unwrap();
    let lut = EffectKind::Lut { path: path.to_string_lossy().to_string(), intensity: 1.0 };
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.red, vec![lut])]));
    assert!(near(px(&f, 100, 50), [0, 255, 255], 4), "inverted: {:?}", px(&f, 100, 50));

    // Blur mixes blue into red near the seam; far away stays pure.
    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.split)]));
    assert!(near(px(&f, 94, 50), [255, 0, 0], 3), "sharp seam: {:?}", px(&f, 94, 50));
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.split, vec![EffectKind::Blur { radius: 8.0 }])]));
    let p = px(&f, 94, 50);
    assert!(p[2] > 30 && p[0] > 60, "blurred seam: {p:?}");
    assert!(near(px(&f, 5, 50), [255, 0, 0], 6), "far left: {:?}", px(&f, 5, 50));

    // Sharpen on a flat colour changes nothing; chained effects run in order.
    let f = read(&mut r.comp, FramePlan::Direct(vec![fx(r.red, vec![EffectKind::Sharpen { amount: 1.0 }, EffectKind::Blur { radius: 2.0 }])]));
    assert!(near(px(&f, 100, 50), [255, 0, 0], 3), "{:?}", px(&f, 100, 50));
}

#[test]
fn drop_shadow() {
    let Some(mut r) = rig() else { return };
    let mut it = item(r.red, Rect::new(50.0, 25.0, 100.0, 50.0));
    it.effects = vec![EffectKind::DropShadow { offset_x: 12.0, offset_y: 12.0, blur: 4.0, color: Rgba([0, 0, 0, 255]) }];
    let f = read(&mut r.comp, FramePlan::Direct(vec![full(r.white), it]));
    assert!(near(px(&f, 100, 50), [255, 0, 0], 2), "layer: {:?}", px(&f, 100, 50));
    let s = px(&f, 155, 80);
    assert!(s[0] < 60 && s[1] < 60, "shadow under the offset corner: {s:?}");
    assert!(near(px(&f, 5, 5), [255, 255, 255], 2), "no shadow far away: {:?}", px(&f, 5, 5));
}

#[test]
fn stinger_track_matte() {
    let Some(mut r) = rig() else { return };
    // Matte: white on the left half, black on the right.
    r.comp.upload(STINGER_SOURCE, 1, &halves(2, 1, [255, 255, 255, 255], [0, 0, 0, 255]));
    let plan = |invert| FramePlan::Stinger { from: vec![full(r.red)], to: vec![full(r.blue)], cut: false, matte: MatteLayout::MaskOnly, invert };
    let f = read(&mut r.comp, plan(false));
    assert!(near(px(&f, 50, 50), [0, 0, 255], 3), "incoming where white: {:?}", px(&f, 50, 50));
    assert!(near(px(&f, 150, 50), [255, 0, 0], 3), "outgoing where black: {:?}", px(&f, 150, 50));
    let f = read(&mut r.comp, plan(true));
    assert!(near(px(&f, 50, 50), [255, 0, 0], 3), "inverted: {:?}", px(&f, 50, 50));
    assert!(near(px(&f, 150, 50), [0, 0, 255], 3), "inverted: {:?}", px(&f, 150, 50));

    // No matte: before the cut the outgoing scene shows under the video.
    r.comp.upload(STINGER_SOURCE, 2, &VideoFrame::solid(2, 2, [0, 0, 0, 0]));
    let f = read(&mut r.comp, FramePlan::Stinger { from: vec![full(r.red)], to: vec![full(r.blue)], cut: false, matte: MatteLayout::None, invert: false });
    assert!(near(px(&f, 100, 50), [255, 0, 0], 2), "{:?}", px(&f, 100, 50));
    let f = read(&mut r.comp, FramePlan::Stinger { from: vec![full(r.red)], to: vec![full(r.blue)], cut: true, matte: MatteLayout::None, invert: false });
    assert!(near(px(&f, 100, 50), [0, 0, 255], 2), "{:?}", px(&f, 100, 50));
}
