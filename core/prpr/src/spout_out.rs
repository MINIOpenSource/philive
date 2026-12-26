//! Cross-platform GPU broadcast compositor & transmitter for PhiLive (`PLR` & `PLD`):
//! - Composites offscreen PLG (2304x1760), PLT (3072x400), and PLM (768x1760)
//!   on the GPU into a unified broadcast canvas (`"PhiLive"`).
//! - Supports dual profiles:
//!   * `Broadcast2xSsaa` (`PLR`): 3072x2160 @ 2x SSAA + external output (Windows Spout2 / macOS Syphon / Window)
//!   * `HalfPixel1xSsaa` (`PLD`): 2176x1528 (~50% pixel count) @ 1x SSAA for embedded director preview

use macroquad::prelude::*;
use once_cell::sync::OnceCell;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering},
    Mutex,
};
use std::time::{Duration, Instant};

pub const SPOUT_TARGET_FPS: u32 = 60;
const SPOUT_FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667); // 60.000 Hz exact

pub const COMP_W: u32 = 3072;
pub const COMP_H: u32 = 2160;
pub const PLG_W: u32 = 2304;
pub const PLG_H: u32 = 1760;
pub const PLT_W: u32 = 3072;
pub const PLT_H: u32 = 400;
pub const PLM_W: u32 = 768;
pub const PLM_H: u32 = 1760;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderProfile {
    /// `PLR`: Full 3072x2160 canvas, 2x SSAA across PLG/PLT/PLM, external Spout2/Syphon/Window output
    Broadcast2xSsaa,
    /// `PLD`: Half total pixel count (2176x1528 = 50.1% of 3072x2160), 1x SSAA, embedded preview only
    HalfPixel1xSsaa,
}

