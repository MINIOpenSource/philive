//! Tablet / OHOS mirror sender and resilient outbox network loop.

#[allow(unused_imports)]
use super::*;

// ==================== SENDER (Tablet / OHOS / Resilient Outbox) ====================

#[derive(Clone)]
pub(super) struct EphemeralFastState {
    pub(super) state_phase: u8,
    pub(super) tm_now: f64,
    pub(super) res_time: f64,
    pub(super) paused: bool,
    pub(super) touches: Vec<(f32, f32)>,
}

pub(super) struct SenderOutboxState {
    pub(super) launch_epoch: u64,
    /// Active song launch metadata retained until `enqueue_chart_end`, so reconnecting
    /// to a fresh/restarted PLS (or after grace expiry) can automatically re-upload & catch up mid-song.
    pub(super) active_launch: Option<(u64, Option<PathBuf>, ChartInfo, Config)>,
    pub(super) pending_launch: Option<(u64, Option<PathBuf>, ChartInfo, Config)>,
    /// Full ordered judgement history for the current song, retained for mid-song full replay on fresh server.
    pub(super) full_judgement_history: Vec<MirrorJudgeEvent>,
    pub(super) judgement_spool: VecDeque<(u64, MirrorJudgeEvent)>,
    pub(super) seen_outbound_keys: std::collections::HashSet<(u32, u32, u8)>,
    pub(super) next_judge_seq: u64,
    pub(super) sent_judge_seq: u64,
    pub(super) acked_judge_seq: u64,
    pub(super) raw_fast_inject: VecDeque<Vec<u8>>,
    pub(super) latest_fast: Option<EphemeralFastState>,
    pub(super) control_queue: VecDeque<ClientMsg>,
    pub(super) last_frame_gate: (Instant, bool, u8),
    pub(super) shutdown: bool,
}

impl SenderOutboxState {
    pub(super) fn reset_judgement_window(&mut self) {
        self.full_judgement_history.clear();
        self.judgement_spool.clear();
        self.seen_outbound_keys.clear();
        self.next_judge_seq = 0;
        self.sent_judge_seq = 0;
        self.acked_judge_seq = 0;
        self.raw_fast_inject.clear();
    }

    pub(super) fn rebuild_spool_for_mid_song_catchup(&mut self, include_launch: bool) {
        // Merge the complete full-song judgement cache from client RePhi so no judgement
        // from t=0..now is ever lost across disconnects or late server joins.
        for ev in crate::rephi::snapshot_client_recording_judgements() {
            if self.seen_outbound_keys.insert(ev.dedup_key()) && self.full_judgement_history.len() < 65536 {
                self.full_judgement_history.push(ev);
            }
        }
        if include_launch {
            if self.active_launch.is_none() {
                if let Some((dir, info, cfg)) = crate::rephi::snapshot_client_recording_launch() {
                    self.launch_epoch = self.launch_epoch.wrapping_add(1);
                    self.active_launch = Some((self.launch_epoch, dir, info, cfg));
                }
            }
            if let Some(active) = self.active_launch.clone() {
                if self.pending_launch.is_none() {
                    self.pending_launch = Some(active);
                }
            }
        }
        self.judgement_spool.clear();
        self.next_judge_seq = 0;
        self.sent_judge_seq = 0;
        self.acked_judge_seq = 0;
        for ev in &self.full_judgement_history {
            self.next_judge_seq += 1;
            self.judgement_spool.push_back((self.next_judge_seq, ev.clone()));
        }
    }

    pub(super) fn apply_judgement_ack(&mut self, acked_count: u32) {
        let ack = acked_count as u64;
        if ack > self.acked_judge_seq {
            self.acked_judge_seq = ack;
        }
        if self.sent_judge_seq < self.acked_judge_seq {
            self.sent_judge_seq = self.acked_judge_seq;
        }
        while self
            .judgement_spool
            .front()
            .is_some_and(|(seq, _)| *seq <= self.acked_judge_seq)
        {
            self.judgement_spool.pop_front();
        }
    }

    pub(super) fn rewind_unacked_on_disconnect(&mut self) {
        self.sent_judge_seq = self.acked_judge_seq;
    }
}

impl Default for SenderOutboxState {
    fn default() -> Self {
        Self {
            launch_epoch: 0,
            active_launch: None,
            pending_launch: None,
            full_judgement_history: Vec::new(),
            judgement_spool: VecDeque::new(),
            seen_outbound_keys: std::collections::HashSet::new(),
            next_judge_seq: 0,
            sent_judge_seq: 0,
            acked_judge_seq: 0,
            raw_fast_inject: VecDeque::new(),
            latest_fast: None,
            control_queue: VecDeque::new(),
            last_frame_gate: (Instant::now() - Duration::from_secs(1), false, 255),
            shutdown: false,
        }
    }
}

pub(super) struct SenderContext {
    pub(super) is_global: bool,
    pub(super) client_id: String,
    pub(super) player_name: String,
    pub(super) local_tournament_mode: AtomicBool,
    pub(super) local_target_host: Mutex<Option<String>>,
    pub(super) local_reconnect: AtomicBool,
    pub(super) local_connected_peer: Mutex<Option<String>>,
    pub(super) local_assigned_slot: std::sync::atomic::AtomicU8,
    pub(super) local_chart_ready: AtomicBool,
    pub(super) local_pc_chart_ready: AtomicBool,
    pub(super) local_clock_offset_ms: std::sync::atomic::AtomicI64,
    pub(super) local_sync_start_ms: AtomicU64,
    pub(super) local_time_sync_req: AtomicBool,
    pub(super) local_tournament_judge_mode: std::sync::atomic::AtomicU8,
    pub(super) local_tournament_paused: AtomicBool,
    pub(super) local_tournament_aborted: AtomicBool,
    pub(super) local_tournament_status: Mutex<Option<String>>,
    pub(super) local_tournament_launch: Mutex<Option<(PathBuf, ChartInfo)>>,
    pub(super) local_tournament_sync: Mutex<Option<crate::tournament::TournamentSyncPayload>>,
    pub(super) local_in_game: AtomicBool,
    pub(super) cache_root: Option<PathBuf>,
    pub(super) outbox: Mutex<SenderOutboxState>,
    pub(super) wakeup_tx: SyncSender<()>,
}

impl SenderContext {
    pub(super) fn is_tournament(&self) -> bool {
        if self.is_global {
            tablet_tournament_mode()
        } else {
            self.local_tournament_mode.load(Ordering::Relaxed)
        }
    }

    pub(super) fn effective_client_id(&self) -> String {
        if self.is_global {
            local_client_id()
        } else {
            self.client_id.clone()
        }
    }

    pub(super) fn manual_target(&self, in_tournament: bool) -> Option<SocketAddr> {
        if self.is_global {
            if in_tournament {
                tablet_tournament_host().and_then(|ip| parse_host_socket_addr(&ip))
            } else {
                get_normal_manual_host().and_then(|h| parse_host_socket_addr(&h))
            }
        } else {
            self.local_target_host
                .lock()
                .ok()
                .and_then(|g| g.as_deref().and_then(parse_host_socket_addr))
        }
    }

    pub(super) fn take_reconnect_request(&self) -> bool {
        if self.is_global {
            TABLET_TOURNAMENT_RECONNECT.swap(false, Ordering::SeqCst)
                || NORMAL_MANUAL_RECONNECT.swap(false, Ordering::SeqCst)
        } else {
            self.local_reconnect.swap(false, Ordering::SeqCst)
        }
    }

