prpr_l10n::tl_file!("tags");

use crate::page::Fader;
use inputbox::InputBox;
use macroquad::prelude::*;
use prpr::{
    core::BOLD_FONT,
    ext::{semi_black, RectExt},
    scene::{request_input, return_input, show_message, take_input},
    ui::{DRectButton, Scroll, Ui},
};

const DIVISION_TAGS: &[&str] = &["regular", "troll", "plain", "visual"];

pub struct Tags {
    input_id: &'static str,
    tags: Vec<String>,
    btns: Vec<DRectButton>,
    add: DRectButton,
}

impl Tags {
    pub fn new(input_id: &'static str) -> Self {
        Self {
            input_id,
            tags: Vec::new(),
            btns: Vec::new(),
            add: DRectButton::new(),
        }
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn add(&mut self, s: String) {
        let s = s.trim().to_owned();
        if DIVISION_TAGS.contains(&s.as_str()) {
            return;
        }
        self.tags.push(s);
        self.btns.push(DRectButton::new());
    }

    pub fn set(&mut self, tags: Vec<String>) -> &'static str {
        let mut div = DIVISION_TAGS[0];
        let tags: Vec<_> = tags
            .into_iter()
            .map(|it| it.trim().to_owned())
            .filter(|it| {
                if let Some(division) = DIVISION_TAGS.iter().find(|div| *div == it) {
                    div = division;
                    false
                } else {
                    true
                }
            })
            .collect();
        self.btns = vec![DRectButton::new(); tags.len()];
        self.tags = tags;
        div
    }

    pub fn touch(&mut self, touch: &Touch, t: f32) -> bool {
        for (index, btn) in self.btns.iter_mut().enumerate() {
            if btn.touch(touch, t) {
                self.tags.remove(index);
                self.btns.remove(index);
                return true;
            }
        }
        if self.add.touch(touch, t) {
            request_input(self.input_id, InputBox::new());
            return true;
        }
        false
    }

    pub fn render(&mut self, ui: &mut Ui, mw: f32, t: f32) -> f32 {
        let row_height = 0.1;
        let tmw = 0.3;
        let sz = 0.5;
        let margin = 0.03;
        let pad = 0.01;

        let mut h = 0.;
        let mut x = 0.;
        let mut draw = |btn: &mut DRectButton, text: &str| {
            let w = ui.text(text).size(sz).measure().w.clamp(0.08, tmw);
            if x + w + (margin + pad) * 2. > mw {
                x = 0.;
                h += row_height;
            }
            btn.render_text(ui, Rect::new(x, h, w + (margin + pad) * 2., row_height).feather(-pad), t, text, sz, true);
            x += w + (margin + pad) * 2.;
        };
        for (tag, btn) in self.tags.iter().zip(self.btns.iter_mut()) {
            draw(btn, tag);
        }
        draw(&mut self.add, "+");
        h + row_height
    }

    pub fn try_add(&mut self, s: &str) {
        if !s.chars().all(|it| it == '-' || it.is_alphanumeric()) {
            show_message(tl!("invalid-tag")).error();
            return;
        }
        if self.tags.iter().all(|it| it != s) {
            self.add(s.into());
        }
    }
}

pub struct TagsDialog {
    fader: Fader,
    show: bool,

    scroll: Scroll,
    pub tags: Tags,

    pub division: &'static str,
    div_btns: Vec<DRectButton>,

    btn_cancel: DRectButton,
    btn_confirm: DRectButton,
    pub confirmed: Option<bool>,
}

impl TagsDialog {
    pub fn new() -> Self {
        Self {
            fader: Fader::new().with_distance(-0.4).with_time(0.5),
            show: false,

            scroll: Scroll::new(),
            tags: Tags::new("add_tag"),

            division: DIVISION_TAGS[0],
            div_btns: DIVISION_TAGS.iter().map(|_| DRectButton::new()).collect(),

            btn_cancel: DRectButton::new(),
            btn_confirm: DRectButton::new(),
            confirmed: None,
        }
    }

