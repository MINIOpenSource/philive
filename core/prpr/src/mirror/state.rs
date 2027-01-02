//! Global toasts, client session info, hub registry types, and tournament settlement state.

#[allow(unused_imports)]
use super::*;

// ==================== GLOBAL TOASTS & CONNECTION STATUS ====================

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToastKind {
    Info,
    Ok,
    Warn,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PeerChartPreview {
    pub name: String,
    pub composer: String,
    pub charter: String,
    pub illustrator: String,
    pub level: String,
    pub difficulty: Option<f32>,
    pub id: Option<i32>,
}

pub(super) static TOAST_QUEUE: OnceCell<Mutex<VecDeque<(String, ToastKind)>>> = OnceCell::new();
pub(super) static CONNECTED_PEER: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static PEER_STATUS: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static PEER_STATUS_TAG: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static PEER_PREVIEW_META: OnceCell<Mutex<Option<(String, String, String)>>> = OnceCell::new();
pub(super) static PEER_CHART_PREVIEW: OnceCell<Mutex<Option<PeerChartPreview>>> = OnceCell::new();
pub(super) static PREVIEW_COVER_PATH: OnceCell<Mutex<Option<PathBuf>>> = OnceCell::new();
pub(super) static PREVIEW_COVER_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) static LAST_SENT_STATUS: OnceCell<Mutex<String>> = OnceCell::new();
pub(super) static IN_GAME_SCENE: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_CHART_READY: AtomicBool = AtomicBool::new(false);
pub(super) static PC_CHART_READY: AtomicBool = AtomicBool::new(false);
pub(super) static HOST_SEND_READY: AtomicBool = AtomicBool::new(false);
pub(super) static HOST_AUDIO_OFFLOAD: AtomicBool = AtomicBool::new(false);
pub(super) static HOST_ENABLE_SHADER: AtomicBool = AtomicBool::new(true);
/// 0 = 跟随客户端动效 (default), 1 = 强制 PhiLive A, 2 = 强制 PhiLive B
pub(super) static HOST_RESPACK_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(super) static HOST_SEND_OFFLOAD: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_AUDIO_OFFLOAD: AtomicBool = AtomicBool::new(false);
pub(super) static ENDING_ACTION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(super) static MONO_EPOCH: OnceCell<Instant> = OnceCell::new();
pub(super) static SYNC_START_LOCAL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) static TIME_SYNC_REQUESTED: AtomicBool = AtomicBool::new(false);
pub(super) static LOCAL_CLIENT_ID: OnceCell<String> = OnceCell::new();
pub(super) static PERSISTENT_CLIENT_ID: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static NORMAL_MANUAL_HOST: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static NORMAL_MANUAL_RECONNECT: AtomicBool = AtomicBool::new(false);
pub(super) static ASSIGNED_HUB_SLOT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(super) static TABLET_BLIND_CHART: AtomicBool = AtomicBool::new(false);

pub fn tablet_blind_chart() -> bool {
    TABLET_BLIND_CHART.load(Ordering::Relaxed)
}

pub fn set_tablet_blind_chart(v: bool) {
    TABLET_BLIND_CHART.store(v, Ordering::SeqCst);
}

pub fn generate_fresh_client_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(pid.to_le_bytes());
    let digest = hasher.finalize();
    format!("tab-{}", hex::encode(&digest[..6]))
}

pub fn set_persistent_client_id(id: String) {
    let clean = id.trim().to_string();
    if clean.is_empty() {
        return;
    }
    if let Ok(mut g) = PERSISTENT_CLIENT_ID.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(clean);
    }
}

pub fn local_client_id() -> String {
    if let Some(id) = PERSISTENT_CLIENT_ID
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
    {
        return id;
    }
    LOCAL_CLIENT_ID.get_or_init(generate_fresh_client_id).clone()
}

