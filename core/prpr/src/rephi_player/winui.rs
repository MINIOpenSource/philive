//! WinUI 3 / Fluent Design 2 outer controls for `RephiPlayerScene` (`PLP`).
//!

mod bottom_dock;
mod debug_drawer;
mod event_viewer;
mod export_drawer;
mod sidebar;
mod timeline;

use super::*;
#[allow(unused_imports)]
use crate::winui::*;

pub(self) const WINUI_GAP: f32 = 8.0;
pub(self) const WINUI_SIDEBAR_W: f32 = 290.0;
pub(self) const WINUI_DEBUG_W: f32 = 314.0;
pub(self) const WINUI_STAGE_BAR_H: f32 = 42.0;
pub(self) const WINUI_BOTTOM_DOCK_H: f32 = 178.0;

impl RephiPlayerScene {
    pub(super) fn render_winui(&mut self, _tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        let ctx = StudioCtx::new();
        let body_y = WINUI_TITLEBAR_H + WINUI_GAP;
        let dock_total_h = WINUI_BOTTOM_DOCK_H + WINUI_GAP * 2.0;
        let body_h = (ctx.lh - body_y - dock_total_h).max(120.0);

        let left_w = if self.sidebar_open {
            WINUI_SIDEBAR_W + WINUI_GAP
        } else {
            0.0
        };
        let right_w = if self.debug_open || self.export_open {
            WINUI_DEBUG_W + WINUI_GAP
        } else {
            0.0
        };
        let center_x = WINUI_GAP + left_w;
        let center_w = (ctx.lw - WINUI_GAP * 2.0 - left_w - right_w).max(200.0);

        let vp_y = body_y + WINUI_STAGE_BAR_H + WINUI_GAP;
        let vp_h = (body_h - WINUI_STAGE_BAR_H - WINUI_GAP).max(80.0);
        let stage_pad = 8.0;
        let avail_w = (center_w - stage_pad * 2.0).max(64.0);
        let avail_h = (vp_h - stage_pad * 2.0).max(64.0);
        let target_aspect = self.desired_stage_aspect(avail_w, avail_h);
        let (draw_w, draw_h) = if avail_w / avail_h > target_aspect {
            (avail_h * target_aspect, avail_h)
        } else {
            (avail_w, avail_w / target_aspect)
        };
        let draw_x = center_x + (center_w - draw_w) * 0.5;
        let draw_y = vp_y + (vp_h - draw_h) * 0.5;

        // Drive in-place MP4 exporter offscreen before drawing PLP UI (no scene switch, zero black screen)
        if let Some(exp) = self.offline_exporter.as_mut() {
            let _ = exp.render(_tm, ui);
            if exp.is_finished() {
                self.offline_exporter = None;
            }
        }

        // Compute clip + zoomed view before offscreen render so `prpr` renders ONLY the visible
        // zoomed sub-region directly at true 2x SSAA.
        let (pre_clip_x, pre_clip_y, pre_clip_w, pre_clip_h) = if self.stage_zoom > 1.01 {
            (center_x, vp_y, center_w.max(64.0), vp_h.max(64.0))
        } else {
            (draw_x, draw_y, draw_w, draw_h)
        };
        let pre_view_w = draw_w * self.stage_zoom;
        let pre_view_h = draw_h * self.stage_zoom;
        let pre_max_px = ((pre_view_w - pre_clip_w) * 0.5).max(0.0);
        let pre_max_py = ((pre_view_h - pre_clip_h) * 0.5).max(0.0);
        let pre_pan_x = self.stage_pan.0.clamp(-pre_max_px, pre_max_px);
        let pre_pan_y = self.stage_pan.1.clamp(-pre_max_py, pre_max_py);
        let pre_view_x = draw_x + (draw_w - pre_view_w) * 0.5 + pre_pan_x;
        let pre_view_y = draw_y + (draw_h - pre_view_h) * 0.5 + pre_pan_y;

        self.render_stage_offscreen(
            ui,
            target_aspect,
            pre_clip_x,
            pre_clip_y,
            pre_clip_w,
            pre_clip_h,
            pre_view_x,
            pre_view_y,
            pre_view_w,
            pre_view_h,
            ctx.dpi,
        );

        set_camera(&ui.camera());
        clear_background(WinUiTheme::MICA_BASE);

        // Subtle Mica ambient radial-like wash in top-left & top-right
        ctx.fill(
            ui,
            0.0,
            WINUI_TITLEBAR_H,
            ctx.lw,
            ctx.lh - WINUI_TITLEBAR_H,
            WinUiTheme::MICA_ALT,
        );

        let sub_str = self.manifest.as_ref().map(|m| {
            if let Some((dw, dh)) = m.device_resolution() {
                format!("{} · {} · {dw}×{dh}", m.chart_name, m.info.level)
            } else {
                format!("{} · {}", m.chart_name, m.info.level)
            }
        });
        if draw_winui_titlebar(
            &ctx,
            ui,
            &mut self.icons,
            "PhiLive Player",
            "",
            sub_str
                .as_deref()
                .map(|s| (s, WinUiTheme::TEXT_SECONDARY)),
            true,
            self.standalone,
        ) {
            self.stop_audio();
            self.pop_requested = true;
        }

        if self.sidebar_open {
            self.draw_sidebar_winui(ui, &ctx, WINUI_GAP, body_y, WINUI_SIDEBAR_W, body_h);
        }

        // --- Stage CommandBar (Floating Rounded Fluent Card) ---
        fluent_card(
            &ctx,
            ui,
            center_x,
            body_y,
            center_w,
            WINUI_STAGE_BAR_H,
            8.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let hcy = body_y + WINUI_STAGE_BAR_H * 0.5;
        let mut hx = center_x + 8.0;
        if fluent_button(
            &ctx,
            ui,
            hx,
            hcy - 13.5,
            58.0,
            27.0,
            crate::stl!("library"),
            if self.sidebar_open {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.2,
            false,
        ) {
            self.sidebar_open = !self.sidebar_open;
        }
        hx += 66.0;

        let mut hrx = center_x + center_w - 8.0;
        hrx -= 78.0;
        if fluent_button(
            &ctx,
            ui,
            hrx,
            hcy - 13.5,
            78.0,
            27.0,
            crate::stl!("judge-debug"),
            if self.debug_open {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.2,
            false,
        ) {
            self.debug_open = !self.debug_open;
            if self.debug_open {
                self.export_open = false;
            }
        }
        hrx -= 6.0;

        let exporting_now = self.offline_exporter.is_some();
        let exp_lbl = if exporting_now { crate::stl!("exporting") } else { crate::stl!("export-mp4") };
        hrx -= 82.0;
        if fluent_button(
            &ctx,
            ui,
            hrx,
            hcy - 13.5,
            82.0,
            27.0,
            exp_lbl,
            if exporting_now {
                WinBtnStyle::Success
            } else if self.export_open {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.2,
            false,
        ) {
            self.export_open = !self.export_open;
            if self.export_open {
                self.debug_open = false;
            }
        }
        hrx -= 6.0;

        let asp_lbl = crate::stl!("fmt-aspect-mode", "mode" => self.aspect_mode.label());
        hrx -= 82.0;
        if fluent_button(
            &ctx,
            ui,
            hrx,
            hcy - 13.5,
            82.0,
            27.0,
            &asp_lbl,
            if self.aspect_mode != AspectMode::Native {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.0,
            false,
        ) {
            self.aspect_mode = self.aspect_mode.next();
            self.reset_stage_view();
        }
        if !self.pause_times.is_empty() {
            hrx -= 6.0;
            let p_lbl = crate::stl!("fmt-pause-count", "count" => self.pause_times.len());
            hrx -= 68.0;
            let near_pause = self
                .pause_times
                .iter()
                .any(|&pt| (self.play_time - pt).abs() <= 0.15);
            if fluent_button(
                &ctx,
                ui,
                hrx,
                hcy - 13.5,
                68.0,
                27.0,
                &p_lbl,
                if near_pause {
                    WinBtnStyle::Accent
                } else {
                    WinBtnStyle::Toggled
                },
                true,
                10.6,
                false,
            ) {
                self.jump_to_next_pause();
            }
        }
        if self.stage_zoom > 1.01 {
            hrx -= 6.0;
            let z_lbl = crate::stl!("fmt-zoom-reset", "zoom" => format!("{:.1}", self.stage_zoom));
            hrx -= 66.0;
            if fluent_button(
                &ctx,
                ui,
                hrx,
                hcy - 13.5,
                66.0,
                27.0,
                &z_lbl,
                WinBtnStyle::Toggled,
                true,
                10.5,
                true,
            ) {
                self.reset_stage_view();
            }
        }

        // Live telemetry pill inside CommandBar
        let tele_avail = (hrx - hx - 10.0).max(0.0);
        if tele_avail > 110.0 {
            if let Some(ref gs) = self.game_scene {
                let res = gs.judge.result();
                let frame_no = (self.play_time * 60.0).round() as u64;
                let stats = format!(
                    "F{:05}  {:07}  {:6.2}%  {}x  P{} G{} B{} M{}",
                    frame_no,
                    res.score,
                    res.accuracy * 100.0,
                    gs.judge.combo(),
                    res.counts[0],
                    res.counts[1],
                    res.counts[2],
                    res.counts[3],
                );
                fill_round(
                    &ctx,
                    ui,
                    hx,
                    hcy - 12.0,
                    tele_avail.min(390.0),
                    24.0,
                    6.0,
                    WinUiTheme::WELL_BG,
                );
                stroke_round(
                    &ctx,
                    ui,
                    hx,
                    hcy - 12.0,
                    tele_avail.min(390.0),
                    24.0,
                    6.0,
                    1.0,
                    WinUiTheme::STROKE_SURFACE,
                );
                ui.text(stats)
                    .pos(ctx.ux(hx + 10.0), ctx.uy(hcy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((tele_avail.min(390.0) - 20.0).max(40.0)))
                    .size(ctx.tsz(11.0))
                    .color(WinUiTheme::TEXT_PRIMARY)
                    .draw_using(&CODE_FONT);
            } else if !self.status_text.is_empty() {
                ui.text(&self.status_text)
                    .pos(ctx.ux(hx + 4.0), ctx.uy(hcy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(tele_avail))
                    .size(ctx.tsz(11.4))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw();
            }
        }

        // --- Stage Viewport Container (Rounded Fluent Surface) ---
        fluent_card(
            &ctx,
            ui,
            center_x,
            vp_y,
            center_w,
            vp_h,
            8.0,
            WinUiTheme::WELL_BG,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        // When zoomed in, expand clip rect to fill the entire preview container edge-to-edge
        let (clip_x, clip_y, clip_w, clip_h) = if self.stage_zoom > 1.01 {
            (center_x, vp_y, center_w.max(64.0), vp_h.max(64.0))
        } else {
            (draw_x, draw_y, draw_w, draw_h)
        };
        let stage_hov = ctx.hovered(clip_x, clip_y, clip_w, clip_h);

        // Stage Zoom & Pan (identical behavior to standard PLP)
        if self.game_scene.is_some() {
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
            let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            if stage_hov && ctx.wheel_y.abs() > 0.001 && (self.debug_open || ctrl) {
                let ticks = if ctx.wheel_y.abs() > 4.0 {
                    (ctx.wheel_y / 120.0).clamp(-4.0, 4.0)
                } else {
                    ctx.wheel_y.clamp(-4.0, 4.0)
                };
                let old_z = self.stage_zoom;
                let factor = if ticks > 0.0 { 1.15f32 } else { 1.0 / 1.15f32 };
                let new_z = (old_z * factor.powf(ticks.abs())).clamp(1.0, 6.0);
                if (new_z - old_z).abs() > 1e-4 {
                    let cx_stage = draw_x + draw_w * 0.5;
                    let cy_stage = draw_y + draw_h * 0.5;
                    let rel_x = ctx.mx - cx_stage;
                    let rel_y = ctx.my - cy_stage;
                    let scale_ratio = new_z / old_z;
                    self.stage_pan.0 = rel_x - (rel_x - self.stage_pan.0) * scale_ratio;
                    self.stage_pan.1 = rel_y - (rel_y - self.stage_pan.1) * scale_ratio;
                    self.stage_zoom = new_z;
                    if new_z <= 1.01 {
                        self.reset_stage_view();
                    }
                }
            }

            let pan_pressed = stage_hov
                && (is_mouse_button_pressed(MouseButton::Middle)
                    || is_mouse_button_pressed(MouseButton::Right)
                    || (shift && ctx.clicked && self.stage_zoom > 1.01));
            let pan_down = is_mouse_button_down(MouseButton::Middle)
                || is_mouse_button_down(MouseButton::Right)
                || (shift && ctx.down);
            if pan_pressed {
                self.focus = FocusField::None;
                self.stage_panning = true;
                self.stage_pan_anchor = Some((ctx.mx, ctx.my, self.stage_pan.0, self.stage_pan.1));
            }
            if !pan_down {
                self.stage_panning = false;
                self.stage_pan_anchor = None;
            }
            if self.stage_panning {
                if let Some((ax, ay, px0, py0)) = self.stage_pan_anchor {
                    self.stage_pan.0 = px0 + (ctx.mx - ax);
                    self.stage_pan.1 = py0 + (ctx.my - ay);
                }
            }
        }

        let view_w = draw_w * self.stage_zoom;
        let view_h = draw_h * self.stage_zoom;
        let max_px = ((view_w - clip_w) * 0.5).max(0.0);
        let max_py = ((view_h - clip_h) * 0.5).max(0.0);
        self.stage_pan.0 = self.stage_pan.0.clamp(-max_px, max_px);
        self.stage_pan.1 = self.stage_pan.1.clamp(-max_py, max_py);
        let _view_x = draw_x + (draw_w - view_w) * 0.5 + self.stage_pan.0;
        let _view_y = draw_y + (draw_h - view_h) * 0.5 + self.stage_pan.1;

        self.ensure_ssaa_material();
        if let Some((rt_w, rt_h, rt_tex)) = self
            .render_target
            .as_ref()
            .map(|(w, h, rt)| (*w, *h, rt.texture))
        {
            if self.game_scene.is_some() {
                let ssaa_mat = self.ssaa_material;
                ctx.with_scissor(ui, clip_x, clip_y, clip_w, clip_h, |_ui| {
                    if let Some(mat) = ssaa_mat {
                        mat.set_uniform(
                            "texel_size",
                            (1.0 / rt_w.max(1) as f32, 1.0 / rt_h.max(1) as f32),
                        );
                        gl_use_material(mat);
                    }
                    // `rt` already contains the exact visible sub-region `(pre_clip)` at true 2x SSAA
                    draw_texture_ex(
                        rt_tex,
                        ctx.ux(pre_clip_x),
                        ctx.uy(pre_clip_y),
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(ctx.us(pre_clip_w), ctx.us(pre_clip_h))),
                            flip_y: true,
                            ..Default::default()
                        },
                    );
                    if ssaa_mat.is_some() {
                        gl_use_default_material();
                    }
                });
                let note_clicked = if self.debug_open && self.debug_stage_overlay {
                    self.draw_stage_debug_overlay(
                        ui,
                        &ctx,
                        clip_x,
                        clip_y,
                        clip_w,
                        clip_h,
                        pre_clip_x,
                        pre_clip_y,
                        pre_clip_w,
                        pre_clip_h,
                    )
                } else {
                    false
                };
                if self.stage_zoom > 1.01 {
                    crate::winui::mask_round_corners(
                        &ctx,
                        ui,
                        center_x,
                        vp_y,
                        center_w,
                        vp_h,
                        8.0,
                        WinUiTheme::MICA_ALT,
                        WinUiTheme::STROKE_SURFACE,
                    );
                } else {
                    crate::winui::mask_round_corners(
                        &ctx,
                        ui,
                        clip_x,
                        clip_y,
                        clip_w,
                        clip_h,
                        8.0,
                        WinUiTheme::WELL_BG,
                        WinUiTheme::STROKE_CTRL,
                    );
                }
                if let Some(&pt) = self
                    .pause_times
                    .iter()
                    .find(|&&pt| (self.play_time - pt).abs() <= 0.15)
                {
                    let pill_txt = crate::stl!("fmt-paused-at", "time" => format_time_ms(pt));
                    let pw = 148.0;
                    let px = center_x + (center_w - pw) * 0.5;
                    let py = vp_y + 12.0;
                    fluent_card(
                        &ctx,
                        ui,
                        px,
                        py,
                        pw,
                        24.0,
                        12.0,
                        Color::new(0.24, 0.19, 0.08, 0.92),
                        WinUiTheme::AMBER,
                        false,
                    );
                    ui.text(&pill_txt)
                        .pos(ctx.ux(px + pw * 0.5), ctx.uy(py + 12.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(10.6))
                        .color(WinUiTheme::AMBER)
                        .draw_using(&BOLD_FONT);
                }
                if ctx.clicked && stage_hov && !note_clicked && !self.stage_panning {
                    self.focus = FocusField::None;
                    self.set_playing(!self.playing);
                }
            }
        }
        if self.game_scene.is_none() {
            let card_w = (draw_w * 0.52).clamp(220.0, 340.0);
            let card_h = 96.0;
            let cx = center_x + center_w * 0.5;
            let cy = vp_y + vp_h * 0.5;
            fluent_card(
                &ctx,
                ui,
                cx - card_w * 0.5,
                cy - card_h * 0.5,
                card_w,
                card_h,
                10.0,
                WinUiTheme::LAYER_DEFAULT,
                WinUiTheme::STROKE_CARD,
                true,
            );
            let msg = if self.load_task.is_some() {
                crate::stl!("loading-replay-2")
            } else if !self.status_text.is_empty() {
                &self.status_text
            } else {
                crate::stl!("no-replay-loaded")
            };
            ui.text(msg)
                .pos(ctx.ux(cx), ctx.uy(cy - 10.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us(card_w - 28.0))
                .size(ctx.tsz(13.5))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);
            ui.text(crate::stl!("select-or-open-a-replay-file"))
                .pos(ctx.ux(cx), ctx.uy(cy + 16.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us(card_w - 28.0))
                .size(ctx.tsz(10.8))
                .color(WinUiTheme::TEXT_TERTIARY)
                .draw();
        }

        if self.export_open {
            self.draw_export_drawer_winui(
                ui,
                &ctx,
                ctx.lw - WINUI_GAP - WINUI_DEBUG_W,
                body_y,
                WINUI_DEBUG_W,
                body_h,
            );
        } else if self.debug_open {
            self.draw_debug_drawer_winui(
                ui,
                &ctx,
                ctx.lw - WINUI_GAP - WINUI_DEBUG_W,
                body_y,
                WINUI_DEBUG_W,
                body_h,
            );
        }

        self.draw_bottom_dock_winui(
            ui,
            &ctx,
            WINUI_GAP,
            ctx.lh - WINUI_GAP - WINUI_BOTTOM_DOCK_H,
            ctx.lw - WINUI_GAP * 2.0,
            WINUI_BOTTOM_DOCK_H,
        );

        Ok(())
    }

}
