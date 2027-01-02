//! RFC 1321 MD5, HMAC-SHA256 request signing, PoW solver, and Open Platform HTTP APIs.

#[allow(unused_imports)]
use super::*;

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

pub(super) fn ensure_rustls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub(super) fn build_http_client() -> Result<reqwest::Client> {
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

pub(super) async fn relay_plain_post<Resp: for<'de> Deserialize<'de>>(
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

pub(super) async fn signed_post<Req: Serialize, Resp: for<'de> Deserialize<'de>>(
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

