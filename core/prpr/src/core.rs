//! Core module for prpr, submodules:
//!   - [crate::core::anim]
//!   - [crate::core::chart]
//!   - [crate::core::effect]
//!   - [crate::core::line]
//!   - [crate::core::note]
//!   - [crate::core::object]
//!   - [crate::core::render]
//!   - [crate::core::resource]
//!   - [crate::core::smooth]
//!   - [crate::core::tween]

pub use macroquad::color::Color;

pub const NOTE_WIDTH_RATIO_BASE: f64 = 0.13175016;
pub const HEIGHT_RATIO: f64 = 0.83175;

pub const EPS: f64 = 1e-5;

pub type Point = nalgebra::Point2<f32>;
pub type Vector = nalgebra::Vector2<f32>;
pub type Matrix = nalgebra::Matrix3<f32>;

mod anim;
pub use anim::{Anim, AnimFloat, AnimVector, Keyframe};

mod chart;
pub use chart::{Chart, ChartExtra, ChartSettings, HitSoundMap};

mod effect;
pub use effect::{Effect, Uniform};

mod line;
pub use line::{GifFrames, JudgeLine, JudgeLineCache, JudgeLineKind, UIElement};

mod note;
use macroquad::prelude::set_pc_assets_folder;
pub use note::{BadNote, HitSound, Note, NoteKind, RenderConfig};

mod object;
pub use object::{CtrlObject, Object};

mod render;
pub use render::{copy_fbo, internal_id, MSRenderTarget};

mod resource;
pub use resource::{BUILTIN_RESPACK_A, BUILTIN_RESPACK_B, NoteStyle, ParticleEmitter, ResPackInfo, Resource, ResourcePack, BUFFER_SIZE, DPI_VALUE};
#[cfg(target_arch = "wasm32")]
pub use resource::preload_wasm_static_assets;

mod smooth;
pub use smooth::Smooth;

mod tween;
pub use tween::{
    easing_from, BezierTween, ClampedTween, GeneralIntTween, IntClampedTween, IntStaticTween, StaticTween, TweenFunction, TweenId, TweenMajor,
    TweenMinor, Tweenable, TWEEN_FUNCTIONS,
};

#[cfg(feature = "video")]
mod video;
#[cfg(feature = "video")]
pub use prpr_avc::demux_audio;
#[cfg(feature = "video")]
pub use video::{Video, VideoAttach};

use crate::ui::{FontArc, TextPainter};
use std::cell::RefCell;

thread_local! {
    /// Display numerals & hero counters (`google_sans_flex_display.ttf` + `noto_sc_bold.ttf` fallback).
    pub static PGR_FONT: RefCell<Option<TextPainter>> = RefCell::default();
    /// Bold UI headings & titles (`google_sans_flex_bold.ttf` + `noto_sc_bold.ttf` fallback).
    pub static BOLD_FONT: RefCell<Option<TextPainter>> = RefCell::default();
    /// Monospace timestamps, telemetry, room codes, & hit-error ms (`google_sans_code.ttf` + `noto_sc_regular.ttf` fallback).
    pub static CODE_FONT: RefCell<Option<TextPainter>> = RefCell::default();
}

