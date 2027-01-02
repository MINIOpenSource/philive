//! Software rasterizer primitives and offscreen worker for PhiLive Track (`PLT`).

mod frame;

pub(super) use frame::render_into_buffer;

use super::*;

pub(super) fn blend_rect(buf: &mut [u8], w: i32, h: i32, l: i32, t: i32, r: i32, b: i32, cr: u8, cg: u8, cb: u8, alpha: u8) {
    let x0 = l.clamp(0, w) as usize;
    let x1 = r.clamp(0, w) as usize;
    let y0 = t.clamp(0, h) as usize;
    let y1 = b.clamp(0, h) as usize;
    if x1 <= x0 || y1 <= y0 || alpha == 0 {
        return;
    }
    let stride = w as usize * 4;
    if alpha == 255 {
        for y in y0..y1 {
            let row = y * stride;
            for x in x0..x1 {
                let i = row + x * 4;
                buf[i] = cb;
                buf[i + 1] = cg;
                buf[i + 2] = cr;
                buf[i + 3] = 255;
            }
        }
        return;
    }
    let a = alpha as u32;
    let ia = 255 - a;
    let sr = cr as u32 * a;
    let sg = cg as u32 * a;
    let sb = cb as u32 * a;
    for y in y0..y1 {
        let row = y * stride;
        for x in x0..x1 {
            let i = row + x * 4;
            buf[i] = ((buf[i] as u32 * ia + sb) >> 8) as u8;
            buf[i + 1] = ((buf[i + 1] as u32 * ia + sg) >> 8) as u8;
            buf[i + 2] = ((buf[i + 2] as u32 * ia + sr) >> 8) as u8;
            buf[i + 3] = 255;
        }
    }
}

#[inline]
pub(super) fn blend_px(buf: &mut [u8], w: i32, h: i32, x: i32, y: i32, cr: u8, cg: u8, cb: u8, alpha: u8) {
    if x < 0 || x >= w || y < 0 || y >= h || alpha == 0 {
        return;
    }
    let i = (y as usize * w as usize + x as usize) * 4;
    if alpha == 255 {
        buf[i] = cb;
        buf[i + 1] = cg;
        buf[i + 2] = cr;
        buf[i + 3] = 255;
    } else {
        let a = alpha as u32;
        let ia = 255 - a;
        buf[i] = ((buf[i] as u32 * ia + cb as u32 * a) >> 8) as u8;
        buf[i + 1] = ((buf[i + 1] as u32 * ia + cg as u32 * a) >> 8) as u8;
        buf[i + 2] = ((buf[i + 2] as u32 * ia + cr as u32 * a) >> 8) as u8;
        buf[i + 3] = 255;
    }
}

/// Subpixel anti-aliased circle with smooth radial falloff
pub(super) fn aa_circle(buf: &mut [u8], w: i32, h: i32, cx: f32, cy: f32, rad: f32, cr: u8, cg: u8, cb: u8, max_alpha: u8) {
    let x0 = (cx - rad - 1.5).floor() as i32;
    let x1 = (cx + rad + 1.5).ceil() as i32;
    let y0 = (cy - rad - 1.5).floor() as i32;
    let y1 = (cy + rad + 1.5).ceil() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            let cov = (rad + 0.75 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(buf, w, h, x, y, cr, cg, cb, (max_alpha as f32 * cov) as u8);
            }
        }
    }
}

/// Xiaolin Wu anti-aliased line
pub(super) fn aa_line(buf: &mut [u8], w: i32, h: i32, mut x0: f32, mut y0: f32, mut x1: f32, mut y1: f32, cr: u8, cg: u8, cb: u8, alpha: u8) {
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    let dx = x1 - x0;
    let dy = y1 - y0;
    let grad = if dx.abs() < 1e-4 { 0.0 } else { dy / dx };
    let ix0 = x0.round() as i32;
    let ix1 = x1.round() as i32;
    let mut intery = y0 + grad * (ix0 as f32 - x0);
    for x in ix0..=ix1 {
        let iy = intery.floor() as i32;
        let frac = intery - iy as f32;
        let a0 = ((1.0 - frac) * alpha as f32) as u8;
        let a1 = (frac * alpha as f32) as u8;
        if steep {
            blend_px(buf, w, h, iy, x, cr, cg, cb, a0);
            blend_px(buf, w, h, iy + 1, x, cr, cg, cb, a1);
        } else {
            blend_px(buf, w, h, x, iy, cr, cg, cb, a0);
            blend_px(buf, w, h, x, iy + 1, cr, cg, cb, a1);
        }
        intery += grad;
    }
}

