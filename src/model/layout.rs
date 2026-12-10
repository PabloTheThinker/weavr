//! Layout math: rectangles, fit/fill/stretch, crop, hit testing and handle
//! dragging. Everything is in canvas pixels (origin top-left, y down).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
    pub fn lerp(&self, other: &Rect, t: f32) -> Rect {
        Rect {
            x: lerp(self.x, other.x, t),
            y: lerp(self.y, other.y, t),
            w: lerp(self.w, other.w, t),
            h: lerp(self.h, other.h, t),
        }
    }
    /// Intersection, or None when they do not overlap.
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How source content is placed inside a layer's box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    /// Letterbox: whole source visible, aspect kept.
    #[default]
    Fit,
    /// Cover: box fully filled, aspect kept, overflow cropped.
    Fill,
    /// Ignore aspect ratio.
    Stretch,
}

impl FitMode {
    pub const ALL: [FitMode; 3] = [FitMode::Fit, FitMode::Fill, FitMode::Stretch];
    pub fn label(&self) -> &'static str {
        match self {
            FitMode::Fit => "Fit",
            FitMode::Fill => "Fill",
            FitMode::Stretch => "Stretch",
        }
    }
}

/// Crop in source pixels from each edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Crop {
    pub fn is_zero(&self) -> bool {
        self.left == 0.0 && self.top == 0.0 && self.right == 0.0 && self.bottom == 0.0
    }
    /// The cropped region of a `sw` x `sh` source, clamped so at least one
    /// pixel always remains.
    pub fn apply(&self, sw: f32, sh: f32) -> Rect {
        let l = self.left.clamp(0.0, (sw - 1.0).max(0.0));
        let t = self.top.clamp(0.0, (sh - 1.0).max(0.0));
        let r = self.right.clamp(0.0, (sw - l - 1.0).max(0.0));
        let b = self.bottom.clamp(0.0, (sh - t - 1.0).max(0.0));
        Rect::new(l, t, (sw - l - r).max(1.0), (sh - t - b).max(1.0))
    }
}

/// A layer's box on a canvas. `rotation` is in degrees, clockwise on screen
/// (canvas y points down), around the center of `rect`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub rect: Rect,
    pub fit: FitMode,
    #[serde(default)]
    pub rotation: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self { rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), fit: FitMode::Fit, rotation: 0.0 }
    }
}

impl Transform {
    pub fn full(cw: f32, ch: f32) -> Self {
        Self { rect: Rect::new(0.0, 0.0, cw, ch), fit: FitMode::Fit, rotation: 0.0 }
    }
    pub fn lerp(&self, o: &Transform, t: f32) -> Transform {
        Transform {
            rect: self.rect.lerp(&o.rect, t),
            fit: if t < 0.5 { self.fit } else { o.fit },
            rotation: lerp(self.rotation, o.rotation, t),
        }
    }
    /// Canvas point -> the rect's unrotated frame (same origin as the canvas).
    pub fn to_local(&self, px: f32, py: f32) -> (f32, f32) {
        rotate_about(px, py, self.rect.center(), -self.rotation)
    }
    /// Unrotated-frame point -> canvas point.
    pub fn to_world(&self, lx: f32, ly: f32) -> (f32, f32) {
        rotate_about(lx, ly, self.rect.center(), self.rotation)
    }
    /// Point-in-box test that honours rotation.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        let (lx, ly) = self.to_local(px, py);
        self.rect.contains(lx, ly)
    }
    /// The four corners on the canvas (TL, TR, BR, BL of the unrotated box).
    pub fn corners(&self) -> [(f32, f32); 4] {
        let r = self.rect;
        [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())].map(|(x, y)| self.to_world(x, y))
    }
    /// Axis-aligned bounds of the rotated box.
    pub fn bounds(&self) -> Rect {
        if self.rotation == 0.0 {
            return self.rect;
        }
        bounds_of(&self.corners())
    }
}

