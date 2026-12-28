//! PhiLive Dashboard (PLD):
//! - Freely resizable single-window broadcast director console replacing the 3 oversized fixed windows
//! - Self-drawn custom dark-glass titlebar compatible with Windows 11 DWM rounded corners, drop shadow,
//!   Aero Snap, and global minimize/maximize/restore animations
//! - Live aspect-locked 3072x2160 Spout2 broadcast monitor + interactive multi-mode control dock

use crate::{
    companion_ui::{build_window_backdrop, shared_artwork_version},
    core::{BOLD_FONT, CODE_FONT, PGR_FONT},
    ext::ScaleType,
    mirror::{
        copy_text_to_clipboard, get_active_hub_slot, get_connected_peer, get_host_audio_prefs,
        get_host_tournament_chart_name, get_local_lan_ip, get_peer_status, get_peer_status_tag,
        get_valid_lan_ips, host_audio_offload, host_shader_enabled, host_tournament_is_paused,
        host_tournament_judge_mode, host_tournament_mode, is_in_game_scene,
        is_remote_studio_subscriber, list_hub_clients, list_output_audio_devices,
        pld_monitor_audio_enabled, push_director_toast, read_text_from_clipboard,
        request_start_offline_render, resolve_tournament_view_slots, set_host_audio_prefs,
        studio_node_role, toggle_pld_monitor_audio, StudioNodeRole, ToastKind,
    },
    scene::DIALOG,
    spout_out::{
        get_spout_fps, get_status_label, is_spout_ready, COMP_H, COMP_W, PLG_H, PLG_W, PLM_W, PLT_H,
    },
    studio_bus::{
        connected_pls_endpoint, get_studio_target_server, remote_studio_counts,
        send_or_execute_studio_command, set_studio_target_server, StudioCommand,
    },
    studio_ui::{StudioTheme, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H},
    tournament::{
        get_dual_slots, get_match_summary, list_pool, team_label, PoolItemStatus, TournamentFormat,
        TournamentViewMode,
    },
    ui::{TextPainter, Ui},
};
use macroquad::prelude::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

const TITLEBAR_H: f32 = STUDIO_TITLEBAR_H;
const CAPTION_BTN_W: f32 = STUDIO_CAPTION_W;
const CAPTION_TOTAL_W: f32 = CAPTION_BTN_W * 3.0; // 138px

