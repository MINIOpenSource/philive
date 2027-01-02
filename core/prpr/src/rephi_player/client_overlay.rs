//! Stage gesture handling and client-mode overlay rendering.

use super::*;

impl RephiPlayerScene {
    pub(super) fn handle_stage_gestures(
        &mut self,
        ctx: &StudioCtx,
        stage_hov: bool,
        over_ui: bool,
        draw_x: f32,
        draw_y: f32,
        draw_w: f32,
        draw_h: f32,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
    ) {
        if self.game_scene.is_none() {
            return;
        }
        // 1. Two-finger pinch-to-zoom & pan on touch
        if ctx.multi_touch_active && !over_ui {
            if let Some((pcx, pcy)) = ctx.pinch_center {
                if pcx >= clip_x && pcx <= clip_x + clip_w && pcy >= clip_y && pcy <= clip_y + clip_h {
                    self.stage_touch_consumed = true;
                    self.stage_touch_anchor = None;
                    let old_z = self.stage_zoom;
                    let new_z = (old_z * ctx.pinch_ratio).clamp(1.0, 6.0);
                    if (new_z - old_z).abs() > 1e-4 {
                        let cx_stage = draw_x + draw_w * 0.5;
                        let cy_stage = draw_y + draw_h * 0.5;
                        let rel_x = pcx - cx_stage;
                        let rel_y = pcy - cy_stage;
                        let scale_ratio = new_z / old_z;
                        self.stage_pan.0 = rel_x - (rel_x - self.stage_pan.0) * scale_ratio;
                        self.stage_pan.1 = rel_y - (rel_y - self.stage_pan.1) * scale_ratio;
                        self.stage_zoom = new_z;
                    }
                    self.stage_pan.0 += ctx.pinch_pan_delta.0;
                    self.stage_pan.1 += ctx.pinch_pan_delta.1;
                    if self.stage_zoom <= 1.01 {
                        self.reset_stage_view();
                    }
                    return;
                }
            }
        }

        // 2. Single-finger pan on zoomed stage (touch)
        if ctx.is_touch {
            if ctx.down && !ctx.multi_touch_active {
                if let Some((ax, ay, px0, py0)) = self.stage_touch_anchor {
                    let dx = ctx.mx - ax;
                    let dy = ctx.my - ay;
                    if self.stage_zoom > 1.01 && dx.hypot(dy) >= 6.0 {
                        self.stage_touch_dragged = true;
                        self.stage_panning = true;
                        self.stage_pan.0 = px0 + dx;
                        self.stage_pan.1 = py0 + dy;
                    }
                }
            } else {
                self.stage_panning = false;
            }
            return;
        }

        // 3. Desktop mouse wheel zoom & middle/right/Shift+left pan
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

    pub(super) fn handle_stage_tap_play_pause(&mut self, ctx: &StudioCtx, stage_hov: bool, note_clicked: bool) {
        if ctx.is_touch {
            if note_clicked || ctx.multi_touch_active {
                self.stage_touch_consumed = true;
                self.stage_touch_anchor = None;
            } else if ctx.clicked && stage_hov {
                self.stage_touch_anchor = Some((ctx.mx, ctx.my, self.stage_pan.0, self.stage_pan.1));
                self.stage_touch_dragged = false;
                self.stage_touch_consumed = false;
            } else if ctx.released {
                let had_anchor = self.stage_touch_anchor.take().is_some();
                if had_anchor && stage_hov && !self.stage_touch_dragged && !self.stage_touch_consumed {
                    self.focus = FocusField::None;
                    self.set_playing(!self.playing);
                }
                self.stage_touch_dragged = false;
                self.stage_touch_consumed = false;
            } else if !ctx.down {
                self.stage_touch_anchor = None;
                self.stage_touch_dragged = false;
                self.stage_touch_consumed = false;
            }
        } else if ctx.clicked && stage_hov && !note_clicked && !self.stage_panning {
            self.focus = FocusField::None;
            self.set_playing(!self.playing);
        }
    }
    pub(super) fn render_client_overlay(&mut self, ui: &mut Ui, ctx: &StudioCtx) -> Result<()> {
        use crate::winui::{fluent_card, WinUiTheme};

        let gap = 8.0f32;
        let top_x = 12.0f32;
        let top_y = 10.0f32;
        let top_w = (ctx.lw - 24.0).max(200.0);
        let top_h = 36.0f32;

        let dock_x = 12.0f32;
        let dock_w = (ctx.lw - 24.0).max(320.0);
        let dock_h = 178.0f32;
        let dock_y = (ctx.lh - dock_h - 10.0).max(top_y + top_h + gap);

        let dbg_w = 314.0f32;
        let dbg_x = (ctx.lw - dbg_w - 12.0).max(12.0);
        let dbg_y = top_y + top_h + gap;
        let dbg_bottom = if self.timeline_open {
            dock_y - gap
        } else {
            ctx.lh - 10.0
        };
        let dbg_h = (dbg_bottom - dbg_y).max(140.0);

        // Stage viewport squeezed cleanly between top bar, bottom timeline, and right debug drawer
        let center_x = 12.0f32;
        let center_y = top_y + top_h + gap;
        let center_right = if self.debug_open {
            (dbg_x - gap).max(center_x + 120.0)
        } else {
            (ctx.lw - 12.0).max(center_x + 120.0)
        };
        let center_bottom = if self.timeline_open {
            (dock_y - gap).max(center_y + 80.0)
        } else {
            (ctx.lh - 10.0).max(center_y + 80.0)
        };
        let center_w = (center_right - center_x).max(120.0);
        let center_h = (center_bottom - center_y).max(80.0);

        let stage_pad = 6.0f32;
        let avail_w = (center_w - stage_pad * 2.0).max(64.0);
        let avail_h = (center_h - stage_pad * 2.0).max(64.0);
        let target_aspect = self.desired_stage_aspect(avail_w, avail_h);
        let (draw_w, draw_h) = if avail_w / avail_h > target_aspect {
            (avail_h * target_aspect, avail_h)
        } else {
            (avail_w, avail_w / target_aspect)
        };
        let draw_x = center_x + (center_w - draw_w) * 0.5;
        let draw_y = center_y + (center_h - draw_h) * 0.5;

        let (pre_clip_x, pre_clip_y, pre_clip_w, pre_clip_h) = if self.stage_zoom > 1.01 {
            (center_x, center_y, center_w.max(16.0), center_h.max(16.0))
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

        fluent_card(
            ctx,
            ui,
            center_x,
            center_y,
            center_w,
            center_h,
            8.0,
            WinUiTheme::WELL_BG,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let over_floating_ui = ctx.hovered(top_x, top_y, top_w, top_h)
            || (self.timeline_open && ctx.hovered(dock_x, dock_y, dock_w, dock_h))
            || (self.debug_open && ctx.hovered(dbg_x, dbg_y, dbg_w, dbg_h));

        let (clip_x, clip_y, clip_w, clip_h) = if self.stage_zoom > 1.01 {
            (center_x, center_y, center_w.max(16.0), center_h.max(16.0))
        } else {
            (draw_x, draw_y, draw_w, draw_h)
        };
        let stage_hov = !over_floating_ui && ctx.hovered(clip_x, clip_y, clip_w, clip_h);

        self.handle_stage_gestures(
            ctx,
            stage_hov,
            over_floating_ui,
            draw_x,
            draw_y,
            draw_w,
            draw_h,
            clip_x,
            clip_y,
            clip_w,
            clip_h,
        );

        let view_w = draw_w * self.stage_zoom;
        let view_h = draw_h * self.stage_zoom;
        let max_px = ((view_w - clip_w) * 0.5).max(0.0);
        let max_py = ((view_h - clip_h) * 0.5).max(0.0);
        self.stage_pan.0 = self.stage_pan.0.clamp(-max_px, max_px);
        self.stage_pan.1 = self.stage_pan.1.clamp(-max_py, max_py);
        let _view_x = draw_x + (draw_w - view_w) * 0.5 + self.stage_pan.0;
        let _view_y = draw_y + (draw_h - view_h) * 0.5 + self.stage_pan.1;

        // Client Replay renders at 1x native resolution without 2x SSAA supersampling
        if let Some((_rt_w, _rt_h, rt_tex)) = self
            .render_target
            .as_ref()
            .map(|(w, h, rt)| (*w, *h, rt.texture))
        {
            if self.game_scene.is_some() {
                ctx.with_scissor(ui, clip_x, clip_y, clip_w, clip_h, |_ui| {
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
                });
                let note_clicked = if self.debug_open && self.debug_stage_overlay && !over_floating_ui {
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
                } else if self.debug_open && self.debug_stage_overlay {
                    // Still draw overlay visuals even when pointer is over floating panels
                    let mut passive_ctx = *ctx;
                    passive_ctx.clicked = false;
                    passive_ctx.down = false;
                    self.draw_stage_debug_overlay(
                        ui,
                        &passive_ctx,
                        clip_x,
                        clip_y,
                        clip_w,
                        clip_h,
                        pre_clip_x,
                        pre_clip_y,
                        pre_clip_w,
                        pre_clip_h,
                    );
                    false
                } else {
                    false
                };
                if self.stage_zoom > 1.01 {
                    crate::winui::mask_round_corners(
                        ctx,
                        ui,
                        center_x,
                        center_y,
                        center_w,
                        center_h,
                        8.0,
                        WinUiTheme::MICA_BASE,
                        WinUiTheme::STROKE_SURFACE,
                    );
                }
                self.handle_stage_tap_play_pause(ctx, stage_hov, note_clicked);
            }
        }
        if self.game_scene.is_none() {
            let msg = if self.load_task.is_some() {
                crate::stl!("loading-replay")
            } else if !self.status_text.is_empty() {
                &self.status_text
            } else {
                crate::stl!("no-replay-loaded")
            };
            ui.text(msg)
                .pos(ctx.ux(draw_x + draw_w * 0.5), ctx.uy(draw_y + draw_h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us((draw_w - 32.0).max(80.0)))
                .size(ctx.tsz(14.0))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw();
        }

        // Floating Top Bar (WinUI 3 Fluent CommandBar)
        use crate::winui::{fluent_button, WinBtnStyle};
        fluent_card(
            ctx,
            ui,
            top_x,
            top_y,
            top_w,
            top_h,
            8.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            true,
        );
        let hcy = top_y + top_h * 0.5;
        let mut hx = top_x + 8.0;
        if fluent_button(
            ctx,
            ui,
            hx,
            hcy - 12.5,
            64.0,
            25.0,
            crate::stl!("back"),
            WinBtnStyle::Standard,
            true,
            11.2,
            false,
        ) {
            self.stop_audio();
            self.pop_requested = true;
        }
        hx += 72.0;

        let mut hrx = top_x + top_w - 8.0;
        hrx -= 76.0;
        if fluent_button(
            ctx,
            ui,
            hrx,
            hcy - 12.5,
            76.0,
            25.0,
            crate::stl!("judge-debug"),
            if self.debug_open {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.0,
            false,
        ) {
            self.debug_open = !self.debug_open;
        }
        hrx -= 6.0;

        hrx -= 64.0;
        if fluent_button(
            ctx,
            ui,
            hrx,
            hcy - 12.5,
            64.0,
            25.0,
            crate::stl!("timeline"),
            if self.timeline_open {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.0,
            false,
        ) {
            self.timeline_open = !self.timeline_open;
        }
        hrx -= 6.0;

        let asp_lbl = format!("画幅 {}", self.aspect_mode.label());
        hrx -= 78.0;
        if fluent_button(
            ctx,
            ui,
            hrx,
            hcy - 12.5,
            78.0,
            25.0,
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
        if self.stage_zoom > 1.01 {
            hrx -= 6.0;
            let z_lbl = format!("{:.1}× 重置", self.stage_zoom);
            hrx -= 66.0;
            if fluent_button(
                ctx,
                ui,
                hrx,
                hcy - 12.5,
                66.0,
                25.0,
                &z_lbl,
                WinBtnStyle::Toggled,
                true,
                10.4,
                true,
            ) {
                self.reset_stage_view();
            }
        }

        let title_avail = (hrx - hx - 10.0).max(0.0);
        if title_avail > 80.0 {
            let mut label = self
                .manifest
                .as_ref()
                .map(|m| format!("{} · {}", m.chart_name, m.info.level))
                .unwrap_or_else(|| self.status_text.clone());
            if let Some(ref gs) = self.game_scene {
                let res = gs.judge.result();
                let frame_no = (self.play_time * 60.0).round() as u64;
                if title_avail > 340.0 {
                    label = format!(
                        "{}   |   F{:05}  {:07}  {:6.2}%  {}x  P{} G{} B{} M{}",
                        label,
                        frame_no,
                        res.score,
                        res.accuracy * 100.0,
                        gs.judge.combo(),
                        res.counts[0],
                        res.counts[1],
                        res.counts[2],
                        res.counts[3],
                    );
                }
            }
            ui.text(label)
                .pos(ctx.ux(hx), ctx.uy(hcy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(title_avail))
                .size(ctx.tsz(11.4))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&CODE_FONT);
        }

        // Floating Right Judgment Debug Drawer
        if self.debug_open {
            self.draw_debug_drawer_winui(ui, ctx, dbg_x, dbg_y, dbg_w, dbg_h);
        }

        // Floating Bottom Timeline
        if self.timeline_open {
            self.draw_bottom_dock_winui(ui, ctx, dock_x, dock_y, dock_w, dock_h);
        }

        Ok(())
    }
}
