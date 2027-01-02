//! Logical-pixel layout context and UI primitive helpers for `PhiLiveDashboard`.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy)]
pub(super) struct LayoutCtx {
    pub(super) win_w: f32,
    pub(super) top: f32,
    pub(super) dpi: f32,
    pub(super) lw: f32,
    pub(super) mx: f32,
    pub(super) my: f32,
    pub(super) clicked: bool,
}

impl LayoutCtx {
    #[inline]
    pub(super) fn ux(&self, lx: f32) -> f32 {
        -1.0 + (lx * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    pub(super) fn inv_ux(&self, ux_val: f32) -> f32 {
        ((ux_val + 1.0) * 0.5 * self.win_w) / self.dpi
    }
    #[inline]
    pub(super) fn uy(&self, ly: f32) -> f32 {
        -self.top + (ly * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    pub(super) fn us(&self, lv: f32) -> f32 {
        (lv * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    pub(super) fn rect(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> Rect {
        Rect::new(self.ux(lx), self.uy(ly), self.us(lw), self.us(lh))
    }
    #[inline]
    pub(super) fn tsz(&self, px: f32) -> f32 {
        // Gentle +1.5px readability lift at 100% scaling so CJK strokes stay crisp & well-separated
        ((px + 1.5) * self.dpi) / (0.04 * self.win_w)
    }
    #[inline]
    pub(super) fn hovered(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> bool {
        self.mx >= lx && self.mx < lx + lw && self.my >= ly && self.my < ly + lh
    }

    pub(super) fn stroke_box(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, t: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, t), col);
        ui.fill_rect(self.rect(x, y + h - t, w, t), col);
        ui.fill_rect(self.rect(x, y + t, t, (h - t * 2.0).max(0.0)), col);
        ui.fill_rect(self.rect(x + w - t, y + t, t, (h - t * 2.0).max(0.0)), col);
    }

    pub(super) fn draw_card(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, bg: Color, border: Color) {
        use crate::ext::RectExt;
        use crate::winui::WinUiTheme;
        // Official WinUI 3 Dark surface hierarchy:
        // LayerFillColorDefault (#272727) for large panes, CardBackgroundFillColorDefault for cards,
        // Recessed Well (#1C1C1C) for inputs/tracks.
        let is_large_panel = w > 220.0 && h > 160.0;
        let is_neutral_dark = bg.b <= 0.22 && bg.r <= 0.14 && bg.g <= 0.16;
        let mapped_bg = if is_neutral_dark {
            if is_large_panel {
                WinUiTheme::LAYER_DEFAULT
            } else if bg.r <= 0.042 {
                WinUiTheme::WELL_BG
            } else if bg.a < 0.85 {
                Color::new(0.153, 0.153, 0.153, bg.a.max(0.82))
            } else {
                WinUiTheme::CARD_SOLID
            }
        } else {
            bg
        };
        let is_neutral_border = (border.r - 0.58).abs() < 0.12 && (border.b - 0.84).abs() < 0.14;
        let mapped_border = if is_neutral_border {
            if border.a >= 0.30 {
                WinUiTheme::STROKE_CTRL_TOP
            } else if border.a >= 0.20 {
                WinUiTheme::STROKE_CTRL
            } else {
                WinUiTheme::STROKE_CARD
            }
        } else {
            border
        };
        // WinUI 3 OverlayCornerRadius = 8px, ControlCornerRadius = 4px (cards 6px)
        let radius: f32 = if is_large_panel {
            8.0
        } else if h <= 24.0 {
            4.0
        } else {
            6.0
        };
        let r = radius.min(w * 0.5).min(h * 0.5);
        let rect = self.rect(x, y, w, h);
        if mapped_bg.a > 0.001 {
            if r > 0.5 {
                let path = rect.rounded(self.us(r));
                ui.fill_path(&path, mapped_bg);
            } else {
                ui.fill_rect(rect, mapped_bg);
            }
        }
        if mapped_border.a > 0.001 {
            let inset = 0.5;
            let sr = (r - inset).max(0.5);
            let srect = self.rect(x + inset, y + inset, (w - 1.0).max(0.5), (h - 1.0).max(0.5));
            let spath = srect.rounded(self.us(sr));
            ui.stroke_path(&spath, self.us(1.0), mapped_border);
        }
    }

    #[allow(dead_code)]
    pub(super) fn draw_diag_cross(&self, ui: &mut Ui, cx: f32, cy: f32, half: f32, thick: f32, col: Color) {
        let ht = thick * 0.5 * 0.7071;
        let seg = |x0: f32, y0: f32, x1: f32, y1: f32, nx: f32, ny: f32| {
            let mut b = ui.builder(col);
            b.add(self.ux(x0 - nx), self.uy(y0 - ny));
            b.add(self.ux(x0 + nx), self.uy(y0 + ny));
            b.add(self.ux(x1 + nx), self.uy(y1 + ny));
            b.add(self.ux(x1 - nx), self.uy(y1 - ny));
            b.triangle(0, 1, 2);
            b.triangle(0, 2, 3);
            b.commit();
        };
        seg(cx - half, cy - half, cx + half, cy + half, -ht, ht);
        seg(cx + half, cy - half, cx - half, cy + half, ht, ht);
    }

    pub(super) fn draw_section_label(&self, ui: &mut Ui, x: f32, cy: f32, title: &str, right_tag: &str) {
        ui.text(title)
            .pos(self.ux(x + 2.0), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(12.4))
            .color(crate::winui::WinUiTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        if !right_tag.is_empty() {
            ui.text(right_tag)
                .pos(self.ux(self.lw - 28.0), self.uy(cy))
                .anchor(1.0, 0.5)
                .no_baseline()
                .size(self.tsz(10.4))
                .color(crate::winui::WinUiTheme::TEXT_TERTIARY)
                .draw_using(&CODE_FONT);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        active: bool,
        primary_emerald: bool,
        font_px: f32,
    ) -> bool {
        let hov = self.hovered(x, y, w, h);
        use crate::ext::RectExt;
        use crate::winui::WinUiTheme;
        // Subtle WinUI 3 ControlCornerRadius (4px) + whisper-thin top sheen
        let (bg, border, top_bevel, txt_col) = if primary_emerald {
            (
                if hov { WinUiTheme::SUCCESS_FILL_HOVER } else { WinUiTheme::SUCCESS_FILL },
                Color::new(1.0, 1.0, 1.0, 0.08),
                Color::new(1.0, 1.0, 1.0, 0.06),
                WHITE,
            )
        } else if active {
            (
                if hov { WinUiTheme::ACCENT_FILL_HOVER } else { WinUiTheme::ACCENT_FILL },
                Color::new(1.0, 1.0, 1.0, 0.08),
                Color::new(1.0, 1.0, 1.0, 0.07),
                WinUiTheme::ACCENT_TEXT_ON_FILL,
            )
        } else {
            (
                if hov { WinUiTheme::CTRL_HOVER } else { WinUiTheme::CTRL_REST },
                WinUiTheme::STROKE_CTRL,
                WinUiTheme::STROKE_CTRL_TOP,
                WinUiTheme::TEXT_PRIMARY,
            )
        };
        let r = 4.0f32.min(w * 0.5).min(h * 0.5);
        let rect = self.rect(x, y, w, h);
        let path = rect.rounded(self.us(r));
        ui.fill_path(&path, bg);
        let srect = self.rect(x + 0.5, y + 0.5, (w - 1.0).max(0.5), (h - 1.0).max(0.5));
        let spath = srect.rounded(self.us((r - 0.5).max(0.5)));
        ui.stroke_path(&spath, self.us(1.0), border);
        if w > r * 2.0 + 4.0 {
            ui.fill_rect(self.rect(x + r, y + 0.5, w - r * 2.0, 1.0), top_bevel);
        }
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(y + h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(self.us((w - 14.0).max(10.0)))
            .size(self.tsz(font_px))
            .color(txt_col);
        if primary_emerald || active {
            tb.draw_using(&BOLD_FONT);
        } else {
            tb.draw();
        }
        hov && self.clicked
    }
}
