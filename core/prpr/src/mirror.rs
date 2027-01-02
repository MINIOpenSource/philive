//! Real-time mirror protocol, multi-client hub, sender/receiver loops, and host scene.

mod protocol;
mod state;
mod hub;
mod sender;
mod receiver;
mod host_scene;
mod studio_sync;
mod test_harness;

#[allow(unused_imports)]
use crate::{
    config::{Config, Mods},
    ext::{poll_future, semi_black, semi_white, LocalTask, RectExt},
    fs,
    info::ChartInfo,
    judge::Judgement,
    scene::{show_error, show_message, GameMode, LoadingScene, NextScene, Scene},
    time::TimeManager,
    ui::{RectButton, Ui},
};
use anyhow::Result;
use hex::ToHex;
use macroquad::prelude::*;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use walkdir::WalkDir;


#[allow(unused_imports)]
pub use protocol::*;
#[allow(unused_imports)]
use protocol::*;
#[allow(unused_imports)]
pub use state::*;
#[allow(unused_imports)]
use state::*;
#[allow(unused_imports)]
pub use hub::*;
#[allow(unused_imports)]
use hub::*;
#[allow(unused_imports)]
pub use sender::*;
#[allow(unused_imports)]
use sender::*;
#[allow(unused_imports)]
pub use receiver::*;
#[allow(unused_imports)]
use receiver::*;
#[allow(unused_imports)]
pub use host_scene::*;
#[allow(unused_imports)]
use host_scene::*;
#[allow(unused_imports)]
pub use studio_sync::*;
#[allow(unused_imports)]
use studio_sync::*;
#[allow(unused_imports)]
pub use test_harness::*;
#[allow(unused_imports)]
use test_harness::*;
#[allow(unused_imports)]
pub(crate) use protocol::{decode_fast_frame, encode_fast_frame, is_safe_chart_hash};
#[cfg(feature = "server")]
#[allow(unused_imports)]
pub(crate) use protocol::read_frame_poll_wire;
#[allow(unused_imports)]
pub(crate) use hub::{push_toast};
#[allow(unused_imports)]
pub(crate) use studio_sync::{dispatch_studio_bus_event_unfiltered, emit_studio_bus_event};
