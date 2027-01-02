//! Replay manifest, stats, and offline render configuration/progress types.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RephiStats {
    pub perfect: u32,
    pub good: u32,
    pub bad: u32,
    pub miss: u32,
    pub hold_starts: u32,
    pub touch_frames: u32,
    pub total_touches: u32,
    pub total_frames: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RephiJudgeRecord {
    HoldStart {
        time: f64,
        line_id: u32,
        note_id: u32,
        perfect: bool,
    },
    Judged {
        time: f64,
        line_id: u32,
        note_id: u32,
        /// 0=Perfect, 1=Good, 2=Bad, 3=Miss
        kind: u8,
        diff: f64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RephiTouchFrame {
    pub time: f64,
    #[serde(default)]
    pub paused: bool,
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RephiManifest {
    pub version: u32,
    pub chart_hash: String,
    pub chart_name: String,
    pub recorded_at: String,
    pub info: ChartInfo,
    pub config: Config,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub device_width: u32,
    #[serde(default)]
    pub device_height: u32,
    #[serde(default)]
    pub summary: RephiStats,
    #[serde(default)]
    pub judgements: Vec<RephiJudgeRecord>,
    #[serde(default)]
    pub touches: Vec<RephiTouchFrame>,
}

impl RephiManifest {
    /// Real device physical/logical resolution (`width x height`) where the chart was played, if recorded.
    pub fn device_resolution(&self) -> Option<(u32, u32)> {
        if self.device_width > 0 && self.device_height > 0 {
            Some((self.device_width, self.device_height))
        } else {
            None
        }
    }

    /// True gameplay aspect ratio:
    /// 1. `info.force_aspect_ratio` -> `info.aspect_ratio`
    /// 2. Explicit `config.aspect_ratio`
    /// 3. Real recorded `device_width / device_height`
    /// 4. Fallback `info.aspect_ratio`
    pub fn effective_aspect_ratio(&self) -> f32 {
        if self.info.force_aspect_ratio {
            self.info.aspect_ratio
        } else if let Some(ar) = self.config.aspect_ratio {
            ar
        } else if let Some((w, h)) = self.device_resolution() {
            w as f32 / h as f32
        } else {
            self.info.aspect_ratio
        }
    }
}

#[derive(Clone, Debug)]
pub struct RephiInspectInfo {
    pub path: PathBuf,
    pub version: u32,
    pub chart_hash: String,
    pub chart_name: String,
    pub chart_level: String,
    pub recorded_at: String,
    pub duration: f64,
    pub device_width: u32,
    pub device_height: u32,
    pub summary: RephiStats,
    pub cache_hit: bool,
    pub has_embedded_chart: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct OfflineHudFlags {
    pub show_pause: bool,
    pub show_score: bool,
    pub show_combo: bool,
    pub show_acc: bool,
    pub show_name: bool,
    pub show_level: bool,
    pub show_progress_bar: bool,
}

impl Default for OfflineHudFlags {
    fn default() -> Self {
        Self {
            show_pause: true,
            show_score: true,
            show_combo: true,
            show_acc: true,
            show_name: true,
            show_level: true,
            show_progress_bar: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
}

impl Default for VideoCodec {
    fn default() -> Self {
        Self::H265
    }
}

/// Advanced FFmpeg encoding parameters configurable from PLP's Export Drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeAdvancedOptions {
    /// Prefer GPU hardware encoders (`*_nvenc`) when available; `false` forces CPU software encoding.
    pub hw_accel: bool,
    /// Constant quality factor (`-cq` for NVENC, `-crf` for CPU), clamped to `10..=36` (lower = higher quality).
    pub crf: u8,
    /// Encoder speed/quality preset: `0 = 极速`, `1 = 快速`, `2 = 均衡`, `3 = 高质`.
    pub preset_idx: usize,
    /// Output 10-bit pixel format (`yuv420p10le`) when supported; `false` uses `yuv420p` (8-bit).
    pub pix_fmt_10bit: bool,
    /// Audio encoding profile: `0 = 192k AAC`, `1 = 256k AAC`, `2 = 320k AAC`, `3 = ALAC 无损`.
    pub audio_bitrate_idx: usize,
}

impl Default for EncodeAdvancedOptions {
    fn default() -> Self {
        Self {
            hw_accel: true,
            crf: 18,
            preset_idx: 1,
            pix_fmt_10bit: false,
            audio_bitrate_idx: 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OfflineRenderConfig {
    pub rephi_path: PathBuf,
    pub chart_override: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub output_path: PathBuf,
    pub show_touches: bool,
    pub skip_pause: bool,
    pub no_shader: bool,
    pub disable_ap_fc: bool,
    pub flip_x: bool,
    pub fade_out: bool,
    pub fade_in: bool,
    pub nightcore: bool,
    pub rainbow: bool,
    pub hud: OfflineHudFlags,
    pub codec: VideoCodec,
    pub encode_opts: EncodeAdvancedOptions,
    pub exit_on_finish: bool,
    pub show_progress_ui: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OfflineRenderProgress {
    pub active: bool,
    pub frame_idx: u64,
    pub total_frames: u64,
    pub encoder: String,
    pub status: String,
    pub output_path: Option<PathBuf>,
    pub last_error: Option<String>,
}

pub(super) static OFFLINE_RENDER_CFG: OnceCell<Mutex<Option<OfflineRenderConfig>>> = OnceCell::new();
pub(super) static OFFLINE_HUD_ACTIVE: OnceCell<Mutex<Option<OfflineHudFlags>>> = OnceCell::new();
pub(super) static OFFLINE_RENDERING: AtomicBool = AtomicBool::new(false);
pub(super) static IN_OFFLINE_SETUP: AtomicBool = AtomicBool::new(false);
pub(super) static OFFLINE_ABORT_REQ: AtomicBool = AtomicBool::new(false);
pub(super) static OFFLINE_PROGRESS: OnceCell<Mutex<OfflineRenderProgress>> = OnceCell::new();

pub fn offline_render_progress() -> OfflineRenderProgress {
    OFFLINE_PROGRESS
        .get_or_init(|| Mutex::new(OfflineRenderProgress::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub(super) fn update_offline_progress(f: impl FnOnce(&mut OfflineRenderProgress)) {
    if let Ok(mut g) = OFFLINE_PROGRESS
        .get_or_init(|| Mutex::new(OfflineRenderProgress::default()))
        .lock()
    {
        f(&mut g);
    }
}

pub fn request_abort_offline_render() {
    OFFLINE_ABORT_REQ.store(true, Ordering::SeqCst);
}

pub(super) fn take_abort_offline_render() -> bool {
    OFFLINE_ABORT_REQ.swap(false, Ordering::SeqCst)
}

pub fn is_offline_rendering() -> bool {
    OFFLINE_RENDERING.load(Ordering::Relaxed)
}

pub fn is_offline_ui_active() -> bool {
    IN_OFFLINE_SETUP.load(Ordering::Relaxed)
}

pub(crate) fn set_offline_ui_active(active: bool) {
    IN_OFFLINE_SETUP.store(active, Ordering::Relaxed);
}

pub fn offline_hud_flags() -> Option<OfflineHudFlags> {
    OFFLINE_HUD_ACTIVE
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| *g))
}

pub(super) fn set_offline_hud_flags(flags: Option<OfflineHudFlags>) {
    let cell = OFFLINE_HUD_ACTIVE.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = flags;
    }
}

pub fn set_offline_render_config(cfg: OfflineRenderConfig) {
    let cell = OFFLINE_RENDER_CFG.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(cfg);
    }
}

pub fn take_offline_render_config() -> Option<OfflineRenderConfig> {
    OFFLINE_RENDER_CFG
        .get()
        .and_then(|c| c.lock().ok().and_then(|mut g| g.take()))
}

