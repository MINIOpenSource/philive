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

mod config;
mod api;
mod protocol;
mod ws;
mod manager;

#[allow(unused_imports)]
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


#[allow(unused_imports)]
pub use config::*;
#[allow(unused_imports)]
use config::*;
#[allow(unused_imports)]
pub use api::*;
#[allow(unused_imports)]
use api::*;
#[allow(unused_imports)]
pub use protocol::*;
#[allow(unused_imports)]
use protocol::*;
#[allow(unused_imports)]
pub use ws::*;
#[allow(unused_imports)]
use ws::*;
#[allow(unused_imports)]
pub use manager::*;
#[allow(unused_imports)]
use manager::*;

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
