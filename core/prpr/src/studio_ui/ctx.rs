//! Logical-pixel `StudioCtx` layout context and Studio UI widgets.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy)]
pub struct StudioCtx {
    pub win_w: f32,
    pub win_h: f32,
    pub top: f32,
    pub dpi: f32,
    pub lw: f32,
    pub lh: f32,
    pub mx: f32,
    pub my: f32,
    pub clicked: bool,
    pub released: bool,
    pub right_clicked: bool,
    pub down: bool,
    pub wheel_y: f32,
    /// True when the active/most-recent pointer input is touch rather than mouse.
    pub is_touch: bool,
    /// Number of currently active (non-ended) touch fingers.
    pub touch_count: usize,
    /// Two-finger pinch scale ratio for this frame (`> 1.0` zoom in, `< 1.0` zoom out).
    pub pinch_ratio: f32,
    /// Two-finger midpoint in logical pixels `(cx, cy)` when `multi_touch_active`.
    pub pinch_center: Option<(f32, f32)>,
    /// Two-finger midpoint translation delta `(dx, dy)` in logical pixels for this frame.
    pub pinch_pan_delta: (f32, f32),
    /// True when 2+ fingers are active on screen.
    pub multi_touch_active: bool,
}

impl StudioCtx {
    pub fn new() -> Self {
        #[derive(Default)]
        struct TouchTracker {
            primary_id: Option<u64>,
            scroll_anchor: Option<(f32, f32)>,
            last_pinch: Option<(f32, f32, f32)>,
            last_mouse: Option<(f32, f32)>,
            last_was_touch: bool,
            ignored_touch_ids: Vec<u64>,
        }
        thread_local! {
            static TOUCH_STATE: std::cell::RefCell<TouchTracker> =
                std::cell::RefCell::new(TouchTracker::default());
        }
        let (pw, ph) = unsafe { get_internal_gl() }.quad_context.screen_size();
        let win_w = pw.max(1.0);
        let win_h = ph.max(1.0);
        let raw_dpi = unsafe { get_internal_gl() }
            .quad_context
            .dpi_scale()
            .clamp(1.0, 4.0);
        #[cfg(target_env = "ohos")]
        let dpi = miniquad::native::ohos::display_density().clamp(1.0, 4.0);
        #[cfg(not(target_env = "ohos"))]
        let dpi = raw_dpi;
        // macroquad divides mouse_position()/touches() by `raw_dpi`; rescale by `raw_dpi / dpi`
        // so OHOS (where `raw_dpi == 1.0` for prpr Judge parity) maps cleanly into logical pixels.
        let ptr_scale = raw_dpi / dpi;
        let (raw_mx, raw_my) = mouse_position();
        let (mut mx, mut my) = (raw_mx * ptr_scale, raw_my * ptr_scale);
        let (_, mut wy) = mouse_wheel();
        let mouse_clicked = is_mouse_button_pressed(MouseButton::Left);
        let mouse_released = is_mouse_button_released(MouseButton::Left);
        let mouse_down = is_mouse_button_down(MouseButton::Left);
        let mut clicked = mouse_clicked;
        let mut released = mouse_released;
        let mut down = mouse_down;
        let mut is_touch = false;
        let mut touch_count = 0usize;
        let mut pinch_ratio = 1.0f32;
        let mut pinch_center: Option<(f32, f32)> = None;
        let mut pinch_pan_delta = (0.0f32, 0.0f32);
        let mut multi_touch_active = false;

        let all_touches = touches();
        TOUCH_STATE.with(|st| {
            let mut state = st.borrow_mut();

            // Prune ignored IDs that are no longer present in macroquad's touch list
            state
                .ignored_touch_ids
                .retain(|id| all_touches.iter().any(|t| t.id == *id));

            // On desktop platforms (touchpad / trackpad environments), if mouse/wheel activity
            // arrives while a touch point is stuck in `Stationary`, ignore that phantom touch ID
            // so PLP never gets locked in a perpetual pressed state.
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
            {
                let mouse_moved = state
                    .last_mouse
                    .map(|(lx, ly)| (raw_mx - lx).hypot(raw_my - ly) > 2.0)
                    .unwrap_or(false);
                let pointer_activity =
                    mouse_moved || wy.abs() > 0.001 || mouse_clicked || mouse_released;
                if pointer_activity {
                    for t in &all_touches {
                        if matches!(t.phase, TouchPhase::Stationary)
                            && !state.ignored_touch_ids.contains(&t.id)
                        {
                            state.ignored_touch_ids.push(t.id);
                            if state.primary_id == Some(t.id) {
                                state.primary_id = None;
                                state.scroll_anchor = None;
                            }
                        }
                    }
                }
            }

            let active: Vec<(u64, f32, f32, TouchPhase)> = all_touches
                .iter()
                .filter(|t| {
                    !state.ignored_touch_ids.contains(&t.id)
                        && !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                })
                .map(|t| (t.id, t.position.x * ptr_scale, t.position.y * ptr_scale, t.phase))
                .collect();
            let ended: Vec<(u64, f32, f32)> = all_touches
                .iter()
                .filter(|t| {
                    !state.ignored_touch_ids.contains(&t.id)
                        && matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                })
                .map(|t| (t.id, t.position.x * ptr_scale, t.position.y * ptr_scale))
                .collect();

            if !active.is_empty() || !ended.is_empty() {
                state.last_was_touch = true;
                is_touch = true;
                touch_count = active.len();
                // Touch takes ownership of pointer state; suppress any OS-emulated mouse click on the same frame
                clicked = false;
                released = false;
                down = false;

                if active.len() >= 2 {
                    multi_touch_active = true;
                    let (_, x0, y0, _) = active[0];
                    let (_, x1, y1, _) = active[1];
                    let dist = (x1 - x0).hypot(y1 - y0).max(1.0);
                    let cx = (x0 + x1) * 0.5;
                    let cy = (y0 + y1) * 0.5;
                    if let Some((prev_dist, prev_cx, prev_cy)) = state.last_pinch {
                        if prev_dist > 1.0 {
                            pinch_ratio = (dist / prev_dist).clamp(0.5, 2.0);
                        }
                        pinch_pan_delta = (cx - prev_cx, cy - prev_cy);
                    }
                    state.last_pinch = Some((dist, cx, cy));
                    state.primary_id = None;
                    state.scroll_anchor = None;
                    pinch_center = Some((cx, cy));
                    mx = cx;
                    my = cy;
                    down = true;
                } else if active.len() == 1 {
                    let was_pinch = state.last_pinch.is_some();
                    state.last_pinch = None;
                    let (id, tx, ty, phase) = active[0];
                    match phase {
                        TouchPhase::Started => {
                            state.primary_id = Some(id);
                            state.scroll_anchor = Some((tx, ty));
                            mx = tx;
                            my = ty;
                            clicked = !was_pinch;
                            down = true;
                        }
                        TouchPhase::Moved | TouchPhase::Stationary => {
                            if state.primary_id.is_none() && !was_pinch {
                                state.primary_id = Some(id);
                                state.scroll_anchor = Some((tx, ty));
                                // If the initial Started phase was merged into Moved/Stationary
                                // on the same frame, still deliver `clicked` so buttons & tracks respond.
                                clicked = true;
                            }
                            if state.primary_id == Some(id) {
                                if phase == TouchPhase::Moved {
                                    if let Some((prev_x, prev_y)) = state.scroll_anchor {
                                        let dx = tx - prev_x;
                                        let dy = ty - prev_y;
                                        if dy.abs() > 14.0 && dy.abs() > dx.abs() * 1.35 {
                                            wy += if dy > 0.0 { 1.0 } else { -1.0 };
                                            state.scroll_anchor = Some((tx, ty));
                                        }
                                    } else {
                                        state.scroll_anchor = Some((tx, ty));
                                    }
                                }
                                mx = tx;
                                my = ty;
                                down = true;
                            }
                        }
                        TouchPhase::Ended | TouchPhase::Cancelled => {}
                    }
                } else {
                    // All fingers lifted this frame
                    let was_pinch = state.last_pinch.is_some();
                    state.last_pinch = None;
                    if let Some((eid, ex, ey)) = ended
                        .iter()
                        .copied()
                        .find(|(id, _, _)| state.primary_id == Some(*id))
                        .or_else(|| ended.first().copied())
                    {
                        if !was_pinch && (state.primary_id == Some(eid) || state.primary_id.is_none()) {
                            mx = ex;
                            my = ey;
                            if state.primary_id.is_none() {
                                // Single-frame tap (Started + Ended arrived together)
                                clicked = true;
                            }
                            released = true;
                        }
                    }
                    state.primary_id = None;
                    state.scroll_anchor = None;
                }
            } else {
                state.last_pinch = None;
                let mouse_moved = state
                    .last_mouse
                    .map(|(lx, ly)| (raw_mx - lx).hypot(raw_my - ly) > 1.5)
                    .unwrap_or(false);
                if mouse_clicked || mouse_down || mouse_released || wy.abs() > 0.001 || mouse_moved {
                    state.last_was_touch = false;
                }
                is_touch = state.last_was_touch;
            }
            state.last_mouse = Some((raw_mx, raw_my));
        });

        Self {
            win_w,
            win_h,
            top: win_h / win_w,
            dpi,
            lw: win_w / dpi,
            lh: win_h / dpi,
            mx,
            my,
            clicked,
            released,
            right_clicked: is_mouse_button_pressed(MouseButton::Right),
            down,
            wheel_y: wy,
            is_touch,
            touch_count,
            pinch_ratio,
            pinch_center,
            pinch_pan_delta,
            multi_touch_active,
        }
    }

