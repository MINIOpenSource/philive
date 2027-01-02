//! Server Authentication Infrastructure (`PLS` <-> `PLC` / `PLR` / `PLD` / `WebLive`).
//!
//! Default mode is `AuthMode::Open` for zero-config LAN use.
//! Configuring a shared secret (`PHILIVE_AUTH_SECRET` / `--auth-secret`), static token
//! (`PHILIVE_AUTH_TOKEN` / `--auth-token`), or `<app_dir>/auth.json` activates verification
//! across Mirror TCP (`:29483`), StudioBus TCP (`:29485`), and WebLive HTTP API (`:29488`).

use hmac::{Hmac, Mac};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthRole {
    Client,
    Renderer,
    Dashboard,
    WebLive,
    LiveEventApi,
}

impl AuthRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Renderer => "renderer",
            Self::Dashboard => "dashboard",
            Self::WebLive => "weblive",
            Self::LiveEventApi => "live_event",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// Zero-config LAN mode: all connections allowed without credentials.
    Open,
    /// Constant-time pre-shared token (global `*` or per-role token).
    SharedToken,
    /// HMAC-SHA256 signed proof with timestamp replay window.
    HmacSha256,
}

impl Default for AuthMode {
    fn default() -> Self {
        Self::Open
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default)]
    pub mode: AuthMode,
    #[serde(default)]
    pub shared_secret: Option<String>,
    #[serde(default)]
    pub tokens: HashMap<String, String>,
    #[serde(default = "default_max_clock_skew_secs")]
    pub max_clock_skew_secs: u64,
    #[serde(default)]
    pub protect_weblive: bool,
}

fn default_max_clock_skew_secs() -> u64 {
    300
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            mode: AuthMode::Open,
            shared_secret: None,
            tokens: HashMap::new(),
            max_clock_skew_secs: default_max_clock_skew_secs(),
            protect_weblive: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthProof {
    pub scheme: String,
    pub role: AuthRole,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub timestamp: u64,
    #[serde(default)]
    pub nonce: String,
    pub credential: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    MissingCredentials,
    RoleMismatch,
    SubjectMismatch,
    ExpiredTimestamp,
    ReplayedNonce,
    InvalidCredentials,
    MisconfiguredServer,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingCredentials => write!(f, "缺少鉴权凭据"),
            Self::RoleMismatch => write!(f, "鉴权角色不匹配"),
            Self::SubjectMismatch => write!(f, "鉴权主体标识不匹配"),
            Self::ExpiredTimestamp => write!(f, "鉴权时间戳已过期"),
            Self::ReplayedNonce => write!(f, "鉴权重放请求被拒绝"),
            Self::InvalidCredentials => write!(f, "鉴权凭据无效"),
            Self::MisconfiguredServer => write!(f, "服务端鉴权配置缺失密钥"),
        }
    }
}

impl std::error::Error for AuthError {}

static SERVER_AUTH: OnceCell<RwLock<AuthConfig>> = OnceCell::new();
static CLIENT_AUTH: OnceCell<RwLock<ClientAuthCredentials>> = OnceCell::new();
static NONCE_CACHE: OnceCell<Mutex<HashMap<String, u64>>> = OnceCell::new();
const MAX_NONCE_CACHE_ENTRIES: usize = 8192;

fn check_and_record_nonce(key: String, now_secs: u64, ttl_secs: u64) -> Result<(), AuthError> {
    let cache = NONCE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = cache.lock() else {
        return Ok(());
    };
    let expiry_window = ttl_secs.max(1);
    if guard.len() >= MAX_NONCE_CACHE_ENTRIES / 2 {
        guard.retain(|_, &mut seen_at| now_secs.saturating_sub(seen_at) <= expiry_window);
    }
    if let Some(&seen_at) = guard.get(&key) {
        if now_secs.saturating_sub(seen_at) <= expiry_window {
            return Err(AuthError::ReplayedNonce);
        }
    }
    if guard.len() >= MAX_NONCE_CACHE_ENTRIES {
        guard.clear();
    }
    guard.insert(key, now_secs);
    Ok(())
}

#[derive(Clone, Debug, Default)]
struct ClientAuthCredentials {
    secret: Option<String>,
    token: Option<String>,
}

fn server_auth_lock() -> &'static RwLock<AuthConfig> {
    SERVER_AUTH.get_or_init(|| RwLock::new(load_env_default_config()))
}

fn env_auth_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn client_auth_lock() -> &'static RwLock<ClientAuthCredentials> {
    CLIENT_AUTH.get_or_init(|| {
        let secret = env_auth_var("PHILIVE_AUTH_SECRET");
        let token = env_auth_var("PHILIVE_AUTH_TOKEN");
        RwLock::new(ClientAuthCredentials { secret, token })
    })
}

