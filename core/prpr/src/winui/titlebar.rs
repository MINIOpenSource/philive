//! Official WinUI 3 Frameless Window TitleBar (`40px` Mica chrome + Windows 11 `46px` caption buttons).

#[allow(unused_imports)]
use super::primitives::{fill_round, stroke_round};
use super::{
    controls::{fluent_button, fluent_pill},
    theme::{WinBtnStyle, WinUiTheme, WINUI_CAPTION_W, WINUI_TITLEBAR_H},
};
use crate::{
    core::BOLD_FONT,
    ext::ScaleType,
    studio_ui::{StudioCtx, StudioIcons},
    ui::Ui,
};
use macroquad::prelude::*;

/// Official WinUI 3 Frameless Window TitleBar (`40px` Mica chrome + Windows 11 `46px` caption buttons).
#[allow(clippy::too_many_arguments)]
pub fn draw_winui_titlebar(
    ctx: &StudioCtx,
    ui: &mut Ui,
    icons: &mut StudioIcons,
    title: &str,
    badge: &str,
    subtitle: Option<(&str, Color)>,
    allow_maximize: bool,
    standalone: bool,
) -> bool {
    icons.ensure();

    let cap_count = if allow_maximize { 3.0 } else { 2.0 };
    let has_right_captions = standalone
        && cfg!(any(
            target_os = "windows",
            all(target_os = "linux", not(target_env = "ohos"))
        ));
    // Reserve caption buttons PLUS the EN/中 locale switcher (34px + 6px gap + 6px margin)
    // so Windows WM_NCHITTEST keeps the locale button interactive instead of HTCAPTION!
    let lang_reserved = if has_right_captions { 46.0 } else { 0.0 };
    let right_reserved = if standalone {
        if has_right_captions {
            WINUI_CAPTION_W * cap_count + lang_reserved
        } else {
            0.0
        }
    } else {
        118.0
    };

    if standalone {
        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (WINUI_TITLEBAR_H * ctx.dpi).round() as i32,
            (right_reserved * ctx.dpi).round() as i32,
        );
    }

    ctx.fill(ui, 0.0, 0.0, ctx.lw, WINUI_TITLEBAR_H, WinUiTheme::MICA_BASE);
    ctx.fill(
        ui,
        0.0,
        WINUI_TITLEBAR_H - 1.0,
        ctx.lw,
        1.0,
        WinUiTheme::STROKE_DIVIDER,
    );

    let cy = (WINUI_TITLEBAR_H - 1.0) * 0.5;
    let mut x = if standalone && cfg!(target_os = "macos") {
        76.0
    } else {
        14.0
    };

    if let Some(icon) = icons.pick(18.0, ctx.dpi) {
        let ir = ctx.rect(x, cy - 9.0, 18.0, 18.0);
        ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
        x += 26.0;
    }

    let tr = ui
        .text(title)
        .pos(ctx.ux(x), ctx.uy(cy))
        .anchor(0.0, 0.5)
        .no_baseline()
        .size(ctx.tsz(13.0))
        .color(WinUiTheme::TEXT_PRIMARY)
        .draw_using(&BOLD_FONT);
    x = ctx.inv_ux(tr.right()) + 10.0;

    if !badge.is_empty() {
        let bw = fluent_pill(
            ctx,
            ui,
            x,
            cy,
            badge,
            WinUiTheme::ACCENT_TEXT,
            WinUiTheme::ACCENT_SOFT,
            WinUiTheme::ACCENT_STROKE,
            true,
        );
        x += bw + 12.0;
    }

    if let Some((sub, col)) = subtitle {
        let avail = ctx.lw - right_reserved - x - 16.0;
        if avail > 60.0 {
            ui.text(sub)
                .pos(ctx.ux(x), ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(avail))
                .size(ctx.tsz(11.8))
                .color(col)
                .draw();
        }
    }

    let mut back_clicked = false;
    if standalone {
        #[cfg(any(
            target_os = "windows",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        {
            let h = WINUI_TITLEBAR_H - 1.0;
            let bx_cls = ctx.lw - WINUI_CAPTION_W;
            let bx_max = if allow_maximize {
                Some(bx_cls - WINUI_CAPTION_W)
            } else {
                None
            };
            let bx_min = bx_max.unwrap_or(bx_cls) - WINUI_CAPTION_W;
            let ico_col = Color::new(1.0, 1.0, 1.0, 0.92);

            // Compact EN / 中 locale switcher to the left of Minimize
            let lang_w = 34.0;
            let lang_x = bx_min - lang_w - 6.0;
            if lang_x > 160.0 {
                let lang_lbl = if crate::is_zh_locale() { "EN" } else { "中" };
                if fluent_button(
                    ctx,
                    ui,
                    lang_x,
                    cy - 10.0,
                    lang_w,
                    20.0,
                    lang_lbl,
                    WinBtnStyle::Subtle,
                    true,
                    10.2,
                    true,
                ) {
                    crate::toggle_ui_locale();
                }
            }

            // Minimize
            let hov_min = ctx.hovered(bx_min, 0.0, WINUI_CAPTION_W, WINUI_TITLEBAR_H);
            if hov_min {
                ctx.fill(
                    ui,
                    bx_min,
                    0.0,
                    WINUI_CAPTION_W,
                    h,
                    WinUiTheme::SUBTLE_HOVER,
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::minimize();
                }
            }
            ctx.fill(
                ui,
                bx_min + WINUI_CAPTION_W * 0.5 - 5.0,
                cy - 0.5,
                10.0,
                1.0,
                ico_col,
            );

            // Maximize / Restore (Win11 rounded square glyph)
            if let Some(bmax) = bx_max {
                let hov_max = ctx.hovered(bmax, 0.0, WINUI_CAPTION_W, WINUI_TITLEBAR_H);
                if hov_max {
                    ctx.fill(ui, bmax, 0.0, WINUI_CAPTION_W, h, WinUiTheme::SUBTLE_HOVER);
                    if ctx.clicked {
                        miniquad::native::custom_chrome::toggle_maximize();
                    }
                }
                let is_max = miniquad::native::custom_chrome::is_maximized();
                let mcx = bmax + WINUI_CAPTION_W * 0.5;
                if is_max {
                    stroke_round(
                        ctx,
                        ui,
                        mcx - 3.0,
                        cy - 5.0,
                        8.0,
                        8.0,
                        1.8,
                        1.05,
                        Color::new(1.0, 1.0, 1.0, 0.72),
                    );
                    fill_round(
                        ctx,
                        ui,
                        mcx - 5.0,
                        cy - 3.0,
                        8.0,
                        8.0,
                        1.8,
                        WinUiTheme::MICA_BASE,
                    );
                    stroke_round(
                        ctx,
                        ui,
                        mcx - 5.0,
                        cy - 3.0,
                        8.0,
                        8.0,
                        1.8,
                        1.05,
                        ico_col,
                    );
                } else {
                    stroke_round(
                        ctx,
                        ui,
                        mcx - 5.0,
                        cy - 5.0,
                        10.0,
                        10.0,
                        1.8,
                        1.05,
                        ico_col,
                    );
                }
            }

            // Close (Win11 #C42B1C red hover)
            let hov_cls = ctx.hovered(bx_cls, 0.0, WINUI_CAPTION_W, WINUI_TITLEBAR_H);
            if hov_cls {
                ctx.fill(
                    ui,
                    bx_cls,
                    0.0,
                    WINUI_CAPTION_W,
                    h,
                    Color::from_rgba(196, 43, 28, 255),
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::close();
                }
            }
            let ccx = bx_cls + WINUI_CAPTION_W * 0.5;
            ctx.diag_cross(ui, ccx, cy, 4.6, 1.2, if hov_cls { WHITE } else { ico_col });
        }
    } else if fluent_button(
        ctx,
        ui,
        ctx.lw - 110.0,
        6.0,
        98.0,
        28.0,
        "返回导播台",
        WinBtnStyle::Standard,
        true,
        11.2,
        false,
    ) {
        back_clicked = true;
    }

    back_clicked
}
