//! Frosted-glass rectangles, anti-aliased polygons/circles, and BGRA blitting.

#[allow(unused_imports)]
use super::*;

// ==================== SHARED FROSTED-GLASS & GEOMETRIC PRIMITIVES ====================

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn blend_rect(buf: &mut [u8], w: i32, h: i32, x0: i32, y0: i32, x1: i32, y1: i32, cr: u8, cg: u8, cb: u8, ca: u8) {
    if ca == 0 {
        return;
    }
    let sx = x0.max(0);
    let sy = y0.max(0);
    let ex = x1.min(w);
    let ey = y1.min(h);
    if sx >= ex || sy >= ey {
        return;
    }
    let stride = w as usize * 4;
    if ca == 255 {
        for y in sy..ey {
            let row = y as usize * stride;
            for x in sx..ex {
                let i = row + x as usize * 4;
                buf[i] = cb;
                buf[i + 1] = cg;
                buf[i + 2] = cr;
                buf[i + 3] = 255;
            }
        }
    } else {
        let a = ca as u32;
        let ia = 255 - a;
        for y in sy..ey {
            let row = y as usize * stride;
            for x in sx..ex {
                let i = row + x as usize * 4;
                buf[i] = ((buf[i] as u32 * ia + cb as u32 * a) >> 8) as u8;
                buf[i + 1] = ((buf[i + 1] as u32 * ia + cg as u32 * a) >> 8) as u8;
                buf[i + 2] = ((buf[i + 2] as u32 * ia + cr as u32 * a) >> 8) as u8;
                buf[i + 3] = 255;
            }
        }
    }
}

#[inline]
pub(super) fn blend_px(buf: &mut [u8], w: i32, h: i32, x: i32, y: i32, cr: u8, cg: u8, cb: u8, ca: u8) {
    if x < 0 || y < 0 || x >= w || y >= h || ca == 0 {
        return;
    }
    let i = (y as usize * w as usize + x as usize) * 4;
    let a = ca as u32;
    let ia = 255 - a;
    buf[i] = ((buf[i] as u32 * ia + cb as u32 * a) >> 8) as u8;
    buf[i + 1] = ((buf[i + 1] as u32 * ia + cg as u32 * a) >> 8) as u8;
    buf[i + 2] = ((buf[i + 2] as u32 * ia + cr as u32 * a) >> 8) as u8;
    buf[i + 3] = 255;
}

/// Fast anti-aliased rounded rectangle fill for WinUI 3 Dark Acrylic surfaces on CPU BGRA buffers.
#[allow(clippy::too_many_arguments)]
pub fn blend_rounded_rect(
    buf: &mut [u8],
    w: i32,
    h: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    cr: u8,
    cg: u8,
    cb: u8,
    ca: u8,
) {
    if ca == 0 || x1 <= x0 || y1 <= y0 {
        return;
    }
    let rw = x1 - x0;
    let rh = y1 - y0;
    let r = radius.clamp(0, (rw.min(rh)) / 2);
    if r <= 1 {
        blend_rect(buf, w, h, x0, y0, x1, y1, cr, cg, cb, ca);
        return;
    }

    // Fast middle band (full width, no corner SDF needed)
    blend_rect(buf, w, h, x0, y0 + r, x1, y1 - r, cr, cg, cb, ca);
    // Fast top & bottom center strips
    blend_rect(buf, w, h, x0 + r, y0, x1 - r, y0 + r, cr, cg, cb, ca);
    blend_rect(buf, w, h, x0 + r, y1 - r, x1 - r, y1, cr, cg, cb, ca);

    let rf = r as f32;
    let corners = [
        (x0, y0, x0 as f32 + rf, y0 as f32 + rf),
        (x1 - r, y0, x1 as f32 - rf, y0 as f32 + rf),
        (x0, y1 - r, x0 as f32 + rf, y1 as f32 - rf),
        (x1 - r, y1 - r, x1 as f32 - rf, y1 as f32 - rf),
    ];
    for &(bx, by, cx, cy) in &corners {
        let sy = by.max(0);
        let ey = (by + r).min(h);
        let sx = bx.max(0);
        let ex = (bx + r).min(w);
        for y in sy..ey {
            let dy = (y as f32 + 0.5) - cy;
            for x in sx..ex {
                let dx = (x as f32 + 0.5) - cx;
                let dist = (dx * dx + dy * dy).sqrt() - rf;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let a = ((ca as f32 * cov).round() as u32).min(255) as u8;
                    blend_px(buf, w, h, x, y, cr, cg, cb, a);
                }
            }
        }
    }
}

