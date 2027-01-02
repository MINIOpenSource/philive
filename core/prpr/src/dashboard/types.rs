//! Dashboard types, tab enums, edit modal state, and `PhiLiveDashboard` struct.

#[allow(unused_imports)]
use super::*;


pub(super) const TITLEBAR_H: f32 = crate::winui::WINUI_TITLEBAR_H;
#[allow(dead_code)]
pub(super) const CAPTION_BTN_W: f32 = STUDIO_CAPTION_W;
#[allow(dead_code)]
pub(super) const CAPTION_TOTAL_W: f32 = CAPTION_BTN_W * 3.0; // 138px

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NormalDockTab {
    Control,
    Queue,
    BiliOpen,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TournamentDockTab {
    Roster,
    MatchView,
    PoolBp,
}

#[derive(Clone)]
pub(super) enum PldEditTarget {
    PlayerName { client_id: String, seat: char },
    TeamName { team: u8 },
    PoolTag { chart_key: String },
    PlsAddress,
    BiliAppId,
    BiliCode,
    BiliAccessKeyId,
    BiliAccessKeySecret,
    BiliRelayUrl,
    BroadcastSize,
}

pub(super) struct PldEditModal {
    pub(super) title: String,
    pub(super) value: String,
    pub(super) max_chars: usize,
    pub(super) target: PldEditTarget,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QueueInputFocus {
    None,
    Tag,
    Title,
}

pub struct PhiLiveDashboard {
    pub(super) icon_tex: Option<Texture2D>,
    pub(super) icon_medium_tex: Option<Texture2D>,
    pub(super) icon_micro_tex: Option<Texture2D>,
    pub(super) bg_tex: Option<Texture2D>,
    pub(super) bg_ver: u64,
    pub(super) show_guides: bool,
    pub(super) layout_locked: bool,
    pub(super) lan_ip: String,
    pub(super) valid_ips: Vec<(String, String)>,
    pub(super) last_ip_refresh: Instant,
    pub(super) audio_devices: Vec<String>,
    pub(super) picking_chart: Arc<AtomicBool>,
    pub(super) importing_pool: Arc<AtomicBool>,
    pub(super) normal_tab: NormalDockTab,
    pub(super) tournament_tab: TournamentDockTab,
    pub(super) roster_scroll: usize,
    pub(super) pool_scroll: f32,
    pub(super) edit_modal: Option<PldEditModal>,
    pub(super) queue_input_tag: String,
    pub(super) queue_input_title: String,
    pub(super) queue_focus: QueueInputFocus,
    pub(super) queue_scroll: usize,
    pub(super) saved_music_vol: f32,
    pub(super) saved_sfx_vol: f32,
    pub(super) toasts: Vec<(String, ToastKind, Instant)>,
    pub(super) last_touch_pos: Option<(f32, f32)>,
    pub(super) active_touch_id: Option<u64>,
    pub(super) touch_wheel_y: f32,
    #[cfg(target_env = "ohos")]
    pub(super) ohos_modal_dispatched: bool,
    pub(super) show_bili_advanced: bool,
    pub(super) show_bili_connect_confirm: bool,
    pub(super) start_match_confirm_armed: bool,
    /// Active divider edge drag in Broadcast Monitor (`0 = none, 1 = vertical PLM/PLG, 2 = horizontal PLT`).
    pub(super) drag_stage_seam: u8,
}

impl Default for PhiLiveDashboard {
    fn default() -> Self {
        Self::new()
    }
}

