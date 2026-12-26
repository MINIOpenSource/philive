#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use anyhow::Result;
use macroquad::prelude::*;
use prpr::{
    build_conf,
    core::{init_assets, BOLD_FONT, PGR_FONT},
    dashboard::PhiLiveDashboard,
    log,
    mirror::{ensure_started, get_local_lan_ip, set_studio_node_role, StudioNodeRole},
    scene::show_error,
    spout_out::{BroadcastCompositor, RenderProfile},
    studio_bus::{
        execute_studio_command_locally, start_studio_host_bus, StudioCommand, STUDIO_BUS_PORT,
    },
    time::TimeManager,
    ui::{cleanup_audio, FontArc, TextPainter},
    Main,
};
use std::collections::VecDeque;
use tracing::{error, info};

static EMBEDDED_ASSETS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/studio_assets.zst"));

struct PlhCli {
    studio_port: u16,
    tournament: bool,
    auth_secret: Option<String>,
    auth_token: Option<String>,
    require_auth: bool,
}

fn parse_cli() -> PlhCli {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let mut studio_port = STUDIO_BUS_PORT;
    let mut tournament = false;
    let mut auth_secret: Option<String> = None;
    let mut auth_token: Option<String> = None;
    let mut require_auth = false;

    let mut render_path: Option<std::path::PathBuf> = None;
    let mut width = 1920u32;
    let mut height = 1080u32;
    let mut fps = 60u32;
    let mut output: Option<std::path::PathBuf> = None;
    let mut show_touches = true;
    let mut skip_pause = true;
    let mut no_shader = false;
    let mut disable_ap_fc = false;
    let mut flip_x = false;
    let mut fade_out = false;
    let mut fade_in = false;
    let mut nightcore = false;
    let mut rainbow = false;
    let mut hud = prpr::rephi::OfflineHudFlags::default();
    let mut codec = prpr::rephi::VideoCodec::H265;

    while i < args.len() {
        match args[i].as_str() {
            "--studio-port" | "--port" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    if p > 0 {
                        studio_port = p;
                    }
                }
                i += 2;
            }
            "--tournament" => {
                tournament = true;
                i += 1;
            }
            "--auth-secret" if i + 1 < args.len() => {
                auth_secret = Some(args[i + 1].clone());
                i += 2;
            }
            "--auth-token" | "--token" if i + 1 < args.len() => {
                auth_token = Some(args[i + 1].clone());
                i += 2;
            }
            "--require-auth" => {
                require_auth = true;
                i += 1;
            }
            "--render" if i + 1 < args.len() => {
                render_path = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--width" if i + 1 < args.len() => {
                if let Ok(v) = args[i + 1].parse() {
                    width = v;
                }
                i += 2;
            }
            "--height" if i + 1 < args.len() => {
                if let Ok(v) = args[i + 1].parse() {
                    height = v;
                }
                i += 2;
            }
            "--fps" if i + 1 < args.len() => {
                if let Ok(v) = args[i + 1].parse() {
                    fps = v;
                }
                i += 2;
            }
            "--output" | "-o" if i + 1 < args.len() => {
                output = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--no-touches" => {
                show_touches = false;
                i += 1;
            }
            "--keep-pause" => {
                skip_pause = false;
                i += 1;
            }
            "--no-shader" => {
                no_shader = true;
                i += 1;
            }
            "--no-ap-fc" => {
                disable_ap_fc = true;
                i += 1;
            }
            "--flip-x" => {
                flip_x = true;
                i += 1;
            }
            "--fade-out" => {
                fade_out = true;
                i += 1;
            }
            "--fade-in" => {
                fade_in = true;
                i += 1;
            }
            "--nightcore" => {
                nightcore = true;
                i += 1;
            }
            "--rainbow" => {
                rainbow = true;
                i += 1;
            }
            "--no-pause" => {
                hud.show_pause = false;
                i += 1;
            }
            "--no-score" => {
                hud.show_score = false;
                i += 1;
            }
            "--no-combo" => {
                hud.show_combo = false;
                i += 1;
            }
            "--no-acc" => {
                hud.show_acc = false;
                i += 1;
            }
            "--no-name" => {
                hud.show_name = false;
                i += 1;
            }
            "--no-level" => {
                hud.show_level = false;
                i += 1;
            }
            "--no-bar" => {
                hud.show_progress_bar = false;
                i += 1;
            }
            "--codec" if i + 1 < args.len() => {
                codec = match args[i + 1].to_ascii_lowercase().as_str() {
                    "av1" => prpr::rephi::VideoCodec::Av1,
                    _ => prpr::rephi::VideoCodec::H265,
                };
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    if let Some(rephi_path) = render_path {
        let output_path = output.unwrap_or_else(|| rephi_path.with_extension("mp4"));
        prpr::rephi::set_offline_render_config(prpr::rephi::OfflineRenderConfig {
            rephi_path,
            chart_override: None,
            width,
            height,
            fps,
            output_path,
            show_touches,
            skip_pause,
            no_shader,
            disable_ap_fc,
            flip_x,
            fade_out,
            fade_in,
            nightcore,
            rainbow,
            hud,
            codec,
            exit_on_finish: true,
        });
    }

    PlhCli {
        studio_port,
        tournament,
        auth_secret,
        auth_token,
        require_auth,
    }
}

fn build_plh_window_conf() -> Conf {
    let mut conf = build_conf();
    if !prpr::rephi::is_offline_rendering() {
        conf.window_title = "PhiLive Hub".to_owned();
        conf.window_width = 1520;
        conf.window_height = 940;
        conf.window_resizable = true;
        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::enable(true);
    } else {
        conf.window_title = "PhiLive Offline Renderer".to_owned();
    }
    conf.icon = Some(miniquad::conf::Icon {
        small: *include_bytes!("../../client-core/icon/small"),
        medium: *include_bytes!("../../client-core/icon/medium"),
        big: *include_bytes!("../../client-core/icon/big"),
    });
    #[cfg(target_os = "windows")]
    prpr::track_window::set_window_icon(include_bytes!("../../client-core/icon/medium"), 32, 32);
    conf
}

async fn run_plh(cli: PlhCli) -> Result<()> {
    init_assets();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();

    let app_dir = prpr::embedded_assets::desktop_app_dir("hub");
    log::register_with_dir(app_dir.join("logs"));
    prpr::auth::init_server_auth(
        &app_dir,
        cli.auth_secret,
        cli.auth_token,
        cli.require_auth,
    );
    once_cell::sync::Lazy::force(&prpr::ext::BLACK_TEXTURE);

    let cjk_reg = load_file("noto_sc_regular.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok());
    let cjk_bold = load_file("noto_sc_bold.ttf")
        .await
        .ok()
        .and_then(|b| FontArc::try_from_vec(b).ok())
        .or_else(|| cjk_reg.clone());

    let font = FontArc::try_from_vec(load_file("font.ttf").await?)?;
    let pgr_font = FontArc::try_from_vec(load_file("phigros.ttf").await?)?;
    let pgr_fallback = cjk_bold.clone().unwrap_or_else(|| font.clone());
    PGR_FONT.with(move |it| *it.borrow_mut() = Some(TextPainter::new(pgr_font, Some(pgr_fallback))));

    if let Ok(bold_bytes) = load_file("bold.ttf").await {
        if let Ok(bold_font) = FontArc::try_from_vec(bold_bytes) {
            let bold_fallback = cjk_bold.unwrap_or_else(|| font.clone());
            BOLD_FONT.with(|it| *it.borrow_mut() = Some(TextPainter::new(bold_font, Some(bold_fallback))));
        }
    }
    let mut painter = TextPainter::new(font, cjk_reg);

    let is_offline = prpr::rephi::is_offline_rendering();
    if !is_offline {
        set_studio_node_role(StudioNodeRole::Monolithic);
        ensure_started();
        if cli.tournament {
            execute_studio_command_locally(StudioCommand::SetTournamentMode(true));
        }
        prpr::weblive::set_lan_ip(get_local_lan_ip());
        prpr::weblive::start_server();
        let _ = start_studio_host_bus(cli.studio_port, true);
    }

    let initial_scene: Box<dyn prpr::scene::Scene> =
        if let Some(render_cfg) = prpr::rephi::take_offline_render_config() {
            Box::new(prpr::rephi::OfflineRenderScene::new(render_cfg))
        } else {
            Box::new(prpr::mirror::MirrorHostScene::new())
        };

    // Monolithic Hub: full 2x SSAA Spout2/Syphon broadcast canvas + integrated PLD workspace
    let profile = RenderProfile::Broadcast2xSsaa;
    let (plg_rw, plg_rh) = profile.plg_render_size();

    let ssaa_rt: std::rc::Rc<std::cell::RefCell<Option<(u32, u32, RenderTarget)>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut main = {
        let rt_clone = std::rc::Rc::clone(&ssaa_rt);
        Main::new(initial_scene, TimeManager::default(), move || {
            let (rw, rh) = if !prpr::rephi::is_offline_ui_active() {
                (plg_rw, plg_rh)
            } else {
                (
                    screen_width().round().max(1.0) as u32,
                    screen_height().round().max(1.0) as u32,
                )
            };
            let mut guard = rt_clone.borrow_mut();
            let need_new = guard.as_ref().map(|(w, h, _)| *w != rw || *h != rh).unwrap_or(true);
            if need_new {
                let rt = render_target(rw, rh);
                rt.texture.set_filter(FilterMode::Linear);
                *guard = Some((rw, rh, rt));
            }
            guard.as_ref().map(|(_, _, rt)| rt.clone())
        })
        .await?
    };

    let mut compositor = if !is_offline {
        Some(BroadcastCompositor::with_profile(profile))
    } else {
        None
    };
    let mut last_tick: u64 = 0;
    let mut dashboard = PhiLiveDashboard::new();

    let tm = TimeManager::default();
    let mut fps_time = -1;
    const FPS_BUF_SIZE: usize = 60;
    let mut fps_times = VecDeque::<f32>::with_capacity(FPS_BUF_SIZE);
    let mut last_frame_start = f32::NAN;
    let mut fps_time_sum = 0.0f32;
    let mut is_fullscreen = false;

    'app: loop {
        if is_key_pressed(KeyCode::F11)
            || (is_key_pressed(KeyCode::Enter)
                && (is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt)))
        {
            is_fullscreen = !is_fullscreen;
            set_fullscreen(is_fullscreen);
        }
        if is_key_pressed(KeyCode::F8) {
            prpr::mirror::toggle_tap_window_hotkey();
        }
        if is_key_pressed(KeyCode::F9) {
            prpr::mirror::toggle_main_stream_hotkey();
        }
        if is_key_pressed(KeyCode::F10) {
            prpr::mirror::toggle_tap_stream_hotkey();
        }

        let frame_start = tm.real_time();
        if !last_frame_start.is_nan() {
            if fps_times.len() == FPS_BUF_SIZE {
                fps_time_sum -= fps_times.pop_front().unwrap();
            }
            let frame_time = frame_start as f32 - last_frame_start;
            fps_times.push_back(frame_time);
            fps_time_sum += frame_time;
        }
        last_frame_start = frame_start as f32;
        let live_fps_display = if fps_times.is_empty() || fps_time_sum <= 1e-6 {
            60u32
        } else {
            (fps_times.len() as f32 / fps_time_sum).round().clamp(1.0, 999.0) as u32
        };

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            main.update()?;
            let use_pld = !is_offline;
            let offline_busy = prpr::rephi::is_offline_rendering();
            let due = if use_pld && !offline_busy {
                prpr::spout_out::take_spout_60fps_tick(&mut last_tick)
            } else {
                true
            };
            if use_pld {
                if due {
                    let rt = {
                        let mut guard = ssaa_rt.borrow_mut();
                        let need_new = guard
                            .as_ref()
                            .map(|(w, h, _)| *w != plg_rw || *h != plg_rh)
                            .unwrap_or(true);
                        if need_new {
                            let new_rt = render_target(plg_rw, plg_rh);
                            new_rt.texture.set_filter(FilterMode::Linear);
                            *guard = Some((plg_rw, plg_rh, new_rt));
                        }
                        guard.as_ref().unwrap().2.clone()
                    };
                    prpr::ui::set_global_ui_render_target(Some(rt));
                    main.viewport = Some((0, 0, plg_rw as i32, plg_rh as i32));
                    main.render(&mut painter)?;
                    prpr::ui::set_global_ui_render_target(None);
                }
                if let Some((_, _, rt)) = ssaa_rt.borrow().as_ref() {
                    let comp_tex = if let Some(comp) = compositor.as_mut() {
                        if due && !offline_busy {
                            comp.composite_and_publish(rt.texture)
                        } else {
                            comp.preview_texture().unwrap_or(rt.texture)
                        }
                    } else {
                        rt.texture
                    };
                    dashboard.render(&mut painter, comp_tex, live_fps_display);
                }
            } else {
                prpr::ui::set_global_ui_render_target(None);
                main.viewport = None;
                main.render(&mut painter)?;
                if !prpr::rephi::is_offline_rendering() {
                    dashboard.render_titlebar_overlay(&mut painter, live_fps_display);
                }
            }
            prpr::ext::flush_pending_texture_deletions();
            Ok(())
        }));
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                error!("uncaught error: {err:?}");
                show_error(err);
            }
            Err(_) => {
                error!("PLH main loop panicked");
                break 'app;
            }
        }
        if main.should_exit() {
            break 'app;
        }

        let t = tm.real_time();
        let fps_now = t as i32;
        if fps_now != fps_time {
            fps_time = fps_now;
            if fps_times.len() == FPS_BUF_SIZE && !prpr::rephi::is_offline_rendering() {
                let actual_fps = 1.0 / (fps_time_sum / FPS_BUF_SIZE as f32);
                let current_fps = 1.0 / (t - frame_start);
                info!("FPS {} (capped at {})", current_fps as u32, actual_fps as u32);
            }
        }
        next_frame().await;
    }
    Ok(())
}

fn main() {
    if let Ok(raw) = zstd::stream::decode_all(EMBEDDED_ASSETS_ZST) {
        prpr::embedded_assets::register_embedded_pack(raw);
    }
    let cli = parse_cli();
    macroquad::Window::from_config(build_plh_window_conf(), async move {
        if let Err(err) = run_plh(cli).await {
            error!(?err, "PLH fatal error");
        }
    });
    prpr::bili_open::shutdown_blocking();
    cleanup_audio();
}