pub fn set_normal_manual_host(host: Option<String>) {
    let clean = host
        .map(|s| {
            s.trim()
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_end_matches('/')
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty());
    if let Ok(mut g) = NORMAL_MANUAL_HOST.get_or_init(|| Mutex::new(None)).lock() {
        *g = clean;
    }
    NORMAL_MANUAL_RECONNECT.store(true, Ordering::SeqCst);
}

pub fn get_normal_manual_host() -> Option<String> {
    NORMAL_MANUAL_HOST
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub(super) fn parse_host_socket_addr(raw: &str) -> Option<SocketAddr> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return Some(addr);
    }
    format!("{s}:{TCP_PORT}").parse::<SocketAddr>().ok()
}

pub fn send_client_bp_select(chart_key: String, is_pick: bool) {
    global_sender().enqueue_control(ClientMsg::TournamentBpSelect { chart_key, is_pick }, false);
}

pub(super) fn default_online_true() -> bool {
    true
}

pub fn get_assigned_hub_slot() -> u8 {
    ASSIGNED_HUB_SLOT.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientSessionInfo {
    pub client_id: String,
    pub slot: u8,
    pub device: String,
    pub player_name: String,
    pub peer_ip: String,
    pub screen_w: u32,
    pub screen_h: u32,
    pub status: Option<String>,
    pub status_tag: Option<String>,
    pub chart_ready: bool,
    pub connected_at_ms: u64,
    #[serde(default)]
    pub perfect: u32,
    #[serde(default)]
    pub good: u32,
    #[serde(default)]
    pub bad: u32,
    #[serde(default)]
    pub miss: u32,
    #[serde(default)]
    pub combo: u32,
    #[serde(default)]
    pub max_combo: u32,
    #[serde(default)]
    pub live_acc: f32,
    #[serde(default)]
    pub live_score: u32,
    #[serde(default)]
    pub base_total_score: u64,
    #[serde(default)]
    pub total_score: u64,
    #[serde(default)]
    pub rtt_ms: Option<u32>,
    #[serde(default)]
    pub team: u8,
    #[serde(default = "default_online_true")]
    pub online: bool,
    #[serde(skip)]
    pub conn_seq: u64,
}

impl ClientSessionInfo {
    pub fn display_label(&self) -> String {
        let n = self.player_name.trim();
        if !n.is_empty() {
            n.to_string()
        } else {
            self.peer_ip
                .rsplit('.')
                .next()
                .map(|last| format!(".{last}"))
                .unwrap_or_else(|| self.peer_ip.clone())
        }
    }
}

#[derive(Clone)]
pub(super) enum HostCmd {
    SendChart {
        chart_hash: String,
        chart_name: String,
        info: ChartInfo,
        chart_dir: PathBuf,
        judge_mode: u8,
        blind_mode: bool,
    },
    SetConfig {
        judge_mode: u8,
    },
    SetPaused {
        paused: bool,
    },
    Abort,
    StartAt {
        target_host_ms: u64,
    },
    SyncTournamentState,
    DisconnectModeSwitch {
        host_tournament: bool,
    },
}

#[derive(Clone, Copy)]
pub(super) struct SlotDelayedSnapshot {
    pub(super) live_acc: f32,
    pub(super) live_score: u32,
    pub(super) combo: u32,
    pub(super) total_score: u64,
}

#[derive(Default)]
pub(super) struct SlotTimeline {
    pub(super) touches: VecDeque<(f64, Vec<(f32, f32)>)>,
    pub(super) judgements: Vec<(f64, MirrorJudgeEvent)>,
    pub(super) snapshots: Vec<(f64, SlotDelayedSnapshot)>,
    pub(super) seen_judgements: std::collections::HashSet<(u32, u32, u8)>,
}

pub(super) struct HubRegistry {
    pub(super) sessions: std::collections::HashMap<String, ClientSessionInfo>,
    pub(super) senders: std::collections::HashMap<String, mpsc::Sender<HostCmd>>,
    pub(super) kill_streams: std::collections::HashMap<String, TcpStream>,
    pub(super) timelines: std::collections::HashMap<u8, SlotTimeline>,
    pub(super) saved_scores: std::collections::HashMap<String, u64>,
    pub(super) last_round_base_scores: std::collections::HashMap<String, u64>,
    pub(super) active_slot: u8,
    pub(super) max_clients: usize,
    pub(super) round_committed: bool,
    /// line_id -> note_id -> (note_time, lane_kind: 0=Tap, 1=Hold, 2=Drag, 3=Flick)
    pub(super) chart_note_meta: Vec<Vec<(f64, u8)>>,
    pub(super) chart_track_length: f64,
}

impl Default for HubRegistry {
    fn default() -> Self {
        Self {
            sessions: std::collections::HashMap::new(),
            senders: std::collections::HashMap::new(),
            kill_streams: std::collections::HashMap::new(),
            timelines: std::collections::HashMap::new(),
            saved_scores: std::collections::HashMap::new(),
            last_round_base_scores: std::collections::HashMap::new(),
            active_slot: 0,
            max_clients: 1,
            round_committed: false,
            chart_note_meta: Vec::new(),
            chart_track_length: 0.0,
        }
    }
}

#[derive(Default)]
pub(super) struct NormalActiveSession {
    pub(super) active_chart: Option<(PathBuf, String, ChartInfo, Config)>,
    pub(super) client_id: String,
    pub(super) conn_seq: u64,
    pub(super) disconnect_epoch: u64,
    /// Full deduplicated judgement history for the active normal-mode song (used for mid-song PLR/PLD catch-up).
    pub(super) judgement_history: Vec<MirrorJudgeEvent>,
    pub(super) seen_judgements: std::collections::HashSet<(u32, u32, u8)>,
    /// Latest `(state_phase, tm_now, res_time, paused)` observed from PLC.
    pub(super) latest_frame: Option<(u8, f64, f64, bool)>,
}

impl NormalActiveSession {
    pub(super) fn clear_active_playback(&mut self) {
        self.active_chart = None;
        self.disconnect_epoch = 0;
        self.judgement_history.clear();
        self.seen_judgements.clear();
        self.latest_frame = None;
    }

    pub(super) fn reset_playback_progress(&mut self) {
        self.judgement_history.clear();
        self.seen_judgements.clear();
        self.latest_frame = None;
    }
}

pub(super) static NEXT_CONN_SEQ: AtomicU64 = AtomicU64::new(1);
pub(super) static NORMAL_DISCONNECT_GRACE_MS: AtomicU64 = AtomicU64::new(15_000);
pub(super) static NEXT_NORMAL_GRACE_EPOCH: AtomicU64 = AtomicU64::new(1);
pub(super) static NORMAL_ACTIVE_SESSION: OnceCell<Mutex<NormalActiveSession>> = OnceCell::new();

pub(super) fn normal_active_session() -> &'static Mutex<NormalActiveSession> {
    NORMAL_ACTIVE_SESSION.get_or_init(|| Mutex::new(NormalActiveSession::default()))
}

