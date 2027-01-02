//! Tournament-mode director dock tabs (Roster, MatchView, Pool & BP).

#[allow(unused_imports)]
use super::*;

impl PhiLiveDashboard {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_tournament_dock(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        _dx: f32,
        dy: f32,
        _dw: f32,
        dh: f32,
        ix: f32,
        iw: f32,
        half_w: f32,
        mut y: f32,
    ) {
        // ==================== TOURNAMENT MODE DIRECTOR DOCK ====================
        self.queue_focus = QueueInputFocus::None;

        let clients = list_hub_clients();
        let active_slot = get_active_hub_slot();
        let ready_cnt = clients.iter().filter(|c| c.chart_ready).count();
        let match_sum = get_match_summary();
        let pool_items = list_pool();

        // Sub-tabs: [设备与名册] [赛制与多屏] [图池与BP]
        let tab_w = (iw - 12.0) / 3.0;
        let pool_lbl = if pool_items.is_empty() {
            crate::stl!("map-pool-bp").to_string()
        } else {
            crate::stl!("fmt-pool-tab", "count" => pool_items.len())
        };
        let tabs = [
            (TournamentDockTab::Roster, crate::stl!("devices-roster")),
            (TournamentDockTab::MatchView, crate::stl!("format-multi-view")),
            (TournamentDockTab::PoolBp, pool_lbl.as_str()),
        ];
        for (ti, (tval, tlbl)) in tabs.iter().enumerate() {
            let tx = ix + ti as f32 * (tab_w + 6.0);
            if ctx.draw_button(ui, tx, y, tab_w, 27.0, tlbl, self.tournament_tab == *tval, false, 11.5) {
                self.tournament_tab = *tval;
            }
        }
        y += 35.0;

        let in_match = is_in_game_scene() || crate::mirror::tournament_host_clock_sec().is_some();
        let in_settlement = !in_match && crate::mirror::is_tournament_in_settlement();
        let bottom_reserved = if in_match || in_settlement { 120.0 } else { 86.0 };
        let content_bot = (dy + dh - bottom_reserved).max(y + 40.0);

        match self.tournament_tab {
            TournamentDockTab::Roster => {
                ctx.draw_section_label(ui, ix, y + 7.0, crate::stl!("local-ip"), "");
                y += 22.0;

                let ips_to_show: Vec<(String, String)> = if self.valid_ips.is_empty() {
                    vec![("LAN".to_string(), self.lan_ip.clone())]
                } else {
                    self.valid_ips.iter().take(3).cloned().collect()
                };
                for (nic_name, ip) in &ips_to_show {
                    let row_h = 24.0;
                    let hov = ctx.hovered(ix, y, iw, row_h);
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        row_h,
                        if hov {
                            Color::from_rgba(52, 138, 198, 65)
                        } else {
                            Color::from_rgba(12, 17, 28, 165)
                        },
                        Color::from_rgba(255, 255, 255, if hov { 48 } else { 18 }),
                    );
                    ui.text(nic_name)
                        .pos(ctx.ux(ix + 10.0), ctx.uy(y + row_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw * 0.52))
                        .size(ctx.tsz(11.5))
                        .color(Color::from_rgba(168, 184, 206, 235))
                        .draw();
                    ui.text(ip)
                        .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + row_h * 0.5))
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(12.0))
                        .color(Color::from_rgba(132, 220, 255, 248))
                        .draw_using(&PGR_FONT);
                    if hov && ctx.clicked {
                        copy_text_to_clipboard(ip);
                        push_director_toast(crate::stl!("fmt-copied-host-ip", "ip" => &ip), ToastKind::Ok);
                    }
                    y += row_h + 4.0;
                }

                y += 3.0;
                ctx.draw_section_label(ui, ix, y + 7.0, crate::stl!("judge"), "");
                y += 21.0;
                let cur_jm = host_tournament_judge_mode();
                let tri_w = (iw - 12.0) / 3.0;
                let modes = [
                    (crate::config::JudgeMode::Default, 0u8, crate::stl!("default")),
                    (crate::config::JudgeMode::Enhanced, 1u8, crate::stl!("enhanced")),
                    (crate::config::JudgeMode::Challenge, 2u8, crate::stl!("challenge")),
                ];
                for (mi, (m, raw_m, lbl)) in modes.iter().enumerate() {
                    let bx = ix + mi as f32 * (tri_w + 6.0);
                    if ctx.draw_button(ui, bx, y, tri_w, 25.0, lbl, cur_jm == *m, false, 11.5) && cur_jm != *m {
                        send_or_execute_studio_command(StudioCommand::SetTournamentJudgeMode(*raw_m));
                    }
                }
                y += 31.0;

                let delay_ms = crate::mirror::tournament_uniform_delay_ms();
                let delay_tag = if crate::mirror::is_tournament_delay_locked() {
                    crate::stl!("fmt-delay-locked", "ms" => delay_ms)
                } else {
                    format!("{delay_ms}ms")
                };
                let dev_hdr = format!(
                    "参赛设备 ({} 台 · 就绪 {}/{} · {})",
                    clients.len(),
                    ready_cnt,
                    clients.len(),
                    delay_tag
                );
                ctx.draw_section_label(ui, ix, y + 7.0, &dev_hdr, "");
                if ctx.draw_button(ui, ix + iw - 66.0, y - 3.0, 66.0, 21.0, crate::stl!("reset-total"), false, false, 10.5)
                {
                    send_or_execute_studio_command(StudioCommand::ResetTournamentTotalScores);
                }
                y += 23.0;

                let list_avail_h = (content_bot - y).max(38.0);
                let row_h = 34.0;
                let max_vis = ((list_avail_h / (row_h + 4.0)).floor() as usize).clamp(1, 10);

                if ctx.hovered(ix, y, iw, list_avail_h) {
                    let wy = self.effective_wheel_y();
                    if wy > 0.1 {
                        self.roster_scroll = self.roster_scroll.saturating_sub(1);
                    } else if wy < -0.1 && self.roster_scroll + max_vis < clients.len() {
                        self.roster_scroll += 1;
                    }
                }
                let max_sc = clients.len().saturating_sub(max_vis);
                if self.roster_scroll > max_sc {
                    self.roster_scroll = max_sc;
                }

                if clients.is_empty() {
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        40.0,
                        Color::from_rgba(12, 16, 26, 150),
                        Color::from_rgba(255, 255, 255, 16),
                    );
                    ui.text(crate::stl!("waiting-for-device"))
                        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 20.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(11.5))
                        .color(Color::from_rgba(148, 163, 184, 210))
                        .draw();
                } else {
                    for client in clients.iter().skip(self.roster_scroll).take(max_vis) {
                        let is_act = client.slot == active_slot;
                        let letter = (b'A' + (client.slot % 26)) as char;
                        let hov_row = ctx.hovered(ix, y, iw, row_h);
                        ctx.draw_card(
                            ui,
                            ix,
                            y,
                            iw,
                            row_h,
                            if is_act {
                                Color::from_rgba(32, 118, 178, 108)
                            } else if hov_row {
                                Color::from_rgba(255, 255, 255, 22)
                            } else {
                                Color::from_rgba(12, 17, 28, 155)
                            },
                            if is_act {
                                Color::from_rgba(104, 216, 255, 125)
                            } else {
                                Color::from_rgba(255, 255, 255, 18)
                            },
                        );

                        let rcy = y + row_h * 0.5;
                        // [Seat A] click to cycle seat binding
                        let seat_btn_x = ix + 5.0;
                        let seat_btn_w = 24.0;
                        let seat_clicked = ctx.draw_button(
                            ui,
                            seat_btn_x,
                            rcy - 11.0,
                            seat_btn_w,
                            22.0,
                            &letter.to_string(),
                            is_act,
                            false,
                            12.0,
                        );
                        if seat_clicked {
                            send_or_execute_studio_command(StudioCommand::CycleHubClientSlot {
                                client_id: client.client_id.clone(),
                            });
                        }

                        // [Team] click to cycle 个人 / 红 / 蓝
                        let team_btn_x = seat_btn_x + seat_btn_w + 4.0;
                        let team_btn_w = 34.0;
                        let (t_lbl, t_bg, t_rim) = match client.team {
                            1 => (crate::stl!("red-2"), Color::from_rgba(168, 42, 62, 185), Color::from_rgba(255, 108, 128, 180)),
                            2 => (crate::stl!("blue-2"), Color::from_rgba(28, 112, 186, 185), Color::from_rgba(98, 198, 255, 180)),
                            _ => (crate::stl!("solo"), Color::from_rgba(22, 30, 46, 165), Color::from_rgba(255, 255, 255, 28)),
                        };
                        let hov_tm = ctx.hovered(team_btn_x, rcy - 11.0, team_btn_w, 22.0);
                        ctx.draw_card(ui, team_btn_x, rcy - 11.0, team_btn_w, 22.0, t_bg, t_rim);
                        ui.text(t_lbl)
                            .pos(ctx.ux(team_btn_x + team_btn_w * 0.5), ctx.uy(rcy))
                            .anchor(0.5, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(10.5))
                            .color(WHITE)
                            .draw();
                        if hov_tm && ctx.clicked {
                            send_or_execute_studio_command(StudioCommand::CycleHubClientTeam {
                                client_id: client.client_id.clone(),
                            });
                        }

                        // Ready dot + Player Name (or IP) + [改名]
                        let dot_c = if !client.online {
                            Color::from_rgba(255, 108, 120, 245)
                        } else if client.chart_ready {
                            Color::from_rgba(88, 238, 156, 245)
                        } else {
                            Color::from_rgba(255, 208, 96, 230)
                        };
                        let info_x = team_btn_x + team_btn_w + 9.0;
                        ui.fill_circle(ctx.ux(info_x), ctx.uy(rcy), ctx.us(3.0), dot_c);

                        let edit_btn_w = 34.0;
                        let edit_btn_x = ix + iw - 118.0;
                        let name_disp = if client.player_name.trim().is_empty() {
                            client.peer_ip.clone()
                        } else {
                            client.player_name.clone()
                        };
                        ui.text(&name_disp)
                            .pos(ctx.ux(info_x + 8.0), ctx.uy(rcy))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(ctx.us((edit_btn_x - info_x - 12.0).max(28.0)))
                            .size(ctx.tsz(11.5))
                            .color(if client.player_name.trim().is_empty() {
                                Color::from_rgba(182, 198, 220, 225)
                            } else {
                                WHITE
                            })
                            .draw();

                        let edit_clicked = ctx.draw_button(
                            ui,
                            edit_btn_x,
                            rcy - 10.5,
                            edit_btn_w,
                            21.0,
                            crate::stl!("rename"),
                            false,
                            false,
                            10.0,
                        );
                        if edit_clicked {
                            self.edit_modal = Some(PldEditModal {
                                title: crate::stl!("fmt-bind-seat-title", "seat" => letter, "ip" => &client.peer_ip),
                                value: client.player_name.clone(),
                                max_chars: 24,
                                target: PldEditTarget::PlayerName {
                                    client_id: client.client_id.clone(),
                                    seat: letter,
                                },
                            });
                        }

                        let (rtt_txt, rtt_col) = if !client.online {
                            (crate::stl!("hold-break").to_string(), Color::from_rgba(255, 112, 124, 248))
                        } else {
                            match client.rtt_ms {
                                Some(ms) if ms <= 15 => (format!("{ms}ms"), Color::from_rgba(92, 238, 168, 245)),
                                Some(ms) if ms <= 40 => (format!("{ms}ms"), Color::from_rgba(255, 214, 108, 245)),
                                Some(ms) => (format!("{ms}ms"), Color::from_rgba(255, 134, 146, 248)),
                                None => ("--".to_string(), Color::from_rgba(136, 152, 178, 185)),
                            }
                        };
                        ui.text(rtt_txt)
                            .pos(ctx.ux(ix + iw - 54.0), ctx.uy(rcy))
                            .anchor(1.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(10.5))
                            .color(rtt_col)
                            .draw_using(&PGR_FONT);

                        ui.text(format!("{:07}", client.live_score))
                            .pos(ctx.ux(ix + iw - 6.0), ctx.uy(rcy))
                            .anchor(1.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(11.0))
                            .color(WHITE)
                            .draw_using(&PGR_FONT);

                        if hov_row && ctx.clicked && !seat_clicked && !hov_tm && !edit_clicked {
                            send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(client.slot));
                            push_director_toast(
                                crate::stl!("fmt-switched-seat", "seat" => letter, "name" => client.display_label()),
                                ToastKind::Info,
                            );
                        }
                        y += row_h + 4.0;
                    }
                }
            }
            TournamentDockTab::MatchView => {
                // 1. Match Format: 积分赛 / BO1 / BO3 / BO5 / BO7
                ctx.draw_section_label(ui, ix, y + 7.0, crate::stl!("format"), "");
                y += 22.0;
                let fmts = [
                    (TournamentFormat::Points, crate::stl!("points-2")),
                    (TournamentFormat::Bo1, "BO1"),
                    (TournamentFormat::Bo3, "BO3"),
                    (TournamentFormat::Bo5, "BO5"),
                    (TournamentFormat::Bo7, "BO7"),
                ];
                let fw = (iw - 16.0) / 5.0;
                for (fi, (fval, flbl)) in fmts.iter().enumerate() {
                    let fx = ix + fi as f32 * (fw + 4.0);
                    if ctx.draw_button(ui, fx, y, fw, 26.0, flbl, match_sum.format == *fval, false, 11.5)
                        && match_sum.format != *fval
                    {
                        send_or_execute_studio_command(StudioCommand::SetTournamentFormat(*fval));
                    }
                }
                y += 34.0;

                // 2. BO Series Scoreboard & Team Name Editor
                ctx.draw_section_label(ui, ix, y + 7.0, crate::stl!("series-score"), "");
                if ctx.draw_button(ui, ix + iw - 68.0, y - 3.0, 68.0, 21.0, crate::stl!("reset-series"), false, false, 10.5)
                {
                    send_or_execute_studio_command(StudioCommand::ResetSeriesScores);
                }
                y += 23.0;

                ctx.draw_card(
                    ui,
                    ix,
                    y,
                    iw,
                    68.0,
                    Color::from_rgba(12, 17, 28, 175),
                    Color::from_rgba(255, 255, 255, 22),
                );
                let team_btn_w = (iw - 24.0) * 0.5;
                if ctx.draw_button(
                    ui,
                    ix + 8.0,
                    y + 6.0,
                    team_btn_w,
                    24.0,
                    &crate::stl!("fmt-team-red-lbl", "name" => &match_sum.red_name),
                    false,
                    false,
                    11.5,
                ) {
                    self.edit_modal = Some(PldEditModal {
                        title: crate::stl!("edit-red-team-name").to_string(),
                        value: match_sum.red_name.clone(),
                        max_chars: 20,
                        target: PldEditTarget::TeamName { team: 1 },
                    });
                }
                if ctx.draw_button(
                    ui,
                    ix + 16.0 + team_btn_w,
                    y + 6.0,
                    team_btn_w,
                    24.0,
                    &crate::stl!("fmt-team-blue-lbl", "name" => &match_sum.blue_name),
                    false,
                    false,
                    11.5,
                ) {
                    self.edit_modal = Some(PldEditModal {
                        title: crate::stl!("edit-blue-team-name").to_string(),
                        value: match_sum.blue_name.clone(),
                        max_chars: 20,
                        target: PldEditTarget::TeamName { team: 2 },
                    });
                }

                let sy = y + 37.0;
                if ctx.draw_button(ui, ix + 8.0, sy, 28.0, 24.0, "-", false, false, 13.0) {
                    send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 1, delta: -1 });
                }
                if ctx.draw_button(ui, ix + 40.0, sy, 28.0, 24.0, "+", false, false, 13.0) {
                    send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 1, delta: 1 });
                }
                let score_mid = format!("{}   :   {}", match_sum.red_wins, match_sum.blue_wins);
                ui.text(score_mid)
                    .pos(ctx.ux(ix + iw * 0.5), ctx.uy(sy + 12.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(15.5))
                    .color(Color::from_rgba(250, 218, 118, 255))
                    .draw_using(&PGR_FONT);
                if ctx.draw_button(ui, ix + iw - 68.0, sy, 28.0, 24.0, "-", false, false, 13.0) {
                    send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 2, delta: -1 });
                }
                if ctx.draw_button(ui, ix + iw - 36.0, sy, 28.0, 24.0, "+", false, false, 13.0) {
                    send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 2, delta: 1 });
                }
                y += 76.0;

                // 3. Multi-View Broadcast Switcher
                ctx.draw_section_label(ui, ix, y + 7.0, crate::stl!("broadcast-view"), "");
                y += 22.0;
                let vmodes = [
                    (TournamentViewMode::Single, crate::stl!("single")),
                    (TournamentViewMode::Dual, crate::stl!("dual")),
                    (TournamentViewMode::Quad, crate::stl!("quad")),
                ];
                let vw_btn = (iw - 12.0) / 3.0;
                for (vi, (vm, vlbl)) in vmodes.iter().enumerate() {
                    let vx_b = ix + vi as f32 * (vw_btn + 6.0);
                    if ctx.draw_button(ui, vx_b, y, vw_btn, 28.0, vlbl, match_sum.view_mode == *vm, false, 12.0)
                        && match_sum.view_mode != *vm
                    {
                        send_or_execute_studio_command(StudioCommand::SetViewMode(*vm));
                    }
                }
                y += 35.0;

                match match_sum.view_mode {
                    TournamentViewMode::Single => {
                        let seat_slots: Vec<u8> = if clients.len() >= 2 {
                            clients.iter().take(16).map(|c| c.slot).collect()
                        } else {
                            let mut v: Vec<u8> = clients.iter().map(|c| c.slot).collect();
                            for cand in 0..2u8 {
                                if !v.contains(&cand) && v.len() < 2 {
                                    v.push(cand);
                                }
                            }
                            v
                        };
                        let per_row = seat_slots.len().clamp(2, 4);
                        let rows = seat_slots.len().div_ceil(per_row);
                        for r in 0..rows {
                            let row_slice = &seat_slots[r * per_row..(r * per_row + per_row).min(seat_slots.len())];
                            let n_in_row = row_slice.len().max(1);
                            let sw = (iw - (n_in_row as f32 - 1.0) * 5.0) / n_in_row as f32;
                            for (ci, &sl) in row_slice.iter().enumerate() {
                                let ch = (b'A' + (sl % 26)) as char;
                                let bx = ix + ci as f32 * (sw + 5.0);
                                if ctx.draw_button(
                                    ui,
                                    bx,
                                    y,
                                    sw,
                                    26.0,
                                    &crate::stl!("fmt-slot-cam", "seat" => ch),
                                    active_slot == sl,
                                    false,
                                    11.0,
                                ) {
                                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(sl));
                                }
                            }
                            y += 31.0;
                        }
                        y += 3.0;
                    }
                    TournamentViewMode::Dual => {
                        let (dl, dr) = get_dual_slots();
                        let cl = (b'A' + (dl % 26)) as char;
                        let cr = (b'A' + (dr % 26)) as char;
                        let bw3 = (iw - 12.0) / 3.0;
                        let pool_slots: Vec<u8> = if clients.len() >= 2 {
                            clients.iter().take(16).map(|c| c.slot).collect()
                        } else {
                            (0..16u8).collect()
                        };
                        let next_slot_excluding = |cur: u8, exclude: u8| -> u8 {
                            if pool_slots.len() <= 1 {
                                return cur;
                            }
                            let start = pool_slots.iter().position(|&s| s == cur).unwrap_or(0);
                            for step in 1..=pool_slots.len() {
                                let cand = pool_slots[(start + step) % pool_slots.len()];
                                if cand != exclude {
                                    return cand;
                                }
                            }
                            cur
                        };
                        if ctx.draw_button(ui, ix, y, bw3, 27.0, &crate::stl!("fmt-dual-left", "seat" => cl), false, false, 11.5) {
                            let nl = next_slot_excluding(dl, dr);
                            send_or_execute_studio_command(StudioCommand::SetDualSlots { left: nl, right: dr });
                        }
                        if ctx.draw_button(ui, ix + bw3 + 6.0, y, bw3, 27.0, crate::stl!("swap-l-r"), false, false, 11.5) {
                            send_or_execute_studio_command(StudioCommand::SetDualSlots { left: dr, right: dl });
                        }
                        if ctx.draw_button(ui, ix + (bw3 + 6.0) * 2.0, y, bw3, 27.0, &crate::stl!("fmt-dual-right", "seat" => cr), false, false, 11.5)
                        {
                            let nr = next_slot_excluding(dr, dl);
                            send_or_execute_studio_command(StudioCommand::SetDualSlots { left: dl, right: nr });
                        }
                        y += 35.0;
                    }
                    TournamentViewMode::Quad => {
                        let (_, qslots) = resolve_tournament_view_slots();
                        let names: Vec<String> = qslots
                            .iter()
                            .map(|&s| ((b'A' + (s % 26)) as char).to_string())
                            .collect();
                        let focus_c = (b'A' + (active_slot % 26)) as char;
                        ui.text(format!(
                            "同屏: {}  ·  焦点: {focus_c}",
                            if names.is_empty() { crate::stl!("none").to_string() } else { names.join(" / ") }
                        ))
                        .pos(ctx.ux(ix), ctx.uy(y + 12.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(11.5))
                        .color(Color::from_rgba(168, 188, 214, 235))
                        .draw();
                        y += 30.0;
                    }
                }

                // 4. Standalone Host Shader Toggle
                let sh = host_shader_enabled();
                let sh_lbl = if sh { crate::stl!("chart-effects-on") } else { crate::stl!("chart-effects-off") };
                if y + 28.0 < content_bot
                    && ctx.draw_button(ui, ix, y, iw, 28.0, sh_lbl, sh, false, 11.5)
                {
                    send_or_execute_studio_command(StudioCommand::ToggleHostShader);
                }
            }
            TournamentDockTab::PoolBp => {
                // 1. Pool Import & Reset Toolbar
                let imp_busy = self.importing_pool.load(Ordering::Relaxed);
                let w_imp = iw - 122.0;
                if ctx.draw_button(
                    ui,
                    ix,
                    y,
                    w_imp,
                    27.0,
                    if imp_busy { crate::stl!("importing") } else { crate::stl!("import-pool") },
                    false,
                    true,
                    11.5,
                ) && !imp_busy
                {
                    #[cfg(target_env = "ohos")]
                    {
                        self.importing_pool.store(true, Ordering::SeqCst);
                        crate::scene::request_file("_pld_pool");
                    }
                    #[cfg(not(any(
                        target_os = "android",
                        target_os = "ios",
                        target_env = "ohos",
                        target_arch = "wasm32"
                    )))]
                    {
                        self.importing_pool.store(true, Ordering::SeqCst);
                        let flag = Arc::clone(&self.importing_pool);
                        std::thread::spawn(move || {
                            if let Some(paths) = rfd::FileDialog::new()
                                .add_filter("PhiLive Chart", &["pez", "zip"])
                                .pick_files()
                            {
                                let zips: Vec<Vec<u8>> = paths
                                    .into_iter()
                                    .filter_map(|p| std::fs::read(p).ok())
                                    .collect();
                                if !zips.is_empty() {
                                    send_or_execute_studio_command(StudioCommand::UploadPoolZips { zips });
                                }
                            }
                            flag.store(false, Ordering::SeqCst);
                        });
                    }
                }
                if ctx.draw_button(ui, ix + w_imp + 4.0, y, 64.0, 27.0, crate::stl!("reset-bp"), false, false, 11.0) {
                    send_or_execute_studio_command(StudioCommand::ResetPoolStatuses);
                }
                if ctx.draw_button(ui, ix + w_imp + 72.0, y, 50.0, 27.0, crate::stl!("clear"), false, false, 11.0) {
                    send_or_execute_studio_command(StudioCommand::ClearPool);
                }
                y += 33.0;

                // 2. Collaborative Client-Server BP Turn Director Controls
                let turn_str = match match_sum.current_turn {
                    Some(t) => {
                        let who = if let Some(sl) = t.slot {
                            crate::stl!("fmt-seat", "seat" => (b'A' + (sl % 26)) as char)
                        } else if t.team == 1 {
                            match_sum.red_name.clone()
                        } else if t.team == 2 {
                            match_sum.blue_name.clone()
                        } else {
                            crate::stl!("any").to_string()
                        };
                        format!(
                            "当前回合: {} {}",
                            who,
                            if t.is_pick { crate::stl!("pick") } else { crate::stl!("ban-2") }
                        )
                    }
                    None => crate::stl!("turn-idle").to_string(),
                };
                ctx.draw_section_label(ui, ix, y + 6.0, &turn_str, "");
                y += 20.0;

                let b4 = (iw - 12.0) / 4.0;
                if ctx.draw_button(ui, ix, y, b4, 24.0, crate::stl!("red-first"), false, false, 10.5) {
                    send_or_execute_studio_command(StudioCommand::StartStandardBp { first_team: 1 });
                }
                if ctx.draw_button(ui, ix + b4 + 4.0, y, b4, 24.0, crate::stl!("blue-first"), false, false, 10.5) {
                    send_or_execute_studio_command(StudioCommand::StartStandardBp { first_team: 2 });
                }
                let is_free_pick = match_sum
                    .current_turn
                    .is_some_and(|t| t.team == 0 && t.slot.is_none() && t.is_pick);
                if ctx.draw_button(ui, ix + (b4 + 4.0) * 2.0, y, b4, 24.0, crate::stl!("free-pick"), is_free_pick, false, 10.5) {
                    send_or_execute_studio_command(StudioCommand::AssignBpTurn {
                        team: 0,
                        slot: None,
                        is_pick: true,
                    });
                }
                if ctx.draw_button(ui, ix + (b4 + 4.0) * 3.0, y, b4, 24.0, crate::stl!("stop"), false, false, 10.5) {
                    send_or_execute_studio_command(StudioCommand::ClearBpTurn);
                }
                y += 28.0;

                let b5 = (iw - 16.0) / 5.0;
                let quick_turns = [
                    (1u8, false, crate::stl!("red-ban")),
                    (2u8, false, crate::stl!("blue-ban")),
                    (1u8, true, crate::stl!("red-pick")),
                    (2u8, true, crate::stl!("blue-pick")),
                ];
                for (qi, (qtm, qpick, qlbl)) in quick_turns.iter().enumerate() {
                    let qx = ix + qi as f32 * (b5 + 4.0);
                    let is_cur = match_sum
                        .current_turn
                        .is_some_and(|t| t.team == *qtm && t.is_pick == *qpick && t.slot.is_none());
                    if ctx.draw_button(ui, qx, y, b5, 24.0, qlbl, is_cur, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::AssignBpTurn {
                            team: *qtm,
                            slot: None,
                            is_pick: *qpick,
                        });
                    }
                }
                let auto_lbl = if match_sum.auto_dispatch_pick {
                    crate::stl!("auto-on")
                } else {
                    crate::stl!("auto-off")
                };
                if ctx.draw_button(
                    ui,
                    ix + 4.0 * (b5 + 4.0),
                    y,
                    b5,
                    24.0,
                    auto_lbl,
                    match_sum.auto_dispatch_pick,
                    false,
                    10.0,
                ) {
                    send_or_execute_studio_command(StudioCommand::ToggleAutoDispatchPick);
                }
                y += 30.0;

                // 3. Full-Height Smooth Scrollable Map Pool List (fills entire space down to bottom controls)
                let list_y = y;
                let list_h = (content_bot - list_y).max(40.0);
                let row_h = 33.0;
                let row_step = row_h + 4.0;
                let total_h = if pool_items.is_empty() {
                    0.0
                } else {
                    pool_items.len() as f32 * row_step - 4.0
                };
                let max_scroll = (total_h - list_h).max(0.0);

                if ctx.hovered(ix, list_y, iw, list_h) {
                    let wy = self.effective_wheel_y();
                    if wy.abs() > 0.01 {
                        let step = if wy.abs() > 4.0 { -wy * 0.45 } else { -wy * 36.0 };
                        self.pool_scroll = (self.pool_scroll + step).clamp(0.0, max_scroll);
                    }
                }
                self.pool_scroll = self.pool_scroll.clamp(0.0, max_scroll);

                let sb_w = if max_scroll > 1.0 { 6.0 } else { 0.0 };
                let row_w = iw - sb_w;

                if pool_items.is_empty() {
                    ctx.draw_card(
                        ui,
                        ix,
                        list_y,
                        iw,
                        42.0,
                        Color::from_rgba(12, 16, 26, 150),
                        Color::from_rgba(255, 255, 255, 16),
                    );
                    ui.text(crate::stl!("map-pool-is-empty"))
                        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(list_y + 21.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw - 16.0))
                        .size(ctx.tsz(11.0))
                        .color(Color::from_rgba(148, 163, 184, 210))
                        .draw();
                } else {
                    let in_list = ctx.hovered(ix, list_y, row_w, list_h);
                    let mut list_ctx = *ctx;
                    if !in_list {
                        list_ctx.clicked = false;
                    }
                    ui.scissor(ctx.rect(ix - 2.0, list_y, iw + 4.0, list_h), |ui| {
                        for (idx, entry) in pool_items.iter().enumerate() {
                            let ry = list_y + idx as f32 * row_step - self.pool_scroll;
                            if ry + row_h < list_y - 2.0 || ry > list_y + list_h + 2.0 {
                                continue;
                            }
                            let is_picked = matches!(entry.status, PoolItemStatus::Picked { .. });
                            let is_banned = matches!(entry.status, PoolItemStatus::Banned { .. });
                            let is_played = matches!(entry.status, PoolItemStatus::Played { .. });
                            list_ctx.draw_card(
                                ui,
                                ix,
                                ry,
                                row_w,
                                row_h,
                                if is_picked {
                                    Color::from_rgba(24, 98, 72, 138)
                                } else if is_banned {
                                    Color::from_rgba(78, 22, 32, 120)
                                } else if is_played {
                                    Color::from_rgba(14, 18, 28, 120)
                                } else {
                                    Color::from_rgba(12, 18, 30, 168)
                                },
                                if is_picked {
                                    Color::from_rgba(92, 238, 168, 165)
                                } else if is_banned {
                                    Color::from_rgba(255, 98, 118, 110)
                                } else {
                                    Color::from_rgba(255, 255, 255, 20)
                                },
                            );
                            let rcy = ry + row_h * 0.5;

                            // [TAG] button (click to edit tag e.g. IN1 / AT1 / TB)
                            let tag_w = 40.0;
                            if list_ctx.draw_button(
                                ui,
                                ix + 4.0,
                                rcy - 11.0,
                                tag_w,
                                22.0,
                                &entry.tag,
                                entry.tag.eq_ignore_ascii_case("TB"),
                                false,
                                10.5,
                            ) {
                                self.edit_modal = Some(PldEditModal {
                                    title: crate::stl!("fmt-edit-tag", "title" => &entry.title),
                                    value: entry.tag.clone(),
                                    max_chars: 8,
                                    target: PldEditTarget::PoolTag {
                                        chart_key: entry.chart_key.clone(),
                                    },
                                });
                            }

                            let (st_txt, st_col) = match &entry.status {
                                PoolItemStatus::Available => (crate::stl!("open-2").to_string(), Color::from_rgba(148, 168, 194, 210)),
                                PoolItemStatus::Banned { by_team, .. } => (
                                    format!("{}BAN", if *by_team > 0 { team_label(*by_team) } else { "" }),
                                    Color::from_rgba(255, 118, 134, 245),
                                ),
                                PoolItemStatus::Picked { by_team, .. } => (
                                    format!("{}PICK", if *by_team > 0 { team_label(*by_team) } else { "" }),
                                    Color::from_rgba(98, 242, 168, 250),
                                ),
                                PoolItemStatus::Played { .. } => (crate::stl!("played").to_string(), Color::from_rgba(168, 180, 198, 195)),
                            };

                            let btns_left = ix + row_w - 138.0;
                            let title_x = ix + 49.0;
                            let title_disp = if entry.is_blind {
                                crate::stl!("fmt-blind-title", "title" => &entry.title)
                            } else {
                                entry.title.clone()
                            };
                            ui.text(&title_disp)
                                .pos(ctx.ux(title_x), ctx.uy(rcy - 6.0))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((btns_left - title_x - 6.0).max(36.0)))
                                .size(ctx.tsz(11.0))
                                .color(if is_banned || is_played {
                                    Color::from_rgba(168, 180, 200, 200)
                                } else if entry.is_blind {
                                    Color::from_rgba(255, 214, 120, 250)
                                } else {
                                    WHITE
                                })
                                .draw();
                            ui.text(format!("{}  ·  {}", entry.level, st_txt))
                                .pos(ctx.ux(title_x), ctx.uy(rcy + 7.5))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((btns_left - title_x - 6.0).max(36.0)))
                                .size(ctx.tsz(9.5))
                                .color(st_col)
                                .draw();

                            // Right action buttons: [初见] [下发] [Ban/解] [×]
                            if list_ctx.draw_button(
                                ui,
                                btns_left,
                                rcy - 10.5,
                                33.0,
                                21.0,
                                crate::stl!("blind"),
                                entry.is_blind,
                                false,
                                9.5,
                            ) {
                                send_or_execute_studio_command(StudioCommand::TogglePoolItemBlind {
                                    chart_key: entry.chart_key.clone(),
                                });
                            }
                            if list_ctx.draw_button(ui, btns_left + 36.0, rcy - 10.5, 36.0, 21.0, crate::stl!("push"), is_picked, false, 10.0)
                            {
                                send_or_execute_studio_command(StudioCommand::SetPoolItemStatus {
                                    chart_key: entry.chart_key.clone(),
                                    status: PoolItemStatus::Picked {
                                        by_team: 0,
                                        by_name: crate::stl!("director").to_string(),
                                    },
                                });
                                send_or_execute_studio_command(StudioCommand::DispatchPoolKey {
                                    chart_key: entry.chart_key.clone(),
                                });
                            }
                            let ban_lbl = if matches!(entry.status, PoolItemStatus::Available) {
                                crate::stl!("ban")
                            } else {
                                crate::stl!("free")
                            };
                            if list_ctx.draw_button(ui, btns_left + 75.0, rcy - 10.5, 32.0, 21.0, ban_lbl, false, false, 10.0)
                            {
                                let next_st = if matches!(entry.status, PoolItemStatus::Available) {
                                    PoolItemStatus::Banned {
                                        by_team: 0,
                                        by_name: crate::stl!("director").to_string(),
                                    }
                                } else {
                                    PoolItemStatus::Available
                                };
                                send_or_execute_studio_command(StudioCommand::SetPoolItemStatus {
                                    chart_key: entry.chart_key.clone(),
                                    status: next_st,
                                });
                            }
                            if list_ctx.draw_button(ui, btns_left + 110.0, rcy - 10.5, 23.0, 21.0, "×", false, false, 11.0)
                            {
                                send_or_execute_studio_command(StudioCommand::RemovePoolItem {
                                    chart_key: entry.chart_key.clone(),
                                });
                            }
                        }
                    });

                    crate::winui::draw_rect_scroll_fades(
                        ui,
                        ctx.rect(ix - 2.0, list_y, iw + 4.0, list_h),
                        ctx.us(self.pool_scroll),
                        ctx.us(max_scroll),
                        ctx.us(26.0),
                        crate::winui::WinUiTheme::LAYER_DEFAULT,
                    );

                    // Slim WinUI 3 vertical scrollbar thumb
                    if max_scroll > 1.0 {
                        let thumb_h = ((list_h / total_h.max(1.0)) * list_h).clamp(24.0, list_h);
                        let frac = (self.pool_scroll / max_scroll).clamp(0.0, 1.0);
                        let thumb_y = list_y + frac * (list_h - thumb_h);
                        ui.fill_rect(
                            ctx.rect(ix + iw - 3.5, thumb_y, 3.0, thumb_h),
                            Color::new(1.0, 1.0, 1.0, if in_list { 0.42 } else { 0.22 }),
                        );
                    }
                }
                y = list_y + list_h;
            }
        }

        // Bottom-Anchored Tournament Controls (shared across all 3 tournament tabs)
        let act_y = (dy + dh - if in_match || in_settlement { 112.0 } else { 78.0 }).max(y + 4.0);
        let mut cur_ay = act_y;
        if in_match {
            let is_p = host_tournament_is_paused();
            let p_lbl = if is_p { crate::stl!("resume-match") } else { crate::stl!("pause-match") };
            if ctx.draw_button(ui, ix, cur_ay, half_w, 28.0, p_lbl, is_p, false, 12.0) {
                send_or_execute_studio_command(StudioCommand::TournamentTogglePause);
            }
            if ctx.draw_button(
                ui,
                ix + half_w + 8.0,
                cur_ay,
                half_w,
                28.0,
                crate::stl!("end-early"),
                false,
                false,
                11.5,
            ) {
                send_or_execute_studio_command(StudioCommand::TournamentAbortMatch);
            }
            cur_ay += 33.0;
        } else if in_settlement {
            let next_lbl = if pool_items.is_empty() {
                crate::stl!("end-settlement-ready")
            } else {
                crate::stl!("next-round-map-draft")
            };
            let w_next = iw - 96.0;
            if ctx.draw_button(ui, ix, cur_ay, w_next, 28.0, next_lbl, true, false, 11.5) {
                send_or_execute_studio_command(StudioCommand::TournamentFinishSettlement);
            }
            if ctx.draw_button(ui, ix + w_next + 6.0, cur_ay, 90.0, 28.0, crate::stl!("rematch-round"), false, false, 11.5)
            {
                send_or_execute_studio_command(StudioCommand::TournamentRemakeRound);
            }
            cur_ay += 33.0;
        }

        let pick_busy = self.picking_chart.load(Ordering::Relaxed);
        let picked_entry = match_sum
            .picked_key
            .as_deref()
            .and_then(|k| pool_items.iter().find(|e| e.chart_key == k));
        if let Some(pe) = picked_entry {
            let w_disp = iw - 84.0;
            let disp_lbl = crate::stl!("fmt-dispatch-selected", "tag" => &pe.tag, "title" => &pe.title);
            if ctx.draw_button(ui, ix, cur_ay, w_disp, 30.0, &disp_lbl, true, false, 11.5) && !pick_busy
            {
                send_or_execute_studio_command(StudioCommand::DispatchPoolKey {
                    chart_key: pe.chart_key.clone(),
                });
            }
            if ctx.draw_button(ui, ix + w_disp + 6.0, cur_ay, 78.0, 30.0, crate::stl!("custom-pez"), false, false, 11.0)
                && !pick_busy
            {
                #[cfg(target_env = "ohos")]
                {
                    self.picking_chart.store(true, Ordering::SeqCst);
                    crate::scene::request_file("_pld_chart");
                }
                #[cfg(not(any(
                    target_os = "android",
                    target_os = "ios",
                    target_env = "ohos",
                    target_arch = "wasm32"
                )))]
                {
                    self.picking_chart.store(true, Ordering::SeqCst);
                    let flag = Arc::clone(&self.picking_chart);
                    std::thread::spawn(move || {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("PhiLive Chart", &["pez", "zip"])
                            .pick_file()
                        {
                            if let Ok(zip_bytes) = std::fs::read(path) {
                                send_or_execute_studio_command(
                                    StudioCommand::UploadTournamentChartZip { zip_bytes },
                                );
                            }
                        }
                        flag.store(false, Ordering::SeqCst);
                    });
                }
            }
        } else {
            let pick_lbl = if pick_busy {
                crate::stl!("dispatching").to_string()
            } else if let Some(cname) = get_host_tournament_chart_name() {
                crate::stl!("fmt-chart-name", "name" => &cname)
            } else {
                crate::stl!("pick-chart").to_string()
            };
            if ctx.draw_button(ui, ix, cur_ay, iw, 30.0, &pick_lbl, false, false, 12.0) && !pick_busy
            {
                #[cfg(target_env = "ohos")]
                {
                    self.picking_chart.store(true, Ordering::SeqCst);
                    crate::scene::request_file("_pld_chart");
                }
                #[cfg(not(any(
                    target_os = "android",
                    target_os = "ios",
                    target_env = "ohos",
                    target_arch = "wasm32"
                )))]
                {
                    self.picking_chart.store(true, Ordering::SeqCst);
                    let flag = Arc::clone(&self.picking_chart);
                    std::thread::spawn(move || {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("PhiLive Chart", &["pez", "zip"])
                            .pick_file()
                        {
                            if let Ok(zip_bytes) = std::fs::read(path) {
                                send_or_execute_studio_command(
                                    StudioCommand::UploadTournamentChartZip { zip_bytes },
                                );
                            }
                        }
                        flag.store(false, Ordering::SeqCst);
                    });
                }
            }
        }

        let chart_pushed = get_host_tournament_chart_name().is_some();
        let all_ready = !clients.is_empty() && ready_cnt >= clients.len();
        let btn_y = cur_ay + 36.0;
        let btn_h = 33.0;
        let hov_start = ctx.hovered(ix, btn_y, iw, btn_h);

        // Reset double-click confirmation immediately if mouse leaves the button or state changes
        if !chart_pushed || all_ready || !hov_start {
            self.start_match_confirm_armed = false;
        }

        if !chart_pushed {
            // Disabled grayed-out button when no chart has been pushed yet
            use crate::ext::RectExt;
            use crate::winui::WinUiTheme;
            let r = 4.0f32;
            let rect = ctx.rect(ix, btn_y, iw, btn_h);
            ui.fill_path(&rect.rounded(ctx.us(r)), WinUiTheme::CTRL_DISABLED);
            let srect = ctx.rect(ix + 0.5, btn_y + 0.5, iw - 1.0, btn_h - 1.0);
            ui.stroke_path(
                &srect.rounded(ctx.us(r - 0.5)),
                ctx.us(1.0),
                Color::new(1.0, 1.0, 1.0, 0.05),
            );
            ui.text("开始比赛")
                .pos(ctx.ux(ix + iw * 0.5), ctx.uy(btn_y + btn_h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(12.6))
                .color(WinUiTheme::TEXT_DISABLED)
                .draw();
        } else if !all_ready {
            // Chart pushed, but not all devices have finished receiving/loading: require 2 clicks without leaving button
            use crate::ext::RectExt;
            let (bg, border, lbl) = if self.start_match_confirm_armed {
                (
                    if hov_start {
                        Color::new(0.84, 0.24, 0.30, 0.98)
                    } else {
                        Color::new(0.76, 0.20, 0.26, 0.95)
                    },
                    Color::new(1.0, 0.65, 0.68, 0.45),
                    crate::stl!("fmt-not-ready-confirm", "ready" => ready_cnt, "total" => clients.len()),
                )
            } else {
                (
                    if hov_start {
                        Color::new(0.76, 0.52, 0.14, 0.96)
                    } else {
                        Color::new(0.66, 0.44, 0.10, 0.92)
                    },
                    Color::new(1.0, 0.82, 0.42, 0.35),
                    crate::stl!("fmt-start-match-count", "ready" => ready_cnt, "total" => clients.len()),
                )
            };
            let r = 4.0f32;
            let rect = ctx.rect(ix, btn_y, iw, btn_h);
            ui.fill_path(&rect.rounded(ctx.us(r)), bg);
            let srect = ctx.rect(ix + 0.5, btn_y + 0.5, iw - 1.0, btn_h - 1.0);
            ui.stroke_path(&srect.rounded(ctx.us(r - 0.5)), ctx.us(1.0), border);
            ui.text(&lbl)
                .pos(ctx.ux(ix + iw * 0.5), ctx.uy(btn_y + btn_h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us((iw - 14.0).max(20.0)))
                .size(ctx.tsz(12.2))
                .color(WHITE)
                .draw_using(&BOLD_FONT);
            if hov_start && ctx.clicked {
                if self.start_match_confirm_armed {
                    self.start_match_confirm_armed = false;
                    send_or_execute_studio_command(StudioCommand::TournamentStartAll);
                } else {
                    self.start_match_confirm_armed = true;
                }
            }
        } else {
            let start_lbl = crate::stl!("fmt-start-match-count", "ready" => ready_cnt, "total" => clients.len());
            if ctx.draw_button(ui, ix, btn_y, iw, btn_h, &start_lbl, false, true, 13.0) {
                send_or_execute_studio_command(StudioCommand::TournamentStartAll);
            }
        }
    }
}
