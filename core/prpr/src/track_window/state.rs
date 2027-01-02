//! Live track window state, judgement history, cover caching, and WebLive snapshots.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy)]
pub struct ChartNoteEntry {
    pub time: f64,
    pub end_time: f64,
    /// 0=Tap, 1=Hold, 2=Drag, 3=Flick
    pub kind: u8,
}

#[derive(Clone, Copy)]
pub struct TrackJudgeMark {
    pub time: f64,
    /// 0=Perfect, 1=Good, 2=Bad, 3=Miss
    pub kind: u8,
    /// Timing error in milliseconds (negative = early, positive = late)
    pub diff_ms: f32,
}

#[derive(Clone, Copy)]
pub(super) struct HitFlash {
    pub(super) lane: u8,
    pub(super) kind: u8,
    pub(super) born: Instant,
}

#[derive(Clone)]
pub(super) struct CachedBg {
    pub(super) tw: u32,
    pub(super) th: u32,
    pub(super) thumb_bgra: Vec<u8>,
}

#[derive(Clone, Copy)]
pub struct TournamentEndingMeta {
    pub seat: char,
    pub round_rank: usize,
    pub total_players: usize,
    pub gap_to_first: u32,
}

#[derive(Clone, Copy)]
pub(super) struct EndingSummaryData {
    pub(super) counts: [u32; 4],
    pub(super) early: u32,
    pub(super) late: u32,
    pub(super) tournament: Option<TournamentEndingMeta>,
}

#[derive(Clone, Copy)]
pub(super) struct FineHist(pub(super) [u32; 96]);

impl Default for FineHist {
    fn default() -> Self {
        Self([0; 96])
    }
}

#[derive(Default)]
pub(super) struct TrackState {
    pub(super) active: bool,
    pub(super) ending_summary: Option<EndingSummaryData>,
    pub(super) chart_name: String,
    pub(super) chart_id: Option<i32>,
    pub(super) chart_level: String,
    pub(super) chart_difficulty: f32,
    pub(super) game_score: u32,
    pub(super) track_length: f64,
    pub(super) notes: Vec<ChartNoteEntry>,
    pub(super) multi_flags: Vec<bool>,
    pub(super) marks: VecDeque<TrackJudgeMark>,
    /// Uncapped full-song (hit_time, kind: 1=Good, 2=Bad, 3=Miss) for tournament settlement error timeline
    pub(super) non_perfect_events: Vec<(f64, u8)>,
    pub(super) flashes: Vec<HitFlash>,
    pub(super) counts: [u32; 4],
    /// Exact JudgeInner per-judgement Early/Late counts (index 0=Perfect, 1=Good, 2=Bad)
    pub(super) early_kind: [u32; 4],
    pub(super) late_kind: [u32; 4],
    /// 32-bin hit timing distribution aligned to nonlinear ms_to_norm(-1..+1)
    pub(super) err_hist: [u32; 32],
    /// 96-bin high-density hit timing distribution for post-play ending summary histogram
    pub(super) err_hist_fine: FineHist,
    pub(super) err_sum_ms: f64,
    pub(super) err_sq_sum_ms: f64,
    pub(super) err_samples: u32,
    pub(super) chart_time: f64,
    pub(super) chart_bg: Option<CachedBg>,
    pub(super) preview_bg: Option<CachedBg>,
    pub(super) idle_bg: Option<CachedBg>,
    pub(super) bg_version: u64,
}

#[inline]
pub(super) fn ms_to_norm(ms: f32) -> f32 {
    let a = ms.abs().min(160.0);
    let mag = if a <= 80.0 {
        (a / 80.0) * 0.70
    } else {
        0.70 + ((a - 80.0) / 80.0) * 0.30
    };
    if ms < 0.0 { -mag } else { mag }
}

pub(super) static STATE: OnceCell<Mutex<TrackState>> = OnceCell::new();
pub(super) static ICON_RGBA: OnceCell<Mutex<Option<(Vec<u8>, u32, u32)>>> = OnceCell::new();
pub(super) static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);
pub(super) static STREAM_ENABLED: AtomicBool = AtomicBool::new(false);
pub(super) static OFFSCREEN_WORKER_STARTED: AtomicBool = AtomicBool::new(false);
pub(super) static PLT_OUT_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(3072);
pub(super) static PLT_OUT_H: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(400);
pub(super) static PLT_SSAA_2X: AtomicBool = AtomicBool::new(true);
pub(super) static LATEST_PLT_FRAME: OnceCell<Mutex<Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)>>> = OnceCell::new();
pub(super) static LATEST_PLT_RGBA_FRAME: OnceCell<Mutex<Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)>>> = OnceCell::new();

