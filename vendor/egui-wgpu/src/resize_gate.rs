//! Weavr patch: debounce swapchain reconfiguration on window resize.
//!
//! Every `wgpu::Surface::configure` on Vulkan destroys and recreates the
//! swapchain. On NVIDIA 620.x + Wayland each recreation risks the driver bug
//! that leaks `wp_color_management_surface_v1` (Hyprland then kills the
//! client), and tiling compositors resize windows often. So the painter only
//! reconfigures once the size has been stable for `settle`; until then egui
//! keeps drawing into the old swapchain (the compositor shows it scaled).
//! A size equal to the configured one never reconfigures.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use web_time::Instant;

static SETTLE_MS: AtomicU64 = AtomicU64::new(0);
static RECONFIGURES: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// Set the resize debounce for all windows (0 = reconfigure immediately,
/// upstream behaviour). Call before the first window exists.
pub fn set_resize_debounce(settle: Duration) {
    SETTLE_MS.store(settle.as_millis() as u64, Ordering::Relaxed);
}

pub fn resize_debounce() -> Duration {
    Duration::from_millis(SETTLE_MS.load(Ordering::Relaxed))
}

/// Swapchain (re)configurations so far, all windows.
pub fn reconfigure_count() -> u64 {
    RECONFIGURES.load(Ordering::Relaxed)
}

/// Resize events that did not lead to a reconfigure (unchanged or superseded).
pub fn skipped_resize_count() -> u64 {
    SKIPPED.load(Ordering::Relaxed)
}

pub(crate) fn note_reconfigure() {
    RECONFIGURES.fetch_add(1, Ordering::Relaxed);
}

/// What to do with the swapchain now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeDecision {
    /// Reconfigure to this size now.
    Apply(u32, u32),
    /// A resize is pending; look again after this long.
    Wait(Duration),
    /// Nothing to do.
    Idle,
}

/// Per-window debouncer. Pure state machine (time is passed in) so it can be
/// unit-tested.
#[derive(Debug, Clone)]
pub struct ResizeDebouncer {
    settle: Duration,
    applied: (u32, u32),
    pending: Option<((u32, u32), Instant)>,
}

impl ResizeDebouncer {
    /// `applied` is the size the swapchain is configured with.
    pub fn new(settle: Duration, applied: (u32, u32)) -> Self {
        Self { settle, applied, pending: None }
    }

    /// With the global debounce setting.
    pub fn with_global_setting(applied: (u32, u32)) -> Self {
        Self::new(resize_debounce(), applied)
    }

    pub fn applied(&self) -> (u32, u32) {
        self.applied
    }

    pub fn pending(&self) -> Option<(u32, u32)> {
        self.pending.map(|(s, _)| s)
    }

    /// A resize event arrived.
    pub fn on_resize(&mut self, size: (u32, u32), now: Instant) -> ResizeDecision {
        if size == self.applied {
            // Back to the configured size (or a duplicate event): nothing to do.
            self.pending = None;
            SKIPPED.fetch_add(1, Ordering::Relaxed);
            return ResizeDecision::Idle;
        }
        if self.settle.is_zero() {
            self.applied = size;
            return ResizeDecision::Apply(size.0, size.1);
        }
        match self.pending {
            // Same size again: keep the original timestamp.
            Some((s, _)) if s == size => {}
            Some(_) => {
                SKIPPED.fetch_add(1, Ordering::Relaxed);
                self.pending = Some((size, now));
            }
            None => self.pending = Some((size, now)),
        }
        ResizeDecision::Wait(self.settle)
    }

    /// Called every frame: apply the pending size once it has settled.
    pub fn poll(&mut self, now: Instant) -> ResizeDecision {
        let Some((size, since)) = self.pending else {
            return ResizeDecision::Idle;
        };
        let waited = now.saturating_duration_since(since);
        if waited >= self.settle {
            self.pending = None;
            self.applied = size;
            ResizeDecision::Apply(size.0, size.1)
        } else {
            ResizeDecision::Wait(self.settle - waited)
        }
    }

    /// Apply a pending size right away (e.g. the swapchain went suboptimal).
    pub fn flush(&mut self) -> Option<(u32, u32)> {
        let (size, _) = self.pending.take()?;
        self.applied = size;
        Some(size)
    }

    /// The swapchain was configured to `size` by some other path.
    pub fn mark_applied(&mut self, size: (u32, u32)) {
        self.applied = size;
        if self.pending.is_some_and(|(s, _)| s == size) {
            self.pending = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounces_a_drag_into_one_reconfigure() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut d = ResizeDebouncer::new(ms(120), (800, 600));
        assert_eq!(d.on_resize((810, 600), t0), ResizeDecision::Wait(ms(120)));
        assert_eq!(d.on_resize((820, 600), t0 + ms(16)), ResizeDecision::Wait(ms(120)));
        assert!(matches!(d.poll(t0 + ms(100)), ResizeDecision::Wait(_)));
        assert_eq!(d.poll(t0 + ms(140)), ResizeDecision::Apply(820, 600));
        assert_eq!(d.poll(t0 + ms(300)), ResizeDecision::Idle);
        assert_eq!(d.applied(), (820, 600));
    }

    #[test]
    fn unchanged_size_never_reconfigures() {
        let t0 = Instant::now();
        let mut d = ResizeDebouncer::new(Duration::from_millis(120), (800, 600));
        assert_eq!(d.on_resize((800, 600), t0), ResizeDecision::Idle);
        d.on_resize((900, 600), t0);
        // back to the original size before it settled: nothing to do
        assert_eq!(d.on_resize((800, 600), t0), ResizeDecision::Idle);
        assert_eq!(d.poll(t0 + Duration::from_secs(1)), ResizeDecision::Idle);
    }

    #[test]
    fn zero_settle_is_upstream_behaviour() {
        let mut d = ResizeDebouncer::new(Duration::ZERO, (800, 600));
        assert_eq!(d.on_resize((640, 480), Instant::now()), ResizeDecision::Apply(640, 480));
        assert_eq!(d.on_resize((640, 480), Instant::now()), ResizeDecision::Idle);
    }

    #[test]
    fn flush_and_mark_applied() {
        let t0 = Instant::now();
        let mut d = ResizeDebouncer::new(Duration::from_millis(120), (800, 600));
        d.on_resize((1000, 700), t0);
        assert_eq!(d.flush(), Some((1000, 700)));
        assert_eq!(d.flush(), None);
        d.on_resize((1200, 700), t0);
        d.mark_applied((1200, 700));
        assert_eq!(d.pending(), None);
        assert_eq!(d.poll(t0 + Duration::from_secs(1)), ResizeDecision::Idle);
    }
}
