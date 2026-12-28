//! Bilibili Live Open Platform — Interactive Gameplay (哔哩哔哩直播开放平台 · 互动玩法) client.
//!
//! Aligns with the official Open Platform specification:
//! - Base URL: `https://live-open.biliapi.com`
//! - Signed POST HTTP APIs (HMAC-SHA256 over canonical `x-bili-*` headers + lowercase MD5 body):
//!   * `POST /v2/app/start`          (start session -> `game_id`, `websocket_info`, `anchor_info`)
//!   * `POST /v2/app/heartbeat`      (20s keep-alive for `game_id`)
//!   * `POST /v2/app/batchHeartbeat` (batch keep-alive for multiple `game_ids`)
//!   * `POST /v2/app/end`            (graceful session termination)
//! - Official 16-byte big-endian WebSocket binary protocol (`OP_AUTH=7`, `OP_AUTH_REPLY=8`,
//!   `OP_HEARTBEAT=2` every 30s, `OP_HEARTBEAT_REPLY=3`, `OP_SEND_SMS_REPLY=5`,
//!   `protover=0` plain UTF-8 JSON, `protover=2` zlib-compressed nested packets).
//! - All 10 official `LIVE_OPEN_PLATFORM_*` `cmd` events mapped into PLM (`meta_window::ingest_live_event`).

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use hmac::{Hmac, Mac};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use sha1::{Digest as Sha1Digest, Sha1};
use sha2::Sha256;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
};
use tracing::{info, warn};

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

fn default_access_key_id() -> String {
    DEFAULT_ACCESS_KEY_ID.to_string()
}

fn default_access_key_secret() -> String {
    DEFAULT_ACCESS_KEY_SECRET.to_string()
}

fn default_api_base() -> String {
    DEFAULT_API_BASE.to_string()
}

fn default_app_id() -> i64 {
    DEFAULT_APP_ID
}

fn default_relay_url() -> String {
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

fn mask_code(code: &str) -> String {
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

fn config_file_path() -> PathBuf {
    crate::embedded_assets::desktop_app_dir("server").join("bili_open.json")
}

fn load_config_from_disk_and_env() -> BiliOpenConfig {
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

fn save_config_to_disk(cfg: &BiliOpenConfig) {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, json);
    }
}

// ==================== PURE-RUST RFC 1321 MD5 & HMAC-SHA256 SIGNING ====================

/// Computes lowercase hex MD5 digest (RFC 1321) for `x-bili-content-md5`.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6,
        10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = data.to_vec();
    let orig_bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&orig_bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());
    hex::encode(digest)
}

#[derive(Clone, Debug)]
pub struct SignedBiliHeaders {
    pub access_key_id: String,
    pub content_md5: String,
    pub signature_method: String,
    pub signature_nonce: String,
    pub signature_version: String,
    pub timestamp: String,
    pub authorization: String,
}

/// Builds the official Bilibili Open Platform signed headers for a raw JSON body.
pub fn sign_request_headers(
    access_key_id: &str,
    access_key_secret: &str,
    body_json: &str,
    timestamp: u64,
    nonce: &str,
) -> SignedBiliHeaders {
    let content_md5 = md5_hex(body_json.as_bytes());
    let ts_str = timestamp.to_string();
    let canonical = format!(
        "x-bili-accesskeyid:{access_key_id}\n\
x-bili-content-md5:{content_md5}\n\
x-bili-signature-method:HMAC-SHA256\n\
x-bili-signature-nonce:{nonce}\n\
x-bili-signature-version:1.0\n\
x-bili-timestamp:{ts_str}"
    );
    let mut mac =
        Hmac::<Sha256>::new_from_slice(access_key_secret.as_bytes()).expect("HMAC accepts any key");
    mac.update(canonical.as_bytes());
    let authorization = hex::encode(mac.finalize().into_bytes());
    SignedBiliHeaders {
        access_key_id: access_key_id.to_string(),
        content_md5,
        signature_method: "HMAC-SHA256".to_string(),
        signature_nonce: nonce.to_string(),
        signature_version: "1.0".to_string(),
        timestamp: ts_str,
        authorization,
    }
}

// ==================== OFFICIAL HTTP API MODELS ====================

