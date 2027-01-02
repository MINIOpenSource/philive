prpr_l10n::tl_file!("library");

use super::{FavoritesPage, NextPage, Page, SharedState};
use crate::{
    charts_view::{ChartDisplayItem, ChartsView, NEED_UPDATE},
    collection::{ChartRef, LocalCollection},
    dir, get_data, get_data_mut,
    icons::Icons,
    page::{favorites::FAV_PAGE_RESULT, ChartItem},
    popup::Popup,
    save_data,
    scene::{compress_folder, confirm_dialog, ChartOrder},
};
use anyhow::{Error, Result};
use chrono::{DateTime, Utc};
use inputbox::InputBox;
#[cfg(target_os = "android")]
use jni::{jni_sig, jni_str, objects::JObject, refs::Global, vm::JavaVM, EnvUnowned};
use macroquad::prelude::*;
use prpr::{
    ext::{semi_black, RectExt, SafeTexture, ScaleType},
    scene::{request_file, request_input, return_input, show_error, show_message, take_input, NextScene},
    ui::{button_hit, DRectButton, Dialog, RectButton, Ui},
};
use serde::{Deserialize, Serialize};
use std::{
    any::Any,
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufWriter, Cursor, Write},
    mem,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
};
use tap::Tap;
use tracing::warn;
use uuid::Uuid;

pub static FAV_UPDATED: AtomicBool = AtomicBool::new(false);
pub static CHOOSE_COVER: AtomicBool = AtomicBool::new(false);

