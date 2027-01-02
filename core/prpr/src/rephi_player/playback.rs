//! Replay loading, audio/playback control, seeking, keyboard shortcuts, and offscreen stage rendering.

use super::*;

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
            client_overlay: false,
            timeline_open: true,
            on_export: None,
            icons: StudioIcons::default(),

            sidebar_open: true,
            debug_open: false,
            export_open: false,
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
            pause_times: Vec::new(),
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
            stage_touch_anchor: None,
            stage_touch_dragged: false,
            stage_touch_consumed: false,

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

            export_res_idx: 0,
            export_fps_idx: 0,
            export_codec: VideoCodec::H265,
            export_show_touches: true,
            export_skip_pause: true,
            export_no_shader: false,
            export_disable_ap_fc: false,
            export_flip_x: false,
            export_fade_out: false,
            export_fade_in: false,
            export_nightcore: false,
            export_rainbow: false,
            export_hud: OfflineHudFlags::default(),
            export_adv_open: false,
            export_encode_opts: crate::rephi::EncodeAdvancedOptions::default(),
            export_scroll: 0.0,
            export_output_override: None,
            offline_exporter: None,

            status_text: crate::stl!("no-replay-loaded").to_string(),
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

    /// Client-embedded replay player: full-screen stage with floating bottom timeline
    /// and floating right-hand judgment debug drawer (no Studio titlebar or left sidebar).
    pub fn new_client_overlay(
        rephi_path: PathBuf,
        chart_override: Option<PathBuf>,
        on_export: Option<Box<dyn Fn(&Path) + Send>>,
    ) -> Self {
        let mut scene = Self::new_with_entries(None, chart_override, false, Some(Vec::new()));
        scene.client_overlay = true;
        scene.sidebar_open = false;
        scene.timeline_open = true;
        scene.debug_open = false;
        scene.on_export = on_export;
        scene.open_rephi(rephi_path);
        scene
    }

    pub(super) fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        }
    }

    pub(super) fn refresh_library(&mut self) {
        self.entries = list_recent_rephis()
            .into_iter()
            .take(500)
            .filter_map(|p| inspect_rephi_manifest(&p).ok())
            .collect();
        sort_rephi_entries_desc(&mut self.entries);
    }

    pub(super) fn current_judge_params(&self) -> JudgeParams {
        let mode = self
            .manifest
            .as_ref()
            .map(|m| m.config.judge_mode)
            .unwrap_or(JudgeMode::Default);
        let eff_aspect = self.native_aspect.max(0.5);
        let spd = self
            .manifest
            .as_ref()
            .map(|m| m.config.speed as f64)
            .unwrap_or(1.0);
        JudgeParams::from_scene(mode, eff_aspect, spd)
    }

    pub(super) fn reset_stage_view(&mut self) {
        self.stage_zoom = 1.0;
        self.stage_pan = (0.0, 0.0);
        self.stage_panning = false;
        self.stage_pan_anchor = None;
    }

    pub(super) fn open_rephi(&mut self, path: PathBuf) {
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
                self.native_aspect = manifest.effective_aspect_ratio().clamp(1.0, 2.45);

                self.raw_hold_starts.clear();
                self.raw_judged.clear();
                self.note_items.clear();
                self.note_item_map.clear();
                self.touch_frames.clear();
                self.pause_times.clear();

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
                        if *paused {
                            if self.pause_times.last().is_none_or(|&prev| (ft - prev).abs() > 0.5) {
                                self.pause_times.push(ft);
                            }
                        } else {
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
                if !manifest.info.force_aspect_ratio && cfg.aspect_ratio.is_none() {
                    cfg.aspect_ratio = Some(self.native_aspect);
                }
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
                    device_width: i.device_width,
                    device_height: i.device_height,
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
    pub(super) fn build_calibrated_note_items(&mut self) {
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
    pub(super) fn chart_total_offset(gs: &GameScene) -> f64 {
        gs.offset() as f64
    }

    pub(super) fn stop_audio(&mut self) {
        self.music_started = false;
        if let Some(gs) = self.game_scene.as_mut() {
            let _ = gs.music.pause();
        }
    }

    pub(super) fn set_speed(&mut self, new_speed: f64) {
        let clamped = (new_speed.clamp(0.05, 3.00) * 100.0).round() / 100.0;
        self.speed = clamped;
        self.speed_input_buf = format!("{clamped:.2}");
        self.rebuild_music_for_speed_and_volume();
    }

    pub(super) fn rebuild_music_for_speed_and_volume(&mut self) {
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

    pub(super) fn set_playing(&mut self, play: bool) {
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

    pub(super) fn seek_to(&mut self, target_sec: f64) {
        self.seek_to_ex(target_sec, true);
    }

    pub(super) fn seek_to_ex(&mut self, target_sec: f64, sync_audio: bool) {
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

    pub(super) fn jump_to_next_pause(&mut self) {
        if self.pause_times.is_empty() {
            return;
        }
        let target = self
            .pause_times
            .iter()
            .copied()
            .find(|&pt| pt > self.play_time + 0.05)
            .unwrap_or(self.pause_times[0]);
        self.set_playing(false);
        self.seek_to(target);
    }

    pub(super) fn jump_to_adjacent_error(&mut self, forward: bool) {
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

    pub(super) fn play_hit_sfx(gs: &mut GameScene, jev: &MirrorJudgeEvent, vol: f32) {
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

    pub(super) fn advance_playback(&mut self) {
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

    pub(super) fn export_resolution(&self) -> (u32, u32) {
        match self.export_res_idx {
            0 => {
                if let Some((w, h)) = self.manifest.as_ref().and_then(|m| m.device_resolution()) {
                    (((w.clamp(320, 7680)) & !1).max(320), ((h.clamp(240, 4320)) & !1).max(240))
                } else {
                    (1920, 1080)
                }
            }
            2 => (2560, 1440),
            3 => (3840, 2160),
            _ => (1920, 1080),
        }
    }

    pub(super) fn export_fps(&self) -> u32 {
        match self.export_fps_idx {
            1 => 120,
            2 => 240,
            _ => 60,
        }
    }

    pub(super) fn abort_offline_render(&mut self) {
        if let Some(mut exp) = self.offline_exporter.take() {
            exp.abort();
        }
    }

    pub(super) fn launch_offline_render(&mut self) {
        let Some(path) = self.active_path.clone() else {
            return;
        };
        if self.offline_exporter.is_some() {
            return;
        }
        self.set_playing(false);
        let (width, height) = self.export_resolution();
        let fps = self.export_fps();
        let output_path = self
            .export_output_override
            .clone()
            .unwrap_or_else(|| default_output_path_for(&path, width, height, fps));
        let cfg = OfflineRenderConfig {
            rephi_path: path,
            chart_override: self.chart_override.clone(),
            width,
            height,
            fps,
            output_path,
            show_touches: self.export_show_touches,
            skip_pause: self.export_skip_pause,
            no_shader: self.export_no_shader,
            disable_ap_fc: self.export_disable_ap_fc,
            flip_x: self.export_flip_x,
            fade_out: self.export_fade_out,
            fade_in: self.export_fade_in,
            nightcore: self.export_nightcore,
            rainbow: self.export_rainbow,
            hud: self.export_hud,
            codec: self.export_codec,
            encode_opts: self.export_encode_opts,
            exit_on_finish: false,
            show_progress_ui: false,
        };
        self.export_open = true;
        self.debug_open = false;
        self.offline_exporter = Some(Box::new(OfflineRenderScene::new(cfg)));
    }

    pub(super) fn handle_dropped_files(&mut self) {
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

    pub(super) fn commit_speed_input(&mut self) {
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

    pub(super) fn handle_keyboard(&mut self) {
        match self.focus {
            FocusField::Search => {
                for ch in crate::scene::drain_chars_pressed() {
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
                for ch in crate::scene::drain_chars_pressed() {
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
        if self.client_overlay && is_key_pressed(KeyCode::Escape) {
            self.stop_audio();
            self.pop_requested = true;
            return;
        }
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

    pub(super) fn ensure_ssaa_material(&mut self) {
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

    pub(super) fn desired_stage_aspect(&self, avail_w: f32, avail_h: f32) -> f32 {
        match self.aspect_mode {
            AspectMode::Native => self.native_aspect.clamp(1.0, 2.45),
            AspectMode::Widescreen16x9 => 16.0 / 9.0,
            AspectMode::Tablet4x3 => 4.0 / 3.0,
            AspectMode::FitStage => (avail_w / avail_h.max(1.0)).clamp(1.0, 2.45),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_stage_offscreen(
        &mut self,
        ui: &mut Ui,
        _target_aspect: f32,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        view_x: f32,
        view_y: f32,
        view_w: f32,
        view_h: f32,
        dpi: f32,
    ) {
        let Some(gs) = self.game_scene.as_mut() else {
            return;
        };

        // True global 2x SSAA sub-region rendering:
        // Allocate `rt` to the EXACT visible `clip` dimensions at 2x SSAA, and pass the
        // zoomed virtual full-stage viewport `(v_x, v_y, v_w, v_h)` to `prpr` (`Ui::new`) so
        // OpenGL hardware-clips everything outside the visible zoomed area. Even at 6x zoom,
        // `prpr` renders ONLY the visible sub-region directly at crisp 2x SSAA!
        static MAX_STAGE_RT_DIM: once_cell::sync::Lazy<u32> = once_cell::sync::Lazy::new(|| {
            let mut max_sz: miniquad::gl::GLint = 4096;
            unsafe {
                miniquad::gl::glGetIntegerv(miniquad::gl::GL_MAX_TEXTURE_SIZE, &mut max_sz);
            }
            (max_sz as u32).clamp(2048, 6144)
        });
        let phys_w = (clip_w * dpi).round().max(1.0);
        let phys_h = (clip_h * dpi).round().max(1.0);
        let max_dim = *MAX_STAGE_RT_DIM as f32;
        // Client Replay uses native 1x resolution (no 2x SSAA supersampling); standalone PLP keeps 2x SSAA.
        let ssaa_mult = if self.client_overlay { 1.0 } else { 2.0 };
        let raw_w = phys_w * ssaa_mult;
        let raw_h = phys_h * ssaa_mult;
        let cap_scale = (max_dim / raw_w.max(raw_h).max(1.0)).min(1.0);
        let rw = (raw_w * cap_scale).round().max(2.0) as u32;
        let rh = (raw_h * cap_scale).round().max(2.0) as u32;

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

        // Map full zoomed stage `(view_x, view_y, view_w, view_h)` into OpenGL bottom-up
        // pixel coordinates inside `rt` `(0..rt_w, 0..rt_h)`.
        let sx = rt_w as f32 / clip_w.max(1.0);
        let sy = rt_h as f32 / clip_h.max(1.0);
        let v_x = ((view_x - clip_x) * sx).round() as i32;
        let v_w = (view_w * sx).round().max(2.0) as i32;
        let v_h = (view_h * sy).round().max(2.0) as i32;
        let v_y = (((clip_y + clip_h) - (view_y + view_h)) * sy).round() as i32;
        let stage_ar = v_w as f32 / v_h.max(1) as f32;

        if !gs.res.info.force_aspect_ratio {
            let prev_ar = gs.res.config.aspect_ratio.unwrap_or(0.0);
            if (prev_ar - stage_ar).abs() > 1e-4 {
                gs.res.config.aspect_ratio = Some(stage_ar);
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
            let mut rt_ui = Ui::new(ui.text_painter, Some((v_x, v_y, v_w, v_h)));
            set_camera(&Camera2D {
                zoom: vec2(1.0, -stage_ar),
                render_target: Some(rt),
                viewport: Some((0, 0, rt_w as i32, rt_h as i32)),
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

}
