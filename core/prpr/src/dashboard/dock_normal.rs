//! Director dock dispatcher and normal-mode tabs (Controls, Queue, BiliOpen, OfflineRender).

#[allow(unused_imports)]
use super::*;

impl PhiLiveDashboard {
    pub(super) fn draw_director_dock(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) {
        ctx.draw_card(
            ui,
            dx,
            dy,
            dw,
            dh,
            Color::from_rgba(7, 10, 18, 174),
            Color::from_rgba(255, 255, 255, 24),
        );

        let ix = dx + 14.0;
        let iw = dw - 28.0;
        let mut y = dy + 14.0;

        // ===== SECTION 1: Output (PLH) / Local Monitor (standalone PLD) =====
        let half_w = (iw - 8.0) * 0.5;
        if studio_node_role() == StudioNodeRole::Dashboard {
            ctx.draw_section_label(ui, ix, y + 8.0, "本地监听", "");
            y += 24.0;
            let mon_on = pld_monitor_audio_enabled();
            let mon_lbl = if mon_on { crate::stl!("local-monitor-on") } else { crate::stl!("local-monitor-muted") };
            if ctx.draw_button(ui, ix, y, iw, 28.0, mon_lbl, mon_on, false, 11.5) {
                let next = toggle_pld_monitor_audio();
                push_director_toast(
                    if next { crate::stl!("pld-local-monitoring-enabled") } else { crate::stl!("pld-local-monitoring-muted") },
                    ToastKind::Info,
                );
            }
        } else {
            ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("broadcast-output"), "");
            y += 24.0;
            let out_src_lbl = if cfg!(target_os = "macos") {
                "Syphon: PhiLive"
            } else if cfg!(target_os = "windows") {
                "Spout2: PhiLive"
            } else {
                "PLR: PhiLive"
            };
            if ctx.draw_button(ui, ix, y, iw, 28.0, out_src_lbl, false, false, 11.5) {
                copy_text_to_clipboard("PhiLive");
                push_director_toast(crate::stl!("copied-source-philive"), ToastKind::Ok);
            }
        }
        y += 35.0;

        ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
        y += 10.0;

