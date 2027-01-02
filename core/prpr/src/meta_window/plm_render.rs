//! Software rasterizer and offscreen worker for PhiLive Meta (`PLM`).

use super::*;
use crate::companion_ui::{
    aa_circle, blend_rect, blit_bgra_scaled, downsample_2x_bgra,
    draw_text_center, draw_text_line, draw_text_right, ellipsize_text, is_artwork_active,
    measure_text_px, sample_shared_canvas_bgra, shared_artwork_version, FontRole,
};
use std::hash::{Hash, Hasher};

pub(super) struct HitRow {
    pub(super) y0: i32, // 1x logical window coordinates (0..1760)
    pub(super) y1: i32,
    pub(super) slot: u8,
    pub(super) peer_ip: String,
}

static CLICK_ROWS: OnceCell<Mutex<Vec<HitRow>>> = OnceCell::new();

pub(super) fn click_rows() -> &'static Mutex<Vec<HitRow>> {
    CLICK_ROWS.get_or_init(|| Mutex::new(Vec::new()))
}

pub(super) struct PlmRasterizer {
    pub(super) hi_w: i32,
    pub(super) hi_h: i32,
    pub(super) hi_buf: Vec<u8>,
    pub(super) bg_ver: u64,
    pub(super) bg_pixels: Vec<u8>,
    pub(super) thumb: Option<(u32, u32, Vec<u8>)>,
    pub(super) last_digest: u64,
}

impl PlmRasterizer {
    pub(super) fn new() -> Self {
        Self {
            hi_w: 0,
            hi_h: 0,
            hi_buf: Vec::new(),
            bg_ver: u64::MAX,
            bg_pixels: Vec::new(),
            thumb: None,
            last_digest: 0,
        }
    }

    pub(super) fn ensure_size(&mut self, w: i32, h: i32) {
        if self.hi_w != w || self.hi_h != h || self.hi_buf.len() != (w * h * 4) as usize {
            self.hi_w = w;
            self.hi_h = h;
            self.hi_buf.resize((w * h * 4) as usize, 0);
            self.bg_ver = u64::MAX;
            self.last_digest = 0;
        }
    }
}

pub(super) fn compute_state_digest() -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    shared_artwork_version().hash(&mut h);
    crate::spout_out::broadcast_layout_version().hash(&mut h);
    is_artwork_active().hash(&mut h);
    FEED_REVISION.load(Ordering::Relaxed).hash(&mut h);
    crate::bili_open::status_snapshot().short_plm_tag().hash(&mut h);
    let t_mode = crate::mirror::host_tournament_mode();
    t_mode.hash(&mut h);
    if t_mode {
        crate::mirror::get_active_hub_slot().hash(&mut h);
        crate::mirror::get_host_tournament_chart_name().hash(&mut h);
        let msum = crate::tournament::get_match_summary();
        (msum.format as u8).hash(&mut h);
        msum.red_wins.hash(&mut h);
        msum.blue_wins.hash(&mut h);
        msum.red_name.hash(&mut h);
        msum.blue_name.hash(&mut h);
        (msum.view_mode as u8).hash(&mut h);
        msum.dual_left.hash(&mut h);
        msum.dual_right.hash(&mut h);
        for c in crate::mirror::list_hub_clients() {
            c.slot.hash(&mut h);
            c.online.hash(&mut h);
            c.team.hash(&mut h);
            c.peer_ip.hash(&mut h);
            c.player_name.hash(&mut h);
            c.chart_ready.hash(&mut h);
            c.live_score.hash(&mut h);
            c.total_score.hash(&mut h);
            c.combo.hash(&mut h);
            ((c.live_acc * 100.0).round() as i32).hash(&mut h);
        }
    } else {
        crate::mirror::get_connected_peer().hash(&mut h);
        crate::mirror::get_peer_status().hash(&mut h);
        crate::mirror::get_peer_status_tag().hash(&mut h);
        if let Some((cid, cname, clvl, cdiff)) = crate::track_window::current_chart_brief() {
            true.hash(&mut h);
            cid.hash(&mut h);
            cname.hash(&mut h);
            clvl.hash(&mut h);
            ((cdiff * 10.0).round() as i32).hash(&mut h);
        } else {
            false.hash(&mut h);
        }
    }
    h.finish().max(1)
}

fn sc_tier_accent(price: f32) -> (u8, u8, u8) {
    if price >= 1000.0 {
        (218, 54, 86) // Crimson
    } else if price >= 500.0 {
        (226, 102, 42) // Orange
    } else if price >= 100.0 {
        (224, 162, 38) // Amber / Gold
    } else if price >= 50.0 {
        (32, 168, 188) // Cyan / Teal
    } else {
        (46, 122, 214) // Royal Blue
    }
}

fn guard_badge_color(level: u8) -> (u8, u8, u8) {
    match level {
        1 => (224, 72, 92),  // 总督 Crimson-Gold
        2 => (154, 92, 232), // 提督 Violet
        _ => (46, 152, 228), // 舰长 Cyan-Blue
    }
}

fn medal_badge_color(level: u8) -> (u8, u8, u8) {
    if level >= 21 {
        (196, 134, 42)
    } else if level >= 11 {
        (114, 92, 198)
    } else {
        (44, 132, 156)
    }
}

fn user_name_color(guard_level: u8) -> (u8, u8, u8, u8) {
    match guard_level {
        1 => (255, 216, 118, 255),
        2 => (220, 186, 255, 255),
        3 => (116, 224, 255, 255),
        _ => (134, 214, 255, 248),
    }
}

