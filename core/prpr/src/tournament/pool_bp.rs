//! Map pool management, collaborative Ban/Pick flow, and remote sync.

#[allow(unused_imports)]
use super::*;

// ==================== MAP POOL & COLLABORATIVE BAN/PICK ====================

pub fn list_pool() -> Vec<TournamentPoolEntry> {
    engine().lock().map(|g| g.pool.clone()).unwrap_or_default()
}

pub fn get_pool_entry(chart_key: &str) -> Option<TournamentPoolEntry> {
    engine()
        .lock()
        .ok()
        .and_then(|g| g.pool.iter().find(|e| e.chart_key == chart_key).cloned())
}

#[allow(clippy::too_many_arguments)]
pub fn add_or_update_pool_chart(
    chart_key: String,
    chart_dir: PathBuf,
    cover_path: Option<PathBuf>,
    info: &ChartInfo,
    total_notes: u32,
    track_length: f64,
    avg_nps: f32,
    peak_nps: u32,
) -> String {
    let cover_thumb_b64 = cover_path
        .as_deref()
        .map(encode_cover_thumb_b64)
        .unwrap_or_default();
    let mut g = engine().lock().unwrap();
    if let Some(existing) = g.pool.iter_mut().find(|e| e.chart_key == chart_key) {
        existing.title = info.name.clone();
        existing.composer = info.composer.clone();
        existing.charter = info.charter.clone();
        existing.illustrator = info.illustrator.clone();
        existing.level = info.level.clone();
        existing.difficulty = info.difficulty;
        existing.total_notes = total_notes;
        existing.track_length = track_length;
        existing.avg_nps = avg_nps;
        existing.peak_nps = peak_nps;
        existing.chart_dir = chart_dir;
        existing.cover_path = cover_path;
        existing.cover_thumb_b64 = cover_thumb_b64;
        let tag = existing.tag.clone();
        g.save_pool();
        return tag;
    }
    let tag = g.next_auto_tag(&info.level);
    let auto_blind = info.tags.iter().any(|t| {
        let lt = t.trim().to_ascii_lowercase();
        lt == "blind" || lt == "sightread" || t.contains("初见")
    }) || tag.eq_ignore_ascii_case("TB") || tag.eq_ignore_ascii_case("BLIND");
    g.pool.push(TournamentPoolEntry {
        chart_key,
        tag: tag.clone(),
        title: info.name.clone(),
        composer: info.composer.clone(),
        charter: info.charter.clone(),
        illustrator: info.illustrator.clone(),
        level: info.level.clone(),
        difficulty: info.difficulty,
        total_notes,
        track_length,
        avg_nps,
        peak_nps,
        status: PoolItemStatus::Available,
        chart_dir,
        cover_path,
        cover_thumb_b64,
        is_blind: auto_blind,
    });
    g.save_pool();
    tag
}

pub fn toggle_pool_item_blind(chart_key: &str) -> Option<bool> {
    if let Ok(mut g) = engine().lock() {
        if let Some(item) = g.pool.iter_mut().find(|e| e.chart_key == chart_key) {
            item.is_blind = !item.is_blind;
            let now = item.is_blind;
            g.save_pool();
            return Some(now);
        }
    }
    None
}

pub fn set_pool_item_tag(chart_key: &str, new_tag: String) -> bool {
    if let Ok(mut g) = engine().lock() {
        if let Some(item) = g.pool.iter_mut().find(|e| e.chart_key == chart_key) {
            let clean = new_tag.trim().to_ascii_uppercase();
            if !clean.is_empty() {
                item.tag = clean;
                g.save_pool();
                return true;
            }
        }
    }
    false
}

pub fn remove_pool_item(chart_key: &str) -> bool {
    if let Ok(mut g) = engine().lock() {
        if let Some(pos) = g.pool.iter().position(|e| e.chart_key == chart_key) {
            g.pool.remove(pos);
            if g.picked_key.as_deref() == Some(chart_key) {
                g.picked_key = None;
            }
            g.save_pool();
            return true;
        }
    }
    false
}

pub fn clear_pool() {
    if let Ok(mut g) = engine().lock() {
        g.pool.clear();
        g.picked_key = None;
        g.current_turn = None;
        g.bp_queue.clear();
        g.save_pool();
    }
}

pub fn reset_pool_statuses() {
    if let Ok(mut g) = engine().lock() {
        for item in &mut g.pool {
            item.status = PoolItemStatus::Available;
        }
        g.picked_key = None;
        g.current_turn = None;
        g.bp_queue.clear();
        g.save_pool();
    }
}

