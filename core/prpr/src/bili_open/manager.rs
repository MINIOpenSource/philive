//! Global Bilibili Open Platform session manager and background lifecycle worker.

#[allow(unused_imports)]
use super::*;

// ==================== CONTROLLER & GLOBAL STATE ====================

pub(super) struct BiliManager {
    pub(super) config: BiliOpenConfig,
    pub(super) status: BiliOpenStatusSnapshot,
    pub(super) stop_tx: Option<watch::Sender<bool>>,
    pub(super) active_session: Option<(BiliOpenConfig, String)>,
}

pub(super) static MANAGER: OnceCell<Mutex<BiliManager>> = OnceCell::new();
pub(super) static MSG_COUNTER: AtomicU64 = AtomicU64::new(0);
pub(super) static REMOTE_STATUS: OnceCell<Mutex<Option<BiliOpenStatusSnapshot>>> = OnceCell::new();

pub(super) fn manager() -> &'static Mutex<BiliManager> {
    MANAGER.get_or_init(|| {
        let cfg = load_config_from_disk_and_env();
        let status = BiliOpenStatusSnapshot {
            state: BiliConnState::Disconnected,
            app_id: cfg.app_id,
            has_code: !cfg.code.trim().is_empty(),
            code_masked: mask_code(&cfg.code),
            access_key_id: cfg.access_key_id.clone(),
            has_secret: !cfg.access_key_secret.trim().is_empty(),
            relay_url: cfg.relay_url.clone(),
            ..Default::default()
        };
        Mutex::new(BiliManager {
            config: cfg,
            status,
            stop_tx: None,
            active_session: None,
        })
    })
}

pub(super) fn remote_status_cell() -> &'static Mutex<Option<BiliOpenStatusSnapshot>> {
    REMOTE_STATUS.get_or_init(|| Mutex::new(None))
}

pub fn get_config() -> BiliOpenConfig {
    manager()
        .lock()
        .map(|g| g.config.clone())
        .unwrap_or_default()
}

pub fn status_snapshot() -> BiliOpenStatusSnapshot {
    if crate::mirror::is_remote_studio_subscriber() {
        if let Ok(g) = remote_status_cell().lock() {
            if let Some(ref snap) = *g {
                return snap.clone();
            }
        }
    }
    if let Ok(mut g) = manager().lock() {
        g.status.msg_count = MSG_COUNTER.load(Ordering::Relaxed);
        g.status.clone()
    } else {
        BiliOpenStatusSnapshot::default()
    }
}

pub fn apply_remote_status(snap: BiliOpenStatusSnapshot) {
    if let Ok(mut g) = remote_status_cell().lock() {
        *g = Some(snap);
    }
}

pub fn update_credentials(
    app_id: Option<i64>,
    code: Option<String>,
    access_key_id: Option<String>,
    access_key_secret: Option<String>,
    relay_url: Option<String>,
) {
    if let Ok(mut g) = manager().lock() {
        if let Some(id) = app_id {
            g.config.app_id = id.max(0);
        }
        if let Some(c) = code {
            g.config.code = c.trim().to_string();
        }
        if let Some(kid) = access_key_id {
            g.config.access_key_id = kid.trim().to_string();
        }
        if let Some(ksec) = access_key_secret {
            g.config.access_key_secret = ksec.trim().to_string();
        }
        if let Some(rurl) = relay_url {
            g.config.relay_url = rurl.trim().trim_end_matches('/').to_string();
        }
        g.status.app_id = g.config.app_id;
        g.status.has_code = !g.config.code.trim().is_empty();
        g.status.code_masked = mask_code(&g.config.code);
        g.status.access_key_id = g.config.access_key_id.clone();
        g.status.has_secret = !g.config.access_key_secret.trim().is_empty();
        g.status.relay_url = g.config.relay_url.clone();
        save_config_to_disk(&g.config);
    }
}

/// Starts a Bilibili Live Open Platform interactive session in a background thread.
pub fn start_connection() {
    let (cfg, stop_rx) = {
        let Ok(mut g) = manager().lock() else {
            return;
        };
        if let Some(prev_tx) = g.stop_tx.take() {
            let _ = prev_tx.send(true);
        }
        if g.config.relay_url.trim().is_empty() {
            if g.config.app_id <= 0 {
                g.status.state = BiliConnState::Error;
                g.status.last_error = Some("直连模式请先填写项目 App ID".to_string());
                crate::mirror::push_director_toast("B站互动玩法: 请先在高级设置填写 App ID", crate::mirror::ToastKind::Warn);
                return;
            }
            if g.config.access_key_id.trim().is_empty() || g.config.access_key_secret.trim().is_empty() {
                g.status.state = BiliConnState::Error;
                g.status.last_error = Some("直连模式请在高级设置填写 AccessKey ID 与 Secret".to_string());
                crate::mirror::push_director_toast("B站互动玩法: 直连模式缺少 AccessKey 凭据", crate::mirror::ToastKind::Warn);
                return;
            }
        }
        if g.config.code.trim().is_empty() {
            g.status.state = BiliConnState::Error;
            g.status.last_error = Some("请先填写主播身份码".to_string());
            crate::mirror::push_director_toast("B站互动玩法: 请先填写主播身份码", crate::mirror::ToastKind::Warn);
            return;
        }
        let (tx, rx) = watch::channel(false);
        g.stop_tx = Some(tx);
        g.status.state = BiliConnState::Connecting;
        g.status.last_error = None;
        g.status.game_id.clear();
        (g.config.clone(), rx)
    };

    let _ = std::thread::Builder::new()
        .name("philive-bili-open".to_string())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(run_session_loop(cfg, stop_rx));
        });
}

