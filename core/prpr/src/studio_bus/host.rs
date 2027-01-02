//! PLS Host Bus TCP/UDP server, command executor, and chart file streamer.

#[allow(unused_imports)]
use super::*;

// ==================== PLS HOST BUS SERVER ====================

pub(super) struct SubPeer {
    pub(super) role: StudioNodeRole,
    pub(super) tx: SyncSender<HostToSubMsg>,
}

pub(super) static HOST_PEERS: OnceCell<Mutex<HashMap<u64, SubPeer>>> = OnceCell::new();
pub(super) static NEXT_PEER_ID: AtomicU64 = AtomicU64::new(1);
pub(super) static HOST_BUS_STARTED: AtomicBool = AtomicBool::new(false);
pub(super) static CONNECTED_PLR_COUNT: AtomicUsize = AtomicUsize::new(0);
pub(super) static CONNECTED_PLD_COUNT: AtomicUsize = AtomicUsize::new(0);

pub(super) fn host_peers() -> &'static Mutex<HashMap<u64, SubPeer>> {
    HOST_PEERS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn refresh_peer_counts(map: &HashMap<u64, SubPeer>) -> (usize, usize) {
    let plr = map
        .values()
        .filter(|p| p.role == StudioNodeRole::Renderer)
        .count();
    let pld = map
        .values()
        .filter(|p| p.role == StudioNodeRole::Dashboard)
        .count();
    CONNECTED_PLR_COUNT.store(plr, Ordering::Relaxed);
    CONNECTED_PLD_COUNT.store(pld, Ordering::Relaxed);
    (plr, pld)
}

pub fn connected_studio_counts() -> (usize, usize) {
    (
        CONNECTED_PLR_COUNT.load(Ordering::Relaxed),
        CONNECTED_PLD_COUNT.load(Ordering::Relaxed),
    )
}

pub(super) fn broadcast_to_subscribers(msg: HostToSubMsg) {
    if let Ok(g) = host_peers().lock() {
        for peer in g.values() {
            let _ = peer.tx.try_send(msg.clone());
        }
    }
}

