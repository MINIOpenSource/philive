use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_timeline_track_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        tx0: f32,
        tw: f32,
        ov_y: f32,
        zt_y: f32,
        zt_h: f32,
        dur: f64,
        ov_hov: bool,
    ) {
        // --- Row 2 & Row 3: Rounded 4-Lane Note + Calibrated Latency Track ---
        let lanes_h = 44.0;
        let err_h = 52.0;
        let lane_row_h = lanes_h / 4.0;
        let err_y = zt_y + lanes_h;
        let err_mid_y = err_y + err_h * 0.5;

        fluent_card(
            ctx,
            ui,
            tx0,
            zt_y,
            tw,
            zt_h,
            6.0,
            WinUiTheme::WELL_BG,
            WinUiTheme::STROKE_CTRL,
            false,
        );

        let zt_hov = ctx.hovered(tx0, zt_y, tw, zt_h);
        let mut clicked_marker: Option<(usize, f64)> = None;

        let t_min = self.play_time - self.track_half_window;
        let t_max = self.play_time + self.track_half_window;
        let span = (t_max - t_min).max(0.01);

        ctx.with_scissor(ui, tx0 + 1.0, zt_y + 1.0, tw - 2.0, zt_h - 2.0, |ui| {
            let lane_tags = [
                ("T", COL_LANE_TAP),
                ("H", COL_LANE_HOLD),
                ("D", COL_LANE_DRAG),
                ("F", COL_LANE_FLICK),
            ];
            for (li, &(lbl, lcol)) in lane_tags.iter().enumerate() {
                let ly = zt_y + li as f32 * lane_row_h;
                if li > 0 {
                    ctx.fill(ui, tx0, ly, tw, 1.0, Color::new(1.0, 1.0, 1.0, 0.04));
                }
                ui.text(lbl)
                    .pos(ctx.ux(tx0 + 6.0), ctx.uy(ly + lane_row_h * 0.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(8.8))
                    .color(Color::new(lcol.r, lcol.g, lcol.b, 0.85))
                    .draw_using(&CODE_FONT);
            }
            ctx.fill(ui, tx0, err_y, tw, 1.0, WinUiTheme::STROKE_CTRL);

            // Render amber vertical pause markers + PAUSE tag inside the zoomed timeline
            for &pt in &self.pause_times {
                if pt >= t_min && pt <= t_max {
                    let px = tx0 + ((pt - t_min) / span) as f32 * tw;
                    ctx.fill(
                        ui,
                        px - 1.0,
                        zt_y + 1.0,
                        2.0,
                        zt_h - 2.0,
                        Color::new(0.99, 0.76, 0.22, 0.75),
                    );
                    let badge_w = 34.0;
                    let bx = (px - badge_w * 0.5).clamp(tx0 + 2.0, tx0 + tw - badge_w - 2.0);
                    fill_round(
                        ctx,
                        ui,
                        bx,
                        zt_y + 2.0,
                        badge_w,
                        12.0,
                        3.0,
                        Color::new(0.24, 0.19, 0.08, 0.94),
                    );
                    ui.text("PAUSE")
                        .pos(ctx.ux(bx + badge_w * 0.5), ctx.uy(zt_y + 8.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(8.2))
                        .color(WinUiTheme::AMBER)
                        .draw_using(&CODE_FONT);
                }
            }

            let p_norm = ms_to_track_norm(self.sim_perfect_ms as f32).abs();
            let g_norm = ms_to_track_norm(self.sim_good_ms as f32).abs();
            let half_eh = (err_h - 4.0) * 0.5;
            ctx.fill(
                ui,
                tx0,
                err_mid_y - g_norm * half_eh,
                tw,
                g_norm * half_eh * 2.0,
                Color::new(0.99, 0.76, 0.22, 0.045),
            );
            ctx.fill(
                ui,
                tx0,
                err_mid_y - p_norm * half_eh,
                tw,
                p_norm * half_eh * 2.0,
                Color::new(0.376, 0.804, 1.0, 0.075),
            );
            ctx.fill(
                ui,
                tx0,
                err_mid_y - p_norm * half_eh,
                tw,
                1.0,
                Color::new(0.376, 0.804, 1.0, 0.18),
            );
            ctx.fill(
                ui,
                tx0,
                err_mid_y + p_norm * half_eh,
                tw,
                1.0,
                Color::new(0.376, 0.804, 1.0, 0.18),
            );
            ctx.fill(
                ui,
                tx0,
                err_mid_y - 0.5,
                tw,
                1.0,
                Color::new(0.55, 0.86, 1.0, 0.36),
            );

            ui.text(format!("+{:.0}ms 晚", self.sim_perfect_ms))
                .pos(ctx.ux(tx0 + 6.0), ctx.uy(err_y + 8.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.6))
                .color(WinUiTheme::TEXT_TERTIARY)
                .draw_using(&CODE_FONT);
            ui.text(format!("-{:.0}ms 早", self.sim_perfect_ms))
                .pos(ctx.ux(tx0 + 6.0), ctx.uy(err_y + err_h - 8.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.6))
                .color(WinUiTheme::TEXT_TERTIARY)
                .draw_using(&CODE_FONT);

            let grid_step = if self.track_half_window <= 1.0 {
                0.100
            } else if self.track_half_window <= 3.0 {
                0.250
            } else {
                0.500
            };
            let g0 = (t_min / grid_step).ceil() as i64;
            let g1 = (t_max / grid_step).floor() as i64;
            for gi in g0..=g1 {
                let gt = gi as f64 * grid_step;
                if gt >= 0.0 && gt <= self.duration {
                    let gx = tx0 + (((gt - t_min) / span) as f32) * tw;
                    let major = (gt - gt.round()).abs() < 1e-4;
                    ctx.fill(
                        ui,
                        gx,
                        zt_y + 1.0,
                        1.0,
                        zt_h - 2.0,
                        Color::new(1.0, 1.0, 1.0, if major { 0.10 } else { 0.03 }),
                    );
                    if major && gx > tx0 + 44.0 && gx < tx0 + tw - 88.0 {
                        let s_tot = gt.round() as u64;
                        let lbl = format!("{:02}:{:02}", s_tot / 60, s_tot % 60);
                        ui.text(lbl)
                            .pos(ctx.ux(gx + 3.0), ctx.uy(err_y + 8.0))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(8.0))
                            .color(Color::new(1.0, 1.0, 1.0, 0.42))
                            .draw_using(&CODE_FONT);
                    }
                }
            }

            let mut prev_ema: Option<(f32, f32, f32)> = None;
            for (idx, item) in self.note_items.iter().enumerate() {
                if let Some(d) = item.timed_diff {
                    let ms = (d * 1000.0) as f32;
                    let next_ema = match prev_ema {
                        Some((_, _, e)) => e * 0.80 + ms * 0.20,
                        None => ms,
                    };
                    if item.event_time >= t_min - 0.5 && item.event_time <= t_max + 0.5 {
                        let ex = tx0 + (((item.event_time - t_min) / span) as f32) * tw;
                        let ey = err_mid_y - ms_to_track_norm(next_ema) * half_eh;
                        if let Some((px, py, _)) = prev_ema {
                            if ex >= tx0 && px <= tx0 + tw && (ex - px) < tw * 0.45 {
                                ctx.line(px, py, ex, ey, 1.35, Color::new(0.376, 0.804, 1.0, 0.48));
                            }
                        }
                        prev_ema = Some((ex, ey, next_ema));
                    } else {
                        prev_ema = Some((-999.0, err_mid_y, next_ema));
                    }
                }

                if item.end_time < t_min && item.event_time < t_min {
                    continue;
                }
                if item.note_time > t_max && item.event_time > t_max {
                    break;
                }

                let nx = tx0 + (((item.note_time - t_min) / span) as f32) * tw;
                let lane_cy = zt_y + (item.lane as f32 + 0.5) * lane_row_h;
                let mcol = item.marker_color();
                let is_sel = self.selected_item_idx == Some(idx);

                if is_sel && nx >= tx0 && nx <= tx0 + tw {
                    ctx.fill(
                        ui,
                        nx - 1.5,
                        zt_y + 1.0,
                        3.0,
                        zt_h - 2.0,
                        Color::new(0.376, 0.804, 1.0, 0.24),
                    );
                }
                if item.multi && nx >= tx0 && nx <= tx0 + tw {
                    ctx.fill(
                        ui,
                        nx - 0.5,
                        zt_y + 2.0,
                        1.0,
                        lanes_h - 4.0,
                        Color::new(1.0, 0.86, 0.36, 0.16),
                    );
                }

                let mut hov_lane =
                    zt_hov && (ctx.mx - nx).abs() <= 6.0 && (ctx.my - lane_cy).abs() <= 5.5;
                match item.lane {
                    1 => {
                        let ex = tx0 + (((item.end_time - t_min) / span) as f32) * tw;
                        let bar_l = nx.max(tx0);
                        let bar_r = ex.min(tx0 + tw);
                        if bar_r > bar_l {
                            if zt_hov
                                && ctx.mx >= bar_l - 2.0
                                && ctx.mx <= bar_r + 2.0
                                && (ctx.my - lane_cy).abs() <= 5.5
                            {
                                hov_lane = true;
                            }
                            if let Some(brk_t) = item.hold_break_time {
                                let bx = (tx0 + (((brk_t - t_min) / span) as f32) * tw)
                                    .clamp(bar_l, bar_r);
                                if bx > bar_l {
                                    ctx.fill(
                                        ui,
                                        bar_l,
                                        lane_cy - 2.6,
                                        bx - bar_l,
                                        5.2,
                                        Color::new(
                                            COL_LANE_HOLD.r,
                                            COL_LANE_HOLD.g,
                                            COL_LANE_HOLD.b,
                                            0.80,
                                        ),
                                    );
                                }
                                if bar_r > bx {
                                    ctx.fill(
                                        ui,
                                        bx,
                                        lane_cy - 2.6,
                                        bar_r - bx,
                                        5.2,
                                        Color::new(
                                            WinUiTheme::ROSE.r,
                                            WinUiTheme::ROSE.g,
                                            WinUiTheme::ROSE.b,
                                            0.55,
                                        ),
                                    );
                                }
                                ctx.diag_cross(ui, bx, lane_cy, 3.3, 1.3, WinUiTheme::ROSE);
                            } else {
                                ctx.fill(
                                    ui,
                                    bar_l,
                                    lane_cy - 2.6,
                                    (bar_r - bar_l).max(3.0),
                                    5.2,
                                    Color::new(
                                        mcol.r,
                                        mcol.g,
                                        mcol.b,
                                        if item.kind == 3 { 0.45 } else { 0.80 },
                                    ),
                                );
                            }
                            if is_sel || hov_lane {
                                ctx.stroke_box(
                                    ui,
                                    bar_l,
                                    lane_cy - 3.6,
                                    (bar_r - bar_l).max(4.0),
                                    7.2,
                                    1.1,
                                    WHITE,
                                );
                            }
                        }
                        ctx.fill(ui, nx - 1.4, lane_cy - 4.0, 2.8, 8.0, mcol);
                    }
                    2 => {
                        ctx.fill(ui, nx - 2.2, lane_cy - 2.5, 4.4, 5.0, mcol);
                    }
                    3 => {
                        if item.kind == 3 {
                            ctx.diag_cross(ui, nx, lane_cy, 3.4, 1.35, WinUiTheme::ROSE);
                        } else {
                            ctx.line(nx - 2.5, lane_cy + 3.2, nx + 2.5, lane_cy - 3.2, 2.0, mcol);
                        }
                    }
                    _ => {
                        if item.kind == 3 {
                            ctx.diag_cross(ui, nx, lane_cy, 3.4, 1.35, WinUiTheme::ROSE);
                        } else {
                            ctx.fill(ui, nx - 1.3, lane_cy - 3.8, 2.6, 7.6, mcol);
                        }
                    }
                }

                if is_sel || hov_lane {
                    ctx.circle_lines(nx, lane_cy, 5.2, 1.2, WHITE);
                }
                if hov_lane && ctx.clicked {
                    clicked_marker = Some((idx, item.hold_break_time.unwrap_or(item.event_time)));
                }

                if let Some(d) = item.timed_diff {
                    let hx = tx0 + (((item.event_time - t_min) / span) as f32) * tw;
                    let ms = (d * 1000.0) as f32;
                    let hy = err_mid_y - ms_to_track_norm(ms) * half_eh;
                    let pcol = if item.kind == 0 {
                        NoteTrackItem::lane_color(item.lane)
                    } else {
                        NoteTrackItem::kind_color(item.kind)
                    };
                    let hov_err =
                        zt_hov && (ctx.mx - hx).abs() <= 6.0 && (ctx.my - hy).abs() <= 6.0;
                    let rad = if is_sel || hov_err {
                        4.2
                    } else if item.kind == 0 {
                        2.3
                    } else {
                        3.2
                    };
                    ctx.circle(hx, hy, rad, pcol);
                    if is_sel || hov_err {
                        ctx.circle_lines(hx, hy, rad + 2.0, 1.2, WHITE);
                    }
                    if hov_err && ctx.clicked {
                        clicked_marker = Some((idx, item.event_time));
                    }
                }
            }

            if zt_hov && !self.scrubbing_overview {
                ctx.fill(
                    ui,
                    ctx.mx - 0.5,
                    zt_y + 1.0,
                    1.0,
                    zt_h - 2.0,
                    Color::new(1.0, 1.0, 1.0, 0.22),
                );
            }

            let cx_head = tx0 + tw * 0.5;
            ctx.fill(ui, cx_head - 0.8, zt_y, 1.6, zt_h, WHITE);
        });

        // Floating Rounded Zoom Pill in top-right corner of track
        let zc_y = zt_y + 3.0;
        let zc_h = 18.0;
        let mut zoom_btn_clicked = false;
        let z_pill_w = 82.0;
        let z_pill_x = tx0 + tw - z_pill_w - 4.0;
        let in_zoom_ctrls = ctx.hovered(z_pill_x - 2.0, zc_y - 1.0, z_pill_w + 4.0, zc_h + 2.0);
        fluent_card(
            ctx,
            ui,
            z_pill_x,
            zc_y,
            z_pill_w,
            zc_h,
            9.0,
            WinUiTheme::FLYOUT_BG,
            WinUiTheme::STROKE_CTRL,
            false,
        );
        if fluent_button_r(
            ctx,
            ui,
            z_pill_x + 2.0,
            zc_y + 1.5,
            16.0,
            zc_h - 3.0,
            7.5,
            "-",
            WinBtnStyle::Subtle,
            true,
            9.5,
            true,
        ) {
            self.track_half_window = (self.track_half_window * 1.35).clamp(0.35, 8.0);
            zoom_btn_clicked = true;
        }
        ui.text(format!("±{:.1}s", self.track_half_window))
            .pos(ctx.ux(z_pill_x + z_pill_w * 0.5), ctx.uy(zc_y + zc_h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(8.6))
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);
        if fluent_button_r(
            ctx,
            ui,
            z_pill_x + z_pill_w - 18.0,
            zc_y + 1.5,
            16.0,
            zc_h - 3.0,
            7.5,
            "+",
            WinBtnStyle::Subtle,
            true,
            9.5,
            true,
        ) {
            self.track_half_window = (self.track_half_window / 1.35).clamp(0.35, 8.0);
            zoom_btn_clicked = true;
        }

        // WinUI Flyout/ToolTip on hover
        if zt_hov && !in_zoom_ctrls && !self.scrubbing_overview && !self.scrubbing_zoom_track {
            let mut hover_tip: Option<(String, Color)> = None;
            let cursor_t = t_min + (((ctx.mx - tx0) / tw).clamp(0.0, 1.0) as f64) * span;
            let half_eh = (err_h - 4.0) * 0.5;
            let mut best_dist = 8.0f32;
            let search_lo = self.note_items.partition_point(|r| r.end_time < t_min);
            for item in &self.note_items[search_lo..] {
                if item.note_time > t_max && item.event_time > t_max {
                    break;
                }
                let nx = tx0 + (((item.note_time - t_min) / span) as f32) * tw;
                let lane_cy = zt_y + (item.lane as f32 + 0.5) * lane_row_h;
                let mut hit = (ctx.mx - nx).abs() <= 6.0 && (ctx.my - lane_cy).abs() <= 5.5;
                let mut dist = (ctx.mx - nx).hypot(ctx.my - lane_cy);
                if item.lane == 1 {
                    let ex = tx0 + (((item.end_time - t_min) / span) as f32) * tw;
                    let bar_l = nx.max(tx0);
                    let bar_r = ex.min(tx0 + tw);
                    if ctx.mx >= bar_l - 2.0
                        && ctx.mx <= bar_r + 2.0
                        && (ctx.my - lane_cy).abs() <= 5.5
                    {
                        hit = true;
                        dist = (ctx.my - lane_cy).abs();
                    }
                }
                if let Some(d) = item.timed_diff {
                    let hx = tx0 + (((item.event_time - t_min) / span) as f32) * tw;
                    let hy = err_mid_y - ms_to_track_norm((d * 1000.0) as f32) * half_eh;
                    let ed = (ctx.mx - hx).hypot(ctx.my - hy);
                    if ed <= 6.5 && ed < dist {
                        hit = true;
                        dist = ed;
                    }
                }
                if hit && dist < best_dist {
                    best_dist = dist;
                    let extra = if let Some(brk_t) = item.hold_break_time {
                        format!(" 断连@{}", format_time_ms(brk_t))
                    } else if let Some(d) = item.timed_diff {
                        format!(" {:+.1}ms", d * 1000.0)
                    } else if item.lane == 1 {
                        format!(" {:.0}ms", (item.end_time - item.note_time) * 1000.0)
                    } else {
                        String::new()
                    };
                    let txt = format!(
                        "{} L{}·N{} {}{}  {}",
                        NoteTrackItem::lane_name(item.lane),
                        item.line_id,
                        item.note_id,
                        NoteTrackItem::kind_label(item.kind),
                        extra,
                        format_time_ms(item.note_time),
                    );
                    hover_tip = Some((txt, NoteTrackItem::kind_color(item.kind)));
                }
            }
            let (tip_txt, tip_col) = hover_tip.unwrap_or_else(|| {
                (
                    format_time_ms(cursor_t.clamp(0.0, self.duration)),
                    WinUiTheme::TEXT_PRIMARY,
                )
            });
            let tip_w = (tip_txt.chars().count() as f32 * 5.9 + 18.0).max(74.0);
            let tx = ctx.mx.clamp(tx0 + tip_w * 0.5, tx0 + tw - tip_w * 0.5);
            fluent_card(
                ctx,
                ui,
                tx - tip_w * 0.5,
                zt_y - 23.0,
                tip_w,
                20.0,
                6.0,
                WinUiTheme::FLYOUT_BG,
                Color::new(tip_col.r, tip_col.g, tip_col.b, 0.55),
                true,
            );
            ui.text(tip_txt)
                .pos(ctx.ux(tx), ctx.uy(zt_y - 13.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(9.2))
                .color(tip_col)
                .draw_using(&CODE_FONT);
        }

        if zoom_btn_clicked {
            self.focus = FocusField::None;
        } else if let Some((idx, target_t)) = clicked_marker {
            self.focus = FocusField::None;
            self.selected_item_idx = Some(idx);
            self.set_playing(false);
            self.seek_to(target_t);
        } else if zt_hov && !in_zoom_ctrls && ctx.clicked {
            self.focus = FocusField::None;
            self.scrubbing_zoom_track = true;
            self.zoom_drag_anchor = Some((ctx.mx, self.play_time));
            self.zoom_drag_moved = false;
        }
        if !ctx.down && self.scrubbing_zoom_track {
            self.scrubbing_zoom_track = false;
            let was_click = !self.zoom_drag_moved;
            let click_x = self.zoom_drag_anchor.map(|(ax, _)| ax).unwrap_or(ctx.mx);
            self.zoom_drag_anchor = None;
            self.zoom_drag_moved = false;
            if was_click {
                let target = t_min + (((click_x - tx0) / tw).clamp(0.0, 1.0) as f64) * span;
                self.seek_to_ex(target, true);
            } else {
                self.seek_to_ex(self.play_time, true);
            }
        }
        if self.scrubbing_zoom_track {
            if let Some((ax, at)) = self.zoom_drag_anchor {
                if (ctx.mx - ax).abs() >= 4.0 {
                    self.zoom_drag_moved = true;
                }
                if self.zoom_drag_moved {
                    let dt_drag =
                        -((ctx.mx - ax) as f64 / tw as f64) * (self.track_half_window * 2.0);
                    let target = at + dt_drag;
                    if (target - self.play_time).abs() > 0.0005 {
                        self.seek_to_ex(target, false);
                    }
                }
            }
        }

        if !ctx.is_touch && (ov_hov || zt_hov) && ctx.wheel_y.abs() > 0.001 {
            let ticks = if ctx.wheel_y.abs() > 4.0 {
                (ctx.wheel_y / 120.0).clamp(-6.0, 6.0)
            } else {
                ctx.wheel_y.clamp(-6.0, 6.0)
            } as f64;
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
            let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            let alt = is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt);
            if ctrl {
                let factor = if ticks > 0.0 { 0.82 } else { 1.22 };
                self.track_half_window = (self.track_half_window * factor).clamp(0.35, 8.0);
            } else {
                self.set_playing(false);
                let step_sec = if shift {
                    0.001
                } else if alt {
                    0.100
                } else {
                    1.0 / 60.0
                };
                self.seek_to(self.play_time + ticks * step_sec);
            }
        }

        if ov_hov && !self.scrubbing_zoom_track {
            let hover_t = (((ctx.mx - tx0) / tw).clamp(0.0, 1.0) as f64) * dur;
            let hx = ctx.mx.clamp(tx0 + 38.0, tx0 + tw - 38.0);
            fluent_card(
                ctx,
                ui,
                hx - 36.0,
                ov_y - 23.0,
                72.0,
                19.0,
                6.0,
                WinUiTheme::FLYOUT_BG,
                WinUiTheme::STROKE_STRONG,
                true,
            );
            ui.text(format_time_ms(hover_t))
                .pos(ctx.ux(hx), ctx.uy(ov_y - 13.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(9.5))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&CODE_FONT);
        }

    }
}
