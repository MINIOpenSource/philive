use image::{ImageBuffer, Rgb};
use prpr::{
    config::Config,
    info::ChartInfo,
    mirror::{
        compute_tournament_settlement, drain_test_host_events, host_tournament_import_pool_zips,
        host_tournament_start_all, list_hub_clients, notify_tournament_round_ended,
        reset_host_test_state, set_normal_disconnect_grace_ms, start_ephemeral_host_server,
        take_pending_host_launch, GameSyncEvent, HeadlessMirrorClient, MirrorJudgeEvent,
    },
    tournament::{
        get_match_summary, list_pool, set_tournament_format, start_standard_bp,
        toggle_auto_dispatch_pick, upsert_roster_binding, PoolItemStatus, TournamentFormat,
    },
};
use rand::{rngs::StdRng, Rng, SeedableRng};
use std::{
    collections::HashSet,
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

// ==================== PROGRAMMABLE L4 NETWORK IMPAIRMENT CONTROLLER ====================

#[derive(Clone, Copy, Debug)]
pub struct ChaosProfile {
    pub base_latency_ms: u64,
    pub jitter_ms: u64,
    pub loss_stall_pct: u8,
    pub stall_min_ms: u64,
    pub stall_max_ms: u64,
    pub bandwidth_kbps: u64,
    pub max_chunk_bytes: usize,
}

impl ChaosProfile {
    pub fn clean_lan() -> Self {
        Self {
            base_latency_ms: 1,
            jitter_ms: 1,
            loss_stall_pct: 0,
            stall_min_ms: 0,
            stall_max_ms: 0,
            bandwidth_kbps: 0,
            max_chunk_bytes: 16384,
        }
    }

    pub fn weak_wifi() -> Self {
        Self {
            base_latency_ms: 28,
            jitter_ms: 35,
            loss_stall_pct: 14,
            stall_min_ms: 70,
            stall_max_ms: 190,
            bandwidth_kbps: 512,
            max_chunk_bytes: 512,
        }
    }

    pub fn severe_packet_loss() -> Self {
        Self {
            base_latency_ms: 45,
            jitter_ms: 55,
            loss_stall_pct: 22,
            stall_min_ms: 110,
            stall_max_ms: 310,
            bandwidth_kbps: 192,
            max_chunk_bytes: 17,
        }
    }
}

#[derive(Default, Debug)]
pub struct ChaosStats {
    pub accepted_conns: AtomicUsize,
    pub severed_conns: AtomicUsize,
    pub injected_stalls: AtomicUsize,
    pub bytes_c2s: AtomicU64,
    pub bytes_s2c: AtomicU64,
}

struct ChaosShared {
    profile: Mutex<ChaosProfile>,
    blackout: AtomicBool,
    shutdown: AtomicBool,
    active_pairs: Mutex<Vec<(TcpStream, TcpStream)>>,
    stats: ChaosStats,
}

pub struct NetChaosProxy {
    listen_addr: SocketAddr,
    shared: Arc<ChaosShared>,
}

impl NetChaosProxy {
    pub fn start(target_addr: SocketAddr, initial_profile: ChaosProfile, seed: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind chaos proxy");
        let listen_addr = listener.local_addr().expect("chaos proxy local_addr");
        let shared = Arc::new(ChaosShared {
            profile: Mutex::new(initial_profile),
            blackout: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            active_pairs: Mutex::new(Vec::new()),
            stats: ChaosStats::default(),
        });

        let accept_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name(format!("chaos-proxy-{}", listen_addr.port()))
            .spawn(move || {
                let mut conn_idx = 0u64;
                for incoming in listener.incoming().flatten() {
                    if accept_shared.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    if accept_shared.blackout.load(Ordering::SeqCst) {
                        let _ = incoming.shutdown(Shutdown::Both);
                        continue;
                    }
                    let Ok(upstream) = TcpStream::connect_timeout(&target_addr, Duration::from_millis(800)) else {
                        let _ = incoming.shutdown(Shutdown::Both);
                        continue;
                    };
                    let _ = incoming.set_nodelay(true);
                    let _ = upstream.set_nodelay(true);
                    accept_shared.stats.accepted_conns.fetch_add(1, Ordering::SeqCst);

                    if let (Ok(c_kill), Ok(u_kill)) = (incoming.try_clone(), upstream.try_clone()) {
                        if let Ok(mut g) = accept_shared.active_pairs.lock() {
                            g.push((c_kill, u_kill));
                        }
                    }

                    let Ok(c_read) = incoming.try_clone() else { continue };
                    let Ok(u_read) = upstream.try_clone() else { continue };
                    let c_write = incoming;
                    let u_write = upstream;

                    conn_idx += 1;
                    let s_c2s = Arc::clone(&accept_shared);
                    let seed_c2s = seed ^ (conn_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                    thread::spawn(move || pump_impaired(c_read, u_write, s_c2s, true, seed_c2s));

                    let s_s2c = Arc::clone(&accept_shared);
                    let seed_s2c = seed ^ (conn_idx.wrapping_mul(0xBF58_476D_1CE4_E5B9));
                    thread::spawn(move || pump_impaired(u_read, c_write, s_s2c, false, seed_s2c));
                }
            })
            .expect("spawn chaos proxy acceptor");

        Self {
            listen_addr,
            shared,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.listen_addr
    }

    pub fn set_profile(&self, profile: ChaosProfile) {
        if let Ok(mut g) = self.shared.profile.lock() {
            *g = profile;
        }
    }

    pub fn set_blackout(&self, blackout: bool) {
        self.shared.blackout.store(blackout, Ordering::SeqCst);
        if blackout {
            self.sever_all_active_connections();
        }
    }

    pub fn sever_all_active_connections(&self) {
        if let Ok(mut g) = self.shared.active_pairs.lock() {
            for (c, u) in g.drain(..) {
                let _ = c.shutdown(Shutdown::Both);
                let _ = u.shutdown(Shutdown::Both);
                self.shared.stats.severed_conns.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    pub fn stats(&self) -> &ChaosStats {
        &self.shared.stats
    }
}

impl Drop for NetChaosProxy {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.sever_all_active_connections();
        let _ = TcpStream::connect_timeout(&self.listen_addr, Duration::from_millis(50));
    }
}

fn pump_impaired(
    mut reader: TcpStream,
    mut writer: TcpStream,
    shared: Arc<ChaosShared>,
    is_c2s: bool,
    seed: u64,
) {
    let (tx, rx) = std::sync::mpsc::sync_channel::<(Instant, Vec<u8>, usize)>(512);
    let writer_shared = Arc::clone(&shared);
    let writer_handle = thread::spawn(move || {
        while let Ok((deliver_at, data, frag_cap)) = rx.recv() {
            if writer_shared.shutdown.load(Ordering::Relaxed)
                || writer_shared.blackout.load(Ordering::Relaxed)
            {
                break;
            }
            let now = Instant::now();
            if deliver_at > now {
                thread::sleep(deliver_at - now);
            }
            if writer_shared.blackout.load(Ordering::Relaxed) {
                break;
            }
            let step = frag_cap.max(1);
            let mut ok = true;
            for slice in data.chunks(step) {
                if writer.write_all(slice).is_err() {
                    ok = false;
                    break;
                }
            }
            if !ok || writer.flush().is_err() {
                break;
            }
            if is_c2s {
                writer_shared
                    .stats
                    .bytes_c2s
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
            } else {
                writer_shared
                    .stats
                    .bytes_s2c
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
            }
        }
        let _ = writer.shutdown(Shutdown::Both);
    });

    let mut rng = StdRng::seed_from_u64(seed);
    let mut raw_buf = [0u8; 4096];
    let mut window_start = Instant::now();
    let mut window_bytes: u64 = 0;
    let mut prev_deliver_at = Instant::now();

    loop {
        if shared.shutdown.load(Ordering::Relaxed) || shared.blackout.load(Ordering::Relaxed) {
            break;
        }
        let prof = shared
            .profile
            .lock()
            .map(|g| *g)
            .unwrap_or_else(|_| ChaosProfile::clean_lan());
        let n = match reader.read(&mut raw_buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if shared.blackout.load(Ordering::Relaxed) {
            break;
        }

        // Bandwidth token-bucket throttling
        if prof.bandwidth_kbps > 0 {
            let bytes_per_sec = prof.bandwidth_kbps * 1024;
            window_bytes += n as u64;
            let expected_secs = window_bytes as f64 / bytes_per_sec as f64;
            let elapsed_secs = window_start.elapsed().as_secs_f64();
            if expected_secs > elapsed_secs {
                let sleep_s = (expected_secs - elapsed_secs).min(1.5);
                thread::sleep(Duration::from_secs_f64(sleep_s));
            }
            if window_start.elapsed() >= Duration::from_millis(500) {
                window_start = Instant::now();
                window_bytes = 0;
            }
        }

        // Simulated TCP packet-loss RTO retransmission stall (Head-of-Line pause)
        let mut extra_stall_ms = 0u64;
        if prof.loss_stall_pct > 0 && rng.gen_range(0..100) < prof.loss_stall_pct {
            let lo = prof.stall_min_ms;
            let hi = prof.stall_max_ms.max(lo);
            extra_stall_ms = rng.gen_range(lo..=hi);
            shared.stats.injected_stalls.fetch_add(1, Ordering::Relaxed);
        }

        let jitter = if prof.jitter_ms > 0 {
            rng.gen_range(0..=prof.jitter_ms)
        } else {
            0
        };
        let target_t = Instant::now() + Duration::from_millis(prof.base_latency_ms + jitter + extra_stall_ms);
        let deliver_at = target_t.max(prev_deliver_at);
        prev_deliver_at = deliver_at;

        if tx
            .send((deliver_at, raw_buf[..n].to_vec(), prof.max_chunk_bytes.max(1)))
            .is_err()
        {
            break;
        }
    }
    drop(tx);
    let _ = reader.shutdown(Shutdown::Both);
    let _ = writer_handle.join();
}

// ==================== SYNTHETIC CHART & PAYLOAD BUILDERS ====================

fn build_valid_wav_bytes(duration_ms: u32) -> Vec<u8> {
    let sample_rate = 8000u32;
    let num_samples = (sample_rate * duration_ms) / 1000;
    let data_bytes = num_samples * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    out.resize(44 + data_bytes as usize, 0u8);
    out
}

fn build_rpe_chart_json(total_notes: usize) -> String {
    let mut notes = Vec::with_capacity(total_notes);
    for i in 0..total_notes {
        let kind = match i % 4 {
            0 => 1, // Tap
            1 => 2, // Hold
            2 => 4, // Drag
            _ => 3, // Flick
        };
        let beat = i as i32;
        let end_beat = if kind == 2 { beat + 1 } else { beat };
        notes.push(format!(
            r#"{{"type":{kind},"startTime":[{beat},0,4],"endTime":[{end_beat},0,4],"positionX":0.0,"above":1,"isFake":0,"speed":1.0,"size":1.0,"alpha":255,"visibleTime":999999.0,"yOffset":0.0}}"#
        ));
    }
    format!(
        r#"{{"META":{{"RPEVersion":140,"name":"StabilityTest","id":"1001","song":"music.wav","background":"illust.png","composer":"PhiLive","charter":"NetChaos","level":"IN Lv.15"}},"BPMList":[{{"bpm":120.0,"startTime":[0,0,1]}}],"judgeLineList":[{{"Name":"Main","notes":[{}]}}]"#,
        notes.join(",")
    ) + "}"
}

fn create_synthetic_chart_dir(
    root: &Path,
    folder_name: &str,
    title: &str,
    level: &str,
    total_notes: usize,
    wav_duration_ms: u32,
) -> (PathBuf, ChartInfo) {
    let dir = root.join(folder_name);
    std::fs::create_dir_all(&dir).expect("create chart dir");

    let info = ChartInfo {
        id: Some(70001),
        name: title.to_string(),
        difficulty: 15.4,
        level: level.to_string(),
        charter: "MINI QA".to_string(),
        composer: "PhiLive Audio".to_string(),
        illustrator: "PhiLive Art".to_string(),
        chart: "chart.json".to_string(),
        music: "music.wav".to_string(),
        illustration: "illust.png".to_string(),
        ..Default::default()
    };

    let yml = serde_yaml::to_string(&info).expect("serialize info.yml");
    std::fs::write(dir.join("info.yml"), yml).expect("write info.yml");
    std::fs::write(dir.join("chart.json"), build_rpe_chart_json(total_notes)).expect("write chart.json");
    std::fs::write(dir.join("music.wav"), build_valid_wav_bytes(wav_duration_ms)).expect("write music.wav");

    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(160, 90, |x, y| {
        Rgb([(x % 255) as u8, ((y * 2) % 255) as u8, 180u8])
    });
    img.save(dir.join("illust.png")).expect("write illust.png");

    (dir, info)
}

fn pack_chart_dir_to_pez(chart_dir: &Path, out_zip: &Path) {
    let f = std::fs::File::create(out_zip).expect("create pez");
    let mut zip = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for name in ["info.yml", "chart.json", "music.wav", "illust.png"] {
        zip.start_file(name, opts).expect("zip start_file");
        let bytes = std::fs::read(chart_dir.join(name)).expect("read chart file");
        zip.write_all(&bytes).expect("zip write");
    }
    zip.finish().expect("zip finish");
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    pred()
}

// ==================== END-TO-END STABILITY TEST SUITE ====================

#[test]
fn run_full_weak_network_and_disconnect_stability_suite() {
    let sandbox = TempDir::new().expect("create temp sandbox");
    std::env::set_var("PHILIVE_DATA_DIR", sandbox.path().join("appdata"));

    let host_addr = start_ephemeral_host_server().expect("start ephemeral host server");
    println!("[Toolchain] Ephemeral Mirror Host listening on {host_addr}");

    // ------------------------------------------------------------------------
    // SCENARIO 1: Normal Mode under Severe Packet-Loss Stalls, 17-Byte TCP
    //             Fragmentation, High Jitter, and 192 KB/s Bandwidth Cap
    // ------------------------------------------------------------------------
    println!("[Scenario 1] Normal Mode: 500 notes + 1200 touch frames under severe packet loss & 17-byte fragmentation...");
    let host_cache_1 = sandbox.path().join("host_cache_1");
    reset_host_test_state(false, Some(host_cache_1));

    let (chart_dir_1, chart_info_1) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s1",
        "Severe Loss Symphony",
        "IN Lv.15",
        500,
        6000,
    );
    let proxy_1 = NetChaosProxy::start(host_addr, ChaosProfile::severe_packet_loss(), 0xA11CE01);
    let client_1 = HeadlessMirrorClient::spawn(
        "tab-normal-s1",
        "NormalTester",
        false,
        proxy_1.addr(),
        sandbox.path().join("client_cache_1"),
    );
    assert!(
        wait_until(Duration::from_secs(6), || client_1.is_connected()),
        "Scenario 1: client failed to connect through severe-loss proxy"
    );

    client_1.notify_chart_launch(chart_dir_1, &chart_info_1, &Config::default());
    assert!(
        wait_until(Duration::from_secs(15), || take_pending_host_launch().is_some()),
        "Scenario 1: chart upload did not complete under severe packet loss & fragmentation"
    );

    // Stream 500 notes (including HoldStart + Judged for every 4th note) alongside 120Hz touch frames
    let mut expected_keys_1: HashSet<(u32, u32, u8)> = HashSet::new();
    for i in 0..500u32 {
        let t = 0.5 + i as f64 * 0.02;
        let mut batch = Vec::new();
        if i % 4 == 1 {
            let hs = MirrorJudgeEvent::HoldStart {
                time: t,
                line_id: 0,
                note_id: i,
                perfect: true,
            };
            expected_keys_1.insert(hs.dedup_key());
            batch.push(hs);
        }
        let jd = MirrorJudgeEvent::Judged {
            time: t + 0.005,
            line_id: 0,
            note_id: i,
            kind: 0,
            diff: 0.002,
        };
        expected_keys_1.insert(jd.dedup_key());
        batch.push(jd);

        // Emit two pure touch frames between note hits to test ephemeral coalescing under TCP stalls
        client_1.send_frame(2, t, t, false, &[(0.15, -0.2)], &[]);
        client_1.send_frame(2, t + 0.002, t + 0.002, false, &[(0.18, -0.2)], &[]);
        client_1.send_frame(2, t + 0.005, t + 0.005, false, &[(0.20, -0.2)], &batch);
        if i % 25 == 0 {
            thread::sleep(Duration::from_millis(8));
        }
    }
    client_1.send_chart_end();

    let mut received_keys_1: Vec<(u32, u32, u8)> = Vec::new();
    let mut got_end_1 = false;
    let ok_1 = wait_until(Duration::from_secs(20), || {
        for ev in drain_test_host_events() {
            match ev {
                GameSyncEvent::Frame { judgements, .. } => {
                    for j in judgements {
                        received_keys_1.push(j.dedup_key());
                    }
                }
                GameSyncEvent::ChartEnd => got_end_1 = true,
                GameSyncEvent::Reset => {}
            }
        }
        got_end_1 && received_keys_1.len() == expected_keys_1.len()
    });
    assert!(
        ok_1,
        "Scenario 1: expected {} judgement events + ChartEnd, got {} (got_end={got_end_1})",
        expected_keys_1.len(),
        received_keys_1.len()
    );
    let unique_1: HashSet<_> = received_keys_1.iter().copied().collect();
    assert_eq!(
        unique_1.len(),
        expected_keys_1.len(),
        "Scenario 1: duplicate judgements detected!"
    );
    println!(
        "[Scenario 1] PASS — {}/{} judgements delivered intact across {} injected packet-loss stalls!",
        unique_1.len(),
        expected_keys_1.len(),
        proxy_1.stats().injected_stalls.load(Ordering::Relaxed)
    );
    client_1.shutdown();
    drop(proxy_1);

    // ------------------------------------------------------------------------
    // SCENARIO 2: Normal Mode Mid-Song 1.8s Hard Link Drop + 90 Offline Hits
    //             + Seamless Grace Window Recovery (Zero Premature Abort!)
    // ------------------------------------------------------------------------
    println!("[Scenario 2] Normal Mode: Mid-song 1.8s hard TCP drop + 90 offline judgements catch-up...");
    let host_cache_2 = sandbox.path().join("host_cache_2");
    reset_host_test_state(false, Some(host_cache_2));
    set_normal_disconnect_grace_ms(8_000);

    let (chart_dir_2, chart_info_2) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s2",
        "Reconnect Horizon",
        "IN Lv.15",
        300,
        4000,
    );
    let proxy_2 = NetChaosProxy::start(host_addr, ChaosProfile::weak_wifi(), 0xB22CE02);
    let client_2 = HeadlessMirrorClient::spawn(
        "tab-normal-s2",
        "RoamPlayer",
        false,
        proxy_2.addr(),
        sandbox.path().join("client_cache_2"),
    );
    assert!(wait_until(Duration::from_secs(5), || client_2.is_connected()));
    client_2.notify_chart_launch(chart_dir_2, &chart_info_2, &Config::default());
    assert!(wait_until(Duration::from_secs(10), || take_pending_host_launch().is_some()));

    let mut received_notes_2: Vec<u32> = Vec::new();
    let mut premature_chart_end = false;

    // Phase A: 120 notes online
    for i in 0..120u32 {
        let t = 1.0 + i as f64 * 0.03;
        client_2.send_frame(
            2,
            t,
            t,
            false,
            &[(0.0, 0.0)],
            &[MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: i,
                kind: 0,
                diff: 0.0,
            }],
        );
    }
    assert!(wait_until(Duration::from_secs(6), || {
        for ev in drain_test_host_events() {
            match ev {
                GameSyncEvent::Frame { judgements, .. } => {
                    for j in judgements {
                        if let MirrorJudgeEvent::Judged { note_id, .. } = j {
                            received_notes_2.push(note_id);
                        }
                    }
                }
                GameSyncEvent::ChartEnd => premature_chart_end = true,
                _ => {}
            }
        }
        received_notes_2.len() == 120
    }));
    assert!(!premature_chart_end, "Premature ChartEnd before disconnect!");

    // Phase B: Hard network blackout for 1.8s while player hits 90 notes completely offline!
    proxy_2.set_blackout(true);
    for i in 120..210u32 {
        let t = 1.0 + i as f64 * 0.03;
        client_2.send_frame(
            2,
            t,
            t,
            false,
            &[(-0.3, 0.1)],
            &[MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: i,
                kind: 0,
                diff: -0.004,
            }],
        );
        if i % 15 == 0 {
            thread::sleep(Duration::from_millis(200));
        }
    }
    thread::sleep(Duration::from_millis(600));

    // Verify PC did NOT emit ChartEnd during the 1.8s blackout AND client retained offline judgements!
    for ev in drain_test_host_events() {
        if matches!(ev, GameSyncEvent::ChartEnd) {
            premature_chart_end = true;
        } else if let GameSyncEvent::Frame { judgements, .. } = ev {
            for j in judgements {
                if let MirrorJudgeEvent::Judged { note_id, .. } = j {
                    received_notes_2.push(note_id);
                }
            }
        }
    }
    assert!(
        !premature_chart_end,
        "Scenario 2: PC prematurely killed GameScene during temporary disconnect!"
    );
    assert!(
        client_2.pending_judgement_count() >= 80,
        "Scenario 2: client failed to spool judgements while disconnected (spooled={})",
        client_2.pending_judgement_count()
    );

    // Phase C: Restore Wi-Fi link, verify fast reconnect + 100% catch-up + remaining 90 notes!
    let recover_t0 = Instant::now();
    proxy_2.set_blackout(false);
    assert!(
        wait_until(Duration::from_secs(4), || client_2.is_connected()),
        "Scenario 2: client did not fast-reconnect after blackout lifted"
    );
    let reconnect_ms = recover_t0.elapsed().as_millis();

    for i in 210..300u32 {
        let t = 1.0 + i as f64 * 0.03;
        client_2.send_frame(
            2,
            t,
            t,
            false,
            &[(0.2, 0.1)],
            &[MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: i,
                kind: 0,
                diff: 0.003,
            }],
        );
    }
    client_2.send_chart_end();

    let mut clean_end_2 = false;
    let ok_2 = wait_until(Duration::from_secs(10), || {
        for ev in drain_test_host_events() {
            match ev {
                GameSyncEvent::Frame { judgements, .. } => {
                    for j in judgements {
                        if let MirrorJudgeEvent::Judged { note_id, .. } = j {
                            received_notes_2.push(note_id);
                        }
                    }
                }
                GameSyncEvent::ChartEnd => clean_end_2 = true,
                _ => {}
            }
        }
        clean_end_2 && received_notes_2.len() == 300
    });
    assert!(
        ok_2,
        "Scenario 2: expected 300/300 notes + clean ChartEnd, got {} (end={clean_end_2})",
        received_notes_2.len()
    );
    let unique_2: HashSet<u32> = received_notes_2.iter().copied().collect();
    assert_eq!(unique_2.len(), 300, "Scenario 2: missing or duplicate note IDs!");
    println!(
        "[Scenario 2] PASS — Reconnected in {reconnect_ms}ms after 1.8s blackout; 300/300 notes converged with 0 loss!"
    );
    client_2.shutdown();
    drop(proxy_2);

    // ------------------------------------------------------------------------
    // SCENARIO 3: Normal Mode Grace Window Expiration (Permanent Disconnect)
    // ------------------------------------------------------------------------
    println!("[Scenario 3] Normal Mode: Grace window timeout clean stop on permanent disconnect...");
    let host_cache_3 = sandbox.path().join("host_cache_3");
    reset_host_test_state(false, Some(host_cache_3));
    set_normal_disconnect_grace_ms(700);

    let (chart_dir_3, chart_info_3) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s3",
        "Grace Timeout Test",
        "HD Lv.12",
        40,
        2000,
    );
    let proxy_3 = NetChaosProxy::start(host_addr, ChaosProfile::clean_lan(), 0xC33CE03);
    let client_3 = HeadlessMirrorClient::spawn(
        "tab-normal-s3",
        "PermanentDrop",
        false,
        proxy_3.addr(),
        sandbox.path().join("client_cache_3"),
    );
    assert!(wait_until(Duration::from_secs(3), || client_3.is_connected()));
    client_3.notify_chart_launch(chart_dir_3, &chart_info_3, &Config::default());
    assert!(wait_until(Duration::from_secs(5), || take_pending_host_launch().is_some()));

    proxy_3.set_blackout(true);
    client_3.shutdown();

    thread::sleep(Duration::from_millis(250));
    let early_end = drain_test_host_events()
        .into_iter()
        .any(|e| matches!(e, GameSyncEvent::ChartEnd));
    assert!(!early_end, "Scenario 3: ChartEnd fired before 700ms grace window expired!");

    let mut expired_end = false;
    assert!(
        wait_until(Duration::from_secs(3), || {
            for ev in drain_test_host_events() {
                if matches!(ev, GameSyncEvent::ChartEnd) {
                    expired_end = true;
                }
            }
            expired_end
        }),
        "Scenario 3: ChartEnd did not fire after grace window expired"
    );
    println!("[Scenario 3] PASS — Held session during grace window and stopped cleanly after timeout!");
    drop(proxy_3);

    // ------------------------------------------------------------------------
    // SCENARIO 3B: Mid-Song Disconnect Immediate Pause & Post-Grace Mid-Song Reconnect Catch-Up
    // ------------------------------------------------------------------------
    println!("[Scenario 3B] Normal Mode: Mid-song disconnect pause + post-grace mid-song reconnect catch-up...");
    let host_cache_9 = sandbox.path().join("host_cache_9");
    reset_host_test_state(false, Some(host_cache_9));
    set_normal_disconnect_grace_ms(450);

    let (chart_dir_9, chart_info_9) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s9",
        "MidSong Recovery",
        "IN Lv.14",
        100,
        2000,
    );
    let mid_proxy = NetChaosProxy::start(host_addr, ChaosProfile::clean_lan(), 0x999901);
    let mid_client = HeadlessMirrorClient::spawn(
        "mid-song-client",
        "MidSongPlayer",
        false,
        mid_proxy.addr(),
        sandbox.path().join("client_cache_9"),
    );
    assert!(
        wait_until(Duration::from_secs(5), || mid_client.is_connected()),
        "Scenario 3B: mid_client failed to connect"
    );

    mid_client.notify_chart_launch(chart_dir_9, &chart_info_9, &Config::default());
    assert!(
        wait_until(Duration::from_secs(5), || take_pending_host_launch().is_some()),
        "Scenario 3B: initial chart launch not received"
    );
    let _ = drain_test_host_events();

    for idx in 0..10u32 {
        let t = 10.0 + idx as f64 * 0.2;
        mid_client.send_frame(
            2,
            t,
            t,
            false,
            &[],
            &[MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: idx,
                kind: 0,
                diff: 0.004,
            }],
        );
    }
    assert!(
        wait_until(Duration::from_secs(5), || {
            prpr::mirror::export_normal_mid_song_catchup()
                .map(|(hist, _)| hist.len() == 10)
                .unwrap_or(false)
        }),
        "Scenario 3B: server did not record initial 10 judgements"
    );
    let _ = drain_test_host_events();

    // Cut the link for > grace window (450ms):
    // 1) Server must immediately emit a paused frame on disconnect.
    // 2) After 450ms grace expiry, server must emit ChartEnd and clear active playback.
    mid_proxy.set_blackout(true);
    let mut saw_pause = false;
    let mut saw_chart_end = false;
    assert!(
        wait_until(Duration::from_secs(4), || {
            for ev in drain_test_host_events() {
                match ev {
                    GameSyncEvent::Frame { paused: true, .. } => saw_pause = true,
                    GameSyncEvent::ChartEnd => saw_chart_end = true,
                    _ => {}
                }
            }
            saw_pause && saw_chart_end
        }),
        "Scenario 3B: expected immediate pause ({saw_pause}) and grace-expiry ChartEnd ({saw_chart_end})"
    );
    assert!(
        prpr::mirror::export_normal_mid_song_catchup().is_none(),
        "Scenario 3B: active session should be cleared after grace expiry"
    );

    // While PLC is still playing mid-song, emit 5 more judgements (note 10..15) during blackout.
    for idx in 10..15u32 {
        let t = 10.0 + idx as f64 * 0.2;
        mid_client.send_frame(
            2,
            t,
            t,
            false,
            &[],
            &[MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: idx,
                kind: 0,
                diff: -0.003,
            }],
        );
    }

    // Restore link: PLC reconnects to the now-idle PLS (resumed_active_chart == false):
    // PLC must automatically re-upload the chart AND replay ALL 15 historical judgements!
    mid_proxy.set_blackout(false);
    assert!(
        wait_until(Duration::from_secs(8), || take_pending_host_launch().is_some()),
        "Scenario 3B: PLC did not auto re-upload active chart on mid-song reconnect"
    );
    assert!(
        wait_until(Duration::from_secs(8), || {
            prpr::mirror::export_normal_mid_song_catchup()
                .map(|(hist, latest)| hist.len() == 15 && latest.is_some_and(|(p, tm, _, _)| p == 2 && tm >= 12.7))
                .unwrap_or(false)
        }),
        "Scenario 3B: PLS did not catch up all 15 historical judgements + latest mid-song clock"
    );
    mid_client.shutdown();
    drop(mid_proxy);
    set_normal_disconnect_grace_ms(15_000);
    println!("[Scenario 3B] PASS — Mid-song disconnect paused immediately, timed out cleanly, and mid-song reconnect caught up all 15 judgements!");

    // ------------------------------------------------------------------------
    // SCENARIO 4: Mid-Upload Hard TCP Drop — Partial Cache Protection & Auto-Retry
    // ------------------------------------------------------------------------
    println!("[Scenario 4] Mid-transfer TCP drop: preventing corrupt .complete cache & verifying auto-retry...");
    let host_cache_4 = sandbox.path().join("host_cache_4");
    reset_host_test_state(false, Some(host_cache_4.clone()));

    // ~240 KB audio file throttled to 96 KB/s (~2.5s upload) so we can reliably sever mid-transfer!
    let (chart_dir_4, chart_info_4) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s4",
        "Partial Upload Guard",
        "AT Lv.16",
        60,
        15000,
    );
    let mut throttled = ChaosProfile::clean_lan();
    throttled.bandwidth_kbps = 96;
    throttled.max_chunk_bytes = 1024;
    let proxy_4 = NetChaosProxy::start(host_addr, throttled, 0xD44CE04);
    let client_4 = HeadlessMirrorClient::spawn(
        "tab-normal-s4",
        "UploadRetry",
        false,
        proxy_4.addr(),
        sandbox.path().join("client_cache_4"),
    );
    assert!(wait_until(Duration::from_secs(3), || client_4.is_connected()));

    let base_bytes = proxy_4.stats().bytes_c2s.load(Ordering::Relaxed);
    client_4.notify_chart_launch(chart_dir_4, &chart_info_4, &Config::default());

    // Wait until ~50 KB of the ~240 KB payload is in flight, then sever TCP!
    assert!(wait_until(Duration::from_secs(4), || {
        proxy_4.stats().bytes_c2s.load(Ordering::Relaxed) >= base_bytes + 45_000
    }));
    proxy_4.set_blackout(true);
    thread::sleep(Duration::from_millis(450));

    // Verify NO `.complete` marker exists anywhere in `host_cache_4`
    let has_corrupt_complete = walkdir::WalkDir::new(&host_cache_4)
        .into_iter()
        .flatten()
        .any(|e| e.file_name() == ".complete");
    assert!(
        !has_corrupt_complete && take_pending_host_launch().is_none(),
        "Scenario 4: corrupt partial transfer was falsely marked .complete!"
    );

    // Lift throttle & blackout -> verify client automatically retries and completes upload!
    proxy_4.set_profile(ChaosProfile::clean_lan());
    proxy_4.set_blackout(false);
    let launched_4 = wait_until(Duration::from_secs(8), || take_pending_host_launch().is_some());
    assert!(
        launched_4,
        "Scenario 4: client failed to auto-retry interrupted chart upload after reconnect"
    );
    println!("[Scenario 4] PASS — Partial cache rejected & cleaned; interrupted upload auto-recovered on reconnect!");
    client_4.shutdown();
    drop(proxy_4);

    // ------------------------------------------------------------------------
    // SCENARIO 5: 4-Device Tournament Mode Concurrent BP + Cover/Metadata Sync
    //             + Mid-Round Staggered Blackouts + Duplicate Replay Immunity
    // ------------------------------------------------------------------------
    println!("[Scenario 5] Tournament 4P: Concurrent BP + cover/meta sync + staggered mid-round drops + dedup...");
    let host_cache_5 = sandbox.path().join("host_cache_5");
    reset_host_test_state(true, Some(host_cache_5));

    // Import 5 maps into BO3 tournament pool (3 max games + 2 opening bans)
    let mut pez_paths = Vec::new();
    for (idx, (title, lvl)) in [
        ("Chronostasis", "IN Lv.15"),
        ("Distorted Fate", "AT Lv.16"),
        ("Luminescence", "IN Lv.15"),
        ("Igallta", "AT Lv.16"),
        ("Rrharil", "AT Lv.16"),
    ]
    .iter()
    .enumerate()
    {
        let (cdir, _) = create_synthetic_chart_dir(
            sandbox.path(),
            &format!("pool_map_{idx}"),
            title,
            lvl,
            200,
            5000,
        );
        let pez = sandbox.path().join(format!("pool_map_{idx}.pez"));
        pack_chart_dir_to_pez(&cdir, &pez);
        pez_paths.push(pez);
    }
    let imported = host_tournament_import_pool_zips(pez_paths).expect("import pool zips");
    assert_eq!(imported, 5);
    let pool_items = list_pool();
    assert_eq!(pool_items.len(), 5);
    for item in &pool_items {
        assert!(!item.cover_thumb_b64.is_empty(), "Pool entry missing cover_thumb_b64");
        assert_eq!(item.total_notes, 200, "Pool entry metadata total_notes mismatch");
        assert!(item.peak_nps > 0, "Pool entry metadata peak_nps missing");
    }

    set_tournament_format(TournamentFormat::Bo3);
    if !get_match_summary().auto_dispatch_pick {
        toggle_auto_dispatch_pick();
    }

    // Pre-bind 4 players to seats A(0, Red=1), B(1, Blue=2), C(2, Red=1), D(3, Blue=2)
    let roster_specs = [
        ("cid-red-a", "Alice", 0u8, 1u8),
        ("cid-blue-b", "Bob", 1u8, 2u8),
        ("cid-red-c", "Carol", 2u8, 1u8),
        ("cid-blue-d", "Dave", 3u8, 2u8),
    ];
    for &(cid, name, slot, team) in &roster_specs {
        upsert_roster_binding(cid, name.to_string(), slot, team);
    }

    let mut proxies_5 = Vec::new();
    let mut clients_5 = Vec::new();
    for (i, &(cid, name, _, _)) in roster_specs.iter().enumerate() {
        let px = NetChaosProxy::start(host_addr, ChaosProfile::weak_wifi(), 0xE550_0000 + i as u64);
        let cl = HeadlessMirrorClient::spawn(
            cid,
            name,
            true,
            px.addr(),
            sandbox.path().join(format!("tm_client_cache_{i}")),
        );
        proxies_5.push(px);
        clients_5.push(cl);
    }

    assert!(
        wait_until(Duration::from_secs(8), || {
            clients_5.iter().all(|c| c.is_connected() && c.tournament_sync_state().is_some())
                && list_hub_clients().len() == 4
        }),
        "Scenario 5: not all 4 tournament clients connected & received TournamentStateSync"
    );

    // Verify roster seat & team bindings + cover/metadata sync arrived on every client
    for (idx, cl) in clients_5.iter().enumerate() {
        assert_eq!(cl.assigned_slot(), idx as u8);
        let sync = cl.tournament_sync_state().unwrap();
        assert_eq!(sync.pool.len(), 5);
        assert!(!sync.pool[0].cover_jpeg_b64.is_empty());
        assert_eq!(sync.pool[0].total_notes, 200);
    }

    // Collaborative BP under chaos:
    // Step 1: Red (Alice, slot 0) bans pool[0]
    // Step 2: Blue (Bob, slot 1) bans pool[1] WHILE Bob's proxy is blacked out for 450ms!
    // Step 3: Red (Carol, slot 2) picks pool[2] -> triggers auto-dispatch to all 4 clients!
    start_standard_bp(1);
    let key0 = pool_items[0].chart_key.clone();
    let key1 = pool_items[1].chart_key.clone();
    let key2 = pool_items[2].chart_key.clone();

    clients_5[0].send_bp_select(key0.clone(), false);
    assert!(wait_until(Duration::from_secs(5), || {
        matches!(list_pool()[0].status, PoolItemStatus::Banned { by_team: 1, .. })
    }));

    // Black out Bob right as Bob taps Ban!
    proxies_5[1].set_blackout(true);
    clients_5[1].send_bp_select(key1.clone(), false);
    thread::sleep(Duration::from_millis(450));
    proxies_5[1].set_blackout(false);
    assert!(
        wait_until(Duration::from_secs(6), || {
            matches!(list_pool()[1].status, PoolItemStatus::Banned { by_team: 2, .. })
        }),
        "Scenario 5: Bob's offline-queued BP Ban was not delivered upon reconnect!"
    );

    // Black out Dave briefly during chart auto-dispatch so Dave must recover chart download on reconnect!
    proxies_5[3].set_blackout(true);
    clients_5[2].send_bp_select(key2.clone(), true);
    thread::sleep(Duration::from_millis(500));
    proxies_5[3].set_blackout(false);

    // Wait for all 4 clients to receive the dispatched chart and report ChartReady
    assert!(
        wait_until(Duration::from_secs(12), || {
            for cl in &clients_5 {
                if cl.take_tournament_launch().is_some() {
                    cl.notify_chart_ready();
                }
            }
            let hub = list_hub_clients();
            hub.len() == 4 && hub.iter().all(|c| c.online && c.chart_ready)
        }),
        "Scenario 5: not all 4 tournament clients downloaded chart & reported ChartReady"
    );

    // Synchronized match start across all 4 devices
    let started_cnt = host_tournament_start_all().expect("host_tournament_start_all");
    assert_eq!(started_cnt, 4);
    let _ = take_pending_host_launch();

    // Per-player judgement plan across 200 notes:
    // Alice (Slot 0, Red):  200 Perfect -> 1,000,000 (drops offline during notes 70..130!)
    // Bob   (Slot 1, Blue): 190 Perfect, 10 Good      (drops offline during notes 90..155!)
    // Carol (Slot 2, Red):  195 Perfect, 5 Good       (sends duplicate replayed judgements!)
    // Dave  (Slot 3, Blue): 180 Perfect, 10 Good, 5 Bad, 5 Miss
    let note_kind_for = |player_idx: usize, note_id: u32| -> u8 {
        match player_idx {
            0 => 0,
            1 => {
                if note_id < 190 { 0 } else { 1 }
            }
            2 => {
                if note_id < 195 { 0 } else { 1 }
            }
            _ => {
                if note_id < 180 {
                    0
                } else if note_id < 190 {
                    1
                } else if note_id < 195 {
                    2
                } else {
                    3
                }
            }
        }
    };

    for n in 0..200u32 {
        if n == 70 {
            // Confirm Alice's pre-drop notes have reached the server, then sever mid-stream!
            assert!(wait_until(Duration::from_secs(4), || {
                list_hub_clients()
                    .iter()
                    .find(|c| c.slot == 0)
                    .is_some_and(|c| c.perfect >= 40)
            }));
            proxies_5[0].set_blackout(true);
        }
        if n == 90 {
            proxies_5[1].set_blackout(true);
        }
        if n == 130 {
            // Verify Alice's session & pre-drop score were NOT wiped while offline mid-round!
            assert!(wait_until(Duration::from_secs(4), || {
                list_hub_clients()
                    .iter()
                    .find(|c| c.slot == 0)
                    .is_some_and(|c| !c.online)
            }));
            let hub_mid = list_hub_clients();
            assert_eq!(hub_mid.len(), 4, "Disconnected player vanished from HubRegistry mid-round!");
            let alice_mid = hub_mid.iter().find(|c| c.slot == 0).unwrap();
            assert!(!alice_mid.online);
            assert!(alice_mid.perfect >= 40, "Alice's mid-round perfect count was wiped on disconnect!");
            proxies_5[0].set_blackout(false);
        }
        if n == 155 {
            proxies_5[1].set_blackout(false);
        }

        let t = 0.5 + n as f64 * 0.025;
        for (p_idx, cl) in clients_5.iter().enumerate() {
            let ev = MirrorJudgeEvent::Judged {
                time: t,
                line_id: 0,
                note_id: n,
                kind: note_kind_for(p_idx, n),
                diff: 0.001,
            };
            cl.send_frame(2, t, t, false, &[(0.1, 0.0)], std::slice::from_ref(&ev));
            // Intentionally inject duplicate wire-level judgement frame on Carol (Slot 2) every 5th note!
            if p_idx == 2 && n % 5 == 0 {
                cl.inject_raw_duplicate_frame(t + 0.001, ev);
            }
        }
        if n % 20 == 0 {
            thread::sleep(Duration::from_millis(25));
        }
    }

    // Wait for all 4 slots to converge to 200 judged notes on the server
    let converged_5 = wait_until(Duration::from_secs(15), || {
        let hub = list_hub_clients();
        hub.len() == 4
            && hub
                .iter()
                .all(|c| c.online && (c.perfect + c.good + c.bad + c.miss) == 200)
    });
    assert!(
        converged_5,
        "Scenario 5: 4 players did not converge to 200/200 judged notes: {:?}",
        list_hub_clients()
            .iter()
            .map(|c| (c.slot, c.online, c.perfect, c.good, c.bad, c.miss))
            .collect::<Vec<_>>()
    );

    let settlement = compute_tournament_settlement(0).expect("compute_tournament_settlement");
    assert_eq!(settlement.standings.len(), 4);

    let find_slot = |slot: u8| {
        settlement
            .standings
            .iter()
            .find(|p| p.slot == slot)
            .expect("find slot in settlement")
    };
    assert_eq!(find_slot(0).counts, [200, 0, 0, 0]);
    assert_eq!(find_slot(0).score, 1_000_000);
    assert_eq!(find_slot(0).max_combo, 200);
    assert_eq!(find_slot(1).counts, [190, 10, 0, 0]);
    assert_eq!(find_slot(2).counts, [195, 5, 0, 0]); // Zero double-counting despite duplicate replays!
    assert_eq!(find_slot(3).counts, [180, 10, 5, 5]);

    notify_tournament_round_ended();
    let summary = get_match_summary();
    assert_eq!(summary.red_wins, 1);
    assert_eq!(summary.blue_wins, 0);
    println!(
        "[Scenario 5] PASS — 4P BP, chart recovery, mid-round blackouts, and idempotent deduplication converged 100% (Red {}:{} Blue)!",
        summary.red_wins, summary.blue_wins
    );

    for cl in clients_5 {
        cl.shutdown();
    }
    drop(proxies_5);

    // ------------------------------------------------------------------------
    // SCENARIO 6: Danmaku @PL Queue Parsing & Auto-Dequeue Verification
    // ------------------------------------------------------------------------
    println!("[Scenario 6] Live event @PL danmaku queue & auto-dequeue verification...");
    prpr::meta_window::clear_queue();
    let r1 = prpr::meta_window::parse_plr_request("@PL78617").expect("parse @PL78617");
    assert_eq!(r1, ("#78617".to_string(), String::new()));
    prpr::meta_window::push_queue_item(r1.0, r1.1);

    let r2 = prpr::meta_window::parse_plr_request("点歌 @PL全速向光").expect("parse @PL全速向光");
    assert_eq!(r2, (String::new(), "全速向光".to_string()));
    prpr::meta_window::push_queue_item(r2.0, r2.1);

    let r3 = prpr::meta_window::parse_plr_request("@PL99123+Ragnarok").expect("parse @PL99123+Ragnarok");
    assert_eq!(r3, ("#99123".to_string(), "Ragnarok".to_string()));
    prpr::meta_window::push_queue_item(r3.0, r3.1);

    assert_eq!(prpr::meta_window::list_queue_items().len(), 3);
    assert!(prpr::meta_window::remove_matching_queue_item(Some(78617), "Other"));
    assert!(prpr::meta_window::remove_matching_queue_item(None, "全速向光"));
    assert!(prpr::meta_window::remove_matching_queue_item(Some(99123), "Ragnarok"));
    assert!(prpr::meta_window::list_queue_items().is_empty());
    println!("[Scenario 6] PASS — All @PL formats parsed, enqueued, and auto-dequeued cleanly!");

    // ------------------------------------------------------------------------
    // SCENARIO 7: Decoupled PLS <-> PLD StudioBus Command & Snapshot Sync
    // ------------------------------------------------------------------------
    println!("[Scenario 7] Decoupled PLS <-> PLD StudioBus command & state sync verification...");
    reset_host_test_state(false, None);
    prpr::meta_window::clear_queue();
    let bus_bind = prpr::studio_bus::start_studio_host_bus(0, false).expect("bind ephemeral StudioBus");
    let bus_target = format!("127.0.0.1:{}", bus_bind.port());
    prpr::studio_bus::start_studio_subscriber(prpr::mirror::StudioNodeRole::Dashboard, Some(bus_target));

    let sub_connected = wait_until(Duration::from_secs(5), || {
        prpr::studio_bus::connected_pls_endpoint().is_some()
            && prpr::studio_bus::connected_studio_counts().1 >= 1
    });
    assert!(sub_connected, "Scenario 7: StudioBus Dashboard subscriber did not connect to PLS");
    // Wait briefly for initial empty snapshot handshake to settle before sending command
    thread::sleep(Duration::from_millis(180));

    prpr::studio_bus::send_or_execute_studio_command(
        prpr::studio_bus::StudioCommand::QueuePush {
            tag: "#55100".to_string(),
            title: "StudioBus Test Song".to_string(),
        }
    );
    let cmd_applied = wait_until(Duration::from_secs(4), || {
        prpr::meta_window::list_queue_items()
            .iter()
            .any(|(t, n)| t == "#55100" && n == "StudioBus Test Song")
    });
    assert!(cmd_applied, "Scenario 7: StudioCommand::QueuePush did not reach PLS over StudioBus");
    prpr::meta_window::clear_queue();
    prpr::mirror::set_studio_node_role(prpr::mirror::StudioNodeRole::Monolithic);
    println!("[Scenario 7] PASS — PLS <-> PLD StudioBus synchronized commands & telemetry cleanly!");

    // ------------------------------------------------------------------------
    // SCENARIO 8: Server Authentication Infrastructure Enforcement (HMAC-SHA256)
    // ------------------------------------------------------------------------
    println!("[Scenario 8] Server auth enforcement: rejecting unauthenticated and accepting valid HMAC proof...");
    prpr::auth::configure_runtime(prpr::auth::AuthConfig {
        mode: prpr::auth::AuthMode::HmacSha256,
        shared_secret: Some("philive-test-secret-030".to_string()),
        ..Default::default()
    });
    assert!(prpr::auth::is_auth_enabled());

    // 8a. Unauthenticated client must receive AuthRejected from PLS Mirror
    {
        let mut s = TcpStream::connect(host_addr).expect("connect for unauth test");
        let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
        let hello_no_auth = serde_json::json!({
            "Hello": {
                "device": "UnauthTester",
                "screen_w": 1280,
                "screen_h": 720,
                "protocol_version": 2,
                "client_id": "unauth-1",
                "player_name": "NoAuth",
                "tournament_mode": false
            }
        });
        let raw = serde_json::to_vec(&hello_no_auth).unwrap();
        prpr::mirror::write_frame_wire(&mut s, 1u8, &raw).expect("write unauth hello");
        s.flush().unwrap();

        let (tag, body) = prpr::mirror::read_frame_blocking_wire(&mut s, Duration::from_secs(3))
            .expect("read AuthRejected frame");
        assert_eq!(tag, 1u8);
        let text = String::from_utf8_lossy(&body);
        assert!(
            text.contains("AuthRejected"),
            "Scenario 8: expected AuthRejected, got {text}"
        );
    }

    // 8b. Authenticated client with valid HMAC proof must receive HelloAck
    {
        let proof = prpr::auth::build_proof_with_credentials(
            prpr::auth::AuthRole::Client,
            "auth-ok-1",
            Some("philive-test-secret-030"),
            None,
        )
        .expect("build valid hmac proof");
        let mut s = TcpStream::connect(host_addr).expect("connect for auth ok test");
        let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
        let hello_ok = serde_json::json!({
            "Hello": {
                "device": "AuthTester",
                "screen_w": 1280,
                "screen_h": 720,
                "protocol_version": 2,
                "client_id": "auth-ok-1",
                "player_name": "AuthOK",
                "tournament_mode": false,
                "auth": proof
            }
        });
        let raw = serde_json::to_vec(&hello_ok).unwrap();
        prpr::mirror::write_frame_wire(&mut s, 1u8, &raw).expect("write auth hello");
        s.flush().unwrap();

        let (tag, body) = prpr::mirror::read_frame_blocking_wire(&mut s, Duration::from_secs(3))
            .expect("read HelloAck frame");
        assert_eq!(tag, 1u8);
        let text = String::from_utf8_lossy(&body);
        assert!(
            text.contains("HelloAck"),
            "Scenario 8: expected HelloAck, got {text}"
        );
    }

    prpr::auth::configure_runtime(prpr::auth::AuthConfig::default());
    println!("[Scenario 8] PASS — Server auth rejected unauthenticated peer and accepted valid HMAC-SHA256 proof!");

    // ------------------------------------------------------------------------
    // SCENARIO 9: Rapid Multi-Disconnect & Mid-Song Reconnect Burst Backfill
    //             under Severe Packet Loss (2 consecutive blackouts)
    // ------------------------------------------------------------------------
    println!("[Scenario 9] Rapid double mid-song disconnect + offline judgement burst backfill under severe packet loss...");
    let host_cache_9 = sandbox.path().join("host_cache_9");
    reset_host_test_state(false, Some(host_cache_9));
    set_normal_disconnect_grace_ms(12_000);

    let (chart_dir_9, chart_info_9) = create_synthetic_chart_dir(
        sandbox.path(),
        "chart_s9",
        "Double Blackout Encore",
        "AT Lv.16",
        300,
        4000,
    );
    let proxy_9 = NetChaosProxy::start(host_addr, ChaosProfile::severe_packet_loss(), 0xD0B1E99);
    let client_9 = HeadlessMirrorClient::spawn(
        "tab-normal-s9",
        "DoubleDropTester",
        false,
        proxy_9.addr(),
        sandbox.path().join("client_cache_9"),
    );
    assert!(
        wait_until(Duration::from_secs(6), || client_9.is_connected()),
        "Scenario 9: client failed to connect"
    );
    client_9.notify_chart_launch(chart_dir_9, &chart_info_9, &Config::default());
    assert!(
        wait_until(Duration::from_secs(15), || take_pending_host_launch().is_some()),
        "Scenario 9: chart launch did not complete"
    );

    let mut expected_keys_9: HashSet<(u32, u32, u8)> = HashSet::new();
    let mut received_keys_9: HashSet<(u32, u32, u8)> = HashSet::new();
    for i in 0..300u32 {
        // Trigger two separate network blackouts at note 80 and note 190
        if i == 80 || i == 190 {
            proxy_9.set_blackout(true);
            thread::sleep(Duration::from_millis(250));
        }
        if i == 115 || i == 225 {
            proxy_9.set_blackout(false);
        }
        let t = 0.5 + i as f64 * 0.025;
        let ev = MirrorJudgeEvent::Judged {
            time: t,
            line_id: 0,
            note_id: i,
            kind: if i % 10 == 0 { 1 } else { 0 },
            diff: if i % 10 == 0 { 0.048 } else { -0.006 },
        };
        expected_keys_9.insert((0, i, 0));
        client_9.send_frame(2, t, t, false, &[(0.0, 0.0)], &[ev]);
        if i % 15 == 0 {
            for gev in drain_test_host_events() {
                if let GameSyncEvent::Frame { judgements, .. } = gev {
                    for j in judgements {
                        if let MirrorJudgeEvent::Judged { line_id, note_id, .. } = j {
                            received_keys_9.insert((line_id, note_id, 0));
                        }
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(4));
    }
    proxy_9.set_blackout(false);

    let ok_9 = wait_until(Duration::from_secs(18), || {
        for gev in drain_test_host_events() {
            if let GameSyncEvent::Frame { judgements, .. } = gev {
                for j in judgements {
                    if let MirrorJudgeEvent::Judged { line_id, note_id, .. } = j {
                        received_keys_9.insert((line_id, note_id, 0));
                    }
                }
            }
        }
        received_keys_9.len() >= expected_keys_9.len()
    });
    assert!(
        ok_9,
        "Scenario 9: expected {} unique judgements across double blackout, received {}",
        expected_keys_9.len(),
        received_keys_9.len()
    );
    drop(client_9);
    drop(proxy_9);
    println!(
        "[Scenario 9] PASS — Recovered all {}/{} judgements across 2 mid-song blackouts under severe packet loss!",
        received_keys_9.len(),
        expected_keys_9.len()
    );

    // ------------------------------------------------------------------------
    // SCENARIO 10: 16-Seat Tournament Roster (A-P), Blind/Sightread Pool Toggle,
    //              and Track clear_active_chart() Stale-Frame Protection
    // ------------------------------------------------------------------------
    println!("[Scenario 10] 16-seat roster (A-P), blind chart toggle, and Track stale-frame guard...");
    let host_cache_10 = sandbox.path().join("host_cache_10");
    reset_host_test_state(true, Some(host_cache_10));

    // Verify all 16 seats (0..16 => A..P) can be bound in roster without clamping to 6
    upsert_roster_binding("player-slot-15", "SeatP_Ace".to_string(), 15, 2);
    assert_eq!(
        prpr::tournament::lookup_roster("player-slot-15").map(|b| b.preferred_slot),
        Some(15),
        "Scenario 10: seat P (slot 15) must persist in tournament roster"
    );

    // Verify Track clear_active_chart() immediately blocks stale push_frame() writes
    prpr::track_window::set_chart_notes(
        "StaleGuardTest".to_string(),
        Some(999),
        "IN Lv.15".to_string(),
        15.0,
        120.0,
        vec![prpr::track_window::ChartNoteEntry {
            time: 1.0,
            end_time: 1.0,
            kind: 0,
        }],
    );
    prpr::track_window::clear_active_chart();
    prpr::track_window::push_frame(
        42.0,
        987_654,
        &[(0.0, 0.0)],
        &[(42.0, 0, 0.005, false, 0)],
    );
    let snap = prpr::track_window::snapshot_for_weblive();
    assert!(!snap.active, "Scenario 10: Track must remain inactive after clear_active_chart()");
    assert_eq!(snap.score, 0, "Scenario 10: stale push_frame() must not mutate cleared Track score");
    assert_eq!(snap.counts, [0; 4], "Scenario 10: stale push_frame() must not mutate cleared Track counts");
    println!("[Scenario 10] PASS — 16-seat roster & Track stale-frame guard verified!");

    // ------------------------------------------------------------------------
    // SCENARIO 11: Broadcast Layout Persistence & 4-Arrangement UV/Rect Checks
    // ------------------------------------------------------------------------
    println!("[Scenario 11] BroadcastLayout persistence & 4-arrangement UV slice consistency...");
    prpr::spout_out::set_broadcast_size(2560, 1440);
    prpr::spout_out::set_broadcast_ratios(0.28, 0.22);
    for arr in prpr::spout_out::BroadcastArrangement::ALL {
        prpr::spout_out::set_broadcast_arrangement(arr);
        let lay = prpr::spout_out::get_broadcast_layout();
        assert_eq!(lay.arrangement, arr);
        let ((tu0, tv0, tu1, tv1), (mu0, mv0, mu1, mv1), (gu0, gv0, gu1, gv1)) = lay.uv_slices();
        assert!((tu0 - 0.0).abs() < 1e-5 && (tu1 - 1.0).abs() < 1e-5);
        assert!((mv0 - gv0).abs() < 1e-5 && (mv1 - gv1).abs() < 1e-5);
        assert!((mu1 - mu0 + gu1 - gu0 - 1.0).abs() < 1e-4);
        assert!((tv1 - tv0 + mv1 - mv0 - 1.0).abs() < 1e-4);
    }
    let layout_file = sandbox.path().join("appdata").join("broadcast_layout.json");
    assert!(
        layout_file.is_file(),
        "Scenario 11: expected broadcast_layout.json to be persisted at {:?}",
        layout_file
    );
    let saved_json = std::fs::read_to_string(&layout_file).expect("read broadcast_layout.json");
    assert!(saved_json.contains("2560") && saved_json.contains("1440"));
    prpr::spout_out::reset_broadcast_layout();
    assert!(prpr::spout_out::get_broadcast_layout().is_default());
    println!("[Scenario 11] PASS — BroadcastLayout persistence & 4-arrangement UV invariants verified!");

    // ------------------------------------------------------------------------
    // SCENARIO 12: Non-Standard Custom Chart Archive (Nested Subdir + UTF-8 BOM
    //              info.txt + Blind Toggle) Import into Tournament Map Pool
    // ------------------------------------------------------------------------
    println!("[Scenario 12] Non-standard custom chart zip (nested subdir + BOM info.txt) + blind toggle...");
    let nonstd_zip = sandbox.path().join("nonstd_custom_chart.zip");
    {
        let file = std::fs::File::create(&nonstd_zip).expect("create nonstd zip");
        let mut zw = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        // UTF-8 BOM + info.txt inside a nested single subdirectory
        zw.start_file("NestedChartFolder/info.txt", opts).unwrap();
        zw.write_all(
            "\u{feff}#\nName: Custom Nested Song\nSong: bgm.wav\nPicture: cover.png\nChart: chart.json\nLevel: IN Lv.14.5\nComposer: TestComposer\nCharter: TestCharter\n"
                .as_bytes(),
        )
        .unwrap();
        zw.start_file("NestedChartFolder/chart.json", opts).unwrap();
        zw.write_all(
            br#"{"formatVersion":3,"offset":0.0,"judgeLineList":[{"bpm":120.0,"notesAbove":[{"type":1,"time":32,"positionX":0.0,"holdTime":0.0,"speed":1.0,"floorPosition":1.0}],"notesBelow":[],"speedEvents":[{"startTime":0.0,"endTime":1000000.0,"value":1.0}],"judgeLineMoveEvents":[{"startTime":0.0,"endTime":1000000.0,"start":0.5,"end":0.5,"start2":0.2,"end2":0.2}],"judgeLineRotateEvents":[{"startTime":0.0,"endTime":1000000.0,"start":0.0,"end":0.0}],"judgeLineDisappearEvents":[{"startTime":0.0,"endTime":1000000.0,"start":1.0,"end":1.0}]}]}"#,
        )
        .unwrap();
        // Minimal valid WAV
        zw.start_file("NestedChartFolder/bgm.wav", opts).unwrap();
        let wav_header: [u8; 44] = [
            b'R', b'I', b'F', b'F', 36, 0, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ',
            16, 0, 0, 0, 1, 0, 1, 0, 0x44, 0xAC, 0, 0, 0x88, 0x58, 0x01, 0, 2, 0, 16, 0, b'd',
            b'a', b't', b'a', 0, 0, 0, 0,
        ];
        zw.write_all(&wav_header).unwrap();
        // JPEG bytes stored with `.png` extension to verify magic-byte decoding
        let mut jpg_bytes = Vec::new();
        let img = ImageBuffer::from_pixel(32, 32, Rgb([40u8, 120u8, 220u8]));
        image::codecs::jpeg::JpegEncoder::new(&mut jpg_bytes)
            .encode(img.as_raw(), 32, 32, image::ExtendedColorType::Rgb8)
            .unwrap();
        zw.start_file("NestedChartFolder/cover.png", opts).unwrap();
        zw.write_all(&jpg_bytes).unwrap();
        zw.finish().unwrap();
    }

    let imported = host_tournament_import_pool_zips(vec![nonstd_zip])
        .expect("Scenario 12: non-standard custom chart zip must import cleanly");
    assert_eq!(imported, 1, "Scenario 12: expected 1 imported non-standard chart");
    let pool_12 = list_pool();
    let item_12 = pool_12
        .iter()
        .find(|p| p.title == "Custom Nested Song")
        .expect("Scenario 12: synthesized title from BOM info.txt must appear in pool");
    assert!(!item_12.is_blind);
    assert!(
        !item_12.cover_thumb_b64.is_empty(),
        "Scenario 12: mismatched-extension cover.png (JPEG bytes) must decode via magic bytes"
    );
    prpr::tournament::toggle_pool_item_blind(&item_12.chart_key);
    let toggled = list_pool()
        .into_iter()
        .find(|p| p.chart_key == item_12.chart_key)
        .unwrap();
    assert!(toggled.is_blind, "Scenario 12: blind/sightread toggle must persist on pool item");
    println!("[Scenario 12] PASS — Non-standard custom chart synthesis, magic-byte cover & blind toggle verified!");
}
