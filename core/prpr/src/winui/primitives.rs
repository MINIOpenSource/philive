//! Low-level rounded geometry & Fluent card surface primitives.

use crate::{ext::RectExt, studio_ui::StudioCtx, ui::Ui};
use lyon::path::{builder::BorderRadii, Path, Winding};
use macroquad::prelude::Color;

/// Draw a rounded rectangle fill in logical pixels.
pub fn fill_round(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    col: Color,
) {
    if w <= 0.1 || h <= 0.1 || col.a <= 0.001 {
        return;
    }
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    let rect = ctx.rect(x, y, w, h);
    if r <= 0.5 {
        ui.fill_rect(rect, col);
    } else {
        let path = rect.rounded(ctx.us(r));
        ui.fill_path(&path, col);
    }
}

/// Draw a rounded rectangle stroke in logical pixels.
pub fn stroke_round(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    width: f32,
    col: Color,
) {
    if w <= 0.5 || h <= 0.5 || col.a <= 0.001 {
        return;
    }
    let inset = width * 0.5;
    let iw = (w - width).max(0.5);
    let ih = (h - width).max(0.5);
    let r = (radius - inset).clamp(0.0, iw.min(ih) * 0.5);
    let rect = ctx.rect(x + inset, y + inset, iw, ih);
    let path = if r <= 0.4 {
        rect.rounded(0.0001)
    } else {
        rect.rounded(ctx.us(r))
    };
    ui.stroke_path(&path, ctx.us(width), col);
}

/// Draw a rounded rectangle with custom per-corner radii `(tl, tr, bl, br)`.
#[allow(clippy::too_many_arguments)]
pub fn fill_round_corners(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tl: f32,
    tr: f32,
    bl: f32,
    br: f32,
    col: Color,
) {
    if w <= 0.1 || h <= 0.1 || col.a <= 0.001 {
        return;
    }
    let rect = ctx.rect(x, y, w, h);
    let max_r = w.min(h) * 0.5;
    let mut pb = Path::builder();
    pb.add_rounded_rectangle(
        &rect.to_euclid(),
        &BorderRadii {
            top_left: ctx.us(tl.clamp(0.0, max_r)),
            top_right: ctx.us(tr.clamp(0.0, max_r)),
            bottom_left: ctx.us(bl.clamp(0.0, max_r)),
            bottom_right: ctx.us(br.clamp(0.0, max_r)),
        },
        Winding::Positive,
    );
    let path = pb.build();
    ui.fill_path(&path, col);
}

/// WinUI 3 Card / Surface with subtle Fluent elevation shadow and crisp 1px rounded border.
#[allow(clippy::too_many_arguments)]
pub fn fluent_card(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    bg: Color,
    border: Color,
    elevated: bool,
) {
    if elevated {
        fill_round(
            ctx,
            ui,
            x,
            y + 2.0,
            w,
            h,
            radius + 1.0,
            Color::new(0.0, 0.0, 0.0, 0.26),
        );
    }
    fill_round(ctx, ui, x, y, w, h, radius, bg);
    stroke_round(ctx, ui, x, y, w, h, radius, 1.0, border);
}

/// Mask out the 4 sharp corners of a rectangular scissor region `(x, y, w, h)` so zoomed
/// content cleanly conforms to a rounded container of `radius` over `outer_bg`, then re-stroke
/// the crisp 1px WinUI card border on top.
#[allow(clippy::too_many_arguments)]
pub fn mask_round_corners(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    outer_bg: Color,
    border: Color,
) {
    if w <= 1.0 || h <= 1.0 || radius <= 0.5 {
        return;
    }
    let r = radius.min(w * 0.5).min(h * 0.5);
    let pad = 2.0;
    const SEGS: usize = 14;
    // Draw 4 explicit positive-winding corner wedges (outer corner -> quarter-circle arc -> back)
    // so there is zero fill-rule/winding ambiguity at any DPI or zoom level.
    let corners: [(f32, f32, f32, f32, f32, f32); 4] = [
        // (outer_x, outer_y, arc_cx, arc_cy, start_angle, end_angle)
        (x - pad, y - pad, x + r, y + r, std::f32::consts::PI, std::f32::consts::FRAC_PI_2 * 3.0),
        (x + w + pad, y - pad, x + w - r, y + r, std::f32::consts::FRAC_PI_2 * 3.0, std::f32::consts::TAU),
        (x + w + pad, y + h + pad, x + w - r, y + h - r, 0.0, std::f32::consts::FRAC_PI_2),
        (x - pad, y + h + pad, x + r, y + h - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
    ];
    for &(ox, oy, acx, acy, a0, a1) in &corners {
        let mut pb = Path::builder();
        pb.begin(lyon::math::point(ctx.ux(ox), ctx.uy(oy)));
        for i in 0..=SEGS {
            let t = i as f32 / SEGS as f32;
            let ang = a0 + (a1 - a0) * t;
            let px = acx + ang.cos() * r;
            let py = acy + ang.sin() * r;
            pb.line_to(lyon::math::point(ctx.ux(px), ctx.uy(py)));
        }
        pb.close();
        ui.fill_path(&pb.build(), outer_bg);
    }
    stroke_round(ctx, ui, x, y, w, h, r, 1.0, border);
}