    pub(super) fn set_connected(&self, peer: Option<String>) {
        if self.is_global {
            set_connected_peer(peer);
        } else if let Ok(mut g) = self.local_connected_peer.lock() {
            *g = peer;
        }
    }

    pub(super) fn connected_peer(&self) -> Option<String> {
        if self.is_global {
            get_connected_peer()
        } else {
            self.local_connected_peer.lock().ok().and_then(|g| g.clone())
        }
    }

    pub(super) fn set_assigned_slot(&self, slot: u8) {
        self.local_assigned_slot.store(slot, Ordering::SeqCst);
        if self.is_global {
            ASSIGNED_HUB_SLOT.store(slot, Ordering::SeqCst);
        }
    }

    pub(super) fn is_chart_ready(&self) -> bool {
        if self.is_global {
            TABLET_CHART_READY.load(Ordering::SeqCst)
        } else {
            self.local_chart_ready.load(Ordering::SeqCst)
        }
    }

    pub(super) fn set_pc_chart_ready(&self, v: bool) {
        self.local_pc_chart_ready.store(v, Ordering::SeqCst);
        if self.is_global {
            PC_CHART_READY.store(v, Ordering::SeqCst);
        }
    }

    pub(super) fn is_pc_ready(&self) -> bool {
        if self.is_global {
            PC_CHART_READY.load(Ordering::SeqCst)
        } else {
            self.local_pc_chart_ready.load(Ordering::SeqCst)
        }
    }

    pub(super) fn set_clock_offset(&self, offset: i64) {
        self.local_clock_offset_ms.store(offset, Ordering::SeqCst);
        if self.is_global {
            TABLET_CLOCK_OFFSET_MS.store(offset, Ordering::SeqCst);
        }
    }

    pub(super) fn clock_offset(&self) -> i64 {
        if self.is_global {
            TABLET_CLOCK_OFFSET_MS.load(Ordering::Relaxed)
        } else {
            self.local_clock_offset_ms.load(Ordering::Relaxed)
        }
    }

    pub(super) fn set_sync_start_local(&self, ms: u64) {
        self.local_sync_start_ms.store(ms, Ordering::SeqCst);
        if self.is_global {
            SYNC_START_LOCAL_MS.store(ms, Ordering::SeqCst);
        }
    }

    pub(super) fn sync_start_local(&self) -> u64 {
        if self.is_global {
            SYNC_START_LOCAL_MS.load(Ordering::SeqCst)
        } else {
            self.local_sync_start_ms.load(Ordering::SeqCst)
        }
    }

    pub(super) fn swap_time_sync_req(&self, v: bool) -> bool {
        if self.is_global {
            TIME_SYNC_REQUESTED.swap(v, Ordering::SeqCst)
        } else {
            self.local_time_sync_req.swap(v, Ordering::SeqCst)
        }
    }

    pub(super) fn time_sync_requested(&self) -> bool {
        if self.is_global {
            TIME_SYNC_REQUESTED.load(Ordering::Relaxed)
        } else {
            self.local_time_sync_req.load(Ordering::Relaxed)
        }
    }

    pub(super) fn is_in_active_game(&self) -> bool {
        if self.is_global {
            is_in_game_scene()
        } else {
            self.local_in_game.load(Ordering::Relaxed)
        }
    }

    pub(super) fn reset_client_barrier(&self, preserve_active_game: bool) {
        if preserve_active_game && (self.is_in_active_game() || self.is_chart_ready()) {
            // Preserve TABLET_CHART_READY & active start timestamp across temporary Wi-Fi drops!
            if !self.is_in_active_game() {
                self.set_pc_chart_ready(false);
                let _ = self.swap_time_sync_req(false);
            }
            return;
        }
        if self.is_global {
            reset_barrier();
        } else {
            self.local_chart_ready.store(false, Ordering::SeqCst);
            self.local_pc_chart_ready.store(false, Ordering::SeqCst);
            self.local_sync_start_ms.store(0, Ordering::SeqCst);
            self.local_time_sync_req.store(false, Ordering::SeqCst);
        }
    }

    pub(super) fn set_tournament_status(&self, s: Option<String>) {
        if self.is_global {
            set_tablet_tournament_status(s);
        } else if let Ok(mut g) = self.local_tournament_status.lock() {
            *g = s;
        }
    }

    pub(super) fn tournament_status(&self) -> Option<String> {
        if self.is_global {
            tablet_tournament_status()
        } else {
            self.local_tournament_status.lock().ok().and_then(|g| g.clone())
        }
    }

    pub(super) fn set_tournament_launch(&self, item: (PathBuf, ChartInfo)) {
        if self.is_global {
            if let Ok(mut g) = TABLET_TOURNAMENT_LAUNCH.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(item);
            }
        } else if let Ok(mut g) = self.local_tournament_launch.lock() {
            *g = Some(item);
        }
    }

    pub(super) fn set_tournament_judge_mode(&self, jm: u8) {
        self.local_tournament_judge_mode.store(jm, Ordering::SeqCst);
        if self.is_global {
            TABLET_TOURNAMENT_JUDGE_MODE.store(jm, Ordering::SeqCst);
        }
    }

    pub(super) fn set_tournament_paused(&self, p: bool) {
        self.local_tournament_paused.store(p, Ordering::SeqCst);
        if self.is_global {
            TABLET_TOURNAMENT_PAUSED.store(p, Ordering::SeqCst);
        }
    }

    pub(super) fn set_tournament_aborted(&self, a: bool) {
        self.local_tournament_aborted.store(a, Ordering::SeqCst);
        if self.is_global {
            TABLET_TOURNAMENT_ABORTED.store(a, Ordering::SeqCst);
        }
    }

    pub(super) fn set_tournament_sync(&self, sync: crate::tournament::TournamentSyncPayload) {
        self.set_assigned_slot(sync.my_slot);
        if self.is_global {
            crate::tournament::set_client_sync_state(Some(sync));
        } else if let Ok(mut g) = self.local_tournament_sync.lock() {
            *g = Some(sync);
        }
    }

    pub(super) fn tournament_cache_dir(&self) -> PathBuf {
        if let Some(ref p) = self.cache_root {
            let _ = std::fs::create_dir_all(p);
            p.clone()
        } else {
            tablet_tournament_cache_root()
        }
    }

    pub(super) fn wake(&self) {
        let _ = self.wakeup_tx.try_send(());
    }

    pub(super) fn enqueue_launch(&self, chart_dir: Option<PathBuf>, info: ChartInfo, config: Config) {
        self.reset_client_barrier(false);
        if !self.is_global {
            self.local_in_game.store(true, Ordering::SeqCst);
        }
        if let Ok(mut g) = self.outbox.lock() {
            g.launch_epoch = g.launch_epoch.wrapping_add(1);
            let ep = g.launch_epoch;
            g.reset_judgement_window();
            g.latest_fast = None;
            g.control_queue.retain(|m| {
                !matches!(
                    m,
                    ClientMsg::Reset | ClientMsg::ChartEnd | ClientMsg::ChartReady
                )
            });
            g.active_launch = Some((ep, chart_dir.clone(), info.clone(), config.clone()));
            g.pending_launch = Some((ep, chart_dir, info, config));
        }
        self.wake();
    }

    pub(super) fn enqueue_frame(
        &self,
        state_phase: u8,
        tm_now: f64,
        res_time: f64,
        paused: bool,
        touches: &[(f32, f32)],
        judgements: &[MirrorJudgeEvent],
    ) {
        let mut should_wake = false;
        if let Ok(mut g) = self.outbox.lock() {
            for j in judgements {
                if g.seen_outbound_keys.insert(j.dedup_key()) {
                    if g.full_judgement_history.len() < 65536 {
                        g.full_judgement_history.push(j.clone());
                    }
                    if g.judgement_spool.len() >= 32768 {
                        g.judgement_spool.pop_front();
                    }
                    g.next_judge_seq += 1;
                    let seq = g.next_judge_seq;
                    g.judgement_spool.push_back((seq, j.clone()));
                    should_wake = true;
                }
            }
            let urgent = !judgements.is_empty()
                || g.last_frame_gate.1 != paused
                || g.last_frame_gate.2 != state_phase;
            if urgent || g.last_frame_gate.0.elapsed() >= Duration::from_millis(16) {
                g.last_frame_gate = (Instant::now(), paused, state_phase);
                g.latest_fast = Some(EphemeralFastState {
                    state_phase,
                    tm_now,
                    res_time,
                    paused,
                    touches: touches.to_vec(),
                });
                should_wake = true;
            }
        }
        if should_wake {
            self.wake();
        }
    }

    pub(super) fn set_chart_ready_and_enqueue(&self) {
        self.local_chart_ready.store(true, Ordering::SeqCst);
        self.enqueue_control(ClientMsg::ChartReady, true);
    }

    pub(super) fn enqueue_reset(&self) {
        if let Ok(mut g) = self.outbox.lock() {
            g.reset_judgement_window();
            g.latest_fast = None;
            if g.control_queue.len() >= 256 {
                g.control_queue.pop_front();
            }
            g.control_queue.push_back(ClientMsg::Reset);
        }
        self.wake();
    }

    pub(super) fn enqueue_chart_end(&self) {
        if !self.is_global {
            self.local_in_game.store(false, Ordering::SeqCst);
            self.local_chart_ready.store(false, Ordering::SeqCst);
        }
        if let Ok(mut g) = self.outbox.lock() {
            g.active_launch = None;
            g.pending_launch = None;
            // Keep `judgement_spool` intact so final-note hits flush right BEFORE `ClientMsg::ChartEnd`!
            g.control_queue.retain(|m| !matches!(m, ClientMsg::ChartEnd));
            if g.control_queue.len() >= 256 {
                g.control_queue.pop_front();
            }
            g.control_queue.push_back(ClientMsg::ChartEnd);
        }
        self.wake();
    }

    pub(super) fn enqueue_control(&self, msg: ClientMsg, deduplicate_kind: bool) {
        if let Ok(mut g) = self.outbox.lock() {
            if deduplicate_kind {
                g.control_queue.retain(|existing| {
                    std::mem::discriminant(existing) != std::mem::discriminant(&msg)
                });
            }
            if g.control_queue.len() >= 256 {
                g.control_queue.pop_front();
            }
            g.control_queue.push_back(msg);
        }
        self.wake();
    }
}

