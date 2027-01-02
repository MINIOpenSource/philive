//! WinUI 3 / Fluent 2 interactive controls (buttons, pills, textboxes, selector bar, switches, scrollbar).

use super::{
    primitives::{fill_round, stroke_round},
    theme::{WinBtnStyle, WinUiTheme, WINUI_CARD_RADIUS, WINUI_CTRL_RADIUS},
};
use crate::{
    core::{BOLD_FONT, CODE_FONT},
    studio_ui::StudioCtx,
    ui::Ui,
};
use macroquad::prelude::*;

/// WinUI 3 Fluent Button (`ControlCornerRadius = 4px`, dual-edge `ControlElevationBorder`).
#[allow(clippy::too_many_arguments)]
pub fn fluent_button(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    style: WinBtnStyle,
    enabled: bool,
    font_px: f32,
    use_code: bool,
) -> bool {
    fluent_button_r(
        ctx,
        ui,
        x,
        y,
        w,
        h,
        WINUI_CTRL_RADIUS,
        label,
        style,
        enabled,
        font_px,
        use_code,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn fluent_button_r(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    label: &str,
    style: WinBtnStyle,
    enabled: bool,
    font_px: f32,
    use_code: bool,
) -> bool {
    let hov = enabled && ctx.hovered(x, y, w, h);
    let pressed = hov && ctx.down;

    let (bg, border, fg, top_bevel) = if !enabled {
        (
            WinUiTheme::CTRL_DISABLED,
            Color::new(1.0, 1.0, 1.0, 0.045),
            WinUiTheme::TEXT_DISABLED,
            Color::new(0.0, 0.0, 0.0, 0.0),
        )
    } else {
        match style {
            WinBtnStyle::Accent => (
                if pressed {
                    WinUiTheme::ACCENT_FILL_PRESSED
                } else if hov {
                    WinUiTheme::ACCENT_FILL_HOVER
                } else {
                    WinUiTheme::ACCENT_FILL
                },
                Color::new(1.0, 1.0, 1.0, 0.08),
                WinUiTheme::ACCENT_TEXT_ON_FILL,
                Color::new(1.0, 1.0, 1.0, 0.07),
            ),
            WinBtnStyle::Success => (
                if pressed {
                    Color::new(0.15, 0.54, 0.34, 0.96)
                } else if hov {
                    WinUiTheme::SUCCESS_FILL_HOVER
                } else {
                    WinUiTheme::SUCCESS_FILL
                },
                Color::new(1.0, 1.0, 1.0, 0.08),
                WHITE,
                Color::new(1.0, 1.0, 1.0, 0.06),
            ),
            WinBtnStyle::Toggled => (
                if pressed {
                    WinUiTheme::ACCENT_FILL_PRESSED
                } else if hov {
                    WinUiTheme::ACCENT_FILL_HOVER
                } else {
                    WinUiTheme::ACCENT_FILL
                },
                Color::new(1.0, 1.0, 1.0, 0.08),
                WinUiTheme::ACCENT_TEXT_ON_FILL,
                Color::new(1.0, 1.0, 1.0, 0.07),
            ),
            WinBtnStyle::Subtle => (
                if pressed {
                    WinUiTheme::CTRL_PRESSED
                } else if hov {
                    WinUiTheme::SUBTLE_HOVER
                } else {
                    Color::new(0.0, 0.0, 0.0, 0.0)
                },
                Color::new(0.0, 0.0, 0.0, 0.0),
                if hov {
                    WinUiTheme::TEXT_PRIMARY
                } else {
                    WinUiTheme::TEXT_SECONDARY
                },
                Color::new(0.0, 0.0, 0.0, 0.0),
            ),
            WinBtnStyle::Standard => (
                if pressed {
                    WinUiTheme::CTRL_PRESSED
                } else if hov {
                    WinUiTheme::CTRL_HOVER
                } else {
                    WinUiTheme::CTRL_REST
                },
                WinUiTheme::STROKE_CTRL,
                if pressed {
                    WinUiTheme::TEXT_SECONDARY
                } else {
                    WinUiTheme::TEXT_PRIMARY
                },
                WinUiTheme::STROKE_CTRL_TOP,
            ),
        }
    };

    if bg.a > 0.001 {
        fill_round(ctx, ui, x, y, w, h, radius, bg);
    }
    if border.a > 0.001 {
        stroke_round(ctx, ui, x, y, w, h, radius, 1.0, border);
    }
    if top_bevel.a > 0.001 && !pressed && w > radius * 2.0 + 4.0 {
        // Subtle WinUI 3 top hairline sheen (toned down to avoid heavy 3D embossing)
        ctx.fill(ui, x + radius, y + 0.5, w - radius * 2.0, 1.0, top_bevel);
    }

    let mut tb = ui
        .text(label)
        .pos(ctx.ux(x + w * 0.5), ctx.uy(y + h * 0.5))
        .anchor(0.5, 0.5)
        .no_baseline()
        .max_width(ctx.us((w - 10.0).max(8.0)))
        .size(ctx.tsz(font_px))
        .color(fg);
    if use_code {
        tb.draw_using(&CODE_FONT);
    } else if matches!(
        style,
        WinBtnStyle::Accent | WinBtnStyle::Success | WinBtnStyle::Toggled
    ) {
        tb.draw_using(&BOLD_FONT);
    } else {
        tb.draw();
    }

    hov && ctx.clicked
}

/// WinUI 3 Pill Badge.
#[allow(clippy::too_many_arguments)]
pub fn fluent_pill(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    cy: f32,
    label: &str,
    fg: Color,
    bg: Color,
    border: Color,
    code: bool,
) -> f32 {
    let sz = ctx.tsz(10.2);
    let m = if code {
        ui.text(label).size(sz).no_baseline().measure_using(&CODE_FONT)
    } else {
        ui.text(label).size(sz).no_baseline().measure_using(&BOLD_FONT)
    };
    let text_w = (m.w / (2.0 / ctx.win_w)) / ctx.dpi;
    let h = 20.0;
    let w = (text_w + 16.0).max(32.0);
    fill_round(ctx, ui, x, cy - h * 0.5, w, h, h * 0.5, bg);
    if border.a > 0.001 {
        stroke_round(ctx, ui, x, cy - h * 0.5, w, h, h * 0.5, 1.0, border);
    }
    let mut tb = ui
        .text(label)
        .pos(ctx.ux(x + w * 0.5), ctx.uy(cy))
        .anchor(0.5, 0.5)
        .no_baseline()
        .size(sz)
        .color(fg);
    if code {
        tb.draw_using(&CODE_FONT);
    } else {
        tb.draw_using(&BOLD_FONT);
    }
    w
}

/// Official WinUI 3 TextBox / AutoSuggestBox (`4px` radius, `1px` bottom border at rest, `2px` Accent focus bar).
pub fn fluent_textbox_frame(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    focused: bool,
    hovered: bool,
) {
    let bg = if focused {
        WinUiTheme::INPUT_FOCUS
    } else if hovered {
        WinUiTheme::INPUT_HOVER
    } else {
        WinUiTheme::INPUT_REST
    };
    let border = if focused {
        WinUiTheme::STROKE_CTRL_TOP
    } else {
        WinUiTheme::STROKE_CTRL
    };
    fill_round(ctx, ui, x, y, w, h, WINUI_CTRL_RADIUS, bg);
    stroke_round(ctx, ui, x, y, w, h, WINUI_CTRL_RADIUS, 1.0, border);

    let bar_h = if focused { 2.0 } else { 1.0 };
    let bar_col = if focused {
        WinUiTheme::ACCENT
    } else {
        Color::new(1.0, 1.0, 1.0, 0.54)
    };
    fill_round(ctx, ui, x + 1.5, y + h - bar_h, w - 3.0, bar_h, 1.0, bar_col);
}

/// Official WinUI 3 SelectorBar / Segmented Pivot with centered `3px` bottom Accent pill.
pub fn fluent_segmented(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    labels: &[&str],
    active: usize,
    font_px: f32,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    fill_round(ctx, ui, x, y, w, h, WINUI_CARD_RADIUS, WinUiTheme::WELL_BG);
    stroke_round(
        ctx,
        ui,
        x,
        y,
        w,
        h,
        WINUI_CARD_RADIUS,
        1.0,
        WinUiTheme::STROKE_SURFACE,
    );

    let pad = 2.5;
    let seg_w = (w - pad * 2.0) / labels.len() as f32;
    let seg_h = h - pad * 2.0;
    let mut clicked_idx = None;

    for (i, &lbl) in labels.iter().enumerate() {
        let sx = x + pad + i as f32 * seg_w;
        let sy = y + pad;
        let is_act = i == active;
        let hov = ctx.hovered(sx, sy, seg_w, seg_h);

        if is_act {
            fill_round(
                ctx,
                ui,
                sx,
                sy,
                seg_w,
                seg_h,
                WINUI_CTRL_RADIUS,
                WinUiTheme::LAYER_ELEVATED,
            );
            stroke_round(
                ctx,
                ui,
                sx,
                sy,
                seg_w,
                seg_h,
                WINUI_CTRL_RADIUS,
                1.0,
                WinUiTheme::STROKE_CTRL,
            );
            // Official WinUI 3 SelectorBar bottom accent indicator pill (16..24px x 3px)
            let ind_w = (seg_w * 0.40).clamp(16.0, 26.0);
            fill_round(
                ctx,
                ui,
                sx + (seg_w - ind_w) * 0.5,
                sy + seg_h - 3.0,
                ind_w,
                2.5,
                1.25,
                WinUiTheme::ACCENT,
            );
        } else if hov {
            fill_round(
                ctx,
                ui,
                sx,
                sy,
                seg_w,
                seg_h,
                WINUI_CTRL_RADIUS,
                WinUiTheme::SUBTLE_HOVER,
            );
        }

        let mut tb = ui
            .text(lbl)
            .pos(ctx.ux(sx + seg_w * 0.5), ctx.uy(sy + seg_h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(ctx.us((seg_w - 6.0).max(8.0)))
            .size(ctx.tsz(font_px))
            .color(if is_act || hov {
                WinUiTheme::TEXT_PRIMARY
            } else {
                WinUiTheme::TEXT_SECONDARY
            });
        if is_act {
            tb.draw_using(&BOLD_FONT);
        } else {
            tb.draw();
        }

        if hov && ctx.clicked {
            clicked_idx = Some(i);
        }
    }

    clicked_idx
}

/// Official WinUI 3 ToggleSwitch (`36×18px` capsule track + `12px` expanding circular thumb).
#[allow(clippy::too_many_arguments)]
pub fn fluent_toggle_switch(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    checked: bool,
    enabled: bool,
) -> bool {
    let hov = enabled && ctx.hovered(x, y, w, h);
    if hov {
        fill_round(
            ctx,
            ui,
            x,
            y,
            w,
            h,
            WINUI_CTRL_RADIUS,
            WinUiTheme::SUBTLE_HOVER,
        );
    }

    let cy = y + h * 0.5;
    ui.text(label)
        .pos(ctx.ux(x + 6.0), ctx.uy(cy))
        .anchor(0.0, 0.5)
        .no_baseline()
        .max_width(ctx.us((w - 48.0).max(20.0)))
        .size(ctx.tsz(11.0))
        .color(if !enabled {
            WinUiTheme::TEXT_DISABLED
        } else {
            WinUiTheme::TEXT_PRIMARY
        })
        .draw();

    let sw_w = 36.0;
    let sw_h = 18.0;
    let sw_x = x + w - sw_w - 4.0;
    let sw_y = cy - sw_h * 0.5;

    let (track_bg, track_border, knob_col) = if !enabled {
        (
            Color::new(1.0, 1.0, 1.0, 0.04),
            Color::new(1.0, 1.0, 1.0, 0.16),
            WinUiTheme::TEXT_DISABLED,
        )
    } else if checked {
        (
            if hov {
                WinUiTheme::ACCENT_FILL_HOVER
            } else {
                WinUiTheme::ACCENT_FILL
            },
            Color::new(0.0, 0.0, 0.0, 0.0),
            WinUiTheme::ACCENT_TEXT_ON_FILL,
        )
    } else {
        (
            if hov {
                Color::new(1.0, 1.0, 1.0, 0.08)
            } else {
                Color::new(1.0, 1.0, 1.0, 0.02)
            },
            Color::new(1.0, 1.0, 1.0, 0.54),
            WinUiTheme::TEXT_SECONDARY,
        )
    };

    fill_round(ctx, ui, sw_x, sw_y, sw_w, sw_h, sw_h * 0.5, track_bg);
    if track_border.a > 0.001 {
        stroke_round(
            ctx,
            ui,
            sw_x,
            sw_y,
            sw_w,
            sw_h,
            sw_h * 0.5,
            1.0,
            track_border,
        );
    }
    let knob_r = if hov && enabled { 6.2 } else { 5.4 };
    let knob_cx = if checked {
        sw_x + sw_w - sw_h * 0.5
    } else {
        sw_x + sw_h * 0.5
    };
    ctx.circle(knob_cx, cy, knob_r, knob_col);

    hov && ctx.clicked
}

/// WinUI 3 Section Header (BodyStrong typography + right-aligned tertiary caption).
pub fn fluent_section_header(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    cy: f32,
    w: f32,
    title: &str,
    right_tag: &str,
) {
    ui.text(title)
        .pos(ctx.ux(x + 2.0), ctx.uy(cy))
        .anchor(0.0, 0.5)
        .no_baseline()
        .size(ctx.tsz(12.2))
        .color(WinUiTheme::TEXT_PRIMARY)
        .draw_using(&BOLD_FONT);
    if !right_tag.is_empty() {
        ui.text(right_tag)
            .pos(ctx.ux(x + w - 2.0), ctx.uy(cy))
            .anchor(1.0, 0.5)
            .no_baseline()
            .size(ctx.tsz(10.2))
            .color(WinUiTheme::TEXT_TERTIARY)
            .draw_using(&CODE_FONT);
    }
}

/// Official WinUI 3 Auto-Expanding ScrollBar (`2.5px` thumb at rest -> `6px` pill on hover/drag).
#[allow(clippy::too_many_arguments)]
pub fn fluent_scrollbar(
    ctx: &StudioCtx,
    ui: &mut Ui,
    sb_x: f32,
    y: f32,
    h: f32,
    scroll: f32,
    max_scroll: f32,
    content_h: f32,
    active: bool,
) {
    if max_scroll <= 0.0 || content_h <= h {
        return;
    }
    let thumb_h = ((h / content_h) * h).clamp(28.0, h);
    let thumb_y = y + (scroll / max_scroll) * (h - thumb_h);
    let thick = if active { 5.5 } else { 2.5 };
    let tx = sb_x + (7.0 - thick) * 0.5;
    if active {
        fill_round(
            ctx,
            ui,
            sb_x + 0.5,
            y,
            6.0,
            h,
            3.0,
            Color::new(1.0, 1.0, 1.0, 0.05),
        );
    }
    let col = if active {
        Color::new(1.0, 1.0, 1.0, 0.56)
    } else {
        Color::new(1.0, 1.0, 1.0, 0.34)
    };
    fill_round(ctx, ui, tx, thumb_y, thick, thumb_h, thick * 0.5, col);
}

/// Soft top/bottom translucent fade gradients for `StudioCtx` scrollable lists/containers.
/// Smoothly ramps opacity to 0 as scroll reaches top or bottom.
#[allow(clippy::too_many_arguments)]
pub fn fluent_scroll_fades(
    ctx: &StudioCtx,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scroll: f32,
    max_scroll: f32,
    fade_h: f32,
    bg_col: Color,
) {
    if max_scroll <= 0.5 || h <= 4.0 {
        return;
    }
    let fh = fade_h.min(h * 0.35).max(4.0);
    let pad = 2.0;
    let top_t = (scroll / fh).clamp(0.0, 1.0);
    if top_t > 0.01 {
        let r_cap = ctx.rect(x - 1.0, y - pad, w + 2.0, pad * 2.0);
        let c0 = Color::new(bg_col.r, bg_col.g, bg_col.b, bg_col.a * top_t);
        let c1 = Color::new(bg_col.r, bg_col.g, bg_col.b, 0.0);
        ui.fill_rect(r_cap, c0);
        let r = ctx.rect(x - 1.0, y + pad, w + 2.0, (fh - pad).max(2.0));
        ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
    }
    let bot_t = ((max_scroll - scroll) / fh).clamp(0.0, 1.0);
    if bot_t > 0.01 {
        let c0 = Color::new(bg_col.r, bg_col.g, bg_col.b, 0.0);
        let c1 = Color::new(bg_col.r, bg_col.g, bg_col.b, bg_col.a * bot_t);
        let r = ctx.rect(x - 1.0, y + h - fh, w + 2.0, (fh - pad).max(2.0));
        ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
        let r_cap = ctx.rect(x - 1.0, y + h - pad, w + 2.0, pad * 2.0);
        ui.fill_rect(r_cap, c1);
    }
}

/// Soft top/bottom true-transparency fade into a full-screen background texture (+ optional veil).
#[allow(clippy::too_many_arguments)]
pub fn draw_tex_scroll_fades(
    ui: &mut Ui,
    rect: Rect,
    bg_tex: Texture2D,
    bg_rect: Rect,
    veil_col: Color,
    scroll: f32,
    max_scroll: f32,
    fade_h: f32,
) {
    if max_scroll <= 0.001 || rect.h <= 0.01 {
        return;
    }
    let fh = fade_h.min(rect.h * 0.32).max(0.01);
    let pad = 0.004;
    let top_t = (scroll / fh).clamp(0.0, 1.0);
    if top_t > 0.01 {
        let r_cap = Rect::new(rect.x - pad, rect.y - pad, rect.w + pad * 2.0, pad * 2.0);
        let r = Rect::new(rect.x - pad, rect.y + pad, rect.w + pad * 2.0, (fh - pad).max(0.004));
        ui.fill_rect(
            r_cap,
            crate::ui::TextureVFadeShading {
                texture: bg_tex,
                bg_rect,
                y_start: r_cap.y,
                y_end: r_cap.bottom(),
                alpha_start: top_t,
                alpha_end: top_t,
            },
        );
        ui.fill_rect(
            r,
            crate::ui::TextureVFadeShading {
                texture: bg_tex,
                bg_rect,
                y_start: r.y,
                y_end: r.bottom(),
                alpha_start: top_t,
                alpha_end: 0.0,
            },
        );
        if veil_col.a > 0.001 {
            let c0 = Color::new(veil_col.r, veil_col.g, veil_col.b, veil_col.a * top_t);
            let c1 = Color::new(veil_col.r, veil_col.g, veil_col.b, 0.0);
            ui.fill_rect(r_cap, c0);
            ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
        }
    }
    let bot_t = ((max_scroll - scroll) / fh).clamp(0.0, 1.0);
    if bot_t > 0.01 {
        let r = Rect::new(rect.x - pad, rect.bottom() - fh, rect.w + pad * 2.0, (fh - pad).max(0.004));
        let r_cap = Rect::new(rect.x - pad, rect.bottom() - pad, rect.w + pad * 2.0, pad * 2.0);
        ui.fill_rect(
            r,
            crate::ui::TextureVFadeShading {
                texture: bg_tex,
                bg_rect,
                y_start: r.y,
                y_end: r.bottom(),
                alpha_start: 0.0,
                alpha_end: bot_t,
            },
        );
        ui.fill_rect(
            r_cap,
            crate::ui::TextureVFadeShading {
                texture: bg_tex,
                bg_rect,
                y_start: r_cap.y,
                y_end: r_cap.bottom(),
                alpha_start: bot_t,
                alpha_end: bot_t,
            },
        );
        if veil_col.a > 0.001 {
            let c0 = Color::new(veil_col.r, veil_col.g, veil_col.b, 0.0);
            let c1 = Color::new(veil_col.r, veil_col.g, veil_col.b, veil_col.a * bot_t);
            ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
            ui.fill_rect(r_cap, c1);
        }
    }
}

/// Soft top/bottom translucent fade gradients for normalized-coordinate `Ui` scroll rects.
pub fn draw_rect_scroll_fades(
    ui: &mut Ui,
    rect: Rect,
    scroll: f32,
    max_scroll: f32,
    fade_h: f32,
    bg_col: Color,
) {
    if max_scroll <= 0.001 || rect.h <= 0.01 {
        return;
    }
    let fh = fade_h.min(rect.h * 0.32).max(0.01);
    let pad = 0.004;
    let top_t = (scroll / fh).clamp(0.0, 1.0);
    if top_t > 0.01 {
        let c0 = Color::new(bg_col.r, bg_col.g, bg_col.b, bg_col.a * top_t);
        let c1 = Color::new(bg_col.r, bg_col.g, bg_col.b, 0.0);
        let r_cap = Rect::new(rect.x - pad, rect.y - pad, rect.w + pad * 2.0, pad * 2.0);
        let r = Rect::new(rect.x - pad, rect.y + pad, rect.w + pad * 2.0, (fh - pad).max(0.004));
        ui.fill_rect(r_cap, c0);
        ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
    }
    let bot_t = ((max_scroll - scroll) / fh).clamp(0.0, 1.0);
    if bot_t > 0.01 {
        let c0 = Color::new(bg_col.r, bg_col.g, bg_col.b, 0.0);
        let c1 = Color::new(bg_col.r, bg_col.g, bg_col.b, bg_col.a * bot_t);
        let r = Rect::new(rect.x - pad, rect.bottom() - fh, rect.w + pad * 2.0, (fh - pad).max(0.004));
        let r_cap = Rect::new(rect.x - pad, rect.bottom() - pad, rect.w + pad * 2.0, pad * 2.0);
        ui.fill_rect(r, (c0, (0.0, r.y), c1, (0.0, r.bottom())));
        ui.fill_rect(r_cap, c1);
    }
}