/// Axis-aligned bounds of a set of points.
pub fn bounds_of(pts: &[(f32, f32)]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Rotate (x, y) by `deg` degrees (clockwise on a y-down canvas) around `c`.
pub fn rotate_about(x: f32, y: f32, c: (f32, f32), deg: f32) -> (f32, f32) {
    if deg == 0.0 {
        return (x, y);
    }
    let (s, co) = deg.to_radians().sin_cos();
    let (dx, dy) = (x - c.0, y - c.1);
    (c.0 + dx * co - dy * s, c.1 + dx * s + dy * co)
}

/// Wrap an angle into (-180, 180].
pub fn normalize_deg(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a <= -180.0 {
        a += 360.0;
    } else if a > 180.0 {
        a -= 360.0;
    }
    a
}

/// Snap an angle to the nearest multiple of `step` degrees.
pub fn snap_angle(a: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return a;
    }
    normalize_deg((a / step).round() * step)
}

/// New rotation while dragging the rotate handle around `center`.
/// `snap` (Shift) locks to 15° steps.
pub fn rotation_from_drag(center: (f32, f32), start_pointer: (f32, f32), pointer: (f32, f32), start_rotation: f32, snap: bool) -> f32 {
    let a0 = (start_pointer.1 - center.1).atan2(start_pointer.0 - center.0);
    let a1 = (pointer.1 - center.1).atan2(pointer.0 - center.0);
    let a = normalize_deg(start_rotation + (a1 - a0).to_degrees());
    if snap { snap_angle(a, 15.0) } else { a }
}

/// Result of placing a source inside a box: where to draw on the canvas and
/// which normalized UV region of the source texture to sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub dst: Rect,
    /// Normalized (0..1) UVs in the *full* source texture.
    pub uv: Rect,
}

/// Compute where a `src_w` x `src_h` source (after `crop`) lands inside `bx`.
pub fn place(bx: Rect, fit: FitMode, src_w: f32, src_h: f32, crop: &Crop) -> Placement {
    let sw = src_w.max(1.0);
    let sh = src_h.max(1.0);
    let c = crop.apply(sw, sh);
    let mut uv = Rect::new(c.x / sw, c.y / sh, c.w / sw, c.h / sh);
    let src_aspect = c.w / c.h;
    let box_aspect = if bx.h > 0.0 { bx.w / bx.h } else { 1.0 };
    let dst = match fit {
        FitMode::Stretch => bx,
        FitMode::Fit => {
            if src_aspect > box_aspect {
                let h = bx.w / src_aspect;
                Rect::new(bx.x, bx.y + (bx.h - h) * 0.5, bx.w, h)
            } else {
                let w = bx.h * src_aspect;
                Rect::new(bx.x + (bx.w - w) * 0.5, bx.y, w, bx.h)
            }
        }
        FitMode::Fill => {
            // Keep dst = box, shrink the UV window instead.
            if src_aspect > box_aspect {
                let keep = box_aspect / src_aspect; // fraction of width kept
                let new_w = uv.w * keep;
                uv.x += (uv.w - new_w) * 0.5;
                uv.w = new_w;
            } else {
                let keep = src_aspect / box_aspect;
                let new_h = uv.h * keep;
                uv.y += (uv.h - new_h) * 0.5;
                uv.h = new_h;
            }
            bx
        }
    };
    Placement { dst, uv }
}

/// Map between canvas pixels and a rectangle on screen (the preview widget).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewMapping {
    /// Where the canvas is drawn on screen.
    pub screen: Rect,
    pub canvas_w: f32,
    pub canvas_h: f32,
}

impl ViewMapping {
    /// Fit a canvas into an available screen area, centered.
    pub fn fit(avail: Rect, canvas_w: f32, canvas_h: f32) -> Self {
        let scale = (avail.w / canvas_w).min(avail.h / canvas_h).max(0.0);
        let w = canvas_w * scale;
        let h = canvas_h * scale;
        Self {
            screen: Rect::new(avail.x + (avail.w - w) * 0.5, avail.y + (avail.h - h) * 0.5, w, h),
            canvas_w,
            canvas_h,
        }
    }
    pub fn scale(&self) -> f32 {
        if self.canvas_w > 0.0 { self.screen.w / self.canvas_w } else { 1.0 }
    }
    pub fn to_screen(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.scale();
        (self.screen.x + x * s, self.screen.y + y * s)
    }
    pub fn to_canvas(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.scale().max(1e-6);
        ((x - self.screen.x) / s, (y - self.screen.y) / s)
    }
    pub fn rect_to_screen(&self, r: &Rect) -> Rect {
        let (x, y) = self.to_screen(r.x, r.y);
        let s = self.scale();
        Rect::new(x, y, r.w * s, r.h * s)
    }
}