#[derive(Clone, Debug, Deserialize)]
pub struct ApiEnvelope<T> {
    pub code: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub request_id: String,
    pub data: Option<T>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StartAppData {
    pub game_info: GameInfo,
    pub websocket_info: WebsocketInfo,
    pub anchor_info: AnchorInfo,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GameInfo {
    pub game_id: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WebsocketInfo {
    pub auth_body: String,
    #[serde(default)]
    pub wss_link: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AnchorInfo {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BatchHeartbeatData {
    #[serde(default)]
    pub failed_game_ids: Vec<String>,
}

pub fn map_api_error_message(code: i64, message: &str) -> String {
    let hint = match code {
        4000 | 4001 => "请求参数错误",
        4002 | 4003 => "签名或鉴权失败，请检查 AccessKey ID / Secret",
        4004 => "请求时间戳过期，请校准本机时间",
        4005 => "Nonce 重复",
        7000 | 7001 => "主播身份码无效或已过期",
        7002 => "直播间不存在或无权限",
        7003 => "互动场次不存在或已结束",
        7004 | 7007 => "项目 App ID 无效或未发布",
        _ => "",
    };
    if hint.is_empty() {
        format!("B站接口错误 ({code}): {message}")
    } else if message.trim().is_empty() {
        format!("{hint} ({code})")
    } else {
        format!("{hint} ({code}: {message})")
    }
}

fn ensure_rustls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn build_http_client() -> Result<reqwest::Client> {
    ensure_rustls_provider();
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .context("failed to build HTTP client for Bilibili Open Platform")
}

/// Solves the stateless SHA-256 PoW for relay `POST /s`:
/// finds `nonce` such that `SHA256("philive:{code}:{ts}:{nonce}")` has `>= bits` leading zero bits.
pub fn solve_relay_pow(code: &str, ts: u64, bits: u32) -> u64 {
    use sha2::Digest;
    let prefix = format!("philive:{code}:{ts}:");
    let mut nonce = 0u64;
    loop {
        let mut hasher = Sha256::new();
        hasher.update(prefix.as_bytes());
        hasher.update(nonce.to_string().as_bytes());
        let hash = hasher.finalize();
        if count_leading_zero_bits(&hash) >= bits {
            return nonce;
        }
        nonce = nonce.wrapping_add(1);
    }
}

pub fn count_leading_zero_bits(hash: &[u8]) -> u32 {
    let mut n = 0u32;
    for &b in hash {
        if b == 0 {
            n += 8;
        } else {
            n += b.leading_zeros();
            break;
        }
    }
    n
}

async fn relay_plain_post<Resp: for<'de> Deserialize<'de>>(
    http: &reqwest::Client,
    cfg: &BiliOpenConfig,
    short_path: &str,
    plain_body: &str,
    pow_header: Option<String>,
) -> Result<ApiEnvelope<Resp>> {
    let relay = cfg.relay_url.trim().trim_end_matches('/');
    let url = format!("{relay}{short_path}");
    let mut req = http
        .post(&url)
        .header("Accept", "application/json")
        .header("Content-Type", "text/plain; charset=utf-8");
    if !cfg.relay_token.trim().is_empty() {
        req = req.header("X-PhiLive-Relay-Token", cfg.relay_token.trim());
    }
    if let Some(pow) = pow_header {
        req = req.header("X-Pow", pow);
    }
    let resp = req
        .body(plain_body.to_string())
        .send()
        .await
        .with_context(|| format!("POST relay {short_path} failed"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("POST relay {short_path} HTTP {status}: {text}");
    }
    let env: ApiEnvelope<Resp> = serde_json::from_str(&text)
        .with_context(|| format!("POST relay {short_path} invalid JSON: {text}"))?;
    Ok(env)
}

async fn signed_post<Req: Serialize, Resp: for<'de> Deserialize<'de>>(
    http: &reqwest::Client,
    cfg: &BiliOpenConfig,
    path: &str,
    payload: &Req,
) -> Result<ApiEnvelope<Resp>> {
    let body = serde_json::to_string(payload)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let nonce = uuid::Uuid::new_v4().to_string();
    let hdr = sign_request_headers(&cfg.access_key_id, &cfg.access_key_secret, &body, ts, &nonce);

    let url = format!("{}{}", cfg.api_base.trim_end_matches('/'), path);
    let resp = http
        .post(&url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("x-bili-accesskeyid", hdr.access_key_id)
        .header("x-bili-content-md5", hdr.content_md5)
        .header("x-bili-signature-method", hdr.signature_method)
        .header("x-bili-signature-nonce", hdr.signature_nonce)
        .header("x-bili-signature-version", hdr.signature_version)
        .header("x-bili-timestamp", hdr.timestamp)
        .header("Authorization", hdr.authorization)
        .body(body)
        .send()
        .await
        .with_context(|| format!("POST {path} failed"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("POST {path} HTTP {status}: {text}");
    }
    let env: ApiEnvelope<Resp> = serde_json::from_str(&text)
        .with_context(|| format!("POST {path} invalid JSON: {text}"))?;
    Ok(env)
}

/// `POST /v2/app/start` (or relay `POST /s` with 18-bit stateless PoW)
pub async fn api_start(http: &reqwest::Client, cfg: &BiliOpenConfig) -> Result<StartAppData> {
    let code = cfg.code.trim();
    let env: ApiEnvelope<StartAppData> = if !cfg.relay_url.trim().is_empty() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let nonce = solve_relay_pow(code, ts, DEFAULT_POW_BITS);
        relay_plain_post(http, cfg, "/s", code, Some(format!("{ts}:{nonce}"))).await?
    } else {
        #[derive(Serialize)]
        struct Req<'a> {
            code: &'a str,
            app_id: i64,
        }
        signed_post(
            http,
            cfg,
            "/v2/app/start",
            &Req {
                code,
                app_id: cfg.app_id,
            },
        )
        .await?
    };
    if env.code != 0 {
        bail!("{}", map_api_error_message(env.code, &env.message));
    }
    env.data.ok_or_else(|| anyhow!("B站 /v2/app/start 返回空 data"))
}

/// `POST /v2/app/heartbeat` (or relay `POST /h`)
pub async fn api_heartbeat(
    http: &reqwest::Client,
    cfg: &BiliOpenConfig,
    game_id: &str,
) -> Result<()> {
    let env: ApiEnvelope<serde_json::Value> = if !cfg.relay_url.trim().is_empty() {
        relay_plain_post(http, cfg, "/h", game_id, None).await?
    } else {
        #[derive(Serialize)]
        struct Req<'a> {
            game_id: &'a str,
        }
        signed_post(http, cfg, "/v2/app/heartbeat", &Req { game_id }).await?
    };
    if env.code != 0 {
        bail!("{}", map_api_error_message(env.code, &env.message));
    }
    Ok(())
}

/// `POST /v2/app/batchHeartbeat`
pub async fn api_batch_heartbeat(
    http: &reqwest::Client,
    cfg: &BiliOpenConfig,
    game_ids: &[String],
) -> Result<BatchHeartbeatData> {
    #[derive(Serialize)]
    struct Req<'a> {
        game_ids: &'a [String],
    }
    let env: ApiEnvelope<BatchHeartbeatData> =
        signed_post(http, cfg, "/v2/app/batchHeartbeat", &Req { game_ids }).await?;
    if env.code != 0 {
        bail!("{}", map_api_error_message(env.code, &env.message));
    }
    Ok(env.data.unwrap_or_default())
}

/// `POST /v2/app/end` (or relay `POST /e`)
pub async fn api_end(http: &reqwest::Client, cfg: &BiliOpenConfig, game_id: &str) -> Result<()> {
    let env: ApiEnvelope<serde_json::Value> = if !cfg.relay_url.trim().is_empty() {
        relay_plain_post(http, cfg, "/e", game_id, None).await?
    } else {
        #[derive(Serialize)]
        struct Req<'a> {
            app_id: i64,
            game_id: &'a str,
        }
        signed_post(
            http,
            cfg,
            "/v2/app/end",
            &Req {
                app_id: cfg.app_id,
                game_id,
            },
        )
        .await?
    };
    if env.code != 0 {
        bail!("{}", map_api_error_message(env.code, &env.message));
    }
    Ok(())
}

// ==================== BILIBILI 16-BYTE BINARY PACKET FRAMING ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiliPacket {
    pub protover: u16,
    pub op: u32,
    pub seq: u32,
    pub body: Vec<u8>,
}

/// Encodes a Bilibili WebSocket binary packet with a 16-byte big-endian header.
pub fn encode_bili_packet(op: u32, protover: u16, seq: u32, body: &[u8]) -> Vec<u8> {
    let total_len = (HEADER_LEN as usize + body.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(&HEADER_LEN.to_be_bytes());
    out.extend_from_slice(&protover.to_be_bytes());
    out.extend_from_slice(&op.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Decodes one or more concatenated Bilibili binary packets, recursively decompressing
/// `protover == 2` (zlib) payloads into inner packets.
pub fn decode_bili_packets(buf: &[u8]) -> Result<Vec<BiliPacket>> {
    let mut out = Vec::new();
    decode_bili_packets_inner(buf, 0, &mut out)?;
    Ok(out)
}

fn decode_bili_packets_inner(buf: &[u8], depth: u8, out: &mut Vec<BiliPacket>) -> Result<()> {
    if depth > 4 {
        bail!("Bilibili packet nesting depth exceeded");
    }
    let mut offset = 0usize;
    while offset + 16 <= buf.len() {
        let packet_len = u32::from_be_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ]) as usize;
        let header_len = u16::from_be_bytes([buf[offset + 4], buf[offset + 5]]) as usize;
        let protover = u16::from_be_bytes([buf[offset + 6], buf[offset + 7]]);
        let op = u32::from_be_bytes([
            buf[offset + 8],
            buf[offset + 9],
            buf[offset + 10],
            buf[offset + 11],
        ]);
        let seq = u32::from_be_bytes([
            buf[offset + 12],
            buf[offset + 13],
            buf[offset + 14],
            buf[offset + 15],
        ]);

        if packet_len < header_len || header_len < 16 || offset + packet_len > buf.len() {
            bail!(
                "malformed Bilibili packet: packet_len={packet_len}, header_len={header_len}, remaining={}",
                buf.len() - offset
            );
        }
        let body = &buf[offset + header_len..offset + packet_len];
        if op == OP_SEND_SMS_REPLY && protover == PROTO_ZLIB {
            const MAX_ZLIB_DECOMPRESSED_BYTES: usize = 4 * 1024 * 1024;
            let decompressed = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
                body,
                MAX_ZLIB_DECOMPRESSED_BYTES,
            )
            .map_err(|e| anyhow!("zlib decompress failed: {e:?}"))?;
            decode_bili_packets_inner(&decompressed, depth + 1, out)?;
        } else {
            out.push(BiliPacket {
                protover,
                op,
                seq,
                body: body.to_vec(),
            });
        }
        offset += packet_len;
    }
    Ok(())
}

// ==================== ALL 10 OFFICIAL `LIVE_OPEN_PLATFORM_*` EVENT SCHEMAS ====================

#[derive(Clone, Debug, Default, Deserialize)]
pub struct DmData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub msg: String,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub dm_type: i32,
    #[serde(default)]
    pub emoji_img_url: String,
    #[serde(default)]
    pub reply_open_id: String,
    #[serde(default)]
    pub reply_uname: String,
    #[serde(default)]
    pub is_admin: i32,
    #[serde(default)]
    pub glory_level: i32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ComboInfo {
    #[serde(default)]
    pub combo_base_num: u32,
    #[serde(default)]
    pub combo_count: u32,
    #[serde(default)]
    pub combo_id: String,
    #[serde(default)]
    pub combo_timeout: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BlindGiftInfo {
    #[serde(default)]
    pub blind_gift_id: i64,
    #[serde(default)]
    pub status: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SendGiftData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub gift_id: i64,
    #[serde(default)]
    pub gift_name: String,
    #[serde(default)]
    pub gift_num: u32,
    /// Unit price in 1/1000 RMB (1000 == ¥1.00)
    #[serde(default)]
    pub price: i64,
    #[serde(default)]
    pub r_price: i64,
    #[serde(default)]
    pub paid: bool,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub gift_icon: String,
    #[serde(default)]
    pub combo_gift: bool,
    #[serde(default)]
    pub combo_info: Option<ComboInfo>,
    #[serde(default)]
    pub blind_gift: Option<BlindGiftInfo>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SuperChatData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub message_id: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub rmb: f32,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub start_time: i64,
    #[serde(default)]
    pub end_time: i64,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SuperChatDelData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub message_ids: Vec<i64>,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GuardUserInfo {
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GuardData {
    #[serde(default)]
    pub user_info: GuardUserInfo,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub guard_num: u32,
    #[serde(default)]
    pub guard_unit: String,
    /// Price in 1/1000 RMB
    #[serde(default)]
    pub price: i64,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LikeData {
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub like_text: String,
    #[serde(default)]
    pub like_count: u32,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct RoomEnterData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LiveStatusData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub area_name: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct InteractionEndData {
    #[serde(default)]
    pub game_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug)]
pub enum BiliOpenMessage {
    Dm(DmData),
    SendGift(SendGiftData),
    SuperChat(SuperChatData),
    SuperChatDel(SuperChatDelData),
    Guard(GuardData),
    Like(LikeData),
    RoomEnter(RoomEnterData),
    LiveStart(LiveStatusData),
    LiveEnd(LiveStatusData),
    InteractionEnd(InteractionEndData),
    Unknown { cmd: String },
}

/// Parses an incoming `OP_SEND_SMS_REPLY` JSON payload into a typed `BiliOpenMessage`.
pub fn parse_open_platform_json(raw: &str) -> Result<BiliOpenMessage> {
    let val: serde_json::Value = serde_json::from_str(raw)?;
    let cmd = val
        .get("cmd")
        .and_then(|c| c.as_str())
        .unwrap_or_default()
        .to_string();
    let data = val.get("data").cloned().unwrap_or(serde_json::Value::Null);
    let msg = match cmd.as_str() {
        CMD_DM => BiliOpenMessage::Dm(serde_json::from_value(data)?),
        CMD_SEND_GIFT => BiliOpenMessage::SendGift(serde_json::from_value(data)?),
        CMD_SUPER_CHAT => BiliOpenMessage::SuperChat(serde_json::from_value(data)?),
        CMD_SUPER_CHAT_DEL => BiliOpenMessage::SuperChatDel(serde_json::from_value(data)?),
        CMD_GUARD => BiliOpenMessage::Guard(serde_json::from_value(data)?),
        CMD_LIKE => BiliOpenMessage::Like(serde_json::from_value(data)?),
        CMD_LIVE_ROOM_ENTER => BiliOpenMessage::RoomEnter(serde_json::from_value(data)?),
        CMD_LIVE_START => BiliOpenMessage::LiveStart(serde_json::from_value(data)?),
        CMD_LIVE_END => BiliOpenMessage::LiveEnd(serde_json::from_value(data)?),
        CMD_INTERACTION_END => BiliOpenMessage::InteractionEnd(serde_json::from_value(data)?),
        _ => BiliOpenMessage::Unknown { cmd },
    };
    Ok(msg)
}

/// Converts a `BiliOpenMessage` into PLM's `LiveEvent` (if applicable).
pub fn to_plm_live_event(msg: BiliOpenMessage) -> Option<crate::meta_window::LiveEvent> {
    use crate::meta_window::LiveEvent;
    match msg {
        BiliOpenMessage::Dm(d) => {
            let medal_name = if d.fans_medal_wearing_status && !d.fans_medal_name.trim().is_empty()
            {
                Some(d.fans_medal_name)
            } else {
                None
            };
            let base_text = if d.msg.trim().is_empty() && d.dm_type == 1 {
                "[表情]".to_string()
            } else {
                d.msg
            };
            let text = if !d.reply_uname.trim().is_empty()
                && !base_text.trim_start().starts_with('@')
            {
                format!("@{} {}", d.reply_uname.trim(), base_text)
            } else {
                base_text
            };
            Some(LiveEvent::Danmaku {
                user: d.uname,
                text,
                guard_level: d.guard_level,
                medal_name,
                medal_level: d.fans_medal_level,
            })
        }
        BiliOpenMessage::SendGift(g) => {
            let count = g.gift_num.max(1);
            let price = if g.paid && g.price > 0 {
                let total_rmb = (g.price as f32 * count as f32) / 1000.0;
                if total_rmb >= 0.01 {
                    Some(total_rmb)
                } else {
                    None
                }
            } else {
                None
            };
            Some(LiveEvent::Gift {
                user: g.uname,
                gift_name: g.gift_name,
                count,
                price,
            })
        }
        BiliOpenMessage::SuperChat(sc) => {
            let medal_name =
                if sc.fans_medal_wearing_status && !sc.fans_medal_name.trim().is_empty() {
                    Some(sc.fans_medal_name)
                } else {
                    None
                };
            Some(LiveEvent::SuperChat {
                user: sc.uname,
                text: sc.message,
                price: sc.rmb.max(1.0),
                guard_level: sc.guard_level,
                medal_name,
                medal_level: sc.fans_medal_level,
                message_id: (sc.message_id != 0).then_some(sc.message_id),
            })
        }
        BiliOpenMessage::SuperChatDel(del) => Some(LiveEvent::SuperChatDel {
            message_ids: del.message_ids,
        }),
        BiliOpenMessage::Guard(g) => Some(LiveEvent::Guard {
            user: g.user_info.uname,
            level: if g.guard_level == 0 { 3 } else { g.guard_level },
            count: g.guard_num.max(1),
            unit: (!g.guard_unit.trim().is_empty()).then_some(g.guard_unit),
        }),
        BiliOpenMessage::Like(l) => Some(LiveEvent::Like {
            user: l.uname,
            count: l.like_count.max(1),
        }),
        BiliOpenMessage::RoomEnter(e) => Some(LiveEvent::Enter {
            user: e.uname,
            guard_level: 0,
        }),
        BiliOpenMessage::LiveStart(s) => Some(LiveEvent::LiveStart {
            room_id: s.room_id,
            title: s.title,
            area_name: s.area_name,
        }),
        BiliOpenMessage::LiveEnd(s) => Some(LiveEvent::LiveEnd {
            room_id: s.room_id,
            title: s.title,
            area_name: s.area_name,
        }),
        BiliOpenMessage::InteractionEnd(e) => Some(LiveEvent::InteractionEnd {
            game_id: e.game_id,
        }),
        BiliOpenMessage::Unknown { .. } => None,
    }
}

/// Parses a raw `OP_SEND_SMS_REPLY` JSON payload and ingests it directly into PLM.
/// Returns `Ok(true)` if the message was recognized and ingested (and sets `interaction_ended = true`
/// when `LIVE_OPEN_PLATFORM_INTERACTION_END` is received).
pub fn ingest_open_platform_json(raw: &str, interaction_ended: &mut bool) -> Result<bool> {
    let msg = parse_open_platform_json(raw)?;
    if matches!(msg, BiliOpenMessage::InteractionEnd(_)) {
        *interaction_ended = true;
    }
    if let Some(ev) = to_plm_live_event(msg) {
        let _ = crate::meta_window::ingest_live_event(ev);
        Ok(true)
    } else {
        Ok(false)
    }
}

// ==================== MINIMAL ASYNC RFC 6455 WEBSOCKET OVER RUSTLS ====================

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

struct WsConn {
    stream: Box<dyn AsyncStream>,
    read_buf: Vec<u8>,
}

impl WsConn {
    async fn connect(ws_url: &str) -> Result<Self> {
        let parsed = url::Url::parse(ws_url).with_context(|| format!("invalid ws url: {ws_url}"))?;
        let is_tls = match parsed.scheme() {
            "wss" => true,
            "ws" => false,
            other => bail!("unsupported websocket scheme: {other}"),
        };
        let host = parsed
            .host_str()
            .ok_or_else(|| anyhow!("missing host in ws url"))?
            .to_string();
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| anyhow!("missing port in ws url"))?;
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => {
                if parsed.path().is_empty() {
                    "/".to_string()
                } else {
                    parsed.path().to_string()
                }
            }
        };

        let tcp = TcpStream::connect((host.as_str(), port))
            .await
            .with_context(|| format!("TCP connect to {host}:{port} failed"))?;
        let _ = tcp.set_nodelay(true);

        let mut stream: Box<dyn AsyncStream> = if is_tls {
            ensure_rustls_provider();
            let mut root_store = rustls::RootCertStore::empty();
            root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let tls_cfg = rustls::ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth();
            let connector = tokio_rustls::TlsConnector::from(Arc::new(tls_cfg));
            let server_name = rustls_pki_types::ServerName::try_from(host.clone())
                .map_err(|_| anyhow!("invalid TLS server name: {host}"))?;
            let tls = connector
                .connect(server_name, tcp)
                .await
                .with_context(|| format!("TLS handshake to {host}:{port} failed"))?;
            Box::new(tls)
        } else {
            Box::new(tcp)
        };

        // RFC 6455 HTTP/1.1 Upgrade handshake
        let key_bytes: [u8; 16] = rand::random();
        let ws_key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
        let host_hdr = if (is_tls && port == 443) || (!is_tls && port == 80) {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let req = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
Host: {host_hdr}\r\n\
Upgrade: websocket\r\n\
Connection: Upgrade\r\n\
Sec-WebSocket-Key: {ws_key}\r\n\
Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await?;

        let mut read_buf = Vec::with_capacity(4096);
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            if let Some(pos) = read_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if read_buf.len() > 16384 {
                bail!("WebSocket handshake response too large");
            }
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                bail!("EOF during WebSocket handshake");
            }
            read_buf.extend_from_slice(&tmp[..n]);
        };

        let resp_hdr = String::from_utf8_lossy(&read_buf[..header_end]).to_string();
        let first_line = resp_hdr.lines().next().unwrap_or_default();
        if !first_line.contains("101") {
            bail!("WebSocket upgrade rejected: {first_line}");
        }

        // Verify Sec-WebSocket-Accept
        let mut sha = Sha1::new();
        sha.update(ws_key.as_bytes());
        sha.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let expected_accept = base64::engine::general_purpose::STANDARD.encode(sha.finalize());
        let accept_ok = resp_hdr.lines().any(|line| {
            line.split_once(':')
                .map(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("sec-websocket-accept")
                        && v.trim() == expected_accept
                })
                .unwrap_or(false)
        });
        if !accept_ok {
            bail!("WebSocket Sec-WebSocket-Accept mismatch");
        }

        let leftover = read_buf.split_off(header_end);
        Ok(Self {
            stream,
            read_buf: leftover,
        })
    }

    async fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | (opcode & 0x0F)); // FIN=1
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8)); // MASK=1
        } else if len <= u16::MAX as usize {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        let mask: [u8; 4] = rand::random();
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame).await?;
        self.stream.flush().await?;
        Ok(())
    }

    async fn send_binary(&mut self, payload: &[u8]) -> Result<()> {
        self.write_frame(0x2, payload).await
    }

    async fn send_pong(&mut self, payload: &[u8]) -> Result<()> {
        self.write_frame(0xA, payload).await
    }

    async fn send_close(&mut self) {
        let _ = self.write_frame(0x8, &[]).await;
    }

    async fn read_exact_buffered(&mut self, dst: &mut [u8]) -> Result<()> {
        let mut filled = 0usize;
        if !self.read_buf.is_empty() {
            let take = dst.len().min(self.read_buf.len());
            dst[..take].copy_from_slice(&self.read_buf[..take]);
            self.read_buf.drain(..take);
            filled += take;
        }
        if filled < dst.len() {
            self.stream.read_exact(&mut dst[filled..]).await?;
        }
        Ok(())
    }

    /// Reads the next complete data frame (Binary or Text), automatically replying to Ping frames.
    /// Returns `Ok(None)` on Close frame.
    async fn read_message(&mut self) -> Result<Option<Vec<u8>>> {
        let mut assembled = Vec::new();
        loop {
            let mut hdr = [0u8; 2];
            self.read_exact_buffered(&mut hdr).await?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0F;
            let masked = (hdr[1] & 0x80) != 0;
            let mut len = (hdr[1] & 0x7F) as u64;
            if len == 126 {
                let mut ext = [0u8; 2];
                self.read_exact_buffered(&mut ext).await?;
                len = u16::from_be_bytes(ext) as u64;
            } else if len == 127 {
                let mut ext = [0u8; 8];
                self.read_exact_buffered(&mut ext).await?;
                len = u64::from_be_bytes(ext);
            }
            if len > 16 * 1024 * 1024 {
                bail!("WebSocket frame too large: {len}");
            }
            let mask_key = if masked {
                let mut mk = [0u8; 4];
                self.read_exact_buffered(&mut mk).await?;
                Some(mk)
            } else {
                None
            };
            let mut payload = vec![0u8; len as usize];
            if !payload.is_empty() {
                self.read_exact_buffered(&mut payload).await?;
                if let Some(mk) = mask_key {
                    for (i, b) in payload.iter_mut().enumerate() {
                        *b ^= mk[i & 3];
                    }
                }
            }

            match opcode {
                0x8 => {
                    // Close
                    let _ = self.write_frame(0x8, &[]).await;
                    return Ok(None);
                }
                0x9 => {
                    // Ping -> Pong
                    let _ = self.send_pong(&payload).await;
                    continue;
                }
                0xA => {
                    // Pong -> ignore
                    continue;
                }
                0x0 | 0x1 | 0x2 => {
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return Ok(Some(assembled));
                    }
                }
                _ => {}
            }
        }
    }
}