fn activity_accent_color(kind: &ActivityKind) -> (u8, u8, u8, u8) {
    match kind {
        ActivityKind::Gift => (255, 226, 138, 250),
        ActivityKind::Guard(_) => (232, 206, 255, 255),
        ActivityKind::Follow => (126, 242, 192, 246),
        ActivityKind::Like => (255, 168, 198, 246),
        ActivityKind::Enter => (182, 208, 236, 228),
        ActivityKind::System => (244, 234, 204, 242),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_inline_pill(
    buf: &mut [u8],
    w: i32,
    h: i32,
    x: f32,
    cy: f32,
    font_px: f32,
    label: &str,
    bg: (u8, u8, u8, u8),
    fg: (u8, u8, u8, u8),
    s: f32,
) -> f32 {
    let tw = measure_text_px(FontRole::Bold, font_px, label, false);
    let pad_x = 7.0 * s;
    let pw = tw + pad_x * 2.0;
    let ph = font_px + 8.0 * s;
    let x0 = x.round() as i32;
    let x1 = (x + pw).round() as i32;
    let y0 = (cy - ph * 0.5).round() as i32;
    let y1 = (cy + ph * 0.5).round() as i32;
    let rad = (ph * 0.28).round().max(3.0) as i32;
    crate::companion_ui::blend_rounded_rect(buf, w, h, x0, y0, x1, y1, rad, bg.0, bg.1, bg.2, bg.3);
    draw_text_line(buf, w, h, FontRole::Bold, font_px, x + pad_x, cy, label, fg, false, true);
    pw
}

/// Draws a WinUI 3 Dark Acrylic rounded glass panel matching PLH / PLD / PLG.
#[allow(clippy::too_many_arguments)]
fn draw_glass_panel(buf: &mut [u8], w: i32, h: i32, x0: i32, y0: i32, x1: i32, y1: i32, alpha: u8, px1: i32) {
    let rad = (px1 * 10).max(8);
    crate::companion_ui::draw_winui_acrylic_card(
        buf,
        w,
        h,
        x0,
        y0,
        x1,
        y1,
        rad,
        24,
        25,
        28,
        alpha,
        px1,
        255,
        255,
        255,
        22,
    );
}

/// Draws a crisp horizontal section divider across PLM.
fn draw_section_divider(buf: &mut [u8], w: i32, h: i32, y: i32, px1: i32) {
    blend_rect(buf, w, h, 0, y, w, y + px1, 255, 255, 255, 26);
    blend_rect(buf, w, h, 0, y + px1, w, y + px1 * 2, 0, 0, 0, 68);
}

/// Draws a crisp 3-bar horizontal list icon (`≡`) without slant.
#[allow(clippy::too_many_arguments)]
fn draw_list_icon(buf: &mut [u8], w: i32, h: i32, x: f32, cy: f32, s: f32, rgba: (u8, u8, u8, u8)) {
    let bar_h = (3.4 * s).round().max(1.0) as i32;
    let gap = 8.5 * s;
    let widths = [24.0 * s, 20.0 * s, 16.0 * s];
    let x0 = x.round() as i32;
    for (i, &bw) in widths.iter().enumerate() {
        let row_cy = cy + (i as f32 - 1.0) * gap;
        let y0 = (row_cy - bar_h as f32 * 0.5).round() as i32;
        blend_rect(
            buf,
            w,
            h,
            x0,
            y0,
            x0 + bw.round() as i32,
            y0 + bar_h,
            rgba.0,
            rgba.1,
            rgba.2,
            rgba.3,
        );
    }
}

/// Renders a clean section header: optional list icon + Bold title + right micro-tag.
#[allow(clippy::too_many_arguments)]
fn draw_section_header(
    buf: &mut [u8],
    w: i32,
    h: i32,
    pad_x: i32,
    cy: f32,
    s: f32,
    accent: (u8, u8, u8, u8),
    list_emblem: bool,
    title: &str,
    right_tag: &str,
    right_col: (u8, u8, u8, u8),
) {
    let title_px = 34.0 * s;
    let tag_px = 20.0 * s;
    let text_x = if list_emblem {
        draw_list_icon(buf, w, h, pad_x as f32, cy, s, accent);
        pad_x as f32 + 34.0 * s
    } else {
        pad_x as f32
    };
    draw_text_line(
        buf,
        w,
        h,
        FontRole::Bold,
        title_px,
        text_x,
        cy,
        title,
        (246, 250, 255, 255),
        false,
        true,
    );
    if !right_tag.is_empty() {
        draw_text_right(
            buf,
            w,
            h,
            FontRole::Code,
            tag_px,
            (w - pad_x) as f32,
            cy,
            right_tag,
            right_col,
            false,
            true,
        );
    }
}

pub(super) fn render_plm(surf: &mut PlmRasterizer, w: i32, h: i32) {
    surf.ensure_size(w, h);
    let sx_f = w as f32 / PLM_W as f32;
    let sy_f = h as f32 / PLM_H as f32;
    let s = sx_f.min(sy_f);
    let si = |v: i32| -> i32 { (v as f32 * sy_f).round() as i32 };
    let sf = |v: f32| -> f32 { v * s };
    let px1 = (s.round() as i32).max(1);

    let layout = crate::spout_out::get_broadcast_layout();
    let art_ver = shared_artwork_version()
        .wrapping_mul(31)
        .wrapping_add(crate::spout_out::broadcast_layout_version());
    if surf.bg_ver != art_ver || surf.bg_pixels.len() != (w * h * 4) as usize {
        let (_, (u0, v0, u1, v1), _) = layout.uv_slices();
        let (_ver, bg, thumb) = sample_shared_canvas_bgra(w, h, u0, v0, u1, v1);
        surf.bg_ver = art_ver;
        surf.bg_pixels = bg;
        surf.thumb = thumb;
    }

    let pixels = &mut surf.hi_buf;
    pixels.copy_from_slice(&surf.bg_pixels);

    // Unified WinUI 3 neutral dark acrylic veil matching PLT & PLG surround
    let in_game = is_artwork_active();
    let base_veil_a = if in_game { 96 } else { 146 };
    blend_rect(pixels, w, h, 0, 0, w, h, 22, 23, 26, base_veil_a);

    let (queue_items, danmaku_items, event_items) = if let Ok(g) = state().lock() {
        (
            g.queue.clone(),
            g.danmaku.iter().cloned().collect::<Vec<_>>(),
            g.events.iter().cloned().collect::<Vec<_>>(),
        )
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    let pad_x = si(20);
    let panel_x0 = si(18);
    let panel_x1 = w - si(18);
    let muted_tag = (148, 163, 184, 210);
    let empty_caption = (148, 163, 184, 152);

    if crate::mirror::host_tournament_mode() {
        // ==================== TOURNAMENT MODE (ADAPTIVE 3-ZONE LAYOUT) ====================
        let clients = crate::mirror::list_hub_clients_delayed();
        let active_slot = crate::mirror::get_active_hub_slot();
        let (_view_mode, view_slots) = crate::mirror::resolve_tournament_view_slots();
        let match_sum = crate::tournament::get_match_summary();
        let n = clients.len();
        let n_clamped = n.clamp(1, 12);

        // Adaptive row heights (in 1x logical pixels) sized for crisp 1080p downsampling
        let player_row_1x: i32 = match n_clamped {
            0..=4 => 112,
            5 => 96,
            6..=8 => 78,
            _ => 62,
        };
        let lb_row_1x: i32 = match n_clamped {
            0..=4 => 74,
            5 => 64,
            6..=8 => 54,
            _ => 44,
        };
        let row_gap_1x = 6;

        // --- Section 1: Live Players (A, B, C, D, E...) ---
        let mut y_1x = 16;
        let series_tag = if match_sum.format.is_bo() {
            format!(
                "{}  ·  {} : {}",
                match_sum.format.label(),
                match_sum.red_wins,
                match_sum.blue_wins
            )
        } else {
            String::new()
        };
        draw_section_header(
            pixels,
            w,
            h,
            pad_x,
            si(y_1x + 26) as f32,
            s,
            (66, 205, 255, 245),
            false,
            crate::stl!("player-2"),
            &series_tag,
            (250, 218, 118, 245),
        );
        y_1x += 62;

        let mut new_hit_rows = Vec::new();
        if clients.is_empty() {
            let card_y0 = si(y_1x);
            let card_y1 = si(y_1x + player_row_1x - row_gap_1x);
            draw_glass_panel(pixels, w, h, panel_x0, card_y0, panel_x1, card_y1, 134, px1);
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (card_y0 + card_y1) as f32 * 0.5,
                crate::stl!("waiting-for-device"),
                empty_caption,
                false,
                true,
            );
            y_1x += player_row_1x;
        } else {
            let letter_px = if n_clamped <= 5 { sf(44.0) } else { sf(34.0) };
            let score_px = if n_clamped <= 5 { sf(38.0) } else { sf(30.0) };
            let acc_px = if n_clamped <= 5 { sf(28.0) } else { sf(23.0) };
            let name_px = if n_clamped <= 5 { sf(23.0) } else { sf(19.0) };
            let sub_px = if n_clamped <= 5 { sf(18.5) } else { sf(16.0) };

            for client in clients.iter().take(12) {
                let is_active = client.slot == active_slot;
                let is_on_air = is_active || view_slots.contains(&client.slot);
                let letter = ((b'A' + (client.slot % 26)) as char).to_string();
                let row_top_1x = y_1x;
                let row_bot_1x = y_1x + player_row_1x - row_gap_1x;
                let cy0 = si(row_top_1x);
                let cy1 = si(row_bot_1x);
                let mid_y = (cy0 + cy1) as f32 * 0.5;

                let bar_col = match client.team {
                    1 => (255, 92, 114, 250),
                    2 => (78, 186, 255, 250),
                    _ => (74, 214, 255, 250),
                };

                if is_active {
                    let (br, bg_c, bb) = match client.team {
                        1 => (128, 32, 48),
                        2 => (24, 92, 148),
                        _ => (24, 92, 146),
                    };
                    blend_rect(pixels, w, h, panel_x0, cy0, panel_x1, cy1, br, bg_c, bb, 98);
                    blend_rect(pixels, w, h, panel_x0, cy0, panel_x1, cy0 + px1, bar_col.0, bar_col.1, bar_col.2, 92);
                    blend_rect(pixels, w, h, panel_x0, cy1 - px1, panel_x1, cy1, bar_col.0, bar_col.1, bar_col.2, 58);
                    blend_rect(pixels, w, h, panel_x0, cy0, panel_x0 + px1, cy1, bar_col.0, bar_col.1, bar_col.2, 52);
                    blend_rect(pixels, w, h, panel_x1 - px1, cy0, panel_x1, cy1, bar_col.0, bar_col.1, bar_col.2, 52);
                } else if is_on_air {
                    blend_rect(pixels, w, h, panel_x0, cy0, panel_x1, cy1, 18, 52, 86, 86);
                    blend_rect(pixels, w, h, panel_x0, cy0, panel_x1, cy0 + px1, bar_col.0, bar_col.1, bar_col.2, 64);
                    blend_rect(pixels, w, h, panel_x0, cy1 - px1, panel_x1, cy1, bar_col.0, bar_col.1, bar_col.2, 38);
                } else {
                    draw_glass_panel(pixels, w, h, panel_x0, cy0, panel_x1, cy1, 136, px1);
                    if client.team == 1 || client.team == 2 {
                        blend_rect(
                            pixels,
                            w,
                            h,
                            panel_x0,
                            cy0 + si(8),
                            panel_x0 + si(4),
                            cy1 - si(8),
                            bar_col.0,
                            bar_col.1,
                            bar_col.2,
                            210,
                        );
                    }
                }

                // Seat Letter (A, B, C...)
                let letter_col = if is_on_air {
                    (bar_col.0, bar_col.1, bar_col.2, 255)
                } else {
                    (244, 248, 255, 250)
                };
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    letter_px,
                    sf(40.0),
                    mid_y,
                    &letter,
                    letter_col,
                    false,
                    true,
                );

                // Player bound name + live status/combo stacked cleanly
                let (dot_col, badge_str, badge_col) = if !client.online {
                    (
                        (255, 112, 124, 245),
                        crate::stl!("reconnecting").to_string(),
                        (255, 148, 156, 230),
                    )
                } else if client.combo > 1 {
                    (
                        (96, 220, 255, 245),
                        format!("{}x", client.combo),
                        (162, 224, 255, 225),
                    )
                } else if client.chart_ready {
                    (
                        (96, 240, 162, 245),
                        crate::stl!("ready").to_string(),
                        (118, 238, 174, 220),
                    )
                } else if client.live_score > 0 {
                    (
                        (96, 220, 255, 245),
                        crate::stl!("playing").to_string(),
                        (148, 214, 248, 215),
                    )
                } else {
                    ((245, 206, 98, 215), crate::stl!("standby").to_string(), (140, 156, 180, 195))
                };
                let pname = client.display_label();
                let safe_pname = ellipsize_text(FontRole::Bold, name_px, &pname, sf(228.0), false);
                let top_line_y = mid_y - sf(12.0);
                let bot_line_y = mid_y + sf(14.0);
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    name_px,
                    sf(96.0),
                    top_line_y,
                    &safe_pname,
                    (242, 247, 255, 248),
                    false,
                    true,
                );
                aa_circle(
                    pixels,
                    w,
                    h,
                    sf(102.0),
                    bot_line_y,
                    sf(4.5),
                    dot_col.0,
                    dot_col.1,
                    dot_col.2,
                    dot_col.3,
                );
                let team_prefix = match client.team {
                    1 => "红 · ",
                    2 => "蓝 · ",
                    _ => "",
                };
                let full_sub = format!("{team_prefix}{badge_str}");
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Regular,
                    sub_px,
                    sf(115.0),
                    bot_line_y,
                    &full_sub,
                    badge_col,
                    false,
                    true,
                );

                // Accuracy (e.g. 99.20%) — tabular Phigros numerals
                let acc_str = format!("{:.2}%", client.live_acc);
                let acc_col = if client.live_score == 0 && !client.chart_ready {
                    (148, 163, 184, 205)
                } else if client.live_acc >= 99.0 {
                    (253, 230, 138, 250)
                } else {
                    (236, 244, 255, 245)
                };
                draw_text_right(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    acc_px,
                    sf(474.0),
                    mid_y,
                    &acc_str,
                    acc_col,
                    true,
                    true,
                );

                // 7-digit zero-padded Live Score (e.g. 0438526) — far right anchor
                let score_str = format!("{:07}", client.live_score);
                let score_col = if client.live_score > 0 || is_active {
                    (255, 255, 255, 255)
                } else {
                    (172, 186, 208, 220)
                };
                draw_text_right(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    score_px,
                    (panel_x1 - si(18)) as f32,
                    mid_y,
                    &score_str,
                    score_col,
                    true,
                    true,
                );

                new_hit_rows.push(HitRow {
                    y0: row_top_1x,
                    y1: row_bot_1x,
                    slot: client.slot,
                    peer_ip: client.peer_ip.clone(),
                });
                y_1x += player_row_1x;
            }
        }
        if let Ok(mut g) = click_rows().lock() {
            *g = new_hit_rows;
        }

        // --- Section 2: Cumulative Standings (# | <> | SC) ---
        y_1x += 10;
        draw_section_divider(pixels, w, h, si(y_1x), px1);
        y_1x += 14;

        // Table header strip (#   <>   SC)
        let th_y0 = si(y_1x);
        let th_y1 = si(y_1x + 46);
        let th_cy = (th_y0 + th_y1) as f32 * 0.5;
        blend_rect(pixels, w, h, panel_x0, th_y0, panel_x1, th_y1, 7, 10, 18, 152);
        blend_rect(pixels, w, h, panel_x0, th_y0, panel_x1, th_y0 + px1, 255, 255, 255, 20);
        blend_rect(pixels, w, h, panel_x0, th_y1 - px1, panel_x1, th_y1, 255, 255, 255, 18);

        let col_rank_x = sf(44.0);
        let col_seat_x = sf(102.0);
        let col_sc_rx = (panel_x1 - si(18)) as f32;
        let hdr_col = (148, 163, 184, 228);
        draw_text_line(pixels, w, h, FontRole::Phigros, sf(22.0), col_rank_x, th_cy, "#", hdr_col, false, true);
        draw_text_line(pixels, w, h, FontRole::Bold, sf(20.0), col_seat_x, th_cy, crate::stl!("player-2"), hdr_col, false, true);
        draw_text_right(pixels, w, h, FontRole::Phigros, sf(22.0), col_sc_rx, th_cy, "SC", hdr_col, false, true);
        y_1x += 52;

        let mut ranked = clients;
        ranked.sort_by(|a, b| {
            b.total_score
                .cmp(&a.total_score)
                .then_with(|| b.live_score.cmp(&a.live_score))
                .then_with(|| a.slot.cmp(&b.slot))
        });

        if ranked.is_empty() {
            let ry0 = si(y_1x);
            let ry1 = si(y_1x + lb_row_1x - 4);
            draw_glass_panel(pixels, w, h, panel_x0, ry0, panel_x1, ry1, 124, px1);
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (ry0 + ry1) as f32 * 0.5,
                crate::stl!("no-scores"),
                empty_caption,
                false,
                true,
            );
            y_1x += lb_row_1x;
        } else {
            let rank_px = if n_clamped <= 5 { sf(29.0) } else { sf(24.0) };
            let total_px = if n_clamped <= 5 { sf(34.0) } else { sf(28.0) };
            let leader_total = ranked.first().map(|c| c.total_score).unwrap_or(0);

            for (idx, client) in ranked.iter().take(12).enumerate() {
                let ry0 = si(y_1x);
                let ry1 = si(y_1x + lb_row_1x - 5);
                let rcy = (ry0 + ry1) as f32 * 0.5;
                let is_top1 = idx == 0 && client.total_score > 0;
                if is_top1 {
                    blend_rect(pixels, w, h, panel_x0, ry0, panel_x1, ry1, 42, 34, 16, 108);
                    blend_rect(pixels, w, h, panel_x0, ry0, panel_x1, ry0 + px1, 255, 224, 112, 58);
                    blend_rect(pixels, w, h, panel_x0, ry1 - px1, panel_x1, ry1, 255, 224, 112, 36);
                } else {
                    let bg_a = if idx % 2 == 0 { 132 } else { 112 };
                    blend_rect(pixels, w, h, panel_x0, ry0, panel_x1, ry1, 7, 10, 18, bg_a);
                    blend_rect(pixels, w, h, panel_x0, ry1 - px1, panel_x1, ry1, 255, 255, 255, 14);
                }

                let rank_col = match idx {
                    0 => (255, 224, 112, 255),
                    1 => (226, 232, 240, 250),
                    2 => (242, 178, 122, 245),
                    _ => (148, 163, 184, 225),
                };
                let rank_str = (idx + 1).to_string();
                let letter = ((b'A' + (client.slot % 26)) as char).to_string();
                let seat_col = match client.team {
                    1 => (255, 118, 134, 255),
                    2 => (108, 206, 255, 255),
                    _ if client.slot == active_slot => (112, 226, 255, 255),
                    _ => (244, 248, 255, 248),
                };

                draw_text_line(pixels, w, h, FontRole::Phigros, rank_px, col_rank_x, rcy, &rank_str, rank_col, true, true);
                let seat_and_name = format!("{letter} · {}", client.display_label());
                let safe_sn = ellipsize_text(FontRole::Bold, rank_px * 0.86, &seat_and_name, sf(254.0), false);
                draw_text_line(pixels, w, h, FontRole::Bold, rank_px * 0.86, col_seat_x, rcy, &safe_sn, seat_col, false, true);

                // Optional subtle gap-to-leader badge when trailing
                if idx > 0 && leader_total > client.total_score && client.total_score > 0 {
                    let diff = leader_total - client.total_score;
                    let gap_str = format!("-{diff}");
                    draw_text_right(
                        pixels,
                        w,
                        h,
                        FontRole::Phigros,
                        sf(20.0),
                        sf(466.0),
                        rcy,
                        &gap_str,
                        (148, 163, 184, 195),
                        true,
                        true,
                    );
                }

                let sc_str = format!("{:07}", client.total_score);
                let sc_col = if client.total_score > 0 {
                    (252, 254, 255, 255)
                } else {
                    (128, 144, 168, 200)
                };
                draw_text_right(pixels, w, h, FontRole::Phigros, total_px, col_sc_rx, rcy, &sc_str, sc_col, true, true);

                y_1x += lb_row_1x;
            }
        }

        // --- Section 3: Adaptive Combined Feed (fills remaining height to 1760) ---
        y_1x += 10;
        draw_section_divider(pixels, w, h, si(y_1x), px1);
        y_1x += 14;

        draw_section_header(
            pixels,
            w,
            h,
            pad_x,
            si(y_1x + 26) as f32,
            s,
            (104, 232, 168, 240),
            false,
            crate::stl!("danmaku"),
            "",
            muted_tag,
        );
        y_1x += 60;

        let feed_y0 = si(y_1x);
        let feed_y1 = (h - si(18)).max(feed_y0 + si(56));
        draw_glass_panel(pixels, w, h, panel_x0, feed_y0, panel_x1, feed_y1, 128, px1);

        let mut combined: Vec<(Option<DanmakuEntry>, Option<ActivityEntry>)> = Vec::new();
        for dm in &danmaku_items {
            combined.push((Some(dm.clone()), None));
        }
        for ev in &event_items {
            combined.push((None, Some(ev.clone())));
        }

        if combined.is_empty() {
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (feed_y0 + feed_y1) as f32 * 0.5,
                crate::stl!("no-messages"),
                empty_caption,
                false,
                true,
            );
        } else {
            let line_h = si(52);
            let inner_h = (feed_y1 - feed_y0 - si(18)).max(line_h);
            let max_lines = (inner_h / line_h).max(1) as usize;
            let start = combined.len().saturating_sub(max_lines);
            let mut ly = feed_y0 + si(9) + line_h / 2;
            let max_w = (panel_x1 - panel_x0 - si(36)) as f32;
            for (dm_opt, ev_opt) in &combined[start..] {
                let mut lx = (panel_x0 + si(18)) as f32;
                if let Some(dm) = dm_opt {
                    if let Some(price) = dm.sc_price {
                        let (ar, ag, ab) = sc_tier_accent(price);
                        blend_rect(pixels, w, h, panel_x0 + px1, ly - line_h / 2 + px1, panel_x1 - px1, ly + line_h / 2 - px1, ar, ag, ab, 48);
                        blend_rect(pixels, w, h, panel_x0 + px1, ly - line_h / 2 + px1, panel_x0 + si(6), ly + line_h / 2 - px1, ar, ag, ab, 240);
                        let sc_tag = format!("SC ¥{:.0}  ", price);
                        let sw = draw_text_line(pixels, w, h, FontRole::Phigros, sf(21.0), lx, ly as f32, &sc_tag, (255, 232, 148, 255), true, true);
                        lx += sw;
                    } else if dm.guard_level > 0 {
                        let g_lbl = guard_level_name(dm.guard_level);
                        let (gr, gg, gb) = guard_badge_color(dm.guard_level);
                        let pw = draw_inline_pill(pixels, w, h, lx, ly as f32, sf(18.0), g_lbl, (gr, gg, gb, 210), (255, 255, 255, 255), s);
                        lx += pw + sf(8.0);
                    }
                    let u_col = user_name_color(dm.guard_level);
                    let u_label = format!("{}  ", dm.user);
                    let uw = draw_text_line(pixels, w, h, FontRole::Bold, sf(24.0), lx, ly as f32, &u_label, u_col, false, true);
                    let rem = ((panel_x1 - si(18)) as f32 - (lx + uw)).max(0.0);
                    let safe_msg = ellipsize_text(FontRole::Regular, sf(24.0), &dm.text, rem, false);
                    draw_text_line(pixels, w, h, FontRole::Regular, sf(24.0), lx + uw, ly as f32, &safe_msg, (238, 244, 252, 248), false, true);
                } else if let Some(ev) = ev_opt {
                    let txt = if ev.user.is_empty() {
                        ev.detail.clone()
                    } else {
                        format!("{} {}", ev.user, ev.detail)
                    };
                    let safe_ev = ellipsize_text(FontRole::Regular, sf(23.5), &txt, max_w, false);
                    draw_text_line(pixels, w, h, FontRole::Regular, sf(23.5), lx, ly as f32, &safe_ev, activity_accent_color(&ev.kind), false, true);
                }
                ly += line_h;
            }
        }
    } else {
        // ==================== NORMAL MODE (SONG QUEUE / CHAT / ACTIVITY) ====================
        if let Ok(mut g) = click_rows().lock() {
            g.clear();
        }

        let q_div_1x = 468;
        let dm_div_1x = 1368;

        // --- Section 1: 曲目排队 (0 .. 468) ---
        let q_tag = if queue_items.is_empty() {
            String::new()
        } else {
            queue_items.len().to_string()
        };
        draw_section_header(
            pixels,
            w,
            h,
            pad_x,
            si(42) as f32,
            s,
            (66, 205, 255, 245),
            true,
            crate::stl!("song-queue"),
            &q_tag,
            muted_tag,
        );

        let mut qy_1x = 82;
        // Check active playing chart from PLT first, falling back to tablet selection preview status
        let active_brief = crate::track_window::current_chart_brief();
        let peer_status = crate::mirror::get_peer_status().filter(|st| !st.trim().is_empty());
        let peer_tag = crate::mirror::get_peer_status_tag().unwrap_or_default();

        if active_brief.is_some() || peer_status.is_some() {
            let card_y0 = si(qy_1x);
            let card_y1 = si(qy_1x + 136);
            draw_glass_panel(pixels, w, h, panel_x0, card_y0, panel_x1, card_y1, 148, px1);

            let mut text_x = (panel_x0 + si(16)) as f32;
            if let Some((tw, th, ref t_bgra)) = surf.thumb {
                let dst_h = si(108);
                let dst_w = ((dst_h as f32 * (tw as f32 / th.max(1) as f32)).round() as i32)
                    .clamp(dst_h, (dst_h * 17) / 10);
                let tx = panel_x0 + si(24);
                let ty = (card_y0 + card_y1 - dst_h) / 2;
                blit_bgra_scaled(pixels, w, h, tx, ty, dst_w, dst_h, t_bgra, tw, th);
                blend_rect(pixels, w, h, tx, ty, tx + dst_w, ty + px1, 255, 255, 255, 58);
                blend_rect(pixels, w, h, tx, ty + dst_h - px1, tx + dst_w, ty + dst_h, 255, 255, 255, 40);
                blend_rect(pixels, w, h, tx, ty, tx + px1, ty + dst_h, 255, 255, 255, 48);
                blend_rect(pixels, w, h, tx + dst_w - px1, ty, tx + dst_w, ty + dst_h, 255, 255, 255, 48);
                text_x = (tx + dst_w + si(18)) as f32;
            }

            let right_x = (panel_x1 - si(18)) as f32;
            let top_row_cy = card_y0 as f32 + sf(34.0);
            let mid_row_cy = card_y0 as f32 + sf(74.0);
            let bot_row_cy = card_y0 as f32 + sf(108.0);

            if let Some((cid_opt, cname, clvl, cdiff)) = active_brief {
                let mut meta_x = text_x;
                if let Some(cid) = cid_opt {
                    let id_s = format!("#{cid}");
                    let iw = draw_text_line(
                        pixels,
                        w,
                        h,
                        FontRole::Phigros,
                        sf(22.0),
                        meta_x,
                        top_row_cy,
                        &id_s,
                        (168, 184, 208, 240),
                        false,
                        true,
                    );
                    meta_x += iw + sf(12.0);
                }
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sf(19.0),
                    meta_x,
                    top_row_cy,
                    crate::stl!("now-playing"),
                    (98, 224, 255, 240),
                    false,
                    true,
                );
                let safe_title = ellipsize_text(FontRole::Bold, sf(30.0), &cname, (right_x - text_x).max(0.0), false);
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sf(30.0),
                    text_x,
                    mid_row_cy,
                    &safe_title,
                    (248, 250, 255, 255),
                    false,
                    true,
                );
                let lvl_str = if clvl.trim().is_empty() {
                    format!("Lv.{:.1}", cdiff)
                } else {
                    format!("{clvl} ({:.1})", cdiff)
                };
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sf(21.5),
                    text_x,
                    bot_row_cy,
                    &lvl_str,
                    (142, 214, 255, 248),
                    false,
                    true,
                );
            } else if let Some(st) = peer_status {
                let mut meta_x = text_x;
                if !peer_tag.is_empty() {
                    let iw = draw_text_line(
                        pixels,
                        w,
                        h,
                        FontRole::Phigros,
                        sf(22.0),
                        meta_x,
                        top_row_cy,
                        &peer_tag,
                        (168, 184, 208, 240),
                        false,
                        true,
                    );
                    meta_x += iw + sf(12.0);
                }
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sf(19.0),
                    meta_x,
                    top_row_cy,
                    crate::stl!("selected"),
                    (108, 238, 172, 238),
                    false,
                    true,
                );
                let clean_st = st.trim_start_matches(crate::stl!("selected")).trim();
                let safe_st = ellipsize_text(
                    FontRole::Bold,
                    sf(28.5),
                    if clean_st.is_empty() { &st } else { clean_st },
                    (right_x - text_x).max(0.0),
                    false,
                );
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sf(28.5),
                    text_x,
                    (mid_row_cy + bot_row_cy) * 0.5 - sf(4.0),
                    &safe_st,
                    (246, 250, 255, 252),
                    false,
                    true,
                );
            }
            qy_1x += 148;
        }

        let q_box_y0 = si(qy_1x);
        let q_box_y1 = si(q_div_1x - 18);
        draw_glass_panel(pixels, w, h, panel_x0, q_box_y0, panel_x1, q_box_y1, 126, px1);

        if queue_items.is_empty() {
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (q_box_y0 + q_box_y1) as f32 * 0.5,
                crate::stl!("queue-is-empty"),
                empty_caption,
                false,
                true,
            );
        } else {
            let row_h = si(58);
            let max_rows = ((q_box_y1 - q_box_y0 - si(14)) / row_h).max(1) as usize;
            let mut ry = q_box_y0 + si(7) + row_h / 2;
            let right_x = (panel_x1 - si(18)) as f32;
            for (i, (tag, title)) in queue_items.iter().take(max_rows).enumerate() {
                let mut lx = (panel_x0 + si(18)) as f32;
                let idx_s = format!("{:02}", i + 1);
                let iw = draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    sf(22.0),
                    lx,
                    ry as f32,
                    &idx_s,
                    (108, 212, 255, 235),
                    true,
                    true,
                );
                lx += iw + sf(14.0);
                if !tag.is_empty() && !title.is_empty() {
                    let tw = draw_text_line(
                        pixels,
                        w,
                        h,
                        FontRole::Phigros,
                        sf(22.0),
                        lx,
                        ry as f32,
                        tag,
                        (162, 178, 202, 232),
                        false,
                        true,
                    );
                    lx += tw + sf(12.0);
                }
                let display_title = if title.is_empty() { tag.as_str() } else { title.as_str() };
                let title_role = if title.is_empty() { FontRole::Phigros } else { FontRole::Regular };
                let safe_t = ellipsize_text(title_role, sf(26.0), display_title, (right_x - lx).max(0.0), false);
                draw_text_line(
                    pixels,
                    w,
                    h,
                    title_role,
                    sf(26.0),
                    lx,
                    ry as f32,
                    &safe_t,
                    (238, 244, 252, 248),
                    false,
                    true,
                );
                ry += row_h;
            }
        }

        draw_section_divider(pixels, w, h, si(q_div_1x), px1);

        // --- Section 2: 弹幕 (468 .. 1368) ---
        let bili_snap = crate::bili_open::status_snapshot();
        let bili_tag = bili_snap.short_plm_tag().unwrap_or_default();
        let bili_tag_col = match bili_snap.state {
            crate::bili_open::BiliConnState::Connected => (96, 236, 172, 238),
            crate::bili_open::BiliConnState::Connecting => (250, 214, 108, 238),
            crate::bili_open::BiliConnState::Error => (255, 128, 138, 238),
            crate::bili_open::BiliConnState::Disconnected => muted_tag,
        };
        draw_section_header(
            pixels,
            w,
            h,
            pad_x,
            si(q_div_1x + 40) as f32,
            s,
            (66, 205, 255, 245),
            false,
            crate::stl!("danmaku"),
            &bili_tag,
            bili_tag_col,
        );

        let dm_y0 = si(q_div_1x + 76);
        let dm_y1 = si(dm_div_1x - 18);
        draw_glass_panel(pixels, w, h, panel_x0, dm_y0, panel_x1, dm_y1, 126, px1);

        if danmaku_items.is_empty() {
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (dm_y0 + dm_y1) as f32 * 0.5,
                crate::stl!("no-messages"),
                empty_caption,
                false,
                true,
            );
        } else {
            // Bottom-up variable-height layout so SuperChat cards & rich guard/fan danmaku stack cleanly.
            let pad_top = dm_y0 + si(10);
            let mut cur_bottom = dm_y1 - si(10);
            let mut visible: Vec<(&DanmakuEntry, i32, i32)> = Vec::new();
            for dm in danmaku_items.iter().rev() {
                let row_h = if dm.sc_price.is_some() { si(112) } else { si(56) };
                let gap = if dm.sc_price.is_some() { si(8) } else { si(2) };
                let y0 = cur_bottom - row_h;
                if y0 < pad_top {
                    break;
                }
                visible.push((dm, y0, cur_bottom));
                cur_bottom = y0 - gap;
            }
            visible.reverse();

            for (i, (dm, y0, y1)) in visible.into_iter().enumerate() {
                if let Some(price) = dm.sc_price {
                    // SuperChat rich card (price-tiered header + tinted body + bright left accent bar)
                    let (ar, ag, ab) = sc_tier_accent(price);
                    let card_x0 = panel_x0 + si(10);
                    let card_x1 = panel_x1 - si(10);
                    let hdr_h = si(44);
                    // Header bar
                    blend_rect(pixels, w, h, card_x0, y0, card_x1, y0 + hdr_h, ar, ag, ab, 178);
                    // Body
                    blend_rect(pixels, w, h, card_x0, y0 + hdr_h, card_x1, y1, ar / 3, ag / 3, ab / 3, 188);
                    // Left accent stripe + subtle border
                    blend_rect(pixels, w, h, card_x0, y0, card_x0 + si(6), y1, ar, ag, ab, 255);
                    blend_rect(pixels, w, h, card_x0, y0, card_x1, y0 + px1, 255, 255, 255, 58);
                    blend_rect(pixels, w, h, card_x0, y1 - px1, card_x1, y1, ar, ag, ab, 110);

                    let hdr_cy = (y0 + y0 + hdr_h) as f32 * 0.5;
                    let mut hx = (card_x0 + si(16)) as f32;
                    if dm.guard_level > 0 {
                        let (gr, gg, gb) = guard_badge_color(dm.guard_level);
                        let pw = draw_inline_pill(pixels, w, h, hx, hdr_cy, sf(17.5), guard_level_name(dm.guard_level), (gr, gg, gb, 235), (255, 255, 255, 255), s);
                        hx += pw + sf(8.0);
                    }
                    if let Some(ref medal) = dm.medal_name {
                        let mlbl = if dm.medal_level > 0 {
                            format!("{medal} {}", dm.medal_level)
                        } else {
                            medal.clone()
                        };
                        let pw = draw_inline_pill(pixels, w, h, hx, hdr_cy, sf(16.5), &mlbl, (20, 28, 44, 175), (255, 240, 196, 245), s);
                        hx += pw + sf(8.0);
                    }
                    let price_str = format!("SC  ¥{:.0}", price);
                    let price_rx = (card_x1 - si(14)) as f32;
                    let price_w = draw_text_right(pixels, w, h, FontRole::Phigros, sf(22.0), price_rx, hdr_cy, &price_str, (255, 248, 224, 255), true, true);
                    let max_u_w = (price_rx - price_w - sf(12.0) - hx).max(0.0);
                    let safe_u = ellipsize_text(FontRole::Bold, sf(23.0), &dm.user, max_u_w, false);
                    draw_text_line(pixels, w, h, FontRole::Bold, sf(23.0), hx, hdr_cy, &safe_u, (255, 255, 255, 255), false, true);

                    let body_cy = (y0 + hdr_h + y1) as f32 * 0.5;
                    let body_x = (card_x0 + si(18)) as f32;
                    let body_max_w = (card_x1 - card_x0 - si(34)) as f32;
                    let safe_body = ellipsize_text(FontRole::Regular, sf(25.5), &dm.text, body_max_w, false);
                    draw_text_line(pixels, w, h, FontRole::Regular, sf(25.5), body_x, body_cy, &safe_body, (252, 254, 255, 255), false, true);
                } else {
                    let dy = (y0 + y1) / 2;
                    if dm.guard_level > 0 {
                        let (gr, gg, gb) = guard_badge_color(dm.guard_level);
                        blend_rect(pixels, w, h, panel_x0 + px1, y0, panel_x1 - px1, y1, gr, gg, gb, 28);
                        blend_rect(pixels, w, h, panel_x0 + px1, y0 + si(6), panel_x0 + si(5), y1 - si(6), gr, gg, gb, 220);
                    } else if i % 2 == 1 {
                        blend_rect(pixels, w, h, panel_x0 + px1, y0, panel_x1 - px1, y1, 255, 255, 255, 6);
                    }
                    let mut lx = (panel_x0 + si(16)) as f32;
                    if dm.guard_level > 0 {
                        let (gr, gg, gb) = guard_badge_color(dm.guard_level);
                        let pw = draw_inline_pill(pixels, w, h, lx, dy as f32, sf(18.0), guard_level_name(dm.guard_level), (gr, gg, gb, 215), (255, 255, 255, 255), s);
                        lx += pw + sf(8.0);
                    }
                    if let Some(ref medal) = dm.medal_name {
                        let mlbl = if dm.medal_level > 0 {
                            format!("{medal} {}", dm.medal_level)
                        } else {
                            medal.clone()
                        };
                        let (mr, mg, mb) = medal_badge_color(dm.medal_level);
                        let pw = draw_inline_pill(pixels, w, h, lx, dy as f32, sf(17.5), &mlbl, (mr, mg, mb, 165), (245, 250, 255, 248), s);
                        lx += pw + sf(8.0);
                    }
                    let u_str = format!("{}  ", dm.user);
                    let uw = draw_text_line(
                        pixels,
                        w,
                        h,
                        FontRole::Bold,
                        sf(25.5),
                        lx,
                        dy as f32,
                        &u_str,
                        user_name_color(dm.guard_level),
                        false,
                        true,
                    );
                    let rem_w = ((panel_x1 - si(18)) as f32 - (lx + uw)).max(0.0);
                    let safe_txt = ellipsize_text(FontRole::Regular, sf(25.5), &dm.text, rem_w, false);
                    draw_text_line(
                        pixels,
                        w,
                        h,
                        FontRole::Regular,
                        sf(25.5),
                        lx + uw,
                        dy as f32,
                        &safe_txt,
                        (238, 244, 252, 248),
                        false,
                        true,
                    );
                }
            }
        }

        draw_section_divider(pixels, w, h, si(dm_div_1x), px1);

        // --- Section 3: 动态 (1368 .. 1760) ---
        draw_section_header(
            pixels,
            w,
            h,
            pad_x,
            si(dm_div_1x + 40) as f32,
            s,
            (253, 224, 118, 242),
            false,
            crate::stl!("activity"),
            "",
            muted_tag,
        );

        let ev_y0 = si(dm_div_1x + 76);
        let ev_y1 = h - si(18);
        draw_glass_panel(pixels, w, h, panel_x0, ev_y0, panel_x1, ev_y1, 126, px1);

        if event_items.is_empty() {
            draw_text_center(
                pixels,
                w,
                h,
                FontRole::Regular,
                sf(24.0),
                w as f32 * 0.5,
                (ev_y0 + ev_y1) as f32 * 0.5,
                crate::stl!("no-activity"),
                empty_caption,
                false,
                true,
            );
        } else {
            let line_h = si(56);
            let max_ev = ((ev_y1 - ev_y0 - si(16)) / line_h).max(1) as usize;
            let start = event_items.len().saturating_sub(max_ev);
            let mut ey = ev_y0 + si(8) + line_h / 2;
            let right_x = (panel_x1 - si(16)) as f32;
            for ev in &event_items[start..] {
                let row_y0 = ey - line_h / 2 + si(2);
                let row_y1 = ey + line_h / 2 - si(2);
                let (tag_lbl, bg_col, pill_bg, text_col) = match ev.kind {
                    ActivityKind::Gift => (
                        crate::stl!("gift"),
                        Some((245, 178, 56, 36)),
                        (235, 162, 42, 225),
                        (255, 238, 192, 252),
                    ),
                    ActivityKind::Guard(lvl) => {
                        let (gr, gg, gb) = guard_badge_color(lvl);
                        (
                            guard_level_name(lvl),
                            Some((gr, gg, gb, 54)),
                            (gr, gg, gb, 235),
                            (255, 246, 214, 255),
                        )
                    }
                    ActivityKind::Follow => (
                        crate::stl!("follow"),
                        Some((46, 204, 140, 28)),
                        (38, 184, 124, 215),
                        (212, 252, 234, 248),
                    ),
                    ActivityKind::Like => (
                        crate::stl!("like"),
                        Some((242, 98, 146, 24)),
                        (228, 86, 134, 210),
                        (254, 220, 232, 246),
                    ),
                    ActivityKind::Enter => (
                        crate::stl!("join"),
                        None,
                        (64, 118, 168, 175),
                        (204, 222, 242, 230),
                    ),
                    ActivityKind::System => (
                        crate::stl!("activity"),
                        None,
                        (100, 116, 139, 170),
                        (232, 238, 246, 240),
                    ),
                };

                if let Some((br, bg, bb, ba)) = bg_col {
                    blend_rect(pixels, w, h, panel_x0 + si(8), row_y0, panel_x1 - si(8), row_y1, br, bg, bb, ba);
                    blend_rect(pixels, w, h, panel_x0 + si(8), row_y0, panel_x0 + si(12), row_y1, pill_bg.0, pill_bg.1, pill_bg.2, 240);
                }

                let mut lx = (panel_x0 + si(20)) as f32;
                let pw = draw_inline_pill(pixels, w, h, lx, ey as f32, sf(18.0), tag_lbl, pill_bg, (255, 255, 255, 255), s);
                lx += pw + sf(10.0);

                let mut right_budget = right_x;
                if let Some(ref hl) = ev.highlight {
                    if matches!(ev.kind, ActivityKind::Gift) {
                        let hw = draw_text_right(pixels, w, h, FontRole::Phigros, sf(21.0), right_x, ey as f32, hl, (255, 224, 118, 252), true, true);
                        right_budget -= hw + sf(10.0);
                    }
                }

                if !ev.user.is_empty() {
                    let u_str = format!("{} ", ev.user);
                    let uw = draw_text_line(pixels, w, h, FontRole::Bold, sf(23.5), lx, ey as f32, &u_str, (248, 251, 255, 255), false, true);
                    lx += uw;
                }
                let rem = (right_budget - lx).max(0.0);
                let safe_detail = ellipsize_text(FontRole::Regular, sf(23.5), &ev.detail, rem, false);
                draw_text_line(pixels, w, h, FontRole::Regular, sf(23.5), lx, ey as f32, &safe_detail, text_col, false, true);
                ey += line_h;
            }
        }
    }
}

