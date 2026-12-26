/// Most backends happened to have exactly the same fields in their *Display struct
/// Maybe something like this may in some public API some day?
/// (important data from this struct is available through function like Context::screen_size)
#[allow(dead_code)]
pub(crate) struct NativeDisplayData {
    pub screen_width: i32,
    pub screen_height: i32,
    pub dpi_scale: f32,
    pub high_dpi: bool,
    pub quit_requested: bool,
    pub quit_ordered: bool,
}

impl Default for NativeDisplayData {
    fn default() -> NativeDisplayData {
        NativeDisplayData {
            screen_width: 1,
            screen_height: 1,
            dpi_scale: 1.,
            high_dpi: false,
            quit_requested: false,
            quit_ordered: false,
        }
    }
}

pub trait NativeDisplay: std::any::Any {
    fn screen_size(&self) -> (f32, f32);
    fn dpi_scale(&self) -> f32;
    fn high_dpi(&self) -> bool;
    fn order_quit(&mut self);
    fn request_quit(&mut self);
    fn cancel_quit(&mut self);

    fn set_cursor_grab(&mut self, _grab: bool);
    fn show_mouse(&mut self, _shown: bool);
    fn set_mouse_cursor(&mut self, _cursor_icon: crate::CursorIcon);
    fn set_window_size(&mut self, _new_width: u32, _new_height: u32);
    fn set_fullscreen(&mut self, _fullscreen: bool);
    fn clipboard_get(&mut self) -> Option<String>;
    fn clipboard_set(&mut self, _data: &str);
    fn dropped_file_count(&mut self) -> usize {
        0
    }
    fn dropped_file_bytes(&mut self, _index: usize) -> Option<Vec<u8>> {
        None
    }
    fn dropped_file_path(&mut self, _index: usize) -> Option<std::path::PathBuf> {
        None
    }
    fn show_keyboard(&mut self, _show: bool) {}

    fn set_pause_resume_listener(&mut self, _listener: fn(bool)) {}

    fn as_any(&mut self) -> &mut dyn std::any::Any;
}

pub mod module;

#[cfg(target_env = "ohos")]
pub mod ohos;

#[cfg(target_env = "ohos")]
pub use ohos::*;

#[cfg(all(target_os = "linux", not(target_env = "ohos")))]
pub mod linux_x11;

#[cfg(all(target_os = "linux", not(target_env = "ohos")))]
pub mod linux_wayland;

#[cfg(target_os = "android")]
pub mod android;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod apple;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "ios")]
pub mod ios;

#[cfg(any(target_os = "android", target_os = "linux"))]
pub mod egl;

// there is no glGetProcAddr on webgl, so its impossible to make "gl" module work
// on macos.. well, there is, but way easier to just statically link to gl
#[cfg(not(any(target_arch = "wasm32", target_os = "macos", target_os = "ios")))]
pub mod gl;

#[cfg(target_arch = "wasm32")]
pub use wasm::webgl as gl;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::gl;

pub mod query_stab;

/// Cross-platform frameless / custom-titlebar window chrome controls.
/// Supported natively on Windows (DWM), Linux (X11 Motif/EWMH & Wayland), and macOS (FullSizeContentView + traffic lights).
pub mod custom_chrome {
    #[cfg(not(target_os = "windows"))]
    use std::sync::atomic::AtomicU8;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static ENABLED: AtomicBool = AtomicBool::new(false);
    static TITLEBAR_H_PX: AtomicI32 = AtomicI32::new(42);
    static RIGHT_BTNS_W_PX: AtomicI32 = AtomicI32::new(138);
    static MIN_W: AtomicI32 = AtomicI32::new(960);
    static MIN_H: AtomicI32 = AtomicI32::new(600);
    static MAXIMIZED: AtomicBool = AtomicBool::new(false);

    // Pending actions polled by non-Win32 event loops (X11 / Wayland):
    // 0 = none, 1 = minimize, 2 = toggle maximize, 3 = close
    #[cfg(not(target_os = "windows"))]
    static PENDING_ACTION: AtomicU8 = AtomicU8::new(0);

    pub fn enable(enabled: bool) {
        ENABLED.store(enabled, Ordering::SeqCst);
        #[cfg(target_os = "windows")]
        crate::native::windows::enable_custom_titlebar(enabled);
    }

    pub fn is_enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    pub fn set_metrics(height_px: i32, right_buttons_width_px: i32) {
        TITLEBAR_H_PX.store(height_px.max(0), Ordering::Relaxed);
        RIGHT_BTNS_W_PX.store(right_buttons_width_px.max(0), Ordering::Relaxed);
        #[cfg(target_os = "windows")]
        crate::native::windows::set_custom_titlebar_metrics(height_px, right_buttons_width_px);
    }

    pub fn metrics() -> (i32, i32) {
        (
            TITLEBAR_H_PX.load(Ordering::Relaxed),
            RIGHT_BTNS_W_PX.load(Ordering::Relaxed),
        )
    }

    pub fn set_min_size(min_w: i32, min_h: i32) {
        MIN_W.store(min_w.max(200), Ordering::Relaxed);
        MIN_H.store(min_h.max(160), Ordering::Relaxed);
        #[cfg(target_os = "windows")]
        crate::native::windows::set_custom_min_size(min_w, min_h);
    }

    pub fn min_size() -> (i32, i32) {
        (MIN_W.load(Ordering::Relaxed), MIN_H.load(Ordering::Relaxed))
    }

    pub fn set_maximized_state(val: bool) {
        MAXIMIZED.store(val, Ordering::Relaxed);
    }

    pub fn is_maximized() -> bool {
        #[cfg(target_os = "windows")]
        {
            crate::native::windows::window_is_maximized()
        }
        #[cfg(not(target_os = "windows"))]
        {
            MAXIMIZED.load(Ordering::Relaxed)
        }
    }

    pub fn minimize() {
        #[cfg(target_os = "windows")]
        crate::native::windows::window_minimize();
        #[cfg(not(target_os = "windows"))]
        PENDING_ACTION.store(1, Ordering::SeqCst);
    }

    pub fn toggle_maximize() {
        #[cfg(target_os = "windows")]
        crate::native::windows::window_toggle_maximize();
        #[cfg(not(target_os = "windows"))]
        PENDING_ACTION.store(2, Ordering::SeqCst);
    }

    pub fn close() {
        #[cfg(target_os = "windows")]
        crate::native::windows::window_close();
        #[cfg(not(target_os = "windows"))]
        PENDING_ACTION.store(3, Ordering::SeqCst);
    }

    #[cfg(not(target_os = "windows"))]
    pub(crate) fn take_pending_action() -> u8 {
        PENDING_ACTION.swap(0, Ordering::SeqCst)
    }
}
