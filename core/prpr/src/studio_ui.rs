//! Unified PhiLive Studio Design System (`PLP`, `PLD`, `PLH`, `PLR`).
//!
//! Typography:
//! - UI Regular / Bold / Display: `Google Sans Flex` + `Noto Sans SC`
//! - Telemetry / Timestamps / Numeric Inputs / Room & Network Codes: `Google Sans Code` + `Noto Sans SC`

use crate::{
    core::{BOLD_FONT, CODE_FONT},
    ext::ScaleType,
    ui::Ui,
};
use macroquad::prelude::*;

pub const STUDIO_TITLEBAR_H: f32 = 36.0;
pub const STUDIO_CAPTION_W: f32 = 46.0;

pub struct StudioTheme;

impl StudioTheme {
    pub const BG_APP: Color = Color::new(0.033, 0.045, 0.071, 1.0); // #080B12
    pub const BG_TITLEBAR: Color = Color::new(0.024, 0.033, 0.055, 0.98); // #06080E
    pub const BG_PANEL: Color = Color::new(0.047, 0.063, 0.098, 0.97); // #0C1019
    pub const BG_CARD: Color = Color::new(0.067, 0.090, 0.137, 0.95); // #111723
    pub const BG_CARD_ALT: Color = Color::new(0.055, 0.075, 0.114, 0.95);
    pub const BG_INPUT: Color = Color::new(0.035, 0.049, 0.078, 1.0); // #090C14

    pub const BORDER_SUBTLE: Color = Color::new(0.58, 0.68, 0.84, 0.14);
    pub const BORDER_DEFAULT: Color = Color::new(0.58, 0.68, 0.84, 0.22);
    pub const BORDER_STRONG: Color = Color::new(0.64, 0.75, 0.90, 0.34);
    pub const BORDER_ACCENT: Color = Color::new(0.22, 0.74, 0.97, 0.78); // #38BDF8

    pub const ACCENT: Color = Color::new(0.22, 0.74, 0.97, 1.0); // #38BDF8
    pub const ACCENT_FILL: Color = Color::new(0.055, 0.48, 0.76, 0.92);
    pub const ACCENT_FILL_HOVER: Color = Color::new(0.08, 0.56, 0.86, 0.96);
    pub const ACCENT_SOFT: Color = Color::new(0.14, 0.62, 0.92, 0.24);

    pub const EMERALD: Color = Color::new(0.20, 0.83, 0.60, 1.0); // #34D399
    pub const EMERALD_FILL: Color = Color::new(0.06, 0.58, 0.40, 0.92);
    pub const EMERALD_FILL_HOVER: Color = Color::new(0.09, 0.68, 0.47, 0.96);

    pub const AMBER: Color = Color::new(0.98, 0.75, 0.14, 1.0); // #FBBF24
    pub const ROSE: Color = Color::new(0.96, 0.25, 0.37, 1.0); // #F43F5E
    pub const ROSE_FILL: Color = Color::new(0.72, 0.15, 0.24, 0.92);
    pub const ROSE_FILL_HOVER: Color = Color::new(0.84, 0.18, 0.28, 0.96);

    pub const TEXT_PRIMARY: Color = Color::new(0.955, 0.970, 0.992, 1.0);
    pub const TEXT_SECONDARY: Color = Color::new(0.62, 0.69, 0.79, 1.0);
    pub const TEXT_MUTED: Color = Color::new(0.39, 0.46, 0.57, 1.0);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    Secondary,
    Active,
    Primary,
    Emerald,
    Danger,
    Ghost,
}

#[derive(Default)]
pub struct StudioIcons {
    src_large: Option<image::RgbaImage>,
    src_medium: Option<image::RgbaImage>,
    src_micro: Option<image::RgbaImage>,
    cached: std::collections::HashMap<u32, Texture2D>,
    loaded: bool,
}

impl StudioIcons {
    pub fn ensure(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.src_large = Self::load_image("icon.png");
        self.src_medium = Self::load_image("icon_medium.png");
        self.src_micro = Self::load_image("icon_micro.png");
    }

    fn load_image(name: &str) -> Option<image::RgbaImage> {
        let bytes = crate::embedded_assets::read_asset(name)?;
        Some(image::load_from_memory(&bytes).ok()?.to_rgba8())
    }