        // ===== SECTION 2: Operation Mode (Normal vs Tournament) =====
        ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("mode"), "");
        y += 24.0;

        let is_tm = host_tournament_mode();
        if ctx.draw_button(ui, ix, y, half_w, 29.0, crate::stl!("normal"), !is_tm, false, 12.5) && is_tm {
            send_or_execute_studio_command(StudioCommand::SetTournamentMode(false));
        }
        if ctx.draw_button(ui, ix + half_w + 8.0, y, half_w, 29.0, crate::stl!("tournament"), is_tm, false, 12.5)
            && !is_tm
        {
            self.valid_ips = get_valid_lan_ips();
            send_or_execute_studio_command(StudioCommand::SetTournamentMode(true));
        }
        y += 37.0;

        ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
        y += 10.0;

        if is_tm {
            self.draw_tournament_dock(ui, ctx, dx, dy, dw, dh, ix, iw, half_w, y);
        } else {
            self.draw_normal_dock(ui, ctx, dx, dy, dw, dh, ix, iw, half_w, y);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_normal_dock(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        ix: f32,
        iw: f32,
        half_w: f32,
        mut y: f32,
    ) {
        // ==================== NORMAL BROADCAST MODE (TABBED DOCK) ====================
        let queue_items = crate::meta_window::list_queue_items();
        let q_tab_lbl = if queue_items.is_empty() {
            crate::stl!("queue").to_string()
        } else {
            crate::stl!("fmt-queue-tab", "count" => queue_items.len())
        };
        let bili_snap = crate::bili_open::status_snapshot();
        let bili_tab_lbl = match bili_snap.state {
            crate::bili_open::BiliConnState::Connected => crate::stl!("bili-on"),
            crate::bili_open::BiliConnState::Connecting => "B站...",
            crate::bili_open::BiliConnState::Error => "B站!",
            crate::bili_open::BiliConnState::Disconnected => crate::stl!("bilibili"),
        };
        let tri_w = (iw - 10.0) / 3.0;
        if ctx.draw_button(
            ui,
            ix,
            y,
            tri_w,
            28.0,
            crate::stl!("director"),
            self.normal_tab == NormalDockTab::Control,
            false,
            11.5,
        ) {
            self.normal_tab = NormalDockTab::Control;
            self.queue_focus = QueueInputFocus::None;
        }
        if ctx.draw_button(
            ui,
            ix + (tri_w + 5.0),
            y,
            tri_w,
            28.0,
            &q_tab_lbl,
            self.normal_tab == NormalDockTab::Queue,
            false,
            11.5,
        ) {
            self.normal_tab = NormalDockTab::Queue;
        }
        if ctx.draw_button(
            ui,
            ix + (tri_w + 5.0) * 2.0,
            y,
            tri_w,
            28.0,
            bili_tab_lbl,
            self.normal_tab == NormalDockTab::BiliOpen,
            false,
            11.5,
        ) {
            self.normal_tab = NormalDockTab::BiliOpen;
            self.queue_focus = QueueInputFocus::None;
        }
        y += 38.0;

        if self.normal_tab == NormalDockTab::BiliOpen {
            self.queue_focus = QueueInputFocus::None;
            while get_char_pressed().is_some() {}

            ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("bilibili-open-platform-live"), "PLM");
            y += 25.0;

            // Status Card
            let (dot_col, st_lbl, st_col) = match bili_snap.state {
                crate::bili_open::BiliConnState::Connected => (
                    Color::from_rgba(84, 238, 156, 248),
                    crate::stl!("connected-to-live-push"),
                    Color::from_rgba(122, 244, 174, 248),
                ),
                crate::bili_open::BiliConnState::Connecting => (
                    Color::from_rgba(255, 210, 96, 245),
                    crate::stl!("authenticating-connecting"),
                    Color::from_rgba(255, 218, 120, 245),
                ),
                crate::bili_open::BiliConnState::Error => (
                    Color::from_rgba(255, 112, 124, 248),
                    crate::stl!("connection-error"),
                    Color::from_rgba(255, 138, 148, 248),
                ),
                crate::bili_open::BiliConnState::Disconnected => (
                    Color::from_rgba(148, 163, 184, 210),
                    crate::stl!("disconnected"),
                    Color::from_rgba(186, 200, 220, 230),
                ),
            };
            ctx.draw_card(
                ui,
                ix,
                y,
                iw,
                58.0,
                Color::from_rgba(12, 17, 28, 170),
                Color::from_rgba(255, 255, 255, 20),
            );
            ui.fill_circle(ctx.ux(ix + 14.0), ctx.uy(y + 18.0), ctx.us(3.6), dot_col);
            ui.text(st_lbl)
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 18.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.5))
                .color(st_col)
                .draw_using(&BOLD_FONT);
            if bili_snap.msg_count > 0 {
                ui.text(crate::stl!("fmt-bili-received", "count" => bili_snap.msg_count))
                    .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 18.0))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.0))
                    .color(Color::from_rgba(148, 186, 224, 225))
                    .draw_using(&PGR_FONT);
            }
            let sub_line = if bili_snap.room_id > 0 && !bili_snap.anchor_uname.is_empty() {
                crate::stl!("fmt-room-anchor", "id" => bili_snap.room_id, "anchor" => &bili_snap.anchor_uname)
            } else if bili_snap.room_id > 0 {
                crate::stl!("fmt-room-id", "id" => bili_snap.room_id)
            } else {
                "等待直播间事件".to_string()
            };
            ui.text(sub_line)
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 40.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 34.0))
                .size(ctx.tsz(11.5))
                .color(Color::from_rgba(176, 194, 218, 225))
                .draw();
            y += 66.0;

            // Primary input: Anchor Identity Code only
            ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("streamer-auth-code"), "");
            y += 24.0;

            let code_lbl = if bili_snap.has_code {
                crate::stl!("fmt-auth-code", "code" => &bili_snap.code_masked)
            } else {
                crate::stl!("auth-code-not-set").to_string()
            };
            if ctx.draw_button(ui, ix, y, iw, 32.0, &code_lbl, false, false, 12.0) {
                self.edit_modal = Some(PldEditModal {
                    title: crate::stl!("streamer-auth-code").to_string(),
                    value: String::new(),
                    max_chars: 64,
                    target: PldEditTarget::BiliCode,
                });
            }
            y += 38.0;

            // Connect / Disconnect action button
            let is_active = matches!(
                bili_snap.state,
                crate::bili_open::BiliConnState::Connected
                    | crate::bili_open::BiliConnState::Connecting
            );
            if is_active {
                if ctx.draw_button(ui, ix, y, iw, 34.0, crate::stl!("disconnect"), false, false, 12.5) {
                    send_or_execute_studio_command(StudioCommand::BiliDisconnect);
                }
            } else if ctx.draw_button(ui, ix, y, iw, 34.0, crate::stl!("connect-bilibili-live"), false, true, 12.5) {
                if !bili_snap.has_code {
                    push_director_toast(crate::stl!("please-enter-streamer-auth-code-first"), ToastKind::Warn);
                } else {
                    self.show_bili_connect_confirm = true;
                }
            }
            y += 40.0;

            if ctx.draw_button(ui, ix, y, iw, 28.0, crate::stl!("clear-plm"), false, false, 11.5) {
                send_or_execute_studio_command(StudioCommand::ClearPlm);
            }
            y += 36.0;

            // Collapsible Advanced Settings (custom relay & direct credentials)
            let adv_lbl = if self.show_bili_advanced {
                crate::stl!("advanced-settings-hide")
            } else {
                crate::stl!("advanced-settings-show")
            };
            if ctx.draw_button(ui, ix, y, iw, 28.0, adv_lbl, self.show_bili_advanced, false, 11.2) {
                self.show_bili_advanced = !self.show_bili_advanced;
            }
            y += 34.0;

            if self.show_bili_advanced {
                let relay_lbl = if bili_snap.relay_url.is_empty() {
                    crate::stl!("relay-direct").to_string()
                } else if bili_snap.relay_url == crate::bili_open::DEFAULT_RELAY_URL {
                    crate::stl!("relay-default").to_string()
                } else {
                    crate::stl!("fmt-relay-url", "url" => &bili_snap.relay_url)
                };
                if ctx.draw_button(ui, ix, y, iw, 28.0, &relay_lbl, !bili_snap.relay_url.is_empty(), false, 10.8) {
                    self.edit_modal = Some(PldEditModal {
                        title: crate::stl!("relay-server-url").to_string(),
                        value: bili_snap.relay_url.clone(),
                        max_chars: 160,
                        target: PldEditTarget::BiliRelayUrl,
                    });
                }
                y += 33.0;

                let app_id_lbl = if bili_snap.app_id > 0 {
                    crate::stl!("fmt-app-id", "id" => bili_snap.app_id)
                } else {
                    crate::stl!("app-id-not-set").to_string()
                };
                if ctx.draw_button(ui, ix, y, iw, 28.0, &app_id_lbl, bili_snap.app_id > 0, false, 11.0) {
                    self.edit_modal = Some(PldEditModal {
                        title: crate::stl!("project-app-id").to_string(),
                        value: if bili_snap.app_id > 0 {
                            bili_snap.app_id.to_string()
                        } else {
                            String::new()
                        },
                        max_chars: 24,
                        target: PldEditTarget::BiliAppId,
                    });
                }
                y += 33.0;

                let ak_lbl = if bili_snap.access_key_id.is_empty() {
                    crate::stl!("accesskey-id-not-set").to_string()
                } else {
                    format!("AccessKey ID: {}", bili_snap.access_key_id)
                };
                if ctx.draw_button(ui, ix, y, iw, 28.0, &ak_lbl, !bili_snap.access_key_id.is_empty(), false, 10.8) {
                    self.edit_modal = Some(PldEditModal {
                        title: "AccessKey ID".to_string(),
                        value: bili_snap.access_key_id.clone(),
                        max_chars: 64,
                        target: PldEditTarget::BiliAccessKeyId,
                    });
                }
                y += 33.0;

                let sk_lbl = if bili_snap.has_secret {
                    crate::stl!("accesskey-secret-set")
                } else {
                    crate::stl!("accesskey-secret-not-set")
                };
                if ctx.draw_button(ui, ix, y, iw, 28.0, sk_lbl, bili_snap.has_secret, false, 10.8) {
                    self.edit_modal = Some(PldEditModal {
                        title: "AccessKey Secret".to_string(),
                        value: String::new(),
                        max_chars: 64,
                        target: PldEditTarget::BiliAccessKeySecret,
                    });
                }
                y += 34.0;
            }

            if let Some(ref err) = bili_snap.last_error {
                ctx.draw_card(
                    ui,
                    ix,
                    y,
                    iw,
                    48.0,
                    Color::from_rgba(72, 22, 30, 175),
                    Color::from_rgba(255, 112, 124, 140),
                );
                ui.text(err)
                    .pos(ctx.ux(ix + 10.0), ctx.uy(y + 24.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 20.0))
                    .size(ctx.tsz(11.0))
                    .color(Color::from_rgba(255, 188, 194, 248))
                    .draw();
            }
        } else if self.normal_tab == NormalDockTab::Queue {
            self.poll_queue_text_input();

            // Quick action: enqueue currently selected/playing chart
            ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("add-to-queue"), "");
            y += 24.0;

            if ctx.draw_button(
                ui,
                ix,
                y,
                iw,
                29.0,
                crate::stl!("add-current-song"),
                false,
                true,
                12.0,
            ) {
                self.enqueue_current_chart();
            }
            y += 36.0;

            // Inline inputs: [#ID] [曲名] [+添加]
            let tag_w = 88.0;
            let add_w = 56.0;
            let title_w = (iw - tag_w - add_w - 10.0).max(80.0);
            let inp_h = 30.0;
            let tag_x = ix;
            let title_x = tag_x + tag_w + 5.0;
            let add_x = title_x + title_w + 5.0;

            let hov_tag = ctx.hovered(tag_x, y, tag_w, inp_h);
            let hov_title = ctx.hovered(title_x, y, title_w, inp_h);
            if ctx.clicked {
                if hov_tag {
                    self.queue_focus = QueueInputFocus::Tag;
                } else if hov_title {
                    self.queue_focus = QueueInputFocus::Title;
                } else if !ctx.hovered(add_x, y, add_w, inp_h) {
                    self.queue_focus = QueueInputFocus::None;
                }
            }

            let blink = ((get_time() * 2.2) as i64) % 2 == 0;
            let draw_input = |ui: &mut Ui, x: f32, w: f32, val: &str, placeholder: &str, focused: bool| {
                ctx.draw_card(
                    ui,
                    x,
                    y,
                    w,
                    inp_h,
                    if focused {
                        Color::from_rgba(16, 30, 48, 228)
                    } else {
                        Color::from_rgba(10, 15, 25, 190)
                    },
                    if focused {
                        Color::from_rgba(98, 214, 255, 200)
                    } else {
                        Color::from_rgba(255, 255, 255, 28)
                    },
                );
                let display = if val.is_empty() && !focused {
                    placeholder.to_string()
                } else if focused && blink {
                    format!("{val}|")
                } else {
                    val.to_string()
                };
                let col = if val.is_empty() && !focused {
                    Color::from_rgba(126, 142, 166, 175)
                } else {
                    WHITE
                };
                ui.text(display)
                    .pos(ctx.ux(x + 8.0), ctx.uy(y + inp_h * 0.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((w - 14.0).max(12.0)))
                    .size(ctx.tsz(12.0))
                    .color(col)
                    .draw();
            };
            draw_input(
                ui,
                tag_x,
                tag_w,
                &self.queue_input_tag,
                crate::stl!("id-optional"),
                self.queue_focus == QueueInputFocus::Tag,
            );
            draw_input(
                ui,
                title_x,
                title_w,
                &self.queue_input_title,
                crate::stl!("enter-song-title-enter-to-add"),
                self.queue_focus == QueueInputFocus::Title,
            );
            if ctx.draw_button(ui, add_x, y, add_w, inp_h, crate::stl!("add"), true, false, 12.0) {
                self.submit_queue_input();
            }
            y += inp_h + 10.0;

            ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
            y += 10.0;

            // Queue list header
            let q_hdr = crate::stl!("fmt-queue-header", "count" => queue_items.len());
            ctx.draw_section_label(ui, ix, y + 8.0, &q_hdr, "PLM");
            y += 24.0;

            let bottom_bar_h = 44.0;
            let list_h = (dy + dh - y - bottom_bar_h).max(76.0);
            let row_h = 32.0;
            let row_gap = 4.0;
            let max_vis = ((list_h / (row_h + row_gap)).floor() as usize).max(1);

            if ctx.hovered(ix, y, iw, list_h) {
                let wy = self.effective_wheel_y();
                if wy > 0.1 {
                    self.queue_scroll = self.queue_scroll.saturating_sub(1);
                } else if wy < -0.1 && self.queue_scroll + max_vis < queue_items.len() {
                    self.queue_scroll += 1;
                }
            }
            let max_scroll = queue_items.len().saturating_sub(max_vis);
            if self.queue_scroll > max_scroll {
                self.queue_scroll = max_scroll;
            }

            if queue_items.is_empty() {
                ctx.draw_card(
                    ui,
                    ix,
                    y,
                    iw,
                    list_h.min(120.0),
                    Color::from_rgba(12, 16, 26, 145),
                    Color::from_rgba(255, 255, 255, 16),
                );
                ui.text(crate::stl!("queue-is-empty"))
                    .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + list_h.min(120.0) * 0.5))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.0))
                    .color(Color::from_rgba(148, 163, 184, 210))
                    .draw();
            } else {
                let mut ry = y;
                let btn_sz = 22.0;
                for (offset, (tag, title)) in queue_items
                    .iter()
                    .skip(self.queue_scroll)
                    .take(max_vis)
                    .enumerate()
                {
                    let idx = self.queue_scroll + offset;
                    ctx.draw_card(
                        ui,
                        ix,
                        ry,
                        iw,
                        row_h,
                        Color::from_rgba(12, 18, 30, 175),
                        Color::from_rgba(255, 255, 255, 18),
                    );
                    let rcy = ry + row_h * 0.5;
                    ui.text(format!("{:02}", idx + 1))
                        .pos(ctx.ux(ix + 8.0), ctx.uy(rcy))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(12.0))
                        .color(Color::from_rgba(104, 212, 255, 235))
                        .draw_using(&PGR_FONT);

                    let label = if tag.is_empty() {
                        title.clone()
                    } else {
                        format!("{tag}  {title}")
                    };
                    let text_x = ix + 30.0;
                    let btns_total_w = btn_sz * 3.0 + 14.0;
                    ui.text(label)
                        .pos(ctx.ux(text_x), ctx.uy(rcy))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us((iw - 34.0 - btns_total_w).max(40.0)))
                        .size(ctx.tsz(12.0))
                        .color(Color::from_rgba(240, 246, 255, 248))
                        .draw();

                    let del_x = ix + iw - btn_sz - 5.0;
                    let dn_x = del_x - btn_sz - 3.0;
                    let up_x = dn_x - btn_sz - 3.0;
                    let by = rcy - btn_sz * 0.5;

                    if ctx.draw_button(ui, up_x, by, btn_sz, btn_sz, crate::stl!("up"), false, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::QueueMove { index: idx, delta: -1 });
                    }
                    if ctx.draw_button(ui, dn_x, by, btn_sz, btn_sz, crate::stl!("dn"), false, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::QueueMove { index: idx, delta: 1 });
                    }
                    if ctx.draw_button(ui, del_x, by, btn_sz, btn_sz, "×", false, false, 12.0) {
                        send_or_execute_studio_command(StudioCommand::QueueRemove { index: idx });
                        push_director_toast(crate::stl!("fmt-queue-removed", "title" => &title), ToastKind::Info);
                    }
                    ry += row_h + row_gap;
                }
            }

            // Bottom batch controls: [下一首 (移出队首)] & [清空队列]
            let foot_y = dy + dh - 40.0;
            if ctx.draw_button(ui, ix, foot_y, half_w, 30.0, crate::stl!("next-song-pop-front"), false, false, 12.0)
            {
                if let Some((_, popped)) = queue_items.first().cloned() {
                    send_or_execute_studio_command(StudioCommand::QueuePopFront);
                    push_director_toast(crate::stl!("fmt-queue-popped", "title" => &popped), ToastKind::Ok);
                } else {
                    push_director_toast(crate::stl!("queue-is-empty-2"), ToastKind::Info);
                }
            }
            if ctx.draw_button(
                ui,
                ix + half_w + 8.0,
                foot_y,
                half_w,
                30.0,
                crate::stl!("clear-queue"),
                false,
                false,
                12.0,
            ) {
                if !queue_items.is_empty() {
                    send_or_execute_studio_command(StudioCommand::QueueClear);
                    push_director_toast(crate::stl!("song-queue-cleared"), ToastKind::Info);
                }
            }
        } else {
        // ==================== NORMAL TAB 1: DIRECTOR CONTROLS ====================
        self.queue_focus = QueueInputFocus::None;
        while get_char_pressed().is_some() {}
        ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("connection-weblive"), "");
        y += 25.0;

        ctx.draw_card(
            ui,
            ix,
            y,
            iw,
            54.0,
            Color::from_rgba(12, 17, 28, 165),
            Color::from_rgba(255, 255, 255, 20),
        );
        if let Some(peer) = get_connected_peer() {
            ui.fill_circle(
                ctx.ux(ix + 14.0),
                ctx.uy(y + 17.0),
                ctx.us(3.6),
                Color::from_rgba(84, 238, 156, 248),
            );
            ui.text(crate::stl!("fmt-client-connected", "peer" => &peer))
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 17.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.5))
                .color(Color::from_rgba(122, 244, 174, 248))
                .draw_using(&BOLD_FONT);

            let sub = match (get_peer_status(), get_peer_status_tag()) {
                (Some(s), Some(t)) if !s.trim().is_empty() => format!("{s}  {t}"),
                (Some(s), None) if !s.trim().is_empty() => s,
                _ => crate::stl!("live-mirror-ready").to_string(),
            };
            ui.text(sub)
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 38.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 34.0))
                .size(ctx.tsz(11.5))
                .color(Color::from_rgba(186, 202, 224, 230))
                .draw();
        } else {
            ui.fill_circle(
                ctx.ux(ix + 14.0),
                ctx.uy(y + 17.0),
                ctx.us(3.6),
                Color::from_rgba(255, 210, 96, 245),
            );
            ui.text(crate::stl!("waiting-for-device"))
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 17.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.5))
                .color(Color::from_rgba(255, 218, 120, 245))
                .draw_using(&BOLD_FONT);
            ui.text(crate::stl!("fmt-lan-ip", "ip" => &self.lan_ip))
                .pos(ctx.ux(ix + 25.0), ctx.uy(y + 38.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.5))
                .color(Color::from_rgba(156, 172, 196, 220))
                .draw();
        }
        y += 60.0;

        let web_url = format!("http://{}:{}", self.lan_ip, crate::weblive::WEBLIVE_PORT);
        if ctx.draw_button(
            ui,
            ix,
            y,
            iw,
            27.0,
            &format!("WebLive: {web_url}"),
            false,
            false,
            11.5,
        ) {
            copy_text_to_clipboard(&web_url);
            push_director_toast(crate::stl!("fmt-copied-weblive", "url" => &web_url), ToastKind::Ok);
        }
        y += 38.0;

        // Offload & render toggles
        ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("render-offload"), "");
        y += 25.0;

        let sh = host_shader_enabled();
        let sh_lbl = if sh { crate::stl!("chart-effects-on") } else { crate::stl!("chart-effects-off") };
        if ctx.draw_button(ui, ix, y, iw, 30.0, sh_lbl, sh, false, 12.0) {
            send_or_execute_studio_command(StudioCommand::ToggleHostShader);
        }
        y += 36.0;

        let ao = host_audio_offload();
        let ao_lbl = if ao { crate::stl!("audio-offload-on") } else { crate::stl!("audio-offload-off") };
        if ctx.draw_button(ui, ix, y, iw, 30.0, ao_lbl, ao, false, 12.0) {
            send_or_execute_studio_command(StudioCommand::ToggleHostAudioOffload);
        }
        y += 36.0;

        let rp_mode = crate::mirror::host_respack_mode();
        let rp_lbl = crate::stl!("fmt-hit-fx", "mode" => crate::mirror::host_respack_mode_label(rp_mode));
        if ctx.draw_button(ui, ix, y, iw, 30.0, &rp_lbl, rp_mode == 0, false, 12.0) {
            send_or_execute_studio_command(StudioCommand::CycleHostRespackMode);
        }
        y += 40.0;

        // Audio output device & volume controls (supports hover scroll wheel & click-to-mute!)
        ctx.draw_section_label(ui, ix, y + 8.0, crate::stl!("audio-output"), "");
        if ctx.draw_button(ui, ix + iw - 48.0, y - 3.0, 48.0, 22.0, crate::stl!("refresh"), false, false, 11.0)
        {
            #[cfg(not(any(target_os = "android", target_env = "ohos", target_arch = "wasm32")))]
            {
                self.audio_devices = list_output_audio_devices();
            }
            push_director_toast(
                crate::stl!("fmt-audio-refreshed", "count" => self.audio_devices.len()),
                ToastKind::Info,
            );
        }
        y += 25.0;

        let prefs = get_host_audio_prefs();
        let dev_name = prefs.output_device.as_deref().unwrap_or(crate::stl!("system-default-audio-device"));
        if ctx.draw_button(ui, ix, y, 28.0, 28.0, "<", false, false, 13.0) {
            self.cycle_audio_device(-1);
        }
        ctx.draw_card(
            ui,
            ix + 32.0,
            y,
            iw - 64.0,
            28.0,
            Color::from_rgba(12, 17, 28, 165),
            Color::from_rgba(255, 255, 255, 18),
        );
        ui.text(dev_name)
            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 14.0))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(ctx.us(iw - 78.0))
            .size(ctx.tsz(11.5))
            .color(Color::from_rgba(176, 218, 252, 242))
            .draw();
        if ctx.draw_button(ui, ix + iw - 28.0, y, 28.0, 28.0, ">", false, false, 13.0) {
            self.cycle_audio_device(1);
        }
        y += 35.0;

        // Music Volume & SFX Volume steppers (hover scroll wheel ±5%, click value to mute/unmute)
        let wheel_y = self.effective_wheel_y();
        let draw_vol_row = |ui: &mut Ui, ry: f32, label: &str, val: f32| -> (f32, bool) {
            ui.text(label)
                .pos(ctx.ux(ix + 2.0), ctx.uy(ry + 13.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.0))
                .color(Color::from_rgba(210, 222, 240, 238))
                .draw();
            let mut delta = 0.0f32;
            if ctx.draw_button(ui, ix + iw - 110.0, ry, 28.0, 26.0, "-", false, false, 14.0) {
                delta -= 0.1;
            }
            let val_x = ix + iw - 80.0;
            let val_w = 50.0;
            let hov_val = ctx.hovered(val_x, ry, val_w, 26.0);
            if hov_val {
                ui.fill_rect(ctx.rect(val_x, ry, val_w, 26.0), Color::from_rgba(255, 255, 255, 18));
            }
            let val_txt = if val <= 0.001 {
                crate::stl!("mute").to_string()
            } else {
                format!("{:.0}%", val * 100.0)
            };
            ui.text(val_txt)
                .pos(ctx.ux(ix + iw - 55.0), ctx.uy(ry + 13.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.5))
                .color(if val <= 0.001 {
                    Color::from_rgba(255, 148, 148, 240)
                } else {
                    WHITE
                })
                .draw_using(&PGR_FONT);
            if ctx.draw_button(ui, ix + iw - 28.0, ry, 28.0, 26.0, "+", false, false, 14.0) {
                delta += 0.1;
            }
            if ctx.hovered(ix, ry, iw, 26.0) && wheel_y.abs() > 0.1 {
                delta += if wheel_y > 0.0 { 0.05 } else { -0.05 };
            }
            (delta, hov_val && ctx.clicked)
        };

        let (dm, mute_m) = draw_vol_row(ui, y, crate::stl!("music-vol"), prefs.music_volume);
        if mute_m {
            if prefs.music_volume > 0.001 {
                self.saved_music_vol = prefs.music_volume;
                set_host_audio_prefs(|p| p.music_volume = 0.0);
            } else {
                let restore = self.saved_music_vol.clamp(0.1, 1.5);
                set_host_audio_prefs(|p| p.music_volume = restore);
            }
        } else if dm.abs() > 1e-4 {
            set_host_audio_prefs(|p| {
                p.music_volume = ((p.music_volume * 20.0).round() / 20.0 + dm).clamp(0.0, 1.5);
            });
        }
        y += 31.0;

        let (ds, mute_s) = draw_vol_row(ui, y, crate::stl!("hit-sfx"), prefs.sfx_volume);
        if mute_s {
            if prefs.sfx_volume > 0.001 {
                self.saved_sfx_vol = prefs.sfx_volume;
                set_host_audio_prefs(|p| p.sfx_volume = 0.0);
            } else {
                let restore = self.saved_sfx_vol.clamp(0.1, 1.5);
                set_host_audio_prefs(|p| p.sfx_volume = restore);
            }
        } else if ds.abs() > 1e-4 {
            set_host_audio_prefs(|p| {
                p.sfx_volume = ((p.sfx_volume * 20.0).round() / 20.0 + ds).clamp(0.0, 1.5);
            });
        }

        // Bottom Clear PLM action button (Offline Render now has its own dedicated tab)
        let off_y = (dy + dh - 44.0).max(y + 34.0);
        if off_y + 32.0 <= dy + dh - 6.0
            && ctx.draw_button(
                ui,
                ix,
                off_y,
                iw,
                32.0,
                crate::stl!("clear-plm"),
                false,
                false,
                12.0,
            )
        {
            send_or_execute_studio_command(StudioCommand::ClearPlm);
        }
        }
    }
}
