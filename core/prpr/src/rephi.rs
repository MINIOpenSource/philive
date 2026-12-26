use crate::{
    config::{Config, Mods},
    core::{BadNote, NoteKind, Vector},
    ext::{poll_future, semi_white, LocalTask},
    fs,
    info::ChartInfo,
    judge::{JudgeStatus, Judgement},
    mirror::{decode_fast_frame, GameSyncEvent, MirrorJudgeEvent},
    scene::{GameMode, GameScene, LoadingScene, NextScene, Scene},
    time::TimeManager,
    ui::{RectButton, Ui},
};
use anyhow::{anyhow, Context, Result};
#[cfg(not(target_arch = "wasm32"))]
use chrono::Local;
use macroquad::prelude::*;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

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
    pub summary: RephiStats,
    #[serde(default)]
    pub judgements: Vec<RephiJudgeRecord>,
    #[serde(default)]
    pub touches: Vec<RephiTouchFrame>,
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
    H265,
    Av1,
}

impl Default for VideoCodec {
    fn default() -> Self {
        Self::H265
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
    pub exit_on_finish: bool,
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

static OFFLINE_RENDER_CFG: OnceCell<Mutex<Option<OfflineRenderConfig>>> = OnceCell::new();
static OFFLINE_HUD_ACTIVE: OnceCell<Mutex<Option<OfflineHudFlags>>> = OnceCell::new();
static OFFLINE_RENDERING: AtomicBool = AtomicBool::new(false);
static IN_OFFLINE_SETUP: AtomicBool = AtomicBool::new(false);
static OFFLINE_ABORT_REQ: AtomicBool = AtomicBool::new(false);
static OFFLINE_PROGRESS: OnceCell<Mutex<OfflineRenderProgress>> = OnceCell::new();

pub fn offline_render_progress() -> OfflineRenderProgress {
    OFFLINE_PROGRESS
        .get_or_init(|| Mutex::new(OfflineRenderProgress::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn update_offline_progress(f: impl FnOnce(&mut OfflineRenderProgress)) {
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

fn take_abort_offline_render() -> bool {
    OFFLINE_ABORT_REQ.swap(false, Ordering::SeqCst)
}

pub fn is_offline_rendering() -> bool {
    OFFLINE_RENDERING.load(Ordering::Relaxed)
}

pub fn is_offline_ui_active() -> bool {
    is_offline_rendering() || IN_OFFLINE_SETUP.load(Ordering::Relaxed)
}

pub fn offline_hud_flags() -> Option<OfflineHudFlags> {
    OFFLINE_HUD_ACTIVE
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| *g))
}

fn set_offline_hud_flags(flags: Option<OfflineHudFlags>) {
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

pub fn replays_dir_path() -> PathBuf {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")))]
    {
        crate::embedded_assets::desktop_app_dir("server").join("replays")
    }
    #[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32"))]
    {
        PathBuf::from("replays")
    }
}

pub fn list_recent_rephis() -> Vec<PathBuf> {
    let dir = replays_dir_path();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("rephi")).unwrap_or(false) {
                let mtime = e.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, p))
            } else {
                None
            }
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, p)| p).collect()
}

pub fn default_output_path_for(rephi_path: &Path, width: u32, height: u32, fps: u32) -> PathBuf {
    let stem = rephi_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("philive_render");
    let dir = rephi_path.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!("{stem}_{width}x{height}_{fps}fps.mp4"))
}

