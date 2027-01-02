//! Win32 companion window loop, Tap stream, and Lyricify window resizer.

use super::plt_render::{render_into_buffer, PltRasterBuffer};
use super::win32::*;
use super::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

struct GdiOutSurface {
    w: i32,
    h: i32,
    mem_dc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
}

impl Default for GdiOutSurface {
    fn default() -> Self {
        Self {
            w: 0,
            h: 0,
            mem_dc: null_mut(),
            dib: null_mut(),
            old_bmp: null_mut(),
            bits: null_mut(),
        }
    }
}

impl GdiOutSurface {
    unsafe fn ensure(&mut self, w: i32, h: i32) {
        if self.w == w && self.h == h && !self.dib.is_null() {
            return;
        }
        self.destroy();
        let mem_dc = CreateCompatibleDC(null_mut());
        let bmi = BITMAPINFOHEADER {
            bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            bi_width: w,
            bi_height: -h,
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, 0, &mut bits, null_mut(), 0);
        let old_bmp = SelectObject(mem_dc, dib);
        self.w = w;
        self.h = h;
        self.mem_dc = mem_dc;
        self.dib = dib;
        self.old_bmp = old_bmp;
        self.bits = bits as *mut u8;
    }

    unsafe fn destroy(&mut self) {
        if !self.dib.is_null() {
            SelectObject(self.mem_dc, self.old_bmp);
            DeleteObject(self.dib);
            DeleteDC(self.mem_dc);
            self.dib = null_mut();
            self.mem_dc = null_mut();
            self.bits = null_mut();
        }
    }
}

impl Drop for GdiOutSurface {
    fn drop(&mut self) {
        unsafe { self.destroy() };
    }
}

thread_local! {
    static WIN_SURF: std::cell::RefCell<(PltRasterBuffer, GdiOutSurface)> =
        std::cell::RefCell::new((PltRasterBuffer::default(), GdiOutSurface::default()));
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => HTCAPTION,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetClientRect(hwnd, &mut rc);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            WIN_SURF.with(|s| {
                let (hi_surf, out_surf) = &mut *s.borrow_mut();
                if w > 20 && h > 20 {
                    render_into_buffer(hi_surf, w * 2, h * 2);
                    GdiFlush();
                    out_surf.ensure(w, h);
                    if !hi_surf.buf.is_empty() && !out_surf.bits.is_null() {
                        crate::companion_ui::downsample_2x_bgra(hi_surf.buf.as_ptr(), out_surf.bits, w, h);
                        BitBlt(hdc, 0, 0, w, h, out_surf.mem_dc, 0, 0, SRCCOPY);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_CLOSE => {
            WINDOW_OPEN.store(false, Ordering::SeqCst);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            WINDOW_OPEN.store(false, Ordering::SeqCst);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn run_tap_stream() {
    use std::io::Write;
    let w: i32 = 3072;
    let h: i32 = 400;
    let fps: u32 = 30;
    let ffmpeg_bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::path::PathBuf::from("ffmpeg"));
    let size_arg = format!("{w}x{h}");
    let fps_arg = fps.to_string();
    let mut cmd = std::process::Command::new(&ffmpeg_bin);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-fflags",
        "+nobuffer",
        "-flags",
        "+low_delay",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-s",
        &size_arg,
        "-r",
        &fps_arg,
        "-i",
        "-",
        "-c:v",
        "hevc_nvenc",
        "-preset",
        "p1",
        "-tune",
        "ull",
        "-bf",
        "0",
        "-g",
        &fps_arg,
        "-pix_fmt",
        "yuv420p",
        "-f",
        "mpegts",
        "-mpegts_flags",
        "+resend_headers",
        "udp://127.0.0.1:29491?pkt_size=1316",
    ]);
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        STREAM_ENABLED.store(false, Ordering::SeqCst);
        return;
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        STREAM_ENABLED.store(false, Ordering::SeqCst);
        return;
    };

    let mut surf = PltRasterBuffer::default();
    let frame_dur = std::time::Duration::from_secs_f64(1.0 / fps as f64);

    while STREAM_ENABLED.load(Ordering::Relaxed) {
        let tick_start = std::time::Instant::now();
        render_into_buffer(&mut surf, w, h);
        if !surf.buf.is_empty() && stdin.write_all(&surf.buf).is_err() {
            break;
        }
        let elapsed = tick_start.elapsed();
        if elapsed < frame_dur {
            std::thread::sleep(frame_dur - elapsed);
        }
    }
    drop(surf);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
}

static LYRICIFY_WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

#[link(name = "user32")]
extern "system" {
    fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut u32) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> *mut std::ffi::c_void;
    fn QueryFullProcessImageNameW(
        h_process: *mut std::ffi::c_void,
        dw_flags: u32,
        lp_exe_name: *mut u16,
        lpdw_size: *mut u32,
    ) -> i32;
    fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
}

unsafe fn is_lyricify_lite_process(hwnd: HWND) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 {
        return false;
    }
    let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if hproc.is_null() {
        return false;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut len) != 0;
    CloseHandle(hproc);
    if !ok || len == 0 {
        return false;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let exe = full.rsplit(['\\', '/']).next().unwrap_or("");
    exe.eq_ignore_ascii_case("Lyricify Lite.exe")
}

unsafe extern "system" fn enum_lyricify_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    if is_lyricify_lite_process(hwnd) {
        let found = &mut *(lparam as *mut Vec<usize>);
        found.push(hwnd as usize);
    }
    1
}