/// The eight resize handles plus the body (move).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Body,
    /// The round knob above the top edge that rotates the layer.
    Rotate,
}

impl Handle {
    pub const CORNERS_AND_EDGES: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];
    /// Handle position on a rect.
    pub fn anchor(&self, r: &Rect) -> (f32, f32) {
        let (cx, cy) = r.center();
        match self {
            Handle::TopLeft => (r.x, r.y),
            Handle::Top => (cx, r.y),
            Handle::TopRight => (r.right(), r.y),
            Handle::Right => (r.right(), cy),
            Handle::BottomRight => (r.right(), r.bottom()),
            Handle::Bottom => (cx, r.bottom()),
            Handle::BottomLeft => (r.x, r.bottom()),
            Handle::Left => (r.x, cy),
            Handle::Body => (cx, cy),
            Handle::Rotate => (cx, r.y),
        }
    }
    pub fn is_corner(&self) -> bool {
        matches!(self, Handle::TopLeft | Handle::TopRight | Handle::BottomLeft | Handle::BottomRight)
    }
}

/// Which handle of `r` (canvas px) is under point `p`; `tol` is in canvas px.
pub fn hit_handle(r: &Rect, px: f32, py: f32, tol: f32) -> Option<Handle> {
    for h in Handle::CORNERS_AND_EDGES {
        let (hx, hy) = h.anchor(r);
        if (px - hx).abs() <= tol && (py - hy).abs() <= tol {
            return Some(h);
        }
    }
    r.contains(px, py).then_some(Handle::Body)
}

/// Handle hit-testing on a (possibly rotated) transform. `rot_offset` is how
/// far above the top edge the rotate knob sits (canvas px); 0 disables it.
pub fn hit_handle_rotated(t: &Transform, px: f32, py: f32, tol: f32, rot_offset: f32) -> Option<Handle> {
    let (lx, ly) = t.to_local(px, py);
    if rot_offset > 0.0 {
        let (cx, _) = t.rect.center();
        let (kx, ky) = (cx, t.rect.y - rot_offset);
        if (lx - kx).powi(2) + (ly - ky).powi(2) <= tol * tol * 1.5 {
            return Some(Handle::Rotate);
        }
    }
    hit_handle(&t.rect, lx, ly, tol)
}

/// Resize/move a rotated box. The canvas-space drag is turned into the box's
/// own frame, the box is resized there, and then it is shifted so the edge or
/// corner opposite the handle stays put on the canvas.
pub fn drag_handle_rotated(start: &Rect, rotation: f32, handle: Handle, dx: f32, dy: f32, keep_aspect: bool, min_size: f32) -> Rect {
    if rotation == 0.0 || handle == Handle::Body {
        return drag_handle(start, handle, dx, dy, keep_aspect, min_size);
    }
    let (ldx, ldy) = rotate_about(dx, dy, (0.0, 0.0), -rotation);
    let r = drag_handle(start, handle, ldx, ldy, keep_aspect, min_size);
    let c0 = start.center();
    let c1 = r.center();
    // The new center in canvas space: old center + rotated local offset.
    let (wx, wy) = rotate_about(c0.0 + (c1.0 - c0.0), c0.1 + (c1.1 - c0.1), c0, rotation);
    Rect::new(wx - r.w * 0.5, wy - r.h * 0.5, r.w, r.h)
}

