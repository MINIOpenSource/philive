//! WebLive snapshot types, shared state, and cover loader.

#[allow(unused_imports)]
use super::*;

pub(super) static STARTED: AtomicBool = AtomicBool::new(false);
pub(super) static CLIENT_COUNT: AtomicUsize = AtomicUsize::new(0);
pub(super) static WASM_TRACK_LENGTH: AtomicU64 = AtomicU64::new(0);

pub fn set_wasm_track_length(len: f64) {
    WASM_TRACK_LENGTH.store(len.to_bits(), Ordering::Relaxed);
}

pub fn wasm_track_length() -> f64 {
    let bits = WASM_TRACK_LENGTH.load(Ordering::Relaxed);
    let v = f64::from_bits(bits);
    if v.is_finite() && v > 1.0 {
        v
    } else {
        600.0
    }
}

#[derive(Clone, Serialize, Default)]
pub struct WebJudgeLine {
    pub x: f32,
    pub y: f32,
    pub rot: f32,
    pub alpha: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Serialize, Default)]
pub struct WebNote {
    pub x: f32,
    pub y: f32,
    pub rot: f32,
    /// 0=Tap, 1=Hold, 2=Drag, 3=Flick
    pub kind: u8,
    pub multi: bool,
    /// Hold tail screen-space length (0 for non-hold)
    pub hold_len: f32,
    pub alpha: f32,
}

#[derive(Clone, Serialize, Default)]
pub struct WebHitFx {
    pub x: f32,
    pub y: f32,
    /// 0=Perfect, 1=Good, 2=Bad
    pub kind: u8,
    /// 0.0..1.0 normalized age
    pub age: f32,
}

#[derive(Clone, Serialize, Default)]
pub struct WebPrprFrame {
    pub aspect: f32,
    pub bg_dim: f32,
    pub combo: u32,
    pub score: u32,
    pub lines: Vec<WebJudgeLine>,
    pub notes: Vec<WebNote>,
    pub fx: Vec<WebHitFx>,
}

#[derive(Clone, Serialize, Default)]
pub struct WebPltNote {
    pub t: f64,
    pub et: f64,
    pub k: u8,
    pub m: bool,
}

#[derive(Clone, Serialize, Default)]
pub struct WebPltMark {
    pub t: f64,
    pub k: u8,
    pub d: f32,
}

#[derive(Clone, Serialize, Default)]
pub struct WebLiveSnapshot {
    pub active: bool,
    pub connected: bool,
    pub lan_ip: String,
    pub status: String,
    pub status_tag: Option<String>,
    pub cover_ver: u64,
    pub chart_name: String,
    pub chart_id: Option<i32>,
    pub chart_level: String,
    pub chart_diff: f32,
    pub time: f64,
    pub length: f64,
    pub counts: [u32; 4],
    pub early: [u32; 4],
    pub late: [u32; 4],
    pub avg_ms: f64,
    pub std_ms: f64,
    pub score: u32,
    pub nps: f32,
    pub hist: [u32; 32],
    pub plt_notes: Vec<WebPltNote>,
    pub plt_marks: Vec<WebPltMark>,
    pub prpr: Option<WebPrprFrame>,
    pub chart_seq: u64,
    pub sync_events: Vec<crate::mirror::GameSyncEvent>,
}

#[derive(Default)]
pub(super) struct WebLiveState {
    pub(super) prpr_frame: Option<WebPrprFrame>,
    pub(super) cover_path: Option<PathBuf>,
    pub(super) cover_ver: u64,
    pub(super) lan_ip: String,
    pub(super) chart_seq: u64,
    pub(super) active_chart: Option<(PathBuf, crate::info::ChartInfo, crate::config::Config)>,
    pub(super) ev_seq: u64,
    pub(super) sync_events: VecDeque<(u64, crate::mirror::GameSyncEvent)>,
}

pub(super) static STATE: OnceCell<Mutex<WebLiveState>> = OnceCell::new();