thread_local! {
    pub static CHOSEN_COVER: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub struct LibraryPage {
    view: ChartsView,

    icons: Arc<Icons>,

    import_btn: DRectButton,

    search_btn: DRectButton,
    search_str: String,
    search_clr_btn: RectButton,

    order_btn: DRectButton,
    order_menu: Popup,
    order_menu_options: Vec<ChartOrder>,
    need_show_order_menu: bool,
    current_order: ChartOrder,
    order_meta_menu: Popup,
    need_show_order_meta_menu: bool,

    order_rev: bool,

    // Favorites folder filter
    fav_btn: DRectButton,
    current_fav_index: Option<usize>,

    multi_operation_btn: DRectButton,
    multi_operation_menu: Popup,
    multi_operation_options: Vec<&'static str>,
    need_show_multi_operation_menu: bool,

    manage_fav_menu: Popup,
    manage_fav_menu_options: Vec<(Uuid, bool)>,
    need_show_manage_fav_menu: bool,

    multi_select_btn: DRectButton,
    multi_select_menu: Popup,
    need_show_multi_select_menu: bool,

    multi_select_cancel_btn: DRectButton,
    delete_multi: Arc<AtomicBool>,

    next_page: Option<NextPage>,

    export_paths: Option<Vec<String>>,
    export_task: Option<mpsc::Receiver<Result<()>>>,
    export_progress: Arc<AtomicU32>,
    export_total: usize,
}

impl LibraryPage {
    pub fn new(icons: Arc<Icons>, rank_icons: [SafeTexture; 8]) -> Result<Self> {
        NEED_UPDATE.store(true, Ordering::Relaxed);
        let view = ChartsView::new(Arc::clone(&icons), rank_icons);
        Ok(Self {
            view,

            icons,

            import_btn: DRectButton::new(),

            search_btn: DRectButton::new(),
            search_str: String::new(),
            search_clr_btn: RectButton::new(),

            order_btn: DRectButton::new(),
            order_menu: Popup::new().with_size(0.5),
            order_menu_options: Vec::new(),
            need_show_order_menu: false,
            current_order: ChartOrder::Default,
            order_meta_menu: Popup::new().with_size(0.5),
            need_show_order_meta_menu: false,

            order_rev: true,

            fav_btn: DRectButton::new(),
            current_fav_index: None,

            multi_operation_btn: DRectButton::new(),
            multi_operation_menu: Popup::new().with_size(0.5),
            multi_operation_options: Vec::new(),
            need_show_multi_operation_menu: false,

            manage_fav_menu: Popup::new().with_size(0.5).tap_mut(|it| it.set_auto_dismiss(false)),
            manage_fav_menu_options: Vec::new(),
            need_show_manage_fav_menu: false,

            multi_select_btn: DRectButton::new(),
            multi_select_menu: Popup::new()
                .with_size(0.5)
                .with_options(vec![tl!("multi-select-all").into_owned(), tl!("multi-select-invert").into_owned()]),
            need_show_multi_select_menu: false,

            multi_select_cancel_btn: DRectButton::new(),
            delete_multi: Arc::default(),

            next_page: None,

            export_paths: None,
            export_task: None,
            export_progress: Arc::default(),
            export_total: 0,
        })
    }

    fn sync_local(&mut self, s: &SharedState) {
        let mut charts_local = s.charts_local.iter().collect::<Vec<_>>();
        self.current_order.apply(&mut charts_local, |it| it);
        if self.order_rev {
            charts_local.reverse();
        }

        let search_by_id = if let Some(id_str) = self.search_str.strip_prefix('#') {
            id_str.trim().parse::<i32>().ok()
        } else {
            None
        };
        let search_lower = self.search_str.to_ascii_lowercase();
        let local_matcher = |chart: &ChartItem| {
            if let Some(search_id) = search_by_id {
                chart.info.id == Some(search_id)
            } else {
                chart.info.name.to_ascii_lowercase().contains(&search_lower)
            }
        };

        let mut charts = Vec::new();
        if let Some(fav_index) = self.current_fav_index {
            let local_chart_map: HashMap<&str, &ChartItem> = charts_local.iter().map(|it| (it.local_path.as_deref().unwrap(), *it)).collect();
            charts.extend(get_data().collection_by_index(fav_index).charts.iter().filter_map(|it| {
                if let Some(item) = local_chart_map.get(&*it.path) {
                    local_matcher(item).then(|| ChartDisplayItem::new(Some((*item).clone()), None))
                } else if let Ok(Some(local_path)) = it.find_local_path() {
                    local_chart_map
                        .get(&*local_path)
                        .and_then(|item| local_matcher(item).then(|| ChartDisplayItem::new(Some((*item).clone()), None)))
                } else {
                    None
                }
            }));
            self.current_order.apply(&mut charts, |it| it.chart.as_ref().unwrap());
            if self.order_rev {
                charts.reverse();
            }
        } else {
            charts.extend(
                charts_local
                    .iter()
                    .filter(|it| local_matcher(it))
                    .map(|it| ChartDisplayItem::new(Some((*it).clone()), None)),
            );
        }
        self.view.set(s.t, charts);
    }

    fn check_fav_page(&mut self, s: &mut SharedState) {
        if let Some(result) = FAV_PAGE_RESULT.with(|it| it.borrow_mut().take()) {
            self.current_fav_index = result;
            self.sync_local(s);
        }
    }

    fn update_order_meta_menu_options(&mut self) {
        self.order_meta_menu.set_options(vec![
            tl!("order-by", "order" => self.current_order.label()),
            if self.order_rev { tl!("order-desc") } else { tl!("order-asc") }.into(),
        ]);
    }

    fn get_move_fav_menu_options(&mut self) -> Option<Vec<String>> {
        let sel = self.view.multi_select.as_ref()?;
        if sel.is_empty() {
            return None;
        }
        let data = get_data();
        let mut options = Vec::new();
        self.manage_fav_menu_options.clear();
        for uuid in data.collection_uuids() {
            let col = data.collection_info(uuid);
            let paths = col.charts.iter().collect::<HashSet<_>>();
            let all_in = sel.iter().all(|chart_ref| paths.contains(chart_ref));
            self.manage_fav_menu_options.push((*uuid, all_in));
            options.push(format!("{} {}", if all_in { '\u{2713}' } else { ' ' }, col.name));
        }
        Some(options)
    }
}

pub struct ExportConfig {
    pub file: File,
    pub deleter: Box<dyn FnOnce() -> io::Result<()> + Send>,
}

#[derive(Serialize, Deserialize)]
pub struct ExportInfo {
    pub exported_at: DateTime<Utc>,
    pub version: String,
}

static EXPORT_CONFIG: Mutex<Option<io::Result<ExportConfig>>> = Mutex::new(None);
#[cfg(target_os = "ios")]
static EXPORT_PICKER_PATH: Mutex<Option<String>> = Mutex::new(None);

#[cfg(target_os = "ios")]
fn present_export_picker(path: String) {
    use objc2::{available, define_class, rc::Retained, runtime::ProtocolObject, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
    use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};

    thread_local! {
        static DELEGATE: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
    }

    define_class! {
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        struct PickerDelegate;

        unsafe impl NSObjectProtocol for PickerDelegate {}

        unsafe impl UIDocumentPickerDelegate for PickerDelegate {
            #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
            fn did_pick_documents_at_urls(&self, _controller: &UIDocumentPickerViewController, _urls: &NSArray<NSURL>) {
                show_message(tl!("exported")).ok();
            }
        }
    }

    impl PickerDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            unsafe { objc2::msg_send![super(this), init] }
        }
    }

    let mtm = MainThreadMarker::new().unwrap();

    let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
    let urls = NSArray::from_retained_slice(&[url]);
    let picker = UIDocumentPickerViewController::alloc(mtm);
    let picker = if available!(ios = 14.0.0) {
        UIDocumentPickerViewController::initForExportingURLs_asCopy(picker, &urls, true)
    } else {
        #[allow(deprecated)]
        {
            use objc2_ui_kit::UIDocumentPickerMode;
            UIDocumentPickerViewController::initWithURLs_inMode(picker, &urls, UIDocumentPickerMode::ExportToService)
        }
    };
    let dlg_obj = PickerDelegate::new(mtm);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*dlg_obj)));
    DELEGATE.with(|it| *it.borrow_mut() = Some(dlg_obj));

    if let Some(controller) = inputbox::backend::IOS::get_top_view_controller(mtm) {
        controller.presentViewController_animated_completion(&picker, true, None);
    } else {
        show_error(Error::msg("Failed to present export dialog"));
    }
}