    /// Downsample with premultiplied-alpha Lanczos3 so transparent rounded edges have
    /// crisp anti-aliasing and zero dark fringe at any DPI / logical size.
    fn resize_premul_aa(src: &image::RgbaImage, dst_size: u32) -> image::RgbaImage {
        if src.width() == dst_size && src.height() == dst_size {
            return src.clone();
        }
        let mut premul = image::RgbaImage::new(src.width(), src.height());
        for (p_src, p_dst) in src.pixels().zip(premul.pixels_mut()) {
            let a = p_src[3] as f32 / 255.0;
            p_dst[0] = (p_src[0] as f32 * a).round().clamp(0.0, 255.0) as u8;
            p_dst[1] = (p_src[1] as f32 * a).round().clamp(0.0, 255.0) as u8;
            p_dst[2] = (p_src[2] as f32 * a).round().clamp(0.0, 255.0) as u8;
            p_dst[3] = p_src[3];
        }
        let mut resized = image::imageops::resize(
            &premul,
            dst_size,
            dst_size,
            image::imageops::FilterType::Lanczos3,
        );
        for px in resized.pixels_mut() {
            let a = px[3];
            if a > 0 && a < 255 {
                let inv_a = 255.0 / a as f32;
                px[0] = (px[0] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
                px[1] = (px[1] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
                px[2] = (px[2] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
            }
        }
        resized
    }

    pub fn pick(&mut self, logical_px: f32, dpi: f32) -> Option<Texture2D> {
        let phys = (logical_px * dpi).round().clamp(12.0, 512.0) as u32;
        if let Some(&tex) = self.cached.get(&phys) {
            return Some(tex);
        }
        let src = if phys <= 28 {
            self.src_micro
                .as_ref()
                .or(self.src_medium.as_ref())
                .or(self.src_large.as_ref())
        } else if phys <= 68 {
            self.src_medium.as_ref().or(self.src_large.as_ref())
        } else {
            self.src_large.as_ref()
        }?;
        let aa = Self::resize_premul_aa(src, phys);
        let tex = Texture2D::from_rgba8(aa.width() as u16, aa.height() as u16, aa.as_raw());
        tex.set_filter(FilterMode::Linear);
        self.cached.insert(phys, tex);
        Some(tex)
    }
}

#[derive(Clone, Copy)]
pub struct StudioCtx {
    pub win_w: f32,
    pub win_h: f32,
    pub top: f32,
    pub dpi: f32,
    pub lw: f32,
    pub lh: f32,
    pub mx: f32,
    pub my: f32,
    pub clicked: bool,
    pub right_clicked: bool,
    pub down: bool,
    pub wheel_y: f32,
}

impl StudioCtx {
    pub fn new() -> Self {
        let win_w = screen_width().max(1.0);
        let win_h = screen_height().max(1.0);
        let dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);
        let (pmx, pmy) = mouse_position();
        let (_, wy) = mouse_wheel();
        Self {
            win_w,
            win_h,
            top: win_h / win_w,
            dpi,
            lw: win_w / dpi,
            lh: win_h / dpi,
            mx: pmx / dpi,
            my: pmy / dpi,
            clicked: is_mouse_button_pressed(MouseButton::Left),
            right_clicked: is_mouse_button_pressed(MouseButton::Right),
            down: is_mouse_button_down(MouseButton::Left),
            wheel_y: wy,
        }
    }

    #[inline]
    pub fn ux(&self, lx: f32) -> f32 {
        -1.0 + (lx * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn inv_ux(&self, ux_val: f32) -> f32 {
        ((ux_val + 1.0) * 0.5 * self.win_w) / self.dpi
    }

    #[inline]
    pub fn uy(&self, ly: f32) -> f32 {
        -self.top + (ly * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn us(&self, lv: f32) -> f32 {
        (lv * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn rect(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> Rect {
        Rect::new(self.ux(lx), self.uy(ly), self.us(lw), self.us(lh))
    }

    #[inline]
    pub fn tsz(&self, px: f32) -> f32 {
        ((px + 1.2) * self.dpi) / (0.04 * self.win_w)
    }

    #[inline]
    pub fn hovered(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> bool {
        self.mx >= lx && self.mx < lx + lw && self.my >= ly && self.my < ly + lh
    }

    /// Execute `f` clipped strictly to logical rectangle `(x, y, w, h)`.
    pub fn with_scissor<F: FnOnce(&mut Ui)>(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, f: F) {
        ui.scissor(self.rect(x, y, w, h), f);
    }

    pub fn fill(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, h), col);
    }

    pub fn stroke_box(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, t: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, t), col);
        ui.fill_rect(self.rect(x, y + h - t, w, t), col);
        ui.fill_rect(self.rect(x, y + t, t, (h - t * 2.0).max(0.0)), col);
        ui.fill_rect(self.rect(x + w - t, y + t, t, (h - t * 2.0).max(0.0)), col);
    }

    pub fn card(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, bg: Color, border: Color) {
        ui.fill_rect(self.rect(x, y, w, h), bg);
        self.stroke_box(ui, x, y, w, h, 1.0, border);
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, thick: f32, col: Color) {
        draw_line(
            self.ux(x0),
            self.uy(y0),
            self.ux(x1),
            self.uy(y1),
            self.us(thick),
            col,
        );
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, col: Color) {
        draw_circle(self.ux(cx), self.uy(cy), self.us(r), col);
    }

    pub fn circle_lines(&self, cx: f32, cy: f32, r: f32, thick: f32, col: Color) {
        draw_circle_lines(self.ux(cx), self.uy(cy), self.us(r), self.us(thick), col);
    }

    pub fn diag_cross(&self, ui: &mut Ui, cx: f32, cy: f32, half: f32, thick: f32, col: Color) {
        let ht = thick * 0.5 * 0.7071;
        let seg = |ui: &mut Ui, x0: f32, y0: f32, x1: f32, y1: f32, nx: f32, ny: f32| {
            let mut b = ui.builder(col);
            b.add(self.ux(x0 - nx), self.uy(y0 - ny));
            b.add(self.ux(x0 + nx), self.uy(y0 + ny));
            b.add(self.ux(x1 + nx), self.uy(y1 + ny));
            b.add(self.ux(x1 - nx), self.uy(y1 - ny));
            b.triangle(0, 1, 2);
            b.triangle(0, 2, 3);
            b.commit();
        };
        seg(ui, cx - half, cy - half, cx + half, cy + half, -ht, ht);
        seg(ui, cx + half, cy - half, cx - half, cy + half, ht, ht);
    }

    pub fn section_header(&self, ui: &mut Ui, x: f32, cy: f32, w: f32, title: &str, right_tag: &str) {
        // Clean vertical 3px studio accent bar
        self.fill(ui, x, cy - 6.5, 2.8, 13.0, StudioTheme::ACCENT);
        ui.text(title)
            .pos(self.ux(x + 9.5), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(12.5))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        if !right_tag.is_empty() {
            ui.text(right_tag)
                .pos(self.ux(x + w), self.uy(cy))
                .anchor(1.0, 0.5)
                .no_baseline()
                .size(self.tsz(10.5))
                .color(StudioTheme::TEXT_MUTED)
                .draw_using(&CODE_FONT);
        }
    }

    pub fn pill_badge(&self, ui: &mut Ui, x: f32, cy: f32, label: &str, fg: Color, bg: Color, border: Color, code: bool) -> f32 {
        let sz = self.tsz(10.8);
        let m = if code {
            ui.text(label).size(sz).no_baseline().measure_using(&CODE_FONT)
        } else {
            ui.text(label).size(sz).no_baseline().measure_using(&BOLD_FONT)
        };
        let text_w = (m.w / (2.0 / self.win_w)) / self.dpi;
        let w = (text_w + 16.0).max(34.0);
        let h = 20.0;
        self.card(ui, x, cy - h * 0.5, w, h, bg, border);
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(cy))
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

    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
    ) -> bool {
        self.button_inner(ui, x, y, w, h, label, style, enabled, font_px, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn code_button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
    ) -> bool {
        self.button_inner(ui, x, y, w, h, label, style, enabled, font_px, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn button_inner(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
        use_code: bool,
    ) -> bool {
        let hov = enabled && self.hovered(x, y, w, h);
        let (bg, border, fg) = if !enabled {
            (
                Color::new(0.055, 0.072, 0.105, 0.72),
                Color::new(0.45, 0.55, 0.70, 0.10),
                StudioTheme::TEXT_MUTED,
            )
        } else {
            match style {
                BtnStyle::Primary => (
                    if hov { StudioTheme::ACCENT_FILL_HOVER } else { StudioTheme::ACCENT_FILL },
                    StudioTheme::BORDER_ACCENT,
                    WHITE,
                ),
                BtnStyle::Active => (
                    if hov {
                        Color::new(0.11, 0.38, 0.62, 0.85)
                    } else {
                        Color::new(0.09, 0.31, 0.52, 0.78)
                    },
                    Color::new(0.32, 0.76, 0.98, 0.68),
                    StudioTheme::TEXT_PRIMARY,
                ),
                BtnStyle::Emerald => (
                    if hov { StudioTheme::EMERALD_FILL_HOVER } else { StudioTheme::EMERALD_FILL },
                    Color::new(0.36, 0.92, 0.68, 0.68),
                    WHITE,
                ),
                BtnStyle::Danger => (
                    if hov { StudioTheme::ROSE_FILL_HOVER } else { StudioTheme::ROSE_FILL },
                    Color::new(0.98, 0.45, 0.54, 0.68),
                    WHITE,
                ),
                BtnStyle::Ghost => (
                    if hov {
                        Color::new(1.0, 1.0, 1.0, 0.07)
                    } else {
                        Color::new(0.0, 0.0, 0.0, 0.0)
                    },
                    if hov { StudioTheme::BORDER_DEFAULT } else { Color::new(0.0, 0.0, 0.0, 0.0) },
                    if hov { StudioTheme::TEXT_PRIMARY } else { StudioTheme::TEXT_SECONDARY },
                ),
                BtnStyle::Secondary => (
                    if hov {
                        Color::new(0.11, 0.15, 0.22, 0.96)
                    } else {
                        Color::new(0.075, 0.102, 0.154, 0.92)
                    },
                    if hov { StudioTheme::BORDER_STRONG } else { StudioTheme::BORDER_DEFAULT },
                    StudioTheme::TEXT_PRIMARY,
                ),
            }
        };
        if bg.a > 0.001 || border.a > 0.001 {
            self.card(ui, x, y, w, h, bg, border);
            if enabled && style != BtnStyle::Ghost {
                // Subtle top specular highlight hairline
                self.fill(ui, x + 1.0, y + 1.0, (w - 2.0).max(0.0), 1.0, Color::new(1.0, 1.0, 1.0, 0.06));
            }
        }
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(y + h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(self.us((w - 10.0).max(8.0)))
            .size(self.tsz(font_px))
            .color(fg);
        if use_code {
            tb.draw_using(&CODE_FONT);
        } else if matches!(style, BtnStyle::Primary | BtnStyle::Emerald | BtnStyle::Danger | BtnStyle::Active) {
            tb.draw_using(&BOLD_FONT);
        } else {
            tb.draw();
        }
        hov && self.clicked
    }

    /// Unified frameless window titlebar for `PLP`, `PLD`, `PLH`, and `PLR`.
    /// Returns `true` if `"返回导播台"` was clicked (when `standalone == false`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_window_titlebar(
        &self,
        ui: &mut Ui,
        icons: &mut StudioIcons,
        title: &str,
        role_code: &str,
        subtitle: Option<(&str, Color)>,
        status_pill: Option<(&str, Color, Color, Color)>,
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
        let right_reserved = if standalone {
            if has_right_captions {
                STUDIO_CAPTION_W * cap_count
            } else {
                0.0
            }
        } else {
            116.0
        };

        if standalone {
            #[cfg(any(
                target_os = "windows",
                target_os = "macos",
                all(target_os = "linux", not(target_env = "ohos"))
            ))]
            miniquad::native::custom_chrome::set_metrics(
                (STUDIO_TITLEBAR_H * self.dpi).round() as i32,
                (right_reserved * self.dpi).round() as i32,
            );
        }

        self.fill(ui, 0.0, 0.0, self.lw, STUDIO_TITLEBAR_H, StudioTheme::BG_TITLEBAR);
        self.fill(
            ui,
            0.0,
            STUDIO_TITLEBAR_H - 1.0,
            self.lw,
            1.0,
            StudioTheme::BORDER_SUBTLE,
        );

        let cy = (STUDIO_TITLEBAR_H - 1.0) * 0.5;
        let mut x = if standalone && cfg!(target_os = "macos") {
            76.0
        } else {
            12.0
        };

        if let Some(icon) = icons.pick(18.0, self.dpi) {
            let ir = self.rect(x, cy - 9.0, 18.0, 18.0);
            ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
            x += 25.0;
        }

        let tr = ui
            .text(title)
            .pos(self.ux(x), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(13.8))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        x = self.inv_ux(tr.right()) + 9.0;

        if !role_code.is_empty() {
            let bw = self.pill_badge(
                ui,
                x,
                cy,
                role_code,
                StudioTheme::ACCENT,
                Color::new(0.08, 0.28, 0.44, 0.45),
                Color::new(0.22, 0.74, 0.97, 0.42),
                true,
            );
            x += bw + 10.0;
        }

        if let Some((pill_txt, fg, bg, border)) = status_pill {
            if x + 120.0 < self.lw - right_reserved {
                let bw = self.pill_badge(ui, x, cy, pill_txt, fg, bg, border, true);
                x += bw + 12.0;
            }
        }

        if let Some((sub, col)) = subtitle {
            let avail = self.lw - right_reserved - x - 14.0;
            if avail > 60.0 {
                ui.text(sub)
                    .pos(self.ux(x), self.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(self.us(avail))
                    .size(self.tsz(12.2))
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
                let h = STUDIO_TITLEBAR_H - 1.0;
                let bx_cls = self.lw - STUDIO_CAPTION_W;
                let bx_max = if allow_maximize {
                    Some(bx_cls - STUDIO_CAPTION_W)
                } else {
                    None
                };
                let bx_min = bx_max.unwrap_or(bx_cls) - STUDIO_CAPTION_W;

                // Minimize
                let hov_min = self.hovered(bx_min, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                if hov_min {
                    self.fill(ui, bx_min, 0.0, STUDIO_CAPTION_W, h, Color::new(1.0, 1.0, 1.0, 0.08));
                    if self.clicked {
                        miniquad::native::custom_chrome::minimize();
                    }
                }
                let ico_col = Color::new(0.88, 0.92, 0.98, 0.92);
                self.fill(
                    ui,
                    bx_min + STUDIO_CAPTION_W * 0.5 - 5.0,
                    cy - 0.6,
                    10.0,
                    1.25,
                    ico_col,
                );

                // Maximize / Restore
                if let Some(bmax) = bx_max {
                    let hov_max = self.hovered(bmax, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                    if hov_max {
                        self.fill(ui, bmax, 0.0, STUDIO_CAPTION_W, h, Color::new(1.0, 1.0, 1.0, 0.08));
                        if self.clicked {
                            miniquad::native::custom_chrome::toggle_maximize();
                        }
                    }
                    let is_max = miniquad::native::custom_chrome::is_maximized();
                    let mcx = bmax + STUDIO_CAPTION_W * 0.5;
                    if is_max {
                        self.stroke_box(
                            ui,
                            mcx - 3.0,
                            cy - 5.0,
                            8.0,
                            8.0,
                            1.15,
                            Color::new(0.82, 0.88, 0.96, 0.78),
                        );
                        self.fill(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, StudioTheme::BG_TITLEBAR);
                        self.stroke_box(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, 1.2, ico_col);
                    } else {
                        self.stroke_box(ui, mcx - 5.0, cy - 5.0, 10.0, 10.0, 1.2, ico_col);
                    }
                }

                // Close
                let hov_cls = self.hovered(bx_cls, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                if hov_cls {
                    self.fill(
                        ui,
                        bx_cls,
                        0.0,
                        STUDIO_CAPTION_W,
                        h,
                        Color::from_rgba(232, 17, 35, 240),
                    );
                    if self.clicked {
                        miniquad::native::custom_chrome::close();
                    }
                }
                let ccx = bx_cls + STUDIO_CAPTION_W * 0.5;
                self.diag_cross(ui, ccx, cy, 4.6, 1.35, if hov_cls { WHITE } else { ico_col });
            }
        } else if self.button(
            ui,
            self.lw - 108.0,
            5.0,
            98.0,
            25.0,
            "← 返回导播台",
            BtnStyle::Secondary,
            true,
            11.5,
        ) {
            back_clicked = true;
        }

        back_clicked
    }
}

/// Format seconds into `MM:SS.mmm` with millisecond precision (supports negative pre-roll times).
pub fn format_time_ms(sec: f64) -> String {
    if !sec.is_finite() {
        return "00:00.000".to_string();
    }
    let neg = sec < 0.0;
    let total_ms = (sec.abs() * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let m = total_s / 60;
    let s = total_s % 60;
    if neg && total_ms > 0 {
        format!("-{m:02}:{s:02}.{ms:03}")
    } else {
        format!("{m:02}:{s:02}.{ms:03}")
    }
}

/// Non-linear playback speed curve mapping slider normalized `u in [0.0, 1.0]` <-> `speed in [0.05, 3.00]`:
/// - `u = 0.00` -> `0.05×`
/// - `u = 0.50` -> `1.00×` (exact center!)
/// - `u = 1.00` -> `3.00×`
/// Left half `[0.0..0.5]` uses a smooth quadratic curve (`0.05 + 0.95 * (2u)^1.65`) giving extra resolution
/// in slow-motion (`0.05×..0.50×`), right half `[0.5..1.0]` maps `1.00 + 2.00 * (2u - 1)^1.35`.
pub fn slider_to_nonlinear_speed(u: f32) -> f64 {
    let u = u.clamp(0.0, 1.0) as f64;
    let raw = if u <= 0.5 {
        let t = u * 2.0;
        0.05 + 0.95 * t.powf(1.65)
    } else {
        let t = (u - 0.5) * 2.0;
        1.0 + 2.0 * t.powf(1.35)
    };
    // Subtle magnetic snap to key canonical speeds when dragging within ±0.014 slider units
    for &anchor in &[0.10, 0.25, 0.50, 0.75, 1.00, 1.25, 1.50, 2.00, 3.00] {
        let au = nonlinear_speed_to_slider(anchor) as f64;
        if (u - au).abs() < 0.011 {
            return anchor;
        }
    }
    (raw * 100.0).round() / 100.0
}

pub fn nonlinear_speed_to_slider(speed: f64) -> f32 {
    let s = speed.clamp(0.05, 3.00);
    if s <= 1.0 {
        let t = ((s - 0.05) / 0.95).clamp(0.0, 1.0).powf(1.0 / 1.65);
        (t * 0.5) as f32
    } else {
        let t = ((s - 1.0) / 2.0).clamp(0.0, 1.0).powf(1.0 / 1.35);
        (0.5 + t * 0.5) as f32
    }
}

/// Cross-platform Studio Splash Screen shown from Frame 0 before assets/fonts/scenes finish loading.
/// Eliminates the hollow/transparent window pause on Windows, macOS, and Linux across PLP / PLD / PLH / PLR.
pub struct StudioSplash {
    title: &'static str,
    fallback_icon: Texture2D,
    icons: StudioIcons,
    started_at: std::time::Instant,
}

impl StudioSplash {
    /// Create a splash screen using raw 64x64 RGBA icon bytes (`icon/big`) so Frame 0 can render
    /// immediately before `zstd` asset decompression or TTF font loading begins.
    pub fn new(title: &'static str, _role_code: &'static str, raw_rgba_64: &[u8]) -> Self {
        let fallback_icon = if raw_rgba_64.len() == 64 * 64 * 4 {
            let tex = Texture2D::from_rgba8(64, 64, raw_rgba_64);
            tex.set_filter(FilterMode::Linear);
            tex
        } else {
            Texture2D::from_rgba8(1, 1, &[0, 0, 0, 0])
        };
        Self {
            title,
            fallback_icon,
            icons: StudioIcons::default(),
            started_at: std::time::Instant::now(),
        }
    }

    /// Upgrade the splash logo to the full anti-aliased `StudioIcons` once embedded assets are unpacked.
    pub fn upgrade_icons(&mut self) {
        self.icons.ensure();
    }

    /// Render one splash frame. Works both BEFORE fonts are loaded (`painter: None`) and AFTER (`painter: Some(...)`).
    pub fn render_frame(
        &mut self,
        painter: Option<&mut crate::ui::TextPainter>,
        progress: f32,
        status: &str,
    ) {
        let ctx = StudioCtx::new();
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let compact = ctx.lw < 500.0 || ctx.lh < 360.0;

        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (STUDIO_TITLEBAR_H * ctx.dpi).round() as i32,
            0,
        );

        let cam = Camera2D {
            zoom: vec2(1.0, -ctx.win_w / ctx.win_h),
            ..Default::default()
        };
        set_camera(&cam);
        clear_background(StudioTheme::BG_APP);

        let cx = ctx.lw * 0.5;
        let cy = ctx.lh * 0.5;

        // Subtle top studio accent hairline
        draw_rectangle(
            ctx.ux(0.0),
            ctx.uy(0.0),
            ctx.us(ctx.lw),
            ctx.us(2.0),
            Color::new(0.22, 0.74, 0.97, 0.45),
        );
        let logo_sz = if compact { 46.0 } else { 64.0 };
        let logo_cy = cy - if compact { 26.0 } else { 38.0 };

        let tex = self
            .icons
            .pick(logo_sz, ctx.dpi)
            .unwrap_or(self.fallback_icon);
        draw_texture_ex(
            tex,
            ctx.ux(cx - logo_sz * 0.5),
            ctx.uy(logo_cy - logo_sz * 0.5),
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(ctx.us(logo_sz), ctx.us(logo_sz))),
                ..Default::default()
            },
        );

        // Progress track + animated shimmer bar
        let bar_w = if compact {
            (ctx.lw - 72.0).clamp(140.0, 240.0)
        } else {
            280.0
        };
        let bar_h = 4.0;
        let bar_x = cx - bar_w * 0.5;
        let bar_y = cy + if compact { 32.0 } else { 44.0 };
        draw_rectangle(
            ctx.ux(bar_x),
            ctx.uy(bar_y),
            ctx.us(bar_w),
            ctx.us(bar_h),
            Color::new(0.58, 0.68, 0.84, 0.16),
        );
        let p = progress.clamp(0.0, 1.0);
        if p > 0.001 {
            draw_rectangle(
                ctx.ux(bar_x),
                ctx.uy(bar_y),
                ctx.us(bar_w * p),
                ctx.us(bar_h),
                StudioTheme::ACCENT,
            );
        }
        // Moving specular sweep along track while loading
        let sweep_w = bar_w * 0.28;
        let sweep_u = (elapsed * 1.15) % 1.4 - 0.2;
        let sx0 = (bar_x + bar_w * sweep_u).max(bar_x);
        let sx1 = (bar_x + bar_w * sweep_u + sweep_w).min(bar_x + bar_w);
        if sx1 > sx0 {
            draw_rectangle(
                ctx.ux(sx0),
                ctx.uy(bar_y),
                ctx.us(sx1 - sx0),
                ctx.us(bar_h),
                Color::new(0.75, 0.94, 1.0, 0.45),
            );
        }

        // Draw crisp centered title and live status text once fonts are available
        if let Some(tp) = painter {
            let mut ui = Ui::new(tp, None);
            let title_y = logo_cy + logo_sz * 0.5 + if compact { 20.0 } else { 26.0 };
            let title_px = if compact { 15.0 } else { 19.0 };
            ui.text(self.title)
                .pos(ctx.ux(cx), ctx.uy(title_y))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(title_px))
                .color(StudioTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);

            if !status.is_empty() {
                ui.text(status)
                    .pos(ctx.ux(cx), ctx.uy(bar_y + 18.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(if compact { 10.2 } else { 11.2 }))
                    .color(StudioTheme::TEXT_SECONDARY)
                    .draw();
            }
        }
    }
}

/// Unified async Studio bootstrap:
/// 1. Paints Frame 0 of the Splash Screen immediately (eliminating transparent/hollow startup delay).
/// 2. Decompresses `embedded_assets_zst` on a background thread while animating the Splash Screen.
/// 3. Loads PhiLive fonts and upgrades the Splash Screen with crisp typography & AA icon.
#[cfg(any(feature = "server", feature = "player"))]
pub async fn boot_studio_with_splash(
    title: &'static str,
    role_code: &'static str,
    raw_rgba_64: &[u8],
    embedded_assets_zst: &'static [u8],
) -> anyhow::Result<(crate::ui::TextPainter, StudioSplash)> {
    let mut splash = StudioSplash::new(title, role_code, raw_rgba_64);
    splash.render_frame(None, 0.08, "");
    next_frame().await;

    // Decompress zstd asset pack off the UI thread so the Splash animates smoothly
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let res = zstd::stream::decode_all(embedded_assets_zst).ok();
        let _ = tx.send(res);
    });
    let mut prog = 0.12f32;
    loop {
        match rx.try_recv() {
            Ok(Some(raw)) => {
                crate::embedded_assets::register_embedded_pack(raw);
                break;
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                prog = (prog + 0.015).min(0.45);
                splash.render_frame(None, prog, "");
                next_frame().await;
            }
        }
    }

    splash.upgrade_icons();
    splash.render_frame(None, 0.52, "");
    next_frame().await;

    crate::core::init_assets();
    let (mut painter, _) = crate::core::load_philive_fonts().await?;
    splash.render_frame(Some(&mut painter), 0.78, "正在初始化工作区...");
    next_frame().await;

    Ok((painter, splash))
}
