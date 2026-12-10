//! Per-layer look: blend modes and the effect stack (chroma key, colour
//! correction, LUT, blur, drop shadow, sharpen), plus .cube LUT parsing and
//! CPU reference versions of the GPU maths so they can be unit-tested.
//!
//! The GPU versions live in `render/effects.wgsl` and `render/blend.wgsl`;
//! keep the two in step.

use serde::{Deserialize, Serialize};

use super::source::Rgba;

// ---------------------------------------------------------------------------
// Blend modes
// ---------------------------------------------------------------------------

/// How a layer is combined with what is underneath it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    ColorDodge,
    Difference,
    Hue,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 9] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::ColorDodge,
        BlendMode::Difference,
        BlendMode::Hue,
        BlendMode::Luminosity,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
            BlendMode::Screen => "Screen",
            BlendMode::Overlay => "Overlay",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::ColorDodge => "Color Dodge",
            BlendMode::Difference => "Difference",
            BlendMode::Hue => "Hue",
            BlendMode::Luminosity => "Luminosity",
        }
    }
    /// The id the blend shader switches on (`render/blend.wgsl`).
    pub fn shader_id(&self) -> u32 {
        *self as u32
    }
}

fn blend_sep(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    match mode {
        BlendMode::Multiply => cb * cs,
        BlendMode::Screen => cb + cs - cb * cs,
        BlendMode::Overlay => hard_light(cs, cb),
        BlendMode::SoftLight => {
            if cs <= 0.5 {
                cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
            } else {
                let d = if cb <= 0.25 { ((16.0 * cb - 12.0) * cb + 4.0) * cb } else { cb.sqrt() };
                cb + (2.0 * cs - 1.0) * (d - cb)
            }
        }
        BlendMode::ColorDodge => {
            if cb <= 0.0 {
                0.0
            } else if cs >= 1.0 {
                1.0
            } else {
                (cb / (1.0 - cs)).min(1.0)
            }
        }
        BlendMode::Difference => (cb - cs).abs(),
        _ => cs,
    }
}

/// Overlay(cb, cs) = HardLight(cs, cb) per the W3C compositing spec.
fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb * 2.0 * cs
    } else {
        let s = 2.0 * cs - 1.0;
        cb + s - cb * s
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut o = c;
    if n < 0.0 {
        o = o.map(|v| l + (v - l) * l / (l - n).max(1e-6));
    }
    if x > 1.0 {
        o = o.map(|v| l + (v - l) * (1.0 - l) / (x - l).max(1e-6));
    }
    o
}
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx - mn <= 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - mn) * s / (mx - mn))
}

/// W3C blend function B(cb, cs) on straight (non-premultiplied) colours.
pub fn blend_rgb(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    match mode {
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        BlendMode::Luminosity => set_lum(cb, lum(cs)),
        BlendMode::Normal => cs,
        m => [blend_sep(m, cb[0], cs[0]), blend_sep(m, cb[1], cs[1]), blend_sep(m, cb[2], cs[2])],
    }
}

/// Full source-over compositing with a blend mode, on premultiplied RGBA
/// (what the canvas stores). Mirrors `fs_blend` in `render/blend.wgsl`.
pub fn composite_premul(mode: BlendMode, backdrop: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    let (ab, as_) = (backdrop[3], src[3]);
    let un = |c: [f32; 4]| if c[3] > 0.0 { [c[0] / c[3], c[1] / c[3], c[2] / c[3]] } else { [0.0; 3] };
    let (cb, cs) = (un(backdrop), un(src));
    let b = blend_rgb(mode, cb, cs);
    let mut out = [0.0; 4];
    for i in 0..3 {
        // (1 - as) * Cb' + (1 - ab) * Cs' + as * ab * B
        out[i] = (1.0 - as_) * backdrop[i] + (1.0 - ab) * src[i] + as_ * ab * b[i];
    }
    out[3] = as_ + ab - as_ * ab;
    out
}

// ---------------------------------------------------------------------------
// Effect stack
// ---------------------------------------------------------------------------

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}

/// One entry in a layer's effect stack. Effects run top to bottom of the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub kind: EffectKind,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self { enabled: true, kind }
    }
}

