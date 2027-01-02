//! Interactive offline render setup UI scene (`OfflineRenderSetupScene`).

#[allow(unused_imports)]
use super::*;

pub(super) const RESOLUTIONS: &[(u32, u32, &str)] = &[
    (1280, 720, "1280x720"),
    (1920, 1080, "1920x1080"),
    (2560, 1440, "2560x1440"),
    (3840, 2160, "3840x2160"),
];

pub(super) const FPS_OPTIONS: &[u32] = &[60, 120, 240];

pub(super) fn latest_rephi_file() -> Option<PathBuf> {
    let dir = replays_dir_path();
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("rephi") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(mtime) = meta.modified() {
                        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                            best = Some((mtime, path));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub struct OfflineRenderSetupScene {
    rephi_path: Option<PathBuf>,
    res_idx: usize,
    fps_idx: usize,
    custom_width: u32,
    custom_height: u32,
    custom_fps: u32,
    skip_pause: bool,
    no_shader: bool,
    disable_ap_fc: bool,
    flip_x: bool,
    fade_out: bool,
    fade_in: bool,
    nightcore: bool,
    rainbow: bool,
    hud: OfflineHudFlags,
    codec: VideoCodec,

    btn_pick: RectButton,
    btn_res_prev: RectButton,
    btn_res_next: RectButton,
    btn_res_edit: RectButton,
    btn_fps_prev: RectButton,
    btn_fps_next: RectButton,
    btn_fps_edit: RectButton,
    btn_skip_pause: RectButton,
    btn_no_shader: RectButton,
    btn_disable_ap_fc: RectButton,
    btn_flip_x: RectButton,
    btn_fade_out: RectButton,
    btn_fade_in: RectButton,
    btn_nightcore: RectButton,
    btn_rainbow: RectButton,
    btn_hud_pause: RectButton,
    btn_hud_score: RectButton,
    btn_hud_combo: RectButton,
    btn_hud_acc: RectButton,
    btn_hud_name: RectButton,
    btn_hud_level: RectButton,
    btn_hud_bar: RectButton,
    btn_codec: RectButton,
    btn_back: RectButton,
    btn_start: RectButton,
    next_scene: Option<NextScene>,
}

impl OfflineRenderSetupScene {
    pub fn new() -> Self {
        IN_OFFLINE_SETUP.store(true, Ordering::SeqCst);
        Self {
            rephi_path: latest_rephi_file(),
            res_idx: 1, // 1920x1080
            fps_idx: 0, // 60fps
            custom_width: 1920,
            custom_height: 1080,
            custom_fps: 60,
            skip_pause: true,
            no_shader: false,
            disable_ap_fc: false,
            flip_x: false,
            fade_out: false,
            fade_in: false,
            nightcore: false,
            rainbow: false,
            hud: OfflineHudFlags::default(),
            codec: VideoCodec::H265,
            btn_pick: RectButton::new(),
            btn_res_prev: RectButton::new(),
            btn_res_next: RectButton::new(),
            btn_res_edit: RectButton::new(),
            btn_fps_prev: RectButton::new(),
            btn_fps_next: RectButton::new(),
            btn_fps_edit: RectButton::new(),
            btn_skip_pause: RectButton::new(),
            btn_no_shader: RectButton::new(),
            btn_disable_ap_fc: RectButton::new(),
            btn_flip_x: RectButton::new(),
            btn_fade_out: RectButton::new(),
            btn_fade_in: RectButton::new(),
            btn_nightcore: RectButton::new(),
            btn_rainbow: RectButton::new(),
            btn_hud_pause: RectButton::new(),
            btn_hud_score: RectButton::new(),
            btn_hud_combo: RectButton::new(),
            btn_hud_acc: RectButton::new(),
            btn_hud_name: RectButton::new(),
            btn_hud_level: RectButton::new(),
            btn_hud_bar: RectButton::new(),
            btn_codec: RectButton::new(),
            btn_back: RectButton::new(),
            btn_start: RectButton::new(),
            next_scene: None,
        }
    }
}

impl Drop for OfflineRenderSetupScene {
    fn drop(&mut self) {
        IN_OFFLINE_SETUP.store(false, Ordering::SeqCst);
    }
}

impl Default for OfflineRenderSetupScene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene for OfflineRenderSetupScene {
    fn touch(&mut self, _tm: &mut TimeManager, touch: &Touch) -> Result<bool> {
        if self.btn_pick.touch(touch) {
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")))]
            {
                let mut dialog = rfd::FileDialog::new().add_filter("PhiLive Replay", &["rephi"]);
                let replays_dir = replays_dir_path();
                if replays_dir.exists() {
                    dialog = dialog.set_directory(&replays_dir);
                }
                if let Some(p) = dialog.pick_file() {
                    self.rephi_path = Some(p);
                }
            }
            return Ok(true);
        }
        if self.btn_res_prev.touch(touch) {
            self.res_idx = (self.res_idx + RESOLUTIONS.len() - 1) % RESOLUTIONS.len();
            self.custom_width = RESOLUTIONS[self.res_idx].0;
            self.custom_height = RESOLUTIONS[self.res_idx].1;
            return Ok(true);
        }
        if self.btn_res_next.touch(touch) {
            self.res_idx = (self.res_idx + 1) % RESOLUTIONS.len();
            self.custom_width = RESOLUTIONS[self.res_idx].0;
            self.custom_height = RESOLUTIONS[self.res_idx].1;
            return Ok(true);
        }
        if self.btn_res_edit.touch(touch) {
            #[cfg(not(target_arch = "wasm32"))]
            crate::scene::request_input(
                "offline_res",
                inputbox::InputBox::new().default_text(format!("{}x{}", self.custom_width, self.custom_height)),
            );
            return Ok(true);
        }
        if self.btn_fps_prev.touch(touch) {
            self.fps_idx = (self.fps_idx + FPS_OPTIONS.len() - 1) % FPS_OPTIONS.len();
            self.custom_fps = FPS_OPTIONS[self.fps_idx];
            return Ok(true);
        }
        if self.btn_fps_next.touch(touch) {
            self.fps_idx = (self.fps_idx + 1) % FPS_OPTIONS.len();
            self.custom_fps = FPS_OPTIONS[self.fps_idx];
            return Ok(true);
        }
        if self.btn_fps_edit.touch(touch) {
            #[cfg(not(target_arch = "wasm32"))]
            crate::scene::request_input(
                "offline_fps",
                inputbox::InputBox::new().default_text(self.custom_fps.to_string()),
            );
            return Ok(true);
        }
        if self.btn_skip_pause.touch(touch) {
            self.skip_pause = !self.skip_pause;
            return Ok(true);
        }
        if self.btn_no_shader.touch(touch) {
            self.no_shader = !self.no_shader;
            return Ok(true);
        }
        if self.btn_disable_ap_fc.touch(touch) {
            self.disable_ap_fc = !self.disable_ap_fc;
            return Ok(true);
        }
        if self.btn_flip_x.touch(touch) {
            self.flip_x = !self.flip_x;
            return Ok(true);
        }
        if self.btn_fade_out.touch(touch) {
            self.fade_out = !self.fade_out;
            if self.fade_out {
                self.fade_in = false;
            }
            return Ok(true);
        }
        if self.btn_fade_in.touch(touch) {
            self.fade_in = !self.fade_in;
            if self.fade_in {
                self.fade_out = false;
            }
            return Ok(true);
        }
        if self.btn_nightcore.touch(touch) {
            self.nightcore = !self.nightcore;
            return Ok(true);
        }
        if self.btn_rainbow.touch(touch) {
            self.rainbow = !self.rainbow;
            return Ok(true);
        }
        if self.btn_hud_pause.touch(touch) {
            self.hud.show_pause = !self.hud.show_pause;
            return Ok(true);
        }
        if self.btn_hud_score.touch(touch) {
            self.hud.show_score = !self.hud.show_score;
            return Ok(true);
        }
        if self.btn_hud_combo.touch(touch) {
            self.hud.show_combo = !self.hud.show_combo;
            return Ok(true);
        }
        if self.btn_hud_acc.touch(touch) {
            self.hud.show_acc = !self.hud.show_acc;
            return Ok(true);
        }
        if self.btn_hud_name.touch(touch) {
            self.hud.show_name = !self.hud.show_name;
            return Ok(true);
        }
        if self.btn_hud_level.touch(touch) {
            self.hud.show_level = !self.hud.show_level;
            return Ok(true);
        }
        if self.btn_hud_bar.touch(touch) {
            self.hud.show_progress_bar = !self.hud.show_progress_bar;
            return Ok(true);
        }
        if self.btn_codec.touch(touch) {
            self.codec = match self.codec {
                VideoCodec::H264 => VideoCodec::H265,
                VideoCodec::H265 => VideoCodec::Av1,
                VideoCodec::Av1 => VideoCodec::H264,
            };
            return Ok(true);
        }
        if self.btn_back.touch(touch) {
            self.next_scene = Some(NextScene::Pop);
            return Ok(true);
        }
        if self.btn_start.touch(touch) {
            if let Some(rephi_path) = self.rephi_path.clone() {
                let width = self.custom_width;
                let height = self.custom_height;
                let fps = self.custom_fps;
                let output_path = rephi_path.with_extension("mp4");
                let cfg = OfflineRenderConfig {
                    rephi_path,
                    chart_override: None,
                    width,
                    height,
                    fps,
                    output_path,
                    show_touches: true,
                    skip_pause: self.skip_pause,
                    no_shader: self.no_shader,
                    disable_ap_fc: self.disable_ap_fc,
                    flip_x: self.flip_x,
                    fade_out: self.fade_out,
                    fade_in: self.fade_in,
                    nightcore: self.nightcore,
                    rainbow: self.rainbow,
                    hud: self.hud,
                    codec: self.codec,
                    encode_opts: EncodeAdvancedOptions::default(),
                    exit_on_finish: false,
                    show_progress_ui: true,
                };
                self.next_scene = Some(NextScene::Overlay(Box::new(OfflineRenderScene::new(cfg))));
            }
            return Ok(true);
        }
        Ok(true)
    }

    fn update(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if let Some((id, text)) = crate::scene::take_input() {
            match id.as_str() {
                "offline_res" => {
                    let parts: Vec<&str> = text
                        .trim()
                        .split(|c| c == 'x' || c == 'X' || c == ' ')
                        .filter(|s| !s.is_empty())
                        .collect();
                    if parts.len() == 2 {
                        if let (Ok(w), Ok(h)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                            self.custom_width = w.clamp(320, 7680) & !1;
                            self.custom_height = h.clamp(240, 4320) & !1;
                        }
                    }
                }
                "offline_fps" => {
                    if let Ok(fps) = text.trim().parse::<u32>() {
                        self.custom_fps = fps.clamp(15, 480);
                    }
                }
                _ => crate::scene::return_input(id, text),
            }
        }
        Ok(())
    }

    fn render(&mut self, _tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
            gl.quad_gl.render_pass(None);
            gl.quad_gl.viewport(None);
        }
        set_camera(&ui.camera());
        ui.fill_rect(ui.screen_rect(), Color::from_rgba(16, 18, 24, 255));

        let card = Rect::new(-0.84, -0.49, 1.68, 0.98);
        ui.fill_rect(card, Color::from_rgba(26, 30, 40, 245));

        ui.text("离线渲染 (.rephi)")
            .pos(0.0, -0.41)
            .anchor(0.5, 0.5)
            .size(0.62)
            .color(WHITE)
            .draw();

        // Row 1: File picker
        let y_file = -0.29;
        let file_label = self
            .rephi_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "未选择 .rephi 文件".to_string());
        ui.text(format!("回放文件: {file_label}"))
            .pos(-0.74, y_file)
            .anchor(0.0, 0.5)
            .size(0.35)
            .max_width(1.12)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_pick = Rect::new(0.46, y_file - 0.035, 0.28, 0.07);
        self.btn_pick.set(ui, r_pick);
        ui.fill_rect(r_pick, Color::from_rgba(55, 115, 185, 220));
        ui.text("选择文件")
            .pos(r_pick.center().x, r_pick.center().y)
            .anchor(0.5, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();

        // Row 2: Resolution & FPS (click value to type custom numbers!)
        let y_rf = -0.17;
        ui.text("分辨率:")
            .pos(-0.74, y_rf)
            .anchor(0.0, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();
        let r_re = Rect::new(-0.56, y_rf - 0.032, 0.30, 0.064);
        self.btn_res_edit.set(ui, r_re);
        ui.fill_rect(r_re, semi_white(0.12));
        ui.text(format!("{}x{}", self.custom_width, self.custom_height))
            .pos(r_re.center().x, r_re.center().y)
            .anchor(0.5, 0.5)
            .size(0.34)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_rp = Rect::new(-0.24, y_rf - 0.032, 0.08, 0.064);
        self.btn_res_prev.set(ui, r_rp);
        ui.fill_rect(r_rp, semi_white(0.16));
        ui.text("<").pos(r_rp.center().x, r_rp.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        let r_rn = Rect::new(-0.14, y_rf - 0.032, 0.08, 0.064);
        self.btn_res_next.set(ui, r_rn);
        ui.fill_rect(r_rn, semi_white(0.16));
        ui.text(">").pos(r_rn.center().x, r_rn.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        ui.text("帧率:")
            .pos(0.06, y_rf)
            .anchor(0.0, 0.5)
            .size(0.36)
            .color(WHITE)
            .draw();
        let r_fe = Rect::new(0.20, y_rf - 0.032, 0.32, 0.064);
        self.btn_fps_edit.set(ui, r_fe);
        ui.fill_rect(r_fe, semi_white(0.12));
        ui.text(format!("{} FPS", self.custom_fps))
            .pos(r_fe.center().x, r_fe.center().y)
            .anchor(0.5, 0.5)
            .size(0.34)
            .color(Color::from_rgba(140, 210, 255, 255))
            .draw();
        let r_fp = Rect::new(0.56, y_rf - 0.032, 0.08, 0.064);
        self.btn_fps_prev.set(ui, r_fp);
        ui.fill_rect(r_fp, semi_white(0.16));
        ui.text("<").pos(r_fp.center().x, r_fp.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        let r_fn = Rect::new(0.66, y_rf - 0.032, 0.08, 0.064);
        self.btn_fps_next.set(ui, r_fn);
        ui.fill_rect(r_fn, semi_white(0.16));
        ui.text(">").pos(r_fn.center().x, r_fn.center().y).anchor(0.5, 0.5).size(0.40).color(WHITE).draw();

        // Rows 3 & 4: 8 Option Toggles (4x2 grid)
        let draw_toggle = |ui: &mut Ui, btn: &mut RectButton, rect: Rect, label: &str, on: bool| {
            btn.set(ui, rect);
            let bg = if on {
                Color::from_rgba(48, 145, 220, 235)
            } else {
                Color::from_rgba(44, 50, 66, 235)
            };
            ui.fill_rect(rect, bg);
            let text = if on {
                format!("✓ {label}")
            } else {
                label.to_string()
            };
            ui.text(text)
                .pos(rect.center().x, rect.center().y)
                .anchor(0.5, 0.5)
                .size(0.33)
                .color(if on { WHITE } else { semi_white(0.75) })
                .draw();
        };

        let bw = 0.34;
        let bh = 0.068;
        let xs = [-0.74, -0.36, 0.02, 0.40];
        let y3 = -0.09;
        let y4 = -0.005;
        let y5 = 0.085;
        let y6 = 0.17;

        draw_toggle(ui, &mut self.btn_skip_pause, Rect::new(xs[0], y3, bw, bh), "跳过暂停", self.skip_pause);
        draw_toggle(ui, &mut self.btn_no_shader, Rect::new(xs[1], y3, bw, bh), "关闭着色器", self.no_shader);
        draw_toggle(ui, &mut self.btn_disable_ap_fc, Rect::new(xs[2], y3, bw, bh), "关闭AP/FC", self.disable_ap_fc);
        draw_toggle(ui, &mut self.btn_flip_x, Rect::new(xs[3], y3, bw, bh), "X轴反转", self.flip_x);

        draw_toggle(ui, &mut self.btn_fade_out, Rect::new(xs[0], y4, bw, bh), "上隐", self.fade_out);
        draw_toggle(ui, &mut self.btn_fade_in, Rect::new(xs[1], y4, bw, bh), "下隐", self.fade_in);
        draw_toggle(ui, &mut self.btn_nightcore, Rect::new(xs[2], y4, bw, bh), "夜店", self.nightcore);
        draw_toggle(ui, &mut self.btn_rainbow, Rect::new(xs[3], y4, bw, bh), "彩虹", self.rainbow);

        draw_toggle(ui, &mut self.btn_hud_pause, Rect::new(xs[0], y5, bw, bh), "暂停按钮", self.hud.show_pause);
        draw_toggle(ui, &mut self.btn_hud_score, Rect::new(xs[1], y5, bw, bh), "分数", self.hud.show_score);
        draw_toggle(ui, &mut self.btn_hud_combo, Rect::new(xs[2], y5, bw, bh), "连击", self.hud.show_combo);
        draw_toggle(ui, &mut self.btn_hud_acc, Rect::new(xs[3], y5, bw, bh), "完美度", self.hud.show_acc);

        draw_toggle(ui, &mut self.btn_hud_name, Rect::new(xs[0], y6, bw, bh), "歌名", self.hud.show_name);
        draw_toggle(ui, &mut self.btn_hud_level, Rect::new(xs[1], y6, bw, bh), "右下角等级", self.hud.show_level);
        draw_toggle(ui, &mut self.btn_hud_bar, Rect::new(xs[2], y6, bw, bh), "顶部进度条", self.hud.show_progress_bar);
        let codec_label = match self.codec {
            VideoCodec::H264 => "编码: H.264",
            VideoCodec::H265 => "编码: H.265",
            VideoCodec::Av1 => "编码: AV1",
        };
        draw_toggle(ui, &mut self.btn_codec, Rect::new(xs[3], y6, bw, bh), codec_label, true);

        // Bottom actions: Back & Start Render
        let y_act = 0.34;
        let r_back = Rect::new(-0.46, y_act, 0.38, 0.095);
        self.btn_back.set(ui, r_back);
        ui.fill_rect(r_back, semi_white(0.18));
        ui.text("返回")
            .pos(r_back.center().x, r_back.center().y)
            .anchor(0.5, 0.5)
            .size(0.42)
            .color(WHITE)
            .draw();

        let r_start = Rect::new(0.08, y_act, 0.38, 0.095);
        self.btn_start.set(ui, r_start);
        let can_start = self.rephi_path.is_some();
        ui.fill_rect(
            r_start,
            if can_start {
                Color::from_rgba(55, 165, 95, 235)
            } else {
                semi_white(0.10)
            },
        );
        ui.text("开始渲染")
            .pos(r_start.center().x, r_start.center().y)
            .anchor(0.5, 0.5)
            .size(0.42)
            .color(if can_start { WHITE } else { semi_white(0.4) })
            .draw();

        Ok(())
    }

    fn next_scene(&mut self, _tm: &mut TimeManager) -> NextScene {
        self.next_scene.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn make_raw_frame(
        res_time: f64,
        paused: bool,
        touches: &[(f32, f32)],
        judgements: &[MirrorJudgeEvent],
    ) -> Vec<u8> {
        let t_len = touches.len().min(32);
        let j_len = judgements.len().min(64);
        let mut out = Vec::new();
        out.push(1u8); // state_phase
        out.push(if paused { 1 } else { 0 });
        out.extend_from_slice(&res_time.to_le_bytes()); // tm_now
        out.extend_from_slice(&res_time.to_le_bytes()); // res_time
        out.push(t_len as u8);
        for &(x, y) in touches.iter().take(t_len) {
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
        }
        out.push(j_len as u8);
        for j in judgements.iter().take(j_len) {
            match *j {
                MirrorJudgeEvent::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect,
                } => {
                    out.push(0u8);
                    out.extend_from_slice(&time.to_le_bytes());
                    out.extend_from_slice(&line_id.to_le_bytes());
                    out.extend_from_slice(&note_id.to_le_bytes());
                    out.push(if perfect { 1 } else { 0 });
                    out.extend_from_slice(&0.0f32.to_le_bytes());
                }
                MirrorJudgeEvent::Judged {
                    time,
                    line_id,
                    note_id,
                    kind,
                    diff,
                } => {
                    out.push(1u8);
                    out.extend_from_slice(&time.to_le_bytes());
                    out.extend_from_slice(&line_id.to_le_bytes());
                    out.extend_from_slice(&note_id.to_le_bytes());
                    out.push(kind);
                    out.extend_from_slice(&(diff as f32).to_le_bytes());
                }
            }
        }
        out
    }

    #[test]
    pub(super) fn test_rephi_v3_pure_binary_pruned_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let rephi_path = tmp.path().join("sample.rephi");

        let mut info = ChartInfo::default();
        info.name = "Rrhar'il".to_string();
        info.level = "AT Lv.16".to_string();
        let mut cfg = Config::default();
        cfg.player_name = "Tester".to_string();
        cfg.speed = 1.25;
        cfg.mods.insert(Mods::FLIP_X);

        let frames = vec![
            // Empty frame (no touches, no judgements, pause unchanged) -> pruned
            make_raw_frame(0.50, false, &[], &[]),
            make_raw_frame(
                1.25,
                false,
                &[(0.1, -0.2), (-0.3, 0.4)],
                &[MirrorJudgeEvent::HoldStart {
                    time: 1.25,
                    line_id: 0,
                    note_id: 1,
                    perfect: true,
                }],
            ),
            // Duplicate touch coords with no judgements -> pruned
            make_raw_frame(1.27, false, &[(0.1, -0.2), (-0.3, 0.4)], &[]),
            make_raw_frame(
                2.50,
                false,
                &[(0.2, -0.1)],
                &[
                    MirrorJudgeEvent::Judged {
                        time: 2.50,
                        line_id: 0,
                        note_id: 1,
                        kind: 0,
                        diff: 0.008,
                    },
                    MirrorJudgeEvent::Judged {
                        time: 2.55,
                        line_id: 1,
                        note_id: 2,
                        kind: 1,
                        diff: -0.045,
                    },
                ],
            ),
        ];

        save_rephi_to_path(&rephi_path, "deadbeef12345678", &info, &cfg, &frames)
            .expect("save_rephi_to_path");

        // Verify pure binary RPHI header (not a ZIP), Zstd-9 flag, and raw hex hash bytes in EXIF
        let raw_bytes = std::fs::read(&rephi_path).unwrap();
        assert_eq!(&raw_bytes[0..4], b"RPHI");
        assert_eq!(raw_bytes[4], 3);
        assert_eq!(raw_bytes[5], REPHI_COMP_ZSTD9);
        // Raw 8-byte hash (0xdeadbeef12345678) stored directly as bytes inside uncompressed EXIF block
        let expected_hash_bytes = hex::decode("deadbeef12345678").unwrap();
        assert!(
            raw_bytes[12..].windows(expected_hash_bytes.len()).any(|w| w == expected_hash_bytes.as_slice()),
            "chart_hash must be stored as raw byte stream in EXIF header"
        );

        // Inspect meta only (without decompressing body)
        let inspected = inspect_rephi_manifest(&rephi_path).expect("inspect_rephi_manifest");
        assert_eq!(inspected.version, 3);
        assert_eq!(inspected.chart_hash, "deadbeef12345678");
        assert_eq!(inspected.chart_name, "Rrhar'il");
        assert_eq!(inspected.chart_level, "AT Lv.16");
        assert!(!inspected.has_embedded_chart);
        assert_eq!(inspected.summary.perfect, 1);
        assert_eq!(inspected.summary.good, 1);
        assert_eq!(inspected.summary.hold_starts, 1);
        assert_eq!(inspected.summary.touch_frames, 2);
        assert_eq!(inspected.summary.total_touches, 3);
        assert_eq!(inspected.summary.total_frames, 4);

        // Verify loading with explicit chart directory override succeeds and restores judgements/touches/config
        let fake_chart_dir = tmp.path().join("chart_dir");
        std::fs::create_dir_all(&fake_chart_dir).unwrap();
        let (loaded_m, loaded_events, resolved_dir) =
            load_rephi(&rephi_path, Some(&fake_chart_dir)).expect("load_rephi with override");
        assert_eq!(loaded_m.chart_hash, "deadbeef12345678");
        assert_eq!(loaded_m.config.player_name, "Tester");
        assert!((loaded_m.config.speed - 1.25).abs() < 1e-5);
        assert!(loaded_m.config.mods.contains(Mods::FLIP_X));
        assert_eq!(loaded_m.device_resolution(), None);

        // Backfill real device resolution (2800x1840) and verify EXIF fast-inspect + full load + idempotency
        let updated = backfill_rephi_device_resolution(&rephi_path, 2800, 1840, false)
            .expect("backfill device resolution");
        assert!(updated);
        let skipped = backfill_rephi_device_resolution(&rephi_path, 1920, 1080, false)
            .expect("idempotent backfill");
        assert!(!skipped);
        let inspected2 = inspect_rephi_manifest(&rephi_path).expect("inspect after backfill");
        assert_eq!(inspected2.device_width, 2800);
        assert_eq!(inspected2.device_height, 1840);
        let (loaded_m2, _, _) = load_rephi(&rephi_path, Some(&fake_chart_dir)).expect("load after backfill");
        assert_eq!(loaded_m2.device_resolution(), Some((2800, 1840)));
        assert!((loaded_m2.effective_aspect_ratio() - (2800.0 / 1840.0)).abs() < 1e-5);
        assert_eq!(loaded_m.judgements.len(), 3);
        assert_eq!(loaded_m.touches.len(), 2);
        assert!(!loaded_events.is_empty());
        assert_eq!(resolved_dir, fake_chart_dir);
    }

    #[test]
    pub(super) fn test_sanitize_chart_hash_blocks_path_traversal() {
        assert_eq!(sanitize_chart_hash_dir_name("../../../Windows/System32"), "WindowsSystem32");
        assert_eq!(sanitize_chart_hash_dir_name("..\\..\\evil"), "evil");
        assert_eq!(sanitize_chart_hash_dir_name("   /..   "), "unknown_chart");
        assert_eq!(sanitize_chart_hash_dir_name("ab12_CD-34"), "ab12_CD-34");
    }

    #[test]
    pub(super) fn test_rephi_v1_zip_slip_blocked_and_manifest_fallback_replay() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let canary = tmp.path().join("escaped_evil.txt");
        let rephi_path = tmp.path().join("legacy_malicious.rephi");

        let manifest = RephiManifest {
            version: 2,
            chart_hash: "../../escape_attempt".to_string(),
            chart_name: "TestSong".to_string(),
            recorded_at: "2026-12-26T20:00:00+08:00".to_string(),
            info: ChartInfo::default(),
            config: Config::default(),
            duration: 12.5,
            device_width: 0,
            device_height: 0,
            summary: RephiStats {
                perfect: 1,
                good: 0,
                bad: 0,
                miss: 0,
                hold_starts: 0,
                touch_frames: 1,
                total_touches: 1,
                total_frames: 1,
            },
            judgements: vec![RephiJudgeRecord::Judged {
                time: 1.0,
                line_id: 0,
                note_id: 0,
                kind: 0,
                diff: 0.002,
            }],
            touches: vec![RephiTouchFrame {
                time: 1.0,
                paused: false,
                points: vec![[0.0, 0.0]],
            }],
        };

        {
            use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
            let f = File::create(&rephi_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zw.start_file("manifest.json", opts).unwrap();
            zw.write_all(serde_json::to_string(&manifest).unwrap().as_bytes()).unwrap();
            zw.start_file("chart/info.yml", opts).unwrap();
            zw.write_all(b"name: TestSong\n").unwrap();
            zw.start_file("chart/../../escaped_evil.txt", opts).unwrap();
            zw.write_all(b"pwned").unwrap();
            zw.finish().unwrap();
        }

        let (_m, events, extracted_dir) = load_rephi(&rephi_path, None).expect("load_rephi v1");
        assert!(!canary.exists(), "Zip-Slip entry must not escape work_dir");
        assert!(extracted_dir.join("info.yml").exists());
        assert!(
            extracted_dir.ends_with("escape_attempt"),
            "chart_hash directory must be sanitized: {}",
            extracted_dir.display()
        );
        assert!(!events.is_empty());
    }

    #[test]
    pub(super) fn test_migrate_legacy_phira_core_v1_with_string_mods_and_embedded_chart() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache_root = tmp.path().join("mirror_charts");
        let rephi_path = tmp.path().join("legacy_v1.rephi");

        let legacy_json = r#"{
            "version": 1,
            "chart_hash": "9e31f445a2ba410d25f95af2",
            "chart_name": "LegacyChart",
            "recorded_at": "2026-12-18T22:50:11+08:00",
            "info": {
                "id": 4103,
                "name": "LegacyChart",
                "difficulty": 13.2,
                "level": "IN Lv.13",
                "charter": "CharterA",
                "composer": "ComposerB",
                "illustrator": "IllustC",
                "chart": "chart.json",
                "music": "song.mp3",
                "illustration": "bg.jpg",
                "holdPartialCover": true,
                "useAttachUiFix": true
            },
            "config": {
                "mods": "FLIP_X | NIGHTCORE",
                "playerName": "PlayerOne",
                "playerRks": 15.5,
                "speed": 1.1,
                "noteScale": 0.95,
                "doubleHint": true,
                "particle": false
            }
        }"#;

        let frames = vec![make_raw_frame(
            1.5,
            false,
            &[(0.25, -0.25)],
            &[MirrorJudgeEvent::Judged {
                time: 1.5,
                line_id: 2,
                note_id: 7,
                kind: 0,
                diff: 0.003,
            }],
        )];
        {
            use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
            let f = File::create(&rephi_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zw.start_file("manifest.json", opts).unwrap();
            zw.write_all(legacy_json.as_bytes()).unwrap();
            zw.start_file("replay.bin", opts).unwrap();
            for fr in &frames {
                zw.write_all(&(fr.len() as u32).to_le_bytes()).unwrap();
                zw.write_all(fr).unwrap();
            }
            zw.start_file("chart/chart.json", opts).unwrap();
            zw.write_all(b"{}").unwrap();
            zw.finish().unwrap();
        }

        let rep = migrate_rephi_file_to_v3(&rephi_path, &cache_root).expect("migrate v1->v3");
        assert!(!rep.already_v3);
        assert!(rep.extracted_chart);
        let chart_dir = rep.chart_dir.expect("chart_dir");
        assert!(chart_dir.join("chart.json").exists());
        assert!(chart_dir.join("info.yml").exists());
        assert!(chart_dir.join(".complete").exists());

        let m = read_v3_file(&rephi_path, true).unwrap().unwrap();
        assert_eq!(m.version, 3);
        assert_eq!(m.chart_hash, "9e31f445a2ba410d25f95af2");
        assert_eq!(m.info.id, Some(4103));
        assert_eq!(m.info.charter, "CharterA");
        assert!(m.info.hold_partial_cover);
        assert_eq!(m.info.use_attach_ui_fix, Some(true));
        assert!(m.config.mods.contains(Mods::FLIP_X));
        assert!(m.config.mods.contains(Mods::NIGHTCORE));
        assert_eq!(m.config.player_name, "PlayerOne");
        assert!(!m.config.particle);
        assert_eq!(m.judgements.len(), 1);
        assert_eq!(m.touches.len(), 1);

        // Second migration call must be idempotent no-op
        let rep2 = migrate_rephi_file_to_v3(&rephi_path, &cache_root).expect("idempotent");
        assert!(rep2.already_v3);
    }

    #[test]
    pub(super) fn test_decode_fast_frame_truncation_safety() {
        assert!(decode_fast_frame(&[]).is_none());
        assert!(decode_fast_frame(&[0u8; 4]).is_none());
        // Claim 50 touch points in a 15-byte buffer -> must return None without panicking
        let mut corrupt = Vec::new();
        corrupt.extend_from_slice(&1.0f64.to_le_bytes());
        corrupt.push(0); // paused
        corrupt.extend_from_slice(&50u16.to_le_bytes()); // 50 touches claimed
        assert!(decode_fast_frame(&corrupt).is_none());
    }
}
