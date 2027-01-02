//! Live event feed, song-request queue, danmaku, and activity state for `PLM`.

#[allow(unused_imports)]
use super::*;

pub(super) fn default_one_u32() -> u32 {
    1
}

pub(super) fn default_guard_captain() -> u8 {
    3
}

/// Structured live-room event payload for external integrations (`POST /api/live/event`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
    #[serde(alias = "chat")]
    Danmaku {
        user: String,
        text: String,
        /// 0 = normal, 1 = 总督, 2 = 提督, 3 = 舰长
        #[serde(default)]
        guard_level: u8,
        #[serde(default)]
        medal_name: Option<String>,
        #[serde(default)]
        medal_level: u8,
    },
    #[serde(alias = "sc", alias = "superchat")]
    SuperChat {
        user: String,
        text: String,
        price: f32,
        #[serde(default)]
        guard_level: u8,
        #[serde(default)]
        medal_name: Option<String>,
        #[serde(default)]
        medal_level: u8,
        #[serde(default)]
        message_id: Option<i64>,
    },
    #[serde(alias = "sc_del", alias = "superchat_del")]
    SuperChatDel {
        #[serde(default)]
        message_ids: Vec<i64>,
    },
    Gift {
        user: String,
        gift_name: String,
        #[serde(default = "default_one_u32")]
        count: u32,
        #[serde(default)]
        price: Option<f32>,
    },
    #[serde(alias = "captain")]
    Guard {
        user: String,
        /// 1 = 总督, 2 = 提督, 3 = 舰长
        #[serde(default = "default_guard_captain")]
        level: u8,
        #[serde(default = "default_one_u32")]
        count: u32,
        #[serde(default)]
        unit: Option<String>,
    },
    Enter {
        user: String,
        #[serde(default)]
        guard_level: u8,
    },
    Like {
        user: String,
        #[serde(default = "default_one_u32")]
        count: u32,
    },
    Follow {
        user: String,
    },
    LiveStart {
        #[serde(default)]
        room_id: i64,
        #[serde(default)]
        title: String,
        #[serde(default)]
        area_name: String,
    },
    LiveEnd {
        #[serde(default)]
        room_id: i64,
        #[serde(default)]
        title: String,
        #[serde(default)]
        area_name: String,
    },
    InteractionEnd {
        #[serde(default)]
        game_id: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DanmakuEntry {
    pub user: String,
    pub text: String,
    pub guard_level: u8,
    pub medal_name: Option<String>,
    pub medal_level: u8,
    pub sc_price: Option<f32>,
    #[serde(default)]
    pub sc_message_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityKind {
    Gift,
    Guard(u8),
    Enter,
    Like,
    Follow,
    System,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub user: String,
    pub kind: ActivityKind,
    pub detail: String,
    pub highlight: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetaFeedSnapshot {
    pub revision: u64,
    pub queue: Vec<(String, String)>,
    pub danmaku: Vec<DanmakuEntry>,
    pub events: Vec<ActivityEntry>,
}

#[derive(Default)]
pub(super) struct MetaFeedState {
    pub(super) queue: Vec<(String, String)>, // (tag e.g. "#12345", title)
    pub(super) danmaku: VecDeque<DanmakuEntry>,
    pub(super) events: VecDeque<ActivityEntry>,
}

pub(super) static META_STATE: OnceCell<Mutex<MetaFeedState>> = OnceCell::new();
pub(super) static FEED_REVISION: AtomicU64 = AtomicU64::new(1);
pub(super) static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);
pub(super) static OFFSCREEN_WORKER_STARTED: AtomicBool = AtomicBool::new(false);
pub(super) static PLM_OUT_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(PLM_W as u32);
pub(super) static PLM_OUT_H: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(PLM_H as u32);
pub(super) static PLM_SSAA_2X: AtomicBool = AtomicBool::new(true);
pub(super) static LATEST_PLM_FRAME: OnceCell<Mutex<Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)>>> = OnceCell::new();
pub(super) static LATEST_PLM_RGBA_FRAME: OnceCell<Mutex<Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)>>> = OnceCell::new();

pub fn configure_render_profile(out_w: u32, out_h: u32, ssaa_2x: bool) {
    PLM_OUT_W.store(out_w.max(64), Ordering::SeqCst);
    PLM_OUT_H.store(out_h.max(64), Ordering::SeqCst);
    PLM_SSAA_2X.store(ssaa_2x, Ordering::SeqCst);
}

pub fn feed_revision() -> u64 {
    FEED_REVISION.load(Ordering::Relaxed)
}

