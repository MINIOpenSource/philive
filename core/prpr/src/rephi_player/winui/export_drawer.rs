//! WinUI 3 right-side MP4 Export drawer with in-place rendering progress, abort control,
//! native resolution export, H.264/H.265/AV1 codecs, expandable advanced encoding options,
//! and complete render/mod/HUD switches.

use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    pub(super) fn draw_export_drawer_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        dx: f32,
        body_y: f32,
        dw: f32,
        body_h: f32,
    ) {
        fluent_card(
            ctx,
            ui,
            dx,
            body_y,
            dw,
            body_h,
            8.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let pad = 10.0;
        let ix = dx + pad;
        let iw = dw - pad * 2.0;
        let hdr_y = body_y + 16.0;

        let (out_w, out_h) = self.export_resolution();
        let res_tag = format!("{out_w}×{out_h}");
        fluent_section_header(ctx, ui, ix, hdr_y, iw, crate::stl!("export-mp4"), &res_tag);

        let is_exporting = self.offline_exporter.is_some();
        let prog = crate::rephi::offline_render_progress();

        // --- In-Place Live Progress Card (when exporting) ---
        if is_exporting {
            let cy = hdr_y + 18.0;
            let card_h = 158.0;
            fluent_card(
                ctx,
                ui,
                ix,
                cy,
                iw,
                card_h,
                6.0,
                WinUiTheme::CARD_SOLID,
                WinUiTheme::ACCENT_STROKE,
                false,
            );
            let px = ix + 10.0;
            let pw = iw - 20.0;
            let mut py = cy + 16.0;

            ui.text(crate::stl!("exporting-video"))
                .pos(ctx.ux(px), ctx.uy(py))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.2))
                .color(WinUiTheme::ACCENT_TEXT)
                .draw_using(&BOLD_FONT);

            if !prog.encoder.is_empty() {
                ui.text(&prog.encoder)
                    .pos(ctx.ux(px + pw), ctx.uy(py))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.0))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw_using(&CODE_FONT);
            }
            py += 20.0;

            ui.text(&prog.status)
                .pos(ctx.ux(px), ctx.uy(py))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(pw))
                .size(ctx.tsz(10.4))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw();
            py += 18.0;

            let pct = (prog.frame_idx as f32 / prog.total_frames.max(1) as f32).clamp(0.0, 1.0);
            fill_round(ctx, ui, px, py, pw, 8.0, 4.0, WinUiTheme::WELL_BG);
            if pct > 0.002 {
                fill_round(
                    ctx,
                    ui,
                    px,
                    py,
                    (pw * pct).max(8.0),
                    8.0,
                    4.0,
                    WinUiTheme::ACCENT_FILL,
                );
            }
            py += 18.0;

            let pct_lbl = format!(
                "{} / {} 帧  ({:.1}%)",
                prog.frame_idx,
                prog.total_frames,
                pct * 100.0
            );
            ui.text(&pct_lbl)
                .pos(ctx.ux(px), ctx.uy(py))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.5))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&CODE_FONT);
            py += 18.0;

            if let Some(ref out_p) = prog.output_path {
                let fname = out_p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("output.mp4");
                ui.text(crate::stl!("fmt-output-file", "name" => fname))
                    .pos(ctx.ux(px), ctx.uy(py))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(pw))
                    .size(ctx.tsz(9.8))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw_using(&CODE_FONT);
            }
            py += 18.0;

            // Abort Export Button (rose-accented WinUI button)
            let hov_abort = ctx.hovered(px, py, pw, 30.0);
            let abort_bg = if hov_abort && ctx.down {
                Color::new(0.68, 0.16, 0.22, 0.96)
            } else if hov_abort {
                Color::new(0.84, 0.22, 0.30, 0.96)
            } else {
                Color::new(0.76, 0.18, 0.25, 0.92)
            };
            fill_round(ctx, ui, px, py, pw, 30.0, 4.0, abort_bg);
            stroke_round(
                ctx,
                ui,
                px,
                py,
                pw,
                30.0,
                4.0,
                1.0,
                Color::new(1.0, 1.0, 1.0, 0.16),
            );
            ui.text(crate::stl!("abort-export"))
                .pos(ctx.ux(px + pw * 0.5), ctx.uy(py + 15.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.4))
                .color(WHITE)
                .draw_using(&BOLD_FONT);
            if hov_abort && ctx.clicked {
                self.abort_offline_render();
            }
            return;
        }

        // --- Scrollable Configuration Form + Pinned Bottom CTA ---
        let has_replay = self.active_path.is_some();
        let footer_h = 50.0;
        let view_y = hdr_y + 16.0;
        let view_h = (body_y + body_h - footer_h - view_y).max(60.0);

        let adv_h = if self.export_adv_open { 190.0 } else { 0.0 };
        let status_h = if !prog.status.is_empty() && !prog.active { 40.0 } else { 0.0 };
        // Exact sum: Res(50)+FPS(50)+Codec(50)+AdvBtn(34)+Path(34)+RenderCard(254)+HudCard(150)+Pad(18) = 640
        let content_h = 640.0 + adv_h + status_h;
        let max_scroll = (content_h - view_h).max(0.0);

        if ctx.hovered(dx, view_y, dw, view_h) && ctx.wheel_y.abs() > 0.001 {
            let delta = if ctx.wheel_y.abs() > 4.0 {
                -ctx.wheel_y * 0.35
            } else {
                -ctx.wheel_y * 28.0
            };
            self.export_scroll = (self.export_scroll + delta).clamp(0.0, max_scroll);
        } else {
            self.export_scroll = self.export_scroll.clamp(0.0, max_scroll);
        }

        let content_w = if max_scroll > 1.0 { iw - 7.0 } else { iw };
        let out_fps = self.export_fps();
        let preview_name = self
            .export_output_override
            .as_ref()
            .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()))
            .or_else(|| {
                self.active_path.as_ref().map(|p| {
                    default_output_path_for(p, out_w, out_h, out_fps)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("output.mp4")
                        .to_string()
                })
            })
            .unwrap_or_else(|| crate::stl!("no-replay-selected").to_string());

        let mut pick_output_path = false;
        let in_view = ctx.hovered(dx, view_y, dw, view_h);
        let mut s_ctx = *ctx;
        if !in_view {
            s_ctx.clicked = false;
            s_ctx.down = false;
        }

        ctx.with_scissor(ui, dx + 2.0, view_y, dw - 4.0, view_h, |ui| {
            let mut cy = view_y - self.export_scroll;

            // 1. Resolution (Native / 1080p / 2K / 4K)
            ui.text(crate::stl!("resolution"))
                .pos(ctx.ux(ix + 2.0), ctx.uy(cy + 7.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.5))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw();
            cy += 16.0;
            if let Some(idx) = fluent_segmented(
                &s_ctx,
                ui,
                ix,
                cy,
                content_w,
                26.0,
                &[crate::stl!("native"), "1080p", "2K", "4K"],
                self.export_res_idx,
                10.4,
            ) {
                self.export_res_idx = idx;
            }
            cy += 34.0;

            // 2. Frame Rate
            ui.text(crate::stl!("frame-rate"))
                .pos(ctx.ux(ix + 2.0), ctx.uy(cy + 7.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.5))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw();
            cy += 16.0;
            if let Some(idx) = fluent_segmented(
                &s_ctx,
                ui,
                ix,
                cy,
                content_w,
                26.0,
                &["60 FPS", "120 FPS", "240 FPS"],
                self.export_fps_idx,
                10.4,
            ) {
                self.export_fps_idx = idx;
            }
            cy += 34.0;

            // 3. Video Codec (H.264 / H.265 / AV1)
            ui.text(crate::stl!("video-codec"))
                .pos(ctx.ux(ix + 2.0), ctx.uy(cy + 7.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.5))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw();
            cy += 16.0;
            let codec_idx = match self.export_codec {
                VideoCodec::H264 => 0,
                VideoCodec::H265 => 1,
                VideoCodec::Av1 => 2,
            };
            if let Some(idx) = fluent_segmented(
                &s_ctx,
                ui,
                ix,
                cy,
                content_w,
                26.0,
                &["H.264", "H.265", "AV1"],
                codec_idx,
                10.4,
            ) {
                self.export_codec = match idx {
                    0 => VideoCodec::H264,
                    2 => VideoCodec::Av1,
                    _ => VideoCodec::H265,
                };
            }
            cy += 34.0;

            // 4. Expandable Advanced Encoding Options
            let adv_lbl = if self.export_adv_open {
                crate::stl!("advanced-encoding-hide")
            } else {
                crate::stl!("advanced-encoding-show")
            };
            if fluent_button(
                &s_ctx,
                ui,
                ix,
                cy,
                content_w,
                26.0,
                adv_lbl,
                if self.export_adv_open {
                    WinBtnStyle::Toggled
                } else {
                    WinBtnStyle::Standard
                },
                true,
                10.6,
                false,
            ) {
                self.export_adv_open = !self.export_adv_open;
            }
            cy += 32.0;

            if self.export_adv_open {
                let card_h = 182.0;
                fluent_card(
                    ctx,
                    ui,
                    ix,
                    cy,
                    content_w,
                    card_h,
                    6.0,
                    WinUiTheme::CARD_SOLID,
                    WinUiTheme::STROKE_CARD,
                    false,
                );
                let ax = ix + 8.0;
                let aw = content_w - 16.0;
                let mut ay = cy + 6.0;

                if fluent_toggle_switch(
                    &s_ctx,
                    ui,
                    ax,
                    ay,
                    aw,
                    26.0,
                    crate::stl!("hardware-accel"),
                    self.export_encode_opts.hw_accel,
                    true,
                ) {
                    self.export_encode_opts.hw_accel = !self.export_encode_opts.hw_accel;
                }
                ay += 28.0;

                // CRF / CQ stepper
                ui.text(crate::stl!("quality-crf"))
                    .pos(ctx.ux(ax + 2.0), ctx.uy(ay + 12.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.0))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw();
                let bw = 24.0;
                let vw = 34.0;
                let plus_x = ax + aw - bw;
                let val_x = plus_x - vw - 4.0;
                let minus_x = val_x - bw - 4.0;
                if fluent_button(&s_ctx, ui, minus_x, ay, bw, 22.0, "-", WinBtnStyle::Standard, true, 11.5, true) {
                    self.export_encode_opts.crf = self.export_encode_opts.crf.saturating_sub(1).max(10);
                }
                ui.text(format!("{}", self.export_encode_opts.crf))
                    .pos(ctx.ux(val_x + vw * 0.5), ctx.uy(ay + 11.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.8))
                    .color(WinUiTheme::TEXT_PRIMARY)
                    .draw_using(&CODE_FONT);
                if fluent_button(&s_ctx, ui, plus_x, ay, bw, 22.0, "+", WinBtnStyle::Standard, true, 11.5, true) {
                    self.export_encode_opts.crf = (self.export_encode_opts.crf + 1).min(36);
                }
                ay += 28.0;

                // Preset
                ui.text(crate::stl!("preset"))
                    .pos(ctx.ux(ax + 2.0), ctx.uy(ay + 6.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.8))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw();
                ay += 14.0;
                if let Some(idx) = fluent_segmented(
                    &s_ctx,
                    ui,
                    ax,
                    ay,
                    aw,
                    24.0,
                    &[crate::stl!("fastest"), crate::stl!("fast"), crate::stl!("balanced"), crate::stl!("quality")],
                    self.export_encode_opts.preset_idx,
                    10.0,
                ) {
                    self.export_encode_opts.preset_idx = idx;
                }
                ay += 30.0;

                // Bit depth
                let depth_idx = usize::from(self.export_encode_opts.pix_fmt_10bit);
                if let Some(idx) = fluent_segmented(
                    &s_ctx,
                    ui,
                    ax,
                    ay,
                    aw,
                    24.0,
                    &["8-bit (yuv420p)", "10-bit (p10le)"],
                    depth_idx,
                    10.0,
                ) {
                    self.export_encode_opts.pix_fmt_10bit = idx == 1;
                }
                ay += 30.0;

                // Audio bitrate
                if let Some(idx) = fluent_segmented(
                    &s_ctx,
                    ui,
                    ax,
                    ay,
                    aw,
                    24.0,
                    &["192k", "256k", "320k", crate::stl!("alac")],
                    self.export_encode_opts.audio_bitrate_idx,
                    9.8,
                ) {
                    self.export_encode_opts.audio_bitrate_idx = idx;
                }
                cy += card_h + 8.0;
            }

            // 5. Output Path Selector
            fluent_card(
                ctx,
                ui,
                ix,
                cy,
                content_w - 64.0,
                26.0,
                4.0,
                WinUiTheme::WELL_BG,
                WinUiTheme::STROKE_CTRL,
                false,
            );
            ui.text(&preview_name)
                .pos(ctx.ux(ix + 8.0), ctx.uy(cy + 13.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us((content_w - 80.0).max(40.0)))
                .size(ctx.tsz(9.8))
                .color(WinUiTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
            if fluent_button(
                &s_ctx,
                ui,
                ix + content_w - 58.0,
                cy,
                58.0,
                26.0,
                crate::stl!("path"),
                WinBtnStyle::Standard,
                has_replay,
                10.4,
                false,
            ) {
                pick_output_path = true;
            }
            cy += 34.0;

            // 6. Core Render & Mod Options Card (all 9 OfflineRenderConfig flags)
            let opt_h = 244.0;
            fluent_card(
                ctx,
                ui,
                ix,
                cy,
                content_w,
                opt_h,
                6.0,
                WinUiTheme::CARD_SOLID,
                WinUiTheme::STROKE_CARD,
                false,
            );
            let ox = ix + 6.0;
            let ow = content_w - 12.0;
            let mut oy = cy + 6.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("show-touch-points"), self.export_show_touches, true) {
                self.export_show_touches = !self.export_show_touches;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("skip-pause-screen"), self.export_skip_pause, true) {
                self.export_skip_pause = !self.export_skip_pause;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("disable-chart-effects"), self.export_no_shader, true) {
                self.export_no_shader = !self.export_no_shader;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("disable-ap-fc-indicator"), self.export_disable_ap_fc, true) {
                self.export_disable_ap_fc = !self.export_disable_ap_fc;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("flip-horizontal"), self.export_flip_x, true) {
                self.export_flip_x = !self.export_flip_x;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("fade-out"), self.export_fade_out, true) {
                self.export_fade_out = !self.export_fade_out;
                if self.export_fade_out {
                    self.export_fade_in = false;
                }
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("fade-in"), self.export_fade_in, true) {
                self.export_fade_in = !self.export_fade_in;
                if self.export_fade_in {
                    self.export_fade_out = false;
                }
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, "Nightcore", self.export_nightcore, true) {
                self.export_nightcore = !self.export_nightcore;
            }
            oy += 26.0;
            if fluent_toggle_switch(&s_ctx, ui, ox, oy, ow, 26.0, crate::stl!("rainbow"), self.export_rainbow, true) {
                self.export_rainbow = !self.export_rainbow;
            }
            cy += opt_h + 8.0;

            // 7. Granular HUD Elements Card (all 7 OfflineHudFlags: 32px header + 4 rows * 26px + 6px pad = 142px)
            let hud_card_h = 142.0;
            fluent_card(
                ctx,
                ui,
                ix,
                cy,
                content_w,
                hud_card_h,
                6.0,
                WinUiTheme::CARD_SOLID,
                WinUiTheme::STROKE_CARD,
                false,
            );
            let all_hud_on = self.export_hud.show_pause
                && self.export_hud.show_score
                && self.export_hud.show_combo
                && self.export_hud.show_acc
                && self.export_hud.show_name
                && self.export_hud.show_level
                && self.export_hud.show_progress_bar;
            if fluent_toggle_switch(&s_ctx, ui, ox, cy + 4.0, ow, 24.0, crate::stl!("hud-elements-master"), all_hud_on, true) {
                let next = !all_hud_on;
                self.export_hud = OfflineHudFlags {
                    show_pause: next,
                    show_score: next,
                    show_combo: next,
                    show_acc: next,
                    show_name: next,
                    show_level: next,
                    show_progress_bar: next,
                };
            }
            let chip_gap = 6.0;
            let chip_w = (ow - chip_gap) * 0.5;
            let chip_h = 22.0;
            let hud_items: [(&str, bool); 7] = [
                (crate::stl!("pause-btn"), self.export_hud.show_pause),
                (crate::stl!("score"), self.export_hud.show_score),
                (crate::stl!("combo"), self.export_hud.show_combo),
                (crate::stl!("accuracy"), self.export_hud.show_acc),
                (crate::stl!("title"), self.export_hud.show_name),
                (crate::stl!("level"), self.export_hud.show_level),
                (crate::stl!("progress"), self.export_hud.show_progress_bar),
            ];
            let mut toggled_hud: Option<usize> = None;
            for (idx, &(lbl, on)) in hud_items.iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let cx0 = ox + col as f32 * (chip_w + chip_gap);
                let cy0 = cy + 32.0 + row as f32 * (chip_h + 4.0);
                if fluent_button(
                    &s_ctx,
                    ui,
                    cx0,
                    cy0,
                    chip_w,
                    chip_h,
                    lbl,
                    if on {
                        WinBtnStyle::Toggled
                    } else {
                        WinBtnStyle::Subtle
                    },
                    true,
                    10.0,
                    false,
                ) {
                    toggled_hud = Some(idx);
                }
            }
            if let Some(idx) = toggled_hud {
                match idx {
                    0 => self.export_hud.show_pause = !self.export_hud.show_pause,
                    1 => self.export_hud.show_score = !self.export_hud.show_score,
                    2 => self.export_hud.show_combo = !self.export_hud.show_combo,
                    3 => self.export_hud.show_acc = !self.export_hud.show_acc,
                    4 => self.export_hud.show_name = !self.export_hud.show_name,
                    5 => self.export_hud.show_level = !self.export_hud.show_level,
                    6 => self.export_hud.show_progress_bar = !self.export_hud.show_progress_bar,
                    _ => {}
                }
            }
            cy += hud_card_h + 8.0;

            // Last export status banner (if any)
            if !prog.status.is_empty() && !prog.active {
                let has_err = prog.last_error.is_some();
                fluent_card(
                    ctx,
                    ui,
                    ix,
                    cy,
                    content_w,
                    32.0,
                    4.0,
                    if has_err {
                        Color::new(0.45, 0.12, 0.16, 0.45)
                    } else {
                        Color::new(0.10, 0.32, 0.22, 0.42)
                    },
                    if has_err {
                        WinUiTheme::ROSE
                    } else {
                        WinUiTheme::SUCCESS
                    },
                    false,
                );
                ui.text(&prog.status)
                    .pos(ctx.ux(ix + 10.0), ctx.uy(cy + 16.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(content_w - 20.0))
                    .size(ctx.tsz(10.0))
                    .color(if has_err {
                        WinUiTheme::CRITICAL
                    } else {
                        WinUiTheme::SUCCESS
                    })
                    .draw();
            }
        });

        crate::winui::fluent_scroll_fades(
            ctx,
            ui,
            dx + 2.0,
            view_y,
            dw - 4.0,
            view_h,
            self.export_scroll,
            max_scroll,
            24.0,
            WinUiTheme::LAYER_DEFAULT,
        );

        if max_scroll > 1.0 {
            fluent_scrollbar(
                ctx,
                ui,
                dx + dw - 6.0,
                view_y,
                view_h,
                self.export_scroll,
                max_scroll,
                view_h / content_h.max(1.0),
                in_view,
            );
        }

        if pick_output_path {
            #[cfg(not(any(
                target_os = "android",
                target_os = "ios",
                target_env = "ohos",
                target_arch = "wasm32"
            )))]
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("MP4 Video", &["mp4"])
                .set_file_name(&preview_name)
                .save_file()
            {
                self.export_output_override = Some(p);
            }
        }

        // Pinned bottom Start Export CTA
        let footer_y = body_y + body_h - footer_h;
        ui.fill_rect(
            ctx.rect(dx + 1.0, footer_y, dw - 2.0, 1.0),
            WinUiTheme::STROKE_DIVIDER,
        );
        if fluent_button(
            ctx,
            ui,
            ix,
            footer_y + 8.0,
            iw,
            34.0,
            if has_replay { crate::stl!("start-mp4-export") } else { crate::stl!("load-a-rephi-replay-first") },
            WinBtnStyle::Success,
            has_replay,
            11.8,
            false,
        ) {
            self.focus = FocusField::None;
            self.launch_offline_render();
        }
    }
}