/// Draws a WinUI 3 Dark Acrylic rounded card with a crisp anti-aliased hairline border.
#[allow(clippy::too_many_arguments)]
pub fn draw_winui_acrylic_card(
    buf: &mut [u8],
    w: i32,
    h: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    cr: u8,
    cg: u8,
    cb: u8,
    ca: u8,
    border_w: i32,
    br: u8,
    bg: u8,
    bb: u8,
    ba: u8,
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let rw = x1 - x0;
    let rh = y1 - y0;
    let r = radius.clamp(0, (rw.min(rh)) / 2);
    let bw = border_w.max(1);
    blend_rounded_rect(buf, w, h, x0, y0, x1, y1, r, cr, cg, cb, ca);
    if ba == 0 {
        return;
    }
    // Straight border segments
    blend_rect(buf, w, h, x0 + r, y0, x1 - r, y0 + bw, br, bg, bb, ba);
    blend_rect(buf, w, h, x0 + r, y1 - bw, x1 - r, y1, br, bg, bb, (ba as u32 * 3 / 4) as u8);
    blend_rect(buf, w, h, x0, y0 + r, x0 + bw, y1 - r, br, bg, bb, (ba as u32 * 4 / 5) as u8);
    blend_rect(buf, w, h, x1 - bw, y0 + r, x1, y1 - r, br, bg, bb, (ba as u32 * 4 / 5) as u8);

    // Anti-aliased corner arcs
    if r > 1 {
        let rf = r as f32;
        let bwf = bw as f32;
        let corners = [
            (x0, y0, x0 as f32 + rf, y0 as f32 + rf),
            (x1 - r, y0, x1 as f32 - rf, y0 as f32 + rf),
            (x0, y1 - r, x0 as f32 + rf, y1 as f32 - rf),
            (x1 - r, y1 - r, x1 as f32 - rf, y1 as f32 - rf),
        ];
        for &(bx, by, cx, cy) in &corners {
            let sy = by.max(0);
            let ey = (by + r).min(h);
            let sx = bx.max(0);
            let ex = (bx + r).min(w);
            for y in sy..ey {
                let dy = (y as f32 + 0.5) - cy;
                for x in sx..ex {
                    let dx = (x as f32 + 0.5) - cx;
                    let d = (dx * dx + dy * dy).sqrt();
                    let outer = (0.5 - (d - rf)).clamp(0.0, 1.0);
                    let inner = (0.5 - (d - (rf - bwf))).clamp(0.0, 1.0);
                    let cov = (outer - inner).clamp(0.0, 1.0);
                    if cov > 0.004 {
                        let a = ((ba as f32 * cov).round() as u32).min(255) as u8;
                        blend_px(buf, w, h, x, y, br, bg, bb, a);
                    }
                }
            }
        }
    }
}

