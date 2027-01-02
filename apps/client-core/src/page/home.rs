prpr_l10n::tl_file!("home");

use super::{LibraryPage, NextPage, Page, ResPackPage, SFader, SettingsPage, SharedState};
use crate::{dir, get_data, icons::Icons, threed::ThreeD};
use ::rand::{random, thread_rng, Rng};
use anyhow::Result;
use image::DynamicImage;
use inputbox::InputBox;
use macroquad::prelude::*;
use prpr::{
    config::JudgeMode,
    core::{BOLD_FONT, PGR_FONT},
    ext::{poll_future, semi_black, semi_white, LocalTask, RectExt, SafeTexture, ScaleType},
    fs,
    info::ChartInfo,
    scene::{request_input, return_input, show_error, show_message, take_input, GameMode, LoadingScene, NextScene},
    task::Task,
    ui::{button_hit, button_hit_large, clip_rounded_rect, DRectButton, Dialog, Ui},
};
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tap::Tap;
use tracing::warn;

const BOARD_SWITCH_TIME: f32 = 4.;
const BOARD_TRANSIT_TIME: f32 = 1.2;
const TOURNAMENT_TAP_COUNT: u8 = 9;
const TOURNAMENT_TAP_WINDOW: f32 = 2.5;

pub struct HomePage {
    icons: Arc<Icons>,

    btn_play: DRectButton,
    btn_respack: DRectButton,
    btn_settings: DRectButton,

    next_page: Option<NextPage>,

    need_back: bool,
    sf: SFader,

    board_task: Option<Task<Result<Option<DynamicImage>>>>,
    board_last_time: f32,
    board_last: Option<String>,
    board_tex_last: Option<SafeTexture>,
    board_tex: Option<SafeTexture>,
    board_dir: bool,

    btn_play_3d: ThreeD,
    btn_other_3d: ThreeD,

    tournament_tap_count: u8,
    tournament_last_tap_t: f32,
    tournament_exit_confirmed: Arc<AtomicBool>,
    tournament_load_task: LocalTask<Result<LoadingScene>>,
    normal_left_hold: Option<(u64, Vec2, f32)>,
    bp_selected_key: Option<String>,
    bp_card_rects: Vec<(String, Rect)>,
    bp_cover_texs: std::collections::HashMap<String, SafeTexture>,
    bp_confirm_rect: Rect,
    bp_scroll: f32,
    bp_scroll_max: f32,
    bp_grid_rect: Rect,
    bp_touch_drag: Option<(u64, f32, f32, bool)>,
    tm_title_hold: Option<(u64, Vec2, f32)>,
}

impl HomePage {
    pub async fn new(icons: Arc<Icons>) -> Result<Self> {
        Ok(Self {
            icons,

            btn_play: DRectButton::new().with_delta(-0.01).no_sound(),
            btn_respack: DRectButton::new().with_elevation(0.002).no_sound(),
            btn_settings: DRectButton::new().with_radius(0.008).with_delta(-0.003).with_elevation(0.002),

            next_page: None,

            need_back: false,
            sf: SFader::new(),

            board_task: None,
            board_last_time: f32::NEG_INFINITY,
            board_last: None,
            board_tex_last: None,
            board_tex: None,
            board_dir: false,

            btn_play_3d: ThreeD::new(),
            btn_other_3d: ThreeD::new().tap_mut(|it| {
                it.anchor = vec2(0.2, -0.2);
                it.angle = 0.14;
                it.sync();
            }),

            tournament_tap_count: 0,
            tournament_last_tap_t: -100.0,
            tournament_exit_confirmed: Arc::new(AtomicBool::new(false)),
            tournament_load_task: None,
            normal_left_hold: None,
            bp_selected_key: None,
            bp_card_rects: Vec::new(),
            bp_cover_texs: std::collections::HashMap::new(),
            bp_confirm_rect: Rect::default(),
            bp_scroll: 0.0,
            bp_scroll_max: 0.0,
            bp_grid_rect: Rect::default(),
            bp_touch_drag: None,
            tm_title_hold: None,
        })
    }