pub fn set_normal_disconnect_grace_ms(ms: u64) {
    NORMAL_DISCONNECT_GRACE_MS.store(ms.clamp(100, 120_000), Ordering::SeqCst);
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TournamentChartBriefing {
    pub info: ChartInfo,
    pub chart_hash: String,
    pub cover_path: Option<PathBuf>,
    pub total_notes: u32,
    /// [Tap, Hold, Drag, Flick]
    pub type_counts: [u32; 4],
    pub chord_notes: u32,
    pub track_length: f64,
    pub peak_nps: u32,
    pub peak_nps_time: f64,
    pub avg_nps: f32,
    /// 120 bins of local NPS across 0..track_length
    pub density_bins: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct TournamentPlayerSettlement {
    pub slot: u8,
    pub seat: char,
    pub peer_ip: String,
    pub player_name: String,
    pub score: u32,
    pub accuracy: f64,
    pub max_combo: u32,
    pub num_of_notes: u32,
    pub counts: [u32; 4],
    pub early_kind: [u32; 4],
    pub late_kind: [u32; 4],
    pub early: u32,
    pub late: u32,
    pub std_ms: f32,
    pub avg_ms: f32,
    pub total_score: u64,
    pub round_rank: usize,
    pub total_rank: usize,
    pub gap_to_first: u32,
    pub team: u8,
}

#[derive(Clone, Debug)]
pub struct TournamentSettlementSnapshot {
    pub active_slot: u8,
    pub active: TournamentPlayerSettlement,
    pub standings: Vec<TournamentPlayerSettlement>,
    pub track_length: f64,
    /// (hit_time, kind, diff_s_or_nan, is_hold_head_only, lane)
    pub active_track_judgements: Vec<(f64, u8, f64, bool, u8)>,
}

pub(super) static HOST_TOURNAMENT_MODE: AtomicBool = AtomicBool::new(false);
pub(super) static HOST_TOURNAMENT_CHART: OnceCell<Mutex<Option<(PathBuf, String, ChartInfo)>>> = OnceCell::new();
pub(super) static TOURNAMENT_CHART_BRIEFING: OnceCell<Mutex<Option<TournamentChartBriefing>>> = OnceCell::new();
pub fn reset_tournament_total_scores() {
    if let Ok(mut g) = hub_registry().lock() {
        g.timelines.clear();
        g.saved_scores.clear();
        g.last_round_base_scores.clear();
        for s in g.sessions.values_mut() {
            s.base_total_score = 0;
            s.total_score = s.live_score as u64;
        }
    }
    push_toast("已重置所有参赛设备的累计总分", ToastKind::Info);
}

pub fn push_director_toast(msg: impl Into<String>, kind: ToastKind) {
    push_toast(msg, kind);
}
pub(super) static TABLET_TOURNAMENT_MODE: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_TOURNAMENT_HOST: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static TABLET_TOURNAMENT_RECONNECT: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_TOURNAMENT_STATUS: OnceCell<Mutex<Option<String>>> = OnceCell::new();
pub(super) static TABLET_TOURNAMENT_LAUNCH: OnceCell<Mutex<Option<(PathBuf, ChartInfo)>>> = OnceCell::new();
pub(super) static TABLET_CLOCK_OFFSET_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
pub(super) static HOST_TOURNAMENT_JUDGE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
pub(super) static TABLET_TOURNAMENT_JUDGE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
pub(super) static HOST_TOURNAMENT_PAUSED: AtomicBool = AtomicBool::new(false);
pub(super) static HOST_TOURNAMENT_PAUSED_AT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) static HOST_TOURNAMENT_PAUSED_ACC_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) static HOST_TOURNAMENT_PAUSED_ELAPSED_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
pub(super) static HOST_TOURNAMENT_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60);
pub(super) static HOST_TOURNAMENT_TOTAL_NOTES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(super) static TOURNAMENT_ROUND_PLAYING: AtomicBool = AtomicBool::new(false);
pub(super) static TOURNAMENT_IN_SETTLEMENT: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_TOURNAMENT_PAUSED: AtomicBool = AtomicBool::new(false);
pub(super) static TABLET_TOURNAMENT_ABORTED: AtomicBool = AtomicBool::new(false);

