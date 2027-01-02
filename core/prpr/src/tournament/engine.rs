//! Core `TournamentEngine` state, persistence, and global lock.

#[allow(unused_imports)]
use super::*;


pub(super) struct TournamentEngine {
    pub(super) roster: HashMap<String, RosterBinding>,
    pub(super) format: TournamentFormat,
    pub(super) red_name: String,
    pub(super) blue_name: String,
    pub(super) red_wins: u8,
    pub(super) blue_wins: u8,
    pub(super) last_round_winner: Option<u8>,
    pub(super) round_series_counted: bool,
    pub(super) pool: Vec<TournamentPoolEntry>,
    pub(super) current_turn: Option<BpTurn>,
    pub(super) bp_queue: VecDeque<BpTurn>,
    pub(super) picked_key: Option<String>,
    pub(super) auto_dispatch_pick: bool,
    pub(super) view_mode: TournamentViewMode,
    pub(super) dual_left: u8,
    pub(super) dual_right: u8,
}

impl Default for TournamentEngine {
    fn default() -> Self {
        Self {
            roster: HashMap::new(),
            format: TournamentFormat::Points,
            red_name: "红方".to_string(),
            blue_name: "蓝方".to_string(),
            red_wins: 0,
            blue_wins: 0,
            last_round_winner: None,
            round_series_counted: false,
            pool: Vec::new(),
            current_turn: None,
            bp_queue: VecDeque::new(),
            picked_key: None,
            auto_dispatch_pick: false,
            view_mode: TournamentViewMode::Single,
            dual_left: 0,
            dual_right: 1,
        }
    }
}

impl TournamentEngine {
    pub(super) fn server_dir() -> Option<PathBuf> {
        #[cfg(all(
            not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")),
            feature = "server"
        ))]
        {
            let dir = crate::embedded_assets::desktop_app_dir("server");
            let _ = std::fs::create_dir_all(&dir);
            Some(dir)
        }
        #[cfg(not(all(
            not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")),
            feature = "server"
        )))]
        {
            None
        }
    }

    pub(super) fn load_from_disk() -> Self {
        let mut eng = Self::default();
        if let Some(dir) = Self::server_dir() {
            if let Ok(raw) = std::fs::read_to_string(dir.join("tournament_roster.json")) {
                if let Ok(list) = serde_json::from_str::<Vec<RosterBinding>>(&raw) {
                    for item in list {
                        eng.roster.insert(item.client_id.clone(), item);
                    }
                }
            }
            if let Ok(raw) = std::fs::read_to_string(dir.join("tournament_pool.json")) {
                if let Ok(saved) = serde_json::from_str::<PersistedPoolFile>(&raw) {
                    eng.format = saved.format;
                    if !saved.red_name.trim().is_empty() {
                        eng.red_name = saved.red_name;
                    }
                    if !saved.blue_name.trim().is_empty() {
                        eng.blue_name = saved.blue_name;
                    }
                    eng.auto_dispatch_pick = saved.auto_dispatch_pick;
                    eng.pool = saved
                        .pool
                        .into_iter()
                        .filter(|e| e.chart_dir.join("info.yml").exists())
                        .map(|mut e| {
                            if e.cover_thumb_b64.is_empty() {
                                if let Some(ref cp) = e.cover_path {
                                    e.cover_thumb_b64 = encode_cover_thumb_b64(cp);
                                }
                            }
                            e
                        })
                        .collect();
                    eng.picked_key = eng
                        .pool
                        .iter()
                        .find(|e| matches!(e.status, PoolItemStatus::Picked { .. }))
                        .map(|e| e.chart_key.clone());
                }
            }
        }
        eng
    }

    pub(super) fn save_roster(&self) {
        if let Some(dir) = Self::server_dir() {
            let mut list: Vec<&RosterBinding> = self.roster.values().collect();
            list.sort_by_key(|r| r.preferred_slot);
            if let Ok(json) = serde_json::to_string_pretty(&list) {
                let _ = std::fs::write(dir.join("tournament_roster.json"), json);
            }
        }
    }

    pub(super) fn save_pool(&self) {
        if let Some(dir) = Self::server_dir() {
            let payload = PersistedPoolFile {
                format: self.format,
                red_name: self.red_name.clone(),
                blue_name: self.blue_name.clone(),
                auto_dispatch_pick: self.auto_dispatch_pick,
                pool: self.pool.clone(),
            };
            if let Ok(json) = serde_json::to_string_pretty(&payload) {
                let _ = std::fs::write(dir.join("tournament_pool.json"), json);
            }
        }
    }

    pub(super) fn next_auto_tag(&self, level_str: &str) -> String {
        let upper = level_str.to_ascii_uppercase();
        let prefix = if upper.contains("AT") {
            "AT"
        } else if upper.contains("IN") {
            "IN"
        } else if upper.contains("HD") {
            "HD"
        } else if upper.contains("EZ") {
            "EZ"
        } else if upper.contains("SP") {
            "SP"
        } else {
            "MP"
        };
        let mut idx = 1u32;
        loop {
            let cand = format!("{prefix}{idx}");
            if !self.pool.iter().any(|p| p.tag.eq_ignore_ascii_case(&cand)) {
                return cand;
            }
            idx += 1;
        }
    }
}

pub(super) static ENGINE: OnceCell<Mutex<TournamentEngine>> = OnceCell::new();
pub(super) static CLIENT_SYNC_STATE: OnceCell<Mutex<Option<TournamentSyncPayload>>> = OnceCell::new();

pub(super) fn engine() -> &'static Mutex<TournamentEngine> {
    ENGINE.get_or_init(|| Mutex::new(TournamentEngine::load_from_disk()))
}