/// Apply a drag of (dx, dy) canvas px on `handle` to the starting rect.
/// Corner drags keep the aspect ratio when `keep_aspect` is set.
/// The result never gets smaller than `min_size`.
pub fn drag_handle(start: &Rect, handle: Handle, dx: f32, dy: f32, keep_aspect: bool, min_size: f32) -> Rect {
    if handle == Handle::Rotate {
        return *start;
    }
    if handle == Handle::Body {
        return Rect::new(start.x + dx, start.y + dy, start.w, start.h);
    }
    let (mut x0, mut y0, mut x1, mut y1) = (start.x, start.y, start.right(), start.bottom());
    match handle {
        Handle::TopLeft => {
            x0 += dx;
            y0 += dy;
        }
        Handle::Top => y0 += dy,
        Handle::TopRight => {
            x1 += dx;
            y0 += dy;
        }
        Handle::Right => x1 += dx,
        Handle::BottomRight => {
            x1 += dx;
            y1 += dy;
        }
        Handle::Bottom => y1 += dy,
        Handle::BottomLeft => {
            x0 += dx;
            y1 += dy;
        }
        Handle::Left => x0 += dx,
        Handle::Body | Handle::Rotate => unreachable!(),
    }
    // Clamp minimum size, anchoring the opposite edge.
    let moves_left = matches!(handle, Handle::TopLeft | Handle::Left | Handle::BottomLeft);
    let moves_top = matches!(handle, Handle::TopLeft | Handle::Top | Handle::TopRight);
    if x1 - x0 < min_size {
        if moves_left { x0 = x1 - min_size } else { x1 = x0 + min_size }
    }
    if y1 - y0 < min_size {
        if moves_top { y0 = y1 - min_size } else { y1 = y0 + min_size }
    }
    let mut r = Rect::new(x0, y0, x1 - x0, y1 - y0);
    if keep_aspect && handle.is_corner() && start.h > 0.0 && start.w > 0.0 {
        let aspect = start.w / start.h;
        // Use the dominant axis of the drag.
        let sw = r.w / start.w;
        let sh = r.h / start.h;
        let s = if (sw - 1.0).abs() >= (sh - 1.0).abs() { sw } else { sh };
        let w = (start.w * s).max(min_size);
        let h = (w / aspect).max(min_size);
        let w = h * aspect;
        let nx = if moves_left { start.right() - w } else { start.x };
        let ny = if moves_top { start.bottom() - h } else { start.y };
        r = Rect::new(nx, ny, w, h);
    }
    r
}

