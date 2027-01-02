//! Studio Bus UI scenes (`PlsStatusScene` and `PlrControlPanel`).

#[allow(unused_imports)]
use super::*;

#[cfg(feature = "server")]
pub struct PlsStatusScene {
    lan_ip: String,
    valid_ips: Vec<(String, String)>,
    last_refresh: Instant,
    btn_mode: crate::ui::RectButton,
}

#[cfg(feature = "server")]
impl Default for PlsStatusScene {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "server")]
impl PlsStatusScene {
    pub fn new() -> Self {
        Self {
            lan_ip: crate::mirror::get_local_lan_ip(),
            valid_ips: crate::mirror::get_valid_lan_ips(),
            last_refresh: Instant::now(),
            btn_mode: crate::ui::RectButton::new(),
        }
    }
}

#[cfg(feature = "server")]
impl crate::scene::Scene for PlsStatusScene {
    fn touch(&mut self, _tm: &mut crate::time::TimeManager, touch: &macroquad::prelude::Touch) -> anyhow::Result<bool> {
        if self.btn_mode.touch(touch) {
            let next = !crate::mirror::host_tournament_mode();
            execute_studio_command_locally(StudioCommand::SetTournamentMode(next));
            return Ok(true);
        }
        Ok(false)
    }

    fn update(&mut self, _tm: &mut crate::time::TimeManager) -> anyhow::Result<()> {
        if self.last_refresh.elapsed().as_secs() >= 3 {
            self.last_refresh = Instant::now();
            self.lan_ip = crate::mirror::get_local_lan_ip();
            self.valid_ips = crate::mirror::get_valid_lan_ips();
            crate::weblive::set_lan_ip(self.lan_ip.clone());
        }
        Ok(())
    }

    fn render(&mut self, _tm: &mut crate::time::TimeManager, ui: &mut crate::ui::Ui) -> anyhow::Result<()> {
        use crate::core::{BOLD_FONT, PGR_FONT};
        use macroquad::prelude::*;

        set_camera(&ui.camera());
        let top = ui.top;
        ui.fill_rect(Rect::new(-1.0, -top, 2.0, top * 2.0), Color::from_rgba(8, 12, 20, 255));

        let card = Rect::new(-0.86, -top + 0.08, 1.72, (top * 2.0 - 0.16).max(0.5));
        ui.fill_rect(card, Color::from_rgba(12, 18, 30, 245));
        ui.fill_rect(Rect::new(card.x, card.y, card.w, 0.008), Color::from_rgba(72, 210, 255, 245));

        ui.text("PhiLive Server (PLS)")
            .pos(card.x + 0.06, card.y + 0.08)
            .anchor(0.0, 0.5)
            .no_baseline()
            .size(0.68)
            .color(WHITE)
            .draw_using(&BOLD_FONT);

        let is_tm = crate::mirror::host_tournament_mode();
        let mode_lbl = if is_tm { crate::stl!("mode-tournament") } else { crate::stl!("mode-normal") };
        let btn_r = Rect::new(card.right() - 0.56, card.y + 0.04, 0.50, 0.08);
        self.btn_mode.set(ui, btn_r);
        ui.fill_rect(
            btn_r,
            if is_tm {
                Color::from_rgba(24, 92, 146, 235)
            } else {
                Color::from_rgba(24, 38, 62, 235)
            },
        );
        ui.text(mode_lbl)
            .pos(btn_r.center().x, btn_r.center().y)
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(0.38)
            .color(Color::from_rgba(224, 242, 255, 250))
            .draw_using(&BOLD_FONT);

        let (plr_cnt, pld_cnt) = connected_studio_counts();
        let clients = crate::mirror::list_hub_clients();
        let online_plc = clients.iter().filter(|c| c.online).count();

        let mut y = card.y + 0.20;
        let line_h = 0.082;
        let lines = [
            format!("本机 IP: {}   |   PLC 端口: TCP :29483 / UDP :29482", self.lan_ip),
            format!("StudioBus: TCP :{STUDIO_BUS_PORT} / UDP :{STUDIO_DISCOVERY_PORT}   |   WebLive: http://{}:{}", self.lan_ip, crate::weblive::WEBLIVE_PORT),
            format!("在线连接: PLC × {online_plc}   |   PLR × {plr_cnt}   |   PLD × {pld_cnt}"),
        ];
        for l in &lines {
            ui.text(l)
                .pos(card.x + 0.06, y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .size(0.42)
                .color(Color::from_rgba(210, 226, 246, 245))
                .draw_using(&PGR_FONT);
            y += line_h;
        }

        if !self.valid_ips.is_empty() {
            y += 0.02;
            let nics: Vec<String> = self
                .valid_ips
                .iter()
                .take(4)
                .map(|(n, ip)| format!("{n}: {ip}"))
                .collect();
            ui.text(format!("有效网卡: {}", nics.join("  ·  ")))
                .pos(card.x + 0.06, y)
                .anchor(0.0, 0.5)
                .no_baseline()
                .max_width(card.w - 0.12)
                .size(0.36)
                .color(Color::from_rgba(142, 182, 220, 230))
                .draw_using(&BOLD_FONT);
        }

        Ok(())
    }
}

/// Compact control & status viewer for `PLR` (PhiLive Renderer).
/// `PLR` renders the 2× SSAA broadcast canvas offscreen to Spout2/Syphon and presents
/// only this lightweight control/status window instead of blitting the full game frame.
#[cfg(feature = "server")]
pub struct PlrControlPanel {
    pub(super) icons: crate::studio_ui::StudioIcons,
    pub(super) addr_input: String,
    pub(super) addr_focused: bool,
    pub(super) toast: Option<(String, Instant)>,
}

#[cfg(feature = "server")]
impl Default for PlrControlPanel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "server")]
impl PlrControlPanel {
    pub fn new() -> Self {
        Self {
            icons: crate::studio_ui::StudioIcons::default(),
            addr_input: get_studio_target_server().unwrap_or_default(),
            addr_focused: false,
            toast: None,
        }
    }

    pub(super) fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub(super) fn apply_addr_connect(&mut self) {
        let trimmed = self.addr_input.trim().to_string();
        if trimmed.is_empty() {
            set_studio_target_server(None);
            self.set_toast(crate::stl!("auto-discover-pls"));
        } else {
            set_studio_target_server(Some(trimmed.clone()));
            self.set_toast(format!("正在连接 PLS: {trimmed}"));
        }
        self.addr_focused = false;
    }

    pub(super) fn poll_text_input(&mut self) {
        if !self.addr_focused {
            while macroquad::prelude::get_char_pressed().is_some() {}
            return;
        }
        use macroquad::prelude::*;
        if is_key_pressed(KeyCode::Escape) {
            self.addr_focused = false;
            while get_char_pressed().is_some() {}
            return;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            while get_char_pressed().is_some() {}
            self.apply_addr_connect();
            return;
        }
        if is_key_pressed(KeyCode::Backspace) {
            self.addr_input.pop();
        }
        for ch in crate::scene::drain_chars_pressed() {
            if !ch.is_control() && self.addr_input.len() < 64 {
                self.addr_input.push(ch);
            }
        }
    }

    pub fn render(&mut self, painter: &mut crate::ui::TextPainter, fps: u32) {
        self.render_winui(painter, fps);
    }
}
