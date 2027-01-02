//! Dedicated PC mirror host scene (`MirrorHostScene`).

#[allow(unused_imports)]
use super::*;

// ==================== PC DEDICATED HOST SCENE ====================

pub struct MirrorHostScene {
    load_task: LocalTask<Result<LoadingScene>>,
    next_scene: Option<NextScene>,
    lan_ip: String,
    last_chart_name: Option<String>,
    audio_devices: Vec<String>,
    btn_music_minus: RectButton,
    btn_music_plus: RectButton,
    btn_sfx_minus: RectButton,
    btn_sfx_plus: RectButton,
    btn_dev_prev: RectButton,
    btn_dev_next: RectButton,
    btn_dev_refresh: RectButton,
    btn_offline_render: RectButton,
    btn_tournament_toggle: RectButton,
    btn_tournament_pick: RectButton,
    btn_tournament_start: RectButton,
    btn_device_slots: [RectButton; 6],
    valid_ips: Vec<(String, String)>,
    #[allow(dead_code)]
    tournament_picking: std::sync::Arc<AtomicBool>,
    btn_panel_tap_win: RectButton,
    btn_panel_main_stream: RectButton,
    btn_panel_tap_stream: RectButton,
    btn_panel_audio_offload: RectButton,
    btn_panel_close: RectButton,
    show_panel: bool,
    bg_tex: Option<Texture2D>,
    preview_bg_tex: Option<Texture2D>,
    preview_thumb_tex: Option<(Texture2D, f32)>,
    preview_cover_ver: u64,
    shared_canvas_tex: Option<Texture2D>,
    shared_canvas_ver: u64,
    pool_thumbs: std::collections::HashMap<String, Option<Texture2D>>,
    bgm_audio: Option<sasa::AudioManager>,
    bgm: Option<sasa::Music>,
    bgm_device_key: Option<String>,
    bgm_vol: f32,
}

pub(super) fn try_create_waiting_bgm(vol: f32) -> Option<(sasa::AudioManager, sasa::Music)> {
    let eff_vol = if studio_node_role() == StudioNodeRole::Dashboard && !pld_monitor_audio_enabled() {
        0.0
    } else {
        vol
    };
    let bytes = crate::embedded_assets::read_asset("bgm.ogg")
        .or_else(|| crate::embedded_assets::read_asset("ending.ogg"))?;
    let clip = sasa::AudioClip::new(bytes).ok()?;
    let mut audio = crate::ext::create_audio_manger(&Config::default()).ok()?;
    let mut music = audio
        .create_music(
            clip,
            sasa::MusicParams {
                amplifier: eff_vol * 0.75,
                loop_mix_time: 0.0,
                ..Default::default()
            },
        )
        .ok()?;
    let _ = music.play();
    Some((audio, music))
}

impl MirrorHostScene {
    pub fn new() -> Self {
        let role = studio_node_role();
        if is_remote_studio_subscriber() {
            let _ = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
        } else {
            init_receiver();
        }
        crate::track_window::start_offscreen_worker();
        crate::meta_window::start_offscreen_worker();
        let lan_ip = local_lan_ip();
        if !is_remote_studio_subscriber() {
            crate::weblive::set_lan_ip(lan_ip.clone());
            crate::weblive::start_server();
        }
        if role != StudioNodeRole::Dashboard {
            crate::smtc::set_placeholder(crate::stl!("waiting-for-connection").to_string());
        }
        let bg_tex = crate::embedded_assets::read_asset("background.jpg")
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| {
            let rgba = img.resize_exact(320, 180, image::imageops::FilterType::Triangle).blur(6.0).to_rgba8();
            let tex = Texture2D::from_rgba8(rgba.width() as u16, rgba.height() as u16, rgba.as_raw());
            tex.set_filter(FilterMode::Linear);
            tex
        });
        #[cfg(not(any(target_os = "android", target_env = "ohos")))]
        let audio_devices = list_output_audio_devices();
        #[cfg(any(target_os = "android", target_env = "ohos"))]
        let audio_devices = Vec::new();
        let prefs = get_host_audio_prefs();
        let (bgm_audio, bgm) = match try_create_waiting_bgm(prefs.music_volume) {
            Some((a, m)) => (Some(a), Some(m)),
            None => (None, None),
        };
        Self {
            load_task: None,
            next_scene: None,
            lan_ip,
            last_chart_name: None,
            audio_devices,
            btn_music_minus: RectButton::new(),
            btn_music_plus: RectButton::new(),
            btn_sfx_minus: RectButton::new(),
            btn_sfx_plus: RectButton::new(),
            btn_dev_prev: RectButton::new(),
            btn_dev_next: RectButton::new(),
            btn_dev_refresh: RectButton::new(),
            btn_offline_render: RectButton::new(),
            btn_tournament_toggle: RectButton::new(),
            btn_tournament_pick: RectButton::new(),
            btn_tournament_start: RectButton::new(),
            btn_device_slots: std::array::from_fn(|_| RectButton::new()),
            valid_ips: list_valid_lan_ips(),
            tournament_picking: std::sync::Arc::new(AtomicBool::new(false)),
            btn_panel_tap_win: RectButton::new(),
            btn_panel_main_stream: RectButton::new(),
            btn_panel_tap_stream: RectButton::new(),
            btn_panel_audio_offload: RectButton::new(),
            btn_panel_close: RectButton::new(),
            show_panel: false,
            bg_tex,
            preview_bg_tex: None,
            preview_thumb_tex: None,
            preview_cover_ver: 0,
            shared_canvas_tex: None,
            shared_canvas_ver: u64::MAX,
            pool_thumbs: std::collections::HashMap::new(),
            bgm_audio,
            bgm,
            bgm_device_key: prefs.output_device,
            bgm_vol: prefs.music_volume,
        }
    }

    pub(super) fn sync_waiting_bgm(&mut self) {
        let prefs = get_host_audio_prefs();
        let eff_vol = if studio_node_role() == StudioNodeRole::Dashboard && !pld_monitor_audio_enabled() {
            0.0
        } else {
            prefs.music_volume
        };
        if self.bgm_device_key != prefs.output_device || (self.bgm_vol - eff_vol).abs() > 0.01 {
            self.bgm = None;
            self.bgm_audio = None;
            if let Some((a, m)) = try_create_waiting_bgm(prefs.music_volume) {
                self.bgm_audio = Some(a);
                self.bgm = Some(m);
            }
            self.bgm_device_key = prefs.output_device;
            self.bgm_vol = eff_vol;
        }
    }

    pub(super) fn cycle_device(&mut self, delta: isize) {
        let total = self.audio_devices.len() + 1; // 0 = 系统默认
        let cur = get_host_audio_prefs()
            .output_device
            .and_then(|name| self.audio_devices.iter().position(|d| d == &name).map(|i| i + 1))
            .unwrap_or(0);
        let next = (cur as isize + delta).rem_euclid(total as isize) as usize;
        let next_name = if next == 0 {
            None
        } else {
            self.audio_devices.get(next - 1).cloned()
        };
        update_host_audio_prefs(|p| p.output_device = next_name);
    }
}

impl Default for MirrorHostScene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene for MirrorHostScene {
    fn enter(&mut self, _tm: &mut TimeManager, _target: Option<RenderTarget>) -> Result<()> {
        if let Some(bgm) = self.bgm.as_mut() {
            if bgm.paused() {
                let _ = bgm.play();
            }
        }
        Ok(())
    }