fn load_env_default_config() -> AuthConfig {
    let mut cfg = AuthConfig::default();
    if let Some(s) = env_auth_var("PHILIVE_AUTH_SECRET") {
        cfg.mode = AuthMode::HmacSha256;
        cfg.shared_secret = Some(s);
    }
    if let Some(t) = env_auth_var("PHILIVE_AUTH_TOKEN") {
        if cfg.mode == AuthMode::Open {
            cfg.mode = AuthMode::SharedToken;
        }
        cfg.tokens.insert("*".to_string(), t);
    }
    if let Some(req) = env_auth_var("PHILIVE_AUTH_REQUIRED") {
        if matches!(req.as_str(), "1" | "true" | "TRUE" | "yes") && cfg.mode == AuthMode::Open {
            cfg.mode = AuthMode::SharedToken;
        }
    }
    cfg
}

/// Initializes server auth from `<app_dir>/auth.json` (if present), overridden by env vars and CLI flags.
pub fn init_server_auth(
    app_dir: &Path,
    cli_secret: Option<String>,
    cli_token: Option<String>,
    cli_require_auth: bool,
) {
    let mut cfg = AuthConfig::default();
    let cfg_path = app_dir.join("auth.json");
    if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
        if let Ok(parsed) = serde_json::from_str::<AuthConfig>(&raw) {
            cfg = parsed;
        }
    }
    // Env overrides file
    let env_cfg = load_env_default_config();
    if env_cfg.shared_secret.is_some() {
        cfg.shared_secret = env_cfg.shared_secret;
        cfg.mode = AuthMode::HmacSha256;
    }
    for (k, v) in env_cfg.tokens {
        cfg.tokens.insert(k, v);
        if cfg.mode == AuthMode::Open {
            cfg.mode = AuthMode::SharedToken;
        }
    }
    // CLI overrides env
    if let Some(sec) = cli_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        cfg.shared_secret = Some(sec);
        cfg.mode = AuthMode::HmacSha256;
    }
    if let Some(tok) = cli_token.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        cfg.tokens.insert("*".to_string(), tok);
        if cfg.mode == AuthMode::Open {
            cfg.mode = AuthMode::SharedToken;
        }
    }
    if cli_require_auth && cfg.mode == AuthMode::Open {
        cfg.mode = AuthMode::SharedToken;
    }
    configure_runtime(cfg);
}

pub fn configure_runtime(cfg: AuthConfig) {
    if let Ok(mut g) = server_auth_lock().write() {
        *g = cfg;
    }
}

pub fn set_client_credentials(secret: Option<String>, token: Option<String>) {
    if let Ok(mut g) = client_auth_lock().write() {
        if let Some(s) = secret.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            g.secret = Some(s);
        }
        if let Some(t) = token.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            g.token = Some(t);
        }
    }
}

pub fn current_mode() -> AuthMode {
    server_auth_lock()
        .read()
        .map(|g| g.mode)
        .unwrap_or(AuthMode::Open)
}

