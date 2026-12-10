//! The swapchain resize debouncer Weavr patches into egui-wgpu
//! (vendor/egui-wgpu/src/resize_gate.rs), tested through the crate Weavr
//! actually links.

use std::time::Duration;

use eframe::egui_wgpu::resize_gate::{ResizeDebouncer, ResizeDecision};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn a_tiling_drag_becomes_one_reconfigure() {
    let t0 = std::time::Instant::now(); // web_time::Instant is std on native
    let mut d = ResizeDebouncer::new(ms(120), (1600, 940));
    let mut applies = 0;
    // 30 resize events, 8 ms apart (a Hyprland drag), polled every frame.
    for i in 0..30u64 {
        let now = t0 + ms(i * 8);
        if let ResizeDecision::Apply(..) = d.on_resize((1600 - i as u32 * 10, 940), now) {
            applies += 1;
        }
        if let ResizeDecision::Apply(..) = d.poll(now + ms(4)) {
            applies += 1;
        }
    }
    assert_eq!(applies, 0, "nothing applied while the size keeps changing");
    let end = t0 + ms(29 * 8);
    assert_eq!(d.poll(end + ms(119)), ResizeDecision::Wait(ms(1)));
    assert_eq!(d.poll(end + ms(120)), ResizeDecision::Apply(1310, 940));
    assert_eq!(d.poll(end + ms(500)), ResizeDecision::Idle);
}

#[test]
fn same_size_events_are_free() {
    let t0 = std::time::Instant::now(); // web_time::Instant is std on native
    let mut d = ResizeDebouncer::new(ms(120), (1600, 940));
    for i in 0..10 {
        assert_eq!(d.on_resize((1600, 940), t0 + ms(i)), ResizeDecision::Idle);
    }
    assert_eq!(d.poll(t0 + ms(1000)), ResizeDecision::Idle);
}
