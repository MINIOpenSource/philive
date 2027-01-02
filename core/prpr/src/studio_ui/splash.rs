//! Time/speed formatting helpers and `StudioSplash` boot overlay.

#[allow(unused_imports)]
use super::*;

/// Format seconds into `MM:SS.mmm` with millisecond precision (supports negative pre-roll times).
pub fn format_time_ms(sec: f64) -> String {
    if !sec.is_finite() {
        return "00:00.000".to_string();
    }
    let neg = sec < 0.0;
    let total_ms = (sec.abs() * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let m = total_s / 60;
    let s = total_s % 60;
    if neg && total_ms > 0 {
        format!("-{m:02}:{s:02}.{ms:03}")
    } else {
        format!("{m:02}:{s:02}.{ms:03}")
    }
}

/// Non-linear playback speed curve mapping slider normalized `u in [0.0, 1.0]` <-> `speed in [0.05, 3.00]`:
/// - `u = 0.00` -> `0.05×`
/// - `u = 0.50` -> `1.00×` (exact center!)
/// - `u = 1.00` -> `3.00×`
/// Left half `[0.0..0.5]` uses a smooth quadratic curve (`0.05 + 0.95 * (2u)^1.65`) giving extra resolution
/// in slow-motion (`0.05×..0.50×`), right half `[0.5..1.0]` maps `1.00 + 2.00 * (2u - 1)^1.35`.
pub fn slider_to_nonlinear_speed(u: f32) -> f64 {
    let u = u.clamp(0.0, 1.0) as f64;
    let raw = if u <= 0.5 {
        let t = u * 2.0;
        0.05 + 0.95 * t.powf(1.65)
    } else {
        let t = (u - 0.5) * 2.0;
        1.0 + 2.0 * t.powf(1.35)
    };
    // Subtle magnetic snap to key canonical speeds when dragging within ±0.014 slider units
    for &anchor in &[0.10, 0.25, 0.50, 0.75, 1.00, 1.25, 1.50, 2.00, 3.00] {
        let au = nonlinear_speed_to_slider(anchor) as f64;
        if (u - au).abs() < 0.011 {
            return anchor;
        }
    }
    (raw * 100.0).round() / 100.0
}

pub fn nonlinear_speed_to_slider(speed: f64) -> f32 {
    let s = speed.clamp(0.05, 3.00);
    if s <= 1.0 {
        let t = ((s - 0.05) / 0.95).clamp(0.0, 1.0).powf(1.0 / 1.65);
        (t * 0.5) as f32
    } else {
        let t = ((s - 1.0) / 2.0).clamp(0.0, 1.0).powf(1.0 / 1.35);
        (0.5 + t * 0.5) as f32
    }
}

/// Cross-platform Studio Splash Screen shown from Frame 0 before assets/fonts/scenes finish loading.
/// Eliminates the hollow/transparent window pause on Windows, macOS, and Linux across PLP / PLD / PLH / PLR.
pub struct StudioSplash {
    title: &'static str,
    fallback_icon: Texture2D,
    icons: StudioIcons,
    started_at: std::time::Instant,
}

impl StudioSplash {
    /// Create a splash screen using raw 64x64 RGBA icon bytes (`icon/big`) so Frame 0 can render
    /// immediately before `zstd` asset decompression or TTF font loading begins.
    pub fn new(title: &'static str, _role_code: &'static str, raw_rgba_64: &[u8]) -> Self {
        let fallback_icon = if raw_rgba_64.len() == 64 * 64 * 4 {
            let tex = Texture2D::from_rgba8(64, 64, raw_rgba_64);
            tex.set_filter(FilterMode::Linear);
            tex
        } else {
            Texture2D::from_rgba8(1, 1, &[0, 0, 0, 0])
        };
        Self {
            title,
            fallback_icon,
            icons: StudioIcons::default(),
            started_at: std::time::Instant::now(),
        }
    }

    /// Upgrade the splash logo to the full anti-aliased `StudioIcons` once embedded assets are unpacked.
    pub fn upgrade_icons(&mut self) {
        self.icons.ensure();
    }

    /// Render one splash frame. Works both BEFORE fonts are loaded (`painter: None`) and AFTER (`painter: Some(...)`).
    pub fn render_frame(
        &mut self,
        painter: Option<&mut crate::ui::TextPainter>,
        progress: f32,
        status: &str,
    ) {
        let ctx = StudioCtx::new();
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let compact = ctx.lw < 500.0 || ctx.lh < 360.0;

        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        miniquad::native::custom_chrome::set_metrics(
            (STUDIO_TITLEBAR_H * ctx.dpi).round() as i32,
            0,
        );

        let cam = Camera2D {
            zoom: vec2(1.0, -ctx.win_w / ctx.win_h),
            ..Default::default()
        };
        let splash_bg = crate::winui::WinUiTheme::MICA_BASE;
        let splash_accent = crate::winui::WinUiTheme::ACCENT;

        set_camera(&cam);
        clear_background(splash_bg);

        let cx = ctx.lw * 0.5;
        let cy = ctx.lh * 0.5;

        // Subtle top studio accent hairline
        draw_rectangle(
            ctx.ux(0.0),
            ctx.uy(0.0),
            ctx.us(ctx.lw),
            ctx.us(2.0),
            Color::new(splash_accent.r, splash_accent.g, splash_accent.b, 0.45),
        );
        let logo_sz = if compact { 46.0 } else { 64.0 };
        let logo_cy = cy - if compact { 26.0 } else { 38.0 };

        let tex = self
            .icons
            .pick(logo_sz, ctx.dpi)
            .unwrap_or(self.fallback_icon);
        draw_texture_ex(
            tex,
            ctx.ux(cx - logo_sz * 0.5),
            ctx.uy(logo_cy - logo_sz * 0.5),
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(ctx.us(logo_sz), ctx.us(logo_sz))),
                ..Default::default()
            },
        );

        // Progress track + animated shimmer bar
        let bar_w = if compact {
            (ctx.lw - 72.0).clamp(140.0, 240.0)
        } else {
            280.0
        };
        let bar_h = 4.0;
        let bar_x = cx - bar_w * 0.5;
        let bar_y = cy + if compact { 32.0 } else { 44.0 };
        draw_rectangle(
            ctx.ux(bar_x),
            ctx.uy(bar_y),
            ctx.us(bar_w),
            ctx.us(bar_h),
            Color::new(0.58, 0.68, 0.84, 0.16),
        );
        let p = progress.clamp(0.0, 1.0);
        if p > 0.001 {
            draw_rectangle(
                ctx.ux(bar_x),
                ctx.uy(bar_y),
                ctx.us(bar_w * p),
                ctx.us(bar_h),
                splash_accent,
            );
        }
        // Moving specular sweep along track while loading
        let sweep_w = bar_w * 0.28;
        let sweep_u = (elapsed * 1.15) % 1.4 - 0.2;
        let sx0 = (bar_x + bar_w * sweep_u).max(bar_x);
        let sx1 = (bar_x + bar_w * sweep_u + sweep_w).min(bar_x + bar_w);
        if sx1 > sx0 {
            draw_rectangle(
                ctx.ux(sx0),
                ctx.uy(bar_y),
                ctx.us(sx1 - sx0),
                ctx.us(bar_h),
                Color::new(0.75, 0.94, 1.0, 0.45),
            );
        }

        // Draw crisp centered title and live status text once fonts are available
        if let Some(tp) = painter {
            let mut ui = Ui::new(tp, None);
            let title_y = logo_cy + logo_sz * 0.5 + if compact { 20.0 } else { 26.0 };
            let title_px = if compact { 15.0 } else { 19.0 };
            ui.text(self.title)
                .pos(ctx.ux(cx), ctx.uy(title_y))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(title_px))
                .color(StudioTheme::TEXT_PRIMARY)
                .draw_using(&BOLD_FONT);

            if !status.is_empty() {
                ui.text(status)
                    .pos(ctx.ux(cx), ctx.uy(bar_y + 18.0))
                    .anchor(0.5, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(if compact { 10.2 } else { 11.2 }))
                    .color(StudioTheme::TEXT_SECONDARY)
                    .draw();
            }
        }
    }
}

