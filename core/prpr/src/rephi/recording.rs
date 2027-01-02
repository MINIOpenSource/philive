//! Client replay recording session, replay directory listing, and metadata extraction.

#[allow(unused_imports)]
use super::*;

pub(super) static CUSTOM_REPLAYS_DIR: OnceCell<Mutex<Option<PathBuf>>> = OnceCell::new();
pub(super) static REPLAY_LIST_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn set_replays_dir(dir: PathBuf) {
    let cell = CUSTOM_REPLAYS_DIR.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(dir);
    }
    REPLAY_LIST_VERSION.fetch_add(1, Ordering::Relaxed);
}

pub fn replay_list_version() -> u64 {
    REPLAY_LIST_VERSION.load(Ordering::Relaxed)
}

pub fn replays_dir_path() -> PathBuf {
    if let Some(dir) = CUSTOM_REPLAYS_DIR
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
    {
        return dir;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")))]
    {
        crate::embedded_assets::desktop_app_dir("server").join("replays")
    }
    #[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32"))]
    {
        PathBuf::from("replays")
    }
}

pub(super) struct ClientReplaySession {
    pub(super) chart_dir: PathBuf,
    pub(super) chart_hash: String,
    pub(super) info: ChartInfo,
    pub(super) config: Config,
    pub(super) raw_frames: Vec<Vec<u8>>,
    /// Complete deduplicated full-song judgement history retained in the client RePhi cache
    /// so mid-song reconnects can upload the entire song state losslessly.
    pub(super) judgements: Vec<MirrorJudgeEvent>,
    pub(super) seen_judge_keys: std::collections::HashSet<(u32, u32, u8)>,
    pub(super) last_recorded_paused: bool,
    pub(super) device_width: u32,
    pub(super) device_height: u32,
}

pub(super) static CLIENT_REPLAY_SESSION: OnceCell<Mutex<Option<ClientReplaySession>>> = OnceCell::new();

pub fn begin_client_recording(chart_dir: Option<PathBuf>, info: &ChartInfo, config: &Config) {
    let dir = chart_dir.unwrap_or_default();
    let chart_hash = if !dir.as_os_str().is_empty() && dir.exists() {
        crate::mirror::compute_chart_hash(&dir, info)
            .map(|(h, _, _)| h)
            .unwrap_or_default()
    } else {
        String::new()
    };
    let cell = CLIENT_REPLAY_SESSION.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(ClientReplaySession {
            chart_dir: dir,
            chart_hash,
            info: info.clone(),
            config: config.clone(),
            raw_frames: Vec::with_capacity(4096),
            judgements: Vec::with_capacity(1024),
            seen_judge_keys: std::collections::HashSet::with_capacity(1024),
            last_recorded_paused: false,
            device_width: 0,
            device_height: 0,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn record_client_frame(
    state_phase: u8,
    tm_now: f64,
    res_time: f64,
    paused: bool,
    touches: &[(f32, f32)],
    judgements: &[MirrorJudgeEvent],
    device_width: u32,
    device_height: u32,
) {
    let Some(cell) = CLIENT_REPLAY_SESSION.get() else {
        return;
    };
    let Ok(mut g) = cell.lock() else {
        return;
    };
    let Some(session) = g.as_mut() else {
        return;
    };
    if device_width > 0 && device_height > 0 {
        session.device_width = device_width;
        session.device_height = device_height;
    }
    // Deduplicate idle frames while paused: record the pause entry frame (paused=true)
    // and resume frame (paused=false), skipping thousands of redundant identical paused ticks.
    let skip_idle_pause = paused && session.last_recorded_paused && judgements.is_empty();
    if !skip_idle_pause && session.raw_frames.len() < 200_000 {
        session.raw_frames.push(crate::mirror::encode_fast_frame(
            state_phase,
            tm_now,
            res_time,
            paused,
            touches,
            judgements,
        ));
        session.last_recorded_paused = paused;
    }
    for j in judgements {
        if session.seen_judge_keys.insert(j.dedup_key()) && session.judgements.len() < 65536 {
            session.judgements.push(j.clone());
        }
    }
}

/// Snapshot the complete full-song judgement list from the active client RePhi recording cache.
pub fn snapshot_client_recording_judgements() -> Vec<MirrorJudgeEvent> {
    let Some(cell) = CLIENT_REPLAY_SESSION.get() else {
        return Vec::new();
    };
    let Ok(g) = cell.lock() else {
        return Vec::new();
    };
    g.as_ref().map(|s| s.judgements.clone()).unwrap_or_default()
}

/// Snapshot the active client RePhi chart launch metadata `(chart_dir, info, config)` if recording.
pub fn snapshot_client_recording_launch() -> Option<(Option<PathBuf>, ChartInfo, Config)> {
    let cell = CLIENT_REPLAY_SESSION.get()?;
    let g = cell.lock().ok()?;
    let s = g.as_ref()?;
    let dir = if s.chart_dir.as_os_str().is_empty() {
        None
    } else {
        Some(s.chart_dir.clone())
    };
    Some((dir, s.info.clone(), s.config.clone()))
}

/// Returns `true` when a recorded attempt has meaningful gameplay progress worth saving
/// (at least 10 seconds of chart time or at least 20 judged notes, and >= 15 frames).
/// Prevents spamming empty/trivial `.rephi` files when quickly restarting or backing out.
pub fn should_save_rephi_frames(raw_frames: &[Vec<u8>]) -> bool {
    if raw_frames.len() < 15 {
        return false;
    }
    let mut max_time = 0.0f64;
    let mut judged_count = 0u32;
    for raw in raw_frames {
        if let Some(GameSyncEvent::Frame {
            res_time,
            judgements,
            ..
        }) = decode_fast_frame(raw)
        {
            if res_time.is_finite() && res_time > max_time {
                max_time = res_time;
            }
            for j in judgements {
                if matches!(j, MirrorJudgeEvent::Judged { .. }) {
                    judged_count += 1;
                }
            }
            if max_time >= 10.0 || judged_count >= 20 {
                return true;
            }
        }
    }
    false
}

pub fn reset_client_recording() {
    // Preserve meaningful attempts (>= 10s or >= 20 judgements) before starting the retried run;
    // discard trivial early restarts without cluttering the replay library.
    flush_client_recording(false);
}

pub fn flush_client_recording(end_session: bool) {
    let Some(cell) = CLIENT_REPLAY_SESSION.get() else {
        return;
    };
    let to_save = if let Ok(mut g) = cell.lock() {
        let extracted = if let Some(session) = g.as_mut() {
            let keep = should_save_rephi_frames(&session.raw_frames);
            let res = if keep {
                let raw = std::mem::take(&mut session.raw_frames);
                Some((
                    session.chart_dir.clone(),
                    session.chart_hash.clone(),
                    session.info.clone(),
                    session.config.clone(),
                    raw,
                    session.device_width,
                    session.device_height,
                ))
            } else {
                session.raw_frames.clear();
                None
            };
            session.judgements.clear();
            session.seen_judge_keys.clear();
            session.last_recorded_paused = false;
            res
        } else {
            None
        };
        if end_session {
            *g = None;
        }
        extracted
    } else {
        None
    };

    if let Some((dir, hash, info, cfg, raw, dev_w, dev_h)) = to_save {
        thread::spawn(move || {
            match save_rephi_with_device_res(&dir, &hash, &info, &cfg, &raw, dev_w, dev_h) {
                Ok(path) => {
                    REPLAY_LIST_VERSION.fetch_add(1, Ordering::Relaxed);
                    tracing::info!("Saved client replay: {}", path.display());
                }
                Err(err) => {
                    tracing::warn!("save client replay failed: {err:?}");
                }
            }
        });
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

pub(super) fn find_cached_chart_for_manifest(
    chart_hash: &str,
    chart_name: &str,
    target_info: Option<&ChartInfo>,
) -> Option<PathBuf> {
    if !chart_hash.trim().is_empty() {
        if let Some(dir) = crate::mirror::mirror_chart_cache_dir_for_hash(chart_hash) {
            return Some(dir);
        }
    }
    let norm_name = chart_name.trim().to_ascii_lowercase();
    let target_id = target_info.and_then(|i| i.id);
    let target_level = target_info
        .map(|i| i.level.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let target_charter = target_info
        .map(|i| i.charter.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let target_diff = target_info.map(|i| i.difficulty).filter(|d| *d > 0.0);

    if norm_name.is_empty() && target_id.is_none() {
        return None;
    }
    let cache_root = crate::embedded_assets::desktop_app_dir("server")
        .join("cache")
        .join("mirror_charts");
    let Ok(rd) = std::fs::read_dir(cache_root) else {
        return None;
    };
    let mut best: Option<(i32, PathBuf)> = None;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let info_yml = p.join("info.yml");
        if let Ok(s) = std::fs::read_to_string(&info_yml) {
            if let Ok(info) = serde_yaml::from_str::<ChartInfo>(&s) {
                let id_match = target_id.is_some() && info.id == target_id;
                let name_match = !norm_name.is_empty()
                    && info.name.trim().to_ascii_lowercase() == norm_name;
                if !id_match && !name_match {
                    continue;
                }
                let mut score = 0i32;
                if id_match {
                    score += 1000;
                }
                if name_match {
                    score += 100;
                }
                if let Some(ref tl) = target_level {
                    if info.level.trim().to_ascii_lowercase() == *tl {
                        score += 50;
                    }
                }
                if let Some(ref tc) = target_charter {
                    if info.charter.trim().to_ascii_lowercase() == *tc {
                        score += 40;
                    }
                }
                if let Some(td) = target_diff {
                    if (info.difficulty - td).abs() < 0.05 {
                        score += 20;
                    }
                }
                if best.as_ref().map_or(true, |(bs, _)| score > *bs) {
                    best = Some((score, p));
                }
                continue;
            }
        }
        let info_txt = p.join("info.txt");
        if let Ok(s) = std::fs::read_to_string(&info_txt) {
            let mut txt_name = String::new();
            let mut txt_level = String::new();
            let mut txt_charter = String::new();
            for line in s.lines() {
                if let Some(rest) = line.strip_prefix("Name:") {
                    txt_name = rest.trim().to_ascii_lowercase();
                } else if let Some(rest) = line.strip_prefix("Level:") {
                    txt_level = rest.trim().to_ascii_lowercase();
                } else if let Some(rest) = line.strip_prefix("Charter:") {
                    txt_charter = rest.trim().to_ascii_lowercase();
                }
            }
            if !norm_name.is_empty() && txt_name == norm_name {
                let mut score = 100i32;
                if let Some(ref tl) = target_level {
                    if txt_level == *tl {
                        score += 50;
                    }
                }
                if let Some(ref tc) = target_charter {
                    if txt_charter == *tc {
                        score += 40;
                    }
                }
                if best.as_ref().map_or(true, |(bs, _)| score > *bs) {
                    best = Some((score, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub(super) fn extract_rephi_metadata_from_frames(
    raw_frames: &[Vec<u8>],
) -> (f64, RephiStats, Vec<RephiJudgeRecord>, Vec<RephiTouchFrame>) {
    let mut duration = 0.0f64;
    let mut stats = RephiStats::default();
    let mut judgements = Vec::new();
    let mut seen_judges: std::collections::HashSet<(u32, u32, u8)> = std::collections::HashSet::new();
    let mut touches = Vec::new();
    let mut last_paused = false;
    let mut last_touch_t = 0.0f64;
    let mut last_quantized_points: Vec<(i16, i16)> = Vec::new();
    let mut had_touch_frame = false;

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
            if !seen_judges.insert(j.dedup_key()) {
                continue;
            }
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
        let qpts: Vec<(i16, i16)> = if paused {
            Vec::new()
        } else {
            frame_touches
                .iter()
                .take(32)
                .map(|&(x, y)| (quantize_coord(x), quantize_coord(y)))
                .collect()
        };
        let pause_changed = paused != last_paused;
        let touches_changed = !qpts.is_empty() && (!had_touch_frame || qpts != last_quantized_points);
        let touches_released = qpts.is_empty() && !last_quantized_points.is_empty();
        if pause_changed || touches_changed || touches_released {
            let safe_t = if res_time.is_finite() {
                res_time.max(last_touch_t)
            } else {
                last_touch_t
            };
            if !paused && !frame_touches.is_empty() {
                stats.touch_frames += 1;
                stats.total_touches += frame_touches.len() as u32;
            }
            touches.push(RephiTouchFrame {
                time: safe_t,
                paused,
                points: if paused {
                    Vec::new()
                } else {
                    frame_touches.into_iter().take(32).map(|(x, y)| [x, y]).collect()
                },
            });
            last_touch_t = safe_t;
            last_paused = paused;
            last_quantized_points = qpts;
            had_touch_frame = true;
        }
    }
    (duration, stats, judgements, touches)
}

