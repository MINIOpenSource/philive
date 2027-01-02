//! Mirror wire protocol messages, fast-sync binary codec, and TCP framing helpers.

#[allow(unused_imports)]
use super::*;

pub const DISCOVERY_PORT: u16 = 29481;
pub const TABLET_UDP_PORT: u16 = 29482;
pub const TCP_PORT: u16 = 29483;
pub const TABLET_TCP_PORT: u16 = 29484;
pub const MIRROR_PROTOCOL_VERSION: u16 = 3;
pub(super) const DISCOVER_MAGIC: &[u8] = b"PHILIVE_MIRROR_DISCOVER_V2";
pub(super) const REPLY_PREFIX: &str = "PHILIVE_MIRROR_TCP:";
pub(super) const PING_MAGIC: &[u8] = b"PHILIVE_MIRROR_PING_V3";
pub(super) const PONG_PREFIX: &str = "PHILIVE_MIRROR_PONG_V3:";
pub(super) const TOURNAMENT_DISCOVER_MAGIC: &[u8] = b"PHILIVE_MIRROR_TOURNAMENT_DISCOVER_V1";
pub(super) const TOURNAMENT_REPLY_PREFIX: &str = "PHILIVE_MIRROR_TOURNAMENT_TCP:";
pub(super) const TOURNAMENT_PING_MAGIC: &[u8] = b"PHILIVE_MIRROR_TOURNAMENT_PING_V1";
pub(super) const TOURNAMENT_PONG_PREFIX: &str = "PHILIVE_MIRROR_TOURNAMENT_PONG_V1:";

pub(super) const FRAME_JSON: u8 = 1;
pub(super) const FRAME_BIN: u8 = 2;
pub(super) const FRAME_FAST_SYNC: u8 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MirrorJudgeEvent {
    HoldStart {
        time: f64,
        line_id: u32,
        note_id: u32,
        perfect: bool,
    },
    Judged {
        time: f64,
        line_id: u32,
        note_id: u32,
        /// 0=Perfect, 1=Good, 2=Bad, 3=Miss
        kind: u8,
        diff: f64,
    },
}

