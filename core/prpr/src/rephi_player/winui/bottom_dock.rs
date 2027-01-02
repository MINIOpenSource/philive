use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    pub(in crate::rephi_player) fn draw_bottom_dock_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        dock_x: f32,
        dock_y: f32,
        dock_w: f32,
        dock_h: f32,
    ) {
        // Floating Acrylic-style bottom control surface
        fluent_card(
            ctx,
            ui,
            dock_x,
            dock_y,
            dock_w,
            dock_h,
            10.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            true,
        );

        let pad = 12.0;
        let tx0 = dock_x + pad;
        let tw = (dock_w - pad * 2.0).max(120.0);
        let dur = self.duration.max(0.01);
        let prog = (self.play_time / dur).clamp(0.0, 1.0) as f32;

        // --- Row 1: Rounded Overview Scrubber Bar ---
        let ov_y = dock_y + 9.0;
        let ov_h = 12.0;
        fluent_card(
            ctx,
            ui,
            tx0,
            ov_y,
            tw,
            ov_h,
            6.0,
            WinUiTheme::WELL_BG,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let win_l = ((self.play_time - self.track_half_window) / dur).clamp(0.0, 1.0) as f32;
        let win_r = ((self.play_time + self.track_half_window) / dur).clamp(0.0, 1.0) as f32;
        fill_round(
            ctx,
            ui,
            tx0 + tw * win_l,
            ov_y + 1.0,
            (tw * (win_r - win_l)).max(4.0),
            ov_h - 2.0,
            4.0,
            Color::new(0.376, 0.804, 1.0, 0.22),
        );
        fill_round(
            ctx,
            ui,
            tx0 + 1.0,
            ov_y + 1.0,
            ((tw - 2.0) * prog).max(0.0),
            ov_h - 2.0,
            5.0,
            Color::new(0.30, 0.76, 1.0, 0.36),
        );
        for r in &self.note_items {
            if r.kind >= 1 {
                let t_err = r.hold_break_time.unwrap_or(r.event_time);
                let rx = tx0 + ((t_err / dur).clamp(0.0, 1.0) as f32) * tw;
                ctx.fill(
                    ui,
                    rx - 0.8,
                    ov_y + 1.5,
                    1.6,
                    ov_h - 3.0,
                    NoteTrackItem::kind_color(r.kind),
                );
            }
        }
        // Distinct amber vertical markers for recorded pause timestamps
        for &pt in &self.pause_times {
            let px = tx0 + ((pt / dur).clamp(0.0, 1.0) as f32) * tw;
            fill_round(
                ctx,
                ui,
                px - 1.5,
                ov_y - 0.5,
                3.0,
                ov_h + 1.0,
                1.5,
                WinUiTheme::AMBER,
            );
        }
        fill_round(ctx, ui, tx0 + tw * prog - 1.5, ov_y - 1.5, 3.0, ov_h + 3.0, 1.5, WHITE);

        let ov_pad = if ctx.is_touch { 8.0 } else { 3.0 };
        let ov_hov = ctx.hovered(tx0, ov_y - ov_pad, tw, ov_h + ov_pad * 2.0);
        if ov_hov && ctx.clicked {
            self.focus = FocusField::None;
            self.scrubbing_overview = true;
        }
        if !ctx.down && self.scrubbing_overview {
            self.scrubbing_overview = false;
            self.seek_to_ex(self.play_time, true);
        }
        if self.scrubbing_overview {
            let ratio = ((ctx.mx - tx0) / tw).clamp(0.0, 1.0) as f64;
            let target = ratio * dur;
            if (target - self.play_time).abs() > 0.0005 {
                self.seek_to_ex(target, false);
            }
        }


        // --- Row 2 & Row 3: Rounded 4-Lane Note + Calibrated Latency Track ---
        let zt_y = ov_y + ov_h + 6.0;
        let zt_h = 96.0;
        self.draw_timeline_track_winui(ui, ctx, tx0, tw, ov_y, zt_y, zt_h, dur, ov_hov);

        // --- Row 4: WinUI 3 MediaTransportControls ---
        let cy = zt_y + zt_h + 9.0;
        let ch = 30.0;
        let mut x = tx0;

        let can_play = self.game_scene.is_some();
        if fluent_button_r(
            ctx,
            ui,
            x,
            cy,
            72.0,
            ch,
            15.0,
            if self.playing { crate::stl!("pause") } else { crate::stl!("play") },
            if self.playing {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Accent
            },
            can_play,
            11.4,
            false,
        ) {
            self.focus = FocusField::None;
            self.set_playing(!self.playing);
        }
        x += 78.0;

        // Grouped step buttons
        for &(lbl, w_btn, step) in &[
            ("-1ms", 42.0, -0.001),
            ("+1ms", 42.0, 0.001),
            ("-1F", 36.0, -1.0 / 60.0),
            ("+1F", 36.0, 1.0 / 60.0),
        ] {
            if fluent_button(
                ctx,
                ui,
                x,
                cy + 1.0,
                w_btn,
                ch - 2.0,
                lbl,
                WinBtnStyle::Standard,
                can_play,
                10.2,
                true,
            ) {
                self.focus = FocusField::None;
                self.set_playing(false);
                self.seek_to(self.play_time + step);
            }
            x += w_btn + 4.0;
        }
        x += 4.0;

        // Timecode capsule
        let tc_str = format!(
            "{} / {}",
            format_time_ms(self.play_time),
            format_time_ms(self.duration)
        );
        fill_round(ctx, ui, x, cy + 2.0, 154.0, ch - 4.0, 6.0, WinUiTheme::WELL_BG);
        stroke_round(
            ctx,
            ui,
            x,
            cy + 2.0,
            154.0,
            ch - 4.0,
            6.0,
            1.0,
            WinUiTheme::STROKE_SURFACE,
        );
        ui.text(tc_str)
            .pos(ctx.ux(x + 77.0), ctx.uy(cy + ch * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(11.4))
            .color(WinUiTheme::TEXT_PRIMARY)
            .draw_using(&CODE_FONT);

        // Right-side controls
        let mut rx = tx0 + tw;

        // Volume cluster
        rx -= 26.0;
        if fluent_button(ctx, ui, rx, cy + 1.0, 26.0, ch - 2.0, "+", WinBtnStyle::Standard, true, 11.2, true)
        {
            self.muted = false;
            self.volume = (self.volume + 0.1).min(1.0);
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 58.0;
        let vol_lbl = if self.muted {
            crate::stl!("mute").to_string()
        } else {
            format!("{}%", (self.volume * 100.0).round() as u32)
        };
        if fluent_button(
            ctx,
            ui,
            rx,
            cy + 1.0,
            55.0,
            ch - 2.0,
            &vol_lbl,
            if self.muted {
                WinBtnStyle::Standard
            } else {
                WinBtnStyle::Toggled
            },
            true,
            10.6,
            true,
        ) {
            self.muted = !self.muted;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 29.0;
        if fluent_button(ctx, ui, rx, cy + 1.0, 26.0, ch - 2.0, "-", WinBtnStyle::Standard, true, 11.2, true)
        {
            self.muted = false;
            self.volume = (self.volume - 0.1).max(0.0);
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 8.0;

        rx -= 52.0;
        if fluent_button(
            ctx,
            ui,
            rx,
            cy + 1.0,
            52.0,
            ch - 2.0,
            crate::stl!("sfx"),
            if self.sfx_enabled {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.0,
            false,
        ) {
            self.sfx_enabled = !self.sfx_enabled;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 6.0;

        rx -= 52.0;
        if fluent_button(
            ctx,
            ui,
            rx,
            cy + 1.0,
            52.0,
            ch - 2.0,
            crate::stl!("touch"),
            if self.show_touches {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.0,
            false,
        ) {
            self.show_touches = !self.show_touches;
            self.seek_to(self.play_time);
        }
        rx -= 8.0;

        rx -= 46.0;
        if fluent_button(
            ctx,
            ui,
            rx,
            cy + 1.0,
            46.0,
            ch - 2.0,
            crate::stl!("pitch"),
            if self.pitch_preserve {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            can_play,
            10.6,
            false,
        ) {
            self.focus = FocusField::None;
            self.pitch_preserve = !self.pitch_preserve;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 6.0;

        // WinUI 3 Speed TextBox with bottom accent focus indicator
        let inp_w = 58.0;
        rx -= inp_w;
        let is_spd_focus = self.focus == FocusField::SpeedInput;
        let spd_hov = ctx.hovered(rx, cy + 1.0, inp_w, ch - 2.0);
        fluent_textbox_frame(ctx, ui, rx, cy + 1.0, inp_w, ch - 2.0, is_spd_focus, spd_hov);
        if ctx.clicked {
            if spd_hov {
                self.focus = FocusField::SpeedInput;
                self.speed_input_buf.clear();
            } else if is_spd_focus {
                self.commit_speed_input();
                self.focus = FocusField::None;
            }
        }
        let spd_txt = if is_spd_focus {
            format!("{}|", self.speed_input_buf)
        } else {
            format!("{:.2}×", self.speed)
        };
        ui.text(spd_txt)
            .pos(ctx.ux(rx + inp_w * 0.5), ctx.uy(cy + ch * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(11.0))
            .color(if (self.speed - 1.0).abs() > 0.005 || is_spd_focus {
                WinUiTheme::ACCENT
            } else {
                WinUiTheme::TEXT_PRIMARY
            })
            .draw_using(&CODE_FONT);
        rx -= 10.0;

        // Windows 11 Fluent Speed Slider with signature dual-ring thumb
        let sld_w = 136.0f32.min((rx - (x + 164.0)).max(0.0));
        if sld_w >= 64.0 {
            rx -= sld_w;
            let sy = cy + ch * 0.5;
            let track_h = 4.0;
            let sld_hov = ctx.hovered(rx, cy, sld_w, ch);
            fill_round(
                ctx,
                ui,
                rx,
                sy - track_h * 0.5,
                sld_w,
                track_h,
                2.0,
                Color::new(1.0, 1.0, 1.0, 0.18),
            );
            for &tick_spd in &[0.25, 0.50, 1.00, 2.00] {
                let tu = nonlinear_speed_to_slider(tick_spd);
                let tx = rx + sld_w * tu;
                let th = if (tick_spd - 1.0).abs() < 0.01 { 10.0 } else { 6.0 };
                ctx.fill(
                    ui,
                    tx - 0.5,
                    sy - th * 0.5,
                    1.0,
                    th,
                    Color::new(
                        1.0,
                        1.0,
                        1.0,
                        if (tick_spd - 1.0).abs() < 0.01 { 0.48 } else { 0.22 },
                    ),
                );
            }

            let cur_u = nonlinear_speed_to_slider(self.speed);
            let fill_l = cur_u.min(0.5);
            let fill_r = cur_u.max(0.5);
            fill_round(
                ctx,
                ui,
                rx + sld_w * fill_l,
                sy - track_h * 0.5,
                (sld_w * (fill_r - fill_l)).max(2.0),
                track_h,
                2.0,
                WinUiTheme::ACCENT,
            );

            // Signature WinUI 3 dual-ring Slider thumb (dark elevated ring + inner Accent circle that grows on hover)
            let knob_x = rx + sld_w * cur_u;
            let outer_r = 8.0;
            let inner_r = if self.dragging_speed {
                3.8
            } else if sld_hov {
                5.4
            } else {
                4.4
            };
            ctx.circle(knob_x, sy, outer_r, Color::new(0.27, 0.27, 0.29, 1.0));
            ctx.circle_lines(knob_x, sy, outer_r, 1.0, Color::new(1.0, 1.0, 1.0, 0.16));
            ctx.circle(knob_x, sy, inner_r, WinUiTheme::ACCENT);

            if sld_hov && ctx.right_clicked {
                self.set_speed(1.0);
            }
            if sld_hov && ctx.clicked {
                self.focus = FocusField::None;
                self.dragging_speed = true;
            }
            if !ctx.down {
                self.dragging_speed = false;
            }
            if self.dragging_speed {
                let u = ((ctx.mx - rx) / sld_w).clamp(0.0, 1.0);
                let ns = slider_to_nonlinear_speed(u);
                if (ns - self.speed).abs() >= 0.005 {
                    self.set_speed(ns);
                }
            } else if sld_hov && ctx.wheel_y.abs() > 0.001 {
                self.set_speed(self.speed + if ctx.wheel_y > 0.0 { 0.05 } else { -0.05 });
            }
        }
    }
}