pub fn set_tournament_total_notes(notes: u32) {
    HOST_TOURNAMENT_TOTAL_NOTES.store(notes, Ordering::SeqCst);
}

pub fn set_tournament_chart_note_meta(total_notes: u32, track_length: f64, meta: Vec<Vec<(f64, u8)>>) {
    HOST_TOURNAMENT_TOTAL_NOTES.store(total_notes, Ordering::SeqCst);
    if let Ok(mut g) = hub_registry().lock() {
        g.chart_track_length = track_length;
        g.chart_note_meta = meta;
    }
}

pub fn is_tournament_in_settlement() -> bool {
    TOURNAMENT_IN_SETTLEMENT.load(Ordering::Relaxed)
}

pub fn is_tournament_delay_locked() -> bool {
    TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) && !HOST_TOURNAMENT_PAUSED.load(Ordering::Relaxed)
}

/// Computes `max(all connected devices RTT) * 2 + 50ms` for the broadcast delay line.
pub fn compute_tournament_delay_ms() -> u64 {
    let max_rtt = if let Ok(g) = hub_registry().lock() {
        g.sessions
            .values()
            .filter_map(|s| s.rtt_ms)
            .max()
            .unwrap_or(5) as u64
    } else {
        5
    };
    (max_rtt.saturating_mul(2)).saturating_add(50).clamp(50, 2000)
}

