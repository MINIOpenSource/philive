//! Automated network stability and chaos test endpoints (`HeadlessMirrorClient`).

#[allow(unused_imports)]
use super::*;

// ==================== AUTOMATED STABILITY & NETWORK CHAOS TEST ENDPOINTS ====================

/// Starts an isolated Mirror Host TCP acceptor on `127.0.0.1:0` (ephemeral port) running the
/// full production `handle_client_connection` protocol handler without requiring fixed port 29483.
pub fn start_ephemeral_host_server() -> std::io::Result<SocketAddr> {
    let _ = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    thread::Builder::new()
        .name(format!("philive-test-host-{}", addr.port()))
        .spawn(move || {
            for incoming in listener.incoming().flatten() {
                if let Ok(peer) = incoming.peer_addr() {
                    thread::spawn(move || handle_client_connection(incoming, peer));
                }
            }
        })
        .ok();
    Ok(addr)
}

/// Resets host receiver/hub state and sets an optional isolated cache directory for integration tests.
pub fn reset_host_test_state(tournament_mode: bool, cache_dir: Option<PathBuf>) {
    if let Ok(mut g) = TEST_HOST_CACHE_ROOT.get_or_init(|| Mutex::new(None)).lock() {
        *g = cache_dir;
    }
    NORMAL_DISCONNECT_GRACE_MS.store(15_000, Ordering::SeqCst);
    if let Ok(mut g) = ACTIVE_STUDIO_LAUNCH.get_or_init(|| Mutex::new(None)).lock() {
        *g = None;
    }
    TOURNAMENT_ROUND_PLAYING.store(false, Ordering::SeqCst);
    TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_TOTAL_NOTES.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_MODE.store(tournament_mode, Ordering::SeqCst);
    set_hub_max_clients(if tournament_mode { 16 } else { 1 });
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
    if let Ok(mut g) = hub_registry().lock() {
        for (_, ks) in g.kill_streams.drain() {
            let _ = ks.shutdown(std::net::Shutdown::Both);
        }
        g.sessions.clear();
        g.senders.clear();
        g.timelines.clear();
        g.saved_scores.clear();
        g.last_round_base_scores.clear();
        g.active_slot = 0;
        g.round_committed = false;
        g.chart_note_meta.clear();
        g.chart_track_length = 0.0;
    }
    if let Ok(mut ns) = normal_active_session().lock() {
        *ns = NormalActiveSession::default();
    }
    if let Ok(mut g) = RECEIVER_SHARED
        .get_or_init(|| Mutex::new(ReceiverShared::default()))
        .lock()
    {
        g.pending_launch = None;
        g.transfer_progress = None;
        g.game_events.clear();
    }
    HOST_HAS_CLIENT.store(false, Ordering::SeqCst);
    set_connected_peer(None);
    clear_recent_mode_rejected_ips();
    reset_barrier();
    crate::tournament::reset_tournament_engine_for_test();
}

pub fn take_pending_host_launch() -> Option<(PathBuf, ChartInfo, Config)> {
    RECEIVER_SHARED
        .get()
        .and_then(|s| s.lock().ok().and_then(|mut g| g.pending_launch.take()))
}

pub fn drain_test_host_events() -> Vec<GameSyncEvent> {
    RECEIVER_SHARED
        .get()
        .and_then(|s| s.lock().ok().map(|mut g| g.game_events.drain(..).collect()))
        .unwrap_or_default()
}

/// Multi-instance headless client running the exact production `SenderContext` outbox,
/// spooling, coalescing, transfer, and fast-reconnect worker against a target host/proxy address.
pub struct HeadlessMirrorClient {
    ctx: std::sync::Arc<SenderContext>,
}

impl HeadlessMirrorClient {
    pub fn spawn(
        client_id: &str,
        player_name: &str,
        tournament_mode: bool,
        target_host: SocketAddr,
        cache_root: PathBuf,
    ) -> Self {
        let ctx = spawn_sender_context(
            false,
            client_id.to_string(),
            player_name.to_string(),
            tournament_mode,
            Some(target_host.to_string()),
            Some(cache_root),
            false,
        );
        Self { ctx }
    }

    pub fn is_connected(&self) -> bool {
        self.ctx.connected_peer().is_some()
    }

    pub fn assigned_slot(&self) -> u8 {
        self.ctx.local_assigned_slot.load(Ordering::Relaxed)
    }

    pub fn set_target_host(&self, target: SocketAddr) {
        if let Ok(mut g) = self.ctx.local_target_host.lock() {
            *g = Some(target.to_string());
        }
        self.ctx.local_reconnect.store(true, Ordering::SeqCst);
        self.ctx.wake();
    }

    pub fn notify_chart_launch(&self, chart_dir: PathBuf, info: &ChartInfo, config: &Config) {
        self.ctx
            .enqueue_launch(Some(chart_dir), info.clone(), config.clone());
    }

    pub fn notify_chart_ready(&self) {
        self.ctx.set_chart_ready_and_enqueue();
    }

    pub fn send_frame(
        &self,
        state_phase: u8,
        tm_now: f64,
        res_time: f64,
        paused: bool,
        touches: &[(f32, f32)],
        judgements: &[MirrorJudgeEvent],
    ) {
        self.ctx
            .enqueue_frame(state_phase, tm_now, res_time, paused, touches, judgements);
    }

    pub fn send_bp_select(&self, chart_key: String, is_pick: bool) {
        self.ctx
            .enqueue_control(ClientMsg::TournamentBpSelect { chart_key, is_pick }, false);
    }

    pub fn send_reset(&self) {
        self.ctx.enqueue_reset();
    }

    pub fn send_chart_end(&self) {
        self.ctx.enqueue_chart_end();
    }

    pub fn take_tournament_launch(&self) -> Option<(PathBuf, ChartInfo)> {
        self.ctx
            .local_tournament_launch
            .lock()
            .ok()
            .and_then(|mut g| g.take())
    }

    pub fn tournament_sync_state(&self) -> Option<crate::tournament::TournamentSyncPayload> {
        self.ctx
            .local_tournament_sync
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn is_sync_start_ready(&self) -> bool {
        let target = self.ctx.sync_start_local();
        target > 0 && mono_ms() >= target
    }

    pub fn inject_raw_duplicate_frame(&self, t: f64, ev: MirrorJudgeEvent) {
        let bytes = encode_fast_frame(2, t, t, false, &[], &[ev]);
        if let Ok(mut g) = self.ctx.outbox.lock() {
            g.raw_fast_inject.push_back(bytes);
        }
        self.ctx.wake();
    }

    pub fn pending_judgement_count(&self) -> usize {
        self.ctx
            .outbox
            .lock()
            .map(|g| g.judgement_spool.len())
            .unwrap_or(0)
    }

    pub fn shutdown(&self) {
        if let Ok(mut g) = self.ctx.outbox.lock() {
            g.shutdown = true;
        }
        self.ctx.wake();
    }
}

impl Drop for HeadlessMirrorClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}
