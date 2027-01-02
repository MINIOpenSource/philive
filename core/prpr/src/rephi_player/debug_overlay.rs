//! Stage debug overlay and flick/touch/hold-break telemetry analyzers.

use super::*;
use crate::ext::RectExt;

impl RephiPlayerScene {
    /// Evaluate targeted Flick telemetry (`(peak_speed, max_disp, min_dist_ratio)`) around `note_time ± flick_range`.
    pub(super) fn analyze_flick_telemetry(&self, line_id: u32, note_id: u32, note_time: f64) -> Option<(f32, f32, f32)> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_hit = (params.drag_flick_half_x * note.judge_area).max(0.01);

        let win = (params.flick_range * params.spd).max(0.14);
        let t0 = (note_time - win).max(0.0);
        let t1 = note_time + win;
        let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < t0);
        let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= t1);
        let slice = &self.touch_frames[i0..i1];
        if slice.is_empty() {
            return Some((0.0, 0.0, 99.0));
        }

        let inv_opt = line.now_transform(&gs.res, &gs.chart.lines).try_inverse();
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);

        let mut min_dist_ratio = 99.0f32;
        let mut peak_speed = 0.0f32;
        let mut max_disp = 0.0f32;

        for (wi, &(ft, ref pts)) in slice.iter().enumerate() {
            for &(px, py) in pts {
                if let Some(ref inv) = inv_opt {
                    let lp = inv.transform_point(&Point::new(px, -py));
                    if lp.x.is_finite() && lp.y.is_finite() {
                        let ratio = (lp.x - note_x).abs() / half_hit;
                        if ratio < min_dist_ratio {
                            min_dist_ratio = ratio;
                        }
                    }
                }
                if wi > 0 {
                    if let Some(&(pt, ref prev_pts)) = slice[..wi]
                        .iter()
                        .rev()
                        .find(|(pt, _)| ft - *pt >= 0.012 && ft - *pt <= 0.070)
                    {
                        let dt = (ft - pt).max(0.001) as f32;
                        if let Some(&(ppx, ppy)) = prev_pts
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                        {
                            let disp = (px - ppx).hypot(py - ppy);
                            let spd = disp / dt;
                            if disp > max_disp {
                                max_disp = disp;
                            }
                            if spd > peak_speed {
                                peak_speed = spd;
                            }
                        }
                    }
                }
            }
        }
        Some((peak_speed, max_disp, min_dist_ratio))
    }

    /// Evaluate nearest touch spatial ratio (`min_dist_ratio`) around `event_time ± 60ms` for any note.
    pub(super) fn analyze_nearest_touch_ratio(&self, line_id: u32, note_id: u32, event_time: f64, is_drag_flick: bool) -> Option<f32> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_base = if is_drag_flick {
            params.drag_flick_half_x
        } else {
            params.tap_hold_half_x
        };
        let half_hit = (half_base * note.judge_area).max(0.01);
        let inv = line.now_transform(&gs.res, &gs.chart.lines).try_inverse()?;
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);

        let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < (event_time - 0.060).max(0.0));
        let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= event_time + 0.060);
        let mut best = 99.0f32;
        for &(_, ref pts) in &self.touch_frames[i0..i1] {
            for &(px, py) in pts {
                let lp = inv.transform_point(&Point::new(px, -py));
                if lp.x.is_finite() {
                    best = best.min((lp.x - note_x).abs() / half_hit);
                }
            }
        }
        Some(best)
    }

    /// Evaluate targeted Hold break cause (`(had_finger, min_dist_ratio)`) at `break_time`.
    pub(super) fn analyze_hold_break(&self, line_id: u32, note_id: u32, break_time: f64) -> Option<(bool, f32)> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_hit = (params.tap_hold_half_x * note.judge_area).max(0.01);

        let idx = self
            .touch_frames
            .partition_point(|(ft, _)| *ft <= break_time + 0.005);
        if idx == 0 {
            return Some((false, 99.0));
        }
        let (_, ref pts) = self.touch_frames[idx - 1];
        if pts.is_empty() {
            return Some((false, 99.0));
        }
        let inv = line.now_transform(&gs.res, &gs.chart.lines).try_inverse()?;
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);
        let mut best_ratio = 99.0f32;
        for &(px, py) in pts {
            let lp = inv.transform_point(&Point::new(px, -py));
            if lp.x.is_finite() {
                best_ratio = best_ratio.min((lp.x - note_x).abs() / half_hit);
            }
        }
        Some((true, best_ratio))
    }

    /// Render the stage debug overlay using the EXACT judgement order, state machine,
    /// and hitboxes from `judge.rs`. Returns `true` if the user clicked a note on stage.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_stage_debug_overlay(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) -> bool {
        let params = self.current_judge_params();
        let (Some(gs), Some(&(rt_w, rt_h, _))) = (self.game_scene.as_mut(), self.render_target.as_ref()) else {
            return false;
        };
        let t = self.play_time;
        let eff_aspect = gs.res.aspect_ratio.max(0.5);

        // Map chart coordinates into the EXACT `gs.res.camera.viewport` sub-rect inside `rt`
        // so `force_aspect_ratio`, 4:3, and letterboxed charts align with 0px offset!
        let (vx, vy, vw, vh) = gs
            .res
            .camera
            .viewport
            .unwrap_or((0, 0, rt_w as i32, rt_h as i32));
        let rtw_f = rt_w.max(1) as f32;
        let rth_f = rt_h.max(1) as f32;
        let sub_x = dx + (vx as f32 / rtw_f) * dw;
        let sub_w = (vw as f32 / rtw_f) * dw;
        let sub_y = dy + ((rth_f - (vy + vh) as f32) / rth_f) * dh;
        let sub_h = (vh as f32 / rth_f) * dh;

        let map_pt = |cx: f32, cy: f32| -> (f32, f32) {
            let sx = sub_x + (cx + 1.0) * 0.5 * sub_w;
            let sy = sub_y + (cy * eff_aspect + 1.0) * 0.5 * sub_h;
            (sx, sy)
        };

        // Fetch current & immediately preceding touches to reconstruct `TouchPhase::Started`
        let cur_idx = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
        let cur_touches: &[(f32, f32)] = if cur_idx > 0 {
            &self.touch_frames[cur_idx - 1].1
        } else {
            &[]
        };
        let prev_frame_touches: &[(f32, f32)] = if cur_idx >= 2
            && (self.touch_frames[cur_idx - 1].0 - self.touch_frames[cur_idx - 2].0) <= 0.080
        {
            &self.touch_frames[cur_idx - 2].1
        } else {
            &[]
        };

        let show_notes = self.debug_note_overlay;
        let show_badges = self.debug_judge_badges;
        let show_trails = self.debug_touch_trails;

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum LinkTargetKind {
            /// Judgement just occurred at `hit_time` (Tap/Drag/Flick hit or HoldStart head hit)
            JudgedHit { lane: u8, kind: u8 },
            /// Active Hold sustain (head already hit, not yet tail-locked)
            HoldSustain,
        }

        struct LinkTarget {
            line_id: usize,
            note_id: usize,
            kind: LinkTargetKind,
            note_x: f32,
            half_hit: f32,
            tr: crate::core::Matrix,
            inv: crate::core::Matrix,
        }
        let mut link_targets: Vec<LinkTarget> = Vec::new();
        let mut clickable_notes: Vec<(usize, f32, f32)> = Vec::new();

        // Scale overlay indicator geometry AND micro-tags smoothly with stage zoom so
        // lines, hitboxes, reticles, and labels stay crisp and proportional at up to 6x zoom.
        let z_geo = self.stage_zoom.powf(0.65).clamp(1.0, 2.4);
        let z_ui = self.stage_zoom.powf(0.35).clamp(1.0, 1.55);

        // Intersect stage clip rect with chart viewport sub-rect (needed by collision reflow)
        let sc_x = clip_x.max(sub_x);
        let sc_y = clip_y.max(sub_y);
        let sc_r = (clip_x + clip_w).min(sub_x + sub_w);
        let sc_b = (clip_y + clip_h).min(sub_y + sub_h);
        let sc_w = (sc_r - sc_x).max(0.0);
        let sc_h = (sc_b - sc_y).max(0.0);

        if sc_w <= 1.0 || sc_h <= 1.0 {
            return false;
        }

        // Screen-space collision-avoidance registry so zoomed/dense tags reflow cleanly instead of colliding
        let placed_tags: std::cell::RefCell<Vec<(f32, f32, f32, f32)>> =
            std::cell::RefCell::new(Vec::with_capacity(32));

        // Helper for WinUI 3 dark rounded pill on stage with automatic collision reflow
        let draw_tag = |ui: &mut Ui, cx: f32, cy: f32, text: &str, fg: Color, bg_alpha: f32| {
            let est_w = (text.chars().count() as f32 * 5.8 * z_ui + 12.0 * z_ui).max(26.0 * z_ui);
            let h = 15.0 * z_ui;
            let pad = 3.0 * z_ui;
            let half_w = est_w * 0.5;
            let half_h = h * 0.5;
            let clamped_cx = cx.clamp(sc_x + half_w + 3.0, (sc_r - half_w - 3.0).max(sc_x + half_w + 3.0));
            let mut final_cy = cy.clamp(sc_y + half_h + 3.0, (sc_b - half_h - 3.0).max(sc_y + half_h + 3.0));
            {
                let mut placed = placed_tags.borrow_mut();
                let overlaps = |x: f32, y: f32, list: &[(f32, f32, f32, f32)]| -> bool {
                    let (l, t, r, b) = (x - half_w, y - half_h, x + half_w, y + half_h);
                    list.iter().any(|&(pl, pt, pr, pb)| {
                        l < pr + pad && r + pad > pl && t < pb + pad && b + pad > pt
                    })
                };
                if overlaps(clamped_cx, final_cy, &placed) {
                    let step = h + pad;
                    for k in 1..=6 {
                        let up = final_cy - step * k as f32;
                        if up - half_h >= sc_y + 2.0 && !overlaps(clamped_cx, up, &placed) {
                            final_cy = up;
                            break;
                        }
                        let dn = final_cy + step * k as f32;
                        if dn + half_h <= sc_b - 2.0 && !overlaps(clamped_cx, dn, &placed) {
                            final_cy = dn;
                            break;
                        }
                    }
                }
                placed.push((
                    clamped_cx - half_w,
                    final_cy - half_h,
                    clamped_cx + half_w,
                    final_cy + half_h,
                ));
            }
            let bx = clamped_cx - half_w;
            let by = final_cy - half_h;
            let rad = (4.5 * z_ui).min(h * 0.48);
            let r_ui = Rect::new(ctx.ux(bx), ctx.uy(by), ctx.us(est_w), ctx.us(h));
            let path = r_ui.rounded(ctx.us(rad));
            ui.fill_path(&path, Color::new(0.11, 0.12, 0.15, (0.92 * bg_alpha).min(0.96)));
            ui.stroke_path(
                &path,
                ctx.us(1.0),
                Color::new(fg.r, fg.g, fg.b, 0.62 * bg_alpha),
            );
            ui.text(text)
                .pos(ctx.ux(clamped_cx), ctx.uy(final_cy))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.8 * z_ui))
                .color(Color::new(fg.r, fg.g, fg.b, bg_alpha))
                .draw_using(&CODE_FONT);
        };

        // Helper for compact timing window gauge on judge line
        let perf_ms = params.perfect_range * 1000.0;
        let good_ms = params.good_range * 1000.0;
        let draw_timing_gauge = |ui: &mut Ui, cx: f32, cy: f32, diff_ms: f64, col: Color, alpha: f32| {
            let gw = 54.0f32 * z_geo;
            let gh = 4.0f32 * z_geo;
            let gx = cx - gw * 0.5;
            let gy = cy - gh * 0.5;
            ctx.fill(ui, gx, gy, gw, gh, Color::new(0.05, 0.08, 0.13, 0.85 * alpha));
            let p_frac = (perf_ms / good_ms.max(1.0)).clamp(0.1, 0.9) as f32;
            let p_off = (1.0 - p_frac) * 0.5;
            ctx.fill(
                ui,
                gx + gw * p_off,
                gy,
                gw * p_frac,
                gh,
                Color::new(0.22, 0.74, 0.98, 0.28 * alpha),
            );
            ctx.fill(ui, cx - 0.5 * z_geo, gy - 1.5 * z_geo, 1.0 * z_geo, gh + 3.0 * z_geo, Color::new(1.0, 1.0, 1.0, 0.65 * alpha));
            ctx.fill(ui, gx + gw * p_off, gy - 1.0 * z_geo, 1.0 * z_geo, gh + 2.0 * z_geo, Color::new(0.4, 0.85, 1.0, 0.5 * alpha));
            ctx.fill(ui, gx + gw * (1.0 - p_off), gy - 1.0 * z_geo, 1.0 * z_geo, gh + 2.0 * z_geo, Color::new(0.4, 0.85, 1.0, 0.5 * alpha));
            let norm = (diff_ms / (good_ms * 1.15).max(1.0)).clamp(-1.0, 1.0) as f32;
            let hx = cx + norm * (gw * 0.5);
            ctx.circle(hx, cy, 2.8 * z_geo, Color::new(col.r, col.g, col.b, alpha));
        };

        let mut note_clicked = false;
        let mut clicked_note_idx: Option<usize> = None;

        ctx.with_scissor(ui, sc_x, sc_y, sc_w, sc_h, |ui| {
            for (lid, line) in gs.chart.lines.iter().enumerate() {
                if line.attach_ui.is_some() {
                    continue;
                }
                let tr = line.now_transform(&gs.res, &gs.chart.lines);
                let inv_opt = tr.try_inverse();
                let line_h = line.height.now() as f64;
                let incline_sin = line
                    .incline
                    .now_opt()
                    .map(|it| it.to_radians().sin())
                    .unwrap_or_default();
                let origin_w = tr.transform_point(&Point::new(0.0, 0.0));
                let normal_w = tr.transform_point(&Point::new(0.0, 0.055));
                let (ox, oy) = map_pt(origin_w.x, -origin_w.y);
                let (nx, ny) = map_pt(normal_w.x, -normal_w.y);

                let mut active_on_line = false;
                for (nid, note) in line.notes.iter().enumerate() {
                    if note.fake {
                        continue;
                    }
                    let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);
                    let item_idx_opt = self.note_item_map.get(&(lid as u32, nid as u32)).copied();
                    let rec_opt = item_idx_opt.and_then(|idx| self.note_items.get(idx));
                    let is_selected = item_idx_opt.is_some() && item_idx_opt == self.selected_item_idx;

                    // --- 1. Persistent On-Line Detailed BAD / Early GOOD / Late GOOD / MISS Badge ---
                    if show_badges {
                        if let Some(rec) = rec_opt {
                            if rec.kind >= 1 {
                                let badge_t = rec.hold_break_time.unwrap_or(rec.event_time);
                                let since = t - badge_t;
                                if (-0.04..=0.60).contains(&since) {
                                    active_on_line = true;
                                    let fade = if since < 0.0 {
                                        1.0f32
                                    } else {
                                        (1.0 - (since as f32 / 0.60).powi(2)).clamp(0.18, 1.0)
                                    };
                                    let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    match rec.kind {
                                        1 => {
                                            let ms = rec.timed_diff.unwrap_or(0.0) * 1000.0;
                                            let (col, lbl) = if ms < 0.0 {
                                                (
                                                    Color::new(0.28, 0.82, 1.0, fade),
                                                    format!("EARLY GOOD {ms:+.0}ms"),
                                                )
                                            } else {
                                                (
                                                    Color::new(1.0, 0.78, 0.24, fade),
                                                    format!("LATE GOOD {ms:+.0}ms"),
                                                )
                                            };
                                            ctx.line(lx, ly, rx, ry, 2.4, col);
                                            ctx.circle(mx, my, 4.0, col);
                                            draw_tag(ui, mx, my - 19.0, &lbl, col, fade);
                                            draw_timing_gauge(ui, mx, my - 8.5, ms, col, fade);
                                        }
                                        2 => {
                                            let ms = rec.timed_diff.unwrap_or(0.0) * 1000.0;
                                            let dir = if ms < 0.0 { crate::stl!("early") } else { crate::stl!("late") };
                                            let col = Color::new(1.0, 0.42, 0.24, fade);
                                            ctx.line(lx, ly, rx, ry, 2.6, col);
                                            ctx.diag_cross(ui, mx, my, 5.5, 2.0, col);
                                            draw_tag(
                                                ui,
                                                mx,
                                                my - 20.0,
                                                &format!("BAD({dir}) {ms:+.0}ms"),
                                                col,
                                                fade,
                                            );
                                            draw_timing_gauge(ui, mx, my - 9.0, ms, col, fade);
                                        }
                                        _ => {
                                            let col = Color::new(0.98, 0.26, 0.36, fade);
                                            let segs = 6;
                                            for s in 0..segs {
                                                if s % 2 == 0 {
                                                    let a0 = s as f32 / segs as f32;
                                                    let a1 = (s + 1) as f32 / segs as f32;
                                                    ctx.line(
                                                        lx + (rx - lx) * a0,
                                                        ly + (ry - ly) * a0,
                                                        lx + (rx - lx) * a1,
                                                        ly + (ry - ly) * a1,
                                                        2.2,
                                                        col,
                                                    );
                                                }
                                            }
                                            ctx.diag_cross(ui, mx, my, 6.0, 2.2, col);
                                            let cause = if rec.hold_break_time.is_some() {
                                                "MISS · 断连"
                                            } else if rec.lane == 3 {
                                                "MISS · FLICK"
                                            } else if rec.lane == 1 {
                                                "MISS · 漏按HOLD"
                                            } else {
                                                "MISS"
                                            };
                                            draw_tag(ui, mx, my - 15.0, cause, col, fade);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Register actually-judged hit targets (Tap/Drag/Flick hit or HoldStart head hit)
                    // ONLY at the moment judgement occurred (within 45ms window after hit) so lines
                    // are drawn strictly for the touch point that triggered the judgement.
                    if let Some(rec) = rec_opt {
                        let hit_occured = if rec.lane == 1 {
                            // Hold head hit happened if `timed_diff.is_some()` (i.e. HoldStart existed)
                            rec.timed_diff.is_some()
                        } else {
                            // Tap / Drag / Flick hit happened if `kind <= 2` (not Miss)
                            rec.kind <= 2
                        };
                        if hit_occured {
                            let since_hit = t - rec.event_time;
                            if (-0.005..=0.045).contains(&since_hit) {
                                if let Some(inv) = inv_opt {
                                    let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                                    link_targets.push(LinkTarget {
                                        line_id: lid,
                                        note_id: nid,
                                        kind: LinkTargetKind::JudgedHit {
                                            lane: rec.lane,
                                            kind: rec.kind,
                                        },
                                        note_x,
                                        half_hit,
                                        tr,
                                        inv,
                                    });
                                }
                            }
                        }
                    }

                    // --- 2. Active Hitbox & State-Accurate Note Overlay (Strictly obeying `note.judge`!) ---
                    // Already-judged notes (hit or missed) are DEAD: never draw active green hitboxes
                    // or register them as touch targets!
                    if matches!(note.judge, JudgeStatus::Judged) {
                        if is_selected {
                            let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                            let (mx, my) = map_pt(p_m.x, -p_m.y);
                            ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                        }
                        continue;
                    }

                    match note.kind {
                        NoteKind::Hold { end_time, .. } => {
                            let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                            match note.judge {
                                JudgeStatus::Hold(_perfect, _, _, pre_judge, _) => {
                                    // Hold head WAS hit: actively sustaining until `end_time`
                                    if t > end_time + 0.02 {
                                        continue;
                                    }
                                    active_on_line = true;
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    let lock_t = (end_time - params.hold_tail_lock_sec).max(note.time);
                                    let locked = pre_judge || t >= lock_t;

                                    if !locked {
                                        if let Some(inv) = inv_opt {
                                            link_targets.push(LinkTarget {
                                                line_id: lid,
                                                note_id: nid,
                                                kind: LinkTargetKind::HoldSustain,
                                                note_x,
                                                half_hit,
                                                tr,
                                                inv,
                                            });
                                        }
                                    }

                                    let min_ratio = inv_opt
                                        .as_ref()
                                        .map(|inv| {
                                            cur_touches
                                                .iter()
                                                .map(|&(px, py)| {
                                                    let lp = inv.transform_point(&Point::new(px, -py));
                                                    (lp.x - note_x).abs() / half_hit.max(0.01)
                                                })
                                                .fold(99.0f32, f32::min)
                                        })
                                        .unwrap_or(99.0);

                                    let col = if locked {
                                        StudioTheme::ACCENT
                                    } else if min_ratio <= 0.78 {
                                        StudioTheme::EMERALD
                                    } else if min_ratio <= 1.0 {
                                        StudioTheme::AMBER
                                    } else {
                                        StudioTheme::ROSE
                                    };

                                    ctx.line(lx, ly, rx, ry, 2.8, col);
                                    ctx.circle(lx, ly, 3.0, col);
                                    ctx.circle(rx, ry, 3.0, col);
                                    ctx.circle(mx, my, 2.6, WHITE);
                                    if is_selected {
                                        ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                                    }
                                    let rem_ms = ((lock_t - t).max(0.0) * 1000.0).round() as i64;
                                    let tag = if locked {
                                        "HOLD 已锁尾".to_string()
                                    } else if min_ratio <= 1.0 {
                                        format!("HOLD {min_ratio:.2}× -{rem_ms}ms")
                                    } else {
                                        format!("HOLD 脱手 -{rem_ms}ms")
                                    };
                                    draw_tag(ui, mx, my + 14.0, &tag, col, 0.92);
                                }
                                JudgeStatus::NotJudged => {
                                    // Hold head has NOT been hit yet: only active inside head judge window!
                                    let dt = note.time - t;
                                    let early_win = params.bad_range * params.spd;
                                    let late_win = params.good_range * params.spd;
                                    if dt > early_win + 0.04 || dt < -late_win - 0.02 {
                                        continue;
                                    }
                                    active_on_line = true;
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    let col = if dt < 0.0 {
                                        StudioTheme::AMBER
                                    } else {
                                        COL_LANE_HOLD
                                    };
                                    ctx.line(lx, ly, rx, ry, 2.2, Color::new(col.r, col.g, col.b, 0.85));
                                    ctx.circle(lx, ly, 2.5, col);
                                    ctx.circle(rx, ry, 2.5, col);
                                    ctx.circle(mx, my, 2.2, WHITE);
                                    if is_selected {
                                        ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                                    }
                                    let tag = if dt >= 0.0 {
                                        format!("H 头判 +{:.0}ms", dt * 1000.0)
                                    } else {
                                        format!("H 晚窗 {:.0}ms", dt * 1000.0)
                                    };
                                    draw_tag(ui, mx, my + 14.0, &tag, col, 0.90);
                                }
                                _ => {}
                            }
                        }
                        _ => {
                            let dt = note.time - t;
                            let early_win = params.bad_range * params.spd;
                            let late_win = match note.kind {
                                NoteKind::Flick => params.flick_range * params.spd,
                                _ => params.good_range * params.spd,
                            };
                            if dt > early_win + 0.04 || dt < -late_win - 0.02 {
                                continue;
                            }
                            active_on_line = true;
                            let (base_col, prefix) = match note.kind {
                                NoteKind::Click => (COL_LANE_TAP, "T"),
                                NoteKind::Hold { .. } => (COL_LANE_HOLD, "H"),
                                NoteKind::Drag => (COL_LANE_DRAG, "D"),
                                NoteKind::Flick => (COL_LANE_FLICK, "F"),
                            };
                            let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                            let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                            let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                            let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                            let (lx, ly) = map_pt(p_l.x, -p_l.y);
                            let (rx, ry) = map_pt(p_r.x, -p_r.y);
                            let (mx, my) = map_pt(p_m.x, -p_m.y);
                            if let Some(idx) = item_idx_opt {
                                clickable_notes.push((idx, mx, my));
                            }

                            let is_pre_judge = matches!(note.judge, JudgeStatus::PreJudge);

                            let col = if is_pre_judge {
                                StudioTheme::EMERALD
                            } else {
                                match rec_opt.map(|r| (r.kind, r.timed_diff.unwrap_or(0.0))) {
                                    Some((1, d)) if d < 0.0 => Color::new(0.28, 0.82, 1.0, 0.95),
                                    Some((1, _)) => Color::new(1.0, 0.78, 0.24, 0.95),
                                    Some((2, _)) => Color::new(1.0, 0.42, 0.24, 0.95),
                                    Some((3, _)) => Color::new(0.98, 0.26, 0.36, 0.95),
                                    _ => base_col,
                                }
                            };

                            let thick = (if matches!(note.kind, NoteKind::Flick) { 2.4 } else { 1.8 }) * z_geo;
                            ctx.line(lx, ly, rx, ry, thick, Color::new(col.r, col.g, col.b, 0.85));
                            ctx.circle(lx, ly, 2.3 * z_geo, col);
                            ctx.circle(rx, ry, 2.3 * z_geo, col);
                            ctx.circle(mx, my, 2.0 * z_geo, Color::new(1.0, 1.0, 1.0, 0.8));
                            if matches!(note.kind, NoteKind::Flick) {
                                ctx.circle_lines(mx, my, 6.5 * z_geo, 1.5 * z_geo, col);
                            }
                            if is_selected {
                                ctx.circle_lines(mx, my, 10.0 * z_geo, 1.8 * z_geo, WHITE);
                            }

                            if show_notes && dt > 0.002 {
                                let dy_h = ((note.height - line_h) / eff_aspect as f64 * note.speed) as f32;
                                let dir_y = if note.above { 1.0 } else { -1.0 };
                                let note_mat = tr
                                    * note.now_transform(
                                        &gs.res,
                                        &line.ctrl_obj.borrow(),
                                        dy_h * dir_y,
                                        incline_sin,
                                    );
                                let nw = note_mat.transform_point(&Point::new(0.0, 0.0));
                                let (nsx, nsy) = map_pt(nw.x, -nw.y);
                                if let Some(idx) = item_idx_opt {
                                    clickable_notes.push((idx, nsx, nsy));
                                }

                                ctx.line(
                                    nsx,
                                    nsy,
                                    mx,
                                    my,
                                    1.2 * z_geo,
                                    Color::new(col.r, col.g, col.b, 0.42),
                                );
                                let bw = 12.0f32 * z_geo;
                                let bh = 5.0f32 * z_geo;
                                ctx.stroke_box(
                                    ui,
                                    nsx - bw,
                                    nsy - bh,
                                    bw * 2.0,
                                    bh * 2.0,
                                    (if is_selected { 2.0 } else { 1.4 }) * z_geo,
                                    if is_selected { WHITE } else { Color::new(col.r, col.g, col.b, 0.90) },
                                );
                                ctx.circle(nsx, nsy, 2.2 * z_geo, WHITE);

                                let ntag = if is_pre_judge {
                                    format!("{prefix} 已触发")
                                } else {
                                    match rec_opt.map(|r| (r.kind, r.timed_diff.unwrap_or(0.0))) {
                                        Some((1, d)) if d < 0.0 => format!("E-G {:.0}", dt * 1000.0),
                                        Some((1, _)) => format!("L-G {:.0}", dt * 1000.0),
                                        Some((2, _)) => format!("BAD {:.0}", dt * 1000.0),
                                        Some((3, _)) => format!("MISS {:.0}", dt * 1000.0),
                                        _ => format!("{prefix}{:+.0}", dt * 1000.0),
                                    }
                                };
                                draw_tag(ui, nsx, nsy - bh - 10.0 * z_ui, &ntag, col, 0.90);
                            } else if !show_badges || rec_opt.map_or(true, |r| r.kind == 0) {
                                let lbl = if is_pre_judge {
                                    format!("{prefix} 已触发")
                                } else {
                                    format!("{prefix}{:+.0}", dt * 1000.0)
                                };
                                draw_tag(ui, mx, my - 13.0 * z_ui, &lbl, col, 0.85);
                            }
                        }
                    }
                }

                if active_on_line
                    && ox >= sc_x - 40.0
                    && ox <= sc_x + sc_w + 40.0
                    && oy >= sc_y - 40.0
                    && oy <= sc_y + sc_h + 40.0
                {
                    ctx.line(ox, oy, nx, ny, 1.4 * z_geo, Color::new(0.56, 0.82, 1.0, 0.65));
                    ui.text(format!("L{lid}"))
                        .pos(ctx.ux(ox + 5.0 * z_ui), ctx.uy(oy + 5.0 * z_ui))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.2 * z_ui))
                        .color(Color::new(0.75, 0.88, 1.0, 0.86))
                        .draw_using(&CODE_FONT);
                }
            }

            // --- 3. Touch Visualization & EXACT `judge.rs` Sequential Touch-to-Note Matching ---
            if show_trails {
                let trail_win = 0.220f64;
                let trail_start = (t - trail_win).max(0.0);
                let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < trail_start);
                let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
                let slice = &self.touch_frames[i0..i1];

                // Connected polyline segments between consecutive touch frames
                for wi in 1..slice.len() {
                    let (ft_prev, ref pts_prev) = slice[wi - 1];
                    let (ft_cur, ref pts_cur) = slice[wi];
                    if ft_cur - ft_prev > 0.080 {
                        continue;
                    }
                    let age_a = ((ft_cur - trail_start) / trail_win).clamp(0.08, 1.0) as f32;
                    let width = 1.0 + 1.8 * age_a;
                    for &(px, py) in pts_cur {
                        if let Some(&(ppx, ppy)) = pts_prev
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.28)
                        {
                            let (x0, y0) = map_pt(ppx, ppy);
                            let (x1, y1) = map_pt(px, py);
                            ctx.line(
                                x0,
                                y0,
                                x1,
                                y1,
                                width,
                                Color::new(0.22, 0.88, 0.72, 0.65 * age_a),
                            );
                        }
                    }
                }

                // Finger lift ghost: fingers present 10..90ms ago that are no longer down at `t`
                if let Some(&(prev_t, ref prev_pts)) = slice
                    .iter()
                    .rev()
                    .find(|(ft, _)| t - *ft >= 0.010 && t - *ft <= 0.090)
                {
                    let lift_fade = (1.0 - ((t - prev_t) as f32 / 0.090)).clamp(0.18, 0.75);
                    for &(gpx, gpy) in prev_pts {
                        let still_down = cur_touches
                            .iter()
                            .any(|&(cx, cy)| (cx - gpx).hypot(cy - gpy) < 0.22);
                        if !still_down {
                            let (gx, gy) = map_pt(gpx, gpy);
                            ctx.circle_lines(
                                gx,
                                gy,
                                12.0,
                                1.3,
                                Color::new(1.0, 0.68, 0.28, lift_fade),
                            );
                            draw_tag(
                                ui,
                                gx,
                                gy - 17.0,
                                "UP",
                                Color::new(1.0, 0.68, 0.28, 1.0),
                                lift_fade,
                            );
                        }
                    }
                }

                // Precompute per-touch state (started / velocity / flick)
                struct TouchInfo {
                    px: f32,
                    py: f32,
                    sx: f32,
                    sy: f32,
                    is_started: bool,
                    cur_spd: f32,
                    vel_vec: (f32, f32),
                    flick_ok: bool,
                }
                let touch_infos: Vec<TouchInfo> = cur_touches
                    .iter()
                    .map(|&(px, py)| {
                        let (sx, sy) = map_pt(px, py);
                        let is_started = !prev_frame_touches
                            .iter()
                            .any(|&(ppx, ppy)| (ppx - px).hypot(ppy - py) < 0.22);
                        let mut cur_spd = 0.0f32;
                        let mut vel_vec = (0.0f32, 0.0f32);
                        if let Some(&(prev_t, ref prev_pts)) = slice
                            .iter()
                            .rev()
                            .find(|(pt, _)| t - *pt >= 0.012 && t - *pt <= 0.065)
                        {
                            let dt_v = (t - prev_t).max(0.001) as f32;
                            if let Some(&(ppx, ppy)) = prev_pts
                                .iter()
                                .min_by(|a, b| {
                                    let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                    let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                            {
                                let vx = (px - ppx) / dt_v;
                                let vy = (py - ppy) / dt_v;
                                cur_spd = vx.hypot(vy);
                                vel_vec = (vx, vy);
                            }
                        }
                        let flick_ok = cur_spd >= FLICK_SPEED_THRESHOLD;
                        TouchInfo {
                            px,
                            py,
                            sx,
                            sy,
                            is_started,
                            cur_spd,
                            vel_vec,
                            flick_ok,
                        }
                    })
                    .collect();

                // Draw touch-to-note lines STRICTLY for:
                // 1) The exact touch point used when a judgement occurred (Tap / HoldStart / Drag / Flick)
                // 2) Touch points actively holding an in-progress (unlocked) Hold (`ratio <= 1.0`)
                let mut consumed_hit_touches: HashSet<usize> = HashSet::new();
                let mut drawn_pairs: HashSet<(usize, usize, usize)> = HashSet::new(); // (ti, line_id, note_id)

                // Pass 1: JudgedHit targets (pick the single triggering touch for each Tap/HoldStart/Drag/Flick hit)
                for tgt in &link_targets {
                    let LinkTargetKind::JudgedHit { lane, kind } = tgt.kind else {
                        continue;
                    };
                    let mut best: Option<(usize, f32, f32, f32, i32)> = None; // (ti, ratio, prx, pry, priority)
                    for (ti, ti_info) in touch_infos.iter().enumerate() {
                        if (lane == 0 || lane == 1) && consumed_hit_touches.contains(&ti) {
                            continue;
                        }
                        let lp = tgt.inv.transform_point(&Point::new(ti_info.px, -ti_info.py));
                        if !lp.x.is_finite() || !lp.y.is_finite() {
                            continue;
                        }
                        let ratio = (lp.x - tgt.note_x).abs() / tgt.half_hit.max(0.01);
                        if ratio > 1.0 {
                            continue;
                        }
                        // Priority: lower is better
                        let prio = match lane {
                            0 | 1 => if ti_info.is_started { 0 } else { 1 },
                            3 => if ti_info.flick_ok { 0 } else { 1 },
                            _ => 0,
                        };
                        let better = match best {
                            None => true,
                            Some((_, br, _, _, bp)) => prio < bp || (prio == bp && ratio < br),
                        };
                        if better {
                            let proj_w = tgt.tr.transform_point(&Point::new(lp.x, 0.0));
                            let (prx, pry) = map_pt(proj_w.x, -proj_w.y);
                            best = Some((ti, ratio, prx, pry, prio));
                        }
                    }
                    if let Some((ti, ratio, prx, pry, _)) = best {
                        if lane == 0 || lane == 1 {
                            consumed_hit_touches.insert(ti);
                        }
                        drawn_pairs.insert((ti, tgt.line_id, tgt.note_id));
                        let ti_info = &touch_infos[ti];
                        let lcol = NoteTrackItem::kind_color(kind);
                        let lcol_a = Color::new(lcol.r, lcol.g, lcol.b, 0.85);
                        ctx.line(ti_info.sx, ti_info.sy, prx, pry, 1.5, lcol_a);
                        ctx.circle(prx, pry, 2.8, lcol_a);
                        let mid_x = (ti_info.sx + prx) * 0.5;
                        let mid_y = (ti_info.sy + pry) * 0.5;
                        draw_tag(ui, mid_x, mid_y, &format!("{ratio:.2}×"), lcol_a, 0.90);
                    }
                }

                // Pass 2: Active HoldSustain targets (draw lines ONLY for touches actually inside the Hold hitbox `ratio <= 1.0`)
                for tgt in &link_targets {
                    if !matches!(tgt.kind, LinkTargetKind::HoldSustain) {
                        continue;
                    }
                    for (ti, ti_info) in touch_infos.iter().enumerate() {
                        if drawn_pairs.contains(&(ti, tgt.line_id, tgt.note_id)) {
                            continue;
                        }
                        let lp = tgt.inv.transform_point(&Point::new(ti_info.px, -ti_info.py));
                        if !lp.x.is_finite() || !lp.y.is_finite() {
                            continue;
                        }
                        let ratio = (lp.x - tgt.note_x).abs() / tgt.half_hit.max(0.01);
                        if ratio > 1.0 {
                            continue;
                        }
                        drawn_pairs.insert((ti, tgt.line_id, tgt.note_id));
                        let proj_w = tgt.tr.transform_point(&Point::new(lp.x, 0.0));
                        let (prx, pry) = map_pt(proj_w.x, -proj_w.y);
                        let lcol = Color::new(0.24, 0.90, 0.62, 0.78);
                        ctx.line(ti_info.sx, ti_info.sy, prx, pry, 1.3, lcol);
                        ctx.circle(prx, pry, 2.6, lcol);
                        let mid_x = (ti_info.sx + prx) * 0.5;
                        let mid_y = (ti_info.sy + pry) * 0.5;
                        draw_tag(ui, mid_x, mid_y, &format!("{ratio:.2}×"), lcol, 0.88);
                    }
                }

                // Draw active finger reticles, velocity vectors, and labels
                for (ti, ti_info) in touch_infos.iter().enumerate() {
                    let ring_col = if ti_info.is_started {
                        StudioTheme::ACCENT
                    } else if ti_info.flick_ok {
                        COL_LANE_FLICK
                    } else if ti_info.cur_spd > 0.25 {
                        StudioTheme::AMBER
                    } else {
                        StudioTheme::EMERALD
                    };

                    ctx.circle_lines(ti_info.sx, ti_info.sy, 14.0 * z_geo, 1.9 * z_geo, ring_col);
                    ctx.line(ti_info.sx - 6.0 * z_geo, ti_info.sy, ti_info.sx + 6.0 * z_geo, ti_info.sy, 1.1 * z_geo, Color::new(1.0, 1.0, 1.0, 0.6));
                    ctx.line(ti_info.sx, ti_info.sy - 6.0 * z_geo, ti_info.sx, ti_info.sy + 6.0 * z_geo, 1.1 * z_geo, Color::new(1.0, 1.0, 1.0, 0.6));
                    ctx.circle(ti_info.sx, ti_info.sy, 2.8 * z_geo, WHITE);
                    if ti_info.cur_spd > 0.18 {
                        let (ex, ey) = map_pt(
                            ti_info.px + ti_info.vel_vec.0 * 0.055,
                            ti_info.py + ti_info.vel_vec.1 * 0.055,
                        );
                        let v_col = if ti_info.flick_ok {
                            COL_LANE_FLICK
                        } else {
                            StudioTheme::AMBER
                        };
                        ctx.line(ti_info.sx, ti_info.sy, ex, ey, 2.3 * z_geo, v_col);
                        ctx.circle(ex, ey, 3.0 * z_geo, v_col);
                    }
                    let phase_tag = if ti_info.is_started { "DOWN " } else { "" };
                    draw_tag(
                        ui,
                        ti_info.sx + 38.0 * z_ui,
                        ti_info.sy + 18.0 * z_geo,
                        &format!("{phase_tag}T{ti} v={:.2}", ti_info.cur_spd),
                        ring_col,
                        0.92,
                    );
                }

                // --- 4. Lookahead Touch Preview (upcoming +140ms touchdowns & future motion path) ---
                let look_win = 0.140f64;
                let look_end = t + look_win;
                let f0 = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
                let f1 = self.touch_frames.partition_point(|(ft, _)| *ft <= look_end);
                let fut_slice = &self.touch_frames[f0..f1];

                if !fut_slice.is_empty() {
                    for wi in 0..fut_slice.len() {
                        let (ft_cur, ref pts_cur) = fut_slice[wi];
                        let prev_pts: &[(f32, f32)] = if wi == 0 {
                            cur_touches
                        } else {
                            &fut_slice[wi - 1].1
                        };
                        let prev_t = if wi == 0 { t } else { fut_slice[wi - 1].0 };
                        if ft_cur - prev_t > 0.080 {
                            continue;
                        }
                        let rem = ((look_end - ft_cur) / look_win).clamp(0.10, 1.0) as f32;
                        for &(px, py) in pts_cur {
                            if let Some(&(ppx, ppy)) = prev_pts
                                .iter()
                                .min_by(|a, b| {
                                    let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                    let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.28)
                            {
                                let (x0, y0) = map_pt(ppx, ppy);
                                let (x1, y1) = map_pt(px, py);
                                ctx.line(
                                    x0,
                                    y0,
                                    x1,
                                    y1,
                                    1.2,
                                    Color::new(0.56, 0.72, 1.0, 0.50 * rem),
                                );
                            }
                        }
                    }

                    let mut previewed: Vec<(f32, f32)> = cur_touches.to_vec();
                    for &(ft, ref pts) in fut_slice {
                        let dt_ms = ((ft - t) * 1000.0).round() as i64;
                        let prox = (1.0 - ((ft - t) / look_win) as f32).clamp(0.0, 1.0);
                        for &(px, py) in pts {
                            let matched = previewed
                                .iter()
                                .any(|&(epx, epy)| (epx - px).hypot(epy - py) < 0.22);
                            if !matched {
                                previewed.push((px, py));
                                let (fx, fy) = map_pt(px, py);
                                let pcol = Color::new(0.62, 0.78, 1.0, 0.35 + 0.58 * prox);
                                let outer_r = 12.0 + (1.0 - prox) * 14.0;
                                ctx.circle_lines(fx, fy, outer_r, 1.4, pcol);
                                ctx.circle_lines(fx, fy, 6.0, 1.2, Color::new(0.72, 0.86, 1.0, 0.55 + 0.35 * prox));
                                ctx.line(fx - 4.0, fy, fx + 4.0, fy, 1.1, pcol);
                                ctx.line(fx, fy - 4.0, fx, fy + 4.0, 1.1, pcol);
                                draw_tag(
                                    ui,
                                    fx,
                                    fy - outer_r - 8.0,
                                    &format!("+{dt_ms}ms"),
                                    Color::new(0.66, 0.82, 1.0, 1.0),
                                    0.45 + 0.50 * prox,
                                );
                            }
                        }
                    }
                }
            }

            // --- 5. Stage Hover Inspector & Click-to-Select Note ---
            if ctx.hovered(clip_x, clip_y, clip_w, clip_h) && !self.stage_panning && !ctx.multi_touch_active {
                let hit_radius = if ctx.is_touch { 28.0 } else { 18.0 };
                if let Some((best_idx, bx, by, dist)) = clickable_notes
                    .iter()
                    .map(|&(idx, nx, ny)| (idx, nx, ny, (ctx.mx - nx).hypot(ctx.my - ny)))
                    .min_by(|a, b| a.3.total_cmp(&b.3))
                {
                    if dist <= hit_radius * z_geo {
                        ctx.circle_lines(bx, by, 11.0 * z_geo, 1.5 * z_geo, Color::new(1.0, 1.0, 1.0, 0.9));
                        if let Some(rec) = self.note_items.get(best_idx) {
                            let diff_s = rec
                                .timed_diff
                                .map(|d| format!(" {:+.1}ms", d * 1000.0))
                                .unwrap_or_default();
                            let tip = format!(
                                "L{}·N{} {} {}{}",
                                rec.line_id,
                                rec.note_id,
                                NoteTrackItem::lane_name(rec.lane),
                                NoteTrackItem::kind_label(rec.kind),
                                diff_s
                            );
                            let offset_y = 26.0 * z_ui;
                            let tip_y = if by - offset_y > sc_y + 12.0 { by - offset_y } else { by + offset_y };
                            draw_tag(ui, bx, tip_y, &tip, NoteTrackItem::kind_color(rec.kind), 0.96);
                        }
                        if ctx.clicked {
                            clicked_note_idx = Some(best_idx);
                            note_clicked = true;
                        }
                    }
                }

                // Subtle cursor chart-space coordinate readout in bottom-left of stage
                if sub_w > 1.0 && sub_h > 1.0 {
                    let chart_x = ((ctx.mx - sub_x) / sub_w) * 2.0 - 1.0;
                    let chart_y = -(((ctx.my - sub_y) / sub_h) * 2.0 - 1.0) / eff_aspect;
                    let coord_txt = format!(
                        "{} · ({:+.2}, {:+.2}){}",
                        params.mode_label(),
                        chart_x,
                        chart_y,
                        if self.stage_zoom > 1.01 {
                            format!(" · {:.1}×", self.stage_zoom)
                        } else {
                            String::new()
                        }
                    );
                    let m = ui.text(&coord_txt).size(ctx.tsz(9.6)).measure_using(&CODE_FONT);
                    let cw = ((m.w * ctx.win_w * 0.5) / ctx.dpi + 16.0).max(96.0);
                    let ch = 20.0;
                    let cx0 = clip_x + 8.0;
                    let cy0 = clip_y + clip_h - ch - 8.0;
                    crate::winui::fluent_card(
                        ctx,
                        ui,
                        cx0,
                        cy0,
                        cw,
                        ch,
                        5.0,
                        crate::winui::WinUiTheme::FLYOUT_BG,
                        crate::winui::WinUiTheme::STROKE_SURFACE,
                        true,
                    );
                    ui.text(coord_txt)
                        .pos(ctx.ux(cx0 + 8.0), ctx.uy(cy0 + ch * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.6))
                        .color(crate::winui::WinUiTheme::TEXT_PRIMARY)
                        .draw_using(&CODE_FONT);
                }
            }
        });

        if let Some(idx) = clicked_note_idx {
            self.focus = FocusField::None;
            self.selected_item_idx = Some(idx);
            self.set_playing(false);
        }
        note_clicked
    }

}
