//! Render profiles, topology enums, 60fps master clock, and worker configuration.

#[allow(unused_imports)]
use super::*;

pub const SPOUT_TARGET_FPS: u32 = 60;
pub(super) const SPOUT_FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667); // 60.000 Hz exact

pub const COMP_W: u32 = 3072;
pub const COMP_H: u32 = 2160;
pub const PLG_W: u32 = 2304;
pub const PLG_H: u32 = 1760;
pub const PLT_W: u32 = 3072;
pub const PLT_H: u32 = 400;
pub const PLM_W: u32 = 768;
pub const PLM_H: u32 = 1760;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BroadcastArrangement {
    /// Track (PLT) Top · Meta (PLM) Left · Game (PLG) Right
    #[default]
    TopLeftMeta = 0,
    /// Track (PLT) Top · Game (PLG) Left · Meta (PLM) Right
    TopRightMeta = 1,
    /// Track (PLT) Bottom · Meta (PLM) Left · Game (PLG) Right
    BottomLeftMeta = 2,
    /// Track (PLT) Bottom · Game (PLG) Left · Meta (PLM) Right
    BottomRightMeta = 3,
}

impl BroadcastArrangement {
    pub const ALL: [Self; 4] = [
        Self::TopLeftMeta,
        Self::TopRightMeta,
        Self::BottomLeftMeta,
        Self::BottomRightMeta,
    ];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::TopRightMeta,
            2 => Self::BottomLeftMeta,
            3 => Self::BottomRightMeta,
            _ => Self::TopLeftMeta,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn track_bottom(self) -> bool {
        matches!(self, Self::BottomLeftMeta | Self::BottomRightMeta)
    }

