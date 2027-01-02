prpr_l10n::tl_file!("song");

#[cfg(feature = "video")]
use super::UnlockScene;
use super::{confirm_delete, confirm_dialog, fs_from_path};
use crate::{
    charts_view::{delete_local_chart, NEED_UPDATE},
    collection::ChartRef,
    data::BriefChartInfo,
    dir, get_data, get_data_mut,
    icons::Icons,
    page::{local_illustration, request_export, resolve_export, take_export, thumbnail_path, ChartItem, Illustration, SFader, FAV_UPDATED},
    popup::Popup,
    save_data,
    tags::TagsDialog,
};
use anyhow::{Context, Error, Result};
use chrono::{DateTime, Local, Utc};
use macroquad::prelude::*;
use prpr::{
    config::Mods,
    core::{Tweenable, BOLD_FONT},
    ext::{poll_future, rect_shadow, semi_black, semi_white, LocalTask, RectExt, SafeTexture, ScaleType},
    fs,
    info::ChartInfo,
    judge::icon_index,
    rephi::{inspect_rephi_manifest, list_recent_rephis, replay_list_version, RephiInspectInfo},
    rephi_player::{parse_recorded_at_unix, RephiPlayerScene},
    scene::{show_error, show_message, GameMode, LoadingScene, LocalSceneTask, NextScene, SaveFn, Scene, SimpleRecord},
    task::Task,
    time::TimeManager,
    ui::{button_hit, render_chart_info, ChartInfoEdit, DRectButton, Dialog, LongTouchState, RectButton, Scroll, Ui, UI_AUDIO},
};
use sanitize_filename::sanitize;
use sasa::{AudioClip, Frame, Music, MusicParams};
use std::{
    any::Any,
    borrow::Cow,
    fs::File,
    io::{BufWriter, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
};
use tap::Tap;
use tracing::{error, warn};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

// Things that need to be reloaded for chart info updates
type LocalTuple = (String, ChartInfo, AudioClip, Illustration);

fn fade_in_time() -> Option<f32> {
    if get_data().prefer_reduced_motion {
        None
    } else {
        Some(0.3)
    }
}

fn edit_transit() -> Option<f32> {
    if get_data().prefer_reduced_motion {
        None
    } else {
        Some(0.32)
    }
}

fn create_music(clip: AudioClip) -> Result<Music> {
    let mut music = UI_AUDIO.with(|it| {
        it.borrow_mut().create_music(
            clip,
            MusicParams {
                amplifier: get_data().config.volume_music * 0.7,
                loop_mix_time: 0.,
                ..Default::default()
            },
        )
    })?;
    music.play()?;
    Ok(music)
}

fn with_effects((mut frames, sample_rate): (Vec<Frame>, u32), range: Option<(f32, f32)>) -> Result<AudioClip> {
    if let Some((begin, end)) = range {
        frames.drain(((end * sample_rate as f32) as usize).min(frames.len())..);
        frames.drain(..((begin * sample_rate as f32) as usize));
    }
    let len = (0.8 * sample_rate as f64) as usize;
    let len = len.min(frames.len() / 2);
    for (i, frame) in frames[..len].iter_mut().enumerate() {
        let s = i as f32 / len as f32;
        frame.0 *= s;
        frame.1 *= s;
    }
    let st = frames.len() - len;
    for (i, frame) in frames[st..].iter_mut().rev().enumerate() {
        let s = i as f32 / len as f32;
        frame.0 *= s;
        frame.1 *= s;
    }
    Ok(AudioClip::from_raw(frames, sample_rate))
}

async fn load_local_tuple(local_path: &str, def_illu: SafeTexture, info: ChartInfo) -> Result<LocalTuple> {
    let dir = prpr::dir::Dir::new(format!("{}/{local_path}", dir::charts()?))?;
    let bytes = dir.read(&info.music)?;
    let (frames, sample_rate) = AudioClip::decode(bytes)?;
    let length = frames.len() as f32 / sample_rate as f32;
    if info.preview_end.unwrap_or(info.preview_start + 1.) > length {
        tl!(bail "edit-preview-invalid");
    }
    let preview = with_effects((frames, sample_rate), Some((info.preview_start, info.preview_end.unwrap_or(info.preview_start + 15.))))?;
    let illu = local_illustration(local_path.to_owned(), def_illu, true);
    illu.notify.notify_one();

    Ok((local_path.to_owned(), info, preview, illu))
}

enum SideContent {
    Edit,
    Replays,
    Info,
    Mods,
}

impl SideContent {
    fn width(&self) -> f32 {
        match self {
            Self::Edit => 0.9,
            Self::Replays => 0.94,
            Self::Info => 0.75,
            Self::Mods => 0.8,
        }
    }
}

struct ReplayListItem {
    info: RephiInspectInfo,
    play_btn: RectButton,
    export_btn: RectButton,
    delete_btn: RectButton,
}

enum ExportTarget {
    Chart(String),
    Replay(PathBuf),
}

fn compute_local_chart_hash(local_path: &str) -> Option<String> {
    let charts_root = dir::charts().ok()?;
    let chart_dir = PathBuf::from(format!("{charts_root}/{local_path}"));
    let info_path = chart_dir.join("info.yml");
    let info: ChartInfo = serde_yaml::from_str(&std::fs::read_to_string(info_path).ok()?).ok()?;
    prpr::mirror::compute_chart_hash(&chart_dir, &info).ok().map(|(h, _, _)| h)
}

fn format_replay_timestamp(recorded_at: &str, path: &Path) -> String {
    let ts = parse_recorded_at_unix(recorded_at, path);
    if let Some(dt) = DateTime::from_timestamp(ts, 0) {
        dt.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string()
    } else if !recorded_at.trim().is_empty() {
        recorded_at.trim().to_owned()
    } else {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("replay")
            .to_owned()
    }
}

fn format_replay_duration(sec: f64) -> String {
    let s = sec.max(0.0).round() as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub struct SongScene {
    illu: Illustration,

    first_in: bool,

    back_btn: RectButton,
    play_btn: DRectButton,

    icons: Arc<Icons>,

    next_scene: Option<NextScene>,

    preview: Option<Music>,
    preview_task: Option<Task<Result<AudioClip>>>,

    info: BriefChartInfo,
    local_path: Option<String>,

    rank_icons: [SafeTexture; 8],
    record: Option<SimpleRecord>,

    menu: Popup,
    menu_btn: RectButton,
    need_show_menu: bool,
    should_delete: Arc<AtomicBool>,
    menu_options: Vec<&'static str>,

    info_edit: Option<ChartInfoEdit>,
    edit_btn: RectButton,
    edit_scroll: Scroll,

    mods: Mods,
    mod_btn: RectButton,
    mod_scroll: Scroll,
    mod_btns: Vec<(DRectButton, bool)>,

    side_content: SideContent,
    side_enter_time: f32,

    save_task: Option<Task<Result<LocalTuple>>>,

    info_btn: RectButton,
    info_scroll: Scroll,

    replay_btn: RectButton,
    replay_scroll: Scroll,
    replays: Vec<ReplayListItem>,
    replay_version: u64,
    chart_hash: Option<String>,
    pending_play_replay: Option<PathBuf>,
    pending_delete_replay: Option<PathBuf>,
    should_delete_replay: Arc<AtomicBool>,
    export_target: Option<ExportTarget>,

    fav_btn: RectButton,
    fav_long_touch: LongTouchState,
    fav_menu: Popup,
    fav_menu_options: Vec<Uuid>,
    need_show_fav_menu: bool,

    tags: TagsDialog,

    scene_task: LocalTask<Result<NextScene>>,

    sf: SFader,
    fade_start: f32,

    background: Arc<Mutex<Option<SafeTexture>>>,
    tr_start: f32,

    is_fav: Option<bool>,
    confirm_cancel_edit: Arc<AtomicBool>,
    export_task: Option<mpsc::Receiver<Result<()>>>,
}

impl SongScene {
    pub fn new(mut chart: ChartItem, local_path: Option<String>, icons: Arc<Icons>, rank_icons: [SafeTexture; 8], mods: Mods) -> Self {
        if let Some(path) = &local_path {
            if let Some(id) = path.strip_prefix("download/") {
                if let Ok(parsed) = id.parse() {
                    chart.info.id = Some(parsed);
                }
            }
        }
        prpr::mirror::send_chart_preview(
            &chart.info.name,
            &chart.info.composer,
            &chart.info.charter,
            &chart.info.illustrator,
            &chart.info.level,
            Some(chart.info.difficulty),
            chart.info.id,
        );
        if prpr::mirror::sender_enabled() {
            if let (Some(lpath), Ok(charts_root)) = (local_path.clone().or_else(|| chart.local_path.clone()), dir::charts()) {
                std::thread::spawn(move || {
                    let chart_dir_path = std::path::PathBuf::from(charts_root).join(&lpath);
                    let Ok(chart_dir) = prpr::dir::Dir::new(&chart_dir_path) else {
                        return;
                    };
                    let mut candidates: Vec<String> = Vec::new();
                    if let Some(yml_illu) = chart_dir
                        .join("info.yml")
                        .ok()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .and_then(|s| serde_yaml::from_str::<prpr::info::ChartInfo>(&s).ok())
                        .map(|ci| ci.illustration)
                        .filter(|s| !s.trim().is_empty())
                    {
                        candidates.push(yml_illu);
                    }
                    if let Ok(txt) = std::fs::read_to_string(chart_dir_path.join("info.txt")) {
                        for line in txt.lines() {
                            let l = line.trim_start_matches('\u{feff}').trim();
                            if let Some(rest) = l.strip_prefix("Picture:").or_else(|| l.strip_prefix("Illustration:")) {
                                let v = rest.trim().to_string();
                                if !v.is_empty() && !candidates.contains(&v) {
                                    candidates.push(v);
                                }
                            }
                        }
                    }

                    // Resolve candidate path (exact or case-insensitive inside chart dir),
                    // or fall back to the first image file in the chart directory.
                    let mut full_opt: Option<std::path::PathBuf> = None;
                    for rel in &candidates {
                        if let Ok(p) = chart_dir.join(rel) {
                            if p.is_file() {
                                full_opt = Some(p);
                                break;
                            }
                        }
                        let target_lower = rel.replace('\\', "/").to_ascii_lowercase();
                        if let Ok(entries) = std::fs::read_dir(&chart_dir_path) {
                            for ent in entries.flatten() {
                                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                                if name == target_lower && ent.path().is_file() {
                                    full_opt = Some(ent.path());
                                    break;
                                }
                            }
                        }
                        if full_opt.is_some() {
                            break;
                        }
                    }
                    if full_opt.is_none() {
                        if let Ok(entries) = std::fs::read_dir(&chart_dir_path) {
                            for ent in entries.flatten() {
                                let p = ent.path();
                                if p.is_file() {
                                    let ext = p
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .map(|e| e.to_ascii_lowercase())
                                        .unwrap_or_default();
                                    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
                                        full_opt = Some(p);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let Some(full) = full_opt else {
                        return;
                    };
                    if let Ok(bytes) = std::fs::read(&full) {
                        if let Ok(img) = image::load_from_memory(&bytes) {
                            let resized = img.thumbnail(960, 540).to_rgb8();
                            let mut out = Vec::new();
                            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
                            if enc
                                .encode(&resized, resized.width(), resized.height(), image::ExtendedColorType::Rgb8)
                                .is_ok()
                            {
                                prpr::mirror::send_chart_preview_cover(out);
                            }
                        }
                    }
                });
            }
        }
        let illu = if let Some(path) = &chart.local_path {
            let illu = local_illustration(path.clone(), chart.illu.texture.1.clone(), true);
            illu.notify.notify_one();
            illu
        } else {
            chart.illu
        };
        let record = get_data()
            .charts
            .iter()
            .find(|it| Some(&it.local_path) == local_path.as_ref())
            .and_then(|it| it.record.clone())
            .or_else(|| local_path.as_ref().and_then(|path| get_data().local_records.get(path).cloned().flatten()));

        let preview_task = local_path.clone().map(|path| {
            Task::new(async move {
                let mut fs = fs_from_path(&path)?;
                let info = fs::load_info(fs.as_mut()).await?;
                with_effects(
                    AudioClip::decode(fs.load_file(&info.music).await?)?,
                    Some((info.preview_start, info.preview_end.unwrap_or(info.preview_start + 15.))),
                )
            })
        });

        Self {
            illu,

            first_in: true,

            back_btn: RectButton::new(),
            play_btn: DRectButton::new(),

            icons,

            next_scene: None,

            preview: None,
            preview_task,

            info: chart.info,
            local_path,

            rank_icons,
            record,

            menu: Popup::new(),
            menu_btn: RectButton::new(),
            need_show_menu: false,
            should_delete: Arc::new(AtomicBool::default()),
            menu_options: Vec::new(),

            info_edit: None,
            edit_btn: RectButton::new(),
            edit_scroll: Scroll::new(),

            mods,
            mod_btn: RectButton::new(),
            mod_scroll: Scroll::new(),
            mod_btns: Vec::new(),

            side_content: SideContent::Edit,
            side_enter_time: f32::INFINITY,

            save_task: None,

            info_btn: RectButton::new(),
            info_scroll: Scroll::new(),

            replay_btn: RectButton::new(),
            replay_scroll: Scroll::new(),
            replays: Vec::new(),
            replay_version: 0,
            chart_hash: None,
            pending_play_replay: None,
            pending_delete_replay: None,
            should_delete_replay: Arc::default(),
            export_target: None,

            fav_btn: RectButton::new(),
            fav_long_touch: LongTouchState::default(),
            fav_menu: Popup::new().tap_mut(|it| it.set_auto_dismiss(false)),
            fav_menu_options: Vec::new(),
            need_show_fav_menu: false,

            tags: TagsDialog::new(),

            scene_task: None,

            sf: SFader::new(),
            fade_start: 0.,

            tr_start: f32::NAN,
            background: Arc::default(),

            is_fav: None,
            confirm_cancel_edit: Arc::default(),
            export_task: None,
        }
    }

    fn update_menu(&mut self) {
        self.menu_options.clear();
        if let Some(local_path) = &self.local_path {
            self.menu_options.push("delete");
            self.menu_options.push("exercise");
            self.menu_options.push("offset");
            if get_data()
                .charts
                .iter()
                .find(|it| it.local_path == *local_path)
                .is_some_and(|it| it.info.has_unlock && it.played_unlock)
            {
                self.menu_options.push("unlock");
            }
            self.menu_options.push("export");
        }
        self.menu.set_options(self.menu_options.iter().map(|it| tl!(*it).into_owned()).collect());
    }

    fn launch(&mut self, mode: GameMode, force_unlock: bool) -> Result<()> {
        let Some(local_path) = self.local_path.as_ref() else {
            return Ok(());
        };
        let is_unlock = force_unlock
            || (mode == GameMode::Normal
                && get_data()
                    .charts
                    .iter()
                    .find(|it| it.local_path == *local_path)
                    .is_some_and(|it| it.info.has_unlock && !it.played_unlock));

        self.scene_task = Self::global_launch(
            self.info.id,
            local_path,
            self.mods,
            mode,
            Some(self.background.clone()),
            is_unlock,
        )?;

        Ok(())
    }

    #[must_use = "futures do nothing unless you `.await` or poll them"]
    pub fn global_launch(
        id: Option<i32>,
        local_path: &str,
        mods: Mods,
        mode: GameMode,
        background_output: Option<Arc<Mutex<Option<SafeTexture>>>>,
        is_unlock: bool,
    ) -> Result<LocalSceneTask> {
        let mut fs = fs_from_path(local_path)?;
        let mirror_chart_dir = dir::charts()
            .ok()
            .map(|root| std::path::PathBuf::from(format!("{root}/{local_path}")));
        #[cfg(feature = "video")]
        let local_path_owned = local_path.to_owned();

        let save_fn: Option<SaveFn> = Some(Box::new({
            let local_path = local_path.to_string();
            move |new_rec| -> Result<()> {
                let rec = get_data_mut()
                    .charts
                    .iter_mut()
                    .find(|it| it.local_path == local_path)
                    .map(|it| &mut it.record)
                    .or_else(|| Some(get_data_mut().local_records.entry(local_path.clone()).or_insert(None)))
                    .unwrap();
                if let Some(rec) = rec {
                    if rec.update(&new_rec) {
                        save_data()?;
                    }
                } else {
                    *rec = Some(new_rec);
                    save_data()?;
                }
                Ok(())
            }
        }));

        Ok(Some(Box::pin(async move {
            let mut info = fs::load_info(fs.as_mut()).await?;
            info.id = id;
            let mut config = get_data().config.clone();
            config.player_name = tl!("guest").into_owned();
            config.res_pack_path = {
                let id = get_data().respack_id;
                if id == 0 {
                    Some(prpr::core::BUILTIN_RESPACK_A.to_owned())
                } else if id == 1 {
                    Some(prpr::core::BUILTIN_RESPACK_B.to_owned())
                } else if let Some(rel) = get_data().respacks.get(id - 2) {
                    Some(format!("{}/{rel}", dir::respacks()?))
                } else {
                    Some(prpr::core::BUILTIN_RESPACK_A.to_owned())
                }
            };
            config.mods = mods;
            let preload = LoadingScene::load(fs.as_mut(), &info.illustration).await?;
            if let Some(output) = background_output {
                *output.lock().unwrap() = Some(preload.1.clone());
            }
            if mode != GameMode::View && mode != GameMode::TweakOffset {
                prpr::rephi::begin_client_recording(mirror_chart_dir.clone(), &info, &config);
            }
            prpr::mirror::notify_chart_launch(mirror_chart_dir, &info, &config);
            if is_unlock {
                #[cfg(not(feature = "video"))]
                {
                    warn!("this build does not support unlock video.");
                    LoadingScene::new(mode, info, config, fs, None, None, None, save_fn, Some(preload))
                        .await
                        .map(|it| NextScene::Overlay(Box::new(it)))
                }
                #[cfg(feature = "video")]
                {
                    if let Some(chart) = get_data_mut().charts.iter_mut().find(|it| it.local_path == local_path_owned) {
                        if !chart.played_unlock {
                            chart.played_unlock = true;
                            save_data()?;
                        }
                    }

                    UnlockScene::new(mode, info, config, fs, None, None, None, save_fn, Some(preload))
                        .await
                        .map(|it| NextScene::Overlay(Box::new(it)))
                }
            } else {
                LoadingScene::new(mode, info, config, fs, None, None, None, save_fn, Some(preload))
                    .await
                    .map(|it| NextScene::Overlay(Box::new(it)))
            }
        })))
    }

    fn hide_side(&mut self, rt: f32) {
        self.side_enter_time = -rt;
    }

    fn refresh_replays(&mut self) {
        if self.chart_hash.is_none() {
            if let Some(lp) = self.local_path.as_deref() {
                self.chart_hash = compute_local_chart_hash(lp);
            }
        }
        let target_hash = self.chart_hash.as_deref().unwrap_or("");
        let target_name = self.info.name.trim();
        let target_level = self.info.level.trim();

        let mut matched: Vec<RephiInspectInfo> = list_recent_rephis()
            .into_iter()
            .filter_map(|p| inspect_rephi_manifest(&p).ok())
            .filter(|e| {
                if !target_hash.is_empty() && !e.chart_hash.trim().is_empty() {
                    e.chart_hash.eq_ignore_ascii_case(target_hash)
                } else {
                    !target_name.is_empty()
                        && e.chart_name.trim().eq_ignore_ascii_case(target_name)
                        && (e.chart_level.trim().is_empty()
                            || target_level.is_empty()
                            || e.chart_level.trim().eq_ignore_ascii_case(target_level))
                }
            })
            .collect();
        matched.sort_by(|a, b| {
            parse_recorded_at_unix(&b.recorded_at, &b.path)
                .cmp(&parse_recorded_at_unix(&a.recorded_at, &a.path))
                .then_with(|| b.path.cmp(&a.path))
        });

        self.replays = matched
            .into_iter()
            .map(|info| ReplayListItem {
                info,
                play_btn: RectButton::new(),
                export_btn: RectButton::new(),
                delete_btn: RectButton::new(),
            })
            .collect();
        self.replay_version = replay_list_version();
    }

    fn launch_replay_player(&mut self, rephi_path: PathBuf) {
        let chart_override = self
            .local_path
            .as_ref()
            .and_then(|lp| dir::charts().ok().map(|root| PathBuf::from(format!("{root}/{lp}"))));
        let on_export: Box<dyn Fn(&Path) + Send> = Box::new(|src_path: &Path| {
            let fname = src_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("replay.rephi")
                .to_owned();
            if request_export(fname) {
                if let Some(res) = take_export() {
                    match res {
                        Err(err) => show_error(err.into()),
                        Ok(mut config) => {
                            let src = src_path.to_path_buf();
                            std::thread::spawn(move || {
                                let copy_res = File::open(&src)
                                    .and_then(|mut f| std::io::copy(&mut f, &mut config.file))
                                    .map(|_| ());
                                if copy_res.is_err() {
                                    let _ = (config.deleter)();
                                }
                            });
                            resolve_export();
                        }
                    }
                }
            }
        });
        let player = RephiPlayerScene::new_client_overlay(rephi_path, chart_override, Some(on_export));
        self.next_scene = Some(NextScene::Overlay(Box::new(player)));
    }

    fn side_replays(&mut self, ui: &mut Ui) {
        let pad = 0.03;
        ui.dx(pad);
        ui.dy(0.03);
        let width = self.side_content.width() - pad * 2.;

        let header = if self.replays.is_empty() {
            tl!("replays-title").into_owned()
        } else {
            format!("{} ({})", tl!("replays-title"), self.replays.len())
        };
        let hdr_h = ui.text(header).size(0.85).draw_using(&BOLD_FONT).h + 0.03;
        ui.dy(hdr_h);

        let list_h = (ui.top * 2. - 0.06 - hdr_h).max(0.2);
        self.replay_scroll.size((width, list_h));
        self.replay_scroll.render(ui, |ui| {
            if self.replays.is_empty() {
                let mut h = 0.08;
                ui.dy(h);
                let r1 = ui
                    .text(tl!("replays-empty"))
                    .pos(width * 0.5, 0.)
                    .anchor(0.5, 0.)
                    .size(0.55)
                    .color(semi_white(0.8))
                    .draw();
                let dy1 = r1.h + 0.03;
                ui.dy(dy1);
                h += dy1;
                let r2 = ui
                    .text(tl!("replays-empty-hint"))
                    .pos(width * 0.5, 0.)
                    .anchor(0.5, 0.)
                    .max_width(width - 0.04)
                    .multiline()
                    .size(0.42)
                    .color(semi_white(0.5))
                    .draw();
                return (width, h + r2.h + 0.08);
            }

            const CARD_H: f32 = 0.21;
            const CARD_GAP: f32 = 0.025;
            let mut h = 0.01;
            ui.dy(h);

            for item in &mut self.replays {
                let card = Rect::new(0., 0., width, CARD_H);
                ui.fill_rect(card, semi_white(0.11));

                let btn_s = 0.072;
                let btn_gap = 0.018;
                let del_r = Rect::new(card.right() - 0.02 - btn_s, card.center().y - btn_s * 0.5, btn_s, btn_s);
                let exp_r = Rect::new(del_r.x - btn_gap - btn_s, del_r.y, btn_s, btn_s);
                let play_r = Rect::new(card.x, card.y, (exp_r.x - 0.015 - card.x).max(0.1), card.h);

                item.play_btn.set(ui, play_r);
                item.export_btn.set(ui, exp_r);
                item.delete_btn.set(ui, del_r);

                let text_x = card.x + 0.026;
                let text_max_w = (exp_r.x - 0.02 - text_x).max(0.1);

                // Line 1: timestamp + duration
                let ts_str = format_replay_timestamp(&item.info.recorded_at, &item.info.path);
                let dur_str = format_replay_duration(item.info.duration);
                let mut line1 = format!("{ts_str}  ·  {dur_str}");
                if item.info.device_width > 0 && item.info.device_height > 0 {
                    line1.push_str(&format!("  ·  {}×{}", item.info.device_width, item.info.device_height));
                }
                ui.text(line1)
                    .pos(text_x, card.y + 0.032)
                    .max_width(text_max_w)
                    .size(0.44)
                    .color(WHITE)
                    .draw();

                // Line 2: accuracy + P/G/B/M summary
                let s = &item.info.summary;
                let total = s.perfect + s.good + s.bad + s.miss;
                let acc = if total > 0 {
                    ((s.perfect as f64 + s.good as f64 * 0.65) / total as f64) * 100.0
                } else {
                    0.0
                };
                let badge = if total > 0 && s.good == 0 && s.bad == 0 && s.miss == 0 {
                    "AP  "
                } else if total > 0 && s.bad == 0 && s.miss == 0 {
                    "FC  "
                } else {
                    ""
                };
                let line2 = format!(
                    "{badge}{acc:.2}%   P{}  G{}  B{}  M{}",
                    s.perfect, s.good, s.bad, s.miss
                );
                ui.text(line2)
                    .pos(text_x, card.y + 0.115)
                    .max_width(text_max_w)
                    .size(0.40)
                    .color(semi_white(0.76))
                    .draw();

                // Action icons on the right: Export & Delete
                let exp_ir = exp_r.feather(-0.01);
                ui.fill_rect(exp_r, semi_white(0.14));
                ui.fill_rect(exp_ir, (*self.icons.export, exp_ir, ScaleType::Fit, WHITE));

                let del_ir = del_r.feather(-0.01);
                ui.fill_rect(del_r, Color::new(0.85, 0.22, 0.28, 0.22));
                ui.fill_rect(del_ir, (*self.icons.delete, del_ir, ScaleType::Fit, Color::new(1.0, 0.55, 0.58, 1.0)));

                let step = CARD_H + CARD_GAP;
                ui.dy(step);
                h += step;
            }
            (width, h + 0.08)
        });
    }

    fn side_chart_info(&mut self, ui: &mut Ui, rt: f32) -> Result<()> {
        let h = 0.11;
        let pad = 0.03;
        let width = self.side_content.width() - pad;

        let vpad = 0.02;
        let hpad = 0.01;
        let dx = width / 2.;
        let mut r = Rect::new(hpad, ui.top * 2. - h + vpad, dx - hpad * 2., h - vpad * 2.);
        if ui.button("cancel", r, tl!("edit-cancel")) {
            if self.info_edit.as_ref().is_some_and(|it| it.updated) {
                confirm_dialog(tl!("warn"), tl!("cancel-not-saved"), self.confirm_cancel_edit.clone());
            } else {
                self.hide_side(rt);
            }
        }
        r.x += dx;
        if ui.button("save", r, tl!("edit-save")) {
            self.save_edit();
        }

        ui.ensure_touches()
            .retain(|it| !matches!(it.phase, TouchPhase::Started) || self.edit_scroll.contains(it));

        self.edit_scroll.size((width, ui.top * 2. - h));
        self.edit_scroll.render(ui, |ui| {
            let (w, mut h) = render_chart_info(ui, self.info_edit.as_mut().unwrap(), width);
            h += 0.06;
            ui.dy(h);
            let r = Rect::new(0.04, 0., 0.23, 0.07);
            if ui.button("edit_tags", r, tl!("edit-tags")) {
                self.tags.set(self.info_edit.as_ref().unwrap().info.tags.clone());
                self.tags.enter(rt);
            }
            (w, h + 0.1)
        });
        Ok(())
    }

    fn side_info(&mut self, ui: &mut Ui) {
        let pad = 0.03;
        ui.dx(pad);
        ui.dy(0.03);
        let width = self.side_content.width() - pad;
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
            item(tl!("info-name"), self.info.name.as_str().into());
            item(tl!("info-composer"), self.info.composer.as_str().into());
            item(tl!("info-charter"), self.info.charter.as_str().into());
            item(tl!("info-difficulty"), format!("{} ({:.1})", self.info.level, self.info.difficulty).into());
            item(tl!("info-desc"), self.info.intro.as_str().into());
            if let Some(id) = self.info.id {
                item("ID".into(), id.to_string().into());
            }
            (width, h)
        });
    }

    fn side_mods(&mut self, ui: &mut Ui, rt: f32) {
        let pad = 0.03;
        ui.dx(pad);
        ui.dy(0.03);
        let width = self.side_content.width() - pad;
        self.mod_scroll.size((width - pad, ui.top * 2. - 0.06));
        self.mod_scroll.render(ui, |ui| {
            const ITEM_HEIGHT: f32 = 0.15;
            let mut h = 0.;
            macro_rules! dy {
                ($e:expr) => {{
                    let dy = $e;
                    h += dy;
                    ui.dy(dy);
                }};
            }
            dy!(ui.text(tl!("mods")).size(0.9).draw_using(&BOLD_FONT).h + 0.02);
            let rh = ITEM_HEIGHT * 3. / 5.;
            let rr = Rect::new(width - 0.24, (ITEM_HEIGHT - rh) / 2., 0.2, rh);
            let mut index = 0;
            let mut item = |title: Cow<'_, str>, subtitle: Option<Cow<'_, str>>, flag: Mods| {
                const TITLE_SIZE: f32 = 0.6;
                const SUBTITLE_SIZE: f32 = 0.35;
                const LEFT: f32 = 0.03;
                const PAD: f32 = 0.01;
                const SUB_MAX_WIDTH: f32 = 0.46;
                if let Some(subtitle) = subtitle {
                    let r1 = ui.text(Cow::clone(&title)).size(TITLE_SIZE).measure();
                    let r2 = ui
                        .text(Cow::clone(&subtitle))
                        .size(SUBTITLE_SIZE)
                        .max_width(SUB_MAX_WIDTH)
                        .no_baseline()
                        .measure();
                    let h = r1.h + PAD + r2.h;
                    ui.text(subtitle)
                        .pos(LEFT, (ITEM_HEIGHT + h) / 2. - r2.h)
                        .size(SUBTITLE_SIZE)
                        .max_width(SUB_MAX_WIDTH)
                        .multiline()
                        .color(semi_white(0.6))
                        .draw();
                    ui.text(title).pos(LEFT, (ITEM_HEIGHT - h) / 2.).no_baseline().size(TITLE_SIZE).draw();
                } else {
                    ui.text(title)
                        .pos(LEFT, ITEM_HEIGHT / 2.)
                        .anchor(0., 0.5)
                        .no_baseline()
                        .size(TITLE_SIZE)
                        .draw();
                }
                if self.mod_btns.len() <= index {
                    self.mod_btns.push(Default::default());
                }
                let (btn, clicked) = &mut self.mod_btns[index];
                if *clicked {
                    *clicked = false;
                    self.mods.toggle_mod(flag);
                }
                let on = self.mods.contains(flag);
                let oh = rr.h;
                btn.build(ui, rt, rr, |ui, path| {
                    let ct = rr.center();
                    ui.fill_path(&path, if on { WHITE } else { ui.background() });
                    ui.text(if on { ttl!("switch-on") } else { ttl!("switch-off") })
                        .pos(ct.x, ct.y)
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .size(0.5 * (1. - (1. - rr.h / oh).powf(1.3)))
                        .max_width(rr.w)
                        .color(if on { Color::new(0.3, 0.3, 0.3, 1.) } else { WHITE })
                        .draw();
                });
                dy!(ITEM_HEIGHT);
                index += 1;
            };
            item(tl!("mods-autoplay"), Some(tl!("mods-autoplay-sub")), Mods::AUTOPLAY);
            item(tl!("mods-flip-x"), Some(tl!("mods-flip-x-sub")), Mods::FLIP_X);
            item(tl!("mods-fade-in"), Some(tl!("mods-fade-in-sub")), Mods::FADE_IN);
            item(tl!("mods-fade-out"), Some(tl!("mods-fade-out-sub")), Mods::FADE_OUT);
            item(tl!("mods-nightcore"), Some(tl!("mods-nightcore-sub")), Mods::NIGHTCORE);
            item(tl!("mods-rainbow"), Some(tl!("mods-rainbow-sub")), Mods::RAINBOW);
            item(tl!("mods-instant-death-ap"), Some(tl!("mods-instant-death-ap-sub")), Mods::INSTANT_DEATH_AP);
            item(tl!("mods-instant-death-fc"), Some(tl!("mods-instant-death-fc-sub")), Mods::INSTANT_DEATH_FC);
            item(tl!("mods-no-shader"), Some(tl!("mods-no-shader-sub")), Mods::NO_SHADER);
            (width, h + 0.2)
        });
    }

    fn save_edit(&mut self) {
        let Some(edit) = &self.info_edit else { unreachable!() };
        let info = edit.info.clone();
        let path = self.local_path.clone().unwrap();
        let edit = edit.clone();
        let def_illu = self.illu.texture.1.clone();
        self.save_task = Some(Task::new(async move {
            let dir = prpr::dir::Dir::new(format!("{}/{path}", dir::charts()?))?;
            let patches = edit.to_patches().await.with_context(|| tl!("edit-load-file-failed"))?;
            for (name, bytes) in patches.into_iter() {
                dir.create(name)?.write_all(&bytes)?;
            }
            let _ = std::fs::remove_file(thumbnail_path(&path)?);
            load_local_tuple(&path, def_illu, info).await
        }));
    }

    fn update_chart_info(&self) -> Result<()> {
        Self::global_update_chart_info(self.local_path.as_ref().unwrap(), self.info.clone())
    }

    fn global_update_chart_info(local_path: &str, info: BriefChartInfo) -> Result<()> {
        let _ = std::fs::remove_file(thumbnail_path(local_path)?);
        if let Some(index) = get_data().find_chart_by_path(local_path) {
            get_data_mut().charts[index].info = info;
        }
        NEED_UPDATE.store(true, Ordering::Relaxed);
        save_data()?;
        Ok(())
    }

    fn load_tuple(&mut self, (local_path, info, preview, illu): LocalTuple) -> Result<()> {
        self.local_path = Some(local_path);
        if let Some(preview) = &mut self.preview {
            preview.pause()?;
        }
        self.preview = Some(create_music(preview)?);
        self.info = info.into();
        self.illu = illu;
        self.update_chart_info()?;

        Ok(())
    }

    fn to_bare_chart_ref(&self) -> ChartRef {
        ChartRef::new_bare(self.info.id, self.local_path.as_deref())
    }

    fn toggle_in(&mut self, uuid: Uuid) {
        let data = get_data();
        let col = data.collection_info(&uuid).as_ref().clone();
        let chart_ref = self.to_bare_chart_ref();
        let add = col.charts.iter().all(|it| it != &chart_ref);
        if col.update(uuid, &[chart_ref], add) {
            self.is_fav = None;
            FAV_UPDATED.store(true, Ordering::SeqCst);
            if add {
                show_message(tl!("fav-added")).duration(1.5).ok();
            }
        }
    }

    fn get_fav_menu_options(&mut self) -> Vec<String> {
        let data = get_data();
        let mut options = Vec::new();
        self.fav_menu_options.clear();
        let chart_ref = self.to_bare_chart_ref();
        for uuid in data.collection_uuids() {
            let col = data.collection_info(uuid);
            self.fav_menu_options.push(*uuid);
            let contains = col.charts.iter().any(|it| it == &chart_ref);
            options.push(format!("{} {}", if contains { '\u{2713}' } else { ' ' }, col.name));
        }
        options
    }
}

impl Scene for SongScene {
    fn on_result(&mut self, tm: &mut TimeManager, res: Box<dyn Any>) -> Result<()> {
        let res = match res.downcast::<SimpleRecord>() {
            Err(res) => res,
            Ok(rec) => {
                self.fade_start = tm.now() as f32 + fade_in_time().unwrap_or_default();
                if let Some(record) = &mut self.record {
                    record.update(&rec);
                } else {
                    self.record = Some(*rec);
                }
                return Ok(());
            }
        };
        let res = match res.downcast::<anyhow::Error>() {
            Ok(error) => {
                show_error(error.context(tl!("load-chart-failed")));
                return Ok(());
            }
            Err(res) => res,
        };
        if let Ok(offset) = res.downcast::<Option<f32>>() {
            if let Some(offset) = *offset {
                if let Some(local_path) = self.local_path.as_ref() {
                    let dir_path = format!("{}/{local_path}", dir::charts()?);
                    let path = std::path::Path::new(&dir_path);
                    if !path.exists() {
                        std::fs::create_dir_all(path)?;
                    }
                    let dir = prpr::dir::Dir::new(dir_path)?;
                    let mut info: ChartInfo = serde_yaml::from_reader(&dir.open("info.yml")?)?;
                    info.offset = offset;
                    dir.create("info.yml")?.write_all(serde_yaml::to_string(&info)?.as_bytes())?;
                    let thumb = thumbnail_path(local_path)?;
                    if thumb.exists() {
                        std::fs::remove_file(thumb)?;
                    }
                    show_message(tl!("edit-saved")).ok();
                }
            }
        }
        Ok(())
    }

    fn pause(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if let Some(preview) = &mut self.preview {
            preview.pause()?;
        }
        Ok(())
    }

    fn resume(&mut self, _tm: &mut TimeManager) -> Result<()> {
        if let Some(preview) = &mut self.preview {
            preview.play()?;
        }
        Ok(())
    }

    fn enter(&mut self, tm: &mut TimeManager, _target: Option<RenderTarget>) -> Result<()> {
        if self.first_in {
            self.first_in = false;
            tm.seek_to(-fade_in_time().unwrap_or_default() as _);
        } else if self
            .local_path
            .as_ref()
            .is_some_and(|path| get_data().find_chart_by_path(path).is_none())
        {
            self.next_scene = Some(NextScene::PopWithResult(Box::new(true)));
            return Ok(());
        }
        if let Some(music) = &mut self.preview {
            music.seek_to(0.)?;
            music.play()?;
        }
        self.update_menu();
        self.refresh_replays();
        Ok(())
    }

    fn touch(&mut self, tm: &mut TimeManager, touch: &Touch) -> Result<bool> {
        let t = tm.now() as f32;
        if self.scene_task.is_some() || self.save_task.is_some() || self.export_task.is_some() {
            return Ok(true);
        }
        let rt = tm.real_time() as f32;
        if self.tags.touch(touch, rt) {
            return Ok(true);
        }
        if self.menu.showing() {
            self.menu.touch(touch, t);
            return Ok(true);
        }
        if self.fav_menu.showing() {
            self.fav_menu.touch(touch, t);
            return Ok(true);
        }
        if self.side_enter_time.is_finite() {
            if self.side_enter_time > 0. && rt > self.side_enter_time + edit_transit().unwrap_or_default() {
                if touch.position.x < 1. - self.side_content.width() && touch.phase == TouchPhase::Started && self.save_task.is_none() {
                    if matches!(self.side_content, SideContent::Mods) {
                        if let Some(path) = self.local_path.as_deref() {
                            if let Some(index) = get_data().find_chart_by_path(path) {
                                let chart = &mut get_data_mut().charts[index];
                                if chart.mods != self.mods {
                                    chart.mods = self.mods;
                                    save_data()?;
                                }
                            }
                        }
                    }
                    if matches!(self.side_content, SideContent::Edit) && self.info_edit.as_ref().is_some_and(|it| it.updated) {
                        confirm_dialog(tl!("warn"), tl!("cancel-not-saved"), self.confirm_cancel_edit.clone());
                    } else {
                        self.hide_side(rt);
                    }
                    return Ok(true);
                }
                match self.side_content {
                    SideContent::Edit => {
                        if self.edit_scroll.touch(touch, t) {
                            return Ok(true);
                        }
                    }
                    SideContent::Replays => {
                        if self.replay_scroll.contains(touch) {
                            for item in &mut self.replays {
                                if item.export_btn.touch(touch) {
                                    button_hit();
                                    let path = item.info.path.clone();
                                    let fname = path
                                        .file_name()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("replay.rephi")
                                        .to_owned();
                                    self.export_target = Some(ExportTarget::Replay(path));
                                    request_export(fname);
                                    return Ok(true);
                                }
                                if item.delete_btn.touch(touch) {
                                    button_hit();
                                    self.pending_delete_replay = Some(item.info.path.clone());
                                    confirm_delete(self.should_delete_replay.clone());
                                    return Ok(true);
                                }
                                if item.play_btn.touch(touch) {
                                    button_hit();
                                    self.pending_play_replay = Some(item.info.path.clone());
                                    return Ok(true);
                                }
                            }
                        }
                        if self.replay_scroll.touch(touch, t) {
                            return Ok(true);
                        }
                    }
                    SideContent::Info => {
                        if self.info_scroll.touch(touch, t) {
                            return Ok(true);
                        }
                    }
                    SideContent::Mods => {
                        if self.mod_scroll.touch(touch, t) {
                            return Ok(true);
                        }
                        for (btn, clicked) in &mut self.mod_btns {
                            if btn.touch(touch, rt) {
                                *clicked = true;
                                return Ok(true);
                            }
                        }
                    }
                }
            }
            return Ok(false);
        }
        if self.back_btn.touch(touch) {
            button_hit();
            self.next_scene = Some(NextScene::PopWithResult(Box::new(false)));
            return Ok(true);
        }
        if self.scene_task.is_none() && self.next_scene.is_none() && self.play_btn.touch(touch, t) {
            if self.local_path.is_some() {
                self.launch(GameMode::Normal, false)?;
            }
            return Ok(true);
        }
        if !self.menu_options.is_empty() && self.menu_btn.touch(touch) {
            button_hit();
            self.need_show_menu = true;
            return Ok(true);
        }
        if self.fav_btn.touch(touch) {
            self.fav_long_touch.reset();
            button_hit();
            let data = get_data();
            if let Some(uuid) = data.collection_uuids().iter().find(|uuid| data.collection_info(uuid).is_default) {
                self.toggle_in(*uuid);
            }
            return Ok(true);
        }
        if self.fav_btn.long_touch(touch, t, &mut self.fav_long_touch) {
            button_hit();
            let options = self.get_fav_menu_options();
            self.fav_menu.set_options(options);
            self.need_show_fav_menu = true;
            return Ok(true);
        }
        if let Some(path) = &self.local_path {
            if self.replay_btn.touch(touch) {
                button_hit();
                self.refresh_replays();
                self.side_content = SideContent::Replays;
                self.side_enter_time = rt;
                return Ok(true);
            }
            if self.edit_btn.touch(touch) {
                button_hit();
                let mut info: ChartInfo = serde_yaml::from_str(&std::fs::read_to_string(format!("{}/{path}/info.yml", dir::charts()?))?)?;
                info.id = self.info.id;
                self.info_edit = Some(ChartInfoEdit::new(info));
                self.side_content = SideContent::Edit;
                self.side_enter_time = rt;
                return Ok(true);
            }
            if self.mod_btn.touch(touch) {
                button_hit();
                self.side_content = SideContent::Mods;
                self.side_enter_time = rt;
                return Ok(true);
            }
        }
        if self.info_btn.touch(touch) {
            button_hit();
            self.side_content = SideContent::Info;
            self.side_enter_time = rt;
            return Ok(true);
        }

        Ok(false)
    }

    fn update(&mut self, tm: &mut TimeManager) -> Result<()> {
        let t = tm.now() as f32;
        self.menu.update(t);
        self.fav_menu.update(t);
        if self.fav_btn.update_long_touch(t, &mut self.fav_long_touch) {
            button_hit();
            let options = self.get_fav_menu_options();
            self.fav_menu.set_options(options);
            self.need_show_fav_menu = true;
        }
        self.illu.settle(t);
        let rt = tm.real_time() as f32;
        self.tags.update(rt);
        if self.tags.confirmed.take() == Some(true) {
            let mut tags = self.tags.tags.tags().to_vec();
            tags.push(self.tags.division.to_owned());
            if let Some(edit) = self.info_edit.as_mut() {
                edit.info.tags = tags;
                edit.updated = true;
            }
        }
        if self.side_enter_time < 0. && -rt + edit_transit().unwrap_or_default() < self.side_enter_time {
            self.side_enter_time = f32::INFINITY;
        }
        if replay_list_version() != self.replay_version {
            self.refresh_replays();
        }
        if matches!(self.side_content, SideContent::Replays) && self.side_enter_time.is_finite() {
            if self.replay_scroll.y_scroller.pulled {
                self.replay_scroll.y_scroller.offset = 0.;
                self.refresh_replays();
            }
            self.replay_scroll.update(t);
        }
        if let Some(path) = self.pending_play_replay.take() {
            self.launch_replay_player(path);
        }
        if self.should_delete_replay.swap(false, Ordering::Relaxed) {
            if let Some(path) = self.pending_delete_replay.take() {
                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        show_message(tl!("replay-deleted")).ok();
                        self.refresh_replays();
                    }
                    Err(err) => {
                        show_error(anyhow::Error::new(err).context(tl!("replay-delete-failed")));
                    }
                }
            }
        }
        if let Some(task) = &mut self.preview_task {
            if let Some(result) = task.take() {
                match result {
                    Err(err) => {
                        show_error(err.context(tl!("load-preview-failed")));
                    }
                    Ok(clip) => {
                        self.preview = Some(create_music(clip)?);
                    }
                }
                self.preview_task = None;
            }
        }
        if let Some(task) = &mut self.scene_task {
            if let Some(res) = poll_future(task.as_mut()) {
                match res {
                    Err(err) => {
                        error!(?err, "failed to play");
                        *self.background.lock().unwrap() = None;
                        self.tr_start = f32::NAN;
                        Dialog::plain(tl!("failed-to-play"), format!("{err:?}")).show();
                    }
                    Ok(scene) => self.next_scene = Some(scene),
                }
                self.scene_task = None;
            }
        }
        if self.menu.changed() {
            match self.menu_options[self.menu.selected()] {
                "delete" => {
                    confirm_delete(self.should_delete.clone());
                }
                "exercise" => {
                    self.launch(GameMode::Exercise, false)?;
                }
                "offset" => {
                    self.launch(GameMode::TweakOffset, false)?;
                }
                "unlock" => {
                    self.launch(GameMode::Normal, true)?;
                }
                "export" => {
                    if let Some(path) = self.local_path.clone() {
                        self.export_target = Some(ExportTarget::Chart(path));
                        request_export(format!("{}.zip", sanitize(&self.info.name)));
                    }
                }
                _ => {}
            }
        }
        if let Some(config) = take_export() {
            fn export_chart_inner(path: String, output: File) -> Result<()> {
                let charts = dir::charts()?;
                compress_folder(Path::new(&format!("{charts}/{path}")), &mut BufWriter::new(output))?;
                Ok(())
            }

            let target = self
                .export_target
                .take()
                .or_else(|| self.local_path.clone().map(ExportTarget::Chart));

            match config {
                Err(err) => show_error(err.into()),
                Ok(mut config) => {
                    if let Some(target) = target {
                        let (tx, rx) = mpsc::sync_channel(1);
                        std::thread::spawn(move || {
                            let result = match target {
                                ExportTarget::Chart(path) => export_chart_inner(path, config.file),
                                ExportTarget::Replay(src_path) => File::open(&src_path)
                                    .and_then(|mut f| std::io::copy(&mut f, &mut config.file))
                                    .map(|_| ())
                                    .map_err(anyhow::Error::new),
                            };
                            if result.is_err() {
                                if let Err(err) = (config.deleter)() {
                                    warn!("failed to delete export file: {:?}", err);
                                }
                            }
                            let _ = tx.send(result);
                        });
                        self.export_task = Some(rx);
                    }
                }
            }
        }
        if let Some(rx) = &mut self.export_task {
            match rx.try_recv() {
                Ok(Err(err)) => {
                    show_error(err);
                    self.export_task = None;
                }
                Ok(Ok(())) => {
                    resolve_export();
                    self.export_task = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    show_error(Error::msg("Export thread panicked"));
                    self.export_task = None;
                }
            }
        }
        if self.should_delete.fetch_and(false, Ordering::Relaxed) {
            if let Some(path) = &self.local_path {
                delete_local_chart(path)?;
            }
            self.next_scene = Some(NextScene::PopWithResult(Box::new(true)));
        }
        if self.fav_menu.changed() {
            let selected = self.fav_menu.selected();
            self.fav_menu.set_selected(usize::MAX);
            self.toggle_in(self.fav_menu_options[selected]);
            let _ = save_data();
            let options = self.get_fav_menu_options();
            self.fav_menu.set_options(options);
        }
        if let Some(task) = &mut self.save_task {
            if let Some(res) = task.take() {
                match res {
                    Err(err) => show_error(err.context(tl!("edit-save-failed"))),
                    Ok(tuple) => {
                        self.load_tuple(tuple)?;
                        if let Some(edit) = self.info_edit.as_mut() {
                            edit.updated = false;
                        }
                        show_message(tl!("edit-saved")).ok();
                    }
                }
                self.save_task = None;
            }
        }
        if self.confirm_cancel_edit.swap(false, Ordering::Relaxed) {
            self.hide_side(rt);
        }
        if self.tr_start.is_nan() && self.background.lock().unwrap().is_some() && !get_data().prefer_reduced_motion {
            self.tr_start = rt;
        }

        Ok(())
    }

    fn render(&mut self, tm: &mut TimeManager, ui: &mut Ui) -> Result<()> {
        set_camera(&ui.camera());
        let t = tm.now() as f32;
        clear_background(BLACK);
        ui.fill_rect(ui.screen_rect(), (*self.illu.texture.1, ui.screen_rect()));
        ui.fill_rect(ui.screen_rect(), semi_black(0.55));

        let r = ui.back_rect();
        self.back_btn.set(ui, r);
        ui.fill_rect(r, (*self.icons.back, r, ScaleType::Fit));

        let alpha = fade_in_time().map_or(1., |tt| ((t - self.fade_start) / tt).clamp(-1., 0.) + 1.);
        ui.alpha::<Result<()>>(alpha, |ui| {
            let r = ui
                .text(&self.info.name)
                .max_width(0.57 - r.right())
                .size(1.2)
                .pos(r.right() + 0.02, r.y)
                .draw();
            ui.text(&self.info.composer)
                .size(0.5)
                .pos(r.x + 0.02, r.bottom() + 0.03)
                .color(semi_white(0.8))
                .draw();

            // bottom bar
            let s = 0.25;
            let r = Rect::new(-0.94, ui.top - s - 0.06, s, s);
            let icon = self.record.as_ref().map_or(0, |it| icon_index(it.score as _, it.full_combo));
            ui.fill_rect(r, (*self.rank_icons[icon], r, ScaleType::Fit));
            let score = self.record.as_ref().map(|it| it.score).unwrap_or_default();
            let accuracy = self.record.as_ref().map(|it| it.accuracy).unwrap_or_default();
            let r = ui
                .text(format!("{score:07}"))
                .pos(r.right() + 0.01, r.center().y)
                .anchor(0., 1.)
                .size(1.2)
                .draw();
            ui.text(format!("{:.2}%", accuracy * 100.))
                .pos(r.x, r.bottom() + 0.01)
                .anchor(0., 0.)
                .size(0.7)
                .color(semi_white(0.7))
                .draw();

            if self.local_path.is_some() {
                let h = 0.09;
                let mut r = Rect::new(r.x, r.y - h - 0.005, h, h);
                let label = if self.replays.is_empty() {
                    tl!("replays").into_owned()
                } else {
                    format!("{} ({})", tl!("replays"), self.replays.len())
                };
                let tr = ui
                    .text(label)
                    .pos(r.x + 0.01, r.center().y)
                    .anchor(0., 0.5)
                    .no_baseline()
                    .size(0.62)
                    .draw();
                r.w = (tr.right() - r.x + 0.02).max(0.16);
                self.replay_btn.set(ui, r);
            }

            // play button
            let w = 0.26;
            let pad = 0.08;
            let r = Rect::new(1. - pad - w, ui.top - pad - w, w, w);
            self.play_btn.render_shadow(ui, r, t, |ui, path| {
                ui.fill_path(&path, semi_white(0.3));
                let r = r.feather(-0.04);
                ui.fill_rect(r, (*self.icons.play, r, ScaleType::Fit));
            });

            ui.scope(|ui| {
                ui.dx(1. - 0.03);
                ui.dy(-ui.top + 0.03);
                let s = 0.08;
                let r = Rect::new(-s, 0., s, s);
                let cc = semi_white(0.4);
                ui.fill_rect(r, (*self.icons.menu, r, ScaleType::Fit, if self.menu_options.is_empty() { cc } else { WHITE }));
                self.menu_btn.set(ui, r);
                if self.need_show_menu {
                    self.need_show_menu = false;
                    self.menu.set_bottom(true);
                    self.menu.set_selected(usize::MAX);
                    let d = 0.28;
                    let h = self.menu_options.len().min(5) as f32 * 0.1;
                    self.menu.show(ui, t, Rect::new(r.x - d, r.bottom() + 0.02, r.w + d, h));
                }
                ui.dx(-r.w - 0.03);
                ui.fill_rect(r, (*self.icons.info, r, ScaleType::Fit));
                self.info_btn.set(ui, r);
                ui.dx(-r.w - 0.03);

                let is_fav = if let Some(fav) = self.is_fav {
                    fav
                } else {
                    let chart_ref = self.to_bare_chart_ref();
                    let fav = get_data().collections().any(|col| col.charts.iter().any(|it| it == &chart_ref));
                    self.is_fav = Some(fav);
                    fav
                };
                let fav_icon = if is_fav { &self.icons.star } else { &self.icons.star_outline };
                ui.fill_rect(r, (**fav_icon, r, ScaleType::Fit));
                self.fav_btn.set(ui, r);
                if self.need_show_fav_menu {
                    self.need_show_fav_menu = false;
                    self.fav_menu.set_bottom(true);
                    self.fav_menu.set_selected(usize::MAX);
                    let d = 0.28;
                    let h = self.fav_menu_options.len().min(5) as f32 * 0.1;
                    self.fav_menu.show(ui, t, Rect::new(r.x - d, r.bottom() + 0.02, r.w + d, h));
                }
                ui.dx(-r.w - 0.03);

                ui.fill_rect(r, (*self.icons.edit, r, ScaleType::Fit, if self.local_path.is_some() { WHITE } else { cc }));
                self.edit_btn.set(ui, r);
                ui.dx(-r.w - 0.03);

                ui.fill_rect(r, (*self.icons.r#mod, r, ScaleType::Fit, if self.local_path.is_some() { WHITE } else { cc }));
                self.mod_btn.set(ui, r);
            });

            let rt = tm.real_time() as f32;
            if self.side_enter_time.is_finite() {
                let p = edit_transit().map_or(1., |t| ((rt - self.side_enter_time.abs()) / t).min(1.));
                let p = 1. - (1. - p).powi(3);
                let p = if self.side_enter_time < 0. { 1. - p } else { p };
                ui.fill_rect(ui.screen_rect(), semi_black(p * 0.6));
                let w = self.side_content.width();
                let lf = f32::tween(&1.04, &(1. - w), p);
                ui.scope(|ui| {
                    ui.dx(lf);
                    ui.dy(-ui.top);
                    let r = Rect::new(-0.2, 0., 0.2 + w, ui.top * 2.);
                    ui.fill_rect(r, (Color::default(), (r.x, r.y), Color::new(0., 0., 0., p * 0.7), (r.right(), r.y)));

                    match self.side_content {
                        SideContent::Edit => self.side_chart_info(ui, rt),
                        SideContent::Replays => {
                            self.side_replays(ui);
                            Ok(())
                        }
                        SideContent::Info => {
                            self.side_info(ui);
                            Ok(())
                        }
                        SideContent::Mods => {
                            self.side_mods(ui, rt);
                            Ok(())
                        }
                    }
                })?;
            }

            Ok(())
        })?;

        self.menu.render(ui, t, 1.);
        self.fav_menu.render(ui, t, 1.);

        if self.save_task.is_some() {
            ui.full_loading(tl!("edit-saving"), t);
        }
        if self.export_task.is_some() {
            ui.full_loading(tl!("exporting"), t);
        }
        let rt = tm.real_time() as f32;
        self.tags.render(ui, rt);

        if !self.tr_start.is_nan() {
            let p = ((rt - self.tr_start - 0.2) / 0.4).clamp(0., 1.);
            if p >= 1. {
                self.tr_start = f32::NAN;
            }
            let p = 1. - (1. - p).powi(3);
            let mut r = ui.screen_rect();
            r.y += r.h * (1. - p);
            rect_shadow(r, 0.01, 0.5);
            ui.fill_rect(r, (**self.background.lock().unwrap().as_ref().unwrap(), r));
            ui.fill_rect(r, semi_black(0.3));
        }

        self.sf.render(ui, t);

        Ok(())
    }

    fn next_scene(&mut self, tm: &mut TimeManager) -> NextScene {
        if !self.tr_start.is_nan() {
            return NextScene::None;
        }
        if let Some(scene) = self.next_scene.take().or_else(|| self.sf.next_scene(tm.now() as _)) {
            if matches!(scene, NextScene::Pop | NextScene::PopWithResult(_)) {
                prpr::mirror::send_status(prpr::tr("正在选取谱面", "Selecting chart"));
            }
            *self.background.lock().unwrap() = None;
            if let Some(music) = &mut self.preview {
                let _ = music.pause();
            }
            scene
        } else {
            NextScene::None
        }
    }
}

pub fn compress_folder<W: Write + Seek>(src: &Path, dst: &mut W) -> Result<()> {
    let mut zip = ZipWriter::new(dst);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o755);
    for entry in WalkDir::new(src) {
        let entry = entry?;
        let path = entry.path();
        let name = path.strip_prefix(src)?;
        let mod_time = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .map(|t| DateTime::<Utc>::from(t).naive_utc())
            .unwrap_or_else(|| Utc::now().naive_utc());
        if path.is_file() {
            zip.start_file_from_path(name, options.last_modified_time(mod_time.try_into().unwrap_or_default()))?;
            let mut f = File::open(path)?;
            std::io::copy(&mut f, &mut zip)?;
        } else if !name.as_os_str().is_empty() {
            zip.add_directory_from_path(name, options.last_modified_time(mod_time.try_into().unwrap_or_default()))?;
        }
    }
    zip.finish()?;
    Ok(())
}
