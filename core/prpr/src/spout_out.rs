//! Cross-platform GPU broadcast compositor & transmitter for PhiLive (`PLR` & `PLD`):
//! - Composites offscreen PLG (2304x1760), PLT (3072x400), and PLM (768x1760)
//!   on the GPU into a unified broadcast canvas (`"PhiLive"`).
//! - Supports dual profiles:
//!   * `Broadcast2xSsaa` (`PLR`): 3072x2160 @ 2x SSAA + external output (Windows Spout2 / macOS Syphon / Window)
//!   * `HalfPixel1xSsaa` (`PLD`): 2176x1528 (~50% pixel count) @ 1x SSAA for embedded director preview

#[cfg(not(windows))]
mod portable_compositor;
mod profile;
#[cfg(windows)]
mod win_spout;

#[allow(unused_imports)]
use macroquad::prelude::*;
use once_cell::sync::OnceCell;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering},
    Mutex,
};
use std::time::{Duration, Instant};


#[allow(unused_imports)]
pub use profile::*;
#[allow(unused_imports)]
use profile::*;
#[cfg(not(windows))]
pub use portable_compositor::*;
#[cfg(windows)]
pub use win_spout::*;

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