impl MirrorJudgeEvent {
    pub fn to_judgement(kind: u8) -> Judgement {
        match kind {
            0 => Judgement::Perfect,
            1 => Judgement::Good,
            2 => Judgement::Bad,
            _ => Judgement::Miss,
        }
    }
    pub fn from_judgement(j: Judgement) -> u8 {
        match j {
            Judgement::Perfect => 0,
            Judgement::Good => 1,
            Judgement::Bad => 2,
            Judgement::Miss => 3,
        }
    }
    pub fn dedup_key(&self) -> (u32, u32, u8) {
        match *self {
            Self::HoldStart { line_id, note_id, .. } => (line_id, note_id, 0),
            Self::Judged { line_id, note_id, .. } => (line_id, note_id, 1),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum ClientMsg {
    Hello {
        device: String,
        #[serde(default)]
        screen_w: u32,
        #[serde(default)]
        screen_h: u32,
        #[serde(default)]
        protocol_version: u16,
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        player_name: String,
        #[serde(default)]
        slot_hint: Option<u8>,
        #[serde(default)]
        tournament_mode: bool,
        #[serde(default)]
        auth: Option<crate::auth::AuthProof>,
    },
    Ping,
    PrepareChart {
        chart_hash: String,
        chart_name: String,
        info: ChartInfo,
        config: Config,
        #[serde(default)]
        screen_w: u32,
        #[serde(default)]
        screen_h: u32,
    },
    ChartFilesBegin {
        chart_hash: String,
        total_files: usize,
        total_bytes: u64,
    },
    ChartFileHeader {
        rel_path: String,
        size: u64,
    },
    ChartFilesCommit {
        chart_hash: String,
    },
    Reset,
    ChartEnd,
    ChartReady,
    TimeSyncReq {
        t0_ms: u64,
    },
    StartAt {
        target_host_ms: u64,
    },
    StatusUpdate {
        status: String,
    },
    ChartPreview {
        name: String,
        composer: String,
        #[serde(default)]
        charter: String,
        #[serde(default)]
        illustrator: String,
        level: String,
        #[serde(default)]
        difficulty: Option<f32>,
        #[serde(default)]
        id: Option<i32>,
    },
    ChartPreviewCover {
        jpeg_b64: String,
    },
    EndingAction {
        action: u8,
    },
    TournamentChartStatus {
        chart_hash: String,
        cached: bool,
    },
    RttReport {
        rtt_ms: u32,
    },
    TournamentBpSelect {
        chart_key: String,
        is_pick: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum HostMsg {
    Ping,
    HelloAck {
        #[serde(default)]
        protocol_version: u16,
        #[serde(default)]
        assigned_slot: u8,
        #[serde(default)]
        hub_mode: bool,
        #[serde(default)]
        resumed_active_chart: bool,
    },
    AuthRejected {
        reason: String,
    },
    ChartReady,
    JudgementAck {
        acked_count: u32,
    },
    TimeSyncResp {
        t0_ms: u64,
        host_ms: u64,
    },
    ChartStatus {
        chart_hash: String,
        cached: bool,
    },
    OffloadConfig {
        audio_offload: bool,
        shader_offload: bool,
    },
    TournamentPrepareChart {
        chart_hash: String,
        chart_name: String,
        info: ChartInfo,
        #[serde(default)]
        judge_mode: u8,
        #[serde(default)]
        blind_mode: bool,
    },
    TournamentConfig {
        judge_mode: u8,
    },
    TournamentPause {
        paused: bool,
    },
    TournamentAbort,
    TournamentChartFilesBegin {
        chart_hash: String,
        total_files: usize,
        total_bytes: u64,
    },
    TournamentChartFileHeader {
        rel_path: String,
        size: u64,
    },
    TournamentChartFilesCommit {
        chart_hash: String,
    },
    TournamentStartAt {
        target_host_ms: u64,
    },
    TournamentStateSync(crate::tournament::TournamentSyncPayload),
    ModeRejected {
        host_tournament: bool,
        #[serde(default)]
        switched: bool,
        message: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub enum GameSyncEvent {
    Frame {
        state_phase: u8,
        tm_now: f64,
        res_time: f64,
        paused: bool,
        touches: Vec<(f32, f32)>,
        judgements: Vec<MirrorJudgeEvent>,
    },
    Reset,
    ChartEnd,
}

pub(crate) fn encode_fast_frame(
    state_phase: u8,
    tm_now: f64,
    res_time: f64,
    paused: bool,
    touches: &[(f32, f32)],
    judgements: &[MirrorJudgeEvent],
) -> Vec<u8> {
    let t_len = touches.len().min(32);
    let j_len = judgements.len().min(64);
    let mut out = Vec::with_capacity(20 + t_len * 8 + j_len * 22);
    out.push(state_phase);
    out.push(if paused { 1 } else { 0 });
    out.extend_from_slice(&tm_now.to_le_bytes());
    out.extend_from_slice(&res_time.to_le_bytes());
    out.push(t_len as u8);
    for &(x, y) in touches.iter().take(t_len) {
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
    }
    out.push(j_len as u8);
    for j in judgements.iter().take(j_len) {
        match *j {
            MirrorJudgeEvent::HoldStart {
                time,
                line_id,
                note_id,
                perfect,
            } => {
                out.push(0);
                out.extend_from_slice(&time.to_le_bytes());
                out.extend_from_slice(&line_id.to_le_bytes());
                out.extend_from_slice(&note_id.to_le_bytes());
                out.push(if perfect { 1 } else { 0 });
                out.extend_from_slice(&0.0f32.to_le_bytes());
            }
            MirrorJudgeEvent::Judged {
                time,
                line_id,
                note_id,
                kind,
                diff,
            } => {
                out.push(1);
                out.extend_from_slice(&time.to_le_bytes());
                out.extend_from_slice(&line_id.to_le_bytes());
                out.extend_from_slice(&note_id.to_le_bytes());
                out.push(kind);
                out.extend_from_slice(&(diff as f32).to_le_bytes());
            }
        }
    }
    out
}

pub(crate) fn decode_fast_frame(buf: &[u8]) -> Option<GameSyncEvent> {
    if buf.len() < 20 {
        return None;
    }
    let state_phase = buf[0];
    let paused = buf[1] != 0;
    let tm_now = f64::from_le_bytes(buf[2..10].try_into().ok()?);
    let res_time = f64::from_le_bytes(buf[10..18].try_into().ok()?);
    let t_len = buf[18] as usize;
    let mut off = 19;
    if buf.len() < off + t_len * 8 + 1 {
        return None;
    }
    let mut touches = Vec::with_capacity(t_len);
    for _ in 0..t_len {
        let x = f32::from_le_bytes(buf[off..off + 4].try_into().ok()?);
        let y = f32::from_le_bytes(buf[off + 4..off + 8].try_into().ok()?);
        touches.push((x, y));
        off += 8;
    }
    let j_len = buf[off] as usize;
    off += 1;
    let remaining = buf.len().saturating_sub(off);
    // Support both v2 (22 bytes/judgement with f32 diff) and legacy v1 (18 bytes/judgement)
    let stride = if j_len > 0 && remaining >= j_len * 22 {
        22
    } else if remaining >= j_len * 18 {
        18
    } else {
        return None;
    };
    let mut judgements = Vec::with_capacity(j_len);
    for _ in 0..j_len {
        let tag = buf[off];
        let time = f64::from_le_bytes(buf[off + 1..off + 9].try_into().ok()?);
        let line_id = u32::from_le_bytes(buf[off + 9..off + 13].try_into().ok()?);
        let note_id = u32::from_le_bytes(buf[off + 13..off + 17].try_into().ok()?);
        let extra = buf[off + 17];
        let diff = if stride == 22 {
            f32::from_le_bytes(buf[off + 18..off + 22].try_into().ok()?) as f64
        } else {
            0.0
        };
        off += stride;
        if tag == 0 {
            judgements.push(MirrorJudgeEvent::HoldStart {
                time,
                line_id,
                note_id,
                perfect: extra != 0,
            });
        } else {
            judgements.push(MirrorJudgeEvent::Judged {
                time,
                line_id,
                note_id,
                kind: extra,
                diff,
            });
        }
    }
    Some(GameSyncEvent::Frame {
        state_phase,
        tm_now,
        res_time,
        paused,
        touches,
        judgements,
    })
}

pub(super) fn write_all_chunked(stream: &mut TcpStream, mut data: &[u8], max_stall: Duration) -> std::io::Result<()> {
    let mut last_progress = Instant::now();
    while !data.is_empty() {
        let chunk = &data[..data.len().min(32 * 1024)];
        match stream.write(chunk) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "socket closed during frame write",
                ));
            }
            Ok(n) => {
                data = &data[n..];
                last_progress = Instant::now();
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e)
                if (e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock)
                    && last_progress.elapsed() < max_stall =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn write_frame(stream: &mut TcpStream, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    let len = (payload.len() as u32)
        .checked_add(1)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"))?;
    let max_stall = Duration::from_secs(12);
    // Coalesce header + payload into a single buffer so TCP_NODELAY does not
    // fragment every message into 3 tiny 802.11 Wi-Fi frames.
    if payload.len() <= 2048 {
        let mut stack = [0u8; 5 + 2048];
        stack[..4].copy_from_slice(&len.to_le_bytes());
        stack[4] = tag;
        stack[5..5 + payload.len()].copy_from_slice(payload);
        write_all_chunked(stream, &stack[..5 + payload.len()], max_stall)
    } else {
        let mut buf = Vec::with_capacity(5 + payload.len());
        buf.extend_from_slice(&len.to_le_bytes());
        buf.push(tag);
        buf.extend_from_slice(payload);
        write_all_chunked(stream, &buf, max_stall)
    }
}

pub(super) fn read_bytes_with_progress(
    stream: &mut TcpStream,
    mut dst: &mut [u8],
    max_stall: Duration,
) -> std::io::Result<()> {
    let mut last_progress = Instant::now();
    while !dst.is_empty() {
        match stream.read(dst) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "eof mid-frame",
                ));
            }
            Ok(n) => {
                dst = &mut dst[n..];
                last_progress = Instant::now();
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e)
                if (e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock)
                    && last_progress.elapsed() < max_stall =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Polls up to `first_byte_wait` for the start of a frame (consuming 0 bytes on idle timeout so
/// framing never desynchronizes), then reads the remainder tolerating packet-loss stalls up to
/// `body_stall_limit` since the last received byte.
pub fn write_frame_wire(stream: &mut TcpStream, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    write_frame(stream, tag, payload)
}

#[cfg(feature = "server")]
pub(crate) fn read_frame_poll_wire(
    stream: &mut TcpStream,
    first_byte_wait: Duration,
    body_stall_limit: Duration,
) -> std::io::Result<(u8, Vec<u8>)> {
    read_frame_poll(stream, first_byte_wait, body_stall_limit)
}

pub const MAX_PREAUTH_FRAME_BYTES: usize = 64 * 1024;
pub(super) const MAX_CHART_TRANSFER_FILES: usize = 4096;
pub(super) const MAX_CHART_TRANSFER_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_CHART_TRANSFER_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn is_safe_chart_hash(hash: &str) -> bool {
    !hash.is_empty()
        && hash.len() <= 128
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn read_frame_blocking_wire(
    stream: &mut TcpStream,
    max_stall: Duration,
) -> std::io::Result<(u8, Vec<u8>)> {
    read_frame_blocking_capped(stream, max_stall, 512 * 1024 * 1024)
}

pub fn read_frame_blocking_wire_capped(
    stream: &mut TcpStream,
    max_stall: Duration,
    max_len: usize,
) -> std::io::Result<(u8, Vec<u8>)> {
    read_frame_blocking_capped(stream, max_stall, max_len)
}

pub(super) fn read_frame_poll(
    stream: &mut TcpStream,
    first_byte_wait: Duration,
    body_stall_limit: Duration,
) -> std::io::Result<(u8, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(first_byte_wait));
    let mut len_buf = [0u8; 4];
    loop {
        match stream.read(&mut len_buf[..1]) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "socket closed",
                ));
            }
            Ok(1) => break,
            Ok(_) => unreachable!(),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    read_bytes_with_progress(stream, &mut len_buf[1..4], body_stall_limit)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > 512 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid frame length",
        ));
    }
    let mut tag = [0u8; 1];
    read_bytes_with_progress(stream, &mut tag, body_stall_limit)?;
    let mut buf = vec![0u8; len - 1];
    if !buf.is_empty() {
        read_bytes_with_progress(stream, &mut buf, body_stall_limit)?;
    }
    Ok((tag[0], buf))
}

pub(super) fn read_frame_blocking(stream: &mut TcpStream, max_stall: Duration) -> std::io::Result<(u8, Vec<u8>)> {
    read_frame_blocking_capped(stream, max_stall, 512 * 1024 * 1024)
}

pub(super) fn read_frame_blocking_capped(
    stream: &mut TcpStream,
    max_stall: Duration,
    max_len: usize,
) -> std::io::Result<(u8, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let mut len_buf = [0u8; 4];
    read_bytes_with_progress(stream, &mut len_buf, max_stall)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > max_len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid frame length",
        ));
    }
    let mut tag = [0u8; 1];
    read_bytes_with_progress(stream, &mut tag, max_stall)?;
    let mut buf = vec![0u8; len - 1];
    if !buf.is_empty() {
        read_bytes_with_progress(stream, &mut buf, max_stall)?;
    }
    Ok((tag[0], buf))
}

pub(super) fn write_json<T: Serialize>(stream: &mut TcpStream, msg: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    write_frame(stream, FRAME_JSON, &bytes)
}