#[derive(Clone, Copy, PartialEq, Eq)]
enum NormalDockTab {
    Control,
    Queue,
    BiliOpen,
    OfflineRender,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TournamentDockTab {
    Roster,
    MatchView,
    PoolBp,
}

#[derive(Clone)]
enum PldEditTarget {
    PlayerName { client_id: String, seat: char },
    TeamName { team: u8 },
    PoolTag { chart_key: String },
    PlsAddress,
    BiliAppId,
    BiliCode,
    BiliAccessKeyId,
    BiliAccessKeySecret,
    BiliRelayUrl,
}

struct PldEditModal {
    title: String,
    value: String,
    max_chars: usize,
    target: PldEditTarget,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueInputFocus {
    None,
    Tag,
    Title,
}

pub struct PhiLiveDashboard {
    icon_tex: Option<Texture2D>,
    icon_medium_tex: Option<Texture2D>,
    icon_micro_tex: Option<Texture2D>,
    bg_tex: Option<Texture2D>,
    bg_ver: u64,
    show_guides: bool,
    lan_ip: String,
    valid_ips: Vec<(String, String)>,
    last_ip_refresh: Instant,
    audio_devices: Vec<String>,
    picking_chart: Arc<AtomicBool>,
    importing_pool: Arc<AtomicBool>,
    normal_tab: NormalDockTab,
    tournament_tab: TournamentDockTab,
    roster_scroll: usize,
    pool_scroll: usize,
    edit_modal: Option<PldEditModal>,
    queue_input_tag: String,
    queue_input_title: String,
    queue_focus: QueueInputFocus,
    queue_scroll: usize,
    saved_music_vol: f32,
    saved_sfx_vol: f32,
    toasts: Vec<(String, ToastKind, Instant)>,
    last_touch_pos: Option<(f32, f32)>,
    active_touch_id: Option<u64>,
    touch_wheel_y: f32,
    #[cfg(target_env = "ohos")]
    ohos_modal_dispatched: bool,
    // Dedicated Offline Render Tab state
    rephi_list: Vec<std::path::PathBuf>,
    rephi_scroll: usize,
    rephi_selected: Option<crate::rephi::RephiInspectInfo>,
    rephi_chart_override: Option<std::path::PathBuf>,
    rephi_output_override: Option<std::path::PathBuf>,
    rephi_res_idx: usize, // 0=1080p, 1=2K, 2=4K
    rephi_fps: u32,       // 60 or 120
    rephi_codec: crate::rephi::VideoCodec,
    rephi_show_touches: bool,
    rephi_skip_pause: bool,
    rephi_no_shader: bool,
    rephi_disable_ap_fc: bool,
    rephi_show_hud: bool,
    rephi_list_loaded: bool,
    show_bili_advanced: bool,
    show_bili_connect_confirm: bool,
}

impl Default for PhiLiveDashboard {
    fn default() -> Self {
        Self::new()
    }
}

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
            lan_ip: get_local_lan_ip(),
            valid_ips: get_valid_lan_ips(),
            last_ip_refresh: Instant::now(),
            audio_devices,
            picking_chart: Arc::new(AtomicBool::new(false)),
            importing_pool: Arc::new(AtomicBool::new(false)),
            normal_tab: NormalDockTab::Control,
            tournament_tab: TournamentDockTab::Roster,
            roster_scroll: 0,
            pool_scroll: 0,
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
            rephi_list: Vec::new(),
            rephi_scroll: 0,
            rephi_selected: None,
            rephi_chart_override: None,
            rephi_output_override: None,
            rephi_res_idx: 0,
            rephi_fps: 60,
            rephi_codec: crate::rephi::VideoCodec::H265,
            rephi_show_touches: true,
            rephi_skip_pause: true,
            rephi_no_shader: false,
            rephi_disable_ap_fc: false,
            rephi_show_hud: true,
            rephi_list_loaded: false,
            show_bili_advanced: false,
            show_bili_connect_confirm: false,
        }
    }

    fn poll_pointer(&mut self, dpi: f32) -> (f32, f32, bool) {
        let (mx_p, my_p) = mouse_position();
        let mut mx = mx_p / dpi;
        let mut my = my_p / dpi;
        let mut clicked = is_mouse_button_pressed(MouseButton::Left);
        self.touch_wheel_y = 0.0;

        for t in touches() {
            let tx = t.position.x / dpi;
            let ty = t.position.y / dpi;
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
    fn effective_wheel_y(&self) -> f32 {
        let (_, wy) = mouse_wheel();
        if wy.abs() > 0.05 {
            wy
        } else {
            self.touch_wheel_y
        }
    }

    fn poll_edit_modal_input(&mut self) {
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
        while let Some(ch) = get_char_pressed() {
            if ch.is_control() {
                continue;
            }
            if modal.value.chars().count() < modal.max_chars {
                modal.value.push(ch);
            }
        }
    }

    fn commit_edit_modal(&mut self) {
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
                        "已恢复自动连接 PLS".to_string()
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
                    push_director_toast("App ID 必须为数字", ToastKind::Warn);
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
                    if val.is_empty() { "已清空主播身份码" } else { "已保存主播身份码" },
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
                    if val.is_empty() { "已清空 AccessKey ID" } else { "已更新 AccessKey ID" },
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
                    if val.is_empty() { "已清空 AccessKey Secret" } else { "已更新 AccessKey Secret" },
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
                        "已清空 Relay 地址（切换为直连模式）"
                    } else {
                        "已更新中转服务地址"
                    },
                    ToastKind::Ok,
                );
            }
        }
    }

    fn poll_queue_text_input(&mut self) {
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
        while let Some(ch) = get_char_pressed() {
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

    fn submit_queue_input(&mut self) {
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
            "未命名曲目".to_string()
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

    fn enqueue_current_chart(&self) {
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
            let clean = st.trim_start_matches("当前选择").trim();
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

    fn sync_backdrop(&mut self) {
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

    fn cycle_audio_device(&mut self, delta: isize) {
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
        let win_w = screen_width().max(1.0);
        let win_h = screen_height().max(1.0);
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
                (CAPTION_TOTAL_W * dpi).round() as i32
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

    fn handle_dropped_files(&mut self) {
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
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("文件")
                .to_string();
            if ext == "rephi" {
                match crate::rephi::inspect_rephi_manifest(&path) {
                    Ok(info) => {
                        self.normal_tab = NormalDockTab::OfflineRender;
                        self.rephi_selected = Some(info);
                        self.rephi_chart_override = None;
                        self.rephi_output_override = None;
                        self.rephi_list = crate::rephi::list_recent_rephis();
                        self.rephi_list_loaded = true;
                        push_director_toast(format!("已拖入回放: {fname}"), ToastKind::Ok);
                    }
                    Err(e) => {
                        push_director_toast(format!("读取回放失败: {e}"), ToastKind::Warn);
                    }
                }
            } else if ext == "pez" || ext == "zip" {
                let needs_rephi_chart = !host_tournament_mode()
                    && self.normal_tab == NormalDockTab::OfflineRender
                    && self
                        .rephi_selected
                        .as_ref()
                        .map(|s| !s.cache_hit && !s.has_embedded_chart)
                        .unwrap_or(false);
                if needs_rephi_chart {
                    self.rephi_chart_override = Some(path);
                    push_director_toast(format!("已关联离线渲染谱面: {fname}"), ToastKind::Ok);
                } else {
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

    pub fn render(&mut self, painter: &mut TextPainter, comp_tex: Texture2D, fps: u32) {
        self.handle_dropped_files();
        self.sync_backdrop();
        #[cfg(target_env = "ohos")]
        if let Some((id, path)) = crate::scene::take_file() {
            if id == "_pld_chart" {
                if let Ok(zip_bytes) = std::fs::read(&path) {
                    send_or_execute_studio_command(StudioCommand::UploadTournamentChartZip { zip_bytes });
                }
                self.picking_chart.store(false, Ordering::SeqCst);
            } else if id == "_pld_pool" {
                if let Ok(zip_bytes) = std::fs::read(&path) {
                    send_or_execute_studio_command(StudioCommand::UploadPoolZips {
                        zips: vec![zip_bytes],
                    });
                }
                self.importing_pool.store(false, Ordering::SeqCst);
            }
        }
        if self.last_ip_refresh.elapsed().as_secs() >= 5 {
            self.last_ip_refresh = Instant::now();
            self.lan_ip = get_local_lan_ip();
            if host_tournament_mode() {
                self.valid_ips = get_valid_lan_ips();
            }
        }

        let win_w = screen_width().max(1.0);
        let win_h = screen_height().max(1.0);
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
                (CAPTION_TOTAL_W * dpi).round() as i32
            },
        );

        let lw = win_w / dpi;
        let lh = win_h / dpi;
        let (mx, my, clicked) = self.poll_pointer(dpi);
        self.poll_edit_modal_input();
        if self.show_bili_connect_confirm && is_key_pressed(KeyCode::Escape) {
            self.show_bili_connect_confirm = false;
        }
        let dialog_open = DIALOG.with(|d| d.borrow().is_some())
            || self.edit_modal.is_some()
            || self.show_bili_connect_confirm;

        set_default_camera();
        clear_background(Color::from_rgba(8, 11, 18, 255));

        let mut ui = Ui::new(painter, Some((0, 0, win_w.round() as i32, win_h.round() as i32)));
        set_camera(&ui.camera());

        let ctx = LayoutCtx {
            win_w,
            top: win_h / win_w,
            dpi,
            lw,
            mx,
            my,
            clicked: clicked && !dialog_open,
        };

        // 1. Ambient Frosted Chart Artwork Backdrop
        let full_r = ctx.rect(0.0, 0.0, lw, lh);
        if let Some(bg) = self.bg_tex {
            ui.fill_rect(full_r, (bg, full_r, ScaleType::CropCenter, WHITE));
            ui.fill_rect(full_r, Color::from_rgba(8, 12, 20, 214));
        } else {
            ui.fill_rect(full_r, Color::from_rgba(10, 14, 22, 255));
        }

        // 2. Custom Titlebar (always responds to caption buttons even if a dialog is open)
        let tb_ctx = LayoutCtx {
            clicked,
            ..ctx
        };
        self.draw_titlebar(&mut ui, &tb_ctx, fps);

        // 3. Responsive Split Workspace: Left Broadcast Stage + Right Director Dock
        let dock_w = if lw < 1020.0 {
            (lw * 0.36).clamp(256.0, 360.0).min((lw - 200.0).max(240.0))
        } else {
            (lw * 0.28).clamp(336.0, 388.0)
        };
        let pad = if lw < 900.0 { 8.0 } else { 14.0 };
        let body_y = TITLEBAR_H + 10.0;
        let body_h = (lh - body_y - pad).max(160.0);
        let dock_x = (lw - dock_w - pad).max(200.0);
        let stage_x = pad;
        let stage_w = (dock_x - stage_x - 10.0).max(180.0);

        self.draw_broadcast_stage(&mut ui, &ctx, comp_tex, stage_x, body_y, stage_w, body_h);
        self.draw_director_dock(&mut ui, &ctx, dock_x, body_y, dock_w, body_h);

        // Subtle outer 1px window glass rim
        let p1 = 1.0;
        let rim = Color::from_rgba(255, 255, 255, 22);
        ui.fill_rect(ctx.rect(0.0, 0.0, lw, p1), rim);
        ui.fill_rect(ctx.rect(0.0, lh - p1, lw, p1), rim);
        ui.fill_rect(ctx.rect(0.0, 0.0, p1, lh), rim);
        ui.fill_rect(ctx.rect(lw - p1, 0.0, p1, lh), rim);

        // 4. PLD-local Edit Modal (never rendered into Spout2 OBS canvas)
        if self.edit_modal.is_some() {
            let m_ctx = LayoutCtx {
                clicked,
                ..ctx
            };
            ui.fill_rect(m_ctx.rect(0.0, TITLEBAR_H, lw, (lh - TITLEBAR_H).max(1.0)), Color::from_rgba(4, 7, 14, 178));
            let mw = 360.0f32.min(lw - 32.0);
            let mh = 148.0f32;
            let mx0 = (lw - mw) * 0.5;
            let my0 = (lh - mh) * 0.5;
            m_ctx.draw_card(&mut ui, mx0, my0, mw, mh, Color::from_rgba(10, 16, 28, 246), Color::from_rgba(92, 212, 255, 168));
            ui.fill_rect(m_ctx.rect(mx0, my0, mw, 3.0), Color::from_rgba(78, 214, 255, 245));

            let (title_txt, cur_val) = {
                let m = self.edit_modal.as_ref().unwrap();
                (m.title.clone(), m.value.clone())
            };
            ui.text(&title_txt)
                .pos(m_ctx.ux(mx0 + 16.0), m_ctx.uy(my0 + 24.0))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(m_ctx.tsz(13.5))
                .color(WHITE)
                .draw_using(&BOLD_FONT);

            let ib_x = mx0 + 16.0;
            let ib_y = my0 + 46.0;
            let ib_w = mw - 32.0;
            let ib_h = 34.0;
            m_ctx.draw_card(&mut ui, ib_x, ib_y, ib_w, ib_h, Color::from_rgba(6, 10, 18, 235), Color::from_rgba(98, 214, 255, 195));
            let blink = ((get_time() * 2.2) as i64) % 2 == 0;
            let disp = if blink { format!("{cur_val}|") } else { cur_val };
            ui.text(disp)
                .pos(m_ctx.ux(ib_x + 10.0), m_ctx.uy(ib_y + ib_h * 0.5))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(m_ctx.us(ib_w - 20.0))
                .size(m_ctx.tsz(13.0))
                .color(WHITE)
                .draw();

            let by = my0 + mh - 42.0;
            let bw = (ib_w - 16.0) / 3.0;
            if m_ctx.draw_button(&mut ui, ib_x, by, bw, 28.0, "清空", false, false, 12.0) {
                if let Some(m) = self.edit_modal.as_mut() {
                    m.value.clear();
                }
            }
            if m_ctx.draw_button(&mut ui, ib_x + bw + 8.0, by, bw, 28.0, "取消", false, false, 12.0) {
                self.edit_modal = None;
            }
            if m_ctx.draw_button(&mut ui, ib_x + (bw + 8.0) * 2.0, by, bw, 28.0, "保存", false, true, 12.0) {
                self.commit_edit_modal();
            }
        } else if self.show_bili_connect_confirm {
            let m_ctx = LayoutCtx {
                clicked,
                ..ctx
            };
            ui.fill_rect(
                m_ctx.rect(0.0, TITLEBAR_H, lw, (lh - TITLEBAR_H).max(1.0)),
                Color::from_rgba(4, 7, 14, 188),
            );
            let mw = 468.0f32.min(lw - 28.0);
            let mh = 276.0f32.min((lh - TITLEBAR_H - 24.0).max(220.0));
            let mx0 = (lw - mw) * 0.5;
            let my0 = TITLEBAR_H + ((lh - TITLEBAR_H) - mh) * 0.5;
            m_ctx.draw_card(
                &mut ui,
                mx0,
                my0,
                mw,
                mh,
                Color::from_rgba(10, 16, 28, 250),
                Color::from_rgba(92, 212, 255, 175),
            );
            ui.fill_rect(m_ctx.rect(mx0, my0, mw, 3.0), Color::from_rgba(78, 214, 255, 245));

            let tx = mx0 + 18.0;
            let tw = mw - 36.0;
            let mut cy = my0 + 24.0;
            ui.text("连接 B 站互动玩法说明")
                .pos(m_ctx.ux(tx), m_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(m_ctx.tsz(14.0))
                .color(WHITE)
                .draw_using(&BOLD_FONT);
            cy += 24.0;

            ui.text("数据说明")
                .pos(m_ctx.ux(tx), m_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(m_ctx.tsz(11.8))
                .color(Color::from_rgba(110, 218, 255, 245))
                .draw_using(&BOLD_FONT);
            cy += 17.0;

            for line in [
                "使用默认中转服务时，身份码仅用于向哔哩哔哩开放平台代签开启会话，中转端不存储身份码；",
                "中转端仅在内存中保存公开房间号、昵称及会话 ID 用于维持心跳与在线计数。",
                "弹幕、礼物、SC 及点歌数据均由本机直连 B 站官方服务器，不经过中转端。",
            ] {
                ui.text(line)
                    .pos(m_ctx.ux(tx), m_ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(m_ctx.us(tw))
                    .size(m_ctx.tsz(11.0))
                    .color(Color::from_rgba(208, 222, 240, 238))
                    .draw();
                cy += 16.5;
            }

            cy += 10.0;
            ui.text("免责声明")
                .pos(m_ctx.ux(tx), m_ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(m_ctx.tsz(11.8))
                .color(Color::from_rgba(255, 206, 108, 245))
                .draw_using(&BOLD_FONT);
            cy += 17.0;

            for line in [
                "PhiLive 为第三方工具，与哔哩哔哩官方无隶属关系；默认中转服务按现状提供，不保证持续可用，",
                "因网络波动、平台规则或接口变更引起的中断与风险由使用者自行承担。",
                "如需完全自托管，可在「高级设置」中替换中转地址或改用自有凭据直连。",
            ] {
                ui.text(line)
                    .pos(m_ctx.ux(tx), m_ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(m_ctx.us(tw))
                    .size(m_ctx.tsz(11.0))
                    .color(Color::from_rgba(208, 222, 240, 238))
                    .draw();
                cy += 16.5;
            }

            let by = my0 + mh - 44.0;
            let bw = (tw - 10.0) * 0.5;
            if m_ctx.draw_button(&mut ui, tx, by, bw, 30.0, "取消", false, false, 12.2) {
                self.show_bili_connect_confirm = false;
            }
            if m_ctx.draw_button(&mut ui, tx + bw + 10.0, by, bw, 30.0, "同意并连接", false, true, 12.2) {
                self.show_bili_connect_confirm = false;
                send_or_execute_studio_command(StudioCommand::BiliConnect);
            }
        }

        // 5. Compact Bottom-Left Director Toasts & Modal Error Dialogs (NEVER leaked to OBS!)
        for (msg, kind) in crate::mirror::drain_director_toasts() {
            self.toasts.push((msg, kind, Instant::now()));
            if self.toasts.len() > 6 {
                self.toasts.remove(0);
            }
        }
        self.toasts
            .retain(|(_, _, created)| created.elapsed().as_secs_f32() < 3.0);
        if !self.toasts.is_empty() {
            let max_w = (lw * 0.44).clamp(220.0, 440.0);
            let toast_h = 28.0;
            let gap = 6.0;
            let base_x = 14.0;
            let mut cur_y = lh - 14.0 - toast_h;
            for (msg, kind, created) in self.toasts.iter().rev().take(4) {
                let age = created.elapsed().as_secs_f32();
                let alpha = if age < 0.14 {
                    age / 0.14
                } else if age > 2.55 {
                    ((3.0 - age) / 0.45).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let (ar, ag, ab) = match kind {
                    ToastKind::Ok => (74, 222, 128),
                    ToastKind::Warn => (251, 191, 36),
                    ToastKind::Info => (86, 204, 255),
                };
                let measured = ui.text(msg).size(ctx.tsz(12.0)).measure_using(&BOLD_FONT);
                let text_lw = (measured.w * ctx.win_w * 0.5) / ctx.dpi;
                let w = (text_lw + 26.0).clamp(120.0, max_w);
                let bg_a = (224.0 * alpha).round() as u8;
                let rim_a = (78.0 * alpha).round() as u8;
                let bar_a = (245.0 * alpha).round() as u8;
                let txt_a = (248.0 * alpha).round() as u8;
                ui.fill_rect(ctx.rect(base_x, cur_y, w, toast_h), Color::from_rgba(10, 15, 25, bg_a));
                ctx.stroke_box(&mut ui, base_x, cur_y, w, toast_h, 1.0, Color::from_rgba(ar, ag, ab, rim_a));
                ui.fill_rect(ctx.rect(base_x, cur_y, 3.0, toast_h), Color::from_rgba(ar, ag, ab, bar_a));
                let cy = cur_y + toast_h * 0.5;
                ui.text(msg)
                    .pos(ctx.ux(base_x + 11.0), ctx.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((w - 18.0).max(40.0)))
                    .size(ctx.tsz(12.0))
                    .color(Color::from_rgba(236, 244, 254, txt_a))
                    .draw_using(&BOLD_FONT);
                cur_y -= toast_h + gap;
            }
        }
        DIALOG.with(|it| {
            if let Some(dialog) = it.borrow_mut().as_mut() {
                dialog.render(&mut ui, get_time() as f32);
            }
        });

        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
    }

    fn draw_titlebar(&mut self, ui: &mut Ui, ctx: &LayoutCtx, fps: u32) {
        ui.fill_rect(
            ctx.rect(0.0, 0.0, ctx.lw, TITLEBAR_H),
            StudioTheme::BG_TITLEBAR,
        );
        ui.fill_rect(
            ctx.rect(0.0, TITLEBAR_H - 1.0, ctx.lw, 1.0),
            StudioTheme::BORDER_SUBTLE,
        );

        let cy = (TITLEBAR_H - 1.0) * 0.5;
        #[cfg(target_os = "macos")]
        let mut x = 76.0;
        #[cfg(not(target_os = "macos"))]
        let mut x = 12.0;

        let icon_phys = (18.0 * ctx.dpi).round();
        let chosen_icon = if icon_phys <= 28.0 {
            self.icon_micro_tex.or(self.icon_medium_tex).or(self.icon_tex)
        } else if icon_phys <= 68.0 {
            self.icon_medium_tex.or(self.icon_tex)
        } else {
            self.icon_tex
        };
        if let Some(icon) = chosen_icon {
            let ir = ctx.rect(x, cy - 9.0, 18.0, 18.0);
            ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
            x += 25.0;
        }

        let (app_title, role_badge) = match studio_node_role() {
            StudioNodeRole::Monolithic => ("PhiLive Hub", "PLH"),
            _ => ("PhiLive Dashboard", "PLD"),
        };

        let tr = ui
            .text(app_title)
            .pos(ctx.ux(x), ctx.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(ctx.tsz(13.8))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        x = ctx.inv_ux(tr.right()) + 9.0;

        // Unified Studio role badge in Google Sans Code
        let pld_w = 42.0;
        ctx.draw_card(
            ui,
            x,
            cy - 10.0,
            pld_w,
            20.0,
            Color::new(0.08, 0.28, 0.44, 0.45),
            Color::new(0.22, 0.74, 0.97, 0.42),
        );
        ui.text(role_badge)
            .pos(ctx.ux(x + pld_w * 0.5), ctx.uy(cy))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(10.8))
            .color(StudioTheme::ACCENT)
            .draw_using(&CODE_FONT);
        x += pld_w + 10.0;

        // Live Telemetry Pill (and clickable PLS link in decoupled PLD mode)
        #[cfg(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))))]
        let max_pill_right = ctx.lw - CAPTION_TOTAL_W - 14.0;
        #[cfg(not(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos")))))]
        let max_pill_right = ctx.lw - 14.0;
        if x + 180.0 < max_pill_right {
            let is_remote = is_remote_studio_subscriber();
            let pls_ep = connected_pls_endpoint();
            let (plr_cnt, _pld_cnt) = remote_studio_counts();
            let ready = if is_remote { pls_ep.is_some() } else { is_spout_ready() };
            let spout_fps = get_spout_fps();
            let status_txt = if is_remote {
                let pls_lbl = match pls_ep.as_deref() {
                    Some(ep) => format!("PLS {ep} · PLR×{plr_cnt}"),
                    None => "PLS 未连接".to_string(),
                };
                format!("{pls_lbl}  |  {}  |  {} FPS (UI {} FPS)", get_status_label(), spout_fps, fps)
            } else {
                format!("{}  |  {} FPS (UI {} FPS)", get_status_label(), spout_fps, fps)
            };
            let measured = ui
                .text(&status_txt)
                .size(ctx.tsz(11.4))
                .measure_using(&CODE_FONT);
            let txt_lw = (measured.w * ctx.win_w * 0.5) / ctx.dpi;
            let pill_w = (txt_lw + 28.0).min(max_pill_right - x);
            let hov_pill = is_remote && ctx.hovered(x, cy - 10.5, pill_w, 21.0);
            ctx.draw_card(
                ui,
                x,
                cy - 10.5,
                pill_w,
                21.0,
                if hov_pill {
                    Color::new(0.095, 0.165, 0.265, 0.85)
                } else {
                    StudioTheme::BG_CARD
                },
                if hov_pill {
                    StudioTheme::BORDER_STRONG
                } else {
                    StudioTheme::BORDER_SUBTLE
                },
            );
            let dot_col = if ready {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            };
            ui.fill_circle(ctx.ux(x + 10.5), ctx.uy(cy), ctx.us(3.0), dot_col);
            ui.text(status_txt)
                .pos(ctx.ux(x + 19.0), ctx.uy(cy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(ctx.us((pill_w - 25.0).max(20.0)))
                .size(ctx.tsz(11.4))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
            if hov_pill && ctx.clicked {
                self.edit_modal = Some(PldEditModal {
                    title: "PLS 地址".to_string(),
                    value: get_studio_target_server().unwrap_or_default(),
                    max_chars: 64,
                    target: PldEditTarget::PlsAddress,
                });
            }
        }

        #[cfg(any(target_os = "windows", all(target_os = "linux", not(target_env = "ohos"))))]
        {
            let h = TITLEBAR_H - 1.0;
            let bx_min = ctx.lw - CAPTION_TOTAL_W;
            let bx_max = bx_min + CAPTION_BTN_W;
            let bx_cls = bx_max + CAPTION_BTN_W;

            let hov_min = ctx.hovered(bx_min, 0.0, CAPTION_BTN_W, TITLEBAR_H);
            let hov_max = ctx.hovered(bx_max, 0.0, CAPTION_BTN_W, TITLEBAR_H);
            let hov_cls = ctx.hovered(bx_cls, 0.0, CAPTION_BTN_W, TITLEBAR_H);

            if hov_min {
                ui.fill_rect(
                    ctx.rect(bx_min, 0.0, CAPTION_BTN_W, h),
                    Color::new(1.0, 1.0, 1.0, 0.08),
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::minimize();
                }
            }
            if hov_max {
                ui.fill_rect(
                    ctx.rect(bx_max, 0.0, CAPTION_BTN_W, h),
                    Color::new(1.0, 1.0, 1.0, 0.08),
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::toggle_maximize();
                }
            }
            if hov_cls {
                ui.fill_rect(
                    ctx.rect(bx_cls, 0.0, CAPTION_BTN_W, h),
                    Color::from_rgba(232, 17, 35, 240),
                );
                if ctx.clicked {
                    miniquad::native::custom_chrome::close();
                }
            }

            let ico_col = Color::new(0.88, 0.92, 0.98, 0.92);
            ui.fill_rect(
                ctx.rect(bx_min + CAPTION_BTN_W * 0.5 - 5.0, cy - 0.6, 10.0, 1.25),
                ico_col,
            );

            let is_max = miniquad::native::custom_chrome::is_maximized();
            let mcx = bx_max + CAPTION_BTN_W * 0.5;
            if is_max {
                ctx.stroke_box(ui, mcx - 3.0, cy - 5.0, 8.0, 8.0, 1.15, Color::new(0.82, 0.88, 0.96, 0.78));
                ui.fill_rect(ctx.rect(mcx - 5.0, cy - 3.0, 8.0, 8.0), StudioTheme::BG_TITLEBAR);
                ctx.stroke_box(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, 1.2, ico_col);
            } else {
                ctx.stroke_box(ui, mcx - 5.0, cy - 5.0, 10.0, 10.0, 1.2, ico_col);
            }

            let ccx = bx_cls + CAPTION_BTN_W * 0.5;
            let cls_col = if hov_cls { WHITE } else { ico_col };
            ctx.draw_diag_cross(ui, ccx, cy, 4.6, 1.35, cls_col);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_broadcast_stage(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        comp_tex: Texture2D,
        sx: f32,
        sy: f32,
        sw: f32,
        sh: f32,
    ) {
        ctx.draw_card(
            ui,
            sx,
            sy,
            sw,
            sh,
            Color::from_rgba(6, 9, 16, 162),
            Color::from_rgba(255, 255, 255, 22),
        );

        // Stage Top Bar
        let bar_h = 36.0;
        ui.fill_rect(
            ctx.rect(sx, sy + bar_h, sw, 1.0),
            StudioTheme::BORDER_SUBTLE,
        );
        let hcy = sy + bar_h * 0.5;
        ui.fill_rect(
            ctx.rect(sx + 13.0, hcy - 7.0, 3.0, 14.0),
            StudioTheme::ACCENT,
        );
        let tr = ui
            .text("画面监看")
            .pos(ctx.ux(sx + 24.0), ctx.uy(hcy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(ctx.tsz(13.4))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        let sub_x = ctx.inv_ux(tr.right()) + 10.0;
        if sub_x + 150.0 < sx + sw - 180.0 {
            let (cw, ch) = (comp_tex.width().round() as u32, comp_tex.height().round() as u32);
            let ssaa_lbl = if cw >= 3000 { "2× SSAA" } else { "1× SSAA" };
            ui.text(format!("{cw} × {ch} · {ssaa_lbl}"))
                .pos(ctx.ux(sub_x), ctx.uy(hcy))
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.0))
                .color(StudioTheme::TEXT_SECONDARY)
                .draw_using(&CODE_FONT);
        }

        // Toolbar buttons on right of stage header: [分区参考线] & [复制源名]
        let btn_copy_w = 82.0;
        let btn_guide_w = 82.0;
        let btn_h = 24.0;
        let by = hcy - btn_h * 0.5;
        let copy_x = sx + sw - 12.0 - btn_copy_w;
        let guide_x = copy_x - 8.0 - btn_guide_w;

        if ctx.draw_button(ui, guide_x, by, btn_guide_w, btn_h, "分区参考", self.show_guides, false, 12.0) {
            self.show_guides = !self.show_guides;
        }
        if ctx.draw_button(ui, copy_x, by, btn_copy_w, btn_h, "复制源名", false, false, 12.0) {
            copy_text_to_clipboard("PhiLive");
            push_director_toast("已复制 Spout2 源名: PhiLive", ToastKind::Ok);
        }

        // Aspect-locked 3072:2160 (64:45) live broadcast monitor viewport
        let inner_pad = 14.0;
        let area_x = sx + inner_pad;
        let area_y = sy + bar_h + inner_pad;
        let area_w = (sw - inner_pad * 2.0).max(64.0);
        let area_h = (sh - bar_h - inner_pad * 2.0).max(45.0);

        let target_aspect = COMP_W as f32 / COMP_H as f32; // 1.4222222
        let (vw, vh) = if area_w / area_h > target_aspect {
            let h = area_h;
            (h * target_aspect, h)
        } else {
            let w = area_w;
            (w, w / target_aspect)
        };
        let vx = area_x + (area_w - vw) * 0.5;
        let vy = area_y + (area_h - vh) * 0.5;

        // Subtle dark outer shadow frame + live 3072x2160 texture
        ui.fill_rect(
            ctx.rect(vx - 2.0, vy - 2.0, vw + 4.0, vh + 4.0),
            Color::from_rgba(0, 0, 0, 140),
        );
        let vr = ctx.rect(vx, vy, vw, vh);
        ui.fill_rect(vr, (comp_tex, vr, ScaleType::Fit, WHITE));
        ctx.stroke_box(ui, vx, vy, vw, vh, 1.0, Color::from_rgba(255, 255, 255, 42));

        let seam_y = vy + vh * (PLT_H as f32 / COMP_H as f32);
        let seam_x = vx + vw * (PLM_W as f32 / COMP_W as f32);

        if self.show_guides {
            let g_col = Color::from_rgba(78, 214, 255, 185);
            ui.fill_rect(ctx.rect(vx, seam_y, vw, 1.0), g_col);
            ui.fill_rect(ctx.rect(seam_x, seam_y, 1.0, vy + vh - seam_y), g_col);

            let draw_tag = |ui: &mut Ui, tx: f32, ty: f32, txt: &str| {
                let m = ui.text(txt).size(ctx.tsz(11.0)).measure_using(&PGR_FONT);
                let tw = (m.w * ctx.win_w * 0.5) / ctx.dpi + 14.0;
                ui.fill_rect(ctx.rect(tx, ty, tw, 20.0), Color::from_rgba(6, 10, 18, 210));
                ctx.stroke_box(ui, tx, ty, tw, 20.0, 1.0, g_col);
                ui.text(txt)
                    .pos(ctx.ux(tx + 7.0), ctx.uy(ty + 10.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.0))
                    .color(Color::from_rgba(148, 228, 255, 250))
                    .draw_using(&PGR_FONT);
            };
            draw_tag(ui, vx + 8.0, vy + 8.0, "PLT · 3072×400");
            draw_tag(ui, vx + 8.0, seam_y + 8.0, "PLM · 768×1760");
            draw_tag(ui, seam_x + 8.0, seam_y + 8.0, "PLG · 2304×1760");
        }

        // Interactive click-through on PLM player rows (left) and PLG settlement standings (right) in Tournament Mode!
        if ctx.clicked
            && host_tournament_mode()
            && ctx.mx >= vx
            && ctx.mx <= vx + vw
            && ctx.my >= seam_y
            && ctx.my <= vy + vh
        {
            if ctx.mx <= seam_x {
                let rel_y = ((ctx.my - seam_y) / (vy + vh - seam_y).max(1.0)).clamp(0.0, 1.0);
                let plm_y = (rel_y * 1760.0).round() as i32;
                if let Some((slot, peer_ip)) = crate::meta_window::hit_test_tournament_y(plm_y) {
                    let letter = (b'A' + (slot % 26)) as char;
                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(slot));
                    push_director_toast(
                        format!("监看切屏: 当前主画面展示 {letter} ({peer_ip})"),
                        ToastKind::Info,
                    );
                }
            } else if is_in_game_scene() {
                let (vmode, vslots) = resolve_tournament_view_slots();
                if vslots.len() >= 2 && !matches!(vmode, TournamentViewMode::Single) {
                    let rx = ((ctx.mx - seam_x) / (vx + vw - seam_x).max(1.0)).clamp(0.0, 1.0);
                    let ry = ((ctx.my - seam_y) / (vy + vh - seam_y).max(1.0)).clamp(0.0, 1.0);
                    let picked_slot = match vmode {
                        TournamentViewMode::Dual => Some(if rx < 0.5 { vslots[0] } else { vslots[1] }),
                        TournamentViewMode::Quad => {
                            let qi = (if ry >= 0.5 { 2 } else { 0 }) + (if rx >= 0.5 { 1 } else { 0 });
                            vslots.get(qi).copied()
                        }
                        TournamentViewMode::Single => None,
                    };
                    if let Some(slot) = picked_slot {
                        let letter = (b'A' + (slot % 26)) as char;
                        send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(slot));
                        push_director_toast(format!("主焦点切换至席位 {letter}"), ToastKind::Info);
                    }
                }
            } else if crate::mirror::is_tournament_in_settlement() {
                let pl_x = ((ctx.mx - seam_x) / (vx + vw - seam_x).max(1.0)) * 2.0 - 1.0;
                let top = PLG_H as f32 / PLG_W as f32;
                let pl_y = (((ctx.my - seam_y) / (vy + vh - seam_y).max(1.0)) * 2.0 - 1.0) * top;
                if (0.298..=0.892).contains(&pl_x) {
                    if let Some(snap) =
                        crate::mirror::compute_tournament_settlement(get_active_hub_slot())
                    {
                        let vis_n = snap.standings.len().min(8);
                        if vis_n > 0 {
                            let list_top = -0.56f32 + 0.128f32;
                            let avail_h = (0.62f32 - 0.03f32 - list_top).max(0.2f32);
                            let row_gap = 0.016;
                            let row_h = ((avail_h - row_gap * (vis_n.saturating_sub(1) as f32))
                                / vis_n as f32)
                                .clamp(0.105, 0.148);
                            for (i, p) in snap.standings.iter().take(8).enumerate() {
                                let ry = list_top + i as f32 * (row_h + row_gap);
                                if pl_y >= ry && pl_y <= ry + row_h {
                                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(p.slot));
                                    push_director_toast(
                                        format!(
                                            "结算切屏: 当前展示席位 {} ({})",
                                            p.seat, p.peer_ip
                                        ),
                                        ToastKind::Info,
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn draw_director_dock(
        &mut self,
        ui: &mut Ui,
        ctx: &LayoutCtx,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) {
        ctx.draw_card(
            ui,
            dx,
            dy,
            dw,
            dh,
            Color::from_rgba(7, 10, 18, 174),
            Color::from_rgba(255, 255, 255, 24),
        );

        let ix = dx + 14.0;
        let iw = dw - 28.0;
        let mut y = dy + 14.0;

        // ===== SECTION 1: Output & Local Monitor =====
        ctx.draw_section_label(ui, ix, y + 8.0, "画面输出", "");
        y += 24.0;

        let half_w = (iw - 8.0) * 0.5;
        let out_src_lbl = if cfg!(target_os = "macos") {
            "Syphon: PhiLive"
        } else if cfg!(target_os = "windows") {
            "Spout2: PhiLive"
        } else {
            "PLR: PhiLive"
        };
        if studio_node_role() == StudioNodeRole::Dashboard {
            if ctx.draw_button(ui, ix, y, half_w, 28.0, out_src_lbl, false, false, 11.5) {
                copy_text_to_clipboard("PhiLive");
                push_director_toast("已复制源名: PhiLive", ToastKind::Ok);
            }
            let mon_on = pld_monitor_audio_enabled();
            let mon_lbl = if mon_on { "本地监听: 开" } else { "本地监听: 静音" };
            if ctx.draw_button(ui, ix + half_w + 8.0, y, half_w, 28.0, mon_lbl, mon_on, false, 11.5) {
                let next = toggle_pld_monitor_audio();
                push_director_toast(
                    if next { "已开启 PLD 本地监听" } else { "已静音 PLD 本地监听" },
                    ToastKind::Info,
                );
            }
        } else if ctx.draw_button(ui, ix, y, iw, 28.0, out_src_lbl, false, false, 11.5) {
            copy_text_to_clipboard("PhiLive");
            push_director_toast("已复制源名: PhiLive", ToastKind::Ok);
        }
        y += 35.0;

        ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
        y += 10.0;

        // ===== SECTION 2: Operation Mode (Normal vs Tournament) =====
        ctx.draw_section_label(ui, ix, y + 8.0, "模式", "");
        y += 24.0;

        let is_tm = host_tournament_mode();
        if ctx.draw_button(ui, ix, y, half_w, 29.0, "普通模式", !is_tm, false, 12.5) && is_tm {
            send_or_execute_studio_command(StudioCommand::SetTournamentMode(false));
        }
        if ctx.draw_button(ui, ix + half_w + 8.0, y, half_w, 29.0, "赛事模式", is_tm, false, 12.5)
            && !is_tm
        {
            self.valid_ips = get_valid_lan_ips();
            send_or_execute_studio_command(StudioCommand::SetTournamentMode(true));
        }
        y += 37.0;

        ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
        y += 10.0;

        if is_tm {
            // ==================== TOURNAMENT MODE DIRECTOR DOCK ====================
            self.queue_focus = QueueInputFocus::None;

            let clients = list_hub_clients();
            let active_slot = get_active_hub_slot();
            let ready_cnt = clients.iter().filter(|c| c.chart_ready).count();
            let match_sum = get_match_summary();
            let pool_items = list_pool();

            // Sub-tabs: [设备与名册] [赛制与多屏] [图池与BP]
            let tab_w = (iw - 12.0) / 3.0;
            let pool_lbl = if pool_items.is_empty() {
                "图池与BP".to_string()
            } else {
                format!("图池 ({})", pool_items.len())
            };
            let tabs = [
                (TournamentDockTab::Roster, "设备与名册"),
                (TournamentDockTab::MatchView, "赛制与多屏"),
                (TournamentDockTab::PoolBp, pool_lbl.as_str()),
            ];
            for (ti, (tval, tlbl)) in tabs.iter().enumerate() {
                let tx = ix + ti as f32 * (tab_w + 6.0);
                if ctx.draw_button(ui, tx, y, tab_w, 27.0, tlbl, self.tournament_tab == *tval, false, 11.5) {
                    self.tournament_tab = *tval;
                }
            }
            y += 35.0;

            let in_match = is_in_game_scene() || crate::mirror::tournament_host_clock_sec().is_some();
            let in_settlement = !in_match && crate::mirror::is_tournament_in_settlement();
            let bottom_reserved = if in_match || in_settlement { 120.0 } else { 86.0 };
            let content_bot = (dy + dh - bottom_reserved).max(y + 40.0);

            match self.tournament_tab {
                TournamentDockTab::Roster => {
                    ctx.draw_section_label(ui, ix, y + 7.0, "本机 IP", "");
                    y += 22.0;

                    let ips_to_show: Vec<(String, String)> = if self.valid_ips.is_empty() {
                        vec![("LAN".to_string(), self.lan_ip.clone())]
                    } else {
                        self.valid_ips.iter().take(3).cloned().collect()
                    };
                    for (nic_name, ip) in &ips_to_show {
                        let row_h = 24.0;
                        let hov = ctx.hovered(ix, y, iw, row_h);
                        ctx.draw_card(
                            ui,
                            ix,
                            y,
                            iw,
                            row_h,
                            if hov {
                                Color::from_rgba(52, 138, 198, 65)
                            } else {
                                Color::from_rgba(12, 17, 28, 165)
                            },
                            Color::from_rgba(255, 255, 255, if hov { 48 } else { 18 }),
                        );
                        ui.text(nic_name)
                            .pos(ctx.ux(ix + 10.0), ctx.uy(y + row_h * 0.5))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(ctx.us(iw * 0.52))
                            .size(ctx.tsz(11.5))
                            .color(Color::from_rgba(168, 184, 206, 235))
                            .draw();
                        ui.text(ip)
                            .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + row_h * 0.5))
                            .anchor(1.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(12.0))
                            .color(Color::from_rgba(132, 220, 255, 248))
                            .draw_using(&PGR_FONT);
                        if hov && ctx.clicked {
                            copy_text_to_clipboard(ip);
                            push_director_toast(format!("已复制赛事主机 IP: {ip}"), ToastKind::Ok);
                        }
                        y += row_h + 4.0;
                    }

                    y += 3.0;
                    ctx.draw_section_label(ui, ix, y + 7.0, "判定", "");
                    y += 21.0;
                    let cur_jm = host_tournament_judge_mode();
                    let tri_w = (iw - 12.0) / 3.0;
                    let modes = [
                        (crate::config::JudgeMode::Default, 0u8, "默认"),
                        (crate::config::JudgeMode::Enhanced, 1u8, "增强判定"),
                        (crate::config::JudgeMode::Challenge, 2u8, "课题模式"),
                    ];
                    for (mi, (m, raw_m, lbl)) in modes.iter().enumerate() {
                        let bx = ix + mi as f32 * (tri_w + 6.0);
                        if ctx.draw_button(ui, bx, y, tri_w, 25.0, lbl, cur_jm == *m, false, 11.5) && cur_jm != *m {
                            send_or_execute_studio_command(StudioCommand::SetTournamentJudgeMode(*raw_m));
                        }
                    }
                    y += 31.0;

                    let delay_ms = crate::mirror::tournament_uniform_delay_ms();
                    let delay_tag = if crate::mirror::is_tournament_delay_locked() {
                        format!("{delay_ms}ms 锁定")
                    } else {
                        format!("{delay_ms}ms")
                    };
                    let dev_hdr = format!(
                        "参赛设备 ({} 台 · 就绪 {}/{} · {})",
                        clients.len(),
                        ready_cnt,
                        clients.len(),
                        delay_tag
                    );
                    ctx.draw_section_label(ui, ix, y + 7.0, &dev_hdr, "");
                    if ctx.draw_button(ui, ix + iw - 66.0, y - 3.0, 66.0, 21.0, "重置总分", false, false, 10.5)
                    {
                        send_or_execute_studio_command(StudioCommand::ResetTournamentTotalScores);
                    }
                    y += 23.0;

                    let list_avail_h = (content_bot - y).max(38.0);
                    let row_h = 34.0;
                    let max_vis = ((list_avail_h / (row_h + 4.0)).floor() as usize).clamp(1, 10);

                    if ctx.hovered(ix, y, iw, list_avail_h) {
                        let wy = self.effective_wheel_y();
                        if wy > 0.1 {
                            self.roster_scroll = self.roster_scroll.saturating_sub(1);
                        } else if wy < -0.1 && self.roster_scroll + max_vis < clients.len() {
                            self.roster_scroll += 1;
                        }
                    }
                    let max_sc = clients.len().saturating_sub(max_vis);
                    if self.roster_scroll > max_sc {
                        self.roster_scroll = max_sc;
                    }

                    if clients.is_empty() {
                        ctx.draw_card(
                            ui,
                            ix,
                            y,
                            iw,
                            40.0,
                            Color::from_rgba(12, 16, 26, 150),
                            Color::from_rgba(255, 255, 255, 16),
                        );
                        ui.text("等待设备连接")
                            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 20.0))
                            .anchor(0.5, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(11.5))
                            .color(Color::from_rgba(148, 163, 184, 210))
                            .draw();
                    } else {
                        for client in clients.iter().skip(self.roster_scroll).take(max_vis) {
                            let is_act = client.slot == active_slot;
                            let letter = (b'A' + (client.slot % 26)) as char;
                            let hov_row = ctx.hovered(ix, y, iw, row_h);
                            ctx.draw_card(
                                ui,
                                ix,
                                y,
                                iw,
                                row_h,
                                if is_act {
                                    Color::from_rgba(32, 118, 178, 108)
                                } else if hov_row {
                                    Color::from_rgba(255, 255, 255, 22)
                                } else {
                                    Color::from_rgba(12, 17, 28, 155)
                                },
                                if is_act {
                                    Color::from_rgba(104, 216, 255, 125)
                                } else {
                                    Color::from_rgba(255, 255, 255, 18)
                                },
                            );

                            let rcy = y + row_h * 0.5;
                            // [Seat A] click to cycle seat binding
                            let seat_btn_x = ix + 5.0;
                            let seat_btn_w = 24.0;
                            let seat_clicked = ctx.draw_button(
                                ui,
                                seat_btn_x,
                                rcy - 11.0,
                                seat_btn_w,
                                22.0,
                                &letter.to_string(),
                                is_act,
                                false,
                                12.0,
                            );
                            if seat_clicked {
                                send_or_execute_studio_command(StudioCommand::CycleHubClientSlot {
                                    client_id: client.client_id.clone(),
                                });
                            }

                            // [Team] click to cycle 个人 / 红 / 蓝
                            let team_btn_x = seat_btn_x + seat_btn_w + 4.0;
                            let team_btn_w = 34.0;
                            let (t_lbl, t_bg, t_rim) = match client.team {
                                1 => ("红", Color::from_rgba(168, 42, 62, 185), Color::from_rgba(255, 108, 128, 180)),
                                2 => ("蓝", Color::from_rgba(28, 112, 186, 185), Color::from_rgba(98, 198, 255, 180)),
                                _ => ("个人", Color::from_rgba(22, 30, 46, 165), Color::from_rgba(255, 255, 255, 28)),
                            };
                            let hov_tm = ctx.hovered(team_btn_x, rcy - 11.0, team_btn_w, 22.0);
                            ctx.draw_card(ui, team_btn_x, rcy - 11.0, team_btn_w, 22.0, t_bg, t_rim);
                            ui.text(t_lbl)
                                .pos(ctx.ux(team_btn_x + team_btn_w * 0.5), ctx.uy(rcy))
                                .anchor(0.5, 0.5)
                                .no_baseline()
                                .size(ctx.tsz(10.5))
                                .color(WHITE)
                                .draw();
                            if hov_tm && ctx.clicked {
                                send_or_execute_studio_command(StudioCommand::CycleHubClientTeam {
                                    client_id: client.client_id.clone(),
                                });
                            }

                            // Ready dot + Player Name (or IP) + [改名]
                            let dot_c = if !client.online {
                                Color::from_rgba(255, 108, 120, 245)
                            } else if client.chart_ready {
                                Color::from_rgba(88, 238, 156, 245)
                            } else {
                                Color::from_rgba(255, 208, 96, 230)
                            };
                            let info_x = team_btn_x + team_btn_w + 9.0;
                            ui.fill_circle(ctx.ux(info_x), ctx.uy(rcy), ctx.us(3.0), dot_c);

                            let edit_btn_w = 34.0;
                            let edit_btn_x = ix + iw - 118.0;
                            let name_disp = if client.player_name.trim().is_empty() {
                                client.peer_ip.clone()
                            } else {
                                client.player_name.clone()
                            };
                            ui.text(&name_disp)
                                .pos(ctx.ux(info_x + 8.0), ctx.uy(rcy))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((edit_btn_x - info_x - 12.0).max(28.0)))
                                .size(ctx.tsz(11.5))
                                .color(if client.player_name.trim().is_empty() {
                                    Color::from_rgba(182, 198, 220, 225)
                                } else {
                                    WHITE
                                })
                                .draw();

                            let edit_clicked = ctx.draw_button(
                                ui,
                                edit_btn_x,
                                rcy - 10.5,
                                edit_btn_w,
                                21.0,
                                "改名",
                                false,
                                false,
                                10.0,
                            );
                            if edit_clicked {
                                self.edit_modal = Some(PldEditModal {
                                    title: format!("绑定席位 {letter} 选手名称 ({})", client.peer_ip),
                                    value: client.player_name.clone(),
                                    max_chars: 24,
                                    target: PldEditTarget::PlayerName {
                                        client_id: client.client_id.clone(),
                                        seat: letter,
                                    },
                                });
                            }

                            let (rtt_txt, rtt_col) = if !client.online {
                                ("断连".to_string(), Color::from_rgba(255, 112, 124, 248))
                            } else {
                                match client.rtt_ms {
                                    Some(ms) if ms <= 15 => (format!("{ms}ms"), Color::from_rgba(92, 238, 168, 245)),
                                    Some(ms) if ms <= 40 => (format!("{ms}ms"), Color::from_rgba(255, 214, 108, 245)),
                                    Some(ms) => (format!("{ms}ms"), Color::from_rgba(255, 134, 146, 248)),
                                    None => ("--".to_string(), Color::from_rgba(136, 152, 178, 185)),
                                }
                            };
                            ui.text(rtt_txt)
                                .pos(ctx.ux(ix + iw - 54.0), ctx.uy(rcy))
                                .anchor(1.0, 0.5)
                                .no_baseline()
                                .size(ctx.tsz(10.5))
                                .color(rtt_col)
                                .draw_using(&PGR_FONT);

                            ui.text(format!("{:07}", client.live_score))
                                .pos(ctx.ux(ix + iw - 6.0), ctx.uy(rcy))
                                .anchor(1.0, 0.5)
                                .no_baseline()
                                .size(ctx.tsz(11.0))
                                .color(WHITE)
                                .draw_using(&PGR_FONT);

                            if hov_row && ctx.clicked && !seat_clicked && !hov_tm && !edit_clicked {
                                send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(client.slot));
                                push_director_toast(
                                    format!("已切屏至席位 {letter} ({})", client.display_label()),
                                    ToastKind::Info,
                                );
                            }
                            y += row_h + 4.0;
                        }
                    }
                }
                TournamentDockTab::MatchView => {
                    // 1. Match Format: 积分赛 / BO1 / BO3 / BO5 / BO7
                    ctx.draw_section_label(ui, ix, y + 7.0, "赛制", "");
                    y += 22.0;
                    let fmts = [
                        (TournamentFormat::Points, "积分"),
                        (TournamentFormat::Bo1, "BO1"),
                        (TournamentFormat::Bo3, "BO3"),
                        (TournamentFormat::Bo5, "BO5"),
                        (TournamentFormat::Bo7, "BO7"),
                    ];
                    let fw = (iw - 16.0) / 5.0;
                    for (fi, (fval, flbl)) in fmts.iter().enumerate() {
                        let fx = ix + fi as f32 * (fw + 4.0);
                        if ctx.draw_button(ui, fx, y, fw, 26.0, flbl, match_sum.format == *fval, false, 11.5)
                            && match_sum.format != *fval
                        {
                            send_or_execute_studio_command(StudioCommand::SetTournamentFormat(*fval));
                        }
                    }
                    y += 34.0;

                    // 2. BO Series Scoreboard & Team Name Editor
                    ctx.draw_section_label(ui, ix, y + 7.0, "大比分", "");
                    if ctx.draw_button(ui, ix + iw - 68.0, y - 3.0, 68.0, 21.0, "重置比分", false, false, 10.5)
                    {
                        send_or_execute_studio_command(StudioCommand::ResetSeriesScores);
                    }
                    y += 23.0;

                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        68.0,
                        Color::from_rgba(12, 17, 28, 175),
                        Color::from_rgba(255, 255, 255, 22),
                    );
                    let team_btn_w = (iw - 24.0) * 0.5;
                    if ctx.draw_button(
                        ui,
                        ix + 8.0,
                        y + 6.0,
                        team_btn_w,
                        24.0,
                        &format!("红: {}", match_sum.red_name),
                        false,
                        false,
                        11.5,
                    ) {
                        self.edit_modal = Some(PldEditModal {
                            title: "修改红方名称".to_string(),
                            value: match_sum.red_name.clone(),
                            max_chars: 20,
                            target: PldEditTarget::TeamName { team: 1 },
                        });
                    }
                    if ctx.draw_button(
                        ui,
                        ix + 16.0 + team_btn_w,
                        y + 6.0,
                        team_btn_w,
                        24.0,
                        &format!("蓝: {}", match_sum.blue_name),
                        false,
                        false,
                        11.5,
                    ) {
                        self.edit_modal = Some(PldEditModal {
                            title: "修改蓝方名称".to_string(),
                            value: match_sum.blue_name.clone(),
                            max_chars: 20,
                            target: PldEditTarget::TeamName { team: 2 },
                        });
                    }

                    let sy = y + 37.0;
                    if ctx.draw_button(ui, ix + 8.0, sy, 28.0, 24.0, "-", false, false, 13.0) {
                        send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 1, delta: -1 });
                    }
                    if ctx.draw_button(ui, ix + 40.0, sy, 28.0, 24.0, "+", false, false, 13.0) {
                        send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 1, delta: 1 });
                    }
                    let score_mid = format!("{}   :   {}", match_sum.red_wins, match_sum.blue_wins);
                    ui.text(score_mid)
                        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(sy + 12.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(15.5))
                        .color(Color::from_rgba(250, 218, 118, 255))
                        .draw_using(&PGR_FONT);
                    if ctx.draw_button(ui, ix + iw - 68.0, sy, 28.0, 24.0, "-", false, false, 13.0) {
                        send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 2, delta: -1 });
                    }
                    if ctx.draw_button(ui, ix + iw - 36.0, sy, 28.0, 24.0, "+", false, false, 13.0) {
                        send_or_execute_studio_command(StudioCommand::AdjustSeriesWins { team: 2, delta: 1 });
                    }
                    y += 76.0;

                    // 3. Multi-View Broadcast Switcher
                    ctx.draw_section_label(ui, ix, y + 7.0, "播出画面", "");
                    y += 22.0;
                    let vmodes = [
                        (TournamentViewMode::Single, "单屏"),
                        (TournamentViewMode::Dual, "双屏"),
                        (TournamentViewMode::Quad, "四屏"),
                    ];
                    let vw_btn = (iw - 12.0) / 3.0;
                    for (vi, (vm, vlbl)) in vmodes.iter().enumerate() {
                        let vx_b = ix + vi as f32 * (vw_btn + 6.0);
                        if ctx.draw_button(ui, vx_b, y, vw_btn, 28.0, vlbl, match_sum.view_mode == *vm, false, 12.0)
                            && match_sum.view_mode != *vm
                        {
                            send_or_execute_studio_command(StudioCommand::SetViewMode(*vm));
                        }
                    }
                    y += 35.0;

                    match match_sum.view_mode {
                        TournamentViewMode::Single => {
                            let n_seats = clients.len().max(2).min(6);
                            let sw = (iw - (n_seats as f32 - 1.0) * 5.0) / n_seats as f32;
                            for si in 0..n_seats {
                                let sl = clients.get(si).map(|c| c.slot).unwrap_or(si as u8);
                                let ch = (b'A' + (sl % 26)) as char;
                                let bx = ix + si as f32 * (sw + 5.0);
                                if ctx.draw_button(ui, bx, y, sw, 26.0, &format!("机位 {ch}"), active_slot == sl, false, 11.5)
                                {
                                    send_or_execute_studio_command(StudioCommand::SetActiveHubSlot(sl));
                                }
                            }
                            y += 34.0;
                        }
                        TournamentViewMode::Dual => {
                            let (dl, dr) = get_dual_slots();
                            let cl = (b'A' + (dl % 26)) as char;
                            let cr = (b'A' + (dr % 26)) as char;
                            let bw3 = (iw - 12.0) / 3.0;
                            if ctx.draw_button(ui, ix, y, bw3, 27.0, &format!("左屏: {cl}"), false, false, 11.5) {
                                let mut nl = (dl + 1) % 6;
                                if nl == dr {
                                    nl = (nl + 1) % 6;
                                }
                                send_or_execute_studio_command(StudioCommand::SetDualSlots { left: nl, right: dr });
                            }
                            if ctx.draw_button(ui, ix + bw3 + 6.0, y, bw3, 27.0, "左右互换", false, false, 11.5) {
                                send_or_execute_studio_command(StudioCommand::SetDualSlots { left: dr, right: dl });
                            }
                            if ctx.draw_button(ui, ix + (bw3 + 6.0) * 2.0, y, bw3, 27.0, &format!("右屏: {cr}"), false, false, 11.5)
                            {
                                let mut nr = (dr + 1) % 6;
                                if nr == dl {
                                    nr = (nr + 1) % 6;
                                }
                                send_or_execute_studio_command(StudioCommand::SetDualSlots { left: dl, right: nr });
                            }
                            y += 35.0;
                        }
                        TournamentViewMode::Quad => {
                            let (_, qslots) = resolve_tournament_view_slots();
                            let names: Vec<String> = qslots
                                .iter()
                                .map(|&s| ((b'A' + (s % 26)) as char).to_string())
                                .collect();
                            let focus_c = (b'A' + (active_slot % 26)) as char;
                            ui.text(format!(
                                "同屏: {}  ·  焦点: {focus_c}",
                                if names.is_empty() { "无".to_string() } else { names.join(" / ") }
                            ))
                            .pos(ctx.ux(ix), ctx.uy(y + 12.0))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(11.5))
                            .color(Color::from_rgba(168, 188, 214, 235))
                            .draw();
                            y += 30.0;
                        }
                    }

                    // 4. Standalone Host Shader Toggle
                    let sh = host_shader_enabled();
                    let sh_lbl = if sh { "屏元着色器: 开" } else { "屏元着色器: 关" };
                    if y + 28.0 < content_bot
                        && ctx.draw_button(ui, ix, y, iw, 28.0, sh_lbl, sh, false, 11.5)
                    {
                        send_or_execute_studio_command(StudioCommand::ToggleHostShader);
                    }
                }
                TournamentDockTab::PoolBp => {
                    // 1. Pool Import & Reset Toolbar
                    let imp_busy = self.importing_pool.load(Ordering::Relaxed);
                    let w_imp = iw - 122.0;
                    if ctx.draw_button(
                        ui,
                        ix,
                        y,
                        w_imp,
                        27.0,
                        if imp_busy { "正在导入..." } else { "+ 导入图池" },
                        false,
                        true,
                        11.5,
                    ) && !imp_busy
                    {
                        #[cfg(target_env = "ohos")]
                        {
                            self.importing_pool.store(true, Ordering::SeqCst);
                            crate::scene::request_file("_pld_pool");
                        }
                        #[cfg(not(any(
                            target_os = "android",
                            target_os = "ios",
                            target_env = "ohos",
                            target_arch = "wasm32"
                        )))]
                        {
                            self.importing_pool.store(true, Ordering::SeqCst);
                            let flag = Arc::clone(&self.importing_pool);
                            std::thread::spawn(move || {
                                if let Some(paths) = rfd::FileDialog::new()
                                    .add_filter("PhiLive Chart", &["pez", "zip"])
                                    .pick_files()
                                {
                                    let zips: Vec<Vec<u8>> = paths
                                        .into_iter()
                                        .filter_map(|p| std::fs::read(p).ok())
                                        .collect();
                                    if !zips.is_empty() {
                                        send_or_execute_studio_command(StudioCommand::UploadPoolZips { zips });
                                    }
                                }
                                flag.store(false, Ordering::SeqCst);
                            });
                        }
                    }
                    if ctx.draw_button(ui, ix + w_imp + 4.0, y, 64.0, 27.0, "重置BP", false, false, 11.0) {
                        send_or_execute_studio_command(StudioCommand::ResetPoolStatuses);
                    }
                    if ctx.draw_button(ui, ix + w_imp + 72.0, y, 50.0, 27.0, "清空", false, false, 11.0) {
                        send_or_execute_studio_command(StudioCommand::ClearPool);
                    }
                    y += 33.0;

                    // 2. Collaborative Client-Server BP Turn Director Controls
                    let turn_str = match match_sum.current_turn {
                        Some(t) => {
                            let who = if let Some(sl) = t.slot {
                                format!("席位 {}", (b'A' + (sl % 26)) as char)
                            } else if t.team == 1 {
                                match_sum.red_name.clone()
                            } else if t.team == 2 {
                                match_sum.blue_name.clone()
                            } else {
                                "任意".to_string()
                            };
                            format!(
                                "当前回合: {} {}",
                                who,
                                if t.is_pick { "选图" } else { "禁图" }
                            )
                        }
                        None => "当前回合: 待机".to_string(),
                    };
                    ctx.draw_section_label(ui, ix, y + 6.0, &turn_str, "");
                    y += 20.0;

                    let b4 = (iw - 12.0) / 4.0;
                    if ctx.draw_button(ui, ix, y, b4, 24.0, "红先BP", false, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::StartStandardBp { first_team: 1 });
                    }
                    if ctx.draw_button(ui, ix + b4 + 4.0, y, b4, 24.0, "蓝先BP", false, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::StartStandardBp { first_team: 2 });
                    }
                    let is_free_pick = match_sum
                        .current_turn
                        .is_some_and(|t| t.team == 0 && t.slot.is_none() && t.is_pick);
                    if ctx.draw_button(ui, ix + (b4 + 4.0) * 2.0, y, b4, 24.0, "自由选图", is_free_pick, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::AssignBpTurn {
                            team: 0,
                            slot: None,
                            is_pick: true,
                        });
                    }
                    if ctx.draw_button(ui, ix + (b4 + 4.0) * 3.0, y, b4, 24.0, "停止", false, false, 10.5) {
                        send_or_execute_studio_command(StudioCommand::ClearBpTurn);
                    }
                    y += 28.0;

                    let b5 = (iw - 16.0) / 5.0;
                    let quick_turns = [
                        (1u8, false, "红Ban"),
                        (2u8, false, "蓝Ban"),
                        (1u8, true, "红Pick"),
                        (2u8, true, "蓝Pick"),
                    ];
                    for (qi, (qtm, qpick, qlbl)) in quick_turns.iter().enumerate() {
                        let qx = ix + qi as f32 * (b5 + 4.0);
                        let is_cur = match_sum
                            .current_turn
                            .is_some_and(|t| t.team == *qtm && t.is_pick == *qpick && t.slot.is_none());
                        if ctx.draw_button(ui, qx, y, b5, 24.0, qlbl, is_cur, false, 10.5) {
                            send_or_execute_studio_command(StudioCommand::AssignBpTurn {
                                team: *qtm,
                                slot: None,
                                is_pick: *qpick,
                            });
                        }
                    }
                    let auto_lbl = if match_sum.auto_dispatch_pick {
                        "自动发:开"
                    } else {
                        "自动发:关"
                    };
                    if ctx.draw_button(
                        ui,
                        ix + 4.0 * (b5 + 4.0),
                        y,
                        b5,
                        24.0,
                        auto_lbl,
                        match_sum.auto_dispatch_pick,
                        false,
                        10.0,
                    ) {
                        send_or_execute_studio_command(StudioCommand::ToggleAutoDispatchPick);
                    }
                    y += 30.0;

                    // 3. Scrollable Map Pool List
                    let list_h = (content_bot - y).max(38.0);
                    let row_h = 33.0;
                    let max_vis = ((list_h / (row_h + 4.0)).floor() as usize).clamp(1, 10);

                    if ctx.hovered(ix, y, iw, list_h) {
                        let wy = self.effective_wheel_y();
                        if wy > 0.1 {
                            self.pool_scroll = self.pool_scroll.saturating_sub(1);
                        } else if wy < -0.1 && self.pool_scroll + max_vis < pool_items.len() {
                            self.pool_scroll += 1;
                        }
                    }
                    let max_ps = pool_items.len().saturating_sub(max_vis);
                    if self.pool_scroll > max_ps {
                        self.pool_scroll = max_ps;
                    }

                    if pool_items.is_empty() {
                        ctx.draw_card(
                            ui,
                            ix,
                            y,
                            iw,
                            42.0,
                            Color::from_rgba(12, 16, 26, 150),
                            Color::from_rgba(255, 255, 255, 16),
                        );
                        ui.text("暂无图池")
                            .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 21.0))
                            .anchor(0.5, 0.5)
                            .no_baseline()
                            .max_width(ctx.us(iw - 16.0))
                            .size(ctx.tsz(11.0))
                            .color(Color::from_rgba(148, 163, 184, 210))
                            .draw();
                    } else {
                        for entry in pool_items.iter().skip(self.pool_scroll).take(max_vis) {
                            let is_picked = matches!(entry.status, PoolItemStatus::Picked { .. });
                            let is_banned = matches!(entry.status, PoolItemStatus::Banned { .. });
                            let is_played = matches!(entry.status, PoolItemStatus::Played { .. });
                            ctx.draw_card(
                                ui,
                                ix,
                                y,
                                iw,
                                row_h,
                                if is_picked {
                                    Color::from_rgba(24, 98, 72, 138)
                                } else if is_banned {
                                    Color::from_rgba(78, 22, 32, 120)
                                } else if is_played {
                                    Color::from_rgba(14, 18, 28, 120)
                                } else {
                                    Color::from_rgba(12, 18, 30, 168)
                                },
                                if is_picked {
                                    Color::from_rgba(92, 238, 168, 165)
                                } else if is_banned {
                                    Color::from_rgba(255, 98, 118, 110)
                                } else {
                                    Color::from_rgba(255, 255, 255, 20)
                                },
                            );
                            let rcy = y + row_h * 0.5;

                            // [TAG] button (click to edit tag e.g. IN1 / AT1 / TB)
                            let tag_w = 40.0;
                            if ctx.draw_button(
                                ui,
                                ix + 4.0,
                                rcy - 11.0,
                                tag_w,
                                22.0,
                                &entry.tag,
                                entry.tag.eq_ignore_ascii_case("TB"),
                                false,
                                10.5,
                            ) {
                                self.edit_modal = Some(PldEditModal {
                                    title: format!("修改标签: {}", entry.title),
                                    value: entry.tag.clone(),
                                    max_chars: 8,
                                    target: PldEditTarget::PoolTag {
                                        chart_key: entry.chart_key.clone(),
                                    },
                                });
                            }

                            let (st_txt, st_col) = match &entry.status {
                                PoolItemStatus::Available => ("待选".to_string(), Color::from_rgba(148, 168, 194, 210)),
                                PoolItemStatus::Banned { by_team, .. } => (
                                    format!("{}BAN", if *by_team > 0 { team_label(*by_team) } else { "" }),
                                    Color::from_rgba(255, 118, 134, 245),
                                ),
                                PoolItemStatus::Picked { by_team, .. } => (
                                    format!("{}PICK", if *by_team > 0 { team_label(*by_team) } else { "" }),
                                    Color::from_rgba(98, 242, 168, 250),
                                ),
                                PoolItemStatus::Played { .. } => ("完赛".to_string(), Color::from_rgba(168, 180, 198, 195)),
                            };

                            let btns_left = ix + iw - 102.0;
                            let title_x = ix + 49.0;
                            ui.text(&entry.title)
                                .pos(ctx.ux(title_x), ctx.uy(rcy - 6.0))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((btns_left - title_x - 6.0).max(36.0)))
                                .size(ctx.tsz(11.0))
                                .color(if is_banned || is_played {
                                    Color::from_rgba(168, 180, 200, 200)
                                } else {
                                    WHITE
                                })
                                .draw();
                            ui.text(format!("{}  ·  {}", entry.level, st_txt))
                                .pos(ctx.ux(title_x), ctx.uy(rcy + 7.5))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((btns_left - title_x - 6.0).max(36.0)))
                                .size(ctx.tsz(9.5))
                                .color(st_col)
                                .draw();

                            // Right action buttons: [下发] [Ban/解] [×]
                            if ctx.draw_button(ui, btns_left, rcy - 10.5, 36.0, 21.0, "下发", is_picked, false, 10.0)
                            {
                                send_or_execute_studio_command(StudioCommand::SetPoolItemStatus {
                                    chart_key: entry.chart_key.clone(),
                                    status: PoolItemStatus::Picked {
                                        by_team: 0,
                                        by_name: "导播".to_string(),
                                    },
                                });
                                send_or_execute_studio_command(StudioCommand::DispatchPoolKey {
                                    chart_key: entry.chart_key.clone(),
                                });
                            }
                            let ban_lbl = if matches!(entry.status, PoolItemStatus::Available) {
                                "禁"
                            } else {
                                "解"
                            };
                            if ctx.draw_button(ui, btns_left + 39.0, rcy - 10.5, 32.0, 21.0, ban_lbl, false, false, 10.0)
                            {
                                let next_st = if matches!(entry.status, PoolItemStatus::Available) {
                                    PoolItemStatus::Banned {
                                        by_team: 0,
                                        by_name: "导播".to_string(),
                                    }
                                } else {
                                    PoolItemStatus::Available
                                };
                                send_or_execute_studio_command(StudioCommand::SetPoolItemStatus {
                                    chart_key: entry.chart_key.clone(),
                                    status: next_st,
                                });
                            }
                            if ctx.draw_button(ui, btns_left + 74.0, rcy - 10.5, 23.0, 21.0, "×", false, false, 11.0)
                            {
                                send_or_execute_studio_command(StudioCommand::RemovePoolItem {
                                    chart_key: entry.chart_key.clone(),
                                });
                            }

                            y += row_h + 4.0;
                        }
                    }
                }
            }

            // Bottom-Anchored Tournament Controls (shared across all 3 tournament tabs)
            let act_y = (dy + dh - if in_match || in_settlement { 112.0 } else { 78.0 }).max(y + 4.0);
            let mut cur_ay = act_y;
            if in_match {
                let is_p = host_tournament_is_paused();
                let p_lbl = if is_p { "继续比赛" } else { "暂停比赛" };
                if ctx.draw_button(ui, ix, cur_ay, half_w, 28.0, p_lbl, is_p, false, 12.0) {
                    send_or_execute_studio_command(StudioCommand::TournamentTogglePause);
                }
                if ctx.draw_button(
                    ui,
                    ix + half_w + 8.0,
                    cur_ay,
                    half_w,
                    28.0,
                    "提前结束",
                    false,
                    false,
                    11.5,
                ) {
                    send_or_execute_studio_command(StudioCommand::TournamentAbortMatch);
                }
                cur_ay += 33.0;
            } else if in_settlement {
                let next_lbl = if pool_items.is_empty() {
                    "结束结算 / 返回准备"
                } else {
                    "下一局 / 返回选图"
                };
                let w_next = iw - 96.0;
                if ctx.draw_button(ui, ix, cur_ay, w_next, 28.0, next_lbl, true, false, 11.5) {
                    send_or_execute_studio_command(StudioCommand::TournamentFinishSettlement);
                }
                if ctx.draw_button(ui, ix + w_next + 6.0, cur_ay, 90.0, 28.0, "重赛本局", false, false, 11.5)
                {
                    send_or_execute_studio_command(StudioCommand::TournamentRemakeRound);
                }
                cur_ay += 33.0;
            }

            let pick_busy = self.picking_chart.load(Ordering::Relaxed);
            let picked_entry = match_sum
                .picked_key
                .as_deref()
                .and_then(|k| pool_items.iter().find(|e| e.chart_key == k));
            if let Some(pe) = picked_entry {
                let w_disp = iw - 84.0;
                let disp_lbl = format!("下发选定: [{}] {}", pe.tag, pe.title);
                if ctx.draw_button(ui, ix, cur_ay, w_disp, 30.0, &disp_lbl, true, false, 11.5) && !pick_busy
                {
                    send_or_execute_studio_command(StudioCommand::DispatchPoolKey {
                        chart_key: pe.chart_key.clone(),
                    });
                }
                if ctx.draw_button(ui, ix + w_disp + 6.0, cur_ay, 78.0, 30.0, "自选.pez", false, false, 11.0)
                    && !pick_busy
                {
                    #[cfg(target_env = "ohos")]
                    {
                        self.picking_chart.store(true, Ordering::SeqCst);
                        crate::scene::request_file("_pld_chart");
                    }
                    #[cfg(not(any(
                        target_os = "android",
                        target_os = "ios",
                        target_env = "ohos",
                        target_arch = "wasm32"
                    )))]
                    {
                        self.picking_chart.store(true, Ordering::SeqCst);
                        let flag = Arc::clone(&self.picking_chart);
                        std::thread::spawn(move || {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("PhiLive Chart", &["pez", "zip"])
                                .pick_file()
                            {
                                if let Ok(zip_bytes) = std::fs::read(path) {
                                    send_or_execute_studio_command(
                                        StudioCommand::UploadTournamentChartZip { zip_bytes },
                                    );
                                }
                            }
                            flag.store(false, Ordering::SeqCst);
                        });
                    }
                }
            } else {
                let pick_lbl = if pick_busy {
                    "正在下发...".to_string()
                } else if let Some(cname) = get_host_tournament_chart_name() {
                    format!("谱面: {cname}")
                } else {
                    "选择谱面".to_string()
                };
                if ctx.draw_button(ui, ix, cur_ay, iw, 30.0, &pick_lbl, false, false, 12.0) && !pick_busy
                {
                    #[cfg(target_env = "ohos")]
                    {
                        self.picking_chart.store(true, Ordering::SeqCst);
                        crate::scene::request_file("_pld_chart");
                    }
                    #[cfg(not(any(
                        target_os = "android",
                        target_os = "ios",
                        target_env = "ohos",
                        target_arch = "wasm32"
                    )))]
                    {
                        self.picking_chart.store(true, Ordering::SeqCst);
                        let flag = Arc::clone(&self.picking_chart);
                        std::thread::spawn(move || {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("PhiLive Chart", &["pez", "zip"])
                                .pick_file()
                            {
                                if let Ok(zip_bytes) = std::fs::read(path) {
                                    send_or_execute_studio_command(
                                        StudioCommand::UploadTournamentChartZip { zip_bytes },
                                    );
                                }
                            }
                            flag.store(false, Ordering::SeqCst);
                        });
                    }
                }
            }

            let start_lbl = if clients.is_empty() {
                "同步开打".to_string()
            } else {
                format!("同步开打 ({ready_cnt}/{})", clients.len())
            };
            if ctx.draw_button(
                ui,
                ix,
                cur_ay + 36.0,
                iw,
                33.0,
                &start_lbl,
                false,
                true,
                13.0,
            ) {
                send_or_execute_studio_command(StudioCommand::TournamentStartAll);
            }
        } else {
            // ==================== NORMAL BROADCAST MODE (TABBED DOCK) ====================
            let queue_items = crate::meta_window::list_queue_items();
            let q_tab_lbl = if queue_items.is_empty() {
                "队列".to_string()
            } else {
                format!("队列({})", queue_items.len())
            };
            let bili_snap = crate::bili_open::status_snapshot();
            let bili_tab_lbl = match bili_snap.state {
                crate::bili_open::BiliConnState::Connected => "B站·开",
                crate::bili_open::BiliConnState::Connecting => "B站...",
                crate::bili_open::BiliConnState::Error => "B站!",
                crate::bili_open::BiliConnState::Disconnected => "B站",
            };
            let quad_w = (iw - 15.0) / 4.0;
            if ctx.draw_button(
                ui,
                ix,
                y,
                quad_w,
                28.0,
                "导播",
                self.normal_tab == NormalDockTab::Control,
                false,
                11.5,
            ) {
                self.normal_tab = NormalDockTab::Control;
                self.queue_focus = QueueInputFocus::None;
            }
            if ctx.draw_button(
                ui,
                ix + (quad_w + 5.0),
                y,
                quad_w,
                28.0,
                &q_tab_lbl,
                self.normal_tab == NormalDockTab::Queue,
                false,
                11.5,
            ) {
                self.normal_tab = NormalDockTab::Queue;
            }
            if ctx.draw_button(
                ui,
                ix + (quad_w + 5.0) * 2.0,
                y,
                quad_w,
                28.0,
                bili_tab_lbl,
                self.normal_tab == NormalDockTab::BiliOpen,
                false,
                11.5,
            ) {
                self.normal_tab = NormalDockTab::BiliOpen;
                self.queue_focus = QueueInputFocus::None;
            }
            if ctx.draw_button(
                ui,
                ix + (quad_w + 5.0) * 3.0,
                y,
                quad_w,
                28.0,
                "离线渲染",
                self.normal_tab == NormalDockTab::OfflineRender,
                false,
                11.2,
            ) {
                self.normal_tab = NormalDockTab::OfflineRender;
                self.queue_focus = QueueInputFocus::None;
                if !self.rephi_list_loaded {
                    self.rephi_list = crate::rephi::list_recent_rephis();
                    self.rephi_list_loaded = true;
                    if self.rephi_selected.is_none() {
                        if let Some(first) = self.rephi_list.first().cloned() {
                            self.rephi_selected = crate::rephi::inspect_rephi_manifest(&first).ok();
                        }
                    }
                }
            }
            y += 38.0;

            if self.normal_tab == NormalDockTab::OfflineRender {
                self.queue_focus = QueueInputFocus::None;
                while get_char_pressed().is_some() {}

                ctx.draw_section_label(ui, ix, y + 8.0, "离线渲染 (.rephi)", "");
                if ctx.draw_button(ui, ix + iw - 122.0, y - 3.0, 70.0, 22.0, "选择文件", false, false, 10.8) {
                    #[cfg(not(any(
                        target_os = "android",
                        target_os = "ios",
                        target_env = "ohos",
                        target_arch = "wasm32"
                    )))]
                    if let Some(p) = rfd::FileDialog::new()
                        .set_directory(crate::rephi::replays_dir_path())
                        .add_filter("PhiLive Replay", &["rephi"])
                        .pick_file()
                    {
                        match crate::rephi::inspect_rephi_manifest(&p) {
                            Ok(info) => {
                                self.rephi_selected = Some(info);
                                self.rephi_chart_override = None;
                                self.rephi_output_override = None;
                                push_director_toast("已加载 .rephi 回放元数据", ToastKind::Ok);
                            }
                            Err(e) => {
                                push_director_toast(format!("读取回放失败: {e}"), ToastKind::Warn);
                            }
                        }
                    }
                }
                if ctx.draw_button(ui, ix + iw - 48.0, y - 3.0, 48.0, 22.0, "刷新", false, false, 10.8) {
                    self.rephi_list = crate::rephi::list_recent_rephis();
                    self.rephi_list_loaded = true;
                    if let Some(ref sel) = self.rephi_selected {
                        self.rephi_selected = crate::rephi::inspect_rephi_manifest(&sel.path).ok();
                    }
                    push_director_toast(
                        format!("已刷新回放列表 ({} 个)", self.rephi_list.len()),
                        ToastKind::Info,
                    );
                }
                y += 24.0;

                // Recent .rephi quick selector list (up to 3 compact rows)
                let list_rows = 3usize;
                let r_h = 26.0;
                let r_gap = 4.0;
                let list_box_h = list_rows as f32 * (r_h + r_gap);
                if ctx.hovered(ix, y, iw, list_box_h) {
                    let wy = self.effective_wheel_y();
                    if wy > 0.1 {
                        self.rephi_scroll = self.rephi_scroll.saturating_sub(1);
                    } else if wy < -0.1 && self.rephi_scroll + list_rows < self.rephi_list.len() {
                        self.rephi_scroll += 1;
                    }
                }
                let max_rs = self.rephi_list.len().saturating_sub(list_rows);
                if self.rephi_scroll > max_rs {
                    self.rephi_scroll = max_rs;
                }
                if self.rephi_list.is_empty() {
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        42.0,
                        Color::from_rgba(12, 16, 26, 150),
                        Color::from_rgba(255, 255, 255, 16),
                    );
                    ui.text("暂无本地 .rephi 回放（打完一局自动保存）")
                        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 21.0))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(11.0))
                        .color(Color::from_rgba(148, 163, 184, 210))
                        .draw();
                    y += 48.0;
                } else {
                    let sel_path = self.rephi_selected.as_ref().map(|s| s.path.clone());
                    let mut clicked_path: Option<std::path::PathBuf> = None;
                    for p in self.rephi_list.iter().skip(self.rephi_scroll).take(list_rows) {
                        let is_sel = sel_path.as_ref() == Some(p);
                        let fname = p
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("replay.rephi");
                        if ctx.draw_button(ui, ix, y, iw, r_h, fname, is_sel, false, 11.0) {
                            clicked_path = Some(p.clone());
                        }
                        y += r_h + r_gap;
                    }
                    if let Some(cp) = clicked_path {
                        match crate::rephi::inspect_rephi_manifest(&cp) {
                            Ok(info) => {
                                self.rephi_selected = Some(info);
                                self.rephi_chart_override = None;
                                self.rephi_output_override = None;
                            }
                            Err(e) => {
                                push_director_toast(format!("读取失败: {e}"), ToastKind::Warn);
                            }
                        }
                    }
                    y += 4.0;
                }

                // Selected .rephi metadata + chart hash resolution card
                if let Some(ref info) = self.rephi_selected {
                    let short_hash: String = info.chart_hash.chars().take(10).collect();
                    let mins = (info.duration / 60.0).floor() as u32;
                    let secs = (info.duration % 60.0).round() as u32;
                    let (cache_ok, cache_lbl, cache_col) = if self.rephi_chart_override.is_some() {
                        (true, "已指定外部谱面", Color::from_rgba(112, 224, 255, 245))
                    } else if info.cache_hit {
                        (true, "哈希命中本地缓存", Color::from_rgba(88, 238, 156, 245))
                    } else if info.has_embedded_chart {
                        (true, "旧版内嵌谱面 (v1)", Color::from_rgba(148, 206, 255, 240))
                    } else {
                        (false, "未命中缓存 · 需选 .pez", Color::from_rgba(255, 198, 92, 245))
                    };
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        76.0,
                        Color::from_rgba(12, 17, 28, 175),
                        Color::from_rgba(255, 255, 255, 20),
                    );
                    ui.text(format!("{}  ·  {}", info.chart_name, info.chart_level))
                        .pos(ctx.ux(ix + 10.0), ctx.uy(y + 16.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw - 20.0))
                        .size(ctx.tsz(12.0))
                        .color(WHITE)
                        .draw_using(&BOLD_FONT);

                    ui.fill_circle(ctx.ux(ix + 14.0), ctx.uy(y + 39.0), ctx.us(3.2), cache_col);
                    ui.text(format!("{cache_lbl}  #{short_hash}  {mins:02}:{secs:02}"))
                        .pos(ctx.ux(ix + 23.0), ctx.uy(y + 39.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw - 30.0))
                        .size(ctx.tsz(10.8))
                        .color(cache_col)
                        .draw();

                    let s = &info.summary;
                    ui.text(format!(
                        "P:{}  G:{}  B:{}  M:{}  ·  触控 {} 帧",
                        s.perfect, s.good, s.bad, s.miss, s.touch_frames
                    ))
                    .pos(ctx.ux(ix + 10.0), ctx.uy(y + 60.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 20.0))
                    .size(ctx.tsz(10.8))
                    .color(Color::from_rgba(176, 194, 218, 232))
                    .draw_using(&PGR_FONT);
                    y += 82.0;

                    if !cache_ok || self.rephi_chart_override.is_some() {
                        let ov_lbl = self
                            .rephi_chart_override
                            .as_ref()
                            .and_then(|p| p.file_name().and_then(|n| n.to_str()))
                            .map(|n| format!("谱面覆盖: {n}"))
                            .unwrap_or_else(|| "选择对应谱面 (.pez / .zip)".to_string());
                        if ctx.draw_button(ui, ix, y, iw, 26.0, &ov_lbl, !cache_ok, false, 11.2) {
                            #[cfg(not(any(
                                target_os = "android",
                                target_os = "ios",
                                target_env = "ohos",
                                target_arch = "wasm32"
                            )))]
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("PhiLive Chart", &["pez", "zip"])
                                .pick_file()
                            {
                                self.rephi_chart_override = Some(p);
                                push_director_toast("已指定谱面文件", ToastKind::Ok);
                            }
                        }
                        y += 32.0;
                    }
                }

                // Render resolution / FPS / Codec
                ctx.draw_section_label(ui, ix, y + 8.0, "输出规格", "");
                y += 23.0;

                let tri_w = (iw - 10.0) / 3.0;
                for (ri, rlbl) in ["1080p", "2K", "4K"].iter().enumerate() {
                    if ctx.draw_button(
                        ui,
                        ix + ri as f32 * (tri_w + 5.0),
                        y,
                        tri_w,
                        26.0,
                        rlbl,
                        self.rephi_res_idx == ri,
                        false,
                        11.5,
                    ) {
                        self.rephi_res_idx = ri;
                    }
                }
                y += 32.0;

                let q4 = (iw - 15.0) / 4.0;
                if ctx.draw_button(ui, ix, y, q4, 26.0, "60fps", self.rephi_fps == 60, false, 11.0) {
                    self.rephi_fps = 60;
                }
                if ctx.draw_button(ui, ix + (q4 + 5.0), y, q4, 26.0, "120fps", self.rephi_fps == 120, false, 11.0) {
                    self.rephi_fps = 120;
                }
                if ctx.draw_button(
                    ui,
                    ix + (q4 + 5.0) * 2.0,
                    y,
                    q4,
                    26.0,
                    "H.265",
                    self.rephi_codec == crate::rephi::VideoCodec::H265,
                    false,
                    11.0,
                ) {
                    self.rephi_codec = crate::rephi::VideoCodec::H265;
                }
                if ctx.draw_button(
                    ui,
                    ix + (q4 + 5.0) * 3.0,
                    y,
                    q4,
                    26.0,
                    "AV1",
                    self.rephi_codec == crate::rephi::VideoCodec::Av1,
                    false,
                    11.0,
                ) {
                    self.rephi_codec = crate::rephi::VideoCodec::Av1;
                }
                y += 33.0;

                // Option toggles (2 columns)
                let t_btn = |ui: &mut Ui, x: f32, ry: f32, lbl: &str, on: bool| -> bool {
                    ctx.draw_button(ui, x, ry, half_w, 26.0, lbl, on, false, 11.0)
                };
                if t_btn(ui, ix, y, if self.rephi_show_touches { "触控点: 开" } else { "触控点: 关" }, self.rephi_show_touches) {
                    self.rephi_show_touches = !self.rephi_show_touches;
                }
                if t_btn(ui, ix + half_w + 8.0, y, if self.rephi_skip_pause { "跳过暂停: 开" } else { "跳过暂停: 关" }, self.rephi_skip_pause) {
                    self.rephi_skip_pause = !self.rephi_skip_pause;
                }
                y += 31.0;

                if t_btn(ui, ix, y, if !self.rephi_no_shader { "着色器: 开" } else { "着色器: 关" }, !self.rephi_no_shader) {
                    self.rephi_no_shader = !self.rephi_no_shader;
                }
                if t_btn(ui, ix + half_w + 8.0, y, if !self.rephi_disable_ap_fc { "AP/FC: 开" } else { "AP/FC: 关" }, !self.rephi_disable_ap_fc) {
                    self.rephi_disable_ap_fc = !self.rephi_disable_ap_fc;
                }
                y += 31.0;

                if t_btn(ui, ix, y, if self.rephi_show_hud { "HUD: 显示" } else { "HUD: 隐藏" }, self.rephi_show_hud) {
                    self.rephi_show_hud = !self.rephi_show_hud;
                }
                if ctx.draw_button(ui, ix + half_w + 8.0, y, half_w, 26.0, "自定义输出路径", self.rephi_output_override.is_some(), false, 11.0) {
                    #[cfg(not(any(
                        target_os = "android",
                        target_os = "ios",
                        target_env = "ohos",
                        target_arch = "wasm32"
                    )))]
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("MP4 Video", &["mp4"])
                        .set_file_name("philive_render.mp4")
                        .save_file()
                    {
                        self.rephi_output_override = Some(p);
                    }
                }

                // Live progress / last completed status card + primary start/abort button
                let prog = crate::rephi::offline_render_progress();
                let foot_y = (dy + dh - 44.0).max(y + 34.0);
                if prog.active {
                    let card_y = (foot_y - 62.0).max(y + 32.0);
                    let pct = (prog.frame_idx as f32 / prog.total_frames.max(1) as f32).clamp(0.0, 1.0);
                    ctx.draw_card(
                        ui,
                        ix,
                        card_y,
                        iw,
                        54.0,
                        Color::from_rgba(14, 24, 40, 195),
                        Color::from_rgba(92, 208, 255, 130),
                    );
                    let enc = if prog.encoder.is_empty() { "初始化中" } else { prog.encoder.as_str() };
                    ui.text(format!("渲染中 · {enc}"))
                        .pos(ctx.ux(ix + 10.0), ctx.uy(card_y + 16.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(11.5))
                        .color(Color::from_rgba(116, 224, 255, 250))
                        .draw_using(&BOLD_FONT);
                    ui.text(format!(
                        "{} / {} ({:.1}%)",
                        prog.frame_idx,
                        prog.total_frames,
                        pct * 100.0
                    ))
                    .pos(ctx.ux(ix + iw - 10.0), ctx.uy(card_y + 16.0))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.0))
                    .color(WHITE)
                    .draw_using(&PGR_FONT);
                    // Slim modern progress bar
                    let bx = ix + 10.0;
                    let bw = iw - 20.0;
                    let by = card_y + 36.0;
                    ui.fill_rect(ctx.rect(bx, by, bw, 7.0), Color::from_rgba(255, 255, 255, 28));
                    ui.fill_rect(
                        ctx.rect(bx, by, bw * pct, 7.0),
                        Color::from_rgba(78, 212, 255, 245),
                    );

                    if ctx.draw_button(ui, ix, foot_y, iw, 34.0, "中断离线渲染 (Esc)", true, false, 12.5) {
                        crate::rephi::request_abort_offline_render();
                    }
                } else {
                    if let Some(ref out_p) = prog.output_path {
                        if prog.last_error.is_none() && !prog.status.is_empty() && foot_y >= y + 66.0 {
                            let card_y = foot_y - 36.0;
                            let fname = out_p
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("output.mp4");
                            let open_w = 72.0;
                            ctx.draw_card(
                                ui,
                                ix,
                                card_y,
                                iw - open_w - 6.0,
                                28.0,
                                Color::from_rgba(16, 36, 28, 175),
                                Color::from_rgba(88, 238, 156, 110),
                            );
                            ui.text(format!("已输出: {fname}"))
                                .pos(ctx.ux(ix + 8.0), ctx.uy(card_y + 14.0))
                                .anchor(0.0, 0.5)
                                .no_baseline()
                                .max_width(ctx.us((iw - open_w - 20.0).max(40.0)))
                                .size(ctx.tsz(10.8))
                                .color(Color::from_rgba(138, 244, 186, 248))
                                .draw();
                            if ctx.draw_button(
                                ui,
                                ix + iw - open_w,
                                card_y,
                                open_w,
                                28.0,
                                "打开目录",
                                false,
                                false,
                                10.8,
                            ) {
                                #[cfg(not(any(
                                    target_os = "android",
                                    target_os = "ios",
                                    target_env = "ohos",
                                    target_arch = "wasm32"
                                )))]
                                if let Some(parent) = out_p.parent() {
                                    let _ = open::that(parent);
                                }
                            }
                        }
                    }

                    let can_start = self.rephi_selected.is_some();
                    let play_w = (iw * 0.44 - 3.0).max(80.0);
                    let render_w = (iw - play_w - 6.0).max(80.0);
                    if ctx.draw_button(
                        ui,
                        ix,
                        foot_y,
                        play_w,
                        34.0,
                        "播放回放",
                        can_start,
                        false,
                        12.2,
                    ) && can_start
                    {
                        if let Some(ref info) = self.rephi_selected {
                            if !info.cache_hit && !info.has_embedded_chart && self.rephi_chart_override.is_none() {
                                push_director_toast("未找到谱面，请先选择 .pez", ToastKind::Warn);
                            } else {
                                crate::mirror::request_open_rephi_player(
                                    info.path.clone(),
                                    self.rephi_chart_override.clone(),
                                );
                            }
                        }
                    }
                    if ctx.draw_button(
                        ui,
                        ix + play_w + 6.0,
                        foot_y,
                        render_w,
                        34.0,
                        if can_start { "开始离线渲染" } else { "请先选择 .rephi" },
                        false,
                        can_start,
                        12.2,
                    ) && can_start
                    {
                        if let Some(ref info) = self.rephi_selected {
                            if !info.cache_hit && !info.has_embedded_chart && self.rephi_chart_override.is_none() {
                                push_director_toast("未找到谱面，请先选择 .pez", ToastKind::Warn);
                            } else {
                                let (width, height) = match self.rephi_res_idx {
                                    1 => (2560, 1440),
                                    2 => (3840, 2160),
                                    _ => (1920, 1080),
                                };
                                let output_path = self.rephi_output_override.clone().unwrap_or_else(|| {
                                    crate::rephi::default_output_path_for(&info.path, width, height, self.rephi_fps)
                                });
                                let hud = if self.rephi_show_hud {
                                    crate::rephi::OfflineHudFlags::default()
                                } else {
                                    crate::rephi::OfflineHudFlags {
                                        show_pause: false,
                                        show_score: false,
                                        show_combo: false,
                                        show_acc: false,
                                        show_name: false,
                                        show_level: false,
                                        show_progress_bar: false,
                                    }
                                };
                                request_start_offline_render(crate::rephi::OfflineRenderConfig {
                                    rephi_path: info.path.clone(),
                                    chart_override: self.rephi_chart_override.clone(),
                                    width,
                                    height,
                                    fps: self.rephi_fps,
                                    output_path,
                                    show_touches: self.rephi_show_touches,
                                    skip_pause: self.rephi_skip_pause,
                                    no_shader: self.rephi_no_shader,
                                    disable_ap_fc: self.rephi_disable_ap_fc,
                                    flip_x: false,
                                    fade_out: false,
                                    fade_in: false,
                                    nightcore: false,
                                    rainbow: false,
                                    hud,
                                    codec: self.rephi_codec,
                                    exit_on_finish: false,
                                });
                            }
                        }
                    }
                }
            } else if self.normal_tab == NormalDockTab::BiliOpen {
                self.queue_focus = QueueInputFocus::None;
                while get_char_pressed().is_some() {}

                ctx.draw_section_label(ui, ix, y + 8.0, "哔哩哔哩开放平台 · 互动玩法", "PLM");
                y += 25.0;

                // Status Card
                let (dot_col, st_lbl, st_col) = match bili_snap.state {
                    crate::bili_open::BiliConnState::Connected => (
                        Color::from_rgba(84, 238, 156, 248),
                        "已连接长连推送",
                        Color::from_rgba(122, 244, 174, 248),
                    ),
                    crate::bili_open::BiliConnState::Connecting => (
                        Color::from_rgba(255, 210, 96, 245),
                        "正在鉴权与连接...",
                        Color::from_rgba(255, 218, 120, 245),
                    ),
                    crate::bili_open::BiliConnState::Error => (
                        Color::from_rgba(255, 112, 124, 248),
                        "连接异常",
                        Color::from_rgba(255, 138, 148, 248),
                    ),
                    crate::bili_open::BiliConnState::Disconnected => (
                        Color::from_rgba(148, 163, 184, 210),
                        "未连接",
                        Color::from_rgba(186, 200, 220, 230),
                    ),
                };
                ctx.draw_card(
                    ui,
                    ix,
                    y,
                    iw,
                    58.0,
                    Color::from_rgba(12, 17, 28, 170),
                    Color::from_rgba(255, 255, 255, 20),
                );
                ui.fill_circle(ctx.ux(ix + 14.0), ctx.uy(y + 18.0), ctx.us(3.6), dot_col);
                ui.text(st_lbl)
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 18.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.5))
                    .color(st_col)
                    .draw_using(&BOLD_FONT);
                if bili_snap.msg_count > 0 {
                    ui.text(format!("已收 {} 条", bili_snap.msg_count))
                        .pos(ctx.ux(ix + iw - 10.0), ctx.uy(y + 18.0))
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(11.0))
                        .color(Color::from_rgba(148, 186, 224, 225))
                        .draw_using(&PGR_FONT);
                }
                let sub_line = if bili_snap.room_id > 0 && !bili_snap.anchor_uname.is_empty() {
                    format!("房间 #{} · {}", bili_snap.room_id, bili_snap.anchor_uname)
                } else if bili_snap.room_id > 0 {
                    format!("房间 #{}", bili_snap.room_id)
                } else {
                    "弹幕 / 礼物 / SC / 舰长 / 点赞 / 进房 / 开关播".to_string()
                };
                ui.text(sub_line)
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 40.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 34.0))
                    .size(ctx.tsz(11.5))
                    .color(Color::from_rgba(176, 194, 218, 225))
                    .draw();
                y += 66.0;

                // Primary input: Anchor Identity Code only
                ctx.draw_section_label(ui, ix, y + 8.0, "主播身份码", "");
                y += 24.0;

                let code_lbl = if bili_snap.has_code {
                    format!("主播身份码: {}", bili_snap.code_masked)
                } else {
                    "主播身份码: 未设置".to_string()
                };
                if ctx.draw_button(ui, ix, y, iw, 32.0, &code_lbl, bili_snap.has_code, false, 12.0) {
                    self.edit_modal = Some(PldEditModal {
                        title: "主播身份码".to_string(),
                        value: String::new(),
                        max_chars: 64,
                        target: PldEditTarget::BiliCode,
                    });
                }
                y += 38.0;

                // Connect / Disconnect action button
                let is_active = matches!(
                    bili_snap.state,
                    crate::bili_open::BiliConnState::Connected
                        | crate::bili_open::BiliConnState::Connecting
                );
                if is_active {
                    if ctx.draw_button(ui, ix, y, iw, 34.0, "断开连接", true, false, 12.5) {
                        send_or_execute_studio_command(StudioCommand::BiliDisconnect);
                    }
                } else if ctx.draw_button(ui, ix, y, iw, 34.0, "连接 B站互动玩法", false, true, 12.5) {
                    if !bili_snap.has_code {
                        push_director_toast("请先填写主播身份码", ToastKind::Warn);
                    } else {
                        self.show_bili_connect_confirm = true;
                    }
                }
                y += 40.0;

                if ctx.draw_button(ui, ix, y, iw, 28.0, "清空 PLM", false, false, 11.5) {
                    send_or_execute_studio_command(StudioCommand::ClearPlm);
                }
                y += 36.0;

                // Collapsible Advanced Settings (custom relay & direct credentials)
                let adv_lbl = if self.show_bili_advanced {
                    "高级设置  ▾"
                } else {
                    "高级设置  ▸"
                };
                if ctx.draw_button(ui, ix, y, iw, 28.0, adv_lbl, self.show_bili_advanced, false, 11.2) {
                    self.show_bili_advanced = !self.show_bili_advanced;
                }
                y += 34.0;

                if self.show_bili_advanced {
                    let relay_lbl = if bili_snap.relay_url.is_empty() {
                        "中转地址: 直连".to_string()
                    } else if bili_snap.relay_url == crate::bili_open::DEFAULT_RELAY_URL {
                        "中转地址: 默认".to_string()
                    } else {
                        format!("中转地址: {}", bili_snap.relay_url)
                    };
                    if ctx.draw_button(ui, ix, y, iw, 28.0, &relay_lbl, !bili_snap.relay_url.is_empty(), false, 10.8) {
                        self.edit_modal = Some(PldEditModal {
                            title: "中转服务地址".to_string(),
                            value: bili_snap.relay_url.clone(),
                            max_chars: 160,
                            target: PldEditTarget::BiliRelayUrl,
                        });
                    }
                    y += 33.0;

                    let app_id_lbl = if bili_snap.app_id > 0 {
                        format!("项目 App ID: {}", bili_snap.app_id)
                    } else {
                        "项目 App ID: 未设置".to_string()
                    };
                    if ctx.draw_button(ui, ix, y, iw, 28.0, &app_id_lbl, bili_snap.app_id > 0, false, 11.0) {
                        self.edit_modal = Some(PldEditModal {
                            title: "项目 App ID".to_string(),
                            value: if bili_snap.app_id > 0 {
                                bili_snap.app_id.to_string()
                            } else {
                                String::new()
                            },
                            max_chars: 24,
                            target: PldEditTarget::BiliAppId,
                        });
                    }
                    y += 33.0;

                    let ak_lbl = if bili_snap.access_key_id.is_empty() {
                        "AccessKey ID: 未设置".to_string()
                    } else {
                        format!("AccessKey ID: {}", bili_snap.access_key_id)
                    };
                    if ctx.draw_button(ui, ix, y, iw, 28.0, &ak_lbl, !bili_snap.access_key_id.is_empty(), false, 10.8) {
                        self.edit_modal = Some(PldEditModal {
                            title: "AccessKey ID".to_string(),
                            value: bili_snap.access_key_id.clone(),
                            max_chars: 64,
                            target: PldEditTarget::BiliAccessKeyId,
                        });
                    }
                    y += 33.0;

                    let sk_lbl = if bili_snap.has_secret {
                        "AccessKey Secret: 已设置"
                    } else {
                        "AccessKey Secret: 未设置"
                    };
                    if ctx.draw_button(ui, ix, y, iw, 28.0, sk_lbl, bili_snap.has_secret, false, 10.8) {
                        self.edit_modal = Some(PldEditModal {
                            title: "AccessKey Secret".to_string(),
                            value: String::new(),
                            max_chars: 64,
                            target: PldEditTarget::BiliAccessKeySecret,
                        });
                    }
                    y += 34.0;
                }

                if let Some(ref err) = bili_snap.last_error {
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        48.0,
                        Color::from_rgba(72, 22, 30, 175),
                        Color::from_rgba(255, 112, 124, 140),
                    );
                    ui.text(err)
                        .pos(ctx.ux(ix + 10.0), ctx.uy(y + 24.0))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us(iw - 20.0))
                        .size(ctx.tsz(11.0))
                        .color(Color::from_rgba(255, 188, 194, 248))
                        .draw();
                }
            } else if self.normal_tab == NormalDockTab::Queue {
                self.poll_queue_text_input();

                // Quick action: enqueue currently selected/playing chart
                ctx.draw_section_label(ui, ix, y + 8.0, "添加排队曲目", "");
                y += 24.0;

                if ctx.draw_button(
                    ui,
                    ix,
                    y,
                    iw,
                    29.0,
                    "+ 将当前选中 / 演奏曲目加入队列",
                    false,
                    true,
                    12.0,
                ) {
                    self.enqueue_current_chart();
                }
                y += 36.0;

                // Inline inputs: [#ID] [曲名] [+添加]
                let tag_w = 88.0;
                let add_w = 56.0;
                let title_w = (iw - tag_w - add_w - 10.0).max(80.0);
                let inp_h = 30.0;
                let tag_x = ix;
                let title_x = tag_x + tag_w + 5.0;
                let add_x = title_x + title_w + 5.0;

                let hov_tag = ctx.hovered(tag_x, y, tag_w, inp_h);
                let hov_title = ctx.hovered(title_x, y, title_w, inp_h);
                if ctx.clicked {
                    if hov_tag {
                        self.queue_focus = QueueInputFocus::Tag;
                    } else if hov_title {
                        self.queue_focus = QueueInputFocus::Title;
                    } else if !ctx.hovered(add_x, y, add_w, inp_h) {
                        self.queue_focus = QueueInputFocus::None;
                    }
                }

                let blink = ((get_time() * 2.2) as i64) % 2 == 0;
                let draw_input = |ui: &mut Ui, x: f32, w: f32, val: &str, placeholder: &str, focused: bool| {
                    ctx.draw_card(
                        ui,
                        x,
                        y,
                        w,
                        inp_h,
                        if focused {
                            Color::from_rgba(16, 30, 48, 228)
                        } else {
                            Color::from_rgba(10, 15, 25, 190)
                        },
                        if focused {
                            Color::from_rgba(98, 214, 255, 200)
                        } else {
                            Color::from_rgba(255, 255, 255, 28)
                        },
                    );
                    let display = if val.is_empty() && !focused {
                        placeholder.to_string()
                    } else if focused && blink {
                        format!("{val}|")
                    } else {
                        val.to_string()
                    };
                    let col = if val.is_empty() && !focused {
                        Color::from_rgba(126, 142, 166, 175)
                    } else {
                        WHITE
                    };
                    ui.text(display)
                        .pos(ctx.ux(x + 8.0), ctx.uy(y + inp_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us((w - 14.0).max(12.0)))
                        .size(ctx.tsz(12.0))
                        .color(col)
                        .draw();
                };
                draw_input(
                    ui,
                    tag_x,
                    tag_w,
                    &self.queue_input_tag,
                    "#ID 选填",
                    self.queue_focus == QueueInputFocus::Tag,
                );
                draw_input(
                    ui,
                    title_x,
                    title_w,
                    &self.queue_input_title,
                    "输入曲名 (回车入队)",
                    self.queue_focus == QueueInputFocus::Title,
                );
                if ctx.draw_button(ui, add_x, y, add_w, inp_h, "添加", true, false, 12.0) {
                    self.submit_queue_input();
                }
                y += inp_h + 10.0;

                ui.fill_rect(ctx.rect(dx, y, dw, 1.0), Color::from_rgba(255, 255, 255, 18));
                y += 10.0;

                // Queue list header
                let q_hdr = format!("当前排队列表 ({} 首)", queue_items.len());
                ctx.draw_section_label(ui, ix, y + 8.0, &q_hdr, "PLM");
                y += 24.0;

                let bottom_bar_h = 44.0;
                let list_h = (dy + dh - y - bottom_bar_h).max(76.0);
                let row_h = 32.0;
                let row_gap = 4.0;
                let max_vis = ((list_h / (row_h + row_gap)).floor() as usize).max(1);

                if ctx.hovered(ix, y, iw, list_h) {
                    let wy = self.effective_wheel_y();
                    if wy > 0.1 {
                        self.queue_scroll = self.queue_scroll.saturating_sub(1);
                    } else if wy < -0.1 && self.queue_scroll + max_vis < queue_items.len() {
                        self.queue_scroll += 1;
                    }
                }
                let max_scroll = queue_items.len().saturating_sub(max_vis);
                if self.queue_scroll > max_scroll {
                    self.queue_scroll = max_scroll;
                }

                if queue_items.is_empty() {
                    ctx.draw_card(
                        ui,
                        ix,
                        y,
                        iw,
                        list_h.min(120.0),
                        Color::from_rgba(12, 16, 26, 145),
                        Color::from_rgba(255, 255, 255, 16),
                    );
                    ui.text("暂无排队曲目")
                        .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + list_h.min(120.0) * 0.5))
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(12.0))
                        .color(Color::from_rgba(148, 163, 184, 210))
                        .draw();
                } else {
                    let mut ry = y;
                    let btn_sz = 22.0;
                    for (offset, (tag, title)) in queue_items
                        .iter()
                        .skip(self.queue_scroll)
                        .take(max_vis)
                        .enumerate()
                    {
                        let idx = self.queue_scroll + offset;
                        ctx.draw_card(
                            ui,
                            ix,
                            ry,
                            iw,
                            row_h,
                            Color::from_rgba(12, 18, 30, 175),
                            Color::from_rgba(255, 255, 255, 18),
                        );
                        let rcy = ry + row_h * 0.5;
                        ui.text(format!("{:02}", idx + 1))
                            .pos(ctx.ux(ix + 8.0), ctx.uy(rcy))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .size(ctx.tsz(12.0))
                            .color(Color::from_rgba(104, 212, 255, 235))
                            .draw_using(&PGR_FONT);

                        let label = if tag.is_empty() {
                            title.clone()
                        } else {
                            format!("{tag}  {title}")
                        };
                        let text_x = ix + 30.0;
                        let btns_total_w = btn_sz * 3.0 + 14.0;
                        ui.text(label)
                            .pos(ctx.ux(text_x), ctx.uy(rcy))
                            .anchor(0.0, 0.5)
                            .no_baseline()
                            .max_width(ctx.us((iw - 34.0 - btns_total_w).max(40.0)))
                            .size(ctx.tsz(12.0))
                            .color(Color::from_rgba(240, 246, 255, 248))
                            .draw();

                        let del_x = ix + iw - btn_sz - 5.0;
                        let dn_x = del_x - btn_sz - 3.0;
                        let up_x = dn_x - btn_sz - 3.0;
                        let by = rcy - btn_sz * 0.5;

                        if ctx.draw_button(ui, up_x, by, btn_sz, btn_sz, "↑", false, false, 11.0) {
                            send_or_execute_studio_command(StudioCommand::QueueMove { index: idx, delta: -1 });
                        }
                        if ctx.draw_button(ui, dn_x, by, btn_sz, btn_sz, "↓", false, false, 11.0) {
                            send_or_execute_studio_command(StudioCommand::QueueMove { index: idx, delta: 1 });
                        }
                        if ctx.draw_button(ui, del_x, by, btn_sz, btn_sz, "×", false, false, 12.0) {
                            send_or_execute_studio_command(StudioCommand::QueueRemove { index: idx });
                            push_director_toast(format!("已从排队移出: {title}"), ToastKind::Info);
                        }
                        ry += row_h + row_gap;
                    }
                }

                // Bottom batch controls: [下一首 (移出队首)] & [清空队列]
                let foot_y = dy + dh - 40.0;
                if ctx.draw_button(ui, ix, foot_y, half_w, 30.0, "下一首 (移出队首)", false, false, 12.0)
                {
                    if let Some((_, popped)) = queue_items.first().cloned() {
                        send_or_execute_studio_command(StudioCommand::QueuePopFront);
                        push_director_toast(format!("已切出队首曲目: {popped}"), ToastKind::Ok);
                    } else {
                        push_director_toast("队列为空", ToastKind::Info);
                    }
                }
                if ctx.draw_button(
                    ui,
                    ix + half_w + 8.0,
                    foot_y,
                    half_w,
                    30.0,
                    "清空全部队列",
                    false,
                    false,
                    12.0,
                ) {
                    if !queue_items.is_empty() {
                        send_or_execute_studio_command(StudioCommand::QueueClear);
                        push_director_toast("已清空曲目排队列表", ToastKind::Info);
                    }
                }
            } else {
            // ==================== NORMAL TAB 1: DIRECTOR CONTROLS ====================
            self.queue_focus = QueueInputFocus::None;
            while get_char_pressed().is_some() {}
            ctx.draw_section_label(ui, ix, y + 8.0, "连接与 WebLive", "");
            y += 25.0;

            ctx.draw_card(
                ui,
                ix,
                y,
                iw,
                54.0,
                Color::from_rgba(12, 17, 28, 165),
                Color::from_rgba(255, 255, 255, 20),
            );
            if let Some(peer) = get_connected_peer() {
                ui.fill_circle(
                    ctx.ux(ix + 14.0),
                    ctx.uy(y + 17.0),
                    ctx.us(3.6),
                    Color::from_rgba(84, 238, 156, 248),
                );
                ui.text(format!("已连接平板  {peer}"))
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 17.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.5))
                    .color(Color::from_rgba(122, 244, 174, 248))
                    .draw_using(&BOLD_FONT);

                let sub = match (get_peer_status(), get_peer_status_tag()) {
                    (Some(s), Some(t)) if !s.trim().is_empty() => format!("{s}  {t}"),
                    (Some(s), None) if !s.trim().is_empty() => s,
                    _ => "实时镜像就绪".to_string(),
                };
                ui.text(sub)
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 38.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us(iw - 34.0))
                    .size(ctx.tsz(11.5))
                    .color(Color::from_rgba(186, 202, 224, 230))
                    .draw();
            } else {
                ui.fill_circle(
                    ctx.ux(ix + 14.0),
                    ctx.uy(y + 17.0),
                    ctx.us(3.6),
                    Color::from_rgba(255, 210, 96, 245),
                );
                ui.text("等待设备连接")
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 17.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.5))
                    .color(Color::from_rgba(255, 218, 120, 245))
                    .draw_using(&BOLD_FONT);
                ui.text(format!("本机局域网 IP: {}", self.lan_ip))
                    .pos(ctx.ux(ix + 25.0), ctx.uy(y + 38.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(11.5))
                    .color(Color::from_rgba(156, 172, 196, 220))
                    .draw();
            }
            y += 60.0;

            let web_url = format!("http://{}:{}", self.lan_ip, crate::weblive::WEBLIVE_PORT);
            if ctx.draw_button(
                ui,
                ix,
                y,
                iw,
                27.0,
                &format!("WebLive: {web_url}"),
                false,
                false,
                11.5,
            ) {
                copy_text_to_clipboard(&web_url);
                push_director_toast(format!("已复制 WebLive 地址: {web_url}"), ToastKind::Ok);
            }
            y += 38.0;

            // Offload & render toggles
            ctx.draw_section_label(ui, ix, y + 8.0, "渲染与卸载", "");
            y += 25.0;

            let sh = host_shader_enabled();
            let sh_lbl = if sh { "屏元着色器: 开" } else { "屏元着色器: 关" };
            if ctx.draw_button(ui, ix, y, iw, 30.0, sh_lbl, sh, false, 12.0) {
                send_or_execute_studio_command(StudioCommand::ToggleHostShader);
            }
            y += 36.0;

            let ao = host_audio_offload();
            let ao_lbl = if ao { "音频卸载: 开" } else { "音频卸载: 关" };
            if ctx.draw_button(ui, ix, y, iw, 30.0, ao_lbl, ao, false, 12.0) {
                send_or_execute_studio_command(StudioCommand::ToggleHostAudioOffload);
            }
            y += 36.0;

            let rp_mode = crate::mirror::host_respack_mode();
            let rp_lbl = format!("打击动效: {}", crate::mirror::host_respack_mode_label(rp_mode));
            if ctx.draw_button(ui, ix, y, iw, 30.0, &rp_lbl, rp_mode == 0, false, 12.0) {
                send_or_execute_studio_command(StudioCommand::CycleHostRespackMode);
            }
            y += 40.0;

            // Audio output device & volume controls (supports hover scroll wheel & click-to-mute!)
            ctx.draw_section_label(ui, ix, y + 8.0, "音频输出", "");
            if ctx.draw_button(ui, ix + iw - 48.0, y - 3.0, 48.0, 22.0, "刷新", false, false, 11.0)
            {
                #[cfg(not(any(target_os = "android", target_env = "ohos", target_arch = "wasm32")))]
                {
                    self.audio_devices = list_output_audio_devices();
                }
                push_director_toast(
                    format!("已刷新输出设备（共 {} 个）", self.audio_devices.len()),
                    ToastKind::Info,
                );
            }
            y += 25.0;

            let prefs = get_host_audio_prefs();
            let dev_name = prefs.output_device.as_deref().unwrap_or("系统默认输出设备");
            if ctx.draw_button(ui, ix, y, 28.0, 28.0, "<", false, false, 13.0) {
                self.cycle_audio_device(-1);
            }
            ctx.draw_card(
                ui,
                ix + 32.0,
                y,
                iw - 64.0,
                28.0,
                Color::from_rgba(12, 17, 28, 165),
                Color::from_rgba(255, 255, 255, 18),
            );
            ui.text(dev_name)
                .pos(ctx.ux(ix + iw * 0.5), ctx.uy(y + 14.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(ctx.us(iw - 78.0))
                .size(ctx.tsz(11.5))
                .color(Color::from_rgba(176, 218, 252, 242))
                .draw();
            if ctx.draw_button(ui, ix + iw - 28.0, y, 28.0, 28.0, ">", false, false, 13.0) {
                self.cycle_audio_device(1);
            }
            y += 35.0;

            // Music Volume & SFX Volume steppers (hover scroll wheel ±5%, click value to mute/unmute)
            let wheel_y = self.effective_wheel_y();
            let draw_vol_row = |ui: &mut Ui, ry: f32, label: &str, val: f32| -> (f32, bool) {
                ui.text(label)
                    .pos(ctx.ux(ix + 2.0), ctx.uy(ry + 13.0))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.0))
                    .color(Color::from_rgba(210, 222, 240, 238))
                    .draw();
                let mut delta = 0.0f32;
                if ctx.draw_button(ui, ix + iw - 110.0, ry, 28.0, 26.0, "-", false, false, 14.0) {
                    delta -= 0.1;
                }
                let val_x = ix + iw - 80.0;
                let val_w = 50.0;
                let hov_val = ctx.hovered(val_x, ry, val_w, 26.0);
                if hov_val {
                    ui.fill_rect(ctx.rect(val_x, ry, val_w, 26.0), Color::from_rgba(255, 255, 255, 18));
                }
                let val_txt = if val <= 0.001 {
                    "静音".to_string()
                } else {
                    format!("{:.0}%", val * 100.0)
                };
                ui.text(val_txt)
                    .pos(ctx.ux(ix + iw - 55.0), ctx.uy(ry + 13.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(12.5))
                    .color(if val <= 0.001 {
                        Color::from_rgba(255, 148, 148, 240)
                    } else {
                        WHITE
                    })
                    .draw_using(&PGR_FONT);
                if ctx.draw_button(ui, ix + iw - 28.0, ry, 28.0, 26.0, "+", false, false, 14.0) {
                    delta += 0.1;
                }
                if ctx.hovered(ix, ry, iw, 26.0) && wheel_y.abs() > 0.1 {
                    delta += if wheel_y > 0.0 { 0.05 } else { -0.05 };
                }
                (delta, hov_val && ctx.clicked)
            };

            let (dm, mute_m) = draw_vol_row(ui, y, "音乐音量", prefs.music_volume);
            if mute_m {
                if prefs.music_volume > 0.001 {
                    self.saved_music_vol = prefs.music_volume;
                    set_host_audio_prefs(|p| p.music_volume = 0.0);
                } else {
                    let restore = self.saved_music_vol.clamp(0.1, 1.5);
                    set_host_audio_prefs(|p| p.music_volume = restore);
                }
            } else if dm.abs() > 1e-4 {
                set_host_audio_prefs(|p| {
                    p.music_volume = ((p.music_volume * 20.0).round() / 20.0 + dm).clamp(0.0, 1.5);
                });
            }
            y += 31.0;

            let (ds, mute_s) = draw_vol_row(ui, y, "打击音效", prefs.sfx_volume);
            if mute_s {
                if prefs.sfx_volume > 0.001 {
                    self.saved_sfx_vol = prefs.sfx_volume;
                    set_host_audio_prefs(|p| p.sfx_volume = 0.0);
                } else {
                    let restore = self.saved_sfx_vol.clamp(0.1, 1.5);
                    set_host_audio_prefs(|p| p.sfx_volume = restore);
                }
            } else if ds.abs() > 1e-4 {
                set_host_audio_prefs(|p| {
                    p.sfx_volume = ((p.sfx_volume * 20.0).round() / 20.0 + ds).clamp(0.0, 1.5);
                });
            }

            // Bottom Clear PLM action button (Offline Render now has its own dedicated tab)
            let off_y = (dy + dh - 44.0).max(y + 34.0);
            if off_y + 32.0 <= dy + dh - 6.0
                && ctx.draw_button(
                    ui,
                    ix,
                    off_y,
                    iw,
                    32.0,
                    "清空 PLM",
                    false,
                    false,
                    12.0,
                )
            {
                send_or_execute_studio_command(StudioCommand::ClearPlm);
            }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct LayoutCtx {
    win_w: f32,
    top: f32,
    dpi: f32,
    lw: f32,
    mx: f32,
    my: f32,
    clicked: bool,
}

impl LayoutCtx {
    #[inline]
    fn ux(&self, lx: f32) -> f32 {
        -1.0 + (lx * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    fn inv_ux(&self, ux_val: f32) -> f32 {
        ((ux_val + 1.0) * 0.5 * self.win_w) / self.dpi
    }
    #[inline]
    fn uy(&self, ly: f32) -> f32 {
        -self.top + (ly * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    fn us(&self, lv: f32) -> f32 {
        (lv * self.dpi) * (2.0 / self.win_w)
    }
    #[inline]
    fn rect(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> Rect {
        Rect::new(self.ux(lx), self.uy(ly), self.us(lw), self.us(lh))
    }
    #[inline]
    fn tsz(&self, px: f32) -> f32 {
        // Gentle +1.5px readability lift at 100% scaling so CJK strokes stay crisp & well-separated
        ((px + 1.5) * self.dpi) / (0.04 * self.win_w)
    }
    #[inline]
    fn hovered(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> bool {
        self.mx >= lx && self.mx < lx + lw && self.my >= ly && self.my < ly + lh
    }

    fn stroke_box(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, t: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, t), col);
        ui.fill_rect(self.rect(x, y + h - t, w, t), col);
        ui.fill_rect(self.rect(x, y + t, t, (h - t * 2.0).max(0.0)), col);
        ui.fill_rect(self.rect(x + w - t, y + t, t, (h - t * 2.0).max(0.0)), col);
    }

    fn draw_card(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, bg: Color, border: Color) {
        ui.fill_rect(self.rect(x, y, w, h), bg);
        self.stroke_box(ui, x, y, w, h, 1.0, border);
    }

    fn draw_diag_cross(&self, ui: &mut Ui, cx: f32, cy: f32, half: f32, thick: f32, col: Color) {
        let ht = thick * 0.5 * 0.7071;
        let seg = |x0: f32, y0: f32, x1: f32, y1: f32, nx: f32, ny: f32| {
            let mut b = ui.builder(col);
            b.add(self.ux(x0 - nx), self.uy(y0 - ny));
            b.add(self.ux(x0 + nx), self.uy(y0 + ny));
            b.add(self.ux(x1 + nx), self.uy(y1 + ny));
            b.add(self.ux(x1 - nx), self.uy(y1 - ny));
            b.triangle(0, 1, 2);
            b.triangle(0, 2, 3);
            b.commit();
        };
        seg(cx - half, cy - half, cx + half, cy + half, -ht, ht);
        seg(cx + half, cy - half, cx - half, cy + half, ht, ht);
    }

    fn draw_section_label(&self, ui: &mut Ui, x: f32, cy: f32, title: &str, right_tag: &str) {
        ui.fill_rect(self.rect(x, cy - 6.5, 2.8, 13.0), StudioTheme::ACCENT);
        ui.text(title)
            .pos(self.ux(x + 10.0), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(12.6))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        if !right_tag.is_empty() {
            ui.text(right_tag)
                .pos(self.ux(self.lw - 28.0), self.uy(cy))
                .anchor(1.0, 0.5)
                .no_baseline()
                .size(self.tsz(10.5))
                .color(StudioTheme::TEXT_MUTED)
                .draw_using(&CODE_FONT);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        active: bool,
        primary_emerald: bool,
        font_px: f32,
    ) -> bool {
        let hov = self.hovered(x, y, w, h);
        let (bg, border, txt_col) = if primary_emerald {
            (
                if hov {
                    StudioTheme::EMERALD_FILL_HOVER
                } else {
                    StudioTheme::EMERALD_FILL
                },
                Color::new(0.36, 0.92, 0.68, 0.68),
                WHITE,
            )
        } else if active {
            (
                if hov {
                    Color::new(0.11, 0.38, 0.62, 0.85)
                } else {
                    Color::new(0.09, 0.31, 0.52, 0.78)
                },
                Color::new(0.32, 0.76, 0.98, 0.68),
                StudioTheme::TEXT_PRIMARY,
            )
        } else {
            (
                if hov {
                    Color::new(0.11, 0.15, 0.22, 0.96)
                } else {
                    Color::new(0.075, 0.102, 0.154, 0.92)
                },
                if hov {
                    StudioTheme::BORDER_STRONG
                } else {
                    StudioTheme::BORDER_DEFAULT
                },
                StudioTheme::TEXT_PRIMARY,
            )
        };
        self.draw_card(ui, x, y, w, h, bg, border);
        ui.fill_rect(
            self.rect(x + 1.0, y + 1.0, (w - 2.0).max(0.0), 1.0),
            Color::new(1.0, 1.0, 1.0, 0.06),
        );
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(y + h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(self.us((w - 14.0).max(10.0)))
            .size(self.tsz(font_px))
            .color(txt_col);
        if primary_emerald || active {
            tb.draw_using(&BOLD_FONT);
        } else {
            tb.draw();
        }
        hov && self.clicked
    }
}
