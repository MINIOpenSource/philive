//! Main PLT frame rasterization (`render_into_buffer`).

#[allow(unused_imports)]
use super::*;

pub(in crate::track_window) fn render_into_buffer(surf: &mut PltRasterBuffer, w: i32, h: i32) {
    if w <= 20 || h <= 20 {
        return;
    }
    surf.ensure(w, h);
    if surf.buf.is_empty() {
        return;
    }

    let now_inst = Instant::now();
    let (
        active,
        chart_name,
        chart_id,
        chart_level,
        chart_diff,
        game_score,
        track_len,
        notes,
        multi_flags,
        marks,
        flashes,
        counts,
        early_k,
        late_k,
        err_hist,
        err_hist_fine,
        avg_ms,
        std_ms,
        now_t,
        bg_opt,
        ending_summary,
        non_perfect_events,
    ) = if let Ok(g) = state_lock().lock() {
        let n = g.err_samples.max(1) as f64;
        let avg = if g.err_samples > 0 { g.err_sum_ms / n } else { 0.0 };
        let var = if g.err_samples > 0 {
            (g.err_sq_sum_ms / n - avg * avg).max(0.0)
        } else {
            0.0
        };
        let bg = if g.active {
            g.chart_bg.clone().or_else(|| g.preview_bg.clone()).or_else(|| g.idle_bg.clone())
        } else {
            g.preview_bg.clone().or_else(|| g.idle_bg.clone())
        };
        let active_flashes: Vec<HitFlash> = g
            .flashes
            .iter()
            .copied()
            .filter(|f| now_inst.duration_since(f.born).as_millis() < 240)
            .collect();
        (
            g.active,
            g.chart_name.clone(),
            g.chart_id,
            g.chart_level.clone(),
            g.chart_difficulty,
            g.game_score,
            g.track_length,
            g.notes.clone(),
            g.multi_flags.clone(),
            g.marks.iter().copied().collect::<Vec<_>>(),
            active_flashes,
            g.counts,
            g.early_kind,
            g.late_kind,
            g.err_hist,
            g.err_hist_fine.0,
            avg,
            var.sqrt(),
            g.chart_time,
            bg,
            g.ending_summary,
            g.non_perfect_events.clone(),
        )
    } else {
        (
            false,
            String::new(),
            None,
            String::new(),
            0.0,
            0,
            0.0,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            [0; 4],
            [0; 4],
            [0; 4],
            [0; 32],
            [0; 96],
            0.0,
            0.0,
            0.0,
            None,
            None,
            Vec::new(),
        )
    };

    // Sample PLT's exact top slice [0..1, 0..plt_ratio] from the shared blurred canvas
    // so PLT + PLM + PLG surround form ONE completely seamless continuous backdrop!
    let layout = crate::spout_out::get_broadcast_layout();
    let cur_ver = crate::companion_ui::shared_artwork_version()
        .wrapping_mul(31)
        .wrapping_add(crate::spout_out::broadcast_layout_version());
    if surf.bg_ver != cur_ver || surf.bg_pixels.len() != (w * h * 4) as usize {
        let ((u0, v0, u1, v1), _, _) = layout.uv_slices();
        let (_ver, bg, thumb) = crate::companion_ui::sample_shared_canvas_bgra(
            w, h, u0, v0, u1, v1,
        );
        surf.bg_pixels = bg;
        surf.thumb = thumb;
        surf.bg_ver = cur_ver;
    }
    let pixels = &mut surf.buf[..];
    pixels.copy_from_slice(&surf.bg_pixels);

    let sh = (h as f32 / 200.0).clamp(0.6, 8.0);
    let sw = (w as f32 / 1536.0).clamp(0.5, 8.0);
    // Scale UI typography comfortably when Track is tall instead of capping tightly to width
    let s_ui = (sh * 0.65 + sw * 0.35).min(sh * 1.15).min(sw * 1.85).max(0.75);
    let sx = |v: f32| -> i32 { (v * s_ui).round().max(1.0) as i32 };
    let sy = |v: f32| -> i32 { (v * sh).round().max(1.0) as i32 };
    let px1 = (sh * 0.5).round().max(1.0) as i32; // 1 physical pixel under 2x SSAA

    use crate::companion_ui::{
        draw_text_line, ellipsize_text, measure_text_px, FontRole,
    };

    // ===== MINIMALIST IDLE / TOURNAMENT PRE-MATCH WAITING MODE (!active) =====
    if !active {
        static START_INST: OnceCell<Instant> = OnceCell::new();
        let t_sec = START_INST.get_or_init(Instant::now).elapsed().as_secs_f32();
        let pulse = 0.5 + 0.5 * (t_sec * 2.2).sin();

        // Subtle neutral dark frosted glass veil (zero inner-edge seams across all 4 layouts)
        blend_rect(pixels, w, h, 0, 0, w, h, 22, 23, 26, 146);

        // Dedicated Non-Redundant Tournament Pre-Match Data UI (Song identity lives exclusively on PLG below!)
        if crate::mirror::host_tournament_mode() {
            if let Some(brief) = crate::mirror::get_tournament_chart_briefing() {
                let cx = w / 2;
                let bar_h = sy(2.2).max(2);
                let bar_y0 = if layout.arrangement.track_bottom() { h - bar_h } else { 0 };
                let bar_half = ((w as f32 * (0.16 + 0.10 * pulse)).round() as i32).max(60);
                blend_rect(pixels, w, h, 0, bar_y0, w, bar_y0 + bar_h, 255, 255, 255, 20);
                blend_rect(pixels, w, h, cx - bar_half, bar_y0, cx + bar_half, bar_y0 + bar_h, 88, 218, 255, (135.0 + 110.0 * pulse) as u8);

                let pad_x = sx(22.0);
                let pad_y = sy(14.0);
                let card_y0 = pad_y;
                let card_y1 = h - pad_y;
                let gap = sx(16.0);
                let inner_w = (w - pad_x * 2 - gap).max(sx(400.0));
                let left_w = (inner_w as f32 * 0.30).round() as i32;
                let right_w = (inner_w - left_w).max(sx(240.0));

                let x_left = pad_x;
                let x_right = x_left + left_w + gap;

                let draw_card = |buf: &mut [u8], x0: i32, pw: i32| {
                    let rad = (px1 * 10).max(8);
                    crate::companion_ui::draw_winui_acrylic_card(
                        buf,
                        w,
                        h,
                        x0,
                        card_y0,
                        x0 + pw,
                        card_y1,
                        rad,
                        24,
                        25,
                        28,
                        162,
                        px1,
                        255,
                        255,
                        255,
                        24,
                    );
                };

                // --- Card 1 (Left 30%): Note Counts & Composition ---
                draw_card(pixels, x_left, left_w);
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(14.0) as f32,
                    (x_left + sx(14.0)) as f32,
                    (card_y0 + sy(20.0)) as f32,
                    crate::stl!("chart-data"),
                    (244, 248, 255, 252),
                    false,
                    true,
                );

                let top_stat_y = (card_y0 + sy(56.0)) as f32;
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(21.0) as f32,
                    (x_left + sx(16.0)) as f32,
                    top_stat_y,
                    &format!("物量 {}", brief.total_notes),
                    (255, 255, 255, 255),
                    true,
                    true,
                );
                crate::companion_ui::draw_text_right(
                    pixels,
                    w,
                    h,
                    FontRole::Regular,
                    sx(14.0) as f32,
                    (x_left + left_w - sx(16.0)) as f32,
                    top_stat_y,
                    &format!("多押 {}", brief.chord_notes),
                    (255, 224, 128, 242),
                    true,
                    true,
                );

                let bar_x0 = x_left + sx(16.0);
                let bar_x1 = x_left + left_w - sx(16.0);
                let bar_w_tot = (bar_x1 - bar_x0).max(20);
                let bar_y0 = card_y0 + sy(82.0);
                let bar_y1 = bar_y0 + sy(12.0);
                blend_rect(pixels, w, h, bar_x0, bar_y0, bar_x1, bar_y1, 255, 255, 255, 20);
                let tot_n = brief.total_notes.max(1) as f32;
                let seg_cols = [
                    (96, 212, 255),
                    (128, 176, 255),
                    (255, 224, 118),
                    (255, 118, 168),
                ];
                let mut sx_cur = bar_x0;
                for ti in 0..4 {
                    if brief.type_counts[ti] == 0 {
                        continue;
                    }
                    let sw_seg = if ti == 3 {
                        (bar_x1 - sx_cur).max(0)
                    } else {
                        ((brief.type_counts[ti] as f32 / tot_n) * bar_w_tot as f32).round() as i32
                    };
                    let (r, g_c, b) = seg_cols[ti];
                    blend_rect(pixels, w, h, sx_cur, bar_y0, (sx_cur + sw_seg).min(bar_x1), bar_y1, r, g_c, b, 234);
                    sx_cur = (sx_cur + sw_seg).min(bar_x1);
                }

                let comp_str = format!(
                    "TAP {}   HOLD {}   DRAG {}   FLICK {}",
                    brief.type_counts[0], brief.type_counts[1], brief.type_counts[2], brief.type_counts[3]
                );
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    sx(13.0) as f32,
                    (x_left + sx(16.0)) as f32,
                    (card_y0 + sy(116.0)) as f32,
                    &comp_str,
                    (218, 232, 250, 245),
                    true,
                    true,
                );

                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(13.5) as f32,
                    (x_left + sx(16.0)) as f32,
                    (card_y1 - sy(20.0)) as f32,
                    &format!("峰值 {} NPS", brief.peak_nps),
                    (112, 238, 178, 248),
                    true,
                    true,
                );
                crate::companion_ui::draw_text_right(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(13.5) as f32,
                    (x_left + left_w - sx(16.0)) as f32,
                    (card_y1 - sy(20.0)) as f32,
                    &format!("均值 {:.2} NPS", brief.avg_nps),
                    (176, 206, 242, 240),
                    true,
                    true,
                );

                // --- Card 2 (Right 70%): Expansive Full-Song NPS Curve ---
                draw_card(pixels, x_right, right_w);
                draw_text_line(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(14.0) as f32,
                    (x_right + sx(14.0)) as f32,
                    (card_y0 + sy(20.0)) as f32,
                    crate::stl!("note-density-nps"),
                    (244, 248, 255, 252),
                    false,
                    true,
                );

                let gx0 = x_right + sx(18.0);
                let gx1 = x_right + right_w - sx(18.0);
                let gw = (gx1 - gx0).max(60);
                let gy0 = card_y0 + sy(38.0);
                let gy1 = card_y1 - sy(26.0);
                let gh = (gy1 - gy0).max(30);
                blend_rect(pixels, w, h, gx0, gy0, gx1, gy1, 4, 8, 16, 140);
                let max_d = brief
                    .density_bins
                    .iter()
                    .copied()
                    .fold(1.0f32, f32::max)
                    .max(brief.peak_nps as f32 * 0.75)
                    .max(1.0);
                let avg_y = gy1 - (((brief.avg_nps / max_d).clamp(0.0, 1.0)) * (gh - sy(6.0)) as f32).round() as i32;
                blend_rect(pixels, w, h, gx0, avg_y.clamp(gy0, gy1 - px1), gx1, (avg_y + px1).clamp(gy0 + px1, gy1), 132, 214, 255, 58);
                blend_rect(pixels, w, h, gx0, gy1 - px1, gx1, gy1, 255, 255, 255, 48);

                let n_bins = brief.density_bins.len().max(1);
                let bar_gap = (px1 / 2).max(1);
                for (bi, &nps_v) in brief.density_bins.iter().enumerate() {
                    if nps_v <= 0.01 {
                        continue;
                    }
                    let ratio = (nps_v / max_d).clamp(0.0, 1.0);
                    let bh = (ratio * (gh - sy(6.0)) as f32).round().max(2.0) as i32;
                    let bx0 = gx0 + (bi as i32 * gw) / n_bins as i32 + bar_gap / 2;
                    let bx1 = (gx0 + ((bi as i32 + 1) * gw) / n_bins as i32 - bar_gap / 2).max(bx0 + 1);
                    let (r, g_c, b) = if ratio >= 0.82 {
                        (255, 118, 158)
                    } else if ratio >= 0.52 {
                        (255, 222, 112)
                    } else {
                        (88, 212, 255)
                    };
                    blend_rect(pixels, w, h, bx0, gy1 - bh, bx1, gy1 - px1, r, g_c, b, 226);
                    blend_rect(pixels, w, h, bx0, gy1 - bh, bx1, (gy1 - bh + px1 * 2).min(gy1), 255, 255, 255, 105);
                }

                let tot_s = brief.track_length as u32;
                let mid_s = tot_s / 2;
                let tick_y = (gy1 + sy(13.0)) as f32;
                let tick_px = sx(10.5) as f32;
                let tcol = (156, 176, 204, 225);
                draw_text_line(pixels, w, h, FontRole::Phigros, tick_px, gx0 as f32, tick_y, "0:00", tcol, false, true);
                crate::companion_ui::draw_text_center(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    tick_px,
                    (gx0 + gw / 2) as f32,
                    tick_y,
                    &format!("{}:{:02}", mid_s / 60, mid_s % 60),
                    tcol,
                    false,
                    true,
                );
                crate::companion_ui::draw_text_right(
                    pixels,
                    w,
                    h,
                    FontRole::Phigros,
                    tick_px,
                    gx1 as f32,
                    tick_y,
                    &format!("{}:{:02}", tot_s / 60, tot_s % 60),
                    tcol,
                    false,
                    true,
                );
                return;
            }
        }

        // Soft breathing horizontal accent light bar at outer edge of PLT (top when top-docked, bottom when bottom-docked)
        let connected = crate::mirror::get_connected_peer().is_some()
            || (crate::mirror::host_tournament_mode() && !crate::mirror::list_hub_clients().is_empty());
        let (br, bg_c, bb) = if connected { (90, 232, 160) } else { (255, 212, 96) };
        let bar_half = ((w as f32 * (0.12 + 0.08 * pulse)).round() as i32).max(40);
        let cx = w / 2;
        let bar_h = sy(2.0).max(2);
        let bar_y0 = if layout.arrangement.track_bottom() { h - bar_h } else { 0 };
        blend_rect(pixels, w, h, 0, bar_y0, w, bar_y0 + bar_h, 255, 255, 255, 18);
        blend_rect(pixels, w, h, cx - bar_half, bar_y0, cx + bar_half, bar_y0 + bar_h, br, bg_c, bb, (115.0 + 110.0 * pulse) as u8);

        let title_px = sx(23.0) as f32;
        let sub_px = sx(14.5) as f32;
        let title_str = "Track";
        let title_w = measure_text_px(FontRole::Bold, title_px, title_str, false);

        let (status_str, status_rgba, status_tag) = if crate::mirror::host_tournament_mode() {
            let n = crate::mirror::list_hub_clients().len();
            if n > 0 {
                (crate::stl!("waiting-for-chart").to_string(), (110, 242, 168, 245), None)
            } else {
                (crate::stl!("waiting-for-device").to_string(), (255, 214, 108, 240), None)
            }
        } else if let Some(peer) = crate::mirror::get_connected_peer() {
            let s = crate::mirror::get_peer_status()
                .filter(|st| !st.trim().is_empty())
                .unwrap_or_else(|| format!("已连接到 {peer}"));
            (s, (110, 242, 168, 245), crate::mirror::get_peer_status_tag())
        } else {
            (crate::stl!("waiting-for-connection").to_string(), (255, 214, 108, 240), None)
        };
        let status_w = measure_text_px(FontRole::Regular, sub_px, &status_str, false);
        let tag_gap = sx(9.0) as f32;
        let tag_w = status_tag
            .as_deref()
            .map(|t| measure_text_px(FontRole::Phigros, sub_px * 0.94, t, false))
            .unwrap_or(0.0);
        let total_sub_w = if tag_w > 0.0 { status_w + tag_gap + tag_w } else { status_w };

        let title_cy = (h as f32) * 0.40;
        let sub_cy = (h as f32) * 0.65;

        let _ = (pulse, br, bg_c, bb);

        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            title_px,
            (cx as f32) - title_w * 0.5,
            title_cy,
            title_str,
            (246, 250, 255, 255),
            false,
            true,
        );
        let sub_x = (cx as f32) - total_sub_w * 0.5;
        draw_text_line(pixels, w, h, FontRole::Regular, sub_px, sub_x, sub_cy, &status_str, status_rgba, false, true);
        if let Some(tag) = status_tag.as_deref() {
            draw_text_line(
                pixels,
                w,
                h,
                FontRole::Phigros,
                sub_px * 0.94,
                sub_x + status_w + tag_gap,
                sub_cy,
                tag,
                (154, 168, 190, 230),
                false,
                true,
            );
        }
        return;
    }

    // ===== ENDING SUMMARY MODE: non-redundant deep analytics + dedicated large offset histogram =====
    if let Some(sum) = ending_summary {
        static END_INST: OnceCell<Instant> = OnceCell::new();
        let t_sec = END_INST.get_or_init(Instant::now).elapsed().as_secs_f32();
        let pulse = 0.5 + 0.5 * (t_sec * 2.2).sin();

        // Match gameplay neutral acrylic veil (alpha 96) so PLT + PLM share one unbroken backdrop!
        blend_rect(pixels, w, h, 0, 0, w, h, 22, 23, 26, 96);
        // Outer-edge breathing accent light bar (gold for Tournament #1, cyan otherwise)
        let cx = w / 2;
        let bar_h = sy(2.2).max(2);
        let bar_y0 = if layout.arrangement.track_bottom() { h - bar_h } else { 0 };
        let bar_half = ((w as f32 * (0.16 + 0.10 * pulse)).round() as i32).max(60);
        let (top_r, top_g, top_b) = if sum.tournament.is_some_and(|tm| tm.round_rank == 1) {
            (255, 218, 98)
        } else {
            (82, 214, 255)
        };
        blend_rect(pixels, w, h, 0, bar_y0, w, bar_y0 + bar_h, 255, 255, 255, 22);
        blend_rect(pixels, w, h, cx - bar_half, bar_y0, cx + bar_half, bar_y0 + bar_h, top_r, top_g, top_b, (135.0 + 115.0 * pulse) as u8);

        let pad_x = sx(22.0);
        let pad_y = sy(14.0);
        let card_y0 = pad_y;
        let card_y1 = h - pad_y;
        let gap = sx(14.0);
        let inner_w = (w - pad_x * 2 - gap * 2).max(sx(400.0));
        let left_w = (inner_w as f32 * 0.27).round() as i32;
        let mid_w = (inner_w as f32 * 0.43).round() as i32;
        let right_w = (inner_w - left_w - mid_w).max(sx(180.0));

        let x_left = pad_x;
        let x_mid = x_left + left_w + gap;
        let x_right = x_mid + mid_w + gap;

        let draw_panel = |buf: &mut [u8], x0: i32, pw: i32| {
            let rad = (px1 * 10).max(8);
            crate::companion_ui::draw_winui_acrylic_card(
                buf,
                w,
                h,
                x0,
                card_y0,
                x0 + pw,
                card_y1,
                rad,
                24,
                25,
                28,
                160,
                px1,
                255,
                255,
                255,
                24,
            );
        };

        // ----- PANEL 1 (Left): TIMING STATS -----
        draw_panel(pixels, x_left, left_w);
        let p1_title = if let Some(tm) = sum.tournament {
            format!("{} · 偏移统计", tm.seat)
        } else {
            crate::stl!("offset-stats").to_string()
        };
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(14.0) as f32,
            (x_left + sx(14.0)) as f32,
            (card_y0 + sy(20.0)) as f32,
            &p1_title,
            (244, 248, 255, 252),
            false,
            true,
        );

        let row1_y = (card_y0 + sy(58.0)) as f32;
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sx(26.0) as f32,
            (x_left + sx(16.0)) as f32,
            row1_y,
            &format!("±{:.1}ms", std_ms),
            (255, 255, 255, 255),
            true,
            true,
        );
        crate::companion_ui::draw_text_right(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(18.5) as f32,
            (x_left + left_w - sx(16.0)) as f32,
            row1_y,
            &format!("平均 {:+.1}ms", avg_ms),
            if avg_ms.abs() <= 3.0 {
                (96, 238, 168, 250)
            } else if avg_ms < 0.0 {
                (128, 212, 255, 250)
            } else {
                (255, 178, 138, 250)
            },
            true,
            true,
        );

        let el_summary = format!("偏早 {}   /   偏晚 {}", sum.early, sum.late);
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Regular,
            sx(13.5) as f32,
            (x_left + sx(16.0)) as f32,
            (card_y0 + sy(94.0)) as f32,
            &el_summary,
            (186, 206, 232, 238),
            true,
            true,
        );

        let p_el = format!("PERFECT   -{} / +{}", early_k[0], late_k[0]);
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sx(13.5) as f32,
            (x_left + sx(16.0)) as f32,
            (card_y1 - sy(44.0)) as f32,
            &p_el,
            (255, 228, 128, 248),
            true,
            true,
        );
        let g_el = format!("GOOD   -{} / +{}", early_k[1], late_k[1]);
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sx(13.5) as f32,
            (x_left + sx(16.0)) as f32,
            (card_y1 - sy(20.0)) as f32,
            &g_el,
            (136, 214, 255, 245),
            true,
            true,
        );

        // ----- PANEL 2 (Center): 96-BIN OFFSET HISTOGRAM -----
        draw_panel(pixels, x_mid, mid_w);
        let p2_title = if let Some(tm) = sum.tournament {
            format!("{} · 误差分布", tm.seat)
        } else {
            crate::stl!("error-dist").to_string()
        };
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(14.0) as f32,
            (x_mid + sx(14.0)) as f32,
            (card_y0 + sy(20.0)) as f32,
            &p2_title,
            (244, 248, 255, 252),
            false,
            true,
        );

        let hx0 = x_mid + sx(18.0);
        let hx1 = x_mid + mid_w - sx(18.0);
        let hw = (hx1 - hx0).max(64);
        let hy0 = card_y0 + sy(38.0);
        let hy1 = card_y1 - sy(28.0);
        let hh = (hy1 - hy0).max(32);

        blend_rect(pixels, w, h, hx0, hy0, hx1, hy1, 4, 8, 16, 138);
        let p_left_x = hx0 + ((hw as f32) * 0.15).round() as i32;
        let p_right_x = hx0 + ((hw as f32) * 0.85).round() as i32;
        let zero_x = hx0 + hw / 2;
        blend_rect(pixels, w, h, p_left_x, hy0, p_left_x + px1, hy1, 255, 224, 118, 56);
        blend_rect(pixels, w, h, p_right_x, hy0, p_right_x + px1, hy1, 255, 224, 118, 56);
        blend_rect(pixels, w, h, zero_x, hy0, zero_x + px1, hy1, 255, 255, 255, 115);
        blend_rect(pixels, w, h, hx0, hy1 - px1, hx1, hy1, 255, 255, 255, 48);

        let hist_max = err_hist_fine.iter().copied().max().unwrap_or(1).max(1) as f32;
        let bar_gap = (px1 / 2).max(1);
        for (bi, &cnt) in err_hist_fine.iter().enumerate() {
            if cnt == 0 {
                continue;
            }
            let bh = ((cnt as f32 / hist_max) * (hh - sy(6.0)) as f32).round().max(3.0) as i32;
            let bx0 = hx0 + (bi as i32 * hw) / 96 + bar_gap / 2;
            let bx1 = (hx0 + ((bi as i32 + 1) * hw) / 96 - bar_gap / 2).max(bx0 + 1);
            let norm_pos = (bi as f32 + 0.5) / 48.0 - 1.0;
            let (r, g_c, b) = if norm_pos.abs() < 0.70 {
                (255, 224, 116)
            } else {
                (104, 210, 255)
            };
            blend_rect(pixels, w, h, bx0, hy1 - bh, bx1, hy1 - px1, r, g_c, b, 232);
            blend_rect(pixels, w, h, bx0, hy1 - bh, bx1, (hy1 - bh + px1 * 2).min(hy1), 255, 255, 255, 110);
        }

        let tick_y = (hy1 + sy(14.0)) as f32;
        let tick_px = sx(10.5) as f32;
        let tick_col = (156, 174, 200, 225);
        draw_text_line(pixels, w, h, FontRole::Phigros, tick_px, hx0 as f32, tick_y, "-160ms", tick_col, false, true);
        crate::companion_ui::draw_text_center(pixels, w, h, FontRole::Phigros, tick_px, p_left_x as f32, tick_y, "-80ms", (255, 224, 128, 228), false, true);
        crate::companion_ui::draw_text_center(pixels, w, h, FontRole::Phigros, tick_px, zero_x as f32, tick_y, "0ms", (244, 250, 255, 245), false, true);
        crate::companion_ui::draw_text_center(pixels, w, h, FontRole::Phigros, tick_px, p_right_x as f32, tick_y, "+80ms", (255, 224, 128, 228), false, true);
        crate::companion_ui::draw_text_right(pixels, w, h, FontRole::Phigros, tick_px, hx1 as f32, tick_y, "+160ms", tick_col, false, true);

        // ----- PANEL 3 (Right): TOURNAMENT ERROR TIMELINE or NORMAL CHART DATA -----
        draw_panel(pixels, x_right, right_w);
        if let Some(tm) = sum.tournament {
            draw_text_line(
                pixels,
                w,
                h,
                FontRole::Bold,
                sx(14.0) as f32,
                (x_right + sx(14.0)) as f32,
                (card_y0 + sy(20.0)) as f32,
                &format!("{} · 失误分布", tm.seat),
                (244, 248, 255, 252),
                false,
                true,
            );

            let ex0 = x_right + sx(16.0);
            let ex1 = x_right + right_w - sx(16.0);
            let ew = (ex1 - ex0).max(60);
            let ey0 = card_y0 + sy(38.0);
            let ey1 = card_y1 - sy(28.0);
            let eh = (ey1 - ey0).max(28);
            blend_rect(pixels, w, h, ex0, ey0, ex1, ey1, 4, 8, 16, 142);

            let eff_len = track_len.max(1.0);
            const E_BINS: usize = 72;
            let mut d_bins = [0u32; E_BINS];
            for n in &notes {
                let bi = ((n.time / eff_len) * E_BINS as f64).floor().clamp(0.0, (E_BINS - 1) as f64) as usize;
                d_bins[bi] += 1;
            }
            let d_max = d_bins.iter().copied().max().unwrap_or(1).max(1) as f32;
            for (bi, &dc) in d_bins.iter().enumerate() {
                if dc == 0 {
                    continue;
                }
                let bh = ((dc as f32 / d_max) * (eh - sy(8.0)) as f32).round().max(2.0) as i32;
                let bx0 = ex0 + (bi as i32 * ew) / E_BINS as i32;
                let bx1 = (ex0 + ((bi as i32 + 1) * ew) / E_BINS as i32).max(bx0 + 1);
                blend_rect(pixels, w, h, bx0, ey1 - bh, bx1, ey1 - px1, 88, 142, 198, 42);
            }
            blend_rect(pixels, w, h, ex0, ey1 - px1, ex1, ey1, 255, 255, 255, 42);

            let non_p_total = sum.counts[1] + sum.counts[2] + sum.counts[3];
            if non_p_total == 0 && non_perfect_events.is_empty() {
                crate::companion_ui::draw_text_center(
                    pixels,
                    w,
                    h,
                    FontRole::Bold,
                    sx(14.5) as f32,
                    (ex0 + ew / 2) as f32,
                    (ey0 + eh / 2) as f32,
                    crate::stl!("no-misses"),
                    (255, 226, 112, 248),
                    false,
                    true,
                );
            } else {
                let tick_w = (px1 * 2).max(2);
                for &(ht, hk) in &non_perfect_events {
                    let rx = ex0 + (((ht / eff_len).clamp(0.0, 1.0)) * (ew - tick_w) as f64).round() as i32;
                    match hk {
                        1 => {
                            blend_rect(
                                pixels,
                                w,
                                h,
                                rx,
                                ey0 + (eh * 42) / 100,
                                rx + tick_w,
                                ey1 - px1,
                                92,
                                214,
                                255,
                                215,
                            );
                        }
                        2 => {
                            blend_rect(
                                pixels,
                                w,
                                h,
                                rx,
                                ey0 + (eh * 20) / 100,
                                rx + tick_w + px1,
                                ey1 - px1,
                                255,
                                168,
                                82,
                                235,
                            );
                        }
                        _ => {
                            blend_rect(
                                pixels,
                                w,
                                h,
                                rx,
                                ey0 + sy(3.0),
                                rx + tick_w + px1,
                                ey1 - px1,
                                255,
                                82,
                                112,
                                248,
                            );
                        }
                    }
                }
            }

            let tot_s = eff_len as u32;
            let foot1_y = (ey1 + sy(14.0)) as f32;
            draw_text_line(
                pixels,
                w,
                h,
                FontRole::Phigros,
                sx(10.5) as f32,
                ex0 as f32,
                foot1_y,
                "0:00",
                (156, 174, 200, 225),
                false,
                true,
            );
            crate::companion_ui::draw_text_right(
                pixels,
                w,
                h,
                FontRole::Phigros,
                sx(10.5) as f32,
                ex1 as f32,
                foot1_y,
                &format!("{}:{:02}", tot_s / 60, tot_s % 60),
                (156, 174, 200, 225),
                false,
                true,
            );
            return;
        }

        // Normal Single-Player Mode Panel 3: Chart Data
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(14.0) as f32,
            (x_right + sx(14.0)) as f32,
            (card_y0 + sy(20.0)) as f32,
            crate::stl!("chart-data"),
            (244, 248, 255, 252),
            false,
            true,
        );

        let mut type_cnt = [0u32; 4];
        for n in &notes {
            type_cnt[(n.kind as usize).min(3)] += 1;
        }
        let mut peak_nps = 0usize;
        let mut l_idx = 0usize;
        for r_idx in 0..notes.len() {
            while l_idx < r_idx && notes[r_idx].time - notes[l_idx].time > 1.0 {
                l_idx += 1;
            }
            let win = r_idx - l_idx + 1;
            if win > peak_nps {
                peak_nps = win;
            }
        }
        let avg_nps = if track_len > 0.1 {
            notes.len() as f64 / track_len
        } else {
            0.0
        };

        let nps_y = (card_y0 + sy(56.0)) as f32;
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(18.5) as f32,
            (x_right + sx(16.0)) as f32,
            nps_y,
            &format!("峰值 {peak_nps} NPS"),
            (112, 236, 176, 250),
            true,
            true,
        );
        crate::companion_ui::draw_text_right(
            pixels,
            w,
            h,
            FontRole::Bold,
            sx(16.5) as f32,
            (x_right + right_w - sx(16.0)) as f32,
            nps_y,
            &format!("均值 {avg_nps:.1} NPS"),
            (198, 218, 244, 240),
            true,
            true,
        );

        let bar_x0 = x_right + sx(16.0);
        let bar_x1 = x_right + right_w - sx(16.0);
        let bar_w_tot = (bar_x1 - bar_x0).max(20);
        let bar_y0 = card_y0 + sy(80.0);
        let bar_y1 = bar_y0 + sy(12.0);
        blend_rect(pixels, w, h, bar_x0, bar_y0, bar_x1, bar_y1, 255, 255, 255, 20);
        let tot_n = notes.len().max(1) as f32;
        let seg_cols = [
            (96, 212, 255),
            (128, 176, 255),
            (255, 224, 118),
            (255, 118, 168),
        ];
        let mut sx_cur = bar_x0;
        for ti in 0..4 {
            if type_cnt[ti] == 0 {
                continue;
            }
            let sw_seg = if ti == 3 {
                (bar_x1 - sx_cur).max(0)
            } else {
                ((type_cnt[ti] as f32 / tot_n) * bar_w_tot as f32).round() as i32
            };
            let (r, g, b) = seg_cols[ti];
            blend_rect(pixels, w, h, sx_cur, bar_y0, (sx_cur + sw_seg).min(bar_x1), bar_y1, r, g, b, 232);
            sx_cur = (sx_cur + sw_seg).min(bar_x1);
        }

        let comp_y = (card_y0 + sy(112.0)) as f32;
        let comp_str = format!(
            "TAP {}   HOLD {}   DRAG {}   FLICK {}",
            type_cnt[0], type_cnt[1], type_cnt[2], type_cnt[3]
        );
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sx(12.5) as f32,
            (x_right + sx(16.0)) as f32,
            comp_y,
            &comp_str,
            (214, 228, 248, 240),
            true,
            true,
        );

        let mins = (track_len as u32) / 60;
        let secs = (track_len as u32) % 60;
        let spec_str = match chart_id {
            Some(id) => format!("#{id}  ·  {chart_diff:.1}  ·  {mins}:{secs:02}"),
            None => format!("{chart_diff:.1}  ·  {mins}:{secs:02}"),
        };
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sx(13.0) as f32,
            (x_right + sx(16.0)) as f32,
            (card_y1 - sy(20.0)) as f32,
            &spec_str,
            (162, 184, 214, 230),
            true,
            true,
        );
        return;
    }

    // ===== ACTIVE GAMEPLAY: Base neutral acrylic veil matches PLM (alpha 96) =====
    blend_rect(pixels, w, h, 0, 0, w, h, 22, 23, 26, 96);

    // ===== HEADER / METADATA BAR (Top when Track is Top, Bottom when Track is Bottom) =====
    let track_bottom = layout.arrangement.track_bottom();
    let header_h = (h as f32 * 0.20).round().max(36.0) as i32;
    let header_y0 = if track_bottom { h - header_h } else { 0 };
    let pad_x = sx(18.0);
    blend_rect(pixels, w, h, 0, header_y0, w, header_y0 + header_h, 20, 21, 24, 112);
    if track_bottom {
        blend_rect(pixels, w, h, 0, header_y0, w, header_y0 + px1, 255, 255, 255, 22);
    } else {
        blend_rect(pixels, w, h, 0, header_h - px1, w, header_h, 255, 255, 255, 22);
    }

    let mut left_x = pad_x;
    if let Some((tw, th, ref t_bgra)) = surf.thumb {
        let thumb_h = (header_h - sy(8.0)).max(16);
        let thumb_w = ((thumb_h as f32 * (tw as f32 / th.max(1) as f32)).round() as i32)
            .clamp(thumb_h, thumb_h * 2 + thumb_h / 2);
        let tx = left_x;
        let ty = header_y0 + (header_h - thumb_h) / 2;
        crate::companion_ui::blit_bgra_scaled(pixels, w, h, tx, ty, thumb_w, thumb_h, t_bgra, tw, th);
        // Subtle glass sheen border (1 physical pixel)
        blend_rect(pixels, w, h, tx, ty, tx + thumb_w, ty + px1, 255, 255, 255, 62);
        blend_rect(pixels, w, h, tx, ty + thumb_h - px1, tx + thumb_w, ty + thumb_h, 255, 255, 255, 42);
        blend_rect(pixels, w, h, tx, ty, tx + px1, ty + thumb_h, 255, 255, 255, 50);
        blend_rect(pixels, w, h, tx + thumb_w - px1, ty, tx + thumb_w, ty + thumb_h, 255, 255, 255, 50);
        left_x = tx + thumb_w + sx(12.0);
    } else if let Some(bg) = bg_opt.as_ref() {
        let thumb_h = (header_h - sy(8.0)).max(16);
        let thumb_w = ((thumb_h as f32 * (bg.tw as f32 / bg.th.max(1) as f32)).round() as i32)
            .clamp(thumb_h, thumb_h * 2 + thumb_h / 2);
        let tx = left_x;
        let ty = header_y0 + (header_h - thumb_h) / 2;
        blit_thumb_aspect(pixels, w, h, tx, ty, thumb_w, thumb_h, bg);
        left_x = tx + thumb_w + sx(12.0);
    }

    // Dynamic sliding time window + right-side mini distribution histogram slot
    let left_pad = sx(78.0).min(w / 6);
    let hist_w = sx(46.0);
    let hist_gap = sx(8.0);
    let right_pad = sx(18.0);
    let plot_right = (w - right_pad - hist_w - hist_gap).max(left_pad + 120);
    let gap_y = sy(5.0);
    let font_sm_h = sx(13.0).clamp(12, 96);
    let mid_bar_h = (font_sm_h + sy(5.0)).max(15);
    let bot_pad = sy(8.0);
    let plot_w = (plot_right - left_pad).max(100);
    let total_sec = 7.0f64;
    let cruise_past = 4.48f64;
    let (win_start, win_end) = if track_len <= total_sec {
        (0.0, total_sec.max(track_len))
    } else {
        let ws = (now_t - cruise_past).clamp(0.0, (track_len - total_sec).max(0.0));
        (ws, ws + total_sec)
    };
    let win_span = (win_end - win_start).max(0.001);
    let time_to_x = |t: f64| -> i32 {
        let rel = (t - win_start) / win_span;
        left_pad + (rel * plot_w as f64).round() as i32
    };
    let playhead_x = time_to_x(now_t).clamp(left_pad, plot_right);

    // ===== TOP PANEL: Translucent Frosted 4-Lane Note Timeline (Subtle Hairlines) =====
    let avail_h = (h - header_h - gap_y * 2 - mid_bar_h - bot_pad).max(70);
    let note_top = if track_bottom { bot_pad } else { header_h + gap_y };
    let note_h = (avail_h as f32 * 0.48).round() as i32;
    let note_bot = note_top + note_h;
    crate::companion_ui::draw_winui_acrylic_card(
        pixels,
        w,
        h,
        left_pad,
        note_top,
        plot_right,
        note_bot,
        (px1 * 8).max(6),
        24,
        25,
        28,
        150,
        px1,
        255,
        255,
        255,
        22,
    );

    let lane_h = (note_h / 4).max(10);
    let lane_rgb: [(u8, u8, u8); 4] = [
        (64, 206, 255),  // TAP
        (92, 174, 255),  // HOLD
        (255, 224, 92),  // DRAG
        (255, 92, 148),  // FLICK
    ];
    for i in 0..4 {
        let ly = note_top + i * lane_h;
        if i % 2 == 1 {
            blend_rect(pixels, w, h, left_pad, ly, plot_right, (ly + lane_h).min(note_bot), 255, 255, 255, 8);
        }
        if i > 0 {
            blend_rect(pixels, w, h, left_pad, ly, plot_right, ly + px1, 255, 255, 255, 16);
        }
        let (lr, lg, lb) = lane_rgb[i as usize];
        blend_rect(
            pixels,
            w,
            h,
            pad_x - sx(4.0),
            ly + sy(3.0),
            pad_x - sx(1.5),
            (ly + lane_h - sy(3.0)).max(ly + sy(4.0)),
            lr,
            lg,
            lb,
            235,
        );
    }

    // ===== BOTTOM PANEL: Center-Expanded Nonlinear Hit-Error Graph =====
    let err_top = note_bot + mid_bar_h;
    let err_bot = if track_bottom { header_y0 - gap_y } else { h - bot_pad };
    let err_h = (err_bot - err_top).max(40);
    let err_mid = err_top + err_h / 2;
    let err_half = (err_h as f32 * 0.46) as i32;
    crate::companion_ui::draw_winui_acrylic_card(
        pixels,
        w,
        h,
        left_pad,
        err_top,
        plot_right,
        err_bot,
        (px1 * 8).max(6),
        24,
        25,
        28,
        154,
        px1,
        255,
        255,
        255,
        22,
    );

    let p_half = (err_half as f32 * 0.70) as i32;
    let c_half = (err_half as f32 * ms_to_norm(20.0)) as i32;
    blend_rect(pixels, w, h, left_pad, err_mid - err_half, plot_right, err_mid + err_half, 60, 175, 230, 16);
    blend_rect(pixels, w, h, left_pad, err_mid - p_half, plot_right, err_mid + p_half, 255, 212, 72, 24);
    blend_rect(pixels, w, h, left_pad, err_mid - c_half, plot_right, err_mid + c_half, 255, 245, 190, 12);
    blend_rect(pixels, w, h, left_pad, err_mid, plot_right, err_mid + px1, 255, 236, 165, 118);
    blend_rect(pixels, w, h, left_pad, err_mid - p_half, plot_right, err_mid - p_half + px1, 255, 215, 90, 56);
    blend_rect(pixels, w, h, left_pad, err_mid + p_half, plot_right, err_mid + p_half + px1, 255, 215, 90, 56);

    // ===== RIGHT-SIDE MINI HIT DISTRIBUTION HISTOGRAM =====
    let hist_x0 = plot_right + hist_gap;
    let hist_x1 = w - right_pad;
    blend_rect(pixels, w, h, hist_x0, err_top, hist_x1, err_bot, 7, 10, 18, 148);
    blend_rect(pixels, w, h, hist_x0, err_top, hist_x1, err_top + px1, 255, 255, 255, 22);
    blend_rect(pixels, w, h, hist_x0, err_bot - px1, hist_x1, err_bot, 255, 255, 255, 18);
    blend_rect(pixels, w, h, hist_x0, err_mid, hist_x1, err_mid + px1, 255, 238, 165, 96);
    let max_bin = err_hist.iter().copied().max().unwrap_or(0);
    if max_bin > 0 {
        let inner_w = (hist_x1 - hist_x0 - 6).max(4) as f32;
        for (bi, &cnt) in err_hist.iter().enumerate() {
            if cnt == 0 {
                continue;
            }
            let norm0 = (bi as f32 / 32.0) * 2.0 - 1.0;
            let norm1 = ((bi + 1) as f32 / 32.0) * 2.0 - 1.0;
            let norm_mid = (norm0 + norm1) * 0.5;
            let by0 = (err_mid as f32 + norm0 * err_half as f32).round() as i32;
            let by1 = ((err_mid as f32 + norm1 * err_half as f32).round() as i32).max(by0 + 1);
            let bw = ((cnt as f32 / max_bin as f32) * inner_w).round().max(2.0) as i32;
            let (hr, hg, hb) = if norm_mid.abs() <= 0.70 {
                (255, 220, 92)
            } else {
                (88, 214, 255)
            };
            blend_rect(
                pixels,
                w,
                h,
                hist_x0 + 3,
                by0.max(err_top + 1),
                (hist_x0 + 3 + bw).min(hist_x1 - 3),
                by1.min(err_bot - 1),
                hr,
                hg,
                hb,
                220,
            );
        }
    }

    // Right-side NPS mini card aligned with Note Timeline
    let nps_lo = notes.partition_point(|n| n.time < now_t - 1.0);
    let nps_hi = notes.partition_point(|n| n.time <= now_t + 1.0);
    let nps_val = (nps_hi.saturating_sub(nps_lo)) as f32 * 0.5;
    blend_rect(pixels, w, h, hist_x0, note_top, hist_x1, note_bot, 7, 10, 18, 148);
    blend_rect(pixels, w, h, hist_x0, note_top, hist_x1, note_top + px1, 255, 255, 255, 22);
    blend_rect(pixels, w, h, hist_x0, note_bot - px1, hist_x1, note_bot, 255, 255, 255, 18);
    // Vertical NPS meter bar inside the NPS card
    let nps_fill = (nps_val / 24.0).clamp(0.0, 1.0);
    let nps_bar_h = ((note_bot - note_top - 4) as f32 * nps_fill).round() as i32;
    if nps_bar_h > 0 {
        let (nr, ng, nb) = if nps_val >= 16.0 {
            (255, 110, 145)
        } else if nps_val >= 8.0 {
            (255, 214, 88)
        } else {
            (80, 212, 255)
        };
        blend_rect(pixels, w, h, hist_x0 + 2, (note_bot - 2 - nps_bar_h).max(note_top + 2), hist_x1 - 2, note_bot - 2, nr, ng, nb, 85);
    }

    // Vertical 1-second time grid
    let t_start_sec = win_start.floor() as i64;
    let t_end_sec = win_end.ceil() as i64;
    for s in t_start_sec..=t_end_sec {
        let gx = time_to_x(s as f64);
        if gx > left_pad + 4 && gx < plot_right - 4 {
            blend_rect(pixels, w, h, gx, note_top, gx + px1, note_bot, 255, 255, 255, 24);
            blend_rect(pixels, w, h, gx, err_top, gx + px1, err_bot, 255, 255, 255, 20);
        }
    }

    let mut ema_pts: Vec<(f32, f32)> = Vec::new();
    let note_hw = sx(4.5);
    let note_hh = (lane_h as f32 * 0.34).round().max(3.0) as i32;
    let hold_hh = (lane_h as f32 * 0.22).round().max(2.0) as i32;
    let dot_r = sx(3.5).max(3);

    let vis_min = win_start - 0.5;
    let vis_max = win_end + 0.5;
    let start_i = notes.partition_point(|n| n.end_time < vis_min);
    for (offset, n) in notes[start_i..].iter().enumerate() {
        if n.time > vis_max {
            break;
        }
        let idx = start_i + offset;
        let is_multi = multi_flags.get(idx).copied().unwrap_or(false);
        let lane = (n.kind as i32).clamp(0, 3);
        let cy = note_top + lane * lane_h + lane_h / 2;
        let x0 = time_to_x(n.time).clamp(left_pad, plot_right);
        let x1 = time_to_x(n.end_time).clamp(left_pad, plot_right);
        let past = n.time < now_t;
        let (nr, ng, nb) = lane_rgb[lane as usize];
        let na = if past { 115 } else { 248 };
        if n.kind == 1 && x1 > x0 + note_hw {
            blend_rect(pixels, w, h, x0, cy - hold_hh, x1, cy + hold_hh, nr, ng, nb, if past { 95 } else { 200 });
            if is_multi && !past {
                blend_rect(pixels, w, h, x0 - note_hw / 2 - 1, cy - note_hh - 1, x0 + note_hw / 2 + 2, cy + note_hh + 1, 255, 218, 72, 240);
            }
            blend_rect(pixels, w, h, x0 - note_hw / 2, cy - note_hh, x0 + note_hw / 2 + 1, cy + note_hh, 235, 248, 255, na);
            blend_rect(pixels, w, h, x1 - sx(2.0), cy - hold_hh - 1, x1 + sx(1.0), cy + hold_hh + 1, 220, 240, 255, na);
        } else {
            if is_multi {
                // Authentic Phigros golden highlight outline for simultaneous multi-notes!
                blend_rect(
                    pixels,
                    w,
                    h,
                    x0 - note_hw - 2,
                    cy - note_hh - 2,
                    x0 + note_hw + 2,
                    cy + note_hh + 2,
                    255,
                    218,
                    72,
                    if past { 120 } else { 245 },
                );
            } else if !past {
                blend_rect(pixels, w, h, x0 - note_hw - 1, cy - note_hh - 1, x0 + note_hw + 1, cy + note_hh + 1, nr, ng, nb, 95);
            }
            blend_rect(pixels, w, h, x0 - note_hw, cy - note_hh, x0 + note_hw, cy + note_hh, nr, ng, nb, na);
            if !past {
                let inner_h = (note_hh / 2).max(1);
                blend_rect(pixels, w, h, x0 - note_hw + 1, cy - inner_h, x0 + note_hw - 1, cy + inner_h, 255, 255, 255, 235);
            }
        }
    }

    // Phigros Diamond Hit-Flash Bursts at Playhead!
    for f in &flashes {
        let age = now_inst.duration_since(f.born).as_secs_f32() / 0.24;
        if age >= 1.0 {
            continue;
        }
        let cy = note_top + (f.lane as i32) * lane_h + lane_h / 2;
        let rad = (sx(8.0) as f32 + age * sx(14.0) as f32) as i32;
        let alpha = ((1.0 - age).powi(2) * 210.0) as u8;
        let (fr, fg, fb) = match f.kind {
            0 => (255, 226, 105), // Perfect Gold
            1 => (90, 222, 255),  // Good Cyan
            _ => (200, 120, 255), // Bad Violet
        };
        blend_diamond(pixels, w, h, playhead_x, cy, rad, fr, fg, fb, alpha);
    }

    // High-precision nonlinear hit-error dots + accurate millisecond-space EMA trend curve
    // 1. Collect & chronologically sort timed hits, merging simultaneous chords so the trend line
    //    never jumps backward or spikes on multi-notes, then compute EMA directly in milliseconds.
    let mut timed_hits: Vec<(f64, f32)> = marks
        .iter()
        .filter(|m| m.kind != 3 && m.time >= vis_min && m.time <= vis_max)
        .map(|m| (m.time, m.diff_ms))
        .collect();
    timed_hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged_hits: Vec<(f64, f32)> = Vec::with_capacity(timed_hits.len());
    for (t, ms) in timed_hits {
        if let Some(last) = merged_hits.last_mut() {
            if (t - last.0).abs() <= 0.010 {
                last.1 = (last.1 + ms) * 0.5;
                continue;
            }
        }
        merged_hits.push((t, ms));
    }
    let mut ema_ms_opt: Option<f32> = None;
    for (t, ms) in merged_hits {
        let rel = (t - win_start) / win_span;
        let mx_f = left_pad as f32 + (rel * plot_w as f64) as f32;
        if mx_f < left_pad as f32 || mx_f > plot_right as f32 {
            continue;
        }
        let ema_ms = match ema_ms_opt {
            Some(prev) => prev * 0.58 + ms * 0.42,
            None => ms,
        };
        ema_ms_opt = Some(ema_ms);
        let ey = (err_mid as f32 + ms_to_norm(ema_ms) * err_half as f32)
            .clamp((err_top + dot_r) as f32, (err_bot - dot_r) as f32);
        ema_pts.push((mx_f, ey));
    }

    // 2. Draw high-legibility smooth Catmull-Rom EMA trend curve BEFORE dots so dots sit crisply on top
    if ema_pts.len() >= 2 {
        let max_dx = sx(180.0) as f32;
        let thick = (px1 as f32 * 1.45).clamp(1.5, 3.6);
        let y_min = (err_top + dot_r) as f32;
        let y_max = (err_bot - dot_r) as f32;
        let catmull = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32| -> (f32, f32) {
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * ((2.0 * p1.0)
                    + (-p0.0 + p2.0) * t
                    + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                    + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
            let y = 0.5
                * ((2.0 * p1.1)
                    + (-p0.1 + p2.1) * t
                    + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                    + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
            (x, y.clamp(y_min, y_max))
        };
        let n = ema_pts.len();
        for i in 0..(n - 1) {
            let p1 = ema_pts[i];
            let p2 = ema_pts[i + 1];
            if (p2.0 - p1.0).abs() > max_dx {
                continue;
            }
            let p0 = if i > 0 && (p1.0 - ema_pts[i - 1].0).abs() <= max_dx {
                ema_pts[i - 1]
            } else {
                p1
            };
            let p3 = if i + 2 < n && (ema_pts[i + 2].0 - p2.0).abs() <= max_dx {
                ema_pts[i + 2]
            } else {
                p2
            };
            let steps = (((p2.0 - p1.0).abs() / 6.0).ceil() as usize).clamp(4, 12);
            let mut prev = p1;
            for s in 1..=steps {
                let t = s as f32 / steps as f32;
                let cur = catmull(p0, p1, p2, p3, t);
                let (x0, y0) = prev;
                let (x1, y1) = cur;
                // Soft outer halo for contrast on dark glass
                for dy in [-thick, thick] {
                    aa_line(pixels, w, h, x0, y0 + dy, x1, y1 + dy, 78, 206, 255, 96);
                }
                // Slightly thicker crisp bright cyan-white core
                for dy in [-thick * 0.55, 0.0, thick * 0.55] {
                    aa_line(pixels, w, h, x0, y0 + dy, x1, y1 + dy, 175, 238, 255, 235);
                }
                prev = cur;
            }
        }
    }

    // 3. Draw individual hit-error dots & Miss bars
    for m in &marks {
        if m.time < vis_min || m.time > vis_max {
            continue;
        }
        let mx = time_to_x(m.time);
        if mx < left_pad || mx > plot_right {
            continue;
        }
        let (mr, mg, mb) = match m.kind {
            0 => (255, 224, 92),
            1 => (84, 218, 255),
            2 => (202, 126, 255),
            _ => (255, 82, 82),
        };
        if m.kind == 3 {
            let mw = (dot_r / 2).max(1);
            blend_rect(pixels, w, h, mx - mw, err_top + sy(3.0), mx + mw + 1, err_bot - sy(3.0), mr, mg, mb, 215);
        } else {
            let norm = ms_to_norm(m.diff_ms);
            let y = (err_mid as f32 + norm * err_half as f32).clamp((err_top + dot_r) as f32, (err_bot - dot_r) as f32);
            aa_circle(pixels, w, h, mx as f32, y, dot_r as f32 + 1.8, mr, mg, mb, 72);
            aa_circle(pixels, w, h, mx as f32, y, dot_r as f32, mr, mg, mb, 240);
            aa_circle(pixels, w, h, mx as f32, y, (dot_r as f32 * 0.42).max(1.2), 255, 255, 255, 245);
        }
    }

    // Horizontal edge feathering on both panels so notes/dots glide smoothly in & out
    let fade_w = sx(38.0);
    feather_panel_edges(pixels, &surf.bg_pixels, w, h, left_pad, plot_right, note_top + 1, note_bot - 1, fade_w, 122);
    feather_panel_edges(pixels, &surf.bg_pixels, w, h, left_pad, plot_right, err_top + 1, err_bot - 1, fade_w, 126);

    // Soft glowing Phigros playhead
    blend_rect(pixels, w, h, playhead_x - sx(3.0), note_top, playhead_x + sx(3.0) + px1, note_bot, 80, 200, 255, 42);
    blend_rect(pixels, w, h, playhead_x - px1, note_top, playhead_x + px1 * 2, note_bot, 145, 228, 255, 110);
    blend_rect(pixels, w, h, playhead_x, note_top, playhead_x + px1, note_bot, 255, 255, 255, 255);

    blend_rect(pixels, w, h, playhead_x - sx(3.0), err_top, playhead_x + sx(3.0) + px1, err_bot, 80, 200, 255, 38);
    blend_rect(pixels, w, h, playhead_x - px1, err_top, playhead_x + px1 * 2, err_bot, 145, 228, 255, 100);
    blend_rect(pixels, w, h, playhead_x, err_top, playhead_x + px1, err_bot, 255, 255, 255, 255);

    // Anti-aliased moving-average error needle on right edge of error graph
    let avg_y = (err_mid as f32 + ms_to_norm(avg_ms as f32) * err_half as f32).clamp((err_top + 4) as f32, (err_bot - 4) as f32);
    let rx = plot_right as f32;
    aa_poly(
        pixels,
        w,
        h,
        &[
            (rx + sx(1.0) as f32, avg_y),
            (rx + sx(7.0) as f32, avg_y - sy(4.5) as f32),
            (rx + sx(7.0) as f32, avg_y + sy(4.5) as f32),
        ],
        255,
        235,
        140,
        245,
    );

    // Anti-aliased playhead diamond cap
    let dm = sx(5.0) as f32;
    let px_f = playhead_x as f32;
    let nt_f = note_top as f32;
    aa_poly(
        pixels,
        w,
        h,
        &[
            (px_f, nt_f - dm),
            (px_f + dm, nt_f),
            (px_f, nt_f + dm),
            (px_f - dm, nt_f),
        ],
        255,
        255,
        255,
        255,
    );

    // Seamless bottom edge (no hard divider line or slanted bar)

    // ===== AUTHENTIC PHILIVE / PHIGROS TYPOGRAPHY (ZERO OVERLAP, REFINED HIERARCHY) =====
    let header_cy = header_y0 as f32 + header_h as f32 * 0.50;
    let val_px = sx(17.5) as f32;
    let lbl_px = sx(12.0) as f32;
    let sub_val_px = sx(13.0) as f32;

    // Compute Real-Time ACC & Precision Score (STD Score)
    let total_j = counts.iter().sum::<u32>();
    let acc = if total_j > 0 {
        (counts[0] as f64 + counts[1] as f64 * 0.65) / total_j as f64
    } else {
        1.0
    };
    let std_score = if total_j > 0 {
        let penalty = (-((std_ms / 80.0).powi(2)) * 0.15).exp();
        (1_000_000.0 * acc * penalty).round().clamp(0.0, 1_000_000.0) as u32
    } else {
        0
    };

    // 1. Render RIGHT DASHBOARD FIRST (right-to-left) with structured LABEL + tabular VALUE pairs
    //    so we know the exact `right_limit_x` and NEVER let the song title collide!
    let mut cursor_x = (w - pad_x) as f32;
    let pair_gap = sx(13.0) as f32;
    let inner_gap = sx(4.5) as f32;
    let draw_divider = |buf: &mut [u8], x: f32| {
        let ix = x.round() as i32;
        blend_rect(buf, w, h, ix, header_y0 + sy(9.0), ix + px1, header_y0 + header_h - sy(9.0), 255, 255, 255, 30);
    };

    // Helper: draw `[LABEL] [VALUE]` right-aligned ending at `rx`, returning new `rx`
    let draw_metric = |buf: &mut [u8],
                       rx: f32,
                       label: &str,
                       lbl_col: (u8, u8, u8, u8),
                       val: &str,
                       val_col: (u8, u8, u8, u8),
                       val_size: f32,
                       extra: Option<(&str, (u8, u8, u8, u8))>|
     -> f32 {
        let mut x = rx;
        if let Some((ext, ecol)) = extra {
            let ew = measure_text_px(FontRole::Phigros, sub_val_px, ext, true);
            x -= ew;
            draw_text_line(buf, w, h, FontRole::Phigros, sub_val_px, x, header_cy, ext, ecol, true, true);
            x -= inner_gap * 0.8;
        }
        let vw = measure_text_px(FontRole::Phigros, val_size, val, true);
        x -= vw;
        draw_text_line(buf, w, h, FontRole::Phigros, val_size, x, header_cy, val, val_col, true, true);
        x -= inner_gap;
        let lw = measure_text_px(FontRole::Bold, lbl_px, label, false);
        x -= lw;
        draw_text_line(buf, w, h, FontRole::Bold, lbl_px, x, header_cy, label, lbl_col, false, true);
        x
    };

    let muted_lbl = (148, 163, 184, 230);
    // SCR (Primary visual anchor — pure white, slightly larger)
    let scr_str = format!("{:07}", game_score);
    cursor_x = draw_metric(
        pixels,
        cursor_x,
        "SCR",
        muted_lbl,
        &scr_str,
        (255, 255, 255, 255),
        val_px * 1.06,
        None,
    ) - pair_gap;

    // PTS (Precision score — soft Phigros gold)
    let pts_str = format!("{:07}", std_score);
    cursor_x = draw_metric(
        pixels,
        cursor_x,
        "PTS",
        muted_lbl,
        &pts_str,
        (253, 230, 138, 245),
        val_px,
        None,
    ) - pair_gap * 0.85;
    draw_divider(pixels, cursor_x);
    cursor_x -= pair_gap * 0.85;

    // STD & AVG
    let std_val = format!("±{:.1}ms", std_ms);
    let avg_ext = format!("({:+.1})", avg_ms);
    cursor_x = draw_metric(
        pixels,
        cursor_x,
        "STD",
        muted_lbl,
        &std_val,
        (186, 230, 253, 245),
        val_px * 0.94,
        Some((&avg_ext, (148, 163, 184, 225))),
    ) - pair_gap;

    // ACC
    let acc_val = format!("{:.2}%", acc * 100.0);
    cursor_x = draw_metric(
        pixels,
        cursor_x,
        "ACC",
        muted_lbl,
        &acc_val,
        (248, 250, 255, 255),
        val_px,
        None,
    ) - pair_gap * 0.85;
    draw_divider(pixels, cursor_x);
    cursor_x -= pair_gap * 0.85;

    // M / B / G / P (quiet slate when 0 so non-zero counts pop cleanly!)
    let zero_col = (100, 116, 139, 210);
    let m_str = counts[3].to_string();
    let m_col = if counts[3] > 0 { (252, 140, 140, 250) } else { zero_col };
    cursor_x = draw_metric(pixels, cursor_x, "M", m_col, &m_str, m_col, val_px * 0.96, None) - pair_gap * 0.85;

    let b_str = counts[2].to_string();
    let b_col = if counts[2] > 0 { (196, 170, 255, 245) } else { zero_col };
    cursor_x = draw_metric(pixels, cursor_x, "B", b_col, &b_str, b_col, val_px * 0.96, None) - pair_gap * 0.85;

    let g_str = counts[1].to_string();
    let g_el = format!("(-{}/+{})", early_k[1], late_k[1]);
    let g_col = if counts[1] > 0 { (125, 211, 252, 250) } else { zero_col };
    let g_ext = if counts[1] > 0 {
        Some((g_el.as_str(), (148, 163, 184, 215)))
    } else {
        None
    };
    cursor_x = draw_metric(pixels, cursor_x, "G", g_col, &g_str, g_col, val_px * 0.96, g_ext) - pair_gap * 0.9;

    let p_str = counts[0].to_string();
    let p_el = format!("(-{}/+{})", early_k[0], late_k[0]);
    let p_col = (255, 224, 112, 255);
    cursor_x = draw_metric(
        pixels,
        cursor_x,
        "P",
        p_col,
        &p_str,
        p_col,
        val_px * 0.96,
        Some((&p_el, (156, 170, 192, 220))),
    );

    let right_limit_x = cursor_x - sx(22.0) as f32;

    // 2. Render LEFT IDENTITY BLOCK (clamped & ellipsized so it NEVER overlaps right_limit_x!)
    let mut lx = left_x as f32;
    if let Some(cid) = chart_id {
        let id_str = format!("#{cid}");
        let iw = draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            val_px * 0.88,
            lx,
            header_cy,
            &id_str,
            (152, 166, 188, 235),
            false,
            true,
        );
        lx += iw + sx(10.0) as f32;
    }

    let diff_str = if chart_level.trim().is_empty() {
        format!("{:.1}", chart_diff)
    } else {
        format!("{} ({:.1})", chart_level, chart_diff)
    };
    let prog_str = format!("{} / {}", fmt_mmss_2(now_t), fmt_mmss_2(track_len));
    let diff_w = measure_text_px(FontRole::Bold, val_px * 0.88, &diff_str, false);
    let prog_w = measure_text_px(FontRole::Phigros, val_px * 0.90, &prog_str, true);
    let meta_tail_w = diff_w + prog_w + sx(26.0) as f32;

    let max_title_w = (right_limit_x - lx - meta_tail_w).max(sx(60.0) as f32);
    let safe_title = ellipsize_text(FontRole::Bold, val_px, &chart_name, max_title_w, false);
    if !safe_title.is_empty() {
        let tw = draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            val_px,
            lx,
            header_cy,
            &safe_title,
            (248, 250, 255, 255),
            false,
            true,
        );
        lx += tw + sx(12.0) as f32;
    }
    if lx + diff_w < right_limit_x {
        let dw = draw_text_line(
            pixels,
            w,
            h,
            FontRole::Bold,
            val_px * 0.88,
            lx,
            header_cy,
            &diff_str,
            (138, 214, 255, 245),
            false,
            true,
        );
        lx += dw + sx(13.0) as f32;
    }
    if lx + prog_w <= right_limit_x + sx(4.0) as f32 {
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            val_px * 0.90,
            lx,
            header_cy,
            &prog_str,
            (212, 224, 242, 240),
            true,
            true,
        );
    }

    // 3. Lane labels, nonlinear error axis, time ruler & NPS card in authentic Phigros font
    let sm_px = font_sm_h as f32;
    let lane_labels = ["TAP", "HOLD", "DRAG", "FLICK"];
    for i in 0..4 {
        let ly = note_top + i * lane_h;
        let lcy = ly as f32 + lane_h as f32 * 0.5;
        let (lr, lg, lb) = lane_rgb[i as usize];
        draw_text_line(
            pixels,
            w,
            h,
            FontRole::Phigros,
            sm_px * 0.92,
            (pad_x + sx(4.0)) as f32,
            lcy,
            lane_labels[i as usize],
            (lr, lg, lb, 240),
            false,
            true,
        );
    }

    let axis_rx = (left_pad - sx(8.0)) as f32;
    crate::companion_ui::draw_text_right(
        pixels,
        w,
        h,
        FontRole::Phigros,
        sm_px * 0.88,
        axis_rx,
        (err_top + sy(7.0)) as f32,
        "-160",
        (135, 206, 245, 225),
        true,
        true,
    );
    crate::companion_ui::draw_text_right(
        pixels,
        w,
        h,
        FontRole::Phigros,
        sm_px * 0.92,
        axis_rx,
        err_mid as f32,
        "0ms",
        (255, 224, 102, 240),
        true,
        true,
    );
    crate::companion_ui::draw_text_right(
        pixels,
        w,
        h,
        FontRole::Phigros,
        sm_px * 0.88,
        axis_rx,
        (err_bot - sy(7.0)) as f32,
        "+160",
        (252, 165, 145, 225),
        true,
        true,
    );

    // NPS value centered inside the right NPS card
    let nps_num = format!("{:.1}", nps_val);
    let hist_cx = (hist_x0 + hist_x1) as f32 * 0.5;
    let nps_cy = (note_top + note_bot) as f32 * 0.5;
    crate::companion_ui::draw_text_center(
        pixels,
        w,
        h,
        FontRole::Phigros,
        sm_px * 1.12,
        hist_cx,
        nps_cy - sm_px * 0.48,
        &nps_num,
        (246, 250, 255, 250),
        true,
        true,
    );
    crate::companion_ui::draw_text_center(
        pixels,
        w,
        h,
        FontRole::Phigros,
        sm_px * 0.78,
        hist_cx,
        nps_cy + sm_px * 0.56,
        "NPS",
        (148, 195, 232, 220),
        false,
        true,
    );

    let ruler_cy = note_bot as f32 + mid_bar_h as f32 * 0.5;
    for s in t_start_sec..=t_end_sec {
        let gx = time_to_x(s as f64);
        if gx > left_pad + sx(18.0) && gx < plot_right - sx(18.0) && s >= 0 {
            let mins = s / 60;
            let secs = s % 60;
            let ts = format!("{}:{:02}", mins, secs);
            crate::companion_ui::draw_text_center(
                pixels,
                w,
                h,
                FontRole::Phigros,
                sm_px * 0.86,
                gx as f32,
                ruler_cy,
                &ts,
                (182, 198, 224, 215),
                true,
                true,
            );
        }
    }
}

