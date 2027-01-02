//! Offline video/audio renderer scene (`OfflineRenderScene`) and judgement replay.

#[allow(unused_imports)]
use super::*;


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

pub(super) fn write_wav_stereo_16(path: &Path, frames: &[sasa::Frame], sample_rate: u32) -> Result<()> {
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

pub(super) fn load_sfx_resampled(asset_name: &str, target_sr: u32) -> Option<Vec<sasa::Frame>> {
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

pub(super) fn mix_offline_audio(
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

    const MAX_AUDIO_DURATION_SECS: f64 = 7200.0;
    let max_mix_samples = (sr as usize).saturating_mul(MAX_AUDIO_DURATION_SECS as usize);
    let sfx_gain = 0.72f32;
    let mut overlay = |at_sec: f64, sfx: &Option<Vec<sasa::Frame>>| {
        let Some(clip) = sfx.as_ref() else {
            return;
        };
        let music_sec = at_sec + chart_offset;
        if !music_sec.is_finite() || music_sec < 0.0 || music_sec > MAX_AUDIO_DURATION_SECS {
            return;
        }
        let start = (music_sec * sr as f64).round() as usize;
        let Some(needed) = start.checked_add(clip.len()) else {
            return;
        };
        if needed > max_mix_samples {
            return;
        }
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

pub(super) fn has_ffmpeg_encoder(ffmpeg_bin: &Path, name: &str) -> bool {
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
                        GameSyncEvent::Frame { res_time, .. } if res_time.is_finite() => {
                            Some((*res_time).clamp(0.0, 7200.0))
                        }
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
                    ((paused_ev_count * cfg.fps as u64) / 60).min(7200 * cfg.fps as u64)
                };
                scene.total_frames = (((max_t + 2.0) * cfg.fps as f64).ceil().max(1.0) as u64)
                    .saturating_add(paused_frames_extra);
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

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn abort(&mut self) {
        if !self.finished {
            self.finished = true;
            self.finish_ffmpeg();
            OFFLINE_RENDERING.store(false, Ordering::Relaxed);
            set_offline_hud_flags(None);
            self.status_text = "离线渲染已中止".to_string();
            update_offline_progress(|p| {
                p.active = false;
                p.status = "离线渲染已中止".to_string();
            });
            crate::mirror::push_director_toast("离线渲染已中止", crate::mirror::ToastKind::Info);
        }
    }

    pub(super) fn finish_ffmpeg(&mut self) {
        self.ffmpeg_tx.take();
        if let Some(handle) = self.ffmpeg_thread.take() {
            let _ = handle.join();
        }
    }

    pub(super) fn spawn_ffmpeg(&mut self, mixed_wav: Option<(&Path, u32)>) -> Result<()> {
        let manifest = self.manifest.as_ref().ok_or_else(|| anyhow!("no manifest"))?;
        let work_dir = self.work_dir.as_ref().ok_or_else(|| anyhow!("no work_dir"))?;
        let music_path = crate::dir::Dir::new(work_dir)
            .ok()
            .and_then(|d| d.join(&manifest.info.music).ok());
        let audio_input = mixed_wav
            .filter(|(p, _)| p.exists())
            .map(|(p, sr)| (p.to_path_buf(), Some(sr)))
            .or_else(|| music_path.filter(|p| p.exists()).map(|p| (p, None)));
        let size_arg = format!("{}x{}", self.cfg.width, self.cfg.height);
        let fps_arg = self.cfg.fps.to_string();

        let exe_ffmpeg_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let ffmpeg_bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(exe_ffmpeg_name)))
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
        let adv = self.cfg.encode_opts;
        let crf_val = adv.crf.clamp(10, 36);
        let crf_str = crf_val.to_string();
        let nv_preset = match adv.preset_idx {
            0 => "p1",
            1 => "p2",
            2 => "p4",
            _ => "p6",
        };
        let cpu_preset = match adv.preset_idx {
            0 => "ultrafast",
            1 => "veryfast",
            2 => "medium",
            _ => "slow",
        };
        let svt_preset = match adv.preset_idx {
            0 => "10",
            1 => "8",
            2 => "6",
            _ => "4",
        };
        let pix_fmt = if adv.pix_fmt_10bit { "yuv420p10le" } else { "yuv420p" };

        match self.cfg.codec {
            VideoCodec::H264 => {
                if adv.hw_accel && has_ffmpeg_encoder(&ffmpeg_bin, "h264_nvenc") {
                    self.encoder_name = "H.264 NVENC".to_string();
                    cmd.args([
                        "-c:v",
                        "h264_nvenc",
                        "-preset",
                        nv_preset,
                        "-rc",
                        "vbr",
                        "-cq",
                        &crf_str,
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                } else {
                    self.encoder_name = "H.264 CPU".to_string();
                    cmd.args([
                        "-c:v",
                        "libx264",
                        "-preset",
                        cpu_preset,
                        "-crf",
                        &crf_str,
                        "-pix_fmt",
                        pix_fmt,
                    ]);
                }
            }
            VideoCodec::Av1 => {
                if adv.hw_accel && has_ffmpeg_encoder(&ffmpeg_bin, "av1_nvenc") {
                    self.encoder_name = "AV1 NVENC".to_string();
                    cmd.args([
                        "-c:v",
                        "av1_nvenc",
                        "-preset",
                        nv_preset,
                        "-rc",
                        "vbr",
                        "-cq",
                        &crf_str,
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        pix_fmt,
                    ]);
                } else if has_ffmpeg_encoder(&ffmpeg_bin, "libsvtav1") {
                    self.encoder_name = "AV1 SVT".to_string();
                    cmd.args([
                        "-c:v",
                        "libsvtav1",
                        "-preset",
                        svt_preset,
                        "-crf",
                        &crf_str,
                        "-pix_fmt",
                        pix_fmt,
                    ]);
                } else {
                    self.encoder_name = "H.265 Fallback".to_string();
                    cmd.args([
                        "-c:v",
                        "libx265",
                        "-preset",
                        cpu_preset,
                        "-crf",
                        &crf_str,
                        "-pix_fmt",
                        pix_fmt,
                        "-tag:v",
                        "hvc1",
                    ]);
                }
            }
            VideoCodec::H265 => {
                if adv.hw_accel && has_ffmpeg_encoder(&ffmpeg_bin, "hevc_nvenc") {
                    self.encoder_name = "H.265 NVENC".to_string();
                    cmd.args([
                        "-c:v",
                        "hevc_nvenc",
                        "-preset",
                        nv_preset,
                        "-rc",
                        "vbr",
                        "-cq",
                        &crf_str,
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        pix_fmt,
                        "-tag:v",
                        "hvc1",
                    ]);
                } else {
                    self.encoder_name = "H.265 CPU".to_string();
                    cmd.args([
                        "-c:v",
                        "libx265",
                        "-pix_fmt",
                        pix_fmt,
                        "-crf",
                        &crf_str,
                        "-preset",
                        cpu_preset,
                        "-tag:v",
                        "hvc1",
                    ]);
                }
            }
        }
        if let Some((_, sr_opt)) = &audio_input {
            match adv.audio_bitrate_idx {
                0 => {
                    cmd.args(["-c:a", "aac", "-b:a", "192k"]);
                }
                1 => {
                    cmd.args(["-c:a", "aac", "-b:a", "256k"]);
                }
                3 => {
                    cmd.args(["-c:a", "alac"]);
                }
                _ => {
                    cmd.args(["-c:a", "aac", "-b:a", "320k"]);
                }
            }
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

pub(crate) fn apply_offline_judgement(scene: &mut GameScene, jev: &MirrorJudgeEvent) {
    apply_offline_judgement_ex(scene, jev, true);
}

pub(crate) fn apply_offline_judgement_ex(scene: &mut GameScene, jev: &MirrorJudgeEvent, emit_fx: bool) {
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
                    let mut cur_l = Some(line_id as usize);
                    let mut depth = 0usize;
                    while let Some(li) = cur_l {
                        if li >= scene.chart.lines.len() || depth >= 16 {
                            break;
                        }
                        scene.chart.lines[li].object.set_time(jt);
                        cur_l = scene.chart.lines[li].parent;
                        depth += 1;
                    }
                    let line = &mut scene.chart.lines[line_id as usize];
                    let note = &mut line.notes[note_id as usize];
                    note.object.set_time(jt);
                    // For Hold notes judged Perfect/Good before `end_time` (e.g. Enhanced early tail-lock or head commit),
                    // keep `JudgeStatus::Hold(..., true, INFINITY)` until `end_time` so `Note::render` does NOT dim the
                    // active Hold body to 0.5 alpha (miss visual) and Hold particles continue emitting until `end_time`.
                    if let NoteKind::Hold { end_time, .. } = note.kind {
                        if matches!(tj, Judgement::Perfect | Judgement::Good) && jt < end_time {
                            let prev_at = match note.judge {
                                JudgeStatus::Hold(_, at, ..) => at,
                                _ => jt,
                            };
                            note.judge = JudgeStatus::Hold(
                                matches!(tj, Judgement::Perfect),
                                prev_at,
                                diff,
                                true,
                                f64::INFINITY,
                            );
                        } else {
                            note.judge = JudgeStatus::Judged;
                        }
                    } else {
                        note.judge = JudgeStatus::Judged;
                    }
                }
                scene.judge.commit(jt, tj, line_id, note_id, diff);
                if !emit_fx {
                    return;
                }
                let line = &scene.chart.lines[line_id as usize];
                let note = &line.notes[note_id as usize];
                let is_hold = matches!(note.kind, NoteKind::Hold { .. });
                let line_tr = line.now_transform(&scene.res, &scene.chart.lines);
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
                gs.res.time = chart_t;
                gs.chart.update(&mut gs.res);
                if chart_t < gs.res.track_length {
                    gs.res.alpha = 1.0;
                }
                gs.res.camera.render_target = Some(rt.clone());
                {
                    let mut gl = unsafe { get_internal_gl() };
                    gl.flush();
                }
                crate::ui::set_global_ui_render_target(Some(rt.clone()));
                {
                    let rt_ar = self.render_size.0 as f32 / self.render_size.1.max(1) as f32;
                    let mut rt_ui = Ui::new(
                        ui.text_painter,
                        Some((0, 0, self.render_size.0 as i32, self.render_size.1 as i32)),
                    );
                    set_camera(&Camera2D {
                        zoom: vec2(1.0, -rt_ar),
                        render_target: Some(rt.clone()),
                        viewport: Some((0, 0, self.render_size.0 as i32, self.render_size.1 as i32)),
                        ..Default::default()
                    });
                    clear_background(BLACK);
                    gs.render(&mut self.sim_tm, &mut rt_ui)?;
                }
                // CRITICAL: Flush quad_gl batch & clear scissor so HUD + gameplay are committed to rt
                // and cannot clip the subsequent rt -> flip_rt blit.
                {
                    let mut gl = unsafe { get_internal_gl() };
                    gl.flush();
                    gl.quad_gl.scissor(None);
                }
                crate::ui::set_global_ui_render_target(None);

                // GPU vertical flip (rt -> flip_rt) so ffmpeg does NOT need slow CPU -vf vflip!
                set_camera(&Camera2D {
                    zoom: vec2(2.0 / self.cfg.width as f32, 2.0 / self.cfg.height as f32),
                    target: vec2(self.cfg.width as f32 * 0.5, self.cfg.height as f32 * 0.5),
                    render_target: Some(flip_rt.clone()),
                    viewport: Some((0, 0, self.cfg.width as i32, self.cfg.height as i32)),
                    ..Default::default()
                });
                clear_background(BLACK);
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

        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
            gl.quad_gl.render_pass(None);
            gl.quad_gl.viewport(None);
            gl.quad_gl.scissor(None);
        }
        crate::ui::set_global_ui_render_target(None);

        // In PLD/PLH integrated Dashboard mode (`show_progress_ui == false`), progress is shown
        // in the Offline Render tab so we do not overwrite the OBS broadcast monitor canvas.
        if !self.cfg.show_progress_ui {
            return Ok(());
        }

        set_camera(&ui.camera());
        clear_background(crate::winui::WinUiTheme::MICA_BASE);
        ui.fill_rect(ui.screen_rect(), crate::winui::WinUiTheme::MICA_BASE);
        let pct = (self.frame_idx as f32 / self.total_frames.max(1) as f32 * 100.0).clamp(0.0, 100.0);
        ui.text(&self.status_text)
            .pos(0.0, -0.09)
            .anchor(0.5, 0.5)
            .size(0.46)
            .color(WHITE)
            .draw();
        let bar_w = 0.72;
        let bar_h = 0.022;
        let bar_r = Rect::new(-bar_w * 0.5, -0.015, bar_w, bar_h);
        ui.fill_rect(bar_r, crate::winui::WinUiTheme::WELL_BG);
        ui.fill_rect(
            Rect::new(bar_r.x, bar_r.y, bar_w * (pct / 100.0), bar_h),
            crate::winui::WinUiTheme::ACCENT_FILL,
        );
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