pub fn set_pool_item_status_manual(chart_key: &str, status: PoolItemStatus) {
    if let Ok(mut g) = engine().lock() {
        if matches!(status, PoolItemStatus::Picked { .. }) {
            for other in &mut g.pool {
                if other.chart_key != chart_key && matches!(other.status, PoolItemStatus::Picked { .. }) {
                    other.status = PoolItemStatus::Available;
                }
            }
            g.picked_key = Some(chart_key.to_string());
        } else if g.picked_key.as_deref() == Some(chart_key) {
            g.picked_key = None;
        }
        if let Some(item) = g.pool.iter_mut().find(|e| e.chart_key == chart_key) {
            item.status = status;
        }
        g.save_pool();
    }
}

/// Starts a standard rhythm-game Ban/Pick sequence (`first_team`: 1 = Red first, 2 = Blue first).
pub fn start_standard_bp(first_team: u8) {
    let first = if first_team == 2 { 2u8 } else { 1u8 };
    let second = if first == 1 { 2u8 } else { 1u8 };
    if let Ok(mut g) = engine().lock() {
        let avail_non_tb = g
            .pool
            .iter()
            .filter(|e| matches!(e.status, PoolItemStatus::Available) && !e.tag.eq_ignore_ascii_case("TB"))
            .count();
        let max_games: usize = match g.format {
            TournamentFormat::Bo1 => 1,
            TournamentFormat::Bo3 => 3,
            TournamentFormat::Bo5 => 5,
            TournamentFormat::Bo7 => 7,
            TournamentFormat::Points => 5,
        };
        if !g.format.is_bo() {
            let mut q = VecDeque::new();
            for _ in 0..max_games {
                q.push_back(BpTurn { team: 0, slot: None, is_pick: true });
            }
            g.current_turn = q.pop_front();
            g.bp_queue = q;
            return;
        }
        let mut q = VecDeque::new();
        // Only schedule opening Bans if pool has enough spare maps beyond max_games
        if avail_non_tb >= max_games + 2 {
            q.push_back(BpTurn { team: first, slot: None, is_pick: false });
            q.push_back(BpTurn { team: second, slot: None, is_pick: false });
        }
        for round_idx in 0..max_games {
            let tm = if round_idx % 2 == 0 { first } else { second };
            q.push_back(BpTurn { team: tm, slot: None, is_pick: true });
        }
        g.current_turn = q.pop_front();
        g.bp_queue = q;
    }
}

pub fn assign_bp_turn(team: u8, slot: Option<u8>, is_pick: bool) {
    if let Ok(mut g) = engine().lock() {
        g.current_turn = Some(BpTurn { team, slot, is_pick });
    }
}

pub fn clear_bp_turn() {
    if let Ok(mut g) = engine().lock() {
        g.current_turn = None;
        g.bp_queue.clear();
    }
}

/// Called when returning from Settlement back to Map Pool stage:
/// - If series reached decider (`target-1 : target-1`) and an Available `TB` map exists, auto-locks `TB`!
/// - Otherwise pops the next scheduled `BpTurn` if the series is still ongoing.
pub fn advance_bp_after_round() -> Option<TournamentPoolEntry> {
    let mut g = engine().lock().ok()?;
    let target = g.format.target_wins();
    if g.format.is_bo() && (g.red_wins >= target || g.blue_wins >= target) {
        g.current_turn = None;
        g.bp_queue.clear();
        return None;
    }
    if g.format.is_bo() && target >= 2 && g.red_wins == target - 1 && g.blue_wins == target - 1 {
        if let Some(tb_idx) = g.pool.iter().position(|e| {
            matches!(e.status, PoolItemStatus::Available) && e.tag.eq_ignore_ascii_case("TB")
        }) {
            g.pool[tb_idx].status = PoolItemStatus::Picked {
                by_team: 0,
                by_name: "决胜局 TB".to_string(),
            };
            let entry = g.pool[tb_idx].clone();
            g.picked_key = Some(entry.chart_key.clone());
            g.current_turn = None;
            g.bp_queue.clear();
            g.save_pool();
            return Some(entry);
        }
    }
    if g.current_turn.is_none() {
        g.current_turn = g.bp_queue.pop_front();
    }
    None
}