/// Signals the active Bilibili Open Platform session to disconnect and call `/v2/app/end`.
pub fn stop_connection() {
    if let Ok(mut g) = manager().lock() {
        if let Some(tx) = g.stop_tx.take() {
            let _ = tx.send(true);
        }
        if g.status.state == BiliConnState::Connecting || g.status.state == BiliConnState::Connected {
            g.status.state = BiliConnState::Disconnected;
        }
        g.status.game_id.clear();
    }
}

/// Best-effort synchronous `/v2/app/end` on process exit.
pub fn shutdown_blocking() {
    let session = {
        let Ok(mut g) = manager().lock() else {
            return;
        };
        if let Some(tx) = g.stop_tx.take() {
            let _ = tx.send(true);
        }
        g.status.state = BiliConnState::Disconnected;
        g.active_session.take()
    };
    if let Some((cfg, game_id)) = session {
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            let _ = rt.block_on(async move {
                if let Ok(http) = build_http_client() {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        api_end(&http, &cfg, &game_id),
                    )
                    .await;
                }
            });
        }
    }
}

pub(super) async fn run_session_loop(cfg: BiliOpenConfig, mut stop_rx: watch::Receiver<bool>) {
    let http = match build_http_client() {
        Ok(c) => c,
        Err(e) => {
            set_error_state(format!("初始化 HTTP 客户端失败: {e}"));
            return;
        }
    };

    let start_data = match api_start(&http, &cfg).await {
        Ok(d) => d,
        Err(e) => {
            let msg = e.to_string();
            warn!("Bilibili Open Platform /v2/app/start failed: {msg}");
            set_error_state(msg.clone());
            crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Warn);
            return;
        }
    };

    let game_id = start_data.game_info.game_id.clone();
    let room_id = start_data.anchor_info.room_id;
    let anchor_uname = start_data.anchor_info.uname.clone();
    let auth_body = start_data.websocket_info.auth_body.clone();
    let wss_links = start_data.websocket_info.wss_link.clone();

    if wss_links.is_empty() {
        let _ = api_end(&http, &cfg, &game_id).await;
        set_error_state("B站未返回有效的 wss_link".to_string());
        return;
    }

    {
        if let Ok(mut g) = manager().lock() {
            g.status.room_id = room_id;
            g.status.anchor_uname = anchor_uname.clone();
            g.status.game_id = game_id.clone();
            g.active_session = Some((cfg.clone(), game_id.clone()));
        }
    }

    info!(
        "Bilibili Open Platform session started: game_id={game_id}, room_id={room_id}, anchor={anchor_uname}"
    );

    // Spawn 20s HTTP /v2/app/heartbeat keep-alive task
    let hb_http = http.clone();
    let hb_cfg = cfg.clone();
    let hb_game_id = game_id.clone();
    let (hb_dead_tx, mut hb_dead_rx) = watch::channel(false);
    let mut hb_stop_rx = stop_rx.clone();
    let hb_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(HEARTBEAT_HTTP_INTERVAL_SECS));
        ticker.tick().await; // skip immediate first tick
        let mut consecutive_fail = 0u32;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match api_heartbeat(&hb_http, &hb_cfg, &hb_game_id).await {
                        Ok(()) => {
                            consecutive_fail = 0;
                        }
                        Err(e) => {
                            consecutive_fail += 1;
                            warn!("Bilibili /v2/app/heartbeat failed ({consecutive_fail}): {e}");
                            if consecutive_fail >= 3 {
                                let _ = hb_dead_tx.send(true);
                                break;
                            }
                        }
                    }
                }
                _ = hb_stop_rx.changed() => {
                    if *hb_stop_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // WebSocket connection + auto-reconnect loop while `game_id` is alive
    let mut link_idx = 0usize;
    let mut interaction_ended = false;
    loop {
        if *stop_rx.borrow() || *hb_dead_rx.borrow() || interaction_ended {
            break;
        }
        let ws_url = &wss_links[link_idx % wss_links.len()];
        link_idx = link_idx.wrapping_add(1);

        match run_ws_once(ws_url, &auth_body, &mut stop_rx, &mut hb_dead_rx, &mut interaction_ended).await {
            Ok(()) => {
                if *stop_rx.borrow() || *hb_dead_rx.borrow() || interaction_ended {
                    break;
                }
                warn!("Bilibili Open Platform WS closed unexpectedly, reconnecting in 3s...");
            }
            Err(e) => {
                warn!("Bilibili Open Platform WS error: {e}, reconnecting in 3s...");
                if let Ok(mut g) = manager().lock() {
                    g.status.last_error = Some(e.to_string());
                }
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
            _ = stop_rx.changed() => { break; }
            _ = hb_dead_rx.changed() => { break; }
        }
    }

    hb_handle.abort();

    // Always call POST /v2/app/end on exit
    if !interaction_ended {
        if let Err(e) = api_end(&http, &cfg, &game_id).await {
            warn!("Bilibili /v2/app/end failed: {e}");
        } else {
            info!("Bilibili Open Platform session ended cleanly: game_id={game_id}");
        }
    }

    if let Ok(mut g) = manager().lock() {
        g.active_session = None;
        g.status.game_id.clear();
        if *hb_dead_rx.borrow() {
            g.status.state = BiliConnState::Error;
            g.status.last_error = Some("项目心跳连续失败，场次已断开".to_string());
            crate::mirror::push_director_toast("B站互动玩法心跳超时已断开", crate::mirror::ToastKind::Warn);
        } else {
            g.status.state = BiliConnState::Disconnected;
            if interaction_ended {
                crate::mirror::push_director_toast("B站互动场次已结束", crate::mirror::ToastKind::Info);
            }
        }
    }
}

pub(super) async fn run_ws_once(
    ws_url: &str,
    auth_body: &str,
    stop_rx: &mut watch::Receiver<bool>,
    hb_dead_rx: &mut watch::Receiver<bool>,
    interaction_ended: &mut bool,
) -> Result<()> {
    let mut ws = WsConn::connect(ws_url).await?;

    // Send OP_AUTH (7) with auth_body
    let auth_pkt = encode_bili_packet(OP_AUTH, PROTO_PLAIN_JSON, 0, auth_body.as_bytes());
    ws.send_binary(&auth_pkt).await?;

    let mut ws_hb = tokio::time::interval(Duration::from_secs(HEARTBEAT_WS_INTERVAL_SECS));
    ws_hb.tick().await;
    let mut seq = 1u32;

    loop {
        tokio::select! {
            _ = stop_rx.changed() => {
                if *stop_rx.borrow() {
                    ws.send_close().await;
                    return Ok(());
                }
            }
            _ = hb_dead_rx.changed() => {
                if *hb_dead_rx.borrow() {
                    ws.send_close().await;
                    return Ok(());
                }
            }
            _ = ws_hb.tick() => {
                let hb_pkt = encode_bili_packet(OP_HEARTBEAT, PROTO_PLAIN_JSON, seq, b"[object Object]");
                seq = seq.wrapping_add(1);
                ws.send_binary(&hb_pkt).await?;
            }
            msg = ws.read_message() => {
                let Some(frame) = msg? else {
                    return Ok(());
                };
                let packets = decode_bili_packets(&frame)?;
                for pkt in packets {
                    match pkt.op {
                        OP_AUTH_REPLY => {
                            let ok = serde_json::from_slice::<serde_json::Value>(&pkt.body)
                                .ok()
                                .and_then(|v| v.get("code").and_then(|c| c.as_i64()))
                                .unwrap_or(0) == 0;
                            if !ok {
                                bail!("B站长连鉴权失败: {}", String::from_utf8_lossy(&pkt.body));
                            }
                            if let Ok(mut g) = manager().lock() {
                                g.status.state = BiliConnState::Connected;
                                g.status.last_error = None;
                                let msg = if !g.status.anchor_uname.is_empty() {
                                    format!("已连接 B站直播间 #{} ({})", g.status.room_id, g.status.anchor_uname)
                                } else {
                                    format!("已连接 B站直播间 #{}", g.status.room_id)
                                };
                                crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Ok);
                            }
                        }
                        OP_HEARTBEAT_REPLY => {}
                        OP_SEND_SMS_REPLY => {
                            if let Ok(text) = std::str::from_utf8(&pkt.body) {
                                match ingest_open_platform_json(text, interaction_ended) {
                                    Ok(true) => {
                                        MSG_COUNTER.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Ok(false) => {}
                                    Err(e) => {
                                        warn!("Failed to parse Bilibili Open Platform cmd: {e}");
                                    }
                                }
                                if *interaction_ended {
                                    ws.send_close().await;
                                    return Ok(());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

pub(super) fn set_error_state(err: String) {
    if let Ok(mut g) = manager().lock() {
        g.status.state = BiliConnState::Error;
        g.status.last_error = Some(err);
    }
}

