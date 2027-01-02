//! Portable cross-platform broadcast canvas compositor.

use super::*;

pub struct BroadcastCompositor {
    profile: RenderProfile,
    comp_rt: RenderTarget,
    plt_tex: Texture2D,
    last_plt_seq: u64,
    plm_tex: Texture2D,
    last_plm_seq: u64,
    syphon: Option<crate::syphon_macos::SyphonPublisher>,
    fps_win_start: Instant,
    fps_win_frames: u32,
}

impl BroadcastCompositor {
    pub fn new() -> Self {
        Self::with_profile(RenderProfile::Broadcast2xSsaa)
    }

    pub fn with_profile(profile: RenderProfile) -> Self {
        ensure_spout_clock_started();
        configure_workers_for_profile(profile);
        let (cw, ch) = profile.comp_size();
        let (tw, th) = profile.plt_size();
        let (mw, mh) = profile.plm_size();

        let comp_rt = render_target(cw, ch);
        comp_rt.texture.set_filter(FilterMode::Linear);

        let plt_blank = vec![10u8; (tw * th * 4) as usize];
        let plt_tex = Texture2D::from_rgba8(tw as u16, th as u16, &plt_blank);
        plt_tex.set_filter(FilterMode::Linear);

        let plm_blank = vec![10u8; (mw * mh * 4) as usize];
        let plm_tex = Texture2D::from_rgba8(mw as u16, mh as u16, &plm_blank);
        plm_tex.set_filter(FilterMode::Linear);

        let syphon = if profile.publish_external() {
            let s = crate::syphon_macos::SyphonPublisher::new("PhiLive", cw, ch);
            if s.is_some() {
                SPOUT_READY.store(true, Ordering::Relaxed);
                INTEROP_ACTIVE.store(true, Ordering::Relaxed);
                set_status_label(format!("Syphon · PhiLive ({cw}×{ch})"));
            } else {
                SPOUT_READY.store(true, Ordering::Relaxed);
                INTEROP_ACTIVE.store(false, Ordering::Relaxed);
                set_status_label(format!("Window Output · {cw}×{ch} · 2× SSAA"));
            }
            s
        } else {
            SPOUT_READY.store(true, Ordering::Relaxed);
            INTEROP_ACTIVE.store(false, Ordering::Relaxed);
            set_status_label(format!("PLD Preview · {cw}×{ch} · 1× SSAA"));
            None
        };

        Self {
            profile,
            comp_rt,
            plt_tex,
            last_plt_seq: 0,
            plm_tex,
            last_plm_seq: 0,
            syphon,
            fps_win_start: Instant::now(),
            fps_win_frames: 0,
        }
    }

    pub fn profile(&self) -> RenderProfile {
        self.profile
    }

    pub fn preview_texture(&self) -> Option<Texture2D> {
        Some(self.comp_rt.texture)
    }

    pub fn composite_and_publish(&mut self, plg_ssaa_tex: Texture2D) -> Texture2D {
        let (cw, ch) = self.profile.comp_size();
        let (tw, th) = self.profile.plt_size();
        let (mw, mh) = self.profile.plm_size();
        let (gw, gh) = self.profile.plg_logical_size();

        if let Some((seq, bw, bh, rgba)) = crate::track_window::latest_offscreen_rgba() {
            if seq != self.last_plt_seq && bw == tw && bh == th && rgba.len() >= (tw * th * 4) as usize {
                self.last_plt_seq = seq;
                let ctx = unsafe { get_internal_gl() }.quad_context;
                self.plt_tex.raw_miniquad_texture_handle().update(ctx, &rgba);
            }
        }

        if let Some((seq, bw, bh, rgba)) = crate::meta_window::latest_offscreen_rgba() {
            if seq != self.last_plm_seq && bw == mw && bh == mh && rgba.len() >= (mw * mh * 4) as usize {
                self.last_plm_seq = seq;
                let ctx = unsafe { get_internal_gl() }.quad_context;
                self.plm_tex.raw_miniquad_texture_handle().update(ctx, &rgba);
            }
        }

        // Composite top-down into comp_rt using a standard Macroquad Camera2D pass
        // (portable across Desktop OpenGL, macOS Core Profile, and Linux/HarmonyOS GLES 3.0)
        let cam = Camera2D {
            render_target: Some(self.comp_rt.clone()),
            zoom: vec2(2.0 / cw as f32, 2.0 / ch as f32),
            target: vec2(cw as f32 * 0.5, ch as f32 * 0.5),
            ..Default::default()
        };
        push_camera_state();
        set_camera(&cam);
        clear_background(Color::new(0.03, 0.04, 0.07, 1.0));

        draw_texture_ex(
            self.plt_tex,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(tw as f32, th as f32)),
                ..Default::default()
            },
        );
        draw_texture_ex(
            self.plm_tex,
            0.0,
            th as f32,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(mw as f32, mh as f32)),
                ..Default::default()
            },
        );
        draw_texture_ex(
            plg_ssaa_tex,
            mw as f32,
            th as f32,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(gw as f32, gh as f32)),
                flip_y: true,
                ..Default::default()
            },
        );
        pop_camera_state();

        if let Some(syphon) = self.syphon.as_mut() {
            unsafe {
                let mut mq_gl = get_internal_gl();
                mq_gl.flush();
            }
            let gl_id = self.comp_rt.texture.raw_miniquad_texture_handle().gl_internal_id();
            syphon.publish_texture(gl_id, true);
        }

        self.fps_win_frames = self.fps_win_frames.saturating_add(1);
        let dt = self.fps_win_start.elapsed().as_secs_f64();
        if dt >= 0.5 {
            let fps = (self.fps_win_frames as f64 / dt).round().clamp(0.0, 240.0) as u32;
            SPOUT_MEASURED_FPS.store(fps, Ordering::Relaxed);
            self.fps_win_frames = 0;
            self.fps_win_start = Instant::now();
        }
        self.comp_rt.texture
    }
}