/// The effects Weavr ships. Every field has a serde default so older
/// projects and presets keep loading as parameters are added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    /// Green/blue screen. `similarity` and `smoothness` are 0..1 distances in
    /// CbCr; `spill` 0..1 pulls the key colour out of the remaining edges.
    ChromaKey {
        #[serde(default = "green")]
        key: Rgba,
        #[serde(default = "d_similarity")]
        similarity: f32,
        #[serde(default = "d_smoothness")]
        smoothness: f32,
        #[serde(default = "d_spill")]
        spill: f32,
    },
    ColorCorrection {
        /// -1..1, added.
        #[serde(default)]
        brightness: f32,
        /// 0..3, 1 = unchanged.
        #[serde(default = "one")]
        contrast: f32,
        /// 0..3, 1 = unchanged.
        #[serde(default = "one")]
        saturation: f32,
        /// Degrees, -180..180.
        #[serde(default)]
        hue: f32,
        /// 0.1..4, 1 = unchanged.
        #[serde(default = "one")]
        gamma: f32,
        /// -1 (cool) .. 1 (warm).
        #[serde(default)]
        temperature: f32,
    },
    /// A 3D LUT from an Adobe/Resolve `.cube` file.
    Lut {
        #[serde(default)]
        path: String,
        #[serde(default = "one")]
        intensity: f32,
    },
    /// Gaussian blur, radius in source pixels.
    Blur {
        #[serde(default = "d_blur")]
        radius: f32,
    },
    /// Soft shadow under the layer (follows the layer's rounded box).
    DropShadow {
        #[serde(default = "d_shadow_off")]
        offset_x: f32,
        #[serde(default = "d_shadow_off")]
        offset_y: f32,
        /// Softness in canvas pixels.
        #[serde(default = "d_shadow_blur")]
        blur: f32,
        #[serde(default = "d_shadow_color")]
        color: Rgba,
    },
    /// Unsharp mask, 0..3.
    Sharpen {
        #[serde(default = "d_sharpen")]
        amount: f32,
    },
}

fn green() -> Rgba {
    Rgba([0, 255, 0, 255])
}
fn d_similarity() -> f32 {
    0.40
}
fn d_smoothness() -> f32 {
    0.08
}
fn d_spill() -> f32 {
    0.5
}
fn d_blur() -> f32 {
    8.0
}
fn d_shadow_off() -> f32 {
    12.0
}
fn d_shadow_blur() -> f32 {
    24.0
}
fn d_shadow_color() -> Rgba {
    Rgba([0, 0, 0, 160])
}
fn d_sharpen() -> f32 {
    0.6
}

impl EffectKind {
    /// Templates offered by "+ Add effect".
    pub fn templates() -> Vec<EffectKind> {
        vec![
            EffectKind::ChromaKey { key: green(), similarity: d_similarity(), smoothness: d_smoothness(), spill: d_spill() },
            EffectKind::ColorCorrection { brightness: 0.0, contrast: 1.0, saturation: 1.0, hue: 0.0, gamma: 1.0, temperature: 0.0 },
            EffectKind::Lut { path: String::new(), intensity: 1.0 },
            EffectKind::Blur { radius: d_blur() },
            EffectKind::DropShadow { offset_x: d_shadow_off(), offset_y: d_shadow_off(), blur: d_shadow_blur(), color: d_shadow_color() },
            EffectKind::Sharpen { amount: d_sharpen() },
        ]
    }
    pub fn label(&self) -> &'static str {
        match self {
            EffectKind::ChromaKey { .. } => "Chroma key",
            EffectKind::ColorCorrection { .. } => "Color correction",
            EffectKind::Lut { .. } => "LUT",
            EffectKind::Blur { .. } => "Gaussian blur",
            EffectKind::DropShadow { .. } => "Drop shadow",
            EffectKind::Sharpen { .. } => "Sharpen",
        }
    }
    /// Drop shadow is drawn as an extra quad under the layer instead of a
    /// pass over its pixels.
    pub fn is_shadow(&self) -> bool {
        matches!(self, EffectKind::DropShadow { .. })
    }
    /// True when this effect would change nothing (skipped by the compositor).
    pub fn is_noop(&self) -> bool {
        match self {
            EffectKind::ColorCorrection { brightness, contrast, saturation, hue, gamma, temperature } => {
                *brightness == 0.0 && *contrast == 1.0 && *saturation == 1.0 && *hue == 0.0 && *gamma == 1.0 && *temperature == 0.0
            }
            EffectKind::Lut { path, intensity } => path.trim().is_empty() || *intensity <= 0.0,
            EffectKind::Blur { radius } => *radius < 0.5,
            EffectKind::Sharpen { amount } => *amount <= 0.0,
            _ => false,
        }
    }
}

/// A named, reusable effect stack saved in the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectPreset {
    pub name: String,
    #[serde(default)]
    pub effects: Vec<Effect>,
}

