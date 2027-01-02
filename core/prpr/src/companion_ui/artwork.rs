//! Shared live chart artwork backdrop, Gaussian/box blur, and canvas sampling.

#[allow(unused_imports)]
use super::*;

// ==================== SHARED LIVE ARTWORK BACKDROP ====================

pub(super) const CANVAS_BLUR_W: usize = 256; // Exact 64:45 (3072:2160) broadcast canvas ratio
pub(super) const CANVAS_BLUR_H: usize = 180;

#[derive(Clone)]
pub(super) struct CachedCanvasGrid {
    pub(super) version: u64,
    pub(super) rgb: Vec<u8>, // CANVAS_BLUR_W * CANVAS_BLUR_H * 3
    pub(super) thumb: Option<(u32, u32, Vec<u8>)>,
}

pub(super) struct SharedArtwork {
    pub(super) chart_img: Option<image::DynamicImage>,
    pub(super) preview_img: Option<image::DynamicImage>,
    pub(super) idle_img: Option<image::DynamicImage>,
    pub(super) active: bool,
    pub(super) version: u64,
    pub(super) cached_grid: Option<CachedCanvasGrid>,
}

pub(super) static ARTWORK: OnceCell<Mutex<SharedArtwork>> = OnceCell::new();

pub(super) fn artwork_lock() -> &'static Mutex<SharedArtwork> {
    ARTWORK.get_or_init(|| {
        let idle_img = crate::embedded_assets::read_asset("background.jpg")
            .and_then(|b| image::load_from_memory(&b).ok());
        Mutex::new(SharedArtwork {
            chart_img: None,
            preview_img: None,
            idle_img,
            active: false,
            version: 1,
            cached_grid: None,
        })
    })
}

pub fn notify_artwork_active(active: bool) {
    if let Ok(mut g) = artwork_lock().lock() {
        if g.active != active {
            g.active = active;
            g.version = g.version.wrapping_add(1).max(2);
            g.cached_grid = None;
        }
    }
}

pub fn is_artwork_active() -> bool {
    artwork_lock().lock().map(|g| g.active).unwrap_or(false)
}

pub fn update_shared_chart_cover(path: Option<&Path>) {
    let img = path
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| image::load_from_memory(&b).ok());
    if let Ok(mut g) = artwork_lock().lock() {
        g.chart_img = img;
        g.version = g.version.wrapping_add(1).max(2);
        g.cached_grid = None;
    }
}

pub fn update_shared_chart_cover_bytes(bytes: Option<&[u8]>) {
    let img = bytes.and_then(|b| image::load_from_memory(b).ok());
    if let Ok(mut g) = artwork_lock().lock() {
        g.chart_img = img;
        g.version = g.version.wrapping_add(1).max(2);
        g.cached_grid = None;
    }
}

pub fn update_shared_preview_cover(path: Option<&Path>) {
    let img = path
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| image::load_from_memory(&b).ok());
    if let Ok(mut g) = artwork_lock().lock() {
        g.preview_img = img;
        g.version = g.version.wrapping_add(1).max(2);
        g.cached_grid = None;
    }
}

pub fn update_shared_preview_cover_bytes(bytes: Option<&[u8]>) {
    let img = bytes.and_then(|b| image::load_from_memory(b).ok());
    if let Ok(mut g) = artwork_lock().lock() {
        g.preview_img = img;
        g.version = g.version.wrapping_add(1).max(2);
        g.cached_grid = None;
    }
}

pub fn shared_artwork_version() -> u64 {
    artwork_lock().lock().map(|g| g.version).unwrap_or(1)
}