// ==================== CONTROLLER & GLOBAL STATE ====================

struct BiliManager {
    config: BiliOpenConfig,
    status: BiliOpenStatusSnapshot,
    stop_tx: Option<watch::Sender<bool>>,
    active_session: Option<(BiliOpenConfig, String)>,
}

static MANAGER: OnceCell<Mutex<BiliManager>> = OnceCell::new();
static MSG_COUNTER: AtomicU64 = AtomicU64::new(0);
static REMOTE_STATUS: OnceCell<Mutex<Option<BiliOpenStatusSnapshot>>> = OnceCell::new();

fn manager() -> &'static Mutex<BiliManager> {
    MANAGER.get_or_init(|| {
        let cfg = load_config_from_disk_and_env();
        let status = BiliOpenStatusSnapshot {
            state: BiliConnState::Disconnected,
            app_id: cfg.app_id,
            has_code: !cfg.code.trim().is_empty(),
            code_masked: mask_code(&cfg.code),
            access_key_id: cfg.access_key_id.clone(),
            has_secret: !cfg.access_key_secret.trim().is_empty(),
            relay_url: cfg.relay_url.clone(),
            ..Default::default()
        };
        Mutex::new(BiliManager {
            config: cfg,
            status,
            stop_tx: None,
            active_session: None,
        })
    })
}

