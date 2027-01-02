//! Shared visual design & typography engine for PC companion windows (PLT & PLM):
//! - Loads PhiLive's bundled fonts (`google_sans_flex_*`, `google_sans_code.ttf`, `noto_sc_*`) via `ab_glyph`
//! - Fast LRU glyph alpha-mask cache with subpixel positioning, tabular numerals, & ellipsis truncation
//! - Aspect-correct vibrant blurred chart artwork backdrop & frosted-glass primitives

mod text;
mod artwork;
mod primitives;

#[allow(unused_imports)]
use glyph_brush::ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use lru::LruCache;
use once_cell::sync::OnceCell;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Mutex;


#[allow(unused_imports)]
pub use text::*;
#[allow(unused_imports)]
use text::*;
#[allow(unused_imports)]
pub use artwork::*;
#[allow(unused_imports)]
use artwork::*;
#[allow(unused_imports)]
pub use primitives::*;
#[allow(unused_imports)]
use primitives::*;