pub(super) fn ensure_shared_canvas_grid() -> CachedCanvasGrid {
    if let Ok(g) = artwork_lock().lock() {
        if let Some(ref c) = g.cached_grid {
            if c.version == g.version {
                return c.clone();
            }
        }
    }

    let (ver, img_opt) = if let Ok(g) = artwork_lock().lock() {
        let chosen = if g.active {
            g.chart_img
                .clone()
                .or_else(|| g.preview_img.clone())
                .or_else(|| g.idle_img.clone())
        } else {
            g.preview_img.clone().or_else(|| g.idle_img.clone())
        };
        (g.version, chosen)
    } else {
        (0, None)
    };

    let grid = if let Some(img) = img_opt {
        let iw = img.width().max(1);
        let ih = img.height().max(1);
        let target_aspect = CANVAS_BLUR_W as f32 / CANVAS_BLUR_H as f32; // 3072 / 2160
        let cur_aspect = iw as f32 / ih as f32;
        let cropped = if cur_aspect < target_aspect {
            let ch = ((iw as f32 / target_aspect).round() as u32).clamp(1, ih);
            let cy = (ih - ch) / 2;
            img.crop_imm(0, cy, iw, ch)
        } else {
            let cw = ((ih as f32 * target_aspect).round() as u32).clamp(1, iw);
            let cx = (iw - cw) / 2;
            img.crop_imm(cx, 0, cw, ih)
        };

        let small = cropped
            .resize_exact(
                CANVAS_BLUR_W as u32,
                CANVAS_BLUR_H as u32,
                image::imageops::FilterType::Triangle,
            )
            .to_rgb8();
        let b1 = box_blur_rgb(small.as_raw(), CANVAS_BLUR_W, CANVAS_BLUR_H, 7);
        let b2 = box_blur_rgb(&b1, CANVAS_BLUR_W, CANVAS_BLUR_H, 7);
        let mut b3 = box_blur_rgb(&b2, CANVAS_BLUR_W, CANVAS_BLUR_H, 6);

        // Luminous PhiLive frosted-glass color curve (vibrant enough for clear PLG idle stage,
        // while PLT & PLM apply their frosted dark-glass veil for crisp visual distinction)
        for px in b3.chunks_exact_mut(3) {
            let rf = px[0] as f32;
            let gf = px[1] as f32;
            let bf = px[2] as f32;
            let luma = 0.299 * rf + 0.587 * gf + 0.114 * bf;
            let sat = 1.26;
            let bright = 0.58;
            px[0] = ((luma + (rf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
            px[1] = ((luma + (gf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
            px[2] = ((luma + (bf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
        }

        let th = 148u32;
        let tw = ((th as f32 * (iw as f32 / ih as f32)).round() as u32).clamp(th, th * 2 + th / 2);
        let rgba = img
            .resize_exact(tw, th, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let mut t_bgra = vec![0u8; (tw * th * 4) as usize];
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            t_bgra[i * 4] = p[2];
            t_bgra[i * 4 + 1] = p[1];
            t_bgra[i * 4 + 2] = p[0];
            t_bgra[i * 4 + 3] = p[3];
        }

        CachedCanvasGrid {
            version: ver,
            rgb: b3,
            thumb: Some((tw, th, t_bgra)),
        }
    } else {
        let mut rgb = vec![0u8; CANVAS_BLUR_W * CANVAS_BLUR_H * 3];
        for px in rgb.chunks_exact_mut(3) {
            px[0] = 16;
            px[1] = 20;
            px[2] = 30;
        }
        CachedCanvasGrid {
            version: ver,
            rgb,
            thumb: None,
        }
    };

    if let Ok(mut g) = artwork_lock().lock() {
        if g.version == ver {
            g.cached_grid = Some(grid.clone());
        }
    }
    grid
}

/// Samples a normalized sub-rectangle `[u0..u1, v0..v1]` of the unified `3072x2160` blurred canvas
/// into a `w x h` BGRA buffer so adjacent regions (PLT, PLG, PLM) align seamlessly with zero seam jump.
pub fn sample_shared_canvas_bgra(
    w: i32,
    h: i32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
) -> (u64, Vec<u8>, Option<(u32, u32, Vec<u8>)>) {
    let grid = ensure_shared_canvas_grid();
    let wu = w.max(1) as usize;
    let hu = h.max(1) as usize;
    let mut out_bgra = vec![0u8; wu * hu * 4];
    let bw = CANVAS_BLUR_W;
    let bh = CANVAS_BLUR_H;
    let max_fx = (bw - 1) as f32;
    let max_fy = (bh - 1) as f32;
    let du = u1 - u0;
    let dv = v1 - v0;

    for y in 0..hu {
        let v = (v0 + ((y as f32 + 0.5) / hu as f32) * dv).clamp(0.0, 1.0);
        let fy = (v * bw_to_coord(bh)).clamp(0.0, max_fy);
        let y0 = fy as usize;
        let y1i = (y0 + 1).min(bh - 1);
        let ty = ((fy - y0 as f32) * 256.0) as u32;
        let ity = 256 - ty;
        let row = y * wu * 4;
        for x in 0..wu {
            let u = (u0 + ((x as f32 + 0.5) / wu as f32) * du).clamp(0.0, 1.0);
            let fx = (u * bw_to_coord(bw)).clamp(0.0, max_fx);
            let x0 = fx as usize;
            let x1i = (x0 + 1).min(bw - 1);
            let tx = ((fx - x0 as f32) * 256.0) as u32;
            let itx = 256 - tx;

            let i00 = (y0 * bw + x0) * 3;
            let i10 = (y0 * bw + x1i) * 3;
            let i01 = (y1i * bw + x0) * 3;
            let i11 = (y1i * bw + x1i) * 3;

            let r = ((grid.rgb[i00] as u32 * itx + grid.rgb[i10] as u32 * tx) * ity
                + (grid.rgb[i01] as u32 * itx + grid.rgb[i11] as u32 * tx) * ty)
                >> 16;
            let g = ((grid.rgb[i00 + 1] as u32 * itx + grid.rgb[i10 + 1] as u32 * tx) * ity
                + (grid.rgb[i01 + 1] as u32 * itx + grid.rgb[i11 + 1] as u32 * tx) * ty)
                >> 16;
            let b = ((grid.rgb[i00 + 2] as u32 * itx + grid.rgb[i10 + 2] as u32 * tx) * ity
                + (grid.rgb[i01 + 2] as u32 * itx + grid.rgb[i11 + 2] as u32 * tx) * ty)
                >> 16;

            let di = row + x * 4;
            out_bgra[di] = b as u8;
            out_bgra[di + 1] = g as u8;
            out_bgra[di + 2] = r as u8;
            out_bgra[di + 3] = 255;
        }
    }
    (grid.version, out_bgra, grid.thumb)
}

/// Samples a normalized sub-rectangle `[u0..u1, v0..v1]` of the unified `3072x2160` blurred canvas
/// into an RGBA8 buffer ready for `Texture2D::from_rgba8`.
pub fn sample_shared_canvas_rgba(
    w: u32,
    h: u32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
) -> (u64, Vec<u8>) {
    let (ver, mut buf, _) = sample_shared_canvas_bgra(w as i32, h as i32, u0, v0, u1, v1);
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    (ver, buf)
}

#[inline]
pub(super) fn bw_to_coord(dim: usize) -> f32 {
    (dim.saturating_sub(1)) as f32
}

pub(super) fn box_blur_rgb(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h * 3];
    let mut dst = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut cnt) = (0u32, 0u32, 0u32, 0u32);
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            for ix in x0..=x1 {
                let idx = (y * w + ix) * 3;
                r += src[idx] as u32;
                g += src[idx + 1] as u32;
                b += src[idx + 2] as u32;
                cnt += 1;
            }
            let out = (y * w + x) * 3;
            tmp[out] = (r / cnt) as u8;
            tmp[out + 1] = (g / cnt) as u8;
            tmp[out + 2] = (b / cnt) as u8;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let (mut r, mut g, mut b, mut cnt) = (0u32, 0u32, 0u32, 0u32);
            for iy in y0..=y1 {
                let idx = (iy * w + x) * 3;
                r += tmp[idx] as u32;
                g += tmp[idx + 1] as u32;
                b += tmp[idx + 2] as u32;
                cnt += 1;
            }
            let out = (y * w + x) * 3;
            dst[out] = (r / cnt) as u8;
            dst[out + 1] = (g / cnt) as u8;
            dst[out + 2] = (b / cnt) as u8;
        }
    }
    dst
}

/// Renders an aspect-cropped, Gaussian-like blurred BGRA backdrop + optional uncut thumbnail `(tw, th, bgra)`
/// for ANY window dimensions `(w, h)` (both ultra-wide PLT and vertical PLM).
pub fn build_window_backdrop(w: i32, h: i32, thumb_h: u32) -> (u64, Vec<u8>, Option<(u32, u32, Vec<u8>)>) {
    let (ver, img_opt) = if let Ok(g) = artwork_lock().lock() {
        let chosen = if g.active {
            g.chart_img
                .clone()
                .or_else(|| g.preview_img.clone())
                .or_else(|| g.idle_img.clone())
        } else {
            g.preview_img.clone().or_else(|| g.idle_img.clone())
        };
        (g.version, chosen)
    } else {
        (0, None)
    };

    let wu = w.max(1) as usize;
    let hu = h.max(1) as usize;
    let mut bg_bgra = vec![0u8; wu * hu * 4];

    let Some(img) = img_opt else {
        for px in bg_bgra.chunks_exact_mut(4) {
            px[0] = 26;
            px[1] = 18;
            px[2] = 14;
            px[3] = 255;
        }
        return (ver, bg_bgra, None);
    };

    let iw = img.width().max(1);
    let ih = img.height().max(1);
    let target_aspect = (wu as f32 / hu as f32).clamp(0.15, 12.0);
    let cur_aspect = iw as f32 / ih as f32;
    let cropped = if cur_aspect < target_aspect {
        let ch = ((iw as f32 / target_aspect).round() as u32).clamp(1, ih);
        let cy = (ih - ch) / 2;
        img.crop_imm(0, cy, iw, ch)
    } else {
        let cw = ((ih as f32 * target_aspect).round() as u32).clamp(1, iw);
        let cx = (iw - cw) / 2;
        img.crop_imm(cx, 0, cw, ih)
    };

    // Choose blur grid proportional to aspect ratio
    let (bw, bh) = if target_aspect >= 1.0 {
        (192usize, ((192.0 / target_aspect).round() as usize).clamp(28, 192))
    } else {
        (((160.0 * target_aspect).round() as usize).clamp(48, 160), 160usize)
    };
    let small = cropped
        .resize_exact(bw as u32, bh as u32, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let b1 = box_blur_rgb(small.as_raw(), bw, bh, 6);
    let b2 = box_blur_rgb(&b1, bw, bh, 6);
    let mut b3 = box_blur_rgb(&b2, bw, bh, 5);

    // PhiLive frosted-glass color curve: gentle saturation lift + controlled luminance
    for px in b3.chunks_exact_mut(3) {
        let rf = px[0] as f32;
        let gf = px[1] as f32;
        let bf = px[2] as f32;
        let luma = 0.299 * rf + 0.587 * gf + 0.114 * bf;
        let sat = 1.24;
        let bright = 0.52;
        px[0] = ((luma + (rf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
        px[1] = ((luma + (gf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
        px[2] = ((luma + (bf - luma) * sat) * bright).clamp(0.0, 255.0) as u8;
    }

    // Bilinear upscale into target BGRA buffer
    for y in 0..hu {
        let fy = (y as f32 / hu.max(1) as f32) * (bh - 1) as f32;
        let y0 = fy as usize;
        let y1 = (y0 + 1).min(bh - 1);
        let ty = ((fy - y0 as f32) * 256.0) as u32;
        let ity = 256 - ty;
        let row = y * wu * 4;
        for x in 0..wu {
            let fx = (x as f32 / wu.max(1) as f32) * (bw - 1) as f32;
            let x0 = fx as usize;
            let x1 = (x0 + 1).min(bw - 1);
            let tx = ((fx - x0 as f32) * 256.0) as u32;
            let itx = 256 - tx;

            let i00 = (y0 * bw + x0) * 3;
            let i10 = (y0 * bw + x1) * 3;
            let i01 = (y1 * bw + x0) * 3;
            let i11 = (y1 * bw + x1) * 3;

            let r = ((b3[i00] as u32 * itx + b3[i10] as u32 * tx) * ity
                + (b3[i01] as u32 * itx + b3[i11] as u32 * tx) * ty)
                >> 16;
            let g = ((b3[i00 + 1] as u32 * itx + b3[i10 + 1] as u32 * tx) * ity
                + (b3[i01 + 1] as u32 * itx + b3[i11 + 1] as u32 * tx) * ty)
                >> 16;
            let b = ((b3[i00 + 2] as u32 * itx + b3[i10 + 2] as u32 * tx) * ity
                + (b3[i01 + 2] as u32 * itx + b3[i11 + 2] as u32 * tx) * ty)
                >> 16;
            let out = row + x * 4;
            bg_bgra[out] = b as u8;
            bg_bgra[out + 1] = g as u8;
            bg_bgra[out + 2] = r as u8;
            bg_bgra[out + 3] = 255;
        }
    }

    let thumb = if thumb_h > 4 {
        let th = thumb_h;
        let tw = ((th as f32 * (iw as f32 / ih as f32)).round() as u32).clamp(th, th * 2 + th / 2);
        let rgba = img
            .resize_exact(tw, th, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let mut t_bgra = vec![0u8; (tw * th * 4) as usize];
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            t_bgra[i * 4] = p[2];
            t_bgra[i * 4 + 1] = p[1];
            t_bgra[i * 4 + 2] = p[0];
            t_bgra[i * 4 + 3] = p[3];
        }
        Some((tw, th, t_bgra))
    } else {
        None
    };

    (ver, bg_bgra, thumb)
}