pub(super) static GLOBAL_SENDER: OnceCell<std::sync::Arc<SenderContext>> = OnceCell::new();

pub fn compute_chart_hash(dir: &Path, info: &ChartInfo) -> Result<(String, Vec<(String, PathBuf, u64)>, u64)> {
    let mut hasher = Sha256::new();
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    for entry in WalkDir::new(dir).follow_links(true) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().file_name().is_some_and(|n| n == ".complete") {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(dir)?
            .to_string_lossy()
            .replace('\\', "/");
        let len = entry.metadata()?.len();
        total_bytes += len;
        files.push((rel, entry.path().to_path_buf(), len));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, path, len) in &files {
        hasher.update(rel.as_bytes());
        hasher.update(len.to_le_bytes());
        if rel == "info.yml" || rel == &info.chart {
            if let Ok(bytes) = std::fs::read(path) {
                hasher.update(&bytes);
            }
        }
    }
    let hash: String = hasher.finalize().encode_hex();
    Ok((hash[..24].to_string(), files, total_bytes))
}

pub(super) fn discover_host_once(udp: &UdpSocket, tournament: bool) -> Option<SocketAddr> {
    let (magic, reply_prefix) = if tournament {
        (TOURNAMENT_DISCOVER_MAGIC, TOURNAMENT_REPLY_PREFIX)
    } else {
        (DISCOVER_MAGIC, REPLY_PREFIX)
    };
    let mut targets = vec![
        SocketAddr::from(([255, 255, 255, 255], DISCOVERY_PORT)),
        SocketAddr::from(([127, 0, 0, 1], DISCOVERY_PORT)),
    ];
    if let Ok(probe) = UdpSocket::bind("0.0.0.0:0") {
        if probe.connect("8.8.8.8:80").is_ok() {
            if let Ok(SocketAddr::V4(local_v4)) = probe.local_addr() {
                let ip = *local_v4.ip();
                if is_private_lan_ipv4(ip) {
                    let o = ip.octets();
                    let sub_bcast = SocketAddr::from(([o[0], o[1], o[2], 255], DISCOVERY_PORT));
                    let sub_gw = SocketAddr::from(([o[0], o[1], o[2], 1], DISCOVERY_PORT));
                    if !targets.contains(&sub_bcast) {
                        targets.push(sub_bcast);
                    }
                    if !targets.contains(&sub_gw) {
                        targets.push(sub_gw);
                    }
                }
            }
        }
    }
    for t in targets {
        let _ = udp.send_to(magic, t);
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut buf = [0u8; 256];
    while Instant::now() < deadline {
        match udp.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if let Some(port_str) = text.strip_prefix(reply_prefix) {
                        if let Ok(port) = port_str.trim().parse::<u16>() {
                            return Some(SocketAddr::new(src.ip(), port));
                        }
                    }
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    None
}

pub(super) fn handle_chart_upload(
    ctx: &SenderContext,
    stream: &mut TcpStream,
    chart_dir: Option<PathBuf>,
    info: ChartInfo,
    config: Config,
) -> std::io::Result<()> {
    let Some(dir) = chart_dir.filter(|p| p.exists()) else {
        return Ok(());
    };
    let Ok((chart_hash, files, total_bytes)) = compute_chart_hash(&dir, &info) else {
        return Ok(());
    };
    let chart_name = info.name.clone();
    let (screen_w, screen_h) = get_local_screen_size();
    write_json(
        stream,
        &ClientMsg::PrepareChart {
            chart_hash: chart_hash.clone(),
            chart_name: chart_name.clone(),
            info,
            config,
            screen_w,
            screen_h,
        },
    )?;
    stream.flush()?;

    // Read until we get matching ChartStatus (skipping HostMsg::Ping / stale frames!)
    let mut cached_res = None;
    for _ in 0..48 {
        let (tag, payload) = read_frame_blocking(stream, Duration::from_secs(15))?;
        if tag != FRAME_JSON {
            continue;
        }
        match serde_json::from_slice::<HostMsg>(&payload) {
            Ok(HostMsg::ChartStatus {
                chart_hash: resp_hash,
                cached,
            }) => {
                if resp_hash == chart_hash {
                    cached_res = Some(cached);
                    break;
                }
            }
            Ok(HostMsg::Ping) | Ok(HostMsg::TimeSyncResp { .. }) => continue,
            Ok(HostMsg::ChartReady) => {
                ctx.set_pc_chart_ready(true);
            }
            Ok(HostMsg::JudgementAck { acked_count }) => {
                if let Ok(mut g) = ctx.outbox.lock() {
                    g.apply_judgement_ack(acked_count);
                }
            }
            Ok(HostMsg::HelloAck { assigned_slot, .. }) => {
                ctx.set_assigned_slot(assigned_slot);
            }
            Ok(HostMsg::OffloadConfig { audio_offload, .. }) => {
                if ctx.is_global {
                    TABLET_AUDIO_OFFLOAD.store(audio_offload, Ordering::SeqCst);
                }
            }
            Ok(HostMsg::TournamentStateSync(sync)) => {
                ctx.set_tournament_sync(sync);
            }
            _ => continue,
        }
    }
    let Some(cached) = cached_res else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "missing ChartStatus reply",
        ));
    };
    if cached {
        if ctx.is_global {
            push_toast(format!("主机已有《{chart_name}》缓存"), ToastKind::Ok);
        }
        return Ok(());
    }

    if ctx.is_global {
        push_toast(
            format!(
                "上传谱面《{chart_name}》({:.1} MB)",
                total_bytes as f64 / (1024.0 * 1024.0)
            ),
            ToastKind::Info,
        );
    }
    write_json(
        stream,
        &ClientMsg::ChartFilesBegin {
            chart_hash: chart_hash.clone(),
            total_files: files.len(),
            total_bytes,
        },
    )?;
    for (rel_path, full_path, _) in files {
        let data = std::fs::read(&full_path)?;
        write_json(
            stream,
            &ClientMsg::ChartFileHeader {
                rel_path,
                size: data.len() as u64,
            },
        )?;
        write_frame(stream, FRAME_BIN, &data)?;
    }
    write_json(
        stream,
        &ClientMsg::ChartFilesCommit {
            chart_hash: chart_hash.clone(),
        },
    )?;
    stream.flush()?;

    // Wait for application-level commit ACK (`ChartStatus { cached: true }`) so bytes sitting in
    // local kernel SO_SNDBUF are guaranteed verified on disk by the server before clearing pending_launch!
    let mut commit_acked = false;
    for _ in 0..96 {
        let (tag, payload) = read_frame_blocking(stream, Duration::from_secs(30))?;
        if tag != FRAME_JSON {
            continue;
        }
        match serde_json::from_slice::<HostMsg>(&payload) {
            Ok(HostMsg::ChartStatus {
                chart_hash: resp_hash,
                cached: true,
            }) if resp_hash == chart_hash => {
                commit_acked = true;
                break;
            }
            Ok(HostMsg::ChartReady) => {
                ctx.set_pc_chart_ready(true);
            }
            Ok(HostMsg::JudgementAck { acked_count }) => {
                if let Ok(mut g) = ctx.outbox.lock() {
                    g.apply_judgement_ack(acked_count);
                }
            }
            Ok(HostMsg::OffloadConfig { audio_offload, .. }) => {
                if ctx.is_global {
                    TABLET_AUDIO_OFFLOAD.store(audio_offload, Ordering::SeqCst);
                }
            }
            Ok(HostMsg::TournamentStateSync(sync)) => {
                ctx.set_tournament_sync(sync);
            }
            _ => continue,
        }
    }
    if !commit_acked {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "missing ChartFilesCommit ACK",
        ));
    }
    if ctx.is_global {
        push_toast(format!("谱面《{chart_name}》已同步"), ToastKind::Ok);
    }
    Ok(())
}

