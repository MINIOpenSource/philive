//! Tournament management engine for PhiLive:
//! - Persistent device-to-player roster & seat/team binding (`tournament_roster.json`)
//! - Match formats (`Points`, `BO1`, `BO3`, `BO5`, `BO7`), Red vs Blue series tracking, and remake rollback
//! - Persistent Map Pool (`tournament_pool.json`) & Client-Server Collaborative Ban/Pick (BP) state machine
//! - Multi-screen broadcast layout state (`1P Single` / `2P Dual` / `4P Quad`) within the single Spout2 canvas

mod types;
mod engine;
mod roster_series;
mod pool_bp;

#[allow(unused_imports)]
use crate::info::ChartInfo;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Mutex,
};


#[allow(unused_imports)]
pub use types::*;
#[allow(unused_imports)]
use types::*;
#[allow(unused_imports)]
pub use engine::*;
#[allow(unused_imports)]
use engine::*;
#[allow(unused_imports)]
pub use roster_series::*;
#[allow(unused_imports)]
use roster_series::*;
#[allow(unused_imports)]
pub use pool_bp::*;
#[allow(unused_imports)]
use pool_bp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tournament_format_thresholds_and_labels() {
        assert!(!TournamentFormat::Points.is_bo());
        assert_eq!(TournamentFormat::Points.target_wins(), 0);
        assert_eq!(TournamentFormat::Bo1.target_wins(), 1);
        assert_eq!(TournamentFormat::Bo3.target_wins(), 2);
        assert_eq!(TournamentFormat::Bo5.target_wins(), 3);
        assert_eq!(TournamentFormat::Bo7.target_wins(), 4);
        assert_eq!(team_label(1), "红方");
        assert_eq!(team_label(2), "蓝方");
        assert_eq!(team_label(0), "个人");
    }
}
