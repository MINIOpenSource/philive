//! Dashboard initialization, pointer/keyboard input, modal editing, and file drop handlers.

#[allow(unused_imports)]
use super::*;

impl PhiLiveDashboard {
    pub fn new() -> Self {
        let load_icon = |name: &str| {
            crate::embedded_assets::read_asset(name)
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|img| {
                    let rgba = img.to_rgba8();
                    let tex = Texture2D::from_rgba8(
                        rgba.width() as u16,
                        rgba.height() as u16,
                        rgba.as_raw(),
                    );
                    tex.set_filter(FilterMode::Linear);
                    tex
                })
        };
        let icon_tex = load_icon("icon.png");
        let icon_medium_tex = load_icon("icon_medium.png");
        let icon_micro_tex = load_icon("icon_micro.png");

        #[cfg(not(any(target_os = "android", target_env = "ohos", target_arch = "wasm32")))]
        let audio_devices = list_output_audio_devices();
        #[cfg(any(target_os = "android", target_env = "ohos", target_arch = "wasm32"))]
        let audio_devices = Vec::new();

        Self {
            icon_tex,
            icon_medium_tex,
            icon_micro_tex,
            bg_tex: None,
            bg_ver: u64::MAX,
            show_guides: false,
            layout_locked: false,
            lan_ip: get_local_lan_ip(),
            valid_ips: get_valid_lan_ips(),
            last_ip_refresh: Instant::now(),
            audio_devices,
            picking_chart: Arc::new(AtomicBool::new(false)),
            importing_pool: Arc::new(AtomicBool::new(false)),
            normal_tab: NormalDockTab::Control,
            tournament_tab: TournamentDockTab::Roster,
            roster_scroll: 0,
            pool_scroll: 0.0,
            edit_modal: None,
            queue_input_tag: String::new(),
            queue_input_title: String::new(),
            queue_focus: QueueInputFocus::None,
            queue_scroll: 0,
            saved_music_vol: 1.0,
            saved_sfx_vol: 1.0,
            toasts: Vec::new(),
            last_touch_pos: None,
            active_touch_id: None,
            touch_wheel_y: 0.0,
            #[cfg(target_env = "ohos")]
            ohos_modal_dispatched: false,
            show_bili_advanced: false,
            show_bili_connect_confirm: false,
            start_match_confirm_armed: false,
            drag_stage_seam: 0,
        }
    }

    pub(super) fn poll_pointer(&mut self, dpi: f32) -> (f32, f32, bool) {
        let raw_dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);
        let ptr_scale = raw_dpi / dpi.max(1.0);
        let (raw_mx, raw_my) = mouse_position();
        let (mut mx, mut my) = (raw_mx * ptr_scale, raw_my * ptr_scale);
        let mut clicked = is_mouse_button_pressed(MouseButton::Left);
        self.touch_wheel_y = 0.0;

        for t in touches() {
            let tx = t.position.x * ptr_scale;
            let ty = t.position.y * ptr_scale;
            match t.phase {
                TouchPhase::Started => {
                    self.active_touch_id = Some(t.id);
                    self.last_touch_pos = Some((tx, ty));
                    mx = tx;
                    my = ty;
                    clicked = true;
                }
                TouchPhase::Moved => {
                    if self.active_touch_id == Some(t.id) || self.active_touch_id.is_none() {
                        if let Some((_, prev_y)) = self.last_touch_pos {
                            let dy = ty - prev_y;
                            if dy.abs() > 14.0 {
                                self.touch_wheel_y = if dy > 0.0 { 1.0 } else { -1.0 };
                                self.last_touch_pos = Some((tx, ty));
                            }
                        } else {
                            self.last_touch_pos = Some((tx, ty));
                        }
                        mx = tx;
                        my = ty;
                    }
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    if self.active_touch_id == Some(t.id) {
                        self.active_touch_id = None;
                        self.last_touch_pos = None;
                    }
                }
                _ => {}
            }
        }
        (mx, my, clicked)
    }

    #[inline]
    pub(super) fn effective_wheel_y(&self) -> f32 {
        let (_, wy) = mouse_wheel();
        if wy.abs() > 0.05 {
            wy
        } else {
            self.touch_wheel_y
        }
    }

    pub(super) fn poll_edit_modal_input(&mut self) {
        #[cfg(target_env = "ohos")]
        {
            if let Some((id, text)) = crate::scene::take_input() {
                if id == "_pld_modal" {
                    self.ohos_modal_dispatched = false;
                    if let Some(m) = self.edit_modal.as_mut() {
                        m.value = text.chars().take(m.max_chars).collect();
                        self.commit_edit_modal();
                    }
                    return;
                }
            }
            if let Some(id) = crate::scene::take_input_cancelled() {
                if id == "_pld_modal" {
                    self.ohos_modal_dispatched = false;
                    self.edit_modal = None;
                    return;
                }
            }
            if let Some(m) = self.edit_modal.as_ref() {
                if !self.ohos_modal_dispatched {
                    self.ohos_modal_dispatched = true;
                    crate::scene::request_input(
                        "_pld_modal",
                        inputbox::InputBox::new()
                            .default_text(&m.value)
                            .title(&m.title),
                    );
                }
            } else {
                self.ohos_modal_dispatched = false;
            }
        }

        let Some(modal) = self.edit_modal.as_mut() else {
            return;
        };
        let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        if is_key_pressed(KeyCode::Escape) {
            self.edit_modal = None;
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            self.commit_edit_modal();
            while get_char_pressed().is_some() {}
            return;
        }
        if ctrl && is_key_pressed(KeyCode::V) {
            if let Some(clip) = read_text_from_clipboard() {
                for ch in clip.chars().filter(|c| !c.is_control()) {
                    if modal.value.chars().count() < modal.max_chars {
                        modal.value.push(ch);
                    }
                }
            }
            while get_char_pressed().is_some() {}
            return;
        }
        if ctrl && is_key_pressed(KeyCode::U) {
            modal.value.clear();
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Backspace) {
            modal.value.pop();
        }
        for ch in crate::scene::drain_chars_pressed() {
            if ch.is_control() {
                continue;
            }
            if modal.value.chars().count() < modal.max_chars {
                modal.value.push(ch);
            }
        }
    }

    pub(super) fn commit_edit_modal(&mut self) {
        let Some(modal) = self.edit_modal.take() else {
            return;
        };
        let val = modal.value.trim().to_string();
        match modal.target {
            PldEditTarget::PlayerName { client_id, seat } => {
                send_or_execute_studio_command(StudioCommand::SetHubClientName {
                    client_id,
                    name: val.clone(),
                });
                if val.is_empty() {
                    push_director_toast(format!("已清除席位 {seat} 选手名绑定"), ToastKind::Info);
                } else {
                    push_director_toast(format!("已绑定席位 {seat}: {val}"), ToastKind::Ok);
                }
            }
            PldEditTarget::TeamName { team } => {
                if team == 1 {
                    send_or_execute_studio_command(StudioCommand::SetTeamNames {
                        red: Some(val),
                        blue: None,
                    });
                } else {
                    send_or_execute_studio_command(StudioCommand::SetTeamNames {
                        red: None,
                        blue: Some(val),
                    });
                }
            }
            PldEditTarget::PoolTag { chart_key } => {
                send_or_execute_studio_command(StudioCommand::SetPoolItemTag {
                    chart_key,
                    tag: val,
                });
            }
            PldEditTarget::PlsAddress => {
                set_studio_target_server(if val.is_empty() { None } else { Some(val.clone()) });
                push_director_toast(
                    if val.is_empty() {
                        crate::stl!("pls-auto-discovery-restored").to_string()
                    } else {
                        format!("正在连接 PLS: {val}")
                    },
                    ToastKind::Info,
                );
            }
            PldEditTarget::BiliAppId => {
                if val.is_empty() {
                    send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                        app_id: Some(0),
                        code: None,
                        access_key_id: None,
                        access_key_secret: None,
                        relay_url: None,
                    });
                } else if let Ok(id) = val.parse::<i64>() {
                    send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                        app_id: Some(id),
                        code: None,
                        access_key_id: None,
                        access_key_secret: None,
                        relay_url: None,
                    });
                    push_director_toast(format!("已保存 B站 App ID: {id}"), ToastKind::Ok);
                } else {
                    push_director_toast(crate::stl!("app-id-must-be-numeric"), ToastKind::Warn);
                }
            }
            PldEditTarget::BiliCode => {
                send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                    app_id: None,
                    code: Some(val.clone()),
                    access_key_id: None,
                    access_key_secret: None,
                    relay_url: None,
                });
                push_director_toast(
                    if val.is_empty() { crate::stl!("cleared-streamer-auth-code") } else { crate::stl!("saved-streamer-auth-code") },
                    ToastKind::Ok,
                );
            }
            PldEditTarget::BiliAccessKeyId => {
                send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                    app_id: None,
                    code: None,
                    access_key_id: Some(val.clone()),
                    access_key_secret: None,
                    relay_url: None,
                });
                push_director_toast(
                    if val.is_empty() { crate::stl!("cleared-accesskey-id") } else { crate::stl!("updated-accesskey-id") },
                    ToastKind::Ok,
                );
            }
            PldEditTarget::BiliAccessKeySecret => {
                send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                    app_id: None,
                    code: None,
                    access_key_id: None,
                    access_key_secret: Some(val.clone()),
                    relay_url: None,
                });
                push_director_toast(
                    if val.is_empty() { crate::stl!("cleared-accesskey-secret") } else { crate::stl!("updated-accesskey-secret") },
                    ToastKind::Ok,
                );
            }
            PldEditTarget::BiliRelayUrl => {
                send_or_execute_studio_command(StudioCommand::BiliUpdateConfig {
                    app_id: None,
                    code: None,
                    access_key_id: None,
                    access_key_secret: None,
                    relay_url: Some(val.clone()),
                });
                push_director_toast(
                    if val.is_empty() {
                        "已清空 Relay 地址"
                    } else {
                        crate::stl!("updated-relay-url")
                    },
                    ToastKind::Ok,
                );
            }
            PldEditTarget::BroadcastSize => {
                let parts: Vec<u32> = val
                    .split(|c: char| !c.is_ascii_digit())
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
                if parts.len() >= 2 {
                    crate::spout_out::mark_local_layout_editing(800);
                    crate::spout_out::set_broadcast_size(parts[0], parts[1]);
                    let lay = crate::spout_out::get_broadcast_layout();
                    send_or_execute_studio_command(StudioCommand::SetBroadcastLayout {
                        comp_w: lay.comp_w,
                        comp_h: lay.comp_h,
                        plm_ratio: lay.plm_ratio,
                        plt_ratio: lay.plt_ratio,
                        arrangement: lay.arrangement.as_u8(),
                    });
                    push_director_toast(
                        format!("推流画布尺寸已设为 {}×{}", lay.comp_w, lay.comp_h),
                        ToastKind::Ok,
                    );
                } else {
                    push_director_toast("格式无效，请输入 宽x高", ToastKind::Warn);
                }
            }
        }
    }

    pub(super) fn poll_queue_text_input(&mut self) {
        if self.edit_modal.is_some() {
            return;
        }
        if self.queue_focus == QueueInputFocus::None {
            // Drain stray character events so switching focus later doesn't dump stale chars
            while get_char_pressed().is_some() {}
            return;
        }
        let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        if is_key_pressed(KeyCode::Escape) {
            self.queue_focus = QueueInputFocus::None;
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Tab) {
            self.queue_focus = match self.queue_focus {
                QueueInputFocus::Tag => QueueInputFocus::Title,
                QueueInputFocus::Title => QueueInputFocus::Tag,
                QueueInputFocus::None => QueueInputFocus::None,
            };
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            self.submit_queue_input();
            while get_char_pressed().is_some() {}
            return;
        }
        if ctrl && is_key_pressed(KeyCode::V) {
            if let Some(clip) = read_text_from_clipboard() {
                let clean: String = clip
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect();
                match self.queue_focus {
                    QueueInputFocus::Tag => {
                        if self.queue_input_tag.chars().count() < 16 {
                            self.queue_input_tag.push_str(&clean);
                        }
                    }
                    QueueInputFocus::Title => {
                        if self.queue_input_title.chars().count() < 80 {
                            self.queue_input_title.push_str(&clean);
                        }
                    }
                    QueueInputFocus::None => {}
                }
            }
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Backspace) {
            match self.queue_focus {
                QueueInputFocus::Tag => {
                    self.queue_input_tag.pop();
                }
                QueueInputFocus::Title => {
                    self.queue_input_title.pop();
                }
                QueueInputFocus::None => {}
            }
        }
        for ch in crate::scene::drain_chars_pressed() {
            if ch.is_control() {
                continue;
            }
            match self.queue_focus {
                QueueInputFocus::Tag => {
                    if self.queue_input_tag.chars().count() < 16 {
                        self.queue_input_tag.push(ch);
                    }
                }
                QueueInputFocus::Title => {
                    if self.queue_input_title.chars().count() < 80 {
                        self.queue_input_title.push(ch);
                    }
                }
                QueueInputFocus::None => {}
            }
        }
    }

    pub(super) fn submit_queue_input(&mut self) {
        let title = self.queue_input_title.trim().to_string();
        let raw_tag = self.queue_input_tag.trim().to_string();
        if title.is_empty() && raw_tag.is_empty() {
            push_director_toast("请输入曲名或谱面 ID", ToastKind::Warn);
            return;
        }
        let tag = if raw_tag.is_empty() {
            String::new()
        } else if raw_tag.starts_with('#') {
            raw_tag
        } else {
            format!("#{raw_tag}")
        };
        let final_title = if title.is_empty() {
            crate::stl!("untitled-chart").to_string()
        } else {
            title
        };
        send_or_execute_studio_command(StudioCommand::QueuePush {
            tag: tag.clone(),
            title: final_title.clone(),
        });
        push_director_toast(
            if tag.is_empty() {
                format!("已加入排队: {final_title}")
            } else {
                format!("已加入排队: {tag} {final_title}")
            },
            ToastKind::Ok,
        );
        self.queue_input_tag.clear();
        self.queue_input_title.clear();
    }

    pub(super) fn enqueue_current_chart(&self) {
        if let Some((cid_opt, cname, _lvl, _diff)) = crate::track_window::current_chart_brief() {
            let tag = cid_opt.map(|id| format!("#{id}")).unwrap_or_default();
            send_or_execute_studio_command(StudioCommand::QueuePush {
                tag,
                title: cname.clone(),
            });
            push_director_toast(format!("已加入排队: {cname}"), ToastKind::Ok);
            return;
        }
        if let Some(st) = get_peer_status().filter(|s| !s.trim().is_empty()) {
            let clean = st.trim_start_matches(crate::stl!("selected")).trim();
            let title = if clean.is_empty() { st } else { clean.to_string() };
            let tag = get_peer_status_tag().unwrap_or_default();
            send_or_execute_studio_command(StudioCommand::QueuePush {
                tag,
                title: title.clone(),
            });
            push_director_toast(format!("已加入排队: {title}"), ToastKind::Ok);
            return;
        }
        push_director_toast("当前没有正在演奏或选定的曲目", ToastKind::Warn);
    }

    pub(super) fn sync_backdrop(&mut self) {
        let cur_ver = shared_artwork_version();
        if self.bg_ver == cur_ver && self.bg_tex.is_some() {
            return;
        }
        let (ver, bgra, _) = build_window_backdrop(320, 200, 0);
        let mut rgba = vec![0u8; bgra.len()];
        for (dst, src) in rgba.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }
        if let Some(old) = self.bg_tex.take() {
            crate::ext::queue_texture_deletion(old);
        }
        let tex = Texture2D::from_rgba8(320, 200, &rgba);
        tex.set_filter(FilterMode::Linear);
        self.bg_tex = Some(tex);
        self.bg_ver = ver;
    }

    pub(super) fn cycle_audio_device(&mut self, delta: isize) {
        let total = self.audio_devices.len() + 1;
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
        set_host_audio_prefs(|p| p.output_device = next_name);
    }

    /// Renders ONLY the custom DWM titlebar overlay on top of full-window scenes (e.g. OfflineRenderSetupScene).
    pub fn render_titlebar_overlay(&mut self, painter: &mut TextPainter, fps: u32) {
        let (pw, ph) = unsafe { get_internal_gl() }.quad_context.screen_size();
        let win_w = pw.max(1.0);
        let win_h = ph.max(1.0);
        #[cfg(target_env = "ohos")]
        let dpi = miniquad::native::ohos::display_density().clamp(1.0, 4.0);
        #[cfg(not(target_env = "ohos"))]
        let dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);

        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (TITLEBAR_H * dpi).round() as i32,
            if cfg!(target_os = "macos") {
                0
            } else {
                ((CAPTION_TOTAL_W + 46.0) * dpi).round() as i32
            },
        );

        let lw = win_w / dpi;
        let (mx, my, clicked) = self.poll_pointer(dpi);

        let mut ui = Ui::new(painter, Some((0, 0, win_w.round() as i32, win_h.round() as i32)));
        set_camera(&ui.camera());
        let ctx = LayoutCtx {
            win_w,
            top: win_h / win_w,
            dpi,
            lw,
            mx,
            my,
            clicked,
        };
        self.draw_titlebar(&mut ui, &ctx, fps);
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
    }

    pub(super) fn handle_dropped_files(&mut self) {
        let dropped = miniquad::take_dropped_files();
        if dropped.is_empty() {
            return;
        }
        for path in dropped {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "pez" || ext == "zip" {
                match std::fs::read(&path) {
                    Ok(zip_bytes) => {
                        if host_tournament_mode() {
                            send_or_execute_studio_command(StudioCommand::UploadTournamentChartZip {
                                zip_bytes,
                            });
                        } else {
                            send_or_execute_studio_command(StudioCommand::SendChartZipToTablet {
                                zip_bytes,
                            });
                        }
                    }
                    Err(e) => {
                        push_director_toast(format!("读取谱面失败: {e}"), ToastKind::Warn);
                    }
                }
            }
        }
    }

}
