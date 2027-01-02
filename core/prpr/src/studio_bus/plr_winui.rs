//! WinUI 3 / Fluent Design 2 control panel for PhiLive Renderer (`PLR`).
//!
//! Designed for fixed-height compact utility layout (`420 × 360`, non-resizable) so all 3
//! WinUI 3 SettingsCards and InfoBar toast fit comfortably with zero clipping.

use super::*;
use crate::winui::{
    draw_winui_titlebar, fill_round, fluent_button, fluent_card, fluent_pill,
    fluent_section_header, fluent_textbox_frame, stroke_round, WinBtnStyle, WinUiTheme,
    WINUI_CARD_RADIUS, WINUI_CTRL_RADIUS, WINUI_OVERLAY_RADIUS, WINUI_TITLEBAR_H,
};

#[cfg(feature = "server")]
impl PlrControlPanel {
    pub(super) fn render_winui(&mut self, painter: &mut crate::ui::TextPainter, fps: u32) {
        use crate::core::CODE_FONT;
        use crate::mirror::{
            copy_text_to_clipboard, get_connected_peer, host_tournament_mode, is_in_game_scene,
            list_hub_clients,
        };
        use crate::studio_ui::StudioCtx;
        use macroquad::prelude::*;

        self.poll_text_input();

        let ctx = StudioCtx::new();
        set_default_camera();
        clear_background(WinUiTheme::MICA_BASE);

        let mut ui = crate::ui::Ui::new(
            painter,
            Some((0, 0, ctx.win_w.round() as i32, ctx.win_h.round() as i32)),
        );
        set_camera(&ui.camera());

        ctx.fill(
            &mut ui,
            0.0,
            WINUI_TITLEBAR_H,
            ctx.lw,
            (ctx.lh - WINUI_TITLEBAR_H).max(0.0),
            WinUiTheme::MICA_ALT,
        );

        let pls_ep = connected_pls_endpoint();
        let status_txt = if pls_ep.is_some() {
            crate::stl!("fmt-connected-fps", "fps" => fps)
        } else {
            crate::stl!("fmt-connecting-fps", "fps" => fps)
        };
        let _ = draw_winui_titlebar(
            &ctx,
            &mut ui,
            &mut self.icons,
            "PhiLive Renderer",
            "",
            Some((
                &status_txt,
                if pls_ep.is_some() {
                    WinUiTheme::SUCCESS
                } else {
                    WinUiTheme::AMBER
                },
            )),
            false,
            true,
        );

        let sw = ctx.lw;
        let sh = ctx.lh;
        let pad = 10.0;
        let cw = (sw - pad * 2.0).max(160.0);
        let mut y = WINUI_TITLEBAR_H + 8.0;

        // ===== SettingsCard 1: PLS Connection (76px) =====
        let c1_h = 76.0;
        fluent_card(
            &ctx,
            &mut ui,
            pad,
            y,
            cw,
            c1_h,
            WINUI_OVERLAY_RADIUS,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );
        fluent_section_header(
            &ctx,
            &mut ui,
            pad + 12.0,
            y + 13.0,
            cw - 24.0,
            crate::stl!("pls-connection"),
            if pls_ep.is_some() { crate::stl!("online") } else { crate::stl!("waiting-2") },
        );

        let conn_desc = match &pls_ep {
            Some(ep) => crate::stl!("fmt-node-current", "ep" => ep),
            None => match get_studio_target_server() {
                Some(t) => crate::stl!("fmt-node-target", "ep" => t),
                None => crate::stl!("fmt-auto-discover", "port" => STUDIO_BUS_PORT),
            },
        };
        ui.text(conn_desc)
            .pos(ctx.ux(pad + 12.0), ctx.uy(y + 30.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(cw - 24.0))
            .size(ctx.tsz(10.3))
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);

        let inp_x = pad + 12.0;
        let inp_y = y + 42.0;
        let btn_w = 52.0;
        let inp_w = (cw - 24.0 - btn_w * 2.0 - 12.0).max(96.0);
        let inp_h = 25.0;
        let inp_hov = ctx.hovered(inp_x, inp_y, inp_w, inp_h);
        if ctx.clicked {
            if inp_hov {
                self.addr_focused = true;
            } else if !ctx.hovered(inp_x + inp_w + 6.0, inp_y, btn_w, inp_h) {
                self.addr_focused = false;
            }
        }
        fluent_textbox_frame(&ctx, &mut ui, inp_x, inp_y, inp_w, inp_h, self.addr_focused, inp_hov);
        let (disp_txt, disp_col) = if self.addr_input.is_empty() && !self.addr_focused {
            (crate::stl!("ip-port").to_string(), WinUiTheme::TEXT_TERTIARY)
        } else if self.addr_focused {
            (format!("{}|", self.addr_input), WinUiTheme::TEXT_PRIMARY)
        } else {
            (self.addr_input.clone(), WinUiTheme::TEXT_PRIMARY)
        };
        ui.text(disp_txt)
            .pos(ctx.ux(inp_x + 9.0), ctx.uy(inp_y + inp_h * 0.5))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(inp_w - 16.0))
            .size(ctx.tsz(10.5))
            .color(disp_col)
            .draw_using(&CODE_FONT);