pub fn is_auth_enabled() -> bool {
    current_mode() != AuthMode::Open
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn ct_eq_str(a: &str, b: &str) -> bool {
    let da = Sha256::digest(a.as_bytes());
    let db = Sha256::digest(b.as_bytes());
    bool::from(da.as_slice().ct_eq(db.as_slice()))
}

pub fn compute_hmac_hex(
    secret: &str,
    role: AuthRole,
    subject: &str,
    timestamp: u64,
    nonce: &str,
) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .expect("HMAC-SHA256 accepts keys of any length");
    let msg = format!("{}:{}:{}:{}", role.as_str(), subject, timestamp, nonce);
    mac.update(msg.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Builds an `AuthProof` from configured client credentials (`--auth-secret` / `--auth-token` / env).
/// Returns `None` when no client credentials are configured (zero-config Open mode).
pub fn build_proof(role: AuthRole, subject: &str) -> Option<AuthProof> {
    let creds = client_auth_lock().read().ok()?.clone();
    build_proof_with_credentials(role, subject, creds.secret.as_deref(), creds.token.as_deref())
}

pub fn build_proof_with_credentials(
    role: AuthRole,
    subject: &str,
    secret: Option<&str>,
    token: Option<&str>,
) -> Option<AuthProof> {
    let ts = unix_now_secs();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    if let Some(sec) = secret.filter(|s| !s.is_empty()) {
        let sig = compute_hmac_hex(sec, role, subject, ts, &nonce);
        return Some(AuthProof {
            scheme: "hmac-sha256".to_string(),
            role,
            subject: subject.to_string(),
            timestamp: ts,
            nonce,
            credential: sig,
        });
    }
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        return Some(AuthProof {
            scheme: "token".to_string(),
            role,
            subject: subject.to_string(),
            timestamp: ts,
            nonce,
            credential: tok.to_string(),
        });
    }
    None
}

pub fn verify_proof(expected_role: AuthRole, proof: Option<&AuthProof>) -> Result<(), AuthError> {
    verify_proof_for_subject(expected_role, None, proof)
}

pub fn verify_proof_for_subject(
    expected_role: AuthRole,
    expected_subject: Option<&str>,
    proof: Option<&AuthProof>,
) -> Result<(), AuthError> {
    let cfg = server_auth_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let now = unix_now_secs();
    verify_proof_against_config(&cfg, expected_role, proof, now)?;
    if cfg.mode != AuthMode::Open {
        if let Some(p) = proof {
            if let Some(exp_subj) = expected_subject.filter(|s| !s.is_empty()) {
                if !p.subject.is_empty() && p.subject != exp_subj {
                    return Err(AuthError::SubjectMismatch);
                }
            }
            if cfg.mode == AuthMode::HmacSha256 && p.scheme != "token" {
                let key = format!("{}:{}:{}:{}", p.role.as_str(), p.subject, p.timestamp, p.nonce);
                check_and_record_nonce(key, now, cfg.max_clock_skew_secs)?;
            }
        }
    }
    Ok(())
}

pub fn verify_proof_against_config(
    cfg: &AuthConfig,
    expected_role: AuthRole,
    proof: Option<&AuthProof>,
    now_secs: u64,
) -> Result<(), AuthError> {
    if cfg.mode == AuthMode::Open {
        return Ok(());
    }
    let Some(p) = proof else {
        return Err(AuthError::MissingCredentials);
    };
    if p.role != expected_role {
        return Err(AuthError::RoleMismatch);
    }

    match cfg.mode {
        AuthMode::Open => Ok(()),
        AuthMode::SharedToken => {
            let expected = cfg
                .tokens
                .get(expected_role.as_str())
                .or_else(|| cfg.tokens.get("*"))
                .or(cfg.shared_secret.as_ref())
                .ok_or(AuthError::MisconfiguredServer)?;
            if ct_eq_str(&p.credential, expected) {
                Ok(())
            } else {
                Err(AuthError::InvalidCredentials)
            }
        }
        AuthMode::HmacSha256 => {
            // Also allow explicit per-role static token fallback if present and scheme == "token"
            if p.scheme == "token" {
                if let Some(expected) = cfg
                    .tokens
                    .get(expected_role.as_str())
                    .or_else(|| cfg.tokens.get("*"))
                {
                    if ct_eq_str(&p.credential, expected) {
                        return Ok(());
                    }
                }
                return Err(AuthError::InvalidCredentials);
            }
            let secret = cfg
                .shared_secret
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or(AuthError::MisconfiguredServer)?;
            let skew = now_secs.abs_diff(p.timestamp);
            if skew > cfg.max_clock_skew_secs {
                return Err(AuthError::ExpiredTimestamp);
            }
            let expected_sig = compute_hmac_hex(secret, p.role, &p.subject, p.timestamp, &p.nonce);
            if ct_eq_str(&p.credential, &expected_sig) {
                Ok(())
            } else {
                Err(AuthError::InvalidCredentials)
            }
        }
    }
}

/// Verifies `Authorization: Bearer <token>` or `?token=<token>` on WebLive / LiveEvent HTTP endpoints.
pub fn verify_http_request(
    role: AuthRole,
    auth_header: Option<&str>,
    query: &str,
) -> Result<(), AuthError> {
    let cfg = server_auth_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    if cfg.mode == AuthMode::Open {
        return Ok(());
    }
    if role == AuthRole::WebLive && !cfg.protect_weblive {
        return Ok(());
    }

    let provided = auth_header
        .and_then(|h| h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer ")))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            query.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                if k == "token" && !v.is_empty() {
                    Some(v)
                } else {
                    None
                }
            })
        })
        .ok_or(AuthError::MissingCredentials)?;

    let expected = cfg
        .tokens
        .get(role.as_str())
        .or_else(|| cfg.tokens.get("*"))
        .or_else(|| {
            if cfg.mode == AuthMode::SharedToken {
                cfg.shared_secret.as_ref()
            } else {
                None
            }
        })
        .ok_or(AuthError::MisconfiguredServer)?;

    if ct_eq_str(provided, expected) {
        Ok(())
    } else {
        Err(AuthError::InvalidCredentials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_mode_allows_missing_proof() {
        let cfg = AuthConfig::default();
        assert!(verify_proof_against_config(&cfg, AuthRole::Client, None, 1000).is_ok());
    }

    #[test]
    fn shared_token_verifies_and_rejects() {
        let mut cfg = AuthConfig {
            mode: AuthMode::SharedToken,
            ..Default::default()
        };
        cfg.tokens.insert("*".to_string(), "top-secret-token".to_string());

        assert_eq!(
            verify_proof_against_config(&cfg, AuthRole::Renderer, None, 1000),
            Err(AuthError::MissingCredentials)
        );
        let ok_proof = build_proof_with_credentials(
            AuthRole::Renderer,
            "plr-1",
            None,
            Some("top-secret-token"),
        );
        assert!(verify_proof_against_config(&cfg, AuthRole::Renderer, ok_proof.as_ref(), 1000).is_ok());

        let bad_proof = build_proof_with_credentials(
            AuthRole::Renderer,
            "plr-1",
            None,
            Some("wrong-token"),
        );
        assert_eq!(
            verify_proof_against_config(&cfg, AuthRole::Renderer, bad_proof.as_ref(), 1000),
            Err(AuthError::InvalidCredentials)
        );
    }

    #[test]
    fn hmac_proof_verifies_and_rejects_expired_or_wrong_role() {
        let cfg = AuthConfig {
            mode: AuthMode::HmacSha256,
            shared_secret: Some("super-hmac-secret".to_string()),
            max_clock_skew_secs: 60,
            ..Default::default()
        };
        let mut proof = build_proof_with_credentials(
            AuthRole::Dashboard,
            "pld-1",
            Some("super-hmac-secret"),
            None,
        )
        .unwrap();
        let now = proof.timestamp;
        assert!(verify_proof_against_config(&cfg, AuthRole::Dashboard, Some(&proof), now).is_ok());
        assert_eq!(
            verify_proof_against_config(&cfg, AuthRole::Client, Some(&proof), now),
            Err(AuthError::RoleMismatch)
        );
        assert_eq!(
            verify_proof_against_config(&cfg, AuthRole::Dashboard, Some(&proof), now + 120),
            Err(AuthError::ExpiredTimestamp)
        );
        proof.credential.push('0');
        assert_eq!(
            verify_proof_against_config(&cfg, AuthRole::Dashboard, Some(&proof), now),
            Err(AuthError::InvalidCredentials)
        );
    }

    static TEST_AUTH_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn hmac_replay_and_subject_mismatch_rejected() {
        let _guard = TEST_AUTH_LOCK.lock().unwrap();
        let cfg = AuthConfig {
            mode: AuthMode::HmacSha256,
            shared_secret: Some("replay-test-secret".to_string()),
            max_clock_skew_secs: 60,
            ..Default::default()
        };
        configure_runtime(cfg);
        let proof = build_proof_with_credentials(
            AuthRole::Client,
            "tablet-A",
            Some("replay-test-secret"),
            None,
        )
        .unwrap();
        // Subject mismatch rejected before consuming nonce
        assert_eq!(
            verify_proof_for_subject(AuthRole::Client, Some("tablet-B"), Some(&proof)),
            Err(AuthError::SubjectMismatch)
        );
        // First valid presentation succeeds
        assert!(verify_proof_for_subject(AuthRole::Client, Some("tablet-A"), Some(&proof)).is_ok());
        // Replay of the exact same proof is rejected
        assert_eq!(
            verify_proof_for_subject(AuthRole::Client, Some("tablet-A"), Some(&proof)),
            Err(AuthError::ReplayedNonce)
        );
        // Reset global auth config back to Open so other tests stay unaffected
        configure_runtime(AuthConfig::default());
    }

    #[test]
    fn http_request_does_not_accept_hmac_master_secret_as_plaintext_token() {
        let _guard = TEST_AUTH_LOCK.lock().unwrap();
        let mut cfg = AuthConfig {
            mode: AuthMode::HmacSha256,
            shared_secret: Some("master-hmac-key".to_string()),
            protect_weblive: true,
            ..Default::default()
        };
        configure_runtime(cfg.clone());
        assert_eq!(
            verify_http_request(AuthRole::LiveEventApi, Some("Bearer master-hmac-key"), ""),
            Err(AuthError::MisconfiguredServer)
        );
        cfg.tokens
            .insert("live_event".to_string(), "dedicated-http-token".to_string());
        configure_runtime(cfg);
        assert!(
            verify_http_request(AuthRole::LiveEventApi, Some("Bearer dedicated-http-token"), "")
                .is_ok()
        );
        assert_eq!(
            verify_http_request(AuthRole::LiveEventApi, Some("Bearer master-hmac-key"), ""),
            Err(AuthError::InvalidCredentials)
        );
        configure_runtime(AuthConfig::default());
    }
}
