//! Studio Bus command enums, wire messages, and JSON framing helper.

#[allow(unused_imports)]
use super::*;

pub const STUDIO_BUS_PORT: u16 = 29485;
pub const STUDIO_DISCOVERY_PORT: u16 = 29486;
pub(super) const STUDIO_DISCOVER_MAGIC: &[u8] = b"PHILIVE_STUDIO_DISCOVER_V1";
pub(super) const STUDIO_DISCOVER_REPLY_PREFIX: &str = "PHILIVE_STUDIO_TCP:";

pub(super) const TAG_JSON: u8 = 1;
pub(super) const TAG_BIN: u8 = 2;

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
    TogglePoolItemBlind { chart_key: String },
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
    SetBroadcastLayout {
        comp_w: u32,
        comp_h: u32,
        plm_ratio: f32,
        plt_ratio: f32,
        #[serde(default)]
        arrangement: u8,
    },
    ResetBroadcastLayout,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum SubToHostMsg {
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
pub(super) enum HostToSubMsg {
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

pub(super) fn write_json<T: Serialize>(stream: &mut TcpStream, msg: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    write_frame_wire(stream, TAG_JSON, &bytes)
}

