//! PhiLive Studio Bus (`PLS <-> PLR / PLD`):
//! - Connects decoupled `PLS` (Server), `PLR` (2x SSAA Renderer), and `PLD` (1x SSAA Dashboard + half-pixel preview)
//!   over local loopback (`127.0.0.1:29485`) or LAN TCP (`:29485`) + UDP auto-discovery (`:29486`).
//! - Streams authoritative `StudioStateSnapshot`, real-time `StudioBusEvent` gameplay frames, and
//!   on-demand cached chart files so sandboxed HarmonyOS `.hap`s and multi-machine LAN setups work seamlessly.

use crate::mirror::{
    apply_remote_studio_event, apply_remote_studio_snapshot, current_preview_cover_bytes,
    current_studio_active_launch, export_studio_state_snapshot,
    import_chart_zip_bytes_for_tournament, local_subscriber_chart_cache_root,
    mirror_chart_cache_dir_for_hash, notify_pc_chart_ready, read_frame_blocking_wire,
    read_frame_poll_wire, register_studio_bus_hook, write_frame_wire, StudioBusEvent,
    StudioNodeRole, StudioStateSnapshot, ToastKind,
};
use crate::tournament::{PoolItemStatus, TournamentFormat, TournamentViewMode};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use walkdir::WalkDir;

pub const STUDIO_BUS_PORT: u16 = 29485;
pub const STUDIO_DISCOVERY_PORT: u16 = 29486;
const STUDIO_DISCOVER_MAGIC: &[u8] = b"PHILIVE_STUDIO_DISCOVER_V1";
const STUDIO_DISCOVER_REPLY_PREFIX: &str = "PHILIVE_STUDIO_TCP:";

const TAG_JSON: u8 = 1;
const TAG_BIN: u8 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum StudioCommand {
    SetTournamentMode(bool),
    SetTournamentJudgeMode(u8),
    SetActiveHubSlot(u8),
    CycleHubClientSlot { client_id: String },
    CycleHubClientTeam { client_id: String },
    SetHubClientName { client_id: String, name: String },
    ResetTournamentTotalScores,
    SetTournamentFormat(TournamentFormat),
    ResetSeriesScores,
    SetTeamNames {
        red: Option<String>,
        blue: Option<String>,
    },
    AdjustSeriesWins { team: u8, delta: i8 },
    SetViewMode(TournamentViewMode),
    SetDualSlots { left: u8, right: u8 },
    ToggleHostShader,
    ToggleHostAudioOffload,
    CycleHostRespackMode,
    UploadPoolZips { zips: Vec<Vec<u8>> },
    UploadTournamentChartZip { zip_bytes: Vec<u8> },
    SendChartZipToTablet { zip_bytes: Vec<u8> },
    DispatchPoolKey { chart_key: String },
    ResetPoolStatuses,
    ClearPool,
    SetPoolItemTag { chart_key: String, tag: String },
    SetPoolItemStatus {
        chart_key: String,
        status: PoolItemStatus,
    },
    RemovePoolItem { chart_key: String },
    StartStandardBp { first_team: u8 },
    AssignBpTurn {
        team: u8,
        slot: Option<u8>,
        is_pick: bool,
    },
    ClearBpTurn,
    ToggleAutoDispatchPick,
    TournamentTogglePause,
    TournamentAbortMatch,
    TournamentFinishSettlement,
    TournamentRemakeRound,
    TournamentStartAll,
    QueuePush { tag: String, title: String },
    QueueMove { index: usize, delta: isize },
    QueueRemove { index: usize },
    QueuePopFront,
    QueueClear,
    ClearPlm,
    BiliUpdateConfig {
        app_id: Option<i64>,
        code: Option<String>,
        access_key_id: Option<String>,
        access_key_secret: Option<String>,
        #[serde(default)]
        relay_url: Option<String>,
    },
    BiliConnect,
    BiliDisconnect,
}

#[derive(Clone, Serialize, Deserialize)]
enum SubToHostMsg {
    Hello {
        role: StudioNodeRole,
        #[serde(default)]
        auth: Option<crate::auth::AuthProof>,
    },
    Ping,
    ChartReady,
    RequestChartFiles { chart_hash: String },
    Command(StudioCommand),
}