fn remote_status_cell() -> &'static Mutex<Option<BiliOpenStatusSnapshot>> {
    REMOTE_STATUS.get_or_init(|| Mutex::new(None))
}

pub fn get_config() -> BiliOpenConfig {
    manager()
        .lock()
        .map(|g| g.config.clone())
        .unwrap_or_default()
}

pub fn status_snapshot() -> BiliOpenStatusSnapshot {
    if crate::mirror::is_remote_studio_subscriber() {
        if let Ok(g) = remote_status_cell().lock() {
            if let Some(ref snap) = *g {
                return snap.clone();
            }
        }
    }
    if let Ok(mut g) = manager().lock() {
        g.status.msg_count = MSG_COUNTER.load(Ordering::Relaxed);
        g.status.clone()
    } else {
        BiliOpenStatusSnapshot::default()
    }
}

pub fn apply_remote_status(snap: BiliOpenStatusSnapshot) {
    if let Ok(mut g) = remote_status_cell().lock() {
        *g = Some(snap);
    }
}

pub fn update_credentials(
    app_id: Option<i64>,
    code: Option<String>,
    access_key_id: Option<String>,
    access_key_secret: Option<String>,
    relay_url: Option<String>,
) {
    if let Ok(mut g) = manager().lock() {
        if let Some(id) = app_id {
            g.config.app_id = id.max(0);
        }
        if let Some(c) = code {
            g.config.code = c.trim().to_string();
        }
        if let Some(kid) = access_key_id {
            g.config.access_key_id = kid.trim().to_string();
        }
        if let Some(ksec) = access_key_secret {
            g.config.access_key_secret = ksec.trim().to_string();
        }
        if let Some(rurl) = relay_url {
            g.config.relay_url = rurl.trim().trim_end_matches('/').to_string();
        }
        g.status.app_id = g.config.app_id;
        g.status.has_code = !g.config.code.trim().is_empty();
        g.status.code_masked = mask_code(&g.config.code);
        g.status.access_key_id = g.config.access_key_id.clone();
        g.status.has_secret = !g.config.access_key_secret.trim().is_empty();
        g.status.relay_url = g.config.relay_url.clone();
        save_config_to_disk(&g.config);
    }
}