/// 4x4 supersampled convex polygon fill (used for Phigros slanted `/` parallelogram accents & indicators).
#[allow(clippy::too_many_arguments)]
pub fn aa_poly(buf: &mut [u8], w: i32, h: i32, pts: &[(f32, f32)], cr: u8, cg: u8, cb: u8, alpha: u8) {
    if pts.len() < 3 || alpha == 0 {
        return;
    }
    let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
    let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
    for &(px, py) in pts {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    let x0 = (min_x.floor() as i32).max(0);
    let y0 = (min_y.floor() as i32).max(0);
    let x1 = (max_x.ceil() as i32).min(w - 1);
    let y1 = (max_y.ceil() as i32).min(h - 1);
    const SUB: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    for y in y0..=y1 {
        for x in x0..=x1 {
            let mut hits = 0u32;
            for &oy in &SUB {
                let sy = y as f32 + oy;
                for &ox in &SUB {
                    let sx = x as f32 + ox;
                    let (mut pos, mut neg) = (0u32, 0u32);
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

#[allow(clippy::too_many_arguments)]
pub fn aa_circle(buf: &mut [u8], w: i32, h: i32, cx: f32, cy: f32, r: f32, cr: u8, cg: u8, cb: u8, alpha: u8) {
    if r <= 0.0 || alpha == 0 {
        return;
    }
    let x0 = ((cx - r - 1.0).floor() as i32).max(0);
    let y0 = ((cy - r - 1.0).floor() as i32).max(0);
    let x1 = ((cx + r + 1.0).ceil() as i32).min(w - 1);
    let y1 = ((cy + r + 1.0).ceil() as i32).min(h - 1);
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(buf, w, h, x, y, cr, cg, cb, (cov * alpha as f32) as u8);
            }
        }
    }
}

/// Draws Phigros's signature slanted parallelogram accent bar (`/`).
#[allow(clippy::too_many_arguments)]
pub fn draw_slanted_bar(
    buf: &mut [u8],
    w: i32,
    h: i32,
    x: f32,
    top_y: f32,
    bot_y: f32,
    bar_w: f32,
    skew: f32,
    rgba: (u8, u8, u8, u8),
) {
    aa_poly(
        buf,
        w,
        h,
        &[
            (x + skew, top_y),
            (x + skew + bar_w, top_y),
            (x + bar_w, bot_y),
            (x, bot_y),
        ],
        rgba.0,
        rgba.1,
        rgba.2,
        rgba.3,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn blit_bgra_scaled(
    dst: &mut [u8],
    dw_buf: i32,
    dh_buf: i32,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: &[u8],
    sw: u32,
    sh: u32,
) {
    if dw <= 2 || dh <= 2 || sw == 0 || sh == 0 {
        return;
    }
    let stride = dw_buf as usize * 4;
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let max_sx = (sw_u - 1) as f32;
    let max_sy = (sh_u - 1) as f32;
    let inv_dw = 1.0 / (dw - 1).max(1) as f32;
    let inv_dh = 1.0 / (dh - 1).max(1) as f32;

    for y in 0..dh {
        let py = dy + y;
        if py < 0 || py >= dh_buf {
            continue;
        }
        let fy = (y as f32 * inv_dh) * max_sy;
        let y0 = (fy as usize).min(sh_u - 1);
        let y1 = (y0 + 1).min(sh_u - 1);
        let ty = ((fy - y0 as f32) * 256.0) as u32;
        let ity = 256 - ty;

        for x in 0..dw {
            let px = dx + x;
            if px < 0 || px >= dw_buf {
                continue;
            }
            let fx = (x as f32 * inv_dw) * max_sx;
            let x0 = (fx as usize).min(sw_u - 1);
            let x1 = (x0 + 1).min(sw_u - 1);
            let tx = ((fx - x0 as f32) * 256.0) as u32;
            let itx = 256 - tx;

            let i00 = (y0 * sw_u + x0) * 4;
            let i10 = (y0 * sw_u + x1) * 4;
            let i01 = (y1 * sw_u + x0) * 4;
            let i11 = (y1 * sw_u + x1) * 4;

            let di = py as usize * stride + px as usize * 4;
            for c in 0..3 {
                let v = ((src[i00 + c] as u32 * itx + src[i10 + c] as u32 * tx) * ity
                    + (src[i01 + c] as u32 * itx + src[i11 + c] as u32 * tx) * ty)
                    >> 16;
                dst[di + c] = v as u8;
            }
            dst[di + 3] = 255;
        }
    }
}

/// 2x2 box-filter downsample from `(w*2) x (h*2)` BGRA into `w x h` BGRA (2x SSAA).
///
/// # Safety
/// `src` must point to at least `(w * 2) * (h * 2) * 4` valid bytes and `dst` to `w * h * 4` writable bytes.
pub unsafe fn downsample_2x_bgra(src: *const u8, dst: *mut u8, w: i32, h: i32) {
    let w_us = w.max(0) as usize;
    let h_us = h.max(0) as usize;
    let sw_us = w_us * 2;
    let src_stride = sw_us * 4;
    let dst_stride = w_us * 4;
    for y in 0..h_us {
        let r0 = src.add((y * 2) * src_stride);
        let r1 = src.add((y * 2 + 1) * src_stride);
        let drow = dst.add(y * dst_stride);
        for x in 0..w_us {
            let sx = x * 8;
            let dx = x * 4;
            for c in 0..4 {
                let sum = *r0.add(sx + c) as u32
                    + *r0.add(sx + 4 + c) as u32
                    + *r1.add(sx + c) as u32
                    + *r1.add(sx + 4 + c) as u32;
                *drow.add(dx + c) = ((sum + 2) >> 2) as u8;
            }
        }
    }
}