// ---------------------------------------------------------------------------
// CPU references of shader maths (for tests and thumbnails)
// ---------------------------------------------------------------------------

/// RGB (0..1) -> (Cb, Cr) centred on 0, BT.709.
pub fn rgb_to_cbcr(c: [f32; 3]) -> (f32, f32) {
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    ((c[2] - y) / 1.8556, (c[0] - y) / 1.5748)
}

/// Similarity (0..1) to CbCr distance. Mirrored in `effects.wgsl`.
pub const CHROMA_SIMILARITY_SCALE: f32 = 0.85;

/// Alpha the chroma key leaves for a pixel (mirrors `effects.wgsl`).
pub fn chroma_key_alpha(c: [f32; 3], key: [f32; 3], similarity: f32, smoothness: f32) -> f32 {
    let (cb, cr) = rgb_to_cbcr(c);
    let (kb, kr) = rgb_to_cbcr(key);
    let d = ((cb - kb).powi(2) + (cr - kr).powi(2)).sqrt();
    // Distances in CbCr are at most ~1.0. The similarity control maps so the
    // default (0.40) keys every common green screen with a pure-green key:
    // #00FF00 (d=0) and the chroma-key green #00B140 (d~0.27) both go fully
    // transparent, while skin (~0.64), greys (~0.6) and yellow (~0.51) stay.
    let lo = similarity * CHROMA_SIMILARITY_SCALE;
    let hi = lo + smoothness.max(1e-4) * 0.5;
    ((d - lo) / (hi - lo)).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// .cube LUTs
// ---------------------------------------------------------------------------

/// A parsed 3D LUT. `data` is size³ RGB entries with red changing fastest,
/// as in the .cube format.
#[derive(Debug, Clone, PartialEq)]
pub struct Lut3d {
    pub title: Option<String>,
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    pub data: Vec<[f32; 3]>,
}

/// Largest LUT we accept (Meld allows up to 128³).
pub const MAX_LUT_SIZE: usize = 128;

/// Parse an Adobe/Resolve `.cube` 3D LUT.
pub fn parse_cube(text: &str) -> Result<Lut3d, String> {
    let mut size = 0usize;
    let mut title = None;
    let mut dmin = [0.0f32; 3];
    let mut dmax = [1.0f32; 3];
    let mut data = Vec::new();
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let first = it.next().unwrap();
        let three = |it: std::str::SplitWhitespace| -> Result<[f32; 3], String> {
            let v: Vec<f32> = it.map(|t| t.parse::<f32>().map_err(|e| format!("line {}: {e}", ln + 1))).collect::<Result<_, _>>()?;
            if v.len() != 3 {
                return Err(format!("line {}: expected 3 numbers", ln + 1));
            }
            Ok([v[0], v[1], v[2]])
        };
        match first.to_ascii_uppercase().as_str() {
            "TITLE" => title = Some(line[5..].trim().trim_matches('"').to_string()),
            "LUT_3D_SIZE" => {
                size = it.next().and_then(|t| t.parse().ok()).ok_or(format!("line {}: bad LUT_3D_SIZE", ln + 1))?;
                if !(2..=MAX_LUT_SIZE).contains(&size) {
                    return Err(format!("LUT size {size} not supported (2..={MAX_LUT_SIZE})"));
                }
                data.reserve(size * size * size);
            }
            "LUT_1D_SIZE" => return Err("1D LUTs are not supported, export a 3D .cube".into()),
            "DOMAIN_MIN" => dmin = three(it)?,
            "DOMAIN_MAX" => dmax = three(it)?,
            "LUT_3D_INPUT_RANGE" => {
                let v: Vec<f32> = it.filter_map(|t| t.parse().ok()).collect();
                if v.len() == 2 {
                    dmin = [v[0]; 3];
                    dmax = [v[1]; 3];
                }
            }
            _ if first.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.' || c == '+') => {
                data.push(three(line.split_whitespace())?);
            }
            _ => {} // unknown keywords are ignored, as most tools do
        }
    }
    if size == 0 {
        return Err("missing LUT_3D_SIZE".into());
    }
    if data.len() != size * size * size {
        return Err(format!("expected {} entries, found {}", size * size * size, data.len()));
    }
    Ok(Lut3d { title, size, domain_min: dmin, domain_max: dmax, data })
}

