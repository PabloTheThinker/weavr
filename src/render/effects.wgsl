// Weavr per-layer effects. Each effect is one full-screen pass from the
// previous texture in the chain to a pooled texture the size of the source.
// Colours stay straight (non-premultiplied) alpha between passes.
// Keep the maths in step with model/effects.rs.

struct Fx {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    texel: vec2<f32>,   // 1 / input size
    dir: vec2<f32>,     // blur direction (1,0) or (0,1)
    kind: f32,          // 1 chroma, 2 colour, 3 LUT, 4 blur, 5 sharpen
    pad0: f32,
    pad1: f32,
    pad2: f32,
};

@group(0) @binding(0) var<uniform> fx: Fx;
@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var lut: texture_3d<f32>;
@group(2) @binding(1) var lut_samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> VOut {
    // One big triangle covering the target.
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var out: VOut;
    out.pos = vec4<f32>(p[vi], 0.0, 1.0);
    out.uv = vec2<f32>((p[vi].x + 1.0) * 0.5, (1.0 - p[vi].y) * 0.5);
    return out;
}

fn cbcr(c: vec3<f32>) -> vec2<f32> {
    let y = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec2<f32>((c.b - y) / 1.8556, (c.r - y) / 1.5748);
}

fn chroma_key(c: vec4<f32>) -> vec4<f32> {
    let key = fx.p0.rgb;
    let similarity = fx.p0.w;
    let smoothness = max(fx.p1.x, 1e-4);
    let spill = fx.p1.y;
    let d = distance(cbcr(c.rgb), cbcr(key));
    let lo = similarity * 0.85; // CHROMA_SIMILARITY_SCALE in model/effects.rs
    let hi = lo + smoothness * 0.5;
    let a = clamp((d - lo) / (hi - lo), 0.0, 1.0);
    // Spill suppression: pixels whose hue is still close to the key get
    // desaturated, which removes the green/blue fringe on hair and edges.
    let spill_amt = spill * (1.0 - smoothstep(hi, hi + 0.25, d));
    let y = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let rgb = mix(c.rgb, vec3<f32>(y, y, y), clamp(spill_amt, 0.0, 1.0));
    return vec4<f32>(rgb, c.a * a);
}

fn hue_rotate(c: vec3<f32>, deg: f32) -> vec3<f32> {
    // Rodrigues rotation around the grey axis.
    let k = vec3<f32>(0.57735, 0.57735, 0.57735);
    let a = radians(deg);
    let ca = cos(a);
    return c * ca + cross(k, c) * sin(a) + k * dot(k, c) * (1.0 - ca);
}

fn color_correct(c: vec4<f32>) -> vec4<f32> {
    var rgb = c.rgb;
    let temp = fx.p1.y;
    rgb = rgb * vec3<f32>(1.0 + 0.2 * temp, 1.0, 1.0 - 0.2 * temp);
    if (fx.p0.w != 0.0) { rgb = hue_rotate(rgb, fx.p0.w); }
    let y = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(y, y, y), rgb, fx.p0.z);              // saturation
    rgb = (rgb - 0.5) * fx.p0.y + 0.5;                          // contrast
    rgb = rgb + fx.p0.x;                                        // brightness
    rgb = pow(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / max(fx.p1.x, 0.01))); // gamma
    return vec4<f32>(rgb, c.a);
}

fn apply_lut(c: vec4<f32>) -> vec4<f32> {
    let size = max(fx.p1.w, 2.0);
    let dmin = fx.p1.rgb;
    let dmax = fx.p2.rgb;
    let n = clamp((c.rgb - dmin) / max(dmax - dmin, vec3<f32>(1e-6)), vec3<f32>(0.0), vec3<f32>(1.0));
    let coord = n * ((size - 1.0) / size) + 0.5 / size;
    let g = textureSampleLevel(lut, lut_samp, coord, 0.0).rgb;
    return vec4<f32>(mix(c.rgb, g, clamp(fx.p0.x, 0.0, 1.0)), c.a);
}

fn blur(uv: vec2<f32>) -> vec4<f32> {
    let radius = max(fx.p0.x, 0.5);
    let sigma = max(radius * 0.5, 0.5);
    // At most 24 taps each side; larger radii step further apart (the
    // linear sampler fills in between).
    let taps = i32(min(ceil(radius), 24.0));
    let stride = max(radius / f32(max(taps, 1)), 1.0);
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var i = -taps; i <= taps; i = i + 1) {
        let x = f32(i) * stride;
        let w = exp(-(x * x) / (2.0 * sigma * sigma));
        let s = textureSampleLevel(src, samp, uv + fx.dir * fx.texel * x, 0.0);
        acc = acc + vec4<f32>(s.rgb * s.a, s.a) * w;   // premultiply while summing
        wsum = wsum + w;
    }
    acc = acc / wsum;
    if (acc.a > 0.0) { return vec4<f32>(acc.rgb / acc.a, acc.a); }
    return vec4<f32>(0.0);
}

fn sharpen(uv: vec2<f32>, c: vec4<f32>) -> vec4<f32> {
    let t = fx.texel;
    let n = textureSampleLevel(src, samp, uv + vec2<f32>(0.0, -t.y), 0.0).rgb
          + textureSampleLevel(src, samp, uv + vec2<f32>(0.0, t.y), 0.0).rgb
          + textureSampleLevel(src, samp, uv + vec2<f32>(-t.x, 0.0), 0.0).rgb
          + textureSampleLevel(src, samp, uv + vec2<f32>(t.x, 0.0), 0.0).rgb;
    let rgb = c.rgb + (c.rgb - n * 0.25) * fx.p0.x;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}

@fragment
fn fs_effect(in: VOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(src, samp, in.uv, 0.0);
    let k = i32(fx.kind + 0.5);
    switch k {
        case 1: { return chroma_key(c); }
        case 2: { return color_correct(c); }
        case 3: { return apply_lut(c); }
        case 4: { return blur(in.uv); }
        case 5: { return sharpen(in.uv, c); }
        default: { return c; }
    }
}
