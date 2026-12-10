//! Renders a real local web page through Weavr's browser source path:
//! project → `SourceManager::sync` → WPE WebKit (`wpesrc`) → BGRA → straight
//! RGBA frame slot → (when a wgpu adapter exists) the real compositor.
//! Also checks custom CSS injection (JavaScript into the page), mouse input
//! through the Interact path, "shut down when not visible", and that page
//! audio (a sound started by script after load, without a click, which
//! WebKit's autoplay policy blocks unless Weavr grants user activation)
//! reaches the source's mixer ring.
//!
//! Ignored by default because it starts a WebKit web process (a few seconds,
//! ~150 MB). Run it with
//!     cargo test --test browser_render -- --ignored --nocapture
//! It skips cleanly when `wpesrc` (Arch: gst-plugin-wpe) is not installed.

use std::time::{Duration, Instant};

use eframe::egui_wgpu::wgpu;
use weavr::browser::input::BrowserInput;
use weavr::browser::BrowserSettings;
use weavr::capture::frames::{FrameSlot, VideoFrame};
use weavr::capture::SourceManager;
use weavr::model::layout::{Crop, FitMode, Rect, Transform};
use weavr::model::transition::{DrawItem, FramePlan};
use weavr::model::{Canvas, Project, SourceConfig, SourceKind};
use weavr::render::Compositor;

const W: u32 = 480;
const H: u32 = 240;

/// Three 160 px columns: opaque red, 50 % blue, and an empty one the test
/// paints yellow through custom CSS. A click turns the red column green.
const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"></head><body>
<div id="a" style="position:absolute;left:0;top:0;width:160px;height:240px;background:#ff0000"></div>
<div id="b" style="position:absolute;left:160px;top:0;width:160px;height:240px;background:rgba(0,0,255,0.5)"></div>
<div id="c" style="position:absolute;left:320px;top:0;width:160px;height:240px"></div>
<script>document.addEventListener('mousedown',function(){document.getElementById('a').style.background='#00ff00';});</script>
</body></html>"#;

fn px(f: &VideoFrame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.data[i], f.data[i + 1], f.data[i + 2], f.data[i + 3]]
}

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| x.abs_diff(*y) <= tol)
}