/// Starts a Bilibili Live Open Platform interactive session in a background thread.
pub fn start_connection() {
    let (cfg, stop_rx) = {
        let Ok(mut g) = manager().lock() else {
            return;
        };
        if let Some(prev_tx) = g.stop_tx.take() {
            let _ = prev_tx.send(true);
        }
        if g.config.relay_url.trim().is_empty() {
            if g.config.app_id <= 0 {
                g.status.state = BiliConnState::Error;
                g.status.last_error = Some("直连模式请先填写项目 App ID".to_string());
                crate::mirror::push_director_toast("B站互动玩法: 请先在高级设置填写 App ID", crate::mirror::ToastKind::Warn);
                return;
            }
            if g.config.access_key_id.trim().is_empty() || g.config.access_key_secret.trim().is_empty() {
                g.status.state = BiliConnState::Error;
                g.status.last_error = Some("直连模式请在高级设置填写 AccessKey ID 与 Secret".to_string());
                crate::mirror::push_director_toast("B站互动玩法: 直连模式缺少 AccessKey 凭据", crate::mirror::ToastKind::Warn);
                return;
            }
        }
        if g.config.code.trim().is_empty() {
            g.status.state = BiliConnState::Error;
            g.status.last_error = Some("请先填写主播身份码".to_string());
            crate::mirror::push_director_toast("B站互动玩法: 请先填写主播身份码", crate::mirror::ToastKind::Warn);
            return;
        }
        let (tx, rx) = watch::channel(false);
        g.stop_tx = Some(tx);
        g.status.state = BiliConnState::Connecting;
        g.status.last_error = None;
        g.status.game_id.clear();
        (g.config.clone(), rx)
    };

    let _ = std::thread::Builder::new()
        .name("philive-bili-open".to_string())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(run_session_loop(cfg, stop_rx));
        });
}