    pub fn set(&mut self, tags: Vec<String>) {
        self.division = self.tags.set(tags);
    }

    pub fn enter(&mut self, t: f32) {
        self.fader.sub(t);
    }

    pub fn dismiss(&mut self, t: f32) {
        self.show = false;
        self.fader.back(t);
    }

    fn dialog_rect(&self) -> Rect {
        Ui::dialog_rect()
    }

    pub fn touch(&mut self, touch: &Touch, t: f32) -> bool {
        if self.fader.transiting() {
            return true;
        }
        if self.show {
            if !self.dialog_rect().contains(touch.position) && touch.phase == TouchPhase::Started {
                self.dismiss(t);
                return true;
            }
            if self.scroll.touch(touch, t) {
                return true;
            }
            if self.tags.touch(touch, t) {
                self.scroll.y_scroller.halt();
                return true;
            }
            for (div, btn) in DIVISION_TAGS.iter().zip(&mut self.div_btns) {
                if btn.touch(touch, t) {
                    self.scroll.y_scroller.halt();
                    self.division = div;
                }
            }
            if self.btn_cancel.touch(touch, t) {
                self.confirmed = Some(false);
                self.dismiss(t);
                return true;
            }
            if self.btn_confirm.touch(touch, t) {
                self.confirmed = Some(true);
                self.dismiss(t);
                return true;
            }
            return true;
        }
        false
    }

    pub fn update(&mut self, t: f32) {
        if let Some(done) = self.fader.done(t) {
            self.show = !done;
        }
        self.scroll.update(t);
        if let Some((id, text)) = take_input() {
            if id == "add_tag" {
                self.tags.try_add(text.trim());
            } else {
                return_input(id, text);
            }
        }
    }

    pub fn render(&mut self, ui: &mut Ui, t: f32) {
        self.fader.reset();
        if self.show || self.fader.transiting() {
            let p = if self.show { 1. } else { -self.fader.progress(t) };
            ui.fill_rect(ui.screen_rect(), semi_black(p * 0.7));
            let wr = self.dialog_rect();
            self.fader.for_sub(|f| {
                f.render(ui, t, |ui| {
                    ui.fill_path(&wr.rounded(0.02), ui.background());
                    let r = ui
                        .text(tl!("edit"))
                        .pos(wr.x + 0.04, wr.y + 0.033)
                        .size(0.9)
                        .draw_using(&BOLD_FONT);
                    let mw = wr.w - 0.08;
                    let bh = 0.09;
                    ui.scope(|ui| {
                        ui.dx(r.x);
                        ui.dy(r.bottom() + 0.02);
                        self.scroll.size((mw, wr.bottom() - r.bottom() - 0.06 - bh));
                        self.scroll.render(ui, |ui| {
                            let pad = 0.015;
                            let bw = mw / DIVISION_TAGS.len() as f32;
                            let mut r = Rect::new(pad / 2., 0., bw, bh).nonuniform_feather(-0.01, -0.004);
                            for (div, btn) in DIVISION_TAGS.iter().zip(&mut self.div_btns) {
                                btn.render_text(ui, r, t, tl!(*div), 0.5, self.division == *div);
                                r.x += bw;
                            }
                            let mut h = bh + 0.01;
                            ui.dy(h);
                            let th = self.tags.render(ui, mw, t);
                            ui.dy(th);
                            h += th;
                            (mw, h)
                        });
                    });
                    let pad = 0.02;
                    let bw = (wr.w - pad * 3.) / 2.;
                    let mut r = Rect::new(wr.x + pad, wr.bottom() - 0.02 - bh, bw, bh);
                    self.btn_cancel.render_text(ui, r, t, tl!("cancel"), 0.5, true);
                    r.x += bw + pad;
                    self.btn_confirm.render_text(ui, r, t, tl!("confirm"), 0.5, true);
                });
            });
        }
    }
}