pub(super) fn state() -> &'static Mutex<WebLiveState> {
    STATE.get_or_init(|| Mutex::new(WebLiveState::default()))
}

#[inline]
pub fn has_clients() -> bool {
    CLIENT_COUNT.load(Ordering::Relaxed) > 0
}

pub fn set_lan_ip(ip: String) {
    if let Ok(mut g) = state().lock() {
        g.lan_ip = ip;
    }
}

pub fn set_cover(path: Option<PathBuf>) {
    if let Ok(mut g) = state().lock() {
        g.cover_path = path;
        g.cover_ver = g.cover_ver.wrapping_add(1).max(1);
    }
}

pub fn set_active_chart_bundle(dir: PathBuf, info: crate::info::ChartInfo, config: crate::config::Config) {
    if let Ok(mut g) = state().lock() {
        g.chart_seq = g.chart_seq.wrapping_add(1).max(1);
        g.active_chart = Some((dir, info, config));
        g.sync_events.clear();
    }
}

pub fn push_sync_event(ev: crate::mirror::GameSyncEvent) {
    if let Ok(mut g) = state().lock() {
        g.ev_seq = g.ev_seq.wrapping_add(1);
        let seq = g.ev_seq;
        g.sync_events.push_back((seq, ev));
        while g.sync_events.len() > 1024 {
            g.sync_events.pop_front();
        }
    }
}

pub fn clear_prpr_frame() {
    if let Ok(mut g) = state().lock() {
        g.prpr_frame = None;
        g.active_chart = None;
    }
}

pub fn push_prpr_frame(frame: WebPrprFrame) {
    if !has_clients() {
        return;
    }
    if let Ok(mut g) = state().lock() {
        g.prpr_frame = Some(frame);
    }
}

pub(super) fn build_snapshot() -> WebLiveSnapshot {
    let (_prpr_frame, cover_ver, lan_ip) = if let Ok(g) = state().lock() {
        (g.prpr_frame.clone(), g.cover_ver, g.lan_ip.clone())
    } else {
        (None, 0, String::new())
    };
    let peer = crate::mirror::get_connected_peer();
    let connected = peer.is_some();
    let status = if let Some(p) = peer {
        crate::mirror::get_peer_status()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("已连接到 {p}"))
    } else {
        "正在等待连接".to_string()
    };
    let status_tag = crate::mirror::get_peer_status_tag();

    let plt = crate::track_window::snapshot_for_weblive();
    let pver = crate::mirror::get_preview_cover_ver();
    WebLiveSnapshot {
        active: plt.active,
        connected,
        lan_ip,
        status,
        status_tag,
        cover_ver: cover_ver.wrapping_add(pver),
        chart_name: plt.chart_name,
        chart_id: plt.chart_id,
        chart_level: plt.chart_level,
        chart_diff: plt.chart_diff,
        time: plt.time,
        length: plt.length,
        counts: plt.counts,
        early: plt.early,
        late: plt.late,
        avg_ms: plt.avg_ms,
        std_ms: plt.std_ms,
        score: plt.score,
        nps: plt.nps,
        hist: plt.hist,
        plt_notes: plt.plt_notes,
        plt_marks: plt.plt_marks,
        prpr: None,
        chart_seq: 0,
        sync_events: Vec::new(),
    }
}

pub(super) fn load_cover_bytes() -> Option<(Vec<u8>, &'static str)> {
    let path_opt = state()
        .lock()
        .ok()
        .and_then(|g| g.cover_path.clone())
        .or_else(crate::mirror::get_preview_cover_path);
    if let Some(path) = path_opt {
        if let Ok(bytes) = std::fs::read(&path) {
            let mime = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                Some("png") => "image/png",
                Some("webp") => "image/webp",
                _ => "image/jpeg",
            };
            return Some((bytes, mime));
        }
    }
    let bytes = crate::embedded_assets::read_asset("background.jpg")?;
    Some((bytes, "image/jpeg"))
}