/// Unified font loader for all PhiLive applications:
/// - Primary Regular: `google_sans_flex_regular.ttf` + `noto_sc_regular.ttf`
/// - `BOLD_FONT`: `google_sans_flex_bold.ttf` + `noto_sc_bold.ttf`
/// - `PGR_FONT` (Display): `google_sans_flex_display.ttf` + `noto_sc_bold.ttf`
/// - `CODE_FONT` (Monospace): `google_sans_code.ttf` + `noto_sc_regular.ttf`
///
/// Returns `(primary_painter, cjk_bold_fallback_arc)`.
pub async fn load_philive_fonts() -> anyhow::Result<(TextPainter, FontArc)> {
    use macroquad::file::load_file;

    let cjk_reg = load_file("noto_sc_regular.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok());
    let cjk_bold = load_file("noto_sc_bold.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok())
        .or_else(|| cjk_reg.clone());

    let reg_font = FontArc::try_from_vec(load_file("google_sans_flex_regular.ttf").await?)?;
    let bold_font = load_file("google_sans_flex_bold.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok())
        .unwrap_or_else(|| reg_font.clone());
    let disp_font = load_file("google_sans_flex_display.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok())
        .unwrap_or_else(|| bold_font.clone());
    let code_font = load_file("google_sans_code.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok())
        .unwrap_or_else(|| reg_font.clone());

    let cjk_bold_or_reg = cjk_bold
        .clone()
        .or_else(|| cjk_reg.clone())
        .unwrap_or_else(|| reg_font.clone());
    let cjk_reg_or_reg = cjk_reg.clone().unwrap_or_else(|| reg_font.clone());

    PGR_FONT.with(|it| {
        *it.borrow_mut() = Some(TextPainter::new(disp_font, Some(cjk_bold_or_reg.clone())));
    });
    BOLD_FONT.with(|it| {
        *it.borrow_mut() = Some(TextPainter::new(bold_font, Some(cjk_bold_or_reg.clone())));
    });
    CODE_FONT.with(|it| {
        *it.borrow_mut() = Some(TextPainter::new(code_font, Some(cjk_reg_or_reg)));
    });

    let painter = TextPainter::new(reg_font, cjk_reg);
    Ok((painter, cjk_bold_or_reg))
}

pub fn init_assets() {
    #[cfg(not(target_env = "ohos"))]
    if let Ok(mut exe) = std::env::current_exe() {
        while exe.pop() {
            if exe.join("assets").exists() {
                std::env::set_current_dir(exe).unwrap();
                break;
            }
        }
    }
    #[cfg(target_env = "ohos")]
    let _ = std::env::set_current_dir("/data/storage/el1/bundle/entry/resources/resfile/");
    set_pc_assets_folder("assets");
}

#[derive(serde::Deserialize)]
/// `(i, n, d)`: `i + n / d`
pub struct Triple(i32, u32, u32);
impl Default for Triple {
    fn default() -> Self {
        Self(0, 0, 1)
    }
}

impl Triple {
    pub fn beats(&self) -> f64 {
        self.0 as f64 + self.1 as f64 / self.2 as f64
    }
}

#[derive(Default)] // the default is a dummy
pub struct BpmList {
    /// (beats, time, bpm)
    /// time in seconds
    elements: Vec<(f64, f64, f64)>,
    /// cursor for searching, value is the index of `elements`
    cursor: usize,
}

impl BpmList {
    /// Create a new BpmList from a list of (beats, bpm) pairs
    ///
    /// Basically just calculate the time for each pair(key frame)
    pub fn new(ranges: Vec<(f64, f64)>) -> Self {
        let mut elements = Vec::new();
        let mut time = 0.0;
        let mut last_beats = 0.0;
        let mut last_bpm: Option<f64> = None;
        for (now_beats, bpm) in ranges {
            if let Some(bpm) = last_bpm {
                time += (now_beats - last_beats) * (60. / bpm);
            }
            last_beats = now_beats;
            last_bpm = Some(bpm);
            elements.push((now_beats, time, bpm));
        }
        BpmList { elements, cursor: 0 }
    }

    /// Get the time in seconds for a given beats
    pub fn time_beats(&mut self, beats: f64) -> f64 {
        while let Some(kf) = self.elements.get(self.cursor + 1) {
            if kf.0 > beats {
                break;
            }
            self.cursor += 1;
        }
        while self.cursor != 0 && self.elements[self.cursor].0 > beats {
            self.cursor -= 1;
        }
        let (start_beats, time, bpm) = &self.elements[self.cursor];
        time + (beats - start_beats) * (60. / bpm)
    }

    /// Get the time in seconds for a given `i + n / d`
    pub fn time(&mut self, triple: &Triple) -> f64 {
        self.time_beats(triple.beats())
    }

    /// Get the beat coordinate for a given time in seconds
    pub fn beat(&mut self, time: f64) -> f64 {
        while let Some(kf) = self.elements.get(self.cursor + 1) {
            if kf.1 > time {
                break;
            }
            self.cursor += 1;
        }
        while self.cursor != 0 && self.elements[self.cursor].1 > time {
            self.cursor -= 1;
        }
        let (beats, start_time, bpm) = &self.elements[self.cursor];
        beats + (time - start_time) / (60. / bpm)
    }
}