/// Signals the active Bilibili Open Platform session to disconnect and call `/v2/app/end`.
pub fn stop_connection() {
    if let Ok(mut g) = manager().lock() {
        if let Some(tx) = g.stop_tx.take() {
            let _ = tx.send(true);
        }
        if g.status.state == BiliConnState::Connecting || g.status.state == BiliConnState::Connected {
            g.status.state = BiliConnState::Disconnected;
        }
        g.status.game_id.clear();
    }
}

/// Best-effort synchronous `/v2/app/end` on process exit.
pub fn shutdown_blocking() {
    let session = {
        let Ok(mut g) = manager().lock() else {
            return;
        };
        if let Some(tx) = g.stop_tx.take() {
            let _ = tx.send(true);
        }
        g.status.state = BiliConnState::Disconnected;
        g.active_session.take()
    };
    if let Some((cfg, game_id)) = session {
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            let _ = rt.block_on(async move {
                if let Ok(http) = build_http_client() {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        api_end(&http, &cfg, &game_id),
                    )
                    .await;
                }
            });
        }
    }
}

async fn run_session_loop(cfg: BiliOpenConfig, mut stop_rx: watch::Receiver<bool>) {
    let http = match build_http_client() {
        Ok(c) => c,
        Err(e) => {
            set_error_state(format!("初始化 HTTP 客户端失败: {e}"));
            return;
        }
    };

    let start_data = match api_start(&http, &cfg).await {
        Ok(d) => d,
        Err(e) => {
            let msg = e.to_string();
            warn!("Bilibili Open Platform /v2/app/start failed: {msg}");
            set_error_state(msg.clone());
            crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Warn);
            return;
        }
    };

    let game_id = start_data.game_info.game_id.clone();
    let room_id = start_data.anchor_info.room_id;
    let anchor_uname = start_data.anchor_info.uname.clone();
    let auth_body = start_data.websocket_info.auth_body.clone();
    let wss_links = start_data.websocket_info.wss_link.clone();

    if wss_links.is_empty() {
        let _ = api_end(&http, &cfg, &game_id).await;
        set_error_state("B站未返回有效的 wss_link".to_string());
        return;
    }

    {
        if let Ok(mut g) = manager().lock() {
            g.status.room_id = room_id;
            g.status.anchor_uname = anchor_uname.clone();
            g.status.game_id = game_id.clone();
            g.active_session = Some((cfg.clone(), game_id.clone()));
        }
    }

    info!(
        "Bilibili Open Platform session started: game_id={game_id}, room_id={room_id}, anchor={anchor_uname}"
    );

    // Spawn 20s HTTP /v2/app/heartbeat keep-alive task
    let hb_http = http.clone();
    let hb_cfg = cfg.clone();
    let hb_game_id = game_id.clone();
    let (hb_dead_tx, mut hb_dead_rx) = watch::channel(false);
    let mut hb_stop_rx = stop_rx.clone();
    let hb_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(HEARTBEAT_HTTP_INTERVAL_SECS));
        ticker.tick().await; // skip immediate first tick
        let mut consecutive_fail = 0u32;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match api_heartbeat(&hb_http, &hb_cfg, &hb_game_id).await {
                        Ok(()) => {
                            consecutive_fail = 0;
                        }
                        Err(e) => {
                            consecutive_fail += 1;
                            warn!("Bilibili /v2/app/heartbeat failed ({consecutive_fail}): {e}");
                            if consecutive_fail >= 3 {
                                let _ = hb_dead_tx.send(true);
                                break;
                            }
                        }
                    }
                }
                _ = hb_stop_rx.changed() => {
                    if *hb_stop_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // WebSocket connection + auto-reconnect loop while `game_id` is alive
    let mut link_idx = 0usize;
    let mut interaction_ended = false;
    loop {
        if *stop_rx.borrow() || *hb_dead_rx.borrow() || interaction_ended {
            break;
        }
        let ws_url = &wss_links[link_idx % wss_links.len()];
        link_idx = link_idx.wrapping_add(1);

        match run_ws_once(ws_url, &auth_body, &mut stop_rx, &mut hb_dead_rx, &mut interaction_ended).await {
            Ok(()) => {
                if *stop_rx.borrow() || *hb_dead_rx.borrow() || interaction_ended {
                    break;
                }
                warn!("Bilibili Open Platform WS closed unexpectedly, reconnecting in 3s...");
            }
            Err(e) => {
                warn!("Bilibili Open Platform WS error: {e}, reconnecting in 3s...");
                if let Ok(mut g) = manager().lock() {
                    g.status.last_error = Some(e.to_string());
                }
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
            _ = stop_rx.changed() => { break; }
            _ = hb_dead_rx.changed() => { break; }
        }
    }

    hb_handle.abort();

    // Always call POST /v2/app/end on exit
    if !interaction_ended {
        if let Err(e) = api_end(&http, &cfg, &game_id).await {
            warn!("Bilibili /v2/app/end failed: {e}");
        } else {
            info!("Bilibili Open Platform session ended cleanly: game_id={game_id}");
        }
    }

    if let Ok(mut g) = manager().lock() {
        g.active_session = None;
        g.status.game_id.clear();
        if *hb_dead_rx.borrow() {
            g.status.state = BiliConnState::Error;
            g.status.last_error = Some("项目心跳连续失败，场次已断开".to_string());
            crate::mirror::push_director_toast("B站互动玩法心跳超时已断开", crate::mirror::ToastKind::Warn);
        } else {
            g.status.state = BiliConnState::Disconnected;
            if interaction_ended {
                crate::mirror::push_director_toast("B站互动场次已结束", crate::mirror::ToastKind::Info);
            }
        }
    }
}

async fn run_ws_once(
    ws_url: &str,
    auth_body: &str,
    stop_rx: &mut watch::Receiver<bool>,
    hb_dead_rx: &mut watch::Receiver<bool>,
    interaction_ended: &mut bool,
) -> Result<()> {
    let mut ws = WsConn::connect(ws_url).await?;

    // Send OP_AUTH (7) with auth_body
    let auth_pkt = encode_bili_packet(OP_AUTH, PROTO_PLAIN_JSON, 0, auth_body.as_bytes());
    ws.send_binary(&auth_pkt).await?;

    let mut ws_hb = tokio::time::interval(Duration::from_secs(HEARTBEAT_WS_INTERVAL_SECS));
    ws_hb.tick().await;
    let mut seq = 1u32;

    loop {
        tokio::select! {
            _ = stop_rx.changed() => {
                if *stop_rx.borrow() {
                    ws.send_close().await;
                    return Ok(());
                }
            }
            _ = hb_dead_rx.changed() => {
                if *hb_dead_rx.borrow() {
                    ws.send_close().await;
                    return Ok(());
                }
            }
            _ = ws_hb.tick() => {
                let hb_pkt = encode_bili_packet(OP_HEARTBEAT, PROTO_PLAIN_JSON, seq, b"[object Object]");
                seq = seq.wrapping_add(1);
                ws.send_binary(&hb_pkt).await?;
            }
            msg = ws.read_message() => {
                let Some(frame) = msg? else {
                    return Ok(());
                };
                let packets = decode_bili_packets(&frame)?;
                for pkt in packets {
                    match pkt.op {
                        OP_AUTH_REPLY => {
                            let ok = serde_json::from_slice::<serde_json::Value>(&pkt.body)
                                .ok()
                                .and_then(|v| v.get("code").and_then(|c| c.as_i64()))
                                .unwrap_or(0) == 0;
                            if !ok {
                                bail!("B站长连鉴权失败: {}", String::from_utf8_lossy(&pkt.body));
                            }
                            if let Ok(mut g) = manager().lock() {
                                g.status.state = BiliConnState::Connected;
                                g.status.last_error = None;
                                let msg = if !g.status.anchor_uname.is_empty() {
                                    format!("已连接 B站直播间 #{} ({})", g.status.room_id, g.status.anchor_uname)
                                } else {
                                    format!("已连接 B站直播间 #{}", g.status.room_id)
                                };
                                crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Ok);
                            }
                        }
                        OP_HEARTBEAT_REPLY => {}
                        OP_SEND_SMS_REPLY => {
                            if let Ok(text) = std::str::from_utf8(&pkt.body) {
                                match ingest_open_platform_json(text, interaction_ended) {
                                    Ok(true) => {
                                        MSG_COUNTER.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Ok(false) => {}
                                    Err(e) => {
                                        warn!("Failed to parse Bilibili Open Platform cmd: {e}");
                                    }
                                }
                                if *interaction_ended {
                                    ws.send_close().await;
                                    return Ok(());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn set_error_state(err: String) {
    if let Ok(mut g) = manager().lock() {
        g.status.state = BiliConnState::Error;
        g.status.last_error = Some(err);
    }
}

// ==================== UNIT TESTS ====================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_md5_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
    }

    #[test]
    fn test_bili_hmac_sha256_signature() {
        let body = r#"{"code":"TESTCODE","app_id":123456}"#;
        let hdr = sign_request_headers(
            DEFAULT_ACCESS_KEY_ID,
            DEFAULT_ACCESS_KEY_SECRET,
            body,
            1700000000,
            "nonce-1234",
        );
        assert_eq!(hdr.access_key_id, DEFAULT_ACCESS_KEY_ID);
        assert_eq!(hdr.content_md5, md5_hex(body.as_bytes()));
        assert_eq!(hdr.signature_method, "HMAC-SHA256");
        assert_eq!(hdr.signature_version, "1.0");
        assert_eq!(hdr.timestamp, "1700000000");
        assert_eq!(hdr.authorization.len(), 64);
        assert!(hdr.authorization.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_binary_packet_framing_and_zlib_unpack() {
        let p1 = encode_bili_packet(
            OP_SEND_SMS_REPLY,
            PROTO_PLAIN_JSON,
            1,
            br#"{"cmd":"LIVE_OPEN_PLATFORM_DM","data":{"uname":"Alice","msg":"hi"}}"#,
        );
        let p2 = encode_bili_packet(
            OP_SEND_SMS_REPLY,
            PROTO_PLAIN_JSON,
            2,
            br#"{"cmd":"LIVE_OPEN_PLATFORM_LIKE","data":{"uname":"Bob","like_count":5}}"#,
        );
        let mut combined = Vec::new();
        combined.extend_from_slice(&p1);
        combined.extend_from_slice(&p2);

        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&combined, 6);
        let outer = encode_bili_packet(OP_SEND_SMS_REPLY, PROTO_ZLIB, 0, &compressed);

        let decoded = decode_bili_packets(&outer).expect("decode zlib packet");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].op, OP_SEND_SMS_REPLY);
        assert_eq!(decoded[1].op, OP_SEND_SMS_REPLY);
        assert!(std::str::from_utf8(&decoded[0].body).unwrap().contains("Alice"));
        assert!(std::str::from_utf8(&decoded[1].body).unwrap().contains("Bob"));
    }

    #[test]
    fn test_all_10_open_platform_cmds() {
        let _guard = crate::meta_window::PLM_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::meta_window::clear_plm();
        let samples = [
            r#"{"cmd":"LIVE_OPEN_PLATFORM_DM","data":{"room_id":1001,"open_id":"op1","uname":"观众A","msg":"@PL99881+Rrhar'il","guard_level":3,"fans_medal_name":"音游","fans_medal_level":12,"fans_medal_wearing_status":true,"dm_type":0}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_SEND_GIFT","data":{"room_id":1001,"uname":"观众B","gift_name":"小花花","gift_num":2,"price":1000,"paid":true}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_SUPER_CHAT","data":{"room_id":1001,"uname":"观众C","message_id":778899,"message":"点一首 Spasmodic","rmb":30,"guard_level":2,"fans_medal_name":"音游","fans_medal_level":20,"fans_medal_wearing_status":true}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_SUPER_CHAT_DEL","data":{"room_id":1001,"message_ids":[778899]}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_GUARD","data":{"room_id":1001,"user_info":{"uname":"大佬D"},"guard_level":1,"guard_num":2,"guard_unit":"月","price":19998000}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_LIKE","data":{"room_id":1001,"uname":"观众E","like_count":10,"like_text":"点赞了直播间"}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_LIVE_ROOM_ENTER","data":{"room_id":1001,"uname":"观众F","open_id":"opF"}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_LIVE_START","data":{"room_id":1001,"title":"音游晚间场","area_name":"音游"}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_LIVE_END","data":{"room_id":1001,"title":"音游晚间场","area_name":"音游"}}"#,
            r#"{"cmd":"LIVE_OPEN_PLATFORM_INTERACTION_END","data":{"game_id":"g-12345","timestamp":1700000999}}"#,
        ];

        let mut ended = false;
        for s in samples {
            let ok = ingest_open_platform_json(s, &mut ended).expect("parse cmd");
            assert!(ok, "expected recognized cmd for: {s}");
        }
        assert!(ended);

        // Verify @PL auto-enqueue happened from LIVE_OPEN_PLATFORM_DM
        let q = crate::meta_window::list_queue_items();
        assert!(q.iter().any(|(tag, title)| tag == "#99881" && title == "Rrhar'il"));

        // Verify SUPER_CHAT_DEL removed message_id 778899 from PLM danmaku feed
        let snap = crate::meta_window::export_feed_snapshot();
        assert!(!snap.danmaku.iter().any(|d| d.sc_message_id == Some(778899)));
    }

    #[test]
    fn test_relay_pow_18bit() {
        use sha2::Digest;
        let ts = 1700000123u64;
        let code = "TESTCODE999";
        let nonce = solve_relay_pow(code, ts, 16);
        let mut h = Sha256::new();
        h.update(format!("philive:{code}:{ts}:{nonce}").as_bytes());
        assert!(count_leading_zero_bits(&h.finalize()) >= 16);
    }

    #[test]
    fn test_default_config_never_ships_hardcoded_secrets() {
        assert!(
            DEFAULT_ACCESS_KEY_ID.is_empty() && DEFAULT_ACCESS_KEY_SECRET.is_empty(),
            "client binary must never ship hardcoded Bilibili Open Platform secrets"
        );
        let cfg = BiliOpenConfig::default();
        assert!(cfg.access_key_id.is_empty());
        assert!(cfg.access_key_secret.is_empty());
        assert_eq!(cfg.relay_url, DEFAULT_RELAY_URL);
        assert!(cfg.relay_url.starts_with("https://"));
    }

    #[test]
    fn test_zlib_bomb_and_malformed_packets_rejected() {
        // 1. Oversized zlib payload (> 4 MiB decompressed) must be rejected
        let huge = vec![b'A'; 5 * 1024 * 1024];
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&huge, 1);
        let bomb_pkt = encode_bili_packet(OP_SEND_SMS_REPLY, PROTO_ZLIB, 1, &compressed);
        assert!(
            decode_bili_packets(&bomb_pkt).is_err(),
            "zlib decompression bomb must be rejected by size limit"
        );

        // 2. Malformed packet with header_len < 16
        let mut bad_hdr = vec![0u8; 20];
        bad_hdr[0..4].copy_from_slice(&20u32.to_be_bytes());
        bad_hdr[4..6].copy_from_slice(&8u16.to_be_bytes());
        assert!(decode_bili_packets(&bad_hdr).is_err());

        // 3. Malformed packet with packet_len exceeding buffer
        let mut bad_len = vec![0u8; 20];
        bad_len[0..4].copy_from_slice(&999u32.to_be_bytes());
        bad_len[4..6].copy_from_slice(&16u16.to_be_bytes());
        assert!(decode_bili_packets(&bad_len).is_err());
    }

    #[test]
    fn test_zlib_nesting_depth_limit() {
        let inner = encode_bili_packet(OP_SEND_SMS_REPLY, PROTO_PLAIN_JSON, 1, br#"{"cmd":"NOOP"}"#);
        let mut cur = inner;
        for _ in 0..6 {
            let z = miniz_oxide::deflate::compress_to_vec_zlib(&cur, 6);
            cur = encode_bili_packet(OP_SEND_SMS_REPLY, PROTO_ZLIB, 1, &z);
        }
        assert!(
            decode_bili_packets(&cur).is_err(),
            "excessive recursive zlib packet nesting must fail"
        );
    }

    #[test]
    fn test_mask_code_hides_sensitive_middle() {
        assert_eq!(mask_code(""), "");
        assert_eq!(mask_code("ABCD"), "****");
        let masked = mask_code("G8EA1234567C1");
        assert!(masked.starts_with("G8EA") && masked.ends_with("C1"));
        assert!(!masked.contains("1234567"));
    }
}