/// Updates `HOST_TOURNAMENT_DELAY_MS` ONLY when no round is actively playing, or while the match is paused.
/// During unpaused gameplay, the broadcast delay remains strictly locked to prevent audio/visual jitter.
pub(super) fn refresh_tournament_delay_if_allowed() {
    if !is_tournament_delay_locked() {
        let next_d = compute_tournament_delay_ms();
        HOST_TOURNAMENT_DELAY_MS.store(next_d, Ordering::SeqCst);
    }
}

/// Returns the active tournament broadcast buffer delay in ms (`max_rtt * 2 + 50ms`).
/// Strictly frozen while a chart is actively playing; updated opportunistically on pause or after match end.
pub fn tournament_uniform_delay_ms() -> u64 {
    if is_tournament_delay_locked() {
        HOST_TOURNAMENT_DELAY_MS.load(Ordering::Relaxed).max(50)
    } else {
        let next_d = compute_tournament_delay_ms();
        HOST_TOURNAMENT_DELAY_MS.store(next_d, Ordering::Relaxed);
        next_d
    }
}

pub fn hub_broadcast_tournament_sync() {
    let _ = hub_broadcast_cmd(HostCmd::SyncTournamentState);
}

pub fn notify_tournament_round_ended() {
    TOURNAMENT_ROUND_PLAYING.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
    SYNC_START_LOCAL_MS.store(0, Ordering::SeqCst);
    if host_tournament_mode() {
        TOURNAMENT_IN_SETTLEMENT.store(true, Ordering::SeqCst);
        let snap_opt = compute_tournament_settlement(get_active_hub_slot());
        let active_hash = HOST_TOURNAMENT_CHART
            .get()
            .and_then(|c| c.lock().ok().and_then(|g| g.as_ref().map(|(_, h, _)| h.clone())));
        if let Some(ref snap) = snap_opt {
            let tuples: Vec<(u8, u8, String, u32, f64)> = snap
                .standings
                .iter()
                .map(|p| (p.slot, p.team, p.player_name.clone(), p.score, p.accuracy))
                .collect();
            crate::tournament::commit_round_series_result(&tuples, active_hash.as_deref());
        }
        if let Ok(mut g) = hub_registry().lock() {
            if !g.round_committed {
                g.round_committed = true;
                let HubRegistry {
                    sessions,
                    saved_scores,
                    last_round_base_scores,
                    ..
                } = &mut *g;
                last_round_base_scores.clear();
                for (cid, s) in sessions.iter_mut() {
                    last_round_base_scores.insert(cid.clone(), s.base_total_score);
                    let final_total = snap_opt
                        .as_ref()
                        .and_then(|sn| sn.standings.iter().find(|p| p.slot == s.slot).map(|p| p.total_score))
                        .unwrap_or(s.total_score);
                    s.total_score = final_total;
                    s.base_total_score = final_total;
                    s.chart_ready = false;
                    saved_scores.insert(cid.clone(), final_total);
                }
            }
        }
        hub_broadcast_tournament_sync();
    }
    HOST_TOURNAMENT_DELAY_MS.store(compute_tournament_delay_ms(), Ordering::SeqCst);
}

pub fn host_tournament_remake_round() {
    let active_chart = HOST_TOURNAMENT_CHART
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()));
    let active_hash = active_chart.as_ref().map(|(_, h, _)| h.clone());
    crate::tournament::rollback_round_for_remake(active_hash.as_deref());
    if let Ok(mut g) = hub_registry().lock() {
        let prev = g.last_round_base_scores.clone();
        for (cid, base) in prev {
            g.saved_scores.insert(cid.clone(), base);
            if let Some(s) = g.sessions.get_mut(&cid) {
                s.base_total_score = base;
                s.total_score = base;
            }
        }
        g.round_committed = false;
    }
    TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
    if let Some((chart_dir, chart_hash, info)) = active_chart {
        let _ = host_tournament_dispatch_chart_dir(chart_dir, chart_hash, info);
        push_toast("已重赛本局", ToastKind::Warn);
    } else {
        host_tournament_abort_match();
    }
    hub_broadcast_tournament_sync();
}