pub(super) fn spawn_sender_context(
    is_global: bool,
    client_id: String,
    player_name: String,
    tournament_mode: bool,
    manual_host: Option<String>,
    cache_root: Option<PathBuf>,
    bind_inbound_ports: bool,
) -> std::sync::Arc<SenderContext> {
    let (wakeup_tx, wakeup_rx) = mpsc::sync_channel::<()>(1);
    let (inbound_tx, inbound_rx) = mpsc::sync_channel::<TcpStream>(2);

    if bind_inbound_ports {
        thread::Builder::new()
            .name("philive-mirror-tablet-udp".to_string())
            .spawn(move || {
                let Ok(sock) = UdpSocket::bind(("0.0.0.0", TABLET_UDP_PORT)) else {
                    return;
                };
                let reply_normal = format!("{PONG_PREFIX}{TABLET_TCP_PORT}");
                let reply_tournament = format!("{TOURNAMENT_PONG_PREFIX}{TABLET_TCP_PORT}");
                let mut buf = [0u8; 256];
                loop {
                    if let Ok((n, src)) = sock.recv_from(&mut buf) {
                        if tablet_tournament_mode() {
                            if tablet_tournament_host().is_none() && &buf[..n] == TOURNAMENT_PING_MAGIC {
                                let _ = sock.send_to(reply_tournament.as_bytes(), src);
                            }
                        } else if get_normal_manual_host().is_none() && &buf[..n] == PING_MAGIC {
                            let _ = sock.send_to(reply_normal.as_bytes(), src);
                        }
                    }
                }
            })
            .ok();

        thread::Builder::new()
            .name("philive-mirror-tablet-tcp".to_string())
            .spawn(move || {
                let Ok(listener) = TcpListener::bind(("0.0.0.0", TABLET_TCP_PORT)) else {
                    return;
                };
                for stream in listener.incoming().flatten() {
                    let _ = inbound_tx.try_send(stream);
                }
            })
            .ok();
    } else {
        drop(inbound_tx);
    }

    let ctx = std::sync::Arc::new(SenderContext {
        is_global,
        client_id,
        player_name,
        local_tournament_mode: AtomicBool::new(tournament_mode),
        local_target_host: Mutex::new(manual_host),
        local_reconnect: AtomicBool::new(false),
        local_connected_peer: Mutex::new(None),
        local_assigned_slot: std::sync::atomic::AtomicU8::new(0),
        local_chart_ready: AtomicBool::new(false),
        local_pc_chart_ready: AtomicBool::new(false),
        local_clock_offset_ms: std::sync::atomic::AtomicI64::new(0),
        local_sync_start_ms: AtomicU64::new(0),
        local_time_sync_req: AtomicBool::new(false),
        local_tournament_judge_mode: std::sync::atomic::AtomicU8::new(1),
        local_tournament_paused: AtomicBool::new(false),
        local_tournament_aborted: AtomicBool::new(false),
        local_tournament_status: Mutex::new(None),
        local_tournament_launch: Mutex::new(None),
        local_tournament_sync: Mutex::new(None),
        local_in_game: AtomicBool::new(false),
        cache_root,
        outbox: Mutex::new(SenderOutboxState::default()),
        wakeup_tx,
    });

    let worker_ctx = std::sync::Arc::clone(&ctx);
    thread::Builder::new()
        .name(if is_global {
            "philive-mirror-sender".to_string()
        } else {
            format!("philive-test-sender-{}", worker_ctx.client_id)
        })
        .spawn(move || run_sender_worker(worker_ctx, wakeup_rx, inbound_rx, bind_inbound_ports))
        .ok();

    ctx
}