fn find_cached_chart_by_hash_or_name(chart_hash: &str, chart_name: &str) -> Option<PathBuf> {
    if !chart_hash.trim().is_empty() {
        if let Some(dir) = crate::mirror::mirror_chart_cache_dir_for_hash(chart_hash) {
            return Some(dir);
        }
    }
    let norm_name = chart_name.trim().to_ascii_lowercase();
    if norm_name.is_empty() {
        return None;
    }
    let cache_root = crate::embedded_assets::desktop_app_dir("server")
        .join("cache")
        .join("charts");
    let Ok(rd) = std::fs::read_dir(cache_root) else {
        return None;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let info_yml = p.join("info.yml");
        if let Ok(s) = std::fs::read_to_string(&info_yml) {
            if let Ok(info) = serde_yaml::from_str::<ChartInfo>(&s) {
                if info.name.trim().to_ascii_lowercase() == norm_name {
                    return Some(p);
                }
            }
        }
        let info_txt = p.join("info.txt");
        if let Ok(s) = std::fs::read_to_string(&info_txt) {
            for line in s.lines() {
                if let Some(rest) = line.strip_prefix("Name:") {
                    if rest.trim().to_ascii_lowercase() == norm_name {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn extract_rephi_metadata_from_frames(
    raw_frames: &[Vec<u8>],
) -> (f64, RephiStats, Vec<RephiJudgeRecord>, Vec<RephiTouchFrame>) {
    let mut duration = 0.0f64;
    let mut stats = RephiStats::default();
    let mut judgements = Vec::new();
    let mut touches = Vec::new();
    let mut last_paused = false;

    for raw in raw_frames {
        let Some(GameSyncEvent::Frame {
            res_time,
            paused,
            touches: frame_touches,
            judgements: frame_judges,
            ..
        }) = decode_fast_frame(raw)
        else {
            continue;
        };
        stats.total_frames += 1;
        if res_time.is_finite() && res_time > duration {
            duration = res_time;
        }
        for j in frame_judges {
            match j {
                MirrorJudgeEvent::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect,
                } => {
                    stats.hold_starts += 1;
                    judgements.push(RephiJudgeRecord::HoldStart {
                        time,
                        line_id,
                        note_id,
                        perfect,
                    });
                }
                MirrorJudgeEvent::Judged {
                    time,
                    line_id,
                    note_id,
                    kind,
                    diff,
                } => {
                    match kind {
                        0 => stats.perfect += 1,
                        1 => stats.good += 1,
                        2 => stats.bad += 1,
                        _ => stats.miss += 1,
                    }
                    judgements.push(RephiJudgeRecord::Judged {
                        time,
                        line_id,
                        note_id,
                        kind,
                        diff,
                    });
                }
            }
        }
        if !frame_touches.is_empty() || paused != last_paused {
            if !frame_touches.is_empty() {
                stats.touch_frames += 1;
                stats.total_touches += frame_touches.len() as u32;
            }
            touches.push(RephiTouchFrame {
                time: res_time,
                paused,
                points: frame_touches.into_iter().map(|(x, y)| [x, y]).collect(),
            });
            last_paused = paused;
        }
    }
    (duration, stats, judgements, touches)
}

pub fn save_rephi(
    _chart_dir: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
) -> Result<PathBuf> {
    let replays_dir = replays_dir_path();
    std::fs::create_dir_all(&replays_dir)?;
    #[cfg(not(target_arch = "wasm32"))]
    let ts = Local::now().format("%Y%m%d_%H%M%S").to_string();
    #[cfg(target_arch = "wasm32")]
    let ts = "wasm".to_string();
    let safe_name: String = info
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    let out_path = replays_dir.join(format!("{ts}_{safe_name}.rephi"));
    save_rephi_to_path(&out_path, chart_hash, info, config, raw_frames)?;
    Ok(out_path)
}

/// Saves a v2 `.rephi` archive:
/// - Stores ALL judgements and touch frames inside `manifest.json`
/// - References the chart by `chart_hash` + `chart_name` instead of embedding chart files
/// - Also stores compressed `replay.bin` for exact frame-accurate offline rendering
pub fn save_rephi_to_path(
    out_path: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
) -> Result<()> {
    let file = File::create(out_path)?;
    let mut zip = ZipWriter::new(file);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let (duration, summary, judgements, touches) = extract_rephi_metadata_from_frames(raw_frames);

    let manifest = RephiManifest {
        version: 2,
        chart_hash: chart_hash.to_string(),
        chart_name: info.name.clone(),
        #[cfg(not(target_arch = "wasm32"))]
        recorded_at: Local::now().to_rfc3339(),
        #[cfg(target_arch = "wasm32")]
        recorded_at: String::new(),
        info: info.clone(),
        config: config.clone(),
        duration,
        summary,
        judgements,
        touches,
    };
    zip.start_file("manifest.json", deflated)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;

    zip.start_file("replay.bin", deflated)?;
    for frame in raw_frames {
        let len = frame.len() as u32;
        zip.write_all(&len.to_le_bytes())?;
        zip.write_all(frame)?;
    }

    zip.finish()?;
    Ok(())
}

pub fn inspect_rephi_manifest(path: &Path) -> Result<RephiInspectInfo> {
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;
    let mut manifest: RephiManifest = {
        let mut f = zip.by_name("manifest.json").context("missing manifest.json in .rephi")?;
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    let mut has_embedded_chart = false;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.name().starts_with("chart/") && !entry.name().ends_with('/') {
                has_embedded_chart = true;
                break;
            }
        }
    }
    // Backfill duration & summary from replay.bin for legacy v1 .rephi files
    if manifest.summary.total_frames == 0 {
        if let Ok(mut f) = zip.by_name("replay.bin") {
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() {
                let mut raw_frames = Vec::new();
                let mut off = 0usize;
                while off + 4 <= buf.len() {
                    let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                    off += 4;
                    if off + len > buf.len() {
                        break;
                    }
                    raw_frames.push(buf[off..off + len].to_vec());
                    off += len;
                }
                let (dur, stats, _, _) = extract_rephi_metadata_from_frames(&raw_frames);
                manifest.duration = dur;
                manifest.summary = stats;
            }
        }
    }
    let cache_hit =
        find_cached_chart_by_hash_or_name(&manifest.chart_hash, &manifest.chart_name).is_some();
    Ok(RephiInspectInfo {
        path: path.to_path_buf(),
        version: manifest.version,
        chart_hash: manifest.chart_hash,
        chart_name: manifest.chart_name,
        chart_level: manifest.info.level,
        recorded_at: manifest.recorded_at,
        duration: manifest.duration,
        summary: manifest.summary,
        cache_hit,
        has_embedded_chart,
    })
}

fn events_from_manifest(manifest: &RephiManifest) -> Vec<GameSyncEvent> {
    // Reconstruct timeline from manifest.judgements + manifest.touches if replay.bin is absent
    let mut timeline: Vec<(f64, bool, Vec<(f32, f32)>, Vec<MirrorJudgeEvent>)> = Vec::new();
    for tf in &manifest.touches {
        timeline.push((
            tf.time,
            tf.paused,
            tf.points.iter().map(|p| (p[0], p[1])).collect(),
            Vec::new(),
        ));
    }
    for jr in &manifest.judgements {
        let (t, ev) = match *jr {
            RephiJudgeRecord::HoldStart {
                time,
                line_id,
                note_id,
                perfect,
            } => (
                time,
                MirrorJudgeEvent::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect,
                },
            ),
            RephiJudgeRecord::Judged {
                time,
                line_id,
                note_id,
                kind,
                diff,
            } => (
                time,
                MirrorJudgeEvent::Judged {
                    time,
                    line_id,
                    note_id,
                    kind,
                    diff,
                },
            ),
        };
        timeline.push((t, false, Vec::new(), vec![ev]));
    }
    timeline.sort_by(|a, b| a.0.total_cmp(&b.0));
    timeline
        .into_iter()
        .map(|(t, paused, touches, judgements)| GameSyncEvent::Frame {
            state_phase: 1,
            tm_now: t,
            res_time: t,
            paused,
            touches,
            judgements,
        })
        .collect()
}

const MAX_REPHI_JSON_BYTES: u64 = 32 * 1024 * 1024;
const MAX_REPHI_BIN_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CHART_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_CHART_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn sanitize_chart_hash_dir_name(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(128)
        .collect();
    if clean.is_empty() {
        "unknown_chart".to_string()
    } else {
        clean
    }
}

fn copy_capped<R: Read, W: Write>(reader: R, writer: &mut W, max_bytes: u64) -> Result<u64> {
    let mut limited = reader.take(max_bytes + 1);
    let written = std::io::copy(&mut limited, writer)?;
    if written > max_bytes {
        anyhow::bail!("archive entry exceeds size limit ({max_bytes} bytes)");
    }
    Ok(written)
}

fn extract_chart_zip_to(zip_path: &Path, dst_dir: &Path) -> Result<()> {
    let file = File::open(zip_path).with_context(|| format!("cannot open chart {}", zip_path.display()))?;
    let mut zip = ZipArchive::new(file)?;
    if zip.len() > 4096 {
        anyhow::bail!("chart archive contains too many entries ({})", zip.len());
    }
    let _ = std::fs::remove_dir_all(dst_dir);
    std::fs::create_dir_all(dst_dir)?;
    let mut total_written = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        if entry.is_dir() {
            std::fs::create_dir_all(dst_dir.join(&enclosed))?;
            continue;
        }
        let out = dst_dir.join(&enclosed);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut dst = File::create(&out)?;
        total_written = total_written.saturating_add(copy_capped(entry, &mut dst, MAX_CHART_ENTRY_BYTES)?);
        if total_written > MAX_CHART_TOTAL_BYTES {
            anyhow::bail!("chart archive total uncompressed size exceeds limit");
        }
    }
    Ok(())
}

fn load_rephi(
    path: &Path,
    chart_override: Option<&Path>,
) -> Result<(RephiManifest, Vec<GameSyncEvent>, PathBuf)> {
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;

    let manifest: RephiManifest = {
        let f = zip.by_name("manifest.json").context("missing manifest.json in .rephi")?;
        let mut s = String::new();
        f.take(MAX_REPHI_JSON_BYTES + 1).read_to_string(&mut s)?;
        if s.len() as u64 > MAX_REPHI_JSON_BYTES {
            anyhow::bail!("manifest.json exceeds maximum allowed size");
        }
        serde_json::from_str(&s)?
    };
    let safe_hash = sanitize_chart_hash_dir_name(&manifest.chart_hash);

    let mut events = Vec::new();
    if let Ok(f) = zip.by_name("replay.bin") {
        let mut buf = Vec::new();
        f.take(MAX_REPHI_BIN_BYTES + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_REPHI_BIN_BYTES {
            anyhow::bail!("replay.bin exceeds maximum allowed size");
        }
        let mut off = 0usize;
        while off + 4 <= buf.len() {
            let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
            off += 4;
            if off + len > buf.len() {
                break;
            }
            if let Some(ev) = decode_fast_frame(&buf[off..off + len]) {
                events.push(ev);
            }
            off += len;
        }
    }
    if events.is_empty() && (!manifest.judgements.is_empty() || !manifest.touches.is_empty()) {
        events = events_from_manifest(&manifest);
    }

    // 1. Explicit user chart override (.pez / .zip or directory)
    if let Some(ov) = chart_override {
        if ov.is_dir() {
            return Ok((manifest, events, ov.to_path_buf()));
        }
        if ov.is_file() {
            let work_dir = crate::embedded_assets::desktop_app_dir("server")
                .join("cache")
                .join("rephi_work")
                .join(&safe_hash);
            extract_chart_zip_to(ov, &work_dir)?;
            return Ok((manifest, events, work_dir));
        }
    }

    // 2. Resolve by chart_hash (primary) or chart_name in local mirror chart cache
    if let Some(cached_dir) =
        find_cached_chart_by_hash_or_name(&safe_hash, &manifest.chart_name)
    {
        return Ok((manifest, events, cached_dir));
    }

    // 3. Legacy v1 fallback: extract embedded chart/ entries if present (Zip-Slip & size guarded)
    let mut has_embedded = false;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.enclosed_name().is_some_and(|p| p.starts_with("chart")) && !entry.is_dir() {
                has_embedded = true;
                break;
            }
        }
    }
    if has_embedded {
        if zip.len() > 4096 {
            anyhow::bail!(".rephi archive contains too many entries ({})", zip.len());
        }
        let work_dir = crate::embedded_assets::desktop_app_dir("server")
            .join("cache")
            .join("rephi_work")
            .join(&safe_hash);
        let _ = std::fs::remove_dir_all(&work_dir);
        std::fs::create_dir_all(&work_dir)?;
        let mut total_written = 0u64;
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let Ok(rel) = enclosed.strip_prefix("chart") else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let out = work_dir.join(rel);
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut dst = File::create(&out)?;
            total_written = total_written.saturating_add(copy_capped(entry, &mut dst, MAX_CHART_ENTRY_BYTES)?);
            if total_written > MAX_CHART_TOTAL_BYTES {
                anyhow::bail!(".rephi embedded chart size exceeds limit");
            }
        }
        return Ok((manifest, events, work_dir));
    }

    let short_hash: String = manifest.chart_hash.chars().take(10).collect();
    Err(anyhow!(
        "未在本地缓存中找到谱面「{}」(hash: {})，请在离线渲染面板选择对应的 .pez/.zip 谱面文件",
        manifest.chart_name,
        short_hash
    ))
}

pub struct OfflineRenderScene {
    cfg: OfflineRenderConfig,
    manifest: Option<RephiManifest>,
    work_dir: Option<PathBuf>,
    events: Vec<GameSyncEvent>,
    event_cursor: usize,
    load_task: LocalTask<Result<GameScene>>,
    game_scene: Option<GameScene>,
    sim_time: Arc<Mutex<f64>>,
    sim_tm: TimeManager,
    render_target: Option<RenderTarget>,
    render_size: (u32, u32),
    flip_target: Option<RenderTarget>,
    ffmpeg_tx: Option<SyncSender<Vec<u8>>>,
    ffmpeg_thread: Option<JoinHandle<()>>,
    encoder_name: String,
    frame_idx: u64,
    total_frames: u64,
    play_time: f64,
    pause_hold_remaining: u64,
    render_started_at: Option<Instant>,
    last_log_at: Instant,
    finished: bool,
    status_text: String,
    btn_back: RectButton,
    btn_abort: RectButton,
    pop_requested: bool,
}

impl Drop for OfflineRenderScene {
    fn drop(&mut self) {
        OFFLINE_RENDERING.store(false, Ordering::Relaxed);
        set_offline_hud_flags(None);
        self.finish_ffmpeg();
    }
}