/// Snap edges/centers of `r` to canvas edges/center when within `tol` px.
pub fn snap_to_canvas(r: Rect, cw: f32, ch: f32, tol: f32) -> Rect {
    let mut out = r;
    let snap_axis = |pos: f32, size: f32, extent: f32| -> f32 {
        let candidates = [(pos, 0.0), (pos + size, extent), (pos + size * 0.5, extent * 0.5)];
        for (edge, target) in candidates {
            if (edge - target).abs() <= tol {
                return pos + (target - edge);
            }
        }
        pos
    };
    out.x = snap_axis(r.x, r.w, cw);
    out.y = snap_axis(r.y, r.h, ch);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }
    fn rect_approx(a: Rect, b: Rect) -> bool {
        approx(a.x, b.x) && approx(a.y, b.y) && approx(a.w, b.w) && approx(a.h, b.h)
    }

    #[test]
    fn fit_letterboxes_wide_source_in_square_box() {
        let p = place(Rect::new(0.0, 0.0, 100.0, 100.0), FitMode::Fit, 200.0, 100.0, &Crop::default());
        assert!(rect_approx(p.dst, Rect::new(0.0, 25.0, 100.0, 50.0)), "{:?}", p.dst);
        assert!(rect_approx(p.uv, Rect::new(0.0, 0.0, 1.0, 1.0)));
    }

    #[test]
    fn fit_pillarboxes_tall_source() {
        let p = place(Rect::new(0.0, 0.0, 1920.0, 1080.0), FitMode::Fit, 1080.0, 1920.0, &Crop::default());
        let w = 1080.0 * 1080.0 / 1920.0;
        assert!(rect_approx(p.dst, Rect::new((1920.0 - w) / 2.0, 0.0, w, 1080.0)));
    }

    #[test]
    fn fill_crops_uv_and_keeps_box() {
        let bx = Rect::new(10.0, 10.0, 100.0, 100.0);
        let p = place(bx, FitMode::Fill, 200.0, 100.0, &Crop::default());
        assert_eq!(p.dst, bx);
        assert!(rect_approx(p.uv, Rect::new(0.25, 0.0, 0.5, 1.0)), "{:?}", p.uv);
    }

    #[test]
    fn stretch_uses_box() {
        let bx = Rect::new(0.0, 0.0, 50.0, 300.0);
        let p = place(bx, FitMode::Stretch, 1920.0, 1080.0, &Crop::default());
        assert_eq!(p.dst, bx);
    }

    #[test]
    fn crop_changes_uv_and_aspect() {
        let crop = Crop { left: 480.0, right: 480.0, top: 0.0, bottom: 0.0 };
        // 1920x1080 cropped to 960x1080 -> aspect 0.888
        let p = place(Rect::new(0.0, 0.0, 1080.0, 1920.0), FitMode::Stretch, 1920.0, 1080.0, &crop);
        assert!(rect_approx(p.uv, Rect::new(0.25, 0.0, 0.5, 1.0)));
        let p = place(Rect::new(0.0, 0.0, 960.0, 2160.0), FitMode::Fit, 1920.0, 1080.0, &crop);
        assert!(rect_approx(p.dst, Rect::new(0.0, 540.0, 960.0, 1080.0)), "{:?}", p.dst);
    }

    #[test]
    fn crop_is_clamped() {
        let c = Crop { left: 5000.0, top: -3.0, right: 5000.0, bottom: 0.0 };
        let r = c.apply(100.0, 100.0);
        assert!(r.w >= 1.0 && r.h >= 1.0);
        assert!(r.x <= 99.0);
        assert_eq!(r.y, 0.0);
    }

    #[test]
    fn view_mapping_roundtrip() {
        let m = ViewMapping::fit(Rect::new(0.0, 0.0, 960.0, 960.0), 1920.0, 1080.0);
        assert!(approx(m.scale(), 0.5));
        assert!(approx(m.screen.y, (960.0 - 540.0) / 2.0));
        let (sx, sy) = m.to_screen(100.0, 200.0);
        let (cx, cy) = m.to_canvas(sx, sy);
        assert!(approx(cx, 100.0) && approx(cy, 200.0));
    }

    #[test]
    fn hit_testing_prefers_handles() {
        let r = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert_eq!(hit_handle(&r, 101.0, 99.0, 8.0), Some(Handle::TopLeft));
        assert_eq!(hit_handle(&r, 300.0, 150.0, 8.0), Some(Handle::Right));
        assert_eq!(hit_handle(&r, 150.0, 150.0, 8.0), Some(Handle::Body));
        assert_eq!(hit_handle(&r, 10.0, 10.0, 8.0), None);
    }

    #[test]
    fn drag_body_moves() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(drag_handle(&r, Handle::Body, 5.0, -3.0, true, 1.0), Rect::new(5.0, -3.0, 10.0, 10.0));
    }

    #[test]
    fn drag_corner_keeps_aspect() {
        let r = Rect::new(0.0, 0.0, 160.0, 90.0);
        let out = drag_handle(&r, Handle::BottomRight, 160.0, 0.0, true, 4.0);
        assert!(approx(out.w, 320.0) && approx(out.h, 180.0), "{out:?}");
        assert!(approx(out.x, 0.0) && approx(out.y, 0.0));
        // Top-left keeps bottom-right anchored.
        let out = drag_handle(&r, Handle::TopLeft, -160.0, 0.0, true, 4.0);
        assert!(approx(out.right(), 160.0) && approx(out.bottom(), 90.0), "{out:?}");
        assert!(approx(out.w / out.h, 16.0 / 9.0));
    }

    #[test]
    fn drag_edge_is_free_and_clamped() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let out = drag_handle(&r, Handle::Right, 50.0, 999.0, true, 4.0);
        assert_eq!(out, Rect::new(0.0, 0.0, 150.0, 100.0));
        let out = drag_handle(&r, Handle::Left, 500.0, 0.0, false, 10.0);
        assert!(approx(out.w, 10.0) && approx(out.right(), 100.0));
    }

    #[test]
    fn snapping() {
        let r = snap_to_canvas(Rect::new(3.0, 1075.0 - 100.0 + 3.0, 100.0, 100.0), 1920.0, 1080.0, 6.0);
        assert_eq!(r.x, 0.0);
        assert_eq!(r.bottom(), 1080.0);
        let r = snap_to_canvas(Rect::new(908.0, 300.0, 100.0, 100.0), 1920.0, 1080.0, 6.0);
        assert_eq!(r.center().0, 960.0);
    }

    #[test]
    fn rotated_contains_and_bounds() {
        let t = Transform { rect: Rect::new(0.0, 0.0, 200.0, 20.0), fit: FitMode::Stretch, rotation: 90.0 };
        // Center (100, 10); rotated 90° the bar is vertical: x in 90..110, y in -90..110.
        assert!(t.contains(100.0, 100.0));
        assert!(!t.contains(150.0, 10.0));
        let b = t.bounds();
        assert!(rect_approx(b, Rect::new(90.0, -90.0, 20.0, 200.0)), "{b:?}");
        let (wx, wy) = t.to_world(0.0, 0.0);
        let (lx, ly) = t.to_local(wx, wy);
        assert!(approx(lx, 0.0) && approx(ly, 0.0));
    }

    #[test]
    fn angles_snap_and_wrap() {
        assert_eq!(normalize_deg(190.0), -170.0);
        assert_eq!(normalize_deg(-180.0), 180.0);
        assert_eq!(snap_angle(37.0, 15.0), 30.0);
        assert_eq!(snap_angle(38.0, 15.0), 45.0);
        // quarter turn around the origin, starting from +x
        let a = rotation_from_drag((0.0, 0.0), (10.0, 0.0), (0.0, 10.0), 0.0, false);
        assert!(approx(a, 90.0), "{a}");
        let a = rotation_from_drag((0.0, 0.0), (10.0, 0.0), (10.0, 1.5), 0.0, true);
        assert_eq!(a, 15.0);
    }

    #[test]
    fn rotated_handle_hit_and_drag_keep_opposite_corner() {
        let t = Transform { rect: Rect::new(0.0, 0.0, 100.0, 50.0), fit: FitMode::Stretch, rotation: 90.0 };
        // TopLeft corner of the box ends up at (75, -25) after 90° about (50, 25).
        let (x, y) = t.to_world(0.0, 0.0);
        assert!(approx(x, 75.0) && approx(y, -25.0), "{x},{y}");
        assert_eq!(hit_handle_rotated(&t, x, y, 4.0, 0.0), Some(Handle::TopLeft));
        // Rotate knob sits "above" the top edge in the box frame -> to the right on screen.
        let (kx, ky) = t.to_world(50.0, -30.0);
        assert_eq!(hit_handle_rotated(&t, kx, ky, 4.0, 30.0), Some(Handle::Rotate));
        // Drag the BottomRight handle outward along the box's local +x (screen +y).
        let br_before = t.to_world(100.0, 50.0);
        let tl_before = t.to_world(0.0, 0.0);
        let r = drag_handle_rotated(&t.rect, 90.0, Handle::Right, 0.0, 40.0, false, 1.0);
        assert!(approx(r.w, 140.0) && approx(r.h, 50.0), "{r:?}");
        let t2 = Transform { rect: r, ..t };
        let tl_after = t2.to_world(r.x, r.y);
        assert!(approx(tl_after.0, tl_before.0) && approx(tl_after.1, tl_before.1), "{tl_before:?} {tl_after:?}");
        let br_after = t2.to_world(r.right(), r.bottom());
        assert!(approx(br_after.1, br_before.1 + 40.0));
    }

    #[test]
    fn intersect_rects() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(a.intersect(&Rect::new(5.0, 5.0, 10.0, 10.0)), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.intersect(&Rect::new(20.0, 0.0, 1.0, 1.0)), None);
    }
}
