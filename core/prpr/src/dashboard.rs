//! PhiLive Dashboard (PLD):
//! - Freely resizable single-window broadcast director console replacing the 3 oversized fixed windows
//! - Self-drawn custom dark-glass titlebar compatible with Windows 11 DWM rounded corners, drop shadow,
//!   Aero Snap, and global minimize/maximize/restore animations
//! - Live aspect-locked 3072x2160 Spout2 broadcast monitor + interactive multi-mode control dock

mod dock_normal;
mod dock_tournament;
mod input;
mod layout;
mod stage;
mod types;

#[allow(unused_imports)]
use crate::{
    companion_ui::{build_window_backdrop, shared_artwork_version},
    core::{BOLD_FONT, CODE_FONT, PGR_FONT},
    ext::ScaleType,
    mirror::{
        copy_text_to_clipboard, get_active_hub_slot, get_connected_peer, get_host_audio_prefs,
        get_host_tournament_chart_name, get_local_lan_ip, get_peer_status, get_peer_status_tag,
        get_valid_lan_ips, host_audio_offload, host_shader_enabled, host_tournament_is_paused,
        host_tournament_judge_mode, host_tournament_mode, is_in_game_scene,
        is_remote_studio_subscriber, list_hub_clients, list_output_audio_devices,
        pld_monitor_audio_enabled, push_director_toast, read_text_from_clipboard,
        resolve_tournament_view_slots, set_host_audio_prefs,
        studio_node_role, toggle_pld_monitor_audio, StudioNodeRole, ToastKind,
    },
    scene::DIALOG,
    spout_out::{
        get_spout_fps, get_status_label, is_spout_ready, COMP_H, COMP_W, PLG_H, PLG_W, PLM_W, PLT_H,
    },
    studio_bus::{
        connected_pls_endpoint, get_studio_target_server, remote_studio_counts,
        send_or_execute_studio_command, set_studio_target_server, StudioCommand,
    },
    studio_ui::{StudioTheme, STUDIO_CAPTION_W, STUDIO_TITLEBAR_H},
    tournament::{
        get_dual_slots, get_match_summary, list_pool, team_label, PoolItemStatus, TournamentFormat,
        TournamentViewMode,
    },
    ui::{TextPainter, Ui},
};
use macroquad::prelude::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

pub use types::PhiLiveDashboard;
#[allow(unused_imports)]
use layout::*;
#[allow(unused_imports)]
use types::*;