pub fn configure_render_profile(out_w: u32, out_h: u32, ssaa_2x: bool) {
    PLT_OUT_W.store(out_w.max(64), Ordering::SeqCst);
    PLT_OUT_H.store(out_h.max(32), Ordering::SeqCst);
    PLT_SSAA_2X.store(ssaa_2x, Ordering::SeqCst);
}

pub fn latest_offscreen_bgra() -> Option<(u64, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLT_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.as_ref().map(|(seq, _, _, b)| (*seq, b.clone()))))
}

pub fn latest_offscreen_bgra_sized() -> Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLT_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn latest_offscreen_rgba() -> Option<(u64, u32, u32, std::sync::Arc<Vec<u8>>)> {
    LATEST_PLT_RGBA_FRAME
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn is_stream_enabled() -> bool {
    STREAM_ENABLED.load(Ordering::Relaxed)
}

#[cfg(not(windows))]
pub fn toggle_stream() -> bool {
    false
}

#[cfg(windows)]
pub fn toggle_stream() -> bool {
    let was = STREAM_ENABLED.load(Ordering::SeqCst);
    let next = !was;
    STREAM_ENABLED.store(next, Ordering::SeqCst);
    if next {
        let _ = std::thread::Builder::new()
            .name("philive-tap-stream".to_string())
            .spawn(win32_window::run_tap_stream);
    }
    next
}

pub(super) fn state_lock() -> &'static Mutex<TrackState> {
    STATE.get_or_init(|| {
        let mut st = TrackState::default();
        if let Some(bytes) = crate::embedded_assets::read_asset("background.jpg") {
            st.idle_bg = build_blurred_bg_bytes(&bytes, 1);
            st.bg_version = 1;
        }
        Mutex::new(st)
    })
}

static CHART_COVER_SEQ: AtomicU64 = AtomicU64::new(0);
static PREVIEW_COVER_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn build_blurred_bg(path: &Path, _version: u64) -> Option<CachedBg> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    build_blurred_bg_image(img)
}

pub(super) fn build_blurred_bg_bytes(bytes: &[u8], _version: u64) -> Option<CachedBg> {
    let img = image::load_from_memory(bytes).ok()?;
    build_blurred_bg_image(img)
}

pub(super) fn build_blurred_bg_image(img: image::DynamicImage) -> Option<CachedBg> {
    let iw = img.width().max(1);
    let ih = img.height().max(1);

    // Keep full original aspect ratio of chart illustration at 2x SSAA high resolution (144px tall)
    let th = 144u32;
    let tw = ((th as f32 * (iw as f32 / ih as f32)).round() as u32).clamp(96, 336);
    let thumb_rgba = img
        .resize_exact(tw, th, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut thumb_bgra = vec![0u8; (tw * th * 4) as usize];
    for (i, px) in thumb_rgba.chunks_exact(4).enumerate() {
        thumb_bgra[i * 4] = px[2];
        thumb_bgra[i * 4 + 1] = px[1];
        thumb_bgra[i * 4 + 2] = px[0];
        thumb_bgra[i * 4 + 3] = px[3];
    }

    Some(CachedBg {
        tw,
        th,
        thumb_bgra,
    })
}

pub fn set_chart_cover_bytes(bytes: Option<Vec<u8>>) {
    let seq = CHART_COVER_SEQ.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let Some(bytes) = bytes else {
        crate::companion_ui::update_shared_chart_cover_bytes(None);
        if let Ok(mut g) = state_lock().lock() {
            g.bg_version = g.bg_version.wrapping_add(1).max(2);
            g.chart_bg = None;
        }
        return;
    };
    std::thread::spawn(move || {
        if CHART_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let bg = build_blurred_bg_bytes(&bytes, seq);
        if CHART_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        crate::companion_ui::update_shared_chart_cover_bytes(Some(bytes.as_slice()));
        if let Ok(mut g) = state_lock().lock() {
            if CHART_COVER_SEQ.load(Ordering::SeqCst) == seq {
                g.bg_version = g.bg_version.wrapping_add(1).max(2);
                g.chart_bg = bg;
            }
        }
    });
}

pub fn set_preview_cover_bytes(bytes: Option<Vec<u8>>) {
    let seq = PREVIEW_COVER_SEQ.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let Some(bytes) = bytes else {
        crate::companion_ui::update_shared_preview_cover_bytes(None);
        if let Ok(mut g) = state_lock().lock() {
            g.bg_version = g.bg_version.wrapping_add(1).max(2);
            g.preview_bg = None;
        }
        return;
    };
    std::thread::spawn(move || {
        if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let bg = build_blurred_bg_bytes(&bytes, seq);
        if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        crate::companion_ui::update_shared_preview_cover_bytes(Some(bytes.as_slice()));
        if let Ok(mut g) = state_lock().lock() {
            if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) == seq {
                g.bg_version = g.bg_version.wrapping_add(1).max(2);
                g.preview_bg = bg;
            }
        }
    });
}

