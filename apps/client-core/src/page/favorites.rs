prpr_l10n::tl_file!("favorites");

use super::{Illustration, NextPage, Page, SharedState};
use crate::{
    collection::{CollectionCover, LocalCollection},
    get_data, get_data_mut,
    icons::Icons,
    page::CHOOSE_COVER,
    popup::Popup,
    save_data,
    scene::{confirm_dialog, TEX_BACKGROUND},
};
use anyhow::Result;
use inputbox::{InputBox, InputMode};
use macroquad::prelude::*;
use prpr::{
    core::Tweenable,
    ext::{semi_black, semi_white, RectExt, ScaleType},
    scene::{request_input, show_message, take_input},
    ui::{button_hit, DRectButton, RectButton, Scroll, Ui},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

thread_local! {
    pub static FAV_PAGE_RESULT: RefCell<Option<Option<usize>>> = const { RefCell::new(None) };
}

const CARD_WIDTH: f32 = 0.41;
const CARD_HEIGHT: f32 = 0.3;
const CARD_PAD: f32 = 0.033;

const INFO_TRANSIT: f32 = 0.32;
const INFO_WIDTH: f32 = 0.75;

struct FolderItem {
    index: Option<usize>,
    name: String,
    cover: Illustration,
    btn: RectButton,
}

pub struct FavoritesPage {
    icons: Arc<Icons>,

    folders: Vec<FolderItem>,
    scroll: Scroll,

    create_btn: DRectButton,
    all_illu: Illustration,

    active_folder: Option<usize>,

    info_btn: RectButton,
    info_scroll: Scroll,
    side_enter_time: f32,

    edit_btn: RectButton,
    edit_menu: Popup,
    edit_options: Vec<&'static str>,
    need_show_edit_menu: bool,

    operations_menu_btn: RectButton,
    operations_menu: Popup,
    operations_options: Vec<&'static str>,
    operations_delete: Arc<AtomicBool>,
    need_show_operations_menu: bool,

    next_page: Option<NextPage>,

    chosen_cover: Option<String>,
}

impl FavoritesPage {
    pub fn new(icons: Arc<Icons>, active_folder: Option<usize>, chosen_cover: Option<String>) -> Self {
        let mut page = Self {
            icons,

            folders: Vec::new(),
            scroll: Scroll::new(),

            create_btn: DRectButton::new(),
            all_illu: Illustration::from_done(TEX_BACKGROUND.with(|it| it.borrow().clone().unwrap())),

            active_folder,

            info_btn: RectButton::new(),
            info_scroll: Scroll::new(),
            side_enter_time: f32::INFINITY,

            edit_btn: RectButton::new(),
            edit_menu: Popup::new(),
            edit_options: Vec::new(),
            need_show_edit_menu: false,

            operations_menu_btn: RectButton::new(),
            operations_menu: Popup::new(),
            operations_options: Vec::new(),
            operations_delete: Arc::default(),
            need_show_operations_menu: false,

            next_page: None,

            chosen_cover,
        };
        page.rebuild_folders();
        page
    }

    fn rebuild_folders(&mut self) {
        let data = get_data();
        let mut folders = Vec::new();

        folders.push(FolderItem {
            index: None,
            name: tl!("show-all").to_string(),
            cover: self.all_illu.clone(),
            btn: RectButton::new(),
        });

        for (index, col) in data.collections().enumerate() {
            folders.push(FolderItem {
                index: Some(index),
                name: col.name.clone(),
                cover: col.cover(),
                btn: RectButton::new(),
            });
        }

        self.folders = folders;
    }

    fn render_info(&mut self, ui: &mut Ui) {
        let Some(index) = self.active_folder else {
            return;
        };
        let data = get_data();
        let col = data.collection_by_index(index);
        let pad = 0.03;
        ui.dx(pad);
        ui.dy(0.03);
        let width = INFO_WIDTH - pad;
        self.info_scroll.size((width - pad, ui.top * 2. - 0.06));
        self.info_scroll.render(ui, |ui| {
            let mut h = 0.;
            macro_rules! dy {
                ($e:expr) => {{
                    let dy = $e;
                    h += dy;
                    ui.dy(dy);
                }};
            }
            let mw = width - pad * 3.;
            let mut item = |title: Cow<'_, str>, content: Cow<'_, str>| {
                dy!(ui.text(title).size(0.4).color(semi_white(0.7)).draw().h + 0.02);
                dy!(ui.text(content).pos(pad, 0.).size(0.6).multiline().max_width(mw).draw().h + 0.03);
            };
            item(tl!("info-name"), col.name.as_str().into());
            item(tl!("info-description"), col.description.as_str().into());
            item(tl!("info-count"), col.charts.len().to_string().into());
            (width, h)
        });
    }
}

impl Page for FavoritesPage {
    fn label(&self) -> Cow<'static, str> {
        ttl!("favorites")
    }

    fn touch(&mut self, touch: &Touch, s: &mut SharedState) -> Result<bool> {
        let t = s.t;
        let rt = s.rt;

        if self.side_enter_time.is_finite() {
            if self.side_enter_time > 0. && rt > self.side_enter_time + INFO_TRANSIT {
                if touch.position.x < 1. - INFO_WIDTH && touch.phase == TouchPhase::Started {
                    self.side_enter_time = -rt;
                    return Ok(true);
                }
                if self.info_scroll.touch(touch, t) {
                    return Ok(true);
                }
            }
            return Ok(false);
        }

        if self.edit_menu.showing() {
            self.edit_menu.touch(touch, t);
            return Ok(true);
        }
        if self.operations_menu.showing() {
            self.operations_menu.touch(touch, t);
            return Ok(true);
        }

        if self.create_btn.touch(touch, t) {
            request_input("fav_create", InputBox::new());
            return Ok(true);
        }

        if self.scroll.touch(touch, rt) {
            return Ok(true);
        }

        if let Some(index) = self.active_folder {
            let data = get_data();
            let col = data.collection_by_index(index);
            if self.edit_btn.touch(touch) {
                button_hit();
                let options = vec!["rename", "set-description", "set-cover"];
                self.edit_menu.set_selected(usize::MAX);
                self.edit_menu.set_options(options.iter().map(|it| tl!(*it).into_owned()).collect());
                self.edit_options = options;
                self.need_show_edit_menu = true;
                return Ok(true);
            }
            if self.operations_menu_btn.touch(touch) {
                button_hit();
                let is_default = col.is_default;
                let mut options = Vec::new();
                if !is_default {
                    options.push("set-as-default");
                }
                options.push("duplicate");
                if !is_default {
                    options.push("delete");
                }

                self.operations_menu.set_selected(usize::MAX);
                self.operations_menu.set_options(options.iter().map(|it| tl!(*it).into_owned()).collect());
                self.operations_options = options;
                self.need_show_operations_menu = true;
                return Ok(true);
            }
            if self.info_btn.touch(touch) {
                button_hit();
                self.side_enter_time = rt;
                return Ok(true);
            }
        }

        for folder in self.folders.iter_mut() {
            if folder.btn.touch(touch) {
                button_hit();
                if self.active_folder == folder.index {
                    FAV_PAGE_RESULT.with(|it| *it.borrow_mut() = Some(folder.index));
                    self.next_page = Some(NextPage::Pop);
                } else {
                    self.active_folder = folder.index;
                }
                return Ok(true);
            }
        }

        Ok(false)
    }

    fn update(&mut self, s: &mut SharedState) -> Result<()> {
        let t = s.t;
        self.edit_menu.update(t);
        self.operations_menu.update(t);

        self.scroll.update(s.rt);
        self.info_scroll.update(s.rt);

        if self.side_enter_time < 0. && -s.rt + INFO_TRANSIT < self.side_enter_time {
            self.side_enter_time = f32::INFINITY;
        }

        for folder in &mut self.folders {
            folder.cover.settle(t);
        }

        if let Some(local_path) = self.chosen_cover.take() {
            if let Some(index) = self.active_folder {
                let data = get_data_mut();
                let col = data.collection_by_index(index);
                let new_col = LocalCollection {
                    cover: CollectionCover::LocalChart(local_path),
                    ..col.as_ref().clone()
                };
                data.set_collection_info(&data.collection_uuids()[index], new_col)?;
                let _ = save_data();
                show_message(tl!("updated")).ok();
                self.rebuild_folders();
            }
        }

        if let Some((id, text)) = take_input() {
            match id.as_str() {
                "fav_create" => {
                    let name = text.trim().to_string();
                    if name.is_empty() {
                        show_message(tl!("name-empty")).error();
                    } else {
                        get_data_mut().push_collection(LocalCollection::new(name))?;
                        let _ = save_data();
                        show_message(tl!("created")).ok();
                        self.rebuild_folders();
                    }
                }
                "fav_rename" => {
                    let new_name = text.trim().to_string();
                    if new_name.is_empty() {
                        show_message(tl!("name-empty")).error();
                    } else if let Some(index) = self.active_folder {
                        let data = get_data_mut();
                        let uuid = data.collection_uuids()[index];
                        let mut col = data.collection_info(&uuid).as_ref().clone();
                        if new_name != col.name {
                            col.name = new_name;
                            data.set_collection_info(&uuid, col)?;
                            let _ = save_data();
                            show_message(tl!("renamed")).ok();
                            self.rebuild_folders();
                        }
                    }
                }
                "fav_description" => {
                    let new_desc = text.trim().to_string();
                    if let Some(index) = self.active_folder {
                        let data = get_data_mut();
                        let uuid = data.collection_uuids()[index];
                        let mut col = data.collection_info(&uuid).as_ref().clone();
                        if new_desc != col.description {
                            col.description = new_desc;
                            data.set_collection_info(&uuid, col)?;
                            let _ = save_data();
                            show_message(tl!("updated")).ok();
                        }
                    }
                }
                _ => {}
            }
        }

        if self.edit_menu.changed() {
            if let Some(index) = self.active_folder {
                let col = get_data().collection_by_index(index);
                match self.edit_options[self.edit_menu.selected()] {
                    "rename" => {
                        request_input("fav_rename", InputBox::new().default_text(&col.name));
                    }
                    "set-description" => {
                        request_input(
                            "fav_description",
                            InputBox::new().default_text(&col.description).mode(InputMode::Multiline),
                        );
                    }
                    "set-cover" => {
                        CHOOSE_COVER.store(true, Ordering::Relaxed);
                        FAV_PAGE_RESULT.with(|it| *it.borrow_mut() = Some(Some(index)));
                        self.next_page = Some(NextPage::Pop);
                    }
                    _ => {}
                }
            }
        }

        if self.operations_menu.changed() {
            if let Some(index) = self.active_folder {
                match self.operations_options[self.operations_menu.selected()] {
                    "set-as-default" => {
                        let data = get_data();
                        for (i, uuid) in data.collection_uuids().iter().enumerate() {
                            let mut col = data.collection_info(uuid).as_ref().clone();
                            col.is_default = i == index;
                            data.set_collection_info(uuid, col)?;
                        }
                        let _ = save_data();
                        show_message(tl!("updated")).ok();
                    }
                    "duplicate" => {
                        let data = get_data_mut();
                        let mut col = data.collection_by_index(index).as_ref().clone();
                        col.id = None;
                        col.is_default = false;
                        col.name = format!("{} (Copy)", col.name);
                        data.push_collection(col)?;
                        let _ = save_data();
                        show_message(tl!("created")).ok();
                        self.rebuild_folders();
                    }
                    "delete" => {
                        let col = get_data().collection_by_index(index);
                        confirm_dialog(
                            ttl!("del-confirm"),
                            tl!("delete-confirm", "name" => col.name.as_str()),
                            self.operations_delete.clone(),
                        );
                    }
                    _ => {}
                }
            }
        }

        if self.operations_delete.swap(false, Ordering::SeqCst) {
            if let Some(index) = self.active_folder {
                let data = get_data_mut();
                data.remove_collection(index)?;
                let _ = save_data();
                self.active_folder = None;
                show_message(tl!("deleted")).ok();
                self.rebuild_folders();
            }
        }

        Ok(())
    }

    fn render(&mut self, ui: &mut Ui, s: &mut SharedState) -> Result<()> {
        let t = s.t;
        for folder in &self.folders {
            folder.cover.notify();
        }

        s.render_fader(ui, |ui| {
            let top = -ui.top + 0.13;
            let bottom = ui.top;
            let content_h = bottom - top;

            if self.active_folder.is_some() {
                ui.scope(|ui| {
                    ui.dx(1. - 0.03);
                    ui.dy(-ui.top + 0.03);
                    let s = 0.08;
                    let r = Rect::new(-s, 0., s, s);
                    ui.fill_rect(r, (*self.icons.menu, r, ScaleType::Fit, WHITE));
                    self.operations_menu_btn.set(ui, r);
                    if self.need_show_operations_menu {
                        self.need_show_operations_menu = false;
                        self.operations_menu.set_bottom(true);
                        self.operations_menu.set_selected(usize::MAX);
                        let d = 0.28;
                        let h = self.operations_options.len().min(5) as f32 * 0.1;
                        self.operations_menu.show(ui, t, Rect::new(r.x - d, r.bottom() + 0.02, r.w + d, h));
                    }

                    ui.dx(-r.w - 0.03);
                    ui.fill_rect(r, (*self.icons.edit, r, ScaleType::Fit, WHITE));
                    self.edit_btn.set(ui, r);
                    if self.need_show_edit_menu {
                        self.need_show_edit_menu = false;
                        self.edit_menu.set_bottom(true);
                        self.edit_menu.set_selected(usize::MAX);
                        let d = 0.28;
                        let h = self.edit_options.len().min(5) as f32 * 0.1;
                        self.edit_menu.show(ui, t, Rect::new(r.x - d, r.bottom() + 0.02, r.w + d, h));
                    }

                    ui.dx(-r.w - 0.03);
                    ui.fill_rect(r, (*self.icons.info, r, ScaleType::Fit));
                    self.info_btn.set(ui, r);
                });
            }

            self.scroll.size((2., content_h));

            ui.scope(|ui| {
                ui.dx(-1.);
                ui.dy(top);
                self.scroll.render(ui, |ui| {
                    let start_x = 0.12;
                    let mut x = start_x;
                    let mut y = 0.02;
                    let max_x = 2.0 - 0.12;
                    let cols = ((max_x - start_x + CARD_PAD) / (CARD_WIDTH + CARD_PAD)).floor() as usize;
                    let cols = cols.max(1);

                    for (idx, folder) in self.folders.iter_mut().enumerate() {
                        if idx > 0 && idx % cols == 0 {
                            x = start_x;
                            y += CARD_HEIGHT + CARD_PAD;
                        }

                        let r = Rect::new(x, y, CARD_WIDTH, CARD_HEIGHT);
                        folder.btn.set(ui, r);
                        if self.active_folder == folder.index {
                            ui.fill_rect(r.feather(0.005), WHITE);
                        }

                        let illu_r = r;
                        let alpha = folder.cover.alpha(t);
                        if alpha > 0. {
                            ui.fill_rect(illu_r, folder.cover.shading(illu_r, t));
                        }
                        ui.fill_rect(illu_r, semi_black(0.3));
                        let mut name_max_w = r.w;
                        if folder.index.is_some_and(|it| get_data().collection_by_index(it).is_default) {
                            let mut text = ui.text(tl!("default")).size(0.5).color(WHITE);
                            let mut text_r = text.measure();
                            let pad_x = 0.02;
                            let pad_y = 0.01;
                            text_r.x = r.right() - text_r.w - pad_x;
                            text_r.y = r.bottom() - text_r.h - pad_y;
                            text.ui.fill_rect(text_r.nonuniform_feather(pad_x, pad_y), ORANGE);
                            text.pos(text_r.x, text_r.y).draw();
                            name_max_w -= text_r.w + pad_x * 2.;
                        }

                        ui.text(&folder.name)
                            .pos(r.x + 0.03, r.bottom() - 0.03)
                            .anchor(0., 1.)
                            .no_baseline()
                            .size(0.42)
                            .max_width(name_max_w)
                            .color(semi_white(0.9))
                            .draw();

                        if let Some(index) = folder.index {
                            let count = get_data().collection_by_index(index).charts.len();
                            ui.text(count.to_string())
                                .pos(r.right() - 0.02, r.y + 0.02)
                                .anchor(1., 0.)
                                .size(0.35)
                                .color(semi_white(0.6))
                                .draw();
                        }

                        x += CARD_WIDTH + CARD_PAD;
                    }

                    let total_h = y + CARD_HEIGHT + CARD_PAD + 0.1;
                    (2., total_h)
                });
            });

            let btn_w = 0.28;
            let btn_h = 0.1;
            let btn_r = Rect::new(1.0 - btn_w - 0.04, bottom - btn_h - 0.02, btn_w, btn_h);
            let ct = btn_r.center();
            self.create_btn.render_shadow(ui, btn_r, t, |ui, path| {
                ui.fill_path(&path, semi_black(0.5));
            });
            ui.text(tl!("create"))
                .pos(ct.x, ct.y)
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(0.45)
                .color(semi_white(0.9))
                .draw();
        });

        self.edit_menu.render(ui, t, 1.);
        self.operations_menu.render(ui, t, 1.);

        Ok(())
    }

    fn render_top(&mut self, ui: &mut Ui, s: &mut SharedState) -> Result<()> {
        let rt = s.rt;
        if self.side_enter_time.is_finite() {
            let p = ((rt - self.side_enter_time.abs()) / INFO_TRANSIT).min(1.);
            let p = 1. - (1f32 - p).powi(3);
            let p = if self.side_enter_time < 0. { 1. - p } else { p };
            ui.fill_rect(ui.screen_rect(), semi_black(p * 0.6));
            let w = INFO_WIDTH;
            let lf = f32::tween(&1.04, &(1. - w), p);
            ui.scope(|ui| {
                ui.dx(lf);
                ui.dy(-ui.top);
                let r = Rect::new(-0.2, 0., 0.2 + w, ui.top * 2.);
                ui.fill_rect(r, (Color::default(), (r.x, r.y), Color::new(0., 0., 0., p * 0.7), (r.right(), r.y)));
                self.render_info(ui);
            });
        }

        Ok(())
    }

    fn next_page(&mut self) -> NextPage {
        self.next_page.take().unwrap_or_default()
    }
}