#[derive(Clone, Serialize, Deserialize)]
enum HostToSubMsg {
    HelloAck {
        plr_count: usize,
        pld_count: usize,
    },
    AuthRejected {
        reason: String,
    },
    Ping,
    Snapshot {
        snap: StudioStateSnapshot,
        plr_count: usize,
        pld_count: usize,
    },
    Event(StudioBusEvent),
    ChartFilesBegin {
        chart_hash: String,
        total_files: usize,
    },
    ChartFileHeader {
        rel_path: String,
        size: u64,
    },
    ChartFilesCommit {
        chart_hash: String,
    },
    ChartFilesMissing {
        chart_hash: String,
    },
}

fn write_json<T: Serialize>(stream: &mut TcpStream, msg: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    write_frame_wire(stream, TAG_JSON, &bytes)
}

// ==================== PLS HOST BUS SERVER ====================

struct SubPeer {
    role: StudioNodeRole,
    tx: SyncSender<HostToSubMsg>,
}

static HOST_PEERS: OnceCell<Mutex<HashMap<u64, SubPeer>>> = OnceCell::new();
static NEXT_PEER_ID: AtomicU64 = AtomicU64::new(1);
static HOST_BUS_STARTED: AtomicBool = AtomicBool::new(false);
static CONNECTED_PLR_COUNT: AtomicUsize = AtomicUsize::new(0);
static CONNECTED_PLD_COUNT: AtomicUsize = AtomicUsize::new(0);

fn host_peers() -> &'static Mutex<HashMap<u64, SubPeer>> {
    HOST_PEERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn refresh_peer_counts(map: &HashMap<u64, SubPeer>) -> (usize, usize) {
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

fn broadcast_to_subscribers(msg: HostToSubMsg) {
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
                if en { "已切换为赛事模式" } else { "已切换为普通模式" },
                if en { ToastKind::Ok } else { ToastKind::Info },
            );
        }
        StudioCommand::SetTournamentJudgeMode(raw) => {
            let m = match raw {
                0 => JudgeMode::Default,
                2 => JudgeMode::Challenge,
                _ => JudgeMode::Phigros,
            };
            let lbl = match m {
                JudgeMode::Default => "默认",
                JudgeMode::Phigros => "Phigros",
                JudgeMode::Challenge => "课题模式",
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
            crate::mirror::push_director_toast("已重置大比分", ToastKind::Info);
        }
        StudioCommand::SetTeamNames { red, blue } => {
            crate::tournament::set_team_names(red, blue);
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast("已更新阵营名称", ToastKind::Ok);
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
                if next { "屏元着色器已开启" } else { "屏元着色器已关闭" },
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
                if next { "音频卸载已开启" } else { "音频卸载已关闭" },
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
            crate::mirror::push_director_toast("已重置图池状态", ToastKind::Info);
        }
        StudioCommand::ClearPool => {
            crate::tournament::clear_pool();
            crate::mirror::hub_broadcast_tournament_sync();
            crate::mirror::push_director_toast("已清空图池", ToastKind::Info);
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
                if on { "自动下发: 开" } else { "自动下发: 关" },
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
                crate::mirror::push_director_toast(format!("无法同步开打: {err}"), ToastKind::Warn);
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
            crate::mirror::push_director_toast("已清空 PLM（队列 / 弹幕 / 动态）", ToastKind::Info);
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
            crate::mirror::push_director_toast("已断开 B站互动玩法", ToastKind::Info);
        }
    }
}