    fn render_hero(&self, ui: &mut Ui, s: &mut SharedState) {
        s.render_fader(ui, |ui| {
            let cx = -0.50;
            let cy = -0.02;

            // App icon
            let icon_sz = 0.22;
            let ir = Rect::new(cx - icon_sz / 2., cy - 0.26, icon_sz, icon_sz);
            ui.fill_path(&ir.rounded(0.028), (*self.icons.icon, ir));

            // "PhiLive" title
            let title_y = ir.bottom() + 0.085;
            let title_r = ui
                .text("PhiLive")
                .pos(cx, title_y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(0.95)
                .color(WHITE)
                .draw_using(&BOLD_FONT);

            // Version line
            let ver_y = title_r.bottom() + 0.045;
            ui.text(env!("VERSION_STRING"))
                .pos(cx, ver_y)
                .anchor(0.5, 0.)
                .size(0.36)
                .color(semi_white(0.72))
                .draw();

            // Active judge mode badge
            let judge_label = match get_data().config.judge_mode {
                JudgeMode::Default => prpr::stl!("judge-default"),
                JudgeMode::Enhanced => prpr::stl!("judge-enhanced"),
                JudgeMode::Challenge => prpr::stl!("judge-challenge"),
            };
            let badge_y = ver_y + 0.062;
            let mut jt = ui
                .text(judge_label)
                .pos(cx, badge_y)
                .anchor(0.5, 0.)
                .size(0.36)
                .color(Color::from_rgba(140, 215, 255, 235));
            let jr = jt.measure().nonuniform_feather(0.028, 0.012);
            jt.ui.fill_path(&jr.rounded(0.008), semi_black(0.38));
            jt.draw();
        });
    }

    fn render_tournament_ready(&mut self, ui: &mut Ui, _s: &mut SharedState) {
        let sync_opt = prpr::tournament::get_client_sync_state();
        let has_pool = sync_opt.as_ref().is_some_and(|st| !st.pool.is_empty());

        if !has_pool {
            self.bp_card_rects.clear();
            self.bp_confirm_rect = Rect::default();
            use prpr::winui::WinUiTheme;
            let top = ui.top;
            ui.fill_rect(ui.screen_rect(), WinUiTheme::MICA_BASE);

            // Unified Top Bar (matching Ban/Pick Console)
            let top_y = -top + 0.068;
            ui.text("PhiLive")
                .pos(-0.92, top_y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.52)
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);

            if let Some(ref st) = sync_opt {
                if prpr::mirror::get_connected_peer().is_some() {
                    let seat = (b'A' + (st.my_slot % 26)) as char;
                    let me_lbl = match (st.my_name.trim().is_empty(), st.my_team) {
                        (true, 0) => prpr::stl!("fmt-seat", "seat" => seat),
                        (true, tm) => prpr::stl!("fmt-seat-named", "seat" => seat, "name" => prpr::tournament::team_label(tm)),
                        (false, 0) => format!("{seat} · {}", st.my_name),
                        (false, tm) => format!("{seat} · {} · {}", st.my_name, prpr::tournament::team_label(tm)),
                    };
                    let me_col = match st.my_team {
                        1 => Color::from_rgba(255, 138, 152, 250),
                        2 => Color::from_rgba(122, 204, 255, 250),
                        _ => WinUiTheme::ACCENT_TEXT,
                    };
                    ui.text(me_lbl)
                        .pos(0.92, top_y)
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .max_width(0.55)
                        .size(0.36)
                        .color(me_col)
                        .draw_using(&BOLD_FONT);
                }
            }

            // Centered WinUI 3 Dark Ready Card
            let (conn_text, conn_col, conn_bg) = if let Some(peer) = prpr::mirror::get_connected_peer() {
                (
                    prpr::stl!("fmt-connected-peer", "peer" => peer),
                    WinUiTheme::SUCCESS,
                    Color::new(0.10, 0.24, 0.18, 0.92),
                )
            } else if let Some(target) = prpr::mirror::tablet_tournament_host() {
                (
                    prpr::stl!("fmt-connecting-peer", "peer" => target),
                    WinUiTheme::AMBER,
                    Color::new(0.24, 0.20, 0.10, 0.92),
                )
            } else {
                (
                    prpr::stl!("searching-for-host").to_string(),
                    WinUiTheme::AMBER,
                    Color::new(0.24, 0.20, 0.10, 0.92),
                )
            };

            let status_opt = prpr::mirror::tablet_tournament_status();
            let card_w = 1.24_f32;
            let card_h = if status_opt.is_some() { 0.44_f32 } else { 0.34_f32 };
            let card_r = Rect::new(-card_w * 0.5, -card_h * 0.5, card_w, card_h);
            let card_path = card_r.rounded(0.020);
            ui.fill_path(&card_path, WinUiTheme::LAYER_DEFAULT);
            ui.stroke_path(&card_path, 0.0028, WinUiTheme::STROKE_SURFACE);

            // Title inside card
            ui.text(prpr::stl!("philive-tournament"))
                .pos(0.0, card_r.y + 0.088)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(0.66)
                .color(WinUiTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);

            // Connection Status InfoBar (WinUI 3 Rounded InfoBar)
            let info_w = card_w - 0.12;
            let info_h = 0.082_f32;
            let info_r = Rect::new(-info_w * 0.5, card_r.y + 0.168, info_w, info_h);
            let info_path = info_r.rounded(0.014);
            ui.fill_path(&info_path, conn_bg);
            ui.stroke_path(&info_path, 0.0022, WinUiTheme::STROKE_SURFACE);
            ui.fill_path(
                &Rect::new(info_r.x + 0.012, info_r.y + 0.016, 0.007, info_r.h - 0.032).rounded(0.0035),
                conn_col,
            );
            ui.text(conn_text)
                .pos(info_r.x + 0.034, info_r.center().y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(info_w - 0.06)
                .size(0.36)
                .color(conn_col)
                .draw_using(&BOLD_FONT);

            // Optional Tournament Status InfoBar
            if let Some(status) = status_opt {
                let is_warn = status.starts_with("主机");
                let st_col = if is_warn { WinUiTheme::AMBER } else { WinUiTheme::ACCENT_TEXT };
                let st_bg = if is_warn {
                    Color::new(0.24, 0.20, 0.10, 0.92)
                } else {
                    WinUiTheme::LAYER_ELEVATED
                };
                let st_r = Rect::new(-info_w * 0.5, info_r.bottom() + 0.022, info_w, 0.076);
                let st_path = st_r.rounded(0.014);
                ui.fill_path(&st_path, st_bg);
                ui.stroke_path(&st_path, 0.0022, WinUiTheme::STROKE_SURFACE);
                ui.fill_path(
                    &Rect::new(st_r.x + 0.012, st_r.y + 0.015, 0.007, st_r.h - 0.030).rounded(0.0035),
                    st_col,
                );
                ui.text(status)
                    .pos(st_r.x + 0.034, st_r.center().y)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(info_w - 0.06)
                    .size(0.33)
                    .color(st_col)
                    .draw();
            }
            return;
        }

        // ==================== COLLABORATIVE CLIENT BAN / PICK CONSOLE ====================
        let st = sync_opt.unwrap();
        let top = ui.top;
        let my_turn = st.is_my_turn();

        // Decode newly synced cover thumbnails once into GPU textures
        for item in &st.pool {
            if !item.cover_jpeg_b64.is_empty() && !self.bp_cover_texs.contains_key(&item.chart_key) {
                use base64::Engine as _;
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&item.cover_jpeg_b64) {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        let tex = Texture2D::from_rgba8(
                            rgba.width() as u16,
                            rgba.height() as u16,
                            rgba.as_raw(),
                        );
                        tex.set_filter(FilterMode::Linear);
                        self.bp_cover_texs.insert(item.chart_key.clone(), SafeTexture::from(tex));
                    }
                }
            }
        }