pub fn set_chart_cover(cover_path: Option<PathBuf>) {
    let seq = CHART_COVER_SEQ.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let Some(cover_path) = cover_path else {
        crate::companion_ui::update_shared_chart_cover(None);
        if let Ok(mut g) = state_lock().lock() {
            g.bg_version = g.bg_version.wrapping_add(1).max(2);
            g.chart_bg = None;
        }
        return;
    };
    std::thread::spawn(move || {
        if CHART_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let bg = build_blurred_bg(&cover_path, seq);
        if CHART_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        crate::companion_ui::update_shared_chart_cover(Some(cover_path.as_path()));
        if let Ok(mut g) = state_lock().lock() {
            if CHART_COVER_SEQ.load(Ordering::SeqCst) == seq {
                g.bg_version = g.bg_version.wrapping_add(1).max(2);
                g.chart_bg = bg;
            }
        }
    });
}

pub fn set_preview_cover(cover_path: Option<PathBuf>) {
    let seq = PREVIEW_COVER_SEQ.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let Some(cover_path) = cover_path else {
        crate::companion_ui::update_shared_preview_cover(None);
        if let Ok(mut g) = state_lock().lock() {
            g.bg_version = g.bg_version.wrapping_add(1).max(2);
            g.preview_bg = None;
        }
        return;
    };
    std::thread::spawn(move || {
        if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let bg = build_blurred_bg(&cover_path, seq);
        if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        crate::companion_ui::update_shared_preview_cover(Some(cover_path.as_path()));
        if let Ok(mut g) = state_lock().lock() {
            if PREVIEW_COVER_SEQ.load(Ordering::SeqCst) == seq {
                g.bg_version = g.bg_version.wrapping_add(1).max(2);
                g.preview_bg = bg;
            }
        }
    });
}

pub fn set_window_icon(rgba: &[u8], width: u32, height: u32) {
    let cell = ICON_RGBA.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some((rgba.to_vec(), width, height));
    }
}

pub fn get_window_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    ICON_RGBA.get().and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn current_chart_brief() -> Option<(Option<i32>, String, String, f32)> {
    let g = state_lock().lock().ok()?;
    if !g.active || g.chart_name.trim().is_empty() {
        return None;
    }
    Some((
        g.chart_id,
        g.chart_name.clone(),
        g.chart_level.clone(),
        g.chart_difficulty,
    ))
}

pub fn is_open() -> bool {
    WINDOW_OPEN.load(Ordering::Relaxed)
}

pub fn is_active() -> bool {
    is_open() || is_stream_enabled() || OFFSCREEN_WORKER_STARTED.load(Ordering::Relaxed)
}

pub struct WebPltSnapshot {
    pub active: bool,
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
    pub plt_notes: Vec<crate::weblive::WebPltNote>,
    pub plt_marks: Vec<crate::weblive::WebPltMark>,
}

