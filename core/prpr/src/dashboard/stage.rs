//! Dashboard main render loop, titlebar, and broadcast stage viewport.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::ext::RectExt;

impl PhiLiveDashboard {
    pub fn render(&mut self, painter: &mut TextPainter, comp_tex: Texture2D, fps: u32) {
        self.handle_dropped_files();
        self.sync_backdrop();
        #[cfg(target_env = "ohos")]
        if let Some((id, path)) = crate::scene::take_file() {
            if id == "_pld_chart" {
                if let Ok(zip_bytes) = std::fs::read(&path) {
                    send_or_execute_studio_command(StudioCommand::UploadTournamentChartZip { zip_bytes });
                }
                self.picking_chart.store(false, Ordering::SeqCst);
            } else if id == "_pld_pool" {
                if let Ok(zip_bytes) = std::fs::read(&path) {
                    send_or_execute_studio_command(StudioCommand::UploadPoolZips {
                        zips: vec![zip_bytes],
                    });
                }
                self.importing_pool.store(false, Ordering::SeqCst);
            }
        }
        if self.last_ip_refresh.elapsed().as_secs() >= 5 {
            self.last_ip_refresh = Instant::now();
            self.lan_ip = get_local_lan_ip();
            if host_tournament_mode() {
                self.valid_ips = get_valid_lan_ips();
            }
        }

        let (pw, ph) = unsafe { get_internal_gl() }.quad_context.screen_size();
        let win_w = pw.max(1.0);
        let win_h = ph.max(1.0);
        #[cfg(target_env = "ohos")]
        let dpi = miniquad::native::ohos::display_density().clamp(1.0, 4.0);
        #[cfg(not(target_env = "ohos"))]
        let dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);

        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (TITLEBAR_H * dpi).round() as i32,
            if cfg!(target_os = "macos") {
                0
            } else {
                ((CAPTION_TOTAL_W + 46.0) * dpi).round() as i32
            },
        );

        let lw = win_w / dpi;
        let lh = win_h / dpi;
        let (mx, my, clicked) = self.poll_pointer(dpi);
        self.poll_edit_modal_input();
        if self.show_bili_connect_confirm && is_key_pressed(KeyCode::Escape) {
            self.show_bili_connect_confirm = false;
        }
        let dialog_open = DIALOG.with(|d| d.borrow().is_some())
            || self.edit_modal.is_some()
            || self.show_bili_connect_confirm;

        set_default_camera();
        clear_background(crate::winui::WinUiTheme::MICA_BASE);

        let mut ui = Ui::new(painter, Some((0, 0, win_w.round() as i32, win_h.round() as i32)));
        set_camera(&ui.camera());

        let ctx = LayoutCtx {
            win_w,
            top: win_h / win_w,
            dpi,
            lw,
            mx,
            my,
            clicked: clicked && !dialog_open,
        };

        // 1. Ambient Frosted Chart Artwork Backdrop
        let full_r = ctx.rect(0.0, 0.0, lw, lh);
        if let Some(bg) = self.bg_tex {
            ui.fill_rect(full_r, (bg, full_r, ScaleType::CropCenter, WHITE));
            ui.fill_rect(full_r, Color::from_rgba(32, 32, 32, 232));
        } else {
            ui.fill_rect(full_r, crate::winui::WinUiTheme::MICA_BASE);
        }

        // 2. Custom Titlebar (always responds to caption buttons even if a dialog is open)
        let tb_ctx = LayoutCtx {
            clicked,
            ..ctx
        };
        self.draw_titlebar(&mut ui, &tb_ctx, fps);

        // 3. Responsive Split Workspace: Left Broadcast Stage + Right Director Dock
        let dock_w = if lw < 1020.0 {
            (lw * 0.36).clamp(256.0, 360.0).min((lw - 200.0).max(240.0))
        } else {
            (lw * 0.28).clamp(336.0, 388.0)
        };
        let pad = if lw < 900.0 { 8.0 } else { 14.0 };
        let body_y = TITLEBAR_H + 10.0;
        let body_h = (lh - body_y - pad).max(160.0);
        let dock_x = (lw - dock_w - pad).max(200.0);
        let stage_x = pad;
        let stage_w = (dock_x - stage_x - 10.0).max(180.0);

        self.draw_broadcast_stage(&mut ui, &ctx, comp_tex, stage_x, body_y, stage_w, body_h);
        self.draw_director_dock(&mut ui, &ctx, dock_x, body_y, dock_w, body_h);

        // Subtle outer 1px window glass rim
        let p1 = 1.0;
        let rim = Color::from_rgba(255, 255, 255, 22);
        ui.fill_rect(ctx.rect(0.0, 0.0, lw, p1), rim);
        ui.fill_rect(ctx.rect(0.0, lh - p1, lw, p1), rim);
        ui.fill_rect(ctx.rect(0.0, 0.0, p1, lh), rim);
        ui.fill_rect(ctx.rect(lw - p1, 0.0, p1, lh), rim);

        // 4. PLD-local Edit Modal (WinUI 3 Fluent ContentDialog, never rendered into Spout2 OBS canvas)
        if self.edit_modal.is_some() {
            use crate::winui::{
                fluent_button, fluent_card, fluent_textbox_frame, WinBtnStyle, WinUiTheme,
                WINUI_OVERLAY_RADIUS,
            };
            let m_ctx = LayoutCtx {
                clicked,
                ..ctx
            };
            let mut s_ctx = crate::studio_ui::StudioCtx::new();
            s_ctx.clicked = clicked;
            ui.fill_rect(
                m_ctx.rect(0.0, TITLEBAR_H, lw, (lh - TITLEBAR_H).max(1.0)),
                Color::new(0.0, 0.0, 0.0, 0.56),
            );
            let mw = 380.0f32.min(lw - 32.0);
            let mh = 160.0f32;
            let mx0 = (lw - mw) * 0.5;
            let my0 = TITLEBAR_H + ((lh - TITLEBAR_H) - mh) * 0.5;
            fluent_card(
                &s_ctx,
                &mut ui,
                mx0,
                my0,
                mw,
                mh,
                WINUI_OVERLAY_RADIUS,
                WinUiTheme::FLYOUT_BG,
                WinUiTheme::STROKE_SURFACE,
                true,
            );

            let (title_txt, cur_val, is_secret) = {
                let m = self.edit_modal.as_ref().unwrap();
                let secret = matches!(
                    m.target,
                    PldEditTarget::BiliCode | PldEditTarget::BiliAccessKeySecret
                );
                (m.title.clone(), m.value.clone(), secret)
            };
            ui.text(&title_txt)
                .pos(s_ctx.ux(mx0 + 20.0), s_ctx.uy(my0 + 26.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(s_ctx.us(mw - 40.0))
                .size(s_ctx.tsz(13.5))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);

            let ib_x = mx0 + 20.0;
            let ib_y = my0 + 50.0;
            let ib_w = mw - 40.0;
            let ib_h = 34.0;
            let ib_hov = s_ctx.hovered(ib_x, ib_y, ib_w, ib_h);
            fluent_textbox_frame(&s_ctx, &mut ui, ib_x, ib_y, ib_w, ib_h, true, ib_hov);
            let blink = ((get_time() * 2.2) as i64) % 2 == 0;
            let masked_val = if is_secret {
                "•".repeat(cur_val.chars().count())
            } else {
                cur_val
            };
            let disp = if blink { format!("{masked_val}|") } else { masked_val };
            ui.text(disp)
                .pos(s_ctx.ux(ib_x + 10.0), s_ctx.uy(ib_y + ib_h * 0.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(s_ctx.us(ib_w - 20.0))
                .size(s_ctx.tsz(12.5))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&crate::core::CODE_FONT);

            // Subtle WinUI ContentDialog footer divider
            ui.fill_rect(
                s_ctx.rect(mx0 + 1.0, my0 + mh - 56.0, mw - 2.0, 1.0),
                WinUiTheme::STROKE_DIVIDER,
            );
            let by = my0 + mh - 42.0;
            let bw = (ib_w - 16.0) / 3.0;
            if fluent_button(
                &s_ctx,
                &mut ui,
                ib_x,
                by,
                bw,
                30.0,
                crate::stl!("clear"),
                WinBtnStyle::Standard,
                true,
                12.0,
                false,
            ) {
                if let Some(m) = self.edit_modal.as_mut() {
                    m.value.clear();
                }
            }
            if fluent_button(
                &s_ctx,
                &mut ui,
                ib_x + bw + 8.0,
                by,
                bw,
                30.0,
                crate::stl!("cancel"),
                WinBtnStyle::Standard,
                true,
                12.0,
                false,
            ) {
                self.edit_modal = None;
            }
            if fluent_button(
                &s_ctx,
                &mut ui,
                ib_x + (bw + 8.0) * 2.0,
                by,
                bw,
                30.0,
                crate::stl!("save"),
                WinBtnStyle::Accent,
                true,
                12.0,
                false,
            ) {
                self.commit_edit_modal();
            }
        } else if self.show_bili_connect_confirm {
            use crate::winui::{
                fluent_button, fluent_card, WinBtnStyle, WinUiTheme, WINUI_OVERLAY_RADIUS,
            };
            let mut s_ctx = crate::studio_ui::StudioCtx::new();
            s_ctx.clicked = clicked;
            ui.fill_rect(
                s_ctx.rect(0.0, TITLEBAR_H, lw, (lh - TITLEBAR_H).max(1.0)),
                Color::new(0.0, 0.0, 0.0, 0.56),
            );
            let mw = 480.0f32.min(lw - 28.0);
            let mh = 286.0f32.min((lh - TITLEBAR_H - 24.0).max(220.0));
            let mx0 = (lw - mw) * 0.5;
            let my0 = TITLEBAR_H + ((lh - TITLEBAR_H) - mh) * 0.5;
            fluent_card(
                &s_ctx,
                &mut ui,
                mx0,
                my0,
                mw,
                mh,
                WINUI_OVERLAY_RADIUS,
                WinUiTheme::FLYOUT_BG,
                WinUiTheme::STROKE_SURFACE,
                true,
            );

            let tx = mx0 + 20.0;
            let tw = mw - 40.0;
            let mut cy = my0 + 26.0;
            ui.text(crate::stl!("connect-to-bilibili-live"))
                .pos(s_ctx.ux(tx), s_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(s_ctx.tsz(14.0))
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);
            cy += 24.0;

            ui.text(crate::stl!("data-notice"))
                .pos(s_ctx.ux(tx), s_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(s_ctx.tsz(11.8))
                .color(WinUiTheme::ACCENT_TEXT)
                .draw_using(&BOLD_FONT);
            cy += 17.0;

            for line in [
                crate::stl!("with-the-default-relay-your-auth-code-is-only-us"),
                crate::stl!("the-relay-only-keeps-public-room-id-nickname-and"),
                crate::stl!("danmaku-gifts-superchats-and-song-requests-conne"),
            ] {
                ui.text(line)
                    .pos(s_ctx.ux(tx), s_ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(s_ctx.us(tw))
                    .size(s_ctx.tsz(11.0))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw();
                cy += 16.5;
            }

            cy += 10.0;
            ui.text(crate::stl!("disclaimer"))
                .pos(s_ctx.ux(tx), s_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(s_ctx.tsz(11.8))
                .color(WinUiTheme::AMBER)
                .draw_using(&BOLD_FONT);
            cy += 17.0;

            for line in [
                crate::stl!("philive-is-an-independent-third-party-tool-unaff"),
                crate::stl!("users-assume-all-risks-from-network-disruptions"),
                crate::stl!("for-self-hosting-set-a-custom-relay-url-or-direc"),
            ] {
                ui.text(line)
                    .pos(s_ctx.ux(tx), s_ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(s_ctx.us(tw))
                    .size(s_ctx.tsz(11.0))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw();
                cy += 16.5;
            }

            ui.fill_rect(
                s_ctx.rect(mx0 + 1.0, my0 + mh - 56.0, mw - 2.0, 1.0),
                WinUiTheme::STROKE_DIVIDER,
            );
            let by = my0 + mh - 42.0;
            let bw = (tw - 10.0) * 0.5;
            if fluent_button(
                &s_ctx,
                &mut ui,
                tx,
                by,
                bw,
                30.0,
                crate::stl!("cancel"),
                WinBtnStyle::Standard,
                true,
                12.2,
                false,
            ) {
                self.show_bili_connect_confirm = false;
            }
            if fluent_button(
                &s_ctx,
                &mut ui,
                tx + bw + 10.0,
                by,
                bw,
                30.0,
                crate::stl!("agree-connect"),
                WinBtnStyle::Accent,
                true,
                12.2,
                false,
            ) {
                self.show_bili_connect_confirm = false;
                send_or_execute_studio_command(StudioCommand::BiliConnect);
            }
        }

        // 5. WinUI 3 Fluent InfoBar Toasts (stackable + dismiss button, NEVER leaked to OBS!)
        for (msg, kind) in crate::mirror::drain_director_toasts() {
            self.toasts.push((msg, kind, Instant::now()));
            if self.toasts.len() > 6 {
                self.toasts.remove(0);
            }
        }
        self.toasts
            .retain(|(_, _, created)| created.elapsed().as_secs_f32() < 3.6);
        if !self.toasts.is_empty() {
            use crate::winui::{fill_round, fluent_card, WinUiTheme, WINUI_CARD_RADIUS};
            let s_ctx = crate::studio_ui::StudioCtx::new();
            let max_w = (lw * 0.46).clamp(220.0, 460.0);
            let toast_h = 34.0;
            let gap = 8.0;
            let base_x = 16.0;
            let mut cur_y = lh - 16.0 - toast_h;
            let mut remove_idx: Option<usize> = None;
            let total = self.toasts.len();
            let start_i = total.saturating_sub(5);
            for rev_i in (start_i..total).rev() {
                let (ref msg, ref kind, created) = self.toasts[rev_i];
                let age = created.elapsed().as_secs_f32();
                let alpha = if age < 0.14 {
                    age / 0.14
                } else if age > 3.15 {
                    ((3.6 - age) / 0.45).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let badge_col = match kind {
                    ToastKind::Ok => WinUiTheme::SUCCESS,
                    ToastKind::Warn => WinUiTheme::AMBER,
                    ToastKind::Info => WinUiTheme::ACCENT,
                };
                let measured = ui.text(msg).size(s_ctx.tsz(11.8)).measure();
                let text_lw = (measured.w * s_ctx.win_w * 0.5) / s_ctx.dpi;
                let close_sz = 22.0;
                let w = (text_lw + 46.0 + close_sz + 8.0).clamp(160.0, max_w);
                let bg = Color::new(
                    WinUiTheme::FLYOUT_BG.r,
                    WinUiTheme::FLYOUT_BG.g,
                    WinUiTheme::FLYOUT_BG.b,
                    WinUiTheme::FLYOUT_BG.a * alpha,
                );
                let border = Color::new(
                    WinUiTheme::STROKE_SURFACE.r,
                    WinUiTheme::STROKE_SURFACE.g,
                    WinUiTheme::STROKE_SURFACE.b,
                    WinUiTheme::STROKE_SURFACE.a * alpha * 1.4,
                );
                fluent_card(
                    &s_ctx,
                    &mut ui,
                    base_x,
                    cur_y,
                    w,
                    toast_h,
                    WINUI_CARD_RADIUS,
                    bg,
                    border,
                    alpha > 0.5,
                );
                let cy = cur_y + toast_h * 0.5;
                let dot_x = base_x + 17.0;
                ui.fill_circle(
                    s_ctx.ux(dot_x),
                    s_ctx.uy(cy),
                    s_ctx.us(7.0),
                    Color::new(badge_col.r, badge_col.g, badge_col.b, alpha),
                );
                // Crisp vector icon inside the circular InfoBar badge (zero emoji/text glyphs)
                let icon_col = Color::new(0.08, 0.08, 0.09, alpha);
                match kind {
                    ToastKind::Ok => {
                        let mut pb = lyon::path::Path::builder();
                        pb.begin(lyon::math::point(s_ctx.ux(dot_x - 3.2), s_ctx.uy(cy + 0.2)));
                        pb.line_to(lyon::math::point(s_ctx.ux(dot_x - 0.8), s_ctx.uy(cy + 2.6)));
                        pb.line_to(lyon::math::point(s_ctx.ux(dot_x + 3.4), s_ctx.uy(cy - 2.4)));
                        pb.end(false);
                        ui.stroke_path(&pb.build(), s_ctx.us(1.6), icon_col);
                    }
                    ToastKind::Warn => {
                        ui.fill_rect(s_ctx.rect(dot_x - 0.8, cy - 3.6, 1.6, 4.4), icon_col);
                        ui.fill_circle(s_ctx.ux(dot_x), s_ctx.uy(cy + 2.6), s_ctx.us(0.95), icon_col);
                    }
                    ToastKind::Info => {
                        ui.fill_circle(s_ctx.ux(dot_x), s_ctx.uy(cy - 2.6), s_ctx.us(0.95), icon_col);
                        ui.fill_rect(s_ctx.rect(dot_x - 0.8, cy - 0.8, 1.6, 4.4), icon_col);
                    }
                }
                ui.text(msg)
                    .pos(s_ctx.ux(base_x + 31.0), s_ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(s_ctx.us((w - 42.0 - close_sz - 6.0).max(40.0)))
                    .size(s_ctx.tsz(11.8))
                    .color(Color::new(1.0, 1.0, 1.0, 0.94 * alpha))
                    .draw();

                // WinUI 3 InfoBar close (dismiss) vector button
                let cx_btn = base_x + w - close_sz - 6.0;
                let cy_btn = cy - close_sz * 0.5;
                let hov_close = s_ctx.hovered(cx_btn, cy_btn, close_sz, close_sz);
                if hov_close {
                    fill_round(
                        &s_ctx,
                        &mut ui,
                        cx_btn,
                        cy_btn,
                        close_sz,
                        close_sz,
                        4.0,
                        Color::new(1.0, 1.0, 1.0, 0.10 * alpha),
                    );
                }
                let ccx = cx_btn + close_sz * 0.5;
                let ccy = cy;
                let cr = 3.6;
                let x_col = Color::new(1.0, 1.0, 1.0, (if hov_close { 0.95 } else { 0.62 }) * alpha);
                let mut xpb = lyon::path::Path::builder();
                xpb.begin(lyon::math::point(s_ctx.ux(ccx - cr), s_ctx.uy(ccy - cr)));
                xpb.line_to(lyon::math::point(s_ctx.ux(ccx + cr), s_ctx.uy(ccy + cr)));
                xpb.end(false);
                xpb.begin(lyon::math::point(s_ctx.ux(ccx + cr), s_ctx.uy(ccy - cr)));
                xpb.line_to(lyon::math::point(s_ctx.ux(ccx - cr), s_ctx.uy(ccy + cr)));
                xpb.end(false);
                ui.stroke_path(&xpb.build(), s_ctx.us(1.3), x_col);
                if hov_close && clicked {
                    remove_idx = Some(rev_i);
                }

                cur_y -= toast_h + gap;
            }
            if let Some(idx) = remove_idx {
                if idx < self.toasts.len() {
                    self.toasts.remove(idx);
                }
            }
        }
        DIALOG.with(|it| {
            if let Some(dialog) = it.borrow_mut().as_mut() {
                dialog.render(&mut ui, get_time() as f32);
            }
        });

        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
    }

    pub(super) fn draw_titlebar(&mut self, ui: &mut Ui, ctx: &LayoutCtx, fps: u32) {
        ui.fill_rect(
            ctx.rect(0.0, 0.0, ctx.lw, TITLEBAR_H),
            crate::winui::WinUiTheme::MICA_BASE,
        );
        ui.fill_rect(
            ctx.rect(0.0, TITLEBAR_H - 1.0, ctx.lw, 1.0),
            crate::winui::WinUiTheme::STROKE_DIVIDER,
        );

        let cy = (TITLEBAR_H - 1.0) * 0.5;
        #[cfg(target_os = "macos")]
        let mut x = 76.0;
        #[cfg(not(target_os = "macos"))]
        let mut x = 14.0;

        let icon_phys = (18.0 * ctx.dpi).round();
        let chosen_icon = if icon_phys <= 28.0 {
            self.icon_micro_tex.or(self.icon_medium_tex).or(self.icon_tex)
        } else if icon_phys <= 68.0 {
            self.icon_medium_tex.or(self.icon_tex)
        } else {
            self.icon_tex
        };
        if let Some(icon) = chosen_icon {
            let ir = ctx.rect(x, cy - 9.0, 18.0, 18.0);
            ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
            x += 26.0;
        }

        let app_title = match studio_node_role() {
            StudioNodeRole::Monolithic => "PhiLive Hub",
            _ => "PhiLive Dashboard",
        };

        let tr = ui
            .text(app_title)
            .pos(ctx.ux(x), ctx.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(ctx.tsz(13.0))
            .color(crate::winui::WinUiTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        x = ctx.inv_ux(tr.right()) + 12.0;

        // Unified WinUI 3 TitleBar inline telemetry (clickable PLS link in decoupled PLD mode)
        #[cfg(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))))]
        let max_pill_right = ctx.lw - CAPTION_TOTAL_W - 56.0;
        #[cfg(not(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos")))))]
        let max_pill_right = ctx.lw - 14.0;
        if x + 120.0 < max_pill_right {
            let is_remote = is_remote_studio_subscriber();
            let pls_ep = connected_pls_endpoint();
            let (plr_cnt, _pld_cnt) = remote_studio_counts();
            let ready = if is_remote { pls_ep.is_some() } else { is_spout_ready() };
            let spout_fps = get_spout_fps();
            let status_txt = if is_remote {
                let pls_lbl = match pls_ep.as_deref() {
                    Some(ep) => format!("PLS {ep} · PLR×{plr_cnt}"),
                    None => crate::stl!("pls-offline").to_string(),
                };
                format!("{pls_lbl} · {fps} FPS")
            } else {
                format!("{} · {} FPS (UI {} FPS)", get_status_label(), spout_fps, fps)
            };
            let measured = ui
                .text(&status_txt)
                .size(ctx.tsz(11.8))
                .measure();
            let txt_lw = (measured.w * ctx.win_w * 0.5) / ctx.dpi;
            let pill_w = (txt_lw + 22.0).min(max_pill_right - x);
            let hov_pill = is_remote && ctx.hovered(x, cy - 11.0, pill_w, 22.0);
            if hov_pill {
                ui.fill_path(
                    &ctx.rect(x, cy - 11.0, pill_w, 22.0).rounded(ctx.us(4.0)),
                    crate::winui::WinUiTheme::SUBTLE_HOVER,
                );
            }
            let dot_col = if ready {
                crate::winui::WinUiTheme::SUCCESS
            } else {
                crate::winui::WinUiTheme::AMBER
            };
            ui.fill_circle(ctx.ux(x + 7.0), ctx.uy(cy), ctx.us(3.0), dot_col);
            ui.text(status_txt)
                .pos(ctx.ux(x + 15.0), ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us((pill_w - 18.0).max(20.0)))
                .size(ctx.tsz(11.8))
                .color(crate::winui::WinUiTheme::TEXT_SECONDARY)
                .draw();
            if hov_pill && ctx.clicked {
                self.edit_modal = Some(PldEditModal {
                    title: crate::stl!("pls-address").to_string(),
                    value: get_studio_target_server().unwrap_or_default(),
                    max_chars: 64,
                    target: PldEditTarget::PlsAddress,
                });
            }
        }

        #[cfg(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))))]
        {
            let h = TITLEBAR_H - 1.0;
            let bx_min = ctx.lw - CAPTION_TOTAL_W;
            let bx_max = bx_min + CAPTION_BTN_W;
            let bx_cls = bx_max + CAPTION_BTN_W;

            // Compact Subtle EN / 中 locale switcher matching PLP & PLR
            let lang_w = 34.0;
            let lang_x = bx_min - lang_w - 6.0;
            if lang_x > 160.0 {
                let lang_lbl = if crate::is_zh_locale() { "EN" } else { "中" };
                let hov_lang = ctx.hovered(lang_x, cy - 10.0, lang_w, 20.0);
                if hov_lang {
                    ui.fill_path(
                        &ctx.rect(lang_x, cy - 10.0, lang_w, 20.0).rounded(ctx.us(4.0)),
                        crate::winui::WinUiTheme::SUBTLE_HOVER,
                    );
                }
                ui.text(lang_lbl)
                    .pos(ctx.ux(lang_x + lang_w * 0.5), ctx.uy(cy))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.2))
                    .color(if hov_lang {
                        crate::winui::WinUiTheme::TEXT_PRIMARY
                    } else {
                        crate::winui::WinUiTheme::TEXT_SECONDARY
                    })
                    .draw_using(&BOLD_FONT);
                if hov_lang && ctx.clicked {
                    crate::toggle_ui_locale();
                }
            }

            let hov_min = ctx.hovered(bx_min, 0.0, CAPTION_BTN_W, TITLEBAR_H);
            let hov_max = ctx.hovered(bx_max, 0.0, CAPTION_BTN_W, TITLEBAR_H);
            let hov_cls = ctx.hovered(bx_cls, 0.0, CAPTION_BTN_W, TITLEBAR_H);

            if hov_min {
                ui.fill_rect(
                    ctx.rect(bx_min, 0.0, CAPTION_BTN_W, h),
                    crate::winui::WinUiTheme::SUBTLE_HOVER,
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::minimize();
                }
            }
            if hov_max {
                ui.fill_rect(
                    ctx.rect(bx_max, 0.0, CAPTION_BTN_W, h),
                    crate::winui::WinUiTheme::SUBTLE_HOVER,
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::toggle_maximize();
                }
            }
            if hov_cls {
                let cls_bg = Color::from_rgba(196, 43, 28, 255);
                ui.fill_rect(ctx.rect(bx_cls, 0.0, CAPTION_BTN_W, h), cls_bg);
                if ctx.clicked {
                    miniquad::native::custom_chrome::close();
                }
            }

            let ico_col = Color::new(1.0, 1.0, 1.0, 0.92);
            ui.fill_rect(
                ctx.rect(bx_min + CAPTION_BTN_W * 0.5 - 5.0, cy - 0.5, 10.0, 1.0),
                ico_col,
            );

            let is_max = miniquad::native::custom_chrome::is_maximized();
            let mcx = bx_max + CAPTION_BTN_W * 0.5;
            if is_max {
                ctx.stroke_box(ui, mcx - 3.0, cy - 5.0, 8.0, 8.0, 1.0, Color::new(1.0, 1.0, 1.0, 0.72));
                ui.fill_rect(
                    ctx.rect(mcx - 5.0, cy - 3.0, 8.0, 8.0),
                    if hov_max {
                        crate::winui::WinUiTheme::LAYER_DEFAULT
                    } else {
                        crate::winui::WinUiTheme::MICA_BASE
                    },
                );
                ctx.stroke_box(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, 1.0, ico_col);
            } else {
                ctx.stroke_box(ui, mcx - 5.0, cy - 5.0, 10.0, 10.0, 1.0, ico_col);
            }

            let ccx = bx_cls + CAPTION_BTN_W * 0.5;
            let cls_col = if hov_cls { WHITE } else { ico_col };
            ctx.draw_diag_cross(ui, ccx, cy, 4.5, 1.15, cls_col);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_broadcast_stage(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        comp_tex: Texture2D,
        sx: f32,
        sy: f32,
        sw: f32,
        sh: f32,
    ) {
        ctx.draw_card(
            ui,
            sx,
            sy,
            sw,
            sh,
            Color::from_rgba(6, 9, 16, 162),
            Color::from_rgba(255, 255, 255, 22),
        );

        // Stage Top Bar
        let bar_h = 36.0;
        ui.fill_rect(
            ctx.rect(sx, sy + bar_h, sw, 1.0),
            StudioTheme::BORDER_SUBTLE,
        );
        let hcy = sy + bar_h * 0.5;
        ui.fill_rect(
            ctx.rect(sx + 13.0, hcy - 7.0, 3.0, 14.0),
            StudioTheme::ACCENT,
        );
        let tr = ui
            .text(crate::stl!("live-monitor"))
            .pos(ctx.ux(sx + 24.0), ctx.uy(hcy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(ctx.tsz(13.4))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        let layout = crate::spout_out::get_broadcast_layout();
        let sub_x = ctx.inv_ux(tr.right()) + 10.0;
        let show_copy_src = !is_remote_studio_subscriber();
        let btn_copy_w = if show_copy_src { 78.0 } else { 0.0 };
        let btn_guide_w = 76.0;
        let btn_lock_w = 76.0;
        let arr_btn_w = 26.0;
        let arr_gap = 3.0;
        let arr_group_w = arr_btn_w * 4.0 + arr_gap * 3.0;
        let btn_reset_w = if layout.is_default() || self.layout_locked { 0.0 } else { 66.0 };
        let btn_h = 24.0;
        let by = hcy - btn_h * 0.5;
        let copy_x = sx + sw - 12.0 - btn_copy_w;
        let guide_x = if show_copy_src {
            copy_x - 6.0 - btn_guide_w
        } else {
            sx + sw - 12.0 - btn_guide_w
        };
        let lock_x = guide_x - 6.0 - btn_lock_w;
        let arr_x = lock_x - 8.0 - arr_group_w;
        let reset_x = if btn_reset_w > 0.0 {
            arr_x - 8.0 - btn_reset_w
        } else {
            arr_x
        };

        // Clickable total canvas size pill (allows manually editing WxH unless layout is locked)
        let size_lbl = format!("{}×{}", layout.comp_w, layout.comp_h);
        if sub_x + 96.0 < reset_x - 8.0 {
            if ctx.draw_button(ui, sub_x, by, 94.0, btn_h, &size_lbl, false, false, 11.0)
                && !self.layout_locked
            {
                self.edit_modal = Some(PldEditModal {
                    title: crate::stl!("broadcast-size-e-g-3072x2160").to_string(),
                    value: format!("{}x{}", layout.comp_w, layout.comp_h),
                    max_chars: 16,
                    target: PldEditTarget::BroadcastSize,
                });
            }
        }

        if btn_reset_w > 0.0
            && ctx.draw_button(ui, reset_x, by, btn_reset_w, btn_h, crate::stl!("reset-layout"), false, false, 11.0)
        {
            crate::spout_out::mark_local_layout_editing(800);
            crate::spout_out::reset_broadcast_layout();
            send_or_execute_studio_command(StudioCommand::ResetBroadcastLayout);
        }

        // 4 Mini-Icon Broadcast Arrangement Switchers (Track Top/Bottom × Meta Left/Right)
        {
            use crate::ext::RectExt;
            use crate::spout_out::BroadcastArrangement;
            use crate::winui::WinUiTheme;
            for (idx, arr) in BroadcastArrangement::ALL.iter().copied().enumerate() {
                let bx = arr_x + idx as f32 * (arr_btn_w + arr_gap);
                let active = layout.arrangement == arr;
                let hov = ctx.hovered(bx, by, arr_btn_w, btn_h);
                let bg = if active {
                    WinUiTheme::ACCENT_SOFT
                } else if hov {
                    WinUiTheme::CTRL_HOVER
                } else {
                    WinUiTheme::CTRL_REST
                };
                let border = if active {
                    WinUiTheme::ACCENT_STROKE
                } else {
                    WinUiTheme::STROKE_CTRL
                };
                let path = ctx.rect(bx, by, arr_btn_w, btn_h).rounded(ctx.us(4.0));
                ui.fill_path(&path, bg);
                let spath = ctx
                    .rect(bx + 0.5, by + 0.5, arr_btn_w - 1.0, btn_h - 1.0)
                    .rounded(ctx.us(3.5));
                ui.stroke_path(&spath, ctx.us(1.0), border);

                // Vector mini-diagram (16×12px) showing Track bar + Meta strip + Game card
                let ix = bx + (arr_btn_w - 16.0) * 0.5;
                let iy = by + (btn_h - 12.0) * 0.5;
                let track_h = 2.6;
                let body_h = 12.0 - track_h - 1.4;
                let (ty, body_y) = if arr.track_bottom() {
                    (iy + body_h + 1.4, iy)
                } else {
                    (iy, iy + track_h + 1.4)
                };
                let meta_w = 4.0;
                let game_w = 16.0 - meta_w - 1.4;
                let (mx, gx) = if arr.meta_right() {
                    (ix + game_w + 1.4, ix)
                } else {
                    (ix, ix + meta_w + 1.4)
                };
                let c_track = if active {
                    WinUiTheme::ACCENT
                } else {
                    Color::new(1.0, 1.0, 1.0, 0.72)
                };
                let c_meta = if active {
                    Color::new(0.60, 0.90, 1.0, 0.55)
                } else {
                    Color::new(1.0, 1.0, 1.0, 0.34)
                };
                let c_game = if active {
                    Color::new(0.82, 0.95, 1.0, 0.92)
                } else {
                    Color::new(1.0, 1.0, 1.0, 0.62)
                };
                ui.fill_rect(ctx.rect(ix, ty, 16.0, track_h), c_track);
                ui.fill_rect(ctx.rect(mx, body_y, meta_w, body_h), c_meta);
                let gpath = ctx.rect(gx, body_y, game_w, body_h).rounded(ctx.us(1.4));
                ui.fill_path(&gpath, c_game);

                if hov && ctx.clicked && !self.layout_locked {
                    crate::spout_out::mark_local_layout_editing(800);
                    crate::spout_out::set_broadcast_arrangement(arr);
                    let lay = crate::spout_out::get_broadcast_layout();
                    send_or_execute_studio_command(StudioCommand::SetBroadcastLayout {
                        comp_w: lay.comp_w,
                        comp_h: lay.comp_h,
                        plm_ratio: lay.plm_ratio,
                        plt_ratio: lay.plt_ratio,
                        arrangement: lay.arrangement.as_u8(),
                    });
                }
            }
        }
        if ctx.draw_button(ui, lock_x, by, btn_lock_w, btn_h, crate::stl!("lock-layout"), self.layout_locked, false, 11.5) {
            self.layout_locked = !self.layout_locked;
            if self.layout_locked {
                self.drag_stage_seam = 0;
            }
        }
        if ctx.draw_button(ui, guide_x, by, btn_guide_w, btn_h, crate::stl!("layout-guides"), self.show_guides, false, 11.5) {
            self.show_guides = !self.show_guides;
        }
        if show_copy_src
            && ctx.draw_button(ui, copy_x, by, btn_copy_w, btn_h, crate::stl!("copy-source"), false, false, 11.5)
        {
            copy_text_to_clipboard("PhiLive");
            push_director_toast(crate::stl!("copied-spout2-source-philive"), ToastKind::Ok);
        }

        // Aspect-locked live broadcast monitor viewport matching custom BroadcastLayout
        let inner_pad = 14.0;
        let area_x = sx + inner_pad;
        let area_y = sy + bar_h + inner_pad;
        let area_w = (sw - inner_pad * 2.0).max(64.0);
        let area_h = (sh - bar_h - inner_pad * 2.0).max(45.0);

        let target_aspect = layout.comp_w as f32 / layout.comp_h.max(1) as f32;
        let (vw, vh) = if area_w / area_h > target_aspect {
            let h = area_h;
            (h * target_aspect, h)
        } else {
            let w = area_w;
            (w, w / target_aspect)
        };
        let vx = area_x + (area_w - vw) * 0.5;
        let vy = area_y + (area_h - vh) * 0.5;

        // Subtle dark outer shadow frame + live composite texture
        ui.fill_rect(
            ctx.rect(vx - 2.0, vy - 2.0, vw + 4.0, vh + 4.0),
            Color::from_rgba(0, 0, 0, 140),
        );
        let vr = ctx.rect(vx, vy, vw, vh);
        ui.fill_rect(vr, (comp_tex, vr, ScaleType::Fit, WHITE));
        ctx.stroke_box(ui, vx, vy, vw, vh, 1.0, Color::from_rgba(255, 255, 255, 42));

        let (plt_r, plm_r, plg_r) = layout.rects_in(vw, vh);
        let track_bottom = layout.arrangement.track_bottom();
        let meta_right = layout.arrangement.meta_right();
        let seam_y = if track_bottom { vy + plt_r.y } else { vy + plt_r.bottom() };
        let seam_x = if meta_right { vx + plm_r.x } else { vx + plm_r.right() };
        let body_y0 = vy + plm_r.y;
        let body_y1 = vy + plm_r.bottom();

        // Interactive edge dragging to resize PLT height (seam_y) and PLM/PLG width (seam_x)
        let pointer_down = is_mouse_button_down(MouseButton::Left)
            || !touches().iter().all(|t| matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled));
        if !pointer_down || self.layout_locked {
            if self.drag_stage_seam != 0 {
                crate::spout_out::mark_local_layout_editing(800);
                let lay = crate::spout_out::get_broadcast_layout();
                send_or_execute_studio_command(StudioCommand::SetBroadcastLayout {
                    comp_w: lay.comp_w,
                    comp_h: lay.comp_h,
                    plm_ratio: lay.plm_ratio,
                    plt_ratio: lay.plt_ratio,
                    arrangement: lay.arrangement.as_u8(),
                });
            }
            self.drag_stage_seam = 0;
        }
        let hov_seam_y = !self.layout_locked && ctx.mx >= vx && ctx.mx <= vx + vw && (ctx.my - seam_y).abs() <= 7.0;
        let hov_seam_x = !self.layout_locked && ctx.my >= body_y0 && ctx.my <= body_y1 && (ctx.mx - seam_x).abs() <= 7.0;
        if ctx.clicked && !self.layout_locked {
            if hov_seam_y {
                self.drag_stage_seam = 2;
            } else if hov_seam_x {
                self.drag_stage_seam = 1;
            }
        }
        if self.drag_stage_seam == 2 {
            crate::spout_out::mark_local_layout_editing(600);
            let raw = if track_bottom {
                (vy + vh - ctx.my) / vh.max(1.0)
            } else {
                (ctx.my - vy) / vh.max(1.0)
            };
            crate::spout_out::set_broadcast_ratios(layout.plm_ratio, raw.clamp(0.10, 0.35));
        } else if self.drag_stage_seam == 1 {
            crate::spout_out::mark_local_layout_editing(600);
            let raw = if meta_right {
                (vx + vw - ctx.mx) / vw.max(1.0)
            } else {
                (ctx.mx - vx) / vw.max(1.0)
            };
            crate::spout_out::set_broadcast_ratios(raw.clamp(0.14, 0.45), layout.plt_ratio);
        }

        // Visual drag-handle highlight on hover or active drag
        if hov_seam_y || self.drag_stage_seam == 2 {
            ui.fill_rect(
                ctx.rect(vx + 6.0, seam_y - 1.5, (vw - 12.0).max(8.0), 3.0),
                crate::winui::WinUiTheme::ACCENT,
            );
        }
        if hov_seam_x || self.drag_stage_seam == 1 {
            ui.fill_rect(
                ctx.rect(seam_x - 1.5, body_y0 + 4.0, 3.0, (body_y1 - body_y0 - 8.0).max(8.0)),
                crate::winui::WinUiTheme::ACCENT,
            );
        }

        if self.show_guides {
            let g_col = Color::from_rgba(78, 214, 255, 185);
            ui.fill_rect(ctx.rect(vx, seam_y, vw, 1.0), g_col);
            ui.fill_rect(ctx.rect(seam_x, body_y0, 1.0, (body_y1 - body_y0).max(1.0)), g_col);

            let (c_plt, c_plm, c_plg) = layout.rects_in(layout.comp_w as f32, layout.comp_h as f32);
            let draw_tag = |ui: &mut Ui, tx: f32, ty: f32, txt: &str| {
                let m = ui.text(txt).size(ctx.tsz(11.0)).measure_using(&PGR_FONT);
                let tw = (m.w * ctx.win_w * 0.5) / ctx.dpi + 14.0;
                ui.fill_rect(ctx.rect(tx, ty, tw, 20.0), Color::from_rgba(6, 10, 18, 210));
                ctx.stroke_box(ui, tx, ty, tw, 20.0, 1.0, g_col);
                ui.text(txt)
                    .pos(ctx.ux(tx + 7.0), ctx.uy(ty + 10.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.0))
                    .color(Color::from_rgba(148, 228, 255, 250))
                    .draw_using(&PGR_FONT);
            };
            draw_tag(ui, vx + plt_r.x + 8.0, vy + plt_r.y + 8.0, &format!("PLT · {}×{}", c_plt.w.round() as u32, c_plt.h.round() as u32));
            draw_tag(ui, vx + plm_r.x + 8.0, vy + plm_r.y + 8.0, &format!("PLM · {}×{}", c_plm.w.round() as u32, c_plm.h.round() as u32));
            draw_tag(ui, vx + plg_r.x + 8.0, vy + plg_r.y + 8.0, &format!("PLG · {}×{}", c_plg.w.round() as u32, c_plg.h.round() as u32));
        }

        // Interactive click-through on PLM player rows and PLG settlement standings in Tournament Mode!
        let plm_x0 = vx + plm_r.x;
        let plm_x1 = vx + plm_r.right();
        let plg_x0 = vx + plg_r.x;
        let plg_x1 = vx + plg_r.right();
        if ctx.clicked
            && self.drag_stage_seam == 0
            && !hov_seam_x
            && !hov_seam_y
            && host_tournament_mode()
            && ctx.mx >= vx
            && ctx.mx <= vx + vw
            && ctx.my >= body_y0
            && ctx.my <= body_y1
        {
            if ctx.mx >= plm_x0 && ctx.mx <= plm_x1 {
                let rel_y = ((ctx.my - body_y0) / (body_y1 - body_y0).max(1.0)).clamp(0.0, 1.0);
                let plm_y = (rel_y * 1760.0).round() as i32;
                if let Some((slot, peer_ip)) = crate::meta_window::hit_test_tournament_y(plm_y) {
                    let letter = (b'A' + (slot % 26)) as char;
                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(slot));
                    push_director_toast(
                        format!("监看切屏: 当前主画面展示 {letter} ({peer_ip})"),
                        ToastKind::Info,
                    );
                }
            } else if ctx.mx >= plg_x0 && ctx.mx <= plg_x1 && is_in_game_scene() {
                let (vmode, vslots) = resolve_tournament_view_slots();
                if vslots.len() >= 2 && !matches!(vmode, TournamentViewMode::Single) {
                    let rx = ((ctx.mx - plg_x0) / (plg_x1 - plg_x0).max(1.0)).clamp(0.0, 1.0);
                    let ry = ((ctx.my - body_y0) / (body_y1 - body_y0).max(1.0)).clamp(0.0, 1.0);
                    let picked_slot = match vmode {
                        TournamentViewMode::Dual => Some(if rx < 0.5 { vslots[0] } else { vslots[1] }),
                        TournamentViewMode::Quad => {
                            let qi = (if ry >= 0.5 { 2 } else { 0 }) + (if rx >= 0.5 { 1 } else { 0 });
                            vslots.get(qi).copied()
                        }
                        TournamentViewMode::Single => None,
                    };
                    if let Some(slot) = picked_slot {
                        let letter = (b'A' + (slot % 26)) as char;
                        send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(slot));
                        push_director_toast(format!("主焦点切换至席位 {letter}"), ToastKind::Info);
                    }
                }
            } else if ctx.mx >= plg_x0 && ctx.mx <= plg_x1 && crate::mirror::is_tournament_in_settlement() {
                let pl_x = ((ctx.mx - plg_x0) / (plg_x1 - plg_x0).max(1.0)) * 2.0 - 1.0;
                let top = PLG_H as f32 / PLG_W as f32;
                let pl_y = (((ctx.my - body_y0) / (body_y1 - body_y0).max(1.0)) * 2.0 - 1.0) * top;
                if (0.298..=0.892).contains(&pl_x) {
                    if let Some(snap) =
                        crate::mirror::compute_tournament_settlement(get_active_hub_slot())
                    {
                        let vis_n = snap.standings.len().min(8);
                        if vis_n > 0 {
                            let list_top = -0.56f32 + 0.128f32;
                            let avail_h = (0.62f32 - 0.03f32 - list_top).max(0.2f32);
                            let row_gap = 0.016;
                            let row_h = ((avail_h - row_gap * (vis_n.saturating_sub(1) as f32))
                                / vis_n as f32)
                                .clamp(0.105, 0.148);
                            for (i, p) in snap.standings.iter().take(8).enumerate() {
                                let ry = list_top + i as f32 * (row_h + row_gap);
                                if pl_y >= ry && pl_y <= ry + row_h {
                                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(p.slot));
                                    push_director_toast(
                                        format!(
                                            "结算切屏: 当前展示席位 {} ({})",
                                            p.seat, p.peer_ip
                                        ),
                                        ToastKind::Info,
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

}
