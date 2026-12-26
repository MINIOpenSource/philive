//! macOS Syphon OpenGL `IOSurface` transmitter for PhiLive Renderer (`PLR`).
//! Statically compiled via `vendor/syphon` so `PLR` remains a standalone single-file binary.

use std::ffi::c_void;
#[cfg(target_os = "macos")]
use std::ffi::CString;

#[cfg(target_os = "macos")]
extern "C" {
    fn philive_syphon_create(name_utf8: *const i8, width: u32, height: u32) -> *mut c_void;
    fn philive_syphon_publish_tex2d(
        handle: *mut c_void,
        tex_id: u32,
        width: u32,
        height: u32,
        flipped: i32,
    );
    fn philive_syphon_has_clients(handle: *mut c_void) -> i32;
    fn philive_syphon_destroy(handle: *mut c_void);
}

pub struct SyphonPublisher {
    handle: *mut c_void,
    width: u32,
    height: u32,
}

impl SyphonPublisher {
    pub fn new(name: &str, width: u32, height: u32) -> Option<Self> {
        #[cfg(target_os = "macos")]
        unsafe {
            let c_name = CString::new(name).ok()?;
            let handle = philive_syphon_create(c_name.as_ptr(), width, height);
            if handle.is_null() {
                None
            } else {
                Some(Self {
                    handle,
                    width,
                    height,
                })
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (name, width, height);
            None
        }
    }

    pub fn publish_texture(&mut self, gl_tex_id: u32, flipped: bool) {
        #[cfg(target_os = "macos")]
        unsafe {
            if !self.handle.is_null() && gl_tex_id != 0 {
                philive_syphon_publish_tex2d(
                    self.handle,
                    gl_tex_id,
                    self.width,
                    self.height,
                    if flipped { 1 } else { 0 },
                );
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (self.handle, self.width, self.height, gl_tex_id, flipped);
        }
    }

    pub fn has_clients(&self) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            !self.handle.is_null() && philive_syphon_has_clients(self.handle) != 0
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

impl Drop for SyphonPublisher {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            if !self.handle.is_null() {
                philive_syphon_destroy(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}