pub fn request_export(suggested_name: String) -> bool {
    cfg_if::cfg_if! {
        if #[cfg(target_os = "android")] {
            unsafe {
                let env = miniquad::native::attach_jni_env();
                let ctx = ndk_context::android_context().context();
                let class = (**env).GetObjectClass.unwrap()(env, ctx);
                let method =
                    (**env).GetMethodID.unwrap()(env, class, c"showExportDialog".as_ptr() as _, c"(Ljava/lang/String;)V".as_ptr() as _);
                let url = std::ffi::CString::new(suggested_name).unwrap();
                (**env).CallVoidMethod.unwrap()(
                    env,
                    ctx,
                    method,
                    (**env).NewStringUTF.unwrap()(env, url.as_ptr()),
                );
            }
            true
        } else if #[cfg(target_os = "ios")] {
            use objc2_foundation::NSTemporaryDirectory;

            let dir = NSTemporaryDirectory();
            let output_path = std::path::PathBuf::from(dir.to_string()).join(&suggested_name);
            let output_path_str = output_path.to_string_lossy().to_string();
            let config = File::create(&output_path).map(|file| {
                let delete_path = output_path.clone();
                ExportConfig {
                    file,
                    deleter: Box::new(move || {
                        *EXPORT_PICKER_PATH.lock().unwrap() = None;
                        std::fs::remove_file(delete_path)
                    }),
                }
            });
            if config.is_ok() {
                EXPORT_PICKER_PATH.lock().unwrap().replace(output_path_str);
            }
            EXPORT_CONFIG.lock().unwrap().replace(config);
            true
        } else if #[cfg(target_env = "ohos")] {
            let payload = serde_json::json!({
                "action": "request_export",
                "filename": suggested_name,
            })
            .to_string();
            miniquad::native::call_request_callback(payload);
            true
        } else {
            if let Some(output_path) = rfd::FileDialog::new().set_title(tl!("multi-export-title")).set_file_name(&suggested_name).save_file() {
                let config = File::create(&output_path).map(|file| ExportConfig {
                    file,
                    deleter: Box::new(move || std::fs::remove_file(output_path)),
                });
                EXPORT_CONFIG.lock().unwrap().replace(config);
                true
            } else {
                false
            }
        }
    }
}

pub fn take_export() -> Option<io::Result<ExportConfig>> {
    EXPORT_CONFIG.lock().unwrap().take()
}

/// Whether an export config is waiting in the slot, without claiming it.
pub fn export_pending() -> bool {
    EXPORT_CONFIG.lock().unwrap().is_some()
}

pub fn resolve_export() {
    #[cfg(target_os = "ios")]
    {
        if let Some(path) = EXPORT_PICKER_PATH.lock().unwrap().clone() {
            present_export_picker(path);
        } else {
            show_message(tl!("exported")).ok();
        }
    }
    #[cfg(not(target_os = "ios"))]
    show_message(tl!("exported")).ok();
}

#[cfg(target_os = "android")]
fn delete_uri(uri: Global<JObject<'static>>) {
    JavaVM::singleton()
        .unwrap()
        .attach_current_thread(|env| -> jni::errors::Result<()> {
            let ctx = ndk_context::android_context().context();
            let ctx = unsafe { JObject::from_raw(env, ctx as _) };
            env.call_method(ctx, jni_str!("deleteUri"), jni_sig!("(Landroid/net/Uri;)V"), &[uri.as_ref().into()])?;
            Ok(())
        })
        .unwrap();
}