/// Background watcher that detects any newly opened Lyricify Fusion AM window
/// and silently resizes it to 384x864 (once per HWND, without stealing focus).
pub fn ensure_lyricify_resizer() {
    if LYRICIFY_WATCHER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-lyricify-resizer".to_string())
        .spawn(|| {
            let mut resized: std::collections::HashSet<usize> = std::collections::HashSet::new();
            loop {
                let mut active_hwnds: Vec<usize> = Vec::new();
                unsafe {
                    EnumWindows(enum_lyricify_cb, (&mut active_hwnds as *mut Vec<usize>) as LPARAM);
                }
                // Prune closed HWNDs so reopening Lyricify will trigger auto-resize again
                resized.retain(|h| active_hwnds.contains(h));
                for &h_raw in &active_hwnds {
                    if resized.contains(&h_raw) {
                        continue;
                    }
                    let hwnd = h_raw as HWND;
                    unsafe {
                        if IsIconic(hwnd) != 0 {
                            ShowWindow(hwnd, SW_RESTORE);
                        }
                        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                        if GetWindowRect(hwnd, &mut rc) != 0 {
                            let cw = rc.right - rc.left;
                            let ch = rc.bottom - rc.top;
                            if cw != 768 || ch != 1728 {
                                SetWindowPos(
                                    hwnd,
                                    null_mut(),
                                    0,
                                    0,
                                    768,
                                    1728,
                                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                            }
                        }
                    }
                    resized.insert(h_raw);
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
}

pub fn run_window() {
    unsafe {
        let inst = GetModuleHandleW(null());
        let hicon = build_philive_hicon();
        let class_name = to_wide("PhiLiveTapWindowClass");
        let wc = WNDCLASSW {
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: inst,
            h_icon: hicon,
            h_cursor: null_mut(),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        RegisterClassW(&wc);
        let title = to_wide("PhiLive Track");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            100,
            100,
            3072,
            400,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );
        if hwnd.is_null() {
            if !hicon.is_null() {
                DestroyIcon(hicon);
            }
            WINDOW_OPEN.store(false, Ordering::SeqCst);
            return;
        }
        if !hicon.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, hicon as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, hicon as isize);
        }

        let mut msg: MSG = std::mem::zeroed();
        loop {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == 0x0012 {
                    if !hicon.is_null() {
                        DestroyIcon(hicon);
                    }
                    WINDOW_OPEN.store(false, Ordering::SeqCst);
                    return;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !WINDOW_OPEN.load(Ordering::Relaxed) {
                DestroyWindow(hwnd);
                continue;
            }
            InvalidateRect(hwnd, null(), 0);
            UpdateWindow(hwnd);
            if DwmFlush() != 0 {
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        }
    }
}
