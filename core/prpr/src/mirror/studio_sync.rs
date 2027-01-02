//! Studio bus state snapshot, event hooks, and remote snapshot/event application.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct StudioStateSnapshot {
    pub tournament_mode: bool,
    pub judge_mode: u8,
    pub round_playing: bool,
    pub in_settlement: bool,
    pub paused: bool,
    pub paused_elapsed_ms: i64,
    pub delay_ms: u64,
    /// `None` if not started; `Some(delta_ms)` where `target_local_ms = mono_ms() + delta_ms`
    /// (`delta_ms` negative means already started `-delta_ms` ago)
    pub sync_start_delta_ms: Option<i64>,
    pub paused_acc_ms: u64,
    pub active_slot: u8,
    pub hub_clients: Vec<ClientSessionInfo>,
    pub tournament_chart_name: Option<String>,
    pub tournament_briefing: Option<TournamentChartBriefing>,
    pub match_summary: crate::tournament::MatchSeriesSummary,
    pub pool: Vec<crate::tournament::TournamentPoolEntry>,
    pub connected_peer: Option<String>,
    pub peer_status: Option<String>,
    pub peer_status_tag: Option<String>,
    pub peer_chart_preview: Option<PeerChartPreview>,
    pub peer_screen_size: (u32, u32),
    pub transfer_progress: Option<(String, u64, u64)>,
    pub audio_offload: bool,
    pub shader_enabled: bool,
    #[serde(default)]
    pub host_respack_mode: u8,
    pub lan_ip: String,
    pub valid_ips: Vec<(String, String)>,
    pub meta_feed: crate::meta_window::MetaFeedSnapshot,
    #[cfg(feature = "server")]
    #[serde(default)]
    pub bili_open: Option<crate::bili_open::BiliOpenStatusSnapshot>,
    pub preview_cover_ver: u64,
    #[serde(default)]
    pub broadcast_layout: Option<(u32, u32, f32, f32)>,
    #[serde(default)]
    pub broadcast_arrangement: u8,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum StudioBusEvent {
    LaunchChart {
        chart_hash: String,
        info: ChartInfo,
        config: Config,
    },
    NormalGameEvent(GameSyncEvent),
    TournamentFrame {
        slot: u8,
        res_time: f64,
        touches: Vec<(f32, f32)>,
        judgements: Vec<MirrorJudgeEvent>,
    },
    EndingAction(u8),
    PreviewCoverBytes {
        ver: u64,
        bytes: Option<Vec<u8>>,
    },
    DirectorToast {
        msg: String,
        kind: ToastKind,
    },
}

pub(super) static STUDIO_BUS_HOOK: OnceCell<Mutex<Option<Box<dyn Fn(StudioBusEvent) + Send + Sync>>>> =
    OnceCell::new();
pub(super) static REMOTE_STUDIO_LAN_IP: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static REMOTE_STUDIO_VALID_IPS: OnceCell<Mutex<Option<Vec<(String, String)>>>> = OnceCell::new();
pub(super) static REMOTE_TOURNAMENT_CHART_NAME: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static LAST_PREVIEW_COVER_BYTES: OnceCell<Mutex<(u64, Option<Vec<u8>>)>> = OnceCell::new();
pub(super) static ACTIVE_STUDIO_LAUNCH: OnceCell<Mutex<Option<(String, ChartInfo, Config)>>> = OnceCell::new();
pub(super) static ACTIVE_REMOTE_CHART_HASH: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static LAST_REMOTE_FRAME: OnceCell<Mutex<Option<(u8, f64, f64)>>> = OnceCell::new();

pub fn register_studio_bus_hook(hook: impl Fn(StudioBusEvent) + Send + Sync + 'static) {
    let cell = STUDIO_BUS_HOOK.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(Box::new(hook));
    }
}

pub(crate) fn dispatch_studio_bus_event_unfiltered(ev: StudioBusEvent) {
    match &ev {
        StudioBusEvent::LaunchChart {
            chart_hash,
            info,
            config,
        } => {
            ENDING_ACTION.store(0, Ordering::SeqCst);
            if let Ok(mut g) = ACTIVE_STUDIO_LAUNCH.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some((chart_hash.clone(), info.clone(), config.clone()));
            }
        }
        StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd) => {
            if let Ok(mut g) = ACTIVE_STUDIO_LAUNCH.get_or_init(|| Mutex::new(None)).lock() {
                *g = None;
            }
        }
        StudioBusEvent::PreviewCoverBytes { ver, bytes } => {
            if let Ok(mut g) = LAST_PREVIEW_COVER_BYTES
                .get_or_init(|| Mutex::new((0, None)))
                .lock()
            {
                *g = (*ver, bytes.clone());
            }
        }
        _ => {}
    }
    if let Some(cell) = STUDIO_BUS_HOOK.get() {
        if let Ok(g) = cell.lock() {
            if let Some(ref f) = *g {
                f(ev);
            }
        }
    }
}