fn write_wav_stereo_16(path: &Path, frames: &[sasa::Frame], sample_rate: u32) -> Result<()> {
    let num_samples = frames.len() * 2;
    let data_bytes = (num_samples * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&2u16.to_le_bytes()); // stereo
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for f in frames {
        let l = (f.0.clamp(-1.0, 1.0) * 32767.0) as i16;
        let r = (f.1.clamp(-1.0, 1.0) * 32767.0) as i16;
        buf.extend_from_slice(&l.to_le_bytes());
        buf.extend_from_slice(&r.to_le_bytes());
    }
    std::fs::write(path, &buf)?;
    Ok(())
}

fn load_sfx_resampled(asset_name: &str, target_sr: u32) -> Option<Vec<sasa::Frame>> {
    let bytes = crate::embedded_assets::read_asset(asset_name)?;
    let (frames, sr) = sasa::AudioClip::decode(bytes).ok()?;
    if frames.is_empty() {
        return None;
    }
    if sr == target_sr {
        return Some(frames);
    }
    let ratio = sr as f64 / target_sr as f64;
    let out_len = ((frames.len() as f64) / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * ratio;
        let idx = src as usize;
        if idx + 1 < frames.len() {
            let frac = (src - idx as f64) as f32;
            out.push(frames[idx].interpolate(&frames[idx + 1], frac));
        } else if idx < frames.len() {
            out.push(frames[idx]);
        }
    }
    Some(out)
}

fn mix_offline_audio(
    work_dir: &Path,
    music_path: &Path,
    gs: &GameScene,
    events: &[GameSyncEvent],
) -> Result<(PathBuf, u32)> {
    let bytes = std::fs::read(music_path)?;
    let (mut mix, sr) = sasa::AudioClip::decode(bytes)?;
    let sfx_click = load_sfx_resampled("click.ogg", sr);
    let sfx_drag = load_sfx_resampled("drag.ogg", sr);
    let sfx_flick = load_sfx_resampled("flick.ogg", sr);
    let chart_offset = gs.chart.offset as f64;

    let sfx_gain = 0.72f32;
    let mut overlay = |at_sec: f64, sfx: &Option<Vec<sasa::Frame>>| {
        let Some(clip) = sfx.as_ref() else {
            return;
        };
        let music_sec = at_sec + chart_offset;
        if music_sec < 0.0 {
            return;
        }
        let start = (music_sec * sr as f64).round() as usize;
        let needed = start + clip.len();
        if needed > mix.len() {
            mix.resize(needed, sasa::Frame(0.0, 0.0));
        }
        for (i, &sf) in clip.iter().enumerate() {
            mix[start + i].0 += sf.0 * sfx_gain;
            mix[start + i].1 += sf.1 * sfx_gain;
        }
    };

    for ev in events {
        if let GameSyncEvent::Frame { judgements, .. } = ev {
            for j in judgements {
                match *j {
                    MirrorJudgeEvent::HoldStart { time, .. } => {
                        overlay(time, &sfx_click);
                    }
                    MirrorJudgeEvent::Judged {
                        time,
                        line_id,
                        note_id,
                        kind,
                        ..
                    } => {
                        if kind <= 1 {
                            let sfx = gs
                                .chart
                                .lines
                                .get(line_id as usize)
                                .and_then(|l| l.notes.get(note_id as usize))
                                .map(|n| match n.kind {
                                    NoteKind::Drag => &sfx_drag,
                                    NoteKind::Flick => &sfx_flick,
                                    _ => &sfx_click,
                                })
                                .unwrap_or(&sfx_click);
                            overlay(time, sfx);
                        }
                    }
                }
            }
        }
    }

    let out_wav = work_dir.join("mixed_audio.wav");
    write_wav_stereo_16(&out_wav, &mix, sr)?;
    Ok((out_wav, sr))
}