pub(super) fn run_sender_worker(
    ctx: std::sync::Arc<SenderContext>,
    wakeup_rx: mpsc::Receiver<()>,
    inbound_rx: mpsc::Receiver<TcpStream>,
    allow_lan_discovery: bool,
) {
    let Ok(udp) = UdpSocket::bind("0.0.0.0:0") else {
        return;
    };
    let _ = udp.set_broadcast(true);
    let _ = udp.set_nonblocking(true);

    let mut tcp: Option<TcpStream> = None;
    let mut handshake_complete = false;
    let mut pending_peer_ip: Option<String> = None;
    let mut last_host_addr: Option<SocketAddr> = None;
    let mut last_discover = Instant::now() - Duration::from_secs(5);
    let mut consecutive_failures: u32 = 0;
    let mut reject_backoff_until: Option<Instant> = None;
    let mut last_reject_toast: Option<(bool, Instant)> = None;
    let mut last_ping = Instant::now();
    let mut last_rtt_probe = Instant::now();
    let mut rtt_probe_sent_at: Option<Instant> = None;
    let mut last_ready_resend = Instant::now();
    let mut last_rx = Instant::now();
    let mut sync_samples: Vec<(u64, i64)> = Vec::with_capacity(3);
    let mut tournament_pending_meta: Option<(String, String, ChartInfo)> = None;
    let mut tournament_rx_done: u64 = 0;
    let mut tournament_rx_total: u64 = 0;
    let mut tournament_rx_files: usize = 0;
    let mut tournament_rx_expected_files: usize = 0;
    let mut last_sent_fast_clock: (f64, f64) = (0.0, 0.0);

    let cleanup_incomplete_tournament_rx =
        |ctx: &SenderContext, meta: &mut Option<(String, String, ChartInfo)>| {
            if let Some((hash, _, _)) = meta.take() {
                let _ = std::fs::remove_dir_all(ctx.tournament_cache_dir().join(hash));
            }
        };

    loop {
        if ctx.outbox.lock().map(|g| g.shutdown).unwrap_or(true) {
            if let Some(s) = tcp.take() {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            break;
        }

        if ctx.take_reconnect_request() {
            if let Some(s) = tcp.take() {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            handshake_complete = false;
            pending_peer_ip = None;
            last_host_addr = None;
            consecutive_failures = 0;
            reject_backoff_until = None;
            last_reject_toast = None;
            ctx.set_connected(None);
            ctx.reset_client_barrier(false);
            cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
        }

        let in_tournament = ctx.is_tournament();
        let manual_target = ctx.manual_target(in_tournament);
        let has_manual_target = manual_target.is_some();
        let backoff_active = reject_backoff_until.is_some_and(|until| Instant::now() < until);

        let build_hello = || {
            let (screen_w, screen_h) = get_local_screen_size();
            let tm = ctx.is_tournament();
            let platform_name = if cfg!(target_os = "android") {
                "Android"
            } else if cfg!(target_env = "ohos") {
                "HarmonyOS"
            } else if cfg!(target_os = "ios") {
                "iOS"
            } else {
                "Windows"
            };
            let client_id = ctx.effective_client_id();
            let auth = crate::auth::build_proof(crate::auth::AuthRole::Client, &client_id);
            ClientMsg::Hello {
                device: if tm {
                    format!("Tournament {platform_name}")
                } else {
                    platform_name.to_string()
                },
                screen_w,
                screen_h,
                protocol_version: MIRROR_PROTOCOL_VERSION,
                client_id,
                player_name: ctx.player_name.clone(),
                slot_hint: None,
                tournament_mode: tm,
                auth,
            }
        };

        if backoff_active || has_manual_target {
            while inbound_rx.try_recv().is_ok() {}
        } else if tcp.is_none() {
            if let Ok(mut stream) = inbound_rx.try_recv() {
                let _ = stream.set_nodelay(true);
                let _ = stream.set_write_timeout(Some(Duration::from_millis(3500)));
                if write_json(&mut stream, &build_hello()).and_then(|_| stream.flush()).is_ok() {
                    let peer_ip = stream
                        .peer_addr()
                        .map(|a| a.ip().to_string())
                        .unwrap_or_else(|_| "PC".to_string());
                    if let Ok(addr) = stream.peer_addr() {
                        last_host_addr = Some(SocketAddr::new(addr.ip(), TCP_PORT));
                    }
                    pending_peer_ip = Some(peer_ip);
                    handshake_complete = false;
                    consecutive_failures = 0;
                    last_rx = Instant::now();
                    last_ping = Instant::now();
                    sync_samples.clear();
                    tcp = Some(stream);
                }
            }
        }

        // Fast adaptive reconnect cadence: 120ms -> 220ms -> 400ms -> 700ms when target is known!
        let retry_interval = if manual_target.is_some() || last_host_addr.is_some() {
            match consecutive_failures {
                0 => Duration::from_millis(120),
                1 => Duration::from_millis(220),
                2 => Duration::from_millis(400),
                _ => Duration::from_millis(700),
            }
        } else {
            Duration::from_millis(650)
        };

        if tcp.is_none() && !backoff_active && last_discover.elapsed() >= retry_interval {
            last_discover = Instant::now();
            let target = if let Some(m) = manual_target {
                Some(m)
            } else if let Some(known) = last_host_addr {
                if allow_lan_discovery && consecutive_failures >= 3 && consecutive_failures % 2 == 1 {
                    discover_host_once(&udp, in_tournament).or(Some(known))
                } else {
                    Some(known)
                }
            } else if allow_lan_discovery {
                discover_host_once(&udp, in_tournament)
            } else {
                None
            };

            if let Some(target) = target {
                let connect_wait = if consecutive_failures < 2 {
                    Duration::from_millis(650)
                } else {
                    Duration::from_millis(1100)
                };
                match TcpStream::connect_timeout(&target, connect_wait) {
                    Ok(mut stream) => {
                        let _ = stream.set_nodelay(true);
                        let _ = stream.set_write_timeout(Some(Duration::from_millis(3500)));
                        if write_json(&mut stream, &build_hello()).and_then(|_| stream.flush()).is_ok() {
                            if !has_manual_target {
                                last_host_addr = Some(target);
                            }
                            pending_peer_ip = Some(target.ip().to_string());
                            handshake_complete = false;
                            consecutive_failures = 0;
                            last_rx = Instant::now();
                            last_ping = Instant::now();
                            sync_samples.clear();
                            tcp = Some(stream);
                        } else {
                            consecutive_failures = consecutive_failures.saturating_add(1);
                        }
                    }
                    Err(_) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                    }
                }
            }
        }

        if tcp.is_some() {
            while inbound_rx.try_recv().is_ok() {}
        }

        // Bidirectional heartbeat (400ms), non-blocking HostMsg drain, and ordered reliable outbox flush
        if let Some(stream) = tcp.as_mut() {
            let mut disconnected = false;
            let _ = stream.set_nonblocking(true);
            loop {
                let mut peek_buf = [0u8; 1];
                match stream.peek(&mut peek_buf) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(_) => {
                        let _ = stream.set_nonblocking(false);
                        match read_frame_blocking(stream, Duration::from_secs(20)) {
                            Ok((FRAME_JSON, payload)) => {
                                last_rx = Instant::now();
                                if let Ok(msg) = serde_json::from_slice::<HostMsg>(&payload) {
                                    match msg {
                                        HostMsg::Ping => {}
                                        HostMsg::HelloAck {
                                            assigned_slot,
                                            resumed_active_chart,
                                            ..
                                        } => {
                                            handshake_complete = true;
                                            consecutive_failures = 0;
                                            if let Ok(mut g) = ctx.outbox.lock() {
                                                let in_game = ctx.is_in_active_game();
                                                if !resumed_active_chart
                                                    && (g.active_launch.is_some() || (ctx.is_global && in_game))
                                                {
                                                    // Full-song catchup from client RePhi cache:
                                                    // In normal mode re-send launch + full judgements;
                                                    // in tournament mode host already holds the chart, so upload full judgements.
                                                    g.rebuild_spool_for_mid_song_catchup(!ctx.is_tournament());
                                                } else if ctx.is_global && in_game {
                                                    // Even when host resumed the chart, replay the full RePhi judgement
                                                    // cache (host deduplicates via seen_judgements) to guarantee zero gaps.
                                                    g.rebuild_spool_for_mid_song_catchup(false);
                                                } else {
                                                    g.rewind_unacked_on_disconnect();
                                                }
                                            }
                                            ctx.set_assigned_slot(assigned_slot);
                                            reject_backoff_until = None;
                                            last_reject_toast = None;
                                            if let Some(ip) = pending_peer_ip.take() {
                                                ctx.set_connected(Some(ip.clone()));
                                                if ctx.is_global && ctx.is_in_active_game() {
                                                    push_toast(
                                                        format!("已连接服务端: {ip}"),
                                                        ToastKind::Ok,
                                                    );
                                                }
                                            }
                                            if ctx.is_tournament() {
                                                if ctx.tournament_status().as_deref().is_some_and(|s| {
                                                    s.starts_with("连接被拒绝")
                                                        || s.starts_with("电脑已切换")
                                                        || s.starts_with("主机")
                                                }) {
                                                    ctx.set_tournament_status(None);
                                                }
                                                sync_samples.clear();
                                                rtt_probe_sent_at = Some(Instant::now());
                                                let _ = write_json(stream, &ClientMsg::TimeSyncReq { t0_ms: mono_ms() });
                                                if ctx.is_chart_ready() {
                                                    let _ = write_json(stream, &ClientMsg::ChartReady);
                                                }
                                                let _ = stream.flush();
                                            } else if ctx.is_global && !ctx.is_in_active_game() {
                                                if let Some(last_s) = LAST_SENT_STATUS
                                                    .get()
                                                    .and_then(|c| c.lock().ok().map(|g| g.clone()))
                                                {
                                                    if !last_s.is_empty() {
                                                        let _ = write_json(
                                                            stream,
                                                            &ClientMsg::StatusUpdate { status: last_s },
                                                        );
                                                        let _ = stream.flush();
                                                    }
                                                }
                                            }
                                        }
                                        HostMsg::ChartReady => {
                                            ctx.set_pc_chart_ready(true);
                                        }
                                        HostMsg::JudgementAck { acked_count } => {
                                            if let Ok(mut g) = ctx.outbox.lock() {
                                                g.apply_judgement_ack(acked_count);
                                            }
                                        }
                                        HostMsg::TimeSyncResp { t0_ms, host_ms } => {
                                            let t1_ms = mono_ms();
                                            let rtt = t1_ms.saturating_sub(t0_ms);
                                            let offset = host_ms as i64 - (t0_ms + rtt / 2) as i64;
                                            rtt_probe_sent_at = None;
                                            let _ = write_json(
                                                stream,
                                                &ClientMsg::RttReport {
                                                    rtt_ms: rtt.min(9999) as u32,
                                                },
                                            );
                                            let _ = stream.flush();
                                            sync_samples.push((rtt, offset));
                                            if sync_samples.len() < 3 {
                                                rtt_probe_sent_at = Some(Instant::now());
                                                let _ = write_json(stream, &ClientMsg::TimeSyncReq { t0_ms: mono_ms() });
                                                let _ = stream.flush();
                                            } else {
                                                let (best_rtt, best_offset) = sync_samples
                                                    .iter()
                                                    .copied()
                                                    .min_by_key(|&(r, _)| r)
                                                    .unwrap_or((rtt, offset));
                                                sync_samples.clear();
                                                ctx.set_clock_offset(best_offset);
                                                let _ = write_json(
                                                    stream,
                                                    &ClientMsg::RttReport {
                                                        rtt_ms: best_rtt.min(9999) as u32,
                                                    },
                                                );
                                                let _ = stream.flush();
                                                if !ctx.is_tournament() && ctx.time_sync_requested() {
                                                    let lead_ms: u64 =
                                                        (350 + best_rtt.saturating_mul(2)).clamp(350, 750);
                                                    let target_local = t1_ms + lead_ms;
                                                    let target_host =
                                                        (target_local as i64 + best_offset).max(0) as u64;
                                                    ctx.set_sync_start_local(target_local);
                                                    let _ = write_json(
                                                        stream,
                                                        &ClientMsg::StartAt {
                                                            target_host_ms: target_host,
                                                        },
                                                    );
                                                    let _ = stream.flush();
                                                }
                                            }
                                        }
                                        HostMsg::ChartStatus { .. } => {}
                                        HostMsg::OffloadConfig { audio_offload, .. } => {
                                            if ctx.is_global {
                                                if ctx.is_tournament() {
                                                    TABLET_AUDIO_OFFLOAD.store(false, Ordering::SeqCst);
                                                } else {
                                                    TABLET_AUDIO_OFFLOAD.store(audio_offload, Ordering::SeqCst);
                                                }
                                            }
                                        }
                                        HostMsg::TournamentPrepareChart {
                                            chart_hash,
                                            chart_name,
                                            info,
                                            judge_mode,
                                            blind_mode,
                                        } => {
                                            if !is_safe_chart_hash(&chart_hash) {
                                                tracing::warn!("rejected unsafe tournament chart_hash");
                                                disconnected = true;
                                                break;
                                            }
                                            if let Ok(mut g) = ctx.outbox.lock() {
                                                g.reset_judgement_window();
                                            }
                                            cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
                                            if ctx.is_global {
                                                set_tablet_blind_chart(blind_mode);
                                            }
                                            ctx.set_tournament_judge_mode(judge_mode);
                                            ctx.set_tournament_paused(false);
                                            ctx.set_tournament_aborted(false);
                                            let disp_name = if blind_mode {
                                                "初见谱".to_string()
                                            } else {
                                                chart_name.clone()
                                            };
                                            let cache_root = ctx.tournament_cache_dir();
                                            let chart_dir = cache_root.join(&chart_hash);
                                            let cached = chart_dir.join(".complete").exists();
                                            let _ = write_json(
                                                stream,
                                                &ClientMsg::TournamentChartStatus {
                                                    chart_hash: chart_hash.clone(),
                                                    cached,
                                                },
                                            );
                                            let _ = stream.flush();
                                            if cached {
                                                ctx.reset_client_barrier(false);
                                                ctx.set_tournament_status(Some(if blind_mode {
                                                    "初见谱已就绪".to_string()
                                                } else {
                                                    format!("《{disp_name}》已就绪")
                                                }));
                                                ctx.set_tournament_launch((chart_dir, info));
                                            } else {
                                                let _ = std::fs::remove_dir_all(&chart_dir);
                                                let _ = std::fs::create_dir_all(&chart_dir);
                                                tournament_pending_meta =
                                                    Some((chart_hash, disp_name.clone(), info));
                                                ctx.set_tournament_status(Some(if blind_mode {
                                                    "接收初见谱...".to_string()
                                                } else {
                                                    format!("接收谱面《{disp_name}》")
                                                }));
                                            }
                                        }
                                        HostMsg::TournamentChartFilesBegin {
                                            total_files,
                                            total_bytes,
                                            ..
                                        } => {
                                            if total_files > MAX_CHART_TRANSFER_FILES
                                                || total_bytes > MAX_CHART_TRANSFER_TOTAL_BYTES
                                            {
                                                cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
                                                disconnected = true;
                                                break;
                                            }
                                            tournament_rx_expected_files = total_files;
                                            tournament_rx_files = 0;
                                            tournament_rx_total = total_bytes;
                                            tournament_rx_done = 0;
                                        }
                                        HostMsg::TournamentChartFileHeader { rel_path, size } => {
                                            if size > MAX_CHART_TRANSFER_FILE_BYTES
                                                || tournament_rx_files >= tournament_rx_expected_files
                                                || tournament_rx_done.saturating_add(size) > MAX_CHART_TRANSFER_TOTAL_BYTES
                                            {
                                                cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
                                                disconnected = true;
                                                break;
                                            }
                                            match read_frame_blocking_capped(
                                                stream,
                                                Duration::from_secs(25),
                                                (size as usize).saturating_add(1),
                                            ) {
                                                Ok((FRAME_BIN, data)) if data.len() as u64 == size => {
                                                    last_rx = Instant::now();
                                                    if let Some((chart_hash, _, _)) = &tournament_pending_meta {
                                                        if let Some(clean_rel) = sanitize_rel_path(&rel_path) {
                                                            let out_path = ctx
                                                                .tournament_cache_dir()
                                                                .join(chart_hash)
                                                                .join(clean_rel);
                                                            if let Some(parent) = out_path.parent() {
                                                                let _ = std::fs::create_dir_all(parent);
                                                            }
                                                            let _ = std::fs::write(out_path, &data);
                                                        }
                                                        tournament_rx_files += 1;
                                                        tournament_rx_done += data.len() as u64;
                                                        let denom = tournament_rx_total.max(1) as f64;
                                                        let pct =
                                                            ((tournament_rx_done as f64 / denom) * 100.0).min(100.0);
                                                        ctx.set_tournament_status(Some(format!(
                                                            "接收谱面 {pct:.0}%"
                                                        )));
                                                    }
                                                }
                                                _ => {
                                                    disconnected = true;
                                                    break;
                                                }
                                            }
                                        }
                                        HostMsg::TournamentChartFilesCommit { chart_hash } => {
                                            if !is_safe_chart_hash(&chart_hash) {
                                                cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
                                                disconnected = true;
                                                break;
                                            }
                                            if let Some((meta_hash, chart_name, info)) =
                                                tournament_pending_meta.take()
                                            {
                                                let chart_dir = ctx.tournament_cache_dir().join(&chart_hash);
                                                if meta_hash == chart_hash
                                                    && tournament_rx_files == tournament_rx_expected_files
                                                    && tournament_rx_done == tournament_rx_total
                                                {
                                                    let _ = std::fs::write(chart_dir.join(".complete"), b"ok");
                                                    ctx.reset_client_barrier(false);
                                                    ctx.set_tournament_status(Some(format!("《{chart_name}》已就绪")));
                                                    ctx.set_tournament_launch((chart_dir, info));
                                                } else {
                                                    let _ = std::fs::remove_dir_all(&chart_dir);
                                                    disconnected = true;
                                                    break;
                                                }
                                            }
                                        }
                                        HostMsg::TournamentConfig { judge_mode } => {
                                            ctx.set_tournament_judge_mode(judge_mode);
                                        }
                                        HostMsg::TournamentPause { paused } => {
                                            ctx.set_tournament_paused(paused);
                                        }
                                        HostMsg::TournamentAbort => {
                                            if let Ok(mut g) = ctx.outbox.lock() {
                                                g.reset_judgement_window();
                                            }
                                            if ctx.is_global {
                                                set_tablet_blind_chart(false);
                                            }
                                            ctx.set_tournament_paused(false);
                                            ctx.set_tournament_aborted(true);
                                            ctx.reset_client_barrier(false);
                                        }
                                        HostMsg::TournamentStartAt { target_host_ms } => {
                                            if ctx.is_global {
                                                set_tablet_blind_chart(false);
                                            }
                                            ctx.set_tournament_paused(false);
                                            ctx.set_tournament_aborted(false);
                                            let offset = ctx.clock_offset();
                                            let target_local = (target_host_ms as i64 - offset).max(1) as u64;
                                            ctx.set_sync_start_local(target_local);
                                        }
                                        HostMsg::TournamentStateSync(sync) => {
                                            ctx.set_tournament_sync(sync);
                                        }
                                        HostMsg::ModeRejected {
                                            host_tournament,
                                            switched,
                                            message,
                                        } => {
                                            disconnected = true;
                                            pending_peer_ip = None;
                                            last_host_addr = None;
                                            reject_backoff_until = Some(Instant::now() + Duration::from_secs(4));
                                            ctx.set_tournament_status(Some(message.clone()));
                                            if ctx.is_tournament() {
                                                ctx.set_tournament_paused(false);
                                                ctx.set_tournament_aborted(true);
                                            }
                                            if ctx.is_global {
                                                let should_toast = switched
                                                    || last_reject_toast.map_or(true, |(prev_htm, t)| {
                                                        prev_htm != host_tournament
                                                            || t.elapsed() >= Duration::from_secs(10)
                                                    });
                                                if should_toast {
                                                    last_reject_toast = Some((host_tournament, Instant::now()));
                                                    push_toast(message, ToastKind::Warn);
                                                }
                                            }
                                            break;
                                        }
                                        HostMsg::AuthRejected { reason } => {
                                            disconnected = true;
                                            pending_peer_ip = None;
                                            last_host_addr = None;
                                            reject_backoff_until = Some(Instant::now() + Duration::from_secs(5));
                                            if ctx.is_global {
                                                push_toast(format!("鉴权失败: {reason}"), ToastKind::Warn);
                                            }
                                            break;
                                        }
                                    }
                                }
                            }
                            Ok(_) => {
                                last_rx = Instant::now();
                            }
                            Err(_) => {
                                disconnected = true;
                                break;
                            }
                        }
                        let _ = stream.set_nonblocking(true);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        break;
                    }
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            let _ = stream.set_nonblocking(false);

            if !disconnected && last_rx.elapsed() > Duration::from_secs(15) {
                disconnected = true;
            }
            if !disconnected
                && handshake_complete
                && !ctx.is_tournament()
                && ctx.is_chart_ready()
                && ctx.is_pc_ready()
                && ctx.sync_start_local() == 0
                && !ctx.swap_time_sync_req(true)
            {
                sync_samples.clear();
                let _ = write_json(stream, &ClientMsg::TimeSyncReq { t0_ms: mono_ms() });
                let _ = stream.flush();
            }
            if !disconnected && last_ping.elapsed() >= Duration::from_millis(400) {
                last_ping = Instant::now();
                if write_json(stream, &ClientMsg::Ping).is_err() {
                    disconnected = true;
                }
            }
            if !disconnected && handshake_complete && last_rtt_probe.elapsed() >= Duration::from_millis(2000) {
                last_rtt_probe = Instant::now();
                rtt_probe_sent_at = Some(Instant::now());
                if write_json(stream, &ClientMsg::TimeSyncReq { t0_ms: mono_ms() }).is_err() {
                    disconnected = true;
                } else {
                    let _ = stream.flush();
                }
            }
            if rtt_probe_sent_at.is_some_and(|t| t.elapsed() > Duration::from_millis(350)) {
                rtt_probe_sent_at = None;
            }
            if !disconnected
                && handshake_complete
                && ctx.is_tournament()
                && ctx.is_chart_ready()
                && last_ready_resend.elapsed() >= Duration::from_millis(1200)
            {
                last_ready_resend = Instant::now();
                if write_json(stream, &ClientMsg::ChartReady).is_err() {
                    disconnected = true;
                } else {
                    let _ = stream.flush();
                }
            }

            // Ordered reliable outbox drain (ONLY after Hello -> HelloAck handshake completes!)
            if !disconnected && handshake_complete {
                // 1. Pending chart upload (retained on error so reconnect retries automatically)
                let launch_item = ctx
                    .outbox
                    .lock()
                    .ok()
                    .and_then(|g| g.pending_launch.clone());
                if let Some((ep, chart_dir, info, config)) = launch_item {
                    match handle_chart_upload(&ctx, stream, chart_dir, info, config) {
                        Ok(()) => {
                            last_rx = Instant::now();
                            last_ping = Instant::now();
                            if let Ok(mut g) = ctx.outbox.lock() {
                                if g.pending_launch.as_ref().is_some_and(|p| p.0 == ep) {
                                    g.pending_launch = None;
                                }
                            }
                        }
                        Err(_) => {
                            disconnected = true;
                        }
                    }
                }

                // 2. Reliable sliding-window judgement spool:
                //    Stream unsent (`seq > sent_judge_seq`) events immediately at 0-RTT;
                //    retain in `judgement_spool` until `HostMsg::JudgementAck` confirms server receipt,
                //    rewinding `sent_judge_seq = acked_judge_seq` on any TCP disconnect so bytes lost in
                //    local OS `SO_SNDBUF` or Wi-Fi router queues are 100% retransmitted on reconnect!
                while !disconnected {
                    let batch_opt = ctx.outbox.lock().ok().and_then(|mut g| {
                        let mut batch = Vec::new();
                        let mut max_seq = g.sent_judge_seq;
                        for (seq, ev) in g.judgement_spool.iter() {
                            if *seq > g.sent_judge_seq {
                                batch.push(ev.clone());
                                max_seq = *seq;
                                if batch.len() >= 64 {
                                    break;
                                }
                            }
                        }
                        if batch.is_empty() {
                            return None;
                        }
                        let ep = g.launch_epoch;
                        let fast = g.latest_fast.take();
                        Some((ep, max_seq, batch, fast))
                    });
                    let Some((ep, max_seq, batch, fast_opt)) = batch_opt else {
                        break;
                    };
                    let (phase, tm_now, res_time, paused, touches) = if let Some(ref f) = fast_opt {
                        last_sent_fast_clock = (f.tm_now, f.res_time);
                        (f.state_phase, f.tm_now, f.res_time, f.paused, f.touches.as_slice())
                    } else {
                        let jt = match batch.last() {
                            Some(MirrorJudgeEvent::HoldStart { time, .. })
                            | Some(MirrorJudgeEvent::Judged { time, .. }) => *time,
                            None => last_sent_fast_clock.1,
                        };
                        (2u8, last_sent_fast_clock.0.max(jt), last_sent_fast_clock.1.max(jt), false, &[][..])
                    };
                    let bytes = encode_fast_frame(phase, tm_now, res_time, paused, touches, &batch);
                    if write_frame(stream, FRAME_FAST_SYNC, &bytes)
                        .and_then(|_| stream.flush())
                        .is_ok()
                    {
                        last_ping = Instant::now();
                        if let Ok(mut g) = ctx.outbox.lock() {
                            if g.launch_epoch == ep && max_seq > g.sent_judge_seq {
                                g.sent_judge_seq = max_seq;
                            }
                        }
                    } else {
                        if let Some(f) = fast_opt {
                            if let Ok(mut g) = ctx.outbox.lock() {
                                if g.latest_fast.is_none() {
                                    g.latest_fast = Some(f);
                                }
                            }
                        }
                        disconnected = true;
                        break;
                    }
                }

                // 2b. Optional raw duplicate fast-frame test injections
                while !disconnected {
                    let raw_opt = ctx
                        .outbox
                        .lock()
                        .ok()
                        .and_then(|mut g| g.raw_fast_inject.pop_front());
                    let Some(raw) = raw_opt else {
                        break;
                    };
                    if write_frame(stream, FRAME_FAST_SYNC, &raw)
                        .and_then(|_| stream.flush())
                        .is_ok()
                    {
                        last_ping = Instant::now();
                    } else {
                        disconnected = true;
                        break;
                    }
                }

                // 3. Reliable control messages (hold `ChartEnd` until all judgements are server-ACKed!)
                while !disconnected {
                    let msg_opt = ctx.outbox.lock().ok().and_then(|g| {
                        let front = g.control_queue.front()?;
                        if matches!(front, ClientMsg::ChartEnd) && !g.judgement_spool.is_empty() {
                            return None;
                        }
                        Some(front.clone())
                    });
                    let Some(msg) = msg_opt else {
                        break;
                    };
                    if write_json(stream, &msg).and_then(|_| stream.flush()).is_ok() {
                        last_ping = Instant::now();
                        if let Ok(mut g) = ctx.outbox.lock() {
                            g.control_queue.pop_front();
                        }
                    } else {
                        disconnected = true;
                        break;
                    }
                }

                // 4. Coalesced latest 60Hz clock/touch frame (zero queue backlog under packet-loss stalls!)
                if !disconnected {
                    let fast_opt = ctx.outbox.lock().ok().and_then(|mut g| g.latest_fast.take());
                    if let Some(f) = fast_opt {
                        last_sent_fast_clock = (f.tm_now, f.res_time);
                        let bytes = encode_fast_frame(
                            f.state_phase,
                            f.tm_now,
                            f.res_time,
                            f.paused,
                            &f.touches,
                            &[],
                        );
                        if write_frame(stream, FRAME_FAST_SYNC, &bytes).is_ok() {
                            last_ping = Instant::now();
                        } else {
                            disconnected = true;
                        }
                    }
                }
            }

            if disconnected {
                let was_connected = handshake_complete;
                tcp = None;
                handshake_complete = false;
                pending_peer_ip = None;
                if let Ok(mut g) = ctx.outbox.lock() {
                    g.rewind_unacked_on_disconnect();
                }
                cleanup_incomplete_tournament_rx(&ctx, &mut tournament_pending_meta);
                if ctx.is_global && !ctx.is_in_active_game() {
                    TABLET_AUDIO_OFFLOAD.store(false, Ordering::SeqCst);
                }
                if was_connected && ctx.is_global && ctx.is_in_active_game() {
                    push_toast("与服务端断开连接，正在重连...", ToastKind::Warn);
                }
                ctx.set_connected(None);
                ctx.reset_client_barrier(true);
            }
        }

        let wait_ms = if tcp.is_none() {
            25
        } else if rtt_probe_sent_at.is_some() {
            1
        } else {
            16
        };
        let _ = wakeup_rx.recv_timeout(Duration::from_millis(wait_ms));
    }
}

pub(super) fn global_sender() -> &'static std::sync::Arc<SenderContext> {
    GLOBAL_SENDER.get_or_init(|| {
        spawn_sender_context(
            true,
            String::new(),
            String::new(),
            false,
            None,
            None,
            true,
        )
    })
}

pub fn notify_chart_launch(chart_dir: Option<PathBuf>, info: &ChartInfo, config: &Config) {
    if !sender_enabled() {
        return;
    }
    global_sender().enqueue_launch(chart_dir, info.clone(), config.clone());
}

pub fn send_frame(
    state_phase: u8,
    tm_now: f64,
    res_time: f64,
    paused: bool,
    touches: &[(f32, f32)],
    judgements: &[MirrorJudgeEvent],
) {
    if !sender_enabled() {
        return;
    }
    global_sender().enqueue_frame(state_phase, tm_now, res_time, paused, touches, judgements);
}

pub fn send_reset() {
    if !sender_enabled() {
        return;
    }
    global_sender().enqueue_reset();
}

pub fn send_chart_end() {
    if !sender_enabled() {
        return;
    }
    global_sender().enqueue_chart_end();
}

