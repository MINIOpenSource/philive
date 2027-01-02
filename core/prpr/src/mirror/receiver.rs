//! PC / Desktop mirror receiver, TCP acceptor, WASM bridge, and stream hotkeys.

#[allow(unused_imports)]
use super::*;

// ==================== RECEIVER (PC / Desktop) ====================

#[derive(Default)]
pub(super) struct ReceiverShared {
    pub(super) transfer_progress: Option<(String, u64, u64)>,
    pub(super) pending_launch: Option<(PathBuf, ChartInfo, Config)>,
    pub(super) game_events: VecDeque<GameSyncEvent>,
}

pub(super) static RECEIVER_SHARED: OnceCell<Mutex<ReceiverShared>> = OnceCell::new();
pub(super) static HOST_HAS_CLIENT: AtomicBool = AtomicBool::new(false);
pub(super) static TEST_HOST_CACHE_ROOT: OnceCell<Mutex<Option<PathBuf>>> = OnceCell::new();

pub(super) fn mirror_cache_root() -> PathBuf {
    if let Some(p) = TEST_HOST_CACHE_ROOT
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
    {
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    #[cfg(all(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")), feature = "server"))]
    let p = crate::embedded_assets::desktop_app_dir("server").join("cache").join("mirror_charts");
    #[cfg(all(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")), not(feature = "server")))]
    let p = crate::embedded_assets::desktop_app_dir("client").join("cache").join("mirror_charts");
    #[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32"))]
    let p = PathBuf::from("cache").join("mirror_charts");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub(super) fn sanitize_rel_path(rel: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in Path::new(rel).components() {
        if let std::path::Component::Normal(s) = comp {
            out.push(s);
        } else {
            return None;
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(super) fn sanitize_host_config(mut config: Config) -> Config {
    let audio_prefs = get_host_audio_prefs();
    let client_builtin = match config.res_pack_path.as_deref() {
        Some(crate::core::BUILTIN_RESPACK_A) => Some(crate::core::BUILTIN_RESPACK_A),
        Some(crate::core::BUILTIN_RESPACK_B) => Some(crate::core::BUILTIN_RESPACK_B),
        _ => None,
    };
    config.res_pack_path = Some(
        match host_respack_mode() {
            1 => crate::core::BUILTIN_RESPACK_A,
            2 => crate::core::BUILTIN_RESPACK_B,
            _ => client_builtin.unwrap_or(crate::core::BUILTIN_RESPACK_A),
        }
        .to_owned(),
    );
    config.interactive = false;
    config.double_click_to_pause = false;
    config.use_keyboard = false;
    config.audio_buffer_size = None;
    config.preferred_sample_rate = None;
    config.offset = 0.0;
    config.volume_music = audio_prefs.music_volume;
    config.volume_sfx = audio_prefs.sfx_volume;
    config
}

pub(super) fn is_private_lan_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    // 192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12
    (o[0] == 192 && o[1] == 168)
        || o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
}

#[allow(dead_code)]
pub(super) fn is_ignored_adapter(name: &str, desc: &str) -> bool {
    let lower = format!("{} {}", name.to_lowercase(), desc.to_lowercase());
    const BLOCKED: &[&str] = &[
        "meta", "clash", "mihomo", "zerotier", "vmware", "virtualbox", "vethernet", "wsl",
        "hyper-v", "loopback", "tailscale", "wireguard", "wintun", "tun", "tap",
    ];
    BLOCKED.iter().any(|k| lower.contains(k))
}

pub(super) struct PcProbePlan {
    pub(super) nic_udp: Vec<(std::net::Ipv4Addr, Vec<SocketAddr>)>,
    pub(super) direct_tcp: Vec<SocketAddr>,
    pub(super) subnet_scan_bases: Vec<([u8; 3], u8)>,
}

pub(super) fn collect_pc_probe_plan() -> PcProbePlan {
    #[allow(unused_mut)]
    let mut nic_udp: Vec<(std::net::Ipv4Addr, Vec<SocketAddr>)> = Vec::new();
    #[allow(unused_mut)]
    let mut direct_tcp = vec![SocketAddr::from(([127, 0, 0, 1], TABLET_TCP_PORT))];
    #[allow(unused_mut)]
    let mut subnet_scan_bases: Vec<([u8; 3], u8)> = Vec::new();

    #[cfg(all(target_os = "windows", feature = "server"))]
    if let Ok(adapters) = ipconfig::get_adapters() {
        for adapter in adapters {
            if is_ignored_adapter(adapter.friendly_name(), adapter.description()) {
                continue;
            }
            let mut gw_udp_list: Vec<SocketAddr> = Vec::new();
            for gw in adapter.gateways() {
                if let IpAddr::V4(v4) = gw {
                    if is_private_lan_ipv4(*v4) {
                        let udp_gw = SocketAddr::new(IpAddr::V4(*v4), TABLET_UDP_PORT);
                        if !gw_udp_list.contains(&udp_gw) {
                            gw_udp_list.push(udp_gw);
                        }
                        let tcp_gw = SocketAddr::new(IpAddr::V4(*v4), TABLET_TCP_PORT);
                        if !direct_tcp.contains(&tcp_gw) {
                            direct_tcp.push(tcp_gw);
                        }
                    }
                }
            }
            for (ip, prefix) in adapter.prefixes() {
                if let IpAddr::V4(v4) = ip {
                    if !is_private_lan_ipv4(*v4) {
                        continue;
                    }
                    let plen = (*prefix).clamp(16, 30);
                    let mask = !0u32 << (32 - plen);
                    let ip_u32 = u32::from(*v4);
                    let bcast = std::net::Ipv4Addr::from(ip_u32 | !mask);
                    let gw_guess = std::net::Ipv4Addr::from((ip_u32 & mask) | 1);
                    let mut targets = vec![
                        SocketAddr::new(IpAddr::V4(bcast), TABLET_UDP_PORT),
                        SocketAddr::from(([255, 255, 255, 255], TABLET_UDP_PORT)),
                        SocketAddr::new(IpAddr::V4(gw_guess), TABLET_UDP_PORT),
                    ];
                    for gw_udp in &gw_udp_list {
                        if !targets.contains(gw_udp) {
                            targets.push(*gw_udp);
                        }
                    }
                    nic_udp.push((*v4, targets));

                    let oct = v4.octets();
                    let base = ([oct[0], oct[1], oct[2]], oct[3]);
                    if !subnet_scan_bases.iter().any(|(b, _)| *b == base.0) {
                        subnet_scan_bases.push(base);
                    }
                }
            }
        }
    }
    #[cfg(unix)]
    {
        for (_name, v4, mask_v4) in unix_enumerate_lan_ipv4() {
            let mask_u32 = u32::from(mask_v4);
            let mask = if mask_u32 == 0 || mask_u32 == u32::MAX {
                0xFFFF_FF00u32
            } else {
                mask_u32
            };
            let ip_u32 = u32::from(v4);
            let bcast = std::net::Ipv4Addr::from(ip_u32 | !mask);
            let gw_guess = std::net::Ipv4Addr::from((ip_u32 & mask) | 1);
            let targets = vec![
                SocketAddr::new(IpAddr::V4(bcast), TABLET_UDP_PORT),
                SocketAddr::from(([255, 255, 255, 255], TABLET_UDP_PORT)),
                SocketAddr::new(IpAddr::V4(gw_guess), TABLET_UDP_PORT),
            ];
            let tcp_gw = SocketAddr::new(IpAddr::V4(gw_guess), TABLET_TCP_PORT);
            if !direct_tcp.contains(&tcp_gw) {
                direct_tcp.push(tcp_gw);
            }
            nic_udp.push((v4, targets));

            let oct = v4.octets();
            let base = ([oct[0], oct[1], oct[2]], oct[3]);
            if !subnet_scan_bases.iter().any(|(b, _)| *b == base.0) {
                subnet_scan_bases.push(base);
            }
        }
    }
    if nic_udp.is_empty() {
        nic_udp.push((
            std::net::Ipv4Addr::UNSPECIFIED,
            vec![SocketAddr::from(([255, 255, 255, 255], TABLET_UDP_PORT))],
        ));
    }
    PcProbePlan {
        nic_udp,
        direct_tcp,
        subnet_scan_bases,
    }
}

pub(super) static RECENT_MODE_REJECTED_IPS: OnceCell<Mutex<std::collections::HashMap<IpAddr, Instant>>> =
    OnceCell::new();

pub(super) fn mark_recent_mode_rejected_ip(ip: IpAddr) {
    let cell = RECENT_MODE_REJECTED_IPS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(mut g) = cell.lock() {
        g.insert(ip, Instant::now());
    }
}

pub(super) fn clear_recent_mode_rejected_ips() {
    if let Some(cell) = RECENT_MODE_REJECTED_IPS.get() {
        if let Ok(mut g) = cell.lock() {
            g.clear();
        }
    }
}

pub(super) fn is_recently_mode_rejected(ip: IpAddr) -> bool {
    RECENT_MODE_REJECTED_IPS
        .get()
        .and_then(|c| {
            c.lock()
                .ok()
                .and_then(|g| g.get(&ip).map(|t| t.elapsed() < Duration::from_secs(30)))
        })
        .unwrap_or(false)
}

pub(super) fn scan_lan_tcp_tablets_tournament(
    bases: &[([u8; 3], u8)],
    skip_ips: &std::collections::HashSet<IpAddr>,
) -> Vec<(TcpStream, SocketAddr)> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering as AOrd},
        Arc,
    };
    let mut addrs: Vec<SocketAddr> = Vec::new();
    for &(base, self_last) in bases {
        for last in 1u8..=254u8 {
            if last == self_last {
                continue;
            }
            let ip = IpAddr::V4(std::net::Ipv4Addr::new(base[0], base[1], base[2], last));
            if skip_ips.contains(&ip) || is_recently_mode_rejected(ip) {
                continue;
            }
            addrs.push(SocketAddr::new(ip, TABLET_TCP_PORT));
        }
    }
    if addrs.is_empty() {
        return Vec::new();
    }
    let addrs = Arc::new(addrs);
    let idx = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<Vec<(TcpStream, SocketAddr)>>> = Arc::new(Mutex::new(Vec::new()));
    let workers = addrs.len().min(32);
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let addrs = Arc::clone(&addrs);
        let idx = Arc::clone(&idx);
        let results = Arc::clone(&results);
        handles.push(thread::spawn(move || {
            while host_tournament_mode() && !TOURNAMENT_ROUND_PLAYING.load(AOrd::Relaxed) {
                let i = idx.fetch_add(1, AOrd::Relaxed);
                let Some(&addr) = addrs.get(i) else {
                    break;
                };
                if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(140)) {
                    if let Ok(mut g) = results.lock() {
                        g.push((stream, addr));
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    results.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
}

pub(super) fn scan_lan_tcp_tablet(bases: &[([u8; 3], u8)]) -> Option<(TcpStream, SocketAddr)> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering as AOrd},
        Arc,
    };
    let mut addrs: Vec<SocketAddr> = Vec::new();
    for &(base, self_last) in bases {
        for last in 1u8..=254u8 {
            if last == self_last {
                continue;
            }
            addrs.push(SocketAddr::from(([base[0], base[1], base[2], last], TABLET_TCP_PORT)));
        }
    }
    if addrs.is_empty() {
        return None;
    }
    let addrs = Arc::new(addrs);
    let idx = Arc::new(AtomicUsize::new(0));
    let found = Arc::new(AtomicBool::new(false));
    let result: Arc<Mutex<Option<(TcpStream, SocketAddr)>>> = Arc::new(Mutex::new(None));
    let workers = addrs.len().min(32);
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let addrs = Arc::clone(&addrs);
        let idx = Arc::clone(&idx);
        let found = Arc::clone(&found);
        let result = Arc::clone(&result);
        handles.push(thread::spawn(move || {
            while !found.load(AOrd::Relaxed)
                && !HOST_HAS_CLIENT.load(AOrd::Relaxed)
                && !host_tournament_mode()
            {
                let i = idx.fetch_add(1, AOrd::Relaxed);
                let Some(&addr) = addrs.get(i) else {
                    break;
                };
                if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(160)) {
                    if !found.swap(true, AOrd::SeqCst) {
                        if let Ok(mut g) = result.lock() {
                            *g = Some((stream, addr));
                        }
                    }
                    break;
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    result.lock().ok().and_then(|mut g| g.take())
}

pub(super) fn handle_client_connection(mut stream: TcpStream, peer_addr: SocketAddr) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(2500)));
    // Strict handshake: require valid ClientMsg::Hello within 5s (pre-auth frame size capped at 64 KiB)
    let Ok((tag, payload)) =
        read_frame_blocking_capped(&mut stream, Duration::from_secs(5), MAX_PREAUTH_FRAME_BYTES)
    else {
        return;
    };
    if tag != FRAME_JSON {
        return;
    }
    let Ok(ClientMsg::Hello {
        device,
        screen_w,
        screen_h,
        protocol_version: _,
        client_id,
        player_name,
        slot_hint,
        tournament_mode,
        auth,
    }) = serde_json::from_slice::<ClientMsg>(&payload)
    else {
        return;
    };

    let expected_subject = if client_id.is_empty() {
        None
    } else {
        Some(client_id.as_str())
    };
    if let Err(err) = crate::auth::verify_proof_for_subject(
        crate::auth::AuthRole::Client,
        expected_subject,
        auth.as_ref(),
    ) {
        let _ = write_json(
            &mut stream,
            &HostMsg::AuthRejected {
                reason: err.to_string(),
            },
        );
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(35));
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return;
    }

    // Strict mode isolation: Normal Host rejects Tournament Client; Tournament Host rejects Normal Client!
    let client_tm = tournament_mode || device == "Tournament Tablet";
    let host_tm = host_tournament_mode();
    if client_tm != host_tm {
        mark_recent_mode_rejected_ip(peer_addr.ip());
        let reject_msg = if host_tm {
            "主机处于赛事模式".to_string()
        } else {
            "主机处于普通模式".to_string()
        };
        let _ = write_json(
            &mut stream,
            &HostMsg::ModeRejected {
                host_tournament: host_tm,
                switched: false,
                message: reject_msg,
            },
        );
        let _ = stream.flush();
        thread::sleep(Duration::from_millis(35));
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return;
    }

    let peer_ip = peer_addr.ip().to_string();
    let session_id = if client_id.is_empty() {
        format!("ip-{peer_ip}")
    } else {
        client_id
    };
    let conn_seq = NEXT_CONN_SEQ.fetch_add(1, Ordering::SeqCst);
    let kill_stream = stream.try_clone().ok();
    let (cmd_tx, cmd_rx) = mpsc::channel::<HostCmd>();
    // Auto-dispatch already-selected tournament chart to late-joining tournament devices!
    if host_tm && !TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) {
        if let Some((c_dir, c_hash, c_info)) = HOST_TOURNAMENT_CHART
            .get()
            .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
        {
            let is_blind = crate::tournament::get_pool_entry(&c_hash)
                .map(|e| e.is_blind)
                .unwrap_or(false);
            let _ = cmd_tx.send(HostCmd::SendChart {
                chart_hash: c_hash,
                chart_name: c_info.name.clone(),
                info: c_info,
                chart_dir: c_dir,
                judge_mode: HOST_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed),
                blind_mode: is_blind,
            });
        }
    }
    let Some((assigned_slot, hub_mode)) = hub_register_client(
        session_id.clone(),
        device,
        player_name,
        peer_ip.clone(),
        screen_w,
        screen_h,
        slot_hint,
        cmd_tx,
        conn_seq,
        kill_stream,
    ) else {
        return;
    };
    let mut active_chart: Option<(PathBuf, String, ChartInfo, Config)> = None;
    let mut resumed_normal_grace = false;
    if !host_tm {
        if let Ok(mut ns) = normal_active_session().lock() {
            ns.conn_seq = conn_seq;
            ns.client_id = session_id.clone();
            if ns.active_chart.is_some() && ns.disconnect_epoch != 0 {
                ns.disconnect_epoch = 0;
                active_chart = ns.active_chart.clone();
                resumed_normal_grace = true;
            }
        }
    }

    if write_json(
        &mut stream,
        &HostMsg::HelloAck {
            protocol_version: MIRROR_PROTOCOL_VERSION,
            assigned_slot,
            hub_mode,
            resumed_active_chart: resumed_normal_grace,
        },
    )
    .is_err()
    {
        if resumed_normal_grace {
            if let Ok(mut ns) = normal_active_session().lock() {
                if ns.conn_seq == conn_seq && ns.active_chart.is_some() {
                    ns.disconnect_epoch = NEXT_NORMAL_GRACE_EPOCH.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        let _ = hub_unregister_client(&session_id, conn_seq, false);
        return;
    }
    let _ = stream.flush();

    HOST_HAS_CLIENT.store(true, Ordering::SeqCst);
    set_peer_screen_size(screen_w, screen_h);
    set_connected_peer(Some(peer_ip.clone()));
    set_peer_status(None);
    set_peer_status_tag(None);
    if !host_tm {
        if resumed_normal_grace {
            if PC_CHART_READY.load(Ordering::SeqCst) {
                HOST_SEND_READY.store(true, Ordering::SeqCst);
            }
        } else {
            reset_barrier();
        }
    } else {
        refresh_tournament_delay_if_allowed();
        hub_broadcast_tournament_sync();
    }
    HOST_SEND_OFFLOAD.store(true, Ordering::SeqCst);
    if resumed_normal_grace {
        push_toast(format!("已恢复连接: {peer_ip}"), ToastKind::Ok);
    } else {
        push_toast(
            format!(
                "已连接{}设备 #{}: {peer_ip}",
                if host_tm { "参赛" } else { "客户端" },
                assigned_slot + 1
            ),
            ToastKind::Ok,
        );
    }

    let cache_root = mirror_cache_root();
    let mut pending_meta: Option<(String, String, ChartInfo, Config)> = None;
    let mut pending_out_chart: Option<(String, PathBuf)> = None;
    let mut recorded_frames: Vec<Vec<u8>> = Vec::new();
    let mut receiving_total: u64 = 0;
    let mut receiving_done: u64 = 0;
    let mut receiving_expected_files: usize = 0;
    let mut receiving_files: usize = 0;
    let mut last_rx = Instant::now();
    let mut last_tx = Instant::now();
    let mut closed_by_mode_switch = false;

    let flush_replay = |active: &mut Option<(PathBuf, String, ChartInfo, Config)>, frames: &mut Vec<Vec<u8>>| {
        if crate::rephi::should_save_rephi_frames(frames) {
            if let Some((dir, hash, info, cfg)) = active.clone() {
                let raw = std::mem::take(frames);
                let (dev_w, dev_h) = get_peer_screen_size();
                thread::spawn(move || {
                    match crate::rephi::save_rephi_with_device_res(&dir, &hash, &info, &cfg, &raw, dev_w, dev_h) {
                        Ok(path) => {
                            let fname = path
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            push_toast(format!("已自动保存回放: {fname}"), ToastKind::Ok);
                        }
                        Err(err) => {
                            tracing::warn!("save_rephi failed: {err:?}");
                        }
                    }
                });
            }
        }
        frames.clear();
    };

    'conn: loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                HostCmd::SendChart {
                    chart_hash,
                    chart_name,
                    info,
                    chart_dir,
                    judge_mode,
                    blind_mode,
                } => {
                    pending_out_chart = Some((chart_hash.clone(), chart_dir));
                    if write_json(
                        &mut stream,
                        &HostMsg::TournamentPrepareChart {
                            chart_hash,
                            chart_name,
                            info,
                            judge_mode,
                            blind_mode,
                        },
                    )
                    .is_err()
                    {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::SetConfig { judge_mode } => {
                    if write_json(&mut stream, &HostMsg::TournamentConfig { judge_mode }).is_err() {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::SetPaused { paused } => {
                    if write_json(&mut stream, &HostMsg::TournamentPause { paused }).is_err() {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::Abort => {
                    if write_json(&mut stream, &HostMsg::TournamentAbort).is_err() {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::StartAt { target_host_ms } => {
                    if write_json(&mut stream, &HostMsg::TournamentStartAt { target_host_ms }).is_err() {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::SyncTournamentState => {
                    let (my_slot, my_name, my_team) = hub_registry()
                        .lock()
                        .ok()
                        .and_then(|g| {
                            g.sessions
                                .get(&session_id)
                                .map(|s| (s.slot, s.player_name.clone(), s.team))
                        })
                        .unwrap_or((assigned_slot, String::new(), 0));
                    let payload = crate::tournament::build_sync_payload_for(my_slot, &my_name, my_team);
                    if write_json(&mut stream, &HostMsg::TournamentStateSync(payload)).is_err() {
                        break 'conn;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                HostCmd::DisconnectModeSwitch { host_tournament } => {
                    let msg = if host_tournament {
                        "主机已切换至赛事模式".to_string()
                    } else {
                        "主机已切换至普通模式".to_string()
                    };
                    let _ = write_json(
                        &mut stream,
                        &HostMsg::ModeRejected {
                            host_tournament,
                            switched: true,
                            message: msg,
                        },
                    );
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(35));
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    closed_by_mode_switch = true;
                    break 'conn;
                }
            }
        }
        if HOST_SEND_OFFLOAD.swap(false, Ordering::SeqCst) {
            if write_json(
                &mut stream,
                &HostMsg::OffloadConfig {
                    audio_offload: HOST_AUDIO_OFFLOAD.load(Ordering::Relaxed),
                    shader_offload: false,
                },
            )
            .is_err()
            {
                break;
            }
            let _ = stream.flush();
            last_tx = Instant::now();
        }
        if HOST_SEND_READY.swap(false, Ordering::SeqCst) {
            if write_json(&mut stream, &HostMsg::ChartReady).is_err() {
                break;
            }
            let _ = stream.flush();
            last_tx = Instant::now();
        }
        if last_tx.elapsed() >= Duration::from_millis(400) {
            if write_json(&mut stream, &HostMsg::Ping).is_err() {
                break;
            }
            last_tx = Instant::now();
        }
        let (tag, payload) = match read_frame_poll(
            &mut stream,
            Duration::from_millis(120),
            Duration::from_secs(25),
        ) {
            Ok(f) => {
                last_rx = Instant::now();
                f
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                let limit = if pending_meta.is_some() { 40 } else { 15 };
                if last_rx.elapsed() > Duration::from_secs(limit) {
                    break;
                }
                continue;
            }
            Err(_) => break,
        };
        if tag == FRAME_FAST_SYNC {
            if let Some(mut ev) = decode_fast_frame(&payload) {
                let mut send_judge_ack: Option<u32> = None;
                if let GameSyncEvent::Frame {
                    res_time,
                    ref touches,
                    ref mut judgements,
                    ..
                } = ev
                {
                    let had_incoming_judgements = !judgements.is_empty();
                    let total_notes = HOST_TOURNAMENT_TOTAL_NOTES.load(Ordering::Relaxed);
                    let is_challenge = host_tournament_judge_mode() == crate::config::JudgeMode::Challenge;
                    if let Ok(mut g) = hub_registry().lock() {
                        if had_incoming_judgements {
                            let tl_dedup = g.timelines.entry(assigned_slot).or_default();
                            judgements.retain(|j| tl_dedup.seen_judgements.insert(j.dedup_key()));
                            send_judge_ack = Some(tl_dedup.seen_judgements.len() as u32);
                        }
                        let mut snap_to_push: Option<(f64, SlotDelayedSnapshot)> = None;
                        if let Some(s) = g.sessions.get_mut(&session_id) {
                            if !judgements.is_empty() {
                                for j in judgements.iter() {
                                    if let MirrorJudgeEvent::Judged { kind, .. } = *j {
                                        match kind {
                                            0 => {
                                                s.perfect += 1;
                                                s.combo += 1;
                                                s.max_combo = s.max_combo.max(s.combo);
                                            }
                                            1 => {
                                                s.good += 1;
                                                s.combo += 1;
                                                s.max_combo = s.max_combo.max(s.combo);
                                            }
                                            2 => {
                                                s.bad += 1;
                                                s.combo = 0;
                                            }
                                            _ => {
                                                s.miss += 1;
                                                s.combo = 0;
                                            }
                                        }
                                    }
                                }
                                let judged = s.perfect + s.good + s.bad + s.miss;
                                if judged > 0 {
                                    let denom = if total_notes > 0 { total_notes } else { judged } as f64;
                                    let acc_rt = (s.perfect as f64 + s.good as f64 * 0.65) / judged as f64;
                                    let acc_full = (s.perfect as f64 + s.good as f64 * 0.65) / denom;
                                    s.live_acc = (acc_rt * 100.0) as f32;
                                    s.live_score = if s.perfect == total_notes && total_notes > 0 {
                                        1_000_000
                                    } else if is_challenge {
                                        (acc_full * 1_000_000.0).round().clamp(0.0, 1_000_000.0) as u32
                                    } else {
                                        let combo_part = (s.max_combo as f64 / denom) * 100_000.0;
                                        (acc_full * 900_000.0 + combo_part).round().clamp(0.0, 1_000_000.0) as u32
                                    };
                                    s.total_score = s.base_total_score + s.live_score as u64;
                                    snap_to_push = Some((
                                        res_time,
                                        SlotDelayedSnapshot {
                                            live_acc: s.live_acc,
                                            live_score: s.live_score,
                                            combo: s.combo,
                                            total_score: s.total_score,
                                        },
                                    ));
                                }
                            }
                        }
                        if host_tournament_mode() {
                            let tl = g.timelines.entry(assigned_slot).or_default();
                            // Keep rolling touch buffer (~4s) for delayed playback at T_play
                            tl.touches.push_back((res_time, touches.clone()));
                            while tl.touches.len() > 360 {
                                tl.touches.pop_front();
                            }
                            for j in judgements.iter() {
                                let jt = match *j {
                                    MirrorJudgeEvent::HoldStart { time, .. } => time,
                                    MirrorJudgeEvent::Judged { time, .. } => time,
                                };
                                tl.judgements.push((jt, j.clone()));
                            }
                            if let Some(snap) = snap_to_push {
                                tl.snapshots.push(snap);
                            }
                        }
                    }
                    if host_tournament_mode() {
                        emit_studio_bus_event(StudioBusEvent::TournamentFrame {
                            slot: assigned_slot,
                            res_time,
                            touches: touches.clone(),
                            judgements: judgements.clone(),
                        });
                    }
                }
                if let Some(acked_count) = send_judge_ack {
                    if write_json(&mut stream, &HostMsg::JudgementAck { acked_count }).is_err() {
                        break;
                    }
                    let _ = stream.flush();
                    last_tx = Instant::now();
                }
                if !host_tournament_mode() && assigned_slot == get_active_hub_slot() {
                    if let GameSyncEvent::Frame {
                        state_phase,
                        tm_now,
                        res_time,
                        paused,
                        ref judgements,
                        ..
                    } = ev
                    {
                        if let Ok(mut ns) = normal_active_session().lock() {
                            ns.latest_frame = Some((state_phase, tm_now, res_time, paused));
                            for j in judgements {
                                if ns.seen_judgements.insert(j.dedup_key())
                                    && ns.judgement_history.len() < 65536
                                {
                                    ns.judgement_history.push(j.clone());
                                }
                            }
                        }
                    }
                    recorded_frames.push(payload.clone());
                    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(ev.clone()));
                    let shared = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
                    if let Ok(mut g) = shared.lock() {
                        crate::weblive::push_sync_event(ev.clone());
                        g.game_events.push_back(ev);
                        while g.game_events.len() > 4096 {
                            // Evict pure ephemeral touch/clock frames first; never drop judgement frames!
                            if g.game_events.front().is_some_and(|front| {
                                matches!(front, GameSyncEvent::Frame { judgements, .. } if judgements.is_empty())
                            }) {
                                g.game_events.pop_front();
                            } else if let Some(pos) = g.game_events.iter().position(|item| {
                                matches!(item, GameSyncEvent::Frame { judgements, .. } if judgements.is_empty())
                            }) {
                                g.game_events.remove(pos);
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
            continue;
        }
        if tag != FRAME_JSON {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<ClientMsg>(&payload) else {
            continue;
        };
        match msg {
            ClientMsg::Hello { screen_w, screen_h, .. } => {
                set_peer_screen_size(screen_w, screen_h);
            }
            ClientMsg::Ping => {
                // Keep-alive / handshake
            }
            ClientMsg::StatusUpdate { status } => {
                if !host_tournament_mode() {
                    let mut had_active = false;
                    if let Ok(mut ns) = normal_active_session().lock() {
                        if ns.active_chart.is_some() {
                            ns.clear_active_playback();
                            had_active = true;
                        }
                    }
                    active_chart = None;
                    if had_active {
                        if let Ok(mut g) = RECEIVER_SHARED
                            .get_or_init(|| Mutex::new(ReceiverShared::default()))
                            .lock()
                        {
                            crate::weblive::push_sync_event(GameSyncEvent::ChartEnd);
                            g.game_events.push_back(GameSyncEvent::ChartEnd);
                        }
                        crate::track_window::clear_active_chart();
                        emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
                    }
                }
                hub_update_client(&session_id, |s| {
                    s.status = Some(status.clone());
                    s.status_tag = None;
                });
                set_peer_status(Some(status.clone()));
                set_peer_status_tag(None);
                set_preview_cover_path(None);
                set_peer_chart_preview(None);
                crate::track_window::set_preview_cover(None);
                if let Some(m) = PEER_PREVIEW_META.get() {
                    if let Ok(mut g) = m.lock() {
                        *g = None;
                    }
                }
                if !status.trim().is_empty() {
                    crate::smtc::set_placeholder(status);
                }
            }
            ClientMsg::ChartPreview {
                name,
                composer,
                charter,
                illustrator,
                level,
                difficulty,
                id,
            } => {
                set_peer_status(Some(format!("当前选择 {name} {level}")));
                set_peer_status_tag(id.map(|i| format!("#{i}")));
                set_preview_cover_path(None);
                set_peer_chart_preview(Some(PeerChartPreview {
                    name: name.clone(),
                    composer: composer.clone(),
                    charter,
                    illustrator,
                    level: level.clone(),
                    difficulty,
                    id,
                }));
                crate::track_window::set_preview_cover(None);
                let album = format!("PhiLive · {level}");
                if let Ok(mut g) = PEER_PREVIEW_META.get_or_init(|| Mutex::new(None)).lock() {
                    *g = Some((name.clone(), composer.clone(), album.clone()));
                }
                crate::smtc::set_preview_track(name, composer, album, None);
            }
            ClientMsg::ChartPreviewCover { jpeg_b64 } => {
                use base64::Engine as _;
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&jpeg_b64) {
                    let cover_file = cache_root.join("preview_cover.jpg");
                    if std::fs::write(&cover_file, &bytes).is_ok() {
                        set_preview_cover_path(Some(cover_file.clone()));
                        crate::track_window::set_preview_cover(Some(cover_file.clone()));
                        if let Some((name, composer, album)) = PEER_PREVIEW_META
                            .get()
                            .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
                        {
                            crate::smtc::set_preview_track(name, composer, album, Some(cover_file));
                        }
                    }
                }
            }
            ClientMsg::ChartReady => {
                hub_update_client(&session_id, |s| s.chart_ready = true);
                TABLET_CHART_READY.store(true, Ordering::SeqCst);
            }
            ClientMsg::RttReport { rtt_ms } => {
                hub_update_client(&session_id, |s| s.rtt_ms = Some(rtt_ms));
                // Update live RTT in PLD immediately, but ONLY update broadcast delay when paused or not playing!
                refresh_tournament_delay_if_allowed();
            }
            ClientMsg::TournamentBpSelect { chart_key, is_pick } => {
                if host_tournament_mode() {
                    let (my_slot, my_name, my_team) = hub_registry()
                        .lock()
                        .ok()
                        .and_then(|g| {
                            g.sessions
                                .get(&session_id)
                                .map(|s| (s.slot, s.display_label(), s.team))
                        })
                        .unwrap_or((assigned_slot, peer_ip.clone(), 0));
                    match crate::tournament::apply_bp_action(
                        my_slot, my_team, &my_name, &chart_key, is_pick, false,
                    ) {
                        Ok((entry, auto_dispatch)) => {
                            let verb = if is_pick { "选择" } else { "禁用" };
                            let seat = (b'A' + (my_slot % 26)) as char;
                            push_toast(
                                format!("{seat} ({my_name}) 已{verb} [{}] {}", entry.tag, entry.title),
                                ToastKind::Ok,
                            );
                            hub_broadcast_tournament_sync();
                            if auto_dispatch {
                                let _ = host_tournament_dispatch_pool_key(&entry.chart_key);
                            }
                        }
                        Err(reason) => {
                            push_toast(format!("选图操作被拒绝: {reason}"), ToastKind::Warn);
                            let _ = write_json(
                                &mut stream,
                                &HostMsg::TournamentStateSync(crate::tournament::build_sync_payload_for(
                                    my_slot, &my_name, my_team,
                                )),
                            );
                            let _ = stream.flush();
                        }
                    }
                }
            }
            ClientMsg::TournamentChartStatus { chart_hash, cached } => {
                if !cached {
                    if let Some((out_hash, out_dir)) = pending_out_chart.take() {
                        if out_hash == chart_hash {
                            let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
                            let mut total_bytes = 0u64;
                            for entry in WalkDir::new(&out_dir).into_iter().flatten() {
                                if !entry.file_type().is_file() {
                                    continue;
                                }
                                let p = entry.path();
                                if p.file_name().is_some_and(|n| n == ".complete") {
                                    continue;
                                }
                                if let Ok(rel) = p.strip_prefix(&out_dir) {
                                    let rel_s = rel.to_string_lossy().replace('\\', "/");
                                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                                    total_bytes += sz;
                                    files.push((rel_s, p.to_path_buf(), sz));
                                }
                            }
                            if write_json(
                                &mut stream,
                                &HostMsg::TournamentChartFilesBegin {
                                    chart_hash: chart_hash.clone(),
                                    total_files: files.len(),
                                    total_bytes,
                                },
                            )
                            .is_ok()
                            {
                                let mut ok = true;
                                for (rel_path, full_path, _) in files {
                                    if let Ok(data) = std::fs::read(&full_path) {
                                        if write_json(
                                            &mut stream,
                                            &HostMsg::TournamentChartFileHeader {
                                                rel_path,
                                                size: data.len() as u64,
                                            },
                                        )
                                        .is_err()
                                            || write_frame(&mut stream, FRAME_BIN, &data).is_err()
                                        {
                                            ok = false;
                                            break;
                                        }
                                    }
                                }
                                if ok {
                                    let _ = write_json(&mut stream, &HostMsg::TournamentChartFilesCommit { chart_hash });
                                    let _ = stream.flush();
                                    last_tx = Instant::now();
                                } else {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                } else {
                    pending_out_chart = None;
                }
            }
            ClientMsg::TimeSyncReq { t0_ms } => {
                let _ = write_json(
                    &mut stream,
                    &HostMsg::TimeSyncResp {
                        t0_ms,
                        host_ms: mono_ms(),
                    },
                );
                let _ = stream.flush();
                last_tx = Instant::now();
            }
            ClientMsg::StartAt { target_host_ms } => {
                SYNC_START_LOCAL_MS.store(target_host_ms, Ordering::SeqCst);
            }
            ClientMsg::EndingAction { action } => {
                if assigned_slot == get_active_hub_slot() {
                    ENDING_ACTION.store(action, Ordering::SeqCst);
                    emit_studio_bus_event(StudioBusEvent::EndingAction(action));
                }
            }
            ClientMsg::PrepareChart {
                chart_hash,
                chart_name,
                info,
                config,
                screen_w,
                screen_h,
            } => {
                if !is_safe_chart_hash(&chart_hash) {
                    tracing::warn!("rejected unsafe chart_hash from client {session_id}");
                    break;
                }
                if let Some((ref prev_hash, _, _, _)) = pending_meta.take() {
                    if is_safe_chart_hash(prev_hash) {
                        let _ = std::fs::remove_dir_all(cache_root.join(prev_hash));
                    }
                }
                set_peer_screen_size(screen_w, screen_h);
                let chart_dir = cache_root.join(&chart_hash);
                let marker = chart_dir.join(".complete");
                let cached = marker.exists();
                let _ = write_json(
                    &mut stream,
                    &HostMsg::ChartStatus {
                        chart_hash: chart_hash.clone(),
                        cached,
                    },
                );
                let _ = stream.flush();
                last_tx = Instant::now();
                if cached {
                    let already_live_same_chart = active_chart
                        .as_ref()
                        .is_some_and(|(_, h, _, _)| h == &chart_hash);
                    if !already_live_same_chart {
                        reset_barrier();
                        if let Ok(mut g) = hub_registry().lock() {
                            g.timelines.entry(assigned_slot).or_default().seen_judgements.clear();
                        }
                        let host_cfg = sanitize_host_config(config);
                        let tuple = (chart_dir.clone(), chart_hash.clone(), info.clone(), host_cfg.clone());
                        active_chart = Some(tuple.clone());
                        if !host_tournament_mode() {
                            if let Ok(mut ns) = normal_active_session().lock() {
                                ns.active_chart = Some(tuple);
                                ns.client_id = session_id.clone();
                                ns.conn_seq = conn_seq;
                                ns.disconnect_epoch = 0;
                                ns.reset_playback_progress();
                            }
                        }
                        // Save meaningful previous attempt before resetting for the new retry
                    flush_replay(&mut active_chart, &mut recorded_frames);
                        if let Ok(mut g) = RECEIVER_SHARED
                            .get_or_init(|| Mutex::new(ReceiverShared::default()))
                            .lock()
                        {
                            g.game_events.clear();
                            g.transfer_progress = None;
                            g.pending_launch = Some((chart_dir, info.clone(), host_cfg.clone()));
                        }
                        emit_studio_bus_event(StudioBusEvent::LaunchChart {
                            chart_hash,
                            info,
                            config: host_cfg,
                        });
                    }
                } else {
                    let _ = std::fs::remove_dir_all(&chart_dir);
                    let _ = std::fs::create_dir_all(&chart_dir);
                    pending_meta = Some((chart_hash, chart_name, info, config));
                }
            }
            ClientMsg::ChartFilesBegin {
                chart_hash,
                total_files,
                total_bytes,
            } => {
                if !is_safe_chart_hash(&chart_hash)
                    || total_files > MAX_CHART_TRANSFER_FILES
                    || total_bytes > MAX_CHART_TRANSFER_TOTAL_BYTES
                {
                    tracing::warn!("rejected invalid ChartFilesBegin from {session_id}");
                    break;
                }
                receiving_expected_files = total_files;
                receiving_files = 0;
                receiving_total = total_bytes;
                receiving_done = 0;
                let name = pending_meta
                    .as_ref()
                    .filter(|m| m.0 == chart_hash)
                    .map(|m| m.1.clone())
                    .unwrap_or_else(|| chart_hash.clone());
                if let Ok(mut g) = RECEIVER_SHARED
                    .get_or_init(|| Mutex::new(ReceiverShared::default()))
                    .lock()
                {
                    g.transfer_progress = Some((name, 0, receiving_total.max(1)));
                }
            }
            ClientMsg::ChartFileHeader { rel_path, size } => {
                if size > MAX_CHART_TRANSFER_FILE_BYTES
                    || receiving_files >= receiving_expected_files
                    || receiving_done.saturating_add(size) > MAX_CHART_TRANSFER_TOTAL_BYTES
                {
                    tracing::warn!("rejected oversized ChartFileHeader from {session_id}");
                    break;
                }
                let Ok((bin_tag, data)) = read_frame_blocking_capped(
                    &mut stream,
                    Duration::from_secs(25),
                    (size as usize).saturating_add(1),
                ) else {
                    break;
                };
                if bin_tag != FRAME_BIN || data.len() as u64 != size {
                    break;
                }
                if let Some((chart_hash, chart_name, _, _)) = &pending_meta {
                    if let Some(clean_rel) = sanitize_rel_path(&rel_path) {
                        let out_path = cache_root.join(chart_hash).join(clean_rel);
                        if let Some(parent) = out_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::write(out_path, &data);
                    }
                    receiving_files += 1;
                    receiving_done += data.len() as u64;
                    if let Ok(mut g) = RECEIVER_SHARED
                        .get_or_init(|| Mutex::new(ReceiverShared::default()))
                        .lock()
                    {
                        g.transfer_progress =
                            Some((chart_name.clone(), receiving_done, receiving_total.max(1)));
                    }
                }
            }
            ClientMsg::ChartFilesCommit { chart_hash } => {
                if !is_safe_chart_hash(&chart_hash) {
                    tracing::warn!("rejected unsafe chart_hash in ChartFilesCommit from {session_id}");
                    break;
                }
                if let Some((meta_hash, _, info, config)) = pending_meta.take() {
                    let chart_dir = cache_root.join(&chart_hash);
                    if meta_hash == chart_hash
                        && receiving_files == receiving_expected_files
                        && receiving_done == receiving_total
                    {
                        let _ = std::fs::write(chart_dir.join(".complete"), b"ok");
                        let _ = write_json(
                            &mut stream,
                            &HostMsg::ChartStatus {
                                chart_hash: chart_hash.clone(),
                                cached: true,
                            },
                        );
                        let _ = stream.flush();
                        last_tx = Instant::now();
                        reset_barrier();
                        if let Ok(mut g) = hub_registry().lock() {
                            g.timelines.entry(assigned_slot).or_default().seen_judgements.clear();
                        }
                        let host_cfg = sanitize_host_config(config);
                        let tuple = (chart_dir.clone(), chart_hash.clone(), info.clone(), host_cfg.clone());
                        active_chart = Some(tuple.clone());
                        if !host_tournament_mode() {
                            if let Ok(mut ns) = normal_active_session().lock() {
                                ns.active_chart = Some(tuple);
                                ns.client_id = session_id.clone();
                                ns.conn_seq = conn_seq;
                                ns.disconnect_epoch = 0;
                                ns.reset_playback_progress();
                            }
                        }
                        // Save meaningful previous attempt before resetting for the new retry
                    flush_replay(&mut active_chart, &mut recorded_frames);
                        if let Ok(mut g) = RECEIVER_SHARED
                            .get_or_init(|| Mutex::new(ReceiverShared::default()))
                            .lock()
                        {
                            g.game_events.clear();
                            g.transfer_progress = None;
                            g.pending_launch = Some((chart_dir, info.clone(), host_cfg.clone()));
                        }
                        emit_studio_bus_event(StudioBusEvent::LaunchChart {
                            chart_hash,
                            info,
                            config: host_cfg,
                        });
                    } else {
                        let _ = std::fs::remove_dir_all(&chart_dir);
                        break;
                    }
                }
            }
            ClientMsg::Reset => {
                if let Ok(mut g) = hub_registry().lock() {
                    g.timelines.entry(assigned_slot).or_default().seen_judgements.clear();
                }
                if assigned_slot == get_active_hub_slot() {
                    if !host_tournament_mode() {
                        if let Ok(mut ns) = normal_active_session().lock() {
                            ns.reset_playback_progress();
                        }
                    }
                    // Save meaningful previous attempt before resetting for the new retry
                    flush_replay(&mut active_chart, &mut recorded_frames);
                    if let Ok(mut g) = RECEIVER_SHARED
                        .get_or_init(|| Mutex::new(ReceiverShared::default()))
                        .lock()
                    {
                        crate::weblive::push_sync_event(GameSyncEvent::Reset);
                        g.game_events.push_back(GameSyncEvent::Reset);
                    }
                    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::Reset));
                }
            }
            ClientMsg::ChartEnd => {
                hub_update_client(&session_id, |s| {
                    s.chart_ready = false;
                });
                if !host_tournament_mode() && assigned_slot == get_active_hub_slot() {
                    if let Ok(mut ns) = normal_active_session().lock() {
                        ns.clear_active_playback();
                    }
                    if let Ok(mut g) = hub_registry().lock() {
                        g.timelines.entry(assigned_slot).or_default().seen_judgements.clear();
                    }
                    flush_replay(&mut active_chart, &mut recorded_frames);
                    active_chart = None;
                    if let Ok(mut g) = RECEIVER_SHARED
                        .get_or_init(|| Mutex::new(ReceiverShared::default()))
                        .lock()
                    {
                        crate::weblive::push_sync_event(GameSyncEvent::ChartEnd);
                        g.game_events.push_back(GameSyncEvent::ChartEnd);
                    }
                    crate::track_window::clear_active_chart();
                    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
                }
            }
        }
    }

    if let Some((meta_hash, _, _, _)) = pending_meta.take() {
        let _ = std::fs::remove_dir_all(cache_root.join(&meta_hash));
        if let Some(shared) = RECEIVER_SHARED.get() {
            if let Ok(mut g) = shared.lock() {
                g.transfer_progress = None;
            }
        }
    }

    flush_replay(&mut active_chart, &mut recorded_frames);
    if closed_by_mode_switch {
        return;
    }
    let preserve_round = host_tournament_mode()
        && (TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed)
            || TOURNAMENT_IN_SETTLEMENT.load(Ordering::Relaxed));
    if !hub_unregister_client(&session_id, conn_seq, preserve_round) {
        // Superseded by a newer connection from the same client — do not disturb live state!
        return;
    }
    let remaining = list_hub_clients();
    let any_online = remaining.iter().any(|c| c.online);
    HOST_HAS_CLIENT.store(any_online, Ordering::SeqCst);
    if host_tournament_mode() {
        refresh_tournament_delay_if_allowed();
        if let Some(first) = remaining.iter().find(|c| c.online).or_else(|| remaining.first()) {
            if !remaining.iter().any(|c| c.slot == get_active_hub_slot()) {
                set_active_hub_slot(first.slot);
            }
            if first.online {
                set_connected_peer(Some(first.peer_ip.clone()));
            } else {
                set_connected_peer(None);
            }
        } else {
            set_connected_peer(None);
        }
        if preserve_round {
            push_toast(format!("参赛设备连接中断，等待重连: {peer_ip}"), ToastKind::Warn);
        } else {
            push_toast(format!("参赛设备已断开: {peer_ip}"), ToastKind::Warn);
        }
        return;
    }

    if get_connected_peer().as_deref() == Some(peer_ip.as_str()) {
        set_connected_peer(None);
    }

    // Normal Mode mid-song temporary disconnect protection (15s grace window by default)
    let grace_info_opt = if let Ok(mut ns) = normal_active_session().lock() {
        if ns.conn_seq == conn_seq && ns.active_chart.is_some() {
            let ep = NEXT_NORMAL_GRACE_EPOCH.fetch_add(1, Ordering::SeqCst);
            ns.disconnect_epoch = ep;
            Some((ep, ns.latest_frame))
        } else {
            None
        }
    } else {
        None
    };

    if let Some((grace_epoch, last_frame)) = grace_info_opt {
        let grace_ms = NORMAL_DISCONNECT_GRACE_MS.load(Ordering::Relaxed);
        // Immediately pause local PLH / WebLive and remote PLR / PLD during the grace window
        // so playback & audio do not drift forward while waiting for PLC to reconnect.
        if let Some((state_phase, tm_now, res_time, _)) = last_frame {
            let pause_ev = GameSyncEvent::Frame {
                state_phase,
                tm_now,
                res_time,
                paused: true,
                touches: Vec::new(),
                judgements: Vec::new(),
            };
            if let Ok(mut g) = RECEIVER_SHARED
                .get_or_init(|| Mutex::new(ReceiverShared::default()))
                .lock()
            {
                crate::weblive::push_sync_event(pause_ev.clone());
                g.game_events.push_back(pause_ev.clone());
            }
            emit_studio_bus_event(StudioBusEvent::NormalGameEvent(pause_ev));
        }
        push_toast(format!("连接中断，已暂停等待重连: {peer_ip}"), ToastKind::Warn);
        thread::Builder::new()
            .name("philive-mirror-grace-watchdog".to_string())
            .spawn(move || {
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(grace_ms) {
                    thread::sleep(Duration::from_millis(50));
                    if host_tournament_mode() {
                        return;
                    }
                    let still_waiting = normal_active_session()
                        .lock()
                        .map(|ns| ns.disconnect_epoch == grace_epoch && ns.active_chart.is_some())
                        .unwrap_or(false);
                    if !still_waiting {
                        return;
                    }
                }
                let expired = if let Ok(mut ns) = normal_active_session().lock() {
                    if ns.disconnect_epoch == grace_epoch && ns.active_chart.is_some() {
                        ns.clear_active_playback();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if expired && !host_tournament_mode() {
                    set_peer_status(None);
                    set_peer_status_tag(None);
                    set_preview_cover_path(None);
                    clear_recent_mode_rejected_ips();
                    ENDING_ACTION.store(0, Ordering::SeqCst);
                    crate::track_window::set_preview_cover(None);
                    crate::track_window::clear_active_chart();
                    crate::smtc::stop();
                    reset_barrier();
                    if let Ok(mut g) = RECEIVER_SHARED
                        .get_or_init(|| Mutex::new(ReceiverShared::default()))
                        .lock()
                    {
                        g.transfer_progress = None;
                        crate::weblive::push_sync_event(GameSyncEvent::ChartEnd);
                        g.game_events.push_back(GameSyncEvent::ChartEnd);
                    }
                    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
                    push_toast("重连超时，已停止播放", ToastKind::Warn);
                }
            })
            .ok();
        return;
    }

    set_peer_status(None);
    set_peer_status_tag(None);
    set_preview_cover_path(None);
    clear_recent_mode_rejected_ips();
    crate::track_window::set_preview_cover(None);
    ENDING_ACTION.store(0, Ordering::SeqCst);
    crate::track_window::clear_active_chart();
    crate::smtc::stop();
    reset_barrier();
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.transfer_progress = None;
            crate::weblive::push_sync_event(GameSyncEvent::ChartEnd);
            g.game_events.push_back(GameSyncEvent::ChartEnd);
        }
    }
    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
    push_toast(format!("设备已断开: {peer_ip}"), ToastKind::Warn);
}

pub(super) fn init_receiver() -> &'static Mutex<ReceiverShared> {
    RECEIVER_SHARED.get_or_init(|| {
        thread::Builder::new()
            .name("philive-mirror-udp-discover".to_string())
            .spawn(move || {
                let Ok(sock) = UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)) else {
                    tracing::warn!("PhiLiveMirror: failed to bind UDP {DISCOVERY_PORT}");
                    return;
                };
                let reply_normal = format!("{REPLY_PREFIX}{TCP_PORT}");
                let reply_tournament = format!("{TOURNAMENT_REPLY_PREFIX}{TCP_PORT}");
                let mut buf = [0u8; 256];
                loop {
                    if let Ok((n, src)) = sock.recv_from(&mut buf) {
                        if host_tournament_mode() {
                            if &buf[..n] == TOURNAMENT_DISCOVER_MAGIC {
                                let _ = sock.send_to(reply_tournament.as_bytes(), src);
                            }
                        } else if &buf[..n] == DISCOVER_MAGIC {
                            let _ = sock.send_to(reply_normal.as_bytes(), src);
                        }
                    }
                }
            })
            .ok();

        thread::Builder::new()
            .name("philive-mirror-tcp-host".to_string())
            .spawn(move || {
                let Ok(listener) = TcpListener::bind(("0.0.0.0", TCP_PORT)) else {
                    tracing::warn!("PhiLiveMirror: failed to bind TCP {TCP_PORT}");
                    return;
                };
                for incoming in listener.incoming().flatten() {
                    if let Ok(addr) = incoming.peer_addr() {
                        thread::spawn(move || handle_client_connection(incoming, addr));
                    }
                }
            })
            .ok();

        thread::Builder::new()
            .name("philive-mirror-pc-outbound".to_string())
            .spawn(move || {
                let mut buf = [0u8; 256];
                let mut last_subnet_scan = Instant::now() - Duration::from_secs(10);

                loop {
                    if host_tournament_mode() {
                        // Tournament Mode Outbound Auto-Discovery:
                        // Discovers multiple tournament tablets across all valid LAN NICs & USB tethering
                        // subnets while paused/standby (strictly suspended during active round gameplay).
                        if TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_millis(800));
                            continue;
                        }
                        let connected_ips: std::collections::HashSet<IpAddr> = list_hub_clients()
                            .into_iter()
                            .filter(|c| c.online)
                            .filter_map(|c| c.peer_ip.parse::<IpAddr>().ok())
                            .collect();
                        if connected_ips.len() >= 16 {
                            thread::sleep(Duration::from_millis(1200));
                            continue;
                        }
                        let plan = collect_pc_probe_plan();
                        let mut found_addrs: Vec<SocketAddr> = Vec::new();

                        for (local_ip, targets) in &plan.nic_udp {
                            if !host_tournament_mode() || TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) {
                                break;
                            }
                            let Ok(udp) = UdpSocket::bind((*local_ip, 0)) else {
                                continue;
                            };
                            let _ = udp.set_broadcast(true);
                            let _ = udp.set_read_timeout(Some(Duration::from_millis(110)));
                            for target in targets {
                                let _ = udp.send_to(TOURNAMENT_PING_MAGIC, target);
                            }
                            let deadline = Instant::now() + Duration::from_millis(140);
                            while Instant::now() < deadline {
                                if let Ok((n, src)) = udp.recv_from(&mut buf) {
                                    if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                                        if let Some(port_str) = text.strip_prefix(TOURNAMENT_PONG_PREFIX) {
                                            if let Ok(port) = port_str.trim().parse::<u16>() {
                                                let cand = SocketAddr::new(src.ip(), port);
                                                if !connected_ips.contains(&cand.ip())
                                                    && !is_recently_mode_rejected(cand.ip())
                                                    && !found_addrs.contains(&cand)
                                                {
                                                    found_addrs.push(cand);
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    break;
                                }
                            }
                        }

                        for t in &plan.direct_tcp {
                            if !t.ip().is_loopback()
                                && !connected_ips.contains(&t.ip())
                                && !is_recently_mode_rejected(t.ip())
                                && !found_addrs.contains(t)
                            {
                                found_addrs.push(*t);
                            }
                        }

                        for addr in found_addrs {
                            if !host_tournament_mode() || TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) {
                                break;
                            }
                            if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(180)) {
                                thread::spawn(move || handle_client_connection(stream, addr));
                            }
                        }

                        if !plan.subnet_scan_bases.is_empty()
                            && last_subnet_scan.elapsed() >= Duration::from_secs(5)
                            && !TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed)
                        {
                            last_subnet_scan = Instant::now();
                            for (stream, addr) in
                                scan_lan_tcp_tablets_tournament(&plan.subnet_scan_bases, &connected_ips)
                            {
                                thread::spawn(move || handle_client_connection(stream, addr));
                            }
                        }

                        thread::sleep(Duration::from_millis(1100));
                        continue;
                    }

                    if HOST_HAS_CLIENT.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(800));
                        continue;
                    }
                    let plan = collect_pc_probe_plan();
                    let mut candidate: Option<SocketAddr> = None;

                    // Bind each valid LAN NIC individually so multi-NIC / proxy TUN hosts
                    // actually emit UDP broadcast on every local subnet.
                    for (local_ip, targets) in &plan.nic_udp {
                        if candidate.is_some() || HOST_HAS_CLIENT.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(udp) = UdpSocket::bind((*local_ip, 0)) else {
                            continue;
                        };
                        let _ = udp.set_broadcast(true);
                        let _ = udp.set_read_timeout(Some(Duration::from_millis(120)));
                        for target in targets {
                            let _ = udp.send_to(PING_MAGIC, target);
                        }
                        let deadline = Instant::now() + Duration::from_millis(140);
                        while Instant::now() < deadline {
                            if let Ok((n, src)) = udp.recv_from(&mut buf) {
                                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                                    if let Some(port_str) = text.strip_prefix(PONG_PREFIX) {
                                        if let Ok(port) = port_str.trim().parse::<u16>() {
                                            candidate = Some(SocketAddr::new(src.ip(), port));
                                            break;
                                        }
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                    }

                    let mut candidates = Vec::new();
                    if let Some(c) = candidate {
                        candidates.push(c);
                    }
                    for t in plan.direct_tcp {
                        if !candidates.contains(&t) {
                            candidates.push(t);
                        }
                    }

                    for addr in candidates {
                        if HOST_HAS_CLIENT.load(Ordering::SeqCst) {
                            break;
                        }
                        if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(180)) {
                            thread::spawn(move || handle_client_connection(stream, addr));
                            thread::sleep(Duration::from_millis(300));
                            if HOST_HAS_CLIENT.load(Ordering::SeqCst) {
                                break;
                            }
                        }
                    }

                    // Fallback: concurrent /24 TCP scan on TABLET_TCP_PORT when UDP broadcast is blocked.
                    if !HOST_HAS_CLIENT.load(Ordering::SeqCst)
                        && !host_tournament_mode()
                        && !plan.subnet_scan_bases.is_empty()
                        && last_subnet_scan.elapsed() >= Duration::from_secs(3)
                    {
                        last_subnet_scan = Instant::now();
                        if let Some((stream, addr)) = scan_lan_tcp_tablet(&plan.subnet_scan_bases) {
                            thread::spawn(move || handle_client_connection(stream, addr));
                            thread::sleep(Duration::from_millis(350));
                        }
                    }

                    thread::sleep(Duration::from_millis(900));
                }
            })
            .ok();

        Mutex::new(ReceiverShared::default())
    })
}

pub fn enable_wasm_receiver() {
    let _ = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
}

pub fn push_wasm_game_event(ev: GameSyncEvent) {
    let shared = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
    if let Ok(mut g) = shared.lock() {
        g.game_events.push_back(ev);
        while g.game_events.len() > 2048 {
            g.game_events.pop_front();
        }
    }
}

pub fn clear_wasm_game_events() {
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.game_events.clear();
        }
    }
}

pub fn drain_game_events() -> Vec<GameSyncEvent> {
    if !receiver_enabled() {
        return Vec::new();
    }
    #[cfg(target_arch = "wasm32")]
    let shared = match RECEIVER_SHARED.get() {
        Some(s) => s,
        None => return Vec::new(),
    };
    #[cfg(not(target_arch = "wasm32"))]
    let shared = if is_remote_studio_subscriber() {
        RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()))
    } else {
        init_receiver()
    };
    if let Ok(mut g) = shared.lock() {
        g.game_events.drain(..).collect()
    } else {
        Vec::new()
    }
}

pub fn has_pending_launch() -> bool {
    if !receiver_enabled() {
        return false;
    }
    RECEIVER_SHARED
        .get()
        .and_then(|s| s.lock().ok().map(|g| g.pending_launch.is_some()))
        .unwrap_or(false)
}

/// Returns true if the receiver queue already contains a mid-song frame (`state_phase >= 2` or `tm_now > 0.5`),
/// allowing `GameScene` to bypass the `State::Starting` sync-start barrier and jump straight into playback.
pub fn has_mid_song_frame_pending() -> bool {
    if !receiver_enabled() {
        return false;
    }
    RECEIVER_SHARED
        .get()
        .and_then(|s| {
            s.lock().ok().map(|g| {
                g.game_events.iter().any(|ev| {
                    matches!(
                        ev,
                        GameSyncEvent::Frame {
                            state_phase,
                            tm_now,
                            ..
                        } if *state_phase >= 2 || *tm_now > 0.5
                    )
                })
            })
        })
        .unwrap_or(false)
}

/// Exports deduplicated normal-mode judgement history and latest frame for mid-song `PLR` / `PLD` catch-up.
pub fn export_normal_mid_song_catchup() -> Option<(Vec<MirrorJudgeEvent>, Option<(u8, f64, f64, bool)>)> {
    if host_tournament_mode() {
        return None;
    }
    let ns = normal_active_session().lock().ok()?;
    if ns.active_chart.is_none() {
        return None;
    }
    let latest = ns.latest_frame.map(|(phase, tm, res, paused)| {
        // If PLC is currently inside the disconnect grace window, keep catch-up paused until PLC resumes.
        (phase, tm, res, paused || ns.disconnect_epoch != 0)
    });
    Some((ns.judgement_history.clone(), latest))
}

/// Returns the configured normal-mode mid-song disconnect grace window in milliseconds.
pub fn normal_disconnect_grace_ms() -> u64 {
    NORMAL_DISCONNECT_GRACE_MS.load(Ordering::Relaxed)
}

/// Immediately pauses a remote subscriber (`PLR` / `PLD`) when its `StudioBus` link to `PLS` drops mid-song.
pub fn pause_receiver_for_studio_disconnect() -> bool {
    let in_game = IN_GAME_SCENE.load(Ordering::Relaxed);
    if !in_game {
        return false;
    }
    let last_frame = LAST_REMOTE_FRAME
        .get()
        .and_then(|m| m.lock().ok().and_then(|g| *g));
    if let Some((state_phase, tm_now, res_time)) = last_frame {
        let pause_ev = GameSyncEvent::Frame {
            state_phase,
            tm_now,
            res_time,
            paused: true,
            touches: Vec::new(),
            judgements: Vec::new(),
        };
        if let Ok(mut g) = RECEIVER_SHARED
            .get_or_init(|| Mutex::new(ReceiverShared::default()))
            .lock()
        {
            g.game_events.push_back(pause_ev);
        }
    }
    true
}

/// Stops local playback on a remote subscriber (`PLR` / `PLD`) when `PLS` fails to reconnect within the grace window.
pub fn abort_receiver_for_studio_disconnect() {
    if let Ok(mut h) = ACTIVE_REMOTE_CHART_HASH.get_or_init(|| Mutex::new(None)).lock() {
        *h = None;
    }
    if let Ok(mut f) = LAST_REMOTE_FRAME.get_or_init(|| Mutex::new(None)).lock() {
        *f = None;
    }
    ENDING_ACTION.store(0, Ordering::SeqCst);
    crate::track_window::clear_active_chart();
    crate::smtc::stop();
    if let Ok(mut g) = RECEIVER_SHARED
        .get_or_init(|| Mutex::new(ReceiverShared::default()))
        .lock()
    {
        g.pending_launch = None;
        g.transfer_progress = None;
        g.game_events.push_back(GameSyncEvent::ChartEnd);
    }
}

pub fn take_chart_end_signal() -> bool {
    if !receiver_enabled() {
        return false;
    }
    let Some(shared) = RECEIVER_SHARED.get() else {
        return false;
    };
    let Ok(mut g) = shared.lock() else {
        return false;
    };
    if g.game_events.iter().any(|e| matches!(e, GameSyncEvent::ChartEnd)) {
        g.game_events.clear();
        true
    } else {
        false
    }
}

pub(super) fn local_lan_ip() -> String {
    #[cfg(all(windows, feature = "server"))]
    {
        if let Ok(adapters) = ipconfig::get_adapters() {
            for adapter in adapters {
                if is_ignored_adapter(adapter.friendly_name(), adapter.description()) {
                    continue;
                }
                for ip in adapter.ip_addresses() {
                    if let IpAddr::V4(v4) = ip {
                        if is_private_lan_ipv4(*v4) {
                            return v4.to_string();
                        }
                    }
                }
            }
        }
    }
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| match a.ip() {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => v6.to_string(),
        })
        .unwrap_or_else(|_| "0.0.0.0".to_string())
}

pub fn toggle_main_stream_hotkey() {
    update_virtual_cam_config(|c| c.enabled = !c.enabled);
    if get_virtual_cam_config().enabled {
        copy_text_to_clipboard(VCAM_UDP_URL);
        push_toast("已复制媒体源 (主画面推流已开启)", ToastKind::Ok);
    } else {
        push_toast("主画面推流已关闭", ToastKind::Info);
    }
}

pub fn toggle_tap_stream_hotkey() {
    if crate::track_window::toggle_stream() {
        copy_text_to_clipboard(TAP_STREAM_UDP_URL);
        push_toast("已复制媒体源 (Tap 推流已开启)", ToastKind::Ok);
    } else {
        push_toast("Tap 推流已关闭", ToastKind::Info);
    }
}

pub fn toggle_tap_window_hotkey() {
    crate::track_window::toggle_window();
    if crate::track_window::is_open() {
        push_toast("Track 窗口已开启", ToastKind::Info);
    } else {
        push_toast("Track 窗口已关闭", ToastKind::Info);
    }
}