        if fluent_button(
            &ctx,
            &mut ui,
            inp_x + inp_w + 6.0,
            inp_y,
            btn_w,
            inp_h,
            crate::stl!("connect"),
            WinBtnStyle::Accent,
            true,
            10.8,
            false,
        ) {
            self.apply_addr_connect();
        }
        if fluent_button(
            &ctx,
            &mut ui,
            inp_x + inp_w + 6.0 + btn_w + 6.0,
            inp_y,
            btn_w,
            inp_h,
            crate::stl!("auto"),
            WinBtnStyle::Standard,
            true,
            10.8,
            false,
        ) {
            self.addr_input.clear();
            self.addr_focused = false;
            set_studio_target_server(None);
            self.set_toast(crate::stl!("auto-discover-pls"));
        }
        y += c1_h + 6.0;

        // ===== SettingsCard 2: Broadcast Output (60px) =====
        let c2_h = 60.0;
        fluent_card(
            &ctx,
            &mut ui,
            pad,
            y,
            cw,
            c2_h,
            WINUI_OVERLAY_RADIUS,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );
        fluent_section_header(&ctx, &mut ui, pad + 12.0, y + 15.0, cw - 24.0, crate::stl!("broadcast-output"), "");

        let src_btn_lbl = if cfg!(target_os = "macos") {
            crate::stl!("copy-syphon-name")
        } else if cfg!(target_os = "windows") {
            crate::stl!("copy-spout2-name")
        } else {
            crate::stl!("copy-name-philive")
        };
        let copy_w = 114.0;
        if fluent_button(
            &ctx,
            &mut ui,
            pad + cw - 12.0 - copy_w,
            y + 5.0,
            copy_w,
            22.0,
            src_btn_lbl,
            WinBtnStyle::Standard,
            true,
            10.2,
            false,
        ) {
            copy_text_to_clipboard("PhiLive");
            self.set_toast(crate::stl!("copied-source-philive"));
        }

        let out_status = crate::spout_out::get_status_label();
        fill_round(
            &ctx,
            &mut ui,
            pad + 12.0,
            y + 31.0,
            cw - 24.0,
            22.0,
            WINUI_CTRL_RADIUS,
            WinUiTheme::WELL_BG,
        );
        stroke_round(
            &ctx,
            &mut ui,
            pad + 12.0,
            y + 31.0,
            cw - 24.0,
            22.0,
            WINUI_CTRL_RADIUS,
            1.0,
            WinUiTheme::STROKE_CARD,
        );
        ui.text(crate::stl!("fmt-output-status", "status" => out_status))
            .pos(ctx.ux(pad + 19.0), ctx.uy(y + 42.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(cw - 38.0))
            .size(ctx.tsz(10.2))
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);
        y += c2_h + 6.0;

