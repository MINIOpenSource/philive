//! Companion metadata panel ("PhiLive Metadata" / PLM):
//! - Fixed 768x1760 vertical glass companion sitting to the left of PLG (2304x1760)
//! - PhiLive / Phigros editorial aesthetic: bundled `phigros.ttf` / `bold.ttf` / `font.ttf`,
//!   live blurred chart illustration backdrop shared with PLG & PLT, 2x SSAA in PLR / 1x SSAA in PLD
//! - Dual-mode adaptive layout:
//!   * Normal Mode: Current & Queued Songs (`曲目排队`) / Chat (`弹幕`) / Room Activity (`直播动态`)
//!   * Tournament Mode: Adaptive Live Players (`A..N`) / Cumulative Standings (`# | <> | SC`) / Adaptive Feed

mod plm_render;
mod state;
#[cfg(windows)]
mod win_impl;

#[allow(unused_imports)]
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

const PLM_W: i32 = 768;
const PLM_H: i32 = 1760;


#[allow(unused_imports)]
pub use state::*;
#[allow(unused_imports)]
use state::*;

#[cfg(test)]
pub(crate) static PLM_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_pl_song_request_variants() {
        assert_eq!(
            parse_plr_request("@PL12345"),
            Some(("#12345".to_string(), String::new()))
        );
        assert_eq!(
            parse_plr_request("  @pl   67890  "),
            Some(("#67890".to_string(), String::new()))
        );
        assert_eq!(
            parse_plr_request("主播点歌 ＠PL987+Spasmodic"),
            Some(("#987".to_string(), "Spasmodic".to_string()))
        );
        assert_eq!(
            parse_plr_request("@PL全速向光"),
            Some((String::new(), "全速向光".to_string()))
        );
        assert_eq!(
            parse_plr_request("@PL12a+NotNumericId"),
            Some((String::new(), "12a+NotNumericId".to_string()))
        );
        assert_eq!(parse_plr_request("@PL"), None);
        assert_eq!(parse_plr_request("@PL   "), None);
        assert_eq!(parse_plr_request("普通弹幕不触发点歌"), None);
    }

    #[test]
    fn test_plm_dedup_sc_delete_and_clear_plm() {
        let _guard = PLM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_plm();
        assert!(list_queue_items().is_empty());

        // First @PL request enqueues; duplicate ID or duplicate title is suppressed
        assert!(ingest_live_event(LiveEvent::Danmaku {
            user: "U1".to_string(),
            text: "@PL4242+ Chronostasis".to_string(),
            guard_level: 0,
            medal_name: None,
            medal_level: 0,
        }));
        assert!(!ingest_live_event(LiveEvent::Danmaku {
            user: "U2".to_string(),
            text: "@PL4242".to_string(),
            guard_level: 0,
            medal_name: None,
            medal_level: 0,
        }));
        assert!(!ingest_live_event(LiveEvent::Danmaku {
            user: "U3".to_string(),
            text: "@PLchronostasis".to_string(),
            guard_level: 0,
            medal_name: None,
            medal_level: 0,
        }));
        assert_eq!(list_queue_items().len(), 1);

        // SuperChat + SuperChatDel
        ingest_live_event(LiveEvent::SuperChat {
            user: "SCUser".to_string(),
            text: "加油".to_string(),
            price: 50.0,
            guard_level: 3,
            medal_name: Some("Phi".to_string()),
            medal_level: 21,
            message_id: Some(555001),
        });
        assert!(export_feed_snapshot()
            .danmaku
            .iter()
            .any(|d| d.sc_message_id == Some(555001)));

        ingest_live_event(LiveEvent::SuperChatDel {
            message_ids: vec![555001],
        });
        assert!(!export_feed_snapshot()
            .danmaku
            .iter()
            .any(|d| d.sc_message_id == Some(555001)));

        // Gift activity + clear_plm wipes queue, danmaku, and activity feeds
        ingest_live_event(LiveEvent::Gift {
            user: "Gifter".to_string(),
            gift_name: "小心心".to_string(),
            count: 3,
            price: Some(15.0),
        });
        assert!(!export_feed_snapshot().events.is_empty());

        clear_plm();
        let after = export_feed_snapshot();
        assert!(after.queue.is_empty());
        assert!(after.danmaku.is_empty());
        assert!(after.events.is_empty());
    }
}
