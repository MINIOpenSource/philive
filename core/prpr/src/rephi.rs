//! RePhi replay format (`.rephi` v3), client recording, and offline video rendering.

mod types;
mod recording;
mod codec;
mod offline_render;
mod setup_scene;

#[allow(unused_imports)]
use crate::{
    config::{Config, JudgeMode, Mods},
    core::{BadNote, NoteKind, Vector},
    ext::{poll_future, semi_white, LocalTask},
    fs,
    info::{ChartFormat, ChartInfo},
    judge::{JudgeStatus, Judgement},
    mirror::{decode_fast_frame, GameSyncEvent, MirrorJudgeEvent},
    scene::{GameMode, GameScene, LoadingScene, NextScene, Scene},
    time::TimeManager,
    ui::{RectButton, Ui},
};
use anyhow::{anyhow, Context, Result};
#[cfg(not(target_arch = "wasm32"))]
use chrono::{DateTime, Local, Utc};
use macroquad::prelude::*;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use zip::ZipArchive;


#[allow(unused_imports)]
pub use types::*;
#[allow(unused_imports)]
use types::*;
#[allow(unused_imports)]
pub use recording::*;
#[allow(unused_imports)]
use recording::*;
#[allow(unused_imports)]
pub use codec::*;
#[allow(unused_imports)]
use codec::*;
#[allow(unused_imports)]
pub use offline_render::*;
#[allow(unused_imports)]
use offline_render::*;
#[allow(unused_imports)]
pub use setup_scene::*;
#[allow(unused_imports)]
use setup_scene::*;
#[allow(unused_imports)]
pub(crate) use types::{set_offline_ui_active};
#[allow(unused_imports)]
pub(crate) use codec::{sanitize_chart_hash_dir_name, load_rephi};
#[allow(unused_imports)]
pub(crate) use offline_render::{apply_offline_judgement, apply_offline_judgement_ex};