#[cfg(target_os = "android")]
#[export_name = "Java_quad_1native_QuadNative_processExportFd"]
extern "system" fn process_export_fd(mut env: EnvUnowned, _: jni::objects::JClass, uri: jni::objects::JObject, fd: jni::sys::jint) {
    use std::os::fd::FromRawFd;
    env.with_env(|env| -> jni::errors::Result<()> {
        let uri = env.new_global_ref(uri)?;
        let file = unsafe { File::from_raw_fd(fd as _) };
        EXPORT_CONFIG.lock().unwrap().replace(Ok(ExportConfig {
            file,
            deleter: Box::new(|| {
                delete_uri(uri);
                Ok(())
            }),
        }));
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[cfg(target_env = "ohos")]
mod ohos_export {
    use super::*;
    use napi_derive_ohos::napi;
    #[napi]
    #[allow(dead_code)]
    pub fn process_export_fd_ohos(fd: u32) {
        use std::os::fd::FromRawFd;
        let file = unsafe { File::from_raw_fd(fd as _) };
        EXPORT_CONFIG.lock().unwrap().replace(Ok(ExportConfig {
            file,
            deleter: Box::new(|| Ok(())),
        }));
    }
}

impl Page for LibraryPage {
    fn label(&self) -> Cow<'static, str> {
        tl!("label")
    }

    fn enter(&mut self, s: &mut SharedState) -> Result<()> {
        prpr::mirror::send_status(prpr::tr("正在选取谱面", "Selecting chart"));
        if FAV_UPDATED.swap(false, Ordering::SeqCst) {
            self.sync_local(s);
        }
        Ok(())
    }

    fn on_result(&mut self, res: Box<dyn Any>, s: &mut SharedState) -> Result<()> {
        if let Ok(delete) = res.downcast::<bool>() {
            self.view.on_result(s.t, *delete);
        }
        Ok(())
    }

    fn touch(&mut self, touch: &Touch, s: &mut SharedState) -> Result<bool> {
        let t = s.t;
        if self.export_task.is_some() {
            return Ok(true);
        }
        let choose_cover = CHOOSE_COVER.load(Ordering::Relaxed);
        if !choose_cover {
            if self.order_menu.showing() {
                self.order_menu.touch(touch, t);
                return Ok(true);
            }
            if self.order_meta_menu.showing() {
                self.order_meta_menu.touch(touch, t);
                return Ok(true);
            }
            if self.manage_fav_menu.showing() {
                self.manage_fav_menu.touch(touch, t);
                return Ok(true);
            }
            if self.multi_operation_menu.showing() {
                self.multi_operation_menu.touch(touch, t);
                return Ok(true);
            }
            if self.multi_select_menu.showing() {
                self.multi_select_menu.touch(touch, t);
                return Ok(true);
            }
        }
        if self.view.transiting() {
            return Ok(true);
        }
        if self.view.touch(touch, t, s.rt)? {
            return Ok(true);
        }
        if choose_cover {
            return Ok(true);
        }

        if self.view.multi_select.is_none() {
            if self.import_btn.touch(touch, t) {
                request_file("_import");
                return Ok(true);
            }
            if self.fav_btn.touch(touch, t) {
                self.next_page = Some(NextPage::Overlay(Box::new(FavoritesPage::new(
                    self.icons.clone(),
                    self.current_fav_index,
                    None,
                ))));
                return Ok(true);
            }
        }
        if !self.search_str.is_empty() && self.search_clr_btn.touch(touch) {
            button_hit();
            self.search_str.clear();
            self.sync_local(s);
            return Ok(true);
        }
        if !self.search_clr_btn.contains(touch.position) && self.search_btn.touch(touch, t) {
            request_input("search", InputBox::new().default_text(&self.search_str));
            return Ok(true);
        }

        if self.view.multi_select.is_some() {
            if self.multi_operation_btn.touch(touch, t) {
                let mut options = vec!["multi-export", "multi-create-fav", "multi-manage-fav"];
                if self.view.allow_edit {
                    options.push("multi-delete");
                }
                self.multi_operation_menu
                    .set_options(options.iter().map(|it| tl!(*it).into_owned()).collect());
                self.multi_operation_options = options;
                self.need_show_multi_operation_menu = true;
                return Ok(true);
            }
            if self.multi_select_btn.touch(touch, t) {
                self.need_show_multi_select_menu = true;
                return Ok(true);
            }
            if self.multi_select_cancel_btn.touch(touch, t) {
                self.view.multi_select = None;
                return Ok(true);
            }
        }
        if self.order_btn.touch(touch, t) {
            self.need_show_order_meta_menu = true;
            return Ok(true);
        }
        Ok(false)
    }

    fn update(&mut self, s: &mut SharedState) -> Result<()> {
        let t = s.t;

        if let Some(chosen_cover) = CHOSEN_COVER.with(|it| it.borrow_mut().take()) {
            CHOOSE_COVER.store(false, Ordering::Relaxed);
            self.next_page = Some(NextPage::Overlay(Box::new(FavoritesPage::new(
                self.icons.clone(),
                self.current_fav_index,
                Some(chosen_cover),
            ))));
        }

        self.check_fav_page(s);

        self.order_menu.update(t);
        self.order_meta_menu.update(t);
        self.multi_operation_menu.update(t);
        self.multi_select_menu.update(t);
        for chart in &mut s.charts_local {
            chart.illu.settle(t);
        }
        self.view.update(t)?;
        if self.view.need_update() {
            s.reload_local_charts();
            self.sync_local(s);
        }
        if let Some((id, text)) = take_input() {
            if id == "search" {
                self.search_str = text;
                self.sync_local(s);
            } else if id == "new_fav" {
                if text.is_empty() {
                    use crate::page::favorites::{tl as ftl, L10N_LOCAL};
                    show_message(ftl!("name-empty")).error();
                } else if let Some(selected) = self.view.multi_select.take() {
                    let data = get_data_mut();
                    let mut col = LocalCollection::new(text);
                    col.charts = selected;
                    data.push_collection(col)?;
                    let _ = save_data();
                    show_message(tl!("fav-created")).ok();
                    self.current_fav_index = Some(data.collection_uuids().len() - 1);
                    self.sync_local(s);
                }
            } else {
                return_input(id, text);
            }
        }
        if self.delete_multi.swap(false, Ordering::Relaxed) {
            let selected = self.view.multi_select.take().unwrap();
            let selected = selected.into_iter().collect::<HashSet<_>>();
            let data = get_data_mut();
            let mut local_paths = HashSet::new();
            for chart in &selected {
                if let Some(path) = chart.find_local_path()? {
                    match std::fs::remove_dir_all(format!("{}/{path}", dir::charts()?)) {
                        Ok(_) => {}
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        Err(err) => return Err(err.into()),
                    }
                    local_paths.insert(path);
                }
            }
            data.charts.retain(|it| !local_paths.contains(it.local_path.as_str()));
            let _ = save_data();
            show_message(tl!("multi-deleted")).ok();
            s.reload_local_charts();
            self.sync_local(s);
        }
        if self.order_meta_menu.changed() {
            match self.order_meta_menu.selected() {
                0 => {
                    self.need_show_order_menu = true;
                }
                1 => {
                    self.order_rev = !self.order_rev;
                    self.update_order_meta_menu_options();
                    self.order_meta_menu.set_selected(usize::MAX);
                    self.sync_local(s);
                }
                _ => {}
            }
        }
        if self.order_menu.changed() {
            self.current_order = self.order_menu_options[self.order_menu.selected()];
            self.order_rev = matches!(self.current_order, ChartOrder::Default);
            self.order_meta_menu.set_selected(usize::MAX);
            self.update_order_meta_menu_options();
            self.sync_local(s);
        }
        if self.multi_operation_menu.changed() {
            let selected = self.view.multi_select.as_mut().unwrap();
            match self.multi_operation_options[self.multi_operation_menu.selected()] {
                "multi-export" => {
                    self.multi_operation_menu.dismiss(t);
                    let mut paths = Vec::with_capacity(selected.len());
                    let mut non_existent = Vec::new();
                    for chart in selected {
                        match chart.find_local_path()? {
                            Some(path) => paths.push(path.into_owned()),
                            None => {
                                let mut charts = self.view.charts.as_ref().unwrap().iter().filter_map(|it| it.chart.as_ref());
                                if let Some(found) = charts.find(|it| &it.to_bare_ref() == chart) {
                                    non_existent.push(found.info.name.clone());
                                }
                            }
                        }
                    }
                    if !non_existent.is_empty() {
                        Dialog::simple(tl!("multi-export-no-file", "charts" => non_existent.join(", "))).show();
                    } else {
                        self.export_paths = Some(paths);
                        request_export(format!("philive-export-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S")));
                    }
                }
                "multi-create-fav" => {
                    self.multi_operation_menu.dismiss(t);
                    request_input("new_fav", InputBox::new());
                }
                "multi-manage-fav" => {
                    if let Some(options) = self.get_move_fav_menu_options() {
                        self.need_show_manage_fav_menu = true;
                        self.manage_fav_menu.set_options(options);
                        self.multi_operation_menu.set_selected(usize::MAX);
                    }
                }
                "multi-delete" => {
                    self.multi_operation_menu.dismiss(t);
                    confirm_dialog(ttl!("del-confirm"), tl!("multi-delete-confirm", "count" => selected.len()), self.delete_multi.clone());
                }
                _ => {}
            }
        }
        if self.multi_select_menu.changed() {
            let sel = self.view.multi_select.as_mut().unwrap();
            let charts = self.view.charts.as_ref().unwrap();
            match self.multi_select_menu.selected() {
                0 => {
                    sel.clear();
                    sel.extend(charts.iter().filter_map(|it| it.chart.as_ref()).map(ChartItem::to_bare_ref));
                }
                1 => {
                    let old_sel = mem::take(sel).into_iter().collect::<HashSet<_>>();
                    for chart in charts {
                        if let Some(chart) = &chart.chart {
                            let r = chart.to_bare_ref();
                            if !old_sel.contains(&r) {
                                sel.push(r);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if self.manage_fav_menu.changed() {
            let (uuid, all_in_fav) = self.manage_fav_menu_options[self.manage_fav_menu.selected()];
            self.manage_fav_menu.set_selected(usize::MAX);
            let add = !all_in_fav;
            let charts: Vec<ChartRef> = self.view.multi_select.as_ref().unwrap().clone();
            let data = get_data();
            let col = data.collection_info(&uuid).as_ref().clone();
            if col.update(uuid, &charts, add) {
                if add {
                    show_message(tl!("multi-added-to-fav")).duration(1.).ok();
                } else {
                    show_message(tl!("multi-removed-from-fav")).duration(1.).ok();
                }
                let _ = save_data();
            }
            if self.current_fav_index.is_some_and(|it| data.collection_uuids()[it] == uuid) {
                self.manage_fav_menu.dismiss(s.t);
                self.multi_operation_menu.dismiss(s.t);
                self.view.multi_select = None;
                self.sync_local(s);
            } else if let Some(options) = self.get_move_fav_menu_options() {
                self.manage_fav_menu.set_options(options);
            }
        }
        if let Some((from, to)) = self.view.take_movement() {
            if self.current_order != ChartOrder::Default && self.current_fav_index.is_none() {
                show_message(tl!("order-update-failed-sort")).error();
                return Ok(());
            }
            let data = get_data_mut();
            if let Some(index) = self.current_fav_index {
                let uuid = data.collection_uuids()[index];
                let mut col = data.collection_info(&uuid).as_ref().clone();
                let chart = col.charts.remove(from);
                col.charts.insert(to, chart);
                data.set_collection_info(&uuid, col)?;
                let _ = save_data();
            } else {
                if self.order_rev {
                    let chart = data.charts.remove(data.charts.len() - from - 1);
                    data.charts.insert(data.charts.len() - to, chart);
                } else {
                    let chart = data.charts.remove(from);
                    data.charts.insert(to, chart);
                }
                let _ = save_data();
                s.reload_local_charts();
            }
            show_message(tl!("order-updated")).ok();
        }
        self.view.allow_edit(self.search_str.is_empty());

        let export_config = if self.export_paths.is_some() { take_export() } else { None };
        if let Some(config) = export_config {
            fn export_inner(paths: Vec<String>, output: File, progress: Arc<AtomicU32>) -> Result<()> {
                let charts = dir::charts()?;
                let mut zip = zip::ZipWriter::new(BufWriter::new(output));
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored)
                    .unix_permissions(0o755)
                    .last_modified_time(chrono::Utc::now().naive_utc().try_into().unwrap_or_default());
                for (i, name) in paths.iter().enumerate() {
                    zip.start_file(format!("{name}.zip"), options)?;
                    let mut chart_bytes = Vec::new();
                    compress_folder(Path::new(&format!("{charts}/{name}")), &mut Cursor::new(&mut chart_bytes))?;
                    zip.write_all(&chart_bytes)?;
                    progress.store(i as u32 + 1, Ordering::Relaxed);
                }

                zip.start_file("export.json", options.compression_method(zip::CompressionMethod::Deflated))?;
                let info = ExportInfo {
                    exported_at: Utc::now(),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                };
                serde_json::to_writer(&mut zip, &info)?;

                zip.finish()?;
                Ok(())
            }

            match config {
                Err(err) => show_error(err.into()),
                Ok(config) => {
                    if let Some(paths) = self.export_paths.take() {
                        self.export_total = paths.len();
                        let (tx, rx) = mpsc::sync_channel(1);
                        let progress = self.export_progress.clone();
                        progress.store(0, Ordering::SeqCst);
                        std::thread::spawn(move || {
                            let result = export_inner(paths, config.file, progress);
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
                    self.view.multi_select = None;
                    self.export_task = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    show_error(Error::msg("Export thread panicked"));
                    self.export_task = None;
                }
            }
        }

        Ok(())
    }

    fn render(&mut self, ui: &mut Ui, s: &mut SharedState) -> Result<()> {
        self.check_fav_page(s);

        let t = s.t;
        let mut r = ui.content_rect();
        let full_left = -0.94;
        r.w = r.right() - full_left;
        r.x = full_left;
        s.render_fader(ui, |ui| -> Result<()> {
            ui.fill_path(&r.rounded(0.005), semi_black(0.4));
            ui.scissor(r, |ui| {
                self.view.render(ui, r.feather(-0.01), t);
            });
            Ok(())
        })?;
        s.render_fader(ui, |ui| {
            let multi_select = self.view.multi_select.is_some();
            let mut r = Rect::new(r.right(), -ui.top + 0.04, 0., r.y + ui.top - 0.06);
            r.w = r.h;
            r.x -= r.w;

            if let Some(selected) = &mut self.view.multi_select {
                self.multi_operation_btn.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, WHITE);
                    let cr = r.feather(-0.01);
                    ui.fill_rect(cr, (*self.icons.r#mod, cr, ScaleType::Fit, BLACK));
                });
                if self.need_show_multi_operation_menu {
                    self.need_show_multi_operation_menu = false;
                    self.multi_operation_menu
                        .set_auto_adjust(Some(ui.screen_rect().nonuniform_feather(-0.03, -0.05)));
                    self.multi_operation_menu.set_bottom(true);
                    self.multi_operation_menu.set_selected(usize::MAX);
                    self.multi_operation_menu.set_auto_dismiss(false);
                    self.multi_operation_menu.show(ui, t, Rect::new(r.x, r.bottom() + 0.02, 0.35, 0.4));
                }

                let text = tl!("multi-select-status", "count" => selected.len());
                let tw = ui.text(&text).size(0.5).measure().w;
                let w = tw + 0.1;
                let sr = Rect::new(r.x - w - 0.02, r.y, w, r.h);
                self.multi_select_btn.render_shadow(ui, sr, t, |ui, path| {
                    ui.fill_path(&path, WHITE);
                    let ir = Rect::new(sr.x + 0.04, sr.center().y, 0., 0.).feather(0.025);
                    ui.fill_rect(ir, (*self.icons.select, ir, ScaleType::Fit, BLACK));
                    ui.text(text)
                        .pos((ir.right() + sr.right() - 0.01) / 2., sr.center().y)
                        .size(0.5)
                        .anchor(0.5, 0.5)
                        .no_baseline()
                        .color(BLACK)
                        .draw();
                });
                if self.need_show_multi_select_menu {
                    self.need_show_multi_select_menu = false;
                    self.multi_select_menu
                        .set_auto_adjust(Some(ui.screen_rect().nonuniform_feather(-0.03, -0.05)));
                    self.multi_select_menu.set_bottom(true);
                    self.multi_select_menu.set_selected(usize::MAX);
                    self.multi_select_menu.show(ui, t, Rect::new(r.x, r.bottom() + 0.02, 0.3, 0.2));
                }
                r.x = sr.x - r.w - 0.02;

                self.multi_select_cancel_btn.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, WHITE);
                    let cr = r.feather(-0.01);
                    ui.fill_rect(cr, (*self.icons.close, cr, ScaleType::Fit, BLACK));
                });
                r.x -= r.w + 0.02;
            }

            if !multi_select {
                self.import_btn.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, semi_black(0.4));
                    let cr = r.feather(-0.01);
                    ui.fill_rect(cr, (*self.icons.plus, cr, ScaleType::Fit));
                });
                r.x -= r.w + 0.02;

                let active = self.current_fav_index.is_some();
                self.fav_btn.render_shadow(ui, r, t, |ui, path| {
                    ui.fill_path(&path, if active { WHITE } else { semi_black(0.4) });
                    let cr = r.feather(-0.01);
                    if active {
                        ui.fill_rect(cr, (*self.icons.star, cr, ScaleType::Fit, Color::from_rgba(255, 193, 7, 255)));
                    } else {
                        ui.fill_rect(cr, (*self.icons.star_outline, cr, ScaleType::Fit));
                    }
                });
                r.x -= r.w + 0.02;
            }

            self.order_btn.render_shadow(ui, r, t, |ui, path| {
                ui.fill_path(&path, semi_black(0.4));
                let cr = r.feather(-0.01);
                ui.fill_rect(cr, (*self.icons.order, cr, ScaleType::Fit));
            });
            if self.need_show_order_meta_menu {
                self.need_show_order_meta_menu = false;
                self.order_meta_menu
                    .set_auto_adjust(Some(ui.screen_rect().nonuniform_feather(-0.03, -0.05)));
                self.order_menu_options = vec![ChartOrder::Default, ChartOrder::Name, ChartOrder::Difficulty];
                self.order_meta_menu.set_bottom(true);
                self.order_meta_menu.set_auto_dismiss(false);
                self.update_order_meta_menu_options();
                self.order_meta_menu.set_selected(usize::MAX);
                self.order_meta_menu.show(ui, t, Rect::new(r.x, r.bottom() + 0.02, 0.35, 0.2));
            }

            let empty = self.search_str.is_empty();
            r.w = 0.53;
            r.x -= r.w + 0.02;
            if empty {
                r.x += r.h;
                r.w -= r.h;
            }
            let rt = r.right();
            self.search_btn.render_shadow(ui, r, t, |ui, path| {
                ui.fill_path(&path, semi_black(0.4));
            });
            let mut r = r.feather(-0.01);
            r.w = r.h;
            if !empty {
                ui.fill_rect(r, (*self.icons.close, r, ScaleType::Fit));
                self.search_clr_btn.set(ui, r);
                r.x += r.w;
            }
            ui.fill_rect(r, (*self.icons.search, r, ScaleType::Fit));
            ui.text(&self.search_str)
                .pos(r.right() + 0.01, r.center().y)
                .anchor(0., 0.5)
                .no_baseline()
                .size(0.6)
                .max_width(rt - r.right() - 0.02)
                .draw();
        });
        self.order_menu.render(ui, t, 1.);
        self.order_meta_menu.render(ui, t, 1.);
        if self.need_show_order_menu {
            self.need_show_order_menu = false;
            self.order_menu.set_bottom(true);
            self.order_menu.set_selected(
                self.order_menu_options
                    .iter()
                    .position(|&it| it == self.current_order)
                    .unwrap_or(usize::MAX),
            );
            self.order_menu
                .set_options(self.order_menu_options.iter().map(|it| it.label().into_owned()).collect());

            let mut r = self.order_meta_menu.rect();
            r.w = 0.3;
            r.x -= r.w + 0.02;
            r.h = 0.4;
            self.order_menu.show(ui, t, r);
        }
        self.multi_select_menu.render(ui, t, 1.);
        self.multi_operation_menu.render(ui, t, 1.);
        if self.need_show_manage_fav_menu {
            self.need_show_manage_fav_menu = false;
            self.manage_fav_menu.set_selected(usize::MAX);
            let mut r = self.multi_operation_menu.rect();
            r.w = 0.3;
            r.x -= r.w + 0.02;
            r.h = 0.4;
            self.manage_fav_menu.show(ui, t, r);
        }
        self.manage_fav_menu.render(ui, t, 1.);
        Ok(())
    }

    fn render_top(&mut self, ui: &mut Ui, s: &mut SharedState) -> Result<()> {
        let t = s.t;
        self.view.render_top(ui, t);
        if self.export_task.is_some() {
            let current = self.export_progress.load(Ordering::Relaxed);
            let total = self.export_total;
            ui.full_loading(tl!("multi-exporting", "current" => current, "total" => total), t);
        }
        Ok(())
    }

    fn next_page(&mut self) -> NextPage {
        self.next_page.take().unwrap_or_default()
    }

    fn next_scene(&mut self, _s: &mut SharedState) -> NextScene {
        self.view.next_scene().unwrap_or_default()
    }
}
