//! PhiLive Studio Bus (`PLS <-> PLR / PLD`):
//! - Connects decoupled `PLS` (Server), `PLR` (2x SSAA Renderer), and `PLD` (1x SSAA Dashboard + half-pixel preview)
//!   over local loopback (`127.0.0.1:29485`) or LAN TCP (`:29485`) + UDP auto-discovery (`:29486`).
//! - Streams authoritative `StudioStateSnapshot`, real-time `StudioBusEvent` gameplay frames, and
//!   on-demand cached chart files so sandboxed HarmonyOS `.hap`s and multi-machine LAN setups work seamlessly.

mod protocol;
mod host;
mod subscriber;
#[cfg(feature = "server")]
mod plr_winui;
mod ui;

#[allow(unused_imports)]
use crate::mirror::{
    apply_remote_studio_event, apply_remote_studio_snapshot, current_preview_cover_bytes,
    current_studio_active_launch, export_studio_state_snapshot,
    import_chart_zip_bytes_for_tournament, local_subscriber_chart_cache_root,
    mirror_chart_cache_dir_for_hash, notify_pc_chart_ready, read_frame_blocking_wire,
    read_frame_poll_wire, register_studio_bus_hook, write_frame_wire, StudioBusEvent,
    StudioNodeRole, StudioStateSnapshot, ToastKind,
};
use crate::tournament::{PoolItemStatus, TournamentFormat, TournamentViewMode};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use walkdir::WalkDir;


#[allow(unused_imports)]
pub use protocol::*;
#[allow(unused_imports)]
use protocol::*;
#[allow(unused_imports)]
pub use host::*;
#[allow(unused_imports)]
use host::*;
#[allow(unused_imports)]
pub use subscriber::*;
#[allow(unused_imports)]
use subscriber::*;
#[allow(unused_imports)]
pub use ui::*;
#[allow(unused_imports)]
use ui::*;

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn test_chart_hash_and_rel_path_sanitization() {
        assert!(is_safe_chart_hash("b600d8cbbc123456"));
        assert!(is_safe_chart_hash("chart_01-A"));
        assert!(!is_safe_chart_hash(""));
        assert!(!is_safe_chart_hash("../escape"));
        assert!(!is_safe_chart_hash("a/b"));
        assert!(!is_safe_chart_hash("a\\b"));
        assert!(!is_safe_chart_hash(&"x".repeat(129)));

        assert_eq!(
            sanitize_rel("music/song.ogg"),
            Some(PathBuf::from("music").join("song.ogg"))
        );
        assert_eq!(sanitize_rel(""), None);
        assert_eq!(sanitize_rel("../evil.dll"), None);
        assert_eq!(sanitize_rel("sub/../../evil.dll"), None);
        assert_eq!(sanitize_rel("/etc/passwd"), None);
    }

    #[test]
    fn test_bili_update_config_backward_compat_deserialization() {
        // Older PLD peers without `relay_url` field must still deserialize cleanly
        let legacy_json = r#"{"BiliUpdateConfig":{"app_id":1800340330838,"code":"ABC","access_key_id":null,"access_key_secret":null}}"#;
        let cmd: StudioCommand = serde_json::from_str(legacy_json).expect("deserialize legacy BiliUpdateConfig");
        match cmd {
            StudioCommand::BiliUpdateConfig {
                app_id,
                code,
                relay_url,
                ..
            } => {
                assert_eq!(app_id, Some(1800340330838));
                assert_eq!(code.as_deref(), Some("ABC"));
                assert_eq!(relay_url, None);
            }
            _ => panic!("unexpected variant"),
        }
    }
}


