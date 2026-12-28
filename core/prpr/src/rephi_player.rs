//! PhiLive Player (`PLP`) & Embedded Replay Inspector (`PLD` / `PLH`).

use crate::{
    config::JudgeMode,
    core::{NoteKind, Point, BOLD_FONT, CODE_FONT},
    ext::poll_future,
    fs,
    judge::{JudgeStatus, FLICK_SPEED_THRESHOLD, LIMIT_BAD, LIMIT_GOOD, LIMIT_PERFECT},
    mirror::{GameSyncEvent, MirrorJudgeEvent},
    rephi::{
        apply_offline_judgement_ex, default_output_path_for, inspect_rephi_manifest,
        list_recent_rephis, load_rephi, OfflineHudFlags, OfflineRenderConfig, OfflineRenderScene,
        RephiInspectInfo, RephiManifest, VideoCodec,
    },
    scene::{GameMode, GameScene, LoadingScene, NextScene, Scene},
    studio_ui::{
        format_time_ms, nonlinear_speed_to_slider, slider_to_nonlinear_speed, BtnStyle, StudioCtx,
        StudioIcons, StudioTheme, STUDIO_TITLEBAR_H,
    },
    time::TimeManager,
    ui::{set_global_ui_render_target, Ui},
};
use anyhow::Result;
use chrono::{DateTime, Local, Utc};
use macroquad::prelude::*;
use sasa::{MusicParams, PlaySfxParams};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Instant, UNIX_EPOCH},
};

const SIDEBAR_W: f32 = 282.0;
const DEBUG_DRAWER_W: f32 = 304.0;
const STAGE_HEADER_H: f32 = 34.0;
const BOTTOM_DOCK_H: f32 = 168.0;

const TAP_HOLD_HALF_X: f32 = 0.21 / (16.0 / 9.0) * 2.0;

const SSAA_VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;

varying lowp vec2 uv;
varying lowp vec4 color;

uniform mat4 Model;
uniform mat4 Projection;

void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    color = color0 / 255.0;
    uv = texcoord;
}"#;

const SSAA_FRAGMENT: &str = r#"#version 100
precision mediump float;

varying lowp vec4 color;
varying lowp vec2 uv;

uniform sampler2D Texture;
uniform vec2 texel_size;

void main() {
    vec2 h = texel_size * 0.5;
    vec4 c = (
        texture2D(Texture, uv + vec2(-h.x, -h.y)) +
        texture2D(Texture, uv + vec2( h.x, -h.y)) +
        texture2D(Texture, uv + vec2(-h.x,  h.y)) +
        texture2D(Texture, uv + vec2( h.x,  h.y))
    ) * 0.25;
    gl_FragColor = c * color;
}"#;

const COL_LANE_TAP: Color = Color::new(0.22, 0.74, 0.97, 1.0); // #38BDF8
const COL_LANE_HOLD: Color = Color::new(0.20, 0.83, 0.60, 1.0); // #34D399
const COL_LANE_DRAG: Color = Color::new(0.98, 0.80, 0.08, 1.0); // #FACC15
const COL_LANE_FLICK: Color = Color::new(0.96, 0.45, 0.71, 1.0); // #F472B6

#[inline]
fn ms_to_track_norm(ms: f32) -> f32 {
    let a = ms.abs().min(160.0);
    let mag = if a <= 80.0 {
        (a / 80.0) * 0.68
    } else {
        0.68 + ((a - 80.0) / 80.0) * 0.32
    };
    if ms < 0.0 {
        -mag
    } else {
        mag
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AspectMode {
    Native,
    Widescreen16x9,
    Tablet4x3,
    FitStage,
}

impl AspectMode {
    fn label(self) -> &'static str {
        match self {
            Self::Native => "原始",
            Self::Widescreen16x9 => "16:9",
            Self::Tablet4x3 => "4:3",
            Self::FitStage => "铺满",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Native => Self::Widescreen16x9,
            Self::Widescreen16x9 => Self::Tablet4x3,
            Self::Tablet4x3 => Self::FitStage,
            Self::FitStage => Self::Native,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusField {
    None,
    Search,
    SpeedInput,
}

#[derive(Clone, Debug)]
struct RawHoldStart {
    time: f64,
    perfect: bool,
}

#[derive(Clone, Debug)]
struct RawJudged {
    time: f64,
    kind: u8,
    diff: f64,
}

/// Unified per-note record combining chart geometry + replay events across all 4 note types.
#[derive(Clone, Debug)]
struct NoteTrackItem {
    line_id: u32,
    note_id: u32,
    /// `0 = Tap, 1 = Hold, 2 = Drag, 3 = Flick`
    lane: u8,
    note_time: f64,
    end_time: f64,
    /// Trigger timestamp (`HoldStart` or `Judged`)
    event_time: f64,
    /// Final judgement: `0 = Perfect, 1 = Good, 2 = Bad, 3 = Miss`
    kind: u8,
    /// Calibrated timing error in seconds (`hit_time - note_time`, `-` = Early, `+` = Late).
    /// Present ONLY for `Tap` (`kind <= 2`) and `Hold` (`HoldStart` head hit).
    /// `None` for `Drag`, `Flick`, and unhit `Miss` so latency curves & stats are never skewed.
    timed_diff: Option<f64>,
    /// Simultaneous multi-note chord flag
    multi: bool,
    hold_break_time: Option<f64>,
}

impl NoteTrackItem {
    fn lane_name(lane: u8) -> &'static str {
        match lane {
            1 => "Hold",
            2 => "Drag",
            3 => "Flick",
            _ => "Tap",
        }
    }

    fn lane_color(lane: u8) -> Color {
        match lane {
            1 => COL_LANE_HOLD,
            2 => COL_LANE_DRAG,
            3 => COL_LANE_FLICK,
            _ => COL_LANE_TAP,
        }
    }

    fn kind_label(kind: u8) -> &'static str {
        match kind {
            0 => "Perfect",
            1 => "Good",
            2 => "Bad",
            _ => "Miss",
        }
    }

    fn kind_color(kind: u8) -> Color {
        match kind {
            0 => StudioTheme::ACCENT,
            1 => StudioTheme::AMBER,
            2 => Color::new(0.98, 0.45, 0.24, 1.0),
            _ => StudioTheme::ROSE,
        }
    }

    fn marker_color(&self) -> Color {
        match self.kind {
            0 => Self::lane_color(self.lane),
            1 => StudioTheme::AMBER,
            2 => Color::new(0.98, 0.45, 0.24, 1.0),
            _ => StudioTheme::ROSE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListFilter {
    All,
    HasErrors,
    Playable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DebugTab {
    Diagnostics,
    Events,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventFilter {
    All,
    Errors,
    Judges,
    Touches,
}

#[derive(Clone, Debug)]
enum DebugEventKind {
    HoldStart {
        line_id: u32,
        note_id: u32,
        perfect: bool,
        diff_ms: f64,
    },
    Judged {
        line_id: u32,
        note_id: u32,
        lane: u8,
        kind: u8,
        diff_ms: Option<f64>,
        is_hold_break: bool,
    },
    TouchDown {
        finger_count: usize,
        pos: (f32, f32),
    },
    TouchUp {
        finger_count: usize,
        pos: (f32, f32),
    },
}

#[derive(Clone, Debug)]
struct DebugEventEntry {
    time: f64,
    note_item_idx: Option<usize>,
    kind: DebugEventKind,
}

/// Exact judgement parameters matching `judge.rs` (`Default` / `Enhanced` / `Challenge`).
#[derive(Clone, Copy, Debug)]
struct JudgeParams {
    mode: JudgeMode,
    spd: f64,
    perfect_range: f64,
    good_range: f64,
    bad_range: f64,
    flick_range: f64,
    tap_hold_half_x: f32,
    drag_flick_half_x: f32,
    hold_tail_lock_sec: f64,
}

impl JudgeParams {
    fn from_scene(mode: JudgeMode, eff_aspect: f32, spd: f64) -> Self {
        let spd = spd.max(0.05);
        match mode {
            JudgeMode::Enhanced | JudgeMode::Challenge => {
                let challenge = mode == JudgeMode::Challenge;
                let (perfect_range, good_range, bad_range) = if challenge {
                    (0.04, 0.09, 0.14)
                } else {
                    (0.08, 0.18, 0.22)
                };
                let flick_range = 1.75 * perfect_range;
                let k_scale = ((eff_aspect.max(0.5) as f64) / (16.0 / 9.0)).min(1.0);
                let tap_hold_half_x = ((1.9 * 0.1125) / k_scale) as f32;
                let drag_flick_half_x = ((2.1 * 0.1125) / k_scale) as f32;
                Self {
                    mode,
                    spd,
                    perfect_range,
                    good_range,
                    bad_range,
                    flick_range,
                    tap_hold_half_x,
                    drag_flick_half_x,
                    hold_tail_lock_sec: bad_range * spd,
                }
            }
            JudgeMode::Default => Self {
                mode,
                spd,
                perfect_range: LIMIT_PERFECT,
                good_range: LIMIT_GOOD,
                bad_range: LIMIT_BAD,
                flick_range: LIMIT_GOOD,
                tap_hold_half_x: TAP_HOLD_HALF_X,
                drag_flick_half_x: TAP_HOLD_HALF_X,
                hold_tail_lock_sec: LIMIT_BAD * spd,
            },
        }
    }

    fn mode_label(&self) -> &'static str {
        match self.mode {
            JudgeMode::Default => "默认",
            JudgeMode::Enhanced => "增强判定",
            JudgeMode::Challenge => "课题模式",
        }
    }

    fn half_hit_for_kind(&self, kind: &NoteKind, judge_area: f32) -> f32 {
        let base = match kind {
            NoteKind::Drag | NoteKind::Flick => self.drag_flick_half_x,
            _ => self.tap_hold_half_x,
        };
        (base * judge_area).max(0.01)
    }
}

pub fn parse_recorded_at_unix(recorded_at: &str, path: &Path) -> i64 {
    let s = recorded_at.trim();
    if !s.is_empty() {
        if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
            return dt.timestamp();
        }
        if let Ok(ts) = s.parse::<i64>() {
            return ts;
        }
        if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
            return ndt.and_utc().timestamp();
        }
        if let Ok(nd) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            if let Some(ndt) = nd.and_hms_opt(0, 0, 0) {
                return ndt.and_utc().timestamp();
            }
        }
    }
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_recorded_at_short(recorded_at: &str, path: &Path) -> String {
    let ts = parse_recorded_at_unix(recorded_at, path);
    if ts > 0 {
        if let Some(utc_dt) = DateTime::<Utc>::from_timestamp(ts, 0) {
            let local_dt = utc_dt.with_timezone(&Local);
            return local_dt.format("%m-%d %H:%M").to_string();
        }
    }
    let s = recorded_at.trim();
    if s.len() >= 10 {
        s[..10].to_string()
    } else if !s.is_empty() {
        s.to_string()
    } else {
        "--".to_string()
    }
}

pub fn load_sorted_rephi_entries() -> Vec<RephiInspectInfo> {
    let mut entries: Vec<RephiInspectInfo> = list_recent_rephis()
        .into_iter()
        .take(500)
        .filter_map(|p| inspect_rephi_manifest(&p).ok())
        .collect();
    sort_rephi_entries_desc(&mut entries);
    entries
}

pub fn sort_rephi_entries_desc(entries: &mut [RephiInspectInfo]) {
    entries.sort_by(|a, b| {
        let ta = parse_recorded_at_unix(&a.recorded_at, &a.path);
        let tb = parse_recorded_at_unix(&b.recorded_at, &b.path);
        tb.cmp(&ta).then_with(|| {
            let fa = a.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let fb = b.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            fb.cmp(fa)
        })
    });
}

fn filter_rephi_entries_ex<'a>(
    entries: &'a [RephiInspectInfo],
    query: &str,
    filter: ListFilter,
) -> Vec<&'a RephiInspectInfo> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| match filter {
            ListFilter::All => true,
            ListFilter::HasErrors => {
                e.summary.good > 0 || e.summary.bad > 0 || e.summary.miss > 0
            }
            ListFilter::Playable => e.cache_hit || e.has_embedded_chart,
        })
        .filter(|e| {
            if q.is_empty() {
                return true;
            }
            e.chart_name.to_lowercase().contains(&q)
                || e.chart_level.to_lowercase().contains(&q)
                || e.recorded_at.to_lowercase().contains(&q)
                || e.path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase().contains(&q))
                    .unwrap_or(false)
        })
        .collect()
}

pub fn filter_rephi_entries<'a>(
    entries: &'a [RephiInspectInfo],
    query: &str,
) -> Vec<&'a RephiInspectInfo> {
    filter_rephi_entries_ex(entries, query, ListFilter::All)
}

pub struct RephiPlayerScene {
    standalone: bool,
    icons: StudioIcons,

    sidebar_open: bool,
    debug_open: bool,
    debug_tab: DebugTab,
    debug_stage_overlay: bool,
    debug_note_overlay: bool,
    debug_touch_trails: bool,
    debug_judge_badges: bool,
    aspect_mode: AspectMode,
    focus: FocusField,

    entries: Vec<RephiInspectInfo>,
    search_query: String,
    list_filter: ListFilter,
    list_scroll: f32,
    list_dragging_scrollbar: bool,
    list_scroll_drag_offset: f32,

    active_path: Option<PathBuf>,
    chart_override: Option<PathBuf>,
    manifest: Option<RephiManifest>,
    native_aspect: f32,
    events: Vec<GameSyncEvent>,
    raw_hold_starts: HashMap<(u32, u32), RawHoldStart>,
    raw_judged: Vec<(u32, u32, RawJudged)>,
    note_items: Vec<NoteTrackItem>,
    note_item_map: HashMap<(u32, u32), usize>,
    touch_frames: Vec<(f64, Vec<(f32, f32)>)>,
    debug_events: Vec<DebugEventEntry>,
    event_filter: EventFilter,
    event_scroll: f32,
    event_follow: bool,
    event_dragging_scrollbar: bool,
    event_cursor: usize,

    load_task: crate::ext::LocalTask<Result<GameScene>>,
    game_scene: Option<GameScene>,
    render_target: Option<(u32, u32, RenderTarget)>,
    ssaa_material: Option<Material>,
    ssaa_init_attempted: bool,
    sim_clock: Arc<Mutex<f64>>,
    sim_tm: TimeManager,
    music_started: bool,

    stage_zoom: f32,
    stage_pan: (f32, f32),
    stage_panning: bool,
    stage_pan_anchor: Option<(f32, f32, f32, f32)>,

    playing: bool,
    play_time: f64,
    duration: f64,
    speed: f64,
    speed_input_buf: String,
    dragging_speed: bool,
    scrubbing_overview: bool,
    scrubbing_zoom_track: bool,
    zoom_drag_anchor: Option<(f32, f64)>,
    zoom_drag_moved: bool,
    track_half_window: f64,

    show_touches: bool,
    sfx_enabled: bool,
    pitch_preserve: bool,
    volume: f32,
    muted: bool,
    last_tick: Instant,

    selected_item_idx: Option<usize>,
    sim_perfect_ms: f64,
    sim_good_ms: f64,

    status_text: String,
    next_scene: Option<NextScene>,
    pop_requested: bool,
}

impl RephiPlayerScene {
    pub fn new(
        initial_path: Option<PathBuf>,
        chart_override: Option<PathBuf>,
        standalone: bool,
    ) -> Self {
        Self::new_with_entries(initial_path, chart_override, standalone, None)
    }

    pub fn new_with_entries(
        initial_path: Option<PathBuf>,
        chart_override: Option<PathBuf>,
        standalone: bool,
        preloaded_entries: Option<Vec<RephiInspectInfo>>,
    ) -> Self {
        let sim_clock = Arc::new(Mutex::new(0.0f64));
        let sim_clock_clone = Arc::clone(&sim_clock);
        let sim_tm = TimeManager::manual(Box::new(move || *sim_clock_clone.lock().unwrap()));

        if !standalone {
            crate::rephi::set_offline_ui_active(true);
        }

        let mut scene = Self {
            standalone,
            icons: StudioIcons::default(),

            sidebar_open: true,
            debug_open: false,
            debug_tab: DebugTab::Diagnostics,
            debug_stage_overlay: true,
            debug_note_overlay: true,
            debug_touch_trails: true,
            debug_judge_badges: true,
            aspect_mode: AspectMode::Native,
            focus: FocusField::None,

            entries: Vec::new(),
            search_query: String::new(),
            list_filter: ListFilter::All,
            list_scroll: 0.0,
            list_dragging_scrollbar: false,
            list_scroll_drag_offset: 0.0,

            active_path: None,
            chart_override,
            manifest: None,
            native_aspect: 16.0 / 9.0,
            events: Vec::new(),
            raw_hold_starts: HashMap::new(),
            raw_judged: Vec::new(),
            note_items: Vec::new(),
            note_item_map: HashMap::new(),
            touch_frames: Vec::new(),
            debug_events: Vec::new(),
            event_filter: EventFilter::All,
            event_scroll: 0.0,
            event_follow: true,
            event_dragging_scrollbar: false,
            event_cursor: 0,

            load_task: None,
            game_scene: None,
            render_target: None,
            ssaa_material: None,
            ssaa_init_attempted: false,
            sim_clock,
            sim_tm,
            music_started: false,

            stage_zoom: 1.0,
            stage_pan: (0.0, 0.0),
            stage_panning: false,
            stage_pan_anchor: None,

            playing: false,
            play_time: 0.0,
            duration: 1.0,
            speed: 1.0,
            speed_input_buf: "1.00".to_string(),
            dragging_speed: false,
            scrubbing_overview: false,
            scrubbing_zoom_track: false,
            zoom_drag_anchor: None,
            zoom_drag_moved: false,
            track_half_window: 2.0,

            show_touches: true,
            sfx_enabled: true,
            pitch_preserve: true,
            volume: 0.75,
            muted: false,
            last_tick: Instant::now(),

            selected_item_idx: None,
            sim_perfect_ms: 80.0,
            sim_good_ms: 160.0,

            status_text: "未加载回放".to_string(),
            next_scene: None,
            pop_requested: false,
        };

        if let Some(entries) = preloaded_entries {
            scene.entries = entries;
        } else {
            scene.refresh_library();
        }
        if let Some(p) = initial_path {
            scene.open_rephi(p);
        } else if let Some(first) = scene.entries.first().map(|e| e.path.clone()) {
            scene.open_rephi(first);
        }
        scene
    }

    fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        }
    }

    fn refresh_library(&mut self) {
        self.entries = list_recent_rephis()
            .into_iter()
            .take(500)
            .filter_map(|p| inspect_rephi_manifest(&p).ok())
            .collect();
        sort_rephi_entries_desc(&mut self.entries);
    }

    fn current_judge_params(&self) -> JudgeParams {
        let mode = self
            .manifest
            .as_ref()
            .map(|m| m.config.judge_mode)
            .unwrap_or(JudgeMode::Default);
        let eff_aspect = self
            .game_scene
            .as_ref()
            .map(|gs| gs.res.aspect_ratio)
            .unwrap_or(self.native_aspect);
        let spd = self
            .manifest
            .as_ref()
            .map(|m| m.config.speed as f64)
            .unwrap_or(1.0);
        JudgeParams::from_scene(mode, eff_aspect, spd)
    }

    fn reset_stage_view(&mut self) {
        self.stage_zoom = 1.0;
        self.stage_pan = (0.0, 0.0);
        self.stage_panning = false;
        self.stage_pan_anchor = None;
    }

    fn open_rephi(&mut self, path: PathBuf) {
        self.stop_audio();
        self.playing = false;
        self.game_scene = None;
        self.load_task = None;
        self.event_cursor = 0;
        self.play_time = 0.0;
        self.selected_item_idx = None;
        self.debug_events.clear();
        self.event_scroll = 0.0;
        self.reset_stage_view();
        self.active_path = Some(path.clone());

        match load_rephi(&path, self.chart_override.as_deref()) {
            Ok((manifest, events, work_dir)) => {
                self.duration = manifest.duration.max(0.5);
                self.native_aspect = manifest
                    .config
                    .aspect_ratio
                    .unwrap_or(manifest.info.aspect_ratio)
                    .clamp(1.0, 2.45);

                self.raw_hold_starts.clear();
                self.raw_judged.clear();
                self.note_items.clear();
                self.note_item_map.clear();
                self.touch_frames.clear();

                for ev in &events {
                    if let GameSyncEvent::Frame {
                        res_time,
                        paused,
                        touches,
                        judgements,
                        ..
                    } = ev
                    {
                        let ft = (*res_time).max(0.0);
                        if !*paused {
                            self.touch_frames.push((ft, touches.clone()));
                        }
                        for j in judgements {
                            match *j {
                                MirrorJudgeEvent::HoldStart {
                                    time,
                                    line_id,
                                    note_id,
                                    perfect,
                                } => {
                                    let t = if time > 0.0 { time } else { ft };
                                    self.raw_hold_starts
                                        .entry((line_id, note_id))
                                        .or_insert(RawHoldStart { time: t, perfect });
                                }
                                MirrorJudgeEvent::Judged {
                                    time,
                                    line_id,
                                    note_id,
                                    kind,
                                    diff,
                                } => {
                                    let t = if time > 0.0 { time } else { ft };
                                    let d = if diff.is_finite() { diff } else { 0.0 };
                                    self.raw_judged.push((
                                        line_id,
                                        note_id,
                                        RawJudged {
                                            time: t,
                                            kind,
                                            diff: d,
                                        },
                                    ));
                                }
                            }
                        }
                    }
                }

                let mut cfg = manifest.config.clone();
                cfg.mods.remove(crate::config::Mods::AUTOPLAY);
                cfg.interactive = false;
                cfg.offline_mode = true;
                cfg.offset = 0.0;
                cfg.volume_music = self.effective_volume();
                cfg.volume_sfx = if self.sfx_enabled {
                    self.effective_volume()
                } else {
                    0.0
                };
                cfg.speed = self.speed as f32;

                let info = manifest.info.clone();
                let dir_clone = work_dir;
                self.status_text = format!("加载中: {}", manifest.chart_name);
                self.manifest = Some(manifest);
                self.events = events;
                self.load_task = Some(Box::pin(async move {
                    let fs = fs::fs_from_file(&dir_clone)?;
                    let loading = LoadingScene::new(
                        GameMode::View,
                        info,
                        cfg,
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
                self.manifest = inspect_rephi_manifest(&path).ok().map(|i| RephiManifest {
                    version: i.version,
                    chart_hash: i.chart_hash,
                    chart_name: i.chart_name,
                    recorded_at: i.recorded_at,
                    info: Default::default(),
                    config: Default::default(),
                    duration: i.duration,
                    summary: i.summary,
                    judgements: Vec::new(),
                    touches: Vec::new(),
                });
                self.events.clear();
                self.raw_hold_starts.clear();
                self.raw_judged.clear();
                self.note_items.clear();
                self.note_item_map.clear();
                self.touch_frames.clear();
                self.status_text = format!("加载失败: {err}");
            }
        }
    }

    /// Build 4-lane `NoteTrackItem` index with exact per-type latency calibration:
    /// - `Tap`: timing diff from `Judged.diff` (`hit_time - note.time` fallback if legacy `diff == 0`)
    /// - `Hold`: timing diff strictly from `HoldStart.time - note.time` (NEVER from tail `Judged`!)
    /// - `Drag` / `Flick`: `timed_diff = None` (sweep notes never skew latency track or mean/stddev)
    fn build_calibrated_note_items(&mut self) {
        let Some(ref gs) = self.game_scene else {
            return;
        };
        let mut judged_map: HashMap<(u32, u32), RawJudged> =
            HashMap::with_capacity(self.raw_judged.len());
        for &(lid, nid, ref rj) in &self.raw_judged {
            judged_map.insert((lid, nid), rj.clone());
        }

        let mut items = Vec::new();
        for (lid, line) in gs.chart.lines.iter().enumerate() {
            for (nid, note) in line.notes.iter().enumerate() {
                if note.fake {
                    continue;
                }
                let key = (lid as u32, nid as u32);
                let (lane, end_time) = match note.kind {
                    NoteKind::Click => (0u8, note.time),
                    NoteKind::Hold { end_time, .. } => (1u8, end_time.max(note.time)),
                    NoteKind::Drag => (2u8, note.time),
                    NoteKind::Flick => (3u8, note.time),
                };

                let hs = self.raw_hold_starts.get(&key);
                let rj = judged_map.get(&key);
                if hs.is_none() && rj.is_none() {
                    continue;
                }

                let kind = rj
                    .map(|j| j.kind)
                    .or_else(|| hs.map(|h| if h.perfect { 0 } else { 1 }))
                    .unwrap_or(3);

                let (event_time, timed_diff, hold_break_time) = match lane {
                    0 => {
                        // Tap: genuine tap timing offset (`-` = Early, `+` = Late)
                        let jt = rj.map(|j| j.time).unwrap_or(note.time);
                        let td = if kind <= 2 {
                            let raw_d = rj.map(|j| j.diff).unwrap_or(0.0);
                            let d = if raw_d.abs() > 1e-6 {
                                raw_d
                            } else {
                                jt - note.time
                            };
                            Some(d.clamp(-0.22, 0.22))
                        } else {
                            None
                        };
                        (jt, td, None)
                    }
                    1 => {
                        // Hold: head timing offset comes ONLY from HoldStart!
                        let td = hs.map(|h| (h.time - note.time).clamp(-0.22, 0.22));
                        let evt_t = hs
                            .map(|h| h.time)
                            .or_else(|| rj.map(|j| j.time))
                            .unwrap_or(note.time);
                        let brk_t = if kind == 3 {
                            hs.and(rj.map(|j| j.time))
                        } else {
                            None
                        };
                        (evt_t, td, brk_t)
                    }
                    _ => {
                        // Drag & Flick: auto-Perfect sweep notes — no tap timing error
                        let jt = rj.map(|j| j.time).unwrap_or(note.time);
                        (jt, None, None)
                    }
                };

                items.push(NoteTrackItem {
                    line_id: lid as u32,
                    note_id: nid as u32,
                    lane,
                    note_time: note.time,
                    end_time,
                    event_time,
                    kind,
                    timed_diff,
                    multi: note.multiple_hint,
                    hold_break_time,
                });
            }
        }

        items.sort_by(|a, b| {
            a.note_time
                .total_cmp(&b.note_time)
                .then_with(|| a.lane.cmp(&b.lane))
        });

        // Mark simultaneous chords (`|dt| <= 2ms`) even if chart didn't set `multiple_hint`
        let n = items.len();
        for i in 0..n {
            if i + 1 < n && (items[i + 1].note_time - items[i].note_time).abs() <= 0.002 {
                items[i].multi = true;
                items[i + 1].multi = true;
            }
        }

        let mut map = HashMap::with_capacity(items.len());
        for (idx, it) in items.iter().enumerate() {
            map.insert((it.line_id, it.note_id), idx);
        }
        self.note_items = items;
        self.note_item_map = map;

        // Build unified chronological Debug Event Stream matching exact replay event order
        let mut devents: Vec<DebugEventEntry> = Vec::with_capacity(
            self.raw_hold_starts.len() + self.raw_judged.len() + self.touch_frames.len() / 4,
        );
        let mut prev_touches: Vec<(f32, f32)> = Vec::new();
        for ev in &self.events {
            let GameSyncEvent::Frame {
                res_time,
                touches,
                judgements,
                ..
            } = ev
            else {
                continue;
            };
            let ft = (*res_time).max(0.0);

            // Detect touch-down transitions (new finger not within 0.22 NDC of any previous finger)
            for &(px, py) in touches {
                let existed = prev_touches
                    .iter()
                    .any(|&(ppx, ppy)| (ppx - px).hypot(ppy - py) < 0.22);
                if !existed {
                    devents.push(DebugEventEntry {
                        time: ft,
                        note_item_idx: None,
                        kind: DebugEventKind::TouchDown {
                            finger_count: touches.len(),
                            pos: (px, py),
                        },
                    });
                }
            }
            // Detect touch-up transitions (previous finger not within 0.22 NDC of any current finger)
            for &(ppx, ppy) in &prev_touches {
                let still_down = touches
                    .iter()
                    .any(|&(px, py)| (px - ppx).hypot(py - ppy) < 0.22);
                if !still_down {
                    devents.push(DebugEventEntry {
                        time: ft,
                        note_item_idx: None,
                        kind: DebugEventKind::TouchUp {
                            finger_count: touches.len(),
                            pos: (ppx, ppy),
                        },
                    });
                }
            }
            prev_touches = touches.clone();

            // Record exact judgement events in original execution order
            for j in judgements {
                match *j {
                    MirrorJudgeEvent::HoldStart {
                        time,
                        line_id,
                        note_id,
                        perfect,
                    } => {
                        let jt = if time > 0.0 { time } else { ft };
                        let item_idx = self.note_item_map.get(&(line_id, note_id)).copied();
                        let diff_ms = item_idx
                            .and_then(|i| self.note_items.get(i))
                            .map(|it| (jt - it.note_time) * 1000.0)
                            .unwrap_or(0.0);
                        devents.push(DebugEventEntry {
                            time: jt,
                            note_item_idx: item_idx,
                            kind: DebugEventKind::HoldStart {
                                line_id,
                                note_id,
                                perfect,
                                diff_ms,
                            },
                        });
                    }
                    MirrorJudgeEvent::Judged {
                        time,
                        line_id,
                        note_id,
                        kind,
                        diff,
                    } => {
                        let jt = if time > 0.0 { time } else { ft };
                        let item_idx = self.note_item_map.get(&(line_id, note_id)).copied();
                        let (lane, diff_ms, is_hold_break) = item_idx
                            .and_then(|i| self.note_items.get(i))
                            .map(|it| {
                                let d_ms = if it.lane == 0 && kind <= 2 {
                                    Some(if diff.is_finite() && diff.abs() > 1e-6 {
                                        diff * 1000.0
                                    } else {
                                        (jt - it.note_time) * 1000.0
                                    })
                                } else {
                                    None
                                };
                                (it.lane, d_ms, it.hold_break_time.is_some() && kind == 3)
                            })
                            .unwrap_or((0, None, false));
                        devents.push(DebugEventEntry {
                            time: jt,
                            note_item_idx: item_idx,
                            kind: DebugEventKind::Judged {
                                line_id,
                                note_id,
                                lane,
                                kind,
                                diff_ms,
                                is_hold_break,
                            },
                        });
                    }
                }
            }
        }
        self.debug_events = devents;
    }

    #[inline]
    fn chart_total_offset(gs: &GameScene) -> f64 {
        gs.offset() as f64
    }

    fn stop_audio(&mut self) {
        self.music_started = false;
        if let Some(gs) = self.game_scene.as_mut() {
            let _ = gs.music.pause();
        }
    }

    fn set_speed(&mut self, new_speed: f64) {
        let clamped = (new_speed.clamp(0.05, 3.00) * 100.0).round() / 100.0;
        self.speed = clamped;
        self.speed_input_buf = format!("{clamped:.2}");
        self.rebuild_music_for_speed_and_volume();
    }

    fn rebuild_music_for_speed_and_volume(&mut self) {
        let rate = self.speed;
        let vol = self.effective_volume();
        if let Some(gs) = self.game_scene.as_mut() {
            let raw_music_t = self.play_time + Self::chart_total_offset(gs);
            gs.res.config.speed = rate as f32;
            gs.res.config.volume_music = vol;
            gs.res.config.volume_sfx = if self.sfx_enabled { vol } else { 0.0 };
            let _ = gs.music.pause();
            self.music_started = false;
            if let Ok(m) = gs.res.audio.create_music(
                gs.res.music.clone(),
                MusicParams {
                    amplifier: vol as _,
                    playback_rate: rate,
                    pitch_preserve: self.pitch_preserve,
                    ..Default::default()
                },
            ) {
                gs.music = m;
                if raw_music_t >= 0.0 {
                    let _ = gs.music.seek_to(raw_music_t);
                    if self.playing {
                        let _ = gs.music.play();
                        self.music_started = true;
                    }
                }
            }
        }
    }

    fn set_playing(&mut self, play: bool) {
        if self.game_scene.is_none() {
            self.playing = false;
            self.music_started = false;
            return;
        }
        if play && self.play_time >= self.duration - 0.001 {
            self.seek_to(0.0);
        }
        self.playing = play;
        self.last_tick = Instant::now();
        if let Some(gs) = self.game_scene.as_mut() {
            let raw_music_t = self.play_time + Self::chart_total_offset(gs);
            if play {
                if raw_music_t >= 0.0 {
                    let _ = gs.music.seek_to(raw_music_t);
                    let _ = gs.music.play();
                    self.music_started = true;
                } else {
                    let _ = gs.music.pause();
                    self.music_started = false;
                }
            } else {
                let _ = gs.music.pause();
                self.music_started = false;
                // Keep exact chart state locked at `self.play_time` on pause without jumping
                gs.res.time = self.play_time;
                gs.chart.update(&mut gs.res);
                gs.last_update_time = self.sim_tm.real_time();
            }
        }
    }

    fn seek_to(&mut self, target_sec: f64) {
        self.seek_to_ex(target_sec, true);
    }

    fn seek_to_ex(&mut self, target_sec: f64, sync_audio: bool) {
        let t = target_sec.clamp(0.0, self.duration.max(0.01));
        self.play_time = t;

        let show_raw_touches = self.show_touches && !(self.debug_open && self.debug_stage_overlay);
        if let Some(gs) = self.game_scene.as_mut() {
            let chart_offset = Self::chart_total_offset(gs);
            let raw_music_t = t + chart_offset;
            *self.sim_clock.lock().unwrap() = t;
            self.sim_tm.speed = 1.0;
            self.sim_tm.seek_to(raw_music_t);

            gs.force_playing_for_offline();
            gs.chart.reset();
            gs.judge.reset();
            gs.bad_notes.clear();
            gs.touch_points.clear();
            gs.res.emitter.clear();
            gs.res.time = t;
            gs.res.alpha = 1.0;

            let mut cur = 0usize;
            let mut latest_touches: Vec<(f32, f32)> = Vec::new();
            while cur < self.events.len() {
                let ev = &self.events[cur];
                if let GameSyncEvent::Frame {
                    res_time,
                    paused,
                    touches,
                    judgements,
                    ..
                } = ev
                {
                    if *res_time > t + 1e-6 {
                        break;
                    }
                    if !*paused {
                        latest_touches = touches.clone();
                    }
                    for j in judgements {
                        apply_offline_judgement_ex(gs, j, false);
                    }
                }
                cur += 1;
            }
            self.event_cursor = cur;
            // Finalize past pre-judged Holds and advance active Hold particle timers to `t`
            // so seeking never leaves stale Holds emitting catch-up particles.
            for line in &mut gs.chart.lines {
                for note in &mut line.notes {
                    if let NoteKind::Hold { end_time, .. } = note.kind {
                        if t >= end_time {
                            if matches!(note.judge, JudgeStatus::Hold(_, _, _, true, _)) {
                                note.judge = JudgeStatus::Judged;
                            }
                        } else if let JudgeStatus::Hold(_, ref mut at, ..) = note.judge {
                            *at = t + 0.15;
                        }
                    }
                }
            }
            if show_raw_touches {
                gs.touch_points = latest_touches;
            }
            let _ = gs.update(&mut self.sim_tm);
            gs.res.time = t;
            gs.chart.update(&mut gs.res);
            gs.res.emitter.clear();
            gs.bad_notes.clear();
            gs.last_update_time = self.sim_tm.real_time();
            if t < gs.res.track_length {
                gs.res.alpha = 1.0;
            }

            if sync_audio {
                if raw_music_t >= 0.0 {
                    let _ = gs.music.seek_to(raw_music_t);
                    if self.playing {
                        let _ = gs.music.play();
                        self.music_started = true;
                    } else {
                        let _ = gs.music.pause();
                        self.music_started = false;
                    }
                } else {
                    let _ = gs.music.pause();
                    self.music_started = false;
                }
            } else {
                let _ = gs.music.pause();
                self.music_started = false;
            }
        } else {
            *self.sim_clock.lock().unwrap() = t;
            self.sim_tm.speed = 1.0;
            self.sim_tm.seek_to(t);
        }
    }

    fn jump_to_adjacent_error(&mut self, forward: bool) {
        if self.note_items.is_empty() {
            return;
        }
        let eps = 0.0005;
        let found = if forward {
            self.note_items
                .iter()
                .enumerate()
                .find(|(_, r)| r.kind >= 1 && r.event_time > self.play_time + eps)
        } else {
            self.note_items
                .iter()
                .enumerate()
                .rev()
                .find(|(_, r)| r.kind >= 1 && r.event_time < self.play_time - eps)
        };
        if let Some((idx, rec)) = found {
            let target_t = rec.hold_break_time.unwrap_or(rec.event_time);
            self.selected_item_idx = Some(idx);
            self.set_playing(false);
            self.seek_to(target_t);
        }
    }

    fn play_hit_sfx(gs: &mut GameScene, jev: &MirrorJudgeEvent, vol: f32) {
        if vol <= 0.001 {
            return;
        }
        let params = PlaySfxParams { amplifier: vol };
        match *jev {
            MirrorJudgeEvent::HoldStart { .. } => {
                let _ = gs.res.sfx_click.play(params);
            }
            MirrorJudgeEvent::Judged {
                line_id,
                note_id,
                kind,
                ..
            } => {
                if kind <= 1 {
                    let kind_opt = gs
                        .chart
                        .lines
                        .get(line_id as usize)
                        .and_then(|l| l.notes.get(note_id as usize))
                        .map(|n| match n.kind {
                            NoteKind::Hold { .. } => 3u8,
                            NoteKind::Drag => 1u8,
                            NoteKind::Flick => 2u8,
                            NoteKind::Click => 0u8,
                        });
                    match kind_opt {
                        Some(3) => {} // Hold SFX already played on HoldStart
                        Some(1) => {
                            let _ = gs.res.sfx_drag.play(params);
                        }
                        Some(2) => {
                            let _ = gs.res.sfx_flick.play(params);
                        }
                        _ => {
                            let _ = gs.res.sfx_click.play(params);
                        }
                    }
                }
            }
        }
    }

    fn advance_playback(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;

        if !self.playing || self.scrubbing_overview || self.scrubbing_zoom_track {
            return;
        }
        if self.game_scene.is_none() {
            self.playing = false;
            return;
        }

        let next_t = self.play_time + dt * self.speed;
        if next_t >= self.duration {
            self.play_time = self.duration;
            self.set_playing(false);
        } else {
            self.play_time = next_t;
        }

        let chart_t = self.play_time;
        let show_raw_touches = self.show_touches && !(self.debug_open && self.debug_stage_overlay);
        let sfx_vol = if self.sfx_enabled {
            self.effective_volume()
        } else {
            0.0
        };

        let Some(gs) = self.game_scene.as_mut() else {
            return;
        };

        let chart_offset = Self::chart_total_offset(gs);
        let raw_music_t = chart_t + chart_offset;

        // Keep audio strictly locked to `play_time` (respecting negative chart.offset pre-roll
        // and correcting any drift from frame hitches or pitch-preserve stretching).
        if raw_music_t >= 0.0 {
            if !self.music_started {
                let _ = gs.music.seek_to(raw_music_t);
                let _ = gs.music.play();
                self.music_started = true;
            } else {
                let mpos = gs.music.position();
                let drift = mpos - raw_music_t;
                if drift.abs() > 0.060 {
                    let _ = gs.music.seek_to(raw_music_t);
                } else if drift.abs() > 0.008 {
                    self.play_time = (self.play_time + drift * 0.25).clamp(0.0, self.duration);
                }
            }
        } else if self.music_started {
            let _ = gs.music.pause();
            self.music_started = false;
        }

        let chart_t = self.play_time;
        let raw_music_t = chart_t + chart_offset;
        *self.sim_clock.lock().unwrap() = chart_t;
        self.sim_tm.speed = 1.0;
        self.sim_tm.seek_to(raw_music_t);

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
                if !*paused {
                    if show_raw_touches {
                        gs.touch_points = touches.clone();
                    } else {
                        gs.touch_points.clear();
                    }
                }
                let emit_fx = *res_time >= chart_t - 0.15;
                for j in judgements {
                    apply_offline_judgement_ex(gs, j, emit_fx);
                    if self.playing && emit_fx {
                        Self::play_hit_sfx(gs, j, sfx_vol);
                    }
                }
            }
            self.event_cursor += 1;
        }

        let _ = gs.update(&mut self.sim_tm);
        gs.res.time = chart_t;
        gs.chart.update(&mut gs.res);
        if chart_t < gs.res.track_length {
            gs.res.alpha = 1.0;
        }
    }

    fn launch_offline_render(&mut self) {
        let Some(path) = self.active_path.clone() else {
            return;
        };
        self.set_playing(false);
        let output_path = default_output_path_for(&path, 1920, 1080, 60);
        let cfg = OfflineRenderConfig {
            rephi_path: path,
            chart_override: self.chart_override.clone(),
            width: 1920,
            height: 1080,
            fps: 60,
            output_path,
            show_touches: self.show_touches,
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
            exit_on_finish: false,
        };
        self.next_scene = Some(NextScene::Overlay(Box::new(OfflineRenderScene::new(cfg))));
    }

    fn handle_dropped_files(&mut self) {
        let dropped = miniquad::take_dropped_files();
        for p in dropped {
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "rephi" {
                self.open_rephi(p);
                self.refresh_library();
            } else if ext == "pez" || ext == "zip" {
                self.chart_override = Some(p);
                if let Some(cur) = self.active_path.clone() {
                    self.open_rephi(cur);
                }
            }
        }
    }

    fn commit_speed_input(&mut self) {
        let cleaned = self
            .speed_input_buf
            .trim()
            .trim_end_matches('x')
            .trim_end_matches('X')
            .trim_end_matches('×')
            .trim();
        if let Ok(v) = cleaned.parse::<f64>() {
            if v.is_finite() {
                self.set_speed(v);
                return;
            }
        }
        self.speed_input_buf = format!("{:.2}", self.speed);
    }

    fn handle_keyboard(&mut self) {
        match self.focus {
            FocusField::Search => {
                while let Some(ch) = get_char_pressed() {
                    if !ch.is_control() {
                        self.search_query.push(ch);
                        self.list_scroll = 0.0;
                    }
                }
                if is_key_pressed(KeyCode::Backspace) {
                    self.search_query.pop();
                    self.list_scroll = 0.0;
                }
                if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::Enter) {
                    self.focus = FocusField::None;
                }
                return;
            }
            FocusField::SpeedInput => {
                while let Some(ch) = get_char_pressed() {
                    if (ch.is_ascii_digit() || ch == '.') && self.speed_input_buf.len() < 6 {
                        self.speed_input_buf.push(ch);
                    }
                }
                if is_key_pressed(KeyCode::Backspace) {
                    self.speed_input_buf.pop();
                }
                if is_key_pressed(KeyCode::Enter) {
                    self.commit_speed_input();
                    self.focus = FocusField::None;
                } else if is_key_pressed(KeyCode::Escape) {
                    self.speed_input_buf = format!("{:.2}", self.speed);
                    self.focus = FocusField::None;
                }
                return;
            }
            FocusField::None => {
                while get_char_pressed().is_some() {}
            }
        }

        let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        if is_key_pressed(KeyCode::Space) {
            self.set_playing(!self.playing);
        }
        if is_key_pressed(KeyCode::Left) {
            self.seek_to(self.play_time - if shift { 0.5 } else { 3.0 });
        }
        if is_key_pressed(KeyCode::Right) {
            self.seek_to(self.play_time + if shift { 0.5 } else { 3.0 });
        }
        if is_key_pressed(KeyCode::Comma) {
            self.set_playing(false);
            self.seek_to(self.play_time - if shift { 0.001 } else { 1.0 / 60.0 });
        }
        if is_key_pressed(KeyCode::Period) {
            self.set_playing(false);
            self.seek_to(self.play_time + if shift { 0.001 } else { 1.0 / 60.0 });
        }
        if is_key_pressed(KeyCode::LeftBracket) {
            self.set_speed(self.speed - if shift { 0.05 } else { 0.10 });
        }
        if is_key_pressed(KeyCode::RightBracket) {
            self.set_speed(self.speed + if shift { 0.05 } else { 0.10 });
        }
        if is_key_pressed(KeyCode::T) {
            self.show_touches = !self.show_touches;
            self.seek_to(self.play_time);
        }
        if is_key_pressed(KeyCode::D) {
            self.debug_open = !self.debug_open;
        }
        if is_key_pressed(KeyCode::E) {
            if !self.debug_open {
                self.debug_open = true;
                self.debug_tab = DebugTab::Events;
            } else if self.debug_tab == DebugTab::Events {
                self.debug_tab = DebugTab::Diagnostics;
            } else {
                self.debug_tab = DebugTab::Events;
            }
        }
        if is_key_pressed(KeyCode::N) {
            self.jump_to_adjacent_error(true);
        }
        if is_key_pressed(KeyCode::P) {
            self.jump_to_adjacent_error(false);
        }
        if is_key_pressed(KeyCode::Key0) {
            self.reset_stage_view();
        }
        if self.sidebar_open && (is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::Down)) {
            let filtered: Vec<PathBuf> =
                filter_rephi_entries_ex(&self.entries, &self.search_query, self.list_filter)
                    .into_iter()
                    .map(|e| e.path.clone())
                    .collect();
            if !filtered.is_empty() {
                let cur_idx = self
                    .active_path
                    .as_ref()
                    .and_then(|ap| filtered.iter().position(|p| p == ap));
                let next_idx = if is_key_pressed(KeyCode::Down) {
                    cur_idx.map(|i| (i + 1).min(filtered.len() - 1)).unwrap_or(0)
                } else {
                    cur_idx.map(|i| i.saturating_sub(1)).unwrap_or(0)
                };
                let target_path = filtered[next_idx].clone();
                if self.active_path.as_ref() != Some(&target_path) {
                    self.open_rephi(target_path);
                    let row_step = 62.0;
                    let target_top = next_idx as f32 * row_step;
                    if target_top < self.list_scroll {
                        self.list_scroll = target_top;
                    } else if target_top + row_step > self.list_scroll + 320.0 {
                        self.list_scroll = (target_top - 240.0).max(0.0);
                    }
                }
            }
        }
        if is_key_pressed(KeyCode::M) {
            self.muted = !self.muted;
            self.rebuild_music_for_speed_and_volume();
        }
        if is_key_pressed(KeyCode::R) {
            self.set_playing(false);
            self.seek_to(0.0);
        }
        if is_key_pressed(KeyCode::Escape) {
            if self.stage_zoom > 1.01 {
                self.reset_stage_view();
            } else if !self.standalone {
                self.stop_audio();
                self.pop_requested = true;
            }
        }
    }

    fn ensure_ssaa_material(&mut self) {
        if self.ssaa_init_attempted {
            return;
        }
        self.ssaa_init_attempted = true;
        if let Ok(mat) = load_material(
            SSAA_VERTEX,
            SSAA_FRAGMENT,
            MaterialParams {
                pipeline_params: PipelineParams::default(),
                uniforms: vec![("texel_size".to_owned(), UniformType::Float2)],
                textures: Vec::new(),
            },
        ) {
            self.ssaa_material = Some(mat);
        }
    }

    fn desired_stage_aspect(&self, avail_w: f32, avail_h: f32) -> f32 {
        match self.aspect_mode {
            AspectMode::Native => self.native_aspect.clamp(1.0, 2.45),
            AspectMode::Widescreen16x9 => 16.0 / 9.0,
            AspectMode::Tablet4x3 => 4.0 / 3.0,
            AspectMode::FitStage => (avail_w / avail_h.max(1.0)).clamp(1.0, 2.45),
        }
    }

    fn render_stage_offscreen(&mut self, ui: &mut Ui, _target_aspect: f32, draw_w: f32, draw_h: f32, dpi: f32) {
        let Some(gs) = self.game_scene.as_mut() else {
            return;
        };

        // Unconditional 2x SSAA: exact 2x physical stage pixels per axis (4-in-1 box downsample).
        let phys_w = (draw_w * dpi).round().max(1.0) as u32;
        let phys_h = (draw_h * dpi).round().max(1.0) as u32;
        let rw = phys_w * 2;
        let rh = phys_h * 2;

        let need_recreate = self
            .render_target
            .as_ref()
            .map(|(w, h, _)| *w != rw || *h != rh)
            .unwrap_or(true);
        if need_recreate {
            let rt = render_target(rw, rh);
            rt.texture.set_filter(FilterMode::Linear);
            self.render_target = Some((rw, rh, rt));
            gs.res.last_vp = (0, 0, 0, 0);
        }
        let &(rt_w, rt_h, ref rt_handle) = self.render_target.as_ref().unwrap();
        let rt = rt_handle.clone();
        let actual_ar = rt_w as f32 / rt_h.max(1) as f32;

        if !gs.res.info.force_aspect_ratio {
            let prev_ar = gs.res.config.aspect_ratio.unwrap_or(0.0);
            if (prev_ar - actual_ar).abs() > 1e-4 {
                gs.res.config.aspect_ratio = Some(actual_ar);
                gs.res.last_vp = (0, 0, 0, 0);
            }
        }
        // Hide raw GameScene touch circles when stage debug overlay is active
        if self.debug_open && self.debug_stage_overlay {
            gs.touch_points.clear();
        }
        gs.res.camera.render_target = Some(rt.clone());
        if self.play_time < gs.res.track_length {
            gs.res.alpha = 1.0;
        }

        let raw_music_t = self.play_time + Self::chart_total_offset(gs);
        *self.sim_clock.lock().unwrap() = self.play_time;
        self.sim_tm.speed = 1.0;
        self.sim_tm.seek_to(raw_music_t);
        if !self.playing {
            // Freeze particle simulation while paused so hit effects stay on the exact paused frame
            gs.last_update_time = self.sim_tm.real_time();
        }

        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
        }
        set_global_ui_render_target(Some(rt.clone()));
        {
            let mut rt_ui = Ui::new(ui.text_painter, Some((0, 0, rt_w as i32, rt_h as i32)));
            set_camera(&Camera2D {
                zoom: vec2(1.0, -actual_ar),
                render_target: Some(rt),
                ..Default::default()
            });
            clear_background(BLACK);
            let _ = gs.render(&mut self.sim_tm, &mut rt_ui);
        }
        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
            gl.quad_gl.render_pass(None);
            gl.quad_gl.viewport(None);
            gl.quad_gl.scissor(None);
        }
        set_global_ui_render_target(None);
    }

    /// Evaluate targeted Flick telemetry (`(peak_speed, max_disp, min_dist_ratio)`) around `note_time ± flick_range`.
    fn analyze_flick_telemetry(&self, line_id: u32, note_id: u32, note_time: f64) -> Option<(f32, f32, f32)> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_hit = (params.drag_flick_half_x * note.judge_area).max(0.01);

        let win = (params.flick_range * params.spd).max(0.14);
        let t0 = (note_time - win).max(0.0);
        let t1 = note_time + win;
        let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < t0);
        let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= t1);
        let slice = &self.touch_frames[i0..i1];
        if slice.is_empty() {
            return Some((0.0, 0.0, 99.0));
        }

        let inv_opt = line.now_transform(&gs.res, &gs.chart.lines).try_inverse();
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);

        let mut min_dist_ratio = 99.0f32;
        let mut peak_speed = 0.0f32;
        let mut max_disp = 0.0f32;

        for (wi, &(ft, ref pts)) in slice.iter().enumerate() {
            for &(px, py) in pts {
                if let Some(ref inv) = inv_opt {
                    let lp = inv.transform_point(&Point::new(px, -py));
                    if lp.x.is_finite() && lp.y.is_finite() {
                        let ratio = (lp.x - note_x).abs() / half_hit;
                        if ratio < min_dist_ratio {
                            min_dist_ratio = ratio;
                        }
                    }
                }
                if wi > 0 {
                    if let Some(&(pt, ref prev_pts)) = slice[..wi]
                        .iter()
                        .rev()
                        .find(|(pt, _)| ft - *pt >= 0.012 && ft - *pt <= 0.070)
                    {
                        let dt = (ft - pt).max(0.001) as f32;
                        if let Some(&(ppx, ppy)) = prev_pts
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                        {
                            let disp = (px - ppx).hypot(py - ppy);
                            let spd = disp / dt;
                            if disp > max_disp {
                                max_disp = disp;
                            }
                            if spd > peak_speed {
                                peak_speed = spd;
                            }
                        }
                    }
                }
            }
        }
        Some((peak_speed, max_disp, min_dist_ratio))
    }

    /// Evaluate nearest touch spatial ratio (`min_dist_ratio`) around `event_time ± 60ms` for any note.
    fn analyze_nearest_touch_ratio(&self, line_id: u32, note_id: u32, event_time: f64, is_drag_flick: bool) -> Option<f32> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_base = if is_drag_flick {
            params.drag_flick_half_x
        } else {
            params.tap_hold_half_x
        };
        let half_hit = (half_base * note.judge_area).max(0.01);
        let inv = line.now_transform(&gs.res, &gs.chart.lines).try_inverse()?;
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);

        let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < (event_time - 0.060).max(0.0));
        let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= event_time + 0.060);
        let mut best = 99.0f32;
        for &(_, ref pts) in &self.touch_frames[i0..i1] {
            for &(px, py) in pts {
                let lp = inv.transform_point(&Point::new(px, -py));
                if lp.x.is_finite() {
                    best = best.min((lp.x - note_x).abs() / half_hit);
                }
            }
        }
        Some(best)
    }

    /// Evaluate targeted Hold break cause (`(had_finger, min_dist_ratio)`) at `break_time`.
    fn analyze_hold_break(&self, line_id: u32, note_id: u32, break_time: f64) -> Option<(bool, f32)> {
        let params = self.current_judge_params();
        let gs = self.game_scene.as_ref()?;
        let line = gs.chart.lines.get(line_id as usize)?;
        let note = line.notes.get(note_id as usize)?;
        let half_hit = (params.tap_hold_half_x * note.judge_area).max(0.01);

        let idx = self
            .touch_frames
            .partition_point(|(ft, _)| *ft <= break_time + 0.005);
        if idx == 0 {
            return Some((false, 99.0));
        }
        let (_, ref pts) = self.touch_frames[idx - 1];
        if pts.is_empty() {
            return Some((false, 99.0));
        }
        let inv = line.now_transform(&gs.res, &gs.chart.lines).try_inverse()?;
        let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);
        let mut best_ratio = 99.0f32;
        for &(px, py) in pts {
            let lp = inv.transform_point(&Point::new(px, -py));
            if lp.x.is_finite() {
                best_ratio = best_ratio.min((lp.x - note_x).abs() / half_hit);
            }
        }
        Some((true, best_ratio))
    }

    /// Render the stage debug overlay using the EXACT judgement order, state machine,
    /// and hitboxes from `judge.rs`. Returns `true` if the user clicked a note on stage.
    #[allow(clippy::too_many_arguments)]
    fn draw_stage_debug_overlay(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) -> bool {
        let params = self.current_judge_params();
        let (Some(gs), Some(&(rt_w, rt_h, _))) = (self.game_scene.as_mut(), self.render_target.as_ref()) else {
            return false;
        };
        let t = self.play_time;
        let eff_aspect = gs.res.aspect_ratio.max(0.5);

        // Map chart coordinates into the EXACT `gs.res.camera.viewport` sub-rect inside `rt`
        // so `force_aspect_ratio`, 4:3, and letterboxed charts align with 0px offset!
        let (vx, vy, vw, vh) = gs
            .res
            .camera
            .viewport
            .unwrap_or((0, 0, rt_w as i32, rt_h as i32));
        let rtw_f = rt_w.max(1) as f32;
        let rth_f = rt_h.max(1) as f32;
        let sub_x = dx + (vx as f32 / rtw_f) * dw;
        let sub_w = (vw as f32 / rtw_f) * dw;
        let sub_y = dy + ((rth_f - (vy + vh) as f32) / rth_f) * dh;
        let sub_h = (vh as f32 / rth_f) * dh;

        let map_pt = |cx: f32, cy: f32| -> (f32, f32) {
            let sx = sub_x + (cx + 1.0) * 0.5 * sub_w;
            let sy = sub_y + (cy * eff_aspect + 1.0) * 0.5 * sub_h;
            (sx, sy)
        };

        // Fetch current & immediately preceding touches to reconstruct `TouchPhase::Started`
        let cur_idx = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
        let cur_touches: &[(f32, f32)] = if cur_idx > 0 {
            &self.touch_frames[cur_idx - 1].1
        } else {
            &[]
        };
        let prev_frame_touches: &[(f32, f32)] = if cur_idx >= 2
            && (self.touch_frames[cur_idx - 1].0 - self.touch_frames[cur_idx - 2].0) <= 0.080
        {
            &self.touch_frames[cur_idx - 2].1
        } else {
            &[]
        };

        let show_notes = self.debug_note_overlay;
        let show_badges = self.debug_judge_badges;
        let show_trails = self.debug_touch_trails;

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum LinkTargetKind {
            /// Judgement just occurred at `hit_time` (Tap/Drag/Flick hit or HoldStart head hit)
            JudgedHit { lane: u8, kind: u8 },
            /// Active Hold sustain (head already hit, not yet tail-locked)
            HoldSustain,
        }

        struct LinkTarget {
            line_id: usize,
            note_id: usize,
            kind: LinkTargetKind,
            note_x: f32,
            half_hit: f32,
            tr: crate::core::Matrix,
            inv: crate::core::Matrix,
        }
        let mut link_targets: Vec<LinkTarget> = Vec::new();
        let mut clickable_notes: Vec<(usize, f32, f32)> = Vec::new();

        // Helper for readable dark-backed micro pill on stage
        let draw_tag = |ui: &mut Ui, cx: f32, cy: f32, text: &str, fg: Color, bg_alpha: f32| {
            let est_w = (text.chars().count() as f32 * 5.6 + 8.0).max(22.0);
            let h = 13.0;
            ctx.fill(
                ui,
                cx - est_w * 0.5,
                cy - h * 0.5,
                est_w,
                h,
                Color::new(0.03, 0.05, 0.09, bg_alpha),
            );
            ctx.stroke_box(
                ui,
                cx - est_w * 0.5,
                cy - h * 0.5,
                est_w,
                h,
                1.0,
                Color::new(fg.r, fg.g, fg.b, 0.55 * bg_alpha),
            );
            ui.text(text)
                .pos(ctx.ux(cx), ctx.uy(cy))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.8))
                .color(Color::new(fg.r, fg.g, fg.b, bg_alpha))
                .draw_using(&CODE_FONT);
        };

        // Helper for compact timing window gauge on judge line
        let perf_ms = params.perfect_range * 1000.0;
        let good_ms = params.good_range * 1000.0;
        let draw_timing_gauge = |ui: &mut Ui, cx: f32, cy: f32, diff_ms: f64, col: Color, alpha: f32| {
            let gw = 54.0f32;
            let gh = 4.0f32;
            let gx = cx - gw * 0.5;
            let gy = cy - gh * 0.5;
            ctx.fill(ui, gx, gy, gw, gh, Color::new(0.05, 0.08, 0.13, 0.85 * alpha));
            let p_frac = (perf_ms / good_ms.max(1.0)).clamp(0.1, 0.9) as f32;
            let p_off = (1.0 - p_frac) * 0.5;
            ctx.fill(
                ui,
                gx + gw * p_off,
                gy,
                gw * p_frac,
                gh,
                Color::new(0.22, 0.74, 0.98, 0.28 * alpha),
            );
            ctx.fill(ui, cx - 0.5, gy - 1.5, 1.0, gh + 3.0, Color::new(1.0, 1.0, 1.0, 0.65 * alpha));
            ctx.fill(ui, gx + gw * p_off, gy - 1.0, 1.0, gh + 2.0, Color::new(0.4, 0.85, 1.0, 0.5 * alpha));
            ctx.fill(ui, gx + gw * (1.0 - p_off), gy - 1.0, 1.0, gh + 2.0, Color::new(0.4, 0.85, 1.0, 0.5 * alpha));
            let norm = (diff_ms / (good_ms * 1.15).max(1.0)).clamp(-1.0, 1.0) as f32;
            let hx = cx + norm * (gw * 0.5);
            ctx.circle(hx, cy, 2.8, Color::new(col.r, col.g, col.b, alpha));
        };

        let mut note_clicked = false;
        let mut clicked_note_idx: Option<usize> = None;

        // Intersect stage clip rect with chart viewport sub-rect
        let sc_x = clip_x.max(sub_x);
        let sc_y = clip_y.max(sub_y);
        let sc_r = (clip_x + clip_w).min(sub_x + sub_w);
        let sc_b = (clip_y + clip_h).min(sub_y + sub_h);
        let sc_w = (sc_r - sc_x).max(0.0);
        let sc_h = (sc_b - sc_y).max(0.0);

        if sc_w <= 1.0 || sc_h <= 1.0 {
            return false;
        }

        ctx.with_scissor(ui, sc_x, sc_y, sc_w, sc_h, |ui| {
            for (lid, line) in gs.chart.lines.iter().enumerate() {
                if line.attach_ui.is_some() {
                    continue;
                }
                let tr = line.now_transform(&gs.res, &gs.chart.lines);
                let inv_opt = tr.try_inverse();
                let line_h = line.height.now() as f64;
                let incline_sin = line
                    .incline
                    .now_opt()
                    .map(|it| it.to_radians().sin())
                    .unwrap_or_default();
                let origin_w = tr.transform_point(&Point::new(0.0, 0.0));
                let normal_w = tr.transform_point(&Point::new(0.0, 0.055));
                let (ox, oy) = map_pt(origin_w.x, -origin_w.y);
                let (nx, ny) = map_pt(normal_w.x, -normal_w.y);

                let mut active_on_line = false;
                for (nid, note) in line.notes.iter().enumerate() {
                    if note.fake {
                        continue;
                    }
                    let note_x = note.object.translation.0.now_opt().unwrap_or(0.0);
                    let item_idx_opt = self.note_item_map.get(&(lid as u32, nid as u32)).copied();
                    let rec_opt = item_idx_opt.and_then(|idx| self.note_items.get(idx));
                    let is_selected = item_idx_opt.is_some() && item_idx_opt == self.selected_item_idx;

                    // --- 1. Persistent On-Line Detailed BAD / Early GOOD / Late GOOD / MISS Badge ---
                    if show_badges {
                        if let Some(rec) = rec_opt {
                            if rec.kind >= 1 {
                                let badge_t = rec.hold_break_time.unwrap_or(rec.event_time);
                                let since = t - badge_t;
                                if (-0.04..=0.60).contains(&since) {
                                    active_on_line = true;
                                    let fade = if since < 0.0 {
                                        1.0f32
                                    } else {
                                        (1.0 - (since as f32 / 0.60).powi(2)).clamp(0.18, 1.0)
                                    };
                                    let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    match rec.kind {
                                        1 => {
                                            let ms = rec.timed_diff.unwrap_or(0.0) * 1000.0;
                                            let (col, lbl) = if ms < 0.0 {
                                                (
                                                    Color::new(0.28, 0.82, 1.0, fade),
                                                    format!("EARLY GOOD {ms:+.0}ms"),
                                                )
                                            } else {
                                                (
                                                    Color::new(1.0, 0.78, 0.24, fade),
                                                    format!("LATE GOOD {ms:+.0}ms"),
                                                )
                                            };
                                            ctx.line(lx, ly, rx, ry, 2.4, col);
                                            ctx.circle(mx, my, 4.0, col);
                                            draw_tag(ui, mx, my - 19.0, &lbl, col, fade);
                                            draw_timing_gauge(ui, mx, my - 8.5, ms, col, fade);
                                        }
                                        2 => {
                                            let ms = rec.timed_diff.unwrap_or(0.0) * 1000.0;
                                            let dir = if ms < 0.0 { "早" } else { "晚" };
                                            let col = Color::new(1.0, 0.42, 0.24, fade);
                                            ctx.line(lx, ly, rx, ry, 2.6, col);
                                            ctx.diag_cross(ui, mx, my, 5.5, 2.0, col);
                                            draw_tag(
                                                ui,
                                                mx,
                                                my - 20.0,
                                                &format!("BAD({dir}) {ms:+.0}ms"),
                                                col,
                                                fade,
                                            );
                                            draw_timing_gauge(ui, mx, my - 9.0, ms, col, fade);
                                        }
                                        _ => {
                                            let col = Color::new(0.98, 0.26, 0.36, fade);
                                            let segs = 6;
                                            for s in 0..segs {
                                                if s % 2 == 0 {
                                                    let a0 = s as f32 / segs as f32;
                                                    let a1 = (s + 1) as f32 / segs as f32;
                                                    ctx.line(
                                                        lx + (rx - lx) * a0,
                                                        ly + (ry - ly) * a0,
                                                        lx + (rx - lx) * a1,
                                                        ly + (ry - ly) * a1,
                                                        2.2,
                                                        col,
                                                    );
                                                }
                                            }
                                            ctx.diag_cross(ui, mx, my, 6.0, 2.2, col);
                                            let cause = if rec.hold_break_time.is_some() {
                                                "MISS · 断连"
                                            } else if rec.lane == 3 {
                                                "MISS · FLICK"
                                            } else if rec.lane == 1 {
                                                "MISS · 漏按HOLD"
                                            } else {
                                                "MISS"
                                            };
                                            draw_tag(ui, mx, my - 15.0, cause, col, fade);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Register actually-judged hit targets (Tap/Drag/Flick hit or HoldStart head hit)
                    // ONLY at the moment judgement occurred (within 45ms window after hit) so lines
                    // are drawn strictly for the touch point that triggered the judgement.
                    if let Some(rec) = rec_opt {
                        let hit_occured = if rec.lane == 1 {
                            // Hold head hit happened if `timed_diff.is_some()` (i.e. HoldStart existed)
                            rec.timed_diff.is_some()
                        } else {
                            // Tap / Drag / Flick hit happened if `kind <= 2` (not Miss)
                            rec.kind <= 2
                        };
                        if hit_occured {
                            let since_hit = t - rec.event_time;
                            if (-0.005..=0.045).contains(&since_hit) {
                                if let Some(inv) = inv_opt {
                                    let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                                    link_targets.push(LinkTarget {
                                        line_id: lid,
                                        note_id: nid,
                                        kind: LinkTargetKind::JudgedHit {
                                            lane: rec.lane,
                                            kind: rec.kind,
                                        },
                                        note_x,
                                        half_hit,
                                        tr,
                                        inv,
                                    });
                                }
                            }
                        }
                    }

                    // --- 2. Active Hitbox & State-Accurate Note Overlay (Strictly obeying `note.judge`!) ---
                    // Already-judged notes (hit or missed) are DEAD: never draw active green hitboxes
                    // or register them as touch targets!
                    if matches!(note.judge, JudgeStatus::Judged) {
                        if is_selected {
                            let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                            let (mx, my) = map_pt(p_m.x, -p_m.y);
                            ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                        }
                        continue;
                    }

                    match note.kind {
                        NoteKind::Hold { end_time, .. } => {
                            let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                            match note.judge {
                                JudgeStatus::Hold(_perfect, _, _, pre_judge, _) => {
                                    // Hold head WAS hit: actively sustaining until `end_time`
                                    if t > end_time + 0.02 {
                                        continue;
                                    }
                                    active_on_line = true;
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    let lock_t = (end_time - params.hold_tail_lock_sec).max(note.time);
                                    let locked = pre_judge || t >= lock_t;

                                    if !locked {
                                        if let Some(inv) = inv_opt {
                                            link_targets.push(LinkTarget {
                                                line_id: lid,
                                                note_id: nid,
                                                kind: LinkTargetKind::HoldSustain,
                                                note_x,
                                                half_hit,
                                                tr,
                                                inv,
                                            });
                                        }
                                    }

                                    let min_ratio = inv_opt
                                        .as_ref()
                                        .map(|inv| {
                                            cur_touches
                                                .iter()
                                                .map(|&(px, py)| {
                                                    let lp = inv.transform_point(&Point::new(px, -py));
                                                    (lp.x - note_x).abs() / half_hit.max(0.01)
                                                })
                                                .fold(99.0f32, f32::min)
                                        })
                                        .unwrap_or(99.0);

                                    let col = if locked {
                                        StudioTheme::ACCENT
                                    } else if min_ratio <= 0.78 {
                                        StudioTheme::EMERALD
                                    } else if min_ratio <= 1.0 {
                                        StudioTheme::AMBER
                                    } else {
                                        StudioTheme::ROSE
                                    };

                                    ctx.line(lx, ly, rx, ry, 2.8, col);
                                    ctx.circle(lx, ly, 3.0, col);
                                    ctx.circle(rx, ry, 3.0, col);
                                    ctx.circle(mx, my, 2.6, WHITE);
                                    if is_selected {
                                        ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                                    }
                                    let rem_ms = ((lock_t - t).max(0.0) * 1000.0).round() as i64;
                                    let tag = if locked {
                                        "HOLD 已锁尾".to_string()
                                    } else if min_ratio <= 1.0 {
                                        format!("HOLD {min_ratio:.2}× -{rem_ms}ms")
                                    } else {
                                        format!("HOLD 脱手 -{rem_ms}ms")
                                    };
                                    draw_tag(ui, mx, my + 14.0, &tag, col, 0.92);
                                }
                                JudgeStatus::NotJudged => {
                                    // Hold head has NOT been hit yet: only active inside head judge window!
                                    let dt = note.time - t;
                                    let early_win = params.bad_range * params.spd;
                                    let late_win = params.good_range * params.spd;
                                    if dt > early_win + 0.04 || dt < -late_win - 0.02 {
                                        continue;
                                    }
                                    active_on_line = true;
                                    let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                                    let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                                    let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                                    let (lx, ly) = map_pt(p_l.x, -p_l.y);
                                    let (rx, ry) = map_pt(p_r.x, -p_r.y);
                                    let (mx, my) = map_pt(p_m.x, -p_m.y);
                                    if let Some(idx) = item_idx_opt {
                                        clickable_notes.push((idx, mx, my));
                                    }

                                    let col = if dt < 0.0 {
                                        StudioTheme::AMBER
                                    } else {
                                        COL_LANE_HOLD
                                    };
                                    ctx.line(lx, ly, rx, ry, 2.2, Color::new(col.r, col.g, col.b, 0.85));
                                    ctx.circle(lx, ly, 2.5, col);
                                    ctx.circle(rx, ry, 2.5, col);
                                    ctx.circle(mx, my, 2.2, WHITE);
                                    if is_selected {
                                        ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                                    }
                                    let tag = if dt >= 0.0 {
                                        format!("H 头判 +{:.0}ms", dt * 1000.0)
                                    } else {
                                        format!("H 晚窗 {:.0}ms", dt * 1000.0)
                                    };
                                    draw_tag(ui, mx, my + 14.0, &tag, col, 0.90);
                                }
                                _ => {}
                            }
                        }
                        _ => {
                            let dt = note.time - t;
                            let early_win = params.bad_range * params.spd;
                            let late_win = match note.kind {
                                NoteKind::Flick => params.flick_range * params.spd,
                                _ => params.good_range * params.spd,
                            };
                            if dt > early_win + 0.04 || dt < -late_win - 0.02 {
                                continue;
                            }
                            active_on_line = true;
                            let (base_col, prefix) = match note.kind {
                                NoteKind::Click => (COL_LANE_TAP, "T"),
                                NoteKind::Hold { .. } => (COL_LANE_HOLD, "H"),
                                NoteKind::Drag => (COL_LANE_DRAG, "D"),
                                NoteKind::Flick => (COL_LANE_FLICK, "F"),
                            };
                            let half_hit = params.half_hit_for_kind(&note.kind, note.judge_area);
                            let p_l = tr.transform_point(&Point::new(note_x - half_hit, 0.0));
                            let p_r = tr.transform_point(&Point::new(note_x + half_hit, 0.0));
                            let p_m = tr.transform_point(&Point::new(note_x, 0.0));
                            let (lx, ly) = map_pt(p_l.x, -p_l.y);
                            let (rx, ry) = map_pt(p_r.x, -p_r.y);
                            let (mx, my) = map_pt(p_m.x, -p_m.y);
                            if let Some(idx) = item_idx_opt {
                                clickable_notes.push((idx, mx, my));
                            }

                            let is_pre_judge = matches!(note.judge, JudgeStatus::PreJudge);

                            let col = if is_pre_judge {
                                StudioTheme::EMERALD
                            } else {
                                match rec_opt.map(|r| (r.kind, r.timed_diff.unwrap_or(0.0))) {
                                    Some((1, d)) if d < 0.0 => Color::new(0.28, 0.82, 1.0, 0.95),
                                    Some((1, _)) => Color::new(1.0, 0.78, 0.24, 0.95),
                                    Some((2, _)) => Color::new(1.0, 0.42, 0.24, 0.95),
                                    Some((3, _)) => Color::new(0.98, 0.26, 0.36, 0.95),
                                    _ => base_col,
                                }
                            };

                            let thick = if matches!(note.kind, NoteKind::Flick) { 2.4 } else { 1.8 };
                            ctx.line(lx, ly, rx, ry, thick, Color::new(col.r, col.g, col.b, 0.85));
                            ctx.circle(lx, ly, 2.3, col);
                            ctx.circle(rx, ry, 2.3, col);
                            ctx.circle(mx, my, 2.0, Color::new(1.0, 1.0, 1.0, 0.8));
                            if matches!(note.kind, NoteKind::Flick) {
                                ctx.circle_lines(mx, my, 6.5, 1.5, col);
                            }
                            if is_selected {
                                ctx.circle_lines(mx, my, 10.0, 1.8, WHITE);
                            }

                            if show_notes && dt > 0.002 {
                                let dy_h = ((note.height - line_h) / eff_aspect as f64 * note.speed) as f32;
                                let dir_y = if note.above { 1.0 } else { -1.0 };
                                let note_mat = tr
                                    * note.now_transform(
                                        &gs.res,
                                        &line.ctrl_obj.borrow(),
                                        dy_h * dir_y,
                                        incline_sin,
                                    );
                                let nw = note_mat.transform_point(&Point::new(0.0, 0.0));
                                let (nsx, nsy) = map_pt(nw.x, -nw.y);
                                if let Some(idx) = item_idx_opt {
                                    clickable_notes.push((idx, nsx, nsy));
                                }

                                ctx.line(
                                    nsx,
                                    nsy,
                                    mx,
                                    my,
                                    1.0,
                                    Color::new(col.r, col.g, col.b, 0.32),
                                );
                                let bw = 12.0f32;
                                let bh = 5.0f32;
                                ctx.stroke_box(
                                    ui,
                                    nsx - bw,
                                    nsy - bh,
                                    bw * 2.0,
                                    bh * 2.0,
                                    if is_selected { 2.0 } else { 1.4 },
                                    if is_selected { WHITE } else { Color::new(col.r, col.g, col.b, 0.90) },
                                );
                                ctx.circle(nsx, nsy, 2.2, WHITE);

                                let ntag = if is_pre_judge {
                                    format!("{prefix} 已触发")
                                } else {
                                    match rec_opt.map(|r| (r.kind, r.timed_diff.unwrap_or(0.0))) {
                                        Some((1, d)) if d < 0.0 => format!("E-G {:.0}", dt * 1000.0),
                                        Some((1, _)) => format!("L-G {:.0}", dt * 1000.0),
                                        Some((2, _)) => format!("BAD {:.0}", dt * 1000.0),
                                        Some((3, _)) => format!("MISS {:.0}", dt * 1000.0),
                                        _ => format!("{prefix}{:+.0}", dt * 1000.0),
                                    }
                                };
                                draw_tag(ui, nsx, nsy - 13.0, &ntag, col, 0.90);
                            } else if !show_badges || rec_opt.map_or(true, |r| r.kind == 0) {
                                let lbl = if is_pre_judge {
                                    format!("{prefix} 已触发")
                                } else {
                                    format!("{prefix}{:+.0}", dt * 1000.0)
                                };
                                draw_tag(ui, mx, my - 11.0, &lbl, col, 0.85);
                            }
                        }
                    }
                }

                if active_on_line
                    && ox >= sc_x - 40.0
                    && ox <= sc_x + sc_w + 40.0
                    && oy >= sc_y - 40.0
                    && oy <= sc_y + sc_h + 40.0
                {
                    ctx.line(ox, oy, nx, ny, 1.3, Color::new(0.56, 0.82, 1.0, 0.6));
                    ui.text(format!("L{lid}"))
                        .pos(ctx.ux(ox + 5.0), ctx.uy(oy + 5.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.2))
                        .color(Color::new(0.75, 0.88, 1.0, 0.82))
                        .draw_using(&CODE_FONT);
                }
            }

            // --- 3. Touch Visualization & EXACT `judge.rs` Sequential Touch-to-Note Matching ---
            if show_trails {
                let trail_win = 0.220f64;
                let trail_start = (t - trail_win).max(0.0);
                let i0 = self.touch_frames.partition_point(|(ft, _)| *ft < trail_start);
                let i1 = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
                let slice = &self.touch_frames[i0..i1];

                // Connected polyline segments between consecutive touch frames
                for wi in 1..slice.len() {
                    let (ft_prev, ref pts_prev) = slice[wi - 1];
                    let (ft_cur, ref pts_cur) = slice[wi];
                    if ft_cur - ft_prev > 0.080 {
                        continue;
                    }
                    let age_a = ((ft_cur - trail_start) / trail_win).clamp(0.08, 1.0) as f32;
                    let width = 1.0 + 1.8 * age_a;
                    for &(px, py) in pts_cur {
                        if let Some(&(ppx, ppy)) = pts_prev
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.28)
                        {
                            let (x0, y0) = map_pt(ppx, ppy);
                            let (x1, y1) = map_pt(px, py);
                            ctx.line(
                                x0,
                                y0,
                                x1,
                                y1,
                                width,
                                Color::new(0.22, 0.88, 0.72, 0.65 * age_a),
                            );
                        }
                    }
                }

                // Finger lift ghost: fingers present 10..90ms ago that are no longer down at `t`
                if let Some(&(prev_t, ref prev_pts)) = slice
                    .iter()
                    .rev()
                    .find(|(ft, _)| t - *ft >= 0.010 && t - *ft <= 0.090)
                {
                    let lift_fade = (1.0 - ((t - prev_t) as f32 / 0.090)).clamp(0.18, 0.75);
                    for &(gpx, gpy) in prev_pts {
                        let still_down = cur_touches
                            .iter()
                            .any(|&(cx, cy)| (cx - gpx).hypot(cy - gpy) < 0.22);
                        if !still_down {
                            let (gx, gy) = map_pt(gpx, gpy);
                            ctx.circle_lines(
                                gx,
                                gy,
                                12.0,
                                1.3,
                                Color::new(1.0, 0.68, 0.28, lift_fade),
                            );
                            draw_tag(
                                ui,
                                gx,
                                gy - 17.0,
                                "UP",
                                Color::new(1.0, 0.68, 0.28, 1.0),
                                lift_fade,
                            );
                        }
                    }
                }

                // Precompute per-touch state (started / velocity / flick)
                struct TouchInfo {
                    px: f32,
                    py: f32,
                    sx: f32,
                    sy: f32,
                    is_started: bool,
                    cur_spd: f32,
                    vel_vec: (f32, f32),
                    flick_ok: bool,
                }
                let touch_infos: Vec<TouchInfo> = cur_touches
                    .iter()
                    .map(|&(px, py)| {
                        let (sx, sy) = map_pt(px, py);
                        let is_started = !prev_frame_touches
                            .iter()
                            .any(|&(ppx, ppy)| (ppx - px).hypot(ppy - py) < 0.22);
                        let mut cur_spd = 0.0f32;
                        let mut vel_vec = (0.0f32, 0.0f32);
                        if let Some(&(prev_t, ref prev_pts)) = slice
                            .iter()
                            .rev()
                            .find(|(pt, _)| t - *pt >= 0.012 && t - *pt <= 0.065)
                        {
                            let dt_v = (t - prev_t).max(0.001) as f32;
                            if let Some(&(ppx, ppy)) = prev_pts
                                .iter()
                                .min_by(|a, b| {
                                    let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                    let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                            {
                                let vx = (px - ppx) / dt_v;
                                let vy = (py - ppy) / dt_v;
                                cur_spd = vx.hypot(vy);
                                vel_vec = (vx, vy);
                            }
                        }
                        let flick_ok = cur_spd >= FLICK_SPEED_THRESHOLD;
                        TouchInfo {
                            px,
                            py,
                            sx,
                            sy,
                            is_started,
                            cur_spd,
                            vel_vec,
                            flick_ok,
                        }
                    })
                    .collect();

                // Draw touch-to-note lines STRICTLY for:
                // 1) The exact touch point used when a judgement occurred (Tap / HoldStart / Drag / Flick)
                // 2) Touch points actively holding an in-progress (unlocked) Hold (`ratio <= 1.0`)
                let mut consumed_hit_touches: HashSet<usize> = HashSet::new();
                let mut drawn_pairs: HashSet<(usize, usize, usize)> = HashSet::new(); // (ti, line_id, note_id)

                // Pass 1: JudgedHit targets (pick the single triggering touch for each Tap/HoldStart/Drag/Flick hit)
                for tgt in &link_targets {
                    let LinkTargetKind::JudgedHit { lane, kind } = tgt.kind else {
                        continue;
                    };
                    let mut best: Option<(usize, f32, f32, f32, i32)> = None; // (ti, ratio, prx, pry, priority)
                    for (ti, ti_info) in touch_infos.iter().enumerate() {
                        if (lane == 0 || lane == 1) && consumed_hit_touches.contains(&ti) {
                            continue;
                        }
                        let lp = tgt.inv.transform_point(&Point::new(ti_info.px, -ti_info.py));
                        if !lp.x.is_finite() || !lp.y.is_finite() {
                            continue;
                        }
                        let ratio = (lp.x - tgt.note_x).abs() / tgt.half_hit.max(0.01);
                        if ratio > 1.0 {
                            continue;
                        }
                        // Priority: lower is better
                        let prio = match lane {
                            0 | 1 => if ti_info.is_started { 0 } else { 1 },
                            3 => if ti_info.flick_ok { 0 } else { 1 },
                            _ => 0,
                        };
                        let better = match best {
                            None => true,
                            Some((_, br, _, _, bp)) => prio < bp || (prio == bp && ratio < br),
                        };
                        if better {
                            let proj_w = tgt.tr.transform_point(&Point::new(lp.x, 0.0));
                            let (prx, pry) = map_pt(proj_w.x, -proj_w.y);
                            best = Some((ti, ratio, prx, pry, prio));
                        }
                    }
                    if let Some((ti, ratio, prx, pry, _)) = best {
                        if lane == 0 || lane == 1 {
                            consumed_hit_touches.insert(ti);
                        }
                        drawn_pairs.insert((ti, tgt.line_id, tgt.note_id));
                        let ti_info = &touch_infos[ti];
                        let lcol = NoteTrackItem::kind_color(kind);
                        let lcol_a = Color::new(lcol.r, lcol.g, lcol.b, 0.85);
                        ctx.line(ti_info.sx, ti_info.sy, prx, pry, 1.5, lcol_a);
                        ctx.circle(prx, pry, 2.8, lcol_a);
                        let mid_x = (ti_info.sx + prx) * 0.5;
                        let mid_y = (ti_info.sy + pry) * 0.5;
                        draw_tag(ui, mid_x, mid_y, &format!("{ratio:.2}×"), lcol_a, 0.90);
                    }
                }

                // Pass 2: Active HoldSustain targets (draw lines ONLY for touches actually inside the Hold hitbox `ratio <= 1.0`)
                for tgt in &link_targets {
                    if !matches!(tgt.kind, LinkTargetKind::HoldSustain) {
                        continue;
                    }
                    for (ti, ti_info) in touch_infos.iter().enumerate() {
                        if drawn_pairs.contains(&(ti, tgt.line_id, tgt.note_id)) {
                            continue;
                        }
                        let lp = tgt.inv.transform_point(&Point::new(ti_info.px, -ti_info.py));
                        if !lp.x.is_finite() || !lp.y.is_finite() {
                            continue;
                        }
                        let ratio = (lp.x - tgt.note_x).abs() / tgt.half_hit.max(0.01);
                        if ratio > 1.0 {
                            continue;
                        }
                        drawn_pairs.insert((ti, tgt.line_id, tgt.note_id));
                        let proj_w = tgt.tr.transform_point(&Point::new(lp.x, 0.0));
                        let (prx, pry) = map_pt(proj_w.x, -proj_w.y);
                        let lcol = Color::new(0.24, 0.90, 0.62, 0.78);
                        ctx.line(ti_info.sx, ti_info.sy, prx, pry, 1.3, lcol);
                        ctx.circle(prx, pry, 2.6, lcol);
                        let mid_x = (ti_info.sx + prx) * 0.5;
                        let mid_y = (ti_info.sy + pry) * 0.5;
                        draw_tag(ui, mid_x, mid_y, &format!("{ratio:.2}×"), lcol, 0.88);
                    }
                }

                // Draw active finger reticles, velocity vectors, and labels
                for (ti, ti_info) in touch_infos.iter().enumerate() {
                    let ring_col = if ti_info.is_started {
                        StudioTheme::ACCENT
                    } else if ti_info.flick_ok {
                        COL_LANE_FLICK
                    } else if ti_info.cur_spd > 0.25 {
                        StudioTheme::AMBER
                    } else {
                        StudioTheme::EMERALD
                    };

                    ctx.circle_lines(ti_info.sx, ti_info.sy, 14.0, 1.9, ring_col);
                    ctx.line(ti_info.sx - 6.0, ti_info.sy, ti_info.sx + 6.0, ti_info.sy, 1.1, Color::new(1.0, 1.0, 1.0, 0.6));
                    ctx.line(ti_info.sx, ti_info.sy - 6.0, ti_info.sx, ti_info.sy + 6.0, 1.1, Color::new(1.0, 1.0, 1.0, 0.6));
                    ctx.circle(ti_info.sx, ti_info.sy, 2.8, WHITE);
                    if ti_info.cur_spd > 0.18 {
                        let (ex, ey) = map_pt(
                            ti_info.px + ti_info.vel_vec.0 * 0.055,
                            ti_info.py + ti_info.vel_vec.1 * 0.055,
                        );
                        let v_col = if ti_info.flick_ok {
                            COL_LANE_FLICK
                        } else {
                            StudioTheme::AMBER
                        };
                        ctx.line(ti_info.sx, ti_info.sy, ex, ey, 2.3, v_col);
                        ctx.circle(ex, ey, 3.0, v_col);
                    }
                    let phase_tag = if ti_info.is_started { "DOWN " } else { "" };
                    draw_tag(
                        ui,
                        ti_info.sx + 38.0,
                        ti_info.sy - 12.0,
                        &format!("{phase_tag}T{ti} v={:.2}", ti_info.cur_spd),
                        ring_col,
                        0.92,
                    );
                }

                // --- 4. Lookahead Touch Preview (upcoming +140ms touchdowns & future motion path) ---
                let look_win = 0.140f64;
                let look_end = t + look_win;
                let f0 = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
                let f1 = self.touch_frames.partition_point(|(ft, _)| *ft <= look_end);
                let fut_slice = &self.touch_frames[f0..f1];

                if !fut_slice.is_empty() {
                    for wi in 0..fut_slice.len() {
                        let (ft_cur, ref pts_cur) = fut_slice[wi];
                        let prev_pts: &[(f32, f32)] = if wi == 0 {
                            cur_touches
                        } else {
                            &fut_slice[wi - 1].1
                        };
                        let prev_t = if wi == 0 { t } else { fut_slice[wi - 1].0 };
                        if ft_cur - prev_t > 0.080 {
                            continue;
                        }
                        let rem = ((look_end - ft_cur) / look_win).clamp(0.10, 1.0) as f32;
                        for &(px, py) in pts_cur {
                            if let Some(&(ppx, ppy)) = prev_pts
                                .iter()
                                .min_by(|a, b| {
                                    let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                    let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.28)
                            {
                                let (x0, y0) = map_pt(ppx, ppy);
                                let (x1, y1) = map_pt(px, py);
                                ctx.line(
                                    x0,
                                    y0,
                                    x1,
                                    y1,
                                    1.2,
                                    Color::new(0.56, 0.72, 1.0, 0.50 * rem),
                                );
                            }
                        }
                    }

                    let mut previewed: Vec<(f32, f32)> = cur_touches.to_vec();
                    for &(ft, ref pts) in fut_slice {
                        let dt_ms = ((ft - t) * 1000.0).round() as i64;
                        let prox = (1.0 - ((ft - t) / look_win) as f32).clamp(0.0, 1.0);
                        for &(px, py) in pts {
                            let matched = previewed
                                .iter()
                                .any(|&(epx, epy)| (epx - px).hypot(epy - py) < 0.22);
                            if !matched {
                                previewed.push((px, py));
                                let (fx, fy) = map_pt(px, py);
                                let pcol = Color::new(0.62, 0.78, 1.0, 0.35 + 0.58 * prox);
                                let outer_r = 12.0 + (1.0 - prox) * 14.0;
                                ctx.circle_lines(fx, fy, outer_r, 1.4, pcol);
                                ctx.circle_lines(fx, fy, 6.0, 1.2, Color::new(0.72, 0.86, 1.0, 0.55 + 0.35 * prox));
                                ctx.line(fx - 4.0, fy, fx + 4.0, fy, 1.1, pcol);
                                ctx.line(fx, fy - 4.0, fx, fy + 4.0, 1.1, pcol);
                                draw_tag(
                                    ui,
                                    fx,
                                    fy - outer_r - 8.0,
                                    &format!("+{dt_ms}ms"),
                                    Color::new(0.66, 0.82, 1.0, 1.0),
                                    0.45 + 0.50 * prox,
                                );
                            }
                        }
                    }
                }
            }

            // --- 5. Stage Hover Inspector & Click-to-Select Note ---
            if ctx.hovered(clip_x, clip_y, clip_w, clip_h) && !self.stage_panning {
                if let Some((best_idx, bx, by, dist)) = clickable_notes
                    .iter()
                    .map(|&(idx, nx, ny)| (idx, nx, ny, (ctx.mx - nx).hypot(ctx.my - ny)))
                    .min_by(|a, b| a.3.total_cmp(&b.3))
                {
                    if dist <= 18.0 {
                        ctx.circle_lines(bx, by, 11.0, 1.5, Color::new(1.0, 1.0, 1.0, 0.9));
                        if let Some(rec) = self.note_items.get(best_idx) {
                            let diff_s = rec
                                .timed_diff
                                .map(|d| format!(" {:+.1}ms", d * 1000.0))
                                .unwrap_or_default();
                            let tip = format!(
                                "L{}·N{} {} {}{}",
                                rec.line_id,
                                rec.note_id,
                                NoteTrackItem::lane_name(rec.lane),
                                NoteTrackItem::kind_label(rec.kind),
                                diff_s
                            );
                            let tip_y = if by - 24.0 > sc_y + 10.0 { by - 24.0 } else { by + 24.0 };
                            draw_tag(ui, bx, tip_y, &tip, NoteTrackItem::kind_color(rec.kind), 0.96);
                        }
                        if ctx.clicked {
                            clicked_note_idx = Some(best_idx);
                            note_clicked = true;
                        }
                    }
                }

                // Subtle cursor chart-space coordinate readout in bottom-left of stage
                if sub_w > 1.0 && sub_h > 1.0 {
                    let chart_x = ((ctx.mx - sub_x) / sub_w) * 2.0 - 1.0;
                    let chart_y = -(((ctx.my - sub_y) / sub_h) * 2.0 - 1.0) / eff_aspect;
                    let coord_txt = format!(
                        "{} · ({:+.2}, {:+.2}){}",
                        params.mode_label(),
                        chart_x,
                        chart_y,
                        if self.stage_zoom > 1.01 {
                            format!(" · {:.1}×", self.stage_zoom)
                        } else {
                            String::new()
                        }
                    );
                    let cw = (coord_txt.chars().count() as f32 * 5.8 + 14.0).max(90.0);
                    let cx0 = clip_x + 8.0;
                    let cy0 = clip_y + clip_h - 22.0;
                    ctx.fill(ui, cx0, cy0, cw, 16.0, Color::new(0.03, 0.05, 0.09, 0.80));
                    ctx.stroke_box(ui, cx0, cy0, cw, 16.0, 1.0, StudioTheme::BORDER_SUBTLE);
                    ui.text(coord_txt)
                        .pos(ctx.ux(cx0 + 7.0), ctx.uy(cy0 + 8.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(8.8))
                        .color(StudioTheme::TEXT_SECONDARY)
                        .draw_using(&CODE_FONT);
                }
            }
        });

        if let Some(idx) = clicked_note_idx {
            self.focus = FocusField::None;
            self.selected_item_idx = Some(idx);
            self.set_playing(false);
        }
        note_clicked
    }

    fn draw_sidebar(&mut self, ui: &mut Ui, ctx: &StudioCtx, body_y: f32, body_h: f32) {
        let sw = SIDEBAR_W;
        ctx.fill(ui, 0.0, body_y, sw, body_h, StudioTheme::BG_PANEL);
        ctx.fill(ui, sw - 1.0, body_y, 1.0, body_h, StudioTheme::BORDER_SUBTLE);

        let pad = 10.0;
        let mut y = body_y + 10.0;

        let bw3 = (sw - pad * 2.0 - 10.0) / 3.0;
        if ctx.button(ui, pad, y, bw3, 26.0, "打开", BtnStyle::Primary, true, 11.2) {
            self.focus = FocusField::None;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("PhiLive Replay", &["rephi"])
                .pick_file()
            {
                self.open_rephi(p);
                self.refresh_library();
            }
        }
        if ctx.button(
            ui,
            pad + bw3 + 5.0,
            y,
            bw3,
            26.0,
            "选谱面",
            if self.chart_override.is_some() {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.2,
        ) {
            self.focus = FocusField::None;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Chart", &["pez", "zip"])
                .pick_file()
            {
                self.chart_override = Some(p);
                if let Some(cur) = self.active_path.clone() {
                    self.open_rephi(cur);
                }
            }
        }
        if ctx.button(
            ui,
            pad + (bw3 + 5.0) * 2.0,
            y,
            bw3,
            26.0,
            "刷新",
            BtnStyle::Secondary,
            true,
            11.2,
        ) {
            self.refresh_library();
        }
        y += 33.0;

        // Isolated search input
        let search_x = pad;
        let search_y = y;
        let search_w = sw - pad * 2.0;
        let search_h = 28.0;
        let is_search_focused = self.focus == FocusField::Search;
        let clear_w = if !self.search_query.is_empty() { 24.0 } else { 0.0 };
        let clear_hov = clear_w > 0.0
            && ctx.hovered(search_x + search_w - clear_w, search_y, clear_w, search_h);
        let search_hov = ctx.hovered(search_x, search_y, search_w - clear_w, search_h);

        ctx.card(
            ui,
            search_x,
            search_y,
            search_w,
            search_h,
            StudioTheme::BG_INPUT,
            if is_search_focused {
                StudioTheme::BORDER_ACCENT
            } else if search_hov {
                StudioTheme::BORDER_STRONG
            } else {
                StudioTheme::BORDER_DEFAULT
            },
        );
        if ctx.clicked {
            if clear_hov {
                self.search_query.clear();
                self.list_scroll = 0.0;
            } else if search_hov {
                self.focus = FocusField::Search;
            } else if is_search_focused {
                self.focus = FocusField::None;
            }
        }

        let (disp_q, q_col) = if self.search_query.is_empty() && !is_search_focused {
            ("搜索".to_string(), StudioTheme::TEXT_MUTED)
        } else if is_search_focused {
            (format!("{}|", self.search_query), StudioTheme::TEXT_PRIMARY)
        } else {
            (self.search_query.clone(), StudioTheme::TEXT_PRIMARY)
        };
        ui.text(disp_q)
            .pos(ctx.ux(search_x + 9.0), ctx.uy(search_y + search_h * 0.5))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(search_w - clear_w - 16.0))
            .size(ctx.tsz(11.5))
            .color(q_col)
            .draw();
        if clear_w > 0.0 {
            ctx.diag_cross(
                ui,
                search_x + search_w - clear_w * 0.5,
                search_y + search_h * 0.5,
                3.6,
                1.25,
                if clear_hov {
                    StudioTheme::TEXT_PRIMARY
                } else {
                    StudioTheme::TEXT_MUTED
                },
            );
        }
        y += search_h + 6.0;

        // Quick filter tabs: 全部 / 有失误 / 可播
        let fw3 = (sw - pad * 2.0 - 8.0) / 3.0;
        for (fi, &(lbl, flt)) in [
            ("全部", ListFilter::All),
            ("有失误", ListFilter::HasErrors),
            ("可播", ListFilter::Playable),
        ]
        .iter()
        .enumerate()
        {
            if ctx.button(
                ui,
                pad + fi as f32 * (fw3 + 4.0),
                y,
                fw3,
                22.0,
                lbl,
                if self.list_filter == flt {
                    BtnStyle::Active
                } else {
                    BtnStyle::Secondary
                },
                true,
                10.4,
            ) {
                self.list_filter = flt;
                self.list_scroll = 0.0;
            }
        }
        y += 28.0;

        let filtered: Vec<RephiInspectInfo> =
            filter_rephi_entries_ex(&self.entries, &self.search_query, self.list_filter)
                .into_iter()
                .cloned()
                .collect();
        ctx.section_header(
            ui,
            pad,
            y + 6.0,
            sw - pad * 2.0,
            "回放列表 · 时间倒序",
            &format!("{}/{}", filtered.len(), self.entries.len()),
        );
        y += 20.0;

        let list_x = pad;
        let list_y = y;
        let list_w = sw - pad * 2.0;
        let list_h = (body_y + body_h - list_y - 8.0).max(40.0);
        let row_h = 58.0;
        let row_step = 62.0;
        let content_h = filtered.len() as f32 * row_step;
        let max_scroll = (content_h - list_h).max(0.0);

        let sb_w = 8.0;
        let sb_x = list_x + list_w - sb_w;
        let in_list = ctx.hovered(0.0, list_y, sw, list_h);
        let in_sb = max_scroll > 0.0 && ctx.hovered(sb_x - 2.0, list_y, sb_w + 4.0, list_h);

        if max_scroll > 0.0 {
            let thumb_h = ((list_h / content_h) * list_h).clamp(26.0, list_h);
            let thumb_y = list_y + (self.list_scroll / max_scroll) * (list_h - thumb_h);
            if in_sb && ctx.clicked {
                self.focus = FocusField::None;
                if ctx.my >= thumb_y && ctx.my <= thumb_y + thumb_h {
                    self.list_dragging_scrollbar = true;
                    self.list_scroll_drag_offset = ctx.my - thumb_y;
                } else {
                    let ratio = ((ctx.my - list_y - thumb_h * 0.5) / (list_h - thumb_h).max(1.0))
                        .clamp(0.0, 1.0);
                    self.list_scroll = ratio * max_scroll;
                    self.list_dragging_scrollbar = true;
                    self.list_scroll_drag_offset = thumb_h * 0.5;
                }
            }
            if !ctx.down {
                self.list_dragging_scrollbar = false;
            }
            if self.list_dragging_scrollbar {
                let ratio = ((ctx.my - list_y - self.list_scroll_drag_offset)
                    / (list_h - thumb_h).max(1.0))
                .clamp(0.0, 1.0);
                self.list_scroll = ratio * max_scroll;
            }
        } else {
            self.list_dragging_scrollbar = false;
        }

        if in_list && !self.list_dragging_scrollbar && ctx.wheel_y.abs() > 0.001 {
            let step = if ctx.wheel_y.abs() > 4.0 {
                ctx.wheel_y * 0.85
            } else {
                ctx.wheel_y * 46.0
            };
            self.list_scroll = (self.list_scroll - step).clamp(0.0, max_scroll);
        } else {
            self.list_scroll = self.list_scroll.clamp(0.0, max_scroll);
        }

        let item_w = if max_scroll > 0.0 {
            list_w - sb_w - 2.0
        } else {
            list_w
        };
        let active_snapshot = self.active_path.clone();
        let scroll_val = self.list_scroll;
        let mut clicked_path: Option<PathBuf> = None;

        if filtered.is_empty() {
            ui.text(if self.entries.is_empty() {
                "暂无回放记录"
            } else {
                "无匹配回放"
            })
            .pos(ctx.ux(list_x + list_w * 0.5), ctx.uy(list_y + 42.0))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(11.5))
            .color(StudioTheme::TEXT_MUTED)
            .draw();
        }

        ctx.with_scissor(ui, list_x, list_y, list_w, list_h, |ui| {
            for (idx, item) in filtered.iter().enumerate() {
                let ry = list_y + idx as f32 * row_step - scroll_val;
                if ry + row_h < list_y || ry > list_y + list_h {
                    continue;
                }
                let is_sel = active_snapshot.as_ref() == Some(&item.path);
                let row_hov =
                    in_list && !in_sb && !self.list_dragging_scrollbar && ctx.hovered(list_x, ry, item_w, row_h);

                let (bg, border) = if is_sel {
                    (Color::new(0.08, 0.24, 0.40, 0.85), StudioTheme::BORDER_ACCENT)
                } else if row_hov {
                    (Color::new(0.095, 0.130, 0.195, 0.96), StudioTheme::BORDER_STRONG)
                } else {
                    (StudioTheme::BG_CARD, StudioTheme::BORDER_SUBTLE)
                };
                ctx.card(ui, list_x, ry, item_w, row_h, bg, border);
                if is_sel {
                    ctx.fill(ui, list_x, ry, 3.0, row_h, StudioTheme::ACCENT);
                }

                let dot_col = if item.cache_hit || item.has_embedded_chart {
                    StudioTheme::EMERALD
                } else {
                    StudioTheme::AMBER
                };
                ctx.circle(list_x + 11.0, ry + 14.5, 3.0, dot_col);

                // Compute AP / FC / Acc right-side badge
                let total_n = item.summary.perfect
                    + item.summary.good
                    + item.summary.bad
                    + item.summary.miss;
                let (badge_txt, badge_col) = if total_n == 0 {
                    ("--".to_string(), StudioTheme::TEXT_MUTED)
                } else if item.summary.good == 0 && item.summary.bad == 0 && item.summary.miss == 0 {
                    ("AP".to_string(), StudioTheme::AMBER)
                } else if item.summary.bad == 0 && item.summary.miss == 0 {
                    ("FC".to_string(), StudioTheme::ACCENT)
                } else {
                    let acc = ((item.summary.perfect as f64 + item.summary.good as f64 * 0.65)
                        / total_n as f64)
                        * 100.0;
                    (format!("{acc:.1}%"), StudioTheme::TEXT_SECONDARY)
                };
                let badge_reserve = if badge_txt.len() <= 2 { 28.0 } else { 44.0 };

                ui.text(&item.chart_name)
                    .pos(ctx.ux(list_x + 19.0), ctx.uy(ry + 14.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((item_w - 24.0 - badge_reserve).max(40.0)))
                    .size(ctx.tsz(11.8))
                    .color(StudioTheme::TEXT_PRIMARY)
                    .draw_using(&BOLD_FONT);

                ui.text(&badge_txt)
                    .pos(ctx.ux(list_x + item_w - 8.0), ctx.uy(ry + 14.5))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.0))
                    .color(badge_col)
                    .draw_using(&CODE_FONT);

                // Row 2: Level + P/G/B/M
                let lvl_prefix = if item.chart_level.trim().is_empty() {
                    String::new()
                } else {
                    format!("{} · ", item.chart_level.trim())
                };
                let stats_txt = format!(
                    "{lvl_prefix}P{} G{} B{} M{}",
                    item.summary.perfect,
                    item.summary.good,
                    item.summary.bad,
                    item.summary.miss,
                );
                ui.text(stats_txt)
                    .pos(ctx.ux(list_x + 10.0), ctx.uy(ry + 32.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((item_w - 18.0).max(40.0)))
                    .size(ctx.tsz(9.8))
                    .color(StudioTheme::TEXT_SECONDARY)
                    .draw_using(&CODE_FONT);

                // Row 3: Recording timestamp (left) + duration (right)
                let ts_str = format_recorded_at_short(&item.recorded_at, &item.path);
                ui.text(ts_str)
                    .pos(ctx.ux(list_x + 10.0), ctx.uy(ry + 47.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.4))
                    .color(StudioTheme::TEXT_MUTED)
                    .draw_using(&CODE_FONT);

                ui.text(format_time_ms(item.duration))
                    .pos(ctx.ux(list_x + item_w - 8.0), ctx.uy(ry + 47.0))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.4))
                    .color(StudioTheme::TEXT_MUTED)
                    .draw_using(&CODE_FONT);

                if row_hov && ctx.clicked {
                    clicked_path = Some(item.path.clone());
                }
            }
        });

        if max_scroll > 0.0 {
            let track_x = sb_x + 2.0;
            ctx.fill(ui, track_x, list_y, 4.0, list_h, Color::new(1.0, 1.0, 1.0, 0.05));
            let thumb_h = ((list_h / content_h) * list_h).clamp(26.0, list_h);
            let thumb_y = list_y + (self.list_scroll / max_scroll) * (list_h - thumb_h);
            let thumb_col = if self.list_dragging_scrollbar || in_sb {
                Color::new(0.42, 0.74, 0.98, 0.85)
            } else {
                Color::new(0.42, 0.62, 0.86, 0.55)
            };
            ctx.fill(ui, track_x, thumb_y, 4.0, thumb_h, thumb_col);
        }

        if let Some(p) = clicked_path {
            self.focus = FocusField::None;
            self.open_rephi(p);
        }
    }

    fn draw_debug_drawer(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        dx: f32,
        body_y: f32,
        body_h: f32,
    ) {
        let dw = DEBUG_DRAWER_W;
        ctx.fill(ui, dx, body_y, dw, body_h, StudioTheme::BG_PANEL);
        ctx.fill(ui, dx, body_y, 1.0, body_h, StudioTheme::BORDER_SUBTLE);

        let pad = 12.0;
        let ix = dx + pad;
        let iw = dw - pad * 2.0;
        let mut y = body_y + 12.0;

        let params = self.current_judge_params();
        ctx.section_header(ui, ix, y + 5.0, iw, "判定调试", params.mode_label());
        y += 20.0;

        let half_w = (iw - 6.0) * 0.5;
        if ctx.button(
            ui,
            ix,
            y,
            half_w,
            24.0,
            "诊断",
            if self.debug_tab == DebugTab::Diagnostics {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.0,
        ) {
            self.debug_tab = DebugTab::Diagnostics;
        }
        let evt_tab_lbl = format!("事件 ({})", self.debug_events.len());
        if ctx.button(
            ui,
            ix + half_w + 6.0,
            y,
            half_w,
            24.0,
            &evt_tab_lbl,
            if self.debug_tab == DebugTab::Events {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            10.8,
        ) {
            self.debug_tab = DebugTab::Events;
        }
        y += 29.0;

        let sub_w4 = (iw - 12.0) / 4.0;
        if ctx.button(
            ui,
            ix,
            y,
            sub_w4,
            22.0,
            if self.debug_stage_overlay { "叠加开" } else { "叠加关" },
            if self.debug_stage_overlay {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            10.0,
        ) {
            self.debug_stage_overlay = !self.debug_stage_overlay;
        }
        if ctx.button(
            ui,
            ix + sub_w4 + 4.0,
            y,
            sub_w4,
            22.0,
            "音符",
            if self.debug_note_overlay && self.debug_stage_overlay {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            self.debug_stage_overlay,
            10.0,
        ) {
            self.debug_note_overlay = !self.debug_note_overlay;
        }
        if ctx.button(
            ui,
            ix + (sub_w4 + 4.0) * 2.0,
            y,
            sub_w4,
            22.0,
            "判定",
            if self.debug_judge_badges && self.debug_stage_overlay {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            self.debug_stage_overlay,
            10.0,
        ) {
            self.debug_judge_badges = !self.debug_judge_badges;
        }
        if ctx.button(
            ui,
            ix + (sub_w4 + 4.0) * 3.0,
            y,
            sub_w4,
            22.0,
            "触控",
            if self.debug_touch_trails && self.debug_stage_overlay {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            self.debug_stage_overlay,
            10.0,
        ) {
            self.debug_touch_trails = !self.debug_touch_trails;
        }
        y += 27.0;

        if ctx.button(ui, ix, y, half_w, 24.0, "◀ 上一失误", BtnStyle::Secondary, true, 10.8) {
            self.jump_to_adjacent_error(false);
        }
        if ctx.button(
            ui,
            ix + half_w + 6.0,
            y,
            half_w,
            24.0,
            "下一失误 ▶",
            BtnStyle::Secondary,
            true,
            10.8,
        ) {
            self.jump_to_adjacent_error(true);
        }
        y += 30.0;

        if self.debug_tab == DebugTab::Events {
            self.draw_event_viewer(ui, ctx, ix, y, iw, (body_y + body_h - y - 8.0).max(60.0));
            return;
        }

        // 1. Selected / Nearest Note Event Details (with targeted Hold & Flick diagnostics)
        ctx.section_header(ui, ix, y + 4.0, iw, "音符详情", "");
        y += 17.0;

        let nearest_idx = self
            .selected_item_idx
            .filter(|&i| i < self.note_items.len())
            .or_else(|| {
                if self.note_items.is_empty() {
                    None
                } else {
                    let pos = self
                        .note_items
                        .partition_point(|r| r.note_time <= self.play_time + 0.002);
                    Some(pos.saturating_sub(1))
                }
            });

        let card_h = 122.0;
        ctx.card(ui, ix, y, iw, card_h, StudioTheme::BG_CARD, StudioTheme::BORDER_SUBTLE);
        if let Some(idx) = nearest_idx {
            let rec = self.note_items[idx].clone();
            let kcol = NoteTrackItem::kind_color(rec.kind);
            let lcol = NoteTrackItem::lane_color(rec.lane);

            let bw = ctx.pill_badge(
                ui,
                ix + 10.0,
                y + 17.0,
                NoteTrackItem::kind_label(rec.kind),
                kcol,
                Color::new(kcol.r * 0.22, kcol.g * 0.22, kcol.b * 0.22, 0.72),
                Color::new(kcol.r, kcol.g, kcol.b, 0.55),
                true,
            );
            ctx.pill_badge(
                ui,
                ix + 16.0 + bw,
                y + 17.0,
                NoteTrackItem::lane_name(rec.lane),
                lcol,
                Color::new(lcol.r * 0.18, lcol.g * 0.18, lcol.b * 0.18, 0.65),
                Color::new(lcol.r, lcol.g, lcol.b, 0.45),
                true,
            );
            ui.text(format!("L{} · N{}", rec.line_id, rec.note_id))
                .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 17.0))
                .anchor(1.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.2))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);

            // Type-specific primary diagnostic line
            let (line1, line2, line3) = match rec.lane {
                1 => {
                    // Hold diagnostics
                    let dur_ms = ((rec.end_time - rec.note_time).max(0.0) * 1000.0).round() as i64;
                    let head_txt = match rec.timed_diff {
                        Some(d) => {
                            let ms = d * 1000.0;
                            let tag = if ms < -0.5 { "早" } else if ms > 0.5 { "晚" } else { "准" };
                            format!("头判: {ms:+.2} ms ({tag})")
                        }
                        None => "头判: 未命中".to_string(),
                    };
                    let span_txt = format!(
                        "区间: {} -> {} ({dur_ms}ms)",
                        format_time_ms(rec.note_time),
                        format_time_ms(rec.end_time)
                    );
                    let tail_txt = if let Some(brk_t) = rec.hold_break_time {
                        let lock_t = (rec.end_time - params.hold_tail_lock_sec).max(rec.note_time);
                        let rem_ms = ((lock_t - brk_t).max(0.0) * 1000.0).round() as i64;
                        let reason = match self.analyze_hold_break(rec.line_id, rec.note_id, brk_t) {
                            Some((false, _)) => "提前抬手",
                            Some((true, r)) if r > 1.0 => "滑出判定区",
                            _ => "中断",
                        };
                        format!("断连: {} ({reason}, 差{rem_ms}ms)", format_time_ms(brk_t))
                    } else if rec.kind == 3 {
                        "结果: 起始漏按".to_string()
                    } else {
                        "尾判: 完整按住".to_string()
                    };
                    (head_txt, span_txt, tail_txt)
                }
                3 => {
                    // Flick diagnostics: speed, displacement, spatial ratio, & explicit root cause
                    let (peak_v, max_disp, dist_r) = self
                        .analyze_flick_telemetry(rec.line_id, rec.note_id, rec.note_time)
                        .unwrap_or((0.0, 0.0, 99.0));
                    let v_txt = format!("滑速 {peak_v:.2}/{FLICK_SPEED_THRESHOLD:.2} · 滑距 {max_disp:.2}");
                    let d_txt = if dist_r < 50.0 {
                        format!("最近触点: {dist_r:.2}× 判定宽")
                    } else {
                        "最近触点: 无".to_string()
                    };
                    let diag = if rec.kind == 0 {
                        format!("命中时刻: {}", format_time_ms(rec.event_time))
                    } else if dist_r >= 50.0 {
                        "漏击原因: 窗口内无触控".to_string()
                    } else if dist_r > 1.0 {
                        "漏击原因: 横向超出判定宽".to_string()
                    } else if peak_v < FLICK_SPEED_THRESHOLD {
                        format!(
                            "漏击原因: 滑速不足 (差 {:.2})",
                            (FLICK_SPEED_THRESHOLD - peak_v).max(0.0)
                        )
                    } else {
                        "漏击原因: 触发时机偏离".to_string()
                    };
                    (v_txt, d_txt, diag)
                }
                2 => {
                    // Drag diagnostics
                    let dist_r = self
                        .analyze_nearest_touch_ratio(rec.line_id, rec.note_id, rec.note_time, true)
                        .unwrap_or(99.0);
                    let l1 = if rec.kind == 0 {
                        "接住: Perfect".to_string()
                    } else if dist_r >= 50.0 {
                        "漏接: 窗口内无触控".to_string()
                    } else if dist_r > 1.0 {
                        format!("漏接: 偏离 {dist_r:.2}× 判定宽")
                    } else {
                        "漏接: Miss".to_string()
                    };
                    let l2 = format!("谱面时刻: {}", format_time_ms(rec.note_time));
                    let l3 = format!("触发时刻: {}", format_time_ms(rec.event_time));
                    (l1, l2, l3)
                }
                _ => {
                    // Tap diagnostics with explicit Good / Bad / Miss boundary guidance
                    let l1 = match rec.timed_diff {
                        Some(d) => {
                            let ms = d * 1000.0;
                            let tag = if ms < -0.5 { "早" } else if ms > 0.5 { "晚" } else { "准" };
                            format!("偏移: {ms:+.2} ms ({tag})")
                        }
                        None => "偏移: 未命中".to_string(),
                    };
                    let l2 = format!(
                        "触发 {} / 谱面 {}",
                        format_time_ms(rec.event_time),
                        format_time_ms(rec.note_time)
                    );
                    let l3 = match rec.kind {
                        1 => {
                            let over = rec.timed_diff.map(|d| (d.abs() * 1000.0 - 80.0).max(0.0)).unwrap_or(0.0);
                            format!("Good: 超 Perfect 线 {over:.1} ms")
                        }
                        2 => {
                            let over = rec.timed_diff.map(|d| (d.abs() * 1000.0 - 160.0).max(0.0)).unwrap_or(0.0);
                            format!("Bad: 超 Good 线 {over:.1} ms")
                        }
                        3 => {
                            let dist_r = self
                                .analyze_nearest_touch_ratio(rec.line_id, rec.note_id, rec.note_time, false)
                                .unwrap_or(99.0);
                            if dist_r >= 50.0 {
                                "Miss: 窗口内无触控".to_string()
                            } else if dist_r > 1.0 {
                                format!("Miss: 横向偏离 {dist_r:.2}× 判定宽")
                            } else {
                                "Miss: 触控被邻近音符消耗或过晚".to_string()
                            }
                        }
                        _ => format!("距 Perfect 边界余 {:.1} ms", rec.timed_diff.map(|d| (80.0 - d.abs() * 1000.0).max(0.0)).unwrap_or(80.0)),
                    };
                    (l1, l2, l3)
                }
            };

            ui.text(line1)
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 44.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 20.0))
                .size(ctx.tsz(11.4))
                .color(kcol)
                .draw_using(&CODE_FONT);
            ui.text(line2)
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 68.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 20.0))
                .size(ctx.tsz(10.3))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
            ui.text(line3)
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 92.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 20.0))
                .size(ctx.tsz(10.3))
                .color(if rec.kind == 3 {
                    StudioTheme::ROSE
                } else {
                    StudioTheme::TEXT_MUTED
                })
                .draw_using(&CODE_FONT);

            if rec.multi {
                ui.text("多押")
                    .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 110.0))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.8))
                    .color(StudioTheme::AMBER)
                    .draw_using(&BOLD_FONT);
            }
        } else {
            ui.text("无判定数据")
                .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + card_h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.5))
                .color(StudioTheme::TEXT_MUTED)
                .draw();
        }
        y += card_h + 10.0;

        // 1b. Live Touch Inspector Card
        if y + 76.0 <= body_y + body_h {
            let t = self.play_time;
            let cur_idx = self.touch_frames.partition_point(|(ft, _)| *ft <= t + 1e-6);
            let cur_pts: &[(f32, f32)] = if cur_idx > 0 {
                &self.touch_frames[cur_idx - 1].1
            } else {
                &[]
            };
            ctx.section_header(
                ui,
                ix,
                y + 4.0,
                iw,
                "触控检查",
                &format!("{} 指", cur_pts.len()),
            );
            y += 17.0;

            let rows = cur_pts.len().clamp(1, 3);
            let tch_h = 10.0 + rows as f32 * 18.0;
            ctx.card(ui, ix, y, iw, tch_h, StudioTheme::BG_CARD, StudioTheme::BORDER_SUBTLE);
            if cur_pts.is_empty() {
                ui.text("当前帧无触控")
                    .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + tch_h * 0.5))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.4))
                    .color(StudioTheme::TEXT_MUTED)
                    .draw();
            } else {
                let prev_slice_start = self
                    .touch_frames
                    .partition_point(|(ft, _)| *ft < (t - 0.065).max(0.0));
                let prev_slice = &self.touch_frames[prev_slice_start..cur_idx];
                for (ti, &(px, py)) in cur_pts.iter().take(3).enumerate() {
                    let mut spd = 0.0f32;
                    if let Some(&(pt, ref ppts)) = prev_slice
                        .iter()
                        .rev()
                        .find(|(ft, _)| t - *ft >= 0.012 && t - *ft <= 0.065)
                    {
                        let dt_v = (t - pt).max(0.001) as f32;
                        if let Some(&(ppx, ppy)) = ppts
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.0 - px).powi(2) + (a.1 - py).powi(2);
                                let db = (b.0 - px).powi(2) + (b.1 - py).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .filter(|p| (p.0 - px).hypot(p.1 - py) < 0.35)
                        {
                            spd = (px - ppx).hypot(py - ppy) / dt_v;
                        }
                    }
                    let flick_ok = spd >= FLICK_SPEED_THRESHOLD;
                    let col = if flick_ok {
                        COL_LANE_FLICK
                    } else if spd > 0.25 {
                        StudioTheme::AMBER
                    } else {
                        StudioTheme::EMERALD
                    };
                    let ry = y + 14.0 + ti as f32 * 18.0;
                    let flk = if flick_ok { "FLICK✓" } else { "      " };
                    ui.text(format!(
                        "T{ti} ({px:+.2},{py:+.2}) v={spd:.2} {flk}"
                    ))
                    .pos(ctx.ux(ix + 8.0), ctx.uy(ry))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 16.0))
                    .size(ctx.tsz(10.0))
                    .color(col)
                    .draw_using(&CODE_FONT);
                }
            }
            y += tch_h + 10.0;
        }

        // 2. Calibrated Timing Distribution (Tap + Hold Head ONLY)
        ctx.section_header(ui, ix, y + 4.0, iw, "延迟分布", "Tap + Hold");
        y += 17.0;

        let mut bins = [0u32; 17];
        let mut sum_ms = 0.0f64;
        let mut sum_sq = 0.0f64;
        let mut hit_n = 0u32;
        let mut early_n = 0u32;
        let mut late_n = 0u32;
        for r in &self.note_items {
            if let Some(d) = r.timed_diff {
                let ms = (d * 1000.0).clamp(-160.0, 160.0);
                sum_ms += ms;
                sum_sq += ms * ms;
                hit_n += 1;
                if ms < -1.0 {
                    early_n += 1;
                } else if ms > 1.0 {
                    late_n += 1;
                }
                let bi = (((ms + 160.0) / 320.0) * 16.0).round().clamp(0.0, 16.0) as usize;
                bins[bi] += 1;
            }
        }
        let mean_ms = if hit_n > 0 { sum_ms / hit_n as f64 } else { 0.0 };
        let std_ms = if hit_n > 1 {
            (sum_sq / hit_n as f64 - mean_ms * mean_ms).max(0.0).sqrt()
        } else {
            0.0
        };

        let hist_h = 80.0;
        ctx.card(ui, ix, y, iw, hist_h, StudioTheme::BG_CARD, StudioTheme::BORDER_SUBTLE);
        let max_bin = (*bins.iter().max().unwrap_or(&1)).max(1) as f32;
        let plot_x = ix + 10.0;
        let plot_w = iw - 20.0;
        let plot_bot = y + 50.0;
        let bar_step = plot_w / 17.0;
        for (bi, &cnt) in bins.iter().enumerate() {
            let bh = ((cnt as f32 / max_bin) * 36.0).max(if cnt > 0 { 2.0 } else { 0.5 });
            let bx = plot_x + bi as f32 * bar_step + 1.0;
            let cdist = (bi as i32 - 8).unsigned_abs();
            let bcol = if cdist <= 4 {
                StudioTheme::ACCENT
            } else if cdist <= 7 {
                StudioTheme::AMBER
            } else {
                StudioTheme::ROSE
            };
            ctx.fill(ui, bx, plot_bot - bh, (bar_step - 2.0).max(2.0), bh, bcol);
        }
        ctx.fill(ui, plot_x + plot_w * 0.5, y + 10.0, 1.0, 42.0, Color::new(1.0, 1.0, 1.0, 0.25));
        ui.text(format!(
            "均值 {mean_ms:+.1}ms · 偏差 {std_ms:.1}ms · 早{early_n}/晚{late_n}"
        ))
        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 66.0))
        .anchor(0.5, 0.5)
        .no_baseline()
        .max_width(ctx.us(iw - 12.0))
        .size(ctx.tsz(10.0))
        .color(StudioTheme::TEXT_SECONDARY)
        .draw_using(&CODE_FONT);
        y += hist_h + 10.0;

        // 3. Re-Judge Window Simulator
        if y + 120.0 <= body_y + body_h {
            ctx.section_header(ui, ix, y + 4.0, iw, "判定窗口模拟", "");
            y += 17.0;

            let p3 = (iw - 8.0) / 3.0;
            let is_std = (self.sim_perfect_ms - 80.0).abs() < 0.5 && (self.sim_good_ms - 160.0).abs() < 0.5;
            let is_strict = (self.sim_perfect_ms - 40.0).abs() < 0.5 && (self.sim_good_ms - 100.0).abs() < 0.5;
            let is_master = (self.sim_perfect_ms - 25.0).abs() < 0.5 && (self.sim_good_ms - 60.0).abs() < 0.5;

            if ctx.code_button(
                ui,
                ix,
                y,
                p3,
                23.0,
                "±80ms",
                if is_std { BtnStyle::Active } else { BtnStyle::Secondary },
                true,
                10.2,
            ) {
                self.sim_perfect_ms = 80.0;
                self.sim_good_ms = 160.0;
            }
            if ctx.code_button(
                ui,
                ix + p3 + 4.0,
                y,
                p3,
                23.0,
                "±40ms",
                if is_strict { BtnStyle::Active } else { BtnStyle::Secondary },
                true,
                10.2,
            ) {
                self.sim_perfect_ms = 40.0;
                self.sim_good_ms = 100.0;
            }
            if ctx.code_button(
                ui,
                ix + (p3 + 4.0) * 2.0,
                y,
                p3,
                23.0,
                "±25ms",
                if is_master { BtnStyle::Active } else { BtnStyle::Secondary },
                true,
                10.2,
            ) {
                self.sim_perfect_ms = 25.0;
                self.sim_good_ms = 60.0;
            }
            y += 27.0;

            if ctx.code_button(ui, ix, y, 30.0, 22.0, "-5", BtnStyle::Secondary, true, 10.2) {
                self.sim_perfect_ms = (self.sim_perfect_ms - 5.0).clamp(10.0, 120.0);
                self.sim_good_ms = self.sim_good_ms.max(self.sim_perfect_ms + 15.0);
            }
            ui.text(format!(
                "P ±{:.0}ms / G ±{:.0}ms",
                self.sim_perfect_ms, self.sim_good_ms
            ))
            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 11.0))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(10.5))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&CODE_FONT);
            if ctx.code_button(ui, ix + iw - 30.0, y, 30.0, 22.0, "+5", BtnStyle::Secondary, true, 10.2) {
                self.sim_perfect_ms = (self.sim_perfect_ms + 5.0).clamp(10.0, 120.0);
                self.sim_good_ms = self.sim_good_ms.max(self.sim_perfect_ms + 15.0);
            }
            y += 25.0;

            let mut sp = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut sm = 0u32;
            for r in &self.note_items {
                if r.kind == 3 {
                    sm += 1;
                } else if r.lane == 2 || r.lane == 3 {
                    if r.kind == 0 {
                        sp += 1;
                    } else {
                        sb += 1;
                    }
                } else if let Some(d) = r.timed_diff {
                    let ams = (d * 1000.0).abs();
                    if ams <= self.sim_perfect_ms {
                        sp += 1;
                    } else if ams <= self.sim_good_ms {
                        sg += 1;
                    } else if r.lane == 1 {
                        // Hold head outside Good window misses
                        sm += 1;
                    } else {
                        sb += 1;
                    }
                } else {
                    sm += 1;
                }
            }
            let total = (sp + sg + sb + sm).max(1) as f64;
            let sim_acc = ((sp as f64 + sg as f64 * 0.65) / total) * 100.0;

            ctx.card(ui, ix, y, iw, 44.0, StudioTheme::BG_CARD, StudioTheme::BORDER_SUBTLE);
            ui.text(format!("Acc {sim_acc:.2}%"))
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 13.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.4))
                .color(StudioTheme::ACCENT)
                .draw_using(&CODE_FONT);
            ui.text(format!("P {sp}  G {sg}  B {sb}  M {sm}"))
                .pos(ctx.ux(ix + 10.0), ctx.uy(y + 31.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(10.3))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
        }
    }

    fn draw_event_viewer(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        ix: f32,
        mut y: f32,
        iw: f32,
        avail_h: f32,
    ) {
        let end_y = y + avail_h;

        // Filter row: 全部 / 失误 / 判定 / 触控
        let fw4 = (iw - 9.0) / 4.0;
        for (fi, &(lbl, flt)) in [
            ("全部", EventFilter::All),
            ("失误", EventFilter::Errors),
            ("判定", EventFilter::Judges),
            ("触控", EventFilter::Touches),
        ]
        .iter()
        .enumerate()
        {
            if ctx.button(
                ui,
                ix + fi as f32 * (fw4 + 3.0),
                y,
                fw4,
                21.0,
                lbl,
                if self.event_filter == flt {
                    BtnStyle::Active
                } else {
                    BtnStyle::Secondary
                },
                true,
                9.8,
            ) {
                self.event_filter = flt;
                if !self.event_follow {
                    self.event_scroll = 0.0;
                }
            }
        }
        y += 26.0;

        // Collect filtered indices into `self.debug_events`
        let filtered_indices: Vec<usize> = self
            .debug_events
            .iter()
            .enumerate()
            .filter(|(_, ev)| match self.event_filter {
                EventFilter::All => true,
                EventFilter::Errors => matches!(
                    ev.kind,
                    DebugEventKind::Judged { kind, .. } if kind >= 1
                ),
                EventFilter::Judges => matches!(
                    ev.kind,
                    DebugEventKind::HoldStart { .. } | DebugEventKind::Judged { .. }
                ),
                EventFilter::Touches => matches!(
                    ev.kind,
                    DebugEventKind::TouchDown { .. } | DebugEventKind::TouchUp { .. }
                ),
            })
            .map(|(idx, _)| idx)
            .collect();

        // Section header + Follow toggle
        let follow_w = 54.0;
        ctx.section_header(
            ui,
            ix,
            y + 9.0,
            iw - follow_w - 6.0,
            "事件流",
            &format!("{}", filtered_indices.len()),
        );
        if ctx.button(
            ui,
            ix + iw - follow_w,
            y,
            follow_w,
            19.0,
            if self.event_follow { "跟随开" } else { "跟随关" },
            if self.event_follow {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            9.4,
        ) {
            self.event_follow = !self.event_follow;
        }
        y += 24.0;

        let list_h = (end_y - y).max(40.0);
        let row_h = 26.0;
        let row_step = 28.0;
        let content_h = filtered_indices.len() as f32 * row_step;
        let max_scroll = (content_h - list_h).max(0.0);

        // Locate current playhead position in filtered list
        let cur_pos = filtered_indices
            .partition_point(|&ei| self.debug_events[ei].time <= self.play_time + 1e-4);

        let sb_w = 7.0;
        let sb_x = ix + iw - sb_w;
        let in_list = ctx.hovered(ix, y, iw, list_h);
        let in_sb = max_scroll > 0.0 && ctx.hovered(sb_x - 2.0, y, sb_w + 4.0, list_h);

        if max_scroll > 0.0 {
            let thumb_h = ((list_h / content_h) * list_h).clamp(24.0, list_h);
            if in_sb && ctx.clicked {
                self.event_follow = false;
                self.event_dragging_scrollbar = true;
            }
            if !ctx.down {
                self.event_dragging_scrollbar = false;
            }
            if self.event_dragging_scrollbar {
                let ratio = ((ctx.my - y - thumb_h * 0.5) / (list_h - thumb_h).max(1.0))
                    .clamp(0.0, 1.0);
                self.event_scroll = ratio * max_scroll;
            }
        } else {
            self.event_dragging_scrollbar = false;
        }

        if in_list && !self.event_dragging_scrollbar && ctx.wheel_y.abs() > 0.001 {
            self.event_follow = false;
            let step = if ctx.wheel_y.abs() > 4.0 {
                ctx.wheel_y * 0.85
            } else {
                ctx.wheel_y * 42.0
            };
            self.event_scroll = (self.event_scroll - step).clamp(0.0, max_scroll);
        } else if self.event_follow && !self.event_dragging_scrollbar && !filtered_indices.is_empty() {
            let target_y = (cur_pos.saturating_sub(1) as f32 * row_step) - list_h * 0.42;
            self.event_scroll = target_y.clamp(0.0, max_scroll);
        } else {
            self.event_scroll = self.event_scroll.clamp(0.0, max_scroll);
        }

        let item_w = if max_scroll > 0.0 {
            iw - sb_w - 2.0
        } else {
            iw
        };
        let scroll_val = self.event_scroll;
        let mut clicked_seek: Option<(f64, Option<usize>)> = None;

        ctx.card(ui, ix, y, item_w, list_h, StudioTheme::BG_INPUT, StudioTheme::BORDER_SUBTLE);

        if filtered_indices.is_empty() {
            ui.text("暂无事件")
                .pos(ctx.ux(ix + item_w * 0.5), ctx.uy(y + 36.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.0))
                .color(StudioTheme::TEXT_MUTED)
                .draw();
        } else {
            let first_vis = ((scroll_val / row_step).floor() as usize).min(filtered_indices.len());
            let vis_count = ((list_h / row_step).ceil() as usize + 2).min(filtered_indices.len() - first_vis);

            ctx.with_scissor(ui, ix + 1.0, y + 1.0, item_w - 2.0, list_h - 2.0, |ui| {
                for local_i in first_vis..(first_vis + vis_count) {
                    let ei = filtered_indices[local_i];
                    let ev = &self.debug_events[ei];
                    let ry = y + 2.0 + local_i as f32 * row_step - scroll_val;
                    if ry + row_h < y || ry > y + list_h {
                        continue;
                    }
                    let is_past = ev.time <= self.play_time + 1e-4;
                    let is_current = cur_pos > 0 && local_i == cur_pos - 1;
                    let is_sel_note = ev.note_item_idx.is_some()
                        && ev.note_item_idx == self.selected_item_idx;
                    let row_hov = in_list
                        && !in_sb
                        && !self.event_dragging_scrollbar
                        && ctx.hovered(ix + 2.0, ry, item_w - 4.0, row_h);

                    let bg = if is_sel_note {
                        Color::new(0.10, 0.28, 0.46, 0.85)
                    } else if is_current {
                        Color::new(0.08, 0.19, 0.30, 0.78)
                    } else if row_hov {
                        Color::new(0.10, 0.14, 0.21, 0.92)
                    } else if is_past {
                        Color::new(0.055, 0.075, 0.115, 0.75)
                    } else {
                        Color::new(0.042, 0.056, 0.086, 0.55)
                    };
                    ctx.fill(ui, ix + 2.0, ry, item_w - 4.0, row_h, bg);

                    let (tag, tag_col, detail, detail_col) = match ev.kind {
                        DebugEventKind::HoldStart {
                            line_id,
                            note_id,
                            perfect,
                            diff_ms,
                        } => (
                            if perfect { "HS·P" } else { "HS·G" }.to_string(),
                            if perfect { COL_LANE_HOLD } else { StudioTheme::AMBER },
                            format!("L{line_id}·N{note_id} {diff_ms:+.1}ms"),
                            StudioTheme::TEXT_PRIMARY,
                        ),
                        DebugEventKind::Judged {
                            line_id,
                            note_id,
                            lane,
                            kind,
                            diff_ms,
                            is_hold_break,
                        } => {
                            let lch = match lane {
                                1 => "H",
                                2 => "D",
                                3 => "F",
                                _ => "T",
                            };
                            let kch = match kind {
                                0 => "P",
                                1 => "G",
                                2 => "B",
                                _ => "M",
                            };
                            let suffix = if is_hold_break {
                                " 断连".to_string()
                            } else if let Some(ms) = diff_ms {
                                format!(" {ms:+.1}ms")
                            } else {
                                String::new()
                            };
                            (
                                format!("{lch}·{kch}"),
                                NoteTrackItem::kind_color(kind),
                                format!("L{line_id}·N{note_id}{suffix}"),
                                if kind >= 2 {
                                    NoteTrackItem::kind_color(kind)
                                } else {
                                    StudioTheme::TEXT_PRIMARY
                                },
                            )
                        }
                        DebugEventKind::TouchDown { finger_count, pos } => (
                            format!("DN·{finger_count}"),
                            StudioTheme::EMERALD,
                            format!("({:+.2},{:+.2})", pos.0, pos.1),
                            StudioTheme::TEXT_SECONDARY,
                        ),
                        DebugEventKind::TouchUp { finger_count, pos } => (
                            format!("UP·{finger_count}"),
                            StudioTheme::AMBER,
                            format!("({:+.2},{:+.2})", pos.0, pos.1),
                            StudioTheme::TEXT_MUTED,
                        ),
                    };

                    // Left color accent bar
                    ctx.fill(
                        ui,
                        ix + 2.0,
                        ry,
                        2.5,
                        row_h,
                        if is_past {
                            tag_col
                        } else {
                            Color::new(tag_col.r, tag_col.g, tag_col.b, 0.45)
                        },
                    );

                    // Timestamp
                    ui.text(format_time_ms(ev.time))
                        .pos(ctx.ux(ix + 8.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.2))
                        .color(if is_current {
                            WHITE
                        } else {
                            StudioTheme::TEXT_MUTED
                        })
                        .draw_using(&CODE_FONT);

                    // Event badge
                    ui.text(&tag)
                        .pos(ctx.ux(ix + 74.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.4))
                        .color(tag_col)
                        .draw_using(&CODE_FONT);

                    // Detail text
                    ui.text(&detail)
                        .pos(ctx.ux(ix + item_w - 6.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us((item_w - 118.0).max(40.0)))
                        .size(ctx.tsz(9.4))
                        .color(detail_col)
                        .draw_using(&CODE_FONT);

                    if row_hov && ctx.clicked {
                        clicked_seek = Some((ev.time, ev.note_item_idx));
                    }
                }

                // Playhead divider line between past and future events
                let head_y = y + 1.0 + cur_pos as f32 * row_step - scroll_val;
                if head_y >= y && head_y <= y + list_h {
                    ctx.fill(
                        ui,
                        ix + 2.0,
                        head_y - 0.8,
                        item_w - 4.0,
                        1.6,
                        Color::new(0.22, 0.74, 0.97, 0.85),
                    );
                }
            });
        }

        if max_scroll > 0.0 {
            let track_x = sb_x + 2.0;
            ctx.fill(ui, track_x, y, 4.0, list_h, Color::new(1.0, 1.0, 1.0, 0.05));
            let thumb_h = ((list_h / content_h) * list_h).clamp(24.0, list_h);
            let thumb_y = y + (self.event_scroll / max_scroll) * (list_h - thumb_h);
            let thumb_col = if self.event_dragging_scrollbar || in_sb {
                Color::new(0.42, 0.74, 0.98, 0.85)
            } else {
                Color::new(0.42, 0.62, 0.86, 0.55)
            };
            ctx.fill(ui, track_x, thumb_y, 4.0, thumb_h, thumb_col);
        }

        if let Some((target_t, item_idx)) = clicked_seek {
            self.focus = FocusField::None;
            if let Some(idx) = item_idx {
                self.selected_item_idx = Some(idx);
            }
            self.set_playing(false);
            self.seek_to(target_t);
        }
    }

    fn draw_bottom_dock(&mut self, ui: &mut Ui, ctx: &StudioCtx, dock_y: f32) {
        ctx.fill(ui, 0.0, dock_y, ctx.lw, BOTTOM_DOCK_H, StudioTheme::BG_TITLEBAR);
        ctx.fill(ui, 0.0, dock_y, ctx.lw, 1.0, StudioTheme::BORDER_SUBTLE);

        let pad = 14.0;
        let tw = (ctx.lw - pad * 2.0).max(120.0);
        let dur = self.duration.max(0.01);
        let prog = (self.play_time / dur).clamp(0.0, 1.0) as f32;

        // --- Row 1: Full-Duration Overview Bar (12px) ---
        let ov_y = dock_y + 6.0;
        let ov_h = 12.0;
        ctx.card(ui, pad, ov_y, tw, ov_h, StudioTheme::BG_INPUT, StudioTheme::BORDER_SUBTLE);

        let win_l = ((self.play_time - self.track_half_window) / dur).clamp(0.0, 1.0) as f32;
        let win_r = ((self.play_time + self.track_half_window) / dur).clamp(0.0, 1.0) as f32;
        ctx.fill(
            ui,
            pad + tw * win_l,
            ov_y + 1.0,
            (tw * (win_r - win_l)).max(3.0),
            ov_h - 2.0,
            Color::new(0.22, 0.74, 0.97, 0.18),
        );
        ctx.fill(
            ui,
            pad + 1.0,
            ov_y + 1.0,
            ((tw - 2.0) * prog).max(0.0),
            ov_h - 2.0,
            Color::new(0.14, 0.56, 0.86, 0.34),
        );
        for r in &self.note_items {
            if r.kind >= 1 {
                let t_err = r.hold_break_time.unwrap_or(r.event_time);
                let rx = pad + ((t_err / dur).clamp(0.0, 1.0) as f32) * tw;
                ctx.fill(ui, rx - 0.8, ov_y + 1.0, 1.6, ov_h - 2.0, NoteTrackItem::kind_color(r.kind));
            }
        }
        ctx.fill(ui, pad + tw * prog - 1.0, ov_y - 1.0, 2.0, ov_h + 2.0, WHITE);

        let ov_hov = ctx.hovered(pad, ov_y - 3.0, tw, ov_h + 6.0);
        if ov_hov && ctx.clicked {
            self.focus = FocusField::None;
            self.scrubbing_overview = true;
        }
        if !ctx.down {
            if self.scrubbing_overview {
                self.scrubbing_overview = false;
                self.seek_to_ex(self.play_time, true);
            }
        }
        if self.scrubbing_overview {
            let ratio = ((ctx.mx - pad) / tw).clamp(0.0, 1.0) as f64;
            let target = ratio * dur;
            if (target - self.play_time).abs() > 0.0005 {
                self.seek_to_ex(target, false);
            }
        }

        // --- Row 2 & Row 3: Unified Zoomed Track Box (4-Note Separated Lanes 44px + Calibrated Latency Offset 50px) ---
        let zt_y = ov_y + ov_h + 4.0;
        let lanes_h = 44.0;
        let err_h = 50.0;
        let zt_h = lanes_h + err_h;
        let lane_row_h = lanes_h / 4.0; // 11px per lane: TAP / HOLD / DRAG / FLICK
        let err_y = zt_y + lanes_h;
        let err_mid_y = err_y + err_h * 0.5;

        ctx.card(ui, pad, zt_y, tw, zt_h, StudioTheme::BG_INPUT, StudioTheme::BORDER_DEFAULT);

        let zt_hov = ctx.hovered(pad, zt_y, tw, zt_h);
        let mut clicked_marker: Option<(usize, f64)> = None;

        let t_min = self.play_time - self.track_half_window;
        let t_max = self.play_time + self.track_half_window;
        let span = (t_max - t_min).max(0.01);

        ctx.with_scissor(ui, pad + 1.0, zt_y + 1.0, tw - 2.0, zt_h - 2.0, |ui| {
            // 1. 4-Note lane dividers & left tags (T / H / D / F)
            let lane_tags = [
                ("T", COL_LANE_TAP),
                ("H", COL_LANE_HOLD),
                ("D", COL_LANE_DRAG),
                ("F", COL_LANE_FLICK),
            ];
            for (li, &(lbl, lcol)) in lane_tags.iter().enumerate() {
                let ly = zt_y + li as f32 * lane_row_h;
                if li > 0 {
                    ctx.fill(ui, pad, ly, tw, 1.0, Color::new(1.0, 1.0, 1.0, 0.04));
                }
                ui.text(lbl)
                    .pos(ctx.ux(pad + 5.0), ctx.uy(ly + lane_row_h * 0.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(8.8))
                    .color(Color::new(lcol.r, lcol.g, lcol.b, 0.82))
                    .draw_using(&CODE_FONT);
            }
            // Divider between 4-lane note section and calibrated latency offset section
            ctx.fill(ui, pad, err_y, tw, 1.0, StudioTheme::BORDER_DEFAULT);

            // 2. Calibrated Latency Offset bands (PLT piecewise scale: -160ms EARLY at top, 0ms mid, +160ms LATE at bottom — or +LATE top / -EARLY bottom clearly labeled!)
            // Match PLT standard: Top = +LATE (+80/+160ms), Center = 0ms, Bottom = -EARLY (-80/-160ms)
            let p_norm = ms_to_track_norm(self.sim_perfect_ms as f32).abs();
            let g_norm = ms_to_track_norm(self.sim_good_ms as f32).abs();
            let half_eh = (err_h - 4.0) * 0.5;
            ctx.fill(
                ui,
                pad,
                err_mid_y - g_norm * half_eh,
                tw,
                g_norm * half_eh * 2.0,
                Color::new(0.98, 0.75, 0.14, 0.045),
            );
            ctx.fill(
                ui,
                pad,
                err_mid_y - p_norm * half_eh,
                tw,
                p_norm * half_eh * 2.0,
                Color::new(0.22, 0.74, 0.97, 0.075),
            );
            // ±80ms guide hairlines + 0ms baseline
            ctx.fill(
                ui,
                pad,
                err_mid_y - p_norm * half_eh,
                tw,
                1.0,
                Color::new(0.22, 0.74, 0.97, 0.18),
            );
            ctx.fill(
                ui,
                pad,
                err_mid_y + p_norm * half_eh,
                tw,
                1.0,
                Color::new(0.22, 0.74, 0.97, 0.18),
            );
            ctx.fill(ui, pad, err_mid_y - 0.5, tw, 1.0, Color::new(0.50, 0.82, 1.0, 0.36));

            ui.text(format!("+{:.0}ms 晚", self.sim_perfect_ms))
                .pos(ctx.ux(pad + 5.0), ctx.uy(err_y + 7.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.6))
                .color(StudioTheme::TEXT_MUTED)
                .draw_using(&CODE_FONT);
            ui.text(format!("-{:.0}ms 早", self.sim_perfect_ms))
                .pos(ctx.ux(pad + 5.0), ctx.uy(err_y + err_h - 7.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(8.6))
                .color(StudioTheme::TEXT_MUTED)
                .draw_using(&CODE_FONT);

            // Vertical time gridlines + major second labels
            let grid_step = if self.track_half_window <= 1.0 {
                0.100
            } else if self.track_half_window <= 3.0 {
                0.250
            } else {
                0.500
            };
            let g0 = (t_min / grid_step).ceil() as i64;
            let g1 = (t_max / grid_step).floor() as i64;
            for gi in g0..=g1 {
                let gt = gi as f64 * grid_step;
                if gt >= 0.0 && gt <= self.duration {
                    let gx = pad + (((gt - t_min) / span) as f32) * tw;
                    let major = (gt - gt.round()).abs() < 1e-4;
                    ctx.fill(
                        ui,
                        gx,
                        zt_y + 1.0,
                        1.0,
                        zt_h - 2.0,
                        Color::new(1.0, 1.0, 1.0, if major { 0.11 } else { 0.035 }),
                    );
                    if major && gx > pad + 42.0 && gx < pad + tw - 84.0 {
                        let s_tot = gt.round() as u64;
                        let lbl = format!("{:02}:{:02}", s_tot / 60, s_tot % 60);
                        ui.text(lbl)
                            .pos(ctx.ux(gx + 3.0), ctx.uy(err_y + 7.5))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(8.0))
                            .color(Color::new(0.55, 0.64, 0.78, 0.55))
                            .draw_using(&CODE_FONT);
                    }
                }
            }

            // 3. Render 4-Lane Notes (including Hold duration bars & multi-chord links) + Calibrated Latency Points & EMA line
            let mut prev_ema: Option<(f32, f32, f32)> = None; // (x, y, ema_ms)
            for (idx, item) in self.note_items.iter().enumerate() {
                // Smooth EMA across timed hits even slightly before t_min so curve enters cleanly
                if let Some(d) = item.timed_diff {
                    let ms = (d * 1000.0) as f32;
                    let next_ema = match prev_ema {
                        Some((_, _, e)) => e * 0.80 + ms * 0.20,
                        None => ms,
                    };
                    if item.event_time >= t_min - 0.5 && item.event_time <= t_max + 0.5 {
                        let ex = pad + (((item.event_time - t_min) / span) as f32) * tw;
                        let ey = err_mid_y - ms_to_track_norm(next_ema) * half_eh;
                        if let Some((px, py, _)) = prev_ema {
                            if ex >= pad && px <= pad + tw && (ex - px) < tw * 0.45 {
                                ctx.line(px, py, ex, ey, 1.3, Color::new(0.38, 0.82, 1.0, 0.42));
                            }
                        }
                        prev_ema = Some((ex, ey, next_ema));
                    } else {
                        prev_ema = Some((-999.0, err_mid_y, next_ema));
                    }
                }

                if item.end_time < t_min && item.event_time < t_min {
                    continue;
                }
                if item.note_time > t_max && item.event_time > t_max {
                    break;
                }

                let nx = pad + (((item.note_time - t_min) / span) as f32) * tw;
                let lane_cy = zt_y + (item.lane as f32 + 0.5) * lane_row_h;
                let mcol = item.marker_color();
                let is_sel = self.selected_item_idx == Some(idx);

                // Selected note vertical highlight column connecting 4-lane & latency offset track
                if is_sel && nx >= pad && nx <= pad + tw {
                    ctx.fill(
                        ui,
                        nx - 1.5,
                        zt_y + 1.0,
                        3.0,
                        zt_h - 2.0,
                        Color::new(0.22, 0.74, 0.97, 0.22),
                    );
                }

                // Multi-note chord vertical highlight bar across lanes
                if item.multi && nx >= pad && nx <= pad + tw {
                    ctx.fill(
                        ui,
                        nx - 0.5,
                        zt_y + 2.0,
                        1.0,
                        lanes_h - 4.0,
                        Color::new(1.0, 0.86, 0.36, 0.16),
                    );
                }

                // Draw per-lane note glyph in its dedicated lane (0..4)
                let mut hov_lane = zt_hov && (ctx.mx - nx).abs() <= 6.0 && (ctx.my - lane_cy).abs() <= 5.5;
                match item.lane {
                    1 => {
                        // HOLD: horizontal duration bar `[note_time .. end_time]` (clickable along full bar!)
                        let ex = pad + (((item.end_time - t_min) / span) as f32) * tw;
                        let bar_l = nx.max(pad);
                        let bar_r = ex.min(pad + tw);
                        if bar_r > bar_l {
                            if zt_hov
                                && ctx.mx >= bar_l - 2.0
                                && ctx.mx <= bar_r + 2.0
                                && (ctx.my - lane_cy).abs() <= 5.5
                            {
                                hov_lane = true;
                            }
                            if let Some(brk_t) = item.hold_break_time {
                                let bx = (pad + (((brk_t - t_min) / span) as f32) * tw)
                                    .clamp(bar_l, bar_r);
                                if bx > bar_l {
                                    ctx.fill(
                                        ui,
                                        bar_l,
                                        lane_cy - 2.6,
                                        bx - bar_l,
                                        5.2,
                                        Color::new(COL_LANE_HOLD.r, COL_LANE_HOLD.g, COL_LANE_HOLD.b, 0.78),
                                    );
                                }
                                if bar_r > bx {
                                    ctx.fill(
                                        ui,
                                        bx,
                                        lane_cy - 2.6,
                                        bar_r - bx,
                                        5.2,
                                        Color::new(StudioTheme::ROSE.r, StudioTheme::ROSE.g, StudioTheme::ROSE.b, 0.55),
                                    );
                                }
                                ctx.diag_cross(ui, bx, lane_cy, 3.3, 1.3, StudioTheme::ROSE);
                            } else {
                                ctx.fill(
                                    ui,
                                    bar_l,
                                    lane_cy - 2.6,
                                    (bar_r - bar_l).max(3.0),
                                    5.2,
                                    Color::new(mcol.r, mcol.g, mcol.b, if item.kind == 3 { 0.45 } else { 0.78 }),
                                );
                            }
                            if is_sel || hov_lane {
                                ctx.stroke_box(ui, bar_l, lane_cy - 3.6, (bar_r - bar_l).max(4.0), 7.2, 1.1, WHITE);
                            }
                        }
                        ctx.fill(ui, nx - 1.4, lane_cy - 4.0, 2.8, 8.0, mcol);
                    }
                    2 => {
                        ctx.fill(ui, nx - 2.2, lane_cy - 2.5, 4.4, 5.0, mcol);
                    }
                    3 => {
                        if item.kind == 3 {
                            ctx.diag_cross(ui, nx, lane_cy, 3.4, 1.35, StudioTheme::ROSE);
                        } else {
                            ctx.line(nx - 2.5, lane_cy + 3.2, nx + 2.5, lane_cy - 3.2, 2.0, mcol);
                        }
                    }
                    _ => {
                        if item.kind == 3 {
                            ctx.diag_cross(ui, nx, lane_cy, 3.4, 1.35, StudioTheme::ROSE);
                        } else {
                            ctx.fill(ui, nx - 1.3, lane_cy - 3.8, 2.6, 7.6, mcol);
                        }
                    }
                }

                if is_sel || hov_lane {
                    ctx.circle_lines(nx, lane_cy, 5.2, 1.2, WHITE);
                }
                if hov_lane && ctx.clicked {
                    clicked_marker = Some((idx, item.hold_break_time.unwrap_or(item.event_time)));
                }

                // Plot calibrated timing offset point in Row 3 ONLY for Tap & Hold Head!
                if let Some(d) = item.timed_diff {
                    let hx = pad + (((item.event_time - t_min) / span) as f32) * tw;
                    let ms = (d * 1000.0) as f32;
                    let hy = err_mid_y - ms_to_track_norm(ms) * half_eh;
                    let pcol = if item.kind == 0 {
                        NoteTrackItem::lane_color(item.lane)
                    } else {
                        NoteTrackItem::kind_color(item.kind)
                    };
                    let hov_err = zt_hov && (ctx.mx - hx).abs() <= 6.0 && (ctx.my - hy).abs() <= 6.0;
                    let rad = if is_sel || hov_err {
                        4.2
                    } else if item.kind == 0 {
                        2.3
                    } else {
                        3.2
                    };
                    ctx.circle(hx, hy, rad, pcol);
                    if is_sel || hov_err {
                        ctx.circle_lines(hx, hy, rad + 2.0, 1.2, WHITE);
                    }
                    if hov_err && ctx.clicked {
                        clicked_marker = Some((idx, item.event_time));
                    }
                }
            }

            // Cursor vertical hairline inside zoomed track
            if zt_hov && !self.scrubbing_overview {
                ctx.fill(
                    ui,
                    ctx.mx - 0.5,
                    zt_y + 1.0,
                    1.0,
                    zt_h - 2.0,
                    Color::new(1.0, 1.0, 1.0, 0.24),
                );
            }

            // Center Playhead hairline across both 4-lane & offset rows
            let cx_head = pad + tw * 0.5;
            ctx.fill(ui, cx_head - 0.8, zt_y, 1.6, zt_h, WHITE);
        });

        // Compact track zoom controls (`-` / `±2.00s` / `+`) in top-right corner of zoomed track
        let zc_y = zt_y + 2.0;
        let zc_h = 15.0;
        let mut zoom_btn_clicked = false;
        let z_plus_x = pad + tw - 18.0;
        let z_lbl_x = z_plus_x - 42.0;
        let z_minus_x = z_lbl_x - 16.0;
        let in_zoom_ctrls = ctx.hovered(z_minus_x - 2.0, zc_y - 1.0, 78.0, zc_h + 2.0);
        ctx.fill(
            ui,
            z_minus_x - 1.0,
            zc_y,
            75.0,
            zc_h,
            Color::new(0.04, 0.06, 0.10, 0.88),
        );
        if ctx.code_button(ui, z_minus_x, zc_y, 15.0, zc_h, "-", BtnStyle::Secondary, true, 9.2) {
            self.track_half_window = (self.track_half_window * 1.35).clamp(0.35, 8.0);
            zoom_btn_clicked = true;
        }
        ui.text(format!("±{:.1}s", self.track_half_window))
            .pos(ctx.ux(z_lbl_x + 21.0), ctx.uy(zc_y + zc_h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(8.6))
            .color(StudioTheme::TEXT_SECONDARY)
            .draw_using(&CODE_FONT);
        if ctx.code_button(ui, z_plus_x, zc_y, 15.0, zc_h, "+", BtnStyle::Secondary, true, 9.2) {
            self.track_half_window = (self.track_half_window / 1.35).clamp(0.35, 8.0);
            zoom_btn_clicked = true;
        }

        // Floating tooltip above zoomed track for hovered note or cursor timestamp
        if zt_hov && !in_zoom_ctrls && !self.scrubbing_overview && !self.scrubbing_zoom_track {
            let mut hover_tip: Option<(String, Color)> = None;
            let cursor_t = t_min + (((ctx.mx - pad) / tw).clamp(0.0, 1.0) as f64) * span;
            let half_eh = (err_h - 4.0) * 0.5;
            // Find hovered note again cheaply via binary search around `cursor_t`
            let mut best_dist = 8.0f32;
            let search_lo = self.note_items.partition_point(|r| r.end_time < t_min);
            for item in &self.note_items[search_lo..] {
                if item.note_time > t_max && item.event_time > t_max {
                    break;
                }
                let nx = pad + (((item.note_time - t_min) / span) as f32) * tw;
                let lane_cy = zt_y + (item.lane as f32 + 0.5) * lane_row_h;
                let mut hit = (ctx.mx - nx).abs() <= 6.0 && (ctx.my - lane_cy).abs() <= 5.5;
                let mut dist = (ctx.mx - nx).hypot(ctx.my - lane_cy);
                if item.lane == 1 {
                    let ex = pad + (((item.end_time - t_min) / span) as f32) * tw;
                    let bar_l = nx.max(pad);
                    let bar_r = ex.min(pad + tw);
                    if ctx.mx >= bar_l - 2.0 && ctx.mx <= bar_r + 2.0 && (ctx.my - lane_cy).abs() <= 5.5 {
                        hit = true;
                        dist = (ctx.my - lane_cy).abs();
                    }
                }
                if let Some(d) = item.timed_diff {
                    let hx = pad + (((item.event_time - t_min) / span) as f32) * tw;
                    let hy = err_mid_y - ms_to_track_norm((d * 1000.0) as f32) * half_eh;
                    let ed = (ctx.mx - hx).hypot(ctx.my - hy);
                    if ed <= 6.5 && ed < dist {
                        hit = true;
                        dist = ed;
                    }
                }
                if hit && dist < best_dist {
                    best_dist = dist;
                    let extra = if let Some(brk_t) = item.hold_break_time {
                        format!(" 断连@{}", format_time_ms(brk_t))
                    } else if let Some(d) = item.timed_diff {
                        format!(" {:+.1}ms", d * 1000.0)
                    } else if item.lane == 1 {
                        format!(" {:.0}ms", (item.end_time - item.note_time) * 1000.0)
                    } else {
                        String::new()
                    };
                    let txt = format!(
                        "{} L{}·N{} {}{}  {}",
                        NoteTrackItem::lane_name(item.lane),
                        item.line_id,
                        item.note_id,
                        NoteTrackItem::kind_label(item.kind),
                        extra,
                        format_time_ms(item.note_time),
                    );
                    hover_tip = Some((txt, NoteTrackItem::kind_color(item.kind)));
                }
            }
            let (tip_txt, tip_col) = hover_tip.unwrap_or_else(|| {
                (format_time_ms(cursor_t.clamp(0.0, self.duration)), StudioTheme::TEXT_PRIMARY)
            });
            let tip_w = (tip_txt.chars().count() as f32 * 5.9 + 14.0).max(68.0);
            let tx = ctx.mx.clamp(pad + tip_w * 0.5, pad + tw - tip_w * 0.5);
            ctx.card(
                ui,
                tx - tip_w * 0.5,
                zt_y - 19.0,
                tip_w,
                16.5,
                StudioTheme::BG_CARD,
                Color::new(tip_col.r, tip_col.g, tip_col.b, 0.55),
            );
            ui.text(tip_txt)
                .pos(ctx.ux(tx), ctx.uy(zt_y - 10.75))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(9.2))
                .color(tip_col)
                .draw_using(&CODE_FONT);
        }

        if zoom_btn_clicked {
            self.focus = FocusField::None;
        } else if let Some((idx, target_t)) = clicked_marker {
            self.focus = FocusField::None;
            self.selected_item_idx = Some(idx);
            self.set_playing(false);
            self.seek_to(target_t);
        } else if zt_hov && !in_zoom_ctrls && ctx.clicked {
            self.focus = FocusField::None;
            self.scrubbing_zoom_track = true;
            self.zoom_drag_anchor = Some((ctx.mx, self.play_time));
            self.zoom_drag_moved = false;
        }
        if !ctx.down {
            if self.scrubbing_zoom_track {
                self.scrubbing_zoom_track = false;
                let was_click = !self.zoom_drag_moved;
                let click_x = self.zoom_drag_anchor.map(|(ax, _)| ax).unwrap_or(ctx.mx);
                self.zoom_drag_anchor = None;
                self.zoom_drag_moved = false;
                if was_click {
                    let target = t_min + (((click_x - pad) / tw).clamp(0.0, 1.0) as f64) * span;
                    self.seek_to_ex(target, true);
                } else {
                    self.seek_to_ex(self.play_time, true);
                }
            }
        }
        if self.scrubbing_zoom_track {
            if let Some((ax, at)) = self.zoom_drag_anchor {
                if (ctx.mx - ax).abs() >= 4.0 {
                    self.zoom_drag_moved = true;
                }
                if self.zoom_drag_moved {
                    let dt_drag = -((ctx.mx - ax) as f64 / tw as f64) * (self.track_half_window * 2.0);
                    let target = at + dt_drag;
                    if (target - self.play_time).abs() > 0.0005 {
                        self.seek_to_ex(target, false);
                    }
                }
            }
        }

        // Mouse wheel fine-scrubbing & Ctrl-wheel zoom
        if (ov_hov || zt_hov) && ctx.wheel_y.abs() > 0.001 {
            let ticks = if ctx.wheel_y.abs() > 4.0 {
                (ctx.wheel_y / 120.0).clamp(-6.0, 6.0)
            } else {
                ctx.wheel_y.clamp(-6.0, 6.0)
            } as f64;
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
            let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            let alt = is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt);
            if ctrl {
                let factor = if ticks > 0.0 { 0.82 } else { 1.22 };
                self.track_half_window = (self.track_half_window * factor).clamp(0.35, 8.0);
            } else {
                self.set_playing(false);
                let step_sec = if shift {
                    0.001
                } else if alt {
                    0.100
                } else {
                    1.0 / 60.0
                };
                self.seek_to(self.play_time + ticks * step_sec);
            }
        }

        if ov_hov && !self.scrubbing_zoom_track {
            let hover_t = (((ctx.mx - pad) / tw).clamp(0.0, 1.0) as f64) * dur;
            let tx = ctx.mx.clamp(pad + 36.0, pad + tw - 36.0);
            ctx.card(
                ui,
                tx - 34.0,
                ov_y - 19.0,
                68.0,
                16.0,
                StudioTheme::BG_CARD,
                StudioTheme::BORDER_STRONG,
            );
            ui.text(format_time_ms(hover_t))
                .pos(ctx.ux(tx), ctx.uy(ov_y - 11.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(9.6))
                .color(StudioTheme::TEXT_PRIMARY)
                .draw_using(&CODE_FONT);
        }

        // --- Row 4: Transport + Millisecond Step + Non-Linear Speed Bar & Input ---
        let cy = zt_y + zt_h + 6.0;
        let ch = 28.0;
        let mut x = pad;

        let can_play = self.game_scene.is_some();
        if ctx.button(
            ui,
            x,
            cy,
            64.0,
            ch,
            if self.playing { "暂停" } else { "播放" },
            if self.playing {
                BtnStyle::Active
            } else {
                BtnStyle::Primary
            },
            can_play,
            11.8,
        ) {
            self.focus = FocusField::None;
            self.set_playing(!self.playing);
        }
        x += 70.0;

        for &(lbl, w_btn, step) in &[
            ("-1ms", 42.0, -0.001),
            ("+1ms", 42.0, 0.001),
            ("-1F", 36.0, -1.0 / 60.0),
            ("+1F", 36.0, 1.0 / 60.0),
        ] {
            if ctx.code_button(ui, x, cy, w_btn, ch, lbl, BtnStyle::Secondary, can_play, 10.4) {
                self.focus = FocusField::None;
                self.set_playing(false);
                self.seek_to(self.play_time + step);
            }
            x += w_btn + 4.0;
        }
        x += 4.0;

        ui.text(format!(
            "{} / {}",
            format_time_ms(self.play_time),
            format_time_ms(self.duration)
        ))
        .pos(ctx.ux(x), ctx.uy(cy + ch * 0.5))
        .anchor(0.0, 0.5)
        .no_baseline()
        .size(ctx.tsz(12.0))
        .color(StudioTheme::TEXT_PRIMARY)
        .draw_using(&CODE_FONT);

        // Right controls
        let mut rx = ctx.lw - pad;

        rx -= 96.0;
        if ctx.button(
            ui,
            rx,
            cy,
            96.0,
            ch,
            "导出 MP4",
            BtnStyle::Emerald,
            self.active_path.is_some(),
            11.4,
        ) {
            self.focus = FocusField::None;
            self.launch_offline_render();
        }
        rx -= 8.0;

        rx -= 24.0;
        if ctx.code_button(ui, rx, cy, 24.0, ch, "+", BtnStyle::Secondary, true, 11.4) {
            self.muted = false;
            self.volume = (self.volume + 0.1).min(1.0);
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 58.0;
        let vol_lbl = if self.muted {
            "静音".to_string()
        } else {
            format!("{}%", (self.volume * 100.0).round() as u32)
        };
        if ctx.code_button(
            ui,
            rx,
            cy,
            56.0,
            ch,
            &vol_lbl,
            if self.muted {
                BtnStyle::Secondary
            } else {
                BtnStyle::Active
            },
            true,
            10.8,
        ) {
            self.muted = !self.muted;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 26.0;
        if ctx.code_button(ui, rx, cy, 24.0, ch, "-", BtnStyle::Secondary, true, 11.4) {
            self.muted = false;
            self.volume = (self.volume - 0.1).max(0.0);
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 8.0;

        rx -= 52.0;
        if ctx.button(
            ui,
            rx,
            cy,
            52.0,
            ch,
            "音效",
            if self.sfx_enabled {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.2,
        ) {
            self.sfx_enabled = !self.sfx_enabled;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 6.0;

        rx -= 52.0;
        if ctx.button(
            ui,
            rx,
            cy,
            52.0,
            ch,
            "触控",
            if self.show_touches {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.2,
        ) {
            self.show_touches = !self.show_touches;
            self.seek_to(self.play_time);
        }
        rx -= 10.0;

        // Pitch-Preserve Toggle next to Speed Input
        let pitch_w = 44.0;
        rx -= pitch_w;
        if ctx.button(
            ui,
            rx,
            cy,
            pitch_w,
            ch,
            "保调",
            if self.pitch_preserve {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            can_play,
            10.6,
        ) {
            self.focus = FocusField::None;
            self.pitch_preserve = !self.pitch_preserve;
            self.rebuild_music_for_speed_and_volume();
        }
        rx -= 6.0;

        // Direct Speed Input Box
        let inp_w = 56.0;
        rx -= inp_w;
        let is_spd_focus = self.focus == FocusField::SpeedInput;
        let spd_hov = ctx.hovered(rx, cy, inp_w, ch);
        ctx.card(
            ui,
            rx,
            cy,
            inp_w,
            ch,
            StudioTheme::BG_INPUT,
            if is_spd_focus {
                StudioTheme::BORDER_ACCENT
            } else if spd_hov {
                StudioTheme::BORDER_STRONG
            } else {
                StudioTheme::BORDER_DEFAULT
            },
        );
        if ctx.clicked {
            if spd_hov {
                self.focus = FocusField::SpeedInput;
                self.speed_input_buf.clear();
            } else if is_spd_focus {
                self.commit_speed_input();
                self.focus = FocusField::None;
            }
        }
        let spd_txt = if is_spd_focus {
            format!("{}|", self.speed_input_buf)
        } else {
            format!("{:.2}×", self.speed)
        };
        ui.text(spd_txt)
            .pos(ctx.ux(rx + inp_w * 0.5), ctx.uy(cy + ch * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(11.2))
            .color(if (self.speed - 1.0).abs() > 0.005 || is_spd_focus {
                StudioTheme::ACCENT
            } else {
                StudioTheme::TEXT_PRIMARY
            })
            .draw_using(&CODE_FONT);
        rx -= 8.0;

        // Non-linear Speed Slider
        let sld_w = 132.0f32.min((rx - (x + 168.0)).max(0.0));
        if sld_w >= 64.0 {
            rx -= sld_w;
            let sy = cy + ch * 0.5;
            let track_h = 6.0;
            let sld_hov = ctx.hovered(rx, cy, sld_w, ch);
            ctx.card(
                ui,
                rx,
                sy - track_h * 0.5,
                sld_w,
                track_h,
                StudioTheme::BG_INPUT,
                StudioTheme::BORDER_DEFAULT,
            );
            for &tick_spd in &[0.25, 0.50, 1.00, 2.00] {
                let tu = nonlinear_speed_to_slider(tick_spd);
                let tx = rx + sld_w * tu;
                let th = if (tick_spd - 1.0).abs() < 0.01 { 12.0 } else { 8.0 };
                ctx.fill(
                    ui,
                    tx - 0.5,
                    sy - th * 0.5,
                    1.0,
                    th,
                    Color::new(
                        0.70,
                        0.80,
                        0.94,
                        if (tick_spd - 1.0).abs() < 0.01 { 0.55 } else { 0.25 },
                    ),
                );
            }

            let cur_u = nonlinear_speed_to_slider(self.speed);
            let fill_l = cur_u.min(0.5);
            let fill_r = cur_u.max(0.5);
            ctx.fill(
                ui,
                rx + sld_w * fill_l,
                sy - track_h * 0.5 + 1.0,
                (sld_w * (fill_r - fill_l)).max(1.5),
                track_h - 2.0,
                StudioTheme::ACCENT,
            );
            let knob_x = rx + sld_w * cur_u;
            ctx.circle(
                knob_x,
                sy,
                if sld_hov || self.dragging_speed { 5.6 } else { 4.6 },
                WHITE,
            );
            ctx.circle_lines(knob_x, sy, 5.6, 1.4, StudioTheme::ACCENT);

            if sld_hov && ctx.right_clicked {
                self.set_speed(1.0);
            }
            if sld_hov && ctx.clicked {
                self.focus = FocusField::None;
                self.dragging_speed = true;
            }
            if !ctx.down {
                self.dragging_speed = false;
            }
            if self.dragging_speed {
                let u = ((ctx.mx - rx) / sld_w).clamp(0.0, 1.0);
                let ns = slider_to_nonlinear_speed(u);
                if (ns - self.speed).abs() >= 0.005 {
                    self.set_speed(ns);
                }
            } else if sld_hov && ctx.wheel_y.abs() > 0.001 {
                self.set_speed(self.speed + if ctx.wheel_y > 0.0 { 0.05 } else { -0.05 });
            }
        }
    }
}

impl Drop for RephiPlayerScene {
    fn drop(&mut self) {
        self.stop_audio();
        if !self.standalone {
            crate::rephi::set_offline_ui_active(false);
        }
    }
}

impl Scene for RephiPlayerScene {
    fn update(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if !self.standalone {
            crate::rephi::set_offline_ui_active(true);
        }
        self.handle_dropped_files();
        self.handle_keyboard();

        if let Some(task) = &mut self.load_task {
            if let Some(res) = poll_future(task.as_mut()) {
                self.load_task = None;
                match res {
                    Ok(mut gs) => {
                        self.sim_tm.reset();
                        self.sim_tm.seek_to(0.0);
                        let rt = render_target(1920, 1080);
                        rt.texture.set_filter(FilterMode::Linear);
                        gs.enter(&mut self.sim_tm, Some(rt.clone()))?;
                        crate::mirror::set_in_game_scene(false);
                        gs.force_playing_for_offline();
                        gs.res.alpha = 1.0;
                        self.render_target = Some((1920, 1080, rt));
                        self.game_scene = Some(gs);
                        self.build_calibrated_note_items();
                        self.status_text.clear();
                        self.playing = false;
                        if (self.speed - 1.0).abs() > 0.005 {
                            self.rebuild_music_for_speed_and_volume();
                        }
                        self.seek_to(0.0);
                        #[cfg(target_os = "windows")]
                        if let Some(gs) = self.game_scene.as_mut() {
                            // Same 0-size particle warmup as GameScene::State::Starting on Windows:
                            // initializes the instanced particle VBO so subsequent HUD quads never drop on frame 1.
                            let c1 = gs.res.emitter.emitter.config.clone();
                            let c2 = gs.res.emitter.emitter_square.config.clone();
                            gs.res.emitter.emitter.config.size = 0.0;
                            gs.res.emitter.emitter_square.config.size = 0.0;
                            gs.res.emitter.emitter.emit(vec2(0.0, 0.0), 1);
                            gs.res.emitter.emitter_square.emit(vec2(0.0, 0.0), 1);
                            gs.res.emitter.emitter.config = c1;
                            gs.res.emitter.emitter_square.config = c2;
                        }
                    }
                    Err(err) => {
                        self.status_text = format!("谱面加载失败: {err}");
                    }
                }
            }
        }

        self.advance_playback();
        Ok(())
    }

    fn render(&mut self, _tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        let ctx = StudioCtx::new();
        let body_y = STUDIO_TITLEBAR_H;
        let body_h = (ctx.lh - STUDIO_TITLEBAR_H - BOTTOM_DOCK_H).max(120.0);

        let left_w = if self.sidebar_open { SIDEBAR_W } else { 0.0 };
        let right_w = if self.debug_open { DEBUG_DRAWER_W } else { 0.0 };
        let center_x = left_w;
        let center_w = (ctx.lw - left_w - right_w).max(200.0);

        let vp_y = body_y + STAGE_HEADER_H;
        let vp_h = (body_h - STAGE_HEADER_H).max(80.0);
        let stage_pad = 10.0;
        let avail_w = (center_w - stage_pad * 2.0).max(64.0);
        let avail_h = (vp_h - stage_pad * 2.0).max(64.0);
        let target_aspect = self.desired_stage_aspect(avail_w, avail_h);
        let (draw_w, draw_h) = if avail_w / avail_h > target_aspect {
            (avail_h * target_aspect, avail_h)
        } else {
            (avail_w, avail_w / target_aspect)
        };
        let draw_x = center_x + (center_w - draw_w) * 0.5;
        let draw_y = vp_y + (vp_h - draw_h) * 0.5;

        self.render_stage_offscreen(ui, target_aspect, draw_w, draw_h, ctx.dpi);

        set_camera(&ui.camera());
        clear_background(StudioTheme::BG_APP);

        let sub_str = self
            .manifest
            .as_ref()
            .map(|m| format!("{} · {}", m.chart_name, m.info.level));
        if ctx.draw_window_titlebar(
            ui,
            &mut self.icons,
            "PhiLive Player",
            "PLP",
            sub_str.as_deref().map(|s| (s, StudioTheme::TEXT_SECONDARY)),
            None,
            true,
            self.standalone,
        ) {
            self.stop_audio();
            self.pop_requested = true;
        }

        if self.sidebar_open {
            self.draw_sidebar(ui, &ctx, body_y, body_h);
        }

        // Stage Top Bar
        ctx.fill(ui, center_x, body_y, center_w, STAGE_HEADER_H, StudioTheme::BG_PANEL);
        ctx.fill(
            ui,
            center_x,
            body_y + STAGE_HEADER_H - 1.0,
            center_w,
            1.0,
            StudioTheme::BORDER_SUBTLE,
        );

        let hcy = body_y + (STAGE_HEADER_H - 1.0) * 0.5;
        let mut hx = center_x + 8.0;
        if ctx.button(
            ui,
            hx,
            hcy - 11.5,
            52.0,
            23.0,
            "列表",
            if self.sidebar_open {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.0,
        ) {
            self.sidebar_open = !self.sidebar_open;
        }
        hx += 60.0;

        let mut hrx = center_x + center_w - 8.0;
        hrx -= 72.0;
        if ctx.button(
            ui,
            hrx,
            hcy - 11.5,
            72.0,
            23.0,
            "判定调试",
            if self.debug_open {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.0,
        ) {
            self.debug_open = !self.debug_open;
        }
        hrx -= 6.0;

        let asp_lbl = format!("画幅 {}", self.aspect_mode.label());
        hrx -= 76.0;
        if ctx.button(
            ui,
            hrx,
            hcy - 11.5,
            76.0,
            23.0,
            &asp_lbl,
            if self.aspect_mode != AspectMode::Native {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            },
            true,
            11.0,
        ) {
            self.aspect_mode = self.aspect_mode.next();
            self.reset_stage_view();
        }
        if self.stage_zoom > 1.01 {
            hrx -= 6.0;
            let z_lbl = format!("{:.1}× ↺", self.stage_zoom);
            hrx -= 64.0;
            if ctx.code_button(ui, hrx, hcy - 11.5, 64.0, 23.0, &z_lbl, BtnStyle::Active, true, 10.4) {
                self.reset_stage_view();
            }
        }

        let tele_avail = (hrx - hx - 10.0).max(0.0);
        if tele_avail > 100.0 {
            if let Some(ref gs) = self.game_scene {
                let res = gs.judge.result();
                let frame_no = (self.play_time * 60.0).round() as u64;
                let stats = format!(
                    "F{:05}  {:07}  {:6.2}%  {}x  P{} G{} B{} M{}",
                    frame_no,
                    res.score,
                    res.accuracy * 100.0,
                    gs.judge.combo(),
                    res.counts[0],
                    res.counts[1],
                    res.counts[2],
                    res.counts[3],
                );
                ui.text(stats)
                    .pos(ctx.ux(hx), ctx.uy(hcy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(tele_avail))
                    .size(ctx.tsz(11.4))
                    .color(StudioTheme::TEXT_PRIMARY)
                    .draw_using(&CODE_FONT);
            } else if !self.status_text.is_empty() {
                ui.text(&self.status_text)
                    .pos(ctx.ux(hx), ctx.uy(hcy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(tele_avail))
                    .size(ctx.tsz(11.4))
                    .color(StudioTheme::TEXT_SECONDARY)
                    .draw();
            }
        }

        ctx.card(
            ui,
            draw_x - 1.0,
            draw_y - 1.0,
            draw_w + 2.0,
            draw_h + 2.0,
            BLACK,
            StudioTheme::BORDER_SUBTLE,
        );
        let stage_hov = ctx.hovered(draw_x, draw_y, draw_w, draw_h);

        // Stage Zoom (mouse wheel in debug mode or Ctrl+Wheel anytime) & Pan (middle/right/Shift+left drag)
        if self.game_scene.is_some() {
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
            let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            if stage_hov && ctx.wheel_y.abs() > 0.001 && (self.debug_open || ctrl) {
                let ticks = if ctx.wheel_y.abs() > 4.0 {
                    (ctx.wheel_y / 120.0).clamp(-4.0, 4.0)
                } else {
                    ctx.wheel_y.clamp(-4.0, 4.0)
                };
                let old_z = self.stage_zoom;
                let factor = if ticks > 0.0 { 1.15f32 } else { 1.0 / 1.15f32 };
                let new_z = (old_z * factor.powf(ticks.abs())).clamp(1.0, 6.0);
                if (new_z - old_z).abs() > 1e-4 {
                    let cx_stage = draw_x + draw_w * 0.5;
                    let cy_stage = draw_y + draw_h * 0.5;
                    let rel_x = ctx.mx - cx_stage;
                    let rel_y = ctx.my - cy_stage;
                    let scale_ratio = new_z / old_z;
                    self.stage_pan.0 = rel_x - (rel_x - self.stage_pan.0) * scale_ratio;
                    self.stage_pan.1 = rel_y - (rel_y - self.stage_pan.1) * scale_ratio;
                    self.stage_zoom = new_z;
                    if new_z <= 1.01 {
                        self.reset_stage_view();
                    }
                }
            }

            let pan_pressed = stage_hov
                && (is_mouse_button_pressed(MouseButton::Middle)
                    || is_mouse_button_pressed(MouseButton::Right)
                    || (shift && ctx.clicked && self.stage_zoom > 1.01));
            let pan_down = is_mouse_button_down(MouseButton::Middle)
                || is_mouse_button_down(MouseButton::Right)
                || (shift && ctx.down);
            if pan_pressed {
                self.focus = FocusField::None;
                self.stage_panning = true;
                self.stage_pan_anchor = Some((ctx.mx, ctx.my, self.stage_pan.0, self.stage_pan.1));
            }
            if !pan_down {
                self.stage_panning = false;
                self.stage_pan_anchor = None;
            }
            if self.stage_panning {
                if let Some((ax, ay, px0, py0)) = self.stage_pan_anchor {
                    self.stage_pan.0 = px0 + (ctx.mx - ax);
                    self.stage_pan.1 = py0 + (ctx.my - ay);
                }
            }
        }

        // Clamp stage pan so zoomed content stays bounded inside stage viewport
        let view_w = draw_w * self.stage_zoom;
        let view_h = draw_h * self.stage_zoom;
        let max_px = ((view_w - draw_w) * 0.5).max(0.0);
        let max_py = ((view_h - draw_h) * 0.5).max(0.0);
        self.stage_pan.0 = self.stage_pan.0.clamp(-max_px, max_px);
        self.stage_pan.1 = self.stage_pan.1.clamp(-max_py, max_py);
        let view_x = draw_x + (draw_w - view_w) * 0.5 + self.stage_pan.0;
        let view_y = draw_y + (draw_h - view_h) * 0.5 + self.stage_pan.1;

        self.ensure_ssaa_material();
        if let Some((rt_w, rt_h, rt_tex)) = self
            .render_target
            .as_ref()
            .map(|(w, h, rt)| (*w, *h, rt.texture))
        {
            if self.game_scene.is_some() {
                let ssaa_mat = self.ssaa_material;
                ctx.with_scissor(ui, draw_x, draw_y, draw_w, draw_h, |_ui| {
                    if let Some(mat) = ssaa_mat {
                        mat.set_uniform(
                            "texel_size",
                            (1.0 / rt_w.max(1) as f32, 1.0 / rt_h.max(1) as f32),
                        );
                        gl_use_material(mat);
                    }
                    draw_texture_ex(
                        rt_tex,
                        ctx.ux(view_x),
                        ctx.uy(view_y),
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(ctx.us(view_w), ctx.us(view_h))),
                            flip_y: true,
                            ..Default::default()
                        },
                    );
                    if ssaa_mat.is_some() {
                        gl_use_default_material();
                    }
                });
                let note_clicked = if self.debug_open && self.debug_stage_overlay {
                    self.draw_stage_debug_overlay(
                        ui, &ctx, draw_x, draw_y, draw_w, draw_h, view_x, view_y, view_w, view_h,
                    )
                } else {
                    false
                };
                if ctx.clicked && stage_hov && !note_clicked && !self.stage_panning {
                    self.focus = FocusField::None;
                    self.set_playing(!self.playing);
                }
            }
        }
        if self.game_scene.is_none() {
            let msg = if self.load_task.is_some() {
                "加载中..."
            } else if !self.status_text.is_empty() {
                &self.status_text
            } else {
                "未加载回放"
            };
            ui.text(msg)
                .pos(ctx.ux(draw_x + draw_w * 0.5), ctx.uy(draw_y + draw_h * 0.5))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us((draw_w - 32.0).max(80.0)))
                .size(ctx.tsz(13.0))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw();
        }

        if self.debug_open {
            self.draw_debug_drawer(ui, &ctx, ctx.lw - DEBUG_DRAWER_W, body_y, body_h);
        }

        self.draw_bottom_dock(ui, &ctx, ctx.lh - BOTTOM_DOCK_H);

        Ok(())
    }

    fn next_scene(&mut self, _tm: &mut TimeManager) -> NextScene {
        if let Some(ns) = self.next_scene.take() {
            return ns;
        }
        if self.pop_requested {
            self.pop_requested = false;
            return NextScene::Pop;
        }
        NextScene::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rephi::RephiStats;

    #[test]
    fn test_format_time_ms_precision() {
        assert_eq!(format_time_ms(0.0), "00:00.000");
        assert_eq!(format_time_ms(65.432), "01:05.432");
        assert_eq!(format_time_ms(-0.125), "-00:00.125");
    }

    #[test]
    fn test_ms_to_track_norm_monotonic_and_symmetric() {
        assert_eq!(ms_to_track_norm(0.0), 0.0);
        assert!((ms_to_track_norm(80.0) + ms_to_track_norm(-80.0)).abs() < 1e-6);
        assert!((ms_to_track_norm(160.0) - 1.0).abs() < 1e-6);
        assert!(ms_to_track_norm(40.0) < ms_to_track_norm(80.0));
        assert!(ms_to_track_norm(80.0) < ms_to_track_norm(140.0));
    }

    #[test]
    fn test_nonlinear_speed_curve_bijection_and_center() {
        assert!((slider_to_nonlinear_speed(0.0) - 0.05).abs() < 1e-6);
        assert!((slider_to_nonlinear_speed(0.5) - 1.00).abs() < 1e-6);
        assert!((slider_to_nonlinear_speed(1.0) - 3.00).abs() < 1e-6);

        for &spd in &[0.10, 0.25, 0.37, 0.50, 0.75, 1.00, 1.35, 2.00, 2.75] {
            let u = nonlinear_speed_to_slider(spd);
            let back = slider_to_nonlinear_speed(u);
            assert!((back - spd).abs() <= 0.02, "spd={spd} u={u} back={back}");
        }
    }

    #[test]
    fn test_filter_rephi_entries() {
        let items = vec![
            RephiInspectInfo {
                path: PathBuf::from("20261227_Rrharil.rephi"),
                version: 3,
                chart_name: "Rrhar'il".to_string(),
                chart_level: "AT Lv.16".to_string(),
                chart_hash: "abcdef".to_string(),
                recorded_at: "2026-12-27".to_string(),
                duration: 120.0,
                summary: RephiStats::default(),
                has_embedded_chart: false,
                cache_hit: true,
            },
            RephiInspectInfo {
                path: PathBuf::from("20261227_Spasmodic.rephi"),
                version: 3,
                chart_name: "Spasmodic".to_string(),
                chart_level: "IN Lv.15".to_string(),
                chart_hash: "123456".to_string(),
                recorded_at: "2026-12-27".to_string(),
                duration: 135.0,
                summary: RephiStats::default(),
                has_embedded_chart: false,
                cache_hit: false,
            },
        ];
        assert_eq!(filter_rephi_entries(&items, "").len(), 2);
        assert_eq!(filter_rephi_entries(&items, "rrhar").len(), 1);
        assert_eq!(filter_rephi_entries(&items, "SPAS").len(), 1);
        assert_eq!(filter_rephi_entries(&items, "nonexistent").len(), 0);
    }

    #[test]
    fn test_sort_rephi_entries_desc() {
        let mut items = vec![
            RephiInspectInfo {
                path: PathBuf::from("old.rephi"),
                version: 3,
                chart_name: "Old".to_string(),
                chart_level: "IN Lv.14".to_string(),
                chart_hash: "a".to_string(),
                recorded_at: "2026-12-20T10:00:00+08:00".to_string(),
                duration: 100.0,
                summary: RephiStats::default(),
                has_embedded_chart: false,
                cache_hit: true,
            },
            RephiInspectInfo {
                path: PathBuf::from("newest.rephi"),
                version: 3,
                chart_name: "Newest".to_string(),
                chart_level: "AT Lv.16".to_string(),
                chart_hash: "c".to_string(),
                recorded_at: "2026-12-28T18:30:00+08:00".to_string(),
                duration: 120.0,
                summary: RephiStats::default(),
                has_embedded_chart: false,
                cache_hit: true,
            },
            RephiInspectInfo {
                path: PathBuf::from("mid.rephi"),
                version: 3,
                chart_name: "Mid".to_string(),
                chart_level: "IN Lv.15".to_string(),
                chart_hash: "b".to_string(),
                recorded_at: "2026-12-25T12:00:00+08:00".to_string(),
                duration: 110.0,
                summary: RephiStats::default(),
                has_embedded_chart: false,
                cache_hit: true,
            },
        ];
        sort_rephi_entries_desc(&mut items);
        assert_eq!(items[0].chart_name, "Newest");
        assert_eq!(items[1].chart_name, "Mid");
        assert_eq!(items[2].chart_name, "Old");
    }

    #[test]
    fn test_judge_params_match_modes() {
        let enhanced = JudgeParams::from_scene(JudgeMode::Enhanced, 16.0 / 9.0, 1.0);
        assert!((enhanced.perfect_range - 0.08).abs() < 1e-6);
        assert!((enhanced.good_range - 0.18).abs() < 1e-6);
        assert!((enhanced.hold_tail_lock_sec - 0.22).abs() < 1e-6);

        let challenge = JudgeParams::from_scene(JudgeMode::Challenge, 16.0 / 9.0, 1.0);
        assert!((challenge.perfect_range - 0.04).abs() < 1e-6);
        assert!((challenge.good_range - 0.09).abs() < 1e-6);
        assert!((challenge.hold_tail_lock_sec - 0.14).abs() < 1e-6);

        let phira = JudgeParams::from_scene(JudgeMode::Default, 16.0 / 9.0, 1.0);
        assert!((phira.perfect_range - 0.08).abs() < 1e-6);
        assert!((phira.good_range - 0.16).abs() < 1e-6);
        assert!((phira.hold_tail_lock_sec - 0.22).abs() < 1e-6);
    }
}