pub fn export_feed_snapshot() -> MetaFeedSnapshot {
    let rev = FEED_REVISION.load(Ordering::Relaxed);
    if let Ok(g) = state().lock() {
        MetaFeedSnapshot {
            revision: rev,
            queue: g.queue.clone(),
            danmaku: g.danmaku.iter().cloned().collect(),
            events: g.events.iter().cloned().collect(),
        }
    } else {
        MetaFeedSnapshot {
            revision: rev,
            ..Default::default()
        }
    }
}

pub fn apply_feed_snapshot(snap: MetaFeedSnapshot) {
    static LAST_APPLIED_REMOTE_REV: AtomicU64 = AtomicU64::new(u64::MAX);
    if LAST_APPLIED_REMOTE_REV.load(Ordering::Relaxed) == snap.revision
        && state().lock().map(|g| g.queue == snap.queue).unwrap_or(false)
    {
        return;
    }
    if let Ok(mut g) = state().lock() {
        g.queue = snap.queue;
        g.danmaku = snap.danmaku.into_iter().collect();
        g.events = snap.events.into_iter().collect();
        LAST_APPLIED_REMOTE_REV.store(snap.revision, Ordering::Relaxed);
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn latest_offscreen_bgra() -> Option<(u64, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLM_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.as_ref().map(|(seq, _, _, b)| (*seq, b.clone()))))
}

pub fn latest_offscreen_bgra_sized() -> Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLM_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn latest_offscreen_rgba() -> Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLM_RGBA_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn start_offscreen_worker() {
    if OFFSCREEN_WORKER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-plm-offscreen".to_string())
        .spawn(plm_render::run_offscreen_worker);
}

pub fn hit_test_tournament_y(y_1x: i32) -> Option<(u8, String)> {
    plm_render::hit_test_y(y_1x)
}

pub(super) fn state() -> &'static Mutex<MetaFeedState> {
    META_STATE.get_or_init(|| Mutex::new(MetaFeedState::default()))
}