        // WinUI 3 Dark Mica backdrop for Tournament Client UI
        use prpr::winui::WinUiTheme;
        ui.fill_rect(ui.screen_rect(), WinUiTheme::MICA_BASE);

        // Top Bar: Title (left 9-tap exit / long-press IP) | Series Scoreboard (center) | My Identity (right)
        let top_y = -top + 0.068;
        ui.text("PhiLive")
            .pos(-0.92, top_y)
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(0.52)
            .color(WHITE)
            .draw_using(&BOLD_FONT);

        if st.is_bo {
            let score_txt = format!(
                "{}   {}  {} : {}  {}",
                st.format_label, st.red_name, st.red_wins, st.blue_wins, st.blue_name
            );
            ui.text(score_txt)
                .pos(0.0, top_y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(0.44)
                .color(Color::from_rgba(255, 234, 156, 250))
                .draw_using(&BOLD_FONT);
        } else {
            ui.text(&st.format_label)
                .pos(0.0, top_y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(0.42)
                .color(Color::from_rgba(162, 218, 255, 245))
                .draw_using(&BOLD_FONT);
        }

        let seat = (b'A' + (st.my_slot % 26)) as char;
        let me_lbl = match (st.my_name.trim().is_empty(), st.my_team) {
            (true, 0) => prpr::stl!("fmt-seat", "seat" => seat),
            (true, tm) => prpr::stl!("fmt-seat-named", "seat" => seat, "name" => prpr::tournament::team_label(tm)),
            (false, 0) => format!("{seat} · {}", st.my_name),
            (false, tm) => format!("{seat} · {} · {}", st.my_name, prpr::tournament::team_label(tm)),
        };
        let me_col = match st.my_team {
            1 => Color::from_rgba(255, 138, 152, 250),
            2 => Color::from_rgba(122, 204, 255, 250),
            _ => Color::from_rgba(182, 224, 255, 245),
        };
        ui.text(me_lbl)
            .pos(0.92, top_y)
            .anchor(1.0, 0.5)
            .no_baseline()
            .max_width(0.55)
            .size(0.36)
            .color(me_col)
            .draw_using(&BOLD_FONT);

        // Turn Status Banner (WinUI 3 Rounded InfoBar)
        let banner_r = Rect::new(-0.92, -top + 0.122, 1.84, 0.074);
        let (banner_txt, banner_col, banner_bg) = if let Some(status) = prpr::mirror::tablet_tournament_status()
            .filter(|s| s.starts_with("接收") || s.starts_with("主机"))
        {
            (status, WinUiTheme::AMBER, Color::new(0.24, 0.20, 0.10, 0.94))
        } else if my_turn {
            if st.turn_is_pick {
                (
                    prpr::stl!("your-turn-pick").to_string(),
                    WinUiTheme::SUCCESS,
                    Color::new(0.10, 0.24, 0.18, 0.94),
                )
            } else {
                (
                    prpr::stl!("your-turn-ban").to_string(),
                    WinUiTheme::CRITICAL,
                    Color::new(0.28, 0.11, 0.14, 0.94),
                )
            }
        } else if st.turn_active {
            let who = if let Some(sl) = st.turn_slot {
                prpr::stl!("fmt-seat", "seat" => (b'A' + (sl % 26)) as char)
            } else if st.turn_team == 1 {
                st.red_name.clone()
            } else if st.turn_team == 2 {
                st.blue_name.clone()
            } else {
                prpr::stl!("player-2").to_string()
            };
            let act = if st.turn_is_pick { prpr::stl!("pick") } else { prpr::stl!("ban-2") };
            (
                prpr::stl!("fmt-waiting-actor", "who" => who, "action" => act),
                WinUiTheme::TEXT_SECONDARY,
                WinUiTheme::LAYER_DEFAULT,
            )
        } else if let Some(ref pk) = st.picked_key {
            let p_name = st
                .pool
                .iter()
                .find(|p| &p.chart_key == pk)
                .map(|p| format!("[{}] {}", p.tag, p.title))
                .unwrap_or_default();
            (
                prpr::stl!("fmt-selected-chart", "title" => p_name),
                WinUiTheme::ACCENT_TEXT,
                WinUiTheme::LAYER_ELEVATED,
            )
        } else {
            (
                prpr::stl!("waiting-for-referee-to-start-draft").to_string(),
                WinUiTheme::TEXT_TERTIARY,
                WinUiTheme::LAYER_DEFAULT,
            )
        };
        let banner_path = banner_r.rounded(0.014);
        ui.fill_path(&banner_path, banner_bg);
        ui.stroke_path(&banner_path, 0.0025, WinUiTheme::STROKE_SURFACE);
        ui.fill_path(
            &Rect::new(banner_r.x + 0.010, banner_r.y + 0.014, 0.007, banner_r.h - 0.028).rounded(0.0035),
            banner_col,
        );
        ui.text(banner_txt)
            .pos(banner_r.x + 0.030, banner_r.center().y)
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(1.52)
            .size(0.35)
            .color(banner_col)
            .draw_using(&BOLD_FONT);
        ui.text(prpr::stl!("fmt-pool-total", "count" => st.pool.len()))
            .pos(banner_r.right() - 0.024, banner_r.center().y)
            .anchor(1.0, 0.5)
            .no_baseline()
            .size(0.28)
            .color(WinUiTheme::TEXT_SECONDARY)
            .draw();

        // Smooth Vertical Scrollable 3-Column Map Pool Grid with Cover Art & Metadata
        // When it's not our turn, there is no bottom confirm button — extend grid all the way down!
        let grid_top = banner_r.bottom() + 0.020;
        let foot_h = if my_turn { 0.115 } else { 0.0 };
        let grid_bot = top - foot_h - 0.020;
        let grid_h = (grid_bot - grid_top).max(0.20);
        let cols = 3usize;
        let vis_rows = 3usize;
        let gap_x = 0.020;
        let gap_y = 0.018;
        let total_rows = st.pool.len().div_ceil(cols).max(1);
        let card_h = ((grid_h - gap_y * (vis_rows as f32 - 1.0)) / vis_rows as f32).max(0.14);
        let total_content_h = total_rows as f32 * card_h + (total_rows.saturating_sub(1)) as f32 * gap_y;
        self.bp_scroll_max = (total_content_h - grid_h).max(0.0);

        // Mouse wheel scrolling on desktop PLC
        let (_, wy) = mouse_wheel();
        if wy.abs() > 0.001 && self.bp_scroll_max > 0.001 {
            let step = if wy.abs() > 4.0 { -wy * 0.0018 } else { -wy * 0.08 };
            self.bp_scroll = (self.bp_scroll + step).clamp(0.0, self.bp_scroll_max);
        }
        self.bp_scroll = self.bp_scroll.clamp(0.0, self.bp_scroll_max);

        let sb_space = if self.bp_scroll_max > 0.001 { 0.018 } else { 0.0 };
        let grid_w = 1.84 - sb_space;
        let card_w = (grid_w - gap_x * (cols as f32 - 1.0)) / cols as f32;
        let clip_top = banner_r.bottom() + 0.002;
        let clip_bot = top - foot_h - 0.004;
        let grid_rect = Rect::new(-0.92, clip_top, 1.84, (clip_bot - clip_top).max(grid_h));
        self.bp_grid_rect = ui.rect_to_global(grid_rect);

        if self
            .bp_selected_key
            .as_ref()
            .is_some_and(|k| !st.pool.iter().any(|p| &p.chart_key == k))
        {
            self.bp_selected_key = None;
        }

        self.bp_card_rects.clear();
        ui.scissor(grid_rect, |ui| {
            for (i, item) in st.pool.iter().enumerate() {
                let c = i % cols;
                let r = i / cols;
                let cx = -0.92 + c as f32 * (card_w + gap_x);
                let cy = grid_top + r as f32 * (card_h + gap_y) - self.bp_scroll;
                if cy + card_h < clip_top - 0.01 || cy > clip_bot + 0.01 {
                    continue;
                }
                let cr = Rect::new(cx, cy, card_w, card_h);
                // Clip hitbox to visible grid viewport so partially-clipped cards can't be tapped outside
                let vis_top = cy.max(clip_top);
                let vis_bot = (cy + card_h).min(clip_bot);
                if vis_bot > vis_top {
                    self.bp_card_rects.push((
                        item.chart_key.clone(),
                        ui.rect_to_global(Rect::new(cx, vis_top, card_w, vis_bot - vis_top)),
                    ));
                }

                let is_sel = self.bp_selected_key.as_deref() == Some(item.chart_key.as_str());
                let is_dim = item.status_code == 1 || item.status_code == 3;
                let (veil_col, rim_col, status_opt) = match item.status_code {
                    1 => (
                        Color::new(0.11, 0.07, 0.08, 0.84),
                        WinUiTheme::ROSE,
                        Some((format!("BAN · {}", item.status_by), WinUiTheme::CRITICAL)),
                    ),
                    2 => (
                        Color::new(0.08, 0.16, 0.14, 0.72),
                        WinUiTheme::SUCCESS,
                        Some((format!("PICK · {}", item.status_by), WinUiTheme::SUCCESS)),
                    ),
                    3 => (
                        Color::new(0.08, 0.08, 0.09, 0.84),
                        WinUiTheme::STROKE_CTRL,
                        Some((prpr::stl!("played").to_string(), WinUiTheme::TEXT_TERTIARY)),
                    ),
                    _ if is_sel => (
                        Color::new(0.09, 0.16, 0.22, 0.64),
                        WinUiTheme::ACCENT,
                        Some((prpr::stl!("picked").to_string(), WinUiTheme::ACCENT_TEXT)),
                    ),
                    _ => (
                        Color::new(0.11, 0.11, 0.12, 0.72),
                        WinUiTheme::STROKE_CARD,
                        None,
                    ),
                };

                // WinUI 3 Rounded Card with clipped cover artwork + Fluent dark scrim
                let cpath = cr.rounded(0.016);
                ui.fill_path(&cpath, WinUiTheme::CARD_SOLID);
                if let Some(tex) = self.bp_cover_texs.get(&item.chart_key) {
                    let tint = if is_dim {
                        Color::from_rgba(145, 145, 155, 255)
                    } else {
                        WHITE
                    };
                    ui.fill_path(&cpath, (**tex, cr, ScaleType::CropCenter, tint));
                }
                ui.fill_path(&cpath, veil_col);
                ui.stroke_path(
                    &cpath,
                    if is_sel || item.status_code == 2 { 0.0045 } else { 0.0022 },
                    rim_col,
                );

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
                let tag_r = Rect::new(cr.x + 0.020, cr.y + 0.015, 0.090, 0.040);
                ui.fill_path(&tag_r.rounded(0.008), tag_col);
                ui.text(&item.tag)
                    .pos(tag_r.center().x, tag_r.center().y)
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(0.25)
                    .color(WHITE)
                    .draw_using(&PGR_FONT);

                ui.text(format!("{} ({:.1})", item.level, item.difficulty))
                    .pos(tag_r.right() + 0.012, tag_r.center().y)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(0.24)
                    .color(Color::from_rgba(218, 232, 250, if is_dim { 155 } else { 242 }))
                    .draw_using(&PGR_FONT);

                if let Some((st_lbl, st_col)) = status_opt {
                    ui.text(st_lbl)
                        .pos(cr.right() - 0.016, tag_r.center().y)
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .max_width(card_w * 0.44)
                        .size(0.23)
                        .color(st_col)
                        .draw_using(&BOLD_FONT);
                }

                ui.text(&item.title)
                    .pos(cr.x + 0.020, cr.y + cr.h * 0.48)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(card_w - 0.036)
                    .size(0.35)
                    .color(if is_dim {
                        Color::from_rgba(168, 178, 196, 200)
                    } else {
                        WHITE
                    })
                    .draw_using(&BOLD_FONT);

                let author_line = if !item.charter.trim().is_empty() {
                    format!("{}  /  {}", item.composer, item.charter)
                } else {
                    item.composer.clone()
                };
                ui.text(author_line)
                    .pos(cr.x + 0.020, cr.y + cr.h * 0.69)
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(card_w - 0.036)
                    .size(0.22)
                    .color(Color::from_rgba(196, 212, 234, if is_dim { 140 } else { 225 }))
                    .draw();

                let meta_line = if item.total_notes > 0 || item.track_length > 1.0 {
                    let secs = item.track_length.round() as u32;
                    let dur = format!("{}:{:02}", secs / 60, secs % 60);
                    if item.total_notes > 0 {
                        format!(
                            "{} Notes · {} · {:.1}/{} NPS",
                            item.total_notes, dur, item.avg_nps, item.peak_nps
                        )
                    } else {
                        dur
                    }
                } else {
                    String::new()
                };
                if !meta_line.is_empty() {
                    ui.text(meta_line)
                        .pos(cr.x + 0.020, cr.bottom() - 0.022)
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .max_width(card_w - 0.036)
                        .size(0.21)
                        .color(Color::from_rgba(142, 212, 250, if is_dim { 130 } else { 225 }))
                        .draw_using(&PGR_FONT);
                }
            }
            prpr::winui::draw_rect_scroll_fades(
                ui,
                grid_rect,
                self.bp_scroll,
                self.bp_scroll_max,
                0.055,
                WinUiTheme::MICA_BASE,
            );
        });

        // Slim vertical scrollbar indicator on right edge of scrollable grid
        if self.bp_scroll_max > 0.001 {
            let track_x = 0.92 - 0.009;
            let thumb_h = ((grid_h / total_content_h.max(0.01)) * grid_h).clamp(0.06, grid_h);
            let frac = (self.bp_scroll / self.bp_scroll_max).clamp(0.0, 1.0);
            let thumb_y = grid_top + frac * (grid_h - thumb_h);
            ui.fill_path(
                &Rect::new(track_x, thumb_y, 0.007, thumb_h).rounded(0.0035),
                Color::new(1.0, 1.0, 1.0, 0.36),
            );
        }

        // Bottom Bar: Confirm Button (right)
        let foot_y = top - foot_h + 0.012;

        let confirm_r = Rect::new(0.18, foot_y, 0.74, 0.086);
        let sel_item = self
            .bp_selected_key
            .as_deref()
            .and_then(|k| st.pool.iter().find(|p| p.chart_key == k));
        let can_submit = my_turn
            && sel_item.is_some_and(|p| p.status_code == 0 && (st.turn_is_pick || !p.tag.eq_ignore_ascii_case("TB")));
        if can_submit {
            let p = sel_item.unwrap();
            self.bp_confirm_rect = ui.rect_to_global(confirm_r);
            let (btn_bg, btn_txt, txt_col) = if st.turn_is_pick {
                (
                    WinUiTheme::ACCENT_FILL,
                    prpr::stl!("fmt-confirm-pick", "tag" => &p.tag, "title" => &p.title),
                    WinUiTheme::ACCENT_TEXT_ON_FILL,
                )
            } else {
                (
                    Color::new(0.80, 0.22, 0.28, 0.96),
                    prpr::stl!("fmt-confirm-ban", "tag" => &p.tag, "title" => &p.title),
                    WHITE,
                )
            };
            let bpath = confirm_r.rounded(0.012);
            ui.fill_path(&bpath, btn_bg);
            ui.stroke_path(&bpath, 0.002, Color::new(1.0, 1.0, 1.0, 0.16));
            ui.text(btn_txt)
                .pos(confirm_r.center().x, confirm_r.center().y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .max_width(confirm_r.w - 0.032)
                .size(0.33)
                .color(txt_col)
                .draw_using(&BOLD_FONT);
        } else {
            self.bp_confirm_rect = Rect::default();
            if my_turn {
                let bpath = confirm_r.rounded(0.012);
                ui.fill_path(&bpath, WinUiTheme::CTRL_DISABLED);
                ui.stroke_path(&bpath, 0.002, WinUiTheme::STROKE_CTRL);
                ui.text(if st.turn_is_pick { prpr::stl!("select-a-chart-to-pick") } else { prpr::stl!("select-a-chart-to-ban") })
                    .pos(confirm_r.center().x, confirm_r.center().y)
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(0.31)
                    .color(WinUiTheme::TEXT_DISABLED)
                    .draw_using(&BOLD_FONT);
            }
        }
    }

    fn render_buttons(&mut self, ui: &mut Ui, s: &mut SharedState) {
        let t = s.t;

        let pad = 0.04;
        // play button
        let r = Rect::new(0., -0.33, 0.83, 0.45);
        let mat = self.btn_play_3d.now(ui, r, t);
        let top = ui.with_gl(mat, |ui| {
            s.render_fader(ui, |ui| {
                let top = r.bottom() + 0.02;
                let rad = self.btn_play.config.radius;
                self.btn_play.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, semi_black(0.4));
                    if let Some(cur) = &self.board_tex {
                        let p = (t - self.board_last_time) / BOARD_TRANSIT_TIME;
                        if p > 1. {
                            self.board_tex_last = None;
                            ui.fill_path(&path, (**cur, r));
                        } else if let Some(last) = &self.board_tex_last {
                            let (cur, last) = if self.board_dir { (last, cur) } else { (cur, last) };
                            let p = 1. - (1. - p).powi(3);
                            let p = if self.board_dir { 1. - p } else { p };
                            clip_rounded_rect(ui, r, rad, |ui| {
                                let mut nr = r;
                                nr.h = r.h * (1. - p);
                                ui.fill_rect(nr, (**last, nr));

                                nr.h = r.h * p;
                                nr.y = r.bottom() - nr.h;
                                ui.fill_rect(nr, (**cur, nr));
                            });
                        } else {
                            ui.fill_path(&path, (**cur, r, ScaleType::CropCenter, semi_white(p)));
                        }
                    }
                    ui.fill_path(&path, (semi_black(0.7), (r.x, r.y), Color::default(), (r.x + 0.6, r.y)));
                    ui.text(tl!("play")).pos(r.x + pad, r.y + pad).draw();
                    let r = Rect::new(r.x + 0.02, r.bottom() - 0.18, 0.17, 0.17);
                    ui.fill_rect(r, (*self.icons.play, r, ScaleType::Fit, semi_white(0.6)));
                });
                top + 0.03
            })
        });

