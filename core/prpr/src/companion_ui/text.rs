//! Font loading, CJK fallback, glyph caching, and software text rasterization.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontRole {
    /// `google_sans_flex_display.ttf` — geometric display numerals & hero counters
    Phigros,
    /// `google_sans_flex_bold.ttf` — section headers & song titles
    Bold,
    /// `google_sans_flex_regular.ttf` + `noto_sc_regular.ttf` — regular UI text
    Regular,
    /// `google_sans_code.ttf` — monospaced telemetry, timestamps, & command badges
    Code,
}

pub(super) struct FontSet {
    pub(super) pgr: Option<FontArc>,
    pub(super) bold: Option<FontArc>,
    pub(super) reg: Option<FontArc>,
    pub(super) code: Option<FontArc>,
    pub(super) cjk_bold: Option<FontArc>,
    pub(super) cjk_reg: Option<FontArc>,
}

/// Returns true for Chinese / CJK ideographs, radicals, kana, and fullwidth CJK punctuation
/// so Western characters stay in `Google Sans Flex` / `Google Sans Code`
/// while CJK characters render in `Noto Sans SC`.
#[inline]
pub fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2E80..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFEE
            | 0x20000..=0x2FA1F
    )
}

#[derive(Clone)]
pub(super) struct RasterGlyph {
    pub(super) dx: i32,
    pub(super) dy: i32,
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) alpha: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct GlyphKey {
    pub(super) font_slot: u8,
    pub(super) px_tenths: u32,
    pub(super) ch: char,
    pub(super) sub_x: u8, // 0..4 quarter-pixel subpixel bin
}

pub(super) static FONTS: OnceCell<FontSet> = OnceCell::new();

pub(super) fn load_asset_bytes(name: &str) -> Option<Vec<u8>> {
    crate::embedded_assets::read_asset(name)
}