pub fn snapshot_for_weblive() -> WebPltSnapshot {
    let Ok(g) = state_lock().lock() else {
        return WebPltSnapshot {
            active: false,
            chart_name: String::new(),
            chart_id: None,
            chart_level: String::new(),
            chart_diff: 0.0,
            time: 0.0,
            length: 0.0,
            counts: [0; 4],
            early: [0; 4],
            late: [0; 4],
            avg_ms: 0.0,
            std_ms: 0.0,
            score: 0,
            nps: 0.0,
            hist: [0; 32],
            plt_notes: Vec::new(),
            plt_marks: Vec::new(),
        };
    };
    let n = g.err_samples.max(1) as f64;
    let avg = if g.err_samples > 0 { g.err_sum_ms / n } else { 0.0 };
    let var = if g.err_samples > 0 {
        (g.err_sq_sum_ms / n - avg * avg).max(0.0)
    } else {
        0.0
    };
    let total_sec = 7.0f64;
    let cruise_past = 4.48f64;
    let win_start = if g.track_length <= total_sec {
        0.0
    } else {
        (g.chart_time - cruise_past).clamp(0.0, (g.track_length - total_sec).max(0.0))
    };
    let win_end = win_start + total_sec.max(if g.track_length <= total_sec { g.track_length } else { total_sec });
    let vis_min = win_start - 0.5;
    let vis_max = win_end + 0.5;

    let mut plt_notes = Vec::new();
    let mut nps = 0.0f32;
    if g.active {
        let lo = g.notes.partition_point(|nt| nt.time < g.chart_time - 1.0);
        let hi = g.notes.partition_point(|nt| nt.time <= g.chart_time + 1.0);
        nps = (hi.saturating_sub(lo)) as f32 * 0.5;

        let start_i = g.notes.partition_point(|nt| nt.end_time < vis_min);
        for (off, nt) in g.notes[start_i..].iter().enumerate() {
            if nt.time > vis_max {
                break;
            }
            plt_notes.push(crate::weblive::WebPltNote {
                t: nt.time,
                et: nt.end_time,
                k: nt.kind,
                m: g.multi_flags.get(start_i + off).copied().unwrap_or(false),
            });
        }
    }
    let plt_marks = if g.active {
        g.marks
            .iter()
            .filter(|m| m.time >= vis_min && m.time <= vis_max)
            .map(|m| crate::weblive::WebPltMark {
                t: m.time,
                k: m.kind,
                d: m.diff_ms,
            })
            .collect()
    } else {
        Vec::new()
    };

    WebPltSnapshot {
        active: g.active,
        chart_name: g.chart_name.clone(),
        chart_id: g.chart_id,
        chart_level: g.chart_level.clone(),
        chart_diff: g.chart_difficulty,
        time: g.chart_time,
        length: g.track_length,
        counts: g.counts,
        early: g.early_kind,
        late: g.late_kind,
        avg_ms: avg,
        std_ms: var.sqrt(),
        score: g.game_score,
        nps,
        hist: g.err_hist,
        plt_notes,
        plt_marks,
    }
}

pub fn has_ending_summary() -> bool {
    state_lock()
        .lock()
        .map(|g| g.active && g.ending_summary.is_some())
        .unwrap_or(false)
}

