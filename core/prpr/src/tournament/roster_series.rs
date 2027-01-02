//! Client sync cache, roster seat bindings, and series/multi-view APIs.

#[allow(unused_imports)]
use super::*;

// ==================== CLIENT-SIDE SYNC CACHE ====================

pub fn set_client_sync_state(state: Option<TournamentSyncPayload>) {
    if let Ok(mut g) = CLIENT_SYNC_STATE.get_or_init(|| Mutex::new(None)).lock() {
        *g = state;
    }
}

pub fn get_client_sync_state() -> Option<TournamentSyncPayload> {
    CLIENT_SYNC_STATE
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

// ==================== ROSTER & SEAT BINDING ====================

pub fn lookup_roster(client_id: &str) -> Option<RosterBinding> {
    engine()
        .lock()
        .ok()
        .and_then(|g| g.roster.get(client_id).cloned())
}

pub fn list_roster() -> Vec<RosterBinding> {
    if let Ok(g) = engine().lock() {
        let mut v: Vec<RosterBinding> = g.roster.values().cloned().collect();
        v.sort_by_key(|r| r.preferred_slot);
        v
    } else {
        Vec::new()
    }
}

pub fn reserved_roster_slots_except(client_id: &str) -> Vec<u8> {
    if let Ok(g) = engine().lock() {
        g.roster
            .values()
            .filter(|r| r.client_id != client_id)
            .map(|r| r.preferred_slot)
            .collect()
    } else {
        Vec::new()
    }
}

pub fn upsert_roster_binding(client_id: &str, player_name: String, slot: u8, team: u8) {
    if client_id.is_empty() {
        return;
    }
    if let Ok(mut g) = engine().lock() {
        g.roster.insert(
            client_id.to_string(),
            RosterBinding {
                client_id: client_id.to_string(),
                player_name,
                preferred_slot: slot,
                team: team.min(2),
            },
        );
        g.save_roster();
    }
}

pub fn remove_roster_binding(client_id: &str) {
    if let Ok(mut g) = engine().lock() {
        if g.roster.remove(client_id).is_some() {
            g.save_roster();
        }
    }
}

// ==================== SERIES, FORMAT & MULTI-VIEW ====================

pub fn get_match_summary() -> MatchSeriesSummary {
    if let Ok(g) = engine().lock() {
        MatchSeriesSummary {
            format: g.format,
            red_name: g.red_name.clone(),
            blue_name: g.blue_name.clone(),
            red_wins: g.red_wins,
            blue_wins: g.blue_wins,
            target_wins: g.format.target_wins(),
            last_round_winner: g.last_round_winner,
            current_turn: g.current_turn,
            bp_queue_remaining: g.bp_queue.len(),
            picked_key: g.picked_key.clone(),
            auto_dispatch_pick: g.auto_dispatch_pick,
            view_mode: g.view_mode,
            dual_left: g.dual_left,
            dual_right: g.dual_right,
        }
    } else {
        MatchSeriesSummary {
            format: TournamentFormat::Points,
            red_name: "红方".to_string(),
            blue_name: "蓝方".to_string(),
            red_wins: 0,
            blue_wins: 0,
            target_wins: 0,
            last_round_winner: None,
            current_turn: None,
            bp_queue_remaining: 0,
            picked_key: None,
            auto_dispatch_pick: false,
            view_mode: TournamentViewMode::Single,
            dual_left: 0,
            dual_right: 1,
        }
    }
}

pub fn set_tournament_format(fmt: TournamentFormat) {
    if let Ok(mut g) = engine().lock() {
        if g.format != fmt {
            g.format = fmt;
            g.red_wins = 0;
            g.blue_wins = 0;
            g.last_round_winner = None;
            g.round_series_counted = false;
            g.save_pool();
        }
    }
}

pub fn set_team_names(red: Option<String>, blue: Option<String>) {
    if let Ok(mut g) = engine().lock() {
        if let Some(r) = red {
            let t = r.trim();
            g.red_name = if t.is_empty() { "红方".to_string() } else { t.to_string() };
        }
        if let Some(b) = blue {
            let t = b.trim();
            g.blue_name = if t.is_empty() { "蓝方".to_string() } else { t.to_string() };
        }
        g.save_pool();
    }
}

pub fn adjust_series_wins(team: u8, delta: i8) {
    if let Ok(mut g) = engine().lock() {
        let cap = g.format.target_wins().max(9);
        match team {
            1 => {
                g.red_wins = (g.red_wins as i16 + delta as i16).clamp(0, cap as i16) as u8;
            }
            2 => {
                g.blue_wins = (g.blue_wins as i16 + delta as i16).clamp(0, cap as i16) as u8;
            }
            _ => {}
        }
    }
}

pub fn reset_series_scores() {
    if let Ok(mut g) = engine().lock() {
        g.red_wins = 0;
        g.blue_wins = 0;
        g.last_round_winner = None;
        g.round_series_counted = false;
    }
}

pub fn mark_new_round_dispatched() {
    if let Ok(mut g) = engine().lock() {
        g.round_series_counted = false;
        g.last_round_winner = None;
    }
}

pub fn toggle_auto_dispatch_pick() -> bool {
    if let Ok(mut g) = engine().lock() {
        g.auto_dispatch_pick = !g.auto_dispatch_pick;
        g.save_pool();
        g.auto_dispatch_pick
    } else {
        false
    }
}

pub fn get_view_mode() -> TournamentViewMode {
    engine().lock().map(|g| g.view_mode).unwrap_or_default()
}

pub fn set_view_mode(mode: TournamentViewMode) {
    if let Ok(mut g) = engine().lock() {
        g.view_mode = mode;
    }
}

pub fn get_dual_slots() -> (u8, u8) {
    engine().lock().map(|g| (g.dual_left, g.dual_right)).unwrap_or((0, 1))
}

pub fn set_dual_slots(left: u8, right: u8) {
    if let Ok(mut g) = engine().lock() {
        g.dual_left = left;
        g.dual_right = if right == left { (left + 1) % 6 } else { right };
    }
}

/// Evaluates round outcome from `(slot, team, name, score, acc)` tuples when entering Settlement.
/// Updates BO series score once per round and marks any matching pool map as `Played`.
pub fn commit_round_series_result(
    players: &[(u8, u8, String, u32, f64)],
    active_chart_hash: Option<&str>,
) -> Option<u8> {
    let mut g = engine().lock().ok()?;
    if g.round_series_counted {
        return g.last_round_winner;
    }
    g.round_series_counted = true;

    let mut winner_team = 0u8;
    if players.len() >= 2 {
        let has_explicit_teams =
            players.iter().any(|p| p.1 == 1) && players.iter().any(|p| p.1 == 2);
        let (red_score, red_acc, blue_score, blue_acc) = if has_explicit_teams {
            let mut rs = 0u64;
            let mut ra = 0.0f64;
            let mut rc = 0u32;
            let mut bs = 0u64;
            let mut ba = 0.0f64;
            let mut bc = 0u32;
            for &(_, tm, _, sc, acc) in players {
                if tm == 1 {
                    rs += sc as u64;
                    ra += acc;
                    rc += 1;
                } else if tm == 2 {
                    bs += sc as u64;
                    ba += acc;
                    bc += 1;
                }
            }
            (
                rs / rc.max(1) as u64,
                ra / rc.max(1) as f64,
                bs / bc.max(1) as u64,
                ba / bc.max(1) as f64,
            )
        } else {
            let mut sorted = players.to_vec();
            sorted.sort_by_key(|p| p.0);
            (
                sorted[0].3 as u64,
                sorted[0].4,
                sorted[1].3 as u64,
                sorted[1].4,
            )
        };

        if red_score > blue_score || (red_score == blue_score && red_acc > blue_acc + 1e-7) {
            winner_team = 1;
        } else if blue_score > red_score || (red_score == blue_score && blue_acc > red_acc + 1e-7) {
            winner_team = 2;
        }
    } else if players.len() == 1 && players[0].1 > 0 {
        winner_team = players[0].1;
    }

    if g.format.is_bo() {
        let target = g.format.target_wins();
        if winner_team == 1 && g.red_wins < target {
            g.red_wins += 1;
        } else if winner_team == 2 && g.blue_wins < target {
            g.blue_wins += 1;
        }
    }
    g.last_round_winner = Some(winner_team);

    let key_to_mark = active_chart_hash
        .map(|s| s.to_string())
        .or_else(|| g.picked_key.clone());
    if let Some(key) = key_to_mark {
        if let Some(item) = g.pool.iter_mut().find(|e| e.chart_key == key) {
            item.status = PoolItemStatus::Played { winner_team };
        }
        if g.picked_key.as_deref() == Some(key.as_str()) {
            g.picked_key = None;
        }
        g.save_pool();
    }

    Some(winner_team)
}

/// Rolls back the series point and pool `Played` status for the current round on Remake (`重赛本局`).
pub fn rollback_round_for_remake(active_chart_hash: Option<&str>) {
    if let Ok(mut g) = engine().lock() {
        if g.round_series_counted {
            if g.format.is_bo() {
                match g.last_round_winner {
                    Some(1) => g.red_wins = g.red_wins.saturating_sub(1),
                    Some(2) => g.blue_wins = g.blue_wins.saturating_sub(1),
                    _ => {}
                }
            }
            g.round_series_counted = false;
            g.last_round_winner = None;
        }
        if let Some(key) = active_chart_hash {
            if let Some(item) = g.pool.iter_mut().find(|e| e.chart_key == key) {
                if matches!(item.status, PoolItemStatus::Played { .. }) {
                    item.status = PoolItemStatus::Picked {
                        by_team: 0,
                        by_name: "重赛".to_string(),
                    };
                    g.picked_key = Some(key.to_string());
                    g.save_pool();
                }
            }
        }
    }
}