pub(crate) fn emit_studio_bus_event(ev: StudioBusEvent) {
    if is_remote_studio_subscriber() {
        return;
    }
    dispatch_studio_bus_event_unfiltered(ev);
}

pub fn current_studio_active_launch() -> Option<(String, ChartInfo, Config)> {
    ACTIVE_STUDIO_LAUNCH
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn current_preview_cover_bytes() -> (u64, Option<Vec<u8>>) {
    LAST_PREVIEW_COVER_BYTES
        .get()
        .and_then(|c| c.lock().ok().map(|g| g.clone()))
        .unwrap_or((0, None))
}

pub fn mirror_chart_cache_dir_for_hash(chart_hash: &str) -> Option<PathBuf> {
    if chart_hash.is_empty()
        || chart_hash.len() > 128
        || !chart_hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let dir = mirror_cache_root().join(chart_hash);
    if dir.join(".complete").exists() || dir.join("info.yml").exists() {
        return Some(dir);
    }
    if let Some(entry) = crate::tournament::get_pool_entry(chart_hash) {
        if entry.chart_dir.exists() {
            return Some(entry.chart_dir);
        }
    }
    None
}

pub fn local_subscriber_chart_cache_root() -> PathBuf {
    mirror_cache_root()
}

pub fn import_chart_zip_bytes_for_tournament(bytes: &[u8], to_pool: bool) -> Result<String> {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let chart_hash = hex::encode(&hasher.finalize()[..12]);
    let tmp = mirror_cache_root().join(format!("upload_{chart_hash}.pez"));
    std::fs::write(&tmp, bytes)?;
    let res = if to_pool {
        let n = host_tournament_import_pool_zips(vec![tmp.clone()])?;
        Ok(format!("{n}"))
    } else {
        host_tournament_select_chart_from_zip(tmp.clone())
    };
    let _ = std::fs::remove_file(&tmp);
    res
}

pub fn export_studio_state_snapshot() -> StudioStateSnapshot {
    let now = mono_ms();
    let target = SYNC_START_LOCAL_MS.load(Ordering::Relaxed);
    let sync_start_delta_ms = if target == 0 {
        None
    } else {
        Some(target as i64 - now as i64)
    };
    let transfer_progress = RECEIVER_SHARED
        .get()
        .and_then(|s| s.lock().ok().and_then(|g| g.transfer_progress.clone()));
    StudioStateSnapshot {
        tournament_mode: host_tournament_mode(),
        judge_mode: HOST_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed),
        round_playing: TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed),
        in_settlement: TOURNAMENT_IN_SETTLEMENT.load(Ordering::Relaxed),
        paused: HOST_TOURNAMENT_PAUSED.load(Ordering::Relaxed),
        paused_elapsed_ms: HOST_TOURNAMENT_PAUSED_ELAPSED_MS.load(Ordering::Relaxed),
        delay_ms: tournament_uniform_delay_ms(),
        sync_start_delta_ms,
        paused_acc_ms: HOST_TOURNAMENT_PAUSED_ACC_MS.load(Ordering::Relaxed),
        active_slot: get_active_hub_slot(),
        hub_clients: list_hub_clients(),
        tournament_chart_name: get_host_tournament_chart_name(),
        tournament_briefing: get_tournament_chart_briefing(),
        match_summary: crate::tournament::get_match_summary(),
        pool: crate::tournament::list_pool(),
        connected_peer: get_connected_peer(),
        peer_status: get_peer_status(),
        peer_status_tag: get_peer_status_tag(),
        peer_chart_preview: get_peer_chart_preview(),
        peer_screen_size: get_peer_screen_size(),
        transfer_progress,
        audio_offload: host_audio_offload(),
        shader_enabled: host_shader_enabled(),
        host_respack_mode: host_respack_mode(),
        lan_ip: local_lan_ip(),
        valid_ips: list_valid_lan_ips(),
        meta_feed: crate::meta_window::export_feed_snapshot(),
        #[cfg(feature = "server")]
        bili_open: Some(crate::bili_open::status_snapshot()),
        preview_cover_ver: PREVIEW_COVER_VER.load(Ordering::Relaxed),
        broadcast_layout: {
            #[cfg(feature = "server")]
            {
                let l = crate::spout_out::get_broadcast_layout();
                Some((l.comp_w, l.comp_h, l.plm_ratio, l.plt_ratio))
            }
            #[cfg(not(feature = "server"))]
            {
                None
            }
        },
        broadcast_arrangement: {
            #[cfg(feature = "server")]
            {
                crate::spout_out::get_broadcast_layout().arrangement.as_u8()
            }
            #[cfg(not(feature = "server"))]
            {
                0
            }
        },
    }
}

