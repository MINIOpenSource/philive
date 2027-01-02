//! Isolated PhiLive Player (PLP) runtime — does not start Mirror/StudioBus/WebLive/Spout2/Client.

use anyhow::Result;
use macroquad::prelude::*;
use prpr::{
    build_conf,
    log,
    rephi_player::{load_sorted_rephi_entries, RephiPlayerScene},
    scene::show_error,
    studio_ui::boot_studio_with_splash,
    time::TimeManager,
    ui::cleanup_audio,
    Main,
};
use std::path::PathBuf;
use tracing::error;

fn parse_cli(args: &[String]) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut initial_rephi: Option<PathBuf> = None;
    let mut chart_override: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--chart" | "-c" if i + 1 < args.len() => {
                chart_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            s if !s.starts_with('-') && initial_rephi.is_none() => {
                initial_rephi = Some(PathBuf::from(s));
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    (initial_rephi, chart_override)
}

fn build_plp_window_conf() -> Conf {
    let mut conf = build_conf();
    conf.window_title = "PhiLive Player".to_owned();
    conf.window_width = 1280;
    conf.window_height = 760;
    conf.window_resizable = true;
    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        all(target_os = "linux", not(target_env = "ohos"))
    ))]
    {
        miniquad::native::custom_chrome::enable(true);
        miniquad::native::custom_chrome::set_min_size(860, 540);
    }
    conf.icon = Some(miniquad::conf::Icon {
        small: *crate::ICON_SMALL,
        medium: *crate::ICON_MEDIUM,
        big: *crate::ICON_BIG,
    });
    #[cfg(target_os = "windows")]
    prpr::track_window::set_window_icon(crate::ICON_MEDIUM, 32, 32);
    conf
}

async fn run_plp(initial_rephi: Option<PathBuf>, chart_override: Option<PathBuf>) -> Result<()> {
    let (mut painter, mut splash) = boot_studio_with_splash(
        "PhiLive Player",
        "PLP",
        crate::SPLASH_ICON_64,
        crate::EMBEDDED_ASSETS_ZST,
    )
    .await?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();

    let app_dir = prpr::embedded_assets::desktop_app_dir("player");
    log::register_with_dir(app_dir.join("logs"));
    once_cell::sync::Lazy::force(&prpr::ext::BLACK_TEXTURE);

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(load_sorted_rephi_entries());
    });
    let mut scan_prog = 0.80f32;
    let preloaded_entries = loop {
        match rx.try_recv() {
            Ok(entries) => break Some(entries),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => break None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                scan_prog = (scan_prog + 0.01).min(0.95);
                splash.render_frame(Some(&mut painter), scan_prog, "正在扫描回放列表...");
                next_frame().await;
            }
        }
    };

    splash.render_frame(Some(&mut painter), 0.98, "准备就绪...");
    next_frame().await;

    let initial_scene: Box<dyn prpr::scene::Scene> = Box::new(RephiPlayerScene::new_with_entries(
        initial_rephi,
        chart_override,
        true,
        preloaded_entries,
    ));
    let mut main = Main::new(initial_scene, TimeManager::default(), || None).await?;

    'app: loop {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            main.update()?;
            prpr::ui::set_global_ui_render_target(None);
            main.viewport = None;
            main.render(&mut painter)?;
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
                error!("PLP main loop panicked");
                break 'app;
            }
        }
        if main.should_exit() {
            break 'app;
        }
        next_frame().await;
    }
    Ok(())
}

pub fn launch(args: &[String]) {
    let (initial_rephi, chart_override) = parse_cli(args);
    macroquad::Window::from_config(build_plp_window_conf(), async move {
        if let Err(err) = run_plp(initial_rephi, chart_override).await {
            error!(?err, "PLP fatal error");
        }
    });
    cleanup_audio();
}
