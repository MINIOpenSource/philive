//! Server Authentication Infrastructure (`PLS` <-> `PLC` / `PLR` / `PLD` / `WebLive`).
//!
//! Default mode is `AuthMode::Open` for zero-config LAN use.
//! Configuring a shared secret (`PHILIVE_AUTH_SECRET` / `--auth-secret`), static token
//! (`PHILIVE_AUTH_TOKEN` / `--auth-token`), or `<app_dir>/auth.json` activates verification
//! across Mirror TCP (`:29483`), StudioBus TCP (`:29485`), and WebLive HTTP API (`:29484`).

use hmac::{Hmac, Mac};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    collections::HashMap,
    path::Path,
    sync::RwLock,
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
    ExpiredTimestamp,
    InvalidCredentials,
    MisconfiguredServer,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingCredentials => write!(f, "缺少鉴权凭据"),
            Self::RoleMismatch => write!(f, "鉴权角色不匹配"),
            Self::ExpiredTimestamp => write!(f, "鉴权时间戳已过期"),
            Self::InvalidCredentials => write!(f, "鉴权凭据无效"),
            Self::MisconfiguredServer => write!(f, "服务端鉴权配置缺失密钥"),
        }
    }
}

impl std::error::Error for AuthError {}

static SERVER_AUTH: OnceCell<RwLock<AuthConfig>> = OnceCell::new();
static CLIENT_AUTH: OnceCell<RwLock<ClientAuthCredentials>> = OnceCell::new();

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
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    bool::from(ab.ct_eq(bb))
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
    let cfg = server_auth_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    verify_proof_against_config(&cfg, expected_role, proof, unix_now_secs())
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
        .or(cfg.shared_secret.as_ref())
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
}