fn is_safe_chart_hash(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn stream_chart_files_to_subscriber(stream: &mut TcpStream, chart_hash: &str) -> std::io::Result<()> {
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

fn send_normal_mid_song_catchup(stream: &mut TcpStream) {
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

fn handle_studio_subscriber(mut stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(6)));
    let Ok((tag, payload)) = read_frame_blocking_wire(&mut stream, Duration::from_secs(5)) else {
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

// ==================== PLR / PLD SUBSCRIBER CLIENT ====================

struct SubscriberClientState {
    target_host: Mutex<Option<String>>,
    reconnect_req: AtomicBool,
    connected_server: Mutex<Option<String>>,
    server_plr_count: AtomicUsize,
    server_pld_count: AtomicUsize,
    out_tx: SyncSender<SubToHostMsg>,
}

static SUB_CLIENT: OnceCell<Arc<SubscriberClientState>> = OnceCell::new();

fn parse_studio_addr(raw: &str) -> Option<SocketAddr> {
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

fn sanitize_rel(rel: &str) -> Option<PathBuf> {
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

fn discover_pls_on_lan() -> Option<SocketAddr> {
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

fn run_subscriber_worker(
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

#[cfg(feature = "server")]
pub struct PlsStatusScene {
    lan_ip: String,
    valid_ips: Vec<(String, String)>,
    last_refresh: Instant,
    btn_mode: crate::ui::RectButton,
}

#[cfg(feature = "server")]
impl Default for PlsStatusScene {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "server")]
impl PlsStatusScene {
    pub fn new() -> Self {
        Self {
            lan_ip: crate::mirror::get_local_lan_ip(),
            valid_ips: crate::mirror::get_valid_lan_ips(),
            last_refresh: Instant::now(),
            btn_mode: crate::ui::RectButton::new(),
        }
    }
}

#[cfg(feature = "server")]
impl crate::scene::Scene for PlsStatusScene {
    fn touch(&mut self, _tm: &mut crate::time::TimeManager, touch: &macroquad::prelude::Touch) -> anyhow::Result<bool> {
        if self.btn_mode.touch(touch) {
            let next = !crate::mirror::host_tournament_mode();
            execute_studio_command_locally(StudioCommand::SetTournamentMode(next));
            return Ok(true);
        }
        Ok(false)
    }

    fn update(&mut self, _tm: &mut crate::time::TimeManager) -> anyhow::Result<()> {
        if self.last_refresh.elapsed().as_secs() >= 3 {
            self.last_refresh = Instant::now();
            self.lan_ip = crate::mirror::get_local_lan_ip();
            self.valid_ips = crate::mirror::get_valid_lan_ips();
            crate::weblive::set_lan_ip(self.lan_ip.clone());
        }
        Ok(())
    }

    fn render(&mut self, _tm: &mut crate::time::TimeManager, ui: &mut crate::ui::Ui) -> anyhow::Result<()> {
        use crate::core::{BOLD_FONT, PGR_FONT};
        use macroquad::prelude::*;

        set_camera(&ui.camera());
        let top = ui.top;
        ui.fill_rect(Rect::new(-1.0, -top, 2.0, top * 2.0), Color::from_rgba(8, 12, 20, 255));

        let card = Rect::new(-0.86, -top + 0.08, 1.72, (top * 2.0 - 0.16).max(0.5));
        ui.fill_rect(card, Color::from_rgba(12, 18, 30, 245));
        ui.fill_rect(Rect::new(card.x, card.y, card.w, 0.008), Color::from_rgba(72, 210, 255, 245));

        ui.text("PhiLive Server (PLS)")
            .pos(card.x + 0.06, card.y + 0.08)
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(0.68)
            .color(WHITE)
            .draw_using(&BOLD_FONT);

        let is_tm = crate::mirror::host_tournament_mode();
        let mode_lbl = if is_tm { "模式: 赛事模式 (点击切换)" } else { "模式: 普通模式 (点击切换)" };
        let btn_r = Rect::new(card.right() - 0.56, card.y + 0.04, 0.50, 0.08);
        self.btn_mode.set(ui, btn_r);
        ui.fill_rect(
            btn_r,
            if is_tm {
                Color::from_rgba(24, 92, 146, 235)
            } else {
                Color::from_rgba(24, 38, 62, 235)
            },
        );
        ui.text(mode_lbl)
            .pos(btn_r.center().x, btn_r.center().y)
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(0.38)
            .color(Color::from_rgba(224, 242, 255, 250))
            .draw_using(&BOLD_FONT);

        let (plr_cnt, pld_cnt) = connected_studio_counts();
        let clients = crate::mirror::list_hub_clients();
        let online_plc = clients.iter().filter(|c| c.online).count();

        let mut y = card.y + 0.20;
        let line_h = 0.082;
        let lines = [
            format!("本机 IP: {}   |   PLC 端口: TCP :29483 / UDP :29482", self.lan_ip),
            format!("StudioBus: TCP :{STUDIO_BUS_PORT} / UDP :{STUDIO_DISCOVERY_PORT}   |   WebLive: http://{}:{}", self.lan_ip, crate::weblive::WEBLIVE_PORT),
            format!("在线连接: PLC × {online_plc}   |   PLR × {plr_cnt}   |   PLD × {pld_cnt}"),
        ];
        for l in &lines {
            ui.text(l)
                .pos(card.x + 0.06, y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.42)
                .color(Color::from_rgba(210, 226, 246, 245))
                .draw_using(&PGR_FONT);
            y += line_h;
        }

        if !self.valid_ips.is_empty() {
            y += 0.02;
            let nics: Vec<String> = self
                .valid_ips
                .iter()
                .take(4)
                .map(|(n, ip)| format!("{n}: {ip}"))
                .collect();
            ui.text(format!("有效网卡: {}", nics.join("  ·  ")))
                .pos(card.x + 0.06, y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(card.w - 0.12)
                .size(0.36)
                .color(Color::from_rgba(142, 182, 220, 230))
                .draw_using(&BOLD_FONT);
        }

        Ok(())
    }
}

/// Compact control & status viewer for `PLR` (PhiLive Renderer).
/// `PLR` renders the 2× SSAA broadcast canvas offscreen to Spout2/Syphon and presents
/// only this lightweight control/status window instead of blitting the full game frame.
#[cfg(feature = "server")]
pub struct PlrControlPanel {
    icon_tex: Option<macroquad::prelude::Texture2D>,
    icon_medium_tex: Option<macroquad::prelude::Texture2D>,
    icon_micro_tex: Option<macroquad::prelude::Texture2D>,
    addr_input: String,
    addr_focused: bool,
    toast: Option<(String, Instant)>,
}

#[cfg(feature = "server")]
impl Default for PlrControlPanel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "server")]
impl PlrControlPanel {
    pub fn new() -> Self {
        use macroquad::prelude::{FilterMode, Texture2D};
        let load_icon = |name: &str| {
            crate::embedded_assets::read_asset(name)
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|img| {
                    let rgba = img.to_rgba8();
                    let tex = Texture2D::from_rgba8(
                        rgba.width() as u16,
                        rgba.height() as u16,
                        rgba.as_raw(),
                    );
                    tex.set_filter(FilterMode::Linear);
                    tex
                })
        };
        Self {
            icon_tex: load_icon("icon.png"),
            icon_medium_tex: load_icon("icon_medium.png"),
            icon_micro_tex: load_icon("icon_micro.png"),
            addr_input: get_studio_target_server().unwrap_or_default(),
            addr_focused: false,
            toast: None,
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn apply_addr_connect(&mut self) {
        let trimmed = self.addr_input.trim().to_string();
        if trimmed.is_empty() {
            set_studio_target_server(None);
            self.set_toast("已切换为局域网自动发现 PLS");
        } else {
            set_studio_target_server(Some(trimmed.clone()));
            self.set_toast(format!("正在连接 PLS: {trimmed}"));
        }
        self.addr_focused = false;
    }

    fn poll_text_input(&mut self) {
        if !self.addr_focused {
            while macroquad::prelude::get_char_pressed().is_some() {}
            return;
        }
        use macroquad::prelude::*;
        if is_key_pressed(KeyCode::Escape) {
            self.addr_focused = false;
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            while get_char_pressed().is_some() {}
            self.apply_addr_connect();
            return;
        }
        if is_key_pressed(KeyCode::Backspace) {
            self.addr_input.pop();
        }
        while let Some(ch) = get_char_pressed() {
            if !ch.is_control() && self.addr_input.len() < 64 {
                self.addr_input.push(ch);
            }
        }
    }

    pub fn render(&mut self, painter: &mut crate::ui::TextPainter, fps: u32) {
        use crate::core::{BOLD_FONT, PGR_FONT};
        use crate::ext::ScaleType;
        use crate::mirror::{
            copy_text_to_clipboard, get_connected_peer, host_tournament_mode, is_in_game_scene,
            list_hub_clients,
        };
        use macroquad::prelude::*;

        self.poll_text_input();

        const TITLEBAR_H: f32 = 34.0;
        const CAPTION_BTN_W: f32 = 36.0;
        const CAPTION_TOTAL_W: f32 = CAPTION_BTN_W * 2.0;

        let has_right_captions =
            cfg!(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))));
        let right_cap_w = if has_right_captions { CAPTION_TOTAL_W } else { 0.0 };

        let win_w = screen_width().max(320.0);
        let win_h = screen_height().max(220.0);
        let dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);
        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (TITLEBAR_H * dpi).round() as i32,
            (right_cap_w * dpi).round() as i32,
        );

        let sw = (win_w / dpi).max(300.0);
        let sh = (win_h / dpi).max(200.0);
        let (mx_p, my_p) = mouse_position();
        let mx = mx_p / dpi;
        let my = my_p / dpi;
        let clicked = is_mouse_button_pressed(MouseButton::Left);

        set_default_camera();
        clear_background(Color::from_rgba(10, 14, 22, 255));

        let mut ui = crate::ui::Ui::new(painter, Some((0, 0, win_w.round() as i32, win_h.round() as i32)));
        set_camera(&ui.camera());

        let top = ui.top;
        let px_x = |x: f32| -1.0 + (x / sw) * 2.0;
        let px_y = |y: f32| -top + (y / sh) * (2.0 * top);
        let px_w = |w: f32| (w / sw) * 2.0;
        let px_h = |h: f32| (h / sh) * (2.0 * top);
        let px_rect = |x: f32, y: f32, w: f32, h: f32| Rect::new(px_x(x), px_y(y), px_w(w), px_h(h));
        let font_sz = |px: f32| (px / sh) * (2.0 * top) * 16.5;
        let in_box = |x: f32, y: f32, w: f32, h: f32| mx >= x && mx <= x + w && my >= y && my <= y + h;

        let draw_card = |ui: &mut crate::ui::Ui, x: f32, y: f32, w: f32, h: f32| {
            let r = px_rect(x, y, w, h);
            ui.fill_rect(r, Color::from_rgba(18, 24, 38, 242));
            let b = Color::from_rgba(255, 255, 255, 24);
            ui.fill_rect(px_rect(x, y, w, 1.0), b);
            ui.fill_rect(px_rect(x, y + h - 1.0, w, 1.0), b);
            ui.fill_rect(px_rect(x, y, 1.0, h), b);
            ui.fill_rect(px_rect(x + w - 1.0, y, 1.0, h), b);
        };

        let draw_btn = |ui: &mut crate::ui::Ui,
                        x: f32,
                        y: f32,
                        w: f32,
                        h: f32,
                        label: &str,
                        active: bool|
         -> bool {
            let hovered = in_box(x, y, w, h);
            let bg = if active {
                if hovered {
                    Color::from_rgba(52, 132, 224, 245)
                } else {
                    Color::from_rgba(40, 114, 204, 232)
                }
            } else if hovered {
                Color::from_rgba(44, 56, 82, 245)
            } else {
                Color::from_rgba(28, 36, 54, 235)
            };
            ui.fill_rect(px_rect(x, y, w, h), bg);
            let b = if active {
                Color::from_rgba(130, 200, 255, 160)
            } else {
                Color::from_rgba(255, 255, 255, 34)
            };
            ui.fill_rect(px_rect(x, y, w, 1.0), b);
            ui.fill_rect(px_rect(x, y + h - 1.0, w, 1.0), b);
            ui.fill_rect(px_rect(x, y, 1.0, h), b);
            ui.fill_rect(px_rect(x + w - 1.0, y, 1.0, h), b);
            ui.text(label)
                .pos(px_x(x + w * 0.5), px_y(y + h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(px_w(w - 8.0))
                .size(font_sz(11.0))
                .color(Color::from_rgba(236, 244, 255, 250))
                .draw_using(&BOLD_FONT);
            clicked && hovered
        };

        // ===== Frameless Custom Titlebar =====
        let pls_ep = connected_pls_endpoint();
        ui.fill_rect(px_rect(0.0, 0.0, sw, TITLEBAR_H), Color::from_rgba(6, 9, 16, 228));
        ui.fill_rect(px_rect(0.0, TITLEBAR_H - 1.0, sw, 1.0), Color::from_rgba(255, 255, 255, 22));
        let tcy = TITLEBAR_H * 0.5;
        let mut tx = if cfg!(target_os = "macos") { 74.0 } else { 10.0 };
        let icon_phys = (18.0 * dpi).round();
        let chosen_icon = if icon_phys <= 32.0 {
            self.icon_micro_tex.or(self.icon_medium_tex).or(self.icon_tex)
        } else if icon_phys <= 72.0 {
            self.icon_medium_tex.or(self.icon_tex)
        } else {
            self.icon_tex
        };
        if let Some(icon) = chosen_icon {
            let ir = px_rect(tx, tcy - 9.0, 18.0, 18.0);
            ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
            tx += 24.0;
        }
        ui.text("PhiLive Renderer")
            .pos(px_x(tx), px_y(tcy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(font_sz(12.2))
            .color(WHITE)
            .draw_using(&BOLD_FONT);
        tx += 108.0;

        let badge_w = 100.0;
        let badge_h = 20.0;
        let (badge_bg, badge_fg, badge_txt) = if pls_ep.is_some() {
            (
                Color::from_rgba(22, 74, 52, 225),
                Color::from_rgba(128, 242, 180, 255),
                format!("已连接 · {fps} FPS"),
            )
        } else {
            (
                Color::from_rgba(78, 56, 24, 225),
                Color::from_rgba(255, 214, 130, 255),
                format!("连接中 · {fps} FPS"),
            )
        };
        let max_badge_x = sw - right_cap_w - badge_w - 8.0;
        let bx = tx.min(max_badge_x).max(tx);
        if bx + badge_w <= sw - right_cap_w - 4.0 {
            ui.fill_rect(px_rect(bx, tcy - badge_h * 0.5, badge_w, badge_h), badge_bg);
            ui.text(badge_txt)
                .pos(px_x(bx + badge_w * 0.5), px_y(tcy))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(font_sz(10.0))
                .color(badge_fg)
                .draw_using(&BOLD_FONT);
        }

        // Minimize `—` & Close `×` caption buttons (Windows & Linux; macOS uses native traffic lights)
        if has_right_captions {
            let bx_min = sw - CAPTION_TOTAL_W;
            let bx_cls = bx_min + CAPTION_BTN_W;
            if in_box(bx_min, 0.0, CAPTION_BTN_W, TITLEBAR_H) {
                ui.fill_rect(
                    px_rect(bx_min, 0.0, CAPTION_BTN_W, TITLEBAR_H - 1.0),
                    Color::from_rgba(255, 255, 255, 24),
                );
                if clicked {
                    miniquad::native::custom_chrome::minimize();
                }
            }
            if in_box(bx_cls, 0.0, CAPTION_BTN_W, TITLEBAR_H) {
                ui.fill_rect(
                    px_rect(bx_cls, 0.0, CAPTION_BTN_W, TITLEBAR_H - 1.0),
                    Color::from_rgba(232, 17, 35, 238),
                );
                if clicked {
                    miniquad::native::custom_chrome::close();
                }
            }
            let ico_col = Color::from_rgba(236, 242, 252, 238);
            ui.fill_rect(px_rect(bx_min + CAPTION_BTN_W * 0.5 - 5.0, tcy, 10.0, 1.2), ico_col);
            ui.text("×")
                .pos(px_x(bx_cls + CAPTION_BTN_W * 0.5), px_y(tcy - 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(font_sz(14.5))
                .color(ico_col)
                .draw_using(&PGR_FONT);
        }

        let pad = 12.0;
        let cw = sw - pad * 2.0;
        let mut y = TITLEBAR_H + 10.0;

        // ===== Card 1: PLS Connection =====
        let c1_h = 78.0;
        draw_card(&mut ui, pad, y, cw, c1_h);
        ui.text("PLS 连接")
            .pos(px_x(pad + 10.0), px_y(y + 13.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(font_sz(11.0))
            .color(Color::from_rgba(150, 200, 255, 240))
            .draw_using(&BOLD_FONT);

        let conn_desc = match &pls_ep {
            Some(ep) => format!("当前节点: {ep}"),
            None => match get_studio_target_server() {
                Some(t) => format!("正在连接指定地址: {t}"),
                None => format!("正在自动发现局域网 PLS (:{STUDIO_BUS_PORT})"),
            },
        };
        ui.text(conn_desc)
            .pos(px_x(pad + 10.0), px_y(y + 30.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(px_w(cw - 20.0))
            .size(font_sz(10.4))
            .color(Color::from_rgba(218, 232, 248, 240))
            .draw_using(&PGR_FONT);

        let inp_x = pad + 10.0;
        let inp_y = y + 44.0;
        let btn_w = 48.0;
        let inp_w = (cw - 20.0 - btn_w * 2.0 - 12.0).max(90.0);
        let inp_h = 24.0;
        if clicked {
            if in_box(inp_x, inp_y, inp_w, inp_h) {
                self.addr_focused = true;
            } else if !in_box(inp_x + inp_w + 6.0, inp_y, btn_w, inp_h) {
                self.addr_focused = false;
            }
        }
        ui.fill_rect(
            px_rect(inp_x, inp_y, inp_w, inp_h),
            Color::from_rgba(10, 14, 24, 245),
        );
        let inp_border = if self.addr_focused {
            Color::from_rgba(100, 185, 255, 220)
        } else {
            Color::from_rgba(255, 255, 255, 36)
        };
        ui.fill_rect(px_rect(inp_x, inp_y, inp_w, 1.0), inp_border);
        ui.fill_rect(px_rect(inp_x, inp_y + inp_h - 1.0, inp_w, 1.0), inp_border);
        ui.fill_rect(px_rect(inp_x, inp_y, 1.0, inp_h), inp_border);
        ui.fill_rect(px_rect(inp_x + inp_w - 1.0, inp_y, 1.0, inp_h), inp_border);
        let disp_txt = if self.addr_input.is_empty() && !self.addr_focused {
            "留空自动发现，或输入 IP:端口".to_string()
        } else if self.addr_focused {
            format!("{}|", self.addr_input)
        } else {
            self.addr_input.clone()
        };
        let disp_col = if self.addr_input.is_empty() && !self.addr_focused {
            Color::from_rgba(120, 140, 168, 200)
        } else {
            Color::from_rgba(235, 244, 255, 250)
        };
        ui.text(disp_txt)
            .pos(px_x(inp_x + 8.0), px_y(inp_y + inp_h * 0.5))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(px_w(inp_w - 12.0))
            .size(font_sz(10.4))
            .color(disp_col)
            .draw_using(&PGR_FONT);

        if draw_btn(&mut ui, inp_x + inp_w + 6.0, inp_y, btn_w, inp_h, "连接", true) {
            self.apply_addr_connect();
        }
        if draw_btn(
            &mut ui,
            inp_x + inp_w + 6.0 + btn_w + 6.0,
            inp_y,
            btn_w,
            inp_h,
            "自动",
            false,
        ) {
            self.addr_input.clear();
            self.addr_focused = false;
            set_studio_target_server(None);
            self.set_toast("已重置为自动发现 PLS");
        }
        y += c1_h + 8.0;

        // ===== Card 2: Broadcast Output =====
        let c2_h = 62.0;
        draw_card(&mut ui, pad, y, cw, c2_h);
        ui.text("画面输出")
            .pos(px_x(pad + 10.0), px_y(y + 14.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(font_sz(11.0))
            .color(Color::from_rgba(150, 200, 255, 240))
            .draw_using(&BOLD_FONT);

        let src_btn_lbl = if cfg!(target_os = "macos") {
            "复制 Syphon 源名"
        } else if cfg!(target_os = "windows") {
            "复制 Spout2 源名"
        } else {
            "复制源名: PhiLive"
        };
        let copy_w = 104.0;
        if draw_btn(&mut ui, pad + cw - 10.0 - copy_w, y + 6.0, copy_w, 22.0, src_btn_lbl, false) {
            copy_text_to_clipboard("PhiLive");
            self.set_toast("已复制源名: PhiLive");
        }

        let out_status = crate::spout_out::get_status_label();
        ui.text(format!("输出状态: {out_status}"))
            .pos(px_x(pad + 10.0), px_y(y + 42.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(px_w(cw - 20.0))
            .size(font_sz(10.5))
            .color(Color::from_rgba(218, 232, 248, 240))
            .draw_using(&PGR_FONT);
        y += c2_h + 8.0;

        // ===== Card 3: Live Session Status =====
        let c3_h = 80.0;
        draw_card(&mut ui, pad, y, cw, c3_h);
        ui.text("实时状态")
            .pos(px_x(pad + 10.0), px_y(y + 13.0))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(font_sz(11.0))
            .color(Color::from_rgba(150, 200, 255, 240))
            .draw_using(&BOLD_FONT);

        let mode_str = if host_tournament_mode() { "赛事模式" } else { "普通模式" };
        let play_str = if is_in_game_scene() { "正在渲染谱面" } else { "待机" };
        let clients = list_hub_clients();
        let online_plc = clients.iter().filter(|c| c.online).count();
        let plc_str = if online_plc > 0 {
            format!("PLC 在线 × {online_plc}")
        } else if let Some(peer) = get_connected_peer() {
            format!("已连接 PLC: {peer}")
        } else {
            "等待 PLC 连接".to_string()
        };
        let (plr_cnt, pld_cnt) = remote_studio_counts();

        let status_lines = [
            format!("模式: {mode_str}  |  渲染状态: {play_str}"),
            format!("客户端: {plc_str}"),
            format!("集群节点: PLR × {plr_cnt}  |  PLD × {pld_cnt}"),
        ];
        for (idx, line) in status_lines.iter().enumerate() {
            ui.text(line)
                .pos(px_x(pad + 10.0), px_y(y + 31.0 + idx as f32 * 16.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(px_w(cw - 20.0))
                .size(font_sz(10.4))
                .color(Color::from_rgba(214, 228, 246, 240))
                .draw_using(&PGR_FONT);
        }

        // ===== Toast Footer =====
        if let Some((ref msg, ts)) = self.toast {
            if ts.elapsed() < Duration::from_secs(3) {
                let ty = sh - 26.0;
                ui.fill_rect(
                    px_rect(pad, ty, cw, 20.0),
                    Color::from_rgba(32, 72, 120, 235),
                );
                ui.text(msg)
                    .pos(px_x(pad + cw * 0.5), px_y(ty + 10.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(font_sz(10.0))
                    .color(Color::from_rgba(235, 246, 255, 250))
                    .draw_using(&BOLD_FONT);
            } else {
                self.toast = None;
            }
        }

        // Subtle outer 1px glass rim
        let rim = Color::from_rgba(255, 255, 255, 24);
        ui.fill_rect(px_rect(0.0, 0.0, sw, 1.0), rim);
        ui.fill_rect(px_rect(0.0, sh - 1.0, sw, 1.0), rim);
        ui.fill_rect(px_rect(0.0, 0.0, 1.0, sh), rim);
        ui.fill_rect(px_rect(sw - 1.0, 0.0, 1.0, sh), rim);

        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
    }
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn test_chart_hash_and_rel_path_sanitization() {
        assert!(is_safe_chart_hash("b600d8cbbc123456"));
        assert!(is_safe_chart_hash("chart_01-A"));
        assert!(!is_safe_chart_hash(""));
        assert!(!is_safe_chart_hash("../escape"));
        assert!(!is_safe_chart_hash("a/b"));
        assert!(!is_safe_chart_hash("a\\b"));
        assert!(!is_safe_chart_hash(&"x".repeat(129)));

        assert_eq!(
            sanitize_rel("music/song.ogg"),
            Some(PathBuf::from("music").join("song.ogg"))
        );
        assert_eq!(sanitize_rel(""), None);
        assert_eq!(sanitize_rel("../evil.dll"), None);
        assert_eq!(sanitize_rel("sub/../../evil.dll"), None);
        assert_eq!(sanitize_rel("/etc/passwd"), None);
    }

    #[test]
    fn test_bili_update_config_backward_compat_deserialization() {
        // Older PLD peers without `relay_url` field must still deserialize cleanly
        let legacy_json = r#"{"BiliUpdateConfig":{"app_id":1800340330838,"code":"ABC","access_key_id":null,"access_key_secret":null}}"#;
        let cmd: StudioCommand = serde_json::from_str(legacy_json).expect("deserialize legacy BiliUpdateConfig");
        match cmd {
            StudioCommand::BiliUpdateConfig {
                app_id,
                code,
                relay_url,
                ..
            } => {
                assert_eq!(app_id, Some(1800340330838));
                assert_eq!(code.as_deref(), Some("ABC"));
                assert_eq!(relay_url, None);
            }
            _ => panic!("unexpected variant"),
        }
    }
}


