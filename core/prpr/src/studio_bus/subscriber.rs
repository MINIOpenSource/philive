//! PLR / PLD Studio Bus subscriber client and LAN auto-discovery.

#[allow(unused_imports)]
use super::*;

// ==================== PLR / PLD SUBSCRIBER CLIENT ====================

pub(super) struct SubscriberClientState {
    pub(super) target_host: Mutex<Option<String>>,
    pub(super) reconnect_req: AtomicBool,
    pub(super) connected_server: Mutex<Option<String>>,
    pub(super) server_plr_count: AtomicUsize,
    pub(super) server_pld_count: AtomicUsize,
    pub(super) out_tx: SyncSender<SubToHostMsg>,
}

pub(super) static SUB_CLIENT: OnceCell<Arc<SubscriberClientState>> = OnceCell::new();

pub(super) fn parse_studio_addr(raw: &str) -> Option<SocketAddr> {
    let s = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(a) = s.parse::<SocketAddr>() {
        return Some(a);
    }
    format!("{s}:{STUDIO_BUS_PORT}").parse::<SocketAddr>().ok()
}

pub(super) fn sanitize_rel(rel: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in std::path::Path::new(rel).components() {
        if let std::path::Component::Normal(s) = comp {
            out.push(s);
        } else {
            return None;
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

pub(super) fn discover_pls_on_lan() -> Option<SocketAddr> {
    let udp = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = udp.set_broadcast(true);
    let _ = udp.set_read_timeout(Some(Duration::from_millis(180)));
    let _ = udp.send_to(
        STUDIO_DISCOVER_MAGIC,
        SocketAddr::from(([255, 255, 255, 255], STUDIO_DISCOVERY_PORT)),
    );
    for (_, ip_str) in crate::mirror::list_valid_lan_ips() {
        if let Ok(IpAddr::V4(v4)) = ip_str.parse::<IpAddr>() {
            let oct = v4.octets();
            let bcast = SocketAddr::from(([oct[0], oct[1], oct[2], 255], STUDIO_DISCOVERY_PORT));
            let _ = udp.send_to(STUDIO_DISCOVER_MAGIC, bcast);
        }
    }
    let mut buf = [0u8; 128];
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        if let Ok((n, src)) = udp.recv_from(&mut buf) {
            if let Ok(txt) = std::str::from_utf8(&buf[..n]) {
                if let Some(p_str) = txt.strip_prefix(STUDIO_DISCOVER_REPLY_PREFIX) {
                    if let Ok(port) = p_str.trim().parse::<u16>() {
                        return Some(SocketAddr::new(src.ip(), port));
                    }
                }
            }
        } else {
            break;
        }
    }
    None
}

pub fn start_studio_subscriber(role: StudioNodeRole, target_override: Option<String>) {
    crate::mirror::set_studio_node_role(role);
    let _ = SUB_CLIENT.get_or_init(|| {
        let (out_tx, out_rx) = mpsc::sync_channel::<SubToHostMsg>(256);
        let state = Arc::new(SubscriberClientState {
            target_host: Mutex::new(target_override),
            reconnect_req: AtomicBool::new(false),
            connected_server: Mutex::new(None),
            server_plr_count: AtomicUsize::new(0),
            server_pld_count: AtomicUsize::new(0),
            out_tx,
        });
        let worker_state = Arc::clone(&state);
        thread::Builder::new()
            .name("philive-studio-subscriber".to_string())
            .spawn(move || run_subscriber_worker(role, worker_state, out_rx))
            .ok();
        state
    });
}

pub fn set_studio_target_server(target: Option<String>) {
    if let Some(st) = SUB_CLIENT.get() {
        let clean = target
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Ok(mut g) = st.target_host.lock() {
            *g = clean;
        }
        st.reconnect_req.store(true, Ordering::SeqCst);
    }
}

pub fn get_studio_target_server() -> Option<String> {
    SUB_CLIENT
        .get()
        .and_then(|st| st.target_host.lock().ok().and_then(|g| g.clone()))
}

pub fn connected_pls_endpoint() -> Option<String> {
    SUB_CLIENT
        .get()
        .and_then(|st| st.connected_server.lock().ok().and_then(|g| g.clone()))
}

pub fn remote_studio_counts() -> (usize, usize) {
    if let Some(st) = SUB_CLIENT.get() {
        (
            st.server_plr_count.load(Ordering::Relaxed),
            st.server_pld_count.load(Ordering::Relaxed),
        )
    } else {
        connected_studio_counts()
    }
}

pub fn send_or_execute_studio_command(cmd: StudioCommand) {
    if crate::mirror::is_remote_studio_subscriber() {
        if let Some(st) = SUB_CLIENT.get() {
            let _ = st.out_tx.try_send(SubToHostMsg::Command(cmd));
        }
    } else {
        execute_studio_command_locally(cmd);
    }
}

pub fn notify_subscriber_chart_ready() {
    if crate::mirror::studio_node_role() == StudioNodeRole::Renderer {
        if let Some(st) = SUB_CLIENT.get() {
            let _ = st.out_tx.try_send(SubToHostMsg::ChartReady);
        }
    }
}

pub(super) fn run_subscriber_worker(
    role: StudioNodeRole,
    state: Arc<SubscriberClientState>,
    out_rx: mpsc::Receiver<SubToHostMsg>,
) {
    let cache_root = local_subscriber_chart_cache_root();
    let mut pending_launch: Option<(String, crate::info::ChartInfo, crate::config::Config)> = None;
    let mut rx_chart_hash: Option<String> = None;
    let mut rx_expected_files = 0usize;
    let mut rx_done_files = 0usize;
    let mut disconnected_in_game_since: Option<Instant> = None;

    loop {
        state.reconnect_req.store(false, Ordering::SeqCst);
        if let Some(since) = disconnected_in_game_since {
            let grace_ms = crate::mirror::normal_disconnect_grace_ms();
            if since.elapsed() >= Duration::from_millis(grace_ms) {
                disconnected_in_game_since = None;
                crate::mirror::abort_receiver_for_studio_disconnect();
                crate::mirror::push_director_toast(
                    "与 PLS 重连超时，已停止播放",
                    ToastKind::Warn,
                );
            }
        }
        let manual = state
            .target_host
            .lock()
            .ok()
            .and_then(|g| g.as_deref().and_then(parse_studio_addr));

        let stream_opt = if let Some(addr) = manual {
            TcpStream::connect_timeout(&addr, Duration::from_millis(600))
                .ok()
                .map(|s| (s, addr))
        } else {
            let local = SocketAddr::from(([127, 0, 0, 1], STUDIO_BUS_PORT));
            TcpStream::connect_timeout(&local, Duration::from_millis(220))
                .ok()
                .map(|s| (s, local))
                .or_else(|| {
                    discover_pls_on_lan().and_then(|addr| {
                        TcpStream::connect_timeout(&addr, Duration::from_millis(500))
                            .ok()
                            .map(|s| (s, addr))
                    })
                })
        };

        let Some((mut stream, peer_addr)) = stream_opt else {
            while out_rx.try_recv().is_ok() {}
            thread::sleep(Duration::from_millis(450));
            continue;
        };

        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(6)));
        let auth_role = match role {
            StudioNodeRole::Renderer => crate::auth::AuthRole::Renderer,
            StudioNodeRole::Client => crate::auth::AuthRole::Client,
            StudioNodeRole::Dashboard | StudioNodeRole::Server | StudioNodeRole::Monolithic => {
                crate::auth::AuthRole::Dashboard
            }
        };
        let auth = crate::auth::build_proof(auth_role, auth_role.as_str());
        if write_json(&mut stream, &SubToHostMsg::Hello { role, auth }).is_err() {
            thread::sleep(Duration::from_millis(350));
            continue;
        }
        let _ = stream.flush();

        if let Ok(mut g) = state.connected_server.lock() {
            *g = Some(peer_addr.to_string());
        }
        if disconnected_in_game_since.take().is_some() {
            crate::mirror::push_director_toast(
                format!("已恢复 PLS 连接: {peer_addr}"),
                ToastKind::Ok,
            );
        }

        let mut last_rx = Instant::now();
        let mut last_tx = Instant::now();

        loop {
            if state.reconnect_req.swap(false, Ordering::SeqCst) {
                break;
            }
            while let Ok(out_msg) = out_rx.try_recv() {
                if write_json(&mut stream, &out_msg).is_err() {
                    break;
                }
                let _ = stream.flush();
                last_tx = Instant::now();
            }
            if last_tx.elapsed() >= Duration::from_millis(500) {
                if write_json(&mut stream, &SubToHostMsg::Ping).is_err() {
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
                    let Ok(msg) = serde_json::from_slice::<HostToSubMsg>(&buf) else {
                        continue;
                    };
                    match msg {
                        HostToSubMsg::HelloAck {
                            plr_count,
                            pld_count,
                        } => {
                            state.server_plr_count.store(plr_count, Ordering::Relaxed);
                            state.server_pld_count.store(pld_count, Ordering::Relaxed);
                        }
                        HostToSubMsg::AuthRejected { reason } => {
                            tracing::warn!("PLS StudioBus 鉴权被拒绝: {reason}");
                            crate::mirror::push_director_toast(
                                format!("PLS 鉴权失败: {reason}"),
                                ToastKind::Warn,
                            );
                            break;
                        }
                        HostToSubMsg::Ping => {}
                        HostToSubMsg::Snapshot {
                            snap,
                            plr_count,
                            pld_count,
                        } => {
                            state.server_plr_count.store(plr_count, Ordering::Relaxed);
                            state.server_pld_count.store(pld_count, Ordering::Relaxed);
                            apply_remote_studio_snapshot(snap);
                        }
                        HostToSubMsg::Event(ev) => match ev {
                            StudioBusEvent::LaunchChart {
                                chart_hash,
                                info,
                                config,
                            } => {
                                if !is_safe_chart_hash(&chart_hash) {
                                    tracing::warn!("StudioBus subscriber rejected unsafe LaunchChart hash");
                                    continue;
                                }
                                let local_dir = cache_root.join(&chart_hash);
                                if local_dir.join(".complete").exists() || local_dir.join("info.yml").exists() {
                                    apply_remote_studio_event(
                                        StudioBusEvent::LaunchChart {
                                            chart_hash,
                                            info,
                                            config,
                                        },
                                        Some(local_dir),
                                    );
                                } else {
                                    pending_launch = Some((chart_hash.clone(), info, config));
                                    let _ = write_json(
                                        &mut stream,
                                        &SubToHostMsg::RequestChartFiles { chart_hash },
                                    );
                                    let _ = stream.flush();
                                    last_tx = Instant::now();
                                }
                            }
                            other => {
                                apply_remote_studio_event(other, None);
                            }
                        },
                        HostToSubMsg::ChartFilesBegin {
                            chart_hash,
                            total_files,
                        } => {
                            if !is_safe_chart_hash(&chart_hash) || total_files > 4096 {
                                rx_chart_hash = None;
                                continue;
                            }
                            let dst_dir = cache_root.join(&chart_hash);
                            let _ = std::fs::remove_dir_all(&dst_dir);
                            let _ = std::fs::create_dir_all(&dst_dir);
                            rx_chart_hash = Some(chart_hash);
                            rx_expected_files = total_files;
                            rx_done_files = 0;
                        }
                        HostToSubMsg::ChartFileHeader { rel_path, size } => {
                            if size > 256 * 1024 * 1024 {
                                break;
                            }
                            let Ok((btag, data)) =
                                read_frame_blocking_wire(&mut stream, Duration::from_secs(20))
                            else {
                                break;
                            };
                            if btag != TAG_BIN || data.len() as u64 != size {
                                break;
                            }
                            if let Some(ref ch) = rx_chart_hash {
                                if let Some(clean) = sanitize_rel(&rel_path) {
                                    let out_p = cache_root.join(ch).join(clean);
                                    if let Some(parent) = out_p.parent() {
                                        let _ = std::fs::create_dir_all(parent);
                                    }
                                    let _ = std::fs::write(out_p, &data);
                                }
                                rx_done_files += 1;
                            }
                        }
                        HostToSubMsg::ChartFilesCommit { chart_hash } => {
                            if is_safe_chart_hash(&chart_hash)
                                && rx_chart_hash.as_deref() == Some(chart_hash.as_str())
                                && rx_done_files == rx_expected_files
                            {
                                let dst_dir = cache_root.join(&chart_hash);
                                let _ = std::fs::write(dst_dir.join(".complete"), b"ok");
                                if let Some((ph, info, config)) = pending_launch.take() {
                                    if ph == chart_hash {
                                        apply_remote_studio_event(
                                            StudioBusEvent::LaunchChart {
                                                chart_hash,
                                                info,
                                                config,
                                            },
                                            Some(dst_dir),
                                        );
                                    }
                                }
                            }
                            rx_chart_hash = None;
                        }
                        HostToSubMsg::ChartFilesMissing { .. } => {
                            pending_launch = None;
                            rx_chart_hash = None;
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

        if let Some(ch) = rx_chart_hash.take() {
            let _ = std::fs::remove_dir_all(cache_root.join(ch));
        }
        if let Ok(mut g) = state.connected_server.lock() {
            *g = None;
        }
        if crate::mirror::pause_receiver_for_studio_disconnect() && disconnected_in_game_since.is_none() {
            disconnected_in_game_since = Some(Instant::now());
            crate::mirror::push_director_toast(
                "与 PLS 断开连接，已暂停等待重连...",
                ToastKind::Warn,
            );
        }
        thread::sleep(Duration::from_millis(250));
    }
}