pub fn hit_test_y(y: i32) -> Option<(u8, String)> {
    let rows = click_rows().lock().ok()?;
    for r in rows.iter() {
        if y >= r.y0 && y <= r.y1 {
            return Some((r.slot, r.peer_ip.clone()));
        }
    }
    None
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
    let mut surf = PlmRasterizer::new();
    let mut seq: u64 = 0;
    let mut last_cfg: (u32, u32, bool) = (0, 0, false);
    loop {
        let out_w = PLM_OUT_W.load(Ordering::Relaxed).max(64);
        let out_h = PLM_OUT_H.load(Ordering::Relaxed).max(64);
        let ssaa_2x = PLM_SSAA_2X.load(Ordering::Relaxed);
        let cfg = (out_w, out_h, ssaa_2x);
        let digest = compute_state_digest();
        if surf.last_digest != digest || last_cfg != cfg {
            last_cfg = cfg;
            let out_bytes = (out_w * out_h * 4) as usize;
            let out_bgra = if ssaa_2x {
                let hi_w = (out_w * 2) as i32;
                let hi_h = (out_h * 2) as i32;
                render_plm(&mut surf, hi_w, hi_h);
                let mut out_vec = vec![0u8; out_bytes];
                unsafe {
                    downsample_2x_bgra(
                        surf.hi_buf.as_ptr(),
                        out_vec.as_mut_ptr(),
                        out_w as i32,
                        out_h as i32,
                    );
                }
                out_vec
            } else {
                render_plm(&mut surf, out_w as i32, out_h as i32);
                surf.hi_buf.clone()
            };
            let out_rgba = bgra_to_rgba(&out_bgra);
            surf.last_digest = digest;
            seq = seq.wrapping_add(1).max(1);
            let cell = LATEST_PLM_FRAME.get_or_init(|| Mutex::new(None));
            if let Ok(mut g) = cell.lock() {
                *g = Some((seq, out_w, out_h, std::sync::Arc::new(out_bgra)));
            }
            let rgba_cell = LATEST_PLM_RGBA_FRAME.get_or_init(|| Mutex::new(None));
            if let Ok(mut g) = rgba_cell.lock() {
                *g = Some((seq, out_w, out_h, std::sync::Arc::new(out_rgba)));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}