        // ===== SettingsCard 3: Independent Audio Volume Controls (56px) =====
        let c_vol_h = 56.0;
        fluent_card(
            &ctx,
            &mut ui,
            pad,
            y,
            cw,
            c_vol_h,
            WINUI_OVERLAY_RADIUS,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );
        fluent_section_header(&ctx, &mut ui, pad + 12.0, y + 13.0, cw - 24.0, crate::stl!("local-volume"), "");
        {
            let prefs = crate::mirror::get_host_audio_prefs();
            let col_gap = 12.0;
            let col_w = (cw - 24.0 - col_gap) * 0.5;
            let row_y = y + 25.0;
            let row_h = 22.0;
            let draw_vol_cell = |ui: &mut crate::ui::Ui, x0: f32, label: &str, vol: f32| -> (f32, bool) {
                ui.text(label)
                    .pos(ctx.ux(x0), ctx.uy(row_y + row_h * 0.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.6))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw();
                let bw = 22.0;
                let vw = 44.0;
                let rx = x0 + col_w;
                let plus_x = rx - bw;
                let val_x = plus_x - vw - 4.0;
                let minus_x = val_x - bw - 4.0;
                let mut delta = 0.0f32;
                if fluent_button(&ctx, ui, minus_x, row_y, bw, row_h, "-", WinBtnStyle::Standard, true, 11.5, true) {
                    delta -= 0.05;
                }
                let hov_v = ctx.hovered(val_x, row_y, vw, row_h);
                let pct = format!("{}%", (vol * 100.0).round() as i32);
                ui.text(pct)
                    .pos(ctx.ux(val_x + vw * 0.5), ctx.uy(row_y + row_h * 0.5))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.8))
                    .color(if vol <= 0.001 {
                        WinUiTheme::TEXT_TERTIARY
                    } else if hov_v {
                        WinUiTheme::ACCENT_TEXT
                    } else {
                        WinUiTheme::TEXT_PRIMARY
                    })
                    .draw_using(&CODE_FONT);
                if fluent_button(&ctx, ui, plus_x, row_y, bw, row_h, "+", WinBtnStyle::Standard, true, 11.5, true) {
                    delta += 0.05;
                }
                (delta, hov_v && ctx.clicked)
            };

            let (dm, mute_m) = draw_vol_cell(&mut ui, pad + 12.0, crate::stl!("music-vol"), prefs.music_volume);
            if mute_m {
                let next = if prefs.music_volume > 0.001 { 0.0 } else { 0.5 };
                crate::mirror::set_host_audio_prefs(|p| p.music_volume = next);
            } else if dm.abs() > 1e-4 {
                crate::mirror::set_host_audio_prefs(|p| {
                    p.music_volume = ((p.music_volume * 20.0).round() / 20.0 + dm).clamp(0.0, 1.5);
                });
            }

            let (ds, mute_s) = draw_vol_cell(&mut ui, pad + 12.0 + col_w + col_gap, crate::stl!("hit-sfx"), prefs.sfx_volume);
            if mute_s {
                let next = if prefs.sfx_volume > 0.001 { 0.0 } else { 0.5 };
                crate::mirror::set_host_audio_prefs(|p| p.sfx_volume = next);
            } else if ds.abs() > 1e-4 {
                crate::mirror::set_host_audio_prefs(|p| {
                    p.sfx_volume = ((p.sfx_volume * 20.0).round() / 20.0 + ds).clamp(0.0, 1.5);
                });
            }
        }
        y += c_vol_h + 6.0;

        // ===== SettingsCard 4: Live Session Status (64px) =====
        let c3_h = 64.0;
        fluent_card(
            &ctx,
            &mut ui,
            pad,
            y,
            cw,
            c3_h,
            WINUI_OVERLAY_RADIUS,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );
        fluent_section_header(&ctx, &mut ui, pad + 12.0, y + 13.0, cw - 24.0, crate::stl!("live-status"), "");

        let mode_str = if host_tournament_mode() { crate::stl!("tournament") } else { crate::stl!("normal") };
        let play_str = if is_in_game_scene() { crate::stl!("rendering-chart") } else { crate::stl!("idle") };
        let clients = list_hub_clients();
        let online_plc = clients.iter().filter(|c| c.online).count();
        let plc_str = if online_plc > 0 {
            format!("PLC × {online_plc}")
        } else if let Some(peer) = get_connected_peer() {
            format!("PLC: {peer}")
        } else {
            crate::stl!("waiting-for-plc").to_string()
        };
        let (plr_cnt, pld_cnt) = remote_studio_counts();

        let bw = fluent_pill(
            &ctx,
            &mut ui,
            pad + 12.0,
            y + 32.0,
            mode_str,
            WinUiTheme::ACCENT_TEXT,
            WinUiTheme::ACCENT_SOFT,
            WinUiTheme::ACCENT_STROKE,
            false,
        );
        fluent_pill(
            &ctx,
            &mut ui,
            pad + 18.0 + bw,
            y + 32.0,
            play_str,
            if is_in_game_scene() {
                WinUiTheme::SUCCESS
            } else {
                WinUiTheme::TEXT_SECONDARY
            },
            WinUiTheme::CARD_BG,
            WinUiTheme::STROKE_CARD,
            false,
        );

        ui.text(format!("{plc_str}  ·  PLR × {plr_cnt}  ·  PLD × {pld_cnt}"))
            .pos(ctx.ux(pad + 12.0), ctx.uy(y + 52.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(cw - 24.0))
            .size(ctx.tsz(10.2))
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);

        // ===== Dedicated Footer InfoBar Toast (never overlaps Card 3) =====
        if let Some((ref msg, ts)) = self.toast {
            if ts.elapsed() < Duration::from_secs(3) {
                let ty = sh - 32.0;
                fluent_card(
                    &ctx,
                    &mut ui,
                    pad,
                    ty,
                    cw,
                    24.0,
                    WINUI_CARD_RADIUS,
                    WinUiTheme::FLYOUT_BG,
                    WinUiTheme::ACCENT_STROKE,
                    true,
                );
                ui.text(msg)
                    .pos(ctx.ux(sw * 0.5), ctx.uy(ty + 12.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(cw - 20.0))
                    .size(ctx.tsz(10.5))
                    .color(WinUiTheme::ACCENT_TEXT)
                    .draw();
            } else {
                self.toast = None;
            }
        }

        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
    }
}