        let text_and_icon = |s: &mut SharedState, ui: &mut Ui, r: Rect, btn: &mut DRectButton, text, icon| {
            let ow = r.w;
            s.render_fader(ui, |ui| {
                btn.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, semi_black(0.4));
                    let ir = Rect::new(r.x + 0.02, r.bottom() - 0.08, 0.14, 0.14);
                    ui.text(text).pos(r.x + 0.026, r.y + 0.026).size(0.7 * r.w / ow).draw();
                    ui.fill_rect(
                        {
                            let mut ir = ir;
                            ir.h = ir.h.min(r.bottom() - ir.y);
                            ir
                        },
                        (icon, ir, ScaleType::Fit, semi_white(0.4)),
                    );
                });
            });
        };

        let mat = self.btn_other_3d.now(ui, Rect::new(0., top - 0.4, 0.83, 0.23), t);
        ui.with_gl(mat, |ui| {
            let r = Rect::new(0., top, 0.405, 0.23);
            text_and_icon(s, ui, r, &mut self.btn_respack, tl!("respack"), *self.icons.respack);

            let r = Rect::new(r.right() + 0.02, top, 0.405, 0.23);
            text_and_icon(s, ui, r, &mut self.btn_settings, prpr::stl!("settings").into(), *self.icons.settings);
        });
    }
}