pub fn host_tournament_finish_settlement() {
    notify_tournament_round_ended();
    TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
    let _ = hub_broadcast_cmd(HostCmd::Abort);
    crate::track_window::clear_active_chart();

    let has_pool = !crate::tournament::list_pool().is_empty();
    if has_pool {
        if let Some(c) = HOST_TOURNAMENT_CHART.get() {
            if let Ok(mut g) = c.lock() {
                *g = None;
            }
        }
        if let Some(b) = TOURNAMENT_CHART_BRIEFING.get() {
            if let Ok(mut g) = b.lock() {
                *g = None;
            }
        }
        set_preview_cover_path(None);
        crate::track_window::set_preview_cover(None);
        crate::smtc::stop();
        let tb_locked = crate::tournament::advance_bp_after_round();
        hub_broadcast_tournament_sync();
        if let Some(tb) = tb_locked {
            push_toast(format!("已进入决胜局，自动锁定 TB: {}", tb.title), ToastKind::Ok);
            if crate::tournament::get_match_summary().auto_dispatch_pick {
                let _ = host_tournament_dispatch_pool_key(&tb.chart_key);
            }
        } else {
            push_toast("已结束结算，返回赛事选图", ToastKind::Info);
        }
    } else if let Some(brief) = get_tournament_chart_briefing() {
        set_preview_cover_path(brief.cover_path.clone());
        crate::track_window::set_preview_cover(brief.cover_path.clone());
        crate::smtc::set_paused_track(
            brief.info.name.clone(),
            brief.info.composer.clone(),
            brief.info.level.clone(),
            brief.cover_path,
            brief.track_length,
        );
        push_toast("已结束结算，返回准备阶段", ToastKind::Info);
    } else {
        crate::smtc::stop();
        push_toast("已结束结算，返回准备阶段", ToastKind::Info);
    }
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.pending_launch = None;
            g.game_events.push_back(GameSyncEvent::ChartEnd);
        }
    }
    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
}

pub(super) fn judge_mode_to_u8(m: crate::config::JudgeMode) -> u8 {
    match m {
        crate::config::JudgeMode::Default => 0,
        crate::config::JudgeMode::Enhanced => 1,
        crate::config::JudgeMode::Challenge => 2,
    }
}

pub(super) fn u8_to_judge_mode(v: u8) -> crate::config::JudgeMode {
    match v {
        0 => crate::config::JudgeMode::Default,
        2 => crate::config::JudgeMode::Challenge,
        _ => crate::config::JudgeMode::Enhanced,
    }
}

pub fn host_tournament_judge_mode() -> crate::config::JudgeMode {
    u8_to_judge_mode(HOST_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed))
}

pub fn set_host_tournament_judge_mode(mode: crate::config::JudgeMode) {
    let raw = judge_mode_to_u8(mode);
    HOST_TOURNAMENT_JUDGE_MODE.store(raw, Ordering::SeqCst);
    let _ = hub_broadcast_cmd(HostCmd::SetConfig { judge_mode: raw });
}

pub fn tablet_tournament_judge_mode() -> crate::config::JudgeMode {
    u8_to_judge_mode(TABLET_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed))
}

pub fn host_tournament_is_paused() -> bool {
    HOST_TOURNAMENT_PAUSED.load(Ordering::Relaxed)
}

