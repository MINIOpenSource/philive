//! Data types, layout constants, shaders, and library filtering helpers for `RephiPlayerScene`.

use super::*;

pub(super) const TAP_HOLD_HALF_X: f32 = 0.21 / (16.0 / 9.0) * 2.0;

pub(super) const SSAA_VERTEX: &str = r#"#version 100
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

pub(super) const SSAA_FRAGMENT: &str = r#"#version 100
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

pub(super) const COL_LANE_TAP: Color = Color::new(0.22, 0.74, 0.97, 1.0); // #38BDF8
pub(super) const COL_LANE_HOLD: Color = Color::new(0.20, 0.83, 0.60, 1.0); // #34D399
pub(super) const COL_LANE_DRAG: Color = Color::new(0.98, 0.80, 0.08, 1.0); // #FACC15
pub(super) const COL_LANE_FLICK: Color = Color::new(0.96, 0.45, 0.71, 1.0); // #F472B6

#[inline]
pub(super) fn ms_to_track_norm(ms: f32) -> f32 {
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
pub(super) enum AspectMode {
    Native,
    Widescreen16x9,
    Tablet4x3,
    FitStage,
}

impl AspectMode {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Native => crate::stl!("native"),
            Self::Widescreen16x9 => "16:9",
            Self::Tablet4x3 => "4:3",
            Self::FitStage => crate::stl!("fill"),
        }
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Native => Self::Widescreen16x9,
            Self::Widescreen16x9 => Self::Tablet4x3,
            Self::Tablet4x3 => Self::FitStage,
            Self::FitStage => Self::Native,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FocusField {
    None,
    Search,
    SpeedInput,
}

#[derive(Clone, Debug)]
pub(super) struct RawHoldStart {
    pub(super) time: f64,
    pub(super) perfect: bool,
}

#[derive(Clone, Debug)]
pub(super) struct RawJudged {
    pub(super) time: f64,
    pub(super) kind: u8,
    pub(super) diff: f64,
}

/// Unified per-note record combining chart geometry + replay events across all 4 note types.
#[derive(Clone, Debug)]
pub(super) struct NoteTrackItem {
    pub(super) line_id: u32,
    pub(super) note_id: u32,
    /// `0 = Tap, 1 = Hold, 2 = Drag, 3 = Flick`
    pub(super) lane: u8,
    pub(super) note_time: f64,
    pub(super) end_time: f64,
    /// Trigger timestamp (`HoldStart` or `Judged`)
    pub(super) event_time: f64,
    /// Final judgement: `0 = Perfect, 1 = Good, 2 = Bad, 3 = Miss`
    pub(super) kind: u8,
    /// Calibrated timing error in seconds (`hit_time - note_time`, `-` = Early, `+` = Late).
    /// Present ONLY for `Tap` (`kind <= 2`) and `Hold` (`HoldStart` head hit).
    /// `None` for `Drag`, `Flick`, and unhit `Miss` so latency curves & stats are never skewed.
    pub(super) timed_diff: Option<f64>,
    /// Simultaneous multi-note chord flag
    pub(super) multi: bool,
    pub(super) hold_break_time: Option<f64>,
}

impl NoteTrackItem {
    pub(super) fn lane_name(lane: u8) -> &'static str {
        match lane {
            1 => "Hold",
            2 => "Drag",
            3 => "Flick",
            _ => "Tap",
        }
    }

    pub(super) fn lane_color(lane: u8) -> Color {
        match lane {
            1 => COL_LANE_HOLD,
            2 => COL_LANE_DRAG,
            3 => COL_LANE_FLICK,
            _ => COL_LANE_TAP,
        }
    }

    pub(super) fn kind_label(kind: u8) -> &'static str {
        match kind {
            0 => "Perfect",
            1 => "Good",
            2 => "Bad",
            _ => "Miss",
        }
    }

    pub(super) fn kind_color(kind: u8) -> Color {
        match kind {
            0 => StudioTheme::ACCENT,
            1 => StudioTheme::AMBER,
            2 => Color::new(0.98, 0.45, 0.24, 1.0),
            _ => StudioTheme::ROSE,
        }
    }

    pub(super) fn marker_color(&self) -> Color {
        match self.kind {
            0 => Self::lane_color(self.lane),
            1 => StudioTheme::AMBER,
            2 => Color::new(0.98, 0.45, 0.24, 1.0),
            _ => StudioTheme::ROSE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ListFilter {
    All,
    HasErrors,
    Playable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugTab {
    Diagnostics,
    Events,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EventFilter {
    All,
    Errors,
    Judges,
    Touches,
}

#[derive(Clone, Debug)]
pub(super) enum DebugEventKind {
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
pub(super) struct DebugEventEntry {
    pub(super) time: f64,
    pub(super) note_item_idx: Option<usize>,
    pub(super) kind: DebugEventKind,
}

/// Exact judgement parameters matching `judge.rs` (`Default` / `Enhanced` / `Challenge`).
#[derive(Clone, Copy, Debug)]
pub(super) struct JudgeParams {
    pub(super) mode: JudgeMode,
    pub(super) spd: f64,
    pub(super) perfect_range: f64,
    pub(super) good_range: f64,
    pub(super) bad_range: f64,
    pub(super) flick_range: f64,
    pub(super) tap_hold_half_x: f32,
    pub(super) drag_flick_half_x: f32,
    pub(super) hold_tail_lock_sec: f64,
}

impl JudgeParams {
    pub(super) fn from_scene(mode: JudgeMode, eff_aspect: f32, spd: f64) -> Self {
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

    pub(super) fn mode_label(&self) -> &'static str {
        match self.mode {
            JudgeMode::Default => crate::stl!("default"),
            JudgeMode::Enhanced => crate::stl!("enhanced"),
            JudgeMode::Challenge => crate::stl!("challenge"),
        }
    }

    pub(super) fn half_hit_for_kind(&self, kind: &NoteKind, judge_area: f32) -> f32 {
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

pub(super) fn format_recorded_at_short(recorded_at: &str, path: &Path) -> String {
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

pub(super) fn filter_rephi_entries_ex<'a>(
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