    pub const fn meta_right(self) -> bool {
        matches!(self, Self::TopRightMeta | Self::BottomRightMeta)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BroadcastLayout {
    pub comp_w: u32,
    pub comp_h: u32,
    /// PLM width fraction of total canvas width (`0.14..=0.45`, default `0.25`)
    pub plm_ratio: f32,
    /// PLT height fraction of total canvas height (`0.10..=0.35`, default `400/2160`)
    pub plt_ratio: f32,
    /// Outer margin and inter-card gap in 3072-width reference pixels
    pub gap_ref: f32,
    /// WinUI 3 floating card corner radius in 3072-width reference pixels
    pub radius_ref: f32,
    /// One of the 4 Track (Top/Bottom) × Meta/Game (Left/Right) layouts
    pub arrangement: BroadcastArrangement,
}

impl Default for BroadcastLayout {
    fn default() -> Self {
        Self {
            comp_w: COMP_W,
            comp_h: COMP_H,
            plm_ratio: PLM_W as f32 / COMP_W as f32,
            plt_ratio: PLT_H as f32 / COMP_H as f32,
            gap_ref: 22.0,
            radius_ref: 20.0,
            arrangement: BroadcastArrangement::TopLeftMeta,
        }
    }
}

impl BroadcastLayout {
    pub fn effective_comp_size(self, _profile: RenderProfile) -> (u32, u32) {
        let w = self.comp_w.clamp(1280, 4096) & !1;
        let h = self.comp_h.clamp(720, 2880) & !1;
        (w, h)
    }

    pub fn is_default(self) -> bool {
        let d = Self::default();
        self.comp_w == d.comp_w
            && self.comp_h == d.comp_h
            && (self.plm_ratio - d.plm_ratio).abs() < 0.002
            && (self.plt_ratio - d.plt_ratio).abs() < 0.002
            && self.arrangement == d.arrangement
    }

    /// Computes normalized UV slices `(plt_uv, plm_uv, plg_uv)` in `[0..1, 0..1]`
    /// so all 3 zones sample the exact matching slice of the unified shared artwork canvas.
    pub fn uv_slices(self) -> ((f32, f32, f32, f32), (f32, f32, f32, f32), (f32, f32, f32, f32)) {
        let pt = self.plt_ratio.clamp(0.10, 0.35);
        let pm = self.plm_ratio.clamp(0.14, 0.45);
        let (plt_v0, plt_v1, body_v0, body_v1) = if self.arrangement.track_bottom() {
            (1.0 - pt, 1.0, 0.0, 1.0 - pt)
        } else {
            (0.0, pt, pt, 1.0)
        };
        let (plm_u0, plm_u1, plg_u0, plg_u1) = if self.arrangement.meta_right() {
            (1.0 - pm, 1.0, 0.0, 1.0 - pm)
        } else {
            (0.0, pm, pm, 1.0)
        };
        (
            (0.0, plt_v0, 1.0, plt_v1),
            (plm_u0, body_v0, plm_u1, body_v1),
            (plg_u0, body_v0, plg_u1, body_v1),
        )
    }

    /// Computes canvas rects `(plt, plm, plg)` in pixel coordinates `(0..cw, 0..ch)`.
    ///
    /// - `plt` (Track) and `plm` (Meta) render normally edge-to-edge in their configured slots.
    /// - `plg` (Game) is inset as a floating WinUI 3 rounded card over the shared blurred artwork
    ///   background inside its region.
    pub fn rects_in(self, cw: f32, ch: f32) -> (Rect, Rect, Rect) {
        let scale = (cw / COMP_W as f32).min(ch / COMP_H as f32).max(0.25);
        let pad = (self.gap_ref * scale).round().max(6.0);

        let plt_h = (((ch * self.plt_ratio.clamp(0.10, 0.35)).round() as u32) & !1)
            .clamp(32, (ch as u32 / 2).max(32)) as f32;
        let body_h = (ch - plt_h).max(48.0);
        let (plt_y, body_y) = if self.arrangement.track_bottom() {
            (body_h, 0.0)
        } else {
            (0.0, plt_h)
        };

        let plm_w = (((cw * self.plm_ratio.clamp(0.14, 0.45)).round() as u32) & !1)
            .clamp(48, (cw as u32 / 2).max(48)) as f32;
        let plg_zone_w = (cw - plm_w).max(64.0);
        let (plm_x, plg_zone_x) = if self.arrangement.meta_right() {
            (plg_zone_w, 0.0)
        } else {
            (0.0, plm_w)
        };

        let plt = Rect::new(0.0, plt_y, cw, plt_h);
        let plm = Rect::new(plm_x, body_y, plm_w, body_h);
        let plg = Rect::new(
            plg_zone_x + pad,
            body_y + pad,
            (plg_zone_w - pad * 2.0).max(64.0),
            (body_h - pad * 2.0).max(64.0),
        );
        (plt, plm, plg)
    }

    /// Computes exact real render pixel dimensions `((plt_w, plt_h), (plm_w, plm_h), (plg_rw, plg_rh))`
    /// for the given `RenderProfile` so none of PLT, PLM, or PLG are ever stretched.
    pub fn partition_sizes(self, profile: RenderProfile) -> ((u32, u32), (u32, u32), (u32, u32)) {
        let (cw, ch) = self.effective_comp_size(profile);
        let (plt_r, plm_r, plg_r) = self.rects_in(cw as f32, ch as f32);
        let plt_w = ((plt_r.w.round() as u32) & !1).max(64);
        let plt_h = ((plt_r.h.round() as u32) & !1).max(32);
        let plm_w = ((plm_r.w.round() as u32) & !1).max(64);
        let plm_h = ((plm_r.h.round() as u32) & !1).max(64);
        let plg_lw = ((plg_r.w.round() as u32) & !1).max(64);
        let plg_lh = ((plg_r.h.round() as u32) & !1).max(64);
        let (plg_rw, plg_rh) = if profile.ssaa_2x() {
            // Scale uniformly so PLG render target ALWAYS matches exact plg_r aspect ratio (zero stretching!)
            let s = 2.0f32
                .min(4608.0 / plg_lw.max(1) as f32)
                .min(3520.0 / plg_lh.max(1) as f32);
            let rw = (((plg_lw as f32 * s).round() as u32) & !1).max(64);
            let rh = (((plg_lh as f32 * s).round() as u32) & !1).max(64);
            (rw, rh)
        } else {
            (plg_lw, plg_lh)
        };
        ((plt_w, plt_h), (plm_w, plm_h), (plg_rw.max(64), plg_rh.max(64)))
    }

    pub fn plg_render_size(self, profile: RenderProfile) -> (u32, u32) {
        self.partition_sizes(profile).2
    }

    pub fn corner_radius_in(self, cw: f32, ch: f32) -> f32 {
        let scale = (cw / COMP_W as f32).min(ch / COMP_H as f32).max(0.25);
        (self.radius_ref * scale).clamp(6.0, 32.0)
    }
}

static BROADCAST_LAYOUT: OnceCell<Mutex<BroadcastLayout>> = OnceCell::new();
static BROADCAST_LAYOUT_VER: AtomicU64 = AtomicU64::new(1);
static LOCAL_LAYOUT_EDIT_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedBroadcastLayout {
    comp_w: u32,
    comp_h: u32,
    plm_ratio: f32,
    plt_ratio: f32,
    arrangement: u8,
}

fn broadcast_layout_file_path() -> Option<std::path::PathBuf> {
    if let Ok(custom) = std::env::var("PHILIVE_DATA_DIR") {
        let p = std::path::PathBuf::from(custom.trim());
        if !p.as_os_str().is_empty() {
            return Some(p.join("broadcast_layout.json"));
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(std::path::PathBuf::from(appdata).join("PhiLive").join("broadcast_layout.json"));
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(home) = std::env::var("HOME") {
        return Some(std::path::PathBuf::from(home).join(".philive").join("broadcast_layout.json"));
    }
    None
}

fn load_persisted_broadcast_layout() -> BroadcastLayout {
    let def = BroadcastLayout::default();
    let Some(path) = broadcast_layout_file_path() else {
        return def;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return def;
    };
    let Ok(saved) = serde_json::from_str::<PersistedBroadcastLayout>(&text) else {
        return def;
    };
    BroadcastLayout {
        comp_w: saved.comp_w.clamp(1280, 4096) & !1,
        comp_h: saved.comp_h.clamp(720, 2880) & !1,
        plm_ratio: saved.plm_ratio.clamp(0.14, 0.45),
        plt_ratio: saved.plt_ratio.clamp(0.10, 0.35),
        arrangement: BroadcastArrangement::from_u8(saved.arrangement),
        ..def
    }
}

fn save_persisted_broadcast_layout(lay: BroadcastLayout) {
    let Some(path) = broadcast_layout_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = PersistedBroadcastLayout {
        comp_w: lay.comp_w,
        comp_h: lay.comp_h,
        plm_ratio: lay.plm_ratio,
        plt_ratio: lay.plt_ratio,
        arrangement: lay.arrangement.as_u8(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(path, json);
    }
}

fn layout_lock() -> &'static Mutex<BroadcastLayout> {
    BROADCAST_LAYOUT.get_or_init(|| Mutex::new(load_persisted_broadcast_layout()))
}

fn layout_now_ms() -> u64 {
    static START: OnceCell<std::time::Instant> = OnceCell::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Suppresses stale remote `StudioStateSnapshot` layout overwrites in PLD for `hold_ms`
/// while the user is dragging dividers or waiting for `SetBroadcastLayout` to round-trip to PLS.
pub fn mark_local_layout_editing(hold_ms: u64) {
    LOCAL_LAYOUT_EDIT_UNTIL_MS.store(layout_now_ms().saturating_add(hold_ms), Ordering::SeqCst);
}

pub fn is_local_layout_edit_active() -> bool {
    layout_now_ms() < LOCAL_LAYOUT_EDIT_UNTIL_MS.load(Ordering::Relaxed)
}

pub fn get_broadcast_layout() -> BroadcastLayout {
    layout_lock()
        .lock()
        .map(|g| *g)
        .unwrap_or_default()
}

pub fn broadcast_layout_version() -> u64 {
    BROADCAST_LAYOUT_VER.load(Ordering::Relaxed)
}

pub fn set_broadcast_size(w: u32, h: u32) {
    let cw = w.clamp(1280, 4096) & !1;
    let ch = h.clamp(720, 2880) & !1;
    let mut updated = None;
    if let Ok(mut g) = layout_lock().lock() {
        if g.comp_w != cw || g.comp_h != ch {
            g.comp_w = cw;
            g.comp_h = ch;
            BROADCAST_LAYOUT_VER.fetch_add(1, Ordering::Relaxed);
            updated = Some(*g);
        }
    }
    if let Some(lay) = updated {
        save_persisted_broadcast_layout(lay);
    }
}

pub fn set_broadcast_ratios(plm_ratio: f32, plt_ratio: f32) {
    let pm = plm_ratio.clamp(0.14, 0.45);
    let pt = plt_ratio.clamp(0.10, 0.35);
    let mut updated = None;
    if let Ok(mut g) = layout_lock().lock() {
        if (g.plm_ratio - pm).abs() > 1e-4 || (g.plt_ratio - pt).abs() > 1e-4 {
            g.plm_ratio = pm;
            g.plt_ratio = pt;
            BROADCAST_LAYOUT_VER.fetch_add(1, Ordering::Relaxed);
            updated = Some(*g);
        }
    }
    if let Some(lay) = updated {
        save_persisted_broadcast_layout(lay);
    }
}

pub fn set_broadcast_arrangement(arr: BroadcastArrangement) {
    let mut updated = None;
    if let Ok(mut g) = layout_lock().lock() {
        if g.arrangement != arr {
            g.arrangement = arr;
            BROADCAST_LAYOUT_VER.fetch_add(1, Ordering::Relaxed);
            updated = Some(*g);
        }
    }
    if let Some(lay) = updated {
        save_persisted_broadcast_layout(lay);
    }
}

pub fn reset_broadcast_layout() {
    let mut updated = None;
    if let Ok(mut g) = layout_lock().lock() {
        *g = BroadcastLayout::default();
        BROADCAST_LAYOUT_VER.fetch_add(1, Ordering::Relaxed);
        updated = Some(*g);
    }
    if let Some(lay) = updated {
        save_persisted_broadcast_layout(lay);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderProfile {
    /// `PLR`: Full 3072x2160 canvas, 2x SSAA across PLG/PLT/PLM, external Spout2/Syphon/Window output
    Broadcast2xSsaa,
    /// `PLD`: Half total pixel count (2176x1528 = 50.1% of 3072x2160), 1x SSAA, embedded preview only
    HalfPixel1xSsaa,
}

impl RenderProfile {
    pub const fn comp_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (3072, 2160),
            Self::HalfPixel1xSsaa => (2176, 1528),
        }
    }

    pub const fn plt_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (3072, 400),
            Self::HalfPixel1xSsaa => (2176, 284),
        }
    }

    pub const fn plm_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (768, 1760),
            Self::HalfPixel1xSsaa => (544, 1244),
        }
    }

    pub const fn plg_logical_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (2304, 1760),
            Self::HalfPixel1xSsaa => (1632, 1244),
        }
    }

    pub const fn plg_render_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (2304 * 2, 1760 * 2),
            Self::HalfPixel1xSsaa => (1632, 1244),
        }
    }

    pub const fn ssaa_2x(self) -> bool {
        matches!(self, Self::Broadcast2xSsaa)
    }

    pub const fn publish_external(self) -> bool {
        matches!(self, Self::Broadcast2xSsaa)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpoutTopology {
    /// Pre-composited single 3072x2160 Spout2 stream `"PhiLive"` (Recommended default)
    Composite = 0,
    /// 3 separate Spout2 streams: `"PhiLive-PLG"`, `"PhiLive-PLT"`, `"PhiLive-PLM"`
    SplitThree = 1,
}

pub(super) static TOPOLOGY: AtomicU8 = AtomicU8::new(0);
pub(super) static INTEROP_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static SPOUT_READY: AtomicBool = AtomicBool::new(false);
pub(super) static SPOUT_CLOCK_STARTED: AtomicBool = AtomicBool::new(false);
pub(super) static SPOUT_CLOCK_TICK: AtomicU64 = AtomicU64::new(1);
pub(super) static SPOUT_MEASURED_FPS: AtomicU32 = AtomicU32::new(60);
pub(super) static STATUS_TEXT: OnceCell<Mutex<String>> = OnceCell::new();

pub fn get_spout_fps() -> u32 {
    SPOUT_MEASURED_FPS.load(Ordering::Relaxed)
}

/// Returns `true` whenever the independent 60.000 Hz Spout2 clock has advanced since `last_seen`.
pub fn take_spout_60fps_tick(last_seen: &mut u64) -> bool {
    let cur = SPOUT_CLOCK_TICK.load(Ordering::Acquire);
    if cur != *last_seen {
        *last_seen = cur;
        true
    } else {
        false
    }
}

/// Starts the independent drift-free 60.000 Hz pacing timer thread for Spout2 output.
pub fn ensure_spout_clock_started() {
    if SPOUT_CLOCK_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-spout-60fps-clock".to_string())
        .spawn(|| {
            #[cfg(windows)]
            {
                #[link(name = "winmm")]
                extern "system" {
                    fn timeBeginPeriod(u_period: u32) -> u32;
                }
                unsafe {
                    timeBeginPeriod(1);
                }
            }
            let mut next_deadline = Instant::now() + SPOUT_FRAME_INTERVAL;
            loop {
                let now = Instant::now();
                if now < next_deadline {
                    let rem = next_deadline - now;
                    if rem > Duration::from_millis(2) {
                        std::thread::sleep(rem - Duration::from_millis(2));
                    } else if rem > Duration::from_micros(250) {
                        std::thread::yield_now();
                    } else {
                        std::hint::spin_loop();
                    }
                    continue;
                }
                SPOUT_CLOCK_TICK.fetch_add(1, Ordering::Release);
                next_deadline += SPOUT_FRAME_INTERVAL;
                // Catch up cleanly if the OS paused the process (e.g. sleep/hibernate)
                let after = Instant::now();
                if after > next_deadline + Duration::from_millis(100) {
                    next_deadline = after + SPOUT_FRAME_INTERVAL;
                }
            }
        });
}

pub fn get_topology() -> SpoutTopology {
    let _ = TOPOLOGY.load(Ordering::Relaxed);
    SpoutTopology::Composite
}

pub fn set_topology(_mode: SpoutTopology) {
    TOPOLOGY.store(SpoutTopology::Composite as u8, Ordering::SeqCst);
}

pub fn is_spout_ready() -> bool {
    SPOUT_READY.load(Ordering::Relaxed)
}

pub fn is_gpu_interop_active() -> bool {
    INTEROP_ACTIVE.load(Ordering::Relaxed)
}

pub fn get_status_label() -> String {
    STATUS_TEXT
        .get()
        .and_then(|c| c.lock().ok().map(|g| g.clone()))
        .unwrap_or_else(|| "PLR 合成器就绪".to_string())
}

pub(super) fn set_status_label(s: impl Into<String>) {
    let cell = STATUS_TEXT.get_or_init(|| Mutex::new(String::new()));
    if let Ok(mut g) = cell.lock() {
        *g = s.into();
    }
}

pub fn configure_workers_for_profile(profile: RenderProfile) {
    let (plt_w, plt_h) = profile.plt_size();
    let (plm_w, plm_h) = profile.plm_size();
    let ssaa = profile.ssaa_2x();
    crate::track_window::configure_render_profile(plt_w, plt_h, ssaa);
    crate::meta_window::configure_render_profile(plm_w, plm_h, ssaa);
}