/// Processes a Ban or Pick action from a connected player (or director override).
/// Returns `Ok((updated_entry, auto_dispatch))` on success.
pub fn apply_bp_action(
    actor_slot: u8,
    actor_team: u8,
    actor_name: &str,
    chart_key: &str,
    is_pick: bool,
    director_override: bool,
) -> Result<(TournamentPoolEntry, bool), String> {
    let mut g = engine().lock().map_err(|_| "状态锁繁忙".to_string())?;
    let mut effective_team = actor_team;

    if !director_override {
        let Some(turn) = g.current_turn else {
            return Err("当前未处于选图/禁图回合".to_string());
        };
        if turn.is_pick != is_pick {
            return Err(if turn.is_pick {
                "当前回合需要选图 (PICK)".to_string()
            } else {
                "当前回合需要禁图 (BAN)".to_string()
            });
        }
        if let Some(req_slot) = turn.slot {
            if actor_slot != req_slot {
                return Err("当前不是你的操作回合".to_string());
            }
        } else if turn.team > 0 {
            let matches_team = if actor_team > 0 {
                actor_team == turn.team
            } else {
                (turn.team == 1 && actor_slot == 0) || (turn.team == 2 && actor_slot == 1)
            };
            if !matches_team {
                return Err("当前轮到对方阵营操作".to_string());
            }
            effective_team = turn.team;
        }
    }

    let Some(idx) = g.pool.iter().position(|e| e.chart_key == chart_key) else {
        return Err("谱面不在当前图池中".to_string());
    };
    if !director_override && !matches!(g.pool[idx].status, PoolItemStatus::Available) {
        return Err("该谱面已被禁用或使用".to_string());
    }
    if !is_pick && g.pool[idx].tag.eq_ignore_ascii_case("TB") && !director_override {
        return Err("TB 不可禁用".to_string());
    }

    let by_label = if !actor_name.trim().is_empty() {
        actor_name.trim().to_string()
    } else if effective_team > 0 {
        team_label(effective_team).to_string()
    } else {
        format!("席位 {}", (b'A' + (actor_slot % 26)) as char)
    };

    if is_pick {
        for (i, other) in g.pool.iter_mut().enumerate() {
            if i != idx && matches!(other.status, PoolItemStatus::Picked { .. }) {
                other.status = PoolItemStatus::Available;
            }
        }
        g.pool[idx].status = PoolItemStatus::Picked {
            by_team: effective_team,
            by_name: by_label,
        };
        g.picked_key = Some(chart_key.to_string());
        // Pause turn queue until this picked map is played!
        g.current_turn = None;
    } else {
        g.pool[idx].status = PoolItemStatus::Banned {
            by_team: effective_team,
            by_name: by_label,
        };
        if !director_override {
            g.current_turn = g.bp_queue.pop_front();
        }
    }

    let entry = g.pool[idx].clone();
    let auto_dispatch = is_pick && g.auto_dispatch_pick;
    g.save_pool();
    Ok((entry, auto_dispatch))
}

pub fn build_sync_payload_for(slot: u8, player_name: &str, team: u8) -> TournamentSyncPayload {
    if let Ok(g) = engine().lock() {
        let (turn_active, turn_team, turn_slot, turn_is_pick) = match g.current_turn {
            Some(t) => (true, t.team, t.slot, t.is_pick),
            None => (false, 0, None, true),
        };
        TournamentSyncPayload {
            my_slot: slot,
            my_name: player_name.to_string(),
            my_team: team,
            format_label: g.format.label().to_string(),
            is_bo: g.format.is_bo(),
            target_wins: g.format.target_wins(),
            red_name: g.red_name.clone(),
            blue_name: g.blue_name.clone(),
            red_wins: g.red_wins,
            blue_wins: g.blue_wins,
            turn_active,
            turn_team,
            turn_slot,
            turn_is_pick,
            picked_key: g.picked_key.clone(),
            pool: g.pool.iter().map(PoolChartWire::from).collect(),
        }
    } else {
        TournamentSyncPayload::default()
    }
}

pub fn apply_remote_studio_tournament_state(
    summary: &MatchSeriesSummary,
    pool: Vec<TournamentPoolEntry>,
) {
    if let Ok(mut g) = engine().lock() {
        g.format = summary.format;
        g.red_name = summary.red_name.clone();
        g.blue_name = summary.blue_name.clone();
        g.red_wins = summary.red_wins;
        g.blue_wins = summary.blue_wins;
        g.last_round_winner = summary.last_round_winner;
        g.current_turn = summary.current_turn;
        g.picked_key = summary.picked_key.clone();
        g.auto_dispatch_pick = summary.auto_dispatch_pick;
        g.view_mode = summary.view_mode;
        g.dual_left = summary.dual_left;
        g.dual_right = summary.dual_right;
        g.pool = pool;
    }
}

pub fn reset_tournament_engine_for_test() {
    if let Ok(mut g) = engine().lock() {
        *g = TournamentEngine::default();
    }
}

