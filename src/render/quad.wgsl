// Weavr compositor: one textured quad per draw, with crop (via UVs), flip,
// rotation about the box centre, independent rounded corners (SDF) and
// opacity. Output is premultiplied alpha.
//
// Entry points:
//   fs_main    normal "over" drawing (premultiplied blending in the pipeline)
//   fs_shadow  soft rounded-box drop shadow (mode 1)
//   fs_blend   blend modes: reads a copy of the backdrop and writes the
//              finished pixel (no fixed-function blending)

struct Quad {
    dst: vec4<f32>,     // x, y, w, h in canvas pixels (unrotated box)
    uv: vec4<f32>,      // u, v, uw, vh (normalized); shadow: (inset, blur, -, -)
    color: vec4<f32>,   // tint (straight alpha); shadow colour in fs_shadow
    radii: vec4<f32>,   // corner radii tl, tr, br, bl (canvas px)
    canvas: vec2<f32>,  // canvas size in pixels
    rot: vec2<f32>,     // cos, sin of the rotation (clockwise, y down)
    flip: vec2<f32>,    // 1.0 = mirror on that axis
    opacity: f32,
    mode: f32,          // blend mode id for fs_blend
};

@group(0) @binding(0) var<uniform> q: Quad;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var backdrop: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[vi];
    let size = q.dst.zw;
    let centre = q.dst.xy + size * 0.5;
    let d = c * size - size * 0.5;
    let r = vec2<f32>(d.x * q.rot.x - d.y * q.rot.y, d.x * q.rot.y + d.y * q.rot.x);
    let p = centre + r;
    var out: VOut;
    out.pos = vec4<f32>(p.x / q.canvas.x * 2.0 - 1.0, 1.0 - p.y / q.canvas.y * 2.0, 0.0, 1.0);
    let fc = mix(c, vec2<f32>(1.0, 1.0) - c, q.flip);
    out.uv = q.uv.xy + fc * q.uv.zw;
    out.local = c * size;
    return out;
}

// Signed distance to a rounded box centred at the origin with half size `b`
// and per-quadrant radii (tl, tr, br, bl). y points down.
fn sd_round_box(p: vec2<f32>, b: vec2<f32>, radii: vec4<f32>) -> f32 {
    var r: f32;
    if (p.x < 0.0) {
        if (p.y < 0.0) { r = radii.x; } else { r = radii.w; }
    } else {
        if (p.y < 0.0) { r = radii.y; } else { r = radii.z; }
    }
    r = clamp(r, 0.0, min(b.x, b.y));
    let d = abs(p) - b + vec2<f32>(r, r);
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0) - r;
}

fn coverage(local: vec2<f32>) -> f32 {
    let half = q.dst.zw * 0.5;
    let dist = sd_round_box(local - half, half, q.radii);
    return clamp(0.5 - dist, 0.0, 1.0);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, in.uv) * q.color;
    let a = t.a * q.opacity * coverage(in.local);
    return vec4<f32>(t.rgb * a, a);
}

@fragment
fn fs_shadow(in: VOut) -> @location(0) vec4<f32> {
    let inset = q.uv.x;
    let blur = max(q.uv.y, 0.5);
    let half_outer = q.dst.zw * 0.5;
    let half = max(half_outer - vec2<f32>(inset, inset), vec2<f32>(0.5, 0.5));
    let dist = sd_round_box(in.local - half_outer, half, q.radii);
    // Smooth falloff across `blur` pixels centred on the box edge.
    let a = q.color.a * q.opacity * (1.0 - smoothstep(-blur * 0.5, blur * 0.5, dist));
    return vec4<f32>(q.color.rgb * a, a);
}

// ---- blend modes (keep in step with model/effects.rs) ---------------------

fn lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.3, 0.59, 0.11));
}
fn clip_color(c: vec3<f32>) -> vec3<f32> {
    let l = lum(c);
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    var o = c;
    if (n < 0.0) { o = l + (o - l) * l / max(l - n, 1e-6); }
    if (x > 1.0) { o = l + (o - l) * (1.0 - l) / max(x - l, 1e-6); }
    return o;
}
fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    return clip_color(c + (l - lum(c)));
}
fn sat(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    if (mx - mn <= 1e-6) { return vec3<f32>(0.0); }
    return (c - mn) * s / (mx - mn);
}
fn hard_light1(cb: f32, cs: f32) -> f32 {
    if (cs <= 0.5) { return cb * 2.0 * cs; }
    let s = 2.0 * cs - 1.0;
    return cb + s - cb * s;
}
fn soft_light1(cb: f32, cs: f32) -> f32 {
    if (cs <= 0.5) { return cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb); }
    var d: f32;
    if (cb <= 0.25) { d = ((16.0 * cb - 12.0) * cb + 4.0) * cb; } else { d = sqrt(cb); }
    return cb + (2.0 * cs - 1.0) * (d - cb);
}
fn dodge1(cb: f32, cs: f32) -> f32 {
    if (cb <= 0.0) { return 0.0; }
    if (cs >= 1.0) { return 1.0; }
    return min(cb / (1.0 - cs), 1.0);
}
fn blend_rgb(mode: i32, cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 1: { return cb * cs; }
        case 2: { return cb + cs - cb * cs; }
        case 3: { return vec3<f32>(hard_light1(cs.r, cb.r), hard_light1(cs.g, cb.g), hard_light1(cs.b, cb.b)); }
        case 4: { return vec3<f32>(soft_light1(cb.r, cs.r), soft_light1(cb.g, cs.g), soft_light1(cb.b, cs.b)); }
        case 5: { return vec3<f32>(dodge1(cb.r, cs.r), dodge1(cb.g, cs.g), dodge1(cb.b, cs.b)); }
        case 6: { return abs(cb - cs); }
        case 7: { return set_lum(set_sat(cs, sat(cb)), lum(cb)); }
        case 8: { return set_lum(cb, lum(cs)); }
        default: { return cs; }
    }
}

@fragment
fn fs_blend(in: VOut) -> @location(0) vec4<f32> {
    let b = textureLoad(backdrop, vec2<i32>(in.pos.xy), 0); // premultiplied
    let t = textureSample(tex, samp, in.uv) * q.color;     // straight
    let as_ = t.a * q.opacity * coverage(in.local);
    let ab = b.a;
    var cb = vec3<f32>(0.0);
    if (ab > 0.0) { cb = b.rgb / ab; }
    let mixed = blend_rgb(i32(q.mode + 0.5), cb, t.rgb);
    let rgb = (1.0 - as_) * b.rgb + (1.0 - ab) * t.rgb * as_ + as_ * ab * mixed;
    return vec4<f32>(rgb, as_ + ab - as_ * ab);
}

// Stinger track matte: `tex` is the stinger video (uv = the matte region),
// `backdrop` is the incoming scene rendered to its own target. Draws the
// incoming scene where the matte is white, over the outgoing scene.
@fragment
fn fs_matte(in: VOut) -> @location(0) vec4<f32> {
    let s = textureSample(tex, samp, in.uv);
    var m = dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114));
    if (q.mode > 0.5) { m = 1.0 - m; }
    let b = textureLoad(backdrop, vec2<i32>(in.pos.xy), 0);
    return b * clamp(m, 0.0, 1.0) * q.opacity;
}