    fn touch(&mut self, _tm: &mut TimeManager, touch: &Touch) -> Result<bool> {
        if !self.show_panel {
            return Ok(true);
        }
        if self.btn_panel_close.touch(touch) {
            self.show_panel = false;
            return Ok(true);
        }
        if self.btn_music_minus.touch(touch) {
            update_host_audio_prefs(|p| p.music_volume = ((p.music_volume * 10.0).round() / 10.0 - 0.1).clamp(0.0, 1.5));
            self.sync_waiting_bgm();
            return Ok(true);
        }
        if self.btn_music_plus.touch(touch) {
            update_host_audio_prefs(|p| p.music_volume = ((p.music_volume * 10.0).round() / 10.0 + 0.1).clamp(0.0, 1.5));
            self.sync_waiting_bgm();
            return Ok(true);
        }
        if self.btn_sfx_minus.touch(touch) {
            update_host_audio_prefs(|p| p.sfx_volume = ((p.sfx_volume * 10.0).round() / 10.0 - 0.1).clamp(0.0, 1.5));
            return Ok(true);
        }
        if self.btn_sfx_plus.touch(touch) {
            update_host_audio_prefs(|p| p.sfx_volume = ((p.sfx_volume * 10.0).round() / 10.0 + 0.1).clamp(0.0, 1.5));
            return Ok(true);
        }
        if self.btn_dev_prev.touch(touch) {
            self.cycle_device(-1);
            self.sync_waiting_bgm();
            return Ok(true);
        }
        if self.btn_dev_next.touch(touch) {
            self.cycle_device(1);
            self.sync_waiting_bgm();
            return Ok(true);
        }
        if self.btn_dev_refresh.touch(touch) {
            #[cfg(not(any(target_os = "android", target_env = "ohos")))]
            {
                self.audio_devices = list_output_audio_devices();
            }
            push_toast(format!("已刷新音频设备（共 {} 个）", self.audio_devices.len()), ToastKind::Info);
            return Ok(true);
        }
        if self.btn_panel_tap_win.touch(touch) {
            toggle_tap_window_hotkey();
            return Ok(true);
        }
        if self.btn_panel_main_stream.touch(touch) {
            toggle_main_stream_hotkey();
            return Ok(true);
        }
        if self.btn_panel_tap_stream.touch(touch) {
            toggle_tap_stream_hotkey();
            return Ok(true);
        }
        if self.btn_tournament_toggle.touch(touch) {
            let next = !host_tournament_mode();
            set_host_tournament_mode(next);
            self.valid_ips = list_valid_lan_ips();
            push_toast(
                if next {
                    "已开启赛事模式"
                } else {
                    crate::stl!("exited-tournament-mode")
                },
                if next { ToastKind::Ok } else { ToastKind::Info },
            );
            return Ok(true);
        }
        if host_tournament_mode() {
            let clients = list_hub_clients();
            for (i, client) in clients.iter().take(6).enumerate() {
                if self.btn_device_slots[i].touch(touch) {
                    set_active_hub_slot(client.slot);
                    set_connected_peer(Some(client.peer_ip.clone()));
                    push_toast(
                        format!("当前展示设备已切换为 #{} ({})", client.slot + 1, client.peer_ip),
                        ToastKind::Info,
                    );
                    return Ok(true);
                }
            }
            if self.btn_tournament_pick.touch(touch) {
                #[cfg(all(feature = "server", not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32"))))]
                if !self.tournament_picking.swap(true, Ordering::SeqCst) {
                    let picking = std::sync::Arc::clone(&self.tournament_picking);
                    thread::spawn(move || {
                        let picked = rfd::FileDialog::new()
                            .set_title("选择赛事谱面 (.pez / .zip)")
                            .add_filter("PhiLive Chart", &["pez", "zip"])
                            .pick_file();
                        picking.store(false, Ordering::SeqCst);
                        if let Some(path) = picked {
                            if let Err(err) = host_tournament_select_chart_from_zip(path) {
                                push_toast(format!("加载赛事谱面失败: {err}"), ToastKind::Warn);
                            }
                        }
                    });
                }
                return Ok(true);
            }
            if self.btn_tournament_start.touch(touch) {
                match host_tournament_start_all() {
                    Ok(_) => {
                        self.show_panel = false;
                    }
                    Err(err) => {
                        push_toast(format!("无法开始: {err}"), ToastKind::Warn);
                    }
                }
                return Ok(true);
            }
        } else {
            if self.btn_panel_audio_offload.touch(touch) {
                let on = toggle_host_audio_offload();
                push_toast(
                    if on {
                        crate::stl!("client-audio-offload-on")
                    } else {
                        crate::stl!("client-audio-offload-off")
                    },
                    if on { ToastKind::Ok } else { ToastKind::Info },
                );
                return Ok(true);
            }
        }
        Ok(true)
    }

