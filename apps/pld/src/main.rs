#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use anyhow::Result;
use macroquad::prelude::*;
use prpr::{
    build_conf,
    core::{init_assets, BOLD_FONT, PGR_FONT},
    dashboard::PhiLiveDashboard,
    log,
    mirror::{set_studio_node_role, StudioNodeRole},
    scene::show_error,
    spout_out::{BroadcastCompositor, RenderProfile},
    studio_bus::start_studio_subscriber,
    time::TimeManager,
    ui::{cleanup_audio, FontArc, TextPainter},
    Main,
};
use std::collections::VecDeque;
use tracing::{error, info};

static EMBEDDED_ASSETS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/studio_assets.zst"));

fn parse_cli() -> Option<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let mut server_target: Option<String> = None;
    let mut auth_secret: Option<String> = None;
    let mut auth_token: Option<String> = None;
    while i < args.len() {
        match args[i].as_str() {
            "--server" | "-s" if i + 1 < args.len() => {
                server_target = Some(args[i + 1].clone());
                i += 2;
            }
            "--auth-secret" if i + 1 < args.len() => {
                auth_secret = Some(args[i + 1].clone());
                i += 2;
            }
            "--auth-token" | "--token" if i + 1 < args.len() => {
                auth_token = Some(args[i + 1].clone());
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
    prpr::auth::set_client_credentials(auth_secret, auth_token);
    server_target
}

fn build_pld_window_conf() -> Conf {
    let mut conf = build_conf();
    conf.window_title = "PhiLive Dashboard".to_owned();
    conf.window_width = 1520;
    conf.window_height = 940;
    conf.window_resizable = true;
    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        all(target_os = "linux", not(target_env = "ohos"))
    ))]
    miniquad::native::custom_chrome::enable(true);
    conf.icon = Some(miniquad::conf::Icon {
        small: *include_bytes!("../../client-core/icon/small"),
        medium: *include_bytes!("../../client-core/icon/medium"),
        big: *include_bytes!("../../client-core/icon/big"),
    });
    #[cfg(target_os = "windows")]
    prpr::track_window::set_window_icon(include_bytes!("../../client-core/icon/medium"), 32, 32);
    conf
}

async fn run_pld(server_target: Option<String>) -> Result<()> {
    init_assets();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();

    let app_dir = prpr::embedded_assets::desktop_app_dir("dashboard");
    log::register_with_dir(app_dir.join("logs"));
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

    set_studio_node_role(StudioNodeRole::Dashboard);
    start_studio_subscriber(StudioNodeRole::Dashboard, server_target);
    let initial_scene: Box<dyn prpr::scene::Scene> = Box::new(prpr::mirror::MirrorHostScene::new());

    // PLD UI renders at 1x SSAA; embedded live preview runs at HalfPixel1xSsaa (2176x1528, PLG 1632x1244 @ 1x SSAA)
    let profile = RenderProfile::HalfPixel1xSsaa;
    let (plg_rw, plg_rh) = profile.plg_render_size();

    let preview_rt: std::rc::Rc<std::cell::RefCell<Option<(u32, u32, RenderTarget)>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut main = {
        let rt_clone = std::rc::Rc::clone(&preview_rt);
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

    let mut preview_compositor = BroadcastCompositor::with_profile(profile);
    let mut last_preview_tick: u64 = 0;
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
            let use_pld = !prpr::rephi::is_offline_ui_active();
            let preview_due = if use_pld {
                prpr::spout_out::take_spout_60fps_tick(&mut last_preview_tick)
            } else {
                true
            };
            if use_pld {
                if preview_due {
                    let rt = {
                        let mut guard = preview_rt.borrow_mut();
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
                if let Some((_, _, rt)) = preview_rt.borrow().as_ref() {
                    let comp_tex = if preview_due {
                        preview_compositor.composite_and_publish(rt.texture)
                    } else {
                        preview_compositor.preview_texture().unwrap_or(rt.texture)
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
                error!("PLD main loop panicked");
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
    let server_target = parse_cli();
    macroquad::Window::from_config(build_pld_window_conf(), async move {
        if let Err(err) = run_pld(server_target).await {
            error!(?err, "PLD fatal error");
        }
    });
    cleanup_audio();
}
