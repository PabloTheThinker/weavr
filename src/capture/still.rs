//! Sources that are generated once on the CPU: images, solid colors, text.

use std::path::Path;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use anyhow::{anyhow, Context, Result};

use super::frames::VideoFrame;
use crate::model::source::Rgba;

pub fn load_image(path: &str) -> Result<VideoFrame> {
    let img = image::open(path).with_context(|| format!("opening image {path}"))?.to_rgba8();
    let (w, h) = img.dimensions();
    Ok(VideoFrame::new(w, h, img.into_raw()))
}

/// A small texture with the right aspect ratio; the GPU stretches it.
pub fn color_frame(color: Rgba, size: (u32, u32)) -> VideoFrame {
    let (w, h) = small_with_aspect(size.0.max(1), size.1.max(1), 64);
    VideoFrame::solid(w, h, color.0)
}

pub fn small_with_aspect(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w >= h {
        (max, ((max as u64 * h as u64) / w as u64).max(1) as u32)
    } else {
        (((max as u64 * w as u64) / h as u64).max(1) as u32, max)
    }
}

/// Resolve a font name to a file: a path is used as-is, otherwise ask
/// fontconfig (`fc-match`), which every Omarchy/Arch desktop has.
pub fn resolve_font(font: &str) -> Result<std::path::PathBuf> {
    let p = Path::new(font);
    if p.is_file() {
        return Ok(p.to_path_buf());
    }
    let out = std::process::Command::new("fc-match")
        .args(["--format=%{file}", if font.is_empty() { "sans-serif" } else { font }])
        .output()
        .context("running fc-match (install fontconfig)")?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Err(anyhow!("no font found for '{font}'"));
    }
    Ok(path.into())
}

pub fn load_font(font: &str) -> Result<FontVec> {
    let path = resolve_font(font)?;
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    FontVec::try_from_vec(bytes).map_err(|_| anyhow!("invalid font file {}", path.display()))
}

/// Rasterize (multi-line) text into a tight RGBA frame with straight alpha.
pub fn rasterize_text(font: &FontVec, text: &str, size_px: f32, color: Rgba) -> VideoFrame {
    let scale = PxScale::from(size_px.clamp(4.0, 1000.0));
    let sf = font.as_scaled(scale);
    let line_h = sf.ascent() - sf.descent() + sf.line_gap();
    let pad = (size_px * 0.1).ceil();
    let lines: Vec<&str> = if text.is_empty() { vec![" "] } else { text.lines().collect() };

    // Lay out glyphs.
    let mut glyphs = Vec::new();
    let mut max_w = 0f32;
    for (li, line) in lines.iter().enumerate() {
        let mut x = pad;
        let y = pad + sf.ascent() + li as f32 * line_h;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            glyphs.push(id.with_scale_and_position(scale, point(x, y)));
            x += sf.h_advance(id);
            prev = Some(id);
        }
        max_w = max_w.max(x);
    }
    let w = (max_w + pad).ceil().max(1.0) as u32;
    let h = (pad * 2.0 + line_h * lines.len() as f32).ceil().max(1.0) as u32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let [r, g, b, a] = color.0;
    for gl in glyphs {
        if let Some(og) = font.outline_glyph(gl) {
            let bb = og.px_bounds();
            og.draw(|gx, gy, cov| {
                let x = bb.min.x as i32 + gx as i32;
                let y = bb.min.y as i32 + gy as i32;
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    return;
                }
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                let alpha = (cov.clamp(0.0, 1.0) * a as f32) as u8;
                if alpha >= px[i + 3] {
                    px[i] = r;
                    px[i + 1] = g;
                    px[i + 2] = b;
                    px[i + 3] = alpha;
                }
            });
        }
    }
    VideoFrame::new(w, h, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_helper() {
        assert_eq!(small_with_aspect(1920, 1080, 64), (64, 36));
        assert_eq!(small_with_aspect(1080, 1920, 64), (36, 64));
        assert_eq!(small_with_aspect(10000, 1, 64), (64, 1));
    }

    #[test]
    fn color_frame_is_solid() {
        let f = color_frame(Rgba([9, 8, 7, 255]), (1920, 1080));
        assert_eq!((f.width, f.height), (64, 36));
        assert!(f.data.chunks(4).all(|p| p == [9, 8, 7, 255]));
    }

    #[test]
    fn text_rasterizes_when_a_font_is_available() {
        // The sandbox may not have fonts; skip quietly if none.
        let Ok(font) = load_font("sans-serif") else { return };
        let f = rasterize_text(&font, "Weavr\nlive", 48.0, Rgba([255, 0, 0, 255]));
        assert!(f.width > 48 && f.height > 96);
        assert!(f.data.chunks(4).any(|p| p[3] > 200 && p[0] == 255));
    }
}
