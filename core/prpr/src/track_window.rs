//! Independent native Windows companion window ("PhiLive Tap"):
//! - Luminous frosted-glass Phigros/PhiLive editorial aesthetic over real blurred chart illustration
//! - Center-expanded nonlinear hit-error axis (±80ms Perfect = 70% height, ±80..160ms Good = 30%)
//! - Live Phigros diamond hit-flash bursts on the playhead + full-width bottom song progress bar
//! - Exact Perfect & Good Early/Late counts + real-time ACC + real-time Precision Score (STD Score)
//! - Borderless 1536x200 locked size (draggable), native PhiLive icon, monitor VSync (DwmFlush)

mod plt_render;
mod state;
#[cfg(windows)]
pub(super) mod win32;
#[cfg(windows)]
mod win32_window;

#[allow(unused_imports)]
use once_cell::sync::OnceCell;
#[allow(unused_imports)]
use std::collections::VecDeque;
#[allow(unused_imports)]
use std::path::{Path, PathBuf};
#[allow(unused_imports)]
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Mutex,
};
#[allow(unused_imports)]
use std::time::Instant;

#[allow(unused_imports)]
pub use state::*;
#[allow(unused_imports)]
use state::*;