pub fn host_tournament_toggle_pause() -> bool {
    let was = HOST_TOURNAMENT_PAUSED.load(Ordering::SeqCst);
    let next = !was;
    let now = mono_ms();
    if next {
        // Capture exact playback elapsed ms before pausing so opportunistic delay updates during pause never twitch the frozen frame!
        let target = SYNC_START_LOCAL_MS.load(Ordering::SeqCst);
        let cur_delay = HOST_TOURNAMENT_DELAY_MS.load(Ordering::SeqCst).max(50);
        let acc = HOST_TOURNAMENT_PAUSED_ACC_MS.load(Ordering::SeqCst);
        let elapsed_ms = (now.saturating_sub(acc) as i64) - (target.saturating_add(cur_delay) as i64);
        HOST_TOURNAMENT_PAUSED_ELAPSED_MS.store(elapsed_ms, Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED_AT_MS.store(now, Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED.store(true, Ordering::SeqCst);
        HOST_TOURNAMENT_DELAY_MS.store(compute_tournament_delay_ms(), Ordering::SeqCst);
    } else {
        let paused_at = HOST_TOURNAMENT_PAUSED_AT_MS.swap(0, Ordering::SeqCst);
        if paused_at > 0 && now > paused_at {
            // Add +3000ms for standard 3-second rewind pre-roll on resume!
            HOST_TOURNAMENT_PAUSED_ACC_MS.fetch_add((now - paused_at) + 3000, Ordering::SeqCst);
        }
        // Apply any RTT delay changes opportunistically right across the 3s resume pre-roll, then re-lock!
        HOST_TOURNAMENT_DELAY_MS.store(compute_tournament_delay_ms(), Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    }
    let _ = hub_broadcast_cmd(HostCmd::SetPaused { paused: next });
    push_toast(
        if next { "已暂停" } else { "已继续" },
        if next { ToastKind::Warn } else { ToastKind::Ok },
    );
    next
}

/// Abort the active tournament round without recording scores into cumulative standings.
pub fn host_tournament_abort_match() {
    TOURNAMENT_ROUND_PLAYING.store(false, Ordering::SeqCst);
    TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
    reset_barrier();
    HOST_TOURNAMENT_DELAY_MS.store(compute_tournament_delay_ms(), Ordering::SeqCst);
    if let Ok(mut g) = hub_registry().lock() {
        g.timelines.clear();
        g.round_committed = false;
        for s in g.sessions.values_mut() {
            s.chart_ready = false;
            s.perfect = 0;
            s.good = 0;
            s.bad = 0;
            s.miss = 0;
            s.combo = 0;
            s.max_combo = 0;
            s.live_acc = 100.0;
            s.live_score = 0;
            s.total_score = s.base_total_score;
        }
    }
    let _ = hub_broadcast_cmd(HostCmd::Abort);
    crate::track_window::clear_active_chart();
    if let Some(brief) = get_tournament_chart_briefing() {
        set_preview_cover_path(brief.cover_path.clone());
        crate::track_window::set_preview_cover(brief.cover_path.clone());
        crate::smtc::set_paused_track(
            brief.info.name.clone(),
            brief.info.composer.clone(),
            brief.info.level.clone(),
            brief.cover_path,
            brief.track_length,
        );
    } else {
        crate::smtc::stop();
    }
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.pending_launch = None;
            g.game_events.push_back(GameSyncEvent::ChartEnd);
        }
    }
    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
    push_toast("已提前结束", ToastKind::Warn);
}

pub fn tablet_tournament_paused() -> bool {
    TABLET_TOURNAMENT_PAUSED.load(Ordering::Relaxed)
}

pub fn take_tablet_tournament_abort() -> bool {
    TABLET_TOURNAMENT_ABORTED.swap(false, Ordering::SeqCst)
}

pub fn host_tournament_mode() -> bool {
    HOST_TOURNAMENT_MODE.load(Ordering::Relaxed)
}

pub fn set_host_tournament_mode(enabled: bool) {
    let prev = HOST_TOURNAMENT_MODE.swap(enabled, Ordering::SeqCst);
    if enabled {
        set_hub_max_clients(16);
        HOST_AUDIO_OFFLOAD.store(false, Ordering::SeqCst);
        HOST_SEND_OFFLOAD.store(true, Ordering::SeqCst);
    } else {
        set_hub_max_clients(1);
    }
    if prev != enabled {
        TOURNAMENT_ROUND_PLAYING.store(false, Ordering::SeqCst);
        TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
        HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
        reset_barrier();
        if let Some(c) = HOST_TOURNAMENT_CHART.get() {
            if let Ok(mut g) = c.lock() {
                *g = None;
            }
        }
        if let Some(b) = TOURNAMENT_CHART_BRIEFING.get() {
            if let Ok(mut g) = b.lock() {
                *g = None;
            }
        }
        // Notify all currently connected devices to disconnect and prompt user to switch mode!
        let _ = hub_broadcast_cmd(HostCmd::DisconnectModeSwitch {
            host_tournament: enabled,
        });
        if let Ok(mut g) = hub_registry().lock() {
            for (_, ks) in g.kill_streams.drain() {
                let _ = ks.shutdown(std::net::Shutdown::Both);
            }
            g.sessions.clear();
            g.senders.clear();
            g.timelines.clear();
            g.active_slot = 0;
            g.round_committed = false;
            g.chart_note_meta.clear();
        }
        if let Ok(mut ns) = normal_active_session().lock() {
            *ns = NormalActiveSession::default();
        }
        HOST_HAS_CLIENT.store(false, Ordering::SeqCst);
        set_connected_peer(None);
        set_peer_status(None);
        set_peer_status_tag(None);
        set_preview_cover_path(None);
        clear_recent_mode_rejected_ips();
        crate::track_window::set_preview_cover(None);
        crate::track_window::clear_active_chart();
        crate::smtc::stop();
        if let Some(shared) = RECEIVER_SHARED.get() {
            if let Ok(mut g) = shared.lock() {
                g.pending_launch = None;
                g.transfer_progress = None;
                g.game_events.push_back(GameSyncEvent::ChartEnd);
            }
        }
        emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));
    }
}

