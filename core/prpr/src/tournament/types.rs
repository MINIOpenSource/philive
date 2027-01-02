//! Tournament format, view mode, roster, pool, and wire payload types.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum TournamentFormat {
    #[default]
    Points,
    Bo1,
    Bo3,
    Bo5,
    Bo7,
}

impl TournamentFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Points => crate::stl!("points-match"),
            Self::Bo1 => "BO1",
            Self::Bo3 => "BO3",
            Self::Bo5 => "BO5",
            Self::Bo7 => "BO7",
        }
    }

    pub fn is_bo(self) -> bool {
        !matches!(self, Self::Points)
    }

    pub fn target_wins(self) -> u8 {
        match self {
            Self::Points => 0,
            Self::Bo1 => 1,
            Self::Bo3 => 2,
            Self::Bo5 => 3,
            Self::Bo7 => 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum TournamentViewMode {
    #[default]
    Single = 0,
    Dual = 1,
    Quad = 2,
}

impl TournamentViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => crate::stl!("view-single"),
            Self::Dual => crate::stl!("view-dual"),
            Self::Quad => crate::stl!("view-quad"),
        }
    }
}

pub fn team_label(team: u8) -> &'static str {
    match team {
        1 => "红方",
        2 => "蓝方",
        _ => "个人",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RosterBinding {
    pub client_id: String,
    pub player_name: String,
    pub preferred_slot: u8,
    /// 0 = none/individual, 1 = Red, 2 = Blue
    #[serde(default)]
    pub team: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PoolItemStatus {
    #[default]
    Available,
    Banned {
        by_team: u8,
        by_name: String,
    },
    Picked {
        by_team: u8,
        by_name: String,
    },
    Played {
        winner_team: u8,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TournamentPoolEntry {
    pub chart_key: String,
    pub tag: String,
    pub title: String,
    pub composer: String,
    #[serde(default)]
    pub charter: String,
    #[serde(default)]
    pub illustrator: String,
    pub level: String,
    pub difficulty: f32,
    #[serde(default)]
    pub total_notes: u32,
    #[serde(default)]
    pub track_length: f64,
    #[serde(default)]
    pub avg_nps: f32,
    #[serde(default)]
    pub peak_nps: u32,
    #[serde(default)]
    pub status: PoolItemStatus,
    pub chart_dir: PathBuf,
    #[serde(default)]
    pub cover_path: Option<PathBuf>,
    #[serde(default)]
    pub cover_thumb_b64: String,
    /// Sightread / Blind chart ("初见谱"): hides title, cover, composer, charter, and difficulty until played.
    #[serde(default)]
    pub is_blind: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolChartWire {
    pub chart_key: String,
    pub tag: String,
    pub title: String,
    pub composer: String,
    #[serde(default)]
    pub charter: String,
    #[serde(default)]
    pub illustrator: String,
    pub level: String,
    pub difficulty: f32,
    #[serde(default)]
    pub total_notes: u32,
    #[serde(default)]
    pub track_length: f32,
    #[serde(default)]
    pub avg_nps: f32,
    #[serde(default)]
    pub peak_nps: u32,
    /// 0 = Available, 1 = Banned, 2 = Picked, 3 = Played
    pub status_code: u8,
    pub status_team: u8,
    pub status_by: String,
    #[serde(default)]
    pub cover_jpeg_b64: String,
    #[serde(default)]
    pub is_blind: bool,
}

impl From<&TournamentPoolEntry> for PoolChartWire {
    fn from(e: &TournamentPoolEntry) -> Self {
        let (status_code, status_team, status_by) = match &e.status {
            PoolItemStatus::Available => (0, 0, String::new()),
            PoolItemStatus::Banned { by_team, by_name } => (1, *by_team, by_name.clone()),
            PoolItemStatus::Picked { by_team, by_name } => (2, *by_team, by_name.clone()),
            PoolItemStatus::Played { winner_team } => (3, *winner_team, String::new()),
        };
        let mask_blind = e.is_blind && !matches!(e.status, PoolItemStatus::Played { .. });
        Self {
            chart_key: e.chart_key.clone(),
            tag: e.tag.clone(),
            title: if mask_blind { "初见谱".to_string() } else { e.title.clone() },
            composer: if mask_blind { "???".to_string() } else { e.composer.clone() },
            charter: if mask_blind { "???".to_string() } else { e.charter.clone() },
            illustrator: if mask_blind { "???".to_string() } else { e.illustrator.clone() },
            level: if mask_blind { "??? Lv.?".to_string() } else { e.level.clone() },
            difficulty: if mask_blind { 0.0 } else { e.difficulty },
            total_notes: if mask_blind { 0 } else { e.total_notes },
            track_length: if mask_blind { 0.0 } else { e.track_length as f32 },
            avg_nps: if mask_blind { 0.0 } else { e.avg_nps },
            peak_nps: if mask_blind { 0 } else { e.peak_nps },
            status_code,
            status_team,
            status_by,
            cover_jpeg_b64: if mask_blind { String::new() } else { e.cover_thumb_b64.clone() },
            is_blind: e.is_blind,
        }
    }
}

pub fn encode_cover_thumb_b64(cover_path: &std::path::Path) -> String {
    use base64::Engine as _;
    let Ok(raw) = std::fs::read(cover_path) else {
        return String::new();
    };
    let Ok(img) = image::load_from_memory(&raw) else {
        return String::new();
    };
    let rgb = img
        .resize_to_fill(320, 180, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let mut out = Vec::with_capacity(16 * 1024);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 78);
    if enc
        .encode(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
        .is_err()
    {
        return String::new();
    }
    base64::engine::general_purpose::STANDARD.encode(&out)
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TournamentSyncPayload {
    pub my_slot: u8,
    pub my_name: String,
    pub my_team: u8,
    pub format_label: String,
    pub is_bo: bool,
    pub target_wins: u8,
    pub red_name: String,
    pub blue_name: String,
    pub red_wins: u8,
    pub blue_wins: u8,
    pub turn_active: bool,
    pub turn_team: u8,
    pub turn_slot: Option<u8>,
    pub turn_is_pick: bool,
    pub picked_key: Option<String>,
    pub pool: Vec<PoolChartWire>,
}

impl TournamentSyncPayload {
    pub fn is_my_turn(&self) -> bool {
        if !self.turn_active {
            return false;
        }
        if let Some(req_slot) = self.turn_slot {
            return self.my_slot == req_slot;
        }
        if self.turn_team > 0 {
            if self.my_team > 0 {
                return self.my_team == self.turn_team;
            }
            // Fallback when teams haven't been tagged explicitly: Slot A (0) = Red (1), Slot B (1) = Blue (2)
            return (self.turn_team == 1 && self.my_slot == 0)
                || (self.turn_team == 2 && self.my_slot == 1);
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BpTurn {
    pub team: u8,
    pub slot: Option<u8>,
    pub is_pick: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchSeriesSummary {
    pub format: TournamentFormat,
    pub red_name: String,
    pub blue_name: String,
    pub red_wins: u8,
    pub blue_wins: u8,
    pub target_wins: u8,
    pub last_round_winner: Option<u8>,
    pub current_turn: Option<BpTurn>,
    pub bp_queue_remaining: usize,
    pub picked_key: Option<String>,
    pub auto_dispatch_pick: bool,
    pub view_mode: TournamentViewMode,
    pub dual_left: u8,
    pub dual_right: u8,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct PersistedPoolFile {
    pub(super) format: TournamentFormat,
    pub(super) red_name: String,
    pub(super) blue_name: String,
    pub(super) auto_dispatch_pick: bool,
    pub(super) pool: Vec<TournamentPoolEntry>,
}