pub fn execute_studio_command_locally(cmd: StudioCommand) {
    use crate::config::JudgeMode;
    match cmd {
        StudioCommand::SetTournamentMode(en) => {
            crate::mirror::set_host_tournament_mode(en);
            crate::mirror::push_director_toast(
                if en { crate::stl!("switched-to-tournament-mode") } else { crate::stl!("switched-to-normal-mode") },
                if en { ToastKind::Ok } else { ToastKind::Info },
            );
        }
        StudioCommand::SetTournamentJudgeMode(raw) => {
            let m = match raw {
                0 => JudgeMode::Default,
                2 => JudgeMode::Challenge,
                _ => JudgeMode::Enhanced,
            };
            let lbl = match m {
                JudgeMode::Default => crate::stl!("default"),
                JudgeMode::Enhanced => crate::stl!("enhanced"),
                JudgeMode::Challenge => crate::stl!("challenge"),
            };
            crate::mirror::set_host_tournament_judge_mode(m);
            crate::mirror::push_director_toast(format!("已切换赛事判定: {lbl}"), ToastKind::Ok);
        }
        StudioCommand::SetActiveHubSlot(slot) => {
            crate::mirror::set_active_hub_slot(slot);
        }
        StudioCommand::CycleHubClientSlot { client_id } => {
            crate::mirror::cycle_hub_client_slot(&client_id);
        }
        StudioCommand::CycleHubClientTeam { client_id } => {
            crate::mirror::cycle_hub_client_team(&client_id);
        }
        StudioCommand::SetHubClientName { client_id, name } => {
            crate::mirror::set_hub_client_name(&client_id, name);
        }
        StudioCommand::ResetTournamentTotalScores => {
            crate::mirror::reset_tournament_total_scores();
        }
        StudioCommand::SetTournamentFormat(fmt) => {
            crate::tournament::set_tournament_format(fmt);
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast(format!("已切换赛制: {}", fmt.label()), ToastKind::Ok);
        }
        StudioCommand::ResetSeriesScores => {
            crate::tournament::reset_series_scores();
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast(crate::stl!("series-score-reset"), ToastKind::Info);
        }
        StudioCommand::SetTeamNames { red, blue } => {
            crate::tournament::set_team_names(red, blue);
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast(crate::stl!("team-name-updated"), ToastKind::Ok);
        }
        StudioCommand::AdjustSeriesWins { team, delta } => {
            crate::tournament::adjust_series_wins(team, delta);
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::SetViewMode(vm) => {
            crate::tournament::set_view_mode(vm);
            crate::mirror::push_director_toast(format!("已切换播出画面: {}", vm.label()), ToastKind::Ok);
        }
        StudioCommand::SetDualSlots { left, right } => {
            crate::tournament::set_dual_slots(left, right);
        }
        StudioCommand::ToggleHostShader => {
            let next = crate::mirror::toggle_host_shader_enabled();
            crate::mirror::push_director_toast(
                if next { crate::stl!("shader-enabled") } else { crate::stl!("shader-disabled") },
                if next { ToastKind::Ok } else { ToastKind::Info },
            );
        }
        StudioCommand::CycleHostRespackMode => {
            let next = crate::mirror::cycle_host_respack_mode();
            crate::mirror::push_director_toast(
                format!("打击动效: {}", crate::mirror::host_respack_mode_label(next)),
                ToastKind::Info,
            );
        }
        StudioCommand::ToggleHostAudioOffload => {
            let next = crate::mirror::toggle_host_audio_offload();
            crate::mirror::push_director_toast(
                if next { crate::stl!("audio-offload-enabled") } else { crate::stl!("audio-offload-disabled") },
                if next { ToastKind::Ok } else { ToastKind::Info },
            );
        }
        StudioCommand::UploadPoolZips { zips } => {
            let mut total = 0usize;
            for z in zips {
                if let Ok(s) = import_chart_zip_bytes_for_tournament(&z, true) {
                    total += s.parse::<usize>().unwrap_or(0);
                }
            }
            crate::mirror::push_director_toast(
                format!("已导入 {total} 张谱面至图池"),
                ToastKind::Ok,
            );
        }
        StudioCommand::UploadTournamentChartZip { zip_bytes } => {
            if let Err(err) = import_chart_zip_bytes_for_tournament(&zip_bytes, false) {
                crate::mirror::push_director_toast(
                    format!("赛事谱面加载失败: {err}"),
                    ToastKind::Warn,
                );
            }
        }
        StudioCommand::SendChartZipToTablet { zip_bytes } => {
            if let Err(err) = crate::mirror::host_send_chart_zip_to_tablet(&zip_bytes) {
                crate::mirror::push_director_toast(format!("发送谱面失败: {err}"), ToastKind::Warn);
            }
        }
        StudioCommand::DispatchPoolKey { chart_key } => {
            if let Err(err) = crate::mirror::host_tournament_dispatch_pool_key(&chart_key) {
                crate::mirror::push_director_toast(format!("下发失败: {err}"), ToastKind::Warn);
            }
        }
        StudioCommand::ResetPoolStatuses => {
            crate::tournament::reset_pool_statuses();
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast(crate::stl!("map-pool-statuses-reset"), ToastKind::Info);
        }
        StudioCommand::ClearPool => {
            crate::tournament::clear_pool();
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast(crate::stl!("map-pool-cleared"), ToastKind::Info);
        }
        StudioCommand::SetPoolItemTag { chart_key, tag } => {
            if crate::tournament::set_pool_item_tag(&chart_key, tag.clone()) {
                crate::mirror::hub_broadcast_tournament_sync();
                crate::mirror::push_director_toast(
                    format!("已更新标签: {}", tag.to_ascii_uppercase()),
                    ToastKind::Ok,
                );
            }
        }
        StudioCommand::TogglePoolItemBlind { chart_key } => {
            if let Some(is_blind) = crate::tournament::toggle_pool_item_blind(&chart_key) {
                crate::mirror::hub_broadcast_tournament_sync();
                crate::mirror::push_director_toast(
                    if is_blind { crate::stl!("marked-as-blind-chart") } else { crate::stl!("unmarked-blind-chart") },
                    ToastKind::Info,
                );
            }
        }
        StudioCommand::SetPoolItemStatus { chart_key, status } => {
            crate::tournament::set_pool_item_status_manual(&chart_key, status);
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::RemovePoolItem { chart_key } => {
            crate::tournament::remove_pool_item(&chart_key);
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::StartStandardBp { first_team } => {
            crate::tournament::start_standard_bp(first_team);
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::AssignBpTurn {
            team,
            slot,
            is_pick,
        } => {
            crate::tournament::assign_bp_turn(team, slot, is_pick);
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::ClearBpTurn => {
            crate::tournament::clear_bp_turn();
            crate::mirror::hub_broadcast_tournament_sync();
        }
        StudioCommand::ToggleAutoDispatchPick => {
            let on = crate::tournament::toggle_auto_dispatch_pick();
            crate::mirror::push_director_toast(
                if on { crate::stl!("auto-dispatch-on") } else { crate::stl!("auto-dispatch-off") },
                ToastKind::Info,
            );
        }
        StudioCommand::TournamentTogglePause => {
            crate::mirror::host_tournament_toggle_pause();
        }
        StudioCommand::TournamentAbortMatch => {
            crate::mirror::host_tournament_abort_match();
        }
        StudioCommand::TournamentFinishSettlement => {
            crate::mirror::host_tournament_finish_settlement();
        }
        StudioCommand::TournamentRemakeRound => {
            crate::mirror::host_tournament_remake_round();
        }
        StudioCommand::TournamentStartAll => {
            if let Err(err) = crate::mirror::host_tournament_start_all() {
                crate::mirror::push_director_toast(format!("无法开始比赛: {err}"), ToastKind::Warn);
            }
        }
        StudioCommand::QueuePush { tag, title } => {
            crate::meta_window::push_queue_item(tag, title);
        }
        StudioCommand::QueueMove { index, delta } => {
            crate::meta_window::move_queue_item(index, delta);
        }
        StudioCommand::QueueRemove { index } => {
            crate::meta_window::remove_queue_item(index);
        }
        StudioCommand::QueuePopFront => {
            crate::meta_window::pop_front_queue_item();
        }
        StudioCommand::QueueClear => {
            crate::meta_window::clear_queue();
        }
        StudioCommand::ClearPlm => {
            crate::meta_window::clear_plm();
            crate::mirror::push_director_toast(crate::stl!("plm-cleared"), ToastKind::Info);
        }
        StudioCommand::SetBroadcastLayout {
            comp_w,
            comp_h,
            plm_ratio,
            plt_ratio,
            arrangement,
        } => {
            crate::spout_out::set_broadcast_size(comp_w, comp_h);
            crate::spout_out::set_broadcast_ratios(plm_ratio, plt_ratio);
            crate::spout_out::set_broadcast_arrangement(
                crate::spout_out::BroadcastArrangement::from_u8(arrangement),
            );
        }
        StudioCommand::ResetBroadcastLayout => {
            crate::spout_out::reset_broadcast_layout();
            crate::mirror::push_director_toast(crate::stl!("restored-default-broadcast-layout"), ToastKind::Info);
        }
        StudioCommand::BiliUpdateConfig {
            app_id,
            code,
            access_key_id,
            access_key_secret,
            relay_url,
        } => {
            crate::bili_open::update_credentials(app_id, code, access_key_id, access_key_secret, relay_url);
        }
        StudioCommand::BiliConnect => {
            crate::bili_open::start_connection();
        }
        StudioCommand::BiliDisconnect => {
            crate::bili_open::stop_connection();
            crate::mirror::push_director_toast(crate::stl!("disconnected-bilibili-live"), ToastKind::Info);
        }
    }
}

pub(super) fn is_safe_chart_hash(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(super) fn stream_chart_files_to_subscriber(stream: &mut TcpStream, chart_hash: &str) -> std::io::Result<()> {
    if !is_safe_chart_hash(chart_hash) {
        return write_json(
            stream,
            &HostToSubMsg::ChartFilesMissing {
                chart_hash: String::new(),
            },
        );
    }
    let Some(dir) = mirror_chart_cache_dir_for_hash(chart_hash) else {
        return write_json(
            stream,
            &HostToSubMsg::ChartFilesMissing {
                chart_hash: chart_hash.to_string(),
            },
        );
    };
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in WalkDir::new(&dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        if p.file_name().is_some_and(|n| n == ".complete") {
            continue;
        }
        if let Ok(rel) = p.strip_prefix(&dir) {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            files.push((rel_s, p.to_path_buf()));
        }
    }
    write_json(
        stream,
        &HostToSubMsg::ChartFilesBegin {
            chart_hash: chart_hash.to_string(),
            total_files: files.len(),
        },
    )?;
    for (rel_path, full_path) in files {
        if let Ok(data) = std::fs::read(&full_path) {
            write_json(
                stream,
                &HostToSubMsg::ChartFileHeader {
                    rel_path,
                    size: data.len() as u64,
                },
            )?;
            write_frame_wire(stream, TAG_BIN, &data)?;
        }
    }
    write_json(
        stream,
        &HostToSubMsg::ChartFilesCommit {
            chart_hash: chart_hash.to_string(),
        },
    )?;
    stream.flush()
}

pub(super) fn send_normal_mid_song_catchup(stream: &mut TcpStream) {
    let Some((history, latest_frame)) = crate::mirror::export_normal_mid_song_catchup() else {
        return;
    };
    let (phase, tm_now, res_time, paused) = latest_frame.unwrap_or((2, 0.0, 0.0, false));
    if history.is_empty() {
        if latest_frame.is_some() {
            let _ = write_json(
                stream,
                &HostToSubMsg::Event(StudioBusEvent::NormalGameEvent(
                    crate::mirror::GameSyncEvent::Frame {
                        state_phase: phase,
                        tm_now,
                        res_time,
                        paused,
                        touches: Vec::new(),
                        judgements: Vec::new(),
                    },
                )),
            );
        }
        return;
    }
    for chunk in history.chunks(128) {
        let _ = write_json(
            stream,
            &HostToSubMsg::Event(StudioBusEvent::NormalGameEvent(
                crate::mirror::GameSyncEvent::Frame {
                    state_phase: phase,
                    tm_now,
                    res_time,
                    paused,
                    touches: Vec::new(),
                    judgements: chunk.to_vec(),
                },
            )),
        );
    }
}

pub(super) fn handle_studio_subscriber(mut stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(6)));
    let Ok((tag, payload)) = crate::mirror::read_frame_blocking_wire_capped(
        &mut stream,
        Duration::from_secs(5),
        crate::mirror::MAX_PREAUTH_FRAME_BYTES,
    ) else {
        return;
    };
    if tag != TAG_JSON {
        return;
    }
    let Ok(SubToHostMsg::Hello { role, auth }) = serde_json::from_slice::<SubToHostMsg>(&payload)
    else {
        return;
    };
    let expected_role = match role {
        StudioNodeRole::Renderer => crate::auth::AuthRole::Renderer,
        StudioNodeRole::Client => crate::auth::AuthRole::Client,
        StudioNodeRole::Dashboard | StudioNodeRole::Server | StudioNodeRole::Monolithic => {
            crate::auth::AuthRole::Dashboard
        }
    };
    if let Err(err) = crate::auth::verify_proof(expected_role, auth.as_ref()) {
        let _ = write_json(
            &mut stream,
            &HostToSubMsg::AuthRejected {
                reason: err.to_string(),
            },
        );
        let _ = stream.flush();
        return;
    }

    let peer_id = NEXT_PEER_ID.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = mpsc::sync_channel::<HostToSubMsg>(512);
    let (plr_count, pld_count) = if let Ok(mut g) = host_peers().lock() {
        g.insert(peer_id, SubPeer { role, tx });
        refresh_peer_counts(&g)
    } else {
        (0, 0)
    };

    if write_json(
        &mut stream,
        &HostToSubMsg::HelloAck {
            plr_count,
            pld_count,
        },
    )
    .is_err()
    {
        if let Ok(mut g) = host_peers().lock() {
            g.remove(&peer_id);
            refresh_peer_counts(&g);
        }
        return;
    }

    // Immediate initial state sync (Snapshot + latest cover + active chart if mid-song!)
    let init_snap = export_studio_state_snapshot();
    let _ = write_json(
        &mut stream,
        &HostToSubMsg::Snapshot {
            snap: init_snap,
            plr_count,
            pld_count,
        },
    );
    let (cver, cbytes) = current_preview_cover_bytes();
    if cver > 0 {
        let _ = write_json(
            &mut stream,
            &HostToSubMsg::Event(StudioBusEvent::PreviewCoverBytes {
                ver: cver,
                bytes: cbytes,
            }),
        );
    }
    if let Some((chart_hash, info, config)) = current_studio_active_launch() {
        let _ = write_json(
            &mut stream,
            &HostToSubMsg::Event(StudioBusEvent::LaunchChart {
                chart_hash,
                info,
                config,
            }),
        );
        send_normal_mid_song_catchup(&mut stream);
    } else {
        // PLS is currently idle: ensure any reconnecting PLR / PLD that was paused mid-song exits cleanly.
        let _ = write_json(
            &mut stream,
            &HostToSubMsg::Event(StudioBusEvent::NormalGameEvent(
                crate::mirror::GameSyncEvent::ChartEnd,
            )),
        );
    }
    let _ = stream.flush();

    let mut last_rx = Instant::now();
    let mut last_tx = Instant::now();

    loop {
        while let Ok(out_msg) = rx.try_recv() {
            if write_json(&mut stream, &out_msg).is_err() {
                break;
            }
            last_tx = Instant::now();
        }
        if last_tx.elapsed() >= Duration::from_millis(500) {
            if write_json(&mut stream, &HostToSubMsg::Ping).is_err() {
                break;
            }
            last_tx = Instant::now();
        }
        match read_frame_poll_wire(&mut stream, Duration::from_millis(20), Duration::from_secs(20)) {
            Ok((t, buf)) => {
                last_rx = Instant::now();
                if t != TAG_JSON {
                    continue;
                }
                let Ok(msg) = serde_json::from_slice::<SubToHostMsg>(&buf) else {
                    continue;
                };
                match msg {
                    SubToHostMsg::Hello { .. } | SubToHostMsg::Ping => {}
                    SubToHostMsg::ChartReady => {
                        notify_pc_chart_ready();
                    }
                    SubToHostMsg::RequestChartFiles { chart_hash } => {
                        if stream_chart_files_to_subscriber(&mut stream, &chart_hash).is_err() {
                            break;
                        }
                        send_normal_mid_song_catchup(&mut stream);
                        let _ = stream.flush();
                        last_tx = Instant::now();
                    }
                    SubToHostMsg::Command(cmd) => {
                        if !matches!(
                            role,
                            StudioNodeRole::Dashboard | StudioNodeRole::Server | StudioNodeRole::Monolithic
                        ) {
                            tracing::warn!(
                                "StudioBus rejected administrative command from non-dashboard role {:?}",
                                role
                            );
                            continue;
                        }
                        execute_studio_command_locally(cmd);
                        let (plr_c, pld_c) = connected_studio_counts();
                        broadcast_to_subscribers(HostToSubMsg::Snapshot {
                            snap: export_studio_state_snapshot(),
                            plr_count: plr_c,
                            pld_count: pld_c,
                        });
                    }
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                if last_rx.elapsed() > Duration::from_secs(15) {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    if let Ok(mut g) = host_peers().lock() {
        g.remove(&peer_id);
        refresh_peer_counts(&g);
    }
}

/// Starts the `PLS` Studio Bus TCP server on `bind_addr` (default `0.0.0.0:29485`) and UDP discovery on `:29486`.
pub fn start_studio_host_bus(bind_port: u16, enable_udp_discovery: bool) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind(("0.0.0.0", bind_port))?;
    let local_addr = listener.local_addr()?;
    let tcp_port = local_addr.port();

    register_studio_bus_hook(|ev| {
        broadcast_to_subscribers(HostToSubMsg::Event(ev));
    });

    thread::Builder::new()
        .name(format!("philive-pls-bus-{tcp_port}"))
        .spawn(move || {
            for incoming in listener.incoming().flatten() {
                thread::spawn(move || handle_studio_subscriber(incoming));
            }
        })
        .ok();

    if !HOST_BUS_STARTED.swap(true, Ordering::SeqCst) {
        thread::Builder::new()
            .name("philive-pls-snapshot-ticker".to_string())
            .spawn(|| loop {
                thread::sleep(Duration::from_millis(120));
                let (plr_c, pld_c) = connected_studio_counts();
                if plr_c > 0 || pld_c > 0 {
                    let snap = export_studio_state_snapshot();
                    broadcast_to_subscribers(HostToSubMsg::Snapshot {
                        snap,
                        plr_count: plr_c,
                        pld_count: pld_c,
                    });
                }
            })
            .ok();
    }

    if enable_udp_discovery {
        thread::Builder::new()
            .name("philive-pls-udp-discover".to_string())
            .spawn(move || {
                let Ok(sock) = UdpSocket::bind(("0.0.0.0", STUDIO_DISCOVERY_PORT)) else {
                    return;
                };
                let reply = format!("{STUDIO_DISCOVER_REPLY_PREFIX}{tcp_port}");
                let mut buf = [0u8; 128];
                loop {
                    if let Ok((n, src)) = sock.recv_from(&mut buf) {
                        if &buf[..n] == STUDIO_DISCOVER_MAGIC {
                            let _ = sock.send_to(reply.as_bytes(), src);
                        }
                    }
                }
            })
            .ok();
    }

    Ok(local_addr)
}