pub fn get_host_tournament_chart_name() -> Option<String> {
    if is_remote_studio_subscriber() {
        return REMOTE_TOURNAMENT_CHART_NAME
            .get()
            .and_then(|c| c.lock().ok().and_then(|g| g.clone()));
    }
    HOST_TOURNAMENT_CHART
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.as_ref().map(|(_, _, info)| info.name.clone())))
}

pub fn tablet_tournament_mode() -> bool {
    TABLET_TOURNAMENT_MODE.load(Ordering::Relaxed)
}

pub fn tablet_tournament_host() -> Option<String> {
    TABLET_TOURNAMENT_HOST
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn tablet_tournament_status() -> Option<String> {
    TABLET_TOURNAMENT_STATUS
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub(super) fn set_tablet_tournament_status(status: Option<String>) {
    let cell = TABLET_TOURNAMENT_STATUS.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = status;
    }
}

pub(super) fn clean_tournament_host_input(host_ip: &str) -> Option<String> {
    let clean = host_ip
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .trim()
        .to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn set_saved_tournament_host(host_ip: Option<String>) {
    let clean = host_ip.and_then(|s| clean_tournament_host_input(&s));
    let cell = TABLET_TOURNAMENT_HOST.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = clean;
    }
}

pub fn enter_tablet_tournament_mode(host_ip: String) {
    let clean = clean_tournament_host_input(&host_ip);
    let cell = TABLET_TOURNAMENT_HOST.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = clean;
    }
    set_tablet_tournament_status(None);
    TABLET_TOURNAMENT_MODE.store(true, Ordering::SeqCst);
    TABLET_TOURNAMENT_RECONNECT.store(true, Ordering::SeqCst);
    let _ = global_sender();
}

pub fn exit_tablet_tournament_mode() {
    TABLET_TOURNAMENT_MODE.store(false, Ordering::SeqCst);
    set_tablet_tournament_status(None);
    crate::tournament::set_client_sync_state(None);
    if let Some(cell) = TABLET_TOURNAMENT_LAUNCH.get() {
        if let Ok(mut g) = cell.lock() {
            *g = None;
        }
    }
    TABLET_TOURNAMENT_RECONNECT.store(true, Ordering::SeqCst);
}

pub fn take_tablet_tournament_launch() -> Option<(PathBuf, ChartInfo)> {
    TABLET_TOURNAMENT_LAUNCH
        .get()
        .and_then(|c| c.lock().ok().and_then(|mut g| g.take()))
}

pub fn has_tablet_tournament_launch() -> bool {
    TABLET_TOURNAMENT_LAUNCH
        .get()
        .and_then(|c| c.lock().ok().map(|g| g.is_some()))
        .unwrap_or(false)
}