impl Page for HomePage {
    fn label(&self) -> Cow<'static, str> {
        "".into()
    }

    fn enter(&mut self, s: &mut SharedState) -> Result<()> {
        prpr::mirror::send_status("");
        if self.need_back {
            self.sf.enter(s.t);
            self.need_back = false;
        }
        Ok(())
    }

    fn touch(&mut self, touch: &Touch, s: &mut SharedState) -> Result<bool> {
        if self.sf.transiting() || self.tournament_load_task.is_some() {
            return Ok(true);
        }
        let t = s.t;
        if prpr::mirror::tablet_tournament_mode() {
            let sync_opt = prpr::tournament::get_client_sync_state();
            let has_pool = sync_opt.as_ref().is_some_and(|st| !st.pool.is_empty());

            // Interactive Ban/Pick touches & smooth vertical scrolling when Map Pool is active
            if has_pool {
                let st = sync_opt.unwrap();
                match touch.phase {
                    TouchPhase::Started => {
                        if self.bp_confirm_rect.w > 0.0 && self.bp_confirm_rect.contains(touch.position) && st.is_my_turn() {
                            if let Some(key) = self.bp_selected_key.take() {
                                button_hit();
                                prpr::mirror::send_client_bp_select(key, st.turn_is_pick);
                                show_message(if st.turn_is_pick { prpr::stl!("pick-submitted") } else { prpr::stl!("ban-submitted") }).ok();
                            }
                            return Ok(true);
                        }
                        if self.bp_grid_rect.contains(touch.position) {
                            self.bp_touch_drag = Some((touch.id, touch.position.y, self.bp_scroll, false));
                            return Ok(true);
                        }
                    }
                    TouchPhase::Moved => {
                        if let Some((tid, start_y, start_scroll, ref mut moved)) = self.bp_touch_drag {
                            if tid == touch.id {
                                let dy = touch.position.y - start_y;
                                if dy.abs() > 0.018 {
                                    *moved = true;
                                }
                                if *moved {
                                    self.bp_scroll = (start_scroll - dy).clamp(0.0, self.bp_scroll_max);
                                }
                                return Ok(true);
                            }
                        }
                    }
                    TouchPhase::Ended => {
                        if let Some((tid, _, _, moved)) = self.bp_touch_drag {
                            if tid == touch.id {
                                self.bp_touch_drag = None;
                                if !moved {
                                    for (key, rect) in &self.bp_card_rects {
                                        if rect.contains(touch.position) {
                                            button_hit();
                                            if let Some(item) = st.pool.iter().find(|p| &p.chart_key == key) {
                                                if item.status_code != 0 {
                                                    show_message(prpr::stl!("chart-unavailable")).warn();
                                                } else if st.is_my_turn()
                                                    && !st.turn_is_pick
                                                    && item.tag.eq_ignore_ascii_case("TB")
                                                {
                                                    show_message(prpr::stl!("tiebreaker-cannot-be-banned")).warn();
                                                } else if self.bp_selected_key.as_deref() == Some(key.as_str())
                                                    && st.is_my_turn()
                                                {
                                                    // Second tap on already-selected available card submits immediately!
                                                    self.bp_selected_key = None;
                                                    prpr::mirror::send_client_bp_select(
                                                        key.clone(),
                                                        st.turn_is_pick,
                                                    );
                                                    show_message(if st.turn_is_pick {
                                                        prpr::stl!("pick-submitted")
                                                    } else {
                                                        prpr::stl!("ban-submitted")
                                                    })
                                                    .ok();
                                                } else {
                                                    self.bp_selected_key = Some(key.clone());
                                                }
                                            }
                                            break;
                                        }
                                    }
                                }
                                return Ok(true);
                            }
                        }
                    }
                    TouchPhase::Cancelled => {
                        if self.bp_touch_drag.is_some_and(|(tid, _, _, _)| tid == touch.id) {
                            self.bp_touch_drag = None;
                            return Ok(true);
                        }
                    }
                    _ => {}
                }
            }

            // 9-tap exit gesture + hidden 0.75s long-press on title area for manual IP
            let in_title_zone = if !has_pool {
                (-0.75..=0.75).contains(&touch.position.x) && (-0.25..=0.06).contains(&touch.position.y)
            } else {
                touch.position.x < -0.35 && touch.position.y < -0.36
            };
            let in_exit_zone = !has_pool || in_title_zone;
            match touch.phase {
                TouchPhase::Started => {
                    if in_title_zone {
                        self.tm_title_hold = Some((touch.id, touch.position, t));
                    }
                    if in_exit_zone {
                        if t - self.tournament_last_tap_t > TOURNAMENT_TAP_WINDOW {
                            self.tournament_tap_count = 0;
                        }
                        self.tournament_tap_count += 1;
                        self.tournament_last_tap_t = t;
                        if self.tournament_tap_count >= TOURNAMENT_TAP_COUNT {
                            self.tournament_tap_count = 0;
                            self.tm_title_hold = None;
                            let confirmed = Arc::clone(&self.tournament_exit_confirmed);
                            Dialog::plain(prpr::stl!("exit-tournament-mode"), prpr::stl!("are-you-sure-you-want-to-exit-tournament-mode"))
                                .buttons(vec![prpr::stl!("cancel").to_string(), prpr::stl!("exit").to_string()])
                                .listener(move |_dialog, id| {
                                    if id == 1 {
                                        confirmed.store(true, Ordering::SeqCst);
                                    }
                                    false
                                })
                                .show();
                        }
                    }
                }
                TouchPhase::Moved => {
                    if let Some((hid, start_pos, _)) = self.tm_title_hold {
                        if hid == touch.id && (touch.position - start_pos).length() > 0.06 {
                            self.tm_title_hold = None;
                        }
                    }
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    if self.tm_title_hold.is_some_and(|(hid, _, _)| hid == touch.id) {
                        self.tm_title_hold = None;
                    }
                }
                _ => {}
            }
            return Ok(true);
        }

        // Normal mode:
        // - Long-press (>= 0.75s) on the left area opens hidden Manual Server IP input
        // - 9 rapid taps on the left area enters Tournament Mode
        match touch.phase {
            TouchPhase::Started if touch.position.x < -0.05 => {
                self.normal_left_hold = Some((touch.id, touch.position, t));
                if t - self.tournament_last_tap_t > TOURNAMENT_TAP_WINDOW {
                    self.tournament_tap_count = 0;
                }
                self.tournament_tap_count += 1;
                self.tournament_last_tap_t = t;
                if self.tournament_tap_count >= TOURNAMENT_TAP_COUNT {
                    self.tournament_tap_count = 0;
                    self.normal_left_hold = None;
                    let saved_ip = prpr::mirror::tablet_tournament_host().unwrap_or_default();
                    prpr::mirror::enter_tablet_tournament_mode(saved_ip);
                    show_message(prpr::stl!("entered-tournament-mode")).ok();
                    return Ok(true);
                }
            }
            TouchPhase::Moved => {
                if let Some((hid, start_pos, _)) = self.normal_left_hold {
                    if hid == touch.id && (touch.position - start_pos).length() > 0.06 {
                        self.normal_left_hold = None;
                    }
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if self.normal_left_hold.is_some_and(|(hid, _, _)| hid == touch.id) {
                    self.normal_left_hold = None;
                }
            }
            _ => {}
        }

        self.btn_play_3d.touch(touch, t);
        if self.btn_play.touch(touch, t) {
            button_hit_large();
            self.next_page = Some(NextPage::Overlay(Box::new(LibraryPage::new(Arc::clone(&self.icons), s.icons.clone())?)));
            return Ok(true);
        }
        if self.btn_respack.touch(touch, t) {
            button_hit_large();
            self.next_page = Some(NextPage::Overlay(Box::new(ResPackPage::new(Arc::clone(&self.icons))?)));
            return Ok(true);
        }
        if self.btn_settings.touch(touch, t) {
            button_hit_large();
            self.next_page = Some(NextPage::Overlay(Box::new(SettingsPage::new(self.icons.icon.clone(), self.icons.lang.clone()))));
            return Ok(true);
        }
        Ok(false)
    }

    fn update(&mut self, s: &mut SharedState) -> Result<()> {
        let t = s.t;
        if self.tournament_exit_confirmed.swap(false, Ordering::SeqCst) {
            prpr::mirror::exit_tablet_tournament_mode();
            show_message(prpr::stl!("exited-tournament-mode")).ok();
        }
        if prpr::mirror::tablet_tournament_mode() {
            if let Some((_, _, start_t)) = self.tm_title_hold {
                if t - start_t >= 0.75 {
                    self.tm_title_hold = None;
                    self.tournament_tap_count = 0;
                    let def_ip = prpr::mirror::tablet_tournament_host().unwrap_or_default();
                    request_input(
                        "tournament_ip",
                        InputBox::new()
                            .title(prpr::stl!("tournament-host-ip"))
                            .prompt(prpr::stl!("leave-blank-for-auto-discovery"))
                            .default_text(&def_ip),
                    );
                }
            }
        } else if let Some((_, _, start_t)) = self.normal_left_hold {
            if t - start_t >= 0.75 {
                self.normal_left_hold = None;
                self.tournament_tap_count = 0;
                let cur = prpr::mirror::get_normal_manual_host().unwrap_or_default();
                request_input(
                    "normal_manual_ip",
                    InputBox::new()
                        .title(prpr::stl!("host-ip"))
                        .prompt(prpr::stl!("leave-blank-for-auto-discovery"))
                        .default_text(&cur),
                );
            }
        }
        if let Some((id, text)) = take_input() {
            if id == "tournament_ip" {
                let ip = text.trim().to_string();
                if let Ok(root) = dir::root() {
                    let save_p = std::path::Path::new(&root).join("tournament_manual_ip.txt");
                    if ip.is_empty() {
                        let _ = std::fs::remove_file(&save_p);
                    } else {
                        let _ = std::fs::write(&save_p, &ip);
                    }
                }
                prpr::mirror::enter_tablet_tournament_mode(ip.clone());
                if ip.is_empty() {
                    show_message(prpr::stl!("auto-discovery-restored")).ok();
                } else {
                    show_message(prpr::stl!("fmt-host-ip", "ip" => ip)).ok();
                }
            } else if id == "normal_manual_ip" {
                let ip = text.trim().to_string();
                if let Ok(root) = dir::root() {
                    let save_p = std::path::Path::new(&root).join("normal_manual_ip.txt");
                    if ip.is_empty() {
                        let _ = std::fs::remove_file(&save_p);
                    } else {
                        let _ = std::fs::write(&save_p, &ip);
                    }
                }
                if ip.is_empty() {
                    prpr::mirror::set_normal_manual_host(None);
                    show_message(prpr::stl!("auto-discovery-restored")).ok();
                } else {
                    prpr::mirror::set_normal_manual_host(Some(ip.clone()));
                    show_message(prpr::stl!("fmt-host-ip", "ip" => ip)).ok();
                }
            } else {
                return_input(id, text);
            }
        }

        if prpr::mirror::tablet_tournament_mode() {
            if self.tournament_load_task.is_none() {
                if let Some((chart_dir, info)) = prpr::mirror::take_tablet_tournament_launch() {
                    let mut config = get_data().config.clone();
                    config.judge_mode = prpr::mirror::tablet_tournament_judge_mode();
                    match fs::fs_from_file(&chart_dir) {
                        Ok(chart_fs) => {
                            prpr::rephi::begin_client_recording(Some(chart_dir.clone()), &info, &config);
                            self.tournament_load_task = Some(Box::pin(LoadingScene::new(
                                GameMode::Normal,
                                info,
                                config,
                                chart_fs,
                                None,
                                None,
                                None,
                                None,
                                None,
                            )));
                        }
                        Err(err) => {
                            show_error(err.context("加载赛事谱面失败"));
                        }
                    }
                }
            }
            if let Some(task) = &mut self.tournament_load_task {
                if let Some(res) = poll_future(task.as_mut()) {
                    self.tournament_load_task = None;
                    match res {
                        Ok(scene) => {
                            self.need_back = true;
                            self.sf.goto(t, scene);
                        }
                        Err(err) => {
                            show_error(err.context("初始化赛事谱面失败"));
                        }
                    }
                }
            }
            return Ok(());
        }

        if let Some(task) = &mut self.board_task {
            if let Some(res) = task.take() {
                match res {
                    Err(err) => warn!("failed to load illustration for board: {err:?}"),
                    Ok(image) => {
                        if let Some(image) = image {
                            let tex: SafeTexture = image.into();
                            self.board_tex_last = self.board_tex.replace(tex);
                            self.board_dir = random();
                        }
                    }
                }
                self.board_last_time = t;
                self.board_task = None;
            }
        } else if t - self.board_last_time > BOARD_SWITCH_TIME {
            let charts = &get_data().charts;
            let last_index = self.board_last.as_ref().and_then(|path| charts.iter().position(|it| &it.local_path == path));
            if charts.is_empty() || (charts.len() == 1 && last_index.is_some()) {
                self.board_last_time = t;
            } else {
                let mut index = thread_rng().gen_range(0..(charts.len() - last_index.is_some() as usize));
                if last_index.is_some_and(|it| it <= index) {
                    index += 1;
                }
                let path = charts[index].local_path.clone();
                let dir = dir::charts()?;
                self.board_last = Some(path.clone());
                self.board_task = Some(Task::new(async move {
                    let chart_dir = prpr::dir::Dir::new(format!("{dir}/{path}"))?;
                    let info_path = chart_dir.join("info.yml")?;
                    let info: ChartInfo = serde_yaml::from_str(&tokio::fs::read_to_string(info_path).await?)?;
                    let illus_path = chart_dir.join(&info.illustration)?;
                    Ok(Some(image::load_from_memory(&tokio::fs::read(illus_path).await?)?))
                }));
            }
        }
        Ok(())
    }

    fn render(&mut self, ui: &mut Ui, s: &mut SharedState) -> Result<()> {
        let t = s.t;
        if prpr::mirror::tablet_tournament_mode() {
            self.render_tournament_ready(ui, s);
            if self.tournament_load_task.is_some() {
                ui.full_loading(prpr::stl!("loading-tournament-chart"), t);
            }
        } else {
            self.render_hero(ui, s);
            self.render_buttons(ui, s);
        }
        self.sf.render(ui, t);
        Ok(())
    }

    fn next_page(&mut self) -> NextPage {
        self.next_page.take().unwrap_or_default()
    }

    fn next_scene(&mut self, s: &mut SharedState) -> NextScene {
        self.sf.next_scene(s.t).unwrap_or_default()
    }
}