    #[inline]
    pub fn ux(&self, lx: f32) -> f32 {
        -1.0 + (lx * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn inv_ux(&self, ux_val: f32) -> f32 {
        ((ux_val + 1.0) * 0.5 * self.win_w) / self.dpi
    }

    #[inline]
    pub fn uy(&self, ly: f32) -> f32 {
        -self.top + (ly * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn us(&self, lv: f32) -> f32 {
        (lv * self.dpi) * (2.0 / self.win_w)
    }

    #[inline]
    pub fn rect(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> Rect {
        Rect::new(self.ux(lx), self.uy(ly), self.us(lw), self.us(lh))
    }

    #[inline]
    pub fn tsz(&self, px: f32) -> f32 {
        ((px + 1.2) * self.dpi) / (0.04 * self.win_w)
    }

    #[inline]
    pub fn hovered(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> bool {
        if self.is_touch && !self.down && !self.released {
            return false;
        }
        self.mx >= lx && self.mx < lx + lw && self.my >= ly && self.my < ly + lh
    }

    /// Execute `f` clipped strictly to logical rectangle `(x, y, w, h)`.
    pub fn with_scissor<F: FnOnce(&mut Ui)>(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, f: F) {
        ui.scissor(self.rect(x, y, w, h), f);
    }

    pub fn fill(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, h), col);
    }

    pub fn stroke_box(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, t: f32, col: Color) {
        ui.fill_rect(self.rect(x, y, w, t), col);
        ui.fill_rect(self.rect(x, y + h - t, w, t), col);
        ui.fill_rect(self.rect(x, y + t, t, (h - t * 2.0).max(0.0)), col);
        ui.fill_rect(self.rect(x + w - t, y + t, t, (h - t * 2.0).max(0.0)), col);
    }

    pub fn card(&self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, bg: Color, border: Color) {
        ui.fill_rect(self.rect(x, y, w, h), bg);
        self.stroke_box(ui, x, y, w, h, 1.0, border);
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, thick: f32, col: Color) {
        draw_line(
            self.ux(x0),
            self.uy(y0),
            self.ux(x1),
            self.uy(y1),
            self.us(thick),
            col,
        );
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, col: Color) {
        draw_circle(self.ux(cx), self.uy(cy), self.us(r), col);
    }

    pub fn circle_lines(&self, cx: f32, cy: f32, r: f32, thick: f32, col: Color) {
        draw_circle_lines(self.ux(cx), self.uy(cy), self.us(r), self.us(thick), col);
    }

    pub fn diag_cross(&self, ui: &mut Ui, cx: f32, cy: f32, half: f32, thick: f32, col: Color) {
        let ht = thick * 0.5 * 0.7071;
        let seg = |ui: &mut Ui, x0: f32, y0: f32, x1: f32, y1: f32, nx: f32, ny: f32| {
            let mut b = ui.builder(col);
            b.add(self.ux(x0 - nx), self.uy(y0 - ny));
            b.add(self.ux(x0 + nx), self.uy(y0 + ny));
            b.add(self.ux(x1 + nx), self.uy(y1 + ny));
            b.add(self.ux(x1 - nx), self.uy(y1 - ny));
            b.triangle(0, 1, 2);
            b.triangle(0, 2, 3);
            b.commit();
        };
        seg(ui, cx - half, cy - half, cx + half, cy + half, -ht, ht);
        seg(ui, cx + half, cy - half, cx - half, cy + half, ht, ht);
    }

    pub fn section_header(&self, ui: &mut Ui, x: f32, cy: f32, w: f32, title: &str, right_tag: &str) {
        // Clean vertical 3px studio accent bar
        self.fill(ui, x, cy - 6.5, 2.8, 13.0, StudioTheme::ACCENT);
        ui.text(title)
            .pos(self.ux(x + 9.5), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(12.5))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        if !right_tag.is_empty() {
            ui.text(right_tag)
                .pos(self.ux(x + w), self.uy(cy))
                .anchor(1.0, 0.5)
                .no_baseline()
                .size(self.tsz(10.5))
                .color(StudioTheme::TEXT_MUTED)
                .draw_using(&CODE_FONT);
        }
    }

    pub fn pill_badge(&self, ui: &mut Ui, x: f32, cy: f32, label: &str, fg: Color, bg: Color, border: Color, code: bool) -> f32 {
        let sz = self.tsz(10.8);
        let m = if code {
            ui.text(label).size(sz).no_baseline().measure_using(&CODE_FONT)
        } else {
            ui.text(label).size(sz).no_baseline().measure_using(&BOLD_FONT)
        };
        let text_w = (m.w / (2.0 / self.win_w)) / self.dpi;
        let w = (text_w + 16.0).max(34.0);
        let h = 20.0;
        self.card(ui, x, cy - h * 0.5, w, h, bg, border);
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(cy))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(sz)
            .color(fg);
        if code {
            tb.draw_using(&CODE_FONT);
        } else {
            tb.draw_using(&BOLD_FONT);
        }
        w
    }

    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
    ) -> bool {
        self.button_inner(ui, x, y, w, h, label, style, enabled, font_px, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn code_button(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
    ) -> bool {
        self.button_inner(ui, x, y, w, h, label, style, enabled, font_px, true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn button_inner(
        &self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        style: BtnStyle,
        enabled: bool,
        font_px: f32,
        use_code: bool,
    ) -> bool {
        let hov = enabled && self.hovered(x, y, w, h);
        let (bg, border, fg) = if !enabled {
            (
                Color::new(0.055, 0.072, 0.105, 0.72),
                Color::new(0.45, 0.55, 0.70, 0.10),
                StudioTheme::TEXT_MUTED,
            )
        } else {
            match style {
                BtnStyle::Primary => (
                    if hov { StudioTheme::ACCENT_FILL_HOVER } else { StudioTheme::ACCENT_FILL },
                    StudioTheme::BORDER_ACCENT,
                    WHITE,
                ),
                BtnStyle::Active => (
                    if hov {
                        Color::new(0.11, 0.38, 0.62, 0.85)
                    } else {
                        Color::new(0.09, 0.31, 0.52, 0.78)
                    },
                    Color::new(0.32, 0.76, 0.98, 0.68),
                    StudioTheme::TEXT_PRIMARY,
                ),
                BtnStyle::Emerald => (
                    if hov { StudioTheme::EMERALD_FILL_HOVER } else { StudioTheme::EMERALD_FILL },
                    Color::new(0.36, 0.92, 0.68, 0.68),
                    WHITE,
                ),
                BtnStyle::Danger => (
                    if hov { StudioTheme::ROSE_FILL_HOVER } else { StudioTheme::ROSE_FILL },
                    Color::new(0.98, 0.45, 0.54, 0.68),
                    WHITE,
                ),
                BtnStyle::Ghost => (
                    if hov {
                        Color::new(1.0, 1.0, 1.0, 0.07)
                    } else {
                        Color::new(0.0, 0.0, 0.0, 0.0)
                    },
                    if hov { StudioTheme::BORDER_DEFAULT } else { Color::new(0.0, 0.0, 0.0, 0.0) },
                    if hov { StudioTheme::TEXT_PRIMARY } else { StudioTheme::TEXT_SECONDARY },
                ),
                BtnStyle::Secondary => (
                    if hov {
                        Color::new(0.11, 0.15, 0.22, 0.96)
                    } else {
                        Color::new(0.075, 0.102, 0.154, 0.92)
                    },
                    if hov { StudioTheme::BORDER_STRONG } else { StudioTheme::BORDER_DEFAULT },
                    StudioTheme::TEXT_PRIMARY,
                ),
            }
        };
        if bg.a > 0.001 || border.a > 0.001 {
            self.card(ui, x, y, w, h, bg, border);
            if enabled && style != BtnStyle::Ghost {
                // Subtle top specular highlight hairline
                self.fill(ui, x + 1.0, y + 1.0, (w - 2.0).max(0.0), 1.0, Color::new(1.0, 1.0, 1.0, 0.06));
            }
        }
        let mut tb = ui
            .text(label)
            .pos(self.ux(x + w * 0.5), self.uy(y + h * 0.5))
            .anchor(0.5, 0.5)
            .no_baseline()
            .max_width(self.us((w - 10.0).max(8.0)))
            .size(self.tsz(font_px))
            .color(fg);
        if use_code {
            tb.draw_using(&CODE_FONT);
        } else if matches!(style, BtnStyle::Primary | BtnStyle::Emerald | BtnStyle::Danger | BtnStyle::Active) {
            tb.draw_using(&BOLD_FONT);
        } else {
            tb.draw();
        }
        hov && self.clicked
    }

    /// Unified frameless window titlebar for `PLP`, `PLD`, `PLH`, and `PLR`.
    /// Returns `true` if `"返回导播台"` was clicked (when `standalone == false`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_window_titlebar(
        &self,
        ui: &mut Ui,
        icons: &mut StudioIcons,
        title: &str,
        role_code: &str,
        subtitle: Option<(&str, Color)>,
        status_pill: Option<(&str, Color, Color, Color)>,
        allow_maximize: bool,
        standalone: bool,
    ) -> bool {
        icons.ensure();

        let cap_count = if allow_maximize { 3.0 } else { 2.0 };
        let has_right_captions = standalone
            && cfg!(any(
                target_os = "windows",
                all(target_os = "linux", not(target_env = "ohos"))
            ));
        let right_reserved = if standalone {
            if has_right_captions {
                STUDIO_CAPTION_W * cap_count
            } else {
                0.0
            }
        } else {
            116.0
        };

        if standalone {
            #[cfg(any(
                target_os = "windows",
                target_os = "macos",
                all(target_os = "linux", not(target_env = "ohos"))
            ))]
            miniquad::native::custom_chrome::set_metrics(
                (STUDIO_TITLEBAR_H * self.dpi).round() as i32,
                (right_reserved * self.dpi).round() as i32,
            );
        }

        self.fill(ui, 0.0, 0.0, self.lw, STUDIO_TITLEBAR_H, StudioTheme::BG_TITLEBAR);
        self.fill(
            ui,
            0.0,
            STUDIO_TITLEBAR_H - 1.0,
            self.lw,
            1.0,
            StudioTheme::BORDER_SUBTLE,
        );

        let cy = (STUDIO_TITLEBAR_H - 1.0) * 0.5;
        let mut x = if standalone && cfg!(target_os = "macos") {
            76.0
        } else {
            12.0
        };

        if let Some(icon) = icons.pick(18.0, self.dpi) {
            let ir = self.rect(x, cy - 9.0, 18.0, 18.0);
            ui.fill_rect(ir, (icon, ir, ScaleType::Fit, WHITE));
            x += 25.0;
        }

        let tr = ui
            .text(title)
            .pos(self.ux(x), self.uy(cy))
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(self.tsz(13.8))
            .color(StudioTheme::TEXT_PRIMARY)
            .draw_using(&BOLD_FONT);
        x = self.inv_ux(tr.right()) + 9.0;

        if !role_code.is_empty() {
            let bw = self.pill_badge(
                ui,
                x,
                cy,
                role_code,
                StudioTheme::ACCENT,
                Color::new(0.08, 0.28, 0.44, 0.45),
                Color::new(0.22, 0.74, 0.97, 0.42),
                true,
            );
            x += bw + 10.0;
        }

        if let Some((pill_txt, fg, bg, border)) = status_pill {
            if x + 120.0 < self.lw - right_reserved {
                let bw = self.pill_badge(ui, x, cy, pill_txt, fg, bg, border, true);
                x += bw + 12.0;
            }
        }

        if let Some((sub, col)) = subtitle {
            let avail = self.lw - right_reserved - x - 14.0;
            if avail > 60.0 {
                ui.text(sub)
                    .pos(self.ux(x), self.uy(cy))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(self.us(avail))
                    .size(self.tsz(12.2))
                    .color(col)
                    .draw();
            }
        }

        let mut back_clicked = false;
        if standalone {
            #[cfg(any(
                target_os = "windows",
                all(target_os = "linux", not(target_env = "ohos"))
            ))]
            {
                let h = STUDIO_TITLEBAR_H - 1.0;
                let bx_cls = self.lw - STUDIO_CAPTION_W;
                let bx_max = if allow_maximize {
                    Some(bx_cls - STUDIO_CAPTION_W)
                } else {
                    None
                };
                let bx_min = bx_max.unwrap_or(bx_cls) - STUDIO_CAPTION_W;

                // Minimize
                let hov_min = self.hovered(bx_min, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                if hov_min {
                    self.fill(ui, bx_min, 0.0, STUDIO_CAPTION_W, h, Color::new(1.0, 1.0, 1.0, 0.08));
                    if self.clicked {
                        miniquad::native::custom_chrome::minimize();
                    }
                }
                let ico_col = Color::new(0.88, 0.92, 0.98, 0.92);
                self.fill(
                    ui,
                    bx_min + STUDIO_CAPTION_W * 0.5 - 5.0,
                    cy - 0.6,
                    10.0,
                    1.25,
                    ico_col,
                );

                // Maximize / Restore
                if let Some(bmax) = bx_max {
                    let hov_max = self.hovered(bmax, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                    if hov_max {
                        self.fill(ui, bmax, 0.0, STUDIO_CAPTION_W, h, Color::new(1.0, 1.0, 1.0, 0.08));
                        if self.clicked {
                            miniquad::native::custom_chrome::toggle_maximize();
                        }
                    }
                    let is_max = miniquad::native::custom_chrome::is_maximized();
                    let mcx = bmax + STUDIO_CAPTION_W * 0.5;
                    if is_max {
                        self.stroke_box(
                            ui,
                            mcx - 3.0,
                            cy - 5.0,
                            8.0,
                            8.0,
                            1.15,
                            Color::new(0.82, 0.88, 0.96, 0.78),
                        );
                        self.fill(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, StudioTheme::BG_TITLEBAR);
                        self.stroke_box(ui, mcx - 5.0, cy - 3.0, 8.0, 8.0, 1.2, ico_col);
                    } else {
                        self.stroke_box(ui, mcx - 5.0, cy - 5.0, 10.0, 10.0, 1.2, ico_col);
                    }
                }

                // Close
                let hov_cls = self.hovered(bx_cls, 0.0, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H);
                if hov_cls {
                    self.fill(
                        ui,
                        bx_cls,
                        0.0,
                        STUDIO_CAPTION_W,
                        h,
                        Color::from_rgba(232, 17, 35, 240),
                    );
                    if self.clicked {
                        miniquad::native::custom_chrome::close();
                    }
                }
                let ccx = bx_cls + STUDIO_CAPTION_W * 0.5;
                self.diag_cross(ui, ccx, cy, 4.6, 1.35, if hov_cls { WHITE } else { ico_col });
            }
        } else if self.button(
            ui,
            self.lw - 108.0,
            5.0,
            98.0,
            25.0,
            "← 返回导播台",
            BtnStyle::Secondary,
            true,
            11.5,
        ) {
            back_clicked = true;
        }

        back_clicked
    }
}

