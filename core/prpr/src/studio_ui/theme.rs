//! Studio dark-theme color tokens, button styles, and icon cache.

#[allow(unused_imports)]
use super::*;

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

    pub(super) fn load_image(name: &str) -> Option<image::RgbaImage> {
        let bytes = crate::embedded_assets::read_asset(name)?;
        Some(image::load_from_memory(&bytes).ok()?.to_rgba8())
    }

    /// Downsample with premultiplied-alpha Lanczos3 so transparent rounded edges have
    /// crisp anti-aliasing and zero dark fringe at any DPI / logical size.
    pub(super) fn resize_premul_aa(src: &image::RgbaImage, dst_size: u32) -> image::RgbaImage {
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

