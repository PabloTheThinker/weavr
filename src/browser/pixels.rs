//! Pixel conversion from web-engine output to Weavr's internal format.
//!
//! Web engines hand out BGRA with *premultiplied* alpha (WPE's SHM export). Weavr's frame slots carry tightly packed RGBA with
//! *straight* alpha (the quad shader premultiplies), so we swizzle and
//! un-premultiply in one pass. Fully opaque and fully transparent pixels,
//! the vast majority on an overlay, take the fast path.

/// Convert premultiplied BGRA (rows `stride` bytes apart) into tightly
/// packed straight RGBA. With `opaque`, alpha is forced to 255 (the page
/// draws its own background). Returns None when `src` is too short.
pub fn bgra_premul_to_rgba(src: &[u8], width: u32, height: u32, stride: usize, opaque: bool) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let row = w * 4;
    if w == 0 || h == 0 || stride < row || src.len() < stride * (h - 1) + row {
        return None;
    }
    let mut out = vec![0u8; row * h];
    for y in 0..h {
        let s = &src[y * stride..y * stride + row];
        let d = &mut out[y * row..(y + 1) * row];
        for (sp, dp) in s.as_chunks::<4>().0.iter().zip(d.as_chunks_mut::<4>().0.iter_mut()) {
            let (b, g, r, a) = (sp[0], sp[1], sp[2], sp[3]);
            if opaque || a == 255 {
                *dp = [r, g, b, 255];
            } else if a == 0 {
                // already zeroed
            } else {
                let un = |c: u8| -> u8 { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
                *dp = [un(r), un(g), un(b), a];
            }
        }
    }
    Some(out)
}

/// Same as [`bgra_premul_to_rgba`] for RGBA input (premultiplied).
pub fn rgba_premul_to_straight(src: &[u8], width: u32, height: u32, stride: usize, opaque: bool) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let row = w * 4;
    if w == 0 || h == 0 || stride < row || src.len() < stride * (h - 1) + row {
        return None;
    }
    let mut out = vec![0u8; row * h];
    for y in 0..h {
        let s = &src[y * stride..y * stride + row];
        let d = &mut out[y * row..(y + 1) * row];
        for (sp, dp) in s.as_chunks::<4>().0.iter().zip(d.as_chunks_mut::<4>().0.iter_mut()) {
            let a = sp[3];
            if opaque || a == 255 {
                *dp = [sp[0], sp[1], sp[2], 255];
            } else if a != 0 {
                let un = |c: u8| -> u8 { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
                *dp = [un(sp[0]), un(sp[1]), un(sp[2]), a];
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swizzle_and_unpremultiply() {
        // opaque red, transparent, 50% red premultiplied (128,0,0,128), 25% white premultiplied
        let src = [0, 0, 255, 255, 9, 9, 9, 0, 0, 0, 128, 128, 64, 64, 64, 64];
        let out = bgra_premul_to_rgba(&src, 4, 1, 16, false).unwrap();
        assert_eq!(&out[0..4], &[255, 0, 0, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 0]);
        assert_eq!(&out[8..12], &[255, 0, 0, 128]);
        assert_eq!(&out[12..16], &[255, 255, 255, 64]);
    }

    #[test]
    fn opaque_forces_alpha() {
        let src = [10, 20, 30, 0];
        assert_eq!(bgra_premul_to_rgba(&src, 1, 1, 4, true).unwrap(), vec![30, 20, 10, 255]);
    }

    #[test]
    fn stride_padding_and_bounds() {
        let mut src = vec![0u8; 2 * 12];
        src[12..16].copy_from_slice(&[1, 2, 3, 255]);
        let out = bgra_premul_to_rgba(&src, 2, 2, 12, false).unwrap();
        assert_eq!(out.len(), 16);
        assert_eq!(&out[8..12], &[3, 2, 1, 255]);
        assert!(bgra_premul_to_rgba(&src, 2, 3, 12, false).is_none());
        assert!(bgra_premul_to_rgba(&src, 4, 1, 12, false).is_none());
    }

    #[test]
    fn rgba_variant() {
        let src = [128, 0, 0, 128];
        assert_eq!(rgba_premul_to_straight(&src, 1, 1, 4, false).unwrap(), vec![255, 0, 0, 128]);
    }

    #[test]
    fn never_overflows() {
        // Malformed premultiplied input (color > alpha) must clamp, not wrap.
        let src = [255, 255, 255, 10];
        assert_eq!(bgra_premul_to_rgba(&src, 1, 1, 4, false).unwrap(), vec![255, 255, 255, 10]);
    }
}