impl Lut3d {
    /// Identity LUT (useful for tests and as a fallback).
    pub fn identity(size: usize) -> Self {
        let mut data = Vec::with_capacity(size * size * size);
        let n = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    data.push([r as f32 / n, g as f32 / n, b as f32 / n]);
                }
            }
        }
        Self { title: None, size, domain_min: [0.0; 3], domain_max: [1.0; 3], data }
    }
    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.data[(b * self.size + g) * self.size + r]
    }
    /// Trilinear lookup (the GPU uses hardware filtering on a 3D texture).
    pub fn sample(&self, c: [f32; 3]) -> [f32; 3] {
        let n = (self.size - 1) as f32;
        let mut idx = [0usize; 3];
        let mut frac = [0f32; 3];
        for i in 0..3 {
            let span = (self.domain_max[i] - self.domain_min[i]).max(1e-6);
            let x = ((c[i] - self.domain_min[i]) / span).clamp(0.0, 1.0) * n;
            let i0 = (x.floor() as usize).min(self.size - 2);
            idx[i] = i0;
            frac[i] = x - i0 as f32;
        }
        let mut out = [0.0; 3];
        for (dr, dg, db) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
            let w = (if dr == 1 { frac[0] } else { 1.0 - frac[0] })
                * (if dg == 1 { frac[1] } else { 1.0 - frac[1] })
                * (if db == 1 { frac[2] } else { 1.0 - frac[2] });
            let v = self.at(idx[0] + dr, idx[1] + dg, idx[2] + db);
            for k in 0..3 {
                out[k] += w * v[k];
            }
        }
        out
    }
    /// RGBA16F texels (half floats as u16 bits) for a 3D texture upload.
    pub fn to_rgba16f(&self) -> Vec<u16> {
        let mut v = Vec::with_capacity(self.data.len() * 4);
        for c in &self.data {
            v.extend_from_slice(&[f32_to_f16(c[0]), f32_to_f16(c[1]), f32_to_f16(c[2]), f32_to_f16(1.0)]);
        }
        v
    }
}