/// 4x4 supersampled anti-aliased convex polygon (eliminates all jagged edges on slanted bars, diamonds, arrows!)
pub(super) fn aa_poly(buf: &mut [u8], w: i32, h: i32, pts: &[(f32, f32)], cr: u8, cg: u8, cb: u8, alpha: u8) {
    if pts.len() < 3 {
        return;
    }
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(px, py) in pts {
        min_x = min_x.min(px);
        max_x = max_x.max(px);
        min_y = min_y.min(py);
        max_y = max_y.max(py);
    }
    let x0 = (min_x.floor() as i32).max(0);
    let x1 = (max_x.ceil() as i32).min(w - 1);
    let y0 = (min_y.floor() as i32).max(0);
    let y1 = (max_y.ceil() as i32).min(h - 1);
    let offsets = [0.125f32, 0.375, 0.625, 0.875];
    for y in y0..=y1 {
        for x in x0..=x1 {
            let mut hits = 0u32;
            for &oy in &offsets {
                let sy = y as f32 + oy;
                for &ox in &offsets {
                    let sx = x as f32 + ox;
                    let mut pos = 0u32;
                    let mut neg = 0u32;
                    for i in 0..pts.len() {
                        let (ax, ay) = pts[i];
                        let (bx, by) = pts[(i + 1) % pts.len()];
                        let cross = (bx - ax) * (sy - ay) - (by - ay) * (sx - ax);
                        if cross >= 0.0 {
                            pos += 1;
                        }
                        if cross <= 0.0 {
                            neg += 1;
                        }
                    }
                    if pos == pts.len() as u32 || neg == pts.len() as u32 {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let a = ((hits as f32 / 16.0) * alpha as f32) as u8;
                blend_px(buf, w, h, x, y, cr, cg, cb, a);
            }
        }
    }
}

/// Soft alpha-blended diamond burst (Phigros Hit-Flash effect) directly into BGRA buffer!
pub(super) fn blend_diamond(buf: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, rad: i32, cr: u8, cg: u8, cb: u8, max_alpha: u8) {
    if rad <= 1 || max_alpha == 0 {
        return;
    }
    let y0 = (cy - rad).max(0);
    let y1 = (cy + rad).min(h - 1);
    let stride = w as usize * 4;
    for y in y0..=y1 {
        let dy = (y - cy).abs();
        let span = rad - dy;
        let x0 = (cx - span).max(0);
        let x1 = (cx + span).min(w - 1);
        let row = y as usize * stride;
        for x in x0..=x1 {
            let d = (x - cx).abs() + dy;
            // Hollow glowing ring + bright core
            let falloff = ((rad - d) as f32 / rad as f32).clamp(0.0, 1.0);
            let a = (max_alpha as f32 * falloff) as u32;
            let ia = 255 - a;
            let i = row + x as usize * 4;
            buf[i] = ((buf[i] as u32 * ia + cb as u32 * a) >> 8) as u8;
            buf[i + 1] = ((buf[i + 1] as u32 * ia + cg as u32 * a) >> 8) as u8;
            buf[i + 2] = ((buf[i + 2] as u32 * ia + cr as u32 * a) >> 8) as u8;
            buf[i + 3] = 255;
        }
    }
}

pub(super) fn blit_thumb_aspect(buf: &mut [u8], w: i32, h: i32, dx: i32, dy: i32, dw: i32, dh: i32, bg: &CachedBg) {
    crate::companion_ui::blit_bgra_scaled(buf, w, h, dx, dy, dw, dh, &bg.thumb_bgra, bg.tw, bg.th);
}

/// Soft horizontal fade-out along the left and right edges of a panel by blending back
/// toward the frosted panel backdrop (bg_pixels tinted with dark glass).
pub(super) fn feather_panel_edges(
    pixels: &mut [u8],
    bg_pixels: &[u8],
    w: i32,
    h: i32,
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    fade_w: i32,
    tint_a: u32,
) {
    let x0 = x0.max(0);
    let x1 = x1.min(w);
    let y0 = y0.max(0);
    let y1 = y1.min(h);
    let fw = fade_w.min((x1 - x0) / 3).max(1);
    let stride = w as usize * 4;
    let inv_tint = 255 - tint_a;
    for y in y0..y1 {
        let row = y as usize * stride;
        // Left feather
        for dx in 0..fw {
            let t = 1.0 - (dx as f32 / fw as f32);
            let a = (t * t * 235.0) as u32;
            let inv = 255 - a;
            let idx = row + (x0 + dx) as usize * 4;
            let tb = (bg_pixels[idx] as u32 * inv_tint + 24 * tint_a) / 255;
            let tg = (bg_pixels[idx + 1] as u32 * inv_tint + 14 * tint_a) / 255;
            let tr = (bg_pixels[idx + 2] as u32 * inv_tint + 10 * tint_a) / 255;
            pixels[idx] = ((pixels[idx] as u32 * inv + tb * a) / 255) as u8;
            pixels[idx + 1] = ((pixels[idx + 1] as u32 * inv + tg * a) / 255) as u8;
            pixels[idx + 2] = ((pixels[idx + 2] as u32 * inv + tr * a) / 255) as u8;
        }
        // Right feather
        for dx in 0..fw {
            let t = 1.0 - (dx as f32 / fw as f32);
            let a = (t * t * 235.0) as u32;
            let inv = 255 - a;
            let idx = row + (x1 - 1 - dx) as usize * 4;
            let tb = (bg_pixels[idx] as u32 * inv_tint + 24 * tint_a) / 255;
            let tg = (bg_pixels[idx + 1] as u32 * inv_tint + 14 * tint_a) / 255;
            let tr = (bg_pixels[idx + 2] as u32 * inv_tint + 10 * tint_a) / 255;
            pixels[idx] = ((pixels[idx] as u32 * inv + tb * a) / 255) as u8;
            pixels[idx + 1] = ((pixels[idx + 1] as u32 * inv + tg * a) / 255) as u8;
            pixels[idx + 2] = ((pixels[idx + 2] as u32 * inv + tr * a) / 255) as u8;
        }
    }
}

pub(super) fn fmt_mmss_2(sec: f64) -> String {
    let s = sec.max(0.0);
    let mins = (s / 60.0).floor() as u64;
    let rem = s - (mins as f64) * 60.0;
    format!("{}:{:05.2}", mins, rem)
}

#[derive(Default)]
pub(super) struct PltRasterBuffer {
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) buf: Vec<u8>,
    pub(super) bg_ver: u64,
    pub(super) bg_pixels: Vec<u8>,
    pub(super) thumb: Option<(u32, u32, Vec<u8>)>,
}

impl PltRasterBuffer {
    pub(super) fn ensure(&mut self, w: i32, h: i32) {
        let need = (w.max(0) as usize) * (h.max(0) as usize) * 4;
        if self.w != w || self.h != h || self.buf.len() != need {
            self.w = w;
            self.h = h;
            self.buf.resize(need, 0);
            self.bg_ver = u64::MAX;
            self.bg_pixels = vec![0u8; need];
            self.thumb = None;
        }
    }
}


fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; bgra.len()];
    for (dst, src) in rgba.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    rgba
}