/// Wait for a frame that satisfies `ok`; returns the last frame seen on timeout.
fn wait_frame(slot: &FrameSlot, secs: u64, ok: impl Fn(&VideoFrame) -> bool) -> Result<VideoFrame, Option<VideoFrame>> {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut seen = 0;
    let mut last = None;
    while Instant::now() < end {
        if let Some((seq, f)) = slot.take_if_newer(seen) {
            seen = seq;
            if f.width == W && f.height == H && ok(&f) {
                return Ok(f);
            }
            last = Some(f);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(last)
}

fn describe(f: &Option<VideoFrame>) -> String {
    match f {
        Some(f) if f.width == W && f.height == H => {
            format!("last frame {}x{}: a={:?} b={:?} c={:?}", f.width, f.height, px(f, 80, 120), px(f, 240, 120), px(f, 400, 120))
        }
        Some(f) => format!("last frame {}x{}", f.width, f.height),
        None => "no frame at all".into(),
    }
}

#[test]
#[ignore = "starts WebKit; run with --ignored"]
fn renders_local_page_with_alpha_css_input_and_hide() {
    gstreamer::init().unwrap();
    if gstreamer::ElementFactory::find("wpesrc").is_none() {
        eprintln!("wpesrc not installed (sudo pacman -S --needed gst-plugin-wpe); skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let mgr = SourceManager::new(rt.handle().clone());
    let mut project = Project::default();
    let scene = project.active_scene.unwrap();
    let mut b = BrowserSettings::with_url(page.to_string_lossy());
    b.width = W;
    b.height = H;
    b.fps = 30;
    b.audio = false;
    b.shutdown_when_hidden = true;
    b.css.push_str(" #c { background: #ffff00; }");
    let src = SourceConfig::new("Page", SourceKind::Browser(b));
    let id = src.id;
    let layer = project.add_source_to_scene(scene, src, 1080).unwrap();
    mgr.sync(&project);

    let h = mgr.browser(id).unwrap_or_else(|| panic!("browser handle not created: {:?}", mgr.status(id)));
    assert!(h.is_running());
    let t0 = Instant::now();

    // 1. Page content with alpha, and the custom CSS (injected by JavaScript after load).
    let f = wait_frame(&h.slot, 60, |f| {
        near(px(f, 80, 120), [255, 0, 0, 255], 2) && near(px(f, 400, 120), [255, 255, 0, 255], 2)
    })
    .unwrap_or_else(|last| panic!("page never rendered red + CSS yellow ({}); status {:?}", describe(&last), mgr.status(id)));
    eprintln!("first good frame after {:?}", t0.elapsed());
    let blue = px(&f, 240, 120);
    assert!(blue[0] < 5 && blue[1] < 5 && blue[2] > 245 && (120..=136).contains(&blue[3]), "50% blue un-premultiplied: {blue:?}");

    // 2. Through the real compositor over a black canvas, if there is a GPU (or lavapipe).
    if let Some((device, queue)) = gpu() {
        let mut comp = Compositor::new(device, queue, [(W, H), (H, W)]);
        comp.upload(id, 1, &f);
        let item = DrawItem {
            crop: Crop::default(),
            opacity: 1.0,
            ..DrawItem::new(id, Transform { rect: Rect::new(0.0, 0.0, W as f32, H as f32), fit: FitMode::Stretch, rotation: 0.0 })
        };
        comp.render(&[(Canvas::Landscape, FramePlan::Direct(vec![item]))], [true, false]);
        let mut out = None;
        for _ in 0..200 {
            let _ = comp.device().poll(wgpu::PollType::wait_indefinitely());
            comp.poll_readback(|r| out = Some(r));
            if out.is_some() {
                break;
            }
        }
        let r = out.expect("compositor readback");
        let cpx = |x: u32, y: u32| {
            let i = ((y * r.width + x) * 4) as usize;
            [r.data[i], r.data[i + 1], r.data[i + 2], r.data[i + 3]]
        };
        assert!(near(cpx(80, 120), [255, 0, 0, 255], 2), "composited red {:?}", cpx(80, 120));
        let cb = cpx(240, 120);
        assert!(cb[0] < 5 && (120..=136).contains(&cb[2]), "50% blue over black ≈ (0,0,128): {cb:?}");
        assert!(near(cpx(400, 120), [255, 255, 0, 255], 2), "composited yellow {:?}", cpx(400, 120));
    } else {
        eprintln!("no wgpu adapter; compositor step skipped");
    }

    // 3. Interact: a click (GStreamer navigation event → WPE) turns the red column green.
    h.input(&BrowserInput::MouseMove { x: 80.0, y: 120.0 });
    h.input(&BrowserInput::MouseDown { button: 1, x: 80.0, y: 120.0 });
    h.input(&BrowserInput::MouseUp { button: 1, x: 80.0, y: 120.0 });
    wait_frame(&h.slot, 15, |f| near(px(f, 80, 120), [0, 255, 0, 255], 2))
        .unwrap_or_else(|last| panic!("click did not reach the page ({})", describe(&last)));

    // 4. Reload brings the page back to red.
    h.reload();
    wait_frame(&h.slot, 30, |f| near(px(f, 80, 120), [255, 0, 0, 255], 2))
        .unwrap_or_else(|last| panic!("reload did not reset the page ({})", describe(&last)));

    // 5. Hiding the layer shuts the page down (after the grace period).
    project.scene_mut(scene).unwrap().layer_mut(layer).unwrap().visible = false;
    mgr.sync(&project);
    let end = Instant::now() + Duration::from_secs(10);
    while h.is_running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!h.is_running(), "page still running while hidden");

    // 6. Showing it again starts it fresh.
    project.scene_mut(scene).unwrap().layer_mut(layer).unwrap().visible = true;
    mgr.sync(&project);
    assert!(h.is_running());
    wait_frame(&h.slot, 60, |f| near(px(f, 80, 120), [255, 0, 0, 255], 2))
        .unwrap_or_else(|last| panic!("page did not come back after show ({})", describe(&last)));
    drop(h);
    drop(mgr);
}

/// 16-bit stereo 48 kHz WAV with a 440 Hz sine at half scale.
fn tone_wav(secs: u32) -> Vec<u8> {
    let n = 48_000 * secs;
    let mut pcm = Vec::with_capacity(n as usize * 4);
    for i in 0..n {
        let v = ((i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin() * 16_384.0) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 48_000, 48_000 * 4, 0x0010_0004] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(&pcm);
    w
}

#[test]
#[ignore = "starts WebKit; run with --ignored"]
fn page_audio_reaches_mixer_ring() {
    gstreamer::init().unwrap();
    if gstreamer::ElementFactory::find("wpesrc").is_none() {
        eprintln!("wpesrc not installed (sudo pacman -S --needed gst-plugin-wpe); skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tone.wav"), tone_wav(2)).unwrap();
    let page = dir.path().join("audio.html");
    std::fs::write(&page, r#"<!doctype html><html><body><script>
// Like an alert: the sound starts a few seconds after load, with no click.
setTimeout(function () { var a = new Audio('tone.wav'); a.loop = true; a.play(); }, 3000);
</script></body></html>"#).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let mgr = SourceManager::new(rt.handle().clone());
    let mut project = Project::default();
    let scene = project.active_scene.unwrap();
    let mut b = BrowserSettings::with_url(page.to_string_lossy());
    b.width = 64;
    b.height = 64;
    b.fps = 10;
    let src = SourceConfig::new("Sound", SourceKind::Browser(b));
    let id = src.id;
    project.add_source_to_scene(scene, src, 1080);
    mgr.sync(&project);
    assert!(mgr.browser(id).is_some(), "status {:?}", mgr.status(id));
    let ring = mgr.shared().read().get(&id).and_then(|r| r.audio.clone()).expect("browser source has an audio ring");

    let end = Instant::now() + Duration::from_secs(30);
    let (mut peak, mut total) = (0.0f32, 0usize);
    while Instant::now() < end && !(peak > 0.3 && total > 48_000) {
        std::thread::sleep(Duration::from_millis(100));
        let mut r = ring.lock();
        let n = r.len();
        if let Some(v) = r.pop_exact(n) {
            total += v.len();
            peak = v.iter().fold(peak, |m, s| m.max(s.abs()));
        }
    }
    eprintln!("page audio: {total} samples, peak {peak:.3}");
    assert!(total > 48_000 && peak > 0.3 && peak < 1.0, "expected the 440 Hz tone in the ring: {total} samples, peak {peak}");
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = block(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    eprintln!("compositor on {:?} {}", adapter.get_info().backend, adapter.get_info().name);
    block(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    struct Wk(std::thread::Thread);
    impl Wake for Wk {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Wk(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = Box::pin(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park_timeout(Duration::from_millis(5));
    }
}