/// IEEE 754 binary32 -> binary16 (round to nearest even, flushes tiny values).
pub fn f32_to_f16(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let man = b & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = man | 0x80_0000;
        let shift = (14 - e) as u32;
        let half = m >> shift;
        let rem = m & ((1 << shift) - 1);
        let mid = 1 << (shift - 1);
        let r = if rem > mid || (rem == mid && half & 1 == 1) { half + 1 } else { half };
        return sign | r as u16;
    }
    let half = ((e as u32) << 10) | (man >> 13);
    let rem = man & 0x1fff;
    let r = if rem > 0x1000 || (rem == 0x1000 && half & 1 == 1) { half + 1 } else { half };
    sign | r as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn separable_blend_modes() {
        let cb = [0.25, 0.5, 0.75];
        let cs = [0.5, 0.5, 0.5];
        assert_eq!(blend_rgb(BlendMode::Multiply, cb, cs), [0.125, 0.25, 0.375]);
        let s = blend_rgb(BlendMode::Screen, cb, cs);
        assert!(close(s[0], 0.625) && close(s[2], 0.875));
        assert_eq!(blend_rgb(BlendMode::Difference, cb, [1.0; 3]), [0.75, 0.5, 0.25]);
        // Overlay with a 0.5 source leaves the backdrop alone.
        let o = blend_rgb(BlendMode::Overlay, cb, [0.5; 3]);
        assert!(close(o[0], 0.25) && close(o[2], 0.75), "{o:?}");
        // Soft light with 0.5 is identity too.
        let sl = blend_rgb(BlendMode::SoftLight, cb, [0.5; 3]);
        assert!(close(sl[1], 0.5));
        assert_eq!(blend_rgb(BlendMode::ColorDodge, [0.5; 3], [1.0; 3]), [1.0; 3]);
        assert_eq!(blend_rgb(BlendMode::ColorDodge, [0.25; 3], [0.5; 3]), [0.5; 3]);
    }

    #[test]
    fn non_separable_blend_modes() {
        // Luminosity of grey onto red keeps red's hue.
        let o = blend_rgb(BlendMode::Luminosity, [1.0, 0.0, 0.0], [0.5, 0.5, 0.5]);
        assert!(close(lum(o), 0.5), "{o:?}");
        assert!(o[0] > o[1] && close(o[1], o[2]));
        // Hue of blue onto a grey backdrop has no saturation to keep -> grey.
        let h = blend_rgb(BlendMode::Hue, [0.4, 0.4, 0.4], [0.0, 0.0, 1.0]);
        assert!(close(h[0], 0.4) && close(h[2], 0.4), "{h:?}");
    }

    #[test]
    fn premultiplied_compositing() {
        // Normal mode reduces to source-over.
        let o = composite_premul(BlendMode::Normal, [0.0, 0.0, 1.0, 1.0], [0.5, 0.0, 0.0, 0.5]);
        assert!(close(o[0], 0.5) && close(o[2], 0.5) && close(o[3], 1.0), "{o:?}");
        // Transparent backdrop: the source passes through untouched.
        let o = composite_premul(BlendMode::Multiply, [0.0; 4], [0.3, 0.2, 0.1, 0.6]);
        assert!(close(o[0], 0.3) && close(o[3], 0.6));
        // Opaque multiply.
        let o = composite_premul(BlendMode::Multiply, [0.5, 0.5, 0.5, 1.0], [0.5, 1.0, 0.0, 1.0]);
        assert!(close(o[0], 0.25) && close(o[1], 0.5) && close(o[2], 0.0));
    }

    #[test]
    fn chroma_key_removes_green_keeps_skin() {
        let key = [0.0, 1.0, 0.0];
        assert_eq!(chroma_key_alpha([0.05, 0.9, 0.1], key, 0.4, 0.08), 0.0);
        assert_eq!(chroma_key_alpha([0.9, 0.7, 0.6], key, 0.4, 0.08), 1.0);
    }

    #[test]
    fn chroma_key_defaults_key_standard_green_screens() {
        let EffectKind::ChromaKey { key, similarity, smoothness, .. } = EffectKind::templates()[0].clone() else { panic!() };
        let k = [key.0[0] as f32 / 255.0, key.0[1] as f32 / 255.0, key.0[2] as f32 / 255.0];
        let rgb = |h: u32| [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0];
        // keyed out at default settings, like OBS
        for g in [0x00FF00, 0x00B140, 0x10A040, 0x1ED760] {
            assert_eq!(chroma_key_alpha(rgb(g), k, similarity, smoothness), 0.0, "#{g:06X} keys out");
        }
        // kept: skin, hair, greys, white, red, blue, yellow, cyan, an olive shirt
        for c in [0xE6B399, 0xC68C73, 0x3A2A20, 0x808080, 0xFFFFFF, 0xFF0000, 0x0000FF, 0xFFFF00, 0x00FFFF, 0x667F33] {
            assert_eq!(chroma_key_alpha(rgb(c), k, similarity, smoothness), 1.0, "#{c:06X} stays opaque");
        }
    }

    #[test]
    fn parses_cube_files() {
        let src = "# comment\nTITLE \"Warm\"\nLUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n\
                   0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let lut = parse_cube(src).unwrap();
        assert_eq!(lut.title.as_deref(), Some("Warm"));
        assert_eq!(lut.size, 2);
        assert_eq!(lut.data[1], [1.0, 0.0, 0.0], "red changes fastest");
        let s = lut.sample([0.25, 0.5, 0.75]);
        assert!(close(s[0], 0.25) && close(s[1], 0.5) && close(s[2], 0.75), "identity: {s:?}");
        assert_eq!(lut, Lut3d { title: Some("Warm".into()), ..Lut3d::identity(2) });
    }

    #[test]
    fn rejects_bad_cube_files() {
        assert!(parse_cube("0 0 0\n").unwrap_err().contains("LUT_3D_SIZE"));
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n").unwrap_err().contains("expected 8"));
        assert!(parse_cube("LUT_1D_SIZE 4\n").is_err());
        assert!(parse_cube("LUT_3D_SIZE 999\n").is_err());
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 x\n").is_err());
    }

    #[test]
    fn half_floats() {
        assert_eq!(f32_to_f16(0.0), 0);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(-2.0), 0xc000);
        assert_eq!(f32_to_f16(0.5), 0x3800);
        assert_eq!(f32_to_f16(65504.0), 0x7bff);
        assert_eq!(f32_to_f16(1e9), 0x7c00);
        assert_eq!(Lut3d::identity(2).to_rgba16f().len(), 32);
    }

    #[test]
    fn effects_round_trip_through_toml() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct W {
            effects: Vec<Effect>,
        }
        let w = W { effects: EffectKind::templates().into_iter().map(Effect::new).collect() };
        let s = toml::to_string(&w).unwrap();
        let back: W = toml::from_str(&s).unwrap();
        assert_eq!(back, w);
        // Missing parameters fall back to defaults.
        let w: W = toml::from_str("[[effects]]\nkind = { type = \"blur\" }\n").unwrap();
        assert_eq!(w.effects[0], Effect::new(EffectKind::Blur { radius: 8.0 }));
        assert!(EffectKind::Blur { radius: 0.0 }.is_noop());
    }
}
