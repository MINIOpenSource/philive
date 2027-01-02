//! Bilibili Open Platform constants, configuration persistence, and status snapshots.

#[allow(unused_imports)]
use super::*;

pub const DEFAULT_API_BASE: &str = "https://live-open.biliapi.com";
pub const DEFAULT_RELAY_URL: &str =
    "https://philive-bilibili-live-open.secret-redelivery.public-apis.minicml.com";
pub const DEFAULT_POW_BITS: u32 = 18;
pub const DEFAULT_ACCESS_KEY_ID: &str = "";
pub const DEFAULT_ACCESS_KEY_SECRET: &str = "";
pub const DEFAULT_APP_ID: i64 = 1800340330838;

pub const HEARTBEAT_HTTP_INTERVAL_SECS: u64 = 20;
pub const HEARTBEAT_WS_INTERVAL_SECS: u64 = 30;

// Official Bilibili WebSocket header constants (16-byte big-endian)
pub const HEADER_LEN: u16 = 16;
pub const PROTO_PLAIN_JSON: u16 = 0;
pub const PROTO_HEARTBEAT_INT: u16 = 1;
pub const PROTO_ZLIB: u16 = 2;

pub const OP_HEARTBEAT: u32 = 2;
pub const OP_HEARTBEAT_REPLY: u32 = 3;
pub const OP_SEND_SMS_REPLY: u32 = 5;
pub const OP_AUTH: u32 = 7;
pub const OP_AUTH_REPLY: u32 = 8;

// Official Interactive Gameplay `cmd` constants
pub const CMD_DM: &str = "LIVE_OPEN_PLATFORM_DM";
pub const CMD_SEND_GIFT: &str = "LIVE_OPEN_PLATFORM_SEND_GIFT";
pub const CMD_SUPER_CHAT: &str = "LIVE_OPEN_PLATFORM_SUPER_CHAT";
pub const CMD_SUPER_CHAT_DEL: &str = "LIVE_OPEN_PLATFORM_SUPER_CHAT_DEL";
pub const CMD_GUARD: &str = "LIVE_OPEN_PLATFORM_GUARD";
pub const CMD_LIKE: &str = "LIVE_OPEN_PLATFORM_LIKE";
pub const CMD_LIVE_ROOM_ENTER: &str = "LIVE_OPEN_PLATFORM_LIVE_ROOM_ENTER";
pub const CMD_LIVE_START: &str = "LIVE_OPEN_PLATFORM_LIVE_START";
pub const CMD_LIVE_END: &str = "LIVE_OPEN_PLATFORM_LIVE_END";
pub const CMD_INTERACTION_END: &str = "LIVE_OPEN_PLATFORM_INTERACTION_END";

// ==================== CONFIGURATION & STATUS ====================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BiliOpenConfig {
    #[serde(default = "default_access_key_id")]
    pub access_key_id: String,
    #[serde(default = "default_access_key_secret")]
    pub access_key_secret: String,
    #[serde(default = "default_app_id")]
    pub app_id: i64,
    #[serde(default)]
    pub code: String,
    #[serde(default = "default_api_base")]
    pub api_base: String,
    /// Signing relay base URL (default: official PhiLive relay).
    /// When non-empty, uses minimal plain-text `/s`, `/h`, `/e` + 18-bit stateless PoW without client-side secrets.
    /// Set to empty string to use direct HMAC-SHA256 signed mode with local AccessKey ID/Secret.
    #[serde(default = "default_relay_url")]
    pub relay_url: String,
    #[serde(default)]
    pub relay_token: String,
    #[serde(default)]
    pub auto_connect: bool,
}

pub(super) fn default_access_key_id() -> String {
    DEFAULT_ACCESS_KEY_ID.to_string()
}

pub(super) fn default_access_key_secret() -> String {
    DEFAULT_ACCESS_KEY_SECRET.to_string()
}

pub(super) fn default_api_base() -> String {
    DEFAULT_API_BASE.to_string()
}