pub fn apply_remote_studio_snapshot(snap: StudioStateSnapshot) {
    let prev_tm = HOST_TOURNAMENT_MODE.swap(snap.tournament_mode, Ordering::SeqCst);
    let prev_playing = TOURNAMENT_ROUND_PLAYING.swap(snap.round_playing, Ordering::SeqCst);
    if prev_tm != snap.tournament_mode || (!prev_playing && snap.round_playing) {
        if let Ok(mut g) = hub_registry().lock() {
            g.timelines.clear();
        }
    }
    HOST_TOURNAMENT_JUDGE_MODE.store(snap.judge_mode, Ordering::SeqCst);
    TOURNAMENT_IN_SETTLEMENT.store(snap.in_settlement, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED.store(snap.paused, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ELAPSED_MS.store(snap.paused_elapsed_ms, Ordering::SeqCst);
    HOST_TOURNAMENT_DELAY_MS.store(snap.delay_ms.max(50), Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(snap.paused_acc_ms, Ordering::SeqCst);
    match snap.sync_start_delta_ms {
        None => SYNC_START_LOCAL_MS.store(0, Ordering::SeqCst),
        Some(delta) => {
            let local_target = (mono_ms() as i64 + delta).max(1) as u64;
            let cur = SYNC_START_LOCAL_MS.load(Ordering::Relaxed);
            if cur == 0 || (cur as i64 - local_target as i64).abs() > 25 {
                SYNC_START_LOCAL_MS.store(local_target, Ordering::SeqCst);
            }
        }
    }

    if let Ok(mut g) = hub_registry().lock() {
        g.active_slot = snap.active_slot;
        g.max_clients = if snap.tournament_mode { 16 } else { 1 };
        g.round_committed = snap.in_settlement;
        let mut next_map = std::collections::HashMap::new();
        for c in snap.hub_clients {
            next_map.insert(c.client_id.clone(), c);
        }
        g.sessions = next_map;
    }

    if let Ok(mut g) = REMOTE_TOURNAMENT_CHART_NAME.get_or_init(|| Mutex::new(None)).lock() {
        *g = snap.tournament_chart_name;
    }
    if let Ok(mut g) = TOURNAMENT_CHART_BRIEFING.get_or_init(|| Mutex::new(None)).lock() {
        if let Some(ref b) = snap.tournament_briefing {
            HOST_TOURNAMENT_TOTAL_NOTES.store(b.total_notes, Ordering::SeqCst);
        }
        *g = snap.tournament_briefing;
    }
    crate::tournament::apply_remote_studio_tournament_state(&snap.match_summary, snap.pool);

    if let Ok(mut g) = CONNECTED_PEER.get_or_init(|| Mutex::new(None)).lock() {
        *g = snap.connected_peer;
    }
    set_peer_status(snap.peer_status);
    set_peer_status_tag(snap.peer_status_tag);
    set_peer_chart_preview(snap.peer_chart_preview);
    set_peer_screen_size(snap.peer_screen_size.0, snap.peer_screen_size.1);
    HOST_AUDIO_OFFLOAD.store(snap.audio_offload, Ordering::SeqCst);
    HOST_ENABLE_SHADER.store(snap.shader_enabled, Ordering::SeqCst);
    HOST_RESPACK_MODE.store(snap.host_respack_mode % 3, Ordering::SeqCst);

    if let Ok(mut g) = REMOTE_STUDIO_LAN_IP.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(snap.lan_ip);
    }
    if let Ok(mut g) = REMOTE_STUDIO_VALID_IPS.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(snap.valid_ips);
    }
    if let Ok(mut g) = RECEIVER_SHARED
        .get_or_init(|| Mutex::new(ReceiverShared::default()))
        .lock()
    {
        g.transfer_progress = snap.transfer_progress;
    }
    crate::meta_window::apply_feed_snapshot(snap.meta_feed);
    #[cfg(feature = "server")]
    if let Some(bili) = snap.bili_open {
        crate::bili_open::apply_remote_status(bili);
    }
    #[cfg(feature = "server")]
    if !crate::spout_out::is_local_layout_edit_active() {
        if let Some((cw, ch, pm, pt)) = snap.broadcast_layout {
            crate::spout_out::set_broadcast_size(cw, ch);
            crate::spout_out::set_broadcast_ratios(pm, pt);
            crate::spout_out::set_broadcast_arrangement(
                crate::spout_out::BroadcastArrangement::from_u8(snap.broadcast_arrangement),
            );
        }
    }
}

pub fn apply_remote_studio_event(ev: StudioBusEvent, chart_dir_override: Option<PathBuf>) {
    match ev {
        StudioBusEvent::LaunchChart {
            chart_hash,
            info,
            config,
        } => {
            ENDING_ACTION.store(0, Ordering::SeqCst);
            let same_live_chart = IN_GAME_SCENE.load(Ordering::Relaxed)
                && ACTIVE_REMOTE_CHART_HASH
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.as_deref() == Some(chart_hash.as_str())))
                    .unwrap_or(false);
            if same_live_chart {
                // Brief PLS reconnect during the same active song: keep GameScene running without reloading!
                return;
            }
            if let Ok(mut h) = ACTIVE_REMOTE_CHART_HASH.get_or_init(|| Mutex::new(None)).lock() {
                *h = Some(chart_hash.clone());
            }
            if !is_safe_chart_hash(&chart_hash) {
                tracing::warn!("rejected unsafe chart_hash in LaunchChart event");
                return;
            }
            if let Ok(mut f) = LAST_REMOTE_FRAME.get_or_init(|| Mutex::new(None)).lock() {
                *f = None;
            }
            let chart_dir = chart_dir_override.unwrap_or_else(|| mirror_cache_root().join(&chart_hash));
            let host_cfg = sanitize_host_config(config);
            if let Ok(mut g) = RECEIVER_SHARED
                .get_or_init(|| Mutex::new(ReceiverShared::default()))
                .lock()
            {
                g.game_events.clear();
                g.transfer_progress = None;
                g.pending_launch = Some((chart_dir, info, host_cfg));
            }
        }
        StudioBusEvent::NormalGameEvent(gev) => {
            match &gev {
                GameSyncEvent::ChartEnd => {
                    if let Ok(mut h) = ACTIVE_REMOTE_CHART_HASH.get_or_init(|| Mutex::new(None)).lock() {
                        *h = None;
                    }
                    if let Ok(mut f) = LAST_REMOTE_FRAME.get_or_init(|| Mutex::new(None)).lock() {
                        *f = None;
                    }
                    crate::track_window::clear_active_chart();
                }
                GameSyncEvent::Frame {
                    state_phase,
                    tm_now,
                    res_time,
                    ..
                } => {
                    if let Ok(mut f) = LAST_REMOTE_FRAME.get_or_init(|| Mutex::new(None)).lock() {
                        *f = Some((*state_phase, *tm_now, *res_time));
                    }
                }
                GameSyncEvent::Reset => {
                    if let Ok(mut f) = LAST_REMOTE_FRAME.get_or_init(|| Mutex::new(None)).lock() {
                        *f = None;
                    }
                }
            }
            if let Ok(mut g) = RECEIVER_SHARED
                .get_or_init(|| Mutex::new(ReceiverShared::default()))
                .lock()
            {
                g.game_events.push_back(gev);
                while g.game_events.len() > 4096 {
                    g.game_events.pop_front();
                }
            }
        }
        StudioBusEvent::TournamentFrame {
            slot,
            res_time,
            touches,
            judgements,
        } => {
            let total_notes = HOST_TOURNAMENT_TOTAL_NOTES.load(Ordering::Relaxed);
            let is_challenge = host_tournament_judge_mode() == crate::config::JudgeMode::Challenge;
            if let Ok(mut g) = hub_registry().lock() {
                let mut snap_to_push: Option<(f64, SlotDelayedSnapshot)> = None;
                if let Some(s) = g.sessions.values_mut().find(|s| s.slot == slot) {
                    for j in &judgements {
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
                let tl = g.timelines.entry(slot).or_default();
                tl.touches.push_back((res_time, touches));
                while tl.touches.len() > 360 {
                    tl.touches.pop_front();
                }
                for j in judgements {
                    if tl.seen_judgements.insert(j.dedup_key()) {
                        let jt = match j {
                            MirrorJudgeEvent::HoldStart { time, .. } => time,
                            MirrorJudgeEvent::Judged { time, .. } => time,
                        };
                        tl.judgements.push((jt, j));
                    }
                }
                if let Some(sn) = snap_to_push {
                    tl.snapshots.push(sn);
                }
            }
        }
        StudioBusEvent::EndingAction(action) => {
            ENDING_ACTION.store(action, Ordering::SeqCst);
        }
        StudioBusEvent::PreviewCoverBytes { bytes, .. } => {
            match bytes {
                Some(b) => {
                    let cover_file = mirror_cache_root().join("remote_preview_cover.jpg");
                    let _ = std::fs::write(&cover_file, &b);
                    set_preview_cover_path(Some(cover_file));
                    crate::track_window::set_preview_cover_bytes(Some(b));
                }
                None => {
                    set_preview_cover_path(None);
                    crate::track_window::set_preview_cover_bytes(None);
                }
            }
        }
        StudioBusEvent::DirectorToast { msg, kind } => {
            let q = TOAST_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
            if let Ok(mut guard) = q.lock() {
                guard.push_back((msg, kind));
            }
        }
    }
}

