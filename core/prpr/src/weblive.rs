//! Built-in WebLive HTTP/SSE server (port 29488) for PhiLive:
//! - Serves a self-contained split-screen HTML5 Canvas 2D page (1x native CSS resolution, no supersampling)
//! - Upper pane: Web PLT (4-lane note timeline, multi-note highlight, NPS, nonlinear error graph, EMA, 32-bin histogram)
//! - Draggable horizontal divider to adjust upper/lower split height (persisted in localStorage)
//! - Lower pane: Web prpr core renderer (blurred cover, judge lines, notes, hit-fx, HUD)
//! - Zero CPU overhead when no browser client is connected (`has_clients() == false`).

mod state;
mod server;
mod page;

#[allow(unused_imports)]
use once_cell::sync::OnceCell;
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex,
    },
};

pub const WEBLIVE_PORT: u16 = 29488;


#[allow(unused_imports)]
pub use state::*;
#[allow(unused_imports)]
use state::*;
#[allow(unused_imports)]
pub use server::*;
#[allow(unused_imports)]
use server::*;
#[allow(unused_imports)]
pub use page::*;
#[allow(unused_imports)]
use page::*;