pub(super) fn fonts() -> &'static FontSet {
    FONTS.get_or_init(|| {
        let reg = load_asset_bytes("google_sans_flex_regular.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok());
        let bold = load_asset_bytes("google_sans_flex_bold.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .or_else(|| reg.clone());
        let pgr = load_asset_bytes("google_sans_flex_display.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .or_else(|| bold.clone());
        let code = load_asset_bytes("google_sans_code.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .or_else(|| reg.clone());
        let cjk_reg = load_asset_bytes("noto_sc_regular.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .or_else(|| reg.clone());
        let cjk_bold = load_asset_bytes("noto_sc_bold.ttf")
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .or_else(|| cjk_reg.clone());
        FontSet {
            pgr,
            bold,
            reg,
            code,
            cjk_bold,
            cjk_reg,
        }
    })
}

pub(super) fn pick_font_for_char(fs: &'static FontSet, role: FontRole, ch: char) -> Option<(u8, &'static FontArc)> {
    if is_cjk_char(ch) {
        let preferred_cjk = match role {
            FontRole::Phigros | FontRole::Bold => [
                fs.cjk_bold.as_ref().map(|f| (3u8, f)),
                fs.cjk_reg.as_ref().map(|f| (4u8, f)),
                fs.reg.as_ref().map(|f| (2u8, f)),
            ],
            FontRole::Regular | FontRole::Code => [
                fs.cjk_reg.as_ref().map(|f| (4u8, f)),
                fs.cjk_bold.as_ref().map(|f| (3u8, f)),
                fs.reg.as_ref().map(|f| (2u8, f)),
            ],
        };
        for cand in preferred_cjk.into_iter().flatten() {
            if cand.1.glyph_id(ch).0 != 0 {
                return Some(cand);
            }
        }
    }

    let primary = match role {
        FontRole::Phigros => fs.pgr.as_ref().map(|f| (0u8, f)),
        FontRole::Bold => fs.bold.as_ref().map(|f| (1u8, f)),
        FontRole::Regular => fs.reg.as_ref().map(|f| (2u8, f)),
        FontRole::Code => fs.code.as_ref().map(|f| (5u8, f)),
    };
    if let Some((slot, f)) = primary {
        if f.glyph_id(ch).0 != 0 {
            return Some((slot, f));
        }
    }
    if let Some(f) = fs.bold.as_ref() {
        if role == FontRole::Phigros && f.glyph_id(ch).0 != 0 {
            return Some((1u8, f));
        }
    }
    if let Some(f) = fs.reg.as_ref() {
        if f.glyph_id(ch).0 != 0 {
            return Some((2u8, f));
        }
    }
    if let Some(f) = fs.cjk_reg.as_ref() {
        if f.glyph_id(ch).0 != 0 {
            return Some((4u8, f));
        }
    }
    primary
}

thread_local! {
    static GLYPH_CACHE: std::cell::RefCell<LruCache<GlyphKey, Option<RasterGlyph>>> =
        std::cell::RefCell::new(LruCache::new(NonZeroUsize::new(4096).unwrap()));
}

pub(super) fn get_raster_glyph(slot: u8, font: &FontArc, px: f32, ch: char, frac_x: f32) -> Option<RasterGlyph> {
    let px_tenths = (px * 10.0).round().max(10.0) as u32;
    let sub_x = ((frac_x.rem_euclid(1.0) * 4.0).floor() as u8).min(3);
    let key = GlyphKey {
        font_slot: slot,
        px_tenths,
        ch,
        sub_x,
    };
    GLYPH_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
        let scale = PxScale::from(px_tenths as f32 / 10.0);
        let gid = font.glyph_id(ch);
        let glyph = gid.with_scale_and_position(scale, point(sub_x as f32 * 0.25, 0.0));
        let raster = font.outline_glyph(glyph).map(|outlined| {
            let bb = outlined.px_bounds();
            let w = (bb.width().ceil() as u32).max(1);
            let h = (bb.height().ceil() as u32).max(1);
            let mut alpha = vec![0u8; (w * h) as usize];
            outlined.draw(|gx, gy, cov| {
                if gx < w && gy < h {
                    // Slight gamma lift (cov^0.88) keeps dark-background light text crisp and legible
                    let lifted = cov.clamp(0.0, 1.0).powf(0.90);
                    alpha[(gy * w + gx) as usize] = (lifted * 255.0).round() as u8;
                }
            });
            RasterGlyph {
                dx: bb.min.x.floor() as i32,
                dy: bb.min.y.floor() as i32,
                w,
                h,
                alpha,
            }
        });
        cache.put(key, raster.clone());
        raster
    })
}

#[inline]
pub(super) fn char_advance(fs: &'static FontSet, role: FontRole, px: f32, ch: char, tabular_nums: bool) -> f32 {
    let measure_ch = if tabular_nums && ch.is_ascii_digit() { '0' } else { ch };
    let Some((_, font)) = pick_font_for_char(fs, role, measure_ch) else {
        return px * 0.5;
    };
    let sf = font.as_scaled(PxScale::from(px));
    sf.h_advance(font.glyph_id(measure_ch))
}

pub fn measure_text_px(role: FontRole, px: f32, text: &str, tabular_nums: bool) -> f32 {
    let fs = fonts();
    let mut w = 0.0f32;
    let mut prev: Option<(u8, char)> = None;
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        if !tabular_nums {
            if let (Some((pslot, pch)), Some((cslot, font))) = (prev, pick_font_for_char(fs, role, ch)) {
                if pslot == cslot {
                    let sf = font.as_scaled(PxScale::from(px));
                    w += sf.kern(font.glyph_id(pch), font.glyph_id(ch));
                }
            }
        }
        let slot = pick_font_for_char(fs, role, ch).map(|(s, _)| s).unwrap_or(0);
        w += char_advance(fs, role, px, ch, tabular_nums);
        prev = Some((slot, ch));
    }
    w
}

pub fn ellipsize_text(role: FontRole, px: f32, text: &str, max_w: f32, tabular_nums: bool) -> String {
    if max_w <= 4.0 {
        return String::new();
    }
    if measure_text_px(role, px, text, tabular_nums) <= max_w {
        return text.to_string();
    }
    let dots = "…";
    let dots_w = measure_text_px(role, px, dots, false);
    if dots_w >= max_w {
        return String::new();
    }
    let budget = max_w - dots_w;
    let fs = fonts();
    let mut acc = 0.0f32;
    let mut out = String::new();
    for ch in text.chars() {
        let adv = char_advance(fs, role, px, ch, tabular_nums);
        if acc + adv > budget {
            break;
        }
        acc += adv;
        out.push(ch);
    }
    out.push('…');
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_glyph(
    buf: &mut [u8],
    bw: i32,
    bh: i32,
    g: &RasterGlyph,
    ox: i32,
    oy: i32,
    cr: u8,
    cg: u8,
    cb: u8,
    ca: u8,
) {
    if ca == 0 {
        return;
    }
    let gw = g.w as i32;
    let gh = g.h as i32;
    let x0 = ox.max(0);
    let y0 = oy.max(0);
    let x1 = (ox + gw).min(bw);
    let y1 = (oy + gh).min(bh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let stride = bw as usize * 4;
    let ca_u = ca as u32;
    for py in y0..y1 {
        let gy = (py - oy) as usize;
        let grow = gy * g.w as usize;
        let brow = py as usize * stride;
        for px in x0..x1 {
            let gx = (px - ox) as usize;
            let cov = g.alpha[grow + gx] as u32;
            if cov == 0 {
                continue;
            }
            let a = (cov * ca_u + 127) / 255;
            let ia = 255 - a;
            let di = brow + px as usize * 4;
            buf[di] = ((buf[di] as u32 * ia + cb as u32 * a) >> 8) as u8;
            buf[di + 1] = ((buf[di + 1] as u32 * ia + cg as u32 * a) >> 8) as u8;
            buf[di + 2] = ((buf[di + 2] as u32 * ia + cr as u32 * a) >> 8) as u8;
            buf[di + 3] = 255;
        }
    }
}

/// Renders anti-aliased text vertically centered around `cy`, starting at `x` (left-aligned),
/// with a subtle soft drop shadow (`shadow = true`) and optional tabular digit spacing.
/// Returns the horizontal advance width in pixels.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_line(
    buf: &mut [u8],
    bw: i32,
    bh: i32,
    role: FontRole,
    px: f32,
    x: f32,
    cy: f32,
    text: &str,
    rgba: (u8, u8, u8, u8),
    tabular_nums: bool,
    shadow: bool,
) -> f32 {
    if text.is_empty() || rgba.3 == 0 {
        return 0.0;
    }
    let fs = fonts();
    let ref_font = match role {
        FontRole::Phigros => fs.pgr.as_ref().or(fs.bold.as_ref()).or(fs.reg.as_ref()),
        FontRole::Bold => fs.bold.as_ref().or(fs.reg.as_ref()),
        FontRole::Regular => fs.reg.as_ref(),
        FontRole::Code => fs.code.as_ref().or(fs.reg.as_ref()),
    };
    let Some(base_font) = ref_font else {
        return 0.0;
    };
    let base_sf = base_font.as_scaled(PxScale::from(px));
    // Visual vertical center: baseline sits below cy by half of (ascent + descent)
    let baseline_y = cy + (base_sf.ascent() + base_sf.descent()) * 0.46;

    let mut pen_x = x;
    let mut prev: Option<(u8, char)> = None;
    let shadow_off = (px * 0.045).round().clamp(1.0, 3.0) as i32;
    let shadow_a = ((rgba.3 as u32 * 135) / 255) as u8;

    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        let Some((slot, font)) = pick_font_for_char(fs, role, ch) else {
            pen_x += px * 0.4;
            continue;
        };
        let sf = font.as_scaled(PxScale::from(px));
        if !tabular_nums {
            if let Some((pslot, pch)) = prev {
                if pslot == slot {
                    pen_x += sf.kern(font.glyph_id(pch), font.glyph_id(ch));
                }
            }
        }
        let slot_adv = if tabular_nums && ch.is_ascii_digit() {
            sf.h_advance(font.glyph_id('0'))
        } else {
            sf.h_advance(font.glyph_id(ch))
        };
        let actual_adv = sf.h_advance(font.glyph_id(ch));
        let glyph_x = if tabular_nums && ch.is_ascii_digit() {
            pen_x + (slot_adv - actual_adv) * 0.5
        } else {
            pen_x
        };

        let ix = glyph_x.floor() as i32;
        let frac = glyph_x - ix as f32;
        let iy = baseline_y.round() as i32;

        if let Some(rg) = get_raster_glyph(slot, font, px, ch, frac) {
            if shadow {
                blit_glyph(
                    buf,
                    bw,
                    bh,
                    &rg,
                    ix + rg.dx + shadow_off,
                    iy + rg.dy + shadow_off,
                    4,
                    7,
                    14,
                    shadow_a,
                );
            }
            blit_glyph(buf, bw, bh, &rg, ix + rg.dx, iy + rg.dy, rgba.0, rgba.1, rgba.2, rgba.3);
        }

        pen_x += slot_adv;
        prev = Some((slot, ch));
    }
    pen_x - x
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_right(
    buf: &mut [u8],
    bw: i32,
    bh: i32,
    role: FontRole,
    px: f32,
    right_x: f32,
    cy: f32,
    text: &str,
    rgba: (u8, u8, u8, u8),
    tabular_nums: bool,
    shadow: bool,
) -> f32 {
    let w = measure_text_px(role, px, text, tabular_nums);
    draw_text_line(buf, bw, bh, role, px, right_x - w, cy, text, rgba, tabular_nums, shadow);
    w
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_center(
    buf: &mut [u8],
    bw: i32,
    bh: i32,
    role: FontRole,
    px: f32,
    cx: f32,
    cy: f32,
    text: &str,
    rgba: (u8, u8, u8, u8),
    tabular_nums: bool,
    shadow: bool,
) -> f32 {
    let w = measure_text_px(role, px, text, tabular_nums);
    draw_text_line(buf, bw, bh, role, px, cx - w * 0.5, cy, text, rgba, tabular_nums, shadow);
    w
}