fn has_ffmpeg_encoder(ffmpeg_bin: &Path, name: &str) -> bool {
    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.args(["-hide_banner", "-encoders"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(name))
        .unwrap_or(false)
}

impl OfflineRenderScene {
    pub fn new(cfg: OfflineRenderConfig) -> Self {
        let sim_time = Arc::new(Mutex::new(0.0f64));
        let st_clone = Arc::clone(&sim_time);
        let sim_tm = TimeManager::manual(Box::new(move || *st_clone.lock().unwrap()));

        let mut scene = Self {
            cfg: cfg.clone(),
            manifest: None,
            work_dir: None,
            events: Vec::new(),
            event_cursor: 0,
            load_task: None,
            game_scene: None,
            sim_time,
            sim_tm,
            render_target: None,
            render_size: (cfg.width, cfg.height),
            flip_target: None,
            ffmpeg_tx: None,
            ffmpeg_thread: None,
            encoder_name: String::new(),
            frame_idx: 0,
            total_frames: 1,
            play_time: 0.0,
            pause_hold_remaining: 0,
            render_started_at: None,
            last_log_at: Instant::now(),
            finished: false,
            status_text: format!("正在解包回放文件: {}", cfg.rephi_path.display()),
            btn_back: RectButton::new(),
            btn_abort: RectButton::new(),
            pop_requested: false,
        };
        OFFLINE_ABORT_REQ.store(false, Ordering::SeqCst);
        OFFLINE_RENDERING.store(true, Ordering::Relaxed);
        set_offline_hud_flags(Some(cfg.hud));
        update_offline_progress(|p| {
            p.active = true;
            p.frame_idx = 0;
            p.total_frames = 1;
            p.encoder.clear();
            p.status = "正在加载谱面资源...".to_string();
            p.output_path = Some(cfg.output_path.clone());
            p.last_error = None;
        });

        match load_rephi(&cfg.rephi_path, cfg.chart_override.as_deref()) {
            Ok((manifest, events, work_dir)) => {
                let max_t = events
                    .iter()
                    .filter_map(|e| match e {
                        GameSyncEvent::Frame { res_time, .. } => Some(*res_time),
                        _ => None,
                    })
                    .fold(0.0f64, f64::max);
                let paused_frames_extra = if cfg.skip_pause {
                    0u64
                } else {
                    let paused_ev_count = events
                        .iter()
                        .filter(|e| matches!(e, GameSyncEvent::Frame { paused: true, .. }))
                        .count() as u64;
                    (paused_ev_count * cfg.fps as u64) / 60
                };
                scene.total_frames = ((max_t + 2.0) * cfg.fps as f64).ceil().max(1.0) as u64
                    + paused_frames_extra;
                let mut render_config = manifest.config.clone();
                render_config.interactive = false;
                render_config.volume_music = 0.0;
                render_config.volume_sfx = 0.0;
                render_config.res_pack_path = None;
                render_config.offset = 0.0;
                if cfg.no_shader {
                    render_config.mods.insert(Mods::NO_SHADER);
                    render_config.disable_effect = true;
                }
                if cfg.disable_ap_fc {
                    render_config.ap_fc_indicator = false;
                }
                if cfg.flip_x {
                    render_config.mods.insert(Mods::FLIP_X);
                }
                if cfg.fade_out {
                    render_config.mods.remove(Mods::FADE_IN);
                    render_config.mods.insert(Mods::FADE_OUT);
                }
                if cfg.fade_in {
                    render_config.mods.remove(Mods::FADE_OUT);
                    render_config.mods.insert(Mods::FADE_IN);
                }
                if cfg.nightcore {
                    render_config.mods.insert(Mods::NIGHTCORE);
                }
                if cfg.rainbow {
                    render_config.mods.insert(Mods::RAINBOW);
                }
                let info = manifest.info.clone();
                let dir_clone = work_dir.clone();
                scene.manifest = Some(manifest);
                scene.events = events;
                scene.work_dir = Some(work_dir);
                scene.status_text = "正在加载谱面资源...".to_string();
                scene.load_task = Some(Box::pin(async move {
                    let fs = fs::fs_from_file(&dir_clone)?;
                    let loading = LoadingScene::new(
                        GameMode::View,
                        info,
                        render_config,
                        fs,
                        None,
                        None,
                        None,
                        None,
                        None,
                    )
                    .await?;
                    loading.load_task.unwrap().await
                }));
            }
            Err(err) => {
                let msg = format!("加载 .rephi 失败: {err}");
                scene.status_text = msg.clone();
                scene.finished = true;
                OFFLINE_RENDERING.store(false, Ordering::Relaxed);
                set_offline_hud_flags(None);
                update_offline_progress(|p| {
                    p.active = false;
                    p.status = msg.clone();
                    p.last_error = Some(msg.clone());
                });
                crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Warn);
                if !cfg.exit_on_finish {
                    scene.pop_requested = true;
                }
            }
        }
        scene
    }

    fn finish_ffmpeg(&mut self) {
        self.ffmpeg_tx.take();
        if let Some(handle) = self.ffmpeg_thread.take() {
            let _ = handle.join();
        }
    }

    fn spawn_ffmpeg(&mut self, mixed_wav: Option<(&Path, u32)>) -> Result<()> {
        let manifest = self.manifest.as_ref().ok_or_else(|| anyhow!("no manifest"))?;
        let work_dir = self.work_dir.as_ref().ok_or_else(|| anyhow!("no work_dir"))?;
        let music_path = work_dir.join(&manifest.info.music);
        let audio_input = mixed_wav
            .filter(|(p, _)| p.exists())
            .map(|(p, sr)| (p.to_path_buf(), Some(sr)))
            .or_else(|| music_path.exists().then_some((music_path, None)));
        let size_arg = format!("{}x{}", self.cfg.width, self.cfg.height);
        let fps_arg = self.cfg.fps.to_string();

        let ffmpeg_bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe")))
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("ffmpeg"));

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "warning",
            "-nostats",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &size_arg,
            "-r",
            &fps_arg,
            "-i",
            "-",
        ]);
        if let Some((audio_p, _)) = &audio_input {
            cmd.args(["-i", &audio_p.to_string_lossy()]);
            cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        match self.cfg.codec {
            VideoCodec::Av1 => {
                if has_ffmpeg_encoder(&ffmpeg_bin, "av1_nvenc") {
                    self.encoder_name = "AV1 NVENC".to_string();
                    cmd.args([
                        "-c:v",
                        "av1_nvenc",
                        "-preset",
                        "p4",
                        "-rc",
                        "vbr",
                        "-cq",
                        "22",
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                } else if has_ffmpeg_encoder(&ffmpeg_bin, "libsvtav1") {
                    self.encoder_name = "AV1 SVT".to_string();
                    cmd.args([
                        "-c:v",
                        "libsvtav1",
                        "-preset",
                        "8",
                        "-crf",
                        "24",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                } else {
                    self.encoder_name = "H.265 Fallback".to_string();
                    cmd.args(["-c:v", "libx265", "-preset", "fast", "-crf", "18", "-pix_fmt", "yuv420p", "-tag:v", "hvc1"]);
                }
            }
            VideoCodec::H265 => {
                if has_ffmpeg_encoder(&ffmpeg_bin, "hevc_nvenc") {
                    self.encoder_name = "H.265 NVENC".to_string();
                    cmd.args([
                        "-c:v",
                        "hevc_nvenc",
                        "-preset",
                        "p2",
                        "-rc",
                        "vbr",
                        "-cq",
                        "18",
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        "yuv420p",
                        "-tag:v",
                        "hvc1",
                    ]);
                } else {
                    self.encoder_name = "H.265 CPU".to_string();
                    cmd.args([
                        "-c:v",
                        "libx265",
                        "-pix_fmt",
                        "yuv420p",
                        "-crf",
                        "18",
                        "-preset",
                        "veryfast",
                        "-tag:v",
                        "hvc1",
                    ]);
                }
            }
        }
        if let Some((_, sr_opt)) = &audio_input {
            cmd.args(["-c:a", "aac", "-b:a", "320k"]);
            if let Some(sr) = sr_opt {
                cmd.args(["-ar", &sr.to_string()]);
            }
        }
        cmd.args([
            "-shortest",
            &self.cfg.output_path.to_string_lossy(),
        ]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let mut child: Child = cmd
            .spawn()
            .context("无法启动 ffmpeg，请确认 ffmpeg 已加入系统 PATH")?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("failed to open ffmpeg stdin"))?;

        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(16);
        let handle = thread::Builder::new()
            .name("philive-ffmpeg-writer".to_string())
            .spawn(move || {
                while let Ok(bytes) = rx.recv() {
                    if stdin.write_all(&bytes).is_err() {
                        break;
                    }
                }
                drop(stdin);
                let _ = child.wait();
            })?;
        self.ffmpeg_tx = Some(tx);
        self.ffmpeg_thread = Some(handle);
        self.render_started_at = Some(Instant::now());
        self.last_log_at = Instant::now();
        Ok(())
    }
}

fn apply_offline_judgement(scene: &mut GameScene, jev: &MirrorJudgeEvent) {
    match *jev {
        MirrorJudgeEvent::HoldStart {
            time: jt,
            line_id,
            note_id,
            perfect,
        } => {
            if let Some(line) = scene.chart.lines.get_mut(line_id as usize) {
                if let Some(note) = line.notes.get_mut(note_id as usize) {
                    note.judge = JudgeStatus::Hold(perfect, jt, 0.0, false, f64::INFINITY);
                }
            }
        }
        MirrorJudgeEvent::Judged {
            time: jt,
            line_id,
            note_id,
            kind,
            diff,
        } => {
            let tj = MirrorJudgeEvent::to_judgement(kind);
            if (line_id as usize) < scene.chart.lines.len()
                && (note_id as usize) < scene.chart.lines[line_id as usize].notes.len()
            {
                {
                    let line = &mut scene.chart.lines[line_id as usize];
                    line.object.set_time(jt);
                    let note = &mut line.notes[note_id as usize];
                    note.object.set_time(jt);
                    note.judge = JudgeStatus::Judged;
                }
                let line = &scene.chart.lines[line_id as usize];
                let note = &line.notes[note_id as usize];
                let is_hold = matches!(note.kind, NoteKind::Hold { .. });
                let line_tr = line.now_transform(&scene.res, &scene.chart.lines);
                scene.judge.commit(jt, tj, line_id, note_id, diff);
                match tj {
                    Judgement::Perfect => {
                        let rot = note.rotation(line);
                        let color = note
                            .fx_color
                            .unwrap_or_else(|| scene.res.res_pack.info.fx_perfect());
                        let model = line_tr * note.object.now(&scene.res);
                        scene.res.with_model(model, |res| res.emit_at_origin(rot, color));
                    }
                    Judgement::Good => {
                        let rot = note.rotation(line);
                        let color = note
                            .fx_color
                            .unwrap_or_else(|| scene.res.res_pack.info.fx_good());
                        let model = line_tr * note.object.now(&scene.res);
                        scene.res.with_model(model, |res| res.emit_at_origin(rot, color));
                    }
                    Judgement::Bad => {
                        if !is_hold {
                            let mut mat = line_tr;
                            if !note.above {
                                mat.append_nonuniform_scaling_mut(&Vector::new(1., -1.));
                            }
                            let incline_sin = line
                                .incline
                                .now_opt()
                                .map(|it| it.to_radians().sin())
                                .unwrap_or_default();
                            mat *= note.now_transform(
                                &scene.res,
                                &line.ctrl_obj.borrow_mut(),
                                ((note.height - line.height.now() as f64)
                                    / scene.res.aspect_ratio as f64
                                    * note.speed)
                                    as f32,
                                incline_sin,
                            );
                            scene.bad_notes.push(BadNote {
                                time: jt,
                                kind: note.kind.clone(),
                                matrix: mat,
                            });
                        }
                    }
                    Judgement::Miss => {}
                }
            }
        }
    }
}

impl Scene for OfflineRenderScene {
    fn touch(&mut self, _tm: &mut TimeManager, touch: &Touch) -> Result<bool> {
        if self.finished && self.btn_back.touch(touch) {
            self.pop_requested = true;
            return Ok(true);
        }
        if !self.finished && self.btn_abort.touch(touch) {
            self.finished = true;
            self.finish_ffmpeg();
            OFFLINE_RENDERING.store(false, Ordering::Relaxed);
            set_offline_hud_flags(None);
            self.status_text = "离线渲染已手动中断".to_string();
            self.pop_requested = true;
            return Ok(true);
        }
        Ok(true)
    }

    fn update(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if !self.finished && (is_key_pressed(KeyCode::Escape) || take_abort_offline_render()) {
            self.finished = true;
            self.finish_ffmpeg();
            OFFLINE_RENDERING.store(false, Ordering::Relaxed);
            set_offline_hud_flags(None);
            update_offline_progress(|p| {
                p.active = false;
                p.status = "离线渲染已中止".to_string();
            });
            crate::mirror::push_director_toast("离线渲染已中止", crate::mirror::ToastKind::Info);
            self.pop_requested = true;
            return Ok(());
        }
        if let Some(task) = &mut self.load_task {
            if let Some(res) = poll_future(task.as_mut()) {
                self.load_task = None;
                match res {
                    Ok(mut gs) => {
                        // Default 2x supersampling (capped at 8K to prevent GPU OOM)
                        let ss_w = self.cfg.width.saturating_mul(2).min(7680);
                        let ss_h = self.cfg.height.saturating_mul(2).min(4320);
                        let rt = render_target(ss_w, ss_h);
                        rt.texture.set_filter(FilterMode::Linear);
                        let flip_rt = render_target(self.cfg.width, self.cfg.height);
                        flip_rt.texture.set_filter(FilterMode::Linear);
                        gs.enter(&mut self.sim_tm, Some(rt.clone()))?;
                        // Never block mouse clicks on OfflineRenderScene's Abort / Back buttons!
                        crate::mirror::set_in_game_scene(false);
                        gs.force_playing_for_offline();
                        let mixed_wav = self
                            .manifest
                            .as_ref()
                            .zip(self.work_dir.as_ref())
                            .and_then(|(m, wd)| {
                                let mp = wd.join(&m.info.music);
                                if mp.exists() {
                                    mix_offline_audio(wd, &mp, &gs, &self.events).ok()
                                } else {
                                    None
                                }
                            });
                        self.render_target = Some(rt);
                        self.render_size = (ss_w, ss_h);
                        self.flip_target = Some(flip_rt);
                        self.game_scene = Some(gs);
                        let wav_ref = mixed_wav.as_ref().map(|(p, sr)| (p.as_path(), *sr));
                        if let Err(err) = self.spawn_ffmpeg(wav_ref) {
                            let msg = format!("启动 ffmpeg 失败: {err}");
                            self.status_text = msg.clone();
                            self.finished = true;
                            OFFLINE_RENDERING.store(false, Ordering::Relaxed);
                            set_offline_hud_flags(None);
                            update_offline_progress(|p| {
                                p.active = false;
                                p.status = msg.clone();
                                p.last_error = Some(msg.clone());
                            });
                            crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Warn);
                            if !self.cfg.exit_on_finish {
                                self.pop_requested = true;
                            }
                            return Ok(());
                        }
                        self.status_text = format!(
                            "离线渲染中 ({}x{} 2xSSAA @ {}fps | {})...",
                            self.cfg.width, self.cfg.height, self.cfg.fps, self.encoder_name
                        );
                        update_offline_progress(|p| {
                            p.total_frames = self.total_frames;
                            p.encoder = self.encoder_name.clone();
                            p.status = self.status_text.clone();
                        });
                    }
                    Err(err) => {
                        let msg = format!("谱面加载失败: {err}");
                        self.status_text = msg.clone();
                        self.finished = true;
                        OFFLINE_RENDERING.store(false, Ordering::Relaxed);
                        set_offline_hud_flags(None);
                        update_offline_progress(|p| {
                            p.active = false;
                            p.status = msg.clone();
                            p.last_error = Some(msg.clone());
                        });
                        crate::mirror::push_director_toast(msg, crate::mirror::ToastKind::Warn);
                        if !self.cfg.exit_on_finish {
                            self.pop_requested = true;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn render(&mut self, _tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        if !self.finished {
            let batch_start = Instant::now();
            let mut batch_count = 0u32;
            while !self.finished && batch_count < 16 && batch_start.elapsed().as_millis() < 100 {
                let (Some(gs), Some(rt), Some(flip_rt)) = (
                    self.game_scene.as_mut(),
                    self.render_target.as_ref(),
                    self.flip_target.as_ref(),
                ) else {
                    break;
                };
                let dt = 1.0 / self.cfg.fps as f64;
                if self.pause_hold_remaining > 0 {
                    self.pause_hold_remaining -= 1;
                } else {
                    self.play_time += dt;
                }
                let cur_t = self.play_time;
                // sim_tm = music_time (cur_t), so gs.res.time = (cur_t - chart.offset).max(0.0)
                // matching BOTH raw music track AND recorded judgement/touch res_time!
                *self.sim_time.lock().unwrap() = cur_t;
                self.sim_tm.seek_to(cur_t);
                let chart_t = (cur_t - gs.chart.offset as f64).max(0.0);

                // Apply recorded judgements and touches aligned to exact chart time
                while self.event_cursor < self.events.len() {
                    let ev = &self.events[self.event_cursor];
                    if let GameSyncEvent::Frame {
                        res_time,
                        paused,
                        touches,
                        judgements,
                        ..
                    } = ev
                    {
                        if *res_time > chart_t {
                            break;
                        }
                        if *paused && !self.cfg.skip_pause {
                            self.pause_hold_remaining += (self.cfg.fps as u64 / 60).max(1);
                        }
                        if self.cfg.show_touches {
                            gs.touch_points = touches.clone();
                        }
                        for j in judgements {
                            apply_offline_judgement(gs, j);
                        }
                    }
                    self.event_cursor += 1;
                }

                gs.update(&mut self.sim_tm)?;
                if chart_t < gs.res.track_length {
                    gs.res.alpha = 1.0;
                }
                let mut rt_ui = Ui::new(
                    ui.text_painter,
                    Some((0, 0, self.render_size.0 as i32, self.render_size.1 as i32)),
                );
                gs.render(&mut self.sim_tm, &mut rt_ui)?;
                // CRITICAL: Flush quad_gl batch so HUD (pause/score/combo/acc/name/level/bar) is committed to rt!
                {
                    let mut gl = unsafe { get_internal_gl() };
                    gl.flush();
                }

                // GPU vertical flip (rt -> flip_rt) so ffmpeg does NOT need slow CPU -vf vflip!
                set_camera(&Camera2D {
                    zoom: vec2(2.0 / self.cfg.width as f32, 2.0 / self.cfg.height as f32),
                    target: vec2(self.cfg.width as f32 * 0.5, self.cfg.height as f32 * 0.5),
                    render_target: Some(flip_rt.clone()),
                    viewport: Some((0, 0, self.cfg.width as i32, self.cfg.height as i32)),
                    ..Default::default()
                });
                draw_texture_ex(
                    rt.texture,
                    0.0,
                    0.0,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(self.cfg.width as f32, self.cfg.height as f32)),
                        flip_y: true,
                        ..Default::default()
                    },
                );
                {
                    let mut gl = unsafe { get_internal_gl() };
                    gl.flush();
                }

                let img = flip_rt.texture.get_texture_data();
                if let Some(tx) = self.ffmpeg_tx.as_ref() {
                    let _ = tx.send(img.bytes);
                }

                self.frame_idx += 1;
                batch_count += 1;

                if self.last_log_at.elapsed().as_secs() >= 1 {
                    self.last_log_at = Instant::now();
                    let elapsed = self
                        .render_started_at
                        .map(|t| t.elapsed().as_secs_f64())
                        .unwrap_or(1.0)
                        .max(0.001);
                    let r_fps = self.frame_idx as f64 / elapsed;
                    let remain = self.total_frames.saturating_sub(self.frame_idx) as f64 / r_fps.max(0.1);
                    let pct = (self.frame_idx as f64 / self.total_frames.max(1) as f64) * 100.0;
                    tracing::info!(
                        "[OfflineRender {}] {}/{} ({:.1}%) | {:.1} fps | ETA {:.0}s",
                        self.encoder_name,
                        self.frame_idx,
                        self.total_frames,
                        pct,
                        r_fps,
                        remain
                    );
                }

                if self.frame_idx >= self.total_frames {
                    self.finished = true;
                    self.finish_ffmpeg();
                    OFFLINE_RENDERING.store(false, Ordering::Relaxed);
                    set_offline_hud_flags(None);
                    let fname = self
                        .cfg
                        .output_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("output.mp4")
                        .to_string();
                    self.status_text = format!("离线渲染完成: {fname}");
                    tracing::info!(
                        "离线渲染完成！已输出至: {}",
                        self.cfg.output_path.display()
                    );
                    update_offline_progress(|p| {
                        p.active = false;
                        p.frame_idx = self.total_frames;
                        p.total_frames = self.total_frames;
                        p.status = self.status_text.clone();
                        p.output_path = Some(self.cfg.output_path.clone());
                        p.last_error = None;
                    });
                    crate::mirror::push_director_toast(
                        format!("离线渲染完成: {fname}"),
                        crate::mirror::ToastKind::Ok,
                    );
                    if !self.cfg.exit_on_finish {
                        self.pop_requested = true;
                    }
                }
            }
            update_offline_progress(|p| {
                p.frame_idx = self.frame_idx;
                p.total_frames = self.total_frames;
            });
        }

        // In PLD/PLH integrated mode, progress is shown in the Offline Render tab;
        // do not overwrite or pollute the OBS broadcast monitor canvas!
        if !self.cfg.exit_on_finish {
            return Ok(());
        }

        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
            gl.quad_gl.render_pass(None);
            gl.quad_gl.viewport(None);
        }
        set_camera(&ui.camera());
        ui.fill_rect(ui.screen_rect(), Color::from_rgba(16, 18, 24, 255));
        let pct = (self.frame_idx as f32 / self.total_frames.max(1) as f32 * 100.0).clamp(0.0, 100.0);
        ui.text(&self.status_text)
            .pos(0.0, -0.06)
            .anchor(0.5, 0.5)
            .size(0.46)
            .color(WHITE)
            .draw();
        ui.text(format!(
            "进度: {} / {} 帧 ({:.1}%)",
            self.frame_idx, self.total_frames, pct
        ))
        .pos(0.0, 0.06)
        .anchor(0.5, 0.5)
        .size(0.4)
        .color(semi_white(0.8))
        .draw();
        if self.finished && !self.cfg.exit_on_finish {
            let r_back = Rect::new(-0.18, 0.22, 0.36, 0.085);
            self.btn_back.set(ui, r_back);
            ui.fill_rect(r_back, Color::from_rgba(55, 115, 185, 225));
            ui.text("返回")
                .pos(r_back.center().x, r_back.center().y)
                .anchor(0.5, 0.5)
                .size(0.42)
                .color(WHITE)
                .draw();
        } else if !self.finished {
            let r_abort = Rect::new(-0.18, 0.22, 0.36, 0.085);
            self.btn_abort.set(ui, r_abort);
            ui.fill_rect(r_abort, Color::from_rgba(190, 58, 58, 225));
            ui.text("中断渲染 (Esc)")
                .pos(r_abort.center().x, r_abort.center().y)
                .anchor(0.5, 0.5)
                .size(0.40)
                .color(WHITE)
                .draw();
        }
        Ok(())
    }

    fn next_scene(&mut self, _tm: &mut TimeManager) -> NextScene {
        if self.pop_requested {
            return NextScene::Pop;
        }
        if self.finished && self.cfg.exit_on_finish && self.game_scene.is_some() {
            NextScene::Exit
        } else {
            NextScene::None
        }
    }
}

const RESOLUTIONS: &[(u32, u32, &str)] = &[
    (1280, 720, "1280x720"),
    (1920, 1080, "1920x1080"),
    (2560, 1440, "2560x1440"),
    (3840, 2160, "3840x2160"),
];

const FPS_OPTIONS: &[u32] = &[60, 120, 240];

fn latest_rephi_file() -> Option<PathBuf> {
    let dir = replays_dir_path();
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("rephi") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(mtime) = meta.modified() {
                        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                            best = Some((mtime, path));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub struct OfflineRenderSetupScene {
    rephi_path: Option<PathBuf>,
    res_idx: usize,
    fps_idx: usize,
    custom_width: u32,
    custom_height: u32,
    custom_fps: u32,
    skip_pause: bool,
    no_shader: bool,
    disable_ap_fc: bool,
    flip_x: bool,
    fade_out: bool,
    fade_in: bool,
    nightcore: bool,
    rainbow: bool,
    hud: OfflineHudFlags,
    codec: VideoCodec,

    btn_pick: RectButton,
    btn_res_prev: RectButton,
    btn_res_next: RectButton,
    btn_res_edit: RectButton,
    btn_fps_prev: RectButton,
    btn_fps_next: RectButton,
    btn_fps_edit: RectButton,
    btn_skip_pause: RectButton,
    btn_no_shader: RectButton,
    btn_disable_ap_fc: RectButton,
    btn_flip_x: RectButton,
    btn_fade_out: RectButton,
    btn_fade_in: RectButton,
    btn_nightcore: RectButton,
    btn_rainbow: RectButton,
    btn_hud_pause: RectButton,
    btn_hud_score: RectButton,
    btn_hud_combo: RectButton,
    btn_hud_acc: RectButton,
    btn_hud_name: RectButton,
    btn_hud_level: RectButton,
    btn_hud_bar: RectButton,
    btn_codec: RectButton,
    btn_back: RectButton,
    btn_start: RectButton,
    next_scene: Option<NextScene>,
}

impl OfflineRenderSetupScene {
    pub fn new() -> Self {
        IN_OFFLINE_SETUP.store(true, Ordering::SeqCst);
        Self {
            rephi_path: latest_rephi_file(),
            res_idx: 1, // 1920x1080
            fps_idx: 0, // 60fps
            custom_width: 1920,
            custom_height: 1080,
            custom_fps: 60,
            skip_pause: true,
            no_shader: false,
            disable_ap_fc: false,
            flip_x: false,
            fade_out: false,
            fade_in: false,
            nightcore: false,
            rainbow: false,
            hud: OfflineHudFlags::default(),
            codec: VideoCodec::H265,
            btn_pick: RectButton::new(),
            btn_res_prev: RectButton::new(),
            btn_res_next: RectButton::new(),
            btn_res_edit: RectButton::new(),
            btn_fps_prev: RectButton::new(),
            btn_fps_next: RectButton::new(),
            btn_fps_edit: RectButton::new(),
            btn_skip_pause: RectButton::new(),
            btn_no_shader: RectButton::new(),
            btn_disable_ap_fc: RectButton::new(),
            btn_flip_x: RectButton::new(),
            btn_fade_out: RectButton::new(),
            btn_fade_in: RectButton::new(),
            btn_nightcore: RectButton::new(),
            btn_rainbow: RectButton::new(),
            btn_hud_pause: RectButton::new(),
            btn_hud_score: RectButton::new(),
            btn_hud_combo: RectButton::new(),
            btn_hud_acc: RectButton::new(),
            btn_hud_name: RectButton::new(),
            btn_hud_level: RectButton::new(),
            btn_hud_bar: RectButton::new(),
            btn_codec: RectButton::new(),
            btn_back: RectButton::new(),
            btn_start: RectButton::new(),
            next_scene: None,
        }
    }
}

impl Drop for OfflineRenderSetupScene {
    fn drop(&mut self) {
        IN_OFFLINE_SETUP.store(false, Ordering::SeqCst);
    }
}

impl Default for OfflineRenderSetupScene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene for OfflineRenderSetupScene {
    fn touch(&mut self, _tm: &mut TimeManager, touch: &Touch) -> Result<bool> {
        if self.btn_pick.touch(touch) {
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")))]
            {
                let mut dialog = rfd::FileDialog::new().add_filter("PhiLive Replay", &["rephi"]);
                let replays_dir = replays_dir_path();
                if replays_dir.exists() {
                    dialog = dialog.set_directory(&replays_dir);
                }
                if let Some(p) = dialog.pick_file() {
                    self.rephi_path = Some(p);
                }
            }
            return Ok(true);
        }
        if self.btn_res_prev.touch(touch) {
            self.res_idx = (self.res_idx + RESOLUTIONS.len() - 1) % RESOLUTIONS.len();
            self.custom_width = RESOLUTIONS[self.res_idx].0;
            self.custom_height = RESOLUTIONS[self.res_idx].1;
            return Ok(true);
        }
        if self.btn_res_next.touch(touch) {
            self.res_idx = (self.res_idx + 1) % RESOLUTIONS.len();
            self.custom_width = RESOLUTIONS[self.res_idx].0;
            self.custom_height = RESOLUTIONS[self.res_idx].1;
            return Ok(true);
        }
        if self.btn_res_edit.touch(touch) {
            #[cfg(not(target_arch = "wasm32"))]
            crate::scene::request_input(
                "offline_res",
                inputbox::InputBox::new().default_text(format!("{}x{}", self.custom_width, self.custom_height)),
            );
            return Ok(true);
        }
        if self.btn_fps_prev.touch(touch) {
            self.fps_idx = (self.fps_idx + FPS_OPTIONS.len() - 1) % FPS_OPTIONS.len();
            self.custom_fps = FPS_OPTIONS[self.fps_idx];
            return Ok(true);
        }
        if self.btn_fps_next.touch(touch) {
            self.fps_idx = (self.fps_idx + 1) % FPS_OPTIONS.len();
            self.custom_fps = FPS_OPTIONS[self.fps_idx];
            return Ok(true);
        }
        if self.btn_fps_edit.touch(touch) {
            #[cfg(not(target_arch = "wasm32"))]
            crate::scene::request_input(
                "offline_fps",
                inputbox::InputBox::new().default_text(self.custom_fps.to_string()),
            );
            return Ok(true);
        }
        if self.btn_skip_pause.touch(touch) {
            self.skip_pause = !self.skip_pause;
            return Ok(true);
        }
        if self.btn_no_shader.touch(touch) {
            self.no_shader = !self.no_shader;
            return Ok(true);
        }
        if self.btn_disable_ap_fc.touch(touch) {
            self.disable_ap_fc = !self.disable_ap_fc;
            return Ok(true);
        }
        if self.btn_flip_x.touch(touch) {
            self.flip_x = !self.flip_x;
            return Ok(true);
        }
        if self.btn_fade_out.touch(touch) {
            self.fade_out = !self.fade_out;
            if self.fade_out {
                self.fade_in = false;
            }
            return Ok(true);
        }
        if self.btn_fade_in.touch(touch) {
            self.fade_in = !self.fade_in;
            if self.fade_in {
                self.fade_out = false;
            }
            return Ok(true);
        }
        if self.btn_nightcore.touch(touch) {
            self.nightcore = !self.nightcore;
            return Ok(true);
        }
        if self.btn_rainbow.touch(touch) {
            self.rainbow = !self.rainbow;
            return Ok(true);
        }
        if self.btn_hud_pause.touch(touch) {
            self.hud.show_pause = !self.hud.show_pause;
            return Ok(true);
        }
        if self.btn_hud_score.touch(touch) {
            self.hud.show_score = !self.hud.show_score;
            return Ok(true);
        }
        if self.btn_hud_combo.touch(touch) {
            self.hud.show_combo = !self.hud.show_combo;
            return Ok(true);
        }
        if self.btn_hud_acc.touch(touch) {
            self.hud.show_acc = !self.hud.show_acc;
            return Ok(true);
        }
        if self.btn_hud_name.touch(touch) {
            self.hud.show_name = !self.hud.show_name;
            return Ok(true);
        }
        if self.btn_hud_level.touch(touch) {
            self.hud.show_level = !self.hud.show_level;
            return Ok(true);
        }
        if self.btn_hud_bar.touch(touch) {
            self.hud.show_progress_bar = !self.hud.show_progress_bar;
            return Ok(true);
        }
        if self.btn_codec.touch(touch) {
            self.codec = match self.codec {
                VideoCodec::H265 => VideoCodec::Av1,
                VideoCodec::Av1 => VideoCodec::H265,
            };
            return Ok(true);
        }
        if self.btn_back.touch(touch) {
            self.next_scene = Some(NextScene::Pop);
            return Ok(true);
        }
        if self.btn_start.touch(touch) {
            if let Some(rephi_path) = self.rephi_path.clone() {
                let width = self.custom_width;
                let height = self.custom_height;
                let fps = self.custom_fps;
                let output_path = rephi_path.with_extension("mp4");
                let cfg = OfflineRenderConfig {
                    rephi_path,
                    chart_override: None,
                    width,
                    height,
                    fps,
                    output_path,
                    show_touches: true,
                    skip_pause: self.skip_pause,
                    no_shader: self.no_shader,
                    disable_ap_fc: self.disable_ap_fc,
                    flip_x: self.flip_x,
                    fade_out: self.fade_out,
                    fade_in: self.fade_in,
                    nightcore: self.nightcore,
                    rainbow: self.rainbow,
                    hud: self.hud,
                    codec: self.codec,
                    exit_on_finish: false,
                };
                self.next_scene = Some(NextScene::Overlay(Box::new(OfflineRenderScene::new(cfg))));
            }
            return Ok(true);
        }
        Ok(true)
    }

    fn update(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if let Some((id, text)) = crate::scene::take_input() {
            match id.as_str() {
                "offline_res" => {
                    let parts: Vec<&str> = text
                        .trim()
                        .split(|c| c == 'x' || c == 'X' || c == ' ')
                        .filter(|s| !s.is_empty())
                        .collect();
                    if parts.len() == 2 {
                        if let (Ok(w), Ok(h)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                            self.custom_width = w.clamp(320, 7680) & !1;
                            self.custom_height = h.clamp(240, 4320) & !1;
                        }
                    }
                }
                "offline_fps" => {
                    if let Ok(fps) = text.trim().parse::<u32>() {
                        self.custom_fps = fps.clamp(15, 480);
                    }
                }
                _ => crate::scene::return_input(id, text),
            }
        }
        Ok(())
    }

    fn render(&mut self, _tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
            gl.quad_gl.render_pass(None);
            gl.quad_gl.viewport(None);
        }
        set_camera(&ui.camera());
        ui.fill_rect(ui.screen_rect(), Color::from_rgba(16, 18, 24, 255));

        let card = Rect::new(-0.84, -0.49, 1.68, 0.98);
        ui.fill_rect(card, Color::from_rgba(26, 30, 40, 245));

        ui.text("离线渲染 (.rephi)")
            .pos(0.0, -0.41)
            .anchor(0.5, 0.5)
            .size(0.62)
            .color(WHITE)
            .draw();

        // Row 1: File picker
        let y_file = -0.29;
        let file_label = self
            .rephi_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "未选择 .rephi 文件".to_string());
        ui.text(format!("回放文件: {file_label}"))
            .pos(-0.74, y_file)
            .anchor(0.0, 0.5)
            .size(0.35)
            .max_width(1.12)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_pick = Rect::new(0.46, y_file - 0.035, 0.28, 0.07);
        self.btn_pick.set(ui, r_pick);
        ui.fill_rect(r_pick, Color::from_rgba(55, 115, 185, 220));
        ui.text("选择文件")
            .pos(r_pick.center().x, r_pick.center().y)
            .anchor(0.5, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();

        // Row 2: Resolution & FPS (click value to type custom numbers!)
        let y_rf = -0.17;
        ui.text("分辨率:")
            .pos(-0.74, y_rf)
            .anchor(0.0, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();
        let r_re = Rect::new(-0.56, y_rf - 0.032, 0.30, 0.064);
        self.btn_res_edit.set(ui, r_re);
        ui.fill_rect(r_re, semi_white(0.12));
        ui.text(format!("{}x{}", self.custom_width, self.custom_height))
            .pos(r_re.center().x, r_re.center().y)
            .anchor(0.5, 0.5)
            .size(0.34)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_rp = Rect::new(-0.24, y_rf - 0.032, 0.08, 0.064);
        self.btn_res_prev.set(ui, r_rp);
        ui.fill_rect(r_rp, semi_white(0.16));
        ui.text("<").pos(r_rp.center().x, r_rp.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        let r_rn = Rect::new(-0.14, y_rf - 0.032, 0.08, 0.064);
        self.btn_res_next.set(ui, r_rn);
        ui.fill_rect(r_rn, semi_white(0.16));
        ui.text(">").pos(r_rn.center().x, r_rn.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        ui.text("帧率:")
            .pos(0.06, y_rf)
            .anchor(0.0, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();
        let r_fe = Rect::new(0.20, y_rf - 0.032, 0.32, 0.064);
        self.btn_fps_edit.set(ui, r_fe);
        ui.fill_rect(r_fe, semi_white(0.12));
        ui.text(format!("{} FPS", self.custom_fps))
            .pos(r_fe.center().x, r_fe.center().y)
            .anchor(0.5, 0.5)
            .size(0.34)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_fp = Rect::new(0.56, y_rf - 0.032, 0.08, 0.064);
        self.btn_fps_prev.set(ui, r_fp);
        ui.fill_rect(r_fp, semi_white(0.16));
        ui.text("<").pos(r_fp.center().x, r_fp.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        let r_fn = Rect::new(0.66, y_rf - 0.032, 0.08, 0.064);
        self.btn_fps_next.set(ui, r_fn);
        ui.fill_rect(r_fn, semi_white(0.16));
        ui.text(">").pos(r_fn.center().x, r_fn.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        // Rows 3 & 4: 8 Option Toggles (4x2 grid)
        let draw_toggle = |ui: &mut Ui, btn: &mut RectButton, rect: Rect, label: &str, on: bool| {
            btn.set(ui, rect);
            let bg = if on {
                Color::from_rgba(48, 145, 220, 235)
            } else {
                Color::from_rgba(44, 50, 66, 235)
            };
            ui.fill_rect(rect, bg);
            let text = if on {
                format!("✓ {label}")
            } else {
                label.to_string()
            };
            ui.text(text)
                .pos(rect.center().x, rect.center().y)
                .anchor(0.5, 0.5)
                .size(0.33)
                .color(if on { WHITE } else { semi_white(0.75) })
                .draw();
        };

        let bw = 0.34;
        let bh = 0.068;
        let xs = [-0.74, -0.36, 0.02, 0.40];
        let y3 = -0.09;
        let y4 = -0.005;
        let y5 = 0.085;
        let y6 = 0.17;

        draw_toggle(ui, &mut self.btn_skip_pause, Rect::new(xs[0], y3, bw, bh), "跳过暂停", self.skip_pause);
        draw_toggle(ui, &mut self.btn_no_shader, Rect::new(xs[1], y3, bw, bh), "关闭着色器", self.no_shader);
        draw_toggle(ui, &mut self.btn_disable_ap_fc, Rect::new(xs[2], y3, bw, bh), "关闭AP/FC", self.disable_ap_fc);
        draw_toggle(ui, &mut self.btn_flip_x, Rect::new(xs[3], y3, bw, bh), "X轴反转", self.flip_x);

        draw_toggle(ui, &mut self.btn_fade_out, Rect::new(xs[0], y4, bw, bh), "上隐", self.fade_out);
        draw_toggle(ui, &mut self.btn_fade_in, Rect::new(xs[1], y4, bw, bh), "下隐", self.fade_in);
        draw_toggle(ui, &mut self.btn_nightcore, Rect::new(xs[2], y4, bw, bh), "夜店", self.nightcore);
        draw_toggle(ui, &mut self.btn_rainbow, Rect::new(xs[3], y4, bw, bh), "彩虹", self.rainbow);

        draw_toggle(ui, &mut self.btn_hud_pause, Rect::new(xs[0], y5, bw, bh), "暂停按钮", self.hud.show_pause);
        draw_toggle(ui, &mut self.btn_hud_score, Rect::new(xs[1], y5, bw, bh), "分数", self.hud.show_score);
        draw_toggle(ui, &mut self.btn_hud_combo, Rect::new(xs[2], y5, bw, bh), "连击", self.hud.show_combo);
        draw_toggle(ui, &mut self.btn_hud_acc, Rect::new(xs[3], y5, bw, bh), "完美度", self.hud.show_acc);

        draw_toggle(ui, &mut self.btn_hud_name, Rect::new(xs[0], y6, bw, bh), "歌名", self.hud.show_name);
        draw_toggle(ui, &mut self.btn_hud_level, Rect::new(xs[1], y6, bw, bh), "右下角等级", self.hud.show_level);
        draw_toggle(ui, &mut self.btn_hud_bar, Rect::new(xs[2], y6, bw, bh), "顶部进度条", self.hud.show_progress_bar);
        let codec_label = match self.codec {
            VideoCodec::H265 => "编码: H.265",
            VideoCodec::Av1 => "编码: AV1",
        };
        draw_toggle(ui, &mut self.btn_codec, Rect::new(xs[3], y6, bw, bh), codec_label, true);

        // Bottom actions: Back & Start Render
        let y_act = 0.34;
        let r_back = Rect::new(-0.46, y_act, 0.38, 0.095);
        self.btn_back.set(ui, r_back);
        ui.fill_rect(r_back, semi_white(0.18));
        ui.text("返回")
            .pos(r_back.center().x, r_back.center().y)
            .anchor(0.5, 0.5)
            .size(0.42)
            .color(WHITE)
            .draw();

        let r_start = Rect::new(0.08, y_act, 0.38, 0.095);
        self.btn_start.set(ui, r_start);
        let can_start = self.rephi_path.is_some();
        ui.fill_rect(
            r_start,
            if can_start {
                Color::from_rgba(55, 165, 95, 235)
            } else {
                semi_white(0.10)
            },
        );
        ui.text("开始渲染")
            .pos(r_start.center().x, r_start.center().y)
            .anchor(0.5, 0.5)
            .size(0.42)
            .color(if can_start { WHITE } else { semi_white(0.4) })
            .draw();

        Ok(())
    }

    fn next_scene(&mut self, _tm: &mut TimeManager) -> NextScene {
        self.next_scene.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raw_frame(
        res_time: f64,
        paused: bool,
        touches: &[(f32, f32)],
        judgements: &[MirrorJudgeEvent],
    ) -> Vec<u8> {
        let t_len = touches.len().min(32);
        let j_len = judgements.len().min(64);
        let mut out = Vec::new();
        out.push(1u8); // state_phase
        out.push(if paused { 1 } else { 0 });
        out.extend_from_slice(&res_time.to_le_bytes()); // tm_now
        out.extend_from_slice(&res_time.to_le_bytes()); // res_time
        out.push(t_len as u8);
        for &(x, y) in touches.iter().take(t_len) {
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
        }
        out.push(j_len as u8);
        for j in judgements.iter().take(j_len) {
            match *j {
                MirrorJudgeEvent::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect,
                } => {
                    out.push(0u8);
                    out.extend_from_slice(&time.to_le_bytes());
                    out.extend_from_slice(&line_id.to_le_bytes());
                    out.extend_from_slice(&note_id.to_le_bytes());
                    out.push(if perfect { 1 } else { 0 });
                    out.extend_from_slice(&0.0f32.to_le_bytes());
                }
                MirrorJudgeEvent::Judged {
                    time,
                    line_id,
                    note_id,
                    kind,
                    diff,
                } => {
                    out.push(1u8);
                    out.extend_from_slice(&time.to_le_bytes());
                    out.extend_from_slice(&line_id.to_le_bytes());
                    out.extend_from_slice(&note_id.to_le_bytes());
                    out.push(kind);
                    out.extend_from_slice(&(diff as f32).to_le_bytes());
                }
            }
        }
        out
    }

    #[test]
    fn test_rephi_v2_metadata_hash_reference_no_embedded_chart() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let rephi_path = tmp.path().join("sample.rephi");

        let mut info = ChartInfo::default();
        info.name = "Rrhar'il".to_string();
        info.level = "AT Lv.16".to_string();
        let cfg = Config::default();

        let frames = vec![
            make_raw_frame(
                1.25,
                false,
                &[(0.1, -0.2), (-0.3, 0.4)],
                &[MirrorJudgeEvent::HoldStart {
                    time: 1.25,
                    line_id: 0,
                    note_id: 1,
                    perfect: true,
                }],
            ),
            make_raw_frame(
                2.50,
                false,
                &[(0.2, -0.1)],
                &[
                    MirrorJudgeEvent::Judged {
                        time: 2.50,
                        line_id: 0,
                        note_id: 1,
                        kind: 0,
                        diff: 0.008,
                    },
                    MirrorJudgeEvent::Judged {
                        time: 2.55,
                        line_id: 1,
                        note_id: 2,
                        kind: 1,
                        diff: -0.045,
                    },
                ],
            ),
        ];

        save_rephi_to_path(&rephi_path, "deadbeef12345678", &info, &cfg, &frames)
            .expect("save_rephi_to_path");

        // Inspect manifest: v2, no embedded chart/, contains all judgements & touches
        let inspected = inspect_rephi_manifest(&rephi_path).expect("inspect_rephi_manifest");
        assert_eq!(inspected.version, 2);
        assert_eq!(inspected.chart_hash, "deadbeef12345678");
        assert_eq!(inspected.chart_name, "Rrhar'il");
        assert!(!inspected.has_embedded_chart);
        assert_eq!(inspected.summary.perfect, 1);
        assert_eq!(inspected.summary.good, 1);
        assert_eq!(inspected.summary.hold_starts, 1);
        assert_eq!(inspected.summary.touch_frames, 2);
        assert_eq!(inspected.summary.total_touches, 3);

        // Verify raw manifest.json directly carries judgements & touches
        let mut zip = ZipArchive::new(File::open(&rephi_path).unwrap()).unwrap();
        let mut s = String::new();
        zip.by_name("manifest.json").unwrap().read_to_string(&mut s).unwrap();
        let manifest: RephiManifest = serde_json::from_str(&s).unwrap();
        assert_eq!(manifest.judgements.len(), 3);
        assert_eq!(manifest.touches.len(), 2);

        // Verify loading with explicit chart directory override succeeds
        let fake_chart_dir = tmp.path().join("chart_dir");
        std::fs::create_dir_all(&fake_chart_dir).unwrap();
        let (loaded_m, loaded_events, resolved_dir) =
            load_rephi(&rephi_path, Some(&fake_chart_dir)).expect("load_rephi with override");
        assert_eq!(loaded_m.chart_hash, "deadbeef12345678");
        assert_eq!(loaded_events.len(), 2);
        assert_eq!(resolved_dir, fake_chart_dir);
    }

    #[test]
    fn test_sanitize_chart_hash_blocks_path_traversal() {
        assert_eq!(sanitize_chart_hash_dir_name("../../../Windows/System32"), "WindowsSystem32");
        assert_eq!(sanitize_chart_hash_dir_name("..\\..\\evil"), "evil");
        assert_eq!(sanitize_chart_hash_dir_name("   /..   "), "unknown_chart");
        assert_eq!(sanitize_chart_hash_dir_name("ab12_CD-34"), "ab12_CD-34");
    }

    #[test]
    fn test_rephi_v1_zip_slip_blocked_and_manifest_fallback_replay() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let canary = tmp.path().join("escaped_evil.txt");
        let rephi_path = tmp.path().join("legacy_malicious.rephi");

        let manifest = RephiManifest {
            version: 2,
            chart_hash: "../../escape_attempt".to_string(),
            chart_name: "TestSong".to_string(),
            recorded_at: "2026-12-26T20:00:00+08:00".to_string(),
            info: ChartInfo::default(),
            config: Config::default(),
            duration: 12.5,
            summary: RephiStats {
                perfect: 1,
                good: 0,
                bad: 0,
                miss: 0,
                hold_starts: 0,
                touch_frames: 1,
                total_touches: 1,
                total_frames: 1,
            },
            judgements: vec![RephiJudgeRecord::Judged {
                time: 1.0,
                line_id: 0,
                note_id: 0,
                kind: 0,
                diff: 0.002,
            }],
            touches: vec![RephiTouchFrame {
                time: 1.0,
                paused: false,
                points: vec![[0.0, 0.0]],
            }],
        };

        {
            let f = File::create(&rephi_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zw.start_file("manifest.json", opts).unwrap();
            zw.write_all(serde_json::to_string(&manifest).unwrap().as_bytes()).unwrap();
            zw.start_file("chart/info.yml", opts).unwrap();
            zw.write_all(b"name: TestSong\n").unwrap();
            zw.start_file("chart/../../escaped_evil.txt", opts).unwrap();
            zw.write_all(b"pwned").unwrap();
            zw.finish().unwrap();
        }

        let (_m, events, extracted_dir) = load_rephi(&rephi_path, None).expect("load_rephi v1");
        assert!(!canary.exists(), "Zip-Slip entry must not escape work_dir");
        assert!(extracted_dir.join("info.yml").exists());
        assert!(
            extracted_dir.ends_with("escape_attempt"),
            "chart_hash directory must be sanitized: {}",
            extracted_dir.display()
        );
        assert!(!events.is_empty());
    }

    #[test]
    fn test_decode_fast_frame_truncation_safety() {
        assert!(decode_fast_frame(&[]).is_none());
        assert!(decode_fast_frame(&[0u8; 4]).is_none());
        // Claim 50 touch points in a 15-byte buffer -> must return None without panicking
        let mut corrupt = Vec::new();
        corrupt.extend_from_slice(&1.0f64.to_le_bytes());
        corrupt.push(0); // paused
        corrupt.extend_from_slice(&50u16.to_le_bytes()); // 50 touches claimed
        assert!(decode_fast_frame(&corrupt).is_none());
    }
}
