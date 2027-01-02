//! PhiLive Player (`PLP`) & Embedded Replay Inspector (`PLD` / `PLH`).

mod client_overlay;
mod debug_overlay;
mod playback;
mod types;
mod winui;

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
        format_time_ms, nonlinear_speed_to_slider, slider_to_nonlinear_speed, StudioCtx,
        StudioIcons, StudioTheme,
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


pub use types::{
    filter_rephi_entries, load_sorted_rephi_entries, parse_recorded_at_unix,
    sort_rephi_entries_desc,
};
use types::*;

pub struct RephiPlayerScene {
    standalone: bool,
    client_overlay: bool,
    timeline_open: bool,
    on_export: Option<Box<dyn Fn(&Path) + Send>>,
    icons: StudioIcons,

    sidebar_open: bool,
    debug_open: bool,
    export_open: bool,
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
    pause_times: Vec<f64>,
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
    stage_touch_anchor: Option<(f32, f32, f32, f32)>,
    stage_touch_dragged: bool,
    stage_touch_consumed: bool,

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

    export_res_idx: usize,
    export_fps_idx: usize,
    export_codec: VideoCodec,
    export_show_touches: bool,
    export_skip_pause: bool,
    export_no_shader: bool,
    export_disable_ap_fc: bool,
    export_flip_x: bool,
    export_fade_out: bool,
    export_fade_in: bool,
    export_nightcore: bool,
    export_rainbow: bool,
    export_hud: OfflineHudFlags,
    export_adv_open: bool,
    export_encode_opts: crate::rephi::EncodeAdvancedOptions,
    export_scroll: f32,
    export_output_override: Option<PathBuf>,
    offline_exporter: Option<Box<OfflineRenderScene>>,

    status_text: String,
    next_scene: Option<NextScene>,
    pop_requested: bool,
}


impl Drop for RephiPlayerScene {
    fn drop(&mut self) {
        if let Some(mut exp) = self.offline_exporter.take() {
            exp.abort();
        }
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
        if let Some(exp) = self.offline_exporter.as_mut() {
            if is_key_pressed(KeyCode::Escape) {
                self.abort_offline_render();
            } else {
                let _ = exp.update(_tm);
                if exp.is_finished() {
                    self.offline_exporter = None;
                }
            }
        }
        self.handle_dropped_files();
        self.handle_keyboard();
        if let Some((id, text)) = crate::scene::take_input() {
            match id.as_str() {
                "rephi_speed" => {
                    if let Ok(v) = text.trim().parse::<f64>() {
                        self.set_speed(v);
                    }
                    self.focus = FocusField::None;
                }
                "rephi_search" => {
                    self.search_query = text;
                    self.list_scroll = 0.0;
                    self.focus = FocusField::None;
                }
                _ => {
                    crate::scene::return_input(id, text);
                }
            }
        }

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
                        if self.client_overlay {
                            self.set_playing(true);
                        }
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
        if self.client_overlay {
            let ctx = StudioCtx::new();
            return self.render_client_overlay(ui, &ctx);
        }
        self.render_winui(_tm, ui)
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
                device_width: 2800,
                device_height: 1840,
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
                device_width: 2800,
                device_height: 1840,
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
                device_width: 2800,
                device_height: 1840,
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
                device_width: 2800,
                device_height: 1840,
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
                device_width: 2800,
                device_height: 1840,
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
