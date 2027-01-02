//! Win32 companion window implementation for PhiLive Meta (`PLM`).

use super::plm_render::{click_rows, compute_state_digest, render_plm, PlmRasterizer};
use super::*;
use crate::companion_ui::downsample_2x_bgra;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

type HWND = *mut c_void;
type HDC = *mut c_void;
type HGDIOBJ = *mut c_void;
type HBITMAP = *mut c_void;
type HINSTANCE = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type LRESULT = isize;
type WPARAM = usize;
type LPARAM = isize;

const WS_POPUP: u32 = 0x80000000;
const WS_VISIBLE: u32 = 0x10000000;
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETICON: u32 = 0x0080;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_LBUTTONDOWN: u32 = 0x0201;
const HTCAPTION: WPARAM = 2;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const PM_REMOVE: u32 = 0x0001;
const SRCCOPY: u32 = 0x00CC0020;

#[repr(C)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: HDC,
    f_erase: i32,
    rc_paint: RECT,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HICON,
    h_cursor: HCURSOR,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct ICONINFO {
    f_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    hbm_mask: HBITMAP,
    hbm_color: HBITMAP,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(wc: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: *mut c_void,
        inst: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT;
    fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: i32) -> i32;
    fn UpdateWindow(hwnd: HWND) -> i32;
    fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> i32;
    fn ReleaseCapture() -> i32;
    fn SendMessageW(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT;
    fn CreateIconIndirect(info: *const ICONINFO) -> HICON;
    fn DestroyIcon(icon: HICON) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> i32;
    fn SelectObject(hdc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    fn DeleteObject(obj: HGDIOBJ) -> i32;
    fn GdiFlush() -> i32;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const c_void) -> HBITMAP;
    fn BitBlt(
        dst: HDC,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        src: HDC,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn CreateDIBSection(
        hdc: HDC,
        bmi: *const BITMAPINFOHEADER,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> HBITMAP;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmFlush() -> i32;
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn build_philive_hicon() -> HICON {
    let Some((rgba, w, h)) = crate::track_window::get_window_icon_rgba() else {
        return null_mut();
    };
    if rgba.len() < (w * h * 4) as usize {
        return null_mut();
    }
    let bmi = BITMAPINFOHEADER {
        bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        bi_width: w as i32,
        bi_height: -(h as i32),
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
    let hbm_color = CreateDIBSection(null_mut(), &bmi, 0, &mut bits, null_mut(), 0);
    if hbm_color.is_null() || bits.is_null() {
        return null_mut();
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
    for i in 0..(w * h) as usize {
        dst[i * 4] = rgba[i * 4 + 2];
        dst[i * 4 + 1] = rgba[i * 4 + 1];
        dst[i * 4 + 2] = rgba[i * 4];
        dst[i * 4 + 3] = rgba[i * 4 + 3];
    }
    let hbm_mask = CreateBitmap(w as i32, h as i32, 1, 1, null());
    let ii = ICONINFO {
        f_icon: 1,
        x_hotspot: 0,
        y_hotspot: 0,
        hbm_mask,
        hbm_color,
    };
    let icon = CreateIconIndirect(&ii);
    DeleteObject(hbm_color);
    DeleteObject(hbm_mask);
    icon
}

struct PlmGdiSurface {
    out_dc: HDC,
    out_dib: HBITMAP,
    out_old: HGDIOBJ,
    out_bits: *mut u8,
    rast: PlmRasterizer,
}

impl PlmGdiSurface {
    unsafe fn new() -> Self {
        let out_dc = CreateCompatibleDC(null_mut());
        let bmi = BITMAPINFOHEADER {
            bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            bi_width: PLM_W,
            bi_height: -PLM_H,
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        let mut out_bits: *mut c_void = null_mut();
        let out_dib = CreateDIBSection(out_dc, &bmi, 0, &mut out_bits, null_mut(), 0);
        let out_old = SelectObject(out_dc, out_dib);
        Self {
            out_dc,
            out_dib,
            out_old,
            out_bits: out_bits as *mut u8,
            rast: PlmRasterizer::new(),
        }
    }
}

impl Drop for PlmGdiSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.out_dib.is_null() {
                SelectObject(self.out_dc, self.out_old);
                DeleteObject(self.out_dib);
                DeleteDC(self.out_dc);
            }
        }
    }
}

thread_local! {
    static SURF: std::cell::RefCell<Option<PlmGdiSurface>> = const { std::cell::RefCell::new(None) };
}

unsafe fn paint_frame(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }

    SURF.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(PlmGdiSurface::new());
        }
        let Some(surf) = guard.as_mut() else {
            return;
        };
        if surf.out_bits.is_null() {
            return;
        }
        let digest = compute_state_digest();
        if surf.rast.last_digest != digest {
            render_plm(&mut surf.rast, PLM_W * 2, PLM_H * 2);
            downsample_2x_bgra(surf.rast.hi_buf.as_ptr(), surf.out_bits, PLM_W, PLM_H);
            GdiFlush();
            surf.rast.last_digest = digest;
        }
        BitBlt(hdc, 0, 0, PLM_W, PLM_H, surf.out_dc, 0, 0, SRCCOPY);
    });

    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_frame(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let mut hit_slot: Option<(u8, String)> = None;
            if let Ok(rows) = click_rows().lock() {
                for r in rows.iter() {
                    if y >= r.y0 && y <= r.y1 {
                        hit_slot = Some((r.slot, r.peer_ip.clone()));
                        break;
                    }
                }
            }
            if let Some((slot, peer_ip)) = hit_slot {
                let letter = (b'A' + (slot % 26)) as char;
                crate::mirror::set_active_hub_slot(slot);
                crate::mirror::push_toast(
                    format!("PLM 切屏: 当前展示 {letter} ({peer_ip})"),
                    crate::mirror::ToastKind::Info,
                );
                InvalidateRect(hwnd, null(), 0);
            } else {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
            }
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

pub fn run_window() {
    unsafe {
        let inst = GetModuleHandleW(null());
        let mut hicon = build_philive_hicon();
        let class_name = to_wide("PhiLiveMetadataWindowClass");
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
        let title = to_wide("PhiLive Metadata");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            180,
            120,
            PLM_W,
            PLM_H,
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
        let mut last_seen_digest = 0u64;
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
            // Late-bind window icon if `track_window::set_window_icon` arrived slightly after open_window()
            if hicon.is_null() {
                hicon = build_philive_hicon();
                if !hicon.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, hicon as isize);
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, hicon as isize);
                }
            }
            let cur_digest = compute_state_digest();
            if cur_digest != last_seen_digest {
                last_seen_digest = cur_digest;
                InvalidateRect(hwnd, null(), 0);
                UpdateWindow(hwnd);
            }
            if DwmFlush() != 0 {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
    }
}