pub fn push_queue_item(tag: String, title: String) {
    if let Ok(mut g) = state().lock() {
        g.queue.push((tag, title));
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn list_queue_items() -> Vec<(String, String)> {
    state()
        .lock()
        .map(|g| g.queue.clone())
        .unwrap_or_default()
}

pub fn remove_queue_item(index: usize) -> bool {
    if let Ok(mut g) = state().lock() {
        if index < g.queue.len() {
            g.queue.remove(index);
            FEED_REVISION.fetch_add(1, Ordering::Relaxed);
            return true;
        }
    }
    false
}

pub fn move_queue_item(index: usize, delta: isize) -> bool {
    if let Ok(mut g) = state().lock() {
        let len = g.queue.len();
        if index < len {
            let target = index as isize + delta;
            if target >= 0 && (target as usize) < len && target as usize != index {
                g.queue.swap(index, target as usize);
                FEED_REVISION.fetch_add(1, Ordering::Relaxed);
                return true;
            }
        }
    }
    false
}

pub fn pop_front_queue_item() -> Option<(String, String)> {
    if let Ok(mut g) = state().lock() {
        if !g.queue.is_empty() {
            let item = g.queue.remove(0);
            FEED_REVISION.fetch_add(1, Ordering::Relaxed);
            return Some(item);
        }
    }
    None
}

pub fn clear_queue() {
    if let Ok(mut g) = state().lock() {
        g.queue.clear();
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn clear_plm() {
    if let Ok(mut g) = state().lock() {
        g.queue.clear();
        g.danmaku.clear();
        g.events.clear();
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Parses `@PL` song request syntax from danmaku/SC text:
/// - `@PL12345` -> `("#12345", "")`
/// - `@PL这是标题` -> `("", "这是标题")`
/// - `@PL12345+这是标题` -> `("#12345", "这是标题")`
pub fn parse_plr_request(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    let mut rest_opt: Option<&str> = None;
    for (idx, ch) in trimmed.char_indices() {
        if ch == '@' || ch == '＠' {
            let after_at = &trimmed[idx + ch.len_utf8()..];
            if after_at.len() >= 2
                && after_at.is_char_boundary(2)
                && after_at[..2].eq_ignore_ascii_case("pl")
            {
                let candidate = after_at[2..].trim();
                if !candidate.is_empty() {
                    rest_opt = Some(candidate);
                    break;
                }
            }
        }
    }
    let rest = rest_opt?;
    if let Some((left, right)) = rest.split_once('+') {
        let l = left.trim();
        let r = right.trim();
        if !l.is_empty() && l.chars().all(|c| c.is_ascii_digit()) && !r.is_empty() {
            return Some((format!("#{l}"), r.to_string()));
        }
        return Some((String::new(), rest.to_string()));
    }
    if rest.chars().all(|c| c.is_ascii_digit()) {
        return Some((format!("#{rest}"), String::new()));
    }
    Some((String::new(), rest.to_string()))
}

pub(super) fn guard_level_name(level: u8) -> &'static str {
    match level {
        1 => "总督",
        2 => "提督",
        3 => "舰长",
        _ => "舰队",
    }
}

/// Automatically removes the first queue entry matching the currently playing chart
/// (by exact chart ID first, then case-insensitive title match).
pub fn remove_matching_queue_item(chart_id: Option<i32>, chart_name: &str) -> bool {
    let norm_name = chart_name.trim().to_ascii_lowercase();
    let id_str = chart_id.map(|id| id.to_string());
    if let Ok(mut g) = state().lock() {
        let pos = if let Some(ref cid) = id_str {
            g.queue.iter().position(|(tag, _)| {
                let clean_tag = tag.trim().trim_start_matches('#');
                !clean_tag.is_empty() && clean_tag == cid
            })
        } else {
            None
        }
        .or_else(|| {
            if norm_name.is_empty() {
                return None;
            }
            g.queue.iter().position(|(_, title)| {
                let qt = title.trim().to_ascii_lowercase();
                if qt.is_empty() {
                    return false;
                }
                qt == norm_name
                    || (qt.chars().count() >= 2 && (norm_name.contains(&qt) || qt.contains(&norm_name)))
            })
        });
        if let Some(idx) = pos {
            g.queue.remove(idx);
            FEED_REVISION.fetch_add(1, Ordering::Relaxed);
            return true;
        }
    }
    false
}

/// Ingests a structured `LiveEvent` into PLM's danmaku/activity feeds and automatically
/// enqueues `@PL...` requests found in Danmaku / SuperChat messages.
/// Returns `true` if a song request was added to the queue.
pub fn ingest_live_event(ev: LiveEvent) -> bool {
    let mut queued = false;
    let mut queued_label: Option<String> = None;

    if let Ok(mut g) = state().lock() {
        match ev {
            LiveEvent::Danmaku {
                user,
                text,
                guard_level,
                medal_name,
                medal_level,
            } => {
                if let Some((tag, title)) = parse_plr_request(&text) {
                    let exists = g.queue.iter().any(|(t, n)| {
                        (!tag.is_empty() && t == &tag)
                            || (!title.is_empty() && n.eq_ignore_ascii_case(&title))
                    });
                    if !exists {
                        queued_label = Some(if title.is_empty() {
                            tag.clone()
                        } else if tag.is_empty() {
                            title.clone()
                        } else {
                            format!("{tag} {title}")
                        });
                        g.queue.push((tag, title));
                        queued = true;
                    }
                }
                g.danmaku.push_back(DanmakuEntry {
                    user,
                    text,
                    guard_level,
                    medal_name: medal_name.filter(|m| !m.trim().is_empty()),
                    medal_level,
                    sc_price: None,
                    sc_message_id: None,
                });
                while g.danmaku.len() > 64 {
                    g.danmaku.pop_front();
                }
            }
            LiveEvent::SuperChat {
                user,
                text,
                price,
                guard_level,
                medal_name,
                medal_level,
                message_id,
            } => {
                if let Some((tag, title)) = parse_plr_request(&text) {
                    let exists = g.queue.iter().any(|(t, n)| {
                        (!tag.is_empty() && t == &tag)
                            || (!title.is_empty() && n.eq_ignore_ascii_case(&title))
                    });
                    if !exists {
                        queued_label = Some(if title.is_empty() {
                            tag.clone()
                        } else if tag.is_empty() {
                            title.clone()
                        } else {
                            format!("{tag} {title}")
                        });
                        g.queue.push((tag, title));
                        queued = true;
                    }
                }
                g.danmaku.push_back(DanmakuEntry {
                    user,
                    text,
                    guard_level,
                    medal_name: medal_name.filter(|m| !m.trim().is_empty()),
                    medal_level,
                    sc_price: Some(price.max(1.0)),
                    sc_message_id: message_id,
                });
                while g.danmaku.len() > 64 {
                    g.danmaku.pop_front();
                }
            }
            LiveEvent::SuperChatDel { message_ids } => {
                if !message_ids.is_empty() {
                    g.danmaku
                        .retain(|d| !d.sc_message_id.is_some_and(|id| message_ids.contains(&id)));
                }
            }
            LiveEvent::Gift {
                user,
                gift_name,
                count,
                price,
            } => {
                let cnt = count.max(1);
                let detail = format!("送出 {gift_name} ×{cnt}");
                let highlight = price
                    .filter(|&p| p >= 1.0)
                    .map(|p| format!("¥{:.0}", p));
                g.events.push_back(ActivityEntry {
                    user,
                    kind: ActivityKind::Gift,
                    detail,
                    highlight,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::Guard {
                user,
                level,
                count,
                unit,
            } => {
                let lvl_name = guard_level_name(level);
                let unit_str = unit.as_deref().unwrap_or("").trim();
                let detail = if count > 1 || !unit_str.is_empty() {
                    format!("开通了 {lvl_name} ×{count}{unit_str}")
                } else {
                    format!("开通了 {lvl_name}")
                };
                g.events.push_back(ActivityEntry {
                    user,
                    kind: ActivityKind::Guard(level),
                    detail,
                    highlight: Some(lvl_name.to_string()),
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::Enter { user, guard_level } => {
                let highlight = if guard_level > 0 {
                    Some(guard_level_name(guard_level).to_string())
                } else {
                    None
                };
                g.events.push_back(ActivityEntry {
                    user,
                    kind: ActivityKind::Enter,
                    detail: "进入直播间".to_string(),
                    highlight,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::Like { user, count } => {
                let detail = if count > 1 {
                    format!("点赞了直播间 ×{count}")
                } else {
                    "点赞了直播间".to_string()
                };
                g.events.push_back(ActivityEntry {
                    user,
                    kind: ActivityKind::Like,
                    detail,
                    highlight: None,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::Follow { user } => {
                g.events.push_back(ActivityEntry {
                    user,
                    kind: ActivityKind::Follow,
                    detail: "关注了主播".to_string(),
                    highlight: None,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::LiveStart {
                room_id,
                title,
                area_name,
            } => {
                let detail = if !title.trim().is_empty() {
                    format!("直播开始 · {}", title.trim())
                } else if room_id > 0 {
                    format!("直播开始 #{room_id}")
                } else {
                    "直播开始".to_string()
                };
                let highlight = (!area_name.trim().is_empty()).then_some(area_name);
                g.events.push_back(ActivityEntry {
                    user: String::new(),
                    kind: ActivityKind::System,
                    detail,
                    highlight,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::LiveEnd {
                room_id,
                title,
                ..
            } => {
                let detail = if !title.trim().is_empty() {
                    format!("直播结束 · {}", title.trim())
                } else if room_id > 0 {
                    format!("直播结束 #{room_id}")
                } else {
                    "直播已结束".to_string()
                };
                g.events.push_back(ActivityEntry {
                    user: String::new(),
                    kind: ActivityKind::System,
                    detail,
                    highlight: None,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
            LiveEvent::InteractionEnd { .. } => {
                g.events.push_back(ActivityEntry {
                    user: String::new(),
                    kind: ActivityKind::System,
                    detail: "互动玩法场次结束".to_string(),
                    highlight: None,
                });
                while g.events.len() > 32 {
                    g.events.pop_front();
                }
            }
        }
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }

    if let Some(label) = queued_label {
        crate::mirror::push_director_toast(format!("弹幕点歌入队: {label}"), crate::mirror::ToastKind::Ok);
    }
    queued
}

pub fn push_danmaku(user: String, text: String) {
    let _ = ingest_live_event(LiveEvent::Danmaku {
        user,
        text,
        guard_level: 0,
        medal_name: None,
        medal_level: 0,
    });
}

pub fn push_event_feed(text: String) {
    if let Ok(mut g) = state().lock() {
        g.events.push_back(ActivityEntry {
            user: String::new(),
            kind: ActivityKind::System,
            detail: text,
            highlight: None,
        });
        while g.events.len() > 32 {
            g.events.pop_front();
        }
        FEED_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn is_open() -> bool {
    WINDOW_OPEN.load(Ordering::Relaxed)
}

#[cfg(not(windows))]
pub fn open_window() {}

#[cfg(windows)]
pub fn open_window() {
    if WINDOW_OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("philive-metadata".to_string())
        .spawn(|| {
            win_impl::run_window();
        })
        .ok();
}

#[cfg(windows)]
pub fn close_window() {
    WINDOW_OPEN.store(false, Ordering::SeqCst);
}

#[cfg(not(windows))]
pub fn close_window() {}