/// Unified async Studio bootstrap:
/// 1. Paints Frame 0 of the Splash Screen immediately (eliminating transparent/hollow startup delay).
/// 2. Decompresses `embedded_assets_zst` on a background thread while animating the Splash Screen.
/// 3. Loads PhiLive fonts and upgrades the Splash Screen with crisp typography & AA icon.
#[cfg(any(feature = "server", feature = "player"))]
pub async fn boot_studio_with_splash(
    title: &'static str,
    role_code: &'static str,
    raw_rgba_64: &[u8],
    embedded_assets_zst: &'static [u8],
) -> anyhow::Result<(crate::ui::TextPainter, StudioSplash)> {
    prpr_l10n::set_prefered_locale(None);
    let mut splash = StudioSplash::new(title, role_code, raw_rgba_64);
    splash.render_frame(None, 0.08, "");
    next_frame().await;

    // Decompress zstd asset pack off the UI thread so the Splash animates smoothly
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let res = zstd::stream::decode_all(embedded_assets_zst).ok();
        let _ = tx.send(res);
    });
    let mut prog = 0.12f32;
    loop {
        match rx.try_recv() {
            Ok(Some(raw)) => {
                crate::embedded_assets::register_embedded_pack(raw);
                break;
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                prog = (prog + 0.015).min(0.45);
                splash.render_frame(None, prog, "");
                next_frame().await;
            }
        }
    }

    splash.upgrade_icons();
    splash.render_frame(None, 0.52, "");
    next_frame().await;

    crate::core::init_assets();
    let (mut painter, _) = crate::core::load_philive_fonts().await?;
    splash.render_frame(Some(&mut painter), 0.78, "正在初始化工作区...");
    next_frame().await;

    Ok((painter, splash))
}