pub fn run_offscreen_worker() {
    let mut hi_surf = PltRasterBuffer::default();
    let mut seq: u64 = 0;

    loop {
        let tick = Instant::now();
        let out_w = PLT_OUT_W.load(Ordering::Relaxed).max(64);
        let out_h = PLT_OUT_H.load(Ordering::Relaxed).max(32);
        let ssaa_2x = PLT_SSAA_2X.load(Ordering::Relaxed);
        let is_active = state_lock().lock().map(|g| g.active).unwrap_or(false);
        let out_bgra = if ssaa_2x {
            let hi_w = (out_w * 2) as i32;
            let hi_h = (out_h * 2) as i32;
            let out_bytes = (out_w * out_h * 4) as usize;
            let mut out_vec = vec![0u8; out_bytes];
            render_into_buffer(&mut hi_surf, hi_w, hi_h);
            unsafe {
                crate::companion_ui::downsample_2x_bgra(
                    hi_surf.buf.as_ptr(),
                    out_vec.as_mut_ptr(),
                    out_w as i32,
                    out_h as i32,
                );
            }
            out_vec
        } else {
            render_into_buffer(&mut hi_surf, out_w as i32, out_h as i32);
            hi_surf.buf.clone()
        };
        let out_rgba = bgra_to_rgba(&out_bgra);
        seq = seq.wrapping_add(1).max(1);
        let cell = LATEST_PLT_FRAME.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some((seq, out_w, out_h, std::sync::Arc::new(out_bgra)));
        }
        let rgba_cell = LATEST_PLT_RGBA_FRAME.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = rgba_cell.lock() {
            *g = Some((seq, out_w, out_h, std::sync::Arc::new(out_rgba)));
        }
        let target_dt = if is_active {
            std::time::Duration::from_micros(16_667) // 60 FPS during active gameplay
        } else {
            std::time::Duration::from_millis(50) // 20 FPS breathing idle state
        };
        let elapsed = tick.elapsed();
        if elapsed < target_dt {
            std::thread::sleep(target_dt - elapsed);
        }
    }
}