pub(super) fn default_app_id() -> i64 {
    DEFAULT_APP_ID
}

pub(super) fn default_relay_url() -> String {
    DEFAULT_RELAY_URL.to_string()
}

impl Default for BiliOpenConfig {
    fn default() -> Self {
        Self {
            access_key_id: default_access_key_id(),
            access_key_secret: default_access_key_secret(),
            app_id: default_app_id(),
            code: String::new(),
            api_base: default_api_base(),
            relay_url: default_relay_url(),
            relay_token: String::new(),
            auto_connect: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BiliConnState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Error,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BiliOpenStatusSnapshot {
    pub state: BiliConnState,
    pub app_id: i64,
    pub has_code: bool,
    pub code_masked: String,
    pub access_key_id: String,
    #[serde(default)]
    pub has_secret: bool,
    #[serde(default)]
    pub relay_url: String,
    pub room_id: i64,
    pub anchor_uname: String,
    pub game_id: String,
    pub last_error: Option<String>,
    pub msg_count: u64,
}

impl BiliOpenStatusSnapshot {
    pub fn short_plm_tag(&self) -> Option<String> {
        match self.state {
            BiliConnState::Connected => {
                if !self.anchor_uname.is_empty() && self.room_id > 0 {
                    Some(format!("B站 #{} · {}", self.room_id, self.anchor_uname))
                } else if self.room_id > 0 {
                    Some(format!("B站 #{}", self.room_id))
                } else {
                    Some("B站 已连接".to_string())
                }
            }
            BiliConnState::Connecting => Some("B站 连接中".to_string()),
            BiliConnState::Error => Some("B站 异常".to_string()),
            BiliConnState::Disconnected => None,
        }
    }
}

pub(super) fn mask_code(code: &str) -> String {
    let t = code.trim();
    if t.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 4 {
        return "*".repeat(chars.len());
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len().saturating_sub(2)..].iter().collect();
    format!("{head}****{tail}")
}

pub(super) fn config_file_path() -> PathBuf {
    crate::embedded_assets::desktop_app_dir("server").join("bili_open.json")
}

pub(super) fn load_config_from_disk_and_env() -> BiliOpenConfig {
    let mut cfg = std::fs::read_to_string(config_file_path())
        .ok()
        .and_then(|s| serde_json::from_str::<BiliOpenConfig>(&s).ok())
        .unwrap_or_default();

    if cfg.access_key_id.trim().is_empty() {
        cfg.access_key_id = default_access_key_id();
    }
    if cfg.access_key_secret.trim().is_empty() {
        cfg.access_key_secret = default_access_key_secret();
    }
    if cfg.api_base.trim().is_empty() {
        cfg.api_base = default_api_base();
    }
    if cfg.app_id <= 0 {
        cfg.app_id = default_app_id();
    }

    if let Ok(v) = std::env::var("PHILIVE_BILI_ACCESS_KEY_ID") {
        if !v.trim().is_empty() {
            cfg.access_key_id = v.trim().to_string();
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_ACCESS_KEY_SECRET") {
        if !v.trim().is_empty() {
            cfg.access_key_secret = v.trim().to_string();
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_APP_ID") {
        if let Ok(id) = v.trim().parse::<i64>() {
            cfg.app_id = id;
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_CODE") {
        if !v.trim().is_empty() {
            cfg.code = v.trim().to_string();
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_API_BASE") {
        if !v.trim().is_empty() {
            cfg.api_base = v.trim().trim_end_matches('/').to_string();
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_RELAY_URL") {
        if !v.trim().is_empty() {
            cfg.relay_url = v.trim().trim_end_matches('/').to_string();
        }
    }
    if let Ok(v) = std::env::var("PHILIVE_BILI_RELAY_TOKEN") {
        if !v.trim().is_empty() {
            cfg.relay_token = v.trim().to_string();
        }
    }
    cfg
}

pub(super) fn save_config_to_disk(cfg: &BiliOpenConfig) {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, json);
    }
}

