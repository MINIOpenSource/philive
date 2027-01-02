use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    pub(in crate::rephi_player) fn draw_debug_drawer_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) {
        fluent_card(
            ctx,
            ui,
            dx,
            dy,
            dw,
            dh,
            8.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let pad = 12.0;
        let ix = dx + pad;
        let iw = dw - pad * 2.0;
        let mut y = dy + 12.0;

        let params = self.current_judge_params();
        fluent_section_header(ctx, ui, ix, y + 5.0, iw, crate::stl!("judge-debug"), params.mode_label());
        y += 20.0;

        // WinUI 3 SelectorBar: 诊断 / 事件
        let evt_lbl = crate::stl!("fmt-events-tab", "count" => self.debug_events.len());
        let cur_tab = if self.debug_tab == DebugTab::Diagnostics { 0 } else { 1 };
        if let Some(idx) = fluent_segmented(
            ctx,
            ui,
            ix,
            y,
            iw,
            28.0,
            &[crate::stl!("diagnostics"), &evt_lbl],
            cur_tab,
            10.8,
        ) {
            self.debug_tab = if idx == 0 {
                DebugTab::Diagnostics
            } else {
                DebugTab::Events
            };
        }
        y += 34.0;

        // WinUI 3 ToggleSwitch for Stage Overlay + sub-layer pills
        if fluent_toggle_switch(
            ctx,
            ui,
            ix,
            y,
            iw,
            24.0,
            crate::stl!("stage-debug-overlay"),
            self.debug_stage_overlay,
            true,
        ) {
            self.debug_stage_overlay = !self.debug_stage_overlay;
        }
        y += 27.0;

        let sub_w3 = (iw - 10.0) / 3.0;
        if fluent_button_r(
            ctx,
            ui,
            ix,
            y,
            sub_w3,
            23.0,
            11.5,
            crate::stl!("notes"),
            if self.debug_note_overlay && self.debug_stage_overlay {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            self.debug_stage_overlay,
            10.2,
            false,
        ) {
            self.debug_note_overlay = !self.debug_note_overlay;
        }
        if fluent_button_r(
            ctx,
            ui,
            ix + sub_w3 + 5.0,
            y,
            sub_w3,
            23.0,
            11.5,
            crate::stl!("judge"),
            if self.debug_judge_badges && self.debug_stage_overlay {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            self.debug_stage_overlay,
            10.2,
            false,
        ) {
            self.debug_judge_badges = !self.debug_judge_badges;
        }
        if fluent_button_r(
            ctx,
            ui,
            ix + (sub_w3 + 5.0) * 2.0,
            y,
            sub_w3,
            23.0,
            11.5,
            crate::stl!("touch"),
            if self.debug_touch_trails && self.debug_stage_overlay {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            self.debug_stage_overlay,
            10.2,
            false,
        ) {
            self.debug_touch_trails = !self.debug_touch_trails;
        }
        y += 29.0;

        let half_w = (iw - 6.0) * 0.5;
        if fluent_button(
            ctx,
            ui,
            ix,
            y,
            half_w,
            26.0,
            crate::stl!("prev-miss"),
            WinBtnStyle::Standard,
            true,
            10.6,
            false,
        ) {
            self.jump_to_adjacent_error(false);
        }
        if fluent_button(
            ctx,
            ui,
            ix + half_w + 6.0,
            y,
            half_w,
            26.0,
            crate::stl!("next-miss"),
            WinBtnStyle::Standard,
            true,
            10.6,
            false,
        ) {
            self.jump_to_adjacent_error(true);
        }
        y += 32.0;

        if self.debug_tab == DebugTab::Events {
            self.draw_event_viewer_winui(ui, ctx, ix, y, iw, (dy + dh - y - 10.0).max(60.0));
            return;
        }

        // 1. Calibrated Timing Distribution Card
        if y + 96.0 <= dy + dh {
            fluent_section_header(ctx, ui, ix, y + 4.0, iw, crate::stl!("timing-distribution"), "Tap + Hold");
            y += 17.0;

            let mut bins = [0u32; 17];
            let mut sum_ms = 0.0f64;
            let mut sum_sq = 0.0f64;
            let mut hit_n = 0u32;
            let mut early_n = 0u32;
            let mut late_n = 0u32;
            for r in &self.note_items {
                if let Some(d) = r.timed_diff {
                    let ms = (d * 1000.0).clamp(-160.0, 160.0);
                    sum_ms += ms;
                    sum_sq += ms * ms;
                    hit_n += 1;
                    if ms < -1.0 {
                        early_n += 1;
                    } else if ms > 1.0 {
                        late_n += 1;
                    }
                    let bi = (((ms + 160.0) / 320.0) * 16.0).round().clamp(0.0, 16.0) as usize;
                    bins[bi] += 1;
                }
            }
            let mean_ms = if hit_n > 0 { sum_ms / hit_n as f64 } else { 0.0 };
            let std_ms = if hit_n > 1 {
                (sum_sq / hit_n as f64 - mean_ms * mean_ms).max(0.0).sqrt()
            } else {
                0.0
            };

            let hist_h = 78.0;
            fluent_card(
                ctx,
                ui,
                ix,
                y,
                iw,
                hist_h,
                6.0,
                WinUiTheme::CARD_BG,
                WinUiTheme::STROKE_CARD,
                false,
            );
            let max_bin = (*bins.iter().max().unwrap_or(&1)).max(1) as f32;
            let plot_x = ix + 10.0;
            let plot_w = iw - 20.0;
            let plot_bot = y + 48.0;
            let bar_step = plot_w / 17.0;
            for (bi, &cnt) in bins.iter().enumerate() {
                let bh = ((cnt as f32 / max_bin) * 34.0).max(if cnt > 0 { 2.0 } else { 0.5 });
                let bx = plot_x + bi as f32 * bar_step + 1.5;
                let cdist = (bi as i32 - 8).unsigned_abs();
                let bcol = if cdist <= 4 {
                    WinUiTheme::ACCENT
                } else if cdist <= 7 {
                    WinUiTheme::AMBER
                } else {
                    WinUiTheme::ROSE
                };
                fill_round(ctx, ui, bx, plot_bot - bh, (bar_step - 3.0).max(2.0), bh, 2.0, bcol);
            }
            ctx.fill(
                ui,
                plot_x + plot_w * 0.5,
                y + 10.0,
                1.0,
                40.0,
                Color::new(1.0, 1.0, 1.0, 0.22),
            );
            ui.text(format!(
                "均值 {mean_ms:+.1}ms · 偏差 {std_ms:.1}ms · 早{early_n}/晚{late_n}"
            ))
            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 64.0))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(ctx.us(iw - 14.0))
            .size(ctx.tsz(9.8))
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);
            y += hist_h + 10.0;
        }

        // 2. Selected / Nearest Note Event Details Card
        if y + 135.0 <= dy + dh {
            fluent_section_header(ctx, ui, ix, y + 4.0, iw, crate::stl!("note-details"), "");
            y += 17.0;

            let nearest_idx = self
                .selected_item_idx
                .filter(|&i| i < self.note_items.len())
                .or_else(|| {
                    if self.note_items.is_empty() {
                        None
                    } else {
                        let pos = self
                            .note_items
                            .partition_point(|r| r.note_time <= self.play_time + 0.002);
                        Some(pos.saturating_sub(1))
                    }
                });

            let card_h = 118.0;
            fluent_card(
                ctx,
                ui,
                ix,
                y,
                iw,
                card_h,
                6.0,
                WinUiTheme::CARD_BG,
                WinUiTheme::STROKE_CARD,
                false,
            );
            if let Some(idx) = nearest_idx {
                let rec = self.note_items[idx].clone();
                let kcol = NoteTrackItem::kind_color(rec.kind);
                let lcol = NoteTrackItem::lane_color(rec.lane);

                let bw = fluent_pill(
                    ctx,
                    ui,
                    ix + 10.0,
                    y + 17.0,
                    NoteTrackItem::kind_label(rec.kind),
                    kcol,
                    Color::new(kcol.r * 0.22, kcol.g * 0.22, kcol.b * 0.22, 0.72),
                    Color::new(kcol.r, kcol.g, kcol.b, 0.50),
                    true,
                );
                fluent_pill(
                    ctx,
                    ui,
                    ix + 16.0 + bw,
                    y + 17.0,
                    NoteTrackItem::lane_name(rec.lane),
                    lcol,
                    Color::new(lcol.r * 0.18, lcol.g * 0.18, lcol.b * 0.18, 0.65),
                    Color::new(lcol.r, lcol.g, lcol.b, 0.42),
                    true,
                );
                ui.text(format!("L{} · N{}", rec.line_id, rec.note_id))
                    .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 17.0))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.0))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw_using(&CODE_FONT);

                let (line1, line2, line3) = match rec.lane {
                    1 => {
                        let dur_ms = ((rec.end_time - rec.note_time).max(0.0) * 1000.0).round() as i64;
                        let head_txt = match rec.timed_diff {
                            Some(d) => {
                                let ms = d * 1000.0;
                                let tag = if ms < -0.5 {
                                    crate::stl!("early")
                                } else if ms > 0.5 {
                                    crate::stl!("late")
                                } else {
                                    crate::stl!("exact")
                                };
                                format!("头判: {ms:+.2} ms ({tag})")
                            }
                            None => crate::stl!("head-missed").to_string(),
                        };
                        let span_txt = format!(
                            "区间: {} -> {} ({dur_ms}ms)",
                            format_time_ms(rec.note_time),
                            format_time_ms(rec.end_time)
                        );
                        let tail_txt = if let Some(brk_t) = rec.hold_break_time {
                            let lock_t = (rec.end_time - params.hold_tail_lock_sec).max(rec.note_time);
                            let rem_ms = ((lock_t - brk_t).max(0.0) * 1000.0).round() as i64;
                            let reason = match self.analyze_hold_break(rec.line_id, rec.note_id, brk_t)
                            {
                                Some((false, _)) => crate::stl!("early-release"),
                                Some((true, r)) if r > 1.0 => crate::stl!("slid-out-of-zone"),
                                _ => crate::stl!("abort"),
                            };
                            format!("断连: {} ({reason}, 差{rem_ms}ms)", format_time_ms(brk_t))
                        } else if rec.kind == 3 {
                            crate::stl!("result-missed-head").to_string()
                        } else {
                            crate::stl!("tail-held").to_string()
                        };
                        (head_txt, span_txt, tail_txt)
                    }
                    3 => {
                        let (peak_v, max_disp, dist_r) = self
                            .analyze_flick_telemetry(rec.line_id, rec.note_id, rec.note_time)
                            .unwrap_or((0.0, 0.0, 99.0));
                        let v_txt =
                            format!("滑速 {peak_v:.2}/{FLICK_SPEED_THRESHOLD:.2} · 滑距 {max_disp:.2}");
                        let d_txt = if dist_r < 50.0 {
                            format!("最近触点: {dist_r:.2}× 判定宽")
                        } else {
                            crate::stl!("nearest-touch-none").to_string()
                        };
                        let diag = if rec.kind == 0 {
                            format!("命中时刻: {}", format_time_ms(rec.event_time))
                        } else if dist_r >= 50.0 {
                            crate::stl!("missed-no-touch-in-window").to_string()
                        } else if dist_r > 1.0 {
                            crate::stl!("missed-out-of-horizontal-range").to_string()
                        } else if peak_v < FLICK_SPEED_THRESHOLD {
                            format!(
                                "漏击原因: 滑速不足 (差 {:.2})",
                                (FLICK_SPEED_THRESHOLD - peak_v).max(0.0)
                            )
                        } else {
                            crate::stl!("missed-timing-off").to_string()
                        };
                        (v_txt, d_txt, diag)
                    }
                    2 => {
                        let dist_r = self
                            .analyze_nearest_touch_ratio(rec.line_id, rec.note_id, rec.note_time, true)
                            .unwrap_or(99.0);
                        let l1 = if rec.kind == 0 {
                            crate::stl!("caught-perfect").to_string()
                        } else if dist_r >= 50.0 {
                            crate::stl!("missed-no-touch-in-window-2").to_string()
                        } else if dist_r > 1.0 {
                            format!("漏接: 偏离 {dist_r:.2}× 判定宽")
                        } else {
                            crate::stl!("missed").to_string()
                        };
                        let l2 = format!("谱面时刻: {}", format_time_ms(rec.note_time));
                        let l3 = format!("触发时刻: {}", format_time_ms(rec.event_time));
                        (l1, l2, l3)
                    }
                    _ => {
                        let l1 = match rec.timed_diff {
                            Some(d) => {
                                let ms = d * 1000.0;
                                let tag = if ms < -0.5 {
                                    crate::stl!("early")
                                } else if ms > 0.5 {
                                    crate::stl!("late")
                                } else {
                                    crate::stl!("exact")
                                };
                                format!("偏移: {ms:+.2} ms ({tag})")
                            }
                            None => crate::stl!("offset-missed").to_string(),
                        };
                        let l2 = format!(
                            "触发 {} / 谱面 {}",
                            format_time_ms(rec.event_time),
                            format_time_ms(rec.note_time)
                        );
                        let l3 = match rec.kind {
                            1 => {
                                let over = rec
                                    .timed_diff
                                    .map(|d| (d.abs() * 1000.0 - 80.0).max(0.0))
                                    .unwrap_or(0.0);
                                format!("Good: 超 Perfect 线 {over:.1} ms")
                            }
                            2 => {
                                let over = rec
                                    .timed_diff
                                    .map(|d| (d.abs() * 1000.0 - 160.0).max(0.0))
                                    .unwrap_or(0.0);
                                format!("Bad: 超 Good 线 {over:.1} ms")
                            }
                            3 => {
                                let dist_r = self
                                    .analyze_nearest_touch_ratio(
                                        rec.line_id,
                                        rec.note_id,
                                        rec.note_time,
                                        false,
                                    )
                                    .unwrap_or(99.0);
                                if dist_r >= 50.0 {
                                    crate::stl!("miss-no-touch-in-window").to_string()
                                } else if dist_r > 1.0 {
                                    format!("Miss: 横向偏离 {dist_r:.2}× 判定宽")
                                } else {
                                    crate::stl!("miss-consumed-by-neighbor-or-too-late").to_string()
                                }
                            }
                            _ => format!(
                                "距 Perfect 边界余 {:.1} ms",
                                rec.timed_diff
                                    .map(|d| (80.0 - d.abs() * 1000.0).max(0.0))
                                    .unwrap_or(80.0)
                            ),
                        };
                        (l1, l2, l3)
                    }
                };

                ui.text(line1)
                    .pos(ctx.ux(ix + 10.0), ctx.uy(y + 44.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 20.0))
                    .size(ctx.tsz(11.2))
                    .color(kcol)
                    .draw_using(&CODE_FONT);
                ui.text(line2)
                    .pos(ctx.ux(ix + 10.0), ctx.uy(y + 67.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 20.0))
                    .size(ctx.tsz(10.2))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw_using(&CODE_FONT);
                ui.text(line3)
                    .pos(ctx.ux(ix + 10.0), ctx.uy(y + 90.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 20.0))
                    .size(ctx.tsz(10.2))
                    .color(if rec.kind == 3 {
                        WinUiTheme::CRITICAL
                    } else {
                        WinUiTheme::TEXT_TERTIARY
                    })
                    .draw_using(&CODE_FONT);

                if rec.multi {
                    ui.text(crate::stl!("multi"))
                        .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 106.0))
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.6))
                        .color(WinUiTheme::AMBER)
                        .draw_using(&BOLD_FONT);
                }
            } else {
                ui.text(crate::stl!("no-judgement-data"))
                    .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + card_h * 0.5))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.5))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw();
            }
            y += card_h + 10.0;
        }

        // 3. Live Touch Inspector Card
        if y + 72.0 <= dy + dh {
            let t = self.play_time;
            let cur_idx = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
            let cur_pts: &[(f32, f32)] = if cur_idx > 0 {
                &self.touch_frames[cur_idx - 1].1
            } else {
                &[]
            };
            fluent_section_header(ctx, ui, ix, y + 4.0, iw, crate::stl!("touch-inspector"), &crate::stl!("fmt-touch-fingers", "count" => cur_pts.len()));
            y += 17.0;

            let rows = cur_pts.len().clamp(1, 3);
            let tch_h = 10.0 + rows as f32 * 18.0;
            fluent_card(
                ctx,
                ui,
                ix,
                y,
                iw,
                tch_h,
                6.0,
                WinUiTheme::CARD_BG,
                WinUiTheme::STROKE_CARD,
                false,
            );
            if cur_pts.is_empty() {
                ui.text(crate::stl!("no-active-touches"))
                    .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + tch_h * 0.5))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.2))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw();
            } else {
                let prev_slice_start = self
                    .touch_frames
                    .partition_point(|(ft, _)| *ft < (t - 0.065).max(0.0));
                let prev_slice = &self.touch_frames[prev_slice_start..cur_idx];
                for (ti, &(px, py)) in cur_pts.iter().take(3).enumerate() {
                    let mut spd = 0.0f32;
                    if let Some(&(pt, ref ppts)) = prev_slice
                        .iter()
                        .rev()
                        .find(|(ft, _)| t - *ft >= 0.012 && t - *ft <= 0.065)
                    {
                        let dt_v = (t - pt).max(0.001) as f32;
                        if let Some(&(ppx, ppy)) = ppts
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                        {
                            spd = (px - ppx).hypot(py - ppy) / dt_v;
                        }
                    }
                    let flick_ok = spd >= FLICK_SPEED_THRESHOLD;
                    let col = if flick_ok {
                        COL_LANE_FLICK
                    } else if spd > 0.25 {
                        WinUiTheme::AMBER
                    } else {
                        WinUiTheme::SUCCESS
                    };
                    let ry = y + 14.0 + ti as f32 * 18.0;
                    let flk = if flick_ok { "FLICK" } else { "     " };
                    ui.text(format!("T{ti} ({px:+.2},{py:+.2}) v={spd:.2} {flk}"))
                        .pos(ctx.ux(ix + 10.0), ctx.uy(ry))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw - 20.0))
                        .size(ctx.tsz(10.0))
                        .color(col)
                        .draw_using(&CODE_FONT);
                }
            }
            y += tch_h + 10.0;
        }

        // 4. Re-Judge Window Simulator
        if y + 116.0 <= dy + dh {
            fluent_section_header(ctx, ui, ix, y + 4.0, iw, crate::stl!("window-simulator"), "");
            y += 17.0;

            let p3 = (iw - 8.0) / 3.0;
            let is_std =
                (self.sim_perfect_ms - 80.0).abs() < 0.5 && (self.sim_good_ms - 160.0).abs() < 0.5;
            let is_strict =
                (self.sim_perfect_ms - 40.0).abs() < 0.5 && (self.sim_good_ms - 100.0).abs() < 0.5;
            let is_master =
                (self.sim_perfect_ms - 25.0).abs() < 0.5 && (self.sim_good_ms - 60.0).abs() < 0.5;

            if fluent_button(
                ctx,
                ui,
                ix,
                y,
                p3,
                24.0,
                "±80ms",
                if is_std { WinBtnStyle::Toggled } else { WinBtnStyle::Standard },
                true,
                10.2,
                true,
            ) {
                self.sim_perfect_ms = 80.0;
                self.sim_good_ms = 160.0;
            }
            if fluent_button(
                ctx,
                ui,
                ix + p3 + 4.0,
                y,
                p3,
                24.0,
                "±40ms",
                if is_strict { WinBtnStyle::Toggled } else { WinBtnStyle::Standard },
                true,
                10.2,
                true,
            ) {
                self.sim_perfect_ms = 40.0;
                self.sim_good_ms = 100.0;
            }
            if fluent_button(
                ctx,
                ui,
                ix + (p3 + 4.0) * 2.0,
                y,
                p3,
                24.0,
                "±25ms",
                if is_master { WinBtnStyle::Toggled } else { WinBtnStyle::Standard },
                true,
                10.2,
                true,
            ) {
                self.sim_perfect_ms = 25.0;
                self.sim_good_ms = 60.0;
            }
            y += 28.0;

            if fluent_button(ctx, ui, ix, y, 32.0, 23.0, "-5", WinBtnStyle::Standard, true, 10.2, true)
            {
                self.sim_perfect_ms = (self.sim_perfect_ms - 5.0).clamp(10.0, 120.0);
                self.sim_good_ms = self.sim_good_ms.max(self.sim_perfect_ms + 15.0);
            }
            ui.text(format!(
                "P ±{:.0}ms / G ±{:.0}ms",
                self.sim_perfect_ms, self.sim_good_ms
            ))
            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 11.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(10.4))
            .color(WinUiTheme::TEXT_PRIMARY)
            .draw_using(&CODE_FONT);
            if fluent_button(
                ctx,
                ui,
                ix + iw - 32.0,
                y,
                32.0,
                23.0,
                "+5",
                WinBtnStyle::Standard,
                true,
                10.2,
                true,
            ) {
                self.sim_perfect_ms = (self.sim_perfect_ms + 5.0).clamp(10.0, 120.0);
                self.sim_good_ms = self.sim_good_ms.max(self.sim_perfect_ms + 15.0);
            }
            y += 27.0;

            let mut sp = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut sm = 0u32;
            for r in &self.note_items {
                if r.kind == 3 {
                    sm += 1;
                } else if r.lane == 2 || r.lane == 3 {
                    if r.kind == 0 {
                        sp += 1;
                    } else {
                        sb += 1;
                    }
                } else if let Some(d) = r.timed_diff {
                    let ams = (d * 1000.0).abs();
                    if ams <= self.sim_perfect_ms {
                        sp += 1;
                    } else if ams <= self.sim_good_ms {
                        sg += 1;
                    } else if r.lane == 1 {
                        sm += 1;
                    } else {
                        sb += 1;
                    }
                } else {
                    sm += 1;
                }
            }
            let total = (sp + sg + sb + sm).max(1) as f64;
            let sim_acc = ((sp as f64 + sg as f64 * 0.65) / total) * 100.0;

            fluent_card(
                ctx,
                ui,
                ix,
                y,
                iw,
                44.0,
                6.0,
                WinUiTheme::CARD_BG,
                WinUiTheme::STROKE_CARD,
                false,
            );
            ui.text(format!("Acc {sim_acc:.2}%"))
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 13.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.4))
                .color(WinUiTheme::ACCENT)
                .draw_using(&CODE_FONT);
            ui.text(format!("P {sp}  G {sg}  B {sb}  M {sm}"))
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 31.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.2))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
        }
    }

}