impl RenderProfile {
    pub const fn comp_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (3072, 2160),
            Self::HalfPixel1xSsaa => (2176, 1528),
        }
    }

    pub const fn plt_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (3072, 400),
            Self::HalfPixel1xSsaa => (2176, 284),
        }
    }

    pub const fn plm_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (768, 1760),
            Self::HalfPixel1xSsaa => (544, 1244),
        }
    }

    pub const fn plg_logical_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (2304, 1760),
            Self::HalfPixel1xSsaa => (1632, 1244),
        }
    }

    pub const fn plg_render_size(self) -> (u32, u32) {
        match self {
            Self::Broadcast2xSsaa => (2304 * 2, 1760 * 2),
            Self::HalfPixel1xSsaa => (1632, 1244),
        }
    }

    pub const fn ssaa_2x(self) -> bool {
        matches!(self, Self::Broadcast2xSsaa)
    }

    pub const fn publish_external(self) -> bool {
        matches!(self, Self::Broadcast2xSsaa)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpoutTopology {
    /// Pre-composited single 3072x2160 Spout2 stream `"PhiLive"` (Recommended default)
    Composite = 0,
    /// 3 separate Spout2 streams: `"PhiLive-PLG"`, `"PhiLive-PLT"`, `"PhiLive-PLM"`
    SplitThree = 1,
}

static TOPOLOGY: AtomicU8 = AtomicU8::new(0);
static INTEROP_ACTIVE: AtomicBool = AtomicBool::new(false);
static SPOUT_READY: AtomicBool = AtomicBool::new(false);
static SPOUT_CLOCK_STARTED: AtomicBool = AtomicBool::new(false);
static SPOUT_CLOCK_TICK: AtomicU64 = AtomicU64::new(1);
static SPOUT_MEASURED_FPS: AtomicU32 = AtomicU32::new(60);
static STATUS_TEXT: OnceCell<Mutex<String>> = OnceCell::new();

pub fn get_spout_fps() -> u32 {
    SPOUT_MEASURED_FPS.load(Ordering::Relaxed)
}

/// Returns `true` whenever the independent 60.000 Hz Spout2 clock has advanced since `last_seen`.
pub fn take_spout_60fps_tick(last_seen: &mut u64) -> bool {
    let cur = SPOUT_CLOCK_TICK.load(Ordering::Acquire);
    if cur != *last_seen {
        *last_seen = cur;
        true
    } else {
        false
    }
}

/// Starts the independent drift-free 60.000 Hz pacing timer thread for Spout2 output.
pub fn ensure_spout_clock_started() {
    if SPOUT_CLOCK_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-spout-60fps-clock".to_string())
        .spawn(|| {
            #[cfg(windows)]
            {
                #[link(name = "winmm")]
                extern "system" {
                    fn timeBeginPeriod(u_period: u32) -> u32;
                }
                unsafe {
                    timeBeginPeriod(1);
                }
            }
            let mut next_deadline = Instant::now() + SPOUT_FRAME_INTERVAL;
            loop {
                let now = Instant::now();
                if now < next_deadline {
                    let rem = next_deadline - now;
                    if rem > Duration::from_millis(2) {
                        std::thread::sleep(rem - Duration::from_millis(2));
                    } else if rem > Duration::from_micros(250) {
                        std::thread::yield_now();
                    } else {
                        std::hint::spin_loop();
                    }
                    continue;
                }
                SPOUT_CLOCK_TICK.fetch_add(1, Ordering::Release);
                next_deadline += SPOUT_FRAME_INTERVAL;
                // Catch up cleanly if the OS paused the process (e.g. sleep/hibernate)
                let after = Instant::now();
                if after > next_deadline + Duration::from_millis(100) {
                    next_deadline = after + SPOUT_FRAME_INTERVAL;
                }
            }
        });
}

pub fn get_topology() -> SpoutTopology {
    let _ = TOPOLOGY.load(Ordering::Relaxed);
    SpoutTopology::Composite
}

pub fn set_topology(_mode: SpoutTopology) {
    TOPOLOGY.store(SpoutTopology::Composite as u8, Ordering::SeqCst);
}

pub fn is_spout_ready() -> bool {
    SPOUT_READY.load(Ordering::Relaxed)
}

pub fn is_gpu_interop_active() -> bool {
    INTEROP_ACTIVE.load(Ordering::Relaxed)
}

pub fn get_status_label() -> String {
    STATUS_TEXT
        .get()
        .and_then(|c| c.lock().ok().map(|g| g.clone()))
        .unwrap_or_else(|| "PLR 合成器就绪".to_string())
}

fn set_status_label(s: impl Into<String>) {
    let cell = STATUS_TEXT.get_or_init(|| Mutex::new(String::new()));
    if let Ok(mut g) = cell.lock() {
        *g = s.into();
    }
}

pub fn configure_workers_for_profile(profile: RenderProfile) {
    let (plt_w, plt_h) = profile.plt_size();
    let (plm_w, plm_h) = profile.plm_size();
    let ssaa = profile.ssaa_2x();
    crate::track_window::configure_render_profile(plt_w, plt_h, ssaa);
    crate::meta_window::configure_render_profile(plm_w, plm_h, ssaa);
}

#[cfg(not(windows))]
mod portable_compositor {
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
}

#[cfg(not(windows))]
pub use portable_compositor::BroadcastCompositor;

#[cfg(windows)]
mod win_spout {
    use super::*;
    use miniquad::gl::*;
    use std::ffi::{c_void, CString};
    use std::ptr::{null, null_mut};
    use windows::{
        core::Interface,
        Win32::{
            Foundation::HMODULE,
            Graphics::{
                Direct3D::{
                    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_11_1,
                },
                Direct3D11::{
                    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
                    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_RESOURCE_MISC_SHARED,
                    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
                },
                Dxgi::{
                    Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                    CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIResource,
                },
            },
        },
    };

    const GL_BGRA_EXT: u32 = 0x80E1;
    const WGL_ACCESS_READ_WRITE_NV: u32 = 0x0001;
    const WGL_ACCESS_WRITE_DISCARD_NV: u32 = 0x0002;

    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
    const INVALID_HANDLE: *mut c_void = -1isize as *mut c_void;
    const SPOUT_NAME_LEN: usize = 256;
    const DEFAULT_MAX_SENDERS: usize = 64;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SharedTextureInfo {
        share_handle: u32,
        width: u32,
        height: u32,
        format: u32,
        usage: u32,
        description: [u8; 256],
        partner_id: u32,
    }

    const _: [(); 280] = [(); std::mem::size_of::<SharedTextureInfo>()];

    #[repr(C)]
    struct MemoryBasicInfo {
        base_address: *mut c_void,
        allocation_base: *mut c_void,
        allocation_protect: u32,
        partition_id: u16,
        region_size: usize,
        state: u32,
        protect: u32,
        type_: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingA(
            file: *mut c_void,
            sec: *mut c_void,
            protect: u32,
            max_hi: u32,
            max_lo: u32,
            name: *const u8,
        ) -> *mut c_void;
        fn OpenFileMappingA(access: u32, inherit: i32, name: *const u8) -> *mut c_void;
        fn MapViewOfFile(
            map: *mut c_void,
            access: u32,
            off_hi: u32,
            off_lo: u32,
            bytes: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(addr: *const c_void) -> i32;
        fn VirtualQuery(
            addr: *const c_void,
            buf: *mut MemoryBasicInfo,
            len: usize,
        ) -> usize;
        fn CreateMutexA(sec: *mut c_void, initial: i32, name: *const u8) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
        fn ReleaseMutex(handle: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn LoadLibraryA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    type FnWglGetProcAddress = unsafe extern "system" fn(*const u8) -> *mut c_void;
    type FnWglDXOpenDeviceNV = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type FnWglDXCloseDeviceNV = unsafe extern "system" fn(*mut c_void) -> i32;
    type FnWglDXRegisterObjectNV =
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32) -> *mut c_void;
    type FnWglDXUnregisterObjectNV =
        unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
    type FnWglDXLockObjectsNV =
        unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32;
    type FnWglDXUnlockObjectsNV =
        unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32;

    #[derive(Clone, Copy)]
    struct WglDxFuncs {
        open_device: FnWglDXOpenDeviceNV,
        close_device: FnWglDXCloseDeviceNV,
        register_obj: FnWglDXRegisterObjectNV,
        unregister_obj: FnWglDXUnregisterObjectNV,
        lock_objs: FnWglDXLockObjectsNV,
        unlock_objs: FnWglDXUnlockObjectsNV,
    }

    impl WglDxFuncs {
        unsafe fn load() -> Option<Self> {
            let ogl = LoadLibraryA(b"opengl32.dll\0".as_ptr());
            if ogl.is_null() {
                return None;
            }
            let get_proc_raw = GetProcAddress(ogl, b"wglGetProcAddress\0".as_ptr());
            if get_proc_raw.is_null() {
                return None;
            }
            let wgl_get: FnWglGetProcAddress = std::mem::transmute(get_proc_raw);
            let load_fn = |name: &[u8]| -> Option<*mut c_void> {
                let p = wgl_get(name.as_ptr());
                let addr = p as usize;
                if addr == 0 || addr == 1 || addr == 2 || addr == 3 || addr == usize::MAX {
                    None
                } else {
                    Some(p)
                }
            };
            Some(Self {
                open_device: std::mem::transmute(load_fn(b"wglDXOpenDeviceNV\0")?),
                close_device: std::mem::transmute(load_fn(b"wglDXCloseDeviceNV\0")?),
                register_obj: std::mem::transmute(load_fn(b"wglDXRegisterObjectNV\0")?),
                unregister_obj: std::mem::transmute(load_fn(b"wglDXUnregisterObjectNV\0")?),
                lock_objs: std::mem::transmute(load_fn(b"wglDXLockObjectsNV\0")?),
                unlock_objs: std::mem::transmute(load_fn(b"wglDXUnlockObjectsNV\0")?),
            })
        }
    }

    struct MutexGuard(*mut c_void);
    impl MutexGuard {
        unsafe fn lock(name_c: &[u8]) -> Self {
            let mtx = CreateMutexA(null_mut(), 0, name_c.as_ptr());
            if !mtx.is_null() {
                WaitForSingleObject(mtx, 100);
            }
            Self(mtx)
        }
    }
    impl Drop for MutexGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    ReleaseMutex(self.0);
                    CloseHandle(self.0);
                }
            }
        }
    }

    /// Persistent handle to `"SpoutSenderNames"` & `"SpoutSenderActive"` so our mappings
    /// remain alive even if PhiLive starts before OBS is opened.
    struct GlobalSpoutRegistry {
        names_map: *mut c_void,
        active_map: *mut c_void,
    }

    unsafe impl Send for GlobalSpoutRegistry {}
    unsafe impl Sync for GlobalSpoutRegistry {}

    static GLOBAL_REG: OnceCell<Mutex<GlobalSpoutRegistry>> = OnceCell::new();

    unsafe fn ensure_global_maps() -> &'static Mutex<GlobalSpoutRegistry> {
        GLOBAL_REG.get_or_init(|| {
            let names_map = {
                let existing = OpenFileMappingA(
                    FILE_MAP_ALL_ACCESS,
                    0,
                    b"SpoutSenderNames\0".as_ptr(),
                );
                if !existing.is_null() {
                    existing
                } else {
                    let h = CreateFileMappingA(
                        INVALID_HANDLE,
                        null_mut(),
                        PAGE_READWRITE,
                        0,
                        (DEFAULT_MAX_SENDERS * SPOUT_NAME_LEN) as u32,
                        b"SpoutSenderNames\0".as_ptr(),
                    );
                    if !h.is_null() {
                        let ptr = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, 0) as *mut u8;
                        if !ptr.is_null() {
                            std::ptr::write_bytes(ptr, 0, DEFAULT_MAX_SENDERS * SPOUT_NAME_LEN);
                            UnmapViewOfFile(ptr as *const c_void);
                        }
                    }
                    h
                }
            };
            let active_map = {
                let existing = OpenFileMappingA(
                    FILE_MAP_ALL_ACCESS,
                    0,
                    b"SpoutSenderActive\0".as_ptr(),
                );
                if !existing.is_null() {
                    existing
                } else {
                    let h = CreateFileMappingA(
                        INVALID_HANDLE,
                        null_mut(),
                        PAGE_READWRITE,
                        0,
                        SPOUT_NAME_LEN as u32,
                        b"SpoutSenderActive\0".as_ptr(),
                    );
                    if !h.is_null() {
                        let ptr = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, SPOUT_NAME_LEN) as *mut u8;
                        if !ptr.is_null() {
                            std::ptr::write_bytes(ptr, 0, SPOUT_NAME_LEN);
                            UnmapViewOfFile(ptr as *const c_void);
                        }
                    }
                    h
                }
            };
            Mutex::new(GlobalSpoutRegistry {
                names_map,
                active_map,
            })
        })
    }

    fn write_fixed_cstr(dst: &mut [u8], s: &str) {
        dst.fill(0);
        let bytes = s.as_bytes();
        let n = bytes.len().min(dst.len().saturating_sub(1));
        dst[..n].copy_from_slice(&bytes[..n]);
    }

    fn read_fixed_cstr(src: &[u8]) -> &[u8] {
        let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
        &src[..end]
    }

    unsafe fn register_spout_sender_name(sender_name: &str, make_active: bool) {
        let reg_lock = ensure_global_maps();
        let Ok(reg) = reg_lock.lock() else {
            return;
        };
        let _mtx = MutexGuard::lock(b"SpoutSenderNames_mutex\0");
        if !reg.names_map.is_null() {
            let base = MapViewOfFile(reg.names_map, FILE_MAP_ALL_ACCESS, 0, 0, 0) as *mut u8;
            if !base.is_null() {
                let mut mbi: MemoryBasicInfo = std::mem::zeroed();
                let q = VirtualQuery(
                    base as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MemoryBasicInfo>(),
                );
                let max_slots = if q > 0 && mbi.region_size >= SPOUT_NAME_LEN {
                    mbi.region_size / SPOUT_NAME_LEN
                } else {
                    DEFAULT_MAX_SENDERS
                };
                let slice = std::slice::from_raw_parts_mut(base, max_slots * SPOUT_NAME_LEN);
                let target = sender_name.as_bytes();
                let mut already = false;
                let mut empty_idx = None;
                for i in 0..max_slots {
                    let slot = &slice[i * SPOUT_NAME_LEN..(i + 1) * SPOUT_NAME_LEN];
                    if slot[0] == 0 {
                        if empty_idx.is_none() {
                            empty_idx = Some(i);
                        }
                        break;
                    }
                    if read_fixed_cstr(slot) == target {
                        already = true;
                        break;
                    }
                }
                if !already {
                    if let Some(idx) = empty_idx {
                        let slot = &mut slice[idx * SPOUT_NAME_LEN..(idx + 1) * SPOUT_NAME_LEN];
                        write_fixed_cstr(slot, sender_name);
                    }
                }
                UnmapViewOfFile(base as *const c_void);
            }
        }
        if make_active && !reg.active_map.is_null() {
            let ptr = MapViewOfFile(reg.active_map, FILE_MAP_ALL_ACCESS, 0, 0, SPOUT_NAME_LEN)
                as *mut u8;
            if !ptr.is_null() {
                let slot = std::slice::from_raw_parts_mut(ptr, SPOUT_NAME_LEN);
                write_fixed_cstr(slot, sender_name);
                UnmapViewOfFile(ptr as *const c_void);
            }
        }
    }

    unsafe fn unregister_spout_sender_name(sender_name: &str) {
        let Some(reg_lock) = GLOBAL_REG.get() else {
            return;
        };
        let Ok(reg) = reg_lock.lock() else {
            return;
        };
        let _mtx = MutexGuard::lock(b"SpoutSenderNames_mutex\0");
        if !reg.names_map.is_null() {
            let base = MapViewOfFile(reg.names_map, FILE_MAP_ALL_ACCESS, 0, 0, 0) as *mut u8;
            if !base.is_null() {
                let mut mbi: MemoryBasicInfo = std::mem::zeroed();
                let q = VirtualQuery(
                    base as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MemoryBasicInfo>(),
                );
                let max_slots = if q > 0 && mbi.region_size >= SPOUT_NAME_LEN {
                    mbi.region_size / SPOUT_NAME_LEN
                } else {
                    DEFAULT_MAX_SENDERS
                };
                let slice = std::slice::from_raw_parts_mut(base, max_slots * SPOUT_NAME_LEN);
                let target = sender_name.as_bytes();
                // Compact contiguous non-empty names so Spout2's scan-until-null invariant holds!
                let mut kept: Vec<[u8; SPOUT_NAME_LEN]> = Vec::new();
                for i in 0..max_slots {
                    let slot = &slice[i * SPOUT_NAME_LEN..(i + 1) * SPOUT_NAME_LEN];
                    if slot[0] == 0 {
                        break;
                    }
                    if read_fixed_cstr(slot) != target {
                        let mut arr = [0u8; SPOUT_NAME_LEN];
                        arr.copy_from_slice(slot);
                        kept.push(arr);
                    }
                }
                slice.fill(0);
                for (i, arr) in kept.iter().enumerate() {
                    slice[i * SPOUT_NAME_LEN..(i + 1) * SPOUT_NAME_LEN].copy_from_slice(arr);
                }
                UnmapViewOfFile(base as *const c_void);
            }
        }
        if !reg.active_map.is_null() {
            let ptr = MapViewOfFile(reg.active_map, FILE_MAP_ALL_ACCESS, 0, 0, SPOUT_NAME_LEN)
                as *mut u8;
            if !ptr.is_null() {
                let slot = std::slice::from_raw_parts_mut(ptr, SPOUT_NAME_LEN);
                if read_fixed_cstr(slot) == sender_name.as_bytes() {
                    slot.fill(0);
                }
                UnmapViewOfFile(ptr as *const c_void);
            }
        }
    }

    struct SpoutDeviceCtx {
        d3d_dev: ID3D11Device,
        d3d_ctx: ID3D11DeviceContext,
        wgl: Option<WglDxFuncs>,
        interop_dev: *mut c_void,
    }

    impl SpoutDeviceCtx {
        unsafe fn init() -> Option<Self> {
            let wgl = WglDxFuncs::load();
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];

            // First try enumerating DXGI hardware adapters to find the exact GPU bound to OpenGL
            if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
                for idx in 0..8 {
                    let Ok(adapter1) = factory.EnumAdapters1(idx) else {
                        break;
                    };
                    let Ok(adapter) = adapter1.cast::<IDXGIAdapter>() else {
                        continue;
                    };
                    let mut dev_opt: Option<ID3D11Device> = None;
                    let mut ctx_opt: Option<ID3D11DeviceContext> = None;
                    if D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        Some(&levels),
                        D3D11_SDK_VERSION,
                        Some(&mut dev_opt),
                        None,
                        Some(&mut ctx_opt),
                    )
                    .is_ok()
                    {
                        if let (Some(dev), Some(ctx)) = (dev_opt, ctx_opt) {
                            if let Some(funcs) = wgl {
                                let h_dev = (funcs.open_device)(dev.as_raw());
                                if !h_dev.is_null() {
                                    return Some(Self {
                                        d3d_dev: dev,
                                        d3d_ctx: ctx,
                                        wgl: Some(funcs),
                                        interop_dev: h_dev,
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // Fallback: default hardware D3D11 device (with or without WGL interop)
            let mut dev_opt: Option<ID3D11Device> = None;
            let mut ctx_opt: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev_opt),
                None,
                Some(&mut ctx_opt),
            )
            .ok()?;
            let d3d_dev = dev_opt?;
            let d3d_ctx = ctx_opt?;
            let interop_dev = wgl
                .map(|f| (f.open_device)(d3d_dev.as_raw()))
                .unwrap_or(null_mut());
            Some(Self {
                d3d_dev,
                d3d_ctx,
                wgl,
                interop_dev,
            })
        }
    }

    impl Drop for SpoutDeviceCtx {
        fn drop(&mut self) {
            unsafe {
                if !self.interop_dev.is_null() {
                    if let Some(wgl) = self.wgl {
                        (wgl.close_device)(self.interop_dev);
                    }
                }
            }
        }
    }

    struct SpoutSenderSlot {
        name: String,
        w: u32,
        h: u32,
        d3d_tex: ID3D11Texture2D,
        info_map: *mut c_void,
        interop_obj: *mut c_void,
        gl_tex: u32,
        gl_fbo: u32,
        fbo_attached: bool,
        cpu_staging: Vec<u8>,
    }

    impl SpoutSenderSlot {
        unsafe fn create(
            ctx: &SpoutDeviceCtx,
            name: &str,
            w: u32,
            h: u32,
            make_active: bool,
        ) -> Option<Self> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
            };
            let mut tex_opt: Option<ID3D11Texture2D> = None;
            ctx.d3d_dev
                .CreateTexture2D(&desc, None, Some(&mut tex_opt))
                .ok()?;
            let d3d_tex = tex_opt?;
            let dxgi_res: IDXGIResource = d3d_tex.cast().ok()?;
            let share_handle = dxgi_res.GetSharedHandle().ok()?;

            let name_c = CString::new(name).ok()?;
            let mtx_name = CString::new(format!("{name}_mutex")).ok()?;
            let _guard = MutexGuard::lock(mtx_name.as_bytes_with_nul());
            let info_map = CreateFileMappingA(
                INVALID_HANDLE,
                null_mut(),
                PAGE_READWRITE,
                0,
                std::mem::size_of::<SharedTextureInfo>() as u32,
                name_c.as_bytes_with_nul().as_ptr(),
            );
            if info_map.is_null() {
                return None;
            }
            let view = MapViewOfFile(
                info_map,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                std::mem::size_of::<SharedTextureInfo>(),
            ) as *mut SharedTextureInfo;
            if view.is_null() {
                CloseHandle(info_map);
                return None;
            }
            let mut description = [0u8; 256];
            let exe_desc = std::env::current_exe()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "PhiLive Spout2".to_string());
            write_fixed_cstr(&mut description, &exe_desc);
            *view = SharedTextureInfo {
                share_handle: share_handle.0 as usize as u32,
                width: w,
                height: h,
                format: DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32, // 87
                usage: 0,
                description,
                partner_id: 0,
            };
            UnmapViewOfFile(view as *const c_void);

            register_spout_sender_name(name, make_active);

            let mut gl_tex = 0u32;
            let mut gl_fbo = 0u32;
            let mut interop_obj = null_mut();
            if !ctx.interop_dev.is_null() {
                if let Some(wgl) = ctx.wgl {
                    glGenTextures(1, &mut gl_tex);
                    glGenFramebuffers(1, &mut gl_fbo);
                    interop_obj = (wgl.register_obj)(
                        ctx.interop_dev,
                        d3d_tex.as_raw(),
                        gl_tex,
                        GL_TEXTURE_2D,
                        WGL_ACCESS_WRITE_DISCARD_NV,
                    );
                    if interop_obj.is_null() {
                        interop_obj = (wgl.register_obj)(
                            ctx.interop_dev,
                            d3d_tex.as_raw(),
                            gl_tex,
                            GL_TEXTURE_2D,
                            WGL_ACCESS_READ_WRITE_NV,
                        );
                    }
                    if interop_obj.is_null() {
                        glDeleteFramebuffers(1, &gl_fbo);
                        glDeleteTextures(1, &gl_tex);
                        gl_fbo = 0;
                        gl_tex = 0;
                    }
                }
            }

            Some(Self {
                name: name.to_string(),
                w,
                h,
                d3d_tex,
                info_map,
                interop_obj,
                gl_tex,
                gl_fbo,
                fbo_attached: false,
                cpu_staging: Vec::new(),
            })
        }

        /// Copies `src_fbo` (`sx0, sy0 -> sx1, sy1`) into the shared Spout2 D3D11 texture.
        #[allow(clippy::too_many_arguments)]
        unsafe fn submit_from_fbo(
            &mut self,
            ctx: &SpoutDeviceCtx,
            src_fbo: u32,
            sx0: i32,
            sy0: i32,
            sx1: i32,
            sy1: i32,
            filter: u32,
        ) {
            if !self.interop_obj.is_null() && !ctx.interop_dev.is_null() {
                if let Some(wgl) = ctx.wgl {
                    let mut obj = self.interop_obj;
                    if (wgl.lock_objs)(ctx.interop_dev, 1, &mut obj) != 0 {
                        if !self.fbo_attached {
                            glBindFramebuffer(GL_DRAW_FRAMEBUFFER, self.gl_fbo);
                            glFramebufferTexture2D(
                                GL_DRAW_FRAMEBUFFER,
                                GL_COLOR_ATTACHMENT0,
                                GL_TEXTURE_2D,
                                self.gl_tex,
                                0,
                            );
                            self.fbo_attached = true;
                        }
                        glBindFramebuffer(GL_READ_FRAMEBUFFER, src_fbo);
                        glBindFramebuffer(GL_DRAW_FRAMEBUFFER, self.gl_fbo);
                        glBlitFramebuffer(
                            sx0,
                            sy0,
                            sx1,
                            sy1,
                            0,
                            0,
                            self.w as i32,
                            self.h as i32,
                            GL_COLOR_BUFFER_BIT,
                            filter,
                        );
                        glBindFramebuffer(GL_FRAMEBUFFER, 0);
                        (wgl.unlock_objs)(ctx.interop_dev, 1, &mut obj);
                        return;
                    }
                }
            }

            // Fallback path if WGL_NV_DX_interop2 is absent on unusual drivers
            let need_bytes = (self.w * self.h * 4) as usize;
            if self.cpu_staging.len() != need_bytes {
                self.cpu_staging.resize(need_bytes, 0);
            }
            glBindFramebuffer(GL_READ_FRAMEBUFFER, src_fbo);
            glReadPixels(
                0,
                0,
                self.w as i32,
                self.h as i32,
                GL_BGRA_EXT,
                GL_UNSIGNED_BYTE,
                self.cpu_staging.as_mut_ptr() as *mut c_void,
            );
            glBindFramebuffer(GL_READ_FRAMEBUFFER, 0);
            ctx.d3d_ctx.UpdateSubresource(
                &self.d3d_tex,
                0,
                None,
                self.cpu_staging.as_ptr() as *const c_void,
                self.w * 4,
                need_bytes as u32,
            );
        }

        unsafe fn destroy(&mut self, ctx: Option<&SpoutDeviceCtx>) {
            unregister_spout_sender_name(&self.name);
            if !self.interop_obj.is_null() {
                if let Some(c) = ctx {
                    if !c.interop_dev.is_null() {
                        if let Some(wgl) = c.wgl {
                            (wgl.unregister_obj)(c.interop_dev, self.interop_obj);
                        }
                    }
                }
                self.interop_obj = null_mut();
            }
            if self.gl_fbo != 0 {
                glDeleteFramebuffers(1, &self.gl_fbo);
                self.gl_fbo = 0;
            }
            if self.gl_tex != 0 {
                glDeleteTextures(1, &self.gl_tex);
                self.gl_tex = 0;
            }
            if !self.info_map.is_null() {
                CloseHandle(self.info_map);
                self.info_map = null_mut();
            }
        }
    }

    enum ActiveSpoutSenders {
        None,
        Composite(SpoutSenderSlot),
        Split {
            plg: SpoutSenderSlot,
            plt: SpoutSenderSlot,
            plm: SpoutSenderSlot,
        },
    }

    pub struct BroadcastCompositor {
        profile: RenderProfile,
        comp_tex: Texture2D,
        comp_fbo: u32,
        plg_read_fbo: u32,
        last_plg_gl_id: u32,
        plt_gl_tex: u32,
        plt_fbo: u32,
        last_plt_seq: u64,
        plm_gl_tex: u32,
        plm_fbo: u32,
        last_plm_seq: u64,
        dev_ctx: Option<SpoutDeviceCtx>,
        senders: ActiveSpoutSenders,
        cur_topology: SpoutTopology,
        fps_win_start: Instant,
        fps_win_frames: u32,
    }

    unsafe fn alloc_bgra_fbo_tex(w: u32, h: u32) -> (u32, u32) {
        let mut tex = 0u32;
        let mut fbo = 0u32;
        glGenTextures(1, &mut tex);
        glBindTexture(GL_TEXTURE_2D, tex);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
        glTexImage2D(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8 as i32,
            w as i32,
            h as i32,
            0,
            GL_BGRA_EXT,
            GL_UNSIGNED_BYTE,
            null(),
        );
        glGenFramebuffers(1, &mut fbo);
        glBindFramebuffer(GL_FRAMEBUFFER, fbo);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, tex, 0);
        glClearColor(0.03, 0.04, 0.07, 1.0);
        glClear(GL_COLOR_BUFFER_BIT);
        glBindFramebuffer(GL_FRAMEBUFFER, 0);
        glBindTexture(GL_TEXTURE_2D, 0);
        (tex, fbo)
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
            unsafe {
                let mut mq_gl = get_internal_gl();
                mq_gl.flush();

                let comp_mq_tex = miniquad::Texture::new_render_texture(
                    mq_gl.quad_context,
                    miniquad::TextureParams {
                        width: cw,
                        height: ch,
                        format: miniquad::TextureFormat::RGBA8,
                        filter: FilterMode::Linear,
                        wrap: miniquad::TextureWrap::Clamp,
                    },
                );
                let comp_tex = Texture2D::from_miniquad_texture(comp_mq_tex);
                let comp_gl_id = comp_tex.raw_miniquad_texture_handle().gl_internal_id();

                let mut comp_fbo = 0u32;
                glGenFramebuffers(1, &mut comp_fbo);
                glBindFramebuffer(GL_FRAMEBUFFER, comp_fbo);
                glFramebufferTexture2D(
                    GL_FRAMEBUFFER,
                    GL_COLOR_ATTACHMENT0,
                    GL_TEXTURE_2D,
                    comp_gl_id,
                    0,
                );
                glClearColor(0.03, 0.04, 0.07, 1.0);
                glClear(GL_COLOR_BUFFER_BIT);

                let mut plg_read_fbo = 0u32;
                glGenFramebuffers(1, &mut plg_read_fbo);

                let (plt_gl_tex, plt_fbo) = alloc_bgra_fbo_tex(tw, th);
                let (plm_gl_tex, plm_fbo) = alloc_bgra_fbo_tex(mw, mh);

                glBindFramebuffer(GL_FRAMEBUFFER, 0);
                glBindTexture(GL_TEXTURE_2D, 0);

                let dev_ctx = if profile.publish_external() {
                    SpoutDeviceCtx::init()
                } else {
                    None
                };
                let mut this = Self {
                    profile,
                    comp_tex,
                    comp_fbo,
                    plg_read_fbo,
                    last_plg_gl_id: 0,
                    plt_gl_tex,
                    plt_fbo,
                    last_plt_seq: 0,
                    plm_gl_tex,
                    plm_fbo,
                    last_plm_seq: 0,
                    dev_ctx,
                    senders: ActiveSpoutSenders::None,
                    cur_topology: get_topology(),
                    fps_win_start: Instant::now(),
                    fps_win_frames: 0,
                };
                if profile.publish_external() {
                    this.rebuild_senders(this.cur_topology);
                } else {
                    SPOUT_READY.store(true, Ordering::Relaxed);
                    INTEROP_ACTIVE.store(false, Ordering::Relaxed);
                    set_status_label(format!("PLD Preview · {cw}×{ch} · 1× SSAA"));
                }
                mq_gl.quad_gl.render_pass(None);
                mq_gl.quad_gl.viewport(None);
                this
            }
        }

        pub fn profile(&self) -> RenderProfile {
            self.profile
        }

        pub fn preview_texture(&self) -> Option<Texture2D> {
            Some(self.comp_tex)
        }

        unsafe fn teardown_senders(&mut self) {
            let ctx_ref = self.dev_ctx.as_ref();
            match &mut self.senders {
                ActiveSpoutSenders::None => {}
                ActiveSpoutSenders::Composite(s) => s.destroy(ctx_ref),
                ActiveSpoutSenders::Split { plg, plt, plm } => {
                    plg.destroy(ctx_ref);
                    plt.destroy(ctx_ref);
                    plm.destroy(ctx_ref);
                }
            }
            self.senders = ActiveSpoutSenders::None;
        }

        unsafe fn rebuild_senders(&mut self, topo: SpoutTopology) {
            self.teardown_senders();
            self.cur_topology = topo;
            if !self.profile.publish_external() {
                return;
            }
            let Some(ctx) = self.dev_ctx.as_ref() else {
                SPOUT_READY.store(false, Ordering::Relaxed);
                INTEROP_ACTIVE.store(false, Ordering::Relaxed);
                set_status_label("Spout2 未就绪 (D3D11 初始化失败)");
                return;
            };
            match topo {
                SpoutTopology::Composite => {
                    if let Some(slot) =
                        SpoutSenderSlot::create(ctx, "PhiLive", COMP_W, COMP_H, true)
                    {
                        let gpu_direct = !slot.interop_obj.is_null();
                        INTEROP_ACTIVE.store(gpu_direct, Ordering::Relaxed);
                        SPOUT_READY.store(true, Ordering::Relaxed);
                        let tag = if gpu_direct { "GPU Direct" } else { "D3D11 Shared" };
                        set_status_label(format!("{tag} · PhiLive (3072×2160)"));
                        self.senders = ActiveSpoutSenders::Composite(slot);
                    } else {
                        SPOUT_READY.store(false, Ordering::Relaxed);
                        set_status_label("Spout2 共享纹理创建失败");
                    }
                }
                SpoutTopology::SplitThree => {
                    let plg = SpoutSenderSlot::create(ctx, "PhiLive-PLG", PLG_W, PLG_H, true);
                    let plt = SpoutSenderSlot::create(ctx, "PhiLive-PLT", PLT_W, PLT_H, false);
                    let plm = SpoutSenderSlot::create(ctx, "PhiLive-PLM", PLM_W, PLM_H, false);
                    if let (Some(plg), Some(plt), Some(plm)) = (plg, plt, plm) {
                        let gpu_direct = !plg.interop_obj.is_null();
                        INTEROP_ACTIVE.store(gpu_direct, Ordering::Relaxed);
                        SPOUT_READY.store(true, Ordering::Relaxed);
                        let tag = if gpu_direct { "GPU Direct" } else { "D3D11 Shared" };
                        set_status_label(format!("{tag} · PhiLive-PLG / PLT / PLM"));
                        self.senders = ActiveSpoutSenders::Split { plg, plt, plm };
                    } else {
                        SPOUT_READY.store(false, Ordering::Relaxed);
                        set_status_label("Spout2 三路纹理创建失败");
                    }
                }
            }
        }

        pub fn composite_and_publish(&mut self, plg_ssaa_tex: Texture2D) -> Texture2D {
            let (cw, ch) = self.profile.comp_size();
            let (tw, th) = self.profile.plt_size();
            let (mw, mh) = self.profile.plm_size();
            unsafe {
                let mut mq_gl = get_internal_gl();
                mq_gl.flush();

                let mut force_split_refresh = false;
                if self.profile.publish_external() {
                    let wanted_topo = get_topology();
                    if wanted_topo != self.cur_topology {
                        self.rebuild_senders(wanted_topo);
                        force_split_refresh = true;
                    }
                }

                // 1. Upload offscreen PLT if a newer frame arrived
                let mut plt_dirty = force_split_refresh;
                if let Some((seq, buf)) = crate::track_window::latest_offscreen_bgra() {
                    if seq != self.last_plt_seq && buf.len() >= (tw * th * 4) as usize {
                        self.last_plt_seq = seq;
                        plt_dirty = true;
                        glBindTexture(GL_TEXTURE_2D, self.plt_gl_tex);
                        glTexSubImage2D(
                            GL_TEXTURE_2D,
                            0,
                            0,
                            0,
                            tw as i32,
                            th as i32,
                            GL_BGRA_EXT,
                            GL_UNSIGNED_BYTE,
                            buf.as_ptr() as *const c_void,
                        );
                    }
                }

                // 2. Upload offscreen PLM ONLY when its state digest changed
                let mut plm_dirty = force_split_refresh;
                if let Some((seq, buf)) = crate::meta_window::latest_offscreen_bgra() {
                    if seq != self.last_plm_seq && buf.len() >= (mw * mh * 4) as usize {
                        self.last_plm_seq = seq;
                        plm_dirty = true;
                        glBindTexture(GL_TEXTURE_2D, self.plm_gl_tex);
                        glTexSubImage2D(
                            GL_TEXTURE_2D,
                            0,
                            0,
                            0,
                            mw as i32,
                            mh as i32,
                            GL_BGRA_EXT,
                            GL_UNSIGNED_BYTE,
                            buf.as_ptr() as *const c_void,
                        );
                    }
                }
                glBindTexture(GL_TEXTURE_2D, 0);

                // 3. Bind PLG texture to plg_read_fbo
                let plg_gl_id = plg_ssaa_tex.raw_miniquad_texture_handle().gl_internal_id();
                let plg_src_w = plg_ssaa_tex.width().round() as i32;
                let plg_src_h = plg_ssaa_tex.height().round() as i32;
                if plg_gl_id != self.last_plg_gl_id {
                    self.last_plg_gl_id = plg_gl_id;
                    glBindFramebuffer(GL_READ_FRAMEBUFFER, self.plg_read_fbo);
                    glFramebufferTexture2D(
                        GL_READ_FRAMEBUFFER,
                        GL_COLOR_ATTACHMENT0,
                        GL_TEXTURE_2D,
                        plg_gl_id,
                        0,
                    );
                }

                mq_gl.quad_gl.scissor(None);
                glDisable(GL_SCISSOR_TEST);

                // 4. Composite unified top-down canvas
                glBindFramebuffer(GL_DRAW_FRAMEBUFFER, self.comp_fbo);

                // Top: PLT [0..tw, 0..th]
                glBindFramebuffer(GL_READ_FRAMEBUFFER, self.plt_fbo);
                glBlitFramebuffer(
                    0,
                    0,
                    tw as i32,
                    th as i32,
                    0,
                    0,
                    tw as i32,
                    th as i32,
                    GL_COLOR_BUFFER_BIT,
                    GL_NEAREST,
                );

                // Bottom-Left: PLM [0..mw, th..ch]
                glBindFramebuffer(GL_READ_FRAMEBUFFER, self.plm_fbo);
                glBlitFramebuffer(
                    0,
                    0,
                    mw as i32,
                    mh as i32,
                    0,
                    th as i32,
                    mw as i32,
                    ch as i32,
                    GL_COLOR_BUFFER_BIT,
                    GL_NEAREST,
                );

                // Bottom-Right: PLG [mw..cw, th..ch]
                glBindFramebuffer(GL_READ_FRAMEBUFFER, self.plg_read_fbo);
                glBlitFramebuffer(
                    0,
                    plg_src_h,
                    plg_src_w,
                    0,
                    mw as i32,
                    th as i32,
                    cw as i32,
                    ch as i32,
                    GL_COLOR_BUFFER_BIT,
                    GL_LINEAR,
                );

                // 5. Publish zero-copy to Spout2 (only in Broadcast2xSsaa / PLR)!
                if let Some(ctx) = self.dev_ctx.as_ref() {
                    match &mut self.senders {
                        ActiveSpoutSenders::None => {}
                        ActiveSpoutSenders::Composite(slot) => {
                            slot.submit_from_fbo(
                                ctx,
                                self.comp_fbo,
                                0,
                                0,
                                cw as i32,
                                ch as i32,
                                GL_NEAREST,
                            );
                            ctx.d3d_ctx.Flush();
                        }
                        ActiveSpoutSenders::Split { plg, plt, plm } => {
                            plg.submit_from_fbo(
                                ctx,
                                self.plg_read_fbo,
                                0,
                                plg_src_h,
                                plg_src_w,
                                0,
                                GL_LINEAR,
                            );
                            if plt_dirty {
                                plt.submit_from_fbo(
                                    ctx,
                                    self.plt_fbo,
                                    0,
                                    0,
                                    tw as i32,
                                    th as i32,
                                    GL_NEAREST,
                                );
                            }
                            if plm_dirty {
                                plm.submit_from_fbo(
                                    ctx,
                                    self.plm_fbo,
                                    0,
                                    0,
                                    mw as i32,
                                    mh as i32,
                                    GL_NEAREST,
                                );
                            }
                            ctx.d3d_ctx.Flush();
                        }
                    }
                }

                glBindFramebuffer(GL_FRAMEBUFFER, 0);
                mq_gl.quad_gl.render_pass(None);
                mq_gl.quad_gl.viewport(None);
            }
            self.fps_win_frames = self.fps_win_frames.saturating_add(1);
            let dt = self.fps_win_start.elapsed().as_secs_f64();
            if dt >= 0.5 {
                let fps = (self.fps_win_frames as f64 / dt).round().clamp(0.0, 240.0) as u32;
                SPOUT_MEASURED_FPS.store(fps, Ordering::Relaxed);
                self.fps_win_frames = 0;
                self.fps_win_start = Instant::now();
            }
            self.comp_tex
        }
    }

    impl Drop for BroadcastCompositor {
        fn drop(&mut self) {
            unsafe {
                self.teardown_senders();
                if self.comp_fbo != 0 {
                    glDeleteFramebuffers(1, &self.comp_fbo);
                }
                if self.plg_read_fbo != 0 {
                    glDeleteFramebuffers(1, &self.plg_read_fbo);
                }
                if self.plt_fbo != 0 {
                    glDeleteFramebuffers(1, &self.plt_fbo);
                }
                if self.plt_gl_tex != 0 {
                    glDeleteTextures(1, &self.plt_gl_tex);
                }
                if self.plm_fbo != 0 {
                    glDeleteFramebuffers(1, &self.plm_fbo);
                }
                if self.plm_gl_tex != 0 {
                    glDeleteTextures(1, &self.plm_gl_tex);
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win_spout::BroadcastCompositor;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_profile_canvas_partition_invariants() {
        for profile in [RenderProfile::Broadcast2xSsaa, RenderProfile::HalfPixel1xSsaa] {
            let (cw, ch) = profile.comp_size();
            let (tw, th) = profile.plt_size();
            let (mw, mh) = profile.plm_size();
            let (gw, gh) = profile.plg_logical_size();
            assert_eq!(tw, cw, "PLT must span full canvas width");
            assert_eq!(mw + gw, cw, "PLM + PLG widths must tile canvas width");
            assert_eq!(th + gh, ch, "PLT + PLG heights must tile canvas height");
            assert_eq!(mh, gh, "PLM and PLG must share bottom band height");
        }
        assert_eq!(RenderProfile::Broadcast2xSsaa.plg_render_size(), (4608, 3520));
        assert_eq!(RenderProfile::HalfPixel1xSsaa.plg_render_size(), (1632, 1244));
        assert!(RenderProfile::Broadcast2xSsaa.publish_external());
        assert!(!RenderProfile::HalfPixel1xSsaa.publish_external());
    }
}