    fn update(&mut self, _tm: &mut TimeManager) -> Result<()> {
        self.sync_waiting_bgm();
        if let Some(audio) = self.bgm_audio.as_mut() {
            let _ = audio.recover_if_needed();
        }
        let pver = get_preview_cover_ver();
        if pver != self.preview_cover_ver {
            self.preview_cover_ver = pver;
            if let Some(p) = get_preview_cover_path() {
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let aspect = (img.width().max(1) as f32 / img.height().max(1) as f32).clamp(0.6, 2.6);
                        let thumb_rgba = img.to_rgba8();
                        let thumb_tex = Texture2D::from_rgba8(
                            thumb_rgba.width() as u16,
                            thumb_rgba.height() as u16,
                            thumb_rgba.as_raw(),
                        );
                        thumb_tex.set_filter(FilterMode::Linear);
                        self.preview_thumb_tex = Some((thumb_tex, aspect));

                        let blur_rgba = img
                            .resize_exact(320, 180, image::imageops::FilterType::Triangle)
                            .blur(6.0)
                            .to_rgba8();
                        let blur_tex = Texture2D::from_rgba8(
                            blur_rgba.width() as u16,
                            blur_rgba.height() as u16,
                            blur_rgba.as_raw(),
                        );
                        blur_tex.set_filter(FilterMode::Linear);
                        self.preview_bg_tex = Some(blur_tex);
                    }
                }
            } else {
                self.preview_thumb_tex = None;
                self.preview_bg_tex = None;
            }
        }
        if self.load_task.is_none() {
            let launch = RECEIVER_SHARED
                .get_or_init(|| Mutex::new(ReceiverShared::default()))
                .lock()
                .ok()
                .and_then(|mut g| g.pending_launch.take());
            if let Some((chart_dir, info, mut config)) = launch {
                config.disable_effect = !host_shader_enabled();
                if studio_node_role() == StudioNodeRole::Dashboard && !pld_monitor_audio_enabled() {
                    config.volume_music = 0.0;
                    config.volume_sfx = 0.0;
                }
                self.last_chart_name = Some(info.name.clone());
                let cover_opt = sanitize_rel_path(&info.illustration)
                    .map(|rel| chart_dir.join(rel))
                    .filter(|p| p.exists());
                let probed_len = sanitize_rel_path(&info.music)
                    .and_then(|rel| std::fs::read(chart_dir.join(rel)).ok())
                    .and_then(|b| {
                        sasa::AudioClip::probe_length(b.clone())
                            .or_else(|| sasa::AudioClip::new(b).ok().map(|c| c.length()))
                    })
                    .unwrap_or(180.0);
                crate::track_window::set_chart_cover(cover_opt.clone());
                if !is_remote_studio_subscriber() {
                    crate::weblive::set_cover(cover_opt.clone());
                    crate::weblive::set_active_chart_bundle(chart_dir.clone(), info.clone(), config.clone());
                }
                if studio_node_role() != StudioNodeRole::Dashboard {
                    crate::smtc::set_paused_track(
                        info.name.clone(),
                        info.composer.clone(),
                        info.level.clone(),
                        cover_opt,
                        probed_len,
                    );
                }
                match fs::fs_from_file(&chart_dir) {
                    Ok(fs) => {
                        self.load_task = Some(Box::pin(LoadingScene::new(
                            GameMode::View,
                            info,
                            config,
                            fs,
                            None,
                            None,
                            None,
                            None,
                            None,
                        )));
                    }
                    Err(err) => {
                        show_error(err.context("加载同步谱面目录失败"));
                    }
                }
            }
        }

        if let Some(task) = &mut self.load_task {
            if let Some(res) = poll_future(task.as_mut()) {
                self.load_task = None;
                match res {
                    Ok(scene) => {
                        if let Some(bgm) = self.bgm.as_mut() {
                            let _ = bgm.pause();
                        }
                        self.next_scene = Some(NextScene::Overlay(Box::new(scene)));
                    }
                    Err(err) => {
                        show_error(err.context("初始化镜像谱面失败"));
                    }
                }
            }
        }
        Ok(())
    }

    fn render(&mut self, tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        #[cfg(feature = "server")]
        let (art_ver, u0, v0, u1, v1) = {
            let lay = crate::spout_out::get_broadcast_layout();
            let ver = crate::companion_ui::shared_artwork_version()
                .wrapping_mul(31)
                .wrapping_add(crate::spout_out::broadcast_layout_version());
            let (_, _, (gu0, gv0, gu1, gv1)) = lay.uv_slices();
            (ver, gu0, gv0, gu1, gv1)
        };
        #[cfg(not(feature = "server"))]
        let (art_ver, u0, v0, u1, v1) = (
            crate::companion_ui::shared_artwork_version(),
            768.0 / 3072.0,
            400.0 / 2160.0,
            1.0,
            1.0,
        );
        if self.shared_canvas_ver != art_ver || self.shared_canvas_tex.is_none() {
            let (_ver, rgba) = crate::companion_ui::sample_shared_canvas_rgba(
                288,
                220,
                u0,
                v0,
                u1,
                v1,
            );
            if let Some(old) = self.shared_canvas_tex.take() {
                crate::ext::queue_texture_deletion(old);
            }
            let tex = Texture2D::from_rgba8(288, 220, &rgba);
            tex.set_filter(FilterMode::Linear);
            self.shared_canvas_tex = Some(tex);
            self.shared_canvas_ver = art_ver;
        }

        set_camera(&ui.camera());
        let sr = ui.screen_rect();
        if let Some(tex) = self.shared_canvas_tex.or(self.preview_bg_tex).or(self.bg_tex) {
            ui.fill_rect(sr, (tex, sr, crate::ext::ScaleType::Fit, WHITE));
            // Light veil on PLG so PLG stays bright & clear while PLT/PLM's original alpha=146 frosted veil distinguishes them
            ui.fill_rect(sr, Color::from_rgba(8, 12, 20, 36));
        } else {
            ui.fill_rect(sr, Color::from_rgba(16, 18, 24, 255));
        }

        let transfer = RECEIVER_SHARED
            .get_or_init(|| Mutex::new(ReceiverShared::default()))
            .lock()
            .ok()
            .and_then(|g| g.transfer_progress.clone());
        let mut transfer_drawn = false;

        // Shared Song Showcase Card renderer (used by Tournament Preparation & Normal Song Preview)
        let draw_song_stage = |ui: &mut Ui,
                               top_right: Option<&str>,
                               meta_line: &str,
                               title: &str,
                               rows: &[(&str, &str)],
                               thumb_tex: Option<(Texture2D, f32)>| {
            let top_y = -ui.top + 0.078;
            ui.text("PhiLive")
                .pos(-0.91, top_y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.62)
                .color(WHITE)
                .draw_using(&crate::core::BOLD_FONT);

            if let Some(tr_txt) = top_right {
                ui.text(tr_txt)
                    .pos(0.91, top_y)
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(0.36)
                    .color(Color::from_rgba(182, 206, 236, 235))
                    .draw_using(&crate::core::BOLD_FONT);
            }

            let stage = Rect::new(-0.91, -0.48, 1.82, 0.94);
            ui.fill_rect(stage, Color::from_rgba(8, 13, 24, 192));
            ui.fill_rect(
                Rect::new(stage.x, stage.y, stage.w, 0.004),
                Color::from_rgba(255, 255, 255, 42),
            );
            ui.fill_rect(
                Rect::new(stage.x, stage.bottom() - 0.004, stage.w, 0.004),
                Color::from_rgba(255, 255, 255, 28),
            );
            ui.fill_rect(
                Rect::new(stage.x, stage.y, 0.008, stage.h),
                Color::from_rgba(82, 214, 255, 245),
            );

            // Left: High-Res Cover Art (y = -0.41..+0.16, well above bottom divider at +0.245)
            let cov_r = Rect::new(-0.85, -0.41, 0.86, 0.57);
            ui.fill_rect(
                Rect::new(cov_r.x - 0.005, cov_r.y - 0.005, cov_r.w + 0.010, cov_r.h + 0.010),
                Color::from_rgba(255, 255, 255, 52),
            );
            if let Some((thumb, _)) = thumb_tex {
                ui.fill_rect(cov_r, (thumb, cov_r, crate::ext::ScaleType::CropCenter, WHITE));
            } else {
                ui.fill_rect(cov_r, Color::from_rgba(16, 24, 38, 245));
            }

            // Right: ID/Level, Song Title, Metadata Rows (y = -0.115..+0.131, zero overlap with divider at +0.245)
            let rx0 = 0.06;
            let rw = 0.79;
            ui.text(meta_line)
                .pos(rx0, -0.375)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.38)
                .color(Color::from_rgba(255, 222, 118, 248))
                .draw_using(&crate::core::PGR_FONT);

            ui.text(title)
                .pos(rx0, -0.275)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.68)
                .max_width(rw)
                .color(WHITE)
                .draw_using(&crate::core::BOLD_FONT);

            ui.fill_rect(
                Rect::new(rx0, -0.185, rw, 0.003),
                Color::from_rgba(255, 255, 255, 28),
            );

            let mut cy = -0.115;
            for &(lbl, val) in rows {
                ui.text(lbl)
                    .pos(rx0, cy)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(0.32)
                    .color(Color::from_rgba(142, 170, 206, 225))
                    .draw_using(&crate::core::BOLD_FONT);
                let disp_v = if val.trim().is_empty() { "-" } else { val.trim() };
                ui.text(disp_v)
                    .pos(rx0 + 0.125, cy)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(0.35)
                    .max_width(rw - 0.135)
                    .color(Color::from_rgba(238, 244, 255, 248))
                    .draw();
                cy += 0.082;
            }

            // Bottom Strip Divider inside Stage (y = +0.245, footer center at +0.350)
            ui.fill_rect(
                Rect::new(-0.85, 0.245, 1.70, 0.003),
                Color::from_rgba(255, 255, 255, 22),
            );
        };

        if host_tournament_mode() {
            let clients = list_hub_clients();
            let ready_cnt = clients.iter().filter(|c| c.chart_ready).count();
            let jm_str = match host_tournament_judge_mode() {
                crate::config::JudgeMode::Default => crate::stl!("default"),
                crate::config::JudgeMode::Enhanced => crate::stl!("enhanced"),
                crate::config::JudgeMode::Challenge => crate::stl!("challenge"),
            };
            let delay_ms = tournament_uniform_delay_ms();
            let match_sum = crate::tournament::get_match_summary();
            let series_tag = if match_sum.format.is_bo() {
                format!(
                    "{}  ·  {} {} : {} {}  ·  ",
                    match_sum.format.label(),
                    match_sum.red_name,
                    match_sum.red_wins,
                    match_sum.blue_wins,
                    match_sum.blue_name
                )
            } else {
                "积分赛  ·  ".to_string()
            };

            if let Some(brief) = get_tournament_chart_briefing() {
                let top_right = format!("{series_tag}{jm_str}  ·  {}", crate::stl!("fmt-delay-ms", "ms" => delay_ms));
                let meta_line = match brief.info.id {
                    Some(id) => format!("#{id}  ·  {} ({:.1})", brief.info.level, brief.info.difficulty),
                    None => format!("{} ({:.1})", brief.info.level, brief.info.difficulty),
                };
                let mins = (brief.track_length as u32) / 60;
                let secs = (brief.track_length as u32) % 60;
                let dur_val = format!("{mins}:{secs:02}");
                let rows = [
                    (crate::stl!("composer"), brief.info.composer.as_str()),
                    (crate::stl!("charter"), brief.info.charter.as_str()),
                    (crate::stl!("illustrator"), brief.info.illustrator.as_str()),
                    (crate::stl!("duration"), dur_val.as_str()),
                ];
                draw_song_stage(
                    ui,
                    Some(top_right.as_str()),
                    &meta_line,
                    &brief.info.name,
                    &rows,
                    self.preview_thumb_tex,
                );

                let foot_y = 0.350;
                let all_ready = !clients.is_empty() && ready_cnt == clients.len();
                let (wait_txt, wait_col) = if clients.is_empty() {
                    (crate::stl!("waiting-for-device").to_string(), Color::from_rgba(255, 214, 105, 240))
                } else if all_ready {
                    (format!("就绪 {ready_cnt}/{}  ·  等待开始", clients.len()), Color::from_rgba(98, 242, 168, 248))
                } else {
                    (format!("就绪 {ready_cnt}/{}", clients.len()), Color::from_rgba(255, 214, 105, 245))
                };
                ui.text(wait_txt)
                    .pos(-0.85, foot_y)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(0.36)
                    .color(wait_col)
                    .draw_using(&crate::core::BOLD_FONT);

                let mut px = 0.85;
                for c in clients.iter().rev().take(6) {
                    let seat = (b'A' + (c.slot % 26)) as char;
                    let name = c.display_label();
                    let st_txt = if c.chart_ready {
                        format!("{seat} · {name} 就绪")
                    } else {
                        format!("{seat} · {name} 加载中")
                    };
                    let m_w = ui
                        .text(&st_txt)
                        .size(0.28)
                        .measure_using(&crate::core::BOLD_FONT)
                        .w;
                    let pw = (m_w + 0.048).clamp(0.16, 0.34);
                    px -= pw;
                    if px < -0.25 {
                        break;
                    }
                    let pr = Rect::new(px, foot_y - 0.036, pw, 0.072);
                    ui.fill_rect(
                        pr,
                        if c.chart_ready {
                            Color::from_rgba(24, 96, 68, 210)
                        } else {
                            Color::from_rgba(96, 74, 22, 210)
                        },
                    );
                    let accent_c = match c.team {
                        1 => Color::from_rgba(255, 96, 112, 255),
                        2 => Color::from_rgba(88, 182, 255, 255),
                        _ if c.chart_ready => Color::from_rgba(92, 242, 164, 255),
                        _ => Color::from_rgba(255, 212, 98, 255),
                    };
                    ui.fill_rect(Rect::new(pr.x, pr.y, 0.006, pr.h), accent_c);
                    ui.text(st_txt)
                        .pos(pr.center().x + 0.003, pr.center().y)
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .max_width(pw - 0.020)
                        .size(0.28)
                        .color(WHITE)
                        .draw_using(&crate::core::BOLD_FONT);
                    px -= 0.014;
                }
            } else {
                let pool = crate::tournament::list_pool();
                if !pool.is_empty() {
                    // ==================== BROADCAST TOURNAMENT MAP POOL & BP STAGE ====================
                    let top_y = -ui.top + 0.078;
                    let hdr_r = ui
                        .text("PhiLive")
                        .pos(-0.91, top_y)
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(0.62)
                        .color(WHITE)
                        .draw_using(&crate::core::BOLD_FONT);
                    ui.text(crate::stl!("map-draft"))
                        .pos(hdr_r.right() + 0.022, top_y)
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(0.38)
                        .color(Color::from_rgba(168, 216, 255, 238))
                        .draw_using(&crate::core::BOLD_FONT);

                    ui.text(format!(
                        "{}  ·  {jm_str}  ·  {}",
                        match_sum.format.label(),
                        crate::stl!("fmt-delay-ms", "ms" => delay_ms)
                    ))
                        .pos(0.91, top_y)
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .size(0.34)
                        .color(Color::from_rgba(182, 206, 236, 235))
                        .draw_using(&crate::core::BOLD_FONT);

                    let mut grid_top = -ui.top + 0.165;
                    if match_sum.format.is_bo() {
                        // WinUI 3 Dark Rounded Series Scoreboard Banner
                        let sb = Rect::new(-0.91, grid_top, 1.82, 0.135);
                        let sb_path = sb.rounded(0.016);
                        ui.fill_path(&sb_path, Color::new(0.12, 0.13, 0.15, 0.88));
                        ui.stroke_path(&sb_path, 0.0024, Color::new(1.0, 1.0, 1.0, 0.12));
                        ui.fill_path(
                            &Rect::new(sb.x + 0.012, sb.y + 0.020, 0.007, sb.h - 0.040).rounded(0.0035),
                            Color::from_rgba(255, 92, 112, 245),
                        );
                        ui.fill_path(
                            &Rect::new(sb.right() - 0.019, sb.y + 0.020, 0.007, sb.h - 0.040).rounded(0.0035),
                            Color::from_rgba(78, 178, 255, 245),
                        );
                        let scy = sb.center().y;
                        ui.text(&match_sum.red_name)
                            .pos(-0.22, scy)
                            .anchor(1.0, 0.5)
                            .no_baseline()
                            .max_width(0.62)
                            .size(0.52)
                            .color(Color::from_rgba(255, 168, 178, 255))
                            .draw_using(&crate::core::BOLD_FONT);
                        ui.text(format!("{}  :  {}", match_sum.red_wins, match_sum.blue_wins))
                            .pos(0.0, scy)
                            .anchor(0.5, 0.5)
                            .no_baseline()
                            .size(0.68)
                            .color(WHITE)
                            .draw_using(&crate::core::PGR_FONT);
                        ui.text(&match_sum.blue_name)
                            .pos(0.22, scy)
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(0.62)
                            .size(0.52)
                            .color(Color::from_rgba(156, 214, 255, 255))
                            .draw_using(&crate::core::BOLD_FONT);

                        let target = match_sum.target_wins;
                        let series_badge = if match_sum.red_wins >= target {
                            Some((format!("{} 获胜", match_sum.red_name), Color::from_rgba(255, 218, 104, 255)))
                        } else if match_sum.blue_wins >= target {
                            Some((format!("{} 获胜", match_sum.blue_name), Color::from_rgba(255, 218, 104, 255)))
                        } else if target >= 2 && (match_sum.red_wins + 1 == target || match_sum.blue_wins + 1 == target) {
                            Some(("MATCH POINT".to_string(), Color::from_rgba(255, 186, 88, 248)))
                        } else {
                            None
                        };
                        if let Some((b_txt, b_col)) = series_badge {
                            ui.text(b_txt)
                                .pos(sb.right() - 0.032, scy)
                                .anchor(1.0, 0.5)
                                .no_baseline()
                                .size(0.32)
                                .color(b_col)
                                .draw_using(&crate::core::BOLD_FONT);
                        }
                        grid_top = sb.bottom() + 0.025;
                    }

                    // Active BP Turn Banner
                    let turn_bar = Rect::new(-0.91, grid_top, 1.82, 0.078);
                    let (turn_txt, turn_accent) = if let Some(turn) = match_sum.current_turn {
                        let actor = if let Some(sl) = turn.slot {
                            let seat = (b'A' + (sl % 26)) as char;
                            clients
                                .iter()
                                .find(|c| c.slot == sl)
                                .map(|c| format!("席位 {seat} ({})", c.display_label()))
                                .unwrap_or_else(|| format!("席位 {seat}"))
                        } else if turn.team == 1 {
                            match_sum.red_name.clone()
                        } else if turn.team == 2 {
                            match_sum.blue_name.clone()
                        } else {
                            crate::stl!("player-2").to_string()
                        };
                        if turn.is_pick {
                            (
                                format!("当前回合：{actor} 选图"),
                                Color::from_rgba(74, 216, 255, 248),
                            )
                        } else {
                            (
                                format!("当前回合：{actor} 禁图"),
                                Color::from_rgba(255, 102, 122, 248),
                            )
                        }
                    } else if let Some(ref pk) = match_sum.picked_key {
                        let p_title = pool
                            .iter()
                            .find(|e| &e.chart_key == pk)
                            .map(|e| format!("[{}] {}", e.tag, e.title))
                            .unwrap_or_default();
                        (
                            crate::stl!("fmt-locked-chart", "title" => p_title),
                            Color::from_rgba(98, 242, 168, 248),
                        )
                    } else {
                        (
                            crate::stl!("waiting-draft-turn").to_string(),
                            Color::from_rgba(168, 188, 216, 225),
                        )
                    };
                    let tb_path = turn_bar.rounded(0.014);
                    ui.fill_path(&tb_path, Color::new(0.12, 0.13, 0.15, 0.88));
                    ui.stroke_path(&tb_path, 0.0022, Color::new(1.0, 1.0, 1.0, 0.11));
                    ui.fill_path(
                        &Rect::new(turn_bar.x + 0.012, turn_bar.y + 0.016, 0.006, turn_bar.h - 0.032).rounded(0.003),
                        turn_accent,
                    );
                    ui.text(turn_txt)
                        .pos(turn_bar.x + 0.032, turn_bar.center().y)
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(1.52)
                        .size(0.34)
                        .color(turn_accent)
                        .draw_using(&crate::core::BOLD_FONT);
                    ui.text(crate::stl!("fmt-pool-total", "count" => pool.len()))
                        .pos(turn_bar.right() - 0.024, turn_bar.center().y)
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .size(0.28)
                        .color(Color::new(1.0, 1.0, 1.0, 0.62))
                        .draw();
                    grid_top = turn_bar.bottom() + 0.024;

                    // Map Pool Cards Grid (2 or 3 columns adaptive, with smooth auto-scroll when > 5 rows)
                    let cols = if pool.len() > 8 { 3usize } else { 2usize };
                    let total_rows = pool.len().div_ceil(cols).max(1);
                    let vis_rows = total_rows.min(5);
                    let grid_bot = ui.top - 0.048;
                    let avail_h = (grid_bot - grid_top).max(0.30);
                    let gap_x = 0.022;
                    let gap_y = 0.018;
                    let card_h = ((avail_h - gap_y * (vis_rows as f32 - 1.0)) / vis_rows as f32).clamp(0.11, 0.21);
                    let total_content_h =
                        total_rows as f32 * card_h + total_rows.saturating_sub(1) as f32 * gap_y;
                    let max_scroll = (total_content_h - avail_h).max(0.0);

                    // Smooth ping-pong auto-scroll on broadcast when pool overflows 5 rows
                    let scroll_y = if max_scroll > 0.002 {
                        let hold = 3.5f32;
                        let travel = ((total_rows.saturating_sub(vis_rows)) as f32 * 2.2).clamp(1.8, 12.0);
                        let cycle = (hold + travel) * 2.0;
                        let phase = (tm.now() as f32).rem_euclid(cycle);
                        let frac = if phase < hold {
                            0.0
                        } else if phase < hold + travel {
                            let u = (phase - hold) / travel;
                            // Smoothstep ease-in-out
                            u * u * (3.0 - 2.0 * u)
                        } else if phase < hold * 2.0 + travel {
                            1.0
                        } else {
                            let u = (phase - (hold * 2.0 + travel)) / travel;
                            1.0 - (u * u * (3.0 - 2.0 * u))
                        };
                        frac * max_scroll
                    } else {
                        0.0
                    };

                    let grid_w = 1.82;
                    let card_w = (grid_w - gap_x * (cols as f32 - 1.0)) / cols as f32;
                    let clip_top = turn_bar.bottom() + 0.002;
                    let clip_bot = ui.top - 0.008;
                    let grid_rect = Rect::new(-0.91, clip_top, 1.82, (clip_bot - clip_top).max(avail_h));

                    ui.scissor(grid_rect, |ui| {
                    for (idx, item) in pool.iter().enumerate() {
                        // Reliable cover loader: sniff magic bytes from file first, then fall back
                        // to synced base64 thumbnail; pre-crop with `resize_to_fill` to exact 4:3
                        // thumbnail ratio so cover artwork is NEVER stretched!
                        let need_load = match self.pool_thumbs.get(&item.chart_key) {
                            None => true,
                            Some(None) => !item.cover_thumb_b64.is_empty(),
                            Some(Some(_)) => false,
                        };
                        if need_load && self.pool_thumbs.len() < 96 {
                            let decoded_img = item
                                .cover_path
                                .as_ref()
                                .and_then(|p| std::fs::read(p).ok())
                                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                                .or_else(|| {
                                    if item.cover_thumb_b64.is_empty() {
                                        return None;
                                    }
                                    use base64::Engine as _;
                                    base64::engine::general_purpose::STANDARD
                                        .decode(&item.cover_thumb_b64)
                                        .ok()
                                        .and_then(|bytes| image::load_from_memory(&bytes).ok())
                                });
                            let loaded = decoded_img.map(|img| {
                                let thumb = img
                                    .resize_to_fill(256, 192, image::imageops::FilterType::Triangle)
                                    .to_rgba8();
                                let tex = Texture2D::from_rgba8(
                                    thumb.width() as u16,
                                    thumb.height() as u16,
                                    thumb.as_raw(),
                                );
                                tex.set_filter(FilterMode::Linear);
                                tex
                            });
                            self.pool_thumbs.insert(item.chart_key.clone(), loaded);
                        }

                        let c = idx % cols;
                        let r = idx / cols;
                        let cx = -0.91 + c as f32 * (card_w + gap_x);
                        let cy = grid_top + r as f32 * (card_h + gap_y) - scroll_y;
                        if cy + card_h < clip_top - 0.01 || cy > clip_bot + 0.01 {
                            continue;
                        }
                        let cr = Rect::new(cx, cy, card_w, card_h);

                        let (bg_col, border_col, status_badge) = match &item.status {
                            crate::tournament::PoolItemStatus::Available => (
                                Color::new(0.13, 0.14, 0.16, 0.86),
                                Color::new(1.0, 1.0, 1.0, 0.12),
                                None,
                            ),
                            crate::tournament::PoolItemStatus::Banned { by_team, by_name } => {
                                let bc = match by_team {
                                    1 => Color::from_rgba(248, 86, 104, 210),
                                    2 => Color::from_rgba(78, 168, 250, 210),
                                    _ => Color::from_rgba(168, 178, 196, 185),
                                };
                                (
                                    Color::new(0.14, 0.10, 0.11, 0.78),
                                    bc,
                                    Some((format!("BAN · {by_name}"), Color::from_rgba(255, 118, 132, 248))),
                                )
                            }
                            crate::tournament::PoolItemStatus::Picked { by_team, by_name } => {
                                let pc = match by_team {
                                    1 => Color::from_rgba(255, 102, 120, 245),
                                    2 => Color::from_rgba(86, 196, 255, 245),
                                    _ => Color::from_rgba(98, 242, 168, 245),
                                };
                                (
                                    Color::new(0.10, 0.18, 0.16, 0.88),
                                    pc,
                                    Some((format!("PICK · {by_name}"), Color::from_rgba(104, 246, 182, 255))),
                                )
                            }
                            crate::tournament::PoolItemStatus::Played { winner_team } => {
                                let w_lbl = match winner_team {
                                    1 => format!("已完赛 · {}胜", match_sum.red_name),
                                    2 => format!("已完赛 · {}胜", match_sum.blue_name),
                                    _ => crate::stl!("finished").to_string(),
                                };
                                (
                                    Color::new(0.11, 0.11, 0.13, 0.72),
                                    Color::new(1.0, 1.0, 1.0, 0.08),
                                    Some((w_lbl, Color::from_rgba(168, 186, 212, 225))),
                                )
                            }
                        };

                        let is_picked = matches!(item.status, crate::tournament::PoolItemStatus::Picked { .. });
                        let cpath = cr.rounded(0.014);
                        ui.fill_path(&cpath, bg_col);
                        ui.stroke_path(
                            &cpath,
                            if is_picked { 0.0032 } else { 0.0020 },
                            border_col,
                        );

                        let is_dim = matches!(
                            item.status,
                            crate::tournament::PoolItemStatus::Banned { .. }
                                | crate::tournament::PoolItemStatus::Played { .. }
                        );
                        let mask_blind = item.is_blind
                            && !matches!(item.status, crate::tournament::PoolItemStatus::Played { .. });
                        let thumb_h = cr.h - 0.020;
                        // Match exact 4:3 (256x192) pre-cropped thumbnail aspect ratio so artwork never stretches
                        let thumb_w = (thumb_h * (4.0 / 3.0)).min(card_w * 0.34);
                        let thumb_r = Rect::new(cr.x + 0.012, cr.y + 0.010, thumb_w, thumb_h);
                        let thumb_path = thumb_r.rounded(0.010);
                        if !mask_blind {
                            if let Some(Some(tex)) = self.pool_thumbs.get(&item.chart_key) {
                                let tint = if is_dim { Color::new(0.45, 0.45, 0.48, 0.80) } else { WHITE };
                                ui.fill_path(&thumb_path, (*tex, thumb_r, crate::ext::ScaleType::CropCenter, tint));
                            } else {
                                ui.fill_path(&thumb_path, Color::new(0.16, 0.17, 0.20, 0.90));
                            }
                        } else {
                            ui.fill_path(&thumb_path, Color::new(0.16, 0.15, 0.12, 0.92));
                            ui.text("?")
                                .pos(thumb_r.center().x, thumb_r.center().y)
                                .anchor(0.5, 0.5)
                                .no_baseline()
                                .size(0.48)
                                .color(Color::from_rgba(255, 214, 120, 220))
                                .draw_using(&crate::core::BOLD_FONT);
                        }

                        let tx = thumb_r.right() + 0.018;
                        let max_tw = (cr.right() - tx - 0.016).max(0.10);

                        // WinUI 3 Rounded Tag Pill + Level
                        let tag_col = if item.tag.starts_with("AT") {
                            Color::from_rgba(232, 92, 128, 245)
                        } else if item.tag.starts_with("IN") {
                            Color::from_rgba(228, 126, 62, 245)
                        } else if item.tag.starts_with("HD") {
                            Color::from_rgba(66, 158, 232, 245)
                        } else if item.tag.eq_ignore_ascii_case("TB") {
                            Color::from_rgba(218, 168, 42, 252)
                        } else {
                            Color::from_rgba(72, 188, 146, 245)
                        };
                        let tag_r = Rect::new(tx, cr.y + 0.014, 0.088, 0.040);
                        ui.fill_path(&tag_r.rounded(0.008), tag_col);
                        ui.text(&item.tag)
                            .pos(tag_r.center().x, tag_r.center().y)
                            .anchor(0.5, 0.5)
                            .no_baseline()
                            .size(0.25)
                            .color(WHITE)
                            .draw_using(&crate::core::PGR_FONT);

                        let lvl_txt = if mask_blind {
                            "??? Lv.?".to_string()
                        } else {
                            format!("{} ({:.1})", item.level, item.difficulty)
                        };
                        ui.text(lvl_txt)
                            .pos(tag_r.right() + 0.012, tag_r.center().y)
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .size(0.24)
                            .color(Color::from_rgba(196, 214, 238, if is_dim { 155 } else { 235 }))
                            .draw_using(&crate::core::PGR_FONT);

                        if let Some((st_txt, st_col)) = status_badge {
                            ui.text(st_txt)
                                .pos(cr.right() - 0.014, tag_r.center().y)
                                .anchor(1.0, 0.5)
                                .no_baseline()
                                .max_width(max_tw * 0.52)
                                .size(0.24)
                                .color(st_col)
                                .draw_using(&crate::core::BOLD_FONT);
                        }

                        ui.text(if mask_blind { crate::stl!("blind-chart") } else { item.title.as_str() })
                            .pos(tx, cr.y + cr.h * 0.58)
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(max_tw)
                            .size(0.34)
                            .color(if is_dim {
                                Color::from_rgba(162, 174, 192, 200)
                            } else if mask_blind {
                                Color::from_rgba(255, 214, 120, 245)
                            } else {
                                WHITE
                            })
                            .draw_using(&crate::core::BOLD_FONT);

                        ui.text(if mask_blind { "???" } else { item.composer.as_str() })
                            .pos(tx, cr.bottom() - 0.022)
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(max_tw)
                            .size(0.23)
                            .color(Color::from_rgba(142, 164, 192, if is_dim { 145 } else { 215 }))
                            .draw();
                    }
                    if let Some(bg_tex) = self.shared_canvas_tex.or(self.preview_bg_tex).or(self.bg_tex) {
                        crate::winui::draw_tex_scroll_fades(
                            ui,
                            grid_rect,
                            bg_tex,
                            sr,
                            Color::from_rgba(8, 12, 20, 36),
                            scroll_y,
                            max_scroll,
                            0.068,
                        );
                    } else {
                        crate::winui::draw_rect_scroll_fades(
                            ui,
                            grid_rect,
                            scroll_y,
                            max_scroll,
                            0.068,
                            Color::from_rgba(16, 18, 24, 255),
                        );
                    }
                    });
                } else {
                    ui.text("PhiLive")
                        .pos(0.0, -0.06)
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(1.05)
                        .color(WHITE)
                        .draw_using(&crate::core::BOLD_FONT);

                    let sub = if clients.is_empty() {
                        crate::stl!("waiting-for-device").to_string()
                    } else {
                        format!("已连接 {} 台设备  ·  等待选择谱面", clients.len())
                    };
                    ui.text(sub)
                        .pos(0.0, 0.09)
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(0.46)
                        .color(if clients.is_empty() {
                            Color::from_rgba(255, 214, 105, 245)
                        } else {
                            Color::from_rgba(105, 245, 155, 248)
                        })
                        .draw_using(&crate::core::BOLD_FONT);
                }
            }
        } else if let Some(preview) = get_peer_chart_preview() {
            // Normal Mode Song Preview: reuse Tournament Stage Card layout cleanly
            let peer_label = get_connected_peer().map(|p| format!("已连接 {p}"));
            let level_part = match preview.difficulty {
                Some(d) if d > 0.0 => format!("{} ({d:.1})", preview.level),
                _ => preview.level.clone(),
            };
            let meta_line = match preview.id {
                Some(id) => format!("#{id}  ·  {level_part}"),
                None => level_part,
            };
            let rows = [
                (crate::stl!("composer"), preview.composer.as_str()),
                (crate::stl!("charter"), preview.charter.as_str()),
                (crate::stl!("illustrator"), preview.illustrator.as_str()),
            ];
            draw_song_stage(
                ui,
                peer_label.as_deref(),
                &meta_line,
                &preview.name,
                &rows,
                self.preview_thumb_tex,
            );

            let foot_y = 0.350;
            if let Some((ref name, done, total)) = transfer {
                transfer_drawn = true;
                let ratio = (done as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                ui.text(format!(
                    "正在接收 {name}  {:.1}/{:.1} MB ({:.0}%)",
                    done as f64 / 1048576.0,
                    total as f64 / 1048576.0,
                    ratio * 100.0
                ))
                .pos(-0.85, foot_y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.32)
                .max_width(0.90)
                .color(Color::from_rgba(110, 218, 255, 248))
                .draw_using(&crate::core::BOLD_FONT);
                let bar_bg = Rect::new(0.10, foot_y - 0.014, 0.75, 0.028);
                ui.fill_rect(bar_bg, semi_white(0.18));
                ui.fill_rect(
                    Rect::new(bar_bg.x, bar_bg.y, bar_bg.w * ratio, bar_bg.h),
                    Color::from_rgba(70, 195, 255, 255),
                );
            } else {
                ui.text(crate::stl!("waiting-to-start"))
                    .pos(-0.85, foot_y)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(0.36)
                    .color(Color::from_rgba(105, 245, 155, 245))
                    .draw_using(&crate::core::BOLD_FONT);
            }
        } else {
            // Clean minimalist idle display (Normal Mode, no song selected)
            let title_y = -0.06;
            ui.text("PhiLive")
                .pos(0.0, title_y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(1.05)
                .color(WHITE)
                .draw_using(&crate::core::BOLD_FONT);

            let status_y = 0.09;
            if let Some(peer) = get_connected_peer() {
                let status_line = get_peer_status()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("已连接到 {peer}"));
                if let Some(tag) = get_peer_status_tag() {
                    let main_w = ui.text(&status_line).size(0.48).measure().w;
                    let tag_w = ui.text(&tag).size(0.42).measure().w;
                    let gap = 0.025;
                    let total_w = main_w + gap + tag_w;
                    let start_x = -total_w * 0.5;
                    ui.text(status_line)
                        .pos(start_x, status_y)
                        .anchor(0.0, 0.5)
                        .size(0.48)
                        .color(Color::from_rgba(105, 245, 155, 255))
                        .draw();
                    ui.text(tag)
                        .pos(start_x + main_w + gap, status_y)
                        .anchor(0.0, 0.5)
                        .size(0.42)
                        .color(Color::new(0.62, 0.67, 0.76, 0.90))
                        .draw();
                } else {
                    ui.text(status_line)
                        .pos(0.0, status_y)
                        .anchor(0.5, 0.5)
                        .size(0.48)
                        .max_width(1.6)
                        .color(Color::from_rgba(105, 245, 155, 255))
                        .draw();
                }
            } else {
                ui.text(crate::stl!("waiting-for-connection"))
                    .pos(0.0, status_y)
                    .anchor(0.5, 0.5)
                    .size(0.48)
                    .color(Color::from_rgba(255, 214, 105, 255))
                    .draw();
            }
        }

        if !transfer_drawn {
            if let Some((name, done, total)) = transfer {
                let ratio = (done as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                let bar_bg = Rect::new(-0.48, 0.27, 0.96, 0.032);
                ui.fill_rect(bar_bg, semi_white(0.18));
                ui.fill_rect(
                    Rect::new(bar_bg.x, bar_bg.y, bar_bg.w * ratio, bar_bg.h),
                    Color::from_rgba(70, 195, 255, 255),
                );
                ui.text(format!(
                    "正在接收谱面《{name}》 {:.2} / {:.2} MB ({:.0}%)",
                    done as f64 / 1048576.0,
                    total as f64 / 1048576.0,
                    ratio * 100.0
                ))
                .pos(0.0, 0.34)
                .anchor(0.5, 0.5)
                .size(0.32)
                .color(WHITE)
                .draw();
            } else if self.load_task.is_some() {
                ui.full_loading(crate::stl!("loading-synced-chart"), tm.now() as f32);
            }
        } else if self.load_task.is_some() {
            ui.full_loading(crate::stl!("loading-synced-chart"), tm.now() as f32);
        }

        // Control Panel Overlay (toggled by Ctrl + ,)
        if self.show_panel {
            ui.fill_rect(sr, Color::from_rgba(8, 10, 16, 175));
            let card = Rect::new(-0.78, -0.47, 1.56, 0.94);
            ui.fill_rect(card, Color::from_rgba(22, 27, 38, 245));

            ui.text(crate::stl!("control-panel"))
                .pos(-0.70, -0.39)
                .anchor(0.0, 0.5)
                .size(0.56)
                .color(WHITE)
                .draw();

            let r_close = Rect::new(0.56, -0.425, 0.14, 0.070);
            self.btn_panel_close.set(ui, r_close);
            ui.fill_rect(r_close, semi_white(0.15));
            ui.text(crate::stl!("close"))
                .pos(r_close.center().x, r_close.center().y)
                .anchor(0.5, 0.5)
                .size(0.34)
                .color(WHITE)
                .draw();

            let prefs = get_host_audio_prefs();
            let y1 = -0.24;
            ui.text(format!("音乐音量: {:.0}%", prefs.music_volume * 100.0))
                .pos(-0.70, y1)
                .anchor(0.0, 0.5)
                .size(0.38)
                .color(WHITE)
                .draw();
            let r_mm = Rect::new(-0.26, y1 - 0.032, 0.09, 0.064);
            self.btn_music_minus.set(ui, r_mm);
            ui.fill_rect(r_mm, semi_white(0.16));
            ui.text("-").pos(r_mm.center().x, r_mm.center().y).anchor(0.5, 0.5).size(0.45).color(WHITE).draw();

            let r_mp = Rect::new(-0.14, y1 - 0.032, 0.09, 0.064);
            self.btn_music_plus.set(ui, r_mp);
            ui.fill_rect(r_mp, semi_white(0.16));
            ui.text("+").pos(r_mp.center().x, r_mp.center().y).anchor(0.5, 0.5).size(0.45).color(WHITE).draw();

            ui.text(format!("打击音效: {:.0}%", prefs.sfx_volume * 100.0))
                .pos(0.04, y1)
                .anchor(0.0, 0.5)
                .size(0.38)
                .color(WHITE)
                .draw();
            let r_sm = Rect::new(0.48, y1 - 0.032, 0.09, 0.064);
            self.btn_sfx_minus.set(ui, r_sm);
            ui.fill_rect(r_sm, semi_white(0.16));
            ui.text("-").pos(r_sm.center().x, r_sm.center().y).anchor(0.5, 0.5).size(0.45).color(WHITE).draw();

            let r_sp = Rect::new(0.60, y1 - 0.032, 0.09, 0.064);
            self.btn_sfx_plus.set(ui, r_sp);
            ui.fill_rect(r_sp, semi_white(0.16));
            ui.text("+").pos(r_sp.center().x, r_sp.center().y).anchor(0.5, 0.5).size(0.45).color(WHITE).draw();

            let y2 = -0.09;
            let dev_label = prefs.output_device.as_deref().unwrap_or(crate::stl!("system-default-audio-device"));
            ui.text(format!("输出设备: {dev_label}"))
                .pos(-0.70, y2)
                .anchor(0.0, 0.5)
                .size(0.35)
                .max_width(0.95)
                .color(Color::from_rgba(140, 210, 255, 255))
                .draw();
            let r_dp = Rect::new(0.30, y2 - 0.032, 0.09, 0.064);
            self.btn_dev_prev.set(ui, r_dp);
            ui.fill_rect(r_dp, semi_white(0.16));
            ui.text("<").pos(r_dp.center().x, r_dp.center().y).anchor(0.5, 0.5).size(0.42).color(WHITE).draw();

            let r_dn = Rect::new(0.41, y2 - 0.032, 0.09, 0.064);
            self.btn_dev_next.set(ui, r_dn);
            ui.fill_rect(r_dn, semi_white(0.16));
            ui.text(">").pos(r_dn.center().x, r_dn.center().y).anchor(0.5, 0.5).size(0.42).color(WHITE).draw();

            let r_dr = Rect::new(0.52, y2 - 0.032, 0.17, 0.064);
            self.btn_dev_refresh.set(ui, r_dr);
            ui.fill_rect(r_dr, Color::from_rgba(55, 115, 185, 210));
            ui.text(crate::stl!("refresh")).pos(r_dr.center().x, r_dr.center().y).anchor(0.5, 0.5).size(0.34).color(WHITE).draw();

            let y3 = 0.04;
            let r_tw = Rect::new(-0.70, y3, 0.44, 0.078);
            self.btn_panel_tap_win.set(ui, r_tw);
            ui.fill_rect(r_tw, if crate::track_window::is_open() { Color::from_rgba(50, 165, 95, 225) } else { semi_white(0.14) });
            ui.text(if crate::track_window::is_open() { "Track 窗口: 开 (F8)" } else { "Track 窗口: 关 (F8)" })
                .pos(r_tw.center().x, r_tw.center().y).anchor(0.5, 0.5).size(0.32).color(WHITE).draw();

            let r_ms = Rect::new(-0.22, y3, 0.44, 0.078);
            self.btn_panel_main_stream.set(ui, r_ms);
            ui.fill_rect(r_ms, if get_virtual_cam_config().enabled { Color::from_rgba(50, 165, 95, 225) } else { semi_white(0.14) });
            ui.text(if get_virtual_cam_config().enabled { "主画面推流: 开 (F9)" } else { "主画面推流: 关 (F9)" })
                .pos(r_ms.center().x, r_ms.center().y).anchor(0.5, 0.5).size(0.32).color(WHITE).draw();

            let r_ts = Rect::new(0.26, y3, 0.44, 0.078);
            self.btn_panel_tap_stream.set(ui, r_ts);
            ui.fill_rect(r_ts, if crate::track_window::is_stream_enabled() { Color::from_rgba(50, 165, 95, 225) } else { semi_white(0.14) });
            ui.text(if crate::track_window::is_stream_enabled() { "Track 推流: 开 (F10)" } else { "Track 推流: 关 (F10)" })
                .pos(r_ts.center().x, r_ts.center().y).anchor(0.5, 0.5).size(0.32).color(WHITE).draw();

            if host_tournament_mode() {
                // Tournament mode: hide both offload toggles and offline render;
                // show all valid NIC IPs, connected device selector, chart picker, and synchronized start.
                let r_exit_tm = Rect::new(0.24, -0.425, 0.29, 0.070);
                self.btn_tournament_toggle.set(ui, r_exit_tm);
                ui.fill_rect(r_exit_tm, Color::from_rgba(195, 75, 65, 225));
                ui.text(crate::stl!("exit-tournament-mode"))
                    .pos(r_exit_tm.center().x, r_exit_tm.center().y)
                    .anchor(0.5, 0.5)
                    .size(0.32)
                    .color(WHITE)
                    .draw();

                let ip_line = if self.valid_ips.is_empty() {
                    format!("有效网卡 IP: {}", self.lan_ip)
                } else {
                    let joined: Vec<String> = self
                        .valid_ips
                        .iter()
                        .map(|(name, ip)| format!("{name}: {ip}"))
                        .collect();
                    format!("有效网卡 IP: {}", joined.join("  |  "))
                };
                ui.text(ip_line)
                    .pos(-0.70, 0.145)
                    .anchor(0.0, 0.5)
                    .size(0.28)
                    .max_width(1.40)
                    .color(Color::from_rgba(140, 225, 255, 240))
                    .draw();

                let clients = list_hub_clients();
                let active_slot = get_active_hub_slot();
                let ready_cnt = clients.iter().filter(|c| c.chart_ready).count();
                ui.text(format!(
                    "已连接设备 ({} 台，已就绪 {}/{}) — 点击切换当前展示：",
                    clients.len(),
                    ready_cnt,
                    clients.len()
                ))
                .pos(-0.70, 0.195)
                .anchor(0.0, 0.5)
                .size(0.27)
                .color(semi_white(0.82))
                .draw();

                if clients.is_empty() {
                    ui.text(crate::stl!("no-devices-connected"))
                        .pos(-0.70, 0.245)
                        .anchor(0.0, 0.5)
                        .size(0.26)
                        .color(Color::from_rgba(255, 214, 105, 225))
                        .draw();
                } else {
                    for (i, client) in clients.iter().take(6).enumerate() {
                        let col = (i % 3) as f32;
                        let row = (i / 3) as f32;
                        let r_dev = Rect::new(-0.70 + col * 0.475, 0.220 + row * 0.056, 0.455, 0.048);
                        self.btn_device_slots[i].set(ui, r_dev);
                        let is_active = client.slot == active_slot;
                        ui.fill_rect(
                            r_dev,
                            if is_active {
                                Color::from_rgba(50, 165, 95, 230)
                            } else {
                                semi_white(0.14)
                            },
                        );
                        let state = if client.chart_ready { crate::stl!("ready") } else { crate::stl!("waiting") };
                        let tag = if is_active { "★" } else { "" };
                        ui.text(format!("#{}{} {} [{}]", client.slot + 1, tag, client.peer_ip, state))
                            .pos(r_dev.center().x, r_dev.center().y)
                            .anchor(0.5, 0.5)
                            .size(0.25)
                            .color(WHITE)
                            .draw();
                    }
                }

                let chart_label = get_host_tournament_chart_name()
                    .map(|n| format!("选谱: {n}"))
                    .unwrap_or_else(|| crate::stl!("select-chart-pez-zip").to_string());
                let r_pick = Rect::new(-0.70, 0.340, 0.86, 0.064);
                self.btn_tournament_pick.set(ui, r_pick);
                ui.fill_rect(r_pick, Color::from_rgba(55, 115, 185, 230));
                ui.text(chart_label)
                    .pos(r_pick.center().x, r_pick.center().y)
                    .anchor(0.5, 0.5)
                    .size(0.30)
                    .max_width(0.82)
                    .color(WHITE)
                    .draw();

                let r_start = Rect::new(0.19, 0.340, 0.51, 0.064);
                self.btn_tournament_start.set(ui, r_start);
                ui.fill_rect(r_start, Color::from_rgba(48, 175, 102, 235));
                ui.text(crate::stl!("start-match"))
                    .pos(r_start.center().x, r_start.center().y)
                    .anchor(0.5, 0.5)
                    .size(0.34)
                    .color(WHITE)
                    .draw();
            } else {
                let y4 = 0.16;
                let ao = host_audio_offload();
                let r_ao = Rect::new(-0.70, y4, 1.40, 0.078);
                self.btn_panel_audio_offload.set(ui, r_ao);
                ui.fill_rect(r_ao, if ao { Color::from_rgba(50, 165, 95, 225) } else { semi_white(0.14) });
                ui.text(if ao { crate::stl!("client-audio-offload-on") } else { crate::stl!("client-audio-offload-off") })
                    .pos(r_ao.center().x, r_ao.center().y).anchor(0.5, 0.5).size(0.32).color(WHITE).draw();

                let r_off = Rect::new(-0.70, 0.28, 0.68, 0.078);
                self.btn_offline_render.set(ui, r_off);
                ui.fill_rect(r_off, Color::from_rgba(55, 115, 185, 230));
                ui.text("离线渲染 (.rephi)")
                    .pos(r_off.center().x, r_off.center().y)
                    .anchor(0.5, 0.5)
                    .size(0.36)
                    .color(WHITE)
                    .draw();

                let r_tm = Rect::new(0.02, 0.28, 0.68, 0.078);
                self.btn_tournament_toggle.set(ui, r_tm);
                ui.fill_rect(r_tm, Color::from_rgba(165, 110, 42, 230));
                ui.text(crate::stl!("tournament-beta"))
                    .pos(r_tm.center().x, r_tm.center().y)
                    .anchor(0.5, 0.5)
                    .size(0.36)
                    .color(WHITE)
                    .draw();
            }

            ui.text(format!("WebLive: http://{}:{}", self.lan_ip, crate::weblive::WEBLIVE_PORT))
                .pos(0.0, 0.415)
                .anchor(0.5, 0.5)
                .size(0.30)
                .color(Color::from_rgba(130, 210, 255, 235))
                .draw();
        }

        Ok(())
    }

    fn next_scene(&mut self, _tm: &mut TimeManager) -> NextScene {
        self.next_scene.take().unwrap_or_default()
    }
}

