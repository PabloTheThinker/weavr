//! Runs the real wgpu compositor + WGSL shader on whatever adapter exists
//! (lavapipe/llvmpipe in CI, the NVIDIA GPU on a desktop). Skips cleanly
//! when no adapter is available.

use eframe::egui_wgpu::wgpu;
use uuid::Uuid;
use weavr::capture::frames::VideoFrame;
use weavr::model::layout::{Crop, FitMode, Rect, Transform};
use weavr::model::transition::{DrawItem, FramePlan};
use weavr::model::Canvas;
use weavr::render::{Compositor, ReadFrame};

fn device() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster_block(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .ok()?;
    let name = format!("{:?} {}", adapter.get_info().backend, adapter.get_info().name);
    let (d, q) = pollster_block(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some((d, q, name))
}

/// Tiny executor so the test does not need another dependency.
fn pollster_block<F: std::future::Future>(f: F) -> F::Output {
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

fn item(src: Uuid, r: Rect, radius: f32, opacity: f32) -> DrawItem {
    DrawItem { radii: [radius; 4], opacity, crop: Crop::default(), ..DrawItem::new(src, Transform { rect: r, fit: FitMode::Stretch, rotation: 0.0 }) }
}

fn read(comp: &mut Compositor, plan: FramePlan) -> ReadFrame {
    comp.render(&[(Canvas::Landscape, plan)], [true, false]);
    let mut out = None;
    for _ in 0..200 {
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

#[test]
fn composites_quads_corners_opacity_and_crossfade() {
    let Some((device, queue, name)) = device() else {
        eprintln!("no wgpu adapter; skipping GPU test");
        return;
    };
    eprintln!("GPU test on {name}");
    // 200x100 canvas (width not a multiple of 64 px to exercise row padding)
    let mut comp = Compositor::new(device, queue, [(200, 100), (100, 200)]);
    let red = Uuid::new_v4();
    let blue = Uuid::new_v4();
    comp.upload(red, 1, &VideoFrame::solid(4, 4, [255, 0, 0, 255]));
    comp.upload(blue, 1, &VideoFrame::solid(4, 4, [0, 0, 255, 255]));

    // Plain quad.
    let f = read(&mut comp, FramePlan::Direct(vec![item(red, Rect::new(50.0, 25.0, 100.0, 50.0), 0.0, 1.0)]));
    assert_eq!((f.width, f.height), (200, 100));
    assert_eq!(px(&f, 100, 50), [255, 0, 0, 255], "center is red");
    assert_eq!(px(&f, 10, 10), [0, 0, 0, 255], "outside is black");
    assert_eq!(px(&f, 50, 25), [255, 0, 0, 255], "square corner is filled");

    // Rounded corners cut the corner pixel.
    let f = read(&mut comp, FramePlan::Direct(vec![item(red, Rect::new(50.0, 25.0, 100.0, 50.0), 20.0, 1.0)]));
    assert!(px(&f, 51, 26)[0] < 40, "rounded corner should be (mostly) black: {:?}", px(&f, 51, 26));
    assert_eq!(px(&f, 100, 50), [255, 0, 0, 255]);

    // 50% opacity over black.
    let f = read(&mut comp, FramePlan::Direct(vec![item(red, Rect::new(0.0, 0.0, 200.0, 100.0), 0.0, 0.5)]));
    let r = px(&f, 100, 50)[0];
    assert!((120..=135).contains(&r), "half red: {r}");

    // Crossfade red -> blue at t = 0.5.
    let f = read(
        &mut comp,
        FramePlan::Crossfade {
            from: vec![item(red, Rect::new(0.0, 0.0, 200.0, 100.0), 0.0, 1.0)],
            to: vec![item(blue, Rect::new(0.0, 0.0, 200.0, 100.0), 0.0, 1.0)],
            t: 0.5,
        },
    );
    let p = px(&f, 100, 50);
    assert!((120..=135).contains(&p[0]) && (120..=135).contains(&p[2]), "mixed: {p:?}");

    // Resize the canvas and render again.
    assert!(comp.ensure_canvas_size(Canvas::Landscape, 320, 180));
    let f = read(&mut comp, FramePlan::Direct(vec![item(blue, Rect::new(0.0, 0.0, 320.0, 180.0), 0.0, 1.0)]));
    assert_eq!((f.width, f.height), (320, 180));
    assert_eq!(px(&f, 319, 179), [0, 0, 255, 255]);
}