pub fn enter_ending_summary(
    score: u32,
    accuracy: f32,
    max_combo: u32,
    num_of_notes: u32,
    counts: [u32; 4],
    early: u32,
    late: u32,
) {
    crate::companion_ui::notify_artwork_active(true);
    if let Ok(mut g) = state_lock().lock() {
        g.active = true;
        let _ = (accuracy, max_combo, num_of_notes);
        g.game_score = score;
        g.ending_summary = Some(EndingSummaryData {
            counts,
            early,
            late,
            tournament: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn enter_tournament_ending_summary(
    meta: TournamentEndingMeta,
    score: u32,
    accuracy: f32,
    max_combo: u32,
    num_of_notes: u32,
    counts: [u32; 4],
    early: u32,
    late: u32,
) {
    crate::companion_ui::notify_artwork_active(true);
    if let Ok(mut g) = state_lock().lock() {
        g.active = true;
        let _ = (accuracy, max_combo, num_of_notes);
        g.game_score = score;
        g.ending_summary = Some(EndingSummaryData {
            counts,
            early,
            late,
            tournament: Some(meta),
        });
    }
}

pub fn clear_active_chart() {
    CHART_COVER_SEQ.fetch_add(1, Ordering::SeqCst);
    crate::companion_ui::notify_artwork_active(false);
    crate::companion_ui::update_shared_chart_cover(None);
    if let Ok(mut g) = state_lock().lock() {
        g.active = false;
        g.ending_summary = None;
        g.bg_version = g.bg_version.wrapping_add(1).max(2);
        g.chart_name.clear();
        g.chart_id = None;
        g.chart_level.clear();
        g.chart_difficulty = 0.0;
        g.game_score = 0;
        g.chart_bg = None;
        g.notes.clear();
        g.multi_flags.clear();
        g.marks.clear();
        g.non_perfect_events.clear();
        g.flashes.clear();
        g.counts = [0; 4];
        g.early_kind = [0; 4];
        g.late_kind = [0; 4];
        g.err_hist = [0; 32];
        g.err_hist_fine = FineHist::default();
        g.err_sum_ms = 0.0;
        g.err_sq_sum_ms = 0.0;
        g.err_samples = 0;
        g.chart_time = 0.0;
        g.track_length = 0.0;
    }
}

pub fn reset_track() {
    if let Ok(mut g) = state_lock().lock() {
        g.marks.clear();
        g.non_perfect_events.clear();
        g.flashes.clear();
        g.counts = [0; 4];
        g.early_kind = [0; 4];
        g.late_kind = [0; 4];
        g.err_hist = [0; 32];
        g.err_hist_fine = FineHist::default();
        g.game_score = 0;
        g.err_sum_ms = 0.0;
        g.err_sq_sum_ms = 0.0;
        g.err_samples = 0;
        g.chart_time = 0.0;
    }
}

pub fn set_chart_notes(
    chart_name: String,
    chart_id: Option<i32>,
    chart_level: String,
    chart_difficulty: f32,
    track_length: f64,
    mut notes: Vec<ChartNoteEntry>,
) {
    notes.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    let mut multi_flags = vec![false; notes.len()];
    for i in 0..notes.len() {
        let prev_same = i > 0 && (notes[i].time - notes[i - 1].time).abs() <= 0.002;
        let next_same = i + 1 < notes.len() && (notes[i + 1].time - notes[i].time).abs() <= 0.002;
        multi_flags[i] = prev_same || next_same;
    }
    let max_note_t = notes.iter().map(|n| n.end_time).fold(0.0f64, f64::max);
    let len = track_length.max(max_note_t).max(1.0);
    crate::companion_ui::notify_artwork_active(true);
    if let Ok(mut g) = state_lock().lock() {
        g.active = true;
        g.ending_summary = None;
        g.chart_name = chart_name;
        g.chart_id = chart_id;
        g.chart_level = chart_level;
        g.chart_difficulty = chart_difficulty;
        g.game_score = 0;
        g.track_length = len;
        g.notes = notes;
        g.multi_flags = multi_flags;
        g.marks.clear();
        g.non_perfect_events.clear();
        g.flashes.clear();
        g.counts = [0; 4];
        g.early_kind = [0; 4];
        g.late_kind = [0; 4];
        g.err_hist = [0; 32];
        g.err_hist_fine = FineHist::default();
        g.err_sum_ms = 0.0;
        g.err_sq_sum_ms = 0.0;
        g.err_samples = 0;
        g.chart_time = 0.0;
    }
}

/// Silently rebuilds PLT state up to `chart_time` from a slot's full judgement history.
/// Used on instant camera switching in Tournament Mode so PLT switches to the new player in 1 frame.
pub fn rebuild_from_judgements(
    chart_time: f64,
    game_score: u32,
    judgements: &[(f64, u8, f64, bool, u8)],
) {
    if !is_active() {
        return;
    }
    if let Ok(mut g) = state_lock().lock() {
        if !g.active {
            return;
        }
        g.chart_time = chart_time;
        g.game_score = game_score;
        g.marks.clear();
        g.non_perfect_events.clear();
        g.flashes.clear();
        g.counts = [0; 4];
        g.early_kind = [0; 4];
        g.late_kind = [0; 4];
        g.err_hist = [0; 32];
        g.err_hist_fine = FineHist::default();
        g.err_sum_ms = 0.0;
        g.err_sq_sum_ms = 0.0;
        g.err_samples = 0;
        for &(hit_time, kind, diff_s, is_hold_head_only, _lane) in judgements {
            let k = (kind as usize).min(3);
            if !is_hold_head_only {
                g.counts[k] = g.counts[k].saturating_add(1);
                if k >= 1 {
                    g.non_perfect_events.push((hit_time, k as u8));
                }
            }
            if diff_s.is_nan() {
                continue;
            }
            let diff_ms = (diff_s * 1000.0) as f32;
            if kind <= 2 {
                if diff_s < 0.0 {
                    g.early_kind[k] = g.early_kind[k].saturating_add(1);
                } else if diff_s > 0.0 {
                    g.late_kind[k] = g.late_kind[k].saturating_add(1);
                }
                g.err_sum_ms += diff_ms as f64;
                g.err_sq_sum_ms += (diff_ms as f64) * (diff_ms as f64);
                g.err_samples += 1;
                let bin = (((ms_to_norm(diff_ms) + 1.0) * 0.5) * 32.0)
                    .floor()
                    .clamp(0.0, 31.0) as usize;
                g.err_hist[bin] = g.err_hist[bin].saturating_add(1);
                let bin_fine = (((ms_to_norm(diff_ms) + 1.0) * 0.5) * 96.0)
                    .floor()
                    .clamp(0.0, 95.0) as usize;
                g.err_hist_fine.0[bin_fine] = g.err_hist_fine.0[bin_fine].saturating_add(1);
            }
            g.marks.push_back(TrackJudgeMark {
                time: hit_time,
                kind,
                diff_ms,
            });
            while g.marks.len() > 600 {
                g.marks.pop_front();
            }
        }
    }
}

/// judgements entries: (hit_time, kind, diff_seconds_or_NaN, is_hold_head_only, lane)
pub fn push_frame(chart_time: f64, game_score: u32, _touches: &[(f32, f32)], judgements: &[(f64, u8, f64, bool, u8)]) {
    if !is_active() {
        return;
    }
    let now = Instant::now();
    if let Ok(mut g) = state_lock().lock() {
        if !g.active {
            return;
        }
        g.chart_time = chart_time;
        g.game_score = game_score;
        g.flashes.retain(|f| now.duration_since(f.born).as_millis() < 240);
        for &(hit_time, kind, diff_s, is_hold_head_only, lane) in judgements {
            let k = (kind as usize).min(3);
            if !is_hold_head_only {
                g.counts[k] = g.counts[k].saturating_add(1);
                if k >= 1 {
                    g.non_perfect_events.push((hit_time, k as u8));
                }
            }
            if kind <= 2 {
                g.flashes.push(HitFlash {
                    lane: lane.min(3),
                    kind,
                    born: now,
                });
            }
            if diff_s.is_nan() {
                continue;
            }
            let diff_ms = (diff_s * 1000.0) as f32;
            // Track exact Early/Late for Perfect (0), Good (1), Bad (2) matching JudgeInner!
            if kind <= 2 {
                if diff_s < 0.0 {
                    g.early_kind[k] = g.early_kind[k].saturating_add(1);
                } else if diff_s > 0.0 {
                    g.late_kind[k] = g.late_kind[k].saturating_add(1);
                }
                g.err_sum_ms += diff_ms as f64;
                g.err_sq_sum_ms += (diff_ms as f64) * (diff_ms as f64);
                g.err_samples += 1;
                let bin = (((ms_to_norm(diff_ms) + 1.0) * 0.5) * 32.0)
                    .floor()
                    .clamp(0.0, 31.0) as usize;
                g.err_hist[bin] = g.err_hist[bin].saturating_add(1);
                let bin_fine = (((ms_to_norm(diff_ms) + 1.0) * 0.5) * 96.0)
                    .floor()
                    .clamp(0.0, 95.0) as usize;
                g.err_hist_fine.0[bin_fine] = g.err_hist_fine.0[bin_fine].saturating_add(1);
            }
            g.marks.push_back(TrackJudgeMark {
                time: hit_time,
                kind,
                diff_ms,
            });
            while g.marks.len() > 600 {
                g.marks.pop_front();
            }
        }
    }
}

pub fn start_offscreen_worker() {
    #[cfg(windows)]
    win32_window::ensure_lyricify_resizer();
    if OFFSCREEN_WORKER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-plt-offscreen".to_string())
        .spawn(plt_render::run_offscreen_worker);
}

#[cfg(not(windows))]
pub fn open_window() {}

#[cfg(windows)]
pub fn open_window() {
    win32_window::ensure_lyricify_resizer();
    if !WINDOW_OPEN.swap(true, Ordering::SeqCst) {
        let _ = std::thread::Builder::new()
            .name("philive-tap".to_string())
            .spawn(win32_window::run_window);
    }
}

#[cfg(not(windows))]
pub fn toggle_window() {}

#[cfg(windows)]
pub fn toggle_window() {
    if WINDOW_OPEN.load(Ordering::SeqCst) {
        WINDOW_OPEN.store(false, Ordering::SeqCst);
        return;
    }
    open_window();
}

